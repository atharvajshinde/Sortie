//! Deterministic multi-aircraft combat world tying flight dynamics, AI,
//! M61A1 cannon, AIM-9 missiles, flares, sensors and damage together.
//!
//! Zero rendering, SDL or audio dependencies: runs identically in the live game
//! binary and in headless scripted mission tests.

mod aftermath;

use std::sync::Arc;

use glam::DVec3;
use sortie_core::rng::SplitMix64;
use sortie_core::ships::{Harm, Ship};

use crate::aero::SurfaceHealth;
use crate::ai::{AiPilot, AiSituation, keep_clear};
use crate::aircraft::{AircraftSpec, AircraftState, ControlInputs, step_aircraft};
use crate::airframe::Airframe;
use crate::bays::{Bay, Waiting};
use crate::bombs::{Bomb, BombImpact, BombSpec, step_bombs};
use crate::breakup::Pieces;
use crate::clouds::Clouds;
use crate::damage::{
    DamageState, ExplosionEvent, apply_gun_hit, apply_missile_blast, break_part, leak_and_burn,
    step_damage, step_over_g,
};
use crate::echo::{Chaff, Echo, drop_chaff, step_chaff};
use crate::escape::Escape;
use crate::fbw::FbwMode;
use crate::frames;
use crate::gear::Pavement;
use crate::ground::GroundTarget;
use crate::gun::{
    BodyPose, GroundImpact, GunSpec, GunState, HitTarget, Projectile, ProjectileHit, step_gun_fire,
    step_projectiles,
};
use crate::missile::{
    ActiveMissile, Dlz, Flare, IrAircraftSource, MissileDetonation, MissileScene, MissileSpec,
    MissileTrack, SeekerStatus, evaluate_seeker, step_flares, step_missiles,
};
use crate::propulsion::EngineState;
use crate::radar_missile::{SEEKER_RANGE_M, launch_zone};
use crate::remote::{PoseHistory, Remote};
use crate::sea_targets::{Decks, nearest_m, strike_with_bomb, strike_with_rounds};
use crate::sensors::{
    DEFAULT_RADAR_RANGE_M, GunTarget, RadarContactSim, SensorTarget, Volume, has_terrain_los,
    scan_radar, solve_gun_lead,
};
use crate::ship_defence::{self, Crew, Intruder, Watch, ship_id, ship_missile, ship_of};
use crate::solids::{GroundCover, Impact, SUNK_M, Solids, collide, lies_firmly, ram};
use crate::stores::{Slot, StoreKind, StoresState};
use crate::systems::spec::{Consumer, Device};
use crate::systems::{
    Armament, Danger, Defence, FLAME_SEEN_M, Failures, Moment, Motion, Navigation, Panel, Part,
    Radar, RadarHealth, RadarMode, Radios, Refusal, Release, Rules, Switch, Track, bay_of, fuse_s,
    kept_shut,
};
use crate::twin;
use crate::wind::Wind;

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

/// One aircraft entity in [`CombatWorld`].
#[derive(Debug, Clone)]
pub struct CombatAircraft {
    /// Stable entity id (`PLAYER_ID` = 1).
    pub id: u32,
    /// Short tactical callsign (e.g. `"VIPER 1"`, `"BANDIT 1"`).
    pub callsign: String,
    /// True if on the player's side.
    pub friendly: bool,
    /// True for the player-controlled aircraft.
    pub is_player: bool,
    /// The kind of jet it is.
    pub airframe: Arc<Airframe>,
    /// 6-DOF flight state.
    pub state: AircraftState,
    /// Previous tick pose (for swept projectile collision).
    pub prev_pose: BodyPose,
    /// M61A1 cannon drum & spin state.
    pub gun: GunState,
    /// Remaining AIM-9 missiles.
    pub aim9_count: u8,
    /// AIM-9 missiles at the start of the sortie.
    pub aim9_carried: u8,
    /// Remaining AIM-120 missiles.
    pub aim120_count: u8,
    /// AIM-120 missiles at the start of the sortie.
    pub aim120_carried: u8,
    /// Stores carried on stations or in weapon bays.
    pub stores: StoresState,
    /// Remaining flares. A bundle of chaff leaves with each.
    pub flares_left: u16,
    /// Battle damage state.
    pub damage: DamageState,
    /// Optional AI pilot (`None` for player).
    pub ai: Option<AiPilot>,
    /// Most recent control inputs applied.
    pub last_inputs: ControlInputs,
    /// Alternates left/right wingtip rail on AIM-9 launch (`-1.0` / `+1.0`).
    next_rail_side: f64,
    /// Launches that wait for the weapon bay doors.
    waiting: Waiting,
    /// Time elapsed since destruction (for visual falling wreckage before removal).
    pub destroyed_age_s: f64,
    /// What has broken off it.
    pub pieces: Pieces,
    /// Its pilot, once the seat has fired.
    pub escape: Option<Escape>,
    /// Control from another machine.
    pub remote: Remote,
    /// Recent poses, kept while other machines take part.
    pub history: PoseHistory,
    /// It has just been put on the ground of an online game: nothing harms it,
    /// no seeker follows it, and other jets pass through it.
    pub safe: bool,
    /// Its radar. Only that of a person has switches.
    pub radar: Radar,
    /// What protects it, likewise.
    pub defence: Defence,
    /// Power, cooling and release of its stores, likewise.
    pub armament: Armament,
    /// Its pilot is told by a jammer of the mission to hide it in noise.
    pub jams: bool,
    /// It answers when a friend asks who it is.
    pub answers: bool,
}

/// What a fuel tank outside adds to the echo of a jet built to have none, m^2
/// (estimated).
const TANK_ECHO_M2: f64 = 0.5;

impl CombatAircraft {
    /// True while intact and flying.
    #[inline]
    pub fn is_alive(&self) -> bool {
        !self.damage.destroyed
    }

    /// Equips loadout `loadout` from this airframe's `stores.ron`, updating
    /// missile counts, mass and carried drag. Returns false if `loadout` is
    /// not valid for this jet.
    pub fn equip_loadout(&mut self, loadout: usize) -> bool {
        let stores = match &self.airframe.stores {
            Some(spec) => {
                if loadout >= spec.loadouts.len() {
                    return false;
                }
                StoresState::new(spec, loadout)
            }
            None => {
                if loadout != 0 {
                    return false;
                }
                StoresState::default()
            }
        };
        self.aim9_count = stores.count(StoreKind::Aim9m);
        self.aim9_carried = self.aim9_count;
        self.aim120_count = stores.count(StoreKind::Aim120c);
        self.aim120_carried = self.aim120_count;
        stores.apply(&self.airframe.spec, &mut self.state);
        self.state.fill_external(&self.airframe.spec);
        self.stores = stores;
        true
    }

    /// Whether a ground crew would find something to do on it. Fuel counts
    /// once a tenth of `fuel_fraction` of the tanks is gone.
    pub fn wants_service(&self, fuel_fraction: f64) -> bool {
        let spec = &self.airframe.spec;
        let h = &self.state.health;
        let parts = [h.wing_l, h.wing_r, h.tail_l, h.tail_r, h.fin, h.hydraulics];
        let hurt = self.damage != DamageState::default()
            || self.state.systems.faults.any()
            || parts.iter().any(|p| *p < 1.0)
            || self.state.worst_engine_health() < 1.0
            || !self.state.all_engines_run();
        let shot = self.stores.gone_mask() != 0
            || (self.airframe.armed()
                && (self.gun.rounds_left < self.gun.capacity_rounds
                    || self.flares_left < START_FLARES));
        let full_kg = self.state.service_fuel_kg(spec, fuel_fraction);
        // What has broken off, like a folded leg, needs a new jet.
        self.state.torn.is_empty() && (hurt || shot || self.state.fuel_kg < 0.9 * full_kg)
    }

    /// Fills, arms and repairs it where it stands, with the engine running.
    /// Folded legs stay folded: that needs a new jet.
    pub fn refit(&mut self, loadout: usize, fuel_fraction: f64) {
        let spec = &self.airframe.spec;
        let state = &mut self.state;
        let full_kg = state.service_fuel_kg(spec, fuel_fraction);
        state.fuel_kg = state.fuel_kg.max(full_kg);
        state.health = SurfaceHealth::default();
        state.systems.hydraulics.repair();
        state.systems.care = Default::default();
        state.systems.air.refill();
        state.systems.faults.repair();
        if state.all_engines_run() {
            state.engine.health = 1.0;
            for e in state.twin.iter_mut().flatten() {
                e.health = 1.0;
            }
        } else {
            state.engine = EngineState::at_throttle(&spec.engine, 0.0);
            state.twin = state.twin.map(|_| twin::alike(&state.engine));
        }
        self.damage = DamageState::default();
        if self.airframe.armed() {
            self.gun.rounds_left = self.gun.capacity_rounds;
            self.flares_left = START_FLARES;
        }
        self.next_rail_side = 1.0;
        self.equip_loadout(loadout);
    }

    /// Whether each store is known by its station. The jets of the computer
    /// and those of tests only count theirs.
    fn hangs_stores(&self) -> bool {
        matches!(self.remote, Remote::Pilot(_)) || (self.is_player && self.stores.loadout.is_some())
    }

    /// Takes the store out of slot `i`, with its weight and drag.
    fn drop_slot(&mut self, i: usize) -> Option<Slot> {
        let slot = self.stores.take(i)?;
        self.stores.apply(&self.airframe.spec, &mut self.state);
        Some(slot)
    }

    /// Takes everything off a jet that is not built to carry it.
    fn built(mut self) -> Self {
        if !self.airframe.armed() {
            self.gun.rounds_left = 0;
            (self.aim9_count, self.aim9_carried) = (0, 0);
            self.flares_left = 0;
            self.stores = StoresState::none();
        }
        self
    }

    /// Current pose snapshot for ballistics.
    pub fn pose(&self) -> BodyPose {
        BodyPose {
            id: self.id,
            pos_ned_m: self.state.pos_ned_m,
            vel_ned_mps: self.state.vel_ned_mps,
            att: self.state.att,
            omega_body_rad_s: self.state.omega_body_rad_s,
        }
    }

    /// Position, velocity and acceleration for a gunsight.
    pub fn gun_target(&self) -> GunTarget {
        GunTarget {
            pos_ned_m: self.state.pos_ned_m,
            vel_ned_mps: self.state.vel_ned_mps,
            acc_ned_mps2: (self.state.vel_ned_mps - self.prev_pose.vel_ned_mps) / crate::SIM_DT_S,
        }
    }

    /// Whether somebody still flies it.
    pub fn is_manned(&self) -> bool {
        self.is_alive() && self.state.ejection.is_none()
    }

    /// How strongly it echoes a radar now.
    fn echo(&self) -> Echo {
        let doors = self.state.bays.open.iter().sum::<f64>() / 2.0;
        let mut echo = Echo::of(self.airframe.radar_echo.as_ref(), self.state.att, doors);
        if self.airframe.radar_echo.is_some() {
            let tanks = self.stores.slots().iter().filter(|s| s.kind.is_tank());
            echo.extra_m2 += TANK_ECHO_M2 * tanks.filter(|s| s.loaded).count() as f64;
        }
        echo.noise = if self.state.gear.weight_on_wheels {
            0.0
        } else if self.jams {
            1.0
        } else {
            self.defence.noise
        };
        echo
    }

    /// How far its radar reaches against an echo of 1 m^2.
    pub fn radar_range_m(&self) -> f64 {
        let radar = self.airframe.spec.systems.radar.as_ref();
        radar.map_or(DEFAULT_RADAR_RANGE_M, |r| r.range_m)
    }

    /// Where its radar looks now.
    fn radar_volume(&self, locked: bool) -> Volume {
        self.radar.volume(self.radar_range_m(), locked)
    }

    /// What a radar sees of it.
    pub fn sensor_target(&self) -> SensorTarget {
        SensorTarget {
            id: self.id,
            pos_ned_m: self.state.pos_ned_m,
            vel_ned_mps: self.state.vel_ned_mps,
            friendly: self.friendly,
            alive: self.is_alive(),
            echo: self.echo(),
        }
    }

