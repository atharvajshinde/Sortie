//! Textured glTF aircraft & 3D cockpit renderer (`PLAN.md §5.2, §6.1–6.3`, D-052).
//!
//! * **Medium/High tier:** per-pixel lite-PBR (`aircraft.frag`) with ORM map
//!   (R=AO, G=roughness, B=metallic) and 64² sky-cube environment reflection.
//! * **Potato tier:** fast per-vertex diffuse + hemisphere ambient + haze
//!   (`aircraft_potato.vert/.frag`) and soft blob shadow decals below 180 m AGL.
//! * **LOD switching:** `lod0..lod3` with ±12% hysteresis; `lod2`/`lod3` merge
//!   static rest-pose nodes by material into 1 draw call per aircraft.
//! * **Animations:** drives control surfaces, nozzle iris, additive Mach-diamond
//!   afterburner plume, gear, canopy, tailhook, and cockpit HOTAS pivots.

use std::collections::HashMap;
use std::f32::consts::TAU;

use glam::{Mat3, Mat4, Quat, Vec3};
use sortie_assets::{AircraftExternalBundle, AlphaMode, MaterialData, MeshVertex, ModelAsset};
use sortie_gl::{
    AttribKind, BlendMode, Buffer, BufferKind, BufferUsage, CubeTarget, CullMode, DepthMode,
    Filter, Gl, GlError, IndexType, Program, ProgramDesc, Texture2d, TextureDesc, TextureFormat,
    Uniform, VertexArray, VertexAttribute, Wrap,
};

use crate::atmosphere::{AtmosphereUniforms, QualityTier};
use crate::avionics::AvionicsState;
use crate::cockpit_displays::CockpitDisplays;
use crate::hud::HudState;
use crate::shaders;
use crate::sky::{SkyPalette, SkyView};

/// Attribute bindings shared by `aircraft.vert` and `aircraft_potato.vert`.
pub const AIRCRAFT_ATTRIBUTES: &[(u32, &str)] = &[(0, "a_position"), (1, "a_normal"), (2, "a_uv")];

/// Hysteresis LOD switch thresholds in metres (for ~15 m fighter jets).
pub const LOD_DIST_0_TO_1_OUT_M: f32 = 200.0;
pub const LOD_DIST_1_TO_0_IN_M: f32 = 165.0;
pub const LOD_DIST_1_TO_2_OUT_M: f32 = 600.0;
pub const LOD_DIST_2_TO_1_IN_M: f32 = 500.0;
pub const LOD_DIST_2_TO_3_OUT_M: f32 = 1650.0;
pub const LOD_DIST_3_TO_2_IN_M: f32 = 1350.0;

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
    pub tailhook_deploy: f32,
}

/// One external aircraft placed in camera-relative render space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AircraftInstance {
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
}

/// First-person 3D cockpit state anchored at `eye_point_cockpit`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CockpitInstance {
    /// Aircraft render-space rotation (maps cockpit `+Z` forward to world nose direction).
    pub rotation: Quat,
    /// Live control deflection for stick/throttle/pedals/canopy.
    pub controls: CockpitControls,
    /// Telemetry rendered onto `mfd_L`, `mfd_R`, `rwr`, and `ded`.
    pub hud: HudState,
    /// Engine, radar, threat, weapon and warning data for the cockpit.
    pub avionics: AvionicsState,
}

#[derive(Debug)]
struct GpuPrimitive {
    vao: VertexArray,
    _vbo: Buffer,
    _ibo: Buffer,
    index_count: usize,
    material: Option<usize>,
    node_name: String,
    /// Rest-pose matrix from this primitive's space into model root space.
    rest_model: Mat4,
    /// Node local transform relative to parent (for animated nodes).
    local_t: Vec3,
    local_r: Quat,
    local_s: Vec3,
    /// Parent rest matrix in model root space.
    parent_rest: Mat4,
    /// Geometric hinge pivot in node-local space (used for smooth gap-free deflection).
    hinge_local: Vec3,
}

