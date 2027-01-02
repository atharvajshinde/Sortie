//! First-person 3D cockpit.
//!
//! * **Medium/High:** normal-mapped lite-PBR (`cockpit.frag`), a sun shadow map
//!   that covers only the cockpit, self-lit displays, and worn canopy glass
//!   that reflects the sky and the cockpit (`cockpit_glass`).
//! * **Potato:** vertex lighting on textures with the baked light already in
//!   them; no shadow map and no canopy glass.
//!
//! The player's own body (`pilot_body`) sits in it and is drawn the same way.
//!
//! The cockpit uses its own near plane, because panels and canopy come closer
//! to the eye than the world's. Its depth is squeezed in front of the world's.

use glam::{Mat3, Mat4, Quat, Vec3, Vec4};
use sortie_assets::{AlphaMode, Control, MaterialData, MeshVertex, ModelAsset};
use sortie_gl::{
    BlendMode, CubeTarget, CullMode, DepthMode, DepthTarget, Gl, GlError, Program, ProgramDesc,
    Texture2d, Uniform, VertexArray, Viewport,
};

use crate::aircraft::{
    CockpitControls, CockpitInstance, CockpitWorking, GpuPrimitive, PotatoProgram,
    upload_model_images, upload_primitive,
};
use crate::atmosphere::{AtmosphereUniforms, QualityTier};
use crate::cockpit_dials::{instrument_rotation, numbered};
use crate::cockpit_displays::{CockpitDisplays, brightness};
use crate::cockpit_glass::{CockpitProbe, PROBE_EYE_M, PROBE_SPAN, probe_projection, wear_texture};
use crate::cockpit_switches::{Batch, Switches, is_switch};
use crate::fasteners;
use crate::hud_glass::{HudGlass, HudGlassPass, PANE_NODE, Pane};
use crate::pilot_body::{Controls, PilotBody, PilotPose, rows};
use crate::sensor::Picture;
use crate::shaders;
use crate::sky::{SkyPalette, SkyView};
use crate::weld::ShadowShape;

/// Nearest cockpit surface drawn.
const NEAR_M: f32 = 0.06;
/// Cockpit depth ends here; its canopy frame is within 1.6 m of the eye.
const FAR_M: f32 = 3.0;
/// Clip-space depth given to [`FAR_M`]. The world's own depth at 2 m is 0.75,
/// so nothing outside can show through the cockpit.
const FAR_NDC: f32 = 0.70;

/// Sphere around the cockpit covered by the shadow map, in cockpit space
/// relative to the eye (`+Z` forward, `+Y` up).
const SHADOW_CENTRE_M: Vec3 = Vec3::new(0.0, -0.32, 0.28);
const SHADOW_RADIUS_M: f32 = 1.30;

/// Brightness of a white marking under its own light.
const PANEL_LIGHT: f32 = 0.6;
/// Strength of a floodlight turned fully up, by eye.
const FLOOD_LIGHT: f32 = 0.8;
/// Daylight at which the instrument lights are fully on, and off.
const PANEL_LIGHT_LEVELS: (f32, f32) = (0.18, 0.28);
/// Sunlight reaches the panel less than the sky's light does.
const PANEL_SUN_SHARE: f32 = 0.2;

/// Gear lever throw either side of the middle.
const GEAR_LEVER_DEG: f32 = 21.0;
/// Knob of the gear lever from its hinge, in the lever's own axes.
const GEAR_KNOB_M: Vec3 = Vec3::new(0.0, 0.085, 0.0);

/// Attributes of the cockpit's own parts; `a_loose` marks screw heads.
const PART_ATTRIBUTES: &[(u32, &str)] = &[
    (0, "a_position"),
    (1, "a_normal"),
    (2, "a_uv"),
    (3, "a_loose"),
];

/// ESTIMATED, made to be seen: how far the loosest screw slides at the jet's
/// limit load and rattles, and how far the canopy frame gives, metres.
const SCREW_SLACK_M: f32 = 0.0022;
const SCREW_CHATTER_M: f32 = 0.0012;
const CANOPY_GIVES_M: Vec3 = Vec3::new(0.009, 0.006, 0.003);
const CANOPY_CHATTER_M: f32 = 0.0012;

/// Node of the canopy's clear bubble.
const CANOPY_GLASS: &str = "canopy_glass";
/// The part of it ahead of the canopy's frame, which belongs to the windscreen.
const WINDSCREEN_GLASS: &str = "windscreen_glass";
/// How far the open canopy is turned up about its hinge.
const CANOPY_OPEN_RAD: f32 = 0.52;
/// The same for a hood that swings to the side (`canopy_open` in `tejas_external.py`).
const CANOPY_ASIDE_RAD: f32 = 1.257;
const HINGE_ASIDE_M: Vec3 = Vec3::new(0.40, 0.014, 0.0);
/// How far the windscreen's bow leans aft for each metre of height: 0.20 m up to
/// its crown, 0.465 m above the hinge (`BOW_LEAN` in `cockpit_twins.py`).
const BOW_SLOPE: f32 = 0.43;

/// How the fragment shader treats a primitive (`u_mode`).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    Lit,
    Display,
    Glass,
}

/// What the pilot steers with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Grip {
    /// A stick between the knees.
    Centre,
    /// The F-16C's stands on the right console and senses force.
    Side,
    /// A wheel on a column.
    Wheel,
}

/// The column under a wheel.
const YOKE_COLUMN: &str = "yoke_column";
/// How far it leans either way, and the wheel turns; both estimated.
const COLUMN_RAD: f32 = 0.20;
const WHEEL_RAD: f32 = 1.05;
/// Way of the wheel for each radian of lean: its height above the hinge of the
/// column, 0.475 m, along the cockpit.
const WHEEL_ABOVE_M: Vec3 = Vec3::new(0.0, 0.0, -0.475);

/// First-person 3D cockpit model uploaded to the GPU.
#[derive(Debug)]
pub struct CockpitGpu {
    /// Aircraft id, for example `f16c`.
    pub id: String,
    images: Vec<Texture2d>,
    materials: Vec<MaterialData>,
    opaque: Vec<GpuPrimitive>,
    /// The shape of each of `opaque` for the shadow map; empty on Potato.
    shadow_shapes: Vec<ShadowShape>,
    switches: Switches,
    displays_prims: Vec<GpuPrimitive>,
    glass: Vec<GpuPrimitive>,
    /// Pilot eye in cockpit root space.
    pub eye_point_local: Vec3,
    hud_combiner_corners_local: Option<[Vec3; 4]>,
    hud_pane: Option<Pane>,
    displays: CockpitDisplays,
    shadow: Option<DepthTarget>,
    /// Reflected cockpit and wear of the canopy; models without glass have none.
    canopy: Option<(CockpitProbe, Texture2d)>,
    grip: Grip,
    /// The ball in which the cockpit casts shadows, cockpit space.
    shadow_ball: (Vec3, f32),
    pilot: Option<PilotBody>,
}

