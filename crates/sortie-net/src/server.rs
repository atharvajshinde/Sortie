//! The server: connections, the simulated world and the rules of the game.

use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasher, RandomState};
use std::net::SocketAddr;
use std::sync::Arc;

use glam::DVec3;
use sortie_core::rng::SplitMix64;
use sortie_core::ships::{Harm, Ship};
use sortie_sim::aircraft::{AircraftState, ControlInputs, START_FUEL_FRACTION};
use sortie_sim::clouds::Clouds;
use sortie_sim::combat::{CombatAircraft, CombatWorld, PlayerCombatCommands};
use sortie_sim::gear::Pavement;
use sortie_sim::remote::{Remote, RemotePilot};
use sortie_sim::solids::GroundCover;
use sortie_sim::stores::StoreKind;
use sortie_sim::{SIM_DT_S, frames};

use crate::airfield::{FirstMoments, Places, Service, Work};
use crate::channel::Channel;
use crate::cockpit::{Seat, SystemsRecord, with_panel};
use crate::command::{Command, hold_still, life_of, read_commands};
use crate::fleet::Fleet;
use crate::packet::{HEADER_BYTES, MAX_DATAGRAM, Packet, Refusal};
use crate::protocol::{
    Cause, ClientMessage, MAX_PLAYERS, MAX_ROSTER, MapInfo, Mode, PROTOCOL_VERSION, RosterEntry,
    STANDARD, ServerInfo, ServerMessage, Side, SpawnPlace, Start, clean,
};
use crate::snapshot::{BombRecord, MissileRecord, OwnerRecord, RemoteRecord, Snapshot};
use crate::transport::Transport;
use crate::wire::bits::{BitReader, BitWriter};
use crate::{SNAPSHOT_TICKS, TIMEOUT_S, random_u64};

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

    // --- connections ---

    fn receive(&mut self) {
        // More than this in one tick is a flood; the rest waits or is lost.
        for _ in 0..512 {
            let Some((from, data)) = self.net.receive() else {
                return;
            };
            match Packet::decode(&data) {
                Ok(p) => self.handle(from, p),
                Err(_) => self.stats.bad_packets += 1,
            }
        }
    }

    fn handle(&mut self, from: SocketAddr, packet: Packet) {
        match packet {
            Packet::Connected(h, body) => {
                let Some((&player, c)) = self
                    .clients
                    .iter_mut()
                    .find(|(_, c)| c.address == from && c.channel.tag() == h.tag)
                else {
                    return;
                };
                if !c.packets.take(1.0, self.now_s) || c.channel.receive(&h, self.now_s).is_none() {
                    return;
                }
                c.heard_s = self.now_s;
                let r = &mut BitReader::new(&body);
                let messages = match c.channel.read_messages(r) {
                    Ok(m) => m,
                    Err(_) => {
                        self.stats.bad_packets += 1;
                        return;
                    }
                };
                match read_commands(r) {
                    Ok(list) => {
                        if let Some((last, _)) = list.last() {
                            let limit = self.tick + MAX_LEAD_TICKS;
                            c.too_early = (*last > limit).then_some(*last);
                        }
                        for (tick, cmd) in list {
                            if tick >= self.tick && tick <= self.tick + MAX_LEAD_TICKS {
                                c.commands.insert(tick, cmd);
                            }
                            if tick <= self.tick + MAX_LEAD_TICKS {
                                c.newest = c.newest.max(tick);
                            }
                        }
                    }
                    Err(_) => self.stats.bad_packets += 1,
                }
                for m in messages {
                    match ClientMessage::decode(&m) {
                        Ok(m) => self.message(player, m),
                        Err(_) => self.stats.bad_packets += 1,
                    }
                }
            }
            Packet::Goodbye { tag, reason: _ } => {
                let player = self
                    .clients
                    .iter()
                    .find(|(_, c)| c.address == from && c.channel.tag() == tag)
                    .map(|(p, _)| *p);
                if let Some(p) = player {
                    self.remove(p, Refusal::Left);
                }
            }
            Packet::Query { stamp } => {
                if self.hello.take(1.0, self.now_s) {
                    let info = ServerInfo {
                        version: PROTOCOL_VERSION,
                        name: self.config.name.clone(),
                        theatre: self.config.map.theatre.clone(),
                        mode: self.config.map.mode,
                        players: self.clients.len() as u8,
                        places: self.config.places,
                        bots: self.config.bots,
                    };
                    self.reply(from, &Packet::Info { stamp, info });
                }
            }
            Packet::Request {
                version,
                client_salt,
            } => {
                if !self.hello.take(1.0, self.now_s) {
                    return;
                }
                if version != PROTOCOL_VERSION {
                    self.refuse(from, client_salt, Refusal::Version);
                    return;
                }
                let issued_s = self.now_s as u32;
                self.reply(
                    from,
                    &Packet::Challenge {
                        client_salt,
                        token: self.token(from, client_salt, issued_s),
                        issued_s,
                    },
                );
            }
            Packet::Response {
                client_salt,
                token,
                issued_s,
                content,
                name,
            } => {
                if self.hello.take(1.0, self.now_s) {
                    self.admit(from, client_salt, token, issued_s, content, &name);
                }
            }
            // Only servers send these.
            Packet::Info { .. }
            | Packet::Challenge { .. }
            | Packet::Accepted { .. }
            | Packet::Refused { .. } => {}
        }
    }

    fn token(&self, from: SocketAddr, client_salt: u64, issued_s: u32) -> u64 {
        self.secret.hash_one((from, client_salt, issued_s))
    }

    fn reply(&mut self, to: SocketAddr, packet: &Packet) {
        self.net.send(to, &packet.encode());
    }

    fn refuse(&mut self, to: SocketAddr, client_salt: u64, reason: Refusal) {
        self.reply(
            to,
            &Packet::Refused {
                client_salt,
                reason,
            },
        );
    }

    fn admit(
        &mut self,
        from: SocketAddr,
        client_salt: u64,
        token: u64,
        issued_s: u32,
        content: u64,
        name: &str,
    ) {
        let known = self
            .clients
            .iter()
            .find(|(_, c)| c.address == from && c.client_salt == client_salt)
            .map(|(p, c)| (*p, c.channel.tag()));
        if let Some((player, tag)) = known {
            // Our answer was lost.
            self.welcome(from, client_salt, tag, player);
            return;
        }
        let fresh = (self.now_s as u32).saturating_sub(issued_s) <= TOKEN_S;
        if !fresh || token != self.token(from, client_salt, issued_s) {
            self.refuse(from, client_salt, Refusal::Token);
            return;
        }
        if content != self.config.content {
            self.refuse(from, client_salt, Refusal::Content);
            return;
        }
        // The same program that lost its session and came back.
        let stale: Vec<u8> = self
            .clients
            .iter()
            .filter(|(_, c)| c.address == from)
            .map(|(p, _)| *p)
            .collect();
        for p in stale {
            self.remove(p, Refusal::Left);
        }
        let Some(player) = (0..self.config.places).find(|p| !self.clients.contains_key(p)) else {
            self.refuse(from, client_salt, Refusal::Full);
            return;
        };
        let tag = random_u64() as u32;
        self.clients.insert(
            player,
            Client {
                address: from,
                client_salt,
                channel: Channel::new(tag),
                ready: false,
                joined_s: self.now_s,
                heard_s: self.now_s,
                commands: BTreeMap::new(),
                seat: Seat::default(),
                systems_in: 0,
                told_of: None,
                last: Command::default(),
                starved: 0,
                newest: 0,
                too_early: None,
                done: None,
                urgency: HashMap::new(),
                hits: HashMap::new(),
                chat: Bucket::new(1.0, 5.0),
                packets: Bucket::new(130.0, 130.0),
                budget: Bucket::new(self.config.bytes_per_s, self.config.bytes_per_s / 4.0),
            },
        );
        let name = self.free_name(name, player);
        tracing::info!("{name} joined from {from}");
        let side = self.side_for(player);
        self.add_pilot(player, name, side, 0, STANDARD);
        self.welcome(from, client_salt, tag, player);
    }

    fn welcome(&mut self, to: SocketAddr, client_salt: u64, tag: u32, player: u8) {
        let packet = Packet::Accepted {
            client_salt,
            tag,
            player,
            tick: self.tick,
            map: self.config.map.clone(),
        };
        self.reply(to, &packet);
    }

    /// The wished name, cut to fit the score board and made unique.
    fn free_name(&self, wish: &str, player: u8) -> String {
        let short: String = clean(wish).chars().take(10).collect();
        let base = if short.is_empty() {
            format!("Pilot {}", player + 1)
        } else {
            short
        };
        if self.pilots.values().any(|p| p.name == base) {
            let cut: String = base.chars().take(8).collect();
            format!("{cut} {}", player + 1)
        } else {
            base
        }
    }

    fn side_for(&self, player: u8) -> Side {
        match self.config.map.mode {
            Mode::FreeForAll => Side::Blue,
            Mode::Duel => {
                let taken = self.pilots.values().any(|p| p.side == Side::Blue);
                if taken { Side::Red } else { Side::Blue }
            }
            Mode::Teams => {
                let people = |side| {
                    self.pilots
                        .values()
                        .filter(|p| p.side == side && p.player != player)
                        .filter(|p| usize::from(p.player) < MAX_PLAYERS)
                        .count()
                };
                if people(Side::Blue) <= people(Side::Red) {
                    Side::Blue
                } else {
                    Side::Red
                }
            }
        }
    }

    fn drop_silent(&mut self) {
        let now = self.now_s;
        let gone: Vec<(u8, Refusal)> = self
            .clients
            .iter()
            .filter_map(|(p, c)| {
                if c.channel.overflowed || (!c.ready && now - c.joined_s > LOADING_S) {
                    Some((*p, Refusal::Removed))
                } else if c.ready && now - c.heard_s > TIMEOUT_S {
                    Some((*p, Refusal::TimedOut))
                } else {
                    None
                }
            })
            .collect();
        for (p, reason) in gone {
            self.stats.timeouts += 1;
            self.remove(p, reason);
        }
    }

    fn remove(&mut self, player: u8, reason: Refusal) {
        let Some(c) = self.clients.remove(&player) else {
            return;
        };
        let bye = Packet::Goodbye {
            tag: c.channel.tag(),
            reason,
        };
        // It cannot be confirmed, so it is said three times.
        for _ in 0..3 {
            self.reply(c.address, &bye);
        }
        if let Some(p) = self.pilots.remove(&player) {
            tracing::info!("{} left: {}", p.name, reason.sentence());
            if let Some(id) = p.aircraft {
                // Leaving with a fresh hit counts for the shooter.
                if self.world.aircraft_by_id(id).is_some_and(|a| a.is_manned())
                    && let Some((killer, cause)) = self.credit(id)
                {
                    self.score_kill(killer, p.side, p.player);
                    let pos_ned_m = self
                        .world
                        .aircraft_by_id(id)
                        .map_or(DVec3::ZERO, |a| a.state.pos_ned_m);
                    self.tell_all(&ServerMessage::Kill {
                        victim: p.player,
                        killer: Some(killer),
                        cause,
                        pos_ned_m,
                    });
                }
                self.world.aircraft.retain(|a| a.id != id);
                self.alive.remove(&id);
            }
        }
        self.roster_changed = true;
    }

    fn message(&mut self, player: u8, m: ClientMessage) {
        match m {
            ClientMessage::Ready {
                jet,
                loadout,
                livery,
            } => {
                if self.clients.get(&player).is_some_and(|c| !c.ready) {
                    if !self.fleet.allows(jet, loadout) {
                        tracing::warn!(
                            "player {player} asked for invalid jet/loadout ({jet}, {loadout})"
                        );
                        self.remove(player, Refusal::Loadout);
                        return;
                    }
                    if let Some(c) = self.clients.get_mut(&player) {
                        c.ready = true;
                    }
                    if let Some(p) = self.pilots.get_mut(&player) {
                        p.jet = jet;
                        p.loadout = loadout;
                        p.livery = livery;
                        // The wait for a place on the runway begins now.
                        p.respawn_at_s = self.now_s;
                    }
                    self.roster_changed = true;
                    self.tell_of_ships(player);
                }
            }
            ClientMessage::Respawn => {
                let id = self.pilots.get(&player).and_then(|p| p.aircraft);
                if let Some(ac) = self.world.aircraft.iter_mut().find(|a| Some(a.id) == id)
                    && ac.is_alive()
                {
                    ac.damage.airframe_hp = 0.0;
                    ac.damage.destroyed = true;
                }
            }
            ClientMessage::Moves(m) => {
                let c = self.clients.get_mut(&player);
                if c.is_some_and(|c| !c.seat.hear(m)) {
                    tracing::warn!("player {player} moves far too many switches");
                    self.remove(player, Refusal::Removed);
                }
            }
            ClientMessage::Chat(text) => {
                let now = self.now_s;
                let allowed = self
                    .clients
                    .get_mut(&player)
                    .is_some_and(|c| c.chat.take(1.0, now));
                if allowed && !text.is_empty() {
                    self.tell_all(&ServerMessage::Chat {
                        from: Some(player),
                        text,
                    });
                }
            }
        }
    }

    fn tell_all(&mut self, m: &ServerMessage) {
        let data = m.encode();
        for c in self.clients.values_mut().filter(|c| c.ready) {
            c.channel.send(data.clone());
        }
    }

    fn tell(&mut self, player: u8, m: &ServerMessage) {
        if let Some(c) = self.clients.get_mut(&player).filter(|c| c.ready) {
            c.channel.send(m.encode());
        }
    }

    /// What a new player has to know about the ships.
    fn tell_of_ships(&mut self, player: u8) {
        let hurt = (0..=u8::MAX).zip(&self.ships_told);
        let hurt = hurt.filter(|(_, h)| **h != Harm::default());
        let news: Vec<_> = hurt
            .map(|(ship, h)| ServerMessage::Ship { ship, harm: *h })
            .collect();
        for m in &news {
            self.tell(player, m);
        }
    }

    /// Tells everybody about ships that were hit, or that are whole again.
    fn tell_ship_news(&mut self) {
        let mut news = Vec::new();
        let ships = (0..=u8::MAX).zip(&self.world.ships);
        for ((ship, s), told) in ships.zip(&mut self.ships_told) {
            let same = s.harm.sinking == told.sinking
                && s.harm.fire_m == told.fire_m
                // From the first hit on it may shoot, which everybody shows.
                && (s.harm.health < 1.0) == (told.health < 1.0)
                && (s.harm.health - told.health).abs() < SHIP_NEWS;
            if !same {
                *told = s.harm;
                news.push(ServerMessage::Ship { ship, harm: s.harm });
            }
        }
        for m in &news {
            self.tell_all(m);
        }
    }

    // --- flying ---

    fn add_pilot(&mut self, player: u8, name: String, side: Side, jet: u8, livery: &str) {
        self.pilots.insert(
            player,
            Pilot {
                player,
                name,
                side,
                jet,
                loadout: 0,
                livery: livery.to_owned(),
                aircraft: None,
                kills: 0,
                deaths: 0,
                respawn_at_s: self.now_s,
                from_runway: false,
                first_moments: None,
                shoots: false,
                service: Service::default(),
                serviced: 0,
            },
        );
        self.roster_changed = true;
    }

    fn spawn_due(&mut self) {
        if self.round_over_s.is_some() {
            return;
        }
        let due: Vec<u8> = self
            .pilots
            .values()
            .filter(|p| p.aircraft.is_none() && self.now_s >= p.respawn_at_s)
            .filter(|p| usize::from(p.player) >= MAX_PLAYERS || self.is_ready(p.player))
            .map(|p| p.player)
            .collect();
        for player in due {
            self.spawn(player);
        }
    }

    fn is_ready(&self, player: u8) -> bool {
        self.clients.get(&player).is_some_and(|c| c.ready)
    }

    fn spawn(&mut self, player: u8) {
        let Some((side, jet, loadout)) =
            self.pilots.get(&player).map(|p| (p.side, p.jet, p.loadout))
        else {
            return;
        };
        let human = usize::from(player) < MAX_PLAYERS;
        let place = if human && self.config.map.start == Start::Runway {
            match self.runway_place(side) {
                Some(p) => p,
                None if !self.waited_long(player) => return,
                None => self.air_place(side),
            }
        } else {
            self.air_place(side)
        };
        let on_runway = place.start == Start::Runway;
        let airframe = Arc::clone(self.fleet.get(jet));
        let mut state = place.aircraft(&airframe.spec);
        if !on_runway {
            state.agl_m = SPAWN_AGL_M;
        }
        let pos = state.pos_ned_m;
        let friendly = side == Side::Blue;
        let Some(pilot) = self.pilots.get_mut(&player) else {
            return;
        };
        let id = if human {
            let remote = Remote::Pilot(RemotePilot::default());
            self.world
                .spawn_remote(airframe, pilot.name.clone(), friendly, state, remote)
        } else {
            self.world
                .spawn_ai_in(airframe, pilot.name.clone(), friendly, state, pos)
        };
        if let Some(ac) = self.world.aircraft.iter_mut().find(|a| a.id == id) {
            ac.equip_loadout(usize::from(loadout));
            ac.safe = on_runway;
        }
        pilot.aircraft = Some(id);
        pilot.from_runway = on_runway;
        pilot.first_moments = on_runway.then(|| FirstMoments::new(pos, self.now_s));
        (pilot.service, pilot.serviced) = (Service::default(), 0);
        self.alive.insert(id, true);
        self.roster_changed = true;
        if let Some(c) = self.clients.get_mut(&player) {
            // Commands for the coming ticks stay: the client flies them too.
            c.done = None;
            c.seat = Seat::default();
            (c.systems_in, c.told_of) = (0, None);
            c.last = Command::default();
            c.starved = 0;
        }
        self.tell(
            player,
            &ServerMessage::Spawned {
                aircraft: id as u16,
                tick: self.tick,
                place,
            },
        );
    }

    fn waited_long(&self, player: u8) -> bool {
        let since_s = self.pilots.get(&player).map_or(0.0, |p| p.respawn_at_s);
        self.now_s - since_s > PLACE_WAIT_S
    }

    /// A free place on the runway for a new aircraft of this side.
    fn runway_place(&self, side: Side) -> Option<SpawnPlace> {
        let low = |p: DVec3| -p.z - (self.ground)(p.y, -p.x) < OVERHEAD_M;
        let jets: Vec<(DVec3, DVec3)> = self
            .world
            .aircraft
            .iter()
            .map(|a| (a.state.pos_ned_m, a.state.vel_ned_mps))
            .filter(|(p, _)| low(*p))
            .collect();
        let side = (self.config.map.mode != Mode::FreeForAll).then_some(side);
        let place = self.places.free(side, &jets)?;
        let [x, z] = place.ground_m;
        Some(SpawnPlace {
            pos_ned_m: frames::render_to_ned_pos(DVec3::new(x, (self.ground)(x, z), z)),
            heading_rad: place.heading_rad,
            speed_mps: 0.0,
            start: Start::Runway,
        })
    }

    /// Where a new aircraft of this side appears in the air.
    fn air_place(&mut self, side: Side) -> SpawnPlace {
        let (x, z, heading_rad) = self.spawn_place(side);
        let altitude_m = (self.ground)(x, z) + SPAWN_AGL_M;
        SpawnPlace {
            pos_ned_m: frames::render_to_ned_pos(DVec3::new(x, altitude_m, z)),
            heading_rad,
            speed_mps: SPAWN_MPS,
            start: Start::Air,
        }
    }

    /// Ends the protection of jets that have left their place on the runway.
    fn guard_starts(&mut self) {
        for p in self.pilots.values_mut() {
            let (Some(id), Some(first)) = (p.aircraft, p.first_moments) else {
                continue;
            };
            let others = self.world.aircraft.iter().filter(|a| a.id != id);
            let near = others.map(|a| a.state.pos_ned_m);
            let ac = self.world.aircraft_by_id(id);
            if ac.is_some_and(|a| first.go_on(a, p.shoots, near, self.now_s)) {
                continue;
            }
            p.first_moments = None;
            if let Some(ac) = self.world.aircraft.iter_mut().find(|a| a.id == id) {
                ac.safe = false;
            }
        }
    }

    /// Lets the ground crews work on the jets that have come back.
    fn service_jets(&mut self) {
        let mut done = Vec::new();
        for p in self.pilots.values_mut() {
            if usize::from(p.player) >= MAX_PLAYERS {
                continue;
            }
            let Some(ac) = self
                .world
                .aircraft
                .iter_mut()
                .find(|a| Some(a.id) == p.aircraft)
            else {
                continue;
            };
            let fields = &self.world.pavements;
            let work = p.service.step(ac, fields, START_FUEL_FRACTION, self.now_s);
            p.serviced = match work {
                Work::UnderWay(part) => part,
                Work::None | Work::Done => 0,
            };
            if work == Work::Done {
                ac.refit(usize::from(p.loadout), START_FUEL_FRACTION);
                // Old hits no longer explain a later loss.
                self.blame.remove(&ac.id);
                done.push(p.player);
                tracing::info!("{} is filled, armed and repaired", p.name);
            }
        }
        for player in done {
            self.tell(player, &ServerMessage::Serviced);
        }
    }

    /// A place for a new aircraft and its heading towards the fight: the one
    /// of several tries that is farthest from every enemy.
    fn spawn_place(&mut self, side: Side) -> (f64, f64, f64) {
        let (ax, az) = self.config.arena;
        let mode = self.config.map.mode;
        let mut best = (ax, az, 0.0);
        let mut best_far = -1.0;
        for _ in 0..12 {
            // Teams and duels start from west and east.
            let (from, spread, radius) = match (mode, side) {
                (Mode::FreeForAll, _) => (0.0, std::f64::consts::PI, 7_000.0),
                (Mode::Teams, Side::Blue) => (-std::f64::consts::FRAC_PI_2, 0.4, 7_000.0),
                (Mode::Teams, Side::Red) => (std::f64::consts::FRAC_PI_2, 0.4, 7_000.0),
                (Mode::Duel, Side::Blue) => (-std::f64::consts::FRAC_PI_2, 0.0, 4_500.0),
                (Mode::Duel, Side::Red) => (std::f64::consts::FRAC_PI_2, 0.0, 4_500.0),
            };
            let bearing = from + self.rng.range_f64(-1.0, 1.0) * spread;
            let r = radius
                * if spread > 0.0 {
                    self.rng.range_f64(0.8, 1.2)
                } else {
                    1.0
                };
            let (x, z) = (ax + r * bearing.sin(), az - r * bearing.cos());
            let far = self
                .world
                .aircraft
                .iter()
                .filter(|a| a.is_alive())
                .filter(|a| mode == Mode::FreeForAll || a.friendly != (side == Side::Blue))
                .map(|a| {
                    let p = a.state.render_pos_m();
                    (p.x - x).hypot(p.z - z)
                })
                .fold(f64::INFINITY, f64::min);
            if far > best_far {
                best_far = far;
                best = (x, z, (ax - x).atan2(z - az));
            }
        }
        best
    }

    fn apply_commands(&mut self) {
        for (player, c) in &mut self.clients {
            let Some(pilot) = self.pilots.get_mut(player) else {
                continue;
            };
            let Some(id) = pilot.aircraft else {
                continue;
            };
            // What came for earlier ticks is of no use any more.
            c.commands = c.commands.split_off(&self.tick);
            let Some(ac) = self.world.aircraft.iter_mut().find(|a| a.id == id) else {
                continue;
            };
            let fresh = c.commands.remove(&self.tick);
            if let Some(cmd) = fresh {
                c.last = cmd;
                c.starved = 0;
                self.stats.commands_on_time += 1;
            } else {
                c.starved += 1;
                self.stats.commands_missing += 1;
            }
            let cmd = if pilot.from_runway {
                c.last.on_runway(id)
            } else {
                c.last
            };
            c.seat.step(self.tick, life_of(id));
            c.seat.aims.put(&mut ac.state);
            let mut inputs = with_panel(cmd.inputs(), &c.seat.panel);
            let mut gun = cmd.gun();
            if c.starved > REPEAT_TICKS {
                if ac.state.gear.weight_on_wheels {
                    inputs = with_panel(hold_still(), &c.seat.panel);
                } else {
                    level_out(&ac.state, &mut inputs);
                }
                gun = false;
            }
            // Each press is carried out once, however often it was sent.
            let step = |done: &mut u8, asked: u8| {
                let diff = asked.wrapping_sub(*done) & 0x0f;
                let due = (1..=7).contains(&diff);
                if due {
                    *done = (*done + 1) & 0x0f;
                }
                due
            };
            let done = c
                .done
                .get_or_insert([cmd.missiles, cmd.aim120s, cmd.bombs, cmd.flares]);
            let missile = fresh.is_some() && step(&mut done[0], cmd.missiles);
            let want_aim120 = fresh.is_some() && step(&mut done[1], cmd.aim120s);
            let want_bomb = fresh.is_some() && step(&mut done[2], cmd.bombs);
            let flare = fresh.is_some() && step(&mut done[3], cmd.flares);
            let next_slot = |kind: StoreKind| {
                ac.stores
                    .slots()
                    .iter()
                    .find(|s| s.loaded && s.kind == kind)
                    .map(|s| s.pos_body_m)
            };
            let fire_aim120 = want_aim120.then(|| next_slot(StoreKind::Aim120c)).flatten();
            let drop_bomb = want_bomb.then(|| next_slot(StoreKind::Mk82)).flatten();
            pilot.shoots = missile
                || (cmd.master_arm() && (gun || fire_aim120.is_some() || drop_bomb.is_some()));
            ac.remote = Remote::Pilot(RemotePilot {
                inputs,
                cmds: PlayerCombatCommands {
                    master_arm: cmd.master_arm(),
                    fire_gun: gun,
                    fire_missile: missile,
                    fire_aim120,
                    deploy_flare: flare,
                    drop_bomb,
                    locked_target_id: Some(u32::from(cmd.lock)).filter(|id| *id != 0),
                },
                view_lag_ticks: cmd.view_lag_ticks(),
            });
        }
    }

    // --- rules ---

    fn pilot_of(&self, aircraft: u32) -> Option<u8> {
        self.pilots
            .values()
            .find(|p| p.aircraft == Some(aircraft))
            .map(|p| p.player)
    }

    /// Who gets the credit if this aircraft is lost now.
    fn credit(&self, aircraft: u32) -> Option<(u8, Cause)> {
        let (shooter, at_s, cause) = self.blame.get(&aircraft).copied()?;
        if self.now_s - at_s > CREDIT_S || shooter == aircraft {
            return None;
        }
        Some((self.pilot_of(shooter)?, cause))
    }

    fn score_kill(&mut self, killer: u8, victim_side: Side, victim: u8) {
        let mode = self.config.map.mode;
        if let Some(k) = self.pilots.get_mut(&killer)
            && killer != victim
            && (mode == Mode::FreeForAll || k.side != victim_side)
        {
            k.kills = k.kills.saturating_add(1);
        }
    }

    fn judge(&mut self, events: &sortie_sim::combat::CombatTickEvents) {
        for a in self.world.aircraft.iter().filter(|a| a.gun.firing_now) {
            self.fired.insert(a.id, self.tick);
        }
        self.fired.retain(|_, t| *t + 4 > self.tick);
        for h in &events.gun_hits {
            self.blame
                .insert(h.target_id, (h.shooter_id, self.now_s, Cause::Gun));
            if let Some(p) = self.pilot_of(h.shooter_id)
                && let Some(c) = self.clients.get_mut(&p)
            {
                let e = c.hits.entry(h.target_id).or_insert((0, h.pos_ned_m));
                e.0 = e.0.saturating_add(1);
                e.1 = h.pos_ned_m;
            }
        }
        for d in &events.missile_detonations {
            if let Some((target, _)) = d.hit_target {
                self.blame
                    .insert(target, (d.shooter_id, self.now_s, Cause::Missile));
            }
            self.tell_all(&ServerMessage::Burst {
                pos_ned_m: d.pos_ned_m,
                bomb: false,
            });
        }
        for b in &events.bomb_results {
            if b.impact.armed {
                self.tell_all(&ServerMessage::Burst {
                    pos_ned_m: b.impact.pos_ned_m,
                    bomb: true,
                });
            }
        }
        for &(shooter_id, target_id, pos_ned_m) in &events.bomb_hits {
            self.blame
                .insert(target_id, (shooter_id, self.now_s, Cause::Bomb));
            if shooter_id != target_id
                && let Some(p) = self.pilot_of(shooter_id)
                && let Some(c) = self.clients.get_mut(&p)
            {
                let e = c.hits.entry(target_id).or_insert((0, pos_ned_m));
                e.0 = e.0.saturating_add(1);
                e.1 = pos_ned_m;
            }
        }
        let newest_flares: Vec<u16> = self
            .world
            .flares
            .iter()
            .filter(|f| f.age_s < 1.5 * SIM_DT_S)
            .map(|f| f.owner_id as u16)
            .collect();
        for aircraft in newest_flares {
            self.tell_all(&ServerMessage::Flare { aircraft });
        }

        let lost: Vec<(u32, DVec3)> = self
            .world
            .aircraft
            .iter()
            .filter(|a| !a.is_manned() && self.alive.get(&a.id) == Some(&true))
            .map(|a| (a.id, a.state.pos_ned_m))
            .collect();
        for (id, pos_ned_m) in lost {
            self.alive.insert(id, false);
            let Some(victim) = self.pilot_of(id) else {
                continue;
            };
            let (killer, cause) = match self.credit(id) {
                Some((k, cause)) => (Some(k), cause),
                None => (None, Cause::Crash),
            };
            let mut side = Side::Blue;
            if let Some(p) = self.pilots.get_mut(&victim) {
                p.deaths = p.deaths.saturating_add(1);
                p.respawn_at_s = self.now_s + RESPAWN_S;
                side = p.side;
            }
            if let Some(k) = killer {
                self.score_kill(k, side, victim);
            }
            self.tell_all(&ServerMessage::Kill {
                victim,
                killer,
                cause,
                pos_ned_m,
            });
            self.roster_changed = true;
        }
    }

    /// Takes a wreck away when its pilot is due for a new aircraft.
    fn clear_wrecks(&mut self) {
        for p in self.pilots.values_mut() {
            let Some(id) = p.aircraft else { continue };
            if self.alive.get(&id) == Some(&false) && self.now_s >= p.respawn_at_s {
                p.aircraft = None;
                self.world.aircraft.retain(|a| a.id != id);
                self.alive.remove(&id);
                self.blame.remove(&id);
                self.roster_changed = true;
            }
        }
    }

    fn run_round(&mut self) {
        if let Some(over_s) = self.round_over_s {
            if self.now_s - over_s < BREAK_S {
                return;
            }
            self.round_over_s = None;
            self.world.aircraft.clear();
            self.world.projectiles.clear();
            self.world.missiles.clear();
            self.world.bombs.clear();
            self.world.flares.clear();
            self.world.chaff.clear();
            self.world.renew_ships();
            self.alive.clear();
            self.blame.clear();
            for p in self.pilots.values_mut() {
                (p.kills, p.deaths, p.aircraft) = (0, 0, None);
                p.respawn_at_s = self.now_s;
            }
            self.roster_changed = true;
            self.tell_all(&ServerMessage::Round {
                running: true,
                winner: None,
            });
            return;
        }
        let limit = self.config.map.score_limit;
        if limit == 0 {
            return;
        }
        let winner = if self.config.map.mode == Mode::Teams {
            [(Side::Blue, 0), (Side::Red, 1)]
                .into_iter()
                .find(|(side, _)| {
                    let kills = self.pilots.values().filter(|p| p.side == *side);
                    kills.map(|p| u32::from(p.kills)).sum::<u32>() >= u32::from(limit)
                })
                .map(|(_, i)| i)
        } else {
            self.pilots
                .values()
                .find(|p| p.kills >= limit)
                .map(|p| p.player)
        };
        if winner.is_some() {
            self.round_over_s = Some(self.now_s);
            self.tell_all(&ServerMessage::Round {
                running: false,
                winner,
            });
        }
    }

    // --- sending ---

    fn send_all(&mut self) {
        self.tell_ship_news();
        let hits: Vec<(u8, ServerMessage)> = self
            .clients
            .iter_mut()
            .flat_map(|(p, c)| {
                c.hits.drain().map(|(target, (rounds, pos_ned_m))| {
                    let m = ServerMessage::Hit {
                        target: target as u16,
                        rounds,
                        pos_ned_m,
                    };
                    (*p, m)
                })
            })
            .collect();
        for (p, m) in hits {
            self.tell(p, &m);
        }
        // Round trips change all the time, so the board also goes out by the clock.
        if self.roster_changed || self.now_s - self.roster_sent_s > 3.0 {
            self.roster_changed = false;
            self.roster_sent_s = self.now_s;
            let m = ServerMessage::Roster(self.roster());
            self.tell_all(&m);
        }

        let records: Vec<(u32, RemoteRecord)> = self
            .world
            .aircraft
            .iter()
            .map(|a| (a.id, RemoteRecord::of(a, self.fired.contains_key(&a.id))))
            .collect();
        let missiles: Vec<MissileRecord> =
            self.world.missiles.iter().map(MissileRecord::of).collect();
        let bombs: Vec<BombRecord> = self.world.bombs.iter().map(BombRecord::of).collect();
        for (player, c) in &mut self.clients {
            let own_id = self.pilots.get(player).and_then(|p| p.aircraft);
            let own = own_id.and_then(|id| self.world.aircraft_by_id(id));
            let serviced = self.pilots.get(player).map_or(0, |p| p.serviced);
            let own_record = own
                .filter(|_| c.ready)
                .map(|a| OwnerRecord::of(a).with_service(serviced));
            // Its systems now and then, and at once when something breaks.
            let harm = own.map(harm_of);
            let due = c.systems_in == 0 || harm != c.told_of;
            let systems = own
                .filter(|_| c.ready && due)
                .map(|a| SystemsRecord::of(&a.state));
            if systems.is_some() {
                (c.systems_in, c.told_of) = (SYSTEMS_EVERY, harm);
            }
            c.systems_in = c.systems_in.saturating_sub(1);
            let mut w = BitWriter::new();
            let room = MAX_DATAGRAM - HEADER_BYTES;
            // Messages may take what the own aircraft does not need.
            let own_bits = own_record.map_or(0, |o| o.bits())
                + systems.as_ref().map_or(0, SystemsRecord::bits);
            let fixed = (Snapshot::FIXED_BITS + own_bits).div_ceil(8) + 1;
            let header = c.channel.begin(self.now_s, room - fixed, &mut w);
            let mut left = room * 8 - w.bit_len() - fixed * 8;
            // A client still loading gets only messages and the clock.
            let mut snap = Snapshot {
                tick: self.tick,
                lead: match c.too_early.unwrap_or(c.newest) {
                    // Nothing has come yet, so nothing is known.
                    0 => 0,
                    t => (i64::from(t) - i64::from(self.tick)).clamp(-3_000, 3_000) as i16,
                },
                ..Snapshot::default()
            };
            if c.ready {
                (snap.own, snap.systems) = (own_record, systems);
                let near_first = own.map_or(DVec3::ZERO, |a| a.state.pos_ned_m);
                let mut near = missiles.clone();
                near.sort_by(|a, b| {
                    let d = |m: &MissileRecord| (m.pos_ned_m - near_first).length_squared();
                    d(a).total_cmp(&d(b))
                });
                near.truncate((left / 2 / MissileRecord::BITS).min(Snapshot::MAX_MISSILES));
                left -= near.len() * MissileRecord::BITS;
                snap.missiles = near;
                let mut near_bombs = bombs.clone();
                near_bombs.sort_by(|a, b| {
                    let d = |m: &BombRecord| (m.pos_ned_m - near_first).length_squared();
                    d(a).total_cmp(&d(b))
                });
                near_bombs.truncate((left / 3 / BombRecord::BITS).min(Snapshot::MAX_BOMBS));
                left -= near_bombs.len() * BombRecord::BITS;
                snap.bombs = near_bombs;
                snap.others = choose(&records, own_id, near_first, &mut c.urgency, left);
            }
            snap.write(&mut w);
            let packet = Packet::Connected(header, w.finish()).encode();
            debug_assert!(packet.len() <= MAX_DATAGRAM);
            // A client over its share misses a snapshot, not a message: those
            // are sent again.
            if c.budget.take(packet.len() as f64 + 28.0, self.now_s) {
                self.net.send(c.address, &packet);
            }
        }
    }
}

