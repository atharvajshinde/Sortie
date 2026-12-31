//! The server: connections, the simulated world and the rules of the game.

mod connections;
mod flight;
mod rules;
mod snapshots;

use std::collections::{BTreeMap, HashMap};
use std::hash::RandomState;
use std::net::SocketAddr;
use std::sync::Arc;

use glam::DVec3;
use sortie_core::rng::SplitMix64;
use sortie_core::ships::{Harm, Ship};
use sortie_sim::SIM_DT_S;
use sortie_sim::aircraft::ControlInputs;
use sortie_sim::clouds::Clouds;
use sortie_sim::combat::{CombatWorld, PlayerCombatCommands};
use sortie_sim::gear::Pavement;
use sortie_sim::solids::GroundCover;

use crate::SNAPSHOT_TICKS;
use crate::airfield::{FirstMoments, Places, Service};
use crate::channel::Channel;
use crate::cockpit::Seat;
use crate::command::Command;
use crate::fleet::Fleet;
use crate::packet::Refusal;
use crate::protocol::{
    Cause, MAX_PLAYERS, MAX_ROSTER, MapInfo, Mode, RosterEntry, STANDARD, Side, Start,
};
use crate::transport::Transport;

/// Ground height at render `(x, z)`, metres.
pub type Ground = Box<dyn Fn(f64, f64) -> f64 + Send>;

/// What a server runs.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// Name in the list of servers.
    pub name: String,
    /// Map, light and rules.
    pub map: MapInfo,
    /// Places for people.
    pub places: u8,
    /// AI pilots.
    pub bots: u8,
    /// Hash of the data files, see [`crate::protocol::content_hash`].
    pub content: u64,
    /// Middle of the fight, render metres.
    pub arena: (f64, f64),
    /// Most bytes a second to one client.
    pub bytes_per_s: f64,
    /// Hard ground of the airfields.
    pub pavements: Vec<Pavement>,
    /// Trees and water of the map.
    pub cover: Option<Arc<dyn GroundCover>>,
    /// What hides jets from the AI pilots and from heat seekers.
    pub clouds: Clouds,
    /// The ships of the map.
    pub ships: Vec<Ship>,
}

/// Loss of strength of a ship that is worth telling, unless it burns or sinks.
const SHIP_NEWS: f64 = 0.04;

/// Ticks a command may arrive early.
const MAX_LEAD_TICKS: u32 = 120;
/// Ticks for which the last command is repeated when none arrives.
const REPEAT_TICKS: u32 = 30;
/// Seconds between losing an aircraft and getting a new one.
const RESPAWN_S: f64 = 5.0;
/// Seconds between two rounds.
const BREAK_S: f64 = 12.0;
/// A pilot who crashes this soon after being hit was shot down, seconds.
const CREDIT_S: f64 = 30.0;
/// Handshake tokens are good for this long, seconds.
const TOKEN_S: u32 = 10;
/// Connection attempts and queries answered per second, all together.
const HELLO_PER_S: f64 = 100.0;
/// Height of new aircraft above the ground, metres.
const SPAWN_AGL_M: f64 = 1_800.0;
/// Speed of new aircraft, m/s.
const SPAWN_MPS: f64 = 240.0;
/// A pilot waits this long for a free place on the runway, then begins in the
/// air, seconds.
const PLACE_WAIT_S: f64 = 10.0;
/// Aircraft higher than this above the airfield are not in anybody's way,
/// metres.
const OVERHEAD_M: f64 = 60.0;
/// Seconds a client may take to load the map. It may be silent meanwhile.
const LOADING_S: f64 = 60.0;

/// Counts of what the server did, for its log and for tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ServerStats {
    /// Ticks for which a pilot's command was there in time.
    pub commands_on_time: u64,
    /// Ticks for which it was not.
    pub commands_missing: u64,
    /// Datagrams that made no sense.
    pub bad_packets: u64,
    /// Clients that timed out.
    pub timeouts: u64,
}

/// Names of the AI pilots; the score board marks them as such.
const AI_NAMES: [&str; 24] = [
    "Anvil", "Badger", "Cobalt", "Dagger", "Ember", "Flint", "Garnet", "Hammer", "Indigo",
    "Jackal", "Kestrel", "Lancer", "Magpie", "Nomad", "Onyx", "Pepper", "Quartz", "Raven", "Sable",
    "Talon", "Umber", "Vandal", "Walrus", "Yonder",
];