impl CockpitGpu {
    /// Uploads `<id>_cockpit_<tier>.glb` and creates its live textures.
    pub fn upload(
        gl: &Gl,
        model: &ModelAsset,
        id: &str,
        tier: QualityTier,
    ) -> Result<Self, GlError> {
        // Panels are seen at grazing angles, so filter better than terrain.
        let aniso = match tier {
            QualityTier::Potato => 1.0,
            QualityTier::Medium => 4.0,
            QualityTier::High => 8.0,
        };
        let images = upload_model_images(gl, model, aniso)?;
        let materials = model.materials.clone();
        let (mut opaque, mut displays_prims, mut glass) = (Vec::new(), Vec::new(), Vec::new());
        let mut shadow_shapes = Vec::new();
        let frame_front = canopy_frame_front(model);
        // A model with a pane of its own for the windscreen needs no cut.
        let parted = model.nodes.iter().any(|n| n.name == WINDSCREEN_GLASS);

        for (idx, node) in model.nodes.iter().enumerate() {
            if is_switch(&node.name) {
                continue;
            }
            let rest = model.rest_world_matrix(idx);
            let parent_rest = node
                .parent
                .map_or(Mat4::IDENTITY, |p| model.rest_world_matrix(p));
            for prim in &node.primitives {
                let tags = if matches!(node.name.as_str(), "cockpit_tub" | "canopy") {
                    fasteners::tag(&prim.vertices, &prim.indices)
                } else {
                    Vec::new()
                };
                let upload = |vertices: &[MeshVertex], indices: &[u32], name: &str| {
                    upload_primitive(
                        gl,
                        vertices,
                        &tags,
                        indices,
                        prim.material,
                        name,
                        rest,
                        node.local_translation,
                        node.local_rotation,
                        node.local_scale,
                        parent_rest,
                    )
                };
                if node.name == CANOPY_GLASS && !parted {
                    let [lifts, fixed] = split_canopy(&prim.vertices, &prim.indices, frame_front);
                    for (part, name) in [(fixed, WINDSCREEN_GLASS), (lifts, CANOPY_GLASS)] {
                        if !part.is_empty() {
                            let indices: Vec<u32> = (0..part.len() as u32).collect();
                            glass.push(upload(&part, &indices, name)?);
                        }
                    }
                    continue;
                }
                let gpu = upload(&prim.vertices, &prim.indices, &node.name)?;
                let material = prim.material.and_then(|m| materials.get(m));
                let blended = material.is_some_and(|m| m.alpha_mode == AlphaMode::Blend);
                if blended && material.is_some_and(|m| m.base_color_factor[3] < 0.01) {
                    // The pane that only bounds the symbols of a helmet.
                    continue;
                }
                if CockpitDisplays::is_display(&node.name) {
                    displays_prims.push(gpu);
                } else if blended {
                    glass.push(gpu);
                } else {
                    opaque.push(gpu);
                    if tier != QualityTier::Potato {
                        let floats = prim.vertices.iter().flat_map(|v| v.position);
                        let places: Vec<u8> = floats.flat_map(f32::to_le_bytes).collect();
                        let shape = ShadowShape::upload(gl, &places, false, prim.indices.clone())?;
                        shadow_shapes.push(shape);
                    }
                }
            }
        }
        let grip = if opaque.iter().any(|p| p.node_name == YOKE_COLUMN) {
            Grip::Wheel
        } else if opaque
            .iter()
            .any(|p| p.node_name == "stick" && p.local_t.x.abs() > 0.2)
        {
            Grip::Side
        } else {
            Grip::Centre
        };
        // Farthest pane first: canopy, then the HUD glass in front of it.
        glass.sort_by_key(|p| !is_canopy_glass(&p.node_name));

        let shadow = match tier {
            QualityTier::Potato => None,
            QualityTier::Medium => Some(gl.create_depth_target(1024)?),
            QualityTier::High => Some(gl.create_depth_target(2048)?),
        };
        let canopy =
            if tier != QualityTier::Potato && glass.iter().any(|p| is_canopy_glass(&p.node_name)) {
                Some((CockpitProbe::new(gl)?, wear_texture(gl)?))
            } else {
                None
            };
        Ok(Self {
            id: id.to_owned(),
            images,
            materials,
            opaque,
            shadow_shapes,
            switches: Switches::default(),
            glass,
            eye_point_local: model.empties.eye_point_cockpit,
            hud_combiner_corners_local: combiner_corners(model),
            hud_pane: Pane::of(id, combiner_corners(model), model.empties.eye_point_cockpit),
            displays: CockpitDisplays::new(gl, |name| {
                let quad = model.display_quads.iter().find(|q| q.name == name);
                (displays_prims.iter().any(|p| p.node_name == name))
                    .then(|| quad.map_or(0.0, |q| q.width_m))
            })?,
            displays_prims,
            shadow,
            canopy,
            grip,
            shadow_ball: shadow_ball(model),
            pilot: None,
        })
    }

    /// Adds the switches that `controls` names. Without this call they are missing.
    pub fn load_switches(
        &mut self,
        gl: &Gl,
        model: &ModelAsset,
        controls: &[Control],
    ) -> Result<(), GlError> {
        self.switches = Switches::upload(gl, model, controls)?;
        Ok(())
    }

    /// Puts the player's body from `<id>_pilot_<tier>.glb` in the seat.
    pub fn load_pilot(
        &mut self,
        gl: &Gl,
        model: &ModelAsset,
        tier: QualityTier,
    ) -> Result<(), GlError> {
        self.pilot = PilotBody::upload(gl, model, tier)?;
        Ok(())
    }

    /// Indices of all that [`CockpitPass::draw_solid`] draws.
    fn solid_indices(&self, inst: &CockpitInstance) -> usize {
        let prims = self.opaque.iter().chain(&self.displays_prims);
        self.seated(inst).map_or(0, |(pilot, _)| pilot.index_count)
            + prims.map(|p| p.index_count).sum::<usize>()
            + self
                .switches
                .batches
                .iter()
                .map(|b| b.index_count)
                .sum::<usize>()
    }

    /// The body with this frame's pose, if it is to be drawn.
    fn seated(&self, inst: &CockpitInstance) -> Option<(&PilotBody, PilotPose)> {
        self.pilot.as_ref().zip(inst.pilot)
    }

    /// Where the controls that hands and feet hold are this frame.
    fn controls(&self, inst: &CockpitInstance) -> Controls {
        let find = |name: &str| self.opaque.iter().find(|p| p.node_name == name);
        let moved = |name: &str| {
            find(name).map_or(Mat4::IDENTITY, |p| {
                self.node_matrix(p, inst) * p.rest_model.inverse()
            })
        };
        Controls {
            stick: moved("stick"),
            throttle: moved("throttle"),
            pedals: moved("pedals"),
            gear_knob: find("gear_handle")
                .map(|p| self.node_matrix(p, inst).transform_point3(GEAR_KNOB_M)),
        }
    }

    /// Texture memory used by the cockpit (bytes, including mips).
    pub fn texture_bytes(&self) -> usize {
        let pilot = self.pilot.iter().flat_map(|p| &p.images);
        self.images
            .iter()
            .chain(pilot)
            .map(Texture2d::size_bytes)
            .sum::<usize>()
            + self.displays.size_bytes()
            + self.canopy.as_ref().map_or(0, |(probe, wear)| {
                2 * probe.picture().color().size_bytes() + wear.size_bytes()
            })
    }

    /// Repaints the display whose turn it is and moves the switches. Call
    /// before [`CockpitPass::prepare`].
    pub(crate) fn update(
        &mut self,
        inst: &CockpitInstance,
        picture: Option<&Picture>,
    ) -> Result<(), GlError> {
        self.switches.pose(&inst.switches)?;
        self.displays.update(&inst.hud, &inst.avionics, picture)
    }

    /// Makes the next frame repaint every display at once instead of one per
    /// frame. Used for captures of a single frame.
    pub fn refresh_displays(&mut self) {
        self.displays.repaint_all_next();
        if let Some((probe, _)) = &mut self.canopy {
            probe.invalidate();
        }
    }

    /// Projects the 3D `hud_combiner` quad onto pixel coordinates `[min_x, min_y, max_x, max_y]`
    /// (top-left origin) for aligning the collimated cockpit HUD symbology.
    pub fn project_hud_combiner_rect(
        &self,
        view_proj: Mat4,
        inst: &CockpitInstance,
        width: u32,
        height: u32,
    ) -> Option<[f32; 4]> {
        let corners = self.hud_combiner_corners_local?;
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = Vec3::splat(f32::NEG_INFINITY);
        for c in corners {
            let rel = inst.rotation * (c - self.eye_point_local - inst.head_offset_m);
            let clip = view_proj * rel.extend(1.0);
            if clip.w <= 0.01 {
                return None;
            }
            let ndc = clip.truncate() / clip.w;
            let p = Vec3::new(
                (ndc.x * 0.5 + 0.5) * width as f32,
                (0.5 - ndc.y * 0.5) * height as f32,
                0.0,
            );
            lo = lo.min(p);
            hi = hi.max(p);
        }
        Some([lo.x, lo.y, hi.x, hi.y])
    }

