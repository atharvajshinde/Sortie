//! `sortie-tools bake`: aggressive glTF 2.0 `.glb` mesh optimization and
//! multi-LOD baking powered by `meshopt`.
//!
//! Pipeline per primitive:
//!   1. Extract `POSITION`, `NORMAL`, `TEXCOORD_0` (stripping all unused attributes).
//!   2. Deduplicate identical vertices (`meshopt::generate_vertex_remap`).
//!   3. For each requested LOD target (LOD0 ~25–40k, LOD1 ~8k, LOD2 ~2k, LOD3 ~400),
//!      simplify preserving silhouette & borders (`meshopt::simplify_decoder`, with
//!      clean fallback to `meshopt::simplify_sloppy_decoder` on distant LOD3).
//!   4. Run the full 3-stage `meshopt` GPU optimization pipeline:
//!      - Vertex cache (`optimize_vertex_cache_in_place`, FIFO/Forsyth ACMR)
//!      - Overdraw (`optimize_overdraw_in_place_decoder`, threshold 1.05)
//!      - Vertex fetch (`optimize_vertex_fetch`, sequential buffer locality)
//!   5. Repack a minimal, spec-compliant glTF 2.0 `.glb` preserving all nodes,
//!      pivots, empties, materials, textures and embedded images, using 16-bit
//!      indices whenever `vertex_count <= 65_535`, plus a deterministic content
//!      hash and `manifest.ron`. LOD1 to LOD3 carry no pictures, because the
//!      game shares LOD0's with them ([`crate::pictures`]).

use std::fs;
use std::path::{Path, PathBuf};

use meshopt::{DecodePosition, SimplifyOptions};
use serde::Serialize;
use serde_json::{Map, Value, json};
use thiserror::Error;

use crate::args::{BakeArgs, BakeTier};
use crate::pictures;

const GLB_MAGIC: u32 = 0x4654_6C67;
const GLB_VERSION: u32 = 2;
const CHUNK_JSON: u32 = 0x4E4F_534A;
const CHUNK_BIN: u32 = 0x004E_4942;

const ARRAY_BUFFER: u32 = 34962;
const ELEMENT_ARRAY_BUFFER: u32 = 34963;
const COMP_U16: u32 = 5123;
const COMP_U32: u32 = 5125;
const COMP_F32: u32 = 5126;

/// Errors emitted while reading, optimizing, or writing `.glb` assets.
#[derive(Debug, Error)]
pub enum BakeError {
    #[error("I/O error on {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse glTF `{path}`: {source}")]
    Gltf {
        path: PathBuf,
        #[source]
        source: gltf::Error,
    },
    #[error("invalid GLB structure in `{path}`: {message}")]
    InvalidGlb { path: PathBuf, message: String },
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("RON serialization error: {0}")]
    Ron(#[from] ron::Error),
}

/// Packed runtime vertex stream (`POSITION` + `NORMAL` + `TEXCOORD_0`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct BakeVertex {
    pos: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
}

impl DecodePosition for BakeVertex {
    fn decode_position(&self) -> [f32; 3] {
        self.pos
    }
}

/// Extracted geometry for one glTF mesh primitive.
#[derive(Debug, Clone)]
struct SourcePrimitive {
    material: Option<usize>,
    vertices: Vec<BakeVertex>,
    indices: Vec<u32>,
    /// Triangles wanted at LOD0..LOD3, from the mesh's `lod_tris` extra;
    /// zero leaves the primitive out. Without it all share one ratio.
    lod_tris: Option<[usize; 4]>,
}

/// Per-primitive triangle targets a model may carry in its mesh extras.
#[derive(Debug, Default, serde::Deserialize)]
struct MeshExtras {
    #[serde(default)]
    lod_tris: Vec<[usize; 4]>,
}

/// Extracted geometry for one glTF mesh (collection of primitives).
#[derive(Debug, Clone)]
struct SourceMesh {
    name: Option<String>,
    primitives: Vec<SourcePrimitive>,
}