#[derive(Debug)]
struct LodGpu {
    primitives: Vec<GpuPrimitive>,
    /// Merged static nodes (`lod2`/`lod3`) already live in root space (no animation overhead).
    static_batched: bool,
}

/// External aircraft model bundle uploaded once and shared across all instances.
#[derive(Debug)]
pub struct AircraftGpu {
    pub id: String,
    pub tier: QualityTier,
    images: Vec<Texture2d>,
    materials: Vec<MaterialData>,
    lods: [LodGpu; 4],
    afterburner_anchors: Vec<Vec3>,
}

/// First-person 3D cockpit model uploaded to the GPU.
#[derive(Debug)]
pub struct CockpitGpu {
    pub id: String,
    images: Vec<Texture2d>,
    materials: Vec<MaterialData>,
    opaque_primitives: Vec<GpuPrimitive>,
    display_primitives: Vec<GpuPrimitive>,
    blend_primitives: Vec<GpuPrimitive>,
    pub eye_point_local: Vec3,
    hud_combiner_corners_local: Option<[Vec3; 4]>,
    displays: CockpitDisplays,
}

impl AircraftGpu {
    /// Uploads an external multi-LOD bundle, decoding/uploading shared textures once.
    pub fn upload(
        gl: &Gl,
        bundle: &AircraftExternalBundle,
        tier: QualityTier,
    ) -> Result<Self, GlError> {
        let aniso = tier.terrain_anisotropy();
        let images = upload_model_images(gl, &bundle.lods[0], aniso)?;
        let materials = bundle.lods[0].materials.clone();

        let lod0 = upload_lod(gl, &bundle.lods[0], false)?;
        let lod1 = upload_lod(gl, &bundle.lods[1], false)?;
        let lod2 = upload_lod(gl, &bundle.lods[2], true)?;
        let lod3 = upload_lod(gl, &bundle.lods[3], true)?;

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
        let afterburner_anchors = resolve_nozzle_exit_anchors(&bundle.lods[0], &raw_anchors);

        Ok(Self {
            id: bundle.id.clone(),
            tier,
            images,
            materials,
            lods: [lod0, lod1, lod2, lod3],
            afterburner_anchors,
        })
    }

    /// Texture VRAM used by this shared aircraft type (bytes, including mips).
    pub fn texture_bytes(&self) -> usize {
        self.images.iter().map(Texture2d::size_bytes).sum()
    }
}