    fn root(&self, inst: &CockpitInstance) -> Mat4 {
        let eye = self.eye_point_local + inst.head_offset_m;
        Mat4::from_rotation_translation(inst.rotation, -(inst.rotation * eye))
    }

    /// Model-root matrix of `prim` for the current controls and readings.
    fn node_matrix(&self, prim: &GpuPrimitive, inst: &CockpitInstance) -> Mat4 {
        if inst.controls.canopy_gone && matches!(prim.node_name.as_str(), "canopy" | CANOPY_GLASS) {
            // Far out of the picture.
            return Mat4::from_translation(Vec3::Y * 500.0);
        }
        let (node, _) = numbered(&prim.node_name);
        if matches!(node, "canopy" | CANOPY_GLASS)
            && let Some(hinge) = hinge_aside(&self.id)
        {
            let turn = swung_aside(hinge, inst.controls.canopy_open);
            let gives = Mat4::from_translation(canopy_shift(&inst.working));
            let rest =
                Mat4::from_scale_rotation_translation(prim.local_s, prim.local_r, prim.local_t);
            return prim.parent_rest * gives * rest * turn;
        }
        let rotation = control_rotation(node, &inst.controls, self.grip)
            .or_else(|| instrument_rotation(&prim.node_name, &inst.hud, &inst.avionics));
        match rotation {
            Some(r) => {
                let gives = if prim.node_name.starts_with("canopy") {
                    canopy_shift(&inst.working)
                } else if node == "stick" && self.grip == Grip::Wheel {
                    // It stays on top of its column.
                    WHEEL_ABOVE_M * column_rad(&inst.controls)
                } else {
                    Vec3::ZERO
                };
                let local = Mat4::from_scale_rotation_translation(
                    prim.local_s,
                    prim.local_r * r,
                    prim.local_t + gives,
                );
                prim.parent_rest * local
            }
            None => prim.rest_model,
        }
    }

    fn switch_item<'a>(&'a self, batch: &'a Batch, model: Mat4) -> Item<'a> {
        Item {
            vao: &batch.vao,
            index_count: batch.index_count,
            material: batch.material.and_then(|m| self.materials.get(m)),
            images: &self.images,
            live: None,
            model,
            mode: Mode::Lit,
            canopy: false,
            shine: 1.0,
        }
    }

    fn item<'a>(&'a self, prim: &'a GpuPrimitive, model: Mat4, mode: Mode) -> Item<'a> {
        Item {
            vao: &prim.vao,
            index_count: prim.index_count,
            material: prim.material.and_then(|m| self.materials.get(m)),
            images: &self.images,
            live: None,
            model,
            mode,
            canopy: is_canopy_glass(&prim.node_name),
            shine: 1.0,
        }
    }
}

fn is_canopy_glass(node: &str) -> bool {
    matches!(node, CANOPY_GLASS | WINDSCREEN_GLASS)
}

/// Front end of the canopy's frame along its node's Z axis, which points aft.
fn canopy_frame_front(model: &ModelAsset) -> f32 {
    model
        .nodes
        .iter()
        .filter(|n| n.name == "canopy")
        .flat_map(|n| &n.primitives)
        .flat_map(|p| &p.vertices)
        .map(|v| v.position[2])
        .fold(f32::INFINITY, f32::min)
}

/// Corners of the triangles of the clear bubble that lift with the canopy, and
/// of those ahead of the windscreen's bow, which stay. The models have both in
/// one mesh, whose rows do not follow the bow, so triangles are cut.
fn split_canopy(
    vertices: &[MeshVertex],
    indices: &[u32],
    frame_front: f32,
) -> [Vec<MeshVertex>; 2] {
    let glass_front = vertices
        .iter()
        .map(|v| v.position[2])
        .fold(f32::INFINITY, f32::min);
    // Without a bow the frame goes round all of the glass.
    let one_piece = frame_front <= glass_front;
    let aft_of_bow = |v: &MeshVertex| v.position[2] - frame_front - BOW_SLOPE * v.position[1];
    let mut parts = [Vec::new(), Vec::new()];
    for triangle in indices.as_chunks::<3>().0 {
        let corners = triangle.map(|i| vertices[i as usize]);
        if one_piece {
            parts[0].extend(corners);
            continue;
        }
        for (part, side) in parts.iter_mut().zip([1.0, -1.0]) {
            let kept = clip(&corners, |v| side * aft_of_bow(v));
            for k in 2..kept.len() {
                part.extend([kept[0], kept[k - 1], kept[k]]);
            }
        }
    }
    parts
}

/// The part of a triangle where `inside` is positive, as a convex polygon.
fn clip(corners: &[MeshVertex; 3], inside: impl Fn(&MeshVertex) -> f32) -> Vec<MeshVertex> {
    let mut kept = Vec::with_capacity(4);
    for k in 0..3 {
        let (a, b) = (&corners[k], &corners[(k + 1) % 3]);
        let (da, db) = (inside(a), inside(b));
        if da > 0.0 {
            kept.push(*a);
        }
        if (da > 0.0) != (db > 0.0) {
            kept.push(between(a, b, da / (da - db)));
        }
    }
    kept
}

/// The point `t` of the way along the edge from `a` to `b`.
fn between(a: &MeshVertex, b: &MeshVertex, t: f32) -> MeshVertex {
    let mix = |p: f32, q: f32| p + (q - p) * t;
    MeshVertex::new(
        std::array::from_fn(|k| mix(a.position[k], b.position[k])),
        std::array::from_fn(|k| mix(f32::from(a.normal[k]), f32::from(b.normal[k]))),
        std::array::from_fn(|k| mix(a.uv[k], b.uv[k])),
    )
}
/// How far the canopy gives way on its rails, metres.
fn canopy_shift(w: &CockpitWorking) -> Vec3 {
    let shiver = Vec3::new(
        (w.time_s * 143.0).sin(),
        (w.time_s * 119.0 + 1.0).sin(),
        0.0,
    );
    CANOPY_GIVES_M * w.push.clamp(Vec3::NEG_ONE, Vec3::ONE)
        + shiver * (CANOPY_CHATTER_M * w.chatter)
}

/// One draw call of the cockpit or the body in it.
struct Item<'a> {
    vao: &'a VertexArray,
    index_count: usize,
    material: Option<&'a MaterialData>,
    images: &'a [Texture2d],
    /// Picture of a display, in place of the material's own.
    live: Option<&'a Texture2d>,
    model: Mat4,
    mode: Mode,
    canopy: bool,
    /// Brightness of a display.
    shine: f32,
}

/// A stretch of the indices of a list of things drawn one after the other.
#[derive(Debug, Clone, Copy)]
struct Share {
    from: usize,
    to: usize,
    /// Indices of the things asked about so far.
    seen: usize,
}

impl Share {
    const ALL: Self = Self {
        from: 0,
        to: usize::MAX,
        seen: 0,
    };

    /// Part `k` of `n` of `total` indices, in whole triangles.
    fn part((k, n): (u32, u32), total: usize) -> Self {
        let cut = |k: u32| total / 3 * k as usize / n.max(1) as usize * 3;
        Self {
            from: cut(k),
            to: cut(k + 1),
            seen: 0,
        }
    }

    /// First index and number of indices to draw of the next thing, which has
    /// `count`.
    fn of(&mut self, count: usize) -> Option<(usize, usize)> {
        let start = self.seen;
        self.seen += count;
        let from = self.from.clamp(start, self.seen) - start;
        let to = self.to.clamp(start, self.seen) - start;
        (to > from).then_some((from, to - from))
    }
}

