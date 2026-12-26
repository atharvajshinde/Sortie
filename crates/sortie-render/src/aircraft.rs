//! Textured glTF aircraft renderer (`PLAN.md §5.2, §6.1–6.3`, D-052).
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

use std::cell::Cell;
use std::collections::HashMap;
use std::f32::consts::TAU;

use crate::renderer::NOWHERE;
use crate::sun_shadow::ShadowFrame;
use std::sync::Arc;

use glam::{Mat3, Mat4, Quat, Vec2, Vec3};
use sortie_assets::{AircraftExternalBundle, MaterialData, MeshVertex, ModelAsset};
use sortie_core::ramp::LandingLight;
use sortie_gl::{
    AttribKind, BlendMode, Buffer, BufferKind, BufferUsage, CubeTarget, CullMode, DepthMode,
    DepthTarget, Filter, Gl, GlError, IndexType, Program, ProgramDesc, Texture2d, TextureDesc,
    TextureFormat, Uniform, VertexArray, VertexAttribute, Wrap,
};

use crate::atmosphere::{AtmosphereUniforms, QualityTier};
use crate::avionics::AvionicsState;
use crate::flex::{AirframeFlex, FlexShape};
use crate::hud::HudState;
use crate::jet_lights::JetLights;
use crate::livery::LiveryGpu;
use crate::near_lamps::{Lamps, Reheat, ends_of_jet};
use crate::pilot_body::PilotPose;
use crate::rig::{Rig, Skinned};
use crate::scene::FallingStore;
use crate::shaders;
use crate::sky::{SkyPalette, SkyView};
use crate::stores::{StorePart, StoresGpu, Visible};
use crate::torn::{LooseParts, TornGpu};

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

#[derive(Debug)]
pub(crate) struct GpuPrimitive {
    pub(crate) vao: VertexArray,
    _vbo: Buffer,
    _ibo: Buffer,
    pub(crate) index_count: usize,
    pub(crate) material: Option<usize>,
    pub(crate) node_name: String,
    /// Rest-pose matrix from this primitive's space into model root space.
    pub(crate) rest_model: Mat4,
    /// Node local transform relative to parent (for animated nodes).
    pub(crate) local_t: Vec3,
    pub(crate) local_r: Quat,
    pub(crate) local_s: Vec3,
    /// Parent rest matrix in model root space.
    pub(crate) parent_rest: Mat4,
    /// Geometric hinge pivot in node-local space (used for smooth gap-free deflection).
    pub(crate) hinge_local: Vec3,
}

#[derive(Debug)]
struct LodGpu {
    primitives: Vec<GpuPrimitive>,
    /// Merged static nodes (`lod2`/`lod3`) already live in root space (no animation overhead).
    static_batched: bool,
}

#[derive(Debug)]
pub(crate) struct RigMesh {
    pub(crate) vao: VertexArray,
    _vbo: Buffer,
    _ibo: Buffer,
    pub(crate) index_count: usize,
    pub(crate) material: Option<usize>,
}

/// Hinged model: skeleton and an opaque and a glass mesh per LOD.
#[derive(Debug)]
struct RigGpu {
    rig: Rig,
    torn: TornGpu,
    lods: Vec<[Option<RigMesh>; 2]>,
}

impl RigGpu {
    fn mesh(&self, lod: usize, glass: bool) -> Option<&RigMesh> {
        self.lods[lod.min(3)][usize::from(glass)].as_ref()
    }
}

/// External aircraft model bundle uploaded once and shared across all instances.
#[derive(Debug)]
pub struct AircraftGpu {
    pub id: String,
    pub tier: QualityTier,
    images: Vec<Texture2d>,
    /// Other paints; `AircraftInstance::livery` counts them from 1.
    liveries: Vec<LiveryGpu>,
    materials: Vec<MaterialData>,
    lods: [LodGpu; 4],
    rig: Option<RigGpu>,
    pub(crate) stores: Option<StoresGpu>,
    afterburner_anchors: Vec<Vec3>,
    /// Half the width and height of square nozzles, metres.
    flat_nozzle_m: Option<Vec2>,
    /// Radius of a nozzle's exit when it is narrow and when it is wide,
    /// metres.
    nozzle_exit_m: [f32; 2],
    /// Pivots of round nozzles that swing every way, port first.
    nozzle_pivots: Option<[Vec3; 2]>,
    /// Lamps read from the model's empties.
    pub(crate) lights: JetLights,
    /// Which parts bend under load; models without hinges do not.
    flex: Option<FlexShape>,
}

impl AircraftGpu {
    /// `u_flex` of the hinged programs for `anim`; all zero leaves the jet
    /// straight.
    pub(crate) fn flex_rows(&self, anim: &AircraftAnim) -> [[f32; 4]; 5] {
        // A bent wing would no longer meet the edge it was torn from.
        let whole = self.flex.filter(|_| anim.loose.gone.is_empty());
        whole.map_or(UNBENT, |shape| shape.rows(&anim.flex))
    }

    /// Where the point `p` of the unbent jet is, in its own axes.
    pub(crate) fn flexed(&self, anim: &AircraftAnim, p: Vec3) -> Vec3 {
        self.flex.map_or(p, |shape| shape.at(&anim.flex, p))
    }

    /// Whether its parts hang on hinges and are drawn in one call.
    pub(crate) fn is_hinged(&self) -> bool {
        self.rig.is_some()
    }

    /// The opaque meshes of a hinged model for `anim` with the bones of each:
    /// one while the jet is whole, two once something has broken off.
    pub(crate) fn rig_opaque(
        &self,
        lod: usize,
        anim: &AircraftAnim,
    ) -> Vec<(&RigMesh, Vec<[f32; 4]>)> {
        let Some(r) = &self.rig else {
            return Vec::new();
        };
        let rows = r.rig.pose(anim).rows();
        if anim.loose.gone.is_empty() {
            r.mesh(lod, false).map(|m| (m, rows)).into_iter().collect()
        } else {
            r.torn.meshes(lod, anim, rows).collect()
        }
    }

    /// Distance from the camera to the nearest part of a jet, metres.
    fn nearest_m(&self, inst: &AircraftInstance) -> f32 {
        match &self.rig {
            Some(r) if !inst.anim.loose.gone.is_empty() => {
                let loose = &inst.anim.loose;
                loose.nearest_m(r.torn.breaks, inst.position_rel_m, inst.rotation)
            }
            _ => inst.position_rel_m.length(),
        }
    }