/// Summary metrics for one baked `.glb` output.
#[derive(Debug, Clone, Serialize)]
pub struct LodBakeReport {
    pub lod: String,
    pub file: String,
    pub triangles: usize,
    pub vertices: usize,
    pub acmr_before: f32,
    pub acmr_after: f32,
    pub overdraw_after: f32,
    pub fetch_ratio_after: f32,
    pub file_bytes: usize,
    pub content_hash: String,
}

/// Written to `<out_dir>/<id>_<tier>_manifest.ron` alongside baked `.glb` files.
#[derive(Debug, Clone, Serialize)]
pub struct AssetBakeManifest {
    pub id: String,
    pub tier: String,
    pub cockpit: bool,
    pub source_file: String,
    pub lods: Vec<LodBakeReport>,
}

/// Runs `sortie-tools bake`.
pub fn run(args: &BakeArgs) -> Result<AssetBakeManifest, BakeError> {
    let raw = fs::read(&args.input).map_err(|source| BakeError::Io {
        path: args.input.clone(),
        source,
    })?;
    let (raw_json, src_bin) = split_glb(&raw, &args.input)?;
    let doc = gltf::Gltf::from_slice(&raw).map_err(|source| BakeError::Gltf {
        path: args.input.clone(),
        source,
    })?;

    let source_meshes = extract_meshes(&doc, src_bin)?;
    let total_src_tris: usize = source_meshes
        .iter()
        .flat_map(|m| &m.primitives)
        .map(|p| p.indices.len() / 3)
        .sum();
    if total_src_tris == 0 {
        return Err(BakeError::InvalidGlb {
            path: args.input.clone(),
            message: "source GLB contains zero triangles".to_owned(),
        });
    }

    fs::create_dir_all(&args.out_dir).map_err(|source| BakeError::Io {
        path: args.out_dir.clone(),
        source,
    })?;

    let tier_name = match args.tier {
        BakeTier::High => "high",
        BakeTier::Potato => "potato",
    };

    let lod_plan: Vec<(&str, usize, bool)> = if args.cockpit {
        vec![("cockpit", args.lod_targets[0], false)]
    } else {
        vec![
            ("lod0", args.lod_targets[0], false),
            ("lod1", args.lod_targets[1], false),
            ("lod2", args.lod_targets[2], true),
            ("lod3", args.lod_targets[3], true),
        ]
    };

    let mut reports = Vec::with_capacity(lod_plan.len());
    for (lod, (lod_name, target_tris, allow_sloppy)) in lod_plan.into_iter().enumerate() {
        let made = match lod {
            1.. => ready_made_lod(&args.input, lod, &source_meshes)?,
            _ => None,
        };
        let (opt_meshes, stats) = optimize_meshes_for_lod(
            made.as_deref().unwrap_or(&source_meshes),
            total_src_tris,
            target_tris,
            allow_sloppy,
            lod,
        );
        let file_name = if args.cockpit {
            format!("{}_cockpit_{tier_name}.glb", args.id)
        } else {
            format!("{}_{tier_name}_{lod_name}.glb", args.id)
        };
        let out_path = args.out_dir.join(&file_name);
        let (mut glb_bytes, mut content_hash) = build_glb(&raw_json, src_bin, &opt_meshes)?;
        // The game shares LOD0's pictures with the far models.
        if lod > 0 {
            (glb_bytes, content_hash) = pictures::without_pictures(&glb_bytes, &out_path)?;
        }
        fs::write(&out_path, &glb_bytes).map_err(|source| BakeError::Io {
            path: out_path.clone(),
            source,
        })?;

        tracing::info!(
            "baked {} -> {} | tris={} verts={} | ACMR {:.3}->{:.3} overdraw {:.2} fetch {:.2} | {} KB | hash {}",
            lod_name,
            out_path.display(),
            stats.triangles,
            stats.vertices,
            stats.acmr_before,
            stats.acmr_after,
            stats.overdraw_after,
            stats.fetch_ratio_after,
            glb_bytes.len() / 1024,
            content_hash,
        );

        reports.push(LodBakeReport {
            lod: lod_name.to_owned(),
            file: file_name,
            triangles: stats.triangles,
            vertices: stats.vertices,
            acmr_before: round3(stats.acmr_before),
            acmr_after: round3(stats.acmr_after),
            overdraw_after: round3(stats.overdraw_after),
            fetch_ratio_after: round3(stats.fetch_ratio_after),
            file_bytes: glb_bytes.len(),
            content_hash,
        });
    }

    let manifest = AssetBakeManifest {
        id: args.id.clone(),
        tier: tier_name.to_owned(),
        cockpit: args.cockpit,
        source_file: (args.input.file_name().unwrap_or_default())
            .to_string_lossy()
            .into_owned(),
        lods: reports,
    };
    let manifest_name = if args.cockpit {
        format!("{}_cockpit_{tier_name}_manifest.ron", args.id)
    } else {
        format!("{}_{tier_name}_manifest.ron", args.id)
    };
    let manifest_path = args.out_dir.join(manifest_name);
    let ron_text = ron::ser::to_string_pretty(&manifest, ron::ser::PrettyConfig::default())?;
    fs::write(&manifest_path, ron_text).map_err(|source| BakeError::Io {
        path: manifest_path,
        source,
    })?;
    Ok(manifest)
}