/// Four corners of the `hud_combiner` pane in cockpit root space.
fn combiner_corners(model: &ModelAsset) -> Option<[Vec3; 4]> {
    let idx = model.find_node("hud_combiner")?;
    let mat = model.rest_world_matrix(idx);
    let mut points = model.nodes[idx]
        .primitives
        .iter()
        .flat_map(|p| &p.vertices)
        .map(|v| mat.transform_point3(Vec3::from_array(v.position)));
    let first = points.next()?;
    let (mut lo, mut hi) = (first, first);
    for p in points {
        lo = lo.min(p);
        hi = hi.max(p);
    }
    // The pane leans about the X axis only, so its lower edge is aft of (or
    // level with) its upper edge at the box limits; the outline needs X and Y.
    let z = 0.5 * (lo.z + hi.z);
    Some([
        Vec3::new(hi.x, hi.y, z),
        Vec3::new(lo.x, hi.y, z),
        Vec3::new(hi.x, lo.y, z),
        Vec3::new(lo.x, lo.y, z),
    ])
}

/// Throttle lever angle: even travel to military power, a quick step over the
/// detent there, then the afterburner range.
fn throttle_lever_rad(throttle: f32) -> f32 {
    const DETENT: f32 = 0.75;
    const STEP_RAD: f32 = 0.07;
    let t = throttle.clamp(0.0, 1.0);
    let over = ((t - DETENT) / 0.02).clamp(0.0, 1.0);
    (t - 0.5) * 0.38 + STEP_RAD * (over - 0.5)
}

/// Where a hood that swings aside is hinged, in the space of its node: along
/// the Z axis, which follows the sill, this far to the right.
fn hinge_aside(jet: &str) -> Option<Vec3> {
    (jet == "tejas").then_some(HINGE_ASIDE_M)
}

/// Lifts the left side of a hood about its hinge on the right.
fn swung_aside(hinge: Vec3, open: f32) -> Mat4 {
    Mat4::from_translation(hinge)
        * Mat4::from_rotation_z(-open.clamp(0.0, 1.0) * CANOPY_ASIDE_RAD)
        * Mat4::from_translation(-hinge)
}

/// Rotation of the pilot's controls about their pivots.
fn control_rotation(node: &str, c: &CockpitControls, grip: Grip) -> Option<Quat> {
    // The F-16 stick senses force and moves only a few millimetres.
    let throw = if grip == Grip::Side { 0.045 } else { 0.15 };
    Some(match node {
        "stick" if grip == Grip::Wheel => {
            // Nodes face aft: this turns its top to the right in a right roll.
            Quat::from_rotation_z(-c.stick_roll.clamp(-1.0, 1.0) * WHEEL_RAD)
        }
        YOKE_COLUMN => Quat::from_rotation_x(column_rad(c)),
        "stick" => {
            Quat::from_rotation_x(-c.stick_pitch.clamp(-1.0, 1.0) * throw)
                * Quat::from_rotation_z(c.stick_roll.clamp(-1.0, 1.0) * throw)
        }
        "throttle" => {
            // The node faces aft.
            Quat::from_rotation_x(-throttle_lever_rad(c.throttle))
        }
        "pedals" => Quat::from_rotation_y(-c.yaw.clamp(-1.0, 1.0) * 0.12),
        "gear_handle" => {
            let down = if c.gear_lever_down { 1.0 } else { -1.0 };
            Quat::from_rotation_x((down * GEAR_LEVER_DEG).to_radians())
        }
        "canopy" | CANOPY_GLASS => {
            // The node faces aft, so this lifts the front.
            Quat::from_rotation_x(c.canopy_open.clamp(0.0, 1.0) * CANOPY_OPEN_RAD)
        }
        _ => return None,
    })
}

/// Lean of the column under a wheel, radians, `+` aft.
fn column_rad(c: &CockpitControls) -> f32 {
    c.stick_pitch.clamp(-1.0, 1.0) * COLUMN_RAD
}

/// The ball round all that casts shadows: larger in a cabin for two.
fn shadow_ball(model: &ModelAsset) -> (Vec3, f32) {
    let right_m = model
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.name == "cockpit_tub")
        .flat_map(|(i, n)| {
            let rest = model.rest_world_matrix(i);
            let vertices = n.primitives.iter().flat_map(|p| &p.vertices);
            vertices.map(move |v| -rest.transform_point3(v.position.into()).x)
        })
        .fold(0.0, f32::max);
    if right_m < 0.8 {
        return (SHADOW_CENTRE_M, SHADOW_RADIUS_M);
    }
    // Its walls and the pilot's stand equally far from the middle.
    let middle = SHADOW_CENTRE_M - Vec3::X * (0.5 * right_m - 0.24);
    (middle, SHADOW_RADIUS_M + 0.30 * right_m)
}

/// Replaces the depth row of `view_proj` with the cockpit's own near/far range.
fn cockpit_projection(view_proj: Mat4) -> Mat4 {
    let b = (-1.0 - FAR_NDC) / (1.0 / NEAR_M - 1.0 / FAR_M);
    let a = FAR_NDC - b / FAR_M;
    let t = view_proj.transpose();
    Mat4::from_cols(t.x_axis, t.y_axis, t.w_axis * a + Vec4::W * b, t.w_axis).transpose()
}

/// Orthographic view of the cockpit from the sun, in camera-relative space.
fn light_projection(rotation: Quat, sun_dir: Vec3, (centre_m, radius_m): (Vec3, f32)) -> Mat4 {
    let centre = rotation * centre_m;
    // Any axis not parallel to the sun; the cockpit's own axes keep the texel
    // grid steady while the aircraft flies straight.
    let mut up = rotation * Vec3::Z;
    if up.dot(sun_dir).abs() > 0.95 {
        up = rotation * Vec3::Y;
    }
    let x = up.cross(sun_dir).normalize();
    let y = sun_dir.cross(x);
    // Scale to the sphere; depth grows away from the sun (GL clip space).
    let k = 1.0 / radius_m;
    Mat4::from_cols(
        (x * k).extend(-x.dot(centre) * k),
        (y * k).extend(-y.dot(centre) * k),
        (-sun_dir * k).extend(sun_dir.dot(centre) * k),
        Vec4::W,
    )
    .transpose()
}

/// Strength of the instrument lights: none by day, full once the sun is down.
fn panel_light(palette: &SkyPalette) -> f32 {
    let luma = |c: [f32; 3]| Vec3::from_array(c).dot(Vec3::new(0.2126, 0.7152, 0.0722));
    let day = luma(palette.light.sky_ambient) + PANEL_SUN_SHARE * luma(palette.light.sun);
    let (dark, bright) = PANEL_LIGHT_LEVELS;
    let t = ((day - dark) / (bright - dark)).clamp(0.0, 1.0);
    PANEL_LIGHT * (1.0 - t * t * (3.0 - 2.0 * t))
}

struct CockpitProgram {
    program: Program,
    atmo: AtmosphereUniforms,
    u_model: Uniform,
    u_normal_matrix: Uniform,
    u_view_proj: Uniform,
    u_base_color_factor: Uniform,
    u_has_base_tex: Uniform,
    u_has_orm_tex: Uniform,
    u_has_normal_tex: Uniform,
    u_metallic_factor: Uniform,
    u_roughness_factor: Uniform,
    u_mode: Uniform,
    u_shadow_matrix: Uniform,
    u_shadow_texel: Uniform,
    u_cockpit_up: Uniform,
    u_canopy: Uniform,
    u_pane: Uniform,
    u_to_cockpit: Uniform,
    u_head: Uniform,
}

impl std::fmt::Debug for CockpitProgram {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CockpitProgram").finish_non_exhaustive()
    }
}

