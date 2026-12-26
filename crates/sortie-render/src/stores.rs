//! External stores bolted onto a hinged aircraft (`docs/weapons-plan.md`).
//!
//! Each loadout is one mesh with one bone per part, drawn with the aircraft's
//! matrix-palette programs: one more draw call per jet, whatever it carries.
//! A part that has left is scaled to nothing by its bone.

use std::collections::HashMap;

use glam::{Mat3, Mat4, Vec3};
use sortie_assets::{MaterialData, MeshVertex, ModelAsset};
use sortie_core::stores::StoreKind;
use sortie_gl::{Gl, GlError, Texture2d};

use crate::aircraft::{AircraftAnim, RigMesh, upload_model_images, upload_rig_mesh};
use crate::rig::{MAX_BONES, Skinned};

/// Detail levels in the stores model; farther jets show no stores.
const LODS: usize = 3;

/// Slot of the refuelling probe, which [`AircraftAnim::probe`] moves
/// (`sortie_sim::stores::PROBE_SLOT`).
pub const PROBE_SLOT: u8 = 31;

/// One part of a loadout.
#[derive(Debug, Clone, PartialEq)]
pub struct StorePart {
    /// Node name in the stores model, without `_lod<n>`.
    pub model: String,
    /// Origin in the aircraft model's axes, metres.
    pub position_m: Vec3,
    /// Bit of [`AircraftAnim::stores_gone`] that hides it; `None` never does.
    pub slot: Option<u8>,
}

#[derive(Debug)]
struct Loadout {
    slots: Vec<(Option<u8>, Vec3)>,
    lods: Vec<Option<RigMesh>>,
}

/// Mesh, bone rows and material of the stores a jet still carries.
pub(crate) type Visible<'a> = (&'a RigMesh, Vec<[f32; 4]>, Option<&'a MaterialData>);

/// Uploaded loadouts, shared by every jet of the type.
#[derive(Debug)]
pub(crate) struct StoresGpu {
    pub(crate) images: Vec<Texture2d>,
    materials: Vec<MaterialData>,
    loadouts: Vec<Loadout>,
    /// One of each kind on its own, for those that fall.
    single: [[Option<RigMesh>; LODS]; StoreKind::ALL.len()],
}

impl StoresGpu {
    pub(crate) fn upload(
        gl: &Gl,
        model: &ModelAsset,
        loadouts: &[Vec<StorePart>],
        anisotropy: f32,
    ) -> Result<Self, GlError> {
        let mut out = Vec::with_capacity(loadouts.len());
        for parts in loadouts {
            let mut lods = Vec::with_capacity(LODS);
            for lod in 0..LODS {
                lods.push(upload_rig_mesh(gl, &assemble(model, parts, lod))?);
            }
            out.push(Loadout {
                slots: parts.iter().map(|p| (p.slot, p.position_m)).collect(),
                lods,
            });
        }
        let mut single = [const { [const { None }; LODS] }; StoreKind::ALL.len()];
        for (kind, lods) in StoreKind::ALL.into_iter().zip(&mut single) {
            let one = [StorePart {
                model: kind.part().to_owned(),
                position_m: Vec3::ZERO,
                slot: None,
            }];
            for (lod, mesh) in lods.iter_mut().enumerate() {
                *mesh = upload_rig_mesh(gl, &assemble(model, &one, lod))?;
            }
        }
        Ok(Self {
            single,
            images: upload_model_images(gl, model, anisotropy)?,
            materials: model.materials.clone(),
            loadouts: out,
        })
    }

    /// Something that falls, `distance_m` from the camera.
    pub(crate) fn falling(&self, kind: StoreKind, distance_m: f32) -> Option<Visible<'_>> {
        let lod = match distance_m {
            d if d < 25.0 => 0,
            d if d < 90.0 => 1,
            _ => 2,
        };
        let mesh = self.single[kind as usize][lod].as_ref()?;
        let mat = mesh.material.and_then(|m| self.materials.get(m));
        Some((mesh, bone_rows(&[(None, Vec3::ZERO)], 0, 0.0), mat))
    }

    /// What `anim` carries at detail level `lod`, if anything.
    pub(crate) fn visible(&self, anim: &AircraftAnim, lod: usize) -> Option<Visible<'_>> {
        let l = self
            .loadouts
            .get(usize::from(anim.loadout).checked_sub(1)?)?;
        if anim.probe <= 0.0 && l.slots.iter().all(|s| s.0 == Some(PROBE_SLOT)) {
            return None;
        }
        let mesh = l.lods.get(lod)?.as_ref()?;
        let rows = bone_rows(&l.slots, anim.stores_gone, anim.probe);
        let mat = mesh.material.and_then(|m| self.materials.get(m));
        Some((mesh, rows, mat))
    }
}