fn round3(v: f32) -> f32 {
    (v * 1000.0).round() / 1000.0
}

/// Splits a binary `.glb` into its parsed JSON root and raw BIN payload slice.
pub fn split_glb<'a>(raw: &'a [u8], path: &Path) -> Result<(Value, &'a [u8]), BakeError> {
    if raw.len() < 20 {
        return Err(BakeError::InvalidGlb {
            path: path.to_path_buf(),
            message: "file shorter than 20-byte GLB header".to_owned(),
        });
    }
    let magic = read_u32_le(raw, 0);
    let version = read_u32_le(raw, 4);
    if magic != GLB_MAGIC || version != GLB_VERSION {
        return Err(BakeError::InvalidGlb {
            path: path.to_path_buf(),
            message: format!("invalid GLB magic/version ({magic:#x}, v{version})"),
        });
    }
    let json_len = read_u32_le(raw, 12) as usize;
    let json_type = read_u32_le(raw, 16);
    if json_type != CHUNK_JSON || 20 + json_len > raw.len() {
        return Err(BakeError::InvalidGlb {
            path: path.to_path_buf(),
            message: "corrupt or missing JSON chunk".to_owned(),
        });
    }
    let json_val: Value = serde_json::from_slice(&raw[20..20 + json_len])?;

    let bin_start = 20 + json_len;
    let bin_slice = if bin_start + 8 <= raw.len() {
        let bin_len = read_u32_le(raw, bin_start) as usize;
        let bin_type = read_u32_le(raw, bin_start + 4);
        if bin_type == CHUNK_BIN && bin_start + 8 + bin_len <= raw.len() {
            &raw[bin_start + 8..bin_start + 8 + bin_len]
        } else {
            &[]
        }
    } else {
        &[]
    };
    Ok((json_val, bin_slice))
}

fn read_u32_le(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn extract_meshes(doc: &gltf::Gltf, bin: &[u8]) -> Result<Vec<SourceMesh>, BakeError> {
    let mut out = Vec::new();
    for mesh in doc.meshes() {
        let mut prims = Vec::new();
        let extras: MeshExtras = match mesh.extras() {
            Some(raw) => serde_json::from_str(raw.get())?,
            None => MeshExtras::default(),
        };
        for prim in mesh.primitives() {
            if prim.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let reader = prim.reader(|buf| match buf.source() {
                gltf::buffer::Source::Bin => Some(bin),
                gltf::buffer::Source::Uri(_) => None,
            });
            let Some(pos_iter) = reader.read_positions() else {
                continue;
            };
            let positions: Vec<[f32; 3]> = pos_iter.collect();
            let normals: Vec<[f32; 3]> = reader
                .read_normals()
                .map(|it| it.collect())
                .unwrap_or_else(|| vec![[0.0, 1.0, 0.0]; positions.len()]);
            let uvs: Vec<[f32; 2]> = reader
                .read_tex_coords(0)
                .map(|tc| tc.into_f32().collect())
                .unwrap_or_else(|| vec![[0.0, 0.0]; positions.len()]);

            let raw_verts: Vec<BakeVertex> = positions
                .iter()
                .enumerate()
                .map(|(i, &pos)| BakeVertex {
                    pos,
                    normal: normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]),
                    uv: uvs.get(i).copied().unwrap_or([0.0, 0.0]),
                })
                .collect();

            let raw_indices: Vec<u32> = match reader.read_indices() {
                Some(it) => it.into_u32().collect(),
                None => (0..raw_verts.len() as u32).collect(),
            };
            if raw_indices.len() < 3 {
                continue;
            }

            // Deduplicate identical (pos, normal, uv) vertices via meshopt remap.
            let (unique_count, remap) =
                meshopt::generate_vertex_remap(&raw_verts, Some(&raw_indices));
            let dedup_indices =
                meshopt::remap_index_buffer(Some(&raw_indices), unique_count, &remap);
            let dedup_verts = meshopt::remap_vertex_buffer(&raw_verts, unique_count, &remap);

            prims.push(SourcePrimitive {
                material: prim.material().index(),
                vertices: dedup_verts,
                indices: dedup_indices,
                lod_tris: extras.lod_tris.get(prim.index()).copied(),
            });
        }
        out.push(SourceMesh {
            name: mesh.name().map(str::to_owned),
            primitives: prims,
        });
    }
    Ok(out)
}

