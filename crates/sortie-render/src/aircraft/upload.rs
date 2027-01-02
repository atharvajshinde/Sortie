//! A jet's model on the GPU: its meshes, levels of detail, rig and paint.

use glam::{Mat3, Mat4, Quat, Vec2, Vec3};
use sortie_assets::{AircraftExternalBundle, MaterialData, MeshVertex, ModelAsset};
use sortie_gl::{
    AttribKind, Buffer, BufferKind, BufferUsage, Filter, Gl, GlError, IndexType, Texture2d,
    TextureDesc, TextureFormat, VertexArray, VertexAttribute, Wrap,
};
use std::collections::HashMap;

use super::{
    AircraftAnim, AircraftInstance, FIXED_EXIT_M, MOVING_EXIT_M, UNBENT, plume_size_m, side_of,
};
use crate::atmosphere::QualityTier;
use crate::flex::FlexShape;
use crate::jet_lights::JetLights;
use crate::livery::LiveryGpu;
use crate::near_lamps::Reheat;
use crate::rig::{Rig, Skinned};
use crate::stores::{StorePart, StoresGpu};
use crate::torn::TornGpu;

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
pub(super) struct LodGpu {
    pub(super) primitives: Vec<GpuPrimitive>,
    /// Merged static nodes (`lod2`/`lod3`) already live in root space (no animation overhead).
    pub(super) static_batched: bool,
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
pub(super) struct RigGpu {
    pub(super) rig: Rig,
    torn: TornGpu,
    lods: Vec<[Option<RigMesh>; 2]>,
}

impl RigGpu {
    pub(super) fn mesh(&self, lod: usize, glass: bool) -> Option<&RigMesh> {
        self.lods[lod.min(3)][usize::from(glass)].as_ref()
    }
}

/// External aircraft model bundle uploaded once and shared across all instances.
#[derive(Debug)]
pub struct AircraftGpu {
    pub id: String,
    pub tier: QualityTier,
    pub(super) images: Vec<Texture2d>,
    /// Other paints; `AircraftInstance::livery` counts them from 1.
    liveries: Vec<LiveryGpu>,
    pub(super) materials: Vec<MaterialData>,
    pub(super) lods: [LodGpu; 4],
    pub(super) rig: Option<RigGpu>,
    pub(crate) stores: Option<StoresGpu>,
    pub(super) afterburner_anchors: Vec<Vec3>,
    /// Half the width and height of square nozzles, metres.
    pub(super) flat_nozzle_m: Option<Vec2>,
    /// Radius of a nozzle's exit when it is narrow and when it is wide,
    /// metres.
    pub(super) nozzle_exit_m: [f32; 2],
    /// Pivots of round nozzles that swing every way, port first.
    nozzle_pivots: Option<[Vec3; 2]>,
    /// Lamps read from the model's empties.
    pub(crate) lights: JetLights,
    /// Which parts bend under load; models without hinges do not.
    flex: Option<FlexShape>,
    /// Bounding box `(center, half_extents)` in jet axes used for motion blur.
    motion_box: (Vec3, Vec3),
}

impl AircraftGpu {
    /// Bounding box `(center, half_extents)` in jet axes used for motion blur.
    pub(crate) fn motion_box(&self) -> (Vec3, Vec3) {
        self.motion_box
    }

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

    /// Where the eyes of a finer pilot go, in the axes of the jet, if the
    /// model can leave out its own.
    pub(crate) fn free_seat(&self) -> Option<Vec3> {
        self.rig.as_ref()?.rig.free_seat()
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
    pub(super) fn nearest_m(&self, inst: &AircraftInstance) -> f32 {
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
            motion_box: compute_motion_box(&bundle.lods[0]),
        })
    }

    /// Direction and start of the flame whose nozzle rests at `anchor`.
    pub(super) fn flame_at(&self, anim: &AircraftAnim, anchor: Vec3) -> (Quat, Vec3) {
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

    pub(super) fn paint(&self, inst: &AircraftInstance) -> Paint<'_> {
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
pub(super) struct Paint<'a> {
    pub(super) images: &'a [Texture2d],
    /// Replaces the material's own colour picture and roughness.
    pub(super) livery: Option<&'a LiveryGpu>,
    /// Share of its colour that soot leaves.
    pub(super) light: f32,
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
pub(super) fn animated_external_matrix(prim: &GpuPrimitive, anim: &AircraftAnim) -> Option<Mat4> {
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
        "canopy" if anim.ejected => {
            let (shift, turn) = anim.canopy_off?;
            return Some(Mat4::from_rotation_translation(turn, shift) * prim.rest_model);
        }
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

/// Computes a padded bounding box `(center, half_extents)` in model root space
/// for per-aircraft motion blur. The bottom floor sits slightly above the
/// landing gear contact points so flat runway pavement beneath a parked jet is
/// excluded from the aircraft's velocity mask.
pub(super) fn compute_motion_box(model: &ModelAsset) -> (Vec3, Vec3) {
    let mut mn = Vec3::splat(f32::INFINITY);
    let mut mx = Vec3::splat(f32::NEG_INFINITY);
    for (idx, node) in model.nodes.iter().enumerate() {
        if node.primitives.is_empty() {
            continue;
        }
        let m = model.rest_world_matrix(idx);
        for prim in &node.primitives {
            for v in &prim.vertices {
                let p = m.transform_point3(Vec3::from_array(v.position));
                mn = mn.min(p);
                mx = mx.max(p);
            }
        }
    }
    if !mn.x.is_finite() {
        return crate::motion::DEFAULT_JET_BOX;
    }
    mn.x -= 1.0;
    mx.x += 1.0;
    mn.z -= 1.0;
    mx.z += 1.0;
    mx.y += 0.8;
    if let Some(wheel_y) = model
        .empties
        .wheel_contacts
        .iter()
        .map(|(_, p)| p.y)
        .reduce(f32::min)
    {
        let floor = wheel_y + 0.15;
        if floor < mx.y - 0.5 {
            mn.y = mn.y.max(floor);
        }
    } else {
        mn.y -= 0.25;
    }
    (0.5 * (mn + mx), 0.5 * (mx - mn))
}
