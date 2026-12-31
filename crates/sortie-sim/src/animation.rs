//! Aircraft visual animation state exposed to `sortie-render` glTF rigs.
//!
//! Field names and conventions match the aircraft glTF node
//! contract (`flaperon_L/R`, `lef_L/R`, `stabilator_L/R`, `rudder`,
//! `airbrake_L/R`, `gear_nose`, `gear_main_L/R`, `canopy`, `nozzle`,
//! `afterburner_plume`, `tailhook`).

/// Snapshot of every animated part of one modern tactical jet, computed from
/// the simulation state each tick. All angles are in radians; normalized
/// deployment / intensity factors lie in `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AircraftAnimationState {
    /// Left flaperon deflection (`flaperon_L`), radians (+ trailing edge down).
    pub flaperon_l_rad: f32,
    /// Right flaperon deflection (`flaperon_R`), radians (+ trailing edge down).
    pub flaperon_r_rad: f32,
    /// Left leading-edge flap / slat deflection (`lef_L`), radians (+ leading edge down).
    pub lef_l_rad: f32,
    /// Right leading-edge flap / slat deflection (`lef_R`), radians (+ leading edge down).
    pub lef_r_rad: f32,
    /// Left horizontal stabilator deflection (`stabilator_L`), radians (+ trailing edge down / nose down).
    pub stabilator_l_rad: f32,
    /// Right horizontal stabilator deflection (`stabilator_R`), radians (+ trailing edge down / nose down).
    pub stabilator_r_rad: f32,
    /// Vertical rudder deflection (`rudder`), radians (+ trailing edge left / nose left).
    pub rudder_rad: f32,
    /// Left speedbrake petal opening (`airbrake_L`), radians (`0..max`).
    pub airbrake_l_rad: f32,
    /// Right speedbrake petal opening (`airbrake_R`), radians (`0..max`).
    pub airbrake_r_rad: f32,
    /// Nose landing gear extension (`gear_nose`), `0.0` retracted .. `1.0` down & locked.
    pub gear_nose_deploy: f32,
    /// Nosewheel steering angle (`gear_nose`), radians (+ nose right).
    pub gear_nose_steer_rad: f32,
    /// Nose strut oleo compression in metres (`>= 0.0`).
    pub gear_nose_compress_m: f32,
    /// Left main landing gear extension (`gear_main_L`), `0.0..=1.0`.
    pub gear_main_l_deploy: f32,
    /// Left main oleo compression in metres (`>= 0.0`).
    pub gear_main_l_compress_m: f32,
    /// Right main landing gear extension (`gear_main_R`), `0.0..=1.0`.
    pub gear_main_r_deploy: f32,
    /// Right main oleo compression in metres (`>= 0.0`).
    pub gear_main_r_compress_m: f32,
    /// Bubble canopy opening (`canopy`), `0.0` closed .. `1.0` fully open.
    pub canopy_open: f32,
    /// Variable exhaust nozzle aperture (`nozzle`), `0.0` narrowest .. `1.0` full afterburner flare.
    pub nozzle_open: f32,
    /// Afterburner plume intensity/scale (`afterburner_plume`), `0.0` off .. `1.0` max reheat.
    pub afterburner_plume: f32,
    /// How far nozzles that can swing turn the thrust, radians, positive for nose up.
    pub nozzle_vector_rad: f32,
    /// How far they turn it sideways, radians, positive for nose right.
    pub nozzle_yaw_rad: f32,
    /// How much farther than `nozzle_vector_rad` the right nozzle swings, and
    /// the left one less, radians.
    pub nozzle_split_rad: f32,
    /// How much farther than `nozzle_open` the right nozzle is open, and the
    /// left one less.
    pub nozzle_apart: f32,
    /// How much stronger than `afterburner_plume` the right flame is, and the
    /// left one less.
    pub plume_apart: f32,
    /// Left canard (`canard_L`), radians (+ leading edge up).
    pub canard_l_rad: f32,
    /// Right canard (`canard_R`), radians (+ leading edge up).
    pub canard_r_rad: f32,
    /// Side weapon bay doors, `0.0` shut .. `1.0` open.
    pub bay_side_open: f32,
    /// Main weapon bay doors, `0.0` shut .. `1.0` open.
    pub bay_main_open: f32,
    /// Carrier arrestor tailhook deployment (`tailhook`), `0.0` stowed .. `1.0` lowered.
    pub tailhook_deploy: f32,
    /// Refuelling probe or door, `0.0` stowed .. `1.0` out.
    pub probe: f32,
    /// Variable wing sweep (`wing_L` / `wing_R`), `0.0` forward/spread .. `1.0` fully swept aft.
    pub wing_sweep: f32,
}
