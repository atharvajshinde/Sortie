//! 6-DOF modern tactical jet rigid body, state, inputs and 120 Hz integrator.

use std::path::Path;
use std::sync::Arc;

use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};
use sortie_core::breakup::Sections;

use crate::aero::{self, AeroOutput, AeroSpec, SurfaceDeflections, SurfaceHealth};
use crate::animation::AircraftAnimationState;
use crate::atmosphere::AtmosphereSample;
use crate::bays::BayDoors;
use crate::ejection::Ejection;
use crate::fbw::{FbwCommand, FbwMode, FbwSensors, FbwSpec, FbwState, GroundRoll};
use crate::gear::{self, GearSpec, GearState};
use crate::gun::HitVolume;
use crate::propulsion::{EngineSpec, EngineState};
use crate::systems::spec::{Consumer, SystemsSpec};
use crate::systems::{Attitude, Panel, Part, Place, Power, Rules, Stick, Switch, SystemsState};
use crate::twin::{self, MultiEngines, Pair};
use crate::{GRAVITY_MPS2, SimError, frames};

/// Share of internal fuel aboard at the start of a flight.
pub const START_FUEL_FRACTION: f64 = 0.65;

/// Mass and principal moments of inertia specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MassSpec {
    /// Empty operating mass in kg (airframe + pilot + fluids, no fuel/stores).
    pub empty_mass_kg: f64,
    /// Maximum internal fuel capacity in kg.
    pub max_internal_fuel_kg: f64,
    /// Default air-to-air combat stores + ammo mass in kg (e.g. 2x AIM-9 + 511 rds 20mm).
    pub default_stores_mass_kg: f64,
    /// Principal moments of inertia `[Ixx, Iyy, Izz]` at reference combat weight, in kg·m^2.
    pub inertia_kg_m2: [f64; 3],
    /// Product of inertia `Ixz`, kg·m^2: rolling also yaws the jet.
    pub inertia_xz_kg_m2: f64,
    /// Reference mass in kg corresponding to `inertia_kg_m2` (inertia scales linearly with mass).
    pub inertia_ref_mass_kg: f64,
    /// Data source citation.
    pub source: String,
    /// True if inertia values are scaled/estimated from a closely related variant.
    pub estimated: bool,
}

/// Pilot and airframe structural limits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LimitsSpec {
    /// Structural positive G limit (e.g. `9.0` G).
    pub max_g_pos: f64,
    /// Structural negative G limit (e.g. `-3.0` G).
    pub max_g_neg: f64,
    /// Maximum operational calibrated airspeed in m/s (e.g. `411.5` m/s = 800 KCAS).
    pub vne_cas_mps: f64,
    /// Maximum operational Mach number (e.g. `2.05`).
    pub mach_limit: f64,
    /// How much more structure than a fighter there is to destroy (estimate).
    #[serde(default = "fighter")]
    pub toughness: f64,
}

const fn fighter() -> f64 {
    1.0
}

/// Published performance targets checked by the automated flight-test runner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PerformanceTargets {
    /// Max level speed at sea level (full AB, combat weight) in m/s.
    pub max_speed_sl_mps: f64,
    /// Max level speed at 12,000 m (full AB, combat weight) in m/s.
    pub max_speed_12km_mps: f64,
    /// Initial sea-level climb rate (full AB, combat weight) in m/s.
    pub climb_rate_sl_mps: f64,
    /// Clean 1 G minimum controllable speed at AoA limit (sea level) in m/s.
    pub stall_speed_clean_sl_mps: f64,
    /// Sea-level takeoff ground roll (full AB, combat weight) in metres.
    pub takeoff_roll_sl_m: f64,
    /// Speed at which the pilot lifts the nose in that roll.
    pub rotate_speed_mps: f64,
    /// Published data source citation.
    pub source: String,
}

/// Complete data-driven specification of one modern fighter aircraft, loaded
/// from `data/aircraft/<id>/aircraft.ron`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AircraftSpec {
    /// Short identifier (e.g. `"f16c"`).
    pub id: String,
    /// Display name (e.g. `"F-16C Fighting Falcon (Block 50)"`).
    pub name: String,
    /// Primary published references used to author this file.
    pub sources: Vec<String>,
    /// Only for flying about alone: no missions, no computer pilots, no online
    /// games.
    #[serde(default)]
    pub free_flight_only: bool,
    /// Mass and inertia.
    pub mass: MassSpec,
    /// Aerodynamics.
    pub aero: AeroSpec,
    /// Turbofan propulsion.
    pub engine: EngineSpec,
    /// Fly-by-wire flight control system.
    pub fbw: FbwSpec,
    /// Tricycle landing gear.
    pub gear: GearSpec,
    /// Structural and speed limits.
    pub limits: LimitsSpec,
    /// Where rounds hit it, where the scaled boxes of a fighter do not fit.
    #[serde(default)]
    pub hit_volumes: Vec<HitVolume>,
    /// Automated flight-test validation targets.
    pub targets: PerformanceTargets,
    /// Electrics, hydraulics and the rest, from `systems.ron` beside it.
    #[serde(skip)]
    pub systems: Arc<SystemsSpec>,
}

impl AircraftSpec {
    /// Whether a player has it for free flight, its lessons and flights made
    /// for it alone: no campaign, no other missions and no online game.
    pub fn flies_alone(&self) -> bool {
        self.free_flight_only
    }