fn ai_name(i: u8) -> String {
    AI_NAMES
        .get(usize::from(i))
        .map_or_else(|| format!("AI {}", i + 1), |n| (*n).to_owned())
}

/// Rate limit that allows short bursts.
#[derive(Debug)]
struct Bucket {
    left: f64,
    size: f64,
    per_s: f64,
    last_s: f64,
}

impl Bucket {
    fn new(per_s: f64, size: f64) -> Self {
        Self {
            left: size,
            size,
            per_s,
            last_s: 0.0,
        }
    }

    fn take(&mut self, amount: f64, now_s: f64) -> bool {
        self.left = (self.left + (now_s - self.last_s).max(0.0) * self.per_s).min(self.size);
        self.last_s = now_s;
        let ok = self.left >= amount;
        if ok {
            self.left -= amount;
        }
        ok
    }
}

/// What AI pilots on the red side wear.
const AGGRESSOR: &str = "aggressor";

/// One aircraft lost and won at a time, by a person or an AI pilot.
#[derive(Debug)]
struct Pilot {
    player: u8,
    name: String,
    side: Side,
    jet: u8,
    loadout: u8,
    livery: String,
    aircraft: Option<u32>,
    kills: u16,
    deaths: u16,
    respawn_at_s: f64,
    /// The present aircraft began on the runway.
    from_runway: bool,
    /// Its protection, while it lasts.
    first_moments: Option<FirstMoments>,
    /// It used a weapon in this tick.
    shoots: bool,
    service: Service,
    /// Progress of the ground crew, in fifteenths.
    serviced: u8,
}

#[derive(Debug)]
struct Client {
    address: SocketAddr,
    client_salt: u64,
    channel: Channel,
    ready: bool,
    joined_s: f64,
    heard_s: f64,
    commands: BTreeMap<u32, Command>,
    last: Command,
    starved: u32,
    newest: u32,
    /// Tick of the last command, if that was too early to be kept. The client
    /// has to hear of it, or it would take itself for late and run further
    /// ahead.
    too_early: Option<u32>,
    /// One-shot presses already carried out (`[aim9, aim120, bomb, flare]`,
    /// mod 16); unknown for a new aircraft until its first command, because
    /// old commands may still arrive.
    done: Option<[u8; 4]>,
    /// The cockpit of the pilot.
    seat: Seat,
    /// Snapshots until its systems are sent again, and the damage that the
    /// client was told of last.
    systems_in: u32,
    told_of: Option<[u64; 3]>,
    /// How long each aircraft has waited to be sent.
    urgency: HashMap<u32, f64>,
    hits: HashMap<u32, (u8, DVec3)>,
    chat: Bucket,
    packets: Bucket,
    budget: Bucket,
}

/// A running game.
pub struct Server<T> {
    config: ServerConfig,
    net: T,
    ground: Ground,
    world: CombatWorld,
    fleet: Fleet,
    places: Places,
    tick: u32,
    now_s: f64,
    secret: RandomState,
    clients: BTreeMap<u8, Client>,
    pilots: BTreeMap<u8, Pilot>,
    /// Who hit an aircraft last: shooter, time, weapon.
    blame: HashMap<u32, (u32, f64, Cause)>,
    alive: HashMap<u32, bool>,
    /// Last tick each cannon fired. It does not fire on every tick.
    fired: HashMap<u32, u32>,
    rng: SplitMix64,
    roster_changed: bool,
    roster_sent_s: f64,
    round_over_s: Option<f64>,
    hello: Bucket,
    stats: ServerStats,
    /// The ships as the players know them.
    ships_told: Vec<Harm>,
}

impl<T> std::fmt::Debug for Server<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Server")
            .field("config", &self.config)
            .field("tick", &self.tick)
            .field("clients", &self.clients.len())
            .finish_non_exhaustive()
    }
}