#[derive(Debug, Default)]
struct LodStats {
    triangles: usize,
    vertices: usize,
    acmr_before: f32,
    acmr_after: f32,
    overdraw_after: f32,
    fetch_ratio_after: f32,
}

/// Meshes of `<input>_lod<n>.glb` beside `input`, if a model script has made
/// that LOD itself. They are matched to LOD0's meshes by name, and a part left
/// out at this distance stays empty, so every LOD keeps LOD0's node table.
fn ready_made_lod(
    input: &Path,
    lod: usize,
    lod0: &[SourceMesh],
) -> Result<Option<Vec<SourceMesh>>, BakeError> {
    let stem = input.file_stem().unwrap_or_default().to_string_lossy();
    let path = input.with_file_name(format!("{stem}_lod{lod}.glb"));
    if !path.exists() {
        return Ok(None);
    }
    let raw = fs::read(&path).map_err(|source| BakeError::Io {
        path: path.clone(),
        source,
    })?;
    let (_, bin) = split_glb(&raw, &path)?;
    let doc = gltf::Gltf::from_slice(&raw).map_err(|source| BakeError::Gltf {
        path: path.clone(),
        source,
    })?;
    let mut made = extract_meshes(&doc, bin)?;
    let mut out = Vec::with_capacity(lod0.len());
    for mesh in lod0 {
        let at = made.iter().position(|m| m.name == mesh.name);
        out.push(at.map_or_else(
            || SourceMesh {
                name: mesh.name.clone(),
                primitives: Vec::new(),
            },
            |i| made.swap_remove(i),
        ));
    }
    if let Some(extra) = made.first() {
        return Err(BakeError::InvalidGlb {
            path,
            message: format!("mesh {:?} is not in LOD0", extra.name),
        });
    }
    Ok(Some(out))
}

