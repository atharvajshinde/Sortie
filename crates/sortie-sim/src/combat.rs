//! Deterministic multi-aircraft combat world tying flight dynamics, AI,
//! M61A1 cannon, AIM-9 missiles, flares, sensors and damage together.
//!
//! Zero rendering, SDL or audio dependencies: runs identically in the live game
//! binary and in headless scripted mission tests.

mod aftermath;
mod aircraft;
mod impacts;
mod sensors;
mod step;
#[cfg(test)]
mod tests;
mod weapons;

use std::sync::Arc;

use glam::DVec3;
use sortie_core::rng::SplitMix64;
use sortie_core::ships::{Harm, Ship};

use crate::ai::AiPilot;
use crate::aircraft::{AircraftSpec, AircraftState, ControlInputs, step_aircraft};
use crate::airframe::Airframe;
use crate::bays::Waiting;
use crate::bombs::{Bomb, BombImpact, BombSpec};
use crate::breakup::Pieces;
use crate::clouds::Clouds;
use crate::damage::{DamageState, ExplosionEvent, leak_and_burn, step_over_g};
use crate::echo::Chaff;
use crate::fbw::FbwMode;
use crate::gear::Pavement;
use crate::ground::GroundTarget;
use crate::gun::{BodyPose, GroundImpact, GunSpec, GunState, Projectile, ProjectileHit};
use crate::missile::{ActiveMissile, Flare, MissileDetonation, MissileSpec};
use crate::remote::{PoseHistory, Remote};
use crate::ship_defence::{self, Crew, ship_missile};
use crate::solids::{GroundCover, Impact, SUNK_M, Solids, collide, lies_firmly, ram};
use crate::stores::StoresState;
use crate::systems::{Armament, Defence, Navigation, Radar, Refusal};
use crate::wind::Wind;

pub use aircraft::CombatAircraft;

/// AIM-9M missiles aboard at the start of a flight.
pub const START_AIM9: u8 = 2;
/// Flares aboard at the start of a flight, and as many bundles of chaff.
pub const START_FLARES: u16 = 30;

/// Wrecks that stay to be seen, on every machine (a few thousand triangles).
pub const WRECKS_KEPT: usize = 6;
/// Lower than this a jet feels whether water is under it, metres.
const NEAR_WATER_M: f64 = 15.0;
/// Two jets together move less than this in a tick, metres.
const FARTHEST_TICK_M: f64 = 25.0;

/// Entity id reserved for the player's aircraft.
pub const PLAYER_ID: u32 = 1;

/// Size of the explosion in which a large ship is lost, metres (artistic).
pub const SHIP_BLAST_M: f64 = 30.0;

/// Player weapon & sensor commands for one simulation tick.
#[derive(Debug, Clone, Copy, Default)]
pub struct PlayerCombatCommands {
    /// Master arm switch.
    pub master_arm: bool,
    /// Hold cannon trigger.
    pub fire_gun: bool,
    /// Launch one AIM-9 this tick.
    pub fire_missile: bool,
    /// Launch one AIM-120 this tick from this place on the jet, body FRD
    /// metres. It needs a target that is locked and on the radar.
    pub fire_aim120: Option<DVec3>,
    /// Release one flare and one bundle of chaff this tick.
    pub deploy_flare: bool,
    /// Drop bombs from this tick on, the first from this place on the jet,
    /// body FRD metres. How many and how far apart says the panel.
    pub drop_bomb: Option<DVec3>,
    /// Currently radar-designated target id.
    pub locked_target_id: Option<u32>,
}

/// What went off, which decides how it looks and how long it lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExplosionKind {
    /// Missile warhead.
    Missile,
    /// Aircraft destroyed or crashed.
    Aircraft,
    /// Bomb on the ground.
    Bomb,
    /// Vehicle or container destroyed on the ground.
    Vehicle,
}

impl ExplosionKind {
    /// How long it can be seen, seconds.
    pub fn duration_s(self) -> f64 {
        match self {
            Self::Missile => 1.4,
            Self::Aircraft => 3.2,
            Self::Bomb => 2.6,
            Self::Vehicle => 1.8,
        }
    }
}