    /// Loads and validates an aircraft specification from a RON file, and the
    /// `systems.ron` beside it.
    pub fn load(path: &Path) -> Result<Self, SimError> {
        let text = std::fs::read_to_string(path).map_err(|source| SimError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let systems = SystemsSpec::load(&path.with_file_name("systems.ron"))?;
        Ok(Self {
            systems: Arc::new(systems),
            ..Self::parse(&text, path)?
        })
    }

    /// Parses and validates an aircraft specification from RON text.
    fn parse(text: &str, path: &Path) -> Result<Self, SimError> {
        let spec: Self = ron::from_str(text).map_err(|e| SimError::Parse {
            path: path.to_path_buf(),
            message: e.to_string(),
        })?;
        spec.validate().map_err(SimError::Invalid)?;
        Ok(spec)
    }

    /// Validates physical invariants across every subsystem.
    pub fn validate(&self) -> Result<(), String> {
        if self.mass.empty_mass_kg <= 500.0 || self.mass.max_internal_fuel_kg <= 100.0 {
            return Err("invalid mass specification".to_owned());
        }
        if self.mass.inertia_kg_m2.iter().any(|&i| i <= 100.0) {
            return Err("moments of inertia must be positive".to_owned());
        }
        if !(1.0..=10.0).contains(&self.limits.toughness) {
            return Err("toughness must be between 1 and 10".to_owned());
        }
        self.aero.validate()?;
        self.engine.validate()?;
        Ok(())
    }

    /// Standard air-to-air combat mass (50% internal fuel + default A/A stores).
    pub fn combat_mass_kg(&self) -> f64 {
        self.mass.empty_mass_kg
            + 0.5 * self.mass.max_internal_fuel_kg
            + self.mass.default_stores_mass_kg
    }
}

/// Pilot / AI control inputs for one simulation tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControlInputs {
    /// Pitch stick `-1.0` (push nose down) .. `+1.0` (pull nose up).
    pub pitch: f64,
    /// Roll stick `-1.0` (roll left) .. `+1.0` (roll right).
    pub roll: f64,
    /// Rudder pedal / nosewheel steering `-1.0` (left) .. `+1.0` (right).
    pub yaw: f64,
    /// Throttle `0.0` (idle) .. `0.75` (military) .. `1.0` (max afterburner).
    pub throttle: f64,
    /// Airbrake deployment target `0.0..=1.0`.
    pub airbrake: f64,
    /// Landing gear lever (`true` = down).
    pub gear_down: bool,
    /// Left toe brake `0.0..=1.0`.
    pub brake_l: f64,
    /// Right toe brake `0.0..=1.0`.
    pub brake_r: f64,
    /// Canopy command (`true` = open, only opens below 20 m/s on ground).
    pub canopy_open: bool,
    /// Tailhook command (`true` = deployed).
    pub tailhook_down: bool,
    /// Flight control law mode (`Normal` FLCS or `Direct` raw surfaces).
    pub fbw_mode: FbwMode,
    /// Where the switches of the cockpit stand.
    pub panel: Panel,
    /// The handle between the knees is pulled: the pilot leaves.
    pub eject: bool,
    /// What the flight forgives.
    pub rules: Rules,
    /// Optional manual wing-sweep lever (`0.0` spread .. `1.0` swept); `None` uses the
    /// automatic Mach schedule when the aircraft has variable-geometry wings.
    pub wing_sweep: Option<f64>,
}

impl Default for ControlInputs {
    fn default() -> Self {
        Self {
            pitch: 0.0,
            roll: 0.0,
            yaw: 0.0,
            throttle: 0.75,
            airbrake: 0.0,
            gear_down: false,
            brake_l: 0.0,
            brake_r: 0.0,
            canopy_open: false,
            tailhook_down: false,
            fbw_mode: FbwMode::Normal,
            panel: Panel::default(),
            eject: false,
            rules: Rules::default(),
            wing_sweep: None,
        }
    }
}