fn optimize_meshes_for_lod(
    meshes: &[SourceMesh],
    total_src_tris: usize,
    target_tris: usize,
    allow_sloppy: bool,
    lod: usize,
) -> (Vec<SourceMesh>, LodStats) {
    let shared_ratio = if total_src_tris > target_tris && total_src_tris > 0 {
        target_tris as f32 / total_src_tris as f32
    } else {
        1.0
    };

    let mut out_meshes = Vec::with_capacity(meshes.len());
    let mut total_tris = 0usize;
    let mut total_verts = 0usize;
    let mut weighted_acmr_before = 0.0f32;
    let mut weighted_acmr_after = 0.0f32;
    let mut weighted_overdraw = 0.0f32;
    let mut weighted_fetch = 0.0f32;

    for mesh in meshes {
        let mut opt_prims = Vec::with_capacity(mesh.primitives.len());
        for prim in &mesh.primitives {
            let src_tris = prim.indices.len() / 3;
            let ratio = match prim.lod_tris {
                Some(t) => t[lod.min(3)] as f32 / src_tris.max(1) as f32,
                None => shared_ratio,
            };
            if src_tris == 0 || ratio <= 0.0 {
                continue;
            }
            let before_cache =
                meshopt::analyze_vertex_cache(&prim.indices, prim.vertices.len(), 16, 0, 0);

            // Step 1: Simplify if this LOD reduces triangle count.
            let mut indices = if ratio < 0.995 && src_tris > 12 {
                let desired_tris = ((src_tris as f32 * ratio).round() as usize).max(4);
                let target_index_count = desired_tris * 3;
                simplify_primitive(
                    &prim.indices,
                    &prim.vertices,
                    target_index_count,
                    allow_sloppy,
                )
            } else {
                prim.indices.clone()
            };

            if indices.len() < 3 {
                indices = prim.indices.clone();
            }

            // Step 2: Vertex-cache optimization (Tipsify/Forsyth ACMR minimization).
            meshopt::optimize_vertex_cache_in_place(&mut indices, prim.vertices.len());

            // Step 3: Overdraw optimization (reduces pixel-shader overdraw with 5% ACMR budget).
            meshopt::optimize_overdraw_in_place_decoder(&mut indices, &prim.vertices, 1.05);

            // Step 4: Vertex-fetch optimization (linearizes vertex buffer & drops unreferenced verts).
            let opt_verts = meshopt::optimize_vertex_fetch(&mut indices, &prim.vertices);

            let after_cache = meshopt::analyze_vertex_cache(&indices, opt_verts.len(), 16, 0, 0);
            let after_overdraw = meshopt::analyze_overdraw_decoder(&indices, &opt_verts);
            let after_fetch =
                meshopt::analyze_vertex_fetch(&indices, opt_verts.len(), size_of::<BakeVertex>());

            let tris = indices.len() / 3;
            total_tris += tris;
            total_verts += opt_verts.len();
            weighted_acmr_before += before_cache.acmr * tris as f32;
            weighted_acmr_after += after_cache.acmr * tris as f32;
            weighted_overdraw += after_overdraw.overdraw * tris as f32;
            weighted_fetch += after_fetch.overfetch * tris as f32;

            opt_prims.push(SourcePrimitive {
                material: prim.material,
                vertices: opt_verts,
                indices,
                lod_tris: None,
            });
        }
        out_meshes.push(SourceMesh {
            name: mesh.name.clone(),
            primitives: opt_prims,
        });
    }

    let denom = total_tris.max(1) as f32;
    let stats = LodStats {
        triangles: total_tris,
        vertices: total_verts,
        acmr_before: weighted_acmr_before / denom,
        acmr_after: weighted_acmr_after / denom,
        overdraw_after: weighted_overdraw / denom,
        fetch_ratio_after: weighted_fetch / denom,
    };
    (out_meshes, stats)
}

fn simplify_primitive(
    indices: &[u32],
    vertices: &[BakeVertex],
    target_index_count: usize,
    allow_sloppy: bool,
) -> Vec<u32> {
    // Pass 1: Border-locked high-fidelity simplification (preserves seams & silhouettes).
    let mut result = meshopt::simplify_decoder(
        indices,
        vertices,
        target_index_count,
        0.02,
        SimplifyOptions::LockBorder,
        None,
    );

    // Pass 2: If locked borders prevented reaching the target, allow controlled error up to 0.08.
    if result.len() > target_index_count + target_index_count / 4 {
        let relaxed = meshopt::simplify_decoder(
            indices,
            vertices,
            target_index_count,
            0.08,
            SimplifyOptions::None,
            None,
        );
        if relaxed.len() >= 3 && relaxed.len() < result.len() {
            result = relaxed;
        }
    }

    // Pass 3 (far LOD2 ~2k & LOD3 ~400): sloppy volumetric simplification handles
    // disconnected sub-shells cleanly without creating floating spike slivers.
    if allow_sloppy && result.len() > target_index_count + target_index_count / 4 {
        let sloppy_err = if target_index_count <= 2_400 {
            0.30
        } else {
            0.12
        };
        let sloppy = meshopt::simplify_sloppy_decoder(
            indices,
            vertices,
            target_index_count,
            sloppy_err,
            None,
        );
        if sloppy.len() >= 3 && sloppy.len() < result.len() {
            result = sloppy;
        }
    }

    result
}

