//! The client: joins a server, flies its own aircraft ahead of it and shows
//! everybody else from what arrives.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::Arc;

use glam::{DQuat, DVec3};
use sortie_core::rng::SplitMix64;
use sortie_core::ships::Harm;
use sortie_sim::aircraft::{AircraftState, ControlInputs, START_FUEL_FRACTION};
use sortie_sim::bombs::Bomb;
use sortie_sim::combat::{
    ActiveExplosion, CombatTickEvents, CombatWorld, ExplosionKind, PLAYER_ID, SHIP_BLAST_M,
};
use sortie_sim::combat::{CombatAircraft, PlayerCombatCommands};
use sortie_sim::damage::{DamageState, ExplosionEvent};
use sortie_sim::missile::{ActiveMissile, Flare};
use sortie_sim::radar_missile::RadarGuide;
use sortie_sim::remote::{Puppet, Remote};
use sortie_sim::ship_defence::ship_of;
use sortie_sim::stores::StoreKind;
use sortie_sim::systems::Panel;
use sortie_sim::{SIM_DT_S, frames};

use crate::channel::{Channel, LinkStats};
use crate::cockpit::{Aims, SystemsRecord, Told, with_panel};
use crate::command::{Command, MAX_VIEW_LAG_TICKS, TICKS_PER_PACKET, life_of, write_commands};
use crate::fleet::Fleet;
use crate::interp::Track;
use crate::packet::{HEADER_BYTES, MAX_DATAGRAM, Packet, Refusal};
use crate::protocol::{
    ClientMessage, MapInfo, Mode, PROTOCOL_VERSION, RosterEntry, STANDARD, ServerMessage,
    SpawnPlace, Start,
};
use crate::snapshot::{BombRecord, MissileRecord, OwnerRecord, Snapshot};
use crate::transport::Transport;
use crate::wire::bits::{BitReader, BitWriter};
use crate::{SNAPSHOT_TICKS, TIMEOUT_S, random_u64};

/// Seconds between two tries of a handshake step.
const RETRY_S: f64 = 0.25;
/// Seconds after which joining is given up.
const GIVE_UP_S: f64 = 5.0;
/// Own flight remembered for corrections, ticks (1.5 s).
const PAST_TICKS: usize = 180;
/// Entity numbers of other aircraft start here in the local world, so that
/// none is taken for the player.
const REMOTE_BASE: u32 = 1_000;
/// Corrections of the own aircraft fade in this time, seconds.
const FADE_S: f64 = 0.1;
/// Larger corrections are shown at once, metres.
const SNAP_M: f64 = 20.0;
/// Aircraft within this distance count for the statistics, metres.
const NEAR_M: f64 = 10_000.0;
/// Commands should reach the server this early, ticks.
const SPARE_TICKS: f64 = 3.0;

/// How far the connection has come.
#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    /// Waiting for an answer.
    Joining,
    /// Accepted: load this map, then call [`Client::loaded`].
    Loading(MapInfo),
    /// In the game.
    Playing,
    /// Over.
    Ended(Refusal),
}

/// Something to show or to play a sound for.
#[derive(Debug, Clone, PartialEq)]
pub enum News {
    /// The player has a new aircraft.
    Spawned,
    /// The player's shells struck.
    Hit(u8),
    /// An aircraft was lost.
    Kill {
        /// Who lost it.
        victim: String,
        /// Who gets the credit.
        killer: Option<String>,
        /// The player lost it.
        victim_is_me: bool,
        /// The player gets the credit.
        killer_is_me: bool,
    },
    /// A chat line and its writer.
    Chat(Option<String>, String),
    /// A round ended; who won.
    RoundOver(Option<String>),
    /// A new round starts.
    RoundStart,
    /// The ground crew has filled, armed and repaired the player's aircraft.
    Serviced,
}

/// Counters for the network display and for tests.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ClientStats {
    /// Snapshots received.
    pub snapshots: u64,
    /// Snapshots that corrected the own flight.
    pub corrections: u64,
    /// Times the server's word about the own systems was another one.
    pub system_corrections: u32,
    /// Aircraft shown within 10 km, summed over ticks. Those farther away
    /// are sent less often, and a guess there cannot be seen.
    pub shown: u64,
    /// Of those, how many had to be guessed.
    pub guessed: u64,
    /// Newest shift between own flight and server, metres.
    pub last_shift_m: f64,
}

#[derive(Debug, Clone, Copy)]
enum Step {
    Request,
    Response { token: u64, issued_s: u32 },
}

/// One tick of the own flight.
#[derive(Debug, Clone, Copy)]
struct Past {
    tick: u32,
    /// State before the command.
    state: Option<AircraftState>,
    command: Command,
    /// The cockpit in that tick, and what the autopilot flew to.
    panel: Panel,
    aims: Aims,
    /// Speed the cannon's recoil added in this tick, NED m/s.
    kick: DVec3,
}

/// Works out the server's clock from when snapshots arrive.
#[derive(Debug, Clone, Default)]
struct ViewClock {
    /// Server tick minus local tick of recent snapshots.
    offsets: VecDeque<f64>,
    /// Where other aircraft are shown, server ticks.
    view: Option<f64>,
    delay: f64,
}

impl ViewClock {
    fn arrived(&mut self, server_tick: u32, local_tick: f64) {
        if self.offsets.len() == 90 {
            self.offsets.pop_front();
        }
        self.offsets.push_back(f64::from(server_tick) - local_tick);
    }