/// Complete 6-DOF dynamic state of one simulated aircraft.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AircraftState {
    /// CG position in world NED metres (`+X` north, `+Y` east, `+Z` down = `-altitude`).
    pub pos_ned_m: DVec3,
    /// CG velocity in world NED m/s.
    pub vel_ned_mps: DVec3,
    /// Attitude quaternion rotating body FRD vectors into world NED.
    pub att: DQuat,
    /// Angular velocity in body FRD rad/s `(p, q, r)`.
    pub omega_body_rad_s: DVec3,
    /// Fuel in all tanks, those outside included, in kg.
    pub fuel_kg: f64,
    /// Carried stores + ammo mass in kg.
    pub stores_mass_kg: f64,
    /// Subsonic drag area of bolt-on stores, m^2.
    pub stores_drag_area_m2: f64,
    /// Moment of the bombs ahead of the balance point, kg m.
    pub stores_ahead_kg_m: f64,
    /// The engine, or all engines together.
    pub engine: EngineState,
    /// Each engine of a twin. `None` for a jet with one or more than two, and in games over a
    /// network, whose messages carry a single engine state.
    pub twin: Option<Pair>,
    /// Each engine of an aircraft with 3 to 8 engines.
    pub multi: Option<MultiEngines>,
    /// Electrical power, starter and hydraulics.
    pub systems: SystemsState,
    /// Fly-by-wire controller and actuator state.
    pub fbw: FbwState,
    /// Tricycle landing gear state.
    pub gear: GearState,
    /// Surface integrity for battle damage.
    pub health: SurfaceHealth,
    /// Parts that have broken off.
    pub torn: Sections,
    /// Set once the pilot has left; the canopy is gone too.
    pub ejection: Option<Ejection>,
    /// Canopy opening `0.0..=1.0`.
    pub canopy_open: f64,
    /// Weapon bay doors, on a jet that has some.
    pub bays: BayDoors,
    /// Tailhook deployment `0.0..=1.0`.
    pub tailhook_deploy: f64,
    /// Variable-geometry wing sweep fraction (`0.0` spread .. `1.0` swept).
    pub wing_sweep: f64,
    /// Latest normal load factor `nz` in G (`+1.0` = level 1 G flight).
    pub nz_g: f64,
    /// Latest acceleration without gravity at the CG, body FRD m/s²: what the
    /// crew feels.
    pub specific_force_mps2: DVec3,
    /// Latest angular acceleration, body FRD rad/s².
    pub angular_accel_rad_s2: DVec3,
    /// Latest angle of attack in radians.
    pub alpha_rad: f64,
    /// Latest sideslip angle in radians.
    pub beta_rad: f64,
    /// Latest Mach number.
    pub mach: f64,
    /// Latest calibrated airspeed in m/s.
    pub cas_mps: f64,
    /// Latest true airspeed in m/s.
    pub tas_mps: f64,
    /// Latest height above ground level in metres.
    pub agl_m: f64,
    /// Pilot G-tolerance blackout/grey-out state `0.0` (clear) .. `1.0` (blackout),
    /// negative values indicate red-out (`-1.0` full red-out).
    pub pilot_g_effect: f64,
    /// How much of the pilot's strength against G is spent, `0.0` to `1.0`.
    pub pilot_tired: f64,
    /// Latest aerodynamic diagnostics.
    pub last_aero: AeroOutput,
    /// Previous alpha for wrapped `alpha_dot`.
    prev_alpha_rad: f64,
}

impl AircraftState {
    /// Spawns an aircraft in trimmed level airborne flight at `(north, east, alt_m)`
    /// on `heading_rad` at `tas_mps` with `fuel_fraction` internal fuel.
    pub fn airborne(
        spec: &AircraftSpec,
        pos_ned_m: DVec3,
        heading_rad: f64,
        tas_mps: f64,
        fuel_fraction: f64,
        throttle: f64,
    ) -> Self {
        let att = frames::quat_from_euler_ned(heading_rad, 0.0, 0.0);
        let vel_ned_mps = att * DVec3::new(tas_mps, 0.0, 0.0);
        let atmo = AtmosphereSample::at_altitude(-pos_ned_m.z);
        let mach = atmo.mach(tas_mps);
        let engine = EngineState::at_throttle(&spec.engine, throttle);
        let wing_sweep = spec
            .aero
            .sweep
            .as_ref()
            .map_or(0.0, |sw| sw.auto_mach.eval(mach).clamp(0.0, 1.0));
        Self {
            pos_ned_m,
            vel_ned_mps,
            att,
            omega_body_rad_s: DVec3::ZERO,
            fuel_kg: spec.mass.max_internal_fuel_kg * fuel_fraction.clamp(0.0, 1.0),
            stores_mass_kg: spec.mass.default_stores_mass_kg,
            stores_drag_area_m2: 0.0,
            stores_ahead_kg_m: 0.0,
            engine,
            twin: spec.engine.pair.as_ref().map(|_| twin::alike(&engine)),
            multi: (spec.engine.count > 2)
                .then(|| MultiEngines::alike(&engine, spec.engine.count, &spec.engine.arms_m)),
            systems: SystemsState::default(),
            fbw: FbwState::default(),
            gear: GearState::retracted(),
            health: SurfaceHealth::default(),
            torn: Sections::default(),
            ejection: None,
            canopy_open: 0.0,
            bays: BayDoors::default(),
            tailhook_deploy: 0.0,
            wing_sweep,
            nz_g: 1.0,
            specific_force_mps2: DVec3::new(0.0, 0.0, -GRAVITY_MPS2),
            angular_accel_rad_s2: DVec3::ZERO,
            alpha_rad: 0.0,
            beta_rad: 0.0,
            mach,
            cas_mps: atmo.cas_mps(tas_mps),
            tas_mps,
            agl_m: (-pos_ned_m.z).max(0.0),
            pilot_g_effect: 0.0,
            pilot_tired: 0.0,
            last_aero: AeroOutput::default(),
            prev_alpha_rad: 0.0,
        }
    }

