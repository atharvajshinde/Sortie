//! Textured glTF aircraft renderer.
//!
//! * **Medium/High tier:** per-pixel lite-PBR (`aircraft.frag`) with ORM map
//!   (R=AO, G=roughness, B=metallic) and 64² sky-cube environment reflection.
//! * **Potato tier:** fast per-vertex diffuse + hemisphere ambient + haze
//!   (`aircraft_potato.vert/.frag`) and soft blob shadow decals below 180 m AGL.
//! * **Hinged models** (the F-16C, [`crate::rig`]) are drawn as one opaque and
//!   one glass mesh with a matrix palette, animated at every LOD; the notes
//!   on nodes below are for the other aircraft.
//! * **LOD switching:** `lod0..lod3` with ±12% hysteresis; `lod2`/`lod3` merge
//!   static rest-pose nodes by material into 1 draw call per aircraft.
//! * **Animations:** drives control surfaces, nozzle iris, additive Mach-diamond
//!   afterburner plume, gear, canopy and tailhook. The 3D cockpit is drawn by
//!   [`crate::cockpit`].

use std::sync::Arc;

use glam::{Quat, Vec3};
use sortie_core::ramp::LandingLight;

use crate::avionics::AvionicsState;
use crate::flex::AirframeFlex;
use crate::hud::HudState;
use crate::pilot_body::PilotPose;
use crate::torn::LooseParts;

mod pass;
mod programs;
#[cfg(test)]
mod tests;
mod upload;
pub use pass::AircraftPass;
use pass::FIXED_EXIT_M;
use pass::MOVING_EXIT_M;
use pass::UNBENT;
use pass::plume_size_m;
use pass::side_of;
use programs::NO_RECT;
use programs::PbrProgram;
pub(crate) use programs::PotatoProgram;
pub use upload::AircraftGpu;
pub(crate) use upload::GpuPrimitive;
pub(crate) use upload::MESH_ATTRIBUTES;
use upload::Paint;
pub(crate) use upload::RigMesh;
use upload::animated_external_matrix;
pub(crate) use upload::upload_model_images;
pub(crate) use upload::upload_primitive;
pub(crate) use upload::upload_rig_mesh;

/// Attribute bindings shared by `aircraft.vert` and `aircraft_potato.vert`.
pub const AIRCRAFT_ATTRIBUTES: &[(u32, &str)] = &[(0, "a_position"), (1, "a_normal"), (2, "a_uv")];

/// Attribute bindings of the matrix-palette variants.
pub const RIG_ATTRIBUTES: &[(u32, &str)] = &[
    (0, "a_position"),
    (1, "a_normal"),
    (2, "a_uv"),
    (3, "a_bone"),
];

/// Hysteresis LOD switch thresholds in metres (for ~15 m fighter jets).
pub const LOD_DIST_0_TO_1_OUT_M: f32 = 200.0;
pub const LOD_DIST_1_TO_0_IN_M: f32 = 165.0;
pub const LOD_DIST_1_TO_2_OUT_M: f32 = 600.0;
pub const LOD_DIST_2_TO_1_IN_M: f32 = 500.0;
pub const LOD_DIST_2_TO_3_OUT_M: f32 = 1650.0;
pub const LOD_DIST_3_TO_2_IN_M: f32 = 1350.0;

/// How much farther away others count as from Potato's cockpit.
const THRIFTY_LOD_SCALE: f32 = 3.0;

/// How much farther away jets count as in Potato's outside views: the full
/// model ends at 80 m, where a jet is about 140 pixels wide.
const POTATO_LOD_SCALE: f32 = 2.5;

/// Coarsest detail that a broken jet has on Potato, by how many broken ones are
/// nearer and whether there are others at all. Several wrecks lie close
/// together after a fight, and only one of them is looked at.
fn wreck_lod(nearer: usize, broken: usize) -> usize {
    match (nearer, broken) {
        (0, 0 | 1) => 0,
        (0, _) => 1,
        _ => 2,
    }
}