    /// Moves the view on by one local tick.
    fn advance(&mut self, local_tick: f64) -> Option<f64> {
        let best = self
            .offsets
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
        if !best.is_finite() {
            return None;
        }
        let n = self.offsets.len() as f64;
        let mean = self.offsets.iter().map(|o| best - o).sum::<f64>() / n;
        let var = self
            .offsets
            .iter()
            .map(|o| (best - o - mean).powi(2))
            .sum::<f64>()
            / n;
        // Room for one lost snapshot and the usual jitter.
        let want = (2.5 * f64::from(SNAPSHOT_TICKS) + mean + 2.0 * var.sqrt()).clamp(8.0, 36.0);
        self.delay += (want - self.delay) * 0.01;
        let target = local_tick + best - self.delay;
        let view = match self.view {
            Some(v) if (target - v).abs() < 60.0 => {
                // Up to 5% fast or slow, so nothing jumps.
                v + 1.0 + ((target - v - 1.0) * 0.05).clamp(-0.05, 0.05)
            }
            _ => {
                self.delay = want;
                local_tick + best - want
            }
        };
        self.view = Some(view);
        self.view
    }
}

/// A connection to a server.
pub struct Client<T> {
    net: T,
    server: SocketAddr,
    name: String,
    content: u64,
    patience_s: f64,
    phase: Phase,
    salt: u64,
    step: Step,
    started_s: f64,
    tried_s: f64,
    heard_s: f64,
    now_s: f64,
    channel: Channel,
    /// Own player number.
    player: u8,
    map: Option<MapInfo>,
    /// The kinds of jet, once everything is loaded.
    fleet: Option<Fleet>,
    roster: Vec<RosterEntry>,
    /// Livery of the own jet.
    livery: String,
    /// Loadout index of the own jet.
    loadout: u8,
    /// Tick the next command is for.
    tick: u32,
    started: bool,
    /// Ticks run here, for the clock of the view.
    local_ticks: u64,
    sent_tick: u32,
    counts: [u8; 4],
    past: VecDeque<Past>,
    leads: VecDeque<i16>,
    /// Leads are ignored until this local tick.
    deaf_until: u64,
    own: Option<u16>,
    /// The own aircraft began on the runway.
    from_runway: bool,
    /// How the newest aircraft began, until it has been asked for.
    new_jet: Option<Start>,
    /// Progress of the ground crew, in fifteenths.
    service: u8,
    pending_spawn: Option<(u16, u32, SpawnPlace)>,
    newest_own: Option<(u32, OwnerRecord)>,
    newest_systems: Option<(u32, SystemsRecord)>,
    /// What the server knows of the cockpit.
    told: Told,
    applied_own: u32,
    tracks: HashMap<u16, Track>,
    missiles: Vec<(u32, MissileRecord)>,
    bombs: Vec<(u32, BombRecord)>,
    clock: ViewClock,
    fade: (DVec3, DQuat),
    flares: Vec<u16>,
    bursts: Vec<(DVec3, f64, ExplosionKind)>,
    /// Ships that are not whole, by their place in the map's list.
    ships: BTreeMap<u8, Harm>,
    news: VecDeque<News>,
    rng: SplitMix64,
    stats: ClientStats,
}

impl<T> std::fmt::Debug for Client<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("server", &self.server)
            .field("phase", &self.phase)
            .field("tick", &self.tick)
            .finish_non_exhaustive()
    }
}

impl<T: Transport> Client<T> {
    /// Starts to join a server. `content` is the hash of the own data files.
    pub fn join(net: T, server: SocketAddr, name: &str, content: u64, now_s: f64) -> Self {
        Self {
            net,
            server,
            name: name.to_owned(),
            content,
            patience_s: GIVE_UP_S,
            phase: Phase::Joining,
            salt: random_u64(),
            step: Step::Request,
            started_s: now_s,
            tried_s: f64::NEG_INFINITY,
            heard_s: now_s,
            now_s,
            channel: Channel::new(0),
            player: 0,
            map: None,
            fleet: None,
            roster: Vec::new(),
            livery: STANDARD.to_owned(),
            loadout: 0,
            tick: 0,
            started: false,
            local_ticks: 0,
            sent_tick: 0,
            counts: [0; 4],
            past: VecDeque::new(),
            leads: VecDeque::new(),
            deaf_until: 0,
            own: None,
            from_runway: false,
            new_jet: None,
            service: 0,
            pending_spawn: None,
            newest_own: None,
            newest_systems: None,
            told: Told::default(),
            applied_own: 0,
            tracks: HashMap::new(),
            missiles: Vec::new(),
            bombs: Vec::new(),
            clock: ViewClock::default(),
            fade: (DVec3::ZERO, DQuat::IDENTITY),
            flares: Vec::new(),
            bursts: Vec::new(),
            ships: BTreeMap::new(),
            news: VecDeque::new(),
            rng: SplitMix64::new(1),
            stats: ClientStats::default(),
        }
    }

    /// Keeps knocking for this long, seconds: a server that has just been
    /// started has to load its map first.
    pub fn with_patience(mut self, seconds: f64) -> Self {
        self.patience_s = seconds;
        self
    }

    /// How far the connection has come.
    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    /// Everybody in the game.
    pub fn roster(&self) -> &[RosterEntry] {
        &self.roster
    }

    /// Own player number.
    pub fn player(&self) -> u8 {
        self.player
    }

    /// Map and rules, once known.
    pub fn map(&self) -> Option<&MapInfo> {
        self.map.as_ref()
    }

    /// Round trip and loss.
    pub fn link(&self) -> LinkStats {
        self.channel.stats()
    }

    /// Counters.
    pub fn stats(&self) -> ClientStats {
        self.stats
    }

    /// Seconds since anything was heard from the server.
    pub fn silent_s(&self) -> f64 {
        self.now_s - self.heard_s
    }

    /// Server tick at which other aircraft are shown.
    pub fn view_tick(&self) -> Option<f64> {
        self.clock.view
    }

    /// True while the player has an aircraft.
    pub fn flying(&self) -> bool {
        self.own.is_some()
    }

    /// How the player's aircraft began, once after each new one.
    pub fn take_new_jet(&mut self) -> Option<Start> {
        self.new_jet.take()
    }