/// Repacks a minimal, spec-compliant glTF 2.0 `.glb` containing the optimized
/// geometry and preserved scene/node/material/image definitions.
fn build_glb(
    src_json: &Value,
    src_bin: &[u8],
    opt_meshes: &[SourceMesh],
) -> Result<(Vec<u8>, String), BakeError> {
    let mut bin: Vec<u8> = Vec::new();
    let mut buffer_views: Vec<Value> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();

    // 1. Copy embedded image byte ranges verbatim into the new BIN chunk.
    let src_views = src_json
        .get("bufferViews")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut new_images: Vec<Value> = Vec::new();
    if let Some(images) = src_json.get("images").and_then(Value::as_array) {
        for img in images {
            let mut img_obj = img.clone();
            if let Some(bv_idx) = img.get("bufferView").and_then(Value::as_u64)
                && let Some(src_bv) = src_views.get(bv_idx as usize)
            {
                let off = src_bv
                    .get("byteOffset")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as usize;
                let len = src_bv
                    .get("byteLength")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as usize;
                if off + len <= src_bin.len() {
                    pad_to_4(&mut bin, 0);
                    let new_off = bin.len();
                    bin.extend_from_slice(&src_bin[off..off + len]);
                    let new_bv_idx = buffer_views.len();
                    buffer_views.push(json!({
                        "buffer": 0,
                        "byteOffset": new_off,
                        "byteLength": len,
                    }));
                    if let Some(map) = img_obj.as_object_mut() {
                        map.insert("bufferView".to_owned(), json!(new_bv_idx));
                    }
                }
            }
            new_images.push(img_obj);
        }
    }

    // 2. Write optimized vertex & index streams per mesh/primitive.
    let mut new_meshes: Vec<Value> = Vec::with_capacity(opt_meshes.len());
    // glTF forbids a mesh without primitives: a part left out at this LOD
    // keeps its node and loses its mesh.
    let mut mesh_index: Vec<Option<usize>> = Vec::with_capacity(opt_meshes.len());
    for mesh in opt_meshes {
        let mut prim_vals: Vec<Value> = Vec::with_capacity(mesh.primitives.len());
        for prim in &mesh.primitives {
            let vcount = prim.vertices.len();
            if vcount == 0 || prim.indices.is_empty() {
                continue;
            }

            // Compute tight POSITION bounds required by glTF 2.0 spec.
            let mut pmin = [f32::INFINITY; 3];
            let mut pmax = [f32::NEG_INFINITY; 3];
            for v in &prim.vertices {
                for k in 0..3 {
                    pmin[k] = pmin[k].min(v.pos[k]);
                    pmax[k] = pmax[k].max(v.pos[k]);
                }
            }

            // POSITION bufferView + accessor
            pad_to_4(&mut bin, 0);
            let pos_off = bin.len();
            for v in &prim.vertices {
                for c in v.pos {
                    bin.extend_from_slice(&c.to_le_bytes());
                }
            }
            let pos_bv = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": pos_off,
                "byteLength": vcount * 12,
                "target": ARRAY_BUFFER,
            }));
            let pos_acc = accessors.len();
            accessors.push(json!({
                "bufferView": pos_bv,
                "componentType": COMP_F32,
                "count": vcount,
                "type": "VEC3",
                "min": pmin,
                "max": pmax,
            }));

            // NORMAL bufferView + accessor
            pad_to_4(&mut bin, 0);
            let norm_off = bin.len();
            for v in &prim.vertices {
                for c in v.normal {
                    bin.extend_from_slice(&c.to_le_bytes());
                }
            }
            let norm_bv = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": norm_off,
                "byteLength": vcount * 12,
                "target": ARRAY_BUFFER,
            }));
            let norm_acc = accessors.len();
            accessors.push(json!({
                "bufferView": norm_bv,
                "componentType": COMP_F32,
                "count": vcount,
                "type": "VEC3",
            }));

            // TEXCOORD_0 bufferView + accessor
            pad_to_4(&mut bin, 0);
            let uv_off = bin.len();
            for v in &prim.vertices {
                for c in v.uv {
                    bin.extend_from_slice(&c.to_le_bytes());
                }
            }
            let uv_bv = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": uv_off,
                "byteLength": vcount * 8,
                "target": ARRAY_BUFFER,
            }));
            let uv_acc = accessors.len();
            accessors.push(json!({
                "bufferView": uv_bv,
                "componentType": COMP_F32,
                "count": vcount,
                "type": "VEC2",
            }));

            // INDICES bufferView + accessor (u16 when <= 65535 vertices to halve Potato VRAM)
            pad_to_4(&mut bin, 0);
            let idx_off = bin.len();
            let use_u16 = vcount <= usize::from(u16::MAX);
            if use_u16 {
                for &idx in &prim.indices {
                    bin.extend_from_slice(&(idx as u16).to_le_bytes());
                }
            } else {
                for &idx in &prim.indices {
                    bin.extend_from_slice(&idx.to_le_bytes());
                }
            }
            let idx_len = bin.len() - idx_off;
            let idx_bv = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": idx_off,
                "byteLength": idx_len,
                "target": ELEMENT_ARRAY_BUFFER,
            }));
            let idx_acc = accessors.len();
            accessors.push(json!({
                "bufferView": idx_bv,
                "componentType": if use_u16 { COMP_U16 } else { COMP_U32 },
                "count": prim.indices.len(),
                "type": "SCALAR",
            }));

            let mut prim_map = Map::new();
            prim_map.insert(
                "attributes".to_owned(),
                json!({
                    "POSITION": pos_acc,
                    "NORMAL": norm_acc,
                    "TEXCOORD_0": uv_acc,
                }),
            );
            prim_map.insert("indices".to_owned(), json!(idx_acc));
            prim_map.insert("mode".to_owned(), json!(4));
            if let Some(m) = prim.material {
                prim_map.insert("material".to_owned(), json!(m));
            }
            prim_vals.push(Value::Object(prim_map));
        }

        if prim_vals.is_empty() {
            mesh_index.push(None);
            continue;
        }
        mesh_index.push(Some(new_meshes.len()));
        let mut mesh_map = Map::new();
        if let Some(name) = &mesh.name {
            mesh_map.insert("name".to_owned(), json!(name));
        }
        mesh_map.insert("primitives".to_owned(), Value::Array(prim_vals));
        new_meshes.push(Value::Object(mesh_map));
    }

    pad_to_4(&mut bin, 0);
    let content_hash = content_hash(&bin);

    // 3. Assemble clean root JSON object preserving scenes, nodes, materials, textures, samplers.
    let mut root = Map::new();
    root.insert(
        "asset".to_owned(),
        json!({
            "version": "2.0",
            "generator": "sortie-tools bake (meshopt)",
            "extras": {
                "sortie_content_hash": content_hash,
            }
        }),
    );
    for key in [
        "scene",
        "scenes",
        "nodes",
        "materials",
        "textures",
        "samplers",
    ] {
        if let Some(v) = src_json.get(key) {
            root.insert(key.to_owned(), v.clone());
        }
    }
    if let Some(nodes) = root.get_mut("nodes").and_then(Value::as_array_mut) {
        for node in nodes.iter_mut().filter_map(Value::as_object_mut) {
            let Some(old) = node.get("mesh").and_then(Value::as_u64) else {
                continue;
            };
            match mesh_index.get(old as usize).copied().flatten() {
                Some(new) => node.insert("mesh".to_owned(), json!(new)),
                None => node.remove("mesh"),
            };
        }
    }
    if !new_images.is_empty() {
        root.insert("images".to_owned(), Value::Array(new_images));
    }
    root.insert("meshes".to_owned(), Value::Array(new_meshes));
    root.insert("accessors".to_owned(), Value::Array(accessors));
    root.insert("bufferViews".to_owned(), Value::Array(buffer_views));
    root.insert("buffers".to_owned(), json!([{ "byteLength": bin.len() }]));

    Ok((join_glb(&Value::Object(root), &bin)?, content_hash))
}