impl CockpitGpu {
    /// Uploads `cockpit_<tier>.glb` and creates its live avionics display textures.
    pub fn upload(
        gl: &Gl,
        model: &ModelAsset,
        id: &str,
        tier: QualityTier,
    ) -> Result<Self, GlError> {
        let aniso = tier.terrain_anisotropy();
        let images = upload_model_images(gl, model, aniso)?;
        let materials = model.materials.clone();
        let mut opaque_primitives = Vec::new();
        let mut display_primitives = Vec::new();
        let mut blend_primitives = Vec::new();

        for (idx, node) in model.nodes.iter().enumerate() {
            if node.primitives.is_empty() {
                continue;
            }
            let rest = model.rest_world_matrix(idx);
            let parent_rest = node
                .parent
                .map_or(Mat4::IDENTITY, |p| model.rest_world_matrix(p));
            let is_display = matches!(node.name.as_str(), "mfd_L" | "mfd_R" | "rwr" | "ded");
            for prim in &node.primitives {
                let is_blend = prim
                    .material
                    .and_then(|m| materials.get(m))
                    .is_some_and(|m| m.alpha_mode == AlphaMode::Blend);
                let gpu_prim = upload_primitive(
                    gl,
                    &prim.vertices,
                    &prim.indices,
                    prim.material,
                    &node.name,
                    rest,
                    node.local_translation,
                    node.local_rotation,
                    node.local_scale,
                    parent_rest,
                )?;
                if is_display {
                    display_primitives.push(gpu_prim);
                } else if is_blend {
                    blend_primitives.push(gpu_prim);
                } else {
                    opaque_primitives.push(gpu_prim);
                }
            }
        }

        let hud_combiner_corners_local = model.find_node("hud_combiner").and_then(|idx| {
            let node = &model.nodes[idx];
            let mut mn = Vec3::splat(f32::INFINITY);
            let mut mx = Vec3::splat(f32::NEG_INFINITY);
            for prim in &node.primitives {
                for v in &prim.vertices {
                    let p = Vec3::from_array(v.position);
                    mn = mn.min(p);
                    mx = mx.max(p);
                }
            }
            if !mn.x.is_finite() {
                return None;
            }
            let mat = model.rest_world_matrix(idx);
            let z = 0.5 * (mn.z + mx.z);
            // Four corners in cockpit root space.
            Some([
                mat.transform_point3(Vec3::new(mx.x, mx.y, z)),
                mat.transform_point3(Vec3::new(mn.x, mx.y, z)),
                mat.transform_point3(Vec3::new(mx.x, mn.y, z)),
                mat.transform_point3(Vec3::new(mn.x, mn.y, z)),
            ])
        });

        let displays = CockpitDisplays::new(gl)?;

        Ok(Self {
            id: id.to_owned(),
            images,
            materials,
            opaque_primitives,
            display_primitives,
            blend_primitives,
            eye_point_local: model.empties.eye_point_cockpit,
            hud_combiner_corners_local,
            displays,
        })
    }

    /// Texture VRAM used by the 3D cockpit (bytes, including mips).
    pub fn texture_bytes(&self) -> usize {
        self.images.iter().map(Texture2d::size_bytes).sum::<usize>()
            + self.displays.mfd_l.size_bytes()
            + self.displays.mfd_r.size_bytes()
            + self.displays.rwr.size_bytes()
            + self.displays.ded.size_bytes()
    }

    /// Projects the 3D `hud_combiner` quad onto pixel coordinates `[min_x, min_y, max_x, max_y]`
    /// (top-left origin) for aligning the collimated cockpit HUD symbology.
    pub fn project_hud_combiner_rect(
        &self,
        view_proj: Mat4,
        cockpit_rot: Quat,
        width: u32,
        height: u32,
    ) -> Option<[f32; 4]> {
        let corners = self.hud_combiner_corners_local?;
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for c in corners {
            let rel = cockpit_rot * (c - self.eye_point_local);
            let clip = view_proj * rel.extend(1.0);
            if clip.w <= 0.01 {
                return None;
            }
            let ndc = clip.truncate() / clip.w;
            let sx = (ndc.x * 0.5 + 0.5) * width as f32;
            let sy = (0.5 - ndc.y * 0.5) * height as f32;
            min_x = min_x.min(sx);
            min_y = min_y.min(sy);
            max_x = max_x.max(sx);
            max_y = max_y.max(sy);
        }
        Some([min_x, min_y, max_x, max_y])
    }
}