    /// LOD `lod`'s primitives posed for `anim`, with their model-root
    /// matrices (sun-shadow casters).
    pub(crate) fn posed_primitives<'a>(
        &'a self,
        lod: usize,
        anim: &'a AircraftAnim,
    ) -> impl Iterator<Item = (&'a GpuPrimitive, Mat4)> + 'a {
        let lod = &self.lods[lod.min(3)];
        lod.primitives.iter().filter_map(move |p| {
            if lod.static_batched {
                Some((p, p.rest_model))
            } else {
                animated_external_matrix(p, anim).map(|m| (p, m))
            }
        })
    }

    /// Uploads an external multi-LOD bundle, decoding/uploading shared textures once.
    pub fn upload(
        gl: &Gl,
        bundle: &AircraftExternalBundle,
        tier: QualityTier,
    ) -> Result<Self, GlError> {
        let aniso = tier.terrain_anisotropy();
        let images = upload_model_images(gl, &bundle.lods[0], aniso)?;
        let materials = bundle.lods[0].materials.clone();

        let rig = match Rig::from_model(&bundle.lods[0]) {
            Some(rig) => Some(upload_rig(gl, rig, bundle)?),
            None => None,
        };
        let flex = rig
            .as_ref()
            .and_then(|_| FlexShape::from_model(&bundle.lods[0]));
        let lod = |i: usize| {
            if rig.is_some() {
                Ok(LodGpu {
                    primitives: Vec::new(),
                    static_batched: false,
                })
            } else {
                upload_lod(gl, &bundle.lods[i], i >= 2)
            }
        };
        let lods = [lod(0)?, lod(1)?, lod(2)?, lod(3)?];

        let mut raw_anchors: Vec<Vec3> = bundle.lods[0]
            .empties
            .nozzle_centers
            .iter()
            .map(|(_, p)| *p)
            .collect();
        if raw_anchors.is_empty() {
            raw_anchors = bundle.lods[0]
                .empties
                .afterburner_plumes
                .iter()
                .map(|(_, p)| *p)
                .collect();
        }
        if raw_anchors.is_empty() {
            raw_anchors.push(Vec3::new(0.0, 0.0, -5.9));
        }
        // Snap each exhaust anchor to the actual aft fuselage nozzle-exit vertices
        // near its (X, Y) axis so the flame never detaches behind the petals.
        // Hinged models mark the exit plane exactly.
        let afterburner_anchors = if rig.is_some() {
            raw_anchors
        } else {
            resolve_nozzle_exit_anchors(&bundle.lods[0], &raw_anchors)
        };

        let flat_nozzle_m = bundle.lods[0].find_node("nozzle_half_size").map(|n| {
            bundle.lods[0]
                .rest_world_matrix(n)
                .w_axis
                .truncate()
                .truncate()
        });

        let model = &bundle.lods[0];
        let nozzle_exit_m = match (model.find_node("nozzle_exit_radii"), rig.is_some()) {
            (Some(n), _) => {
                let at = model.rest_world_matrix(n).w_axis;
                [at.x, at.y]
            }
            (None, true) => MOVING_EXIT_M,
            (None, false) => [FIXED_EXIT_M; 2],
        };
        let pivot = |name: &str| {
            let n = model.find_node(name)?;
            Some(model.rest_world_matrix(n).w_axis.truncate())
        };
        let nozzle_pivots = pivot("nozzle_L")
            .zip(pivot("nozzle_R"))
            .map(|(l, r)| [l, r]);

        Ok(Self {
            id: bundle.id.clone(),
            tier,
            images,
            liveries: Vec::new(),
            materials,
            lods,
            rig,
            stores: None,
            afterburner_anchors,
            flat_nozzle_m,
            nozzle_exit_m,
            nozzle_pivots,
            lights: JetLights::from_model(&bundle.lods[0]),
            flex,
        })
    }

    /// Direction and start of the flame whose nozzle rests at `anchor`.
    fn flame_at(&self, anim: &AircraftAnim, anchor: Vec3) -> (Quat, Vec3) {
        match self.nozzle_pivots {
            Some([l, r]) => {
                let (pivot, side) = if anchor.x > 0.0 { (l, 1.0) } else { (r, -1.0) };
                let turn = anim.nozzle_turn(side);
                (turn, pivot + turn * (anchor - pivot))
            }
            None => (Quat::from_rotation_x(anim.nozzle_vector_rad), anchor),
        }
    }

    /// Where the flames of `inst` burn, as one lamp.
    pub(crate) fn reheat(&self, inst: &AircraftInstance) -> Option<Reheat> {
        // Each engine counts by its own flame, so that a twin with one dead
        // engine shines on the side of the other.
        let mut burning = 0.0;
        let mut sum = Vec3::ZERO;
        for &anchor in &self.afterburner_anchors {
            let side = side_of(anchor);
            let ab = inst.anim.plume_on(side);
            if ab <= 0.02 {
                continue;
            }
            // The brightest part ends a third of the way down the flame.
            let open = inst.anim.nozzle_on(side);
            let (_, length_m) = plume_size_m(self.nozzle_exit_m, open, ab);
            let (tip, at) = self.flame_at(&inst.anim, anchor);
            sum += ab * (at + tip * Vec3::NEG_Z * (0.33 * length_m));
            burning += ab;
        }
        if burning <= 0.0 {
            return None;
        }
        Some(Reheat {
            at_rel_m: inst.position_rel_m + inst.rotation * (sum / burning),
            burning,
            low: inst.agl_m.is_some_and(|h| h < 150.0),
        })
    }

    /// The added paints, which `AircraftInstance::livery` counts from 1.
    pub(crate) fn liveries_mut(&mut self) -> &mut Vec<LiveryGpu> {
        &mut self.liveries
    }

    pub(crate) fn liveries(&self) -> &[LiveryGpu] {
        &self.liveries
    }

    fn paint(&self, inst: &AircraftInstance) -> Paint<'_> {
        let livery = usize::from(inst.livery).checked_sub(1);
        Paint {
            images: &self.images,
            livery: livery.and_then(|i| self.liveries.get(i)),
            light: 1.0 - 0.88 * inst.anim.burnt.clamp(0.0, 1.0),
        }
    }

    /// Uploads the bolt-on loadouts of a hinged model.
    pub(crate) fn load_stores(
        &mut self,
        gl: &Gl,
        model: &ModelAsset,
        loadouts: &[Vec<StorePart>],
    ) -> Result<(), GlError> {
        let aniso = self.tier.terrain_anisotropy();
        self.stores = Some(StoresGpu::upload(gl, model, loadouts, aniso)?);
        Ok(())
    }

    /// Texture VRAM used by this shared aircraft type (bytes, including mips).
    pub fn texture_bytes(&self) -> usize {
        let stores = self.stores.iter().flat_map(|s| &s.images);
        let liveries = self.liveries.iter().map(|l| &l.picture);
        let all = self.images.iter().chain(stores).chain(liveries);
        all.map(Texture2d::size_bytes).sum()
    }
}

/// What a mesh is painted with.
#[derive(Clone, Copy)]
struct Paint<'a> {
    images: &'a [Texture2d],
    /// Replaces the material's own colour picture and roughness.
    livery: Option<&'a LiveryGpu>,
    /// Share of its colour that soot leaves.
    light: f32,
}

pub(crate) fn upload_model_images(
    gl: &Gl,
    model: &ModelAsset,
    anisotropy: f32,
) -> Result<Vec<Texture2d>, GlError> {
    // Identify which image slots hold sRGB base-color maps vs linear ORM/data maps.
    let mut is_srgb = vec![false; model.images.len()];
    for mat in &model.materials {
        if let Some(i) = mat.base_color_tex
            && let Some(flag) = is_srgb.get_mut(i)
        {
            *flag = true;
        }
    }
    let mut out = Vec::with_capacity(model.images.len());
    for (idx, img) in model.images.iter().enumerate() {
        let format = if is_srgb[idx] {
            TextureFormat::Srgba8
        } else {
            TextureFormat::Rgba8
        };
        let tex = gl.create_texture_2d(&TextureDesc {
            width: img.width,
            height: img.height,
            format,
            filter: Filter::Trilinear,
            wrap: Wrap::Repeat,
            anisotropy,
            data: Some(&img.rgba),
        })?;
        out.push(tex);
    }
    Ok(out)
}

fn upload_rig(gl: &Gl, rig: Rig, bundle: &AircraftExternalBundle) -> Result<RigGpu, GlError> {
    let mut lods = Vec::with_capacity(4);
    for model in &bundle.lods {
        // Later LODs are loaded without images but keep the material table.
        let [opaque, glass] = rig.skin(model);
        lods.push([upload_rig_mesh(gl, &opaque)?, upload_rig_mesh(gl, &glass)?]);
    }
    let torn = TornGpu::upload(gl, &bundle.id, &rig, &bundle.lods)?;
    Ok(RigGpu { rig, torn, lods })
}

pub(crate) fn upload_rig_mesh(gl: &Gl, mesh: &Skinned) -> Result<Option<RigMesh>, GlError> {
    if mesh.indices.is_empty() {
        return Ok(None);
    }
    let mut vbytes = Vec::with_capacity(mesh.vertices.len() * MeshVertex::STRIDE);
    for (v, bone) in &mesh.vertices {
        v.write_le(&mut vbytes);
        // The byte after the packed normal is padding in `MeshVertex`.
        let pad = vbytes.len() - MeshVertex::STRIDE + 15;
        vbytes[pad] = *bone;
    }
    let ibytes: Vec<u8> = mesh.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
    let mut vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Static)?;
    vbo.upload(&vbytes)?;
    let mut ibo = gl.create_buffer(BufferKind::Index, BufferUsage::Static)?;
    ibo.upload(&ibytes)?;
    let attr = |location, components, kind, offset| VertexAttribute {
        location,
        components,
        kind,
        offset,
    };
    let vao = gl.create_vertex_array(
        &vbo,
        Some((&ibo, IndexType::U32)),
        MeshVertex::STRIDE,
        &[
            attr(0, 3, AttribKind::F32, 0),
            attr(1, 3, AttribKind::I8Norm, 12),
            attr(2, 2, AttribKind::F32, 16),
            attr(3, 1, AttribKind::U8, 15),
        ],
    )?;
    Ok(Some(RigMesh {
        vao,
        _vbo: vbo,
        _ibo: ibo,
        index_count: mesh.indices.len(),
        material: mesh.material,
    }))
}