    /// How far the ground crew has come with the player's aircraft, 0 to 1;
    /// `None` while it does not work.
    pub fn service(&self) -> Option<f64> {
        (self.service > 0).then(|| f64::from(self.service) / 15.0)
    }

    /// Tick at whose beginning the player's aircraft is where the world has it
    /// now, on the server's clock.
    pub fn tick(&self) -> u32 {
        self.tick
    }

    /// Entity of the player's aircraft on the server.
    pub fn own_id(&self) -> Option<u16> {
        self.own
    }

    /// The next thing to tell the player.
    pub fn next_news(&mut self) -> Option<News> {
        self.news.pop_front()
    }

    /// How fast to run the simulation compared with real time. It stays
    /// within 2% of 1 and keeps the commands arriving just in time.
    pub fn time_scale(&self) -> f64 {
        let Some(least) = self.least_lead() else {
            return 1.0;
        };
        1.0 + ((SPARE_TICKS - least) * 0.004).clamp(-0.02, 0.02)
    }

    /// The lead nearly all recent commands had. The very worst may be late.
    fn least_lead(&self) -> Option<f64> {
        let mut leads: Vec<i16> = self.leads.iter().copied().collect();
        leads.sort_unstable();
        leads.get(leads.len() / 20).map(|l| f64::from(*l))
    }

    /// After a jump of the own clock, answers to older commands are still on
    /// their way. They must not cause another jump.
    fn go_deaf(&mut self) {
        let link = self.channel.stats();
        let round = (link.rtt_s + 4.0 * link.rtt_var_s) / SIM_DT_S;
        self.leads.clear();
        self.deaf_until = self.local_ticks + round.ceil() as u64 + 12;
    }

    /// Chooses the livery that the others see. Call before [`Client::loaded`].
    pub fn wear(&mut self, livery: &str) {
        livery.clone_into(&mut self.livery);
    }

    /// Chooses the loadout index to ask the server for. Call before [`Client::loaded`].
    pub fn carry(&mut self, loadout: u8) {
        self.loadout = loadout;
    }

    /// The other pilots' aircraft by their number in the world that this
    /// client fills, with the kind of jet and the livery, which may be one
    /// that this copy does not know.
    pub fn liveries(&self) -> impl Iterator<Item = (u32, u8, &str)> {
        self.roster
            .iter()
            .filter(|e| e.aircraft != 0 && e.player != self.player)
            .map(|e| (REMOTE_BASE + u32::from(e.aircraft), e.jet, &*e.livery))
    }

    /// The map is loaded; ask for an aircraft. `world` gets the wind of the
    /// game; its airfields are the caller's to set. Loading may have taken
    /// longer than the time-out, so the silence is counted from `now_s`.
    pub fn loaded(&mut self, world: &mut CombatWorld, fleet: impl Into<Fleet>, now_s: f64) {
        let fleet = fleet.into();
        let Some(jet) = fleet.place_of(&world.airframe.spec.id) else {
            self.leave();
            self.phase = Phase::Ended(Refusal::Loadout);
            return;
        };
        self.fleet = Some(fleet);
        if let Some(m) = &self.map {
            world.wind = m.air();
        }
        if matches!(self.phase, Phase::Loading(_)) {
            self.phase = Phase::Playing;
            (self.now_s, self.heard_s) = (now_s, now_s);
            let livery = self.livery.clone();
            self.channel.send(
                ClientMessage::Ready {
                    jet,
                    loadout: self.loadout,
                    livery,
                }
                .encode(),
            );
        }
    }

    /// Gives up the aircraft for a new one.
    pub fn respawn(&mut self) {
        self.channel.send(ClientMessage::Respawn.encode());
    }

    /// Sends a chat line.
    pub fn say(&mut self, text: &str) {
        self.channel
            .send(ClientMessage::Chat(text.to_owned()).encode());
    }

    /// Leaves the game.
    pub fn leave(&mut self) {
        if matches!(self.phase, Phase::Loading(_) | Phase::Playing) {
            let bye = Packet::Goodbye {
                tag: self.channel.tag(),
                reason: Refusal::Left,
            }
            .encode();
            for _ in 0..3 {
                self.net.send(self.server, &bye);
            }
        }
        self.phase = Phase::Ended(Refusal::Left);
    }

    /// Takes in what has arrived. Call at least once per frame, also while
    /// loading. `now_s` is any clock that only runs forward.
    pub fn poll(&mut self, now_s: f64) {
        self.now_s = now_s;
        for _ in 0..512 {
            let Some((from, data)) = self.net.receive() else {
                break;
            };
            if from == self.server
                && let Ok(p) = Packet::decode(&data)
            {
                self.handle(p);
            }
        }
        match &self.phase {
            Phase::Joining => self.knock(),
            Phase::Loading(_) => {
                self.silence();
                // Keeps the connection open while the map loads.
                if now_s - self.tried_s >= RETRY_S {
                    self.tried_s = now_s;
                    self.send_packet();
                }
            }
            Phase::Playing => self.silence(),
            Phase::Ended(_) => {}
        }
    }

    fn silence(&mut self) {
        if self.now_s - self.heard_s > TIMEOUT_S || self.channel.overflowed {
            self.phase = Phase::Ended(Refusal::TimedOut);
        }
    }

    fn knock(&mut self) {
        if self.now_s - self.started_s > self.patience_s {
            self.phase = Phase::Ended(Refusal::TimedOut);
            return;
        }
        if self.now_s - self.tried_s < RETRY_S {
            return;
        }
        self.tried_s = self.now_s;
        let packet = match self.step {
            Step::Request => Packet::Request {
                version: PROTOCOL_VERSION,
                client_salt: self.salt,
            },
            Step::Response { token, issued_s } => Packet::Response {
                client_salt: self.salt,
                token,
                issued_s,
                content: self.content,
                name: self.name.clone(),
            },
        };
        self.net.send(self.server, &packet.encode());
    }