/// What one aircraft fires in one tick.
#[derive(Debug, Clone, Copy, Default)]
struct FireOrder {
    idx: usize,
    gun: bool,
    aim9: bool,
    aim9_target: Option<u32>,
    /// Where on the jet it leaves from, body FRD metres.
    aim120: Option<DVec3>,
    aim120_target: Option<u32>,
    /// Bomb drop position on the jet, body FRD metres.
    bomb: Option<DVec3>,
    /// Keep the doors of the main bay open.
    bay: bool,
    /// The stores have power.
    unpowered: bool,
    /// The AIM-120s have not warmed up.
    unready: bool,
    /// Seconds until the fuse of a bomb is live, if not the usual.
    fuse_s: Option<f64>,
    flare: bool,
    chaff: bool,
}

/// How one bomb did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BombResult {
    /// The impact.
    pub impact: BombImpact,
    /// Distance to the nearest target that was still whole, metres.
    pub miss_m: Option<f64>,
    /// Ground targets it destroyed and ships it sank.
    pub destroyed: u32,
}

/// Timed explosion record kept for 3D fireball/smoke rendering.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActiveExplosion {
    /// What went off.
    pub kind: ExplosionKind,
    /// World NED position in metres.
    pub pos_ned_m: DVec3,
    /// Base radius in metres.
    pub radius_m: f64,
    /// Elapsed age in seconds.
    pub age_s: f64,
    /// Total visual duration in seconds.
    pub duration_s: f64,
}

/// RWR threat emitted by an enemy aircraft radar or incoming missile.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RwrThreatSim {
    /// Bearing from player's nose in radians (`+` right).
    pub azimuth_rad: f64,
    /// Signal strength `0.0..=1.0`.
    pub strength: f64,
    /// `0` = Search, `1` = Track, `2` = Launch.
    pub level: u8,
    /// What it is: two letters on the display.
    pub symbol: [u8; 2],
}

/// Events emitted during one `CombatWorld::step_tick` (for audio, effects and mission scripts).
#[derive(Debug, Clone, Default)]
pub struct CombatTickEvents {
    /// True if player's cannon fired at least one round this tick.
    pub player_gun_fired: bool,
    /// True if player launched a missile this tick.
    pub player_missile_launched: bool,
    /// True if player dispensed a flare this tick.
    pub player_flare_deployed: bool,
    /// Confirmed projectile impacts.
    pub gun_hits: Vec<ProjectileHit>,
    /// Rounds that struck the ground.
    pub ground_impacts: Vec<GroundImpact>,
    /// Rounds that struck a ground target, NED metres.
    pub target_hits: Vec<DVec3>,
    /// True if the player dropped a bomb this tick.
    pub player_bomb_dropped: bool,
    /// Bombs that landed.
    pub bomb_results: Vec<BombResult>,
    /// Aircraft caught in a bomb blast: `(shooter_id, target_id, blast_pos_ned_m)`.
    pub bomb_hits: Vec<(u32, u32, DVec3)>,
    /// Missile detonations / expiries.
    pub missile_detonations: Vec<MissileDetonation>,
    /// Aircraft/ordnance explosions spawned this tick.
    pub explosions: Vec<ExplosionEvent>,
    /// Ships that fired a missile, by their place in the list.
    pub ship_launches: Vec<usize>,
    /// Aircraft that ran into something on an airbase, by id.
    pub impacts: Vec<(u32, Impact)>,
    /// Stores that the player's jet threw off.
    pub player_jettisoned: u8,
    /// Why something the player wanted off stays on.
    pub player_refused: Option<Refusal>,
}

