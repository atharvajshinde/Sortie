//! Per-aircraft combat entity state, stores loadout management, and sensor signatures.

use std::sync::Arc;

use glam::DVec3;

use crate::aero::SurfaceHealth;
use crate::ai::AiPilot;
use crate::aircraft::{AircraftState, ControlInputs};
use crate::airframe::Airframe;
use crate::bays::Waiting;
use crate::breakup::Pieces;
use crate::damage::DamageState;
use crate::echo::Echo;
use crate::escape::Escape;
use crate::gun::{BodyPose, GunState};
use crate::missile::IrAircraftSource;
use crate::propulsion::EngineState;
use crate::remote::{PoseHistory, Remote};
use crate::sensors::{DEFAULT_RADAR_RANGE_M, GunTarget, SensorTarget, Volume};
use crate::stores::{Slot, StoreKind, StoresState};
use crate::systems::{Armament, Defence, Radar};
use crate::twin;

use super::START_FLARES;

/// What a fuel tank outside adds to the echo of a jet built to have none, m^2
/// (estimated).
const TANK_ECHO_M2: f64 = 0.5;

/// One aircraft entity in [`super::CombatWorld`].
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
    pub(super) next_rail_side: f64,
    /// Launches that wait for the weapon bay doors.
    pub(super) waiting: Waiting,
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
            if let Some(m) = &mut state.multi {
                for e in m.slice_mut() {
                    e.health = 1.0;
                }
            }
        } else {
            state.engine = EngineState::at_throttle(&spec.engine, 0.0);
            state.twin = state.twin.map(|_| twin::alike(&state.engine));
            if state.multi.is_some() {
                state.multi = Some(twin::MultiEngines::alike(
                    &state.engine,
                    spec.engine.count,
                    &spec.engine.arms_m,
                ));
            }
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
    pub(super) fn hangs_stores(&self) -> bool {
        matches!(self.remote, Remote::Pilot(_)) || (self.is_player && self.stores.loadout.is_some())
    }

    /// Takes the store out of slot `i`, with its weight and drag.
    pub(super) fn drop_slot(&mut self, i: usize) -> Option<Slot> {
        let slot = self.stores.take(i)?;
        self.stores.apply(&self.airframe.spec, &mut self.state);
        Some(slot)
    }

    /// Takes everything off a jet that is not built to carry it.
    pub(super) fn built(mut self) -> Self {
        if !self.airframe.armed() {
            self.gun.rounds_left = 0;
            (self.aim9_count, self.aim9_carried) = (0, 0);
            self.flares_left = 0;
            self.stores = StoresState::none();
        } else if self.airframe.bombs_only() {
            (self.gun.rounds_left, self.gun.capacity_rounds) = (0, 0);
            self.equip_loadout(0);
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
    pub(super) fn echo(&self) -> Echo {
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
    pub(super) fn radar_volume(&self, locked: bool) -> Volume {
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