fn upload_lod(gl: &Gl, model: &ModelAsset, merge_static: bool) -> Result<LodGpu, GlError> {
    let mut primitives = Vec::new();
    if merge_static {
        // Merge rest-pose nodes by material into single draw calls for far LOD2/LOD3.
        let mut by_mat: HashMap<Option<usize>, (Vec<MeshVertex>, Vec<u32>)> = HashMap::new();
        for (idx, node) in model.nodes.iter().enumerate() {
            if node.primitives.is_empty() {
                continue;
            }
            let world = model.rest_world_matrix(idx);
            let nmat = Mat3::from_mat4(world).inverse().transpose();
            for prim in &node.primitives {
                let entry = by_mat.entry(prim.material).or_default();
                let base = entry.0.len() as u32;
                for v in &prim.vertices {
                    let p = world.transform_point3(Vec3::from_array(v.position));
                    let n_raw = v.normal.map(|c| f32::from(c) / 127.0);
                    let n = (nmat * Vec3::from_array(n_raw)).normalize_or_zero();
                    entry
                        .0
                        .push(MeshVertex::new(p.to_array(), n.to_array(), v.uv));
                }
                entry.1.extend(prim.indices.iter().map(|&i| base + i));
            }
        }
        for (mat, (verts, inds)) in by_mat {
            if inds.is_empty() {
                continue;
            }
            primitives.push(upload_primitive(
                gl,
                &verts,
                &[],
                &inds,
                mat,
                "batched_static",
                Mat4::IDENTITY,
                Vec3::ZERO,
                Quat::IDENTITY,
                Vec3::ONE,
                Mat4::IDENTITY,
            )?);
        }
    } else {
        for (idx, node) in model.nodes.iter().enumerate() {
            if node.primitives.is_empty() {
                continue;
            }
            let rest = model.rest_world_matrix(idx);
            let parent_rest = node
                .parent
                .map_or(Mat4::IDENTITY, |p| model.rest_world_matrix(p));
            for prim in &node.primitives {
                primitives.push(upload_primitive(
                    gl,
                    &prim.vertices,
                    &[],
                    &prim.indices,
                    prim.material,
                    &node.name,
                    rest,
                    node.local_translation,
                    node.local_rotation,
                    node.local_scale,
                    parent_rest,
                )?);
            }
        }
    }
    Ok(LodGpu {
        primitives,
        static_batched: merge_static,
    })
}

/// Layout of [`MeshVertex`], with the tag of loose screws in its padding.
pub(crate) const MESH_ATTRIBUTES: [VertexAttribute; 4] = [
    VertexAttribute {
        location: 0,
        components: 3,
        kind: AttribKind::F32,
        offset: 0,
    },
    VertexAttribute {
        location: 1,
        components: 3,
        kind: AttribKind::I8Norm,
        offset: 12,
    },
    VertexAttribute {
        location: 2,
        components: 2,
        kind: AttribKind::F32,
        offset: 16,
    },
    VertexAttribute {
        location: 3,
        components: 1,
        kind: AttribKind::U8,
        offset: 15,
    },
];

/// Uploads a node's mesh. The byte beside each normal is attribute 3, which
/// `tags` fills; without tags it is 0.
#[allow(clippy::too_many_arguments)]
pub(crate) fn upload_primitive(
    gl: &Gl,
    vertices: &[MeshVertex],
    tags: &[u8],
    indices: &[u32],
    material: Option<usize>,
    node_name: &str,
    rest_model: Mat4,
    local_t: Vec3,
    local_r: Quat,
    local_s: Vec3,
    parent_rest: Mat4,
) -> Result<GpuPrimitive, GlError> {
    let mut vbytes = Vec::with_capacity(vertices.len() * MeshVertex::STRIDE);
    for (i, v) in vertices.iter().enumerate() {
        v.write_le(&mut vbytes);
        let pad = vbytes.len() - MeshVertex::STRIDE + 15;
        vbytes[pad] = tags.get(i).copied().unwrap_or(0);
    }
    let idx_type = if vertices.len() <= usize::from(u16::MAX) + 1 {
        IndexType::U16
    } else {
        IndexType::U32
    };
    let ibytes: Vec<u8> = match idx_type {
        IndexType::U16 => indices
            .iter()
            .flat_map(|&i| u16::try_from(i).unwrap_or(u16::MAX).to_le_bytes())
            .collect(),
        IndexType::U32 => indices.iter().flat_map(|i| i.to_le_bytes()).collect(),
    };
    let mut vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Static)?;
    vbo.upload(&vbytes)?;
    let mut ibo = gl.create_buffer(BufferKind::Index, BufferUsage::Static)?;
    ibo.upload(&ibytes)?;
    let hinge_local = compute_hinge_local(node_name, vertices);
    let vao = gl.create_vertex_array(
        &vbo,
        Some((&ibo, idx_type)),
        MeshVertex::STRIDE,
        &MESH_ATTRIBUTES,
    )?;
    Ok(GpuPrimitive {
        vao,
        _vbo: vbo,
        _ibo: ibo,
        index_count: indices.len(),
        material,
        node_name: node_name.to_owned(),
        rest_model,
        local_t,
        local_r,
        local_s,
        parent_rest,
        hinge_local,
    })
}

/// Half the width searched for a nozzle, metres: any wider and the tail booms
/// of the F-15C, which reach further back, pull the flame off its nozzle.
const NOZZLE_HALF_WIDTH_M: f32 = 0.65;

/// Computes actual nozzle exit coordinates from aft `fuselage` mesh vertices
/// around each `nozzle_center_*` X axis, tucked 0.12 m inside the nozzle throat.
fn resolve_nozzle_exit_anchors(model: &ModelAsset, raw_anchors: &[Vec3]) -> Vec<Vec3> {
    let Some(fus_idx) = model.find_node("fuselage") else {
        return raw_anchors.to_vec();
    };
    let fus_node = &model.nodes[fus_idx];
    let world = model.rest_world_matrix(fus_idx);
    let mut all_aft = Vec::new();
    for prim in &fus_node.primitives {
        for v in &prim.vertices {
            let p = world.transform_point3(Vec3::from_array(v.position));
            if p.z < -3.0 {
                all_aft.push(p);
            }
        }
    }
    if all_aft.is_empty() {
        return raw_anchors.to_vec();
    }
    raw_anchors
        .iter()
        .map(|&anchor| {
            let mut min_z = f32::INFINITY;
            for &p in &all_aft {
                if (p.x - anchor.x).abs() <= NOZZLE_HALF_WIDTH_M {
                    min_z = min_z.min(p.z);
                }
            }
            if !min_z.is_finite() {
                return anchor;
            }
            let mut min_x = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            let mut min_y = f32::INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            for &p in &all_aft {
                if (p.x - anchor.x).abs() <= NOZZLE_HALF_WIDTH_M && p.z <= min_z + 0.15 {
                    min_x = min_x.min(p.x);
                    max_x = max_x.max(p.x);
                    min_y = min_y.min(p.y);
                    max_y = max_y.max(p.y);
                }
            }
            if !min_y.is_finite() {
                return Vec3::new(anchor.x, anchor.y, min_z + 0.12);
            }
            Vec3::new(0.5 * (min_x + max_x), 0.5 * (min_y + max_y), min_z + 0.12)
        })
        .collect()
}

/// Computes a node-local hinge point from mesh bounds so split control surfaces
/// pivot smoothly along their root/hinge chord rather than detaching.
fn compute_hinge_local(node_name: &str, vertices: &[MeshVertex]) -> Vec3 {
    let mut mn = Vec3::splat(f32::INFINITY);
    let mut mx = Vec3::splat(f32::NEG_INFINITY);
    for v in vertices {
        let p = Vec3::from_array(v.position);
        mn = mn.min(p);
        mx = mx.max(p);
    }
    if !mn.x.is_finite() {
        return Vec3::ZERO;
    }
    let mid = 0.5 * (mn + mx);
    match node_name {
        "flaperon_L" | "flaperon_R" | "aileron_L" | "aileron_R" => {
            Vec3::new(mid.x, mid.y, mn.z + 0.72 * (mx.z - mn.z))
        }
        "stabilator_L" | "stabilator_R" => Vec3::new(mid.x, mid.y, mn.z + 0.55 * (mx.z - mn.z)),
        "rudder" | "rudder_L" | "rudder_R" => Vec3::new(mid.x, mid.y, mn.z + 0.75 * (mx.z - mn.z)),
        _ => Vec3::ZERO,
    }
}