    fn handle(&mut self, packet: Packet) {
        let joining = self.phase == Phase::Joining;
        match packet {
            Packet::Challenge {
                client_salt,
                token,
                issued_s,
            } if joining && client_salt == self.salt => {
                if matches!(self.step, Step::Request) {
                    self.step = Step::Response { token, issued_s };
                    self.tried_s = f64::NEG_INFINITY;
                }
            }
            Packet::Accepted {
                client_salt,
                tag,
                player,
                tick,
                map,
            } if joining && client_salt == self.salt => {
                self.channel = Channel::new(tag);
                self.player = player;
                self.tick = tick;
                self.heard_s = self.now_s;
                self.map = Some(map.clone());
                self.phase = Phase::Loading(map);
            }
            Packet::Refused {
                client_salt,
                reason,
            } if joining && client_salt == self.salt => {
                self.phase = Phase::Ended(reason);
            }
            Packet::Goodbye { tag, reason }
                if tag == self.channel.tag()
                    && matches!(self.phase, Phase::Loading(_) | Phase::Playing) =>
            {
                self.phase = Phase::Ended(reason);
            }
            Packet::Connected(h, body)
                if h.tag == self.channel.tag()
                    && matches!(self.phase, Phase::Loading(_) | Phase::Playing) =>
            {
                if self.channel.receive(&h, self.now_s).is_none() {
                    return;
                }
                self.heard_s = self.now_s;
                let r = &mut BitReader::new(&body);
                let Ok(messages) = self.channel.read_messages(r) else {
                    return;
                };
                let snapshot = Snapshot::read(r);
                for m in messages {
                    if let Ok(m) = ServerMessage::decode(&m) {
                        self.message(m);
                    }
                }
                if let Ok(s) = snapshot {
                    self.snapshot(s);
                }
            }
            _ => {}
        }
    }

    fn name_of(&self, player: u8) -> String {
        self.roster
            .iter()
            .find(|e| e.player == player)
            .map_or_else(|| "?".to_owned(), |e| e.name.clone())
    }

    fn message(&mut self, m: ServerMessage) {
        match m {
            ServerMessage::Roster(list) => self.roster = list,
            ServerMessage::Spawned {
                aircraft,
                tick,
                place,
            } => {
                self.pending_spawn = Some((aircraft, tick, place));
                self.news.push_back(News::Spawned);
            }
            ServerMessage::Hit { rounds, .. } => self.news.push_back(News::Hit(rounds)),
            ServerMessage::Kill {
                victim,
                killer,
                cause: _,
                pos_ned_m,
            } => {
                self.bursts.push((pos_ned_m, 26.0, ExplosionKind::Aircraft));
                self.news.push_back(News::Kill {
                    victim: self.name_of(victim),
                    killer: killer.map(|k| self.name_of(k)),
                    victim_is_me: victim == self.player,
                    killer_is_me: killer == Some(self.player),
                });
            }
            ServerMessage::Burst { pos_ned_m, bomb } => {
                let (radius, kind) = if bomb {
                    (26.0, ExplosionKind::Bomb)
                } else {
                    (14.0, ExplosionKind::Missile)
                };
                self.bursts.push((pos_ned_m, radius, kind));
            }
            ServerMessage::Flare { aircraft } => self.flares.push(aircraft),
            ServerMessage::Ship { ship, harm } => {
                self.ships.insert(ship, harm);
            }
            ServerMessage::Chat { from, text } => {
                let from = from.map(|p| self.name_of(p));
                self.news.push_back(News::Chat(from, text));
            }
            ServerMessage::Serviced => self.news.push_back(News::Serviced),
            ServerMessage::Round { running, winner } => {
                let teams = self.map.as_ref().is_some_and(|m| m.mode == Mode::Teams);
                self.news.push_back(if running {
                    News::RoundStart
                } else {
                    News::RoundOver(winner.map(|w| match (teams, w) {
                        (true, 0) => "Blue".to_owned(),
                        (true, _) => "Red".to_owned(),
                        (false, w) => self.name_of(w),
                    }))
                });
            }
        }
    }

    fn snapshot(&mut self, s: Snapshot) {
        self.stats.snapshots += 1;
        self.clock.arrived(s.tick, self.local_ticks as f64);
        if self.started && self.local_ticks >= self.deaf_until {
            if self.leads.len() == 60 {
                self.leads.pop_front();
            }
            self.leads.push_back(s.lead);
        } else if !self.started && self.phase == Phase::Playing {
            // A first guess; the leads that come back put it right.
            let rtt = self.channel.stats().rtt_s;
            self.tick = s.tick + (rtt / SIM_DT_S).ceil() as u32 + 6;
            self.sent_tick = self.tick;
            self.started = true;
            self.go_deaf();
        }
        if let Some(own) = s.own
            && self.newest_own.is_none_or(|(t, _)| s.tick > t)
        {
            self.newest_own = Some((s.tick, own));
        }
        if let Some(systems) = s.systems
            && self
                .newest_systems
                .as_ref()
                .is_none_or(|(t, _)| s.tick > *t)
        {
            self.newest_systems = Some((s.tick, systems));
        }
        for r in s.others {
            self.tracks.entry(r.id).or_default().push(s.tick, r);
        }
        // A missile or bomb missing from two snapshots in a row is gone.
        self.missiles.retain(|(t, m)| {
            *t + 3 * SNAPSHOT_TICKS > s.tick && s.missiles.iter().all(|n| n.id != m.id)
        });
        self.missiles
            .extend(s.missiles.into_iter().map(|m| (s.tick, m)));
        self.bombs.retain(|(t, b)| {
            *t + 3 * SNAPSHOT_TICKS > s.tick && s.bombs.iter().all(|n| n.id != b.id)
        });
        self.bombs.extend(s.bombs.into_iter().map(|b| (s.tick, b)));
    }