    /// Spawns an aircraft parked on a flat runway at render world `(east_x, south_z)`
    /// and elevation `runway_elev_m`, facing `heading_rad` (0 = north), gear down.
    pub fn on_runway(
        spec: &AircraftSpec,
        render_x_m: f64,
        render_z_m: f64,
        runway_elev_m: f64,
        heading_rad: f64,
        fuel_fraction: f64,
    ) -> Self {
        // Place CG slightly above static gear compression so struts settle smoothly.
        let static_cg_h = spec.gear.main_l.contact_body_m[2] - 0.10;
        let pos_ned = frames::render_to_ned_pos(DVec3::new(
            render_x_m,
            runway_elev_m + static_cg_h,
            render_z_m,
        ));
        let att = frames::quat_from_euler_ned(heading_rad, 0.0, 0.0);
        let engine = EngineState::at_throttle(&spec.engine, 0.0);
        Self {
            pos_ned_m: pos_ned,
            vel_ned_mps: DVec3::ZERO,
            att,
            omega_body_rad_s: DVec3::ZERO,
            fuel_kg: spec.mass.max_internal_fuel_kg * fuel_fraction.clamp(0.0, 1.0),
            stores_mass_kg: spec.mass.default_stores_mass_kg,
            stores_drag_area_m2: 0.0,
            stores_ahead_kg_m: 0.0,
            engine,
            twin: spec.engine.pair.as_ref().map(|_| twin::alike(&engine)),
            multi: (spec.engine.count > 2)
                .then(|| MultiEngines::alike(&engine, spec.engine.count, &spec.engine.arms_m)),
            systems: SystemsState::default(),
            fbw: FbwState {
                held_heading_rad: None,
                pitch_integrator_rad: 0.0,
                surfaces: SurfaceDeflections {
                    gear_frac: 1.0,
                    ..SurfaceDeflections::default()
                },
            },
            gear: GearState::deployed(),
            health: SurfaceHealth::default(),
            torn: Sections::default(),
            ejection: None,
            canopy_open: 0.0,
            bays: BayDoors::default(),
            tailhook_deploy: 0.0,
            wing_sweep: 0.0,
            nz_g: 1.0,
            specific_force_mps2: DVec3::new(0.0, 0.0, -GRAVITY_MPS2),
            angular_accel_rad_s2: DVec3::ZERO,
            alpha_rad: 0.0,
            beta_rad: 0.0,
            mach: 0.0,
            cas_mps: 0.0,
            tas_mps: 0.0,
            agl_m: static_cg_h,
            pilot_g_effect: 0.0,
            pilot_tired: 0.0,
            last_aero: AeroOutput::default(),
            prev_alpha_rad: 0.0,
        }
    }

    /// The same, with everything switched off and the canopy open.
    pub fn parked_cold(
        spec: &AircraftSpec,
        render_x_m: f64,
        render_z_m: f64,
        ground_m: f64,
        heading_rad: f64,
        fuel_fraction: f64,
    ) -> Self {
        let engine = EngineState::cold();
        Self {
            engine,
            twin: spec.engine.pair.as_ref().map(|_| twin::alike(&engine)),
            multi: (spec.engine.count > 2)
                .then(|| MultiEngines::alike(&engine, spec.engine.count, &spec.engine.arms_m)),
            systems: SystemsState::cold(),
            canopy_open: 1.0,
            ..Self::on_runway(
                spec,
                render_x_m,
                render_z_m,
                ground_m,
                heading_rad,
                fuel_fraction,
            )
        }
    }

    /// Current total aircraft mass in kg.
    pub fn total_mass_kg(&self, spec: &AircraftSpec) -> f64 {
        spec.mass.empty_mass_kg + self.fuel_kg + self.stores_mass_kg
    }

    /// The fuel runs low, or the tanks that feed the engines do wherever the
    /// rest may be: warned of at 15 % of what the jet holds inside.
    pub fn is_fuel_low(&self, spec: &AircraftSpec) -> bool {
        let fuel = &spec.systems.fuel;
        let low_kg = spec.mass.max_internal_fuel_kg * 0.15;
        // The feed tanks may hold less than that even when full.
        let feeds = fuel.tanks.iter().filter(|t| !t.feeds.is_empty());
        let feed_low_kg = low_kg.min(0.8 * feeds.map(|t| t.capacity_kg).sum::<f64>());
        self.fuel_kg < low_kg || self.systems.fuel.feed_kg(fuel) < feed_low_kg
    }

    /// What the ground crew fills in: `fraction` of the tanks inside, or
    /// everything if the jet carries tanks outside.
    pub fn service_fuel_kg(&self, spec: &AircraftSpec, fraction: f64) -> f64 {
        let fuel = &self.systems.fuel;
        if fuel.has_external() {
            fuel.capacity_kg(&spec.systems.fuel)
        } else {
            spec.mass.max_internal_fuel_kg * fraction.clamp(0.0, 1.0)
        }
    }

    /// Fills up a jet that has just been given tanks outside.
    pub fn fill_external(&mut self, spec: &AircraftSpec) {
        if self.systems.fuel.has_external() {
            self.fuel_kg = self.service_fuel_kg(spec, 1.0);
        }
    }

    /// Current altitude MSL in metres.
    #[inline]
    pub fn altitude_m(&self) -> f64 {
        -self.pos_ned_m.z
    }

    /// Current vertical climb rate in m/s (`+` climbing).
    #[inline]
    pub fn climb_rate_mps(&self) -> f64 {
        -self.vel_ned_mps.z
    }

    /// Current position in Sortie's Y-up render world coordinates.
    #[inline]
    pub fn render_pos_m(&self) -> DVec3 {
        frames::ned_to_render_pos(self.pos_ned_m)
    }

    /// Euler angles `(heading_rad, pitch_rad, roll_rad)` in aerospace NED convention.
    #[inline]
    pub fn euler_rad(&self) -> (f64, f64, f64) {
        frames::euler_from_quat_ned(self.att)
    }

