//! glTF 2.0 `.glb` loader extracting geometry, PBR materials, attachment empties,
//! and cockpit display quads.

use std::fs;
use std::path::Path;

use glam::{Mat4, Quat, Vec3};

use crate::error::AssetError;
use crate::image_decode::decode_embedded_image;
use crate::types::{
    AircraftAssetTier, AircraftEmpties, AircraftExternalBundle, AlphaMode, DecodedImage,
    DisplayQuad, MaterialData, MeshVertex, ModelAsset, ModelNode, PrimitiveData,
};

const DISPLAY_QUAD_NAMES: &[&str] = &[
    "hud_combiner",
    "mfd_L",
    "mfd_R",
    "mfd_T",
    "mfd_C",
    "rwr",
    "ded",
    "standby_L",
    "standby_R",
];

/// Loads a single `.glb` file from disk, decoding all embedded textures.
pub fn load_glb(path: &Path) -> Result<ModelAsset, AssetError> {
    load_glb_inner(path, true)
}

/// Loads a single `.glb` file from disk, optionally skipping embedded image decoding
/// (used for `lod1..lod3` when textures are shared with `lod0`).
pub fn load_glb_without_images(path: &Path) -> Result<ModelAsset, AssetError> {
    load_glb_inner(path, false)
}

fn load_glb_inner(path: &Path, decode_images: bool) -> Result<ModelAsset, AssetError> {
    let bytes = fs::read(path).map_err(|source| AssetError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let label = path.display().to_string();
    load_glb_bytes(&bytes, &label, decode_images)
}

/// Loads an external multi-LOD bundle (`lod0`..`lod3`) from `aircraft_dir`.
///
/// Expects `<id>_<tier>_lod{0,1,2,3}.glb` directly inside `aircraft_dir`.
pub fn load_external_bundle(
    aircraft_dir: &Path,
    id: &str,
    tier: AircraftAssetTier,
) -> Result<AircraftExternalBundle, AssetError> {
    let tier_name = tier.name();
    let p0 = aircraft_dir.join(format!("{id}_{tier_name}_lod0.glb"));
    let p1 = aircraft_dir.join(format!("{id}_{tier_name}_lod1.glb"));
    let p2 = aircraft_dir.join(format!("{id}_{tier_name}_lod2.glb"));
    let p3 = aircraft_dir.join(format!("{id}_{tier_name}_lod3.glb"));

    let lod0 = load_glb_inner(&p0, true)?;
    let lod1 = load_glb_inner(&p1, false)?;
    let lod2 = load_glb_inner(&p2, false)?;
    let lod3 = load_glb_inner(&p3, false)?;

    tracing::info!(
        target: "sortie_assets",
        "loaded external bundle `{id}` ({tier_name}): tris=[{}, {}, {}, {}], images={}",
        lod0.total_triangles,
        lod1.total_triangles,
        lod2.total_triangles,
        lod3.total_triangles,
        lod0.images.len(),
    );

    Ok(AircraftExternalBundle {
        id: id.to_owned(),
        tier,
        lods: [lod0, lod1, lod2, lod3],
    })
}

/// Loads `<id>_cockpit_<tier>.glb` from `aircraft_dir`.
pub fn load_cockpit(
    aircraft_dir: &Path,
    id: &str,
    tier: AircraftAssetTier,
) -> Result<ModelAsset, AssetError> {
    let path = aircraft_dir.join(format!("{id}_cockpit_{}.glb", tier.name()));
    let asset = load_glb_inner(&path, true)?;
    tracing::info!(
        target: "sortie_assets",
        "loaded cockpit `{id}` ({}): tris={}, quads={}, images={}",
        tier.name(),
        asset.total_triangles,
        asset.display_quads.len(),
        asset.images.len(),
    );
    Ok(asset)
}

/// Loads `<id>_pilot_<tier>.glb`, the player's own body, from `aircraft_dir`.
/// `None` if the aircraft has none.
pub fn load_pilot(
    aircraft_dir: &Path,
    id: &str,
    tier: AircraftAssetTier,
) -> Result<Option<ModelAsset>, AssetError> {
    let path = aircraft_dir.join(format!("{id}_pilot_{}.glb", tier.name()));
    if !path.is_file() {
        return Ok(None);
    }
    load_glb_inner(&path, true).map(Some)
}

/// Parses a `.glb` byte slice into a [`ModelAsset`].
pub fn load_glb_bytes(
    bytes: &[u8],
    label: &str,
    decode_images: bool,
) -> Result<ModelAsset, AssetError> {
    let glb = gltf::Glb::from_slice(bytes).map_err(|source| AssetError::Gltf {
        label: label.to_owned(),
        source,
    })?;
    let bin = glb
        .bin
        .as_deref()
        .ok_or_else(|| AssetError::InvalidBuffer {
            label: label.to_owned(),
            detail: "missing GLB BIN chunk".to_owned(),
        })?;
    let doc = gltf::Gltf::from_slice(bytes).map_err(|source| AssetError::Gltf {
        label: label.to_owned(),
        source,
    })?;

    let images = if decode_images {
        parse_images(&doc, bin, label)?
    } else {
        Vec::new()
    };
    let materials = parse_materials(&doc);
    let (mut nodes, total_triangles, total_vertices) = parse_nodes(&doc, bin, label)?;

    // Link parent indices from children arrays.
    let node_count = nodes.len();
    for parent_idx in 0..node_count {
        let children = nodes[parent_idx].children.clone();
        for child in children {
            if let Some(c) = nodes.get_mut(child) {
                c.parent = Some(parent_idx);
            }
        }
    }

    let roots = doc
        .default_scene()
        .or_else(|| doc.scenes().next())
        .map(|scene| scene.nodes().map(|n| n.index()).collect::<Vec<_>>())
        .unwrap_or_else(|| {
            nodes
                .iter()
                .enumerate()
                .filter_map(|(i, n)| n.parent.is_none().then_some(i))
                .collect()
        });

    let mut asset = ModelAsset {
        label: label.to_owned(),
        images,
        materials,
        nodes,
        roots,
        empties: AircraftEmpties::default(),
        display_quads: Vec::new(),
        total_triangles,
        total_vertices,
    };
    asset.empties = extract_empties(&asset);
    asset.display_quads = extract_display_quads(&asset);
    Ok(asset)
}

fn parse_images(
    doc: &gltf::Gltf,
    bin: &[u8],
    label: &str,
) -> Result<Vec<DecodedImage>, AssetError> {
    let mut out = Vec::with_capacity(doc.images().count());
    for image in doc.images() {
        let name = image.name().unwrap_or("unnamed").to_owned();
        match image.source() {
            gltf::image::Source::View { view, mime_type } => {
                let start = view.offset();
                let end = start.checked_add(view.length()).filter(|&e| e <= bin.len());
                let Some(end) = end else {
                    return Err(AssetError::InvalidBuffer {
                        label: label.to_owned(),
                        detail: format!("image `{name}` bufferView out of bounds"),
                    });
                };
                out.push(decode_embedded_image(
                    label,
                    &name,
                    Some(mime_type),
                    &bin[start..end],
                )?);
            }
            gltf::image::Source::Uri { uri, .. } => {
                return Err(AssetError::UnsupportedImageFormat {
                    label: label.to_owned(),
                    image: name,
                    mime_type: format!("external URI `{uri}`"),
                });
            }
        }
    }
    Ok(out)
}

fn parse_materials(doc: &gltf::Gltf) -> Vec<MaterialData> {
    doc.materials()
        .map(|mat| {
            let pbr = mat.pbr_metallic_roughness();
            let alpha_mode = match mat.alpha_mode() {
                gltf::material::AlphaMode::Opaque => AlphaMode::Opaque,
                gltf::material::AlphaMode::Mask => {
                    AlphaMode::Mask(mat.alpha_cutoff().unwrap_or(0.5))
                }
                gltf::material::AlphaMode::Blend => AlphaMode::Blend,
            };
            MaterialData {
                name: mat.name().unwrap_or("unnamed").to_owned(),
                base_color_factor: pbr.base_color_factor(),
                base_color_tex: pbr
                    .base_color_texture()
                    .map(|t| t.texture().source().index()),
                orm_tex: pbr
                    .metallic_roughness_texture()
                    .map(|t| t.texture().source().index()),
                normal_tex: mat.normal_texture().map(|t| t.texture().source().index()),
                metallic_factor: pbr.metallic_factor(),
                roughness_factor: pbr.roughness_factor(),
                alpha_mode,
                double_sided: mat.double_sided(),
            }
        })
        .collect()
}

fn parse_nodes(
    doc: &gltf::Gltf,
    bin: &[u8],
    label: &str,
) -> Result<(Vec<ModelNode>, usize, usize), AssetError> {
    let mut nodes = Vec::with_capacity(doc.nodes().count());
    let mut total_triangles = 0usize;
    let mut total_vertices = 0usize;

    for node in doc.nodes() {
        let (t, r, s) = node.transform().decomposed();
        let children = node.children().map(|c| c.index()).collect();
        let mut primitives = Vec::new();
        if let Some(mesh) = node.mesh() {
            for prim in mesh.primitives() {
                let reader = prim.reader(|buffer| match buffer.source() {
                    gltf::buffer::Source::Bin => Some(bin),
                    gltf::buffer::Source::Uri(_) => None,
                });
                let positions: Vec<[f32; 3]> = reader
                    .read_positions()
                    .ok_or_else(|| AssetError::InvalidPrimitive {
                        label: label.to_owned(),
                        detail: format!(
                            "node `{}` missing POSITION accessor",
                            node.name().unwrap_or("unnamed")
                        ),
                    })?
                    .collect();
                let normals: Vec<[f32; 3]> = reader
                    .read_normals()
                    .map(|iter| iter.collect())
                    .unwrap_or_else(|| vec![[0.0, 1.0, 0.0]; positions.len()]);
                let uvs: Vec<[f32; 2]> = reader
                    .read_tex_coords(0)
                    .map(|tc| tc.into_f32().collect())
                    .unwrap_or_else(|| vec![[0.0, 0.0]; positions.len()]);

                if normals.len() != positions.len() || uvs.len() != positions.len() {
                    return Err(AssetError::InvalidPrimitive {
                        label: label.to_owned(),
                        detail: format!(
                            "node `{}` attribute length mismatch (pos={}, norm={}, uv={})",
                            node.name().unwrap_or("unnamed"),
                            positions.len(),
                            normals.len(),
                            uvs.len()
                        ),
                    });
                }

                let vertices: Vec<MeshVertex> = positions
                    .into_iter()
                    .zip(normals)
                    .zip(uvs)
                    .map(|((p, n), uv)| MeshVertex::new(p, n, uv))
                    .collect();

                let indices: Vec<u32> = match reader.read_indices() {
                    Some(ind) => ind.into_u32().collect(),
                    None => (0..vertices.len() as u32).collect(),
                };
                if !indices.len().is_multiple_of(3) {
                    return Err(AssetError::InvalidPrimitive {
                        label: label.to_owned(),
                        detail: format!(
                            "node `{}` index count {} not divisible by 3",
                            node.name().unwrap_or("unnamed"),
                            indices.len()
                        ),
                    });
                }
                for &idx in &indices {
                    if idx as usize >= vertices.len() {
                        return Err(AssetError::InvalidPrimitive {
                            label: label.to_owned(),
                            detail: format!(
                                "node `{}` index {idx} out of bounds ({})",
                                node.name().unwrap_or("unnamed"),
                                vertices.len()
                            ),
                        });
                    }
                }

                total_vertices += vertices.len();
                total_triangles += indices.len() / 3;
                primitives.push(PrimitiveData {
                    material: prim.material().index(),
                    vertices,
                    indices,
                });
            }
        }

        nodes.push(ModelNode {
            name: node.name().unwrap_or("unnamed").to_owned(),
            parent: None,
            children,
            local_translation: Vec3::from_array(t),
            local_rotation: Quat::from_xyzw(r[0], r[1], r[2], r[3]).normalize(),
            local_scale: Vec3::from_array(s),
            primitives,
        });
    }

    Ok((nodes, total_triangles, total_vertices))
}

fn extract_empties(asset: &ModelAsset) -> AircraftEmpties {
    let mut e = AircraftEmpties::default();
    for (idx, node) in asset.nodes.iter().enumerate() {
        let world = asset.rest_world_matrix(idx);
        let pos = world.transform_point3(Vec3::ZERO);
        let name = node.name.as_str();
        if name == "cg" {
            e.cg = pos;
        } else if name == "eye_point_cockpit" {
            e.eye_point_cockpit = pos;
        } else if name.starts_with("nozzle_center_") {
            e.nozzle_centers.push((name.to_owned(), pos));
        } else if name.starts_with("afterburner_plume") {
            e.afterburner_plumes.push((name.to_owned(), pos));
        } else if name == "contrail_L" {
            e.contrail_l = Some(pos);
        } else if name == "contrail_R" {
            e.contrail_r = Some(pos);
        } else if name.starts_with("gun_muzzle_") {
            e.gun_muzzles.push((name.to_owned(), pos));
        } else if name.starts_with("hardpoint_") {
            e.hardpoints.push((name.to_owned(), pos));
        } else if name.starts_with("wheel_contact_") {
            e.wheel_contacts.push((name.to_owned(), pos));
        } else if name.starts_with("nav_light_") {
            e.nav_lights.push((name.to_owned(), pos));
        } else if name == "landing_light" {
            e.landing_light = Some(pos);
        } else if name == "countermeasure_dispenser" {
            e.countermeasure_dispenser = Some(pos);
        } else if name.starts_with("damage_smoke_") {
            e.damage_smokes.push((name.to_owned(), pos));
        }
    }
    e.nozzle_centers.sort_by(|a, b| a.0.cmp(&b.0));
    e.afterburner_plumes.sort_by(|a, b| a.0.cmp(&b.0));
    e.gun_muzzles.sort_by(|a, b| a.0.cmp(&b.0));
    e.hardpoints.sort_by(|a, b| a.0.cmp(&b.0));
    e.wheel_contacts.sort_by(|a, b| a.0.cmp(&b.0));
    e.nav_lights.sort_by(|a, b| a.0.cmp(&b.0));
    e.damage_smokes.sort_by(|a, b| a.0.cmp(&b.0));
    e
}

fn extract_display_quads(asset: &ModelAsset) -> Vec<DisplayQuad> {
    let mut quads = Vec::new();
    for &name in DISPLAY_QUAD_NAMES {
        let Some(idx) = asset.find_node(name) else {
            continue;
        };
        let node = &asset.nodes[idx];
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
            continue;
        }
        let mat: Mat4 = asset.rest_world_matrix(idx);
        let center_local = 0.5 * (mn + mx);
        let center = mat.transform_point3(center_local);
        let normal = mat.transform_vector3(Vec3::NEG_Z).normalize_or_zero();
        quads.push(DisplayQuad {
            name: name.to_owned(),
            node_index: idx,
            cockpit_from_quad: mat,
            center,
            width_m: (mx.x - mn.x).max(0.0),
            height_m: (mx.y - mn.y).max(0.0),
            normal,
        });
    }
    quads
}