/// Computes an animated node's model-root matrix from its rest pose and §6.2 animation state.
///
/// Canonical glTF aircraft frame: `+Z` forward (nose), `+Y` up, `+X` port (left wing).
/// Right-hand rule around `+X`: positive angle raises `-Z` trailing edge UP.
fn animated_external_matrix(prim: &GpuPrimitive, anim: &AircraftAnim) -> Option<Mat4> {
    let (mut dt, mut dr, mut ds) = (Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    let mut pivot_about_hinge = false;
    match prim.node_name.as_str() {
        "flaperon_L" | "aileron_L" => {
            dr = Quat::from_rotation_x(-anim.flaperon_l_rad.clamp(-0.14, 0.14));
            pivot_about_hinge = true;
        }
        "flaperon_R" | "aileron_R" => {
            dr = Quat::from_rotation_x(-anim.flaperon_r_rad.clamp(-0.14, 0.14));
            pivot_about_hinge = true;
        }
        "lef_L" => dr = Quat::from_rotation_x(-anim.lef_l_rad),
        "lef_R" => dr = Quat::from_rotation_x(-anim.lef_r_rad),
        "stabilator_L" => {
            dr = Quat::from_rotation_x(-anim.stabilator_l_rad.clamp(-0.28, 0.28));
            pivot_about_hinge = true;
        }
        "stabilator_R" => {
            dr = Quat::from_rotation_x(-anim.stabilator_r_rad.clamp(-0.28, 0.28));
            pivot_about_hinge = true;
        }
        "rudder" | "rudder_L" | "rudder_R" => {
            dr = Quat::from_rotation_y(-anim.rudder_rad.clamp(-0.30, 0.30));
            pivot_about_hinge = true;
        }
        "airbrake_L" => dr = Quat::from_rotation_y(anim.airbrake_l_rad),
        "airbrake_R" => dr = Quat::from_rotation_y(-anim.airbrake_r_rad),
        "canopy" if anim.ejected => return None,
        "canopy" => dr = Quat::from_rotation_x(-anim.canopy_open * 0.68),
        "tailhook" => dr = Quat::from_rotation_x(anim.tailhook_deploy * 0.55),
        "nozzle" | "nozzle_L" | "nozzle_R" => {
            let s = 1.0 + 0.14 * anim.nozzle_open.clamp(0.0, 1.0);
            ds = Vec3::new(s, s, 1.0);
        }
        "gear_nose" => {
            if anim.gear_nose_deploy <= 0.01 {
                return None;
            }
            dr = Quat::from_rotation_x((1.0 - anim.gear_nose_deploy) * 1.55)
                * Quat::from_rotation_y(-anim.gear_nose_steer_rad);
            dt.y = anim.gear_nose_compress_m;
        }
        "gear_main_L" => {
            if anim.gear_main_l_deploy <= 0.01 {
                return None;
            }
            dr = Quat::from_rotation_z(-(1.0 - anim.gear_main_l_deploy) * 1.48);
            dt.y = anim.gear_main_l_compress_m;
        }
        "gear_main_R" => {
            if anim.gear_main_r_deploy <= 0.01 {
                return None;
            }
            dr = Quat::from_rotation_z((1.0 - anim.gear_main_r_deploy) * 1.48);
            dt.y = anim.gear_main_r_compress_m;
        }
        _ => return Some(prim.rest_model),
    }
    if pivot_about_hinge {
        let p = prim.hinge_local;
        let hinge_xform =
            Mat4::from_translation(p) * Mat4::from_quat(dr) * Mat4::from_translation(-p);
        let rest_local =
            Mat4::from_scale_rotation_translation(prim.local_s, prim.local_r, prim.local_t);
        return Some(prim.parent_rest * rest_local * hinge_xform);
    }
    let local = Mat4::from_scale_rotation_translation(
        prim.local_s * ds,
        prim.local_r * dr,
        prim.local_t + dt,
    );
    Some(prim.parent_rest * local)
}

struct PbrProgram {
    program: Program,
    atmo: AtmosphereUniforms,
    u_model: Uniform,
    u_normal_matrix: Uniform,
    u_view_proj: Uniform,
    u_base_tex: Uniform,
    u_orm_tex: Uniform,
    u_sky_cube: Uniform,
    u_base_color_factor: Uniform,
    u_has_base_tex: Uniform,
    u_has_orm_tex: Uniform,
    u_metallic_factor: Uniform,
    u_roughness_factor: Uniform,
    u_livery: Uniform,
    u_env_strength: Uniform,
    u_two_sided: Uniform,
    u_emissive_mode: Uniform,
    u_emissive_tint: Uniform,
    u_body: Uniform,
    u_shadow_tex: Uniform,
    u_shadow_matrix: Uniform,
    u_shadow_on: Uniform,
    u_glass_uv: Uniform,
    u_nozzle_uv: Uniform,
    u_normal_tex: Uniform,
    u_bones: Uniform,
    u_flex: Uniform,
}

impl PbrProgram {
    /// Compiles the lite-PBR program with the given shader variants, for
    /// hinged models if `bones` is set.
    fn new(gl: &Gl, label: &str, defines: &str, bones: bool) -> Result<Self, GlError> {
        let palette = if bones { shaders::BONES_VERT } else { "" };
        let program = gl.create_program(&ProgramDesc {
            label,
            vertex: &format!("{defines}{palette}{}", shaders::AIRCRAFT_VERT),
            fragment: &format!("{defines}{}", shaders::AIRCRAFT_FRAG),
            attributes: if bones {
                RIG_ATTRIBUTES
            } else {
                AIRCRAFT_ATTRIBUTES
            },
            fragment_output: "frag_color",
        })?;
        Ok(Self::with_program(program))
    }

    /// Blended canopy glass of hinged models.
    fn glass(gl: &Gl) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label: "aircraft-glass",
            vertex: &format!("{}{}", shaders::BONES_VERT, shaders::AIRCRAFT_VERT),
            fragment: shaders::AIRCRAFT_GLASS_FRAG,
            attributes: RIG_ATTRIBUTES,
            fragment_output: "frag_color",
        })?;
        Ok(Self::with_program(program))
    }

    fn with_program(program: Program) -> Self {
        Self {
            u_normal_tex: program.uniform("u_normal_tex"),
            u_bones: program.uniform("u_bones"),
            u_flex: program.uniform("u_flex"),
            atmo: AtmosphereUniforms::new(&program),
            u_model: program.uniform("u_model"),
            u_normal_matrix: program.uniform("u_normal_matrix"),
            u_view_proj: program.uniform("u_view_proj"),
            u_base_tex: program.uniform("u_base_tex"),
            u_orm_tex: program.uniform("u_orm_tex"),
            u_sky_cube: program.uniform("u_sky_cube"),
            u_base_color_factor: program.uniform("u_base_color_factor"),
            u_has_base_tex: program.uniform("u_has_base_tex"),
            u_has_orm_tex: program.uniform("u_has_orm_tex"),
            u_metallic_factor: program.uniform("u_metallic_factor"),
            u_roughness_factor: program.uniform("u_roughness_factor"),
            u_livery: program.uniform("u_livery"),
            u_env_strength: program.uniform("u_env_strength"),
            u_two_sided: program.uniform("u_two_sided"),
            u_emissive_mode: program.uniform("u_emissive_mode"),
            u_emissive_tint: program.uniform("u_emissive_tint"),
            u_body: program.uniform("u_body"),
            u_shadow_tex: program.uniform("u_shadow_tex"),
            u_shadow_matrix: program.uniform("u_shadow_matrix"),
            u_shadow_on: program.uniform("u_shadow_on"),
            u_glass_uv: program.uniform("u_glass_uv"),
            u_nozzle_uv: program.uniform("u_nozzle_uv"),
            program,
        }
    }
}

/// Atlas rectangle that holds nothing: the F-15C and F/A-18C atlases are not
/// mapped, so the procedural skin treats all of them as painted metal.
const NO_RECT: [f32; 4] = [2.0, 2.0, 2.0, 2.0];

pub(crate) struct PotatoProgram {
    pub(crate) program: Program,
    pub(crate) atmo: AtmosphereUniforms,
    pub(crate) u_model: Uniform,
    pub(crate) u_normal_matrix: Uniform,
    pub(crate) u_view_proj: Uniform,
    pub(crate) u_base_tex: Uniform,
    pub(crate) u_base_color_factor: Uniform,
    pub(crate) u_has_base_tex: Uniform,
    pub(crate) u_two_sided: Uniform,
    pub(crate) u_emissive_mode: Uniform,
    pub(crate) u_emissive_tint: Uniform,
    u_bones: Uniform,
    u_flex: Uniform,
}

impl PotatoProgram {
    fn variant(gl: &Gl, bones: bool) -> Result<Self, GlError> {
        if bones {
            Self::with_prelude(gl, shaders::BONES_VERT, RIG_ATTRIBUTES)
        } else {
            Self::with_prelude(gl, "", AIRCRAFT_ATTRIBUTES)
        }
    }