    /// Flies one tick of 1/120 s. This replaces [`CombatWorld::step_tick`];
    /// the world must have been made with [`CombatWorld::new`].
    pub fn step(
        &mut self,
        world: &mut CombatWorld,
        inputs: &ControlInputs,
        cmds: &PlayerCombatCommands,
        ground: &dyn Fn(f64, f64) -> f64,
    ) -> CombatTickEvents {
        world.follower = true;
        self.local_ticks += 1;
        // A stall longer than any correction could bridge: start again.
        if let Some(least) = self.least_lead()
            && self.leads.len() >= 10
            && !(-6.0..=60.0).contains(&least)
        {
            self.jump(world, (SPARE_TICKS - least) as i32, ground);
            self.go_deaf();
        }
        let view = self.clock.advance(self.local_ticks as f64);

        if cmds.fire_missile {
            self.counts[0] = (self.counts[0] + 1) & 0x0f;
        }
        if cmds.fire_aim120.is_some() {
            self.counts[1] = (self.counts[1] + 1) & 0x0f;
        }
        if cmds.drop_bomb.is_some() {
            self.counts[2] = (self.counts[2] + 1) & 0x0f;
        }
        if cmds.deploy_flare {
            self.counts[3] = (self.counts[3] + 1) & 0x0f;
        }
        let lag = view.map_or(0.0, |v| f64::from(self.tick) - v);
        // The server knows other numbers for the aircraft than this world.
        let lock = PlayerCombatCommands {
            locked_target_id: cmds
                .locked_target_id
                .and_then(|id| id.checked_sub(REMOTE_BASE)),
            ..*cmds
        };
        let command = Command::new(
            inputs,
            &lock,
            self.counts,
            lag.clamp(0.0, MAX_VIEW_LAG_TICKS),
        )
        .meant_for(self.own.map(u32::from));

        // Gusts come from the server's clock, so both sides fly through the
        // same ones.
        world.wind_ahead_s = (f64::from(self.tick) - 1.0) * SIM_DT_S - world.sim_time_s;
        self.show_ships(world);
        self.settle_own(world, ground);
        self.pose_others(world, view, ground);

        // The own aircraft flies with exactly what the server will use.
        let flown = self.flown(command);
        if let Some(own) = self.own {
            let life = life_of(u32::from(own));
            let aims = Aims::of(&world.player().state);
            for m in self.told.news(self.tick, life, &inputs.panel, &aims) {
                self.channel.send(ClientMessage::Moves(m).encode());
            }
        }
        let aims = self.told.aims();
        aims.put(&mut world.player_mut().state);
        let hands = with_panel(flown.inputs(), &inputs.panel);
        let before = self.own.map(|_| world.player().state);
        let local = PlayerCombatCommands {
            master_arm: flown.master_arm(),
            fire_gun: flown.gun(),
            fire_missile: false,
            fire_aim120: None,
            deploy_flare: false,
            drop_bomb: None,
            ..*cmds
        };
        let mut events = world.step_tick(&hands, &local, &ground, SIM_DT_S);
        let mut kick = DVec3::ZERO;
        if let Some(mut plain) = before
            && world.player().is_alive()
        {
            let time_s = f64::from(self.tick) * SIM_DT_S;
            world.fly_alone(&mut plain, &hands, time_s, &ground, SIM_DT_S);
            kick = world.player().state.vel_ned_mps - plain.vel_ned_mps;
        }
        self.past.push_back(Past {
            tick: self.tick,
            state: before,
            command,
            panel: inputs.panel,
            aims,
            kick,
        });
        if self.past.len() > PAST_TICKS {
            self.past.pop_front();
        }
        self.show_missiles(world, view, &mut events);
        self.show_bombs(world, view, &mut events);
        self.show_effects(world, &mut events);
        self.fade_step();

        self.tick += 1;
        if self.started && self.tick >= self.sent_tick + 2 {
            self.sent_tick = self.tick;
            self.send_packet();
        }
        events
    }

    /// What the own aircraft does with a command, as the server sees it.
    fn flown(&self, command: Command) -> Command {
        match self.own {
            Some(id) if self.from_runway => command.on_runway(u32::from(id)),
            _ => command,
        }
    }

    fn send_packet(&mut self) {
        let mut w = BitWriter::new();
        let header = self
            .channel
            .begin(self.now_s, MAX_DATAGRAM - HEADER_BYTES - 200, &mut w);
        let from = self.past.len().saturating_sub(TICKS_PER_PACKET);
        let list: Vec<Command> = self.past.range(from..).map(|p| p.command).collect();
        let last = self.past.back().map_or(0, |p| p.tick);
        write_commands(&mut w, last, &list);
        let packet = Packet::Connected(header, w.finish()).encode();
        self.net.send(self.server, &packet);
    }

    /// Takes over a new aircraft, and compares the own flight with the
    /// newest word from the server.
    fn settle_own(&mut self, world: &mut CombatWorld, ground: &dyn Fn(f64, f64) -> f64) {
        if let Some((id, tick, place)) = self.pending_spawn.take() {
            self.own = Some(id);
            self.from_runway = place.start == Start::Runway;
            self.new_jet = Some(place.start);
            self.service = 0;
            self.tracks.remove(&id);
            let state = place.aircraft(&world.airframe.spec);
            world.leave_wreck(PLAYER_ID);
            let player = world.player_mut();
            player.damage = DamageState::default();
            player.destroyed_age_s = 0.0;
            player.gun.rounds_left = 0;
            player.state = state;
            player.equip_loadout(usize::from(self.loadout));
            player.safe = self.from_runway;
            let equipped = player.state;
            // The new jet has a cockpit of its own, ready to fly.
            self.told = Told::default();
            self.newest_systems = None;
            for p in &mut self.past {
                p.state = None;
                (p.panel, p.aims) = (Panel::default(), Aims::default());
            }
            if let Some(now) = self.replay(world, tick, equipped, ground) {
                world.player_mut().state = now;
            }
            self.fade = (DVec3::ZERO, DQuat::IDENTITY);
        }
        self.settle_systems(world, ground);
        let Some((tick, record)) = self.newest_own else {
            return;
        };
        if self.own != Some(record.id) || tick == self.applied_own {
            return;
        }
        self.applied_own = tick;
        self.service = record.service;
        record.apply_combat(world.player_mut());
        let mut truth = match self.past.iter().find(|p| p.tick == tick) {
            Some(Past { state: Some(s), .. }) => {
                if record.agrees_with(s) {
                    return;
                }
                *s
            }
            _ => world.player().state,
        };
        record.apply(&mut truth);
        self.stats.corrections += 1;
        if let Some(now) = self.replay(world, tick, truth, ground) {
            self.stats.last_shift_m = (world.player().state.pos_ned_m - now.pos_ned_m).length();
            self.move_own(world, now);
        }
    }