/// Texture units, fixed for the life of the program.
const UNIT_BASE: u32 = 0;
const UNIT_ORM: u32 = 1;
const UNIT_SKY: u32 = 2;
const UNIT_NORMAL: u32 = 3;
const UNIT_SHADOW: u32 = 4;
const UNIT_PROBE: u32 = 5;
const UNIT_WEAR: u32 = 6;

/// Per-frame lighting inputs shared by the cockpit draws.
#[derive(Debug, Clone, Copy)]
pub struct CockpitLight<'a> {
    /// Camera and sun.
    pub view: &'a SkyView,
    /// Sky preset.
    pub palette: &'a SkyPalette,
    /// Linear albedo of the ground below.
    pub ground_linear: [f32; 3],
    /// World view-projection.
    pub view_proj: Mat4,
    /// Sky environment.
    pub sky_cube: &'a CubeTarget,
}

/// The cockpit's shaders, for rigid parts or for the pilot's body.
struct Programs {
    pbr: CockpitProgram,
    potato: PotatoProgram,
    shadow: Program,
    shadow_u_model: Uniform,
    shadow_u_light: Uniform,
    /// Instrument lights of the first two; the pilot's body has none.
    u_marks: Option<[Uniform; 2]>,
    /// Where the keys with their own light are.
    u_key_pad: Uniform,
    /// Floodlights and chart lamp of the first two.
    u_flood: [Uniform; 2],
    /// Joint matrices of the three, in the same order.
    u_bones: [Uniform; 3],
    /// Slack and clock of the loose screws, for both paths; the body has none.
    u_loose: Option<[(Uniform, Uniform); 2]>,
}

impl std::fmt::Debug for Programs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Programs").finish_non_exhaustive()
    }
}

/// Attribute bindings of the pilot's body.
const PILOT_ATTRIBUTES: &[(u32, &str)] = &[
    (0, "a_position"),
    (1, "a_normal"),
    (2, "a_uv"),
    (3, "a_joints"),
];

impl Programs {
    /// Compiles the shaders with `prelude` in front of the vertex stage.
    fn new(
        gl: &Gl,
        label: &str,
        prelude: &str,
        attributes: &[(u32, &str)],
    ) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label,
            vertex: &format!("{prelude}{}", shaders::AIRCRAFT_VERT),
            fragment: shaders::COCKPIT_FRAG,
            attributes,
            fragment_output: "frag_color",
        })?;
        program.bind();
        for (name, unit) in [
            ("u_base_tex", UNIT_BASE),
            ("u_orm_tex", UNIT_ORM),
            ("u_sky_cube", UNIT_SKY),
            ("u_normal_tex", UNIT_NORMAL),
            ("u_shadow_tex", UNIT_SHADOW),
            ("u_probe_tex", UNIT_PROBE),
            ("u_wear_tex", UNIT_WEAR),
        ] {
            program.set_i32(&program.uniform(name), unit as i32);
        }
        program.set_vec3(&program.uniform("u_probe_eye"), PROBE_EYE_M.to_array());
        program.set_vec2(&program.uniform("u_probe_span"), PROBE_SPAN);
        let pbr = CockpitProgram {
            atmo: AtmosphereUniforms::new(&program),
            u_model: program.uniform("u_model"),
            u_normal_matrix: program.uniform("u_normal_matrix"),
            u_view_proj: program.uniform("u_view_proj"),
            u_base_color_factor: program.uniform("u_base_color_factor"),
            u_has_base_tex: program.uniform("u_has_base_tex"),
            u_has_orm_tex: program.uniform("u_has_orm_tex"),
            u_has_normal_tex: program.uniform("u_has_normal_tex"),
            u_metallic_factor: program.uniform("u_metallic_factor"),
            u_roughness_factor: program.uniform("u_roughness_factor"),
            u_mode: program.uniform("u_mode"),
            u_shadow_matrix: program.uniform("u_shadow_matrix"),
            u_shadow_texel: program.uniform("u_shadow_texel"),
            u_cockpit_up: program.uniform("u_cockpit_up"),
            u_canopy: program.uniform("u_canopy"),
            u_pane: program.uniform("u_pane"),
            u_to_cockpit: program.uniform("u_to_cockpit"),
            u_head: program.uniform("u_head"),
            program,
        };
        let shadow_attributes: Vec<_> = attributes
            .iter()
            .copied()
            .filter(|(at, _)| *at == 0 || *at == 3)
            .collect();
        let shadow = gl.create_program(&ProgramDesc {
            label: "cockpit-shadow",
            vertex: &format!("{prelude}{}", shaders::COCKPIT_SHADOW_VERT),
            fragment: shaders::COCKPIT_SHADOW_FRAG,
            attributes: &shadow_attributes,
            fragment_output: "frag_color",
        })?;
        let potato = PotatoProgram::with_prelude(gl, prelude, attributes)?;
        let lit_by_panel = prelude == shaders::LOOSE_VERT;
        Ok(Self {
            u_marks: lit_by_panel.then(|| {
                [
                    pbr.program.uniform("u_marks"),
                    potato.program.uniform("u_panel_light"),
                ]
            }),
            u_key_pad: pbr.program.uniform("u_key_pad"),
            u_flood: [&pbr.program, &potato.program].map(|p| p.uniform("u_flood")),
            u_bones: [&pbr.program, &potato.program, &shadow].map(|p| p.uniform("u_bones")),
            u_loose: lit_by_panel.then(|| {
                [&pbr.program, &potato.program]
                    .map(|p| (p.uniform("u_slack"), p.uniform("u_chatter_s")))
            }),
            shadow_u_model: shadow.uniform("u_model"),
            shadow_u_light: shadow.uniform("u_light_view_proj"),
            pbr,
            potato,
            shadow,
        })
    }
}

/// Draws the cockpit: shadow map, reflected picture, opaque parts, displays, glass.
#[derive(Debug)]
pub struct CockpitPass {
    parts: Programs,
    body: Programs,
    pub(crate) hud_glass: HudGlassPass,
}

impl CockpitPass {
    /// Compiles the cockpit shaders.
    pub fn new(gl: &Gl) -> Result<Self, GlError> {
        Ok(Self {
            parts: Programs::new(gl, "cockpit", shaders::LOOSE_VERT, PART_ATTRIBUTES)?,
            body: Programs::new(gl, "cockpit-pilot", shaders::PILOT_VERT, PILOT_ATTRIBUTES)?,
            hud_glass: HudGlassPass::new(gl)?,
        })
    }

    /// Off-screen work of a frame: draws the sun
    /// shadow map and, when it is due, the cockpit as the canopy reflects it.
    /// Leaves the default framebuffer bound, so call it before binding the
    /// frame's own target.
    pub fn prepare(
        &self,
        gl: &Gl,
        cockpit: &mut CockpitGpu,
        inst: &CockpitInstance,
        light: &CockpitLight<'_>,
    ) -> Result<(), GlError> {
        self.draw_shadow(gl, cockpit, inst, light.view.sun_dir)?;
        let sun = Vec3::from_array(light.view.sun_dir);
        let work = cockpit
            .canopy
            .as_mut()
            .and_then(|(probe, _)| probe.next(inst.rotation, sun, light.palette));
        if let (Some(work), Some((probe, _))) = (work, &cockpit.canopy) {
            let target = probe.drawing();
            gl.bind_render_target(Some(target));
            gl.set_viewport(Viewport::full(target.width(), target.height()))?;
            if work.first {
                // Alpha 0 marks where there is no cockpit to reflect.
                gl.clear_frame([0.0; 4]);
            }
            let view_proj = probe_projection(inst.rotation, inst.head_offset_m);
            let mut share = Share::part(work.share, cockpit.solid_indices(inst));
            self.draw_solid(gl, cockpit, inst, false, light, view_proj, &mut share)?;
            gl.bind_render_target(None);
            if work.last
                && let Some((probe, _)) = &mut cockpit.canopy
            {
                probe.show();
            }
        }
        Ok(())
    }