    /// Program with `prelude` in front of the vertex shader.
    pub(crate) fn with_prelude(
        gl: &Gl,
        prelude: &str,
        attributes: &[(u32, &str)],
    ) -> Result<Self, GlError> {
        let pot_prog = gl.create_program(&ProgramDesc {
            label: "aircraft-potato",
            vertex: &format!("{prelude}{}", shaders::AIRCRAFT_POTATO_VERT),
            fragment: shaders::AIRCRAFT_POTATO_FRAG,
            attributes,
            fragment_output: "frag_color",
        })?;
        Ok(Self {
            atmo: AtmosphereUniforms::new(&pot_prog),
            u_model: pot_prog.uniform("u_model"),
            u_normal_matrix: pot_prog.uniform("u_normal_matrix"),
            u_view_proj: pot_prog.uniform("u_view_proj"),
            u_base_tex: pot_prog.uniform("u_base_tex"),
            u_base_color_factor: pot_prog.uniform("u_base_color_factor"),
            u_has_base_tex: pot_prog.uniform("u_has_base_tex"),
            u_two_sided: pot_prog.uniform("u_two_sided"),
            u_emissive_mode: pot_prog.uniform("u_emissive_mode"),
            u_emissive_tint: pot_prog.uniform("u_emissive_tint"),
            u_bones: pot_prog.uniform("u_bones"),
            u_flex: pot_prog.uniform("u_flex"),
            program: pot_prog,
        })
    }
}

impl std::fmt::Debug for PbrProgram {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PbrProgram").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for PotatoProgram {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PotatoProgram").finish_non_exhaustive()
    }
}

#[derive(Debug)]
struct PlumeMesh {
    vao: VertexArray,
    _vbo: Buffer,
    _ibo: Buffer,
    index_count: usize,
}

#[derive(Debug)]
struct ShadowQuad {
    vao: VertexArray,
    _vbo: Buffer,
}

/// Aircraft, afterburner plume, and Potato blob-shadow render pass.
#[derive(Debug)]
pub struct AircraftPass {
    pbr: PbrProgram,
    skin: PbrProgram,
    potato: PotatoProgram,
    rig_pbr: PbrProgram,
    rig_high: PbrProgram,
    rig_potato: PotatoProgram,
    rig_glass: PbrProgram,
    /// Whether the driver has finished `rig_glass`; see [`NOWHERE`].
    glass_warm: Cell<bool>,
    plume_prog: Program,
    plume_u_model: Uniform,
    plume_u_view_proj: Uniform,
    plume_u_intensity: Uniform,
    plume_u_time_s: Uniform,
    plume_u_eye: Uniform,
    plume_u_inside: Uniform,
    plume_u_length: Uniform,
    plume_u_steps: Uniform,
    plume_mesh: PlumeMesh,
    shadow_prog: Program,
    shadow_u_model: Uniform,
    shadow_u_view_proj: Uniform,
    shadow_u_opacity: Uniform,
    shadow_quad: ShadowQuad,
    lod_memory: Vec<usize>,
}

impl AircraftPass {
    /// Compiles all aircraft shaders and uploads shared plume & shadow meshes.
    pub fn new(gl: &Gl) -> Result<Self, GlError> {
        let potato = PotatoProgram::variant(gl, false)?;

        let plume_prog = gl.create_program(&ProgramDesc {
            label: "afterburner",
            vertex: shaders::AFTERBURNER_VERT,
            fragment: shaders::AFTERBURNER_FRAG,
            attributes: &[(0, "a_position")],
            fragment_output: "frag_color",
        })?;
        let plume_u_model = plume_prog.uniform("u_model");
        let plume_u_view_proj = plume_prog.uniform("u_view_proj");
        let plume_u_intensity = plume_prog.uniform("u_intensity");
        let plume_u_time_s = plume_prog.uniform("u_time_s");
        let plume_u_eye = plume_prog.uniform("u_eye");
        let plume_u_inside = plume_prog.uniform("u_inside");
        let plume_u_length = plume_prog.uniform("u_length");
        let plume_u_steps = plume_prog.uniform("u_steps");
        let plume_mesh = build_plume_mesh(gl)?;

        let shadow_prog = gl.create_program(&ProgramDesc {
            label: "blob-shadow",
            vertex: shaders::BLOB_SHADOW_VERT,
            fragment: shaders::BLOB_SHADOW_FRAG,
            attributes: &[(0, "a_pos")],
            fragment_output: "frag_color",
        })?;
        let shadow_u_model = shadow_prog.uniform("u_model");
        let shadow_u_view_proj = shadow_prog.uniform("u_view_proj");
        let shadow_u_opacity = shadow_prog.uniform("u_opacity");
        let shadow_quad = build_shadow_quad(gl)?;

        Ok(Self {
            pbr: PbrProgram::new(gl, "aircraft-pbr", "", false)?,
            skin: PbrProgram::new(
                gl,
                "aircraft-skin",
                "#define SHADOW 1\n#define SKIN 1\n",
                false,
            )?,
            potato,
            rig_pbr: PbrProgram::new(gl, "aircraft-rig", "#define HINGED 1\n", true)?,
            rig_high: PbrProgram::new(
                gl,
                "aircraft-rig-high",
                "#define SHADOW 1\n#define NORMAL_MAP 1\n#define HINGED 1\n",
                true,
            )?,
            rig_potato: PotatoProgram::variant(gl, true)?,
            rig_glass: PbrProgram::glass(gl)?,
            glass_warm: Cell::new(false),
            plume_prog,
            plume_u_model,
            plume_u_view_proj,
            plume_u_intensity,
            plume_u_time_s,
            plume_u_eye,
            plume_u_inside,
            plume_u_length,
            plume_u_steps,
            plume_mesh,
            shadow_prog,
            shadow_u_model,
            shadow_u_view_proj,
            shadow_u_opacity,
            shadow_quad,
            lod_memory: Vec::new(),
        })
    }