/// Rows of one bone per part: identity, or all zero once it has left. The
/// refuelling probe grows out of its hinge, `probe` of its length.
fn bone_rows(slots: &[(Option<u8>, Vec3)], gone: u32, probe: f32) -> Vec<[f32; 4]> {
    let mut rows = Vec::with_capacity(slots.len() * 3);
    for &(slot, hinge) in slots {
        let (k, at) = if slot == Some(PROBE_SLOT) {
            (probe, hinge * (1.0 - probe))
        } else {
            let left = slot.is_some_and(|s| gone & (1u32 << (s & 31)) != 0);
            (if left { 0.0 } else { 1.0 }, Vec3::ZERO)
        };
        rows.extend([
            [k, 0.0, 0.0, at.x],
            [0.0, k, 0.0, at.y],
            [0.0, 0.0, k, at.z],
        ]);
    }
    rows
}

/// Merges the parts of a loadout, each bound to its own bone.
fn assemble(model: &ModelAsset, parts: &[StorePart], lod: usize) -> Skinned {
    let mut out = Skinned {
        vertices: Vec::new(),
        indices: Vec::new(),
        material: None,
    };
    let mut nodes: HashMap<&str, usize> = HashMap::new();
    for (i, n) in model.nodes.iter().enumerate() {
        nodes.insert(n.name.as_str(), i);
    }
    for (bone, part) in parts.iter().enumerate().take(MAX_BONES) {
        let name = format!("{}_lod{lod}", part.model);
        let Some(&node) = nodes.get(name.as_str()) else {
            tracing::error!("stores model has no part `{name}`");
            continue;
        };
        let to_root = Mat4::from_translation(part.position_m) * model.rest_world_matrix(node);
        let turn = Mat3::from_mat4(to_root).inverse().transpose();
        for prim in &model.nodes[node].primitives {
            let base = out.vertices.len() as u32;
            out.material = out.material.or(prim.material);
            for v in &prim.vertices {
                let p = to_root.transform_point3(Vec3::from_array(v.position));
                let n = turn * Vec3::from_array(v.normal.map(|c| f32::from(c) / 127.0));
                let v = MeshVertex::new(p.to_array(), n.normalize_or_zero().to_array(), v.uv);
                out.vertices.push((v, bone as u8));
            }
            out.indices.extend(prim.indices.iter().map(|&i| base + i));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use sortie_assets::load_glb;

    use super::*;

    fn data(path: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../data")
            .join(path)
    }

    fn part(model: &str, position_m: Vec3, slot: Option<u8>) -> StorePart {
        StorePart {
            model: model.to_owned(),
            position_m,
            slot,
        }
    }

    #[test]
    fn parts_land_on_their_stations_with_their_own_bones() {
        for tier in ["high", "potato"] {
            let model = load_glb(&data(&format!("stores/stores_{tier}.glb"))).expect("model");
            let at = [Vec3::new(3.25, -0.5, -0.8), Vec3::new(-3.25, -0.5, -0.8)];
            let parts = [part("aim9m", at[0], Some(2)), part("mk82", at[1], Some(3))];
            let mut last = usize::MAX;
            for lod in 0..LODS {
                let mesh = assemble(&model, &parts, lod);
                for (bone, centre) in at.iter().enumerate() {
                    let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
                    for (v, b) in &mesh.vertices {
                        if usize::from(*b) == bone {
                            lo = lo.min(Vec3::from_array(v.position));
                            hi = hi.max(Vec3::from_array(v.position));
                        }
                    }
                    let off = (0.5 * (lo + hi) - *centre).length();
                    assert!(off < 0.05, "{tier} lod{lod} part {bone} is {off} m off");
                }
                assert!(mesh.indices.len() < last, "each LOD is lighter");
                last = mesh.indices.len();
            }
        }
    }

    #[test]
    fn only_the_part_that_left_disappears() {
        let rows = bone_rows(&[None, Some(2), Some(3)].map(|s| (s, Vec3::X)), 0b0100, 0.0);
        let shown: Vec<bool> = rows.chunks(3).map(|r| r[0][0] > 0.5).collect();
        assert_eq!(shown, [true, false, true]);
    }
}