/// Complete deterministic headless combat simulation world.
#[derive(Debug, Clone)]
pub struct CombatWorld {
    /// The kind of jet flown by the player and by everyone added without a
    /// kind of their own.
    pub airframe: Arc<Airframe>,
    /// Cannon specification.
    pub gun_spec: GunSpec,
    /// AIM-9 specification.
    pub aim9_spec: MissileSpec,
    /// AIM-120 specification.
    pub aim120_spec: MissileSpec,
    /// R-73 and Derby specifications.
    pub indian_specs: [MissileSpec; 2],
    /// Bomb specification.
    pub bomb_spec: BombSpec,
    /// Falling bombs.
    pub bombs: Vec<Bomb>,
    /// Targets on the ground.
    pub ground_targets: Vec<GroundTarget>,
    /// Ships. They sail by the clock of the wind.
    pub ships: Vec<Ship>,
    /// The gun of a warship.
    pub ship_gun_spec: GunSpec,
    /// The missile of a warship.
    pub ship_missile_spec: MissileSpec,
    /// Those who defend the ships, one crew for each.
    crews: Vec<Crew>,
    /// Every aircraft in the scenario (player is id `PLAYER_ID`).
    pub aircraft: Vec<CombatAircraft>,
    /// Wrecks whose pilots fly again: they burn on, and take part in nothing.
    pub wrecks: Vec<CombatAircraft>,
    /// Live cannon projectiles.
    pub projectiles: Vec<Projectile>,
    /// Missiles in the air.
    pub missiles: Vec<ActiveMissile>,
    /// Live burning IR flares.
    pub flares: Vec<Flare>,
    /// Clouds of chaff. Only the machine that decides about missiles has them.
    pub chaff: Vec<Chaff>,
    /// Active visual explosions.
    pub explosions: Vec<ActiveExplosion>,
    /// Hard ground; without any, all ground is hard.
    pub pavements: Vec<Pavement>,
    /// What stands beside the first of them.
    pub solids: Solids,
    /// The moving air.
    pub wind: Wind,
    /// How far the clock of the wind is ahead of `sim_time_s`, for a client
    /// that joins a game under way.
    pub wind_ahead_s: f64,
    /// What hides jets, missiles and flares from eyes and heat seekers. They
    /// drift by the clock of the wind.
    pub clouds: Clouds,
    /// Simulation clock in seconds.
    pub sim_time_s: f64,
    /// Another machine decides about damage, missiles and flares; this world
    /// only flies the player's aircraft and shows the rest.
    pub follower: bool,
    /// This world is a server's. Its messages have room for one engine of
    /// each jet, so here and at a [`Self::follower`] both engines of a twin
    /// are one, and nobody has to guess which of them was hit.
    serves: bool,
    /// Navigation, up-front keys and radios of the player.
    pub nav: Navigation,
    /// Total enemy kills scored by the player.
    pub player_kills: u32,
    /// Total hits landed by the player.
    pub player_hits: u32,
    /// Next unique entity / projectile / missile / flare / bomb id.
    next_aircraft_id: u32,
    next_proj_id: u64,
    next_missile_id: u64,
    next_flare_id: u64,
    next_bomb_id: u64,
    /// Set once another machine takes part.
    keeps_history: bool,
    rng: SplitMix64,
    /// Its own, so that failures change nothing else in the flight.
    failure_rng: SplitMix64,
}