/// Writes a `.glb` from its JSON root and its BIN payload, which must be
/// padded to four bytes.
pub fn join_glb(root: &Value, bin: &[u8]) -> Result<Vec<u8>, BakeError> {
    let mut json_bytes = serde_json::to_vec(root)?;
    pad_to_4(&mut json_bytes, b' ');

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(&GLB_MAGIC.to_le_bytes());
    glb.extend_from_slice(&GLB_VERSION.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&CHUNK_JSON.to_le_bytes());
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&CHUNK_BIN.to_le_bytes());
    glb.extend_from_slice(bin);
    Ok(glb)
}

pub fn pad_to_4(buf: &mut Vec<u8>, fill: u8) {
    while !buf.len().is_multiple_of(4) {
        buf.push(fill);
    }
}

/// Content hash that identifies a baked file, of its BIN payload.
pub fn content_hash(bin: &[u8]) -> String {
    format!("{:016x}", fnv1a_64(bin))
}

/// Deterministic 64-bit FNV-1a content hash for asset bundle identification.
fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_grid_mesh(n: usize) -> SourceMesh {
        let mut vertices = Vec::new();
        for y in 0..=n {
            for x in 0..=n {
                let fx = x as f32 / n as f32 - 0.5;
                let fy = y as f32 / n as f32 - 0.5;
                let fz = 0.08 * (fx * 6.0).sin() * (fy * 6.0).cos();
                vertices.push(BakeVertex {
                    pos: [fx * 10.0, fz, fy * 15.0],
                    normal: [0.0, 1.0, 0.0],
                    uv: [x as f32 / n as f32, y as f32 / n as f32],
                });
            }
        }
        let mut indices = Vec::new();
        let stride = n + 1;
        for y in 0..n {
            for x in 0..n {
                let i0 = (y * stride + x) as u32;
                let i1 = i0 + 1;
                let i2 = i0 + stride as u32;
                let i3 = i2 + 1;
                indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
            }
        }
        SourceMesh {
            name: Some("fuselage".to_owned()),
            primitives: vec![SourcePrimitive {
                material: None,
                vertices,
                indices,
                lod_tris: None,
            }],
        }
    }

    #[test]
    fn lod_targets_apply_per_primitive_and_zero_drops_the_mesh() {
        let mut keep = make_grid_mesh(24);
        keep.primitives[0].lod_tris = Some([1152, 200, 60, 20]);
        let mut dropped = make_grid_mesh(8);
        dropped.primitives[0].lod_tris = Some([128, 128, 0, 0]);
        let src = vec![dropped, keep];
        let (opt, stats) = optimize_meshes_for_lod(&src, 1280, 10, true, 2);
        assert!(opt[0].primitives.is_empty());
        assert!((20..=90).contains(&stats.triangles), "{}", stats.triangles);
        let json = json!({
            "scene": 0,
            "scenes": [{ "nodes": [0, 1] }],
            "nodes": [{ "name": "small", "mesh": 0 }, { "name": "big", "mesh": 1 }],
        });
        let (glb, _) = build_glb(&json, &[], &opt).expect("build_glb");
        let doc = gltf::Gltf::from_slice(&glb).expect("valid glTF");
        let meshes: Vec<_> = doc.nodes().map(|n| n.mesh().map(|m| m.index())).collect();
        assert_eq!(meshes, [None, Some(0)]);
    }

    #[test]
    fn meshopt_simplifies_and_round_trips_glb() {
        let src = vec![make_grid_mesh(24)];
        let src_tris = 24 * 24 * 2;
        let (opt, stats) = optimize_meshes_for_lod(&src, src_tris, 300, true, 2);
        assert!(stats.triangles <= 400, "got {} tris", stats.triangles);
        assert!(stats.triangles >= 50);
        assert!(stats.acmr_after <= stats.acmr_before + 0.05);

        let base_json = json!({
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [{ "name": "fuselage", "mesh": 0 }],
        });
        let (glb, hash) = build_glb(&base_json, &[], &opt).expect("build_glb should succeed");
        assert_eq!(hash.len(), 16);
        let parsed = gltf::Gltf::from_slice(&glb).expect("repacked GLB must parse cleanly");
        assert_eq!(parsed.meshes().count(), 1);
    }
}