    /// Renders the sun shadow map. Leaves the default framebuffer bound.
    /// Does nothing on Potato.
    fn draw_shadow(
        &self,
        gl: &Gl,
        cockpit: &CockpitGpu,
        inst: &CockpitInstance,
        sun_dir: [f32; 3],
    ) -> Result<(), GlError> {
        let Some(target) = &cockpit.shadow else {
            return Ok(());
        };
        gl.bind_depth_target(target);
        gl.set_viewport(Viewport::full(target.size(), target.size()))?;
        gl.clear_frame([0.0; 4]);
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);
        // Single-sided walls must stop light from either side.
        gl.set_cull(CullMode::None);
        let light = light_projection(
            inst.rotation,
            Vec3::from_array(sun_dir),
            cockpit.shadow_ball,
        )
        .to_cols_array();
        let root = cockpit.root(inst);
        let p = &self.parts;
        p.shadow.bind();
        p.shadow.set_mat4(&p.shadow_u_light, &light);
        for (prim, shape) in cockpit.opaque.iter().zip(&cockpit.shadow_shapes) {
            let model = root * cockpit.node_matrix(prim, inst);
            p.shadow.set_mat4(&p.shadow_u_model, &model.to_cols_array());
            gl.draw_indexed_triangles(&shape.vao, 0, shape.index_count)?;
        }
        p.shadow.set_mat4(&p.shadow_u_model, &root.to_cols_array());
        for batch in &cockpit.switches.batches {
            gl.draw_indexed_triangles(&batch.vao, 0, batch.index_count)?;
        }
        if let Some((pilot, pose)) = cockpit.seated(inst)
            && let Some(shape) = &pilot.shadow
        {
            let bones = pilot.skeleton.pose(&pose, &cockpit.controls(inst));
            let p = &self.body;
            p.shadow.bind();
            p.shadow.set_mat4(&p.shadow_u_light, &light);
            p.shadow.set_mat4(&p.shadow_u_model, &root.to_cols_array());
            p.shadow.set_vec4_array(&p.u_bones[2], &rows(&bones));
            gl.draw_indexed_triangles(&shape.vao, 0, shape.index_count)?;
        }
        gl.bind_render_target(None);
        Ok(())
    }

    /// Draws solid parts and displays. Call before the sky pass, so that
    /// early-Z skips the sky behind them.
    pub fn draw_opaque(
        &self,
        gl: &Gl,
        cockpit: &CockpitGpu,
        inst: &CockpitInstance,
        tier: QualityTier,
        light: &CockpitLight<'_>,
    ) -> Result<(), GlError> {
        let potato = tier == QualityTier::Potato;
        let view_proj = cockpit_projection(light.view_proj);
        // Only the glass reads these, but all parts share its program, which a
        // driver may build anew when other textures are in their place.
        if let Some((probe, wear)) = cockpit.canopy.as_ref().filter(|_| !potato) {
            probe.picture().color().bind(UNIT_PROBE)?;
            wear.bind(UNIT_WEAR)?;
        }
        let mut all = Share::ALL;
        self.draw_solid(gl, cockpit, inst, potato, light, view_proj, &mut all)
    }

    /// `share` of the pilot, solid parts and displays.
    #[allow(clippy::too_many_arguments)]
    fn draw_solid(
        &self,
        gl: &Gl,
        cockpit: &CockpitGpu,
        inst: &CockpitInstance,
        potato: bool,
        light: &CockpitLight<'_>,
        view_proj: Mat4,
        share: &mut Share,
    ) -> Result<(), GlError> {
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);
        let root = cockpit.root(inst);
        // The body covers much of the consoles, so it goes first.
        if let Some((pilot, pose)) = cockpit.seated(inst)
            && let Some(range) = share.of(pilot.index_count)
        {
            let p = &self.body;
            p.begin(gl, cockpit, inst, potato, light, view_proj)?;
            let bones = rows(&pilot.skeleton.pose(&pose, &cockpit.controls(inst)));
            if potato {
                p.potato.program.set_vec4_array(&p.u_bones[1], &bones);
            } else {
                p.pbr.program.set_vec4_array(&p.u_bones[0], &bones);
            }
            let item = Item {
                vao: &pilot.vao,
                index_count: pilot.index_count,
                material: pilot.material.as_ref(),
                images: &pilot.images,
                live: None,
                model: root,
                mode: Mode::Lit,
                canopy: false,
                shine: 1.0,
            };
            p.draw(gl, &item, range, potato)?;
        }
        let p = &self.parts;
        p.begin(gl, cockpit, inst, potato, light, view_proj)?;
        for prim in &cockpit.opaque {
            let Some(range) = share.of(prim.index_count) else {
                continue;
            };
            let model = root * cockpit.node_matrix(prim, inst);
            p.draw(gl, &cockpit.item(prim, model, Mode::Lit), range, potato)?;
        }
        for batch in &cockpit.switches.batches {
            if let Some(range) = share.of(batch.index_count) {
                p.draw(gl, &cockpit.switch_item(batch, root), range, potato)?;
            }
        }
        let night = panel_light(light.palette) / PANEL_LIGHT;
        for prim in &cockpit.displays_prims {
            let Some(range) = share.of(prim.index_count) else {
                continue;
            };
            let model = root * prim.rest_model;
            let item = Item {
                live: cockpit.displays.texture_for_node(&prim.node_name),
                shine: brightness(&prim.node_name, &inst.avionics, night),
                ..cockpit.item(prim, model, Mode::Display)
            };
            p.draw(gl, &item, range, potato)?;
        }
        Ok(())
    }

    /// Draws canopy and HUD glass over the finished sky.
    pub fn draw_glass(
        &self,
        gl: &Gl,
        cockpit: &CockpitGpu,
        inst: &CockpitInstance,
        tier: QualityTier,
        light: &CockpitLight<'_>,
    ) -> Result<(), GlError> {
        if cockpit.glass.is_empty() {
            return Ok(());
        }
        let potato = tier == QualityTier::Potato;
        let view_proj = cockpit_projection(light.view_proj);
        let parts = &self.parts;
        parts.begin(gl, cockpit, inst, potato, light, view_proj)?;
        if let Some((probe, wear)) = &cockpit.canopy {
            probe.picture().color().bind(UNIT_PROBE)?;
            wear.bind(UNIT_WEAR)?;
        }
        gl.set_blend(BlendMode::Alpha);
        gl.set_depth(DepthMode::TestOnly);
        let root = cockpit.root(inst);
        let pane = cockpit.hud_pane.as_ref();
        let gone = self.hud_glass.look == HudGlass::Off;
        for prim in &cockpit.glass {
            if prim.node_name == PANE_NODE && (gone || pane.is_some()) {
                continue;
            }
            let model = root * cockpit.node_matrix(prim, inst);
            let item = cockpit.item(prim, model, Mode::Glass);
            parts.draw(gl, &item, (0, item.index_count), potato)?;
        }
        let plate = cockpit.glass.iter().find(|p| p.node_name == PANE_NODE);
        if let (Some(pane), Some(prim)) = (pane, plate) {
            gl.set_cull(CullMode::None);
            let at = (root * cockpit.node_matrix(prim, inst), view_proj);
            let shape = (&prim.vao, prim.index_count);
            (self.hud_glass).draw(gl, shape, at, pane, inst, (light, !potato))?;
        }
        Ok(())
    }
}

/// Sets how far the screws slide and rattle.
fn set_loose(program: &Program, (slack, clock): &(Uniform, Uniform), w: &CockpitWorking) {
    let push = w.push.clamp_length_max(1.0) * SCREW_SLACK_M;
    let chatter = w.chatter.clamp(0.0, 1.0) * SCREW_CHATTER_M;
    program.set_vec4(slack, push.extend(chatter).to_array());
    // Wrapped so that the waves keep their precision.
    program.set_f32(clock, w.time_s.rem_euclid(64.0));
}