    /// Compares the own systems with the newest word from the server.
    fn settle_systems(&mut self, world: &mut CombatWorld, ground: &dyn Fn(f64, f64) -> f64) {
        let Some((tick, record)) = self.newest_systems.take() else {
            return;
        };
        let Some(Some(mut then)) = self.past.iter().find(|p| p.tick == tick).map(|p| p.state)
        else {
            // Too long ago to fly again: this is still nearer to the truth.
            record.apply(&mut world.player_mut().state);
            return;
        };
        if record.agrees_with(&then) {
            return;
        }
        record.apply(&mut then);
        self.stats.system_corrections += 1;
        if let Some(now) = self.replay(world, tick, then, ground) {
            self.move_own(world, now);
        }
    }

    /// Puts the own aircraft somewhere else, and lets the picture follow.
    fn move_own(&mut self, world: &mut CombatWorld, now: AircraftState) {
        let player = world.player_mut();
        let shift = player.state.pos_ned_m + self.fade.0 - now.pos_ned_m;
        self.fade = if shift.length() > SNAP_M {
            (DVec3::ZERO, DQuat::IDENTITY)
        } else {
            let turn = (self.fade.1 * player.state.att * now.att.conjugate()).normalize();
            (shift, turn)
        };
        player.state = now;
    }

    /// Sets the own clock forward or back by some ticks, and the own aircraft
    /// with it: a jet that kept its place would be wrong by its way in that
    /// time, and be pulled about until the server's answer comes.
    fn jump(&mut self, world: &mut CombatWorld, ticks: i32, ground: &dyn Fn(f64, f64) -> f64) {
        let was = self.tick;
        self.tick = was.saturating_add_signed(ticks);
        // Or nothing would be sent until the old time comes round again.
        self.sent_tick = self.sent_tick.min(self.tick);
        let last = self.past.back().filter(|p| p.tick + 1 == was).copied();
        let now = match last {
            Some(last) if ticks >= 0 && (ticks as usize) < PAST_TICKS => {
                // The server repeats the last command where none came.
                self.past.extend((was..self.tick).map(|tick| Past {
                    tick,
                    state: None,
                    command: last.command,
                    panel: last.panel,
                    aims: last.aims,
                    kick: DVec3::ZERO,
                }));
                while self.past.len() > PAST_TICKS {
                    self.past.pop_front();
                }
                self.own
                    .and_then(|_| self.replay(world, was, world.player().state, ground))
            }
            Some(_) if ticks < 0 && self.past.iter().any(|p| p.tick == self.tick) => {
                let then = self.past.iter().find(|p| p.tick == self.tick);
                let state = then.and_then(|p| p.state);
                self.past.retain(|p| p.tick < self.tick);
                state.filter(|_| self.own.is_some())
            }
            _ => {
                self.past.clear();
                None
            }
        };
        if let Some(now) = now {
            self.move_own(world, now);
        }
    }

    /// Flies the remembered commands again from `tick` on and returns the
    /// state for the present.
    fn replay(
        &mut self,
        world: &CombatWorld,
        tick: u32,
        start: AircraftState,
        ground: &dyn Fn(f64, f64) -> f64,
    ) -> Option<AircraftState> {
        // Older than anything remembered: nothing to fly from.
        if self.past.front().is_some_and(|p| p.tick > tick) {
            return Some(start);
        }
        let mut s = start;
        let wreck = !world.player().is_alive();
        let (own, from_runway) = (self.own.map(u32::from), self.from_runway);
        for p in self.past.iter_mut().filter(|p| p.tick >= tick) {
            p.state = Some(s);
            let time_s = f64::from(p.tick) * SIM_DT_S;
            if wreck {
                let spec = &world.player().airframe.spec;
                world.step_wreck(spec, &mut s, time_s, &ground, SIM_DT_S);
            } else {
                let command = match own {
                    Some(id) if from_runway => p.command.on_runway(id),
                    _ => p.command,
                };
                p.aims.put(&mut s);
                let hands = with_panel(command.inputs(), &p.panel);
                world.fly_alone(&mut s, &hands, time_s, &ground, SIM_DT_S);
            }
            world.wear(&mut s, &world.player().damage, SIM_DT_S);
            s.vel_ned_mps += p.kick;
        }
        Some(s)
    }

    fn fade_step(&mut self) {
        let keep = (-SIM_DT_S / FADE_S).exp();
        self.fade.0 *= keep;
        self.fade.1 = DQuat::IDENTITY.slerp(self.fade.1, keep);
    }

    /// What to add to the own aircraft when drawing it, so that corrections
    /// are not seen as jumps: metres NED, and a turn applied after it.
    pub fn drawn_offset(&self) -> (DVec3, DQuat) {
        self.fade
    }