/// Floor for the LOD of jet `i` among all that are drawn.
fn potato_floor(instances: &[AircraftInstance], i: usize) -> usize {
    let broken = |a: &AircraftInstance| !a.anim.loose.gone.is_empty();
    let me = &instances[i];
    if !broken(me) {
        return 0;
    }
    let far = me.position_rel_m.length_squared();
    let all = instances.iter().filter(|a| broken(a));
    let nearer = all
        .clone()
        .filter(|a| a.position_rel_m.length_squared() < far);
    wreck_lod(nearer.count(), all.count())
}

/// Selects external LOD index `0..=3` from camera distance with hysteresis.
pub fn select_lod(distance_m: f32, prev_lod: Option<usize>) -> usize {
    match prev_lod {
        Some(0) => {
            if distance_m > LOD_DIST_2_TO_3_OUT_M {
                3
            } else if distance_m > LOD_DIST_1_TO_2_OUT_M {
                2
            } else if distance_m > LOD_DIST_0_TO_1_OUT_M {
                1
            } else {
                0
            }
        }
        Some(1) => {
            if distance_m < LOD_DIST_1_TO_0_IN_M {
                0
            } else if distance_m > LOD_DIST_2_TO_3_OUT_M {
                3
            } else if distance_m > LOD_DIST_1_TO_2_OUT_M {
                2
            } else {
                1
            }
        }
        Some(2) => {
            if distance_m < LOD_DIST_1_TO_0_IN_M {
                0
            } else if distance_m < LOD_DIST_2_TO_1_IN_M {
                1
            } else if distance_m > LOD_DIST_2_TO_3_OUT_M {
                3
            } else {
                2
            }
        }
        Some(3) => {
            if distance_m < LOD_DIST_1_TO_0_IN_M {
                0
            } else if distance_m < LOD_DIST_2_TO_1_IN_M {
                1
            } else if distance_m < LOD_DIST_3_TO_2_IN_M {
                2
            } else {
                3
            }
        }
        _ => {
            if distance_m < 180.0 {
                0
            } else if distance_m < 550.0 {
                1
            } else if distance_m < 1500.0 {
                2
            } else {
                3
            }
        }
    }
}

/// Snapshot of animated external aircraft surfaces (decoupled from `sortie-sim`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AircraftAnim {
    pub flaperon_l_rad: f32,
    pub flaperon_r_rad: f32,
    pub lef_l_rad: f32,
    pub lef_r_rad: f32,
    pub stabilator_l_rad: f32,
    pub stabilator_r_rad: f32,
    pub rudder_rad: f32,
    pub airbrake_l_rad: f32,
    pub airbrake_r_rad: f32,
    pub gear_nose_deploy: f32,
    pub gear_nose_steer_rad: f32,
    pub gear_nose_compress_m: f32,
    pub gear_main_l_deploy: f32,
    pub gear_main_l_compress_m: f32,
    pub gear_main_r_deploy: f32,
    pub gear_main_r_compress_m: f32,
    pub canopy_open: f32,
    pub nozzle_open: f32,
    pub afterburner_plume: f32,
    /// How much farther than `nozzle_open` a twin's starboard nozzle is open,
    /// and the port one less.
    pub nozzle_apart: f32,
    /// How much stronger than `afterburner_plume` its starboard flame is, and
    /// the port one weaker.
    pub plume_apart: f32,
    pub tailhook_deploy: f32,
    /// Turn of nozzles that swing, `+` tips the exhaust up.
    pub nozzle_vector_rad: f32,
    /// Sideways turn of round nozzles, `+` swings the exhaust to starboard.
    pub nozzle_yaw_rad: f32,
    /// How much farther up the starboard nozzle tips, and the port one less.
    pub nozzle_split_rad: f32,
    /// All-moving canards, `+` leading edge up.
    pub canard_l_rad: f32,
    pub canard_r_rad: f32,
    /// Doors of the side and the main weapon bays, 0 to 1.
    pub bay_side_open: f32,
    pub bay_main_open: f32,
    /// Variable wing sweep (`wing_L` / `wing_R`), 0.0 spread to 1.0 fully swept aft.
    pub wing_sweep: f32,
    /// Distance the wheels have rolled, metres.
    pub wheel_travel_m: f32,
    /// Wingtip missiles gone from their rails (0 to 2).
    pub missiles_fired: u8,
    /// Bolt-on loadout: 0 for none, else one more than its index in the list
    /// given to `Renderer::load_stores`.
    pub loadout: u8,
    /// Bit per store slot, set once that store has left.
    pub stores_gone: u32,
    /// The wing tanks that are part of the model have left, port and starboard.
    pub tanks_gone: [bool; 2],
    /// How far the refuelling probe is out, 0 to 1; most jets have none.
    pub probe: f32,
    /// No power for any lamp outside, or nobody aboard.
    pub lights_off: bool,
    /// Switches of the lamps outside, but for the one on the nose gear.
    pub lamps: JetLamps,
    /// Switch of the lamp on the nose gear, which burns with the gear down.
    pub landing_light: LandingLight,
    /// Pilot's head, `+` right and `+` up.
    pub head_yaw_rad: f32,
    pub head_pitch_rad: f32,
    /// Bending of wings, tailplanes and fins.
    pub flex: AirframeFlex,
    /// The pilot has left, and the canopy went first.
    pub ejected: bool,
    /// Pilot and seat are left out: [`crate::jumper::Aboard`] draws finer ones.
    /// The renderer sets it for jets near the camera.
    pub crew_apart: bool,
    /// Shift and turn, in the axes of the jet, that take a point of the shut
    /// canopy to where it flies now. Without them it is not drawn once the
    /// pilot has left.
    pub canopy_off: Option<(Vec3, Quat)>,
    /// How black a fire has made it, `0..=1`.
    pub burnt: f32,
    /// What has broken off it.
    pub loose: LooseParts,
}