impl CombatWorld {
    /// Creates a new combat world containing the player aircraft.
    pub fn new(airframe: impl Into<Arc<Airframe>>, player_state: AircraftState, seed: u64) -> Self {
        let airframe = airframe.into();
        let gun_spec = GunSpec::m61a1_f16c();
        let aim9_spec = MissileSpec::aim9m();
        let player_pose = BodyPose {
            id: PLAYER_ID,
            pos_ned_m: player_state.pos_ned_m,
            vel_ned_mps: player_state.vel_ned_mps,
            att: player_state.att,
            omega_body_rad_s: player_state.omega_body_rad_s,
        };
        let player = CombatAircraft {
            id: PLAYER_ID,
            callsign: "VIPER 1".to_owned(),
            friendly: true,
            is_player: true,
            airframe: Arc::clone(&airframe),
            state: player_state,
            prev_pose: player_pose,
            gun: GunState::new(&gun_spec, seed ^ 0xA11CE).fitted(airframe.gun()),
            aim9_count: START_AIM9,
            aim9_carried: START_AIM9,
            aim120_count: 0,
            aim120_carried: 0,
            stores: StoresState::default(),
            flares_left: START_FLARES,
            damage: DamageState::default(),
            ai: None,
            last_inputs: ControlInputs::default(),
            next_rail_side: 1.0,
            waiting: Waiting::default(),
            destroyed_age_s: 0.0,
            pieces: Pieces::default(),
            escape: None,
            remote: Remote::None,
            history: PoseHistory::default(),
            safe: false,
            radar: Radar::default(),
            defence: Defence::default(),
            armament: Armament::default(),
            jams: false,
            answers: true,
        };
        Self {
            airframe,
            gun_spec,
            aim9_spec,
            aim120_spec: MissileSpec::aim120c(),
            indian_specs: [MissileSpec::r73(), MissileSpec::derby()],
            bomb_spec: BombSpec::mk82(),
            bombs: Vec::new(),
            ground_targets: Vec::new(),
            ships: Vec::new(),
            ship_gun_spec: ship_defence::ship_gun(),
            ship_missile_spec: ship_missile(),
            crews: Vec::new(),
            aircraft: vec![player.built()],
            wrecks: Vec::new(),
            projectiles: Vec::with_capacity(256),
            missiles: Vec::with_capacity(8),
            flares: Vec::with_capacity(32),
            chaff: Vec::new(),
            explosions: Vec::with_capacity(16),
            pavements: Vec::new(),
            solids: Solids::default(),
            wind: Wind::default(),
            wind_ahead_s: 0.0,
            clouds: Clouds::default(),
            sim_time_s: 0.0,
            follower: false,
            serves: false,
            nav: Navigation::default(),
            player_kills: 0,
            player_hits: 0,
            next_aircraft_id: 2,
            next_proj_id: 1,
            next_missile_id: 1,
            next_flare_id: 1,
            next_bomb_id: 1,
            keeps_history: false,
            rng: SplitMix64::new(seed),
            failure_rng: SplitMix64::new(seed ^ 0x0FA1_7E5D),
        }
    }

    /// Adds an AI pilot in the same kind of jet as the player.
    pub fn spawn_ai(
        &mut self,
        callsign: impl Into<String>,
        friendly: bool,
        state: AircraftState,
        patrol_anchor_ned: DVec3,
    ) -> u32 {
        let airframe = Arc::clone(&self.airframe);
        self.spawn_ai_in(airframe, callsign, friendly, state, patrol_anchor_ned)
    }

    /// Adds an AI pilot in a jet of this kind.
    pub fn spawn_ai_in(
        &mut self,
        airframe: Arc<Airframe>,
        callsign: impl Into<String>,
        friendly: bool,
        state: AircraftState,
        patrol_anchor_ned: DVec3,
    ) -> u32 {
        let id = self.next_aircraft_id;
        self.next_aircraft_id += 1;
        let pose = BodyPose {
            id,
            pos_ned_m: state.pos_ned_m,
            vel_ned_mps: state.vel_ned_mps,
            att: state.att,
            omega_body_rad_s: state.omega_body_rad_s,
        };
        let seed = self.rng.next_u64();
        let ac = CombatAircraft {
            id,
            callsign: callsign.into(),
            friendly,
            is_player: false,
            gun: GunState::new(&self.gun_spec, seed).fitted(airframe.gun()),
            airframe,
            state,
            prev_pose: pose,
            aim9_count: START_AIM9,
            aim9_carried: START_AIM9,
            aim120_count: 0,
            aim120_carried: 0,
            stores: StoresState::default(),
            flares_left: START_FLARES,
            damage: DamageState::default(),
            ai: Some(AiPilot::new(patrol_anchor_ned)),
            last_inputs: ControlInputs::default(),
            next_rail_side: 1.0,
            waiting: Waiting::default(),
            destroyed_age_s: 0.0,
            pieces: Pieces::default(),
            escape: None,
            remote: Remote::None,
            history: PoseHistory::default(),
            safe: false,
            radar: Radar::default(),
            defence: Defence::default(),
            armament: Armament::default(),
            jams: false,
            answers: true,
        };
        self.aircraft.push(ac.built());
        id
    }

    /// A world for a server: it starts empty and has no local player, so
    /// [`CombatWorld::player`] and what builds on it must not be used.
    pub fn without_player(airframe: impl Into<Arc<Airframe>>, seed: u64) -> Self {
        let airframe = airframe.into();
        let start = AircraftState::airborne(&airframe.spec, DVec3::ZERO, 0.0, 200.0, 0.5, 0.75);
        let mut world = Self::new(airframe, start, seed);
        world.aircraft.clear();
        world.serves = true;
        world
    }