/// Snapshots from one word about the systems to the next: twice a second.
const SYSTEMS_EVERY: u32 = 15;

/// What a pilot has to know at once: broken parts, engines and flames.
fn harm_of(ac: &CombatAircraft) -> [u64; 3] {
    let health = |side| (ac.state.engine_on(side).health * 200.0).round() as u64;
    let burns = u64::from(ac.damage.on_fire);
    [
        ac.state.systems.faults.bits(),
        health(0) << 16 | health(1),
        burns,
    ]
}

/// Picks the aircraft to describe in this snapshot. Each one waits at a rate
/// that depends on its distance, and those that waited longest go first.
fn choose(
    records: &[(u32, RemoteRecord)],
    own: Option<u32>,
    from: DVec3,
    urgency: &mut HashMap<u32, f64>,
    bits: usize,
) -> Vec<RemoteRecord> {
    let mut due = Vec::new();
    for (id, r) in records {
        if Some(*id) == own {
            continue;
        }
        let rate = match (r.pos_ned_m - from).length() {
            d if d < 10_000.0 => 1.0,
            d if d < 25_000.0 => 0.5,
            _ => 0.25,
        };
        // New aircraft go at once.
        let u = urgency.entry(*id).or_insert(1.0);
        *u += rate;
        if *u >= 0.999 {
            due.push((*u, *id, *r));
        }
    }
    urgency.retain(|id, _| records.iter().any(|(r, _)| r == id));
    due.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    due.truncate((bits / RemoteRecord::BITS).min(Snapshot::MAX_OTHERS));
    due.into_iter()
        .map(|(_, id, r)| {
            urgency.insert(id, 0.0);
            r
        })
        .collect()
}

/// Holds an aircraft level while its pilot cannot be heard.
fn level_out(s: &AircraftState, inputs: &mut ControlInputs) {
    let (_, pitch, roll) = s.euler_rad();
    inputs.roll = (-roll * 1.2).clamp(-0.5, 0.5);
    inputs.pitch = ((0.04 - pitch) * 2.0).clamp(-0.3, 0.5);
    inputs.yaw = 0.0;
    inputs.throttle = 0.75;
    inputs.airbrake = 0.0;
}