fn upload_model_images(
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

#[allow(clippy::too_many_arguments)]
fn upload_primitive(
    gl: &Gl,
    vertices: &[MeshVertex],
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
    for v in vertices {
        v.write_le(&mut vbytes);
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
    let attrs = [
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
    ];
    let hinge_local = compute_hinge_local(node_name, vertices);
    let vao = gl.create_vertex_array(&vbo, Some((&ibo, idx_type)), MeshVertex::STRIDE, &attrs)?;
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
                if (p.x - anchor.x).abs() <= 0.75 {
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
                if (p.x - anchor.x).abs() <= 0.75 && p.z <= min_z + 0.15 {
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

fn animated_cockpit_matrix(prim: &GpuPrimitive, c: &CockpitControls) -> Mat4 {
    let dr = match prim.node_name.as_str() {
        "stick" => {
            Quat::from_rotation_x(-c.stick_pitch.clamp(-1.0, 1.0) * 0.22)
                * Quat::from_rotation_z(c.stick_roll.clamp(-1.0, 1.0) * 0.22)
        }
        "throttle" => Quat::from_rotation_x((c.throttle.clamp(0.0, 1.0) - 0.5) * 0.45),
        "pedals" => Quat::from_rotation_y(-c.yaw.clamp(-1.0, 1.0) * 0.22),
        "canopy" => Quat::from_rotation_x(-c.canopy_open.clamp(0.0, 1.0) * 0.65),
        _ => return prim.rest_model,
    };
    let local =
        Mat4::from_scale_rotation_translation(prim.local_s, prim.local_r * dr, prim.local_t);
    prim.parent_rest * local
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
    u_env_strength: Uniform,
    u_two_sided: Uniform,
    u_emissive_mode: Uniform,
    u_emissive_tint: Uniform,
}

struct PotatoProgram {
    program: Program,
    atmo: AtmosphereUniforms,
    u_model: Uniform,
    u_normal_matrix: Uniform,
    u_view_proj: Uniform,
    u_base_tex: Uniform,
    u_base_color_factor: Uniform,
    u_has_base_tex: Uniform,
    u_two_sided: Uniform,
    u_emissive_mode: Uniform,
    u_emissive_tint: Uniform,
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

/// Aircraft, 3D cockpit, afterburner plume, and Potato blob-shadow render pass.
#[derive(Debug)]
pub struct AircraftPass {
    pbr: PbrProgram,
    potato: PotatoProgram,
    plume_prog: Program,
    plume_u_model: Uniform,
    plume_u_view_proj: Uniform,
    plume_u_intensity: Uniform,
    plume_u_time_s: Uniform,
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
        let pbr_prog = gl.create_program(&ProgramDesc {
            label: "aircraft-pbr",
            vertex: shaders::AIRCRAFT_VERT,
            fragment: shaders::AIRCRAFT_FRAG,
            attributes: AIRCRAFT_ATTRIBUTES,
            fragment_output: "frag_color",
        })?;
        let pbr = PbrProgram {
            atmo: AtmosphereUniforms::new(&pbr_prog),
            u_model: pbr_prog.uniform("u_model"),
            u_normal_matrix: pbr_prog.uniform("u_normal_matrix"),
            u_view_proj: pbr_prog.uniform("u_view_proj"),
            u_base_tex: pbr_prog.uniform("u_base_tex"),
            u_orm_tex: pbr_prog.uniform("u_orm_tex"),
            u_sky_cube: pbr_prog.uniform("u_sky_cube"),
            u_base_color_factor: pbr_prog.uniform("u_base_color_factor"),
            u_has_base_tex: pbr_prog.uniform("u_has_base_tex"),
            u_has_orm_tex: pbr_prog.uniform("u_has_orm_tex"),
            u_metallic_factor: pbr_prog.uniform("u_metallic_factor"),
            u_roughness_factor: pbr_prog.uniform("u_roughness_factor"),
            u_env_strength: pbr_prog.uniform("u_env_strength"),
            u_two_sided: pbr_prog.uniform("u_two_sided"),
            u_emissive_mode: pbr_prog.uniform("u_emissive_mode"),
            u_emissive_tint: pbr_prog.uniform("u_emissive_tint"),
            program: pbr_prog,
        };

        let pot_prog = gl.create_program(&ProgramDesc {
            label: "aircraft-potato",
            vertex: shaders::AIRCRAFT_POTATO_VERT,
            fragment: shaders::AIRCRAFT_POTATO_FRAG,
            attributes: AIRCRAFT_ATTRIBUTES,
            fragment_output: "frag_color",
        })?;
        let potato = PotatoProgram {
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
            program: pot_prog,
        };

        let plume_prog = gl.create_program(&ProgramDesc {
            label: "afterburner",
            vertex: shaders::AFTERBURNER_VERT,
            fragment: shaders::AFTERBURNER_FRAG,
            attributes: &[(0, "a_position"), (1, "a_uv")],
            fragment_output: "frag_color",
        })?;
        let plume_u_model = plume_prog.uniform("u_model");
        let plume_u_view_proj = plume_prog.uniform("u_view_proj");
        let plume_u_intensity = plume_prog.uniform("u_intensity");
        let plume_u_time_s = plume_prog.uniform("u_time_s");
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
            pbr,
            potato,
            plume_prog,
            plume_u_model,
            plume_u_view_proj,
            plume_u_intensity,
            plume_u_time_s,
            plume_mesh,
            shadow_prog,
            shadow_u_model,
            shadow_u_view_proj,
            shadow_u_opacity,
            shadow_quad,
            lod_memory: Vec::new(),
        })
    }

    /// Draws all external aircraft instances, Potato blob shadows, and active afterburners.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_external(
        &mut self,
        gl: &Gl,
        aircraft: &AircraftGpu,
        instances: &[AircraftInstance],
        tier: QualityTier,
        view: &SkyView,
        palette: &SkyPalette,
        ground_linear: [f32; 3],
        view_proj: Mat4,
        sky_cube: &CubeTarget,
        time_s: f32,
    ) -> Result<(), GlError> {
        if instances.is_empty() {
            return Ok(());
        }
        self.lod_memory.resize(instances.len(), 0);
        let use_potato = tier == QualityTier::Potato;
        let env_strength = match tier {
            QualityTier::Potato => 0.0,
            QualityTier::Medium => 0.45,
            QualityTier::High => 0.72,
        };

        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);

        if use_potato {
            self.potato.program.bind();
            self.potato
                .program
                .set_mat4(&self.potato.u_view_proj, &view_proj.to_cols_array());
            self.potato.program.set_i32(&self.potato.u_base_tex, 0);
            self.potato
                .program
                .set_f32(&self.potato.u_emissive_mode, 0.0);
            self.potato
                .program
                .set_vec3(&self.potato.u_emissive_tint, [0.0, 0.0, 0.0]);
            self.potato
                .atmo
                .apply(&self.potato.program, view, palette, ground_linear);
        } else {
            self.pbr.program.bind();
            self.pbr
                .program
                .set_mat4(&self.pbr.u_view_proj, &view_proj.to_cols_array());
            self.pbr.program.set_i32(&self.pbr.u_base_tex, 0);
            self.pbr.program.set_i32(&self.pbr.u_orm_tex, 1);
            self.pbr.program.set_i32(&self.pbr.u_sky_cube, 2);
            self.pbr
                .program
                .set_f32(&self.pbr.u_env_strength, env_strength);
            self.pbr.program.set_f32(&self.pbr.u_emissive_mode, 0.0);
            self.pbr
                .program
                .set_vec3(&self.pbr.u_emissive_tint, [0.0, 0.0, 0.0]);
            self.pbr
                .atmo
                .apply(&self.pbr.program, view, palette, ground_linear);
            sky_cube.bind(2)?;
        }

        for (i, inst) in instances.iter().enumerate() {
            let dist = inst.position_rel_m.length();
            let lod_idx = inst.forced_lod.unwrap_or_else(|| {
                let chosen = select_lod(dist, Some(self.lod_memory[i]));
                self.lod_memory[i] = chosen;
                chosen
            });
            let lod = &aircraft.lods[lod_idx.min(3)];
            let inst_mat = Mat4::from_rotation_translation(inst.rotation, inst.position_rel_m);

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
                draw_prim_with_material(
                    gl,
                    use_potato,
                    &self.pbr,
                    &self.potato,
                    prim,
                    model,
                    mat,
                    &aircraft.images,
                    None,
                    [0.0, 0.0, 0.0],
                    false,
                )?;
            }
        }

        // Potato-tier soft blob shadow decals under grounded / low-altitude aircraft.
        if use_potato {
            let mut started = false;
            for inst in instances {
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

        // Additive incandescent afterburner plumes (skip tiny distant LOD3 pixels).
        let mut plume_started = false;
        for (i, inst) in instances.iter().enumerate() {
            let ab = inst.anim.afterburner_plume.clamp(0.0, 1.0);
            if ab <= 0.02 {
                continue;
            }
            let lod_idx = inst.forced_lod.unwrap_or(self.lod_memory[i]);
            if use_potato && lod_idx >= 3 {
                continue;
            }
            if !plume_started {
                self.plume_prog.bind();
                self.plume_prog
                    .set_mat4(&self.plume_u_view_proj, &view_proj.to_cols_array());
                self.plume_prog.set_f32(&self.plume_u_time_s, time_s);
                gl.set_blend(BlendMode::Additive);
                gl.set_depth(DepthMode::TestOnly);
                gl.set_cull(CullMode::None);
                plume_started = true;
            }
            let inst_mat = Mat4::from_rotation_translation(inst.rotation, inst.position_rel_m);
            let r = 0.36 * (0.85 + 0.15 * ab);
            let len = 1.4 + 4.2 * ab;
            self.plume_prog.set_f32(&self.plume_u_intensity, ab);
            for &anchor in &aircraft.afterburner_anchors {
                let local = Mat4::from_scale_rotation_translation(
                    Vec3::new(r, r, len),
                    Quat::IDENTITY,
                    anchor,
                );
                let model = inst_mat * local;
                self.plume_prog
                    .set_mat4(&self.plume_u_model, &model.to_cols_array());
                gl.draw_indexed_triangles(&self.plume_mesh.vao, 0, self.plume_mesh.index_count)?;
            }
        }

        Ok(())
    }

    /// Draws the opaque 3D cockpit structure and self-lit avionics displays.
    /// Call before the sky pass so early-Z skips sky shading behind the tub.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_cockpit_opaque(
        &self,
        gl: &Gl,
        cockpit: &mut CockpitGpu,
        inst: &CockpitInstance,
        tier: QualityTier,
        view: &SkyView,
        palette: &SkyPalette,
        ground_linear: [f32; 3],
        view_proj: Mat4,
        sky_cube: &CubeTarget,
    ) -> Result<(), GlError> {
        cockpit.displays.update(&inst.hud)?;

        let use_potato = tier == QualityTier::Potato;
        let root_model = Mat4::from_rotation_translation(
            inst.rotation,
            -(inst.rotation * cockpit.eye_point_local),
        );

        if use_potato {
            self.potato.program.bind();
            self.potato
                .program
                .set_mat4(&self.potato.u_view_proj, &view_proj.to_cols_array());
            self.potato.program.set_i32(&self.potato.u_base_tex, 0);
            self.potato
                .atmo
                .apply(&self.potato.program, view, palette, ground_linear);
        } else {
            self.pbr.program.bind();
            self.pbr
                .program
                .set_mat4(&self.pbr.u_view_proj, &view_proj.to_cols_array());
            self.pbr.program.set_i32(&self.pbr.u_base_tex, 0);
            self.pbr.program.set_i32(&self.pbr.u_orm_tex, 1);
            self.pbr.program.set_i32(&self.pbr.u_sky_cube, 2);
            self.pbr.program.set_f32(&self.pbr.u_env_strength, 0.50);
            self.pbr
                .atmo
                .apply(&self.pbr.program, view, palette, ground_linear);
            sky_cube.bind(2)?;
        }

        // 1. Opaque cockpit tub, glare shield, canopy frame, ejection seat, stick, throttle, pedals.
        // Slight cool cockpit bounce fill keeps dark matte panels readable against bright sky.
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);
        for prim in &cockpit.opaque_primitives {
            let model = root_model * animated_cockpit_matrix(prim, &inst.controls);
            let mat = prim.material.and_then(|m| cockpit.materials.get(m));
            draw_prim_with_material(
                gl,
                use_potato,
                &self.pbr,
                &self.potato,
                prim,
                model,
                mat,
                &cockpit.images,
                None,
                [0.055, 0.062, 0.075],
                false,
            )?;
        }

        // 2. Self-lit glass-cockpit display quads (mfd_L, mfd_R, rwr, ded).
        // Offset 2.6 cm aft toward pilot (and +1.4 cm up on MFDs) so quads sit cleanly
        // in front of the instrument panel backing/bezel faces with zero occlusion.
        for prim in &cockpit.display_primitives {
            let dy = if matches!(prim.node_name.as_str(), "mfd_L" | "mfd_R") {
                0.014
            } else {
                0.0
            };
            let model =
                root_model * Mat4::from_translation(Vec3::new(0.0, dy, -0.026)) * prim.rest_model;
            let override_tex = cockpit.displays.texture_for_node(&prim.node_name);
            let mat = prim.material.and_then(|m| cockpit.materials.get(m));
            draw_prim_with_material(
                gl,
                use_potato,
                &self.pbr,
                &self.potato,
                prim,
                model,
                mat,
                &cockpit.images,
                override_tex,
                [1.0, 1.0, 1.0],
                true,
            )?;
        }

        Ok(())
    }

    /// Draws the translucent `hud_combiner` glass pane after the sky pass so
    /// alpha blending tints both distant terrain and sky behind the combiner.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_cockpit_glass(
        &self,
        gl: &Gl,
        cockpit: &CockpitGpu,
        inst: &CockpitInstance,
        tier: QualityTier,
        view: &SkyView,
        palette: &SkyPalette,
        ground_linear: [f32; 3],
        view_proj: Mat4,
        sky_cube: &CubeTarget,
    ) -> Result<(), GlError> {
        if cockpit.blend_primitives.is_empty() {
            return Ok(());
        }
        let use_potato = tier == QualityTier::Potato;
        let root_model = Mat4::from_rotation_translation(
            inst.rotation,
            -(inst.rotation * cockpit.eye_point_local),
        );
        if use_potato {
            self.potato.program.bind();
            self.potato
                .program
                .set_mat4(&self.potato.u_view_proj, &view_proj.to_cols_array());
            self.potato.program.set_i32(&self.potato.u_base_tex, 0);
            self.potato
                .atmo
                .apply(&self.potato.program, view, palette, ground_linear);
        } else {
            self.pbr.program.bind();
            self.pbr
                .program
                .set_mat4(&self.pbr.u_view_proj, &view_proj.to_cols_array());
            self.pbr.program.set_i32(&self.pbr.u_base_tex, 0);
            self.pbr.program.set_i32(&self.pbr.u_orm_tex, 1);
            self.pbr.program.set_i32(&self.pbr.u_sky_cube, 2);
            self.pbr.program.set_f32(&self.pbr.u_env_strength, 0.55);
            self.pbr
                .atmo
                .apply(&self.pbr.program, view, palette, ground_linear);
            sky_cube.bind(2)?;
        }
        gl.set_blend(BlendMode::Alpha);
        gl.set_depth(DepthMode::TestOnly);
        for prim in &cockpit.blend_primitives {
            let model = root_model * prim.rest_model;
            let mut glass_mat = prim
                .material
                .and_then(|m| cockpit.materials.get(m))
                .cloned();
            if let Some(m) = &mut glass_mat {
                // Keep holographic combiner glass crisp and transparent like real coated optics.
                m.base_color_factor = [0.16, 0.88, 0.42, 0.09];
            }
            draw_prim_with_material(
                gl,
                use_potato,
                &self.pbr,
                &self.potato,
                prim,
                model,
                glass_mat.as_ref(),
                &cockpit.images,
                None,
                [0.08, 0.24, 0.12],
                false,
            )?;
        }
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_prim_with_material(
    gl: &Gl,
    use_potato: bool,
    pbr: &PbrProgram,
    potato: &PotatoProgram,
    prim: &GpuPrimitive,
    model: Mat4,
    mat: Option<&MaterialData>,
    images: &[Texture2d],
    override_tex: Option<&Texture2d>,
    emissive_tint: [f32; 3],
    emissive_mode: bool,
) -> Result<(), GlError> {
    let normal_mat = Mat3::from_mat4(model).inverse().transpose();
    let double_sided = mat.is_none_or(|m| m.double_sided);
    gl.set_cull(if double_sided {
        CullMode::None
    } else {
        CullMode::Back
    });

    let base_color = mat.map_or([1.0; 4], |m| m.base_color_factor);
    let base_tex = override_tex.or_else(|| {
        mat.and_then(|m| m.base_color_tex)
            .and_then(|i| images.get(i))
    });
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
        potato.program.set_f32(
            &potato.u_emissive_mode,
            if emissive_mode { 1.0 } else { 0.0 },
        );
        potato
            .program
            .set_vec3(&potato.u_emissive_tint, emissive_tint);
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
            mat.map_or(0.1, |m| m.metallic_factor),
        );
        pbr.program.set_f32(
            &pbr.u_roughness_factor,
            mat.map_or(0.55, |m| m.roughness_factor),
        );
        pbr.program
            .set_f32(&pbr.u_two_sided, if double_sided { 1.0 } else { 0.0 });
        pbr.program
            .set_f32(&pbr.u_emissive_mode, if emissive_mode { 1.0 } else { 0.0 });
        pbr.program.set_vec3(&pbr.u_emissive_tint, emissive_tint);
    }

    gl.draw_indexed_triangles(&prim.vao, 0, prim.index_count)
}