    /// Builds the animation snapshot for glTF rendering.
    pub fn animation_state(&self, spec: &AircraftSpec) -> AircraftAnimationState {
        let s = self.fbw.surfaces;
        let elevons = spec.aero.elevons;
        // Flaperons combine symmetric trailing-edge landing flap + differential roll.
        // Elevons turn as one along the whole wing and never droop as flaps.
        let flap_rad = if elevons {
            s.stabilator_rad
        } else {
            s.flap_frac * 20f64.to_radians()
        };
        let flaperon_l = (flap_rad + s.aileron_rad)
            .clamp(-spec.aero.max_flaperon_rad, spec.aero.max_flaperon_rad);
        let flaperon_r = (flap_rad - s.aileron_rad)
            .clamp(-spec.aero.max_flaperon_rad, spec.aero.max_flaperon_rad);
        // Modern jets also mix differential stabilator for high-speed roll authority.
        let diff_stab = if elevons { 1.0 } else { 0.28 } * s.aileron_rad;
        let stab_l = (s.stabilator_rad + diff_stab)
            .clamp(-spec.aero.max_stabilator_rad, spec.aero.max_stabilator_rad);
        let stab_r = (s.stabilator_rad - diff_stab)
            .clamp(-spec.aero.max_stabilator_rad, spec.aero.max_stabilator_rad);
        let ab_rad = s.airbrake_frac * spec.aero.max_airbrake_rad;
        let apart = |of: fn(&EngineState) -> f64| {
            let of = |side| of(&self.engine_on(side));
            (0.5 * (of(twin::RIGHT) - of(twin::LEFT))) as f32
        };
        AircraftAnimationState {
            flaperon_l_rad: flaperon_l as f32,
            flaperon_r_rad: flaperon_r as f32,
            lef_l_rad: s.lef_rad as f32,
            lef_r_rad: s.lef_rad as f32,
            stabilator_l_rad: stab_l as f32,
            stabilator_r_rad: stab_r as f32,
            rudder_rad: s.rudder_rad as f32,
            airbrake_l_rad: ab_rad as f32,
            airbrake_r_rad: ab_rad as f32,
            gear_nose_deploy: self.gear.leg_out(0) as f32,
            gear_nose_steer_rad: self.gear.steer_rad as f32,
            gear_nose_compress_m: self.gear.compression_m[0] as f32,
            gear_main_l_deploy: self.gear.leg_out(1) as f32,
            gear_main_l_compress_m: self.gear.compression_m[1] as f32,
            gear_main_r_deploy: self.gear.leg_out(2) as f32,
            gear_main_r_compress_m: self.gear.compression_m[2] as f32,
            canopy_open: self.canopy_open as f32,
            nozzle_open: self.engine.nozzle_open as f32,
            afterburner_plume: self.engine.afterburner as f32,
            nozzle_vector_rad: self.engine.vector_rad as f32,
            nozzle_yaw_rad: self.engine.vector_yaw_rad as f32,
            nozzle_split_rad: self.engine.vector_split_rad as f32,
            nozzle_apart: apart(|e| e.nozzle_open),
            plume_apart: apart(|e| e.afterburner),
            canard_l_rad: s.canard_rad[0] as f32,
            canard_r_rad: s.canard_rad[1] as f32,
            bay_side_open: self.bays.open[0] as f32,
            bay_main_open: self.bays.open[1] as f32,
            tailhook_deploy: self.tailhook_deploy as f32,
            probe: self.systems.fuel.door as f32,
            wing_sweep: self.wing_sweep as f32,
        }
    }
}

/// Slower than this, a jet off its wheels is falling, not flying.
const FLYING_MPS: f64 = 30.0;