    /// Places every other aircraft for the coming tick.
    fn pose_others(
        &mut self,
        world: &mut CombatWorld,
        view: Option<f64>,
        ground: &dyn Fn(f64, f64) -> f64,
    ) {
        let Some(view) = view else { return };
        let my_side = self
            .roster
            .iter()
            .find(|e| e.player == self.player)
            .map(|e| e.side);
        let teams = self.map.as_ref().is_some_and(|m| m.mode == Mode::Teams);
        let own = self.own;
        let me = world.player().state.pos_ned_m;
        self.tracks.retain(|id, t| {
            // Silence of this length means that it has left.
            Some(*id) != own && t.newest().is_some_and(|n| f64::from(n) + 480.0 > view)
        });
        let known: Vec<u16> = self.roster.iter().map(|e| e.aircraft).collect();
        let there = |a: u32| {
            a == PLAYER_ID
                || u16::try_from(a - REMOTE_BASE)
                    .is_ok_and(|id| self.tracks.contains_key(&id) && known.contains(&id))
        };
        let gone: Vec<u32> = world.aircraft.iter().map(|a| a.id).collect();
        for id in gone.into_iter().filter(|id| !there(*id)) {
            world.leave_wreck(id);
        }
        world.aircraft.retain(|a| there(a.id));
        let mut ids: Vec<u16> = self.tracks.keys().copied().collect();
        ids.sort_unstable();
        for id in ids {
            let Some(entry) = self.roster.iter().find(|e| e.aircraft == id) else {
                continue;
            };
            let Some(track) = self.tracks.get_mut(&id) else {
                continue;
            };
            // It has not appeared yet at the moment being shown.
            if track.oldest().is_some_and(|t| f64::from(t) > view + 1.0) {
                continue;
            }
            let Some((r, guessed)) = track.show(view + 1.0) else {
                continue;
            };
            if (r.pos_ned_m - me).length() < NEAR_M {
                self.stats.shown += 1;
                self.stats.guessed += u64::from(guessed);
            }
            let local = REMOTE_BASE + u32::from(id);
            let friendly = teams && my_side == Some(entry.side);
            let at = match world.aircraft.iter().position(|a| a.id == local) {
                Some(i) => i,
                None => {
                    let known = self.fleet.as_ref().map(|f| f.get(entry.jet));
                    let airframe = Arc::clone(known.unwrap_or(&world.airframe));
                    let mut state = AircraftState::airborne(
                        &airframe.spec,
                        r.pos_ned_m,
                        0.0,
                        r.vel_ned_mps.length(),
                        START_FUEL_FRACTION,
                        0.78,
                    );
                    r.apply(&mut state);
                    world.spawn_remote(airframe, entry.name.clone(), friendly, state, Remote::None);
                    let i = world.aircraft.len() - 1;
                    world.aircraft[i].id = local;
                    world.aircraft[i].equip_loadout(usize::from(entry.loadout));
                    i
                }
            };
            let ac = &mut world.aircraft[at];
            show_as(ac, &r, guessed, ground);
            ac.friendly = friendly;
        }
    }

    fn show_missiles(
        &self,
        world: &mut CombatWorld,
        view: Option<f64>,
        events: &mut CombatTickEvents,
    ) {
        let Some(view) = view else { return };
        let mut shown = Vec::with_capacity(self.missiles.len());
        for (tick, m) in &self.missiles {
            // The own missiles belong to the present, like the aircraft that
            // fired them; the others to the view.
            let mine = self.own == Some(m.shooter);
            let at = if mine { f64::from(self.tick) } else { view };
            let ahead_s = ((at - f64::from(*tick)) * SIM_DT_S).clamp(-0.3, 0.5);
            let id = u64::from(m.id);
            let pos = m.pos_ned_m + m.vel_ned_mps * ahead_s;
            let local = |id: u16| {
                if self.own == Some(id) {
                    PLAYER_ID
                } else if ship_of(u32::from(id)).is_some() {
                    u32::from(id)
                } else {
                    REMOTE_BASE + u32::from(id)
                }
            };
            let old = world.missiles.iter().find(|o| o.id == id);
            if old.is_none() && mine {
                events.player_missile_launched = true;
            }
            let target = Some(m.target).filter(|t| *t != 0).map(local);
            let shooter = world.aircraft_by_id(local(m.shooter));
            let make = shooter.map_or_else(Default::default, |a| a.airframe.missiles());
            let mut out = old.cloned().unwrap_or_else(|| {
                ActiveMissile::launch(
                    id,
                    local(m.shooter),
                    target,
                    pos,
                    m.vel_ned_mps,
                    DQuat::IDENTITY,
                    0.0,
                    id,
                )
                .of(make)
            });
            out.prev_pos_ned_m = old.map_or(pos, |o| o.pos_ned_m);
            // Eased, because each snapshot moves it a little.
            out.pos_ned_m = if old.is_some() {
                let flown = out.prev_pos_ned_m + m.vel_ned_mps * SIM_DT_S;
                flown.lerp(pos, 0.15)
            } else {
                pos
            };
            out.vel_ned_mps = m.vel_ned_mps;
            out.motor_burning = m.burning;
            out.age_s += SIM_DT_S;
            if m.radar
                && let Some(tid) = target
            {
                let (believed_pos_ned_m, believed_vel_ned_mps) = world
                    .aircraft_by_id(tid)
                    .map(|a| (a.state.pos_ned_m, a.state.vel_ned_mps))
                    .unwrap_or((pos + m.vel_ned_mps * 5.0, DVec3::ZERO));
                out.radar = Some(RadarGuide {
                    target_id: tid,
                    believed_pos_ned_m,
                    believed_vel_ned_mps,
                    active: m.active,
                    blind_s: 0.0,
                    decoy: None,
                    needs_light: ship_of(u32::from(m.shooter)).is_some(),
                });
            }
            shown.push(out);
        }
        world.missiles = shown;
    }