fn build_plume_mesh(gl: &Gl) -> Result<PlumeMesh, GlError> {
    const SEGMENTS: u32 = 16;
    const RINGS: u32 = 6;
    let mut vbytes = Vec::new();
    let mut ibytes = Vec::new();
    let mut vertex_base = 0u16;

    // Two nested shells: outer translucent plasma + tighter bright core.
    for &(radius_scale, len_scale) in &[(1.0_f32, 1.0_f32), (0.58_f32, 0.72_f32)] {
        for r in 0..=RINGS {
            let t = r as f32 / RINGS as f32;
            // Subtle barrel expansion near nozzle followed by smooth taper.
            let profile = (1.0 - t * 0.76) * (1.0 + 0.16 * (t * std::f32::consts::PI).sin());
            let rad = radius_scale * profile;
            let z = -t * len_scale;
            for s in 0..=SEGMENTS {
                let u = s as f32 / SEGMENTS as f32;
                let (sn, cs) = (u * TAU).sin_cos();
                let pos = [cs * rad, sn * rad, z];
                for c in pos {
                    vbytes.extend_from_slice(&c.to_le_bytes());
                }
                vbytes.extend_from_slice(&u.to_le_bytes());
                vbytes.extend_from_slice(&t.to_le_bytes());
            }
        }
        let stride = SEGMENTS + 1;
        for r in 0..RINGS {
            for s in 0..SEGMENTS {
                let a = vertex_base + (r * stride + s) as u16;
                let b = vertex_base + ((r + 1) * stride + s) as u16;
                for idx in [a, b, a + 1, a + 1, b, b + 1] {
                    ibytes.extend_from_slice(&idx.to_le_bytes());
                }
            }
        }
        vertex_base += ((RINGS + 1) * stride) as u16;
    }

    let mut vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Static)?;
    vbo.upload(&vbytes)?;
    let mut ibo = gl.create_buffer(BufferKind::Index, BufferUsage::Static)?;
    ibo.upload(&ibytes)?;
    let vao = gl.create_vertex_array(
        &vbo,
        Some((&ibo, IndexType::U16)),
        20,
        &[
            VertexAttribute {
                location: 0,
                components: 3,
                kind: AttribKind::F32,
                offset: 0,
            },
            VertexAttribute {
                location: 1,
                components: 2,
                kind: AttribKind::F32,
                offset: 12,
            },
        ],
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