/// Advances one aircraft by `dt_s` (fixed `1/120` s) using semi-implicit Euler
/// with exact exponential-map quaternion integration.
///
/// `wind_ned_mps` is the ambient airmass velocity in NED m/s.
/// `ground_height_m` maps render-world `(east_x, south_z)` metres to terrain
/// elevation MSL in metres.
pub fn step_aircraft<F>(
    spec: &AircraftSpec,
    state: &mut AircraftState,
    inputs: &ControlInputs,
    wind_ned_mps: DVec3,
    ground_height_m: &F,
    dt_s: f64,
) where
    F: Fn(f64, f64) -> f64,
{
    let alt_m = state.altitude_m();
    let atmo = AtmosphereSample::at_altitude(alt_m);
    let render_pos = frames::ned_to_render_pos(state.pos_ned_m);
    let ground_y = ground_height_m(render_pos.x, render_pos.z);
    state.agl_m = (alt_m - ground_y).max(0.0);

    if inputs.eject && state.ejection.is_none() {
        state.ejection = Some(Ejection::from_jet(state, inputs));
    }
    let left = state.ejection.map(|e| e.left_controls());
    let inputs = left.as_ref().unwrap_or(inputs);

    let att_inv = state.att.conjugate();
    let vel_air_ned = state.vel_ned_mps - wind_ned_mps;
    let vel_air_body = att_inv * vel_air_ned;
    let tas = vel_air_body.length();
    let mach = atmo.mach(tas);
    let qbar = atmo.dynamic_pressure_pa(tas);

    let alpha = if tas > 0.5 {
        vel_air_body.z.atan2(vel_air_body.x)
    } else {
        0.0
    };
    let beta = if tas > 0.5 {
        (vel_air_body.y / tas).clamp(-1.0, 1.0).asin()
    } else {
        0.0
    };
    // Wrapped angle difference prevents +/-pi spikes during tail slides.
    let mut d_alpha = alpha - state.prev_alpha_rad;
    if d_alpha > std::f64::consts::PI {
        d_alpha -= std::f64::consts::TAU;
    } else if d_alpha < -std::f64::consts::PI {
        d_alpha += std::f64::consts::TAU;
    }
    let alpha_dot = (d_alpha / dt_s.max(1e-5)).clamp(-8.0, 8.0);
    state.prev_alpha_rad = alpha;

    // 0. Power, starter and hydraulics.
    let ground_speed_mps = state.vel_ned_mps.truncate().length();
    let (banks, many) = state.banks();
    state.systems.step(
        (&spec.systems, &spec.engine.start),
        &inputs.panel,
        &banks[..many],
        &Place {
            altitude_m: alt_m,
            airborne: !state.gear.weight_on_wheels && tas > FLYING_MPS,
            standing: state.gear.weight_on_wheels && ground_speed_mps < FLYING_MPS,
            airspeed_mps: tas,
        },
        &mut state.fuel_kg,
        dt_s,
    );
    let control_speed = state.health.control_speed();

    // 1. Update FLCS / flight control laws and control-surface actuators.
    let gravity_body_z = (att_inv * DVec3::Z).z; // +1 upright level, -1 inverted
    // Nobody holds the stick of an unconscious pilot.
    let awake = if state.systems.air.hypoxia < 1.0 {
        1.0
    } else {
        0.0
    };
    let (heading_rad, pitch_rad, bank_rad) = state.euler_rad();
    let (stick, aids) = state.systems.step_controls(
        &spec.systems,
        &spec.fbw,
        &inputs.panel,
        Stick {
            pitch: inputs.pitch * awake,
            roll: inputs.roll * awake,
            yaw: inputs.yaw * awake,
            throttle: inputs.throttle,
        },
        &Attitude {
            north_m: state.pos_ned_m.x,
            east_m: state.pos_ned_m.y,
            heading_rad,
            pitch_rad,
            bank_rad,
            alpha_rad: alpha,
            altitude_m: alt_m,
            agl_m: state.agl_m,
            climb_mps: state.climb_rate_mps(),
            tas_mps: tas,
            qbar_pa: qbar,
            on_wheels: state.gear.weight_on_wheels,
            gear_down: state.gear.deploy > 0.5,
            mode: inputs.fbw_mode,
            nz_g: state.nz_g,
        },
        dt_s,
    );
    let held_yaw = state.fbw.hold_runway(GroundRoll {
        yaw: stick.yaw,
        free: state.gear.weight_on_wheels
            && inputs.fbw_mode == FbwMode::Normal
            && !aids.unaided[2]
            && inputs.brake_l.max(inputs.brake_r) < 0.05
            && state.gear.broken == [false; 3],
        heading_rad,
        ground_mps: [state.vel_ned_mps.x, state.vel_ned_mps.y],
        r_rad_s: state.omega_body_rad_s.z,
    });
    // What the hold adds, for the nosewheel too.
    let hold = held_yaw - stick.yaw;
    let fbw_cmd = FbwCommand {
        pitch: stick.pitch,
        roll: stick.roll,
        yaw: held_yaw,
        airbrake: inputs.airbrake,
        gear_frac: state.gear.deploy,
        weight_on_wheels: state.gear.weight_on_wheels,
        mode: inputs.fbw_mode,
        power: state.systems.surface_power(&spec.systems),
        health: control_speed,
        aids,
    };
    let fbw_sensors = FbwSensors {
        tas_mps: tas,
        qbar_pa: qbar,
        static_pressure_pa: atmo.pressure_pa,
        alpha_rad: alpha,
        beta_rad: beta,
        nz_g: state.nz_g,
        p_rad_s: state.omega_body_rad_s.x,
        q_rad_s: state.omega_body_rad_s.y,
        r_rad_s: state.omega_body_rad_s.z,
        gravity_body_z_g: gravity_body_z,
        bank_rad: state.euler_rad().2,
    };
    let mut surfaces = state
        .fbw
        .step(&spec.fbw, &spec.aero, &fbw_cmd, &fbw_sensors, dt_s);
    if let Some(sw) = &spec.aero.sweep {
        let sweep_target = inputs
            .wing_sweep
            .or_else(|| (inputs.panel.wing_sweep_deg()).map(|deg| sw.fraction(deg)))
            .unwrap_or_else(|| sw.auto_mach.eval(mach))
            .clamp(0.0, 1.0);
        state.wing_sweep = move_toward(state.wing_sweep, sweep_target, sw.rate_per_s * dt_s);
        surfaces.wing_sweep = state.wing_sweep;
    }

    (state.systems).step_care(&inputs.panel, stick.throttle, (alpha, tas), dt_s);

    // 2. Update turbofan engine & burn internal fuel.
    twin::step(
        &spec.engine,
        (&mut state.engine, &mut state.twin, &mut state.multi),
        (&state.systems, &inputs.panel, &spec.systems.fuel),
        stick.throttle,
        state.nz_g,
        (&atmo, mach),
        dt_s,
    );
    let flows_kg_s = match (&state.twin, &state.multi) {
        (None, Some(_)) | (Some(_), _) => state.banks().0.map(|e| e.fuel_flow_kg_s),
        (None, None) if spec.engine.count == 1 => [state.engine.fuel_flow_kg_s, 0.0],
        (None, None) => [0.5 * state.engine.fuel_flow_kg_s; 2],
    };
    (state.systems.fuel).burn(&spec.systems.fuel, flows_kg_s.map(|f| f * dt_s));
    state.fuel_kg = (state.fuel_kg - state.engine.fuel_flow_kg_s * dt_s).max(0.0);
    state.engine.step_vectoring(
        &spec.engine,
        surfaces.shares(&spec.aero),
        qbar,
        state.gear.weight_on_wheels
            || inputs.panel.on(Switch::ThrustVectoring)
            || !state.systems.moves(&spec.systems, Consumer::TurningNozzles),
        dt_s,
    );

    // 3. Evaluate aerodynamics.
    let aero_out = aero::evaluate(
        &spec.aero,
        vel_air_body,
        state.omega_body_rad_s,
        alpha_dot,
        atmo.density_kg_m3,
        mach,
        state.agl_m,
        &surfaces,
        &state.health,
    );

    // 4. Evaluate tricycle landing gear & ground contacts.
    let steering = state.systems.steering_power(&spec.systems) * control_speed;
    let on_wheels = state.gear.weight_on_wheels;
    let (hydraulics, electrics) = (&mut state.systems.hydraulics, &state.systems.electrics);
    hydraulics.step_launch_bar(&inputs.panel, on_wheels, dt_s);
    let gear_down = hydraulics.gear_down(
        &spec.systems.hydraulics,
        &inputs.panel,
        (inputs.gear_down, state.systems.faults.has(Part::Gear)),
        state.gear.deploy,
    );
    let mut wheels = hydraulics.brake(
        &spec.systems,
        (&inputs.panel, electrics),
        [inputs.brake_l, inputs.brake_r],
        (ground_speed_mps, on_wheels),
        dt_s,
    );
    for (side, w) in (0u8..).zip(&mut wheels) {
        if state.systems.faults.has(Part::Brake(side)) {
            w.brake = 0.0;
        }
    }
    if inputs.panel.holds_wheels(ground_speed_mps) {
        wheels.iter_mut().for_each(|w| w.brake = 1.0);
    }
    let gear_out = gear::step_gear(
        &spec.gear,
        &mut state.gear,
        gear_down,
        (inputs.yaw + hold) * steering,
        wheels,
        state.pos_ned_m,
        state.vel_ned_mps,
        state.att,
        state.omega_body_rad_s,
        ground_height_m,
        dt_s,
    );

    // 5. Sum non-gravitational forces in body FRD (aero + thrust + gear) and compute nz.
    let mass = state.total_mass_kg(spec);
    let (thrust_body, thrust_moment) = twin::thrust_body(
        &spec.engine,
        &state.engine,
        state.twin.as_ref(),
        state.multi.as_ref(),
    );
    // Bolt-on stores drag against the airflow; the airframe's own table has
    // the wingtip missiles.
    let stores_drag_n_per_mps = 0.5
        * atmo.density_kg_m3
        * vel_air_body.length()
        * (state.stores_drag_area_m2 + state.systems.fuel.door_drag_area_m2(&spec.systems.fuel))
        * crate::stores::mach_drag_factor(mach);
    let stores_drag_body = -vel_air_body * stores_drag_n_per_mps;
    let force_nongrav_body =
        aero_out.force_body_n + thrust_body + gear_out.force_body_n + stores_drag_body;
    // Normal load factor nz: upward specific force along body -Z, in multiples of g.
    state.nz_g = -force_nongrav_body.z / (mass * GRAVITY_MPS2);
    state.specific_force_mps2 = force_nongrav_body / mass;

    // Linear acceleration in NED (semi-implicit Euler: velocity first, then position).
    let acc_ned = (state.att * force_nongrav_body) / mass + DVec3::new(0.0, 0.0, GRAVITY_MPS2);
    state.vel_ned_mps += acc_ned * dt_s;
    state.pos_ned_m += state.vel_ned_mps * dt_s;

    // 6. Rotational dynamics (Euler rigid-body equation with mass-scaled inertia):
    //    I * omega_dot = M - omega x (I * omega)
    let mass_scale = mass / spec.mass.inertia_ref_mass_kg;
    let i_diag = DVec3::from_array(spec.mass.inertia_kg_m2) * mass_scale;
    // Fuel in the wrong tanks moves the balance away from where the figures
    // hold.
    let (ahead_m, right_m) = state.systems.fuel.shift_m(&spec.systems.fuel, mass);
    let ahead_m = ahead_m + state.stores_ahead_kg_m / mass;
    let balance = DVec3::new(ahead_m, right_m, 0.0).cross(force_nongrav_body);
    let total_moment = aero_out.moment_body_nm + gear_out.moment_body_nm + thrust_moment - balance;
    let w = state.omega_body_rad_s;
    let ixz = spec.mass.inertia_xz_kg_m2 * mass_scale;
    // The turning engine is a gyroscope along the nose.
    let rotor = spec.engine.angular_momentum_kg_m2_s * state.engine.n2;
    let iw = DVec3::new(
        i_diag.x * w.x - ixz * w.z + rotor,
        i_diag.y * w.y,
        i_diag.z * w.z - ixz * w.x,
    );
    let m = total_moment - w.cross(iw);
    let det = i_diag.x * i_diag.z - ixz * ixz;
    let omega_dot = DVec3::new(
        (i_diag.z * m.x + ixz * m.z) / det,
        m.y / i_diag.y,
        (i_diag.x * m.z + ixz * m.x) / det,
    );
    state.angular_accel_rad_s2 = omega_dot;
    state.omega_body_rad_s += omega_dot * dt_s;
    // Guard against numerical runaway only on catastrophic crash impact.
    let max_rate = 12.0;
    if state.omega_body_rad_s.length_squared() > max_rate * max_rate {
        state.omega_body_rad_s = state.omega_body_rad_s.normalize() * max_rate;
    }

    // Exact exponential-map quaternion integration + renormalisation every step.
    let dtheta = state.omega_body_rad_s * dt_s;
    let angle = dtheta.length();
    if angle > 1e-12 {
        let dq = DQuat::from_axis_angle(dtheta / angle, angle);
        state.att = (state.att * dq).normalize();
    } else {
        state.att = state.att.normalize();
    }

    // 7. Canopy & tailhook kinematic animation states.
    let canopy_works = state.systems.power() != Power::None;
    let canopy_target = if !canopy_works && state.gear.weight_on_wheels {
        state.canopy_open
    } else if inputs.canopy_open && state.gear.weight_on_wheels && tas < 20.0 {
        1.0
    } else {
        0.0
    };
    state.canopy_open = move_toward(state.canopy_open, canopy_target, dt_s / 3.5);
    // Without pressure it cannot be raised again.
    let hook_stays =
        state.tailhook_deploy > 0.0 && !state.systems.moves(&spec.systems, Consumer::Hook);
    let hook_target = if inputs.tailhook_down || hook_stays {
        1.0
    } else {
        0.0
    };
    state.tailhook_deploy = move_toward(state.tailhook_deploy, hook_target, dt_s / 2.5);

    // 8. The pilot under G.
    step_pilot(state, dt_s);

    // 9. What the pilot does wrong, and engines without oil.
    state.systems.faults.strict = inputs.rules.strict;
    (state.systems).step_handling(atmo.cas_mps(tas), state.gear.deploy, dt_s);
    state.wear_engines(dt_s);

    // 10. Update published telemetry.
    state.alpha_rad = alpha;
    state.beta_rad = beta;
    state.tas_mps = tas;
    state.mach = mach;
    state.cas_mps = atmo.cas_mps(tas);
    state.last_aero = aero_out;
}