    /// IR heat source representation for AIM-9 seekers.
    pub fn ir_source(&self) -> IrAircraftSource {
        IrAircraftSource {
            id: self.id,
            pos_ned_m: self.state.pos_ned_m,
            vel_ned_mps: self.state.vel_ned_mps,
            forward_ned: (self.state.att * DVec3::X).normalize(),
            afterburner: self.state.engine.afterburner,
            rpm_frac: self.state.engine.n2,
            alive: self.is_alive() && !self.safe,
            echo: self.echo(),
        }
    }
}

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
    /// The stores have power.
    unpowered: bool,
    /// The AIM-120s have not warmed up.
    unready: bool,
    /// Seconds until the fuse of a bomb is live, if not the usual.
    fuse_s: Option<f64>,
    flare: bool,
    chaff: bool,
}

/// Starboard pylon of the computer's jets, body FRD metres; near enough for
/// all kinds that have pylons.
const AI_PYLON_BODY_M: DVec3 = DVec3::new(-0.8, 3.3, 0.5);
/// The same place in a weapon bay.
const AI_BAY_BODY_M: DVec3 = DVec3::new(0.5, 0.6, 0.8);

/// A warning receiver hears a ship's radar from farther than it sees, metres.
const RWR_HEARS_SHIP_M: f64 = 35_000.0;

/// Share of an AIM-120's reach at which the computer fires it.
const AI_REACH_SHARE: f64 = 0.7;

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

/// A target farther from the impact than this was not aimed at, metres.
const BOMB_SCORE_RANGE_M: f64 = 1_000.0;

/// Size of the explosion in which a large ship is lost, metres (artistic).
pub const SHIP_BLAST_M: f64 = 30.0;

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