impl Programs {
    /// Binds the program of the tier with the light and camera of the frame.
    fn begin(
        &self,
        gl: &Gl,
        cockpit: &CockpitGpu,
        inst: &CockpitInstance,
        potato: bool,
        light: &CockpitLight<'_>,
        view_proj: Mat4,
    ) -> Result<(), GlError> {
        let view_proj = view_proj.to_cols_array();
        if potato {
            let p = &self.potato;
            p.program.bind();
            p.program.set_mat4(&p.u_view_proj, &view_proj);
            p.program.set_i32(&p.u_base_tex, UNIT_BASE as i32);
            // One light for the whole cockpit.
            let l = &inst.lights;
            if let Some([_, u]) = &self.u_marks {
                let marks = 0.5 * (l.front + l.consoles);
                p.program.set_f32(u, marks * panel_light(light.palette));
            }
            let flood = 0.5 * (l.flood_front + l.flood_consoles);
            p.program.set_f32(&self.u_flood[1], flood * FLOOD_LIGHT);
            if let Some([_, u]) = &self.u_loose {
                set_loose(&p.program, u, &inst.working);
            }
            p.atmo
                .apply(&p.program, light.view, light.palette, light.ground_linear);
            return Ok(());
        }
        let p = &self.pbr;
        p.program.bind();
        p.program.set_mat4(&p.u_view_proj, &view_proj);
        p.atmo
            .apply(&p.program, light.view, light.palette, light.ground_linear);
        let l = &inst.lights;
        if let Some([u, _]) = &self.u_marks {
            let marks = [l.front, l.consoles, l.keys].map(|v| v * panel_light(light.palette));
            p.program.set_vec3(u, marks);
            p.program.set_vec4(&self.u_key_pad, l.key_pad);
        }
        let flood = [l.flood_front, l.flood_consoles, l.chart].map(|v| v * FLOOD_LIGHT);
        p.program.set_vec3(&self.u_flood[0], flood);
        let to_cockpit = Mat3::from_quat(inst.rotation.inverse());
        p.program
            .set_mat3(&p.u_to_cockpit, &to_cockpit.to_cols_array());
        p.program.set_vec3(&p.u_head, inst.head_offset_m.to_array());
        if let Some([u, _]) = &self.u_loose {
            set_loose(&p.program, u, &inst.working);
        }
        light.sky_cube.bind(UNIT_SKY)?;
        if let Some(shadow) = &cockpit.shadow {
            shadow.bind_texture(UNIT_SHADOW)?;
            let to_texture = Mat4::from_translation(Vec3::splat(0.5))
                * Mat4::from_scale(Vec3::splat(0.5))
                * light_projection(
                    inst.rotation,
                    Vec3::from_array(light.view.sun_dir),
                    cockpit.shadow_ball,
                );
            p.program
                .set_mat4(&p.u_shadow_matrix, &to_texture.to_cols_array());
            p.program
                .set_f32(&p.u_shadow_texel, 1.0 / shadow.size() as f32);
        }
        p.program
            .set_vec3(&p.u_cockpit_up, (inst.rotation * Vec3::Y).to_array());
        gl.set_cull(CullMode::Back);
        Ok(())
    }