    /// Draws all external aircraft instances and Potato blob shadows.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_external(
        &mut self,
        gl: &Gl,
        (model, aircraft): (u8, &AircraftGpu),
        instances: &[AircraftInstance],
        bombs: &[FallingStore],
        from_cockpit: bool,
        tier: QualityTier,
        view: &SkyView,
        palette: &SkyPalette,
        ground_linear: [f32; 3],
        view_proj: Mat4,
        sky_cube: &CubeTarget,
        self_shadow: Option<(&DepthTarget, ShadowFrame)>,
        sunlight: &dyn Fn(Vec3) -> f32,
        lamps: &Lamps,
    ) -> Result<(), GlError> {
        if instances.is_empty() {
            return Ok(());
        }
        self.lod_memory.resize(instances.len(), 0);
        let use_potato = tier == QualityTier::Potato;
        let hinged = aircraft.rig.is_some();
        let pbr = match (tier == QualityTier::High, hinged) {
            (true, false) => &self.skin,
            (false, false) => &self.pbr,
            (true, true) => &self.rig_high,
            (false, true) => &self.rig_pbr,
        };
        let potato = if hinged {
            &self.rig_potato
        } else {
            &self.potato
        };
        // The cockpit takes most of Potato's triangles.
        let thrifty = use_potato && from_cockpit;
        let env_strength = match tier {
            QualityTier::Potato => 0.0,
            QualityTier::Medium => 0.45,
            QualityTier::High => 0.72,
        };

        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);

        let prepare = |pbr: &PbrProgram, potato: &PotatoProgram| -> Result<(), GlError> {
            if use_potato {
                let p = potato;
                p.program.bind();
                p.program
                    .set_mat4(&p.u_view_proj, &view_proj.to_cols_array());
                p.program.set_i32(&p.u_base_tex, 0);
                p.program.set_f32(&p.u_emissive_mode, 0.0);
                p.program.set_vec3(&p.u_emissive_tint, [0.0, 0.0, 0.0]);
                p.atmo.apply(&p.program, view, palette, ground_linear);
            } else {
                pbr.program.bind();
                pbr.program
                    .set_mat4(&pbr.u_view_proj, &view_proj.to_cols_array());
                pbr.program.set_i32(&pbr.u_base_tex, 0);
                pbr.program.set_i32(&pbr.u_orm_tex, 1);
                pbr.program.set_i32(&pbr.u_sky_cube, 2);
                pbr.program.set_f32(&pbr.u_env_strength, env_strength);
                pbr.program.set_f32(&pbr.u_emissive_mode, 0.0);
                pbr.program.set_vec3(&pbr.u_emissive_tint, [0.0, 0.0, 0.0]);
                pbr.atmo.apply(&pbr.program, view, palette, ground_linear);
                sky_cube.bind(2)?;
                if tier == QualityTier::High {
                    pbr.program.set_vec4(&pbr.u_glass_uv, NO_RECT);
                    pbr.program.set_vec4(&pbr.u_nozzle_uv, NO_RECT);
                    pbr.program.set_i32(&pbr.u_normal_tex, 4);
                    pbr.program.set_i32(&pbr.u_shadow_tex, 3);
                    if let Some((target, frame)) = self_shadow {
                        target.bind_texture(3)?;
                        // Clip space to texture space.
                        let to_uv = Mat4::from_translation(Vec3::splat(0.5))
                            * Mat4::from_scale(Vec3::splat(0.5));
                        pbr.program
                            .set_mat4(&pbr.u_shadow_matrix, &(to_uv * frame.light).to_cols_array());
                    }
                }
            }
            Ok(())
        };
        prepare(pbr, potato)?;
        // The lamps near each jet, for the one drawn next.
        let light_up = |pbr: &PbrProgram, potato: &PotatoProgram, inst: &AircraftInstance| {
            let at = inst.position_rel_m;
            let near = lamps.near(at, &ends_of_jet(at, inst.rotation));
            if use_potato {
                potato
                    .atmo
                    .light_object(&potato.program, palette, &near, false);
            } else {
                let beam = !lamps.carries_beam(at);
                pbr.atmo.light_object(&pbr.program, palette, &near, beam);
            }
        };

        for (i, inst) in of_model(instances, model) {
            let dist = aircraft.nearest_m(inst);
            let lod_idx = inst.forced_lod.unwrap_or_else(|| {
                let chosen = if thrifty {
                    select_lod(dist * THRIFTY_LOD_SCALE, Some(self.lod_memory[i])).max(1)
                } else {
                    let scale = if use_potato { POTATO_LOD_SCALE } else { 1.0 };
                    select_lod(dist * scale, Some(self.lod_memory[i]))
                };
                self.lod_memory[i] = chosen;
                if use_potato {
                    chosen.max(potato_floor(instances, i))
                } else {
                    chosen
                }
            });
            let lod = &aircraft.lods[lod_idx.min(3)];
            let inst_mat = Mat4::from_rotation_translation(inst.rotation, inst.position_rel_m);

            let shadowed = self_shadow
                .is_some_and(|(_, f)| f.center_rel_m.distance_squared(inst.position_rel_m) < 1e-4);
            if !use_potato {
                pbr.program
                    .set_f32(&pbr.u_shadow_on, if shadowed { 1.0 } else { 0.0 });
            }
            let share = sunlight(inst.position_rel_m);
            if use_potato {
                potato.atmo.shade(&potato.program, palette, share);
            } else {
                pbr.atmo.shade(&pbr.program, palette, share);
            }
            light_up(pbr, potato, inst);

            if hinged {
                let flex = aircraft.flex_rows(&inst.anim);
                for (mesh, rows) in aircraft.rig_opaque(lod_idx, &inst.anim) {
                    if use_potato {
                        potato.program.set_vec4_array(&potato.u_flex, &flex);
                        potato.program.set_vec4_array(&potato.u_bones, &rows);
                    } else {
                        pbr.program.set_vec4_array(&pbr.u_flex, &flex);
                        pbr.program.set_vec4_array(&pbr.u_bones, &rows);
                    }
                    let mat = mesh.material.and_then(|m| aircraft.materials.get(m));
                    if tier == QualityTier::High
                        && let Some(tex) = mat
                            .and_then(|m| m.normal_tex)
                            .and_then(|i| aircraft.images.get(i))
                    {
                        tex.bind(4)?;
                    }
                    draw_with_material(
                        gl,
                        use_potato,
                        pbr,
                        potato,
                        (&mesh.vao, mesh.index_count),
                        inst_mat,
                        mat,
                        aircraft.paint(inst),
                    )?;
                }
                draw_stores(gl, aircraft, inst, lod_idx, tier, pbr, potato, inst_mat)?;
                continue;
            }

            for prim in &lod.primitives {
                let node_mat = if lod.static_batched {
                    prim.rest_model
                } else {
                    match animated_external_matrix(prim, &inst.anim) {
                        Some(m) => m,
                        None => continue,
                    }
                };
                let model = inst_mat * node_mat;
                let mat = prim.material.and_then(|m| aircraft.materials.get(m));
                if tier == QualityTier::High {
                    pbr.program.set_mat4(&pbr.u_body, &node_mat.to_cols_array());
                }
                draw_with_material(
                    gl,
                    use_potato,
                    pbr,
                    potato,
                    (&prim.vao, prim.index_count),
                    model,
                    mat,
                    aircraft.paint(inst),
                )?;
            }
        }

        // Stores are always jointed, so on a plain model they need the other
        // program, in a pass of their own.
        let hung = |inst: &AircraftInstance, lod: usize| {
            let stores = aircraft.stores.as_ref();
            stores.is_some_and(|s| s.visible(&inst.anim, lod).is_some())
        };
        let lod_of = |i: usize, inst: &AircraftInstance| {
            let kept = self.lod_memory.get(i).copied().unwrap_or(0);
            inst.forced_lod.unwrap_or(kept)
        };
        let falling = if aircraft.stores.is_some() {
            bombs
        } else {
            &[]
        };
        let some_hang =
            !hinged && of_model(instances, model).any(|(i, inst)| hung(inst, lod_of(i, inst)));
        let (pbr, potato) = if hinged || !(some_hang || !falling.is_empty()) {
            (pbr, potato)
        } else {
            let pbr = if tier == QualityTier::High {
                &self.rig_high
            } else {
                &self.rig_pbr
            };
            let potato = &self.rig_potato;
            prepare(pbr, potato)?;
            if !use_potato {
                pbr.program.set_f32(&pbr.u_shadow_on, 0.0);
            }
            for (i, inst) in of_model(instances, model) {
                let at = Mat4::from_rotation_translation(inst.rotation, inst.position_rel_m);
                light_up(pbr, potato, inst);
                draw_stores(gl, aircraft, inst, lod_of(i, inst), tier, pbr, potato, at)?;
            }
            (pbr, potato)
        };
        if let Some(stores) = &aircraft.stores {
            if !use_potato {
                pbr.program.set_f32(&pbr.u_shadow_on, 0.0);
            }
            for b in falling {
                if let Some(visible) = stores.falling(b.part, b.position_rel_m.length()) {
                    let at = Mat4::from_rotation_translation(b.rotation, b.position_rel_m);
                    let near = lamps.near(b.position_rel_m, &[]);
                    if use_potato {
                        let p = &potato.program;
                        potato.atmo.light_object(p, palette, &near, false);
                    } else {
                        pbr.atmo.light_object(&pbr.program, palette, &near, true);
                    }
                    draw_store(gl, tier, pbr, potato, stores, visible, at, &UNBENT)?;
                }
            }
        }

        // Potato-tier soft blob shadow decals under grounded / low-altitude aircraft.
        if use_potato {
            let mut started = false;
            for (_, inst) in of_model(instances, model) {
                let Some(agl) = inst.agl_m else { continue };
                if !(0.0..180.0).contains(&agl) {
                    continue;
                }
                if !started {
                    self.shadow_prog.bind();
                    self.shadow_prog
                        .set_mat4(&self.shadow_u_view_proj, &view_proj.to_cols_array());
                    gl.set_blend(BlendMode::Alpha);
                    gl.set_depth(DepthMode::TestOnly);
                    gl.set_cull(CullMode::None);
                    started = true;
                }
                let fade = (1.0 - agl / 180.0).powi(2) * 0.45;
                let scale = 1.0 + agl * 0.025;
                let ground_rel = inst.position_rel_m - Vec3::Y * (agl - 0.12);
                let fwd = inst.rotation * Vec3::Z;
                let yaw = fwd.x.atan2(fwd.z);
                let model = Mat4::from_scale_rotation_translation(
                    Vec3::new(5.8 * scale, 1.0, 8.2 * scale),
                    Quat::from_rotation_y(yaw),
                    ground_rel,
                );
                self.shadow_prog
                    .set_mat4(&self.shadow_u_model, &model.to_cols_array());
                self.shadow_prog.set_f32(&self.shadow_u_opacity, fade);
                gl.draw_triangles(&self.shadow_quad.vao, 0, 6)?;
            }
        }

        Ok(())
    }

    /// Adds the afterburner plumes. Call after the sky and clouds, which
    /// would paint over them because plumes write no depth, and after
    /// [`AircraftPass::draw_external`], which chose the LODs.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_plumes(
        &self,
        gl: &Gl,
        (model, aircraft): (u8, &AircraftGpu),
        instances: &[AircraftInstance],
        tier: QualityTier,
        view_proj: Mat4,
        time_s: f32,
        seen: &dyn Fn(Vec3) -> f32,
    ) -> Result<(), GlError> {
        let steps = match tier {
            QualityTier::Potato => 6,
            QualityTier::Medium => 14,
            QualityTier::High => 28,
        };
        let mut started = false;
        for (i, inst) in of_model(instances, model) {
            let strongest = inst.anim.plume_on(1.0).max(inst.anim.plume_on(-1.0));
            if strongest <= 0.02 {
                continue;
            }
            let seen = seen(inst.position_rel_m);
            if seen <= 0.02 {
                continue;
            }
            let lod = inst
                .forced_lod
                .unwrap_or_else(|| self.lod_memory.get(i).copied().unwrap_or(0));
            if tier == QualityTier::Potato && lod >= 3 {
                continue;
            }
            if !started {
                self.plume_prog.bind();
                self.plume_prog
                    .set_mat4(&self.plume_u_view_proj, &view_proj.to_cols_array());
                // Wrapped so the noise keeps its precision in long sessions.
                self.plume_prog
                    .set_f32(&self.plume_u_time_s, time_s.rem_euclid(64.0));
                self.plume_prog.set_i32(&self.plume_u_steps, steps);
                gl.set_blend(BlendMode::Additive);
                gl.set_depth(DepthMode::TestOnly);
                started = true;
            }
            let inst_mat = Mat4::from_rotation_translation(inst.rotation, inst.position_rel_m);
            for &anchor in &aircraft.afterburner_anchors {
                let side = side_of(anchor);
                let ab = inst.anim.plume_on(side);
                if ab <= 0.02 {
                    continue;
                }
                let open = inst.anim.nozzle_on(side);
                let (radius_m, length_m) = plume_size_m(aircraft.nozzle_exit_m, open, ab);
                self.plume_prog.set_f32(&self.plume_u_intensity, ab * seen);
                self.plume_prog
                    .set_f32(&self.plume_u_length, length_m / radius_m);
                // A square nozzle flattens the flame and can tip it.
                let scale_m = aircraft
                    .flat_nozzle_m
                    .map_or(Vec2::splat(radius_m), |half| half * FLAT_FLAME)
                    .extend(length_m);
                let (tip, anchor) = aircraft.flame_at(&inst.anim, anchor);
                let model = inst_mat * Mat4::from_scale_rotation_translation(scale_m, tip, anchor);
                let eye = model.inverse().transform_point3(Vec3::ZERO);
                // A margin for the near plane.
                let inside =
                    eye.truncate().length() < PLUME_BOUND + 0.5 && (-1.1..0.1).contains(&eye.z);
                gl.set_cull(if inside {
                    CullMode::Front
                } else {
                    CullMode::Back
                });
                self.plume_prog
                    .set_f32(&self.plume_u_inside, if inside { 1.0 } else { 0.0 });
                self.plume_prog.set_vec3(&self.plume_u_eye, eye.to_array());
                self.plume_prog
                    .set_mat4(&self.plume_u_model, &model.to_cols_array());
                gl.draw_indexed_triangles(&self.plume_mesh.vao, 0, self.plume_mesh.index_count)?;
            }
        }
        Ok(())
    }

    /// Blends the canopies of hinged aircraft over the finished sky and
    /// clouds, farthest first. Call after [`AircraftPass::draw_external`],
    /// which chose the LODs.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_glass(
        &self,
        gl: &Gl,
        (model, aircraft): (u8, &AircraftGpu),
        instances: &[AircraftInstance],
        view: &SkyView,
        palette: &SkyPalette,
        ground_linear: [f32; 3],
        view_proj: Mat4,
        sky_cube: &CubeTarget,
        lamps: &Lamps,
    ) -> Result<(), GlError> {
        let Some(rig) = &aircraft.rig else {
            return Ok(());
        };
        let mut order: Vec<usize> = of_model(instances, model).map(|(i, _)| i).collect();
        order.sort_by(|&a, &b| {
            let d = |i: usize| instances[i].position_rel_m.length_squared();
            d(b).total_cmp(&d(a))
        });
        let g = &self.rig_glass;
        let mut started = false;
        let start = || -> Result<(), GlError> {
            g.program.bind();
            g.program.set_i32(&g.u_sky_cube, 2);
            g.atmo.apply(&g.program, view, palette, ground_linear);
            sky_cube.bind(2)?;
            gl.set_blend(BlendMode::Alpha);
            gl.set_depth(DepthMode::TestOnly);
            gl.set_cull(CullMode::None);
            Ok(())
        };
        if let (false, Some(mesh)) = (self.glass_warm.get(), rig.mesh(0, true)) {
            self.glass_warm.set(true);
            start()?;
            g.program.set_mat4(&g.u_view_proj, &NOWHERE.to_cols_array());
            g.program
                .set_mat4(&g.u_model, &Mat4::IDENTITY.to_cols_array());
            gl.draw_indexed_triangles(&mesh.vao, 0, 3)?;
        }
        for i in order {
            let inst = &instances[i];
            let lod = inst
                .forced_lod
                .unwrap_or_else(|| self.lod_memory.get(i).copied().unwrap_or(0));
            let Some(mesh) = rig.mesh(lod, true) else {
                continue;
            };
            if lod >= 3 {
                continue;
            }
            if !started {
                start()?;
                g.program
                    .set_mat4(&g.u_view_proj, &view_proj.to_cols_array());
                started = true;
            }
            let near = lamps.near(inst.position_rel_m, &[]);
            g.atmo.light_object(&g.program, palette, &near, false);
            let model = Mat4::from_rotation_translation(inst.rotation, inst.position_rel_m);
            g.program.set_mat4(&g.u_model, &model.to_cols_array());
            g.program.set_mat3(
                &g.u_normal_matrix,
                &Mat3::from_quat(inst.rotation).to_cols_array(),
            );
            g.program
                .set_vec4_array(&g.u_flex, &aircraft.flex_rows(&inst.anim));
            g.program
                .set_vec4_array(&g.u_bones, &rig.rig.pose(&inst.anim).rows());
            let tint = mesh
                .material
                .and_then(|m| aircraft.materials.get(m))
                .map_or([0.0, 0.0, 0.0, 0.2], |m| m.base_color_factor);
            g.program.set_vec4(&g.u_base_color_factor, tint);
            gl.draw_indexed_triangles(&mesh.vao, 0, mesh.index_count)?;
        }
        Ok(())
    }
}