/// One step of the player's navigation, which leads the autopilot on.
fn navigate(nav: &mut Navigation, ac: &mut CombatAircraft, panel: &Panel, time_s: f64, dt_s: f64) {
    let s = &ac.state;
    let (heading_rad, _, bank_rad) = s.euler_rad();
    let now = Motion {
        at_m: [s.pos_ned_m.x, s.pos_ned_m.y],
        velocity_mps: [s.vel_ned_mps.x, s.vel_ned_mps.y],
        altitude_m: s.altitude_m(),
        agl_m: s.agl_m,
        heading_rad,
        bank_rad,
        on_wheels: s.gear.weight_on_wheels,
        time_s,
    };
    nav.up_front.digits_open = ac.airframe.spec.systems.digits_open_pages;
    nav.step(panel, &s.systems.electrics, now, dt_s);
    let f = &mut ac.state.systems.flight;
    f.steer_to = nav.shown_m().map(|[n, e]| (n, e));
    f.heading_set = nav.heading_set_rad;
    f.low_set_m = nav.low_m;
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

    /// Scans real non-player aircraft inside the player's forward radar cone with terrain LOS.
    pub fn player_radar_contacts<F>(
        &self,
        locked_id: Option<u32>,
        ground_height_m: &F,
    ) -> Vec<RadarContactSim>
    where
        F: Fn(f64, f64) -> f64,
    {
        let p = self.player();
        // An unarmed jet has no radar either.
        if !p.airframe.armed() || !p.radar.sees_jets() {
            return Vec::new();
        }
        let targets: Vec<SensorTarget> = self
            .aircraft
            .iter()
            .filter(|a| a.id != PLAYER_ID)
            .map(CombatAircraft::sensor_target)
            .collect();
        let st = &p.state;
        let (pos, vel, att) = (st.pos_ned_m, st.vel_ned_mps, st.att);
        let volume = p.radar_volume(locked_id.is_some());
        let mut seen = scan_radar(pos, vel, att, &targets, locked_id, &volume, ground_height_m);
        // What it lost a moment ago stays where it should be now.
        for t in p.radar.tracks() {
            if seen.iter().any(|c| c.id == t.id) {
                continue;
            }
            let Some(ac) = self.aircraft_by_id(t.id).filter(|a| a.is_alive()) else {
                continue;
            };
            let rel = t.at(self.sim_time_s) - pos;
            let range_m = rel.length().max(1.0);
            let body = att.conjugate() * rel;
            let azimuth_rad = body.y.atan2(body.x);
            if azimuth_rad.abs() > volume.side_rad {
                continue;
            }
            seen.push(RadarContactSim {
                id: t.id,
                azimuth_rad,
                elevation_rad: (-body.z).atan2(body.x.hypot(body.y)),
                range_m,
                closure_mps: -(t.vel_ned_mps - vel).dot(rel / range_m),
                locked: locked_id == Some(t.id),
                friendly: ac.friendly,
                jammed: false,
                remembered: true,
            });
        }
        // All its energy is on one target, so it sees no other.
        if p.radar.mode == RadarMode::Single && seen.iter().any(|c| c.locked) {
            seen.retain(|c| c.locked);
        }
        seen
    }

    /// Whether the player's radar can lead an AIM-120 to this aircraft now.
    pub fn player_can_guide<F>(&self, id: u32, ground_height_m: &F) -> bool
    where
        F: Fn(f64, f64) -> f64,
    {
        let target = self.aircraft_by_id(id);
        target.is_some_and(|t| Self::radar_sees(self.player(), t, ground_height_m))
    }

    /// Lets the radar of person `idx` look and its warning receiver listen, a
    /// few times a second.
    fn sense<F>(&mut self, idx: usize, panel: &Panel, ground_height_m: &F, dt_s: f64)
    where
        F: Fn(f64, f64) -> f64,
    {
        let ac = &mut self.aircraft[idx];
        ac.radar.step(panel, &ac.state.systems.electrics, dt_s);
        if !ac.radar.looks_now(dt_s) || !ac.airframe.armed() || !ac.is_player {
            return;
        }
        let time_s = self.sim_time_s;
        let p = &self.aircraft[idx];
        let mut seen: Vec<Track> = Vec::new();
        let mut link: Vec<Track> = Vec::new();
        let linked = self.nav.radios.answers
            && !panel.on(Switch::DatalinkPower)
            && !panel.on(Switch::DatalinkMode);
        let mut grabbed = None;
        for eye in &self.aircraft {
            let own = eye.id == p.id;
            let to = p.state.att.conjugate() * (eye.state.pos_ned_m - p.state.pos_ned_m);
            let helps = own && p.radar.sees_jets()
                || !own
                    && linked
                    && eye.friendly == p.friendly
                    && eye.is_manned()
                    && Radios::antenna_reaches(panel, to);
            if !helps {
                continue;
            }
            let targets: Vec<SensorTarget> = (self.aircraft.iter())
                .filter(|a| a.id != eye.id && a.id != p.id)
                .filter(|a| own || a.friendly != p.friendly)
                .map(CombatAircraft::sensor_target)
                .collect();
            let st = &eye.state;
            let (pos, vel, att) = (st.pos_ned_m, st.vel_ned_mps, st.att);
            let volume = eye.radar_volume(false);
            let found = scan_radar(pos, vel, att, &targets, None, &volume, ground_height_m);
            for c in found.iter().filter(|c| !c.jammed) {
                let Some(t) = targets.iter().find(|t| t.id == c.id) else {
                    continue;
                };
                let track = Track {
                    id: t.id,
                    pos_ned_m: t.pos_ned_m,
                    vel_ned_mps: t.vel_ned_mps,
                    at_s: time_s,
                };
                if own {
                    grabbed = grabbed.or((!t.friendly).then_some(t.id));
                    seen.push(track);
                } else if !link.iter().any(|l| l.id == t.id) {
                    link.push(track);
                }
            }
        }
        let threats = self.player_rwr_threats(ground_height_m);
        let heard = threats.iter().map(|t| t.level + 1).max().unwrap_or(0);
        let ac = &mut self.aircraft[idx];
        ac.radar.remember(&seen, link, grabbed, time_s);
        ac.defence.heard = heard;
    }

    /// Whether the player's sensor for flames sees this missile.
    fn sees_flame(&self, m: &ActiveMissile) -> bool {
        let p = self.player();
        let rel = p.state.pos_ned_m - m.pos_ned_m;
        p.defence.sees_flames
            && m.shooter_id != p.id
            && m.motor_burning
            && rel.length() < FLAME_SEEN_M
            && m.vel_ned_mps.dot(rel) > 0.0
    }

    /// Whether something on aircraft `idx` knows of a missile that comes.
    fn knows_of_missile(&self, idx: usize) -> bool {
        let ac = &self.aircraft[idx];
        ac.defence.hears && self.missiles.iter().any(|m| m.is_heard_by(ac.id))
            || ac.is_player && self.missiles.iter().any(|m| self.sees_flame(m))
    }

    /// Evaluates the player's rail-mounted AIM-9 seeker against real aircraft that it can see.
    pub fn player_seeker<F>(
        &self,
        locked_id: Option<u32>,
        master_arm: bool,
        ground_height_m: &F,
    ) -> SeekerStatus
    where
        F: Fn(f64, f64) -> f64,
    {
        let p = self.player();
        let sources: Vec<IrAircraftSource> = self
            .aircraft
            .iter()
            .map(CombatAircraft::ir_source)
            .collect();
        evaluate_seeker(
            &self.aim9_spec,
            PLAYER_ID,
            p.state.pos_ned_m,
            p.state.vel_ned_mps,
            p.state.att,
            locked_id,
            &sources,
            master_arm && p.armament.powered && p.armament.seeker_is_cold(),
            p.aim9_count,
            &self.clouds,
            ground_height_m,
        )
    }

    /// Whether the radar of `own` sees `target` now.
    fn radar_sees<F>(own: &CombatAircraft, target: &CombatAircraft, ground_height_m: &F) -> bool
    where
        F: Fn(f64, f64) -> f64,
    {
        let st = &own.state;
        let one = [target.sensor_target()];
        let (pos, vel, att) = (st.pos_ned_m, st.vel_ned_mps, st.att);
        let volume = own.radar_volume(true);
        own.is_alive()
            && own.radar.sees_jets()
            && scan_radar(pos, vel, att, &one, None, &volume, ground_height_m)
                .iter()
                .any(|c| !c.jammed)
    }

    /// Launch zone of an AIM-120 from `own` against `target`, and whether the
    /// target is inside it.
    fn aim120_zone(&self, own: &AircraftState, target: &AircraftState) -> (Dlz, bool) {
        let rel = target.pos_ned_m - own.pos_ned_m;
        let range = rel.length().max(1.0);
        let closure = -(target.vel_ned_mps - own.vel_ned_mps).dot(rel / range);
        // It climbs or dives to the target, so the air halfway counts.
        let altitude_m = -0.5 * (own.pos_ned_m.z + target.pos_ned_m.z);
        let speed = own.vel_ned_mps.length();
        let zone = launch_zone(&self.aim120_spec, altitude_m, speed, closure);
        (zone, (zone.r_min_m..=zone.r_max_m).contains(&range))
    }

    /// Whether `own` has an AIM-120 and `target` is on its radar, well inside
    /// the missile's reach.
    pub fn good_aim120_shot<F>(
        &self,
        own: &CombatAircraft,
        target: &CombatAircraft,
        ground_height_m: &F,
    ) -> bool
    where
        F: Fn(f64, f64) -> f64,
    {
        if own.aim120_count == 0 {
            return false;
        }
        let (zone, _) = self.aim120_zone(&own.state, &target.state);
        let range = (target.state.pos_ned_m - own.state.pos_ned_m).length();
        range > zone.r_min_m
            && range < AI_REACH_SHARE * zone.r_max_m
            && Self::radar_sees(own, target, ground_height_m)
    }

    /// Steps what protects aircraft `idx`, and says what leaves its dispenser.
    fn protect(&mut self, idx: usize, panel: &Panel, press: bool, dt_s: f64) -> Release {
        if !self.aircraft[idx].airframe.armed() {
            return Release::default();
        }
        let danger = Danger {
            followed: self.aircraft[idx].defence.heard >= 2,
            missile: self.knows_of_missile(idx),
        };
        let ac = &mut self.aircraft[idx];
        ac.defence.step(
            panel,
            &ac.state.systems.electrics,
            &ac.airframe.spec.systems.defence,
            (press, danger, ac.state.gear.weight_on_wheels),
            dt_s,
        )
    }

    /// Works the stores of a jet that a person flies. Says whether a bomb is
    /// to leave now.
    fn arm(
        &mut self,
        idx: usize,
        panel: &Panel,
        cmds: &PlayerCombatCommands,
        events: &mut CombatTickEvents,
        dt_s: f64,
    ) -> bool {
        let ac = &mut self.aircraft[idx];
        if !ac.airframe.armed() {
            return false;
        }
        let shut = |b: Bay| kept_shut(panel, b);
        ac.state.bays.shut = [shut(Bay::Side), shut(Bay::Main)];
        let moment = Moment {
            master_arm: cmds.master_arm,
            on_wheels: ac.state.gear.weight_on_wheels,
            ground_speed_mps: ac.state.vel_ned_mps.truncate().length(),
            drop: cmds.drop_bomb.is_some(),
            bays: ac.airframe.bays,
            doors_open: ac.airframe.bays.is_none() || ac.state.bays.open[Bay::Main as usize] >= 1.0,
        };
        let electrics = &ac.state.systems.electrics;
        let (drop, refused) = (ac.armament).step(panel, electrics, &ac.stores, &moment, dt_s);
        if ac.is_player && refused.is_some() {
            events.player_refused = refused;
        }
        drop
    }

    /// Lets a part of a flying jet break by itself, and hooks that are broken
    /// hold on to their stores.
    fn step_failures(&mut self, idx: usize, rules: Rules, dt_s: f64) {
        let ac = &mut self.aircraft[idx];
        let inside = &ac.airframe.spec.systems.inside;
        if rules.failures != Failures::Off
            && !ac.state.gear.weight_on_wheels
            && !inside.is_empty()
            && self.failure_rng.next_f64() < rules.failures.chance(dt_s)
        {
            let which = self.failure_rng.below(inside.len() as u32) as usize;
            break_part(inside[which].part, &mut ac.state, &mut ac.damage);
        }
        for side in 0..2 {
            if !ac.state.systems.faults.has(Part::Hooks(side)) {
                continue;
            }
            for i in 0..ac.stores.slots().len() {
                if u8::from(ac.stores.slots()[i].pos_body_m.y > 0.0) == side {
                    ac.stores.hang(i);
                }
            }
        }
    }

    /// Lets go of what is being thrown off a jet, once the doors are open.
    fn throw_off(&mut self, idx: usize, events: &mut CombatTickEvents, dt_s: f64) {
        let ac = &mut self.aircraft[idx];
        let Some(i) = ac.armament.leaving(dt_s) else {
            return;
        };
        if self.follower {
            // The server throws it off, and says so.
            ac.armament.has_left(i);
            return;
        }
        let bay = (ac.stores.slots().get(i)).and_then(|s| bay_of(ac.airframe.bays, i, s));
        if bay.is_some_and(|b| !ac.state.bays.ready(b)) {
            return;
        }
        ac.armament.has_left(i);
        let Some(slot) = ac.drop_slot(i) else { return };
        ac.aim9_count = ac.aim9_count.min(ac.stores.count(StoreKind::Aim9m));
        ac.aim120_count = ac.aim120_count.min(ac.stores.count(StoreKind::Aim120c));
        let st = &ac.state;
        let from = (st.pos_ned_m, st.vel_ned_mps, st.att);
        let thing = Bomb::jettison(&self.bomb_spec, (ac.id, slot.kind), slot.pos_body_m, from);
        self.bombs.push(thing.with_id(self.next_bomb_id));
        self.next_bomb_id += 1;
        events.player_jettisoned += u8::from(ac.is_player);
    }

    /// The person whose radar follows this aircraft alone, which it hears.
    fn follower_of(&self, aircraft_id: u32) -> Option<u32> {
        let follows = |a: &&CombatAircraft| {
            a.is_manned()
                && a.radar.health == RadarHealth::On
                && a.radar.mode == RadarMode::Single
                && a.radar.follows == Some(aircraft_id)
        };
        self.aircraft.iter().find(follows).map(|a| a.id)
    }

    /// The nearest radar missile whose seeker the warning receiver of this
    /// aircraft hears, NED metres.
    pub fn heard_missile(&self, aircraft_id: u32) -> Option<DVec3> {
        let own = self.aircraft_by_id(aircraft_id)?.state.pos_ned_m;
        let far = |p: &DVec3| (*p - own).length_squared();
        self.missiles
            .iter()
            .filter(|m| m.is_heard_by(aircraft_id))
            .map(|m| m.pos_ned_m)
            .min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// Launch zone of the player's AIM-120s against the locked target, and
    /// whether to shoot now.
    pub fn player_aim120_zone(&self, locked_id: Option<u32>, master_arm: bool) -> (Dlz, bool) {
        let p = self.player();
        let target = locked_id.and_then(|id| self.aircraft_by_id(id));
        let Some(t) = target.filter(|t| t.is_alive() && p.aim120_count > 0) else {
            return (Dlz::default(), false);
        };
        let (zone, inside) = self.aim120_zone(&p.state, &t.state);
        (zone, inside && master_arm)
    }

    /// The player's newest AIM-120 on its way: whether its own seeker is on,
    /// and the seconds until then, or until it arrives.
    pub fn player_aim120_clock(&self) -> Option<(bool, f64)> {
        let mine = |m: &&ActiveMissile| m.shooter_id == PLAYER_ID && m.track != MissileTrack::Lost;
        let (m, g) = self
            .missiles
            .iter()
            .filter(mine)
            .filter_map(|m| Some((m, m.radar?)))
            .next_back()?;
        let rel = g.believed_pos_ned_m - m.pos_ned_m;
        let range = rel.length().max(1.0);
        let closing = (m.vel_ned_mps - g.believed_vel_ned_mps).dot(rel / range);
        let to_go = if g.active {
            range
        } else {
            range - SEEKER_RANGE_M
        };
        Some((g.active, to_go.max(0.0) / closing.max(50.0)))
    }

    /// Computes live RWR threats heard by the player from hostile radar emitters
    /// with unobstructed terrain LOS, and from the seekers of AIM-120s. Passive
    /// IR missiles (AIM-9) emit no radar and do not trigger launch warnings.
    pub fn player_rwr_threats<F>(&self, ground_height_m: &F) -> Vec<RwrThreatSim>
    where
        F: Fn(f64, f64) -> f64,
    {
        let p = self.player();
        let att_inv = p.state.att.conjugate();
        let mut out = Vec::new();
        if !p.defence.hears {
            return self.flames_seen(att_inv);
        }
        // First, because the display has room for only so many.
        let told = |m: &&ActiveMissile| p.defence.tells_launch && m.is_heard_by(PLAYER_ID);
        for m in self.missiles.iter().filter(told) {
            let rel = att_inv * (m.pos_ned_m - p.state.pos_ned_m);
            out.push(RwrThreatSim {
                azimuth_rad: rel.y.atan2(rel.x),
                strength: (1.0 - rel.length() / SEEKER_RANGE_M).clamp(0.3, 0.95),
                level: 2,
                symbol: *b"M ",
            });
        }
        out.extend(self.flames_seen(att_inv));
        let time_s = self.sim_time_s + self.wind_ahead_s;
        for (i, s) in self.ships.iter().enumerate() {
            let at = ship_defence::radar_ned_m(s, time_s);
            let rel = at - p.state.pos_ned_m;
            if !p.defence.shows_ships
                || !ship_defence::hostile(s, p.friendly)
                || rel.length() > RWR_HEARS_SHIP_M
                || !has_terrain_los(p.state.pos_ned_m, at, ground_height_m)
            {
                continue;
            }
            let body = att_inv * rel;
            let follows = self.crews.get(i).and_then(Crew::follows) == Some(PLAYER_ID);
            let fired = |m: &ActiveMissile| m.shooter_id == ship_id(i) && m.is_heard_by(PLAYER_ID);
            out.push(RwrThreatSim {
                azimuth_rad: body.y.atan2(body.x),
                strength: (1.0 - rel.length() / RWR_HEARS_SHIP_M).clamp(0.15, 0.95),
                level: u8::from(follows || self.missiles.iter().any(fired)),
                symbol: *b"S ",
            });
        }
        for a in &self.aircraft {
            if a.friendly || !a.is_alive() {
                continue;
            }
            let rel_ned = a.state.pos_ned_m - p.state.pos_ned_m;
            let dist = rel_ned.length();
            if !(1.0..=35_000.0).contains(&dist) {
                continue;
            }
            if !has_terrain_los(p.state.pos_ned_m, a.state.pos_ned_m, ground_height_m) {
                continue;
            }
            let rel_body = att_inv * rel_ned;
            let az = rel_body.y.atan2(rel_body.x);
            let strength = (1.0 - dist / 35_000.0).clamp(0.15, 0.95);
            // Enemy radar looking at player within ~35 deg inside 14 km -> Track, else Search.
            let enemy_to_player = (-rel_ned) / dist;
            let enemy_fwd = (a.state.att * DVec3::X).normalize();
            // It cannot track what it does not see.
            let echo = p.echo();
            let echoes =
                dist < a.radar_range_m() * echo.range_share(rel_ned) && !echo.hides_range(dist);
            let tracking = enemy_fwd.dot(enemy_to_player) > 0.82 && dist < 14_000.0 && echoes;
            out.push(RwrThreatSim {
                azimuth_rad: az,
                strength,
                level: if tracking { 1 } else { 0 },
                symbol: (a.airframe.spec.systems.radar.as_ref()).map_or(*b"A ", |r| r.symbol()),
            });
        }
        out
    }

    /// Missiles that the player's sensor for flames sees and nothing hears.
    fn flames_seen(&self, att_inv: glam::DQuat) -> Vec<RwrThreatSim> {
        let own = self.player().state.pos_ned_m;
        (self.missiles.iter())
            .filter(|m| self.sees_flame(m) && !m.is_heard_by(PLAYER_ID))
            .map(|m| {
                let rel = att_inv * (m.pos_ned_m - own);
                RwrThreatSim {
                    azimuth_rad: rel.y.atan2(rel.x),
                    strength: (1.0 - rel.length() / FLAME_SEEN_M).clamp(0.3, 0.95),
                    level: 2,
                    symbol: *b"F ",
                }
            })
            .collect()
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

    /// Advances the entire combat world by one fixed simulation tick (`dt_s`).
    pub fn step_tick<F>(
        &mut self,
        player_inputs: &ControlInputs,
        player_cmds: &PlayerCombatCommands,
        ground_height_m: &F,
        dt_s: f64,
    ) -> CombatTickEvents
    where
        F: Fn(f64, f64) -> f64,
    {
        self.sim_time_s += dt_s;
        let mut events = CombatTickEvents::default();
        let (wind, time_s) = (self.wind, self.sim_time_s + self.wind_ahead_s);
        self.clouds.drift_to(time_s);
        let air = |p: DVec3| wind.at(p, -p.z - ground_height_m(p.y, -p.x), time_s);

        // Snapshot IR sources before stepping so AI seekers see consistent frame state.
        let ir_pre: Vec<IrAircraftSource> = self
            .aircraft
            .iter()
            .map(CombatAircraft::ir_source)
            .collect();

        // Record pre-step poses for swept projectile collision.
        for ac in &mut self.aircraft {
            ac.prev_pose = ac.pose();
        }

        // Collect decisions & step every aircraft through the real 6-DOF flight model.
        let mut fire_orders: Vec<FireOrder> = Vec::with_capacity(self.aircraft.len());

        for idx in 0..self.aircraft.len() {
            let ac_id = self.aircraft[idx].id;
            let is_player = self.aircraft[idx].is_player;
            let alive = self.aircraft[idx].is_alive();
            let blowing = air(self.aircraft[idx].state.pos_ned_m);
            let mut state = self.aircraft[idx].state;
            self.feel_ground(&mut state);
            // Only a pilot with switches against ice meets it.
            if is_player && !self.follower {
                let at = state.pos_ned_m;
                state.systems.air.in_cloud = self.clouds.are_at(at);
            }
            self.aircraft[idx].state = state;

            if let Remote::Puppet(p) = self.aircraft[idx].remote {
                self.aircraft[idx].state = p.next;
                // Only the whole came with the message.
                self.aircraft[idx].state.twin = None;
                if alive {
                    fire_orders.push(FireOrder {
                        idx,
                        gun: p.firing,
                        ..FireOrder::default()
                    });
                } else {
                    self.aircraft[idx].destroyed_age_s += dt_s;
                }
                continue;
            }

            if !alive {
                self.aircraft[idx].destroyed_age_s += dt_s;
                let mut state = self.aircraft[idx].state;
                let spec = &self.aircraft[idx].airframe.spec;
                let hit = self.step_wreck(spec, &mut state, time_s, ground_height_m, dt_s);
                self.aircraft[idx].state = state;
                events.impacts.extend(hit.map(|h| (ac_id, h)));
                continue;
            }

            let human = match self.aircraft[idx].remote {
                Remote::Pilot(p) => Some((p.inputs, p.cmds)),
                _ => is_player.then_some((*player_inputs, *player_cmds)),
            };
            if let Some((inputs, mut cmds)) = human {
                if !self.aircraft[idx].is_manned() || inputs.eject {
                    cmds = PlayerCombatCommands::default();
                }
                self.aircraft[idx].last_inputs = inputs;
                self.aircraft[idx].answers = Radios::is_set_to_answer(&inputs.panel)
                    && (self.aircraft[idx].state.systems.electrics).powers(Device::Radios);
                let release = self.protect(idx, &inputs.panel, cmds.deploy_flare, dt_s);
                let drop = self.arm(idx, &inputs.panel, &cmds, &mut events, dt_s);
                self.aircraft[idx].radar.follows = cmds.locked_target_id;
                self.sense(idx, &inputs.panel, ground_height_m, dt_s);
                let ac = &mut self.aircraft[idx];
                step_aircraft(
                    &ac.airframe.spec,
                    &mut ac.state,
                    &inputs,
                    blowing,
                    ground_height_m,
                    dt_s,
                );
                if is_player && !self.serves {
                    navigate(&mut self.nav, ac, &inputs.panel, time_s, dt_s);
                }
                let from = ac.prev_pose.pos_ned_m;
                let hit =
                    (self.solids).stop(&ac.airframe.spec, &mut ac.state, from, ground_height_m);
                let rammed = ram(&self.ships, &ac.airframe.spec, &mut ac.state, from, time_s);
                let hit = rammed.or(hit);
                events.impacts.extend(hit.map(|h| (ac_id, h)));
                let seeker = evaluate_seeker(
                    &self.aim9_spec,
                    ac_id,
                    self.aircraft[idx].state.pos_ned_m,
                    self.aircraft[idx].state.vel_ned_mps,
                    self.aircraft[idx].state.att,
                    cmds.locked_target_id,
                    &ir_pre,
                    cmds.master_arm && self.aircraft[idx].armament.seeker_is_cold(),
                    self.aircraft[idx].aim9_count,
                    &self.clouds,
                    ground_height_m,
                );
                // Honest IR guidance: AIM-9 only tracks a target actually locked by its IR seeker.
                fire_orders.push(FireOrder {
                    idx,
                    gun: cmds.master_arm && cmds.fire_gun,
                    aim9: cmds.master_arm && cmds.fire_missile,
                    aim9_target: seeker.locked_target_id,
                    aim120: cmds.fire_aim120.filter(|_| cmds.master_arm),
                    aim120_target: cmds.locked_target_id,
                    // Those after the first leave from where they hang.
                    bomb: drop.then(|| cmds.drop_bomb.unwrap_or_default()),
                    unpowered: !self.aircraft[idx].armament.powered,
                    unready: self.aircraft[idx].armament.warmed < 1.0,
                    fuse_s: inputs
                        .panel
                        .on(Switch::BombFuse)
                        .then(|| fuse_s(&inputs.panel)),
                    flare: release.flare,
                    chaff: release.chaff,
                });
            } else {
                // Honest AI sensing: forward radar scan + 6 km visual sphere. The ground hides
                // from both, clouds only from the eye.
                let own_friendly = self.aircraft[idx].friendly;
                let drone = self.aircraft[idx].ai.as_ref().is_some_and(|ai| ai.drone);
                let own_pos = self.aircraft[idx].state.pos_ned_m;
                let own_vel = self.aircraft[idx].state.vel_ned_mps;
                let own_att = self.aircraft[idx].state.att;
                let hostile_targets: Vec<SensorTarget> = self
                    .aircraft
                    .iter()
                    .filter(|other| {
                        !drone
                            && other.friendly != own_friendly
                            && other.is_manned()
                            && !other.safe
                            && other.state.agl_m >= 80.0
                    })
                    .map(CombatAircraft::sensor_target)
                    .collect();
                let radar_seen = scan_radar(
                    own_pos,
                    own_vel,
                    own_att,
                    &hostile_targets,
                    None,
                    &self.aircraft[idx].radar_volume(false),
                    ground_height_m,
                );
                // One that is followed by a radar turns to it.
                let follower = self.follower_of(ac_id).filter(|_| !drone);
                let nearest_enemy = hostile_targets
                    .iter()
                    .filter(|t| {
                        let on_radar = radar_seen.iter().any(|c| c.id == t.id);
                        let visual = (t.pos_ned_m - own_pos).length() <= 6_000.0
                            && self.clouds.let_see(own_pos, t.pos_ned_m, ground_height_m);
                        on_radar || visual || follower == Some(t.id)
                    })
                    .min_by(|a, b| {
                        (a.pos_ned_m - own_pos)
                            .length_squared()
                            .total_cmp(&(b.pos_ned_m - own_pos).length_squared())
                    })
                    .map(|e| (e.id, e.pos_ned_m, e.vel_ned_mps));

                // Visual missile-plume spotting only within 4.5 km if nothing hides it.
                // One that is heard is no heat seeker: a break against those would turn
                // the jet back into its view.
                let incoming_missile = self
                    .missiles
                    .iter()
                    .filter(|m| {
                        !drone
                            && m.shooter_id != ac_id
                            && !m.is_heard_by(ac_id)
                            && (m.pos_ned_m - own_pos).length() <= 4_500.0
                            && self.clouds.let_see(own_pos, m.pos_ned_m, ground_height_m)
                    })
                    .min_by(|a, b| {
                        (a.pos_ned_m - own_pos)
                            .length_squared()
                            .total_cmp(&(b.pos_ned_m - own_pos).length_squared())
                    })
                    .map(|m| m.pos_ned_m);

                let heard_missile = self.heard_missile(ac_id).filter(|_| !drone);
                let aim120_ready = nearest_enemy
                    .and_then(|(id, _, _)| self.aircraft_by_id(id))
                    .is_some_and(|t| {
                        self.good_aim120_shot(&self.aircraft[idx], t, ground_height_m)
                    });

                let seeker = evaluate_seeker(
                    &self.aim9_spec,
                    ac_id,
                    own_pos,
                    own_vel,
                    own_att,
                    nearest_enemy.map(|(id, _, _)| id),
                    &ir_pre,
                    true,
                    self.aircraft[idx].aim9_count,
                    &self.clouds,
                    ground_height_m,
                );

                let sit = AiSituation {
                    target_pos_ned: nearest_enemy.map(|(_, p, _)| p),
                    target_vel_ned: nearest_enemy.map(|(_, _, v)| v),
                    incoming_missile_pos_ned: incoming_missile,
                    radar_missile_pos_ned: heard_missile,
                    aim120_ready,
                    seeker,
                    // It does not see the target's turn coming, so turning is a defence.
                    gun_aim_ned: nearest_enemy
                        .filter(|(_, p, _)| (*p - own_pos).length() < 1_800.0)
                        .and_then(|(_, p, v)| {
                            let target = GunTarget {
                                pos_ned_m: p,
                                vel_ned_mps: v,
                                acc_ned_mps2: DVec3::ZERO,
                            };
                            solve_gun_lead(
                                &self.gun_spec,
                                &self.aircraft[idx].pose(),
                                &target,
                                blowing,
                            )
                        })
                        .map(|(aim, _)| aim),
                    gun_rounds: self.aircraft[idx].gun.rounds_left,
                    aim9_count: self.aircraft[idx].aim9_count,
                    flares: self.aircraft[idx].flares_left,
                };

                let dec = {
                    let state_copy = self.aircraft[idx].state;
                    let pilot = self.aircraft[idx].ai.as_mut();
                    pilot.map(|p| p.step(&state_copy, &sit, ground_height_m, dt_s))
                };
                if let Some(mut d) = dec {
                    if !drone {
                        let near = self.aircraft.iter().filter(|o| o.id != ac_id);
                        let near = near.map(|o| (o.state.pos_ned_m, o.state.vel_ned_mps));
                        keep_clear(&self.aircraft[idx].state, near, &mut d.controls);
                    }
                    // AI pilots tire as the player does, and ease off as they grey out.
                    let strain = self.aircraft[idx].state.pilot_g_effect.max(0.0);
                    if d.controls.pitch > 0.0 {
                        d.controls.pitch *= 1.0 - 0.6 * strain;
                    }
                    self.aircraft[idx].last_inputs = d.controls;
                    let ac = &mut self.aircraft[idx];
                    step_aircraft(
                        &ac.airframe.spec,
                        &mut ac.state,
                        &d.controls,
                        blowing,
                        ground_height_m,
                        dt_s,
                    );
                    let from = ac.prev_pose.pos_ned_m;
                    let hit =
                        (self.solids).stop(&ac.airframe.spec, &mut ac.state, from, ground_height_m);
                    let rammed = ram(&self.ships, &ac.airframe.spec, &mut ac.state, from, time_s);
                    let hit = rammed.or(hit);
                    events.impacts.extend(hit.map(|h| (ac_id, h)));
                    let ac = &self.aircraft[idx];
                    let left = f64::from(ac.aim120_count % 2) * 2.0 - 1.0;
                    let pylon = match ac.airframe.bays {
                        Some(_) => AI_BAY_BODY_M,
                        None => AI_PYLON_BODY_M,
                    };
                    fire_orders.push(FireOrder {
                        idx,
                        gun: d.weapons.fire_gun,
                        aim9: d.weapons.fire_missile,
                        aim9_target: seeker.locked_target_id,
                        aim120: d
                            .weapons
                            .fire_aim120
                            .then_some(pylon * DVec3::new(1.0, -left, 1.0)),
                        aim120_target: nearest_enemy.map(|(id, _, _)| id),
                        bomb: None,
                        unpowered: false,
                        unready: false,
                        fuse_s: None,
                        flare: d.weapons.deploy_flare,
                        chaff: d.weapons.deploy_flare,
                    });
                }
            }
        }

        let mut wrecks = std::mem::take(&mut self.wrecks);
        for w in &mut wrecks {
            w.prev_pose = w.pose();
            let spec = &w.airframe.spec;
            if !w.is_alive() {
                w.destroyed_age_s += dt_s;
                self.step_wreck(spec, &mut w.state, time_s, ground_height_m, dt_s);
                continue;
            }
            // Its pilot has left it, and it flies on by itself.
            let (from, blowing) = (w.state.pos_ned_m, air(w.state.pos_ned_m));
            self.feel_ground(&mut w.state);
            let hands_off = ControlInputs::default();
            step_aircraft(
                spec,
                &mut w.state,
                &hands_off,
                blowing,
                ground_height_m,
                dt_s,
            );
            let hit = self.solids.stop(spec, &mut w.state, from, ground_height_m);
            if let Some(hit) = ram(&self.ships, spec, &mut w.state, from, time_s).or(hit) {
                hit.harm(&mut w.damage);
            }
            if let Some(exp) = step_damage(&mut w.state, &mut w.damage, dt_s) {
                self.record_explosion(exp, &mut events);
            }
        }
        self.wrecks = wrecks;
        if !self.follower {
            self.crash_together(&mut events);
        }
        self.step_aftermath(time_s, ground_height_m, dt_s);

        // Execute gun fire, missile launches and flare dispensing.
        for order in fire_orders {
            let idx = order.idx;
            let ac = &mut self.aircraft[idx];
            let order = FireOrder {
                gun: order.gun && !order.unpowered,
                aim9: order.aim9
                    && !order.unpowered
                    && (!ac.hangs_stores() || ac.stores.next(StoreKind::Aim9m, false).is_some()),
                aim120: order.aim120.filter(|_| !order.unpowered && !order.unready),
                ..order
            };
            let (aim9, aim120) = ac.waiting.pass(
                ac.airframe.bays.as_ref(),
                &mut ac.state.bays,
                order.aim9 && ac.aim9_count > 0,
                order
                    .aim120
                    .filter(|_| ac.aim120_count > 0 && order.aim120_target.is_some()),
            );
            let may_drop = !ac.hangs_stores()
                || (!ac.state.gear.weight_on_wheels && ac.stores.count(StoreKind::Mk82) > 0);
            let bomb = ac.waiting.pass_bomb(
                ac.airframe.bays.as_ref(),
                &mut ac.state.bays,
                order.bomb.filter(|_| may_drop),
            );
            let order = FireOrder {
                aim9,
                aim120,
                bomb,
                ..order
            };
            let systems = &ac.airframe.spec.systems;
            if ac.state.systems.moves(systems, Consumer::WeaponBays) {
                ac.state.bays.step(dt_s);
            }
            self.throw_off(idx, &mut events, dt_s);
            if !self.follower {
                let rules = self.aircraft[idx].last_inputs.rules;
                self.step_failures(idx, rules, dt_s);
            }
            if !self.follower
                && let Some(from) = order.aim120
            {
                let fired = self.launch_aim120(idx, from, order.aim120_target, ground_height_m);
                events.player_missile_launched |= fired && self.aircraft[idx].is_player;
            }
            let ac = &mut self.aircraft[idx];
            let pose_start = ac.prev_pose;
            let pose_end = ac.pose();
            let systems = &ac.state.systems.hydraulics;
            ac.gun.drive = systems.power(&ac.airframe.spec.systems.hydraulics, Consumer::Gun);
            let (emitted, recoil_n) = step_gun_fire(
                &self.gun_spec,
                &mut ac.gun,
                order.gun
                    && ac
                        .state
                        .systems
                        .moves(&ac.airframe.spec.systems, Consumer::Gun),
                pose_start,
                pose_end,
                &mut self.next_proj_id,
                &mut self.projectiles,
                dt_s,
            );
            if emitted > 0 && recoil_n.abs() > 0.0 {
                let dv_body_x = recoil_n / ac.state.total_mass_kg(&ac.airframe.spec) * dt_s;
                ac.state.vel_ned_mps += ac.state.att * DVec3::new(dv_body_x, 0.0, 0.0);
            }
            if ac.is_player && emitted > 0 {
                events.player_gun_fired = true;
            }
            if order.aim9 && !self.follower && ac.aim9_count > 0 {
                ac.aim9_count -= 1;
                if ac.hangs_stores()
                    && let Some(i) = ac.stores.next(StoreKind::Aim9m, false)
                {
                    ac.drop_slot(i);
                }
                let rail_side = ac.next_rail_side;
                ac.next_rail_side = -ac.next_rail_side;
                let seed = self.rng.next_u64();
                self.missiles.push(ActiveMissile::launch(
                    self.next_missile_id,
                    ac.id,
                    order.aim9_target,
                    ac.state.pos_ned_m,
                    ac.state.vel_ned_mps,
                    ac.state.att,
                    rail_side * ac.airframe.rail_half_span_m,
                    seed,
                ));
                self.next_missile_id += 1;
                if ac.is_player {
                    events.player_missile_launched = true;
                }
            }
            if let Some(at) = order.bomb
                && !self.follower
            {
                let second = ac.armament.second_way();
                let hangs = ac.hangs_stores();
                let slot = (ac.stores.next(StoreKind::Mk82, second))
                    .filter(|_| hangs && !ac.state.gear.weight_on_wheels)
                    .and_then(|i| ac.drop_slot(i));
                let at = slot.map_or(at, |s| s.pos_body_m);
                if hangs && slot.is_none() && ac.is_player && ac.stores.count(StoreKind::Mk82) > 0 {
                    events.player_refused = Some(Refusal::Hung);
                }
                if !hangs || slot.is_some() {
                    let (pos, vel, att) = (ac.state.pos_ned_m, ac.state.vel_ned_mps, ac.state.att);
                    let mut bomb = Bomb::release(&self.bomb_spec, ac.id, at, pos, vel, att)
                        .with_id(self.next_bomb_id);
                    if let Some(s) = order.fuse_s {
                        bomb = bomb.fused(s);
                    }
                    if ac.last_inputs.panel.on(Switch::AuxiliaryRelease) {
                        bomb = bomb.unpushed(&self.bomb_spec);
                    }
                    self.next_bomb_id += 1;
                    self.bombs.push(bomb);
                    if ac.is_player {
                        events.player_bomb_dropped = true;
                    }
                }
            }
            if (order.flare || order.chaff) && !self.follower && ac.flares_left > 0 {
                ac.flares_left -= 1;
                self.flares.extend(order.flare.then(|| {
                    Flare::dispense(
                        self.next_flare_id,
                        ac.id,
                        ac.state.pos_ned_m,
                        ac.state.vel_ned_mps,
                        ac.state.att,
                        &mut self.rng,
                    )
                }));
                self.chaff.extend(order.chaff.then(|| {
                    drop_chaff(
                        self.next_flare_id,
                        ac.state.pos_ned_m,
                        ac.state.vel_ned_mps,
                        ac.state.att,
                    )
                }));
                self.next_flare_id += 1;
                if ac.is_player {
                    events.player_flare_deployed = true;
                }
            }
        }

        // Step projectiles and resolve swept hits against all live aircraft.
        self.keeps_history |= self
            .aircraft
            .iter()
            .any(|a| !matches!(a.remote, Remote::None));
        if self.keeps_history {
            for ac in &mut self.aircraft {
                let pose = ac.pose();
                ac.history.push(pose);
            }
        }
        self.defend_ships(time_s, ground_height_m, &mut events);
        // To shells and bombs a deck is ground.
        let ships = std::mem::take(&mut self.ships);
        let decks = Decks::at(&ships, time_s);
        let or_deck_m = |x: f64, z: f64| decks.over(x, z, ground_height_m(x, z));
        let gun_hits = self.step_shells(&air, &or_deck_m, &mut events.ground_impacts, dt_s);
        let landed = if self.follower {
            Vec::new()
        } else {
            step_bombs(&self.bomb_spec, &mut self.bombs, &air, &or_deck_m, dt_s)
        };
        self.ships = ships;
        self.strike_ships(&mut events, time_s);
        if self.follower {
            events.gun_hits = gun_hits;
            let me = self.player();
            let (mut state, damage) = (me.state, me.damage);
            self.wear(&mut state, &damage, dt_s);
            self.player_mut().state = state;
            step_flares(&mut self.flares, &air, ground_height_m, dt_s);
            self.age_explosions(dt_s);
            return events;
        }
        for (id, impact) in &events.impacts {
            if let Some(ac) = self.aircraft.iter_mut().find(|a| a.id == *id) {
                impact.harm(&mut ac.damage);
            }
        }
        self.strike_ground_targets(&mut events);
        self.land_bombs(landed, time_s, &mut events);
        for hit in &gun_hits {
            if hit.shooter_id == PLAYER_ID {
                self.player_hits += 1;
            }
            if let Some(ac) = self.aircraft.iter_mut().find(|a| a.id == hit.target_id) {
                let was_alive = ac.is_alive();
                if let Some(exp) = apply_gun_hit(
                    hit,
                    &ac.airframe.spec.systems.inside,
                    &mut ac.state,
                    &mut ac.damage,
                    &mut self.rng,
                ) {
                    if was_alive && hit.shooter_id == PLAYER_ID && !ac.friendly {
                        self.player_kills += 1;
                    }
                    self.record_explosion(exp, &mut events);
                }
            }
        }
        events.gun_hits = gun_hits;

        // Step flares, chaff & missiles.
        step_flares(&mut self.flares, &air, ground_height_m, dt_s);
        step_chaff(&mut self.chaff, &air, dt_s);
        let ir_post: Vec<IrAircraftSource> = self
            .aircraft
            .iter()
            .map(CombatAircraft::ir_source)
            .collect();
        let links: Vec<(u32, u32)> = self
            .missiles
            .iter()
            .filter_map(|m| {
                Some((
                    m.shooter_id,
                    m.radar.filter(|g| !g.active || g.needs_light)?.target_id,
                ))
            })
            .filter(|&(shooter, target)| {
                if let Some(ship) = ship_of(shooter) {
                    let jet = self.aircraft_by_id(target).map(CombatAircraft::ir_source);
                    return self.ships.get(ship).zip(jet).is_some_and(|(s, j)| {
                        ship_defence::radar_sees(s, &j, time_s, ground_height_m)
                    });
                }
                let pair = self
                    .aircraft_by_id(shooter)
                    .zip(self.aircraft_by_id(target));
                pair.is_some_and(|(a, b)| Self::radar_sees(a, b, ground_height_m))
            })
            .collect();
        let dets = step_missiles(
            &MissileScene {
                aim9: &self.aim9_spec,
                aim120: &self.aim120_spec,
                ship: &self.ship_missile_spec,
                targets: &ir_post,
                flares: &self.flares,
                chaff: &self.chaff,
                links: &links,
                clouds: &self.clouds,
            },
            &mut self.missiles,
            &air,
            ground_height_m,
            dt_s,
        );
        for det in &dets {
            if let Some((tid, dist)) = det.hit_target {
                if det.shooter_id == PLAYER_ID {
                    self.player_hits += 1;
                }
                self.record_explosion(
                    ExplosionEvent {
                        pos_ned_m: det.pos_ned_m,
                        radius_m: 14.0,
                        is_aircraft_kill: false,
                    },
                    &mut events,
                );
                if let Some(ac) = self.aircraft.iter_mut().find(|a| a.id == tid) {
                    let was_alive = ac.is_alive();
                    if let Some(exp) = apply_missile_blast(
                        (det.pos_ned_m, dist),
                        det.blast_radius_m,
                        &ac.airframe.spec.systems.inside,
                        &mut ac.state,
                        &mut ac.damage,
                        &mut self.rng,
                    ) {
                        if was_alive && det.shooter_id == PLAYER_ID && !ac.friendly {
                            self.player_kills += 1;
                        }
                        self.record_explosion(exp, &mut events);
                    }
                }
            } else {
                self.record_explosion(
                    ExplosionEvent {
                        pos_ned_m: det.pos_ned_m,
                        radius_m: 8.0,
                        is_aircraft_kill: false,
                    },
                    &mut events,
                );
            }
        }
        events.missile_detonations = dets;

        // Advance ongoing fires / fuel leaks / ground crashes.
        for idx in 0..self.aircraft.len() {
            let exp = {
                let ac = &mut self.aircraft[idx];
                step_over_g(&ac.airframe.spec.limits, &mut ac.state, dt_s);
                step_damage(&mut ac.state, &mut ac.damage, dt_s)
            };
            if let Some(e) = exp {
                self.record_explosion(e, &mut events);
            }
        }

        self.age_explosions(dt_s);
        events
    }

    /// Lets every warship that has a reason shoot at the jets around it. A
    /// follower only shows the guns: the server sends the missiles.
    fn defend_ships<F>(&mut self, time_s: f64, ground_height_m: &F, events: &mut CombatTickEvents)
    where
        F: Fn(f64, f64) -> f64,
    {
        if self.crews.len() != self.ships.len() {
            self.crews = Crew::all(&self.ships);
        }
        let angry = |s: &Ship| {
            [true, false]
                .iter()
                .any(|side| ship_defence::hostile(s, *side))
        };
        if !self.ships.iter().any(angry) {
            return;
        }
        let intruders: Vec<Intruder> = self
            .aircraft
            .iter()
            .filter(|a| a.is_manned() && !a.safe)
            .map(|a| Intruder {
                seen: a.ir_source(),
                friendly: a.friendly,
                grounded: a.state.gear.weight_on_wheels,
            })
            .collect();
        let mut crews = std::mem::take(&mut self.crews);
        for (i, crew) in crews.iter_mut().enumerate() {
            let ship = &self.ships[i];
            let at = ship_defence::radar_ned_m(ship, time_s);
            let watch = Watch {
                intruders: &intruders,
                missiles: &self.missiles,
                time_s,
                wind_ned_mps: self.wind.at(at, -at.z, time_s),
                ground_height_m,
            };
            ship_defence::step_guns(
                i,
                ship,
                crew,
                &watch,
                &self.ship_gun_spec,
                &mut self.next_proj_id,
                &mut self.projectiles,
            );
            if self.follower {
                continue;
            }
            if let Some(m) = ship_defence::step_launcher(i, ship, crew, &watch) {
                let id = self.next_missile_id;
                self.missiles.push(m.numbered(id, self.rng.next_u64()));
                self.next_missile_id += 1;
                events.ship_launches.push(i);
            }
        }
        self.crews = crews;
    }

    /// Makes all ships whole again, with full launchers.
    pub fn renew_ships(&mut self) {
        for s in &mut self.ships {
            s.harm = Harm::default();
        }
        self.crews.clear();
    }

    /// Fires an AIM-120 from this place on aircraft `idx`, if it has one and
    /// its radar sees the target.
    fn launch_aim120<F>(
        &mut self,
        idx: usize,
        from_body_m: DVec3,
        target_id: Option<u32>,
        ground_height_m: &F,
    ) -> bool
    where
        F: Fn(f64, f64) -> f64,
    {
        let own = &self.aircraft[idx];
        let target = target_id.and_then(|id| self.aircraft_by_id(id));
        let Some(target) = target.filter(|t| {
            own.aim120_count > 0
                && (!own.hangs_stores() || own.stores.next(StoreKind::Aim120c, false).is_some())
                && !own.state.gear.weight_on_wheels
                && t.id != own.id
                && Self::radar_sees(own, t, ground_height_m)
        }) else {
            return false;
        };
        let st = &own.state;
        self.missiles.push(ActiveMissile::launch_radar(
            self.next_missile_id,
            own.id,
            &target.ir_source(),
            from_body_m,
            (st.pos_ned_m, st.vel_ned_mps, st.att),
        ));
        self.next_missile_id += 1;
        let ac = &mut self.aircraft[idx];
        ac.aim120_count -= 1;
        if ac.hangs_stores()
            && let Some(i) = ac.stores.next(StoreKind::Aim120c, false)
        {
            ac.drop_slot(i);
        }
        true
    }

    /// Ages visual explosion records.
    fn age_explosions(&mut self, dt_s: f64) {
        for e in &mut self.explosions {
            e.age_s += dt_s;
        }
        self.explosions.retain(|e| e.age_s < e.duration_s);
    }

    /// Moves every shell and finds what it hits. Shells of a pilot on another
    /// machine meet the other aircraft where that pilot sees them.
    fn step_shells<F, W>(
        &mut self,
        air: &W,
        ground_height_m: &F,
        ground_impacts: &mut Vec<GroundImpact>,
        dt_s: f64,
    ) -> Vec<ProjectileHit>
    where
        F: Fn(f64, f64) -> f64,
        W: Fn(DVec3) -> DVec3,
    {
        let lags: Vec<(u32, f64)> = self
            .aircraft
            .iter()
            .filter_map(|a| match a.remote {
                Remote::Pilot(p) if p.view_lag_ticks > 0.0 => Some((a.id, p.view_lag_ticks)),
                _ => None,
            })
            .collect();
        let mut rest = std::mem::take(&mut self.projectiles);
        let mut hits = Vec::new();
        for (shooter, lag) in lags {
            if !rest.iter().any(|p| p.shooter_id == shooter) {
                continue;
            }
            let (mut own, others): (Vec<_>, Vec<_>) =
                rest.into_iter().partition(|p| p.shooter_id == shooter);
            rest = others;
            let targets = self.hit_targets(lag);
            hits.extend(step_projectiles(
                &self.gun_spec,
                &mut own,
                &targets,
                air,
                ground_height_m,
                ground_impacts,
                dt_s,
            ));
            self.projectiles.append(&mut own);
        }
        let targets = self.hit_targets(0.0);
        hits.extend(step_projectiles(
            &self.gun_spec,
            &mut rest,
            &targets,
            air,
            ground_height_m,
            ground_impacts,
            dt_s,
        ));
        self.projectiles.append(&mut rest);
        hits
    }

    /// Live aircraft as shells meet them, `lag_ticks` in the past.
    fn hit_targets(&self, lag_ticks: f64) -> Vec<HitTarget<'_>> {
        self.aircraft
            .iter()
            .filter(|a| a.is_alive() && !a.safe)
            .filter_map(|a| {
                let (pose_start, pose_end) = if lag_ticks > 0.0 {
                    (
                        a.history.before(lag_ticks + 1.0)?,
                        a.history.before(lag_ticks)?,
                    )
                } else {
                    (a.prev_pose, a.pose())
                };
                Some(HitTarget {
                    id: a.id,
                    pose_start,
                    pose_end,
                    bounding_radius_m: 11.0,
                    volumes: &a.airframe.hit_volumes,
                })
            })
            .collect()
    }

    /// Turns rounds that went through a target on their way into the ground
    /// into hits on that target.
    fn strike_ground_targets(&mut self, events: &mut CombatTickEvents) {
        // A round that enters a target leaves it into the ground close by.
        const BACK_S: f64 = 0.04;
        let mut wrecked = Vec::new();
        let targets = &mut self.ground_targets;
        events.ground_impacts.retain(|hit| {
            let from = hit.pos_ned_m - hit.vel_ned_mps * BACK_S;
            for t in targets.iter_mut() {
                if (t.pos_ned_m - hit.pos_ned_m).length_squared() > 80.0 * 80.0 {
                    continue;
                }
                if let Some(f) = t.crossed_by(from, hit.pos_ned_m) {
                    events.target_hits.push(from.lerp(hit.pos_ned_m, f));
                    if t.hit_by_round() {
                        wrecked.push(t.pos_ned_m);
                    }
                    if hit.shooter_id == PLAYER_ID {
                        self.player_hits += 1;
                    }
                    return false;
                }
            }
            true
        });
        for at in wrecked {
            self.explode_vehicle(at, events);
        }
    }

    fn explode_vehicle(&mut self, at: DVec3, events: &mut CombatTickEvents) {
        let exp = ExplosionEvent {
            pos_ned_m: at - DVec3::Z * 1.5,
            radius_m: 9.0,
            is_aircraft_kill: false,
        };
        self.record(exp, ExplosionKind::Vehicle, events);
    }

    /// Lets the rounds of this tick that ended on a ship hurt it.
    fn strike_ships(&mut self, events: &mut CombatTickEvents, time_s: f64) {
        let hits = &mut self.player_hits;
        let count = |shooter| *hits += u32::from(shooter == PLAYER_ID);
        let decides = !self.follower;
        for i in strike_with_rounds(&mut self.ships, events, time_s, decides, count) {
            self.explode_ship(i, time_s, events);
        }
    }

    /// The blow that sinks a ship.
    fn explode_ship(&mut self, i: usize, time_s: f64, events: &mut CombatTickEvents) {
        if let Some(s) = self.ships.get(i) {
            let on_ship = DVec3::from(s.harm.fire_m.unwrap_or_default().map(f64::from));
            let exp = ExplosionEvent {
                pos_ned_m: frames::render_to_ned_pos(s.pose(time_s).world(on_ship)),
                radius_m: SHIP_BLAST_M.min(1.5 * s.kind.half_length_m()),
                is_aircraft_kill: false,
            };
            self.record(exp, ExplosionKind::Vehicle, events);
        }
    }

    /// Applies the blast of the bombs that landed.
    fn land_bombs(&mut self, landed: Vec<BombImpact>, time_s: f64, events: &mut CombatTickEvents) {
        for impact in landed {
            let to = |t: &GroundTarget| (t.pos_ned_m - impact.pos_ned_m).length();
            let whole = self.ground_targets.iter().filter(|t| !t.destroyed());
            let miss_m = whole
                .map(to)
                .chain(nearest_m(&self.ships, impact.pos_ned_m, time_s))
                .min_by(f64::total_cmp)
                .filter(|d| *d < BOMB_SCORE_RANGE_M);
            let mut destroyed = 0;
            if impact.armed {
                let exp = ExplosionEvent {
                    pos_ned_m: impact.pos_ned_m,
                    radius_m: self.bomb_spec.fireball_radius_m,
                    is_aircraft_kill: false,
                };
                self.record(exp, ExplosionKind::Bomb, events);
                let radius = self.bomb_spec.blast_radius_m;
                let mut wrecked = Vec::new();
                for t in &mut self.ground_targets {
                    let d = (t.pos_ned_m - impact.pos_ned_m).length();
                    if t.hit_by_blast(d, radius) {
                        wrecked.push(t.pos_ned_m);
                    }
                }
                let sunk = strike_with_bomb(&mut self.ships, &impact, time_s);
                destroyed = (wrecked.len() + sunk.len()) as u32;
                for at in wrecked {
                    self.explode_vehicle(at, events);
                }
                for i in sunk {
                    self.explode_ship(i, time_s, events);
                }
                for i in 0..self.aircraft.len() {
                    let ac = &mut self.aircraft[i];
                    if !ac.is_alive() || ac.safe {
                        continue;
                    }
                    let d = (ac.state.pos_ned_m - impact.pos_ned_m).length();
                    if d > radius {
                        continue;
                    }
                    let target_id = ac.id;
                    let blown = apply_missile_blast(
                        (impact.pos_ned_m, d),
                        radius,
                        &ac.airframe.spec.systems.inside,
                        &mut ac.state,
                        &mut ac.damage,
                        &mut self.rng,
                    );
                    events
                        .bomb_hits
                        .push((impact.shooter_id, target_id, impact.pos_ned_m));
                    if let Some(exp) = blown {
                        if impact.shooter_id == PLAYER_ID && !ac.friendly {
                            self.player_kills += 1;
                        }
                        self.record_explosion(exp, events);
                    }
                }
            }
            if !impact.aimed {
                continue;
            }
            events.bomb_results.push(BombResult {
                impact,
                miss_m,
                destroyed,
            });
        }
    }

    fn record_explosion(&mut self, exp: ExplosionEvent, events: &mut CombatTickEvents) {
        let kind = if exp.is_aircraft_kill {
            ExplosionKind::Aircraft
        } else {
            ExplosionKind::Missile
        };
        self.record(exp, kind, events);
    }

    fn record(&mut self, exp: ExplosionEvent, kind: ExplosionKind, events: &mut CombatTickEvents) {
        self.explosions.push(ActiveExplosion {
            kind,
            pos_ned_m: exp.pos_ned_m,
            radius_m: exp.radius_m,
            age_s: 0.0,
            duration_s: kind.duration_s(),
        });
        events.explosions.push(exp);
    }
}

#[cfg(test)]
mod tests {
    use crate::aircraft::AircraftSpec;
    use std::path::PathBuf;

    use super::*;
    use crate::SIM_DT_S;
    use crate::missile::MissileTrack;
    use glam::DQuat;

    fn load_f16c() -> AircraftSpec {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        AircraftSpec::load(&manifest.join("../../data/aircraft/f16c/aircraft.ron"))
            .expect("load f16c spec")
    }

    /// A client that forgets a part of this is corrected again and again.
    #[test]
    fn a_leaking_burning_jet_flies_the_same_for_the_server_and_a_follower() {
        let spec = load_f16c();
        let ground = |_: f64, _: f64| 0.0;
        let start = AircraftState::airborne(&spec, DVec3::NEG_Z * 3_500.0, 0.0, 250.0, 0.65, 0.85);
        let world = |follower| {
            let mut w = CombatWorld::new(spec.clone(), start, 42);
            w.follower = follower;
            w.player_mut().damage.fuel_leak_kg_s = 3.0;
            w.player_mut().damage.on_fire = true;
            w
        };
        let (mut server, mut client) = (world(false), world(true));
        let (inputs, cmds) = (
            ControlInputs {
                throttle: 0.8,
                pitch: 0.2,
                ..ControlInputs::default()
            },
            PlayerCombatCommands::default(),
        );
        let mut again = client.player().state;
        for _ in 0..240 {
            let time_s = client.sim_time_s + SIM_DT_S;
            client.fly_alone(&mut again, &inputs, time_s, &ground, SIM_DT_S);
            client.wear(&mut again, &client.player().damage, SIM_DT_S);
            server.step_tick(&inputs, &cmds, &ground, SIM_DT_S);
            client.step_tick(&inputs, &cmds, &ground, SIM_DT_S);
        }
        let truth = server.player().state;
        assert!(truth.engine.health < 0.9 && truth.fuel_kg < start.fuel_kg - 5.0);
        assert_eq!(client.player().state, truth);
        assert_eq!(again, truth);
    }

    #[test]
    fn combat_world_is_deterministic_and_resolves_aim9_kill() {
        let spec = load_f16c();
        let ground = |_: f64, _: f64| 0.0;

        let run_once = || {
            let player = AircraftState::airborne(
                &spec,
                DVec3::new(0.0, 0.0, -3500.0),
                0.0,
                250.0,
                0.65,
                0.85,
            );
            let mut world = CombatWorld::new(spec.clone(), player, 42);
            let bandit = AircraftState::airborne(
                &spec,
                DVec3::new(1800.0, 0.0, -3500.0),
                0.0,
                230.0,
                0.65,
                1.0,
            );
            let bandit_id =
                world.spawn_ai("BANDIT 1", false, bandit, DVec3::new(1800.0, 0.0, -3500.0));
            // Give bandit 0 flares so this test verifies a deterministic AIM-9 kill end-to-end.
            world.aircraft[1].flares_left = 0;

            let inputs = ControlInputs {
                throttle: 0.85,
                ..ControlInputs::default()
            };
            for step in 0..(10 * 120) {
                let cmds = PlayerCombatCommands {
                    master_arm: true,
                    fire_gun: step < 40,
                    fire_missile: step == 5,
                    fire_aim120: None,
                    deploy_flare: false,
                    drop_bomb: None,
                    locked_target_id: Some(bandit_id),
                };
                world.step_tick(&inputs, &cmds, &ground, SIM_DT_S);
            }
            (
                world.player_kills,
                world.aircraft[1].damage.destroyed,
                world.aircraft[0].state.pos_ned_m,
            )
        };

        let (kills_a, dead_a, pos_a) = run_once();
        let (kills_b, dead_b, pos_b) = run_once();
        assert_eq!(kills_a, 1, "expected player AIM-9 kill");
        assert!(dead_a, "expected bandit destroyed");
        assert_eq!(kills_a, kills_b);
        assert_eq!(dead_a, dead_b);
        assert_eq!(pos_a, pos_b, "CombatWorld must be bit-exact deterministic");
    }

    fn flying(spec: &AircraftSpec, pos: DVec3, heading_deg: f64, mps: f64) -> AircraftState {
        AircraftState::airborne(spec, pos, heading_deg.to_radians(), mps, 0.65, 0.85)
    }

    #[test]
    fn a_bomb_lands_on_the_predicted_point_and_wrecks_the_truck_there() {
        use crate::bombs::predict_impact;
        use crate::ground::GroundTargetKind;
        let spec = load_f16c();
        let ground = |_: f64, _: f64| 100.0;
        let start = flying(&spec, DVec3::new(0.0, 0.0, -1_600.0), 0.0, 240.0);
        let mut world = CombatWorld::new(spec, start, 5);
        let inputs = ControlInputs {
            throttle: 0.85,
            ..ControlInputs::default()
        };
        let rack = DVec3::new(-0.3, 0.15, 1.257);
        for _ in 0..120 {
            world.step_tick(&inputs, &PlayerCombatCommands::default(), &ground, SIM_DT_S);
        }
        let st = &world.player().state;
        let (pos, vel, att) = (st.pos_ned_m, st.vel_ned_mps, st.att);
        let cross = predict_impact(
            &world.bomb_spec,
            rack,
            pos,
            vel,
            att,
            &|_| DVec3::ZERO,
            &ground,
        )
        .expect("lands");
        let truck = cross.pos_ned_m + DVec3::new(9.0, 0.0, 0.0);
        let far = cross.pos_ned_m + DVec3::new(400.0, 0.0, 0.0);
        for at in [truck, far] {
            let t = GroundTarget::new(GroundTargetKind::Truck, at, 0.4);
            world.ground_targets.push(t);
        }
        let mut result = None;
        for tick in 0..(40 * 120) {
            let cmds = PlayerCombatCommands {
                master_arm: true,
                drop_bomb: (tick == 0).then_some(rack),
                ..PlayerCombatCommands::default()
            };
            let ev = world.step_tick(&inputs, &cmds, &ground, SIM_DT_S);
            assert_eq!(ev.player_bomb_dropped, tick == 0);
            result = result.or(ev.bomb_results.first().copied());
        }
        let r = result.expect("landed");
        let off = r.impact.pos_ned_m.distance(cross.pos_ned_m);
        assert!(off < 5.0, "{off:.1} m from the cross");
        assert!(r.impact.armed);
        assert!((r.miss_m.expect("scored") - 9.0).abs() < 5.0);
        assert_eq!(r.destroyed, 1);
        assert!(world.ground_targets[0].destroyed());
        assert!(!world.ground_targets[1].destroyed());
        assert!(world.player().is_alive(), "dropped from high enough");
    }

    #[test]
    fn a_bomb_needs_master_arm_and_its_blast_does_not_spare_a_low_jet() {
        let spec = load_f16c();
        let mut world = CombatWorld::new(
            spec.clone(),
            flying(&spec, DVec3::new(0.0, 0.0, -900.0), 0.0, 230.0),
            5,
        );
        let ground = |_: f64, _: f64| 0.0;
        let safe = PlayerCombatCommands {
            drop_bomb: Some(DVec3::ZERO),
            ..PlayerCombatCommands::default()
        };
        world.step_tick(&ControlInputs::default(), &safe, &ground, SIM_DT_S);
        assert!(world.bombs.is_empty());
        // One about to land, armed, 25 m under the jet.
        let mut low = CombatWorld::new(
            spec.clone(),
            flying(&spec, DVec3::new(0.0, 0.0, -26.0), 0.0, 230.0),
            5,
        );
        let mut bomb = Bomb::release(
            &low.bomb_spec,
            PLAYER_ID,
            DVec3::new(0.0, 0.0, 25.5),
            low.player().state.pos_ned_m,
            low.player().state.vel_ned_mps + DVec3::new(0.0, 0.0, 80.0),
            DQuat::IDENTITY,
        );
        bomb.age_s = 5.0;
        low.bombs.push(bomb);
        for _ in 0..4 {
            low.step_tick(&ControlInputs::default(), &safe, &ground, SIM_DT_S);
        }
        assert!(low.player().damage.hits_taken > 0);
    }

    #[test]
    fn two_bombs_on_the_deck_sink_a_warship() {
        use sortie_core::ships::{ShipKind, ShipPlan};
        let spec = load_f16c();
        let start = flying(&spec, DVec3::new(-4_000.0, 0.0, -2_000.0), 0.0, 200.0);
        let mut world = CombatWorld::new(spec, start, 1);
        let plan = ShipPlan {
            kind: ShipKind::Warship,
            route: vec![(0.0, 0.0), (0.0, -9_000.0)],
            closed: false,
            speed_mps: 12.0,
            start_m: 0.0,
            guard: Default::default(),
        };
        world.ships = Ship::fleet(&[plan]);
        let mut sunk = 0;
        for k in 0..2_400 {
            if k % 600 == 0 && k < 1_200 {
                // Falls for a second onto the middle of the ship.
                let there = world.ships[0].pose(world.sim_time_s + 1.0).pos_m;
                let at = frames::render_to_ned_pos(there) - DVec3::Z * 115.0;
                let down = DVec3::new(12.0, 0.0, 100.0);
                let mut bomb = Bomb::release(
                    &world.bomb_spec,
                    PLAYER_ID,
                    DVec3::ZERO,
                    at,
                    down,
                    DQuat::IDENTITY,
                );
                bomb.age_s = 5.0;
                world.bombs.push(bomb);
            }
            let idle = ControlInputs::default();
            let cmds = PlayerCombatCommands::default();
            let ev = world.step_tick(&idle, &cmds, &|_, _| 0.0, SIM_DT_S);
            for r in &ev.bomb_results {
                assert!(r.miss_m.is_some_and(|m| m < 0.5), "{:?}", r.miss_m);
                // On the superstructure, not in the water.
                assert!(r.impact.pos_ned_m.z < -5.0, "{}", r.impact.pos_ned_m);
                sunk += r.destroyed;
            }
        }
        assert_eq!(sunk, 1);
        assert!(world.ships[0].is_sinking());
    }

    #[test]
    fn a_jet_just_put_on_the_runway_is_neither_hurt_nor_followed() {
        let spec = load_f16c();
        let start = AircraftState::on_runway(&spec, 0.0, 0.0, 0.0, 0.0, 0.6);
        for safe in [true, false] {
            let mut world = CombatWorld::new(spec.clone(), start, 4);
            world.player_mut().safe = safe;
            // One jet rolls through it, and a bomb lands beside it.
            let mut other = AircraftState::on_runway(&spec, 0.0, 14.0, 0.0, 0.0, 0.6);
            other.vel_ned_mps = DVec3::X * 60.0;
            world.spawn_ai("ROLLER", false, other, DVec3::ZERO);
            let [pos, down] = [DVec3::new(0.0, 25.0, -200.0), DVec3::Z * 60.0];
            let att = DQuat::from_rotation_y(-1.5);
            world.bombs.push(Bomb::release(
                &world.bomb_spec,
                2,
                DVec3::ZERO,
                pos,
                down,
                att,
            ));
            world.bombs[0].age_s = 60.0;
            assert_eq!(world.player().ir_source().alive, !safe);
            for _ in 0..600 {
                world.step_tick(
                    &ControlInputs {
                        throttle: 0.0,
                        gear_down: true,
                        ..ControlInputs::default()
                    },
                    &PlayerCombatCommands::default(),
                    &|_, _| 0.0,
                    SIM_DT_S,
                );
            }
            let whole = world.player().damage == DamageState::default();
            assert_eq!(whole, safe, "{:?}", world.player().damage);
        }
    }

    #[test]
    fn a_refit_gives_back_all_that_was_used() {
        let spec = load_f16c();
        let start = AircraftState::on_runway(&spec, 0.0, 0.0, 0.0, 0.0, 0.6);
        let mut world = CombatWorld::new(spec, start, 4);
        let gun = world.gun_spec.clone();
        assert!(!world.player().wants_service(0.6));
        let ac = world.player_mut();
        ac.state.fuel_kg *= 0.2;
        ac.state.health.wing_l = 0.5;
        ac.state.engine.health = 0.0;
        ac.state.engine.running = false;
        ac.damage.airframe_hp = 0.4;
        ac.damage.on_fire = true;
        ac.gun.rounds_left = 3;
        ac.flares_left = 0;
        ac.stores.release(StoreKind::Aim9m);
        ac.aim9_count = 1;
        assert!(ac.wants_service(0.6));
        ac.refit(0, 0.6);
        assert!(!ac.wants_service(0.6));
        assert_eq!(ac.aim9_count, START_AIM9);
        assert_eq!(ac.gun.rounds_left, gun.capacity_rounds);
        assert!(ac.state.engine.running && ac.state.engine.health == 1.0);
        assert!((ac.state.fuel_kg - start.fuel_kg).abs() < 1e-9);
        // Nobody puts a wing back on.
        ac.flares_left = 0;
        ac.state.torn.add(sortie_core::breakup::Section::WingL);
        assert!(!ac.wants_service(0.6));
    }

    #[test]
    fn a_refit_mends_the_dead_engine_of_a_twin() {
        let dir = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../data/aircraft/f15c/aircraft.ron"
        );
        let spec = AircraftSpec::load(std::path::Path::new(dir)).expect("F-15C");
        let start = AircraftState::on_runway(&spec, 0.0, 0.0, 0.0, 0.0, 0.6);
        let mut world = CombatWorld::new(spec, start, 4);
        let ac = world.player_mut();
        assert!(!ac.wants_service(0.6));
        ac.state.hurt_engine(Some(twin::LEFT), 1.0);
        ac.state.twin.as_mut().expect("a twin")[twin::LEFT].running = false;
        assert!(ac.wants_service(0.6));
        ac.refit(0, 0.6);
        assert!(ac.state.all_engines_run() && ac.state.worst_engine_health() == 1.0);
        assert!(!ac.wants_service(0.6));
    }

    #[test]
    fn strafing_wrecks_a_truck() {
        use crate::ground::GroundTargetKind;
        let spec = load_f16c();
        let ground = |_: f64, _: f64| 0.0;
        let mut st = flying(&spec, DVec3::new(0.0, 0.0, -300.0), 0.0, 200.0);
        // Pointing down at a truck 900 m ahead.
        st.att = frames::quat_from_euler_ned(0.0, -(298.0f64 / 900.0).atan(), 0.0);
        st.vel_ned_mps = st.att * DVec3::X * 200.0;
        let mut world = CombatWorld::new(spec, st, 8);
        let at = DVec3::new(900.0, 0.0, 0.0);
        let truck = GroundTarget::new(GroundTargetKind::Truck, at, 1.2);
        world.ground_targets.push(truck);
        let cmds = PlayerCombatCommands {
            master_arm: true,
            fire_gun: true,
            ..PlayerCombatCommands::default()
        };
        let (mut dust, mut hits) = (0, 0);
        for _ in 0..240 {
            // The bore is held on the truck; flying has its own tests.
            let still = GunTarget {
                pos_ned_m: at,
                vel_ned_mps: DVec3::ZERO,
                acc_ned_mps2: DVec3::ZERO,
            };
            let pose = world.player().pose();
            if let Some((aim, _)) = solve_gun_lead(&world.gun_spec, &pose, &still, DVec3::ZERO) {
                let to = aim - pose.pos_ned_m;
                world.player_mut().state.att =
                    frames::quat_from_euler_ned(0.0, (-to.z / to.x).atan(), 0.0);
            }
            let ev = world.step_tick(&ControlInputs::default(), &cmds, &ground, SIM_DT_S);
            dust += ev.ground_impacts.len();
            hits += ev.target_hits.len();
        }
        assert!(dust > 5, "misses throw up dust");
        assert!(hits >= 6, "{hits} hits");
        assert!(world.ground_targets[0].destroyed());
    }

    /// Gun rounds and hits of an enemy behind the player over 25 s.
    fn chased(pull: f64) -> (u32, u32) {
        let spec = load_f16c();
        let ground = |_: f64, _: f64| 0.0;
        let (mut fired, mut hits) = (0, 0);
        for seed in 0..6 {
            let side = f64::from(seed as u32) * 60.0 - 150.0;
            let start = flying(&spec, DVec3::new(0.0, 0.0, -4_000.0), 0.0, 230.0);
            let mut world = CombatWorld::new(spec.clone(), start, seed);
            let from = DVec3::new(-900.0, side, -4_050.0);
            world.spawn_ai("BANDIT 1", false, flying(&spec, from, 0.0, 250.0), from);
            world.aircraft[1].aim9_count = 0;
            let inputs = ControlInputs {
                throttle: 0.9,
                pitch: pull,
                ..ControlInputs::default()
            };
            if pull > 0.0 {
                let p = &mut world.player_mut().state;
                p.att = frames::quat_from_euler_ned(0.0, 0.0, (1.0 + 8.0 * pull).recip().acos());
            }
            for _ in 0..(25 * 120) {
                let ev =
                    world.step_tick(&inputs, &PlayerCombatCommands::default(), &ground, SIM_DT_S);
                hits += ev.gun_hits.len() as u32;
                // Only the shooting is measured.
                let p = world.player_mut();
                p.damage = DamageState::default();
                p.state.health = Default::default();
                p.state.engine.health = 1.0;
            }
            fired += world.aircraft[1].gun.rounds_fired;
        }
        (fired, hits)
    }

    #[test]
    fn enemies_hit_a_straight_flyer_but_turning_is_a_defence() {
        let (fired_straight, straight) = chased(0.0);
        let (fired_gentle, gentle) = chased(0.12);
        let (fired_turning, turning) = chased(0.55);
        eprintln!(
            "straight {straight} of {fired_straight}, gentle {gentle} of {fired_gentle}, \
             turning {turning} of {fired_turning}"
        );
        assert!(straight > 0, "{straight} of {fired_straight}");
        assert!(
            gentle > 0,
            "{gentle} of {fired_gentle}: gives up too easily"
        );
        let rate = |hits: u32, fired: u32| f64::from(hits) / f64::from(fired.max(1));
        assert!(rate(turning, fired_turning) < 0.5 * rate(straight, fired_straight));
    }

    #[test]
    fn passive_aim9_does_not_trigger_rwr_launch_and_unguarded_shot_does_not_track_beyond_ir() {
        let spec = load_f16c();
        let flat = |_: f64, _: f64| 0.0;
        let player =
            AircraftState::airborne(&spec, DVec3::new(0.0, 0.0, -3500.0), 0.0, 250.0, 0.65, 0.85);
        let mut world = CombatWorld::new(spec.clone(), player, 99);
        // Bandit 20 km ahead (well beyond AIM-9 IR lock range, inside radar range).
        let bandit = AircraftState::airborne(
            &spec,
            DVec3::new(20_000.0, 0.0, -3500.0),
            std::f64::consts::PI,
            240.0,
            0.65,
            0.9,
        );
        let bandit_id = world.spawn_ai(
            "BANDIT 1",
            false,
            bandit,
            DVec3::new(20_000.0, 0.0, -3500.0),
        );

        // Player fires AIM-9 at 20 km with radar lock only -> missile must launch Lost (no IR track).
        let inputs = ControlInputs {
            throttle: 0.85,
            ..ControlInputs::default()
        };
        let cmds = PlayerCombatCommands {
            master_arm: true,
            fire_gun: false,
            fire_missile: true,
            fire_aim120: None,
            deploy_flare: false,
            drop_bomb: None,
            locked_target_id: Some(bandit_id),
        };
        world.step_tick(&inputs, &cmds, &flat, SIM_DT_S);
        assert_eq!(world.missiles.len(), 1);
        assert_eq!(
            world.missiles[0].track,
            MissileTrack::Lost,
            "AIM-9 fired beyond IR seeker range must not cheat-track radar id"
        );

        // Enemy fires a passive IR AIM-9 at player -> RWR must NOT report level-2 Launch.
        world.missiles.push(ActiveMissile::launch(
            99,
            bandit_id,
            Some(PLAYER_ID),
            DVec3::new(2_000.0, 0.0, -3500.0),
            DVec3::new(-400.0, 0.0, 0.0),
            DQuat::IDENTITY,
            1.0,
            7,
        ));
        let threats = world.player_rwr_threats(&flat);
        assert!(
            // The sensor for flames may see it.
            threats.iter().all(|t| t.level < 2 || t.symbol == *b"F "),
            "passive IR AIM-9 must not trigger RWR Launch warning"
        );
    }

    #[test]
    fn a_missile_leaves_a_bay_only_through_open_doors() {
        use crate::bays::{Bay, BaySpec};
        let spec = load_f16c();
        let at = DVec3::new(0.0, 0.0, -3500.0);
        let player = AircraftState::airborne(&spec, at, 0.0, 250.0, 0.65, 0.85);
        let mut airframe = Airframe::from(spec.clone());
        airframe.bays = Some(BaySpec { pair: Bay::Main });
        let mut world = CombatWorld::new(airframe, player, 99);
        let idle = ControlInputs {
            throttle: 0.85,
            ..ControlInputs::default()
        };
        for tick in 0..60 {
            let cmds = PlayerCombatCommands {
                master_arm: true,
                fire_missile: tick == 0,
                ..PlayerCombatCommands::default()
            };
            world.step_tick(&idle, &cmds, &|_, _| 0.0, SIM_DT_S);
            let doors = world.player().state.bays;
            if doors.open[1] < 1.0 {
                assert!(world.missiles.is_empty() && world.player().aim9_count == START_AIM9);
            }
            assert_eq!(doors.open[0], 0.0);
        }
        assert_eq!(world.missiles.len(), 1);
        assert_eq!(world.player().aim9_count, START_AIM9 - 1);
    }

    #[test]
    fn jets_with_bays_shoot_down_a_target_and_shut_their_doors() {
        let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft");
        let ground = |_: f64, _: f64| 0.0;
        for id in ["f22a", "f35a"] {
            let airframe = Airframe::load(&data.join(id)).expect("airframe");
            let at = |north: f64| DVec3::new(north, 0.0, -4_000.0);
            let me = AircraftState::airborne(&airframe.spec, at(0.0), 0.0, 230.0, 0.5, 0.8);
            let target = AircraftState::airborne(&airframe.spec, at(2_000.0), 0.0, 230.0, 0.5, 0.8);
            let mut world = CombatWorld::new(airframe, me, 5);
            world.spawn_ai("BANDIT 1", false, target, at(2_000.0));
            // Nobody flies the target, so it does not drop flares.
            world.aircraft[1].ai = None;
            let idle = ControlInputs {
                throttle: 0.8,
                ..ControlInputs::default()
            };
            let mut opened = false;
            for tick in 0..(15.0 / SIM_DT_S) as usize {
                let cmds = PlayerCombatCommands {
                    master_arm: true,
                    fire_missile: tick == 0,
                    locked_target_id: Some(2),
                    ..PlayerCombatCommands::default()
                };
                world.step_tick(&idle, &cmds, &ground, SIM_DT_S);
                opened |= world.player().state.bays.open.contains(&1.0);
            }
            assert!(opened, "{id}: no door opened");
            assert_eq!(world.player().aim9_count, START_AIM9 - 1, "{id}");
            assert!(!world.aircraft[1].is_alive(), "{id}: the missile missed");
            assert_eq!(world.player().state.bays.open, [0.0; 2], "{id}");
        }
    }

    /// Two jets nose to nose, 3 km apart in a closed layer or in clear air.
    /// The bandit has no radar picture: it faces away and must look.
    fn meet(clouds: Clouds) -> CombatWorld {
        let spec = load_f16c();
        let at = |north: f64| DVec3::new(north, 0.0, -4_000.0);
        let me = AircraftState::airborne(&spec, at(0.0), 0.0, 230.0, 0.5, 0.8);
        let mut world = CombatWorld::new(spec.clone(), me, 5);
        world.clouds = clouds;
        let from = at(3_000.0);
        let bandit = AircraftState::airborne(&spec, from, 0.0, 230.0, 0.5, 0.8);
        world.spawn_ai("BANDIT 1", false, bandit, from);
        world
    }

    #[test]
    fn clouds_hide_jets_from_eyes_and_heat_seekers_but_not_from_radar() {
        let ground = |_: f64, _: f64| 0.0;
        for cloudy in [false, true] {
            let clouds = if cloudy {
                Clouds::blanket(3_000.0, 6_000.0)
            } else {
                Clouds::default()
            };
            let mut world = meet(clouds);
            let still = ControlInputs::default();
            world.step_tick(&still, &PlayerCombatCommands::default(), &ground, SIM_DT_S);
            // The bandit flies away from the player, so only its eyes help.
            let tactic = world.aircraft[1].ai.as_ref().expect("pilot").tactic;
            assert_eq!(tactic == crate::ai::AiTactic::Patrol, cloudy, "{tactic:?}");
            let seeker = world.player_seeker(Some(2), true, &ground);
            assert_eq!(seeker.locked_target_id, (!cloudy).then_some(2));
            // Radar and the warning receiver see it either way.
            assert_eq!(world.player_radar_contacts(None, &ground).len(), 1);
            assert_eq!(world.player_rwr_threats(&ground).len(), 1);
        }
    }

    /// The player in an F-22A, nose to nose with an F-15C at this distance.
    fn stealth_meets_eagle(range_m: f64) -> CombatWorld {
        let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft");
        let load = |id: &str| Airframe::load(&data.join(id)).expect("airframe");
        let (raptor, eagle) = (load("f22a"), load("f15c"));
        let at = |north: f64| DVec3::new(north, 0.0, -6_000.0);
        let me = AircraftState::airborne(&raptor.spec, at(0.0), 0.0, 250.0, 0.5, 0.8);
        let south = std::f64::consts::PI;
        let other = AircraftState::airborne(&eagle.spec, at(range_m), south, 250.0, 0.5, 0.8);
        let mut world = CombatWorld::new(raptor, me, 5);
        world.spawn_ai_in(Arc::new(eagle), "BANDIT 1", false, other, at(range_m));
        world
    }

    #[test]
    fn a_stealthy_jet_sees_first_until_it_opens_its_doors() {
        let ground = |_: f64, _: f64| 0.0;
        let mut world = stealth_meets_eagle(12_000.0);
        let sees =
            |w: &CombatWorld| CombatWorld::radar_sees(&w.aircraft[1], &w.aircraft[0], &ground);
        assert_eq!(world.player_radar_contacts(None, &ground).len(), 1);
        assert!(!sees(&world));
        // Its radar is heard, but it searches and tracks nothing.
        assert_eq!(world.player_rwr_threats(&ground)[0].level, 0);
        world.aircraft[0].state.bays.open = [1.0, 1.0];
        assert!(sees(&world));
        assert_eq!(world.player_rwr_threats(&ground)[0].level, 1);
        assert!(
            sees(&stealth_meets_eagle(3_000.0)),
            "close in nothing helps"
        );
    }

    #[test]
    fn one_press_releases_one_flare_and_one_bundle_of_chaff() {
        let mut world = meet(Clouds::default());
        let press = PlayerCombatCommands {
            deploy_flare: true,
            ..PlayerCombatCommands::default()
        };
        world.step_tick(&ControlInputs::default(), &press, &|_, _| 0.0, SIM_DT_S);
        assert_eq!((world.flares.len(), world.chaff.len()), (1, 1));
        assert_eq!(world.player().flares_left, START_FLARES - 1);
    }

    #[test]
    fn a_jet_that_slips_into_cloud_shakes_off_an_aim9() {
        let ground = |_: f64, _: f64| 0.0;
        let mut world = meet(Clouds::default());
        let shoot = PlayerCombatCommands {
            master_arm: true,
            fire_missile: true,
            locked_target_id: Some(2),
            ..PlayerCombatCommands::default()
        };
        let still = ControlInputs::default();
        world.step_tick(&still, &shoot, &ground, SIM_DT_S);
        let idle = PlayerCombatCommands::default();
        for _ in 0..60 {
            world.step_tick(&still, &idle, &ground, SIM_DT_S);
        }
        assert_eq!(world.missiles.len(), 1);
        assert_ne!(world.missiles[0].track, MissileTrack::Lost);
        world.clouds = Clouds::blanket(3_000.0, 6_000.0);
        world.step_tick(&still, &idle, &ground, SIM_DT_S);
        assert_eq!(world.missiles[0].track, MissileTrack::Lost);
    }
}