/// How the lamps outside are switched, brightnesses `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JetLamps {
    /// Red, green and white position lights.
    pub position: f32,
    /// They flash.
    pub flashing: bool,
    /// Flashes of the anti-collision light in one turn; 0 is off.
    pub strobe: u8,
    /// How bright those are.
    pub strobe_level: f32,
    /// Dim strips for pilots in formation.
    pub formation: f32,
    /// Floodlights on the fins.
    pub tail: f32,
    /// Light on the refuelling door.
    pub refuel: f32,
    /// White light that says who this is.
    pub identification: f32,
}

impl Default for JetLamps {
    /// As in ordinary flight.
    fn default() -> Self {
        Self {
            position: 1.0,
            flashing: false,
            strobe: 1,
            strobe_level: 1.0,
            formation: 0.0,
            tail: 0.0,
            refuel: 0.0,
            identification: 0.0,
        }
    }
}

impl AircraftAnim {
    /// How far the nozzle is open on this side: `1.0` port, `-1.0` starboard,
    /// `0.0` in the middle.
    pub(crate) fn nozzle_on(&self, side: f32) -> f32 {
        (self.nozzle_open - side * self.nozzle_apart).clamp(0.0, 1.0)
    }

    /// Strength of the flame on this side.
    pub(crate) fn plume_on(&self, side: f32) -> f32 {
        (self.afterburner_plume - side * self.plume_apart).clamp(0.0, 1.0)
    }

    /// Turn of a round nozzle about its pivot; `side` is `1.0` to port and
    /// `-1.0` to starboard.
    pub(crate) fn nozzle_turn(&self, side: f32) -> Quat {
        let up = self.nozzle_vector_rad - side * self.nozzle_split_rad;
        Quat::from_rotation_y(self.nozzle_yaw_rad) * Quat::from_rotation_x(up)
    }
}

/// One external aircraft placed in camera-relative render space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AircraftInstance {
    /// Which loaded kind of jet it is: 0 is the player's.
    pub model: u8,
    /// Its paint, as `Renderer::livery_numbers` gives it: 0 is the model's own.
    pub livery: u8,
    /// Aircraft CG position relative to the camera eye (Y up, metres).
    pub position_rel_m: Vec3,
    /// Orientation mapping canonical glTF (`+Z` forward, `+Y` up) into render world.
    pub rotation: Quat,
    /// Control-surface / nozzle / afterburner animation state.
    pub anim: AircraftAnim,
    /// Optional forced LOD override (used in verification scenes; `None` = auto distance).
    pub forced_lod: Option<usize>,
    /// Optional ground offset below the aircraft for Potato blob shadows (`Some(agl_m)`).
    pub agl_m: Option<f32>,
}