    /// Adds an aircraft that follows its [`Remote`], and returns its id.
    pub fn spawn_remote(
        &mut self,
        airframe: Arc<Airframe>,
        callsign: impl Into<String>,
        friendly: bool,
        state: AircraftState,
        remote: Remote,
    ) -> u32 {
        let id = self.spawn_ai_in(airframe, callsign, friendly, state, state.pos_ned_m);
        if let Some(ac) = self.aircraft.last_mut() {
            ac.ai = None;
            ac.remote = remote;
        }
        id
    }

    /// Returns a reference to the player aircraft.
    pub fn player(&self) -> &CombatAircraft {
        &self.aircraft[0]
    }

    /// Returns a mutable reference to the player aircraft.
    pub fn player_mut(&mut self) -> &mut CombatAircraft {
        &mut self.aircraft[0]
    }

    /// Looks up any aircraft by entity id.
    pub fn aircraft_by_id(&self, id: u32) -> Option<&CombatAircraft> {
        self.aircraft.iter().find(|a| a.id == id)
    }

    /// Makes all ships whole again, with full launchers.
    pub fn renew_ships(&mut self) {
        for s in &mut self.ships {
            s.harm = Harm::default();
        }
        self.crews.clear();
    }

    /// The wind at a place without its gusts, as the sights of a jet know it,
    /// NED m/s.
    pub fn known_wind<F>(&self, pos_ned_m: DVec3, ground_height_m: &F) -> DVec3
    where
        F: Fn(f64, f64) -> f64,
    {
        let altitude_m = -pos_ned_m.z;
        let agl_m = altitude_m - ground_height_m(pos_ned_m.y, -pos_ned_m.x);
        self.wind.steady_ned_mps(altitude_m, agl_m)
    }

    /// Lays out a map's airfields. The first has the base with its buildings
    /// and parked jets.
    pub fn set_airfields(&mut self, pavements: Vec<Pavement>) {
        let cover = self.solids.cover.take();
        self.solids = pavements.first().map(Solids::of).unwrap_or_default();
        self.solids.cover = cover;
        self.pavements = pavements;
    }

    /// Says where trees and water are.
    pub fn set_cover(&mut self, cover: Option<Arc<dyn GroundCover>>) {
        self.solids.cover = cover;
    }

    /// Notes what lies under an aircraft.
    fn feel_ground(&self, state: &mut AircraftState) {
        state.gear.soft_ground = self.is_soft(state);
        state.gear.over_water =
            state.agl_m < NEAR_WATER_M && self.solids.over_water(state.pos_ned_m);
    }

    /// Flies, tumbles, slides or sinks a wreck for one tick, until it lies
    /// still. Everybody who does this from the same state gets the same.
    pub fn step_wreck<F>(
        &self,
        spec: &AircraftSpec,
        state: &mut AircraftState,
        time_s: f64,
        ground_height_m: &F,
        dt_s: f64,
    ) -> Option<Impact>
    where
        F: Fn(f64, f64) -> f64,
    {
        if state.vel_ned_mps == DVec3::ZERO && state.omega_body_rad_s == DVec3::ZERO {
            return None;
        }
        let from = state.pos_ned_m;
        let blowing = self
            .wind
            .at(from, -from.z - ground_height_m(from.y, -from.x), time_s);
        self.feel_ground(state);
        let inputs = ControlInputs {
            throttle: 0.0,
            gear_down: state.gear.deploy > 0.5,
            fbw_mode: FbwMode::Direct,
            ..ControlInputs::default()
        };
        step_aircraft(spec, state, &inputs, blowing, ground_height_m, dt_s);
        let hit = self.solids.stop(spec, state, from, ground_height_m);
        let hit = ram(&self.ships, spec, state, from, time_s).or(hit);
        let slow = state.vel_ned_mps.length() < 0.4 && state.omega_body_rad_s.length() < 0.15;
        // It is slow too while it stands on its nose, before it falls over.
        let held = || state.gear.weight_on_wheels || lies_firmly(spec, state, ground_height_m);
        let at = state.pos_ned_m;
        let deep_m = ground_height_m(at.y, -at.x) + at.z;
        let sunk = state.gear.over_water && deep_m > SUNK_M;
        if sunk || (slow && !state.gear.over_water && held()) {
            state.vel_ned_mps = DVec3::ZERO;
            state.omega_body_rad_s = DVec3::ZERO;
        }
        hit
    }