impl<T: Transport> Server<T> {
    /// Starts a game.
    pub fn new(mut config: ServerConfig, fleet: impl Into<Fleet>, ground: Ground, net: T) -> Self {
        let fleet = fleet.into();
        config.places = config.places.clamp(1, MAX_PLAYERS as u8);
        if config.map.mode == Mode::Duel {
            config.places = config.places.min(2);
        }
        config.bots = config.bots.min((MAX_ROSTER - MAX_PLAYERS) as u8);
        let mut world = CombatWorld::without_player(Arc::clone(fleet.get(0)), config.map.seed);
        world.wind = config.map.air();
        let places = Places::new(&config.pavements);
        if config.map.start == Start::Runway && places.is_empty() {
            tracing::warn!("this map has no airfield: everybody begins in the air");
            config.map.start = Start::Air;
        }
        world.set_airfields(std::mem::take(&mut config.pavements));
        world.set_cover(config.cover.take());
        world.clouds = std::mem::take(&mut config.clouds);
        world.ships = std::mem::take(&mut config.ships);
        let ships_told = world.ships.iter().map(|s| s.harm).collect();
        let mut server = Self {
            world,
            fleet,
            places,
            rng: SplitMix64::new(config.map.seed ^ 0x5E4E4),
            net,
            ground,
            tick: 1,
            now_s: 0.0,
            secret: RandomState::new(),
            clients: BTreeMap::new(),
            pilots: BTreeMap::new(),
            blame: HashMap::new(),
            alive: HashMap::new(),
            fired: HashMap::new(),
            roster_changed: true,
            roster_sent_s: 0.0,
            round_over_s: None,
            hello: Bucket::new(HELLO_PER_S, HELLO_PER_S),
            stats: ServerStats::default(),
            ships_told,
            config,
        };
        for i in 0..server.config.bots {
            let side = if server.config.map.mode == Mode::Teams && i % 2 == 1 {
                Side::Blue
            } else {
                Side::Red
            };
            // Pairs, so that both teams fly the same mix.
            let jet = i / 2 % server.fleet.count();
            if !server.fleet.allows(jet, 0) {
                continue;
            }
            // Dressed as in the missions: friends plain, enemies in camouflage.
            let livery = match side {
                Side::Blue => STANDARD,
                Side::Red => AGGRESSOR,
            };
            server.add_pilot(MAX_PLAYERS as u8 + i, ai_name(i), side, jet, livery);
        }
        server
    }

    /// The server's tick.
    pub fn tick(&self) -> u32 {
        self.tick
    }

    /// The simulated world.
    pub fn world(&self) -> &CombatWorld {
        &self.world
    }

    /// The world, to move something in it by hand.
    pub fn world_mut(&mut self) -> &mut CombatWorld {
        &mut self.world
    }

    /// Counters since the start.
    pub fn stats(&self) -> ServerStats {
        self.stats
    }

    /// People connected.
    pub fn players(&self) -> usize {
        self.clients.len()
    }

    /// The score board.
    pub fn roster(&self) -> Vec<RosterEntry> {
        self.pilots
            .values()
            .map(|p| RosterEntry {
                player: p.player,
                name: p.name.clone(),
                side: p.side,
                aircraft: p.aircraft.unwrap_or(0) as u16,
                jet: p.jet,
                loadout: p.loadout,
                livery: p.livery.clone(),
                kills: p.kills,
                deaths: p.deaths,
                ping_ms: self.clients.get(&p.player).map_or(0, |c| {
                    (c.channel.stats().rtt_s * 1_000.0).min(1_023.0) as u16
                }),
            })
            .collect()
    }

    /// Runs one tick of 1/120 s. `now_s` is the time since the start.
    pub fn step(&mut self, now_s: f64) {
        self.now_s = now_s;
        self.receive();
        self.drop_silent();
        self.spawn_due();
        self.apply_commands();
        let events = self.world.step_tick(
            &ControlInputs::default(),
            &PlayerCombatCommands::default(),
            &self.ground,
            SIM_DT_S,
        );
        self.tick += 1;
        self.judge(&events);
        self.guard_starts();
        self.service_jets();
        self.clear_wrecks();
        self.run_round();
        if self.tick.is_multiple_of(SNAPSHOT_TICKS) {
            self.send_all();
        }
    }

    /// Says goodbye to everyone.
    pub fn close(&mut self) {
        let players: Vec<u8> = self.clients.keys().copied().collect();
        for p in players {
            self.remove(p, Refusal::Closing);
        }
    }
}