/// The aircraft of one kind, with their places in the whole list.
fn of_model(
    instances: &[AircraftInstance],
    model: u8,
) -> impl Iterator<Item = (usize, &AircraftInstance)> {
    instances
        .iter()
        .enumerate()
        .filter(move |(_, a)| a.model == model)
}

/// Draws what hangs on one jet, with the bound jointed program.
#[allow(clippy::too_many_arguments)]
fn draw_stores(
    gl: &Gl,
    aircraft: &AircraftGpu,
    inst: &AircraftInstance,
    lod_idx: usize,
    tier: QualityTier,
    pbr: &PbrProgram,
    potato: &PotatoProgram,
    inst_mat: Mat4,
) -> Result<(), GlError> {
    let Some(stores) = &aircraft.stores else {
        return Ok(());
    };
    match stores.visible(&inst.anim, lod_idx) {
        Some(visible) => {
            let flex = aircraft.flex_rows(&inst.anim);
            draw_store(gl, tier, pbr, potato, stores, visible, inst_mat, &flex)
        }
        None => Ok(()),
    }
}

/// `u_flex` of a jet or bomb that is not bent.
const UNBENT: [[f32; 4]; 5] = [[0.0; 4]; 5];

/// Draws the stores mesh `visible` with the jointed program in use.
#[allow(clippy::too_many_arguments)]
fn draw_store(
    gl: &Gl,
    tier: QualityTier,
    pbr: &PbrProgram,
    potato: &PotatoProgram,
    stores: &StoresGpu,
    (mesh, rows, mat): Visible<'_>,
    model: Mat4,
    flex: &[[f32; 4]; 5],
) -> Result<(), GlError> {
    let use_potato = tier == QualityTier::Potato;
    if use_potato {
        potato.program.set_vec4_array(&potato.u_flex, flex);
        potato.program.set_vec4_array(&potato.u_bones, &rows);
    } else {
        pbr.program.set_vec4_array(&pbr.u_flex, flex);
        pbr.program.set_vec4_array(&pbr.u_bones, &rows);
    }
    if tier == QualityTier::High
        && let Some(tex) = mat
            .and_then(|m| m.normal_tex)
            .and_then(|i| stores.images.get(i))
    {
        tex.bind(4)?;
    }
    draw_with_material(
        gl,
        use_potato,
        pbr,
        potato,
        (&mesh.vao, mesh.index_count),
        model,
        mat,
        Paint {
            images: &stores.images,
            livery: None,
            light: 1.0,
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_with_material(
    gl: &Gl,
    use_potato: bool,
    pbr: &PbrProgram,
    potato: &PotatoProgram,
    (vao, index_count): (&VertexArray, usize),
    model: Mat4,
    mat: Option<&MaterialData>,
    Paint {
        images,
        livery,
        light,
    }: Paint<'_>,
) -> Result<(), GlError> {
    let normal_mat = Mat3::from_mat4(model).inverse().transpose();
    let double_sided = mat.is_none_or(|m| m.double_sided);
    gl.set_cull(if double_sided {
        CullMode::None
    } else {
        CullMode::Back
    });

    let [r, g, b, a] = mat.map_or([1.0; 4], |m| m.base_color_factor);
    let base_color = [r * light, g * light, b * light, a];
    let base_tex = mat
        .and_then(|m| m.base_color_tex)
        .and_then(|i| images.get(i));
    let base_tex = livery.map(|l| &l.picture).or(base_tex);
    let orm_tex = mat.and_then(|m| m.orm_tex).and_then(|i| images.get(i));

    if let Some(tex) = base_tex {
        tex.bind(0)?;
    }

    if use_potato {
        potato
            .program
            .set_mat4(&potato.u_model, &model.to_cols_array());
        potato
            .program
            .set_mat3(&potato.u_normal_matrix, &normal_mat.to_cols_array());
        potato
            .program
            .set_vec4(&potato.u_base_color_factor, base_color);
        potato.program.set_f32(
            &potato.u_has_base_tex,
            if base_tex.is_some() { 1.0 } else { 0.0 },
        );
        potato
            .program
            .set_f32(&potato.u_two_sided, if double_sided { 1.0 } else { 0.0 });
    } else {
        if let Some(orm) = orm_tex {
            orm.bind(1)?;
        }
        pbr.program.set_mat4(&pbr.u_model, &model.to_cols_array());
        pbr.program
            .set_mat3(&pbr.u_normal_matrix, &normal_mat.to_cols_array());
        pbr.program.set_vec4(&pbr.u_base_color_factor, base_color);
        pbr.program.set_f32(
            &pbr.u_has_base_tex,
            if base_tex.is_some() { 1.0 } else { 0.0 },
        );
        pbr.program.set_f32(
            &pbr.u_has_orm_tex,
            if orm_tex.is_some() { 1.0 } else { 0.0 },
        );
        pbr.program.set_f32(
            &pbr.u_metallic_factor,
            mat.map_or(0.1, |m| m.metallic_factor) * light,
        );
        pbr.program.set_f32(
            &pbr.u_roughness_factor,
            // Soot is dull.
            mat.map_or(0.55, |m| m.roughness_factor) * livery.map_or(1.0, |l| l.roughness)
                + 1.2 * (1.0 - light),
        );
        pbr.program
            .set_f32(&pbr.u_livery, if livery.is_some() { 1.0 } else { 0.0 });
        pbr.program
            .set_f32(&pbr.u_two_sided, if double_sided { 1.0 } else { 0.0 });
    }

    gl.draw_indexed_triangles(vao, 0, index_count)
}

/// Radius of the plume's bounding cylinder in nozzle radii (`BOUND` in
/// `afterburner.frag`).
const PLUME_BOUND: f32 = 1.5;
/// Size of a flat flame against its nozzle: an ellipse that nearly fills it.
const FLAT_FLAME: f32 = 1.12;

/// Exit radii of a model that does not give its own: the F-16C's, whose petals
/// move, and those of models without a rig.
const MOVING_EXIT_M: [f32; 2] = [0.32, 0.46];
const FIXED_EXIT_M: f32 = 0.44;

/// Which side of the jet a nozzle is on: `1.0` port, `-1.0` starboard and
/// `0.0` the middle.
fn side_of(anchor: Vec3) -> f32 {
    if anchor.x.abs() < 0.1 {
        0.0
    } else {
        anchor.x.signum()
    }
}

/// Nozzle exit radius and visible flame length, metres.
fn plume_size_m([narrow, wide]: [f32; 2], nozzle_open: f32, ab: f32) -> (f32, f32) {
    let radius = narrow + (wide - narrow) * nozzle_open.clamp(0.0, 1.0);
    (radius, 1.8 + 6.2 * ab.clamp(0.0, 1.0))
}

/// Closed cylinder around the plume, wound counter-clockwise from outside.
fn build_plume_mesh(gl: &Gl) -> Result<PlumeMesh, GlError> {
    const SEGMENTS: u16 = 16;
    // Circumscribed, so the flat sides stay outside the round volume.
    let radius = PLUME_BOUND / (0.5 * TAU / f32::from(SEGMENTS)).cos();
    let mut vbytes = Vec::new();
    let mut push = |v: [f32; 3]| vbytes.extend(v.iter().flat_map(|c| c.to_le_bytes()));
    for s in 0..SEGMENTS {
        let (sn, cs) = (f32::from(s) / f32::from(SEGMENTS) * TAU).sin_cos();
        push([cs * radius, sn * radius, 0.0]);
        push([cs * radius, sn * radius, -1.0]);
    }
    push([0.0, 0.0, 0.0]);
    push([0.0, 0.0, -1.0]);
    let (front, back) = (2 * SEGMENTS, 2 * SEGMENTS + 1);
    let mut ibytes = Vec::new();
    for s in 0..SEGMENTS {
        let (a, b) = (2 * s, 2 * ((s + 1) % SEGMENTS));
        for idx in [
            [a, a + 1, b],
            [b, a + 1, b + 1],
            [front, a, b],
            [back, b + 1, a + 1],
        ]
        .concat()
        {
            ibytes.extend_from_slice(&idx.to_le_bytes());
        }
    }

    let mut vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Static)?;
    vbo.upload(&vbytes)?;
    let mut ibo = gl.create_buffer(BufferKind::Index, BufferUsage::Static)?;
    ibo.upload(&ibytes)?;
    let vao = gl.create_vertex_array(
        &vbo,
        Some((&ibo, IndexType::U16)),
        12,
        &[VertexAttribute {
            location: 0,
            components: 3,
            kind: AttribKind::F32,
            offset: 0,
        }],
    )?;
    Ok(PlumeMesh {
        vao,
        _vbo: vbo,
        _ibo: ibo,
        index_count: ibytes.len() / 2,
    })
}

fn build_shadow_quad(gl: &Gl) -> Result<ShadowQuad, GlError> {
    let verts: [[f32; 2]; 6] = [
        [-1.0, -1.0],
        [1.0, -1.0],
        [1.0, 1.0],
        [-1.0, -1.0],
        [1.0, 1.0],
        [-1.0, 1.0],
    ];
    let mut vbytes = Vec::with_capacity(6 * 8);
    for v in verts {
        vbytes.extend_from_slice(&v[0].to_le_bytes());
        vbytes.extend_from_slice(&v[1].to_le_bytes());
    }
    let mut vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Static)?;
    vbo.upload(&vbytes)?;
    let vao = gl.create_vertex_array(
        &vbo,
        None,
        8,
        &[VertexAttribute {
            location: 0,
            components: 2,
            kind: AttribKind::F32,
            offset: 0,
        }],
    )?;
    Ok(ShadowQuad { vao, _vbo: vbo })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plume_grows_with_reheat_and_follows_the_petals() {
        assert!(
            plume_size_m(MOVING_EXIT_M, 1.0, 1.0).1 > 2.0 * plume_size_m(MOVING_EXIT_M, 1.0, 0.2).1
        );
        assert!(plume_size_m(MOVING_EXIT_M, 1.0, 1.0).0 > plume_size_m(MOVING_EXIT_M, 0.2, 1.0).0);
    }

    #[test]
    fn only_a_lone_wreck_is_drawn_in_full_on_potato() {
        assert_eq!(wreck_lod(0, 1), 0);
        assert_eq!(wreck_lod(0, 3), 1);
        assert_eq!((wreck_lod(1, 3), wreck_lod(2, 3)), (2, 2));
    }

    #[test]
    fn lod_selection_has_hysteresis_band() {
        assert_eq!(select_lod(100.0, None), 0);
        assert_eq!(select_lod(190.0, Some(0)), 0, "stays LOD0 below 200 m out");
        assert_eq!(
            select_lod(205.0, Some(0)),
            1,
            "switches to LOD1 above 200 m"
        );
        assert_eq!(select_lod(175.0, Some(1)), 1, "stays LOD1 above 165 m in");
        assert_eq!(select_lod(160.0, Some(1)), 0, "switches back below 165 m");
        assert_eq!(select_lod(610.0, Some(1)), 2);
        assert_eq!(select_lod(520.0, Some(2)), 2);
        assert_eq!(select_lod(480.0, Some(2)), 1);
        assert_eq!(select_lod(1700.0, Some(2)), 3);
        assert_eq!(select_lod(1400.0, Some(3)), 3);
        assert_eq!(select_lod(1300.0, Some(3)), 2);
    }
}