/// Animated first-person cockpit control positions.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CockpitControls {
    /// Stick pitch command (`-1` nose down .. `+1` pull back / nose up).
    pub stick_pitch: f32,
    /// Stick roll command (`-1` left .. `+1` right).
    pub stick_roll: f32,
    /// Rudder pedal input (`-1` left .. `+1` right).
    pub yaw: f32,
    /// Throttle lever position (`0..=1`).
    pub throttle: f32,
    /// Canopy opening (`0` closed .. `1` open).
    pub canopy_open: f32,
    /// Landing gear lever: up or down.
    pub gear_lever_down: bool,
    /// It was blown off for an ejection.
    pub canopy_gone: bool,
}

/// The lights in a cockpit, `0.0..=1.0` each.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CabinLights {
    /// Glowing marks of the instrument panel. These come on when it is dark.
    pub front: f32,
    /// Those of the side consoles.
    pub consoles: f32,
    /// Those of the keys within `key_pad`.
    pub keys: f32,
    /// Floodlight over the instrument panel.
    pub flood_front: f32,
    /// Floodlight over the consoles.
    pub flood_consoles: f32,
    /// Lamp over the pilot's papers.
    pub chart: f32,
    /// Where the up-front keys are: `x` and `y` from the design eye point and
    /// half sizes, metres in cockpit space. Zero without a light of their own.
    pub key_pad: [f32; 4],
}

impl CabinLights {
    /// Every glowing mark on, no floodlight.
    pub const MARKS: Self = Self {
        front: 1.0,
        consoles: 1.0,
        keys: 1.0,
        flood_front: 0.0,
        flood_consoles: 0.0,
        chart: 0.0,
        key_pad: [0.0; 4],
    };
}

/// First-person 3D cockpit state anchored at `eye_point_cockpit`.
#[derive(Debug, Clone, PartialEq)]
pub struct CockpitInstance {
    /// Aircraft render-space rotation (maps cockpit `+Z` forward to world nose direction).
    pub rotation: Quat,
    /// Pilot's head away from the design eye point, metres in cockpit space
    /// (`+Y` up, `+Z` forward). The camera must be moved by the same amount.
    pub head_offset_m: Vec3,
    /// What G does to the pilot's sight: up to `1` blackout, down to `-1`
    /// red-out.
    pub g_effect: f32,
    /// Fog and ice on the glass, `0.0..=1.0`.
    pub fog: f32,
    /// Live control deflection for stick/throttle/pedals/canopy.
    pub controls: CockpitControls,
    /// Place of each switch, radians or metres, in the order of the jet's
    /// [`sortie_assets::CockpitControls`]; those left out stay as they are.
    pub switches: Arc<[f32]>,
    /// The lights in it.
    pub lights: CabinLights,
    /// Telemetry rendered onto `mfd_L`, `mfd_R`, `rwr`, and `ded`.
    pub hud: HudState,
    /// Engine, radar, threat, weapon and warning data for the cockpit.
    pub avionics: AvionicsState,
    /// The player's own body, or `None` to leave the seat empty.
    pub pilot: Option<PilotPose>,
    /// The jet itself from the place of a camera on it that films a part of
    /// it; the first of [`AvionicsState::cameras`] then shows only that.
    pub filmed: Option<AircraftInstance>,
    /// What the load does to screws and canopy frame.
    pub working: CockpitWorking,
}

/// How the cockpit's metal gives under load, in cockpit space (`+X` left,
/// `+Y` up, `+Z` forward).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CockpitWorking {
    /// Where loose things are pushed; length 1 at the jet's limit.
    pub push: Vec3,
    /// Rattling, `0..=1`.
    pub chatter: f32,
    /// Clock of the rattling, seconds.
    pub time_s: f32,
}