    /// Draws `count` indices of `item` from the `first` on.
    fn draw(
        &self,
        gl: &Gl,
        item: &Item<'_>,
        (first, count): (usize, usize),
        potato: bool,
    ) -> Result<(), GlError> {
        let (mat, mode, model) = (item.material, item.mode, item.model);
        let image = |index: Option<usize>| index.and_then(|i| item.images.get(i));
        let double_sided = mode != Mode::Lit || mat.is_none_or(|m| m.double_sided);
        gl.set_cull(if double_sided {
            CullMode::None
        } else {
            CullMode::Back
        });
        let normal_mat = Mat3::from_mat4(model).inverse().transpose().to_cols_array();
        let flag = |on: bool| if on { 1.0 } else { 0.0 };
        let mut factor = mat.map_or([1.0; 4], |m| m.base_color_factor);
        let base = item
            .live
            .or_else(|| image(mat.and_then(|m| m.base_color_tex)));
        if let Some(t) = base {
            t.bind(UNIT_BASE)?;
        }

        if potato {
            let p = &self.potato;
            if mode == Mode::Glass {
                // Coated optics: barely visible against the sky.
                factor = [0.16, 0.60, 0.40, 0.07];
            }
            let tint = match mode {
                Mode::Display => [0.92 * item.shine; 3],
                _ => [0.0; 3],
            };
            p.program.set_mat4(&p.u_model, &model.to_cols_array());
            p.program.set_mat3(&p.u_normal_matrix, &normal_mat);
            p.program.set_vec4(&p.u_base_color_factor, factor);
            p.program.set_f32(&p.u_has_base_tex, flag(base.is_some()));
            p.program.set_f32(&p.u_two_sided, flag(double_sided));
            p.program
                .set_f32(&p.u_emissive_mode, flag(mode == Mode::Display));
            p.program.set_vec3(&p.u_emissive_tint, tint);
        } else {
            let p = &self.pbr;
            let orm = image(mat.and_then(|m| m.orm_tex));
            if let Some(t) = orm {
                t.bind(UNIT_ORM)?;
            }
            let normal = image(mat.and_then(|m| m.normal_tex));
            if let Some(t) = normal {
                t.bind(UNIT_NORMAL)?;
            }
            p.program.set_mat4(&p.u_model, &model.to_cols_array());
            p.program.set_mat3(&p.u_normal_matrix, &normal_mat);
            if mode == Mode::Display {
                factor = [item.shine, item.shine, item.shine, 1.0];
            }
            p.program.set_vec4(&p.u_base_color_factor, factor);
            p.program.set_f32(&p.u_has_base_tex, flag(base.is_some()));
            p.program.set_f32(&p.u_has_orm_tex, flag(orm.is_some()));
            p.program
                .set_f32(&p.u_has_normal_tex, flag(normal.is_some()));
            p.program
                .set_f32(&p.u_metallic_factor, mat.map_or(0.1, |m| m.metallic_factor));
            p.program.set_f32(
                &p.u_roughness_factor,
                mat.map_or(0.55, |m| m.roughness_factor),
            );
            let canopy = mode == Mode::Glass && item.canopy;
            p.program.set_f32(&p.u_canopy, flag(canopy));
            if canopy {
                p.program
                    .set_mat4(&p.u_pane, &model.inverse().to_cols_array());
            }
            p.program.set_f32(
                &p.u_mode,
                match mode {
                    Mode::Lit => 0.0,
                    Mode::Display => 1.0,
                    Mode::Glass => 2.0,
                },
            );
        }
        gl.draw_indexed_triangles(item.vao, first, count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lit::view_projection;
    use crate::scene::TestScene;

    #[test]
    fn shares_cover_everything_once() {
        let things = [300, 9, 0, 1200, 33];
        let mut drawn = things.map(|n| vec![0; n]);
        for k in 0..6 {
            let mut share = Share::part((k, 6), things.iter().sum());
            for (n, d) in things.iter().zip(&mut drawn) {
                if let Some((first, count)) = share.of(*n) {
                    assert_eq!((first % 3, count % 3), (0, 0));
                    d[first..first + count].iter_mut().for_each(|c| *c += 1);
                }
            }
        }
        assert!(drawn.iter().flatten().all(|c| *c == 1));
        assert_eq!(Share::ALL.clone().of(42), Some((0, 42)));
    }

    #[test]
    fn the_canopy_opens_upwards_and_leaves_the_windscreen() {
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft");
        for (jet, one_piece) in [
            ("f16c", true),
            ("f22a", true),
            ("f15c", false),
            ("fa18c", false),
            ("f35a", false),
            ("xf15", false),
        ] {
            let path = data.join(jet).join(format!("{jet}_cockpit_high.glb"));
            let model = sortie_assets::load_glb(&path).expect("cockpit");
            let front = canopy_frame_front(&model);
            let open = CockpitControls {
                canopy_open: 1.0,
                ..CockpitControls::default()
            };
            let turn = control_rotation(CANOPY_GLASS, &open, Grip::Centre).expect("turns");
            let node = model.nodes.iter().find(|n| n.name == CANOPY_GLASS);
            let node = node.expect("glass");
            let eye = model.empties.eye_point_cockpit;
            for prim in &node.primitives {
                let [lifts, fixed] = split_canopy(&prim.vertices, &prim.indices, front);
                assert_eq!(fixed.is_empty(), one_piece, "{jet}");
                let area = |corners: &[MeshVertex]| -> f32 {
                    let at = |v: &MeshVertex| Vec3::from_array(v.position);
                    let twice = |t: &[MeshVertex; 3]| {
                        (at(&t[1]) - at(&t[0]))
                            .cross(at(&t[2]) - at(&t[0]))
                            .length()
                    };
                    corners.as_chunks::<3>().0.iter().map(twice).sum()
                };
                let whole: Vec<_> = prim
                    .indices
                    .iter()
                    .map(|&i| prim.vertices[i as usize])
                    .collect();
                let cut = area(&lifts) + area(&fixed);
                assert!(
                    (cut / area(&whole) - 1.0).abs() < 1e-3,
                    "{jet}: no glass is lost"
                );
                let place = |v: &MeshVertex, turn: Quat| {
                    node.local_translation
                        + node.local_rotation * (turn * Vec3::from_array(v.position))
                };
                for v in &lifts {
                    let (shut, up) = (place(v, Quat::IDENTITY), place(v, turn));
                    if shut.z > eye.z - 0.1 {
                        assert!(up.y > shut.y + 0.1, "{jet}: {shut} goes to {up}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_hood_of_the_tejas_swings_aside_and_leaves_its_windscreen() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../data/aircraft/tejas/tejas_cockpit_high.glb"
        );
        let model = sortie_assets::load_glb(path.as_ref()).expect("cockpit");
        let node = |name: &str| model.nodes.iter().find(|n| n.name == name).expect("pane");
        assert!(!node(WINDSCREEN_GLASS).primitives.is_empty());
        let hood = node(CANOPY_GLASS);
        let rest = Mat4::from_rotation_translation(hood.local_rotation, hood.local_translation);
        let eye = model.empties.eye_point_cockpit;
        let hinge = hinge_aside("tejas").expect("a hinge");
        let open = swung_aside(hinge, 1.0);
        assert_eq!(hinge_aside("f16c"), None);
        for v in hood.primitives.iter().flat_map(|p| &p.vertices) {
            let at = Vec3::from_array(v.position);
            let (shut, up) = (
                rest.transform_point3(at),
                rest.transform_point3(open.transform_point3(at)),
            );
            // The cockpit's +X is to port. The crown moves aside, the port sill up.
            if shut.x > 0.0 {
                assert!(up.x < shut.x - 0.3, "{shut} goes to {up}");
            }
            if shut.x > 0.3 {
                assert!(up.y > shut.y + 0.3, "{shut} goes to {up}");
            }
            // It stays clear of the pilot's head all the way.
            for step in 1..=10 {
                let turn = swung_aside(hinge, step as f32 / 10.0);
                let passes = rest.transform_point3(turn.transform_point3(at));
                assert!(passes.distance(eye) > 0.2, "{shut} passes {passes}");
            }
        }
    }

    #[test]
    fn cockpit_depth_stays_in_front_of_the_world() {
        let view = TestScene::AircraftCockpit.frame(0.0, 1280, 720).view;
        let world = view_projection(&view);
        let cockpit = cockpit_projection(world);
        let dir = Vec3::from_array(view.camera.forward);
        let ndc = |m: Mat4, d: f32| {
            let c = m * (dir * d).extend(1.0);
            c.truncate() / c.w
        };
        assert!((ndc(cockpit, NEAR_M).z + 1.0).abs() < 1e-3);
        assert!((ndc(cockpit, FAR_M).z - FAR_NDC).abs() < 1e-3);
        // The farthest cockpit part beats the nearest thing outside, and the
        // picture itself is unchanged.
        assert!(ndc(cockpit, 1.7).z < ndc(world, 2.0).z);
        let p = dir * 0.8 + Vec3::new(0.2, -0.3, 0.1);
        let (a, b) = (world * p.extend(1.0), cockpit * p.extend(1.0));
        assert!((a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() < 1e-6);
    }

    #[test]
    fn instrument_lights_come_on_when_the_sun_goes_down() {
        let mut palette = SkyPalette::sierra();
        palette.light.sky_ambient = [0.17; 3];
        palette.light.sun = [0.7; 3];
        assert_eq!(panel_light(&palette), 0.0);
        palette.light.sky_ambient = [0.15; 3];
        palette.light.sun = [0.0; 3];
        assert_eq!(panel_light(&palette), PANEL_LIGHT);
    }

    #[test]
    fn shadow_map_covers_the_cockpit_for_any_sun() {
        for rot in [Quat::IDENTITY, Quat::from_rotation_z(2.5)] {
            for sun in [Vec3::Y, Vec3::Z, Vec3::new(0.7, 0.3, -0.6).normalize()] {
                let m = light_projection(rot, sun, (SHADOW_CENTRE_M, SHADOW_RADIUS_M));
                for corner in [
                    Vec3::new(0.45, -0.55, 1.0),
                    Vec3::new(-0.45, -0.26, -0.5),
                    Vec3::new(0.0, 0.2, 0.0),
                ] {
                    let c = m.project_point3(rot * corner);
                    assert!(c.abs().max_element() <= 1.0, "{sun} {corner} -> {c}");
                }
            }
        }
    }

    #[test]
    fn throttle_lever_steps_over_the_detent() {
        let dry = throttle_lever_rad(0.75) - throttle_lever_rad(0.73);
        let step = throttle_lever_rad(0.77) - throttle_lever_rad(0.75);
        assert!(dry > 0.0 && step > 5.0 * dry);
    }

    #[test]
    fn gear_lever_follows_its_command() {
        // Out of the panel and up it, in the lever's own axes.
        let (out, up) = (Vec3::Y, Vec3::NEG_Z);
        let lever = |gear_lever_down| {
            let c = CockpitControls {
                gear_lever_down,
                ..CockpitControls::default()
            };
            control_rotation("gear_handle", &c, Grip::Side).expect("lever") * out
        };
        assert!(lever(true).dot(up) < -0.3 && lever(false).dot(up) > 0.3);
    }

    #[test]
    fn side_stick_barely_moves() {
        let c = CockpitControls {
            stick_pitch: 1.0,
            ..CockpitControls::default()
        };
        let angle = |grip| {
            control_rotation("stick", &c, grip)
                .expect("stick")
                .angle_between(Quat::IDENTITY)
        };
        assert!(angle(Grip::Side) < 0.05 && angle(Grip::Centre) > 0.1);
    }

    /// A pull moves the wheel as far as the head of the column under it.
    #[test]
    fn a_wheel_stays_on_its_column() {
        let c = CockpitControls {
            stick_pitch: 1.0,
            ..CockpitControls::default()
        };
        // Nodes face aft.
        let aft = Quat::from_rotation_y(std::f32::consts::PI);
        let top = Vec3::Y * WHEEL_ABOVE_M.length();
        let lean = control_rotation(YOKE_COLUMN, &c, Grip::Wheel).expect("column");
        let head = aft * lean * top - top;
        let wheel = WHEEL_ABOVE_M * column_rad(&c);
        assert!((head - wheel).length() < 0.012, "{head} {wheel}");
        // Forward is `+Z`: a pull brings it to the pilot.
        assert!(wheel.z < -0.05, "{wheel}");
        let still = control_rotation("stick", &c, Grip::Wheel).expect("wheel");
        assert!(still.angle_between(Quat::IDENTITY) < 1e-6);
    }
}