    /// Keeps the wreck of an aircraft whose pilot gets a new one. The oldest
    /// goes when there are too many.
    pub fn leave_wreck(&mut self, id: u32) {
        let Some(ac) = self.aircraft_by_id(id).filter(|a| !a.is_manned()) else {
            return;
        };
        let wreck = CombatAircraft {
            is_player: false,
            remote: Remote::None,
            ai: None,
            ..ac.clone()
        };
        if self.wrecks.len() >= WRECKS_KEPT {
            self.wrecks.remove(0);
        }
        self.wrecks.push(wreck);
    }

    /// The wrecks worth showing: the newest few, with those of
    /// [`Self::leave_wreck`].
    pub fn shown_wrecks(&self) -> Vec<&CombatAircraft> {
        let fallen = self.aircraft.iter().filter(|a| !a.is_alive());
        let mut all: Vec<&CombatAircraft> = fallen.chain(&self.wrecks).collect();
        all.sort_by(|a, b| a.destroyed_age_s.total_cmp(&b.destroyed_age_s));
        all.truncate(WRECKS_KEPT);
        all
    }

    /// Lets jets that ran into each other in this tick feel it.
    fn crash_together(&mut self, events: &mut CombatTickEvents) {
        for i in 0..self.aircraft.len() {
            for k in i + 1..self.aircraft.len() {
                let (head, tail) = self.aircraft.split_at_mut(k);
                let (a, b) = (&mut head[i], &mut tail[0]);
                if (!a.is_alive() && !b.is_alive()) || a.safe || b.safe {
                    continue;
                }
                let from = (a.prev_pose.pos_ned_m, b.prev_pose.pos_ned_m);
                // A jet that was just put somewhere else flew no path.
                let way = a.state.pos_ned_m.distance(from.0) + b.state.pos_ned_m.distance(from.1);
                if way > FARTHEST_TICK_M {
                    continue;
                }
                let hits = collide(
                    (&a.airframe.spec, &mut a.state, from.0),
                    (&b.airframe.spec, &mut b.state, from.1),
                );
                if let Some((on_a, on_b)) = hits {
                    events.impacts.push((a.id, on_a));
                    events.impacts.push((b.id, on_b));
                }
            }
        }
    }

    /// Whether the wheels of an aircraft would meet grass or sand.
    fn is_soft(&self, state: &AircraftState) -> bool {
        let at = state.pos_ned_m;
        !self.pavements.is_empty()
            && state.agl_m < 10.0
            && !self.pavements.iter().any(|p| p.covers(at.y, -at.x))
    }

    /// Flies one aircraft for one tick through the air and over the ground of
    /// this world, `time_s` on the clock of the wind. [`Self::step_tick`]
    /// does the same to the player's; a client uses this to fly again what
    /// the server has corrected.
    pub fn fly_alone<F>(
        &self,
        state: &mut AircraftState,
        inputs: &ControlInputs,
        time_s: f64,
        ground_height_m: &F,
        dt_s: f64,
    ) -> Option<Impact>
    where
        F: Fn(f64, f64) -> f64,
    {
        let p = state.pos_ned_m;
        let blowing = self.wind.at(p, -p.z - ground_height_m(p.y, -p.x), time_s);
        self.feel_ground(state);
        let spec = &self.player().airframe.spec;
        let from = state.pos_ned_m;
        step_aircraft(spec, state, inputs, blowing, ground_height_m, dt_s);
        let hit = self.solids.stop(spec, state, from, ground_height_m);
        ram(&self.ships, spec, state, from, time_s).or(hit)
    }

    /// What flying does to a damaged or overstressed aircraft in one tick. It
    /// follows [`Self::fly_alone`] when the past is flown again.
    pub fn wear(&self, state: &mut AircraftState, damage: &DamageState, dt_s: f64) {
        step_over_g(&self.player().airframe.spec.limits, state, dt_s);
        leak_and_burn(state, damage, dt_s);
    }
}