impl AircraftState {
    /// Takes the health of engines that run without oil or burn in a hung
    /// start.
    fn wear_engines(&mut self, dt_s: f64) {
        let (banks, many) = self.banks();
        let turning = [0, 1].map(|side| side < many && banks[side].running);
        let hung = self.engines().iter().any(|e| e.hung);
        let lost = self.systems.faults.wear_engines(turning, hung, dt_s);
        for (side, by) in lost.into_iter().enumerate() {
            if by > 0.0 && side < many {
                self.wear_side(side, by);
            }
        }
    }
}

/// Load factor that a pilot with G-suit and training bears without tiring.
const EASY_G: f64 = 5.0;
/// Seconds in which a spent pilot at 1 G is fresh again (estimated).
const REST_S: f64 = 25.0;

/// Time to blackout without air in the suit, of that with it (estimated).
const NO_SUIT: f64 = 0.5;
/// Share of that time lost to a suit that is much too warm or cold (estimated).
const UNEASY: f64 = 0.3;

/// Tires the pilot under G. NASA TP-1538, appendix C: 300 s to blackout at 5 G
/// and 10 s at 9 G, on a straight line between the logarithms.
pub(crate) fn step_pilot(state: &mut AircraftState, dt_s: f64) {
    let nz = state.nz_g;
    if nz >= EASY_G {
        let exponent = (300.0f64 / 10.0).ln() / (9.0f64 / EASY_G).ln();
        let suit = if state.systems.air.suit { 1.0 } else { NO_SUIT };
        let suit = suit * (1.0 - UNEASY * state.systems.air.suit_uneasy);
        let lasts_s = suit * 300.0 * (nz / EASY_G).powf(-exponent);
        state.pilot_tired = (state.pilot_tired + dt_s / lasts_s).min(1.0);
    } else {
        let rest = ((EASY_G - nz) / (EASY_G - 1.0)).clamp(0.0, 1.0);
        state.pilot_tired = (state.pilot_tired - rest * dt_s / REST_S).max(0.0);
    }

    // The view narrows once half the strength is gone. Without G the blood is
    // back in the head at once, though the strength is not.
    let load = ((nz - 3.0) / 2.0).clamp(0.0, 1.0);
    let dark = ((state.pilot_tired - 0.5) / 0.5).clamp(0.0, 1.0) * load;
    if nz < -2.0 {
        let rate = ((-nz - 2.0) / 2.0) * 0.25;
        state.pilot_g_effect = (state.pilot_g_effect - rate * dt_s).max(-1.0);
    } else {
        state.pilot_g_effect = move_toward(state.pilot_g_effect, dark, 0.5 * dt_s);
    }
}

fn move_toward(curr: f64, target: f64, max_delta: f64) -> f64 {
    if (target - curr).abs() <= max_delta {
        target
    } else {
        curr + (target - curr).signum() * max_delta
    }
}

/// Every jet in the game, by its folder under `data/aircraft`, in the order
/// the Hangar shows them.
pub const JETS: [&str; 7] = ["f16c", "f15c", "fa18c", "f22a", "f35a", "tejas", "xf15"];

/// Every jet, for tests that must hold for all of them.
#[cfg(test)]
pub(crate) fn test_jets() -> Vec<AircraftSpec> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft");
    JETS.iter()
        .map(|id| AircraftSpec::load(&dir.join(id).join("aircraft.ron")).expect("spec"))
        .collect()
}