    fn show_bombs(
        &self,
        world: &mut CombatWorld,
        view: Option<f64>,
        events: &mut CombatTickEvents,
    ) {
        let Some(view) = view else { return };
        let mut shown = Vec::with_capacity(self.bombs.len());
        for (tick, b) in &self.bombs {
            let mine = self.own == Some(b.shooter);
            let at = if mine { f64::from(self.tick) } else { view };
            let ahead_s = ((at - f64::from(*tick)) * SIM_DT_S).clamp(-0.3, 0.5);
            let id = u64::from(b.id);
            let pos = b.pos_ned_m + b.vel_ned_mps * ahead_s;
            let shooter = if mine {
                PLAYER_ID
            } else {
                REMOTE_BASE + u32::from(b.shooter)
            };
            let old = world.bombs.iter().find(|o| o.id == id);
            if old.is_none() && mine {
                events.player_bomb_dropped = true;
            }
            let pos_ned_m = if let Some(o) = old {
                let flown = o.pos_ned_m + b.vel_ned_mps * SIM_DT_S;
                flown.lerp(pos, 0.2)
            } else {
                pos
            };
            shown.push(Bomb {
                id,
                shooter_id: shooter,
                pos_ned_m,
                vel_ned_mps: b.vel_ned_mps,
                att: b.att,
                age_s: old.map_or(0.0, |o| o.age_s + SIM_DT_S),
                kind: StoreKind::Mk82,
                arm_s: world.bomb_spec.arm_delay_s,
                aimed: true,
            });
        }
        world.bombs = shown;
    }

    /// Ships sail by the clock; only what happened to them comes from the
    /// server. One that began to sink just now blows up.
    fn show_ships(&mut self, world: &mut CombatWorld) {
        const JUST_NOW_S: f64 = 3.0;
        let time_s = f64::from(self.tick) * SIM_DT_S;
        for (i, harm) in &self.ships {
            let Some(s) = world.ships.get_mut(usize::from(*i)) else {
                continue;
            };
            let was = std::mem::replace(&mut s.harm, *harm);
            let fresh = harm.sinking.filter(|_| was.sinking.is_none());
            if fresh.is_some_and(|f| time_s - f.at_s < JUST_NOW_S) {
                let on_ship = DVec3::from(harm.fire_m.unwrap_or_default().map(f64::from));
                let at = frames::render_to_ned_pos(s.pose(time_s).world(on_ship));
                let radius_m = SHIP_BLAST_M.min(1.5 * s.kind.half_length_m());
                self.bursts.push((at, radius_m, ExplosionKind::Vehicle));
            }
        }
    }

    fn show_effects(&mut self, world: &mut CombatWorld, events: &mut CombatTickEvents) {
        for id in std::mem::take(&mut self.flares) {
            let mine = self.own == Some(id);
            let local = if mine {
                PLAYER_ID
            } else {
                REMOTE_BASE + u32::from(id)
            };
            if let Some(a) = world.aircraft.iter().find(|a| a.id == local) {
                let s = a.state;
                let n = self.rng.next_u64();
                world.flares.push(Flare::dispense(
                    n,
                    local,
                    s.pos_ned_m,
                    s.vel_ned_mps,
                    s.att,
                    &mut self.rng,
                ));
                events.player_flare_deployed |= mine;
            }
        }
        for (pos_ned_m, radius_m, kind) in std::mem::take(&mut self.bursts) {
            world.explosions.push(ActiveExplosion {
                kind,
                pos_ned_m,
                radius_m,
                age_s: 0.0,
                duration_s: kind.duration_s(),
            });
            events.explosions.push(ExplosionEvent {
                pos_ned_m,
                radius_m,
                is_aircraft_kill: kind == ExplosionKind::Aircraft,
            });
        }
    }
}

/// Makes an aircraft of the local world show a record.
fn show_as(
    ac: &mut CombatAircraft,
    r: &crate::snapshot::RemoteRecord,
    guessed: bool,
    ground: &dyn Fn(f64, f64) -> f64,
) {
    let mut next = ac.state;
    r.apply(&mut next);
    // The struts are not sent: they follow from the ground under the wheels.
    if r.on_ground {
        let (pos, att) = (next.pos_ned_m, next.att);
        next.gear
            .show_struts(&ac.airframe.spec.gear, pos, att, ground);
    } else {
        next.gear.compression_m = [0.0; 3];
    }
    ac.safe = r.safe;
    (ac.answers, ac.jams) = (r.answers, r.jams);
    r.put_lamps(&mut ac.last_inputs.panel);
    // Without it no other jet near the ground would cast a shadow.
    let at = next.render_pos_m();
    next.agl_m = at.y - ground(at.x, at.z);
    next.tas_mps = next.vel_ned_mps.length();
    let atmosphere = sortie_sim::atmosphere::AtmosphereSample::at_altitude(next.altitude_m());
    next.mach = atmosphere.mach(next.tas_mps);
    // Nozzles that swing are not sent: they follow the surfaces.
    let spec = &ac.airframe.spec;
    let shares = next.fbw.surfaces.shares(&spec.aero);
    let qbar = atmosphere.dynamic_pressure_pa(next.tas_mps);
    let grounded = next.gear.weight_on_wheels;
    next.engine
        .step_vectoring(&spec.engine, shares, qbar, grounded, SIM_DT_S);
    ac.remote = Remote::Puppet(Puppet {
        next,
        // No tracers from a guess: the server may not confirm them.
        firing: r.firing && !guessed,
    });
    ac.gun.rounds_left = ac.gun.rounds_left.max(100);
    ac.stores.set_gone_mask(u32::from(r.stores_gone));
    ac.damage.airframe_hp = r.hp;
    ac.damage.smoking = r.smoking;
    ac.damage.on_fire = r.on_fire;
    ac.damage.destroyed = r.destroyed;
    ac.damage.exploded = r.destroyed;
}
