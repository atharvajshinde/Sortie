//! `sortie-tools validate-model`: validates glTF 2.0 `.glb` aircraft and
//! cockpit assets against the Sortie model contract and Potato budgets.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use glam::{Mat4, Vec3};
use sortie_assets::displays::{DisplayPage, Displays};
use sortie_assets::{CockpitControls, Control};
use thiserror::Error;

use crate::args::{BakeTier, ValidateArgs};
use crate::bake;

/// Errors that prevent validation from even reading the model.
#[derive(Debug, Error)]
pub enum ValidateError {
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
    #[error("GLB container error: {0}")]
    Bake(#[from] bake::BakeError),
}

const REQUIRED_EXTERNAL_EMPTIES: &[&str] = &[
    "cg",
    "eye_point_cockpit",
    "nozzle_center_0",
    "contrail_L",
    "contrail_R",
    "gun_muzzle_0",
    "wheel_contact_nose",
    "wheel_contact_main_L",
    "wheel_contact_main_R",
    "countermeasure_dispenser",
];

/// The jet that carries no weapons, so its model has no places for them.
const UNARMED: &str = "xf15_";

const REQUIRED_COCKPIT_NODES: &[&str] = &[
    "cockpit_root",
    "cockpit_tub",
    "stick",
    "throttle",
    "pedals",
    "canopy",
    "hud_combiner",
    "mfd_L",
    "mfd_R",
    "ded",
    "eye_point_cockpit",
];

/// Summary of one validated `.glb`.
#[derive(Debug, Clone)]
pub struct ModelReport {
    pub triangles: usize,
    pub vertices: usize,
    pub materials: usize,
    pub primitives: usize,
    pub span_x_m: f32,
    pub span_y_m: f32,
    pub span_z_m: f32,
    pub tex_vram_rgba_mb: f32,
    pub errors: Vec<String>,
}

/// Runs `sortie-tools validate-model`; returns `Ok(true)` if valid, `Ok(false)` on violations.
pub fn run(args: &ValidateArgs) -> Result<bool, ValidateError> {
    let report = validate_glb(
        &args.input,
        args.tier,
        args.cockpit,
        args.max_tris,
        args.expected_length_m,
    )?;

    let verdict = if report.errors.is_empty() {
        "PASS"
    } else {
        "FAIL"
    };
    tracing::info!(
        "[{verdict}] {} | tris={} verts={} mats={} prims={} | span(X,Y,Z)=({:.2}m, {:.2}m, {:.2}m) | tex={:.1} MB RGBA",
        args.input.display(),
        report.triangles,
        report.vertices,
        report.materials,
        report.primitives,
        report.span_x_m,
        report.span_y_m,
        report.span_z_m,
        report.tex_vram_rgba_mb,
    );
    for err in &report.errors {
        tracing::error!("  validate-model: {err}");
    }
    Ok(report.errors.is_empty())
}

/// Rest-pose matrix of every node in model space, by node index.
fn node_world_matrices(doc: &gltf::Gltf) -> Vec<Mat4> {
    let mut out = vec![Mat4::IDENTITY; doc.nodes().count()];
    let mut stack: Vec<(gltf::Node<'_>, Mat4)> = doc
        .scenes()
        .flat_map(|s| s.nodes())
        .map(|n| (n, Mat4::IDENTITY))
        .collect();
    while let Some((node, parent)) = stack.pop() {
        let m = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        out[node.index()] = m;
        stack.extend(node.children().map(|c| (c, m)));
    }
    out
}

/// Compares the controls listed beside a cockpit with the nodes it has: each
/// must be one mesh in a material of the tub, so that one batch can draw all.
fn check_controls(doc: &gltf::Gltf, controls: &CockpitControls, errors: &mut Vec<String>) {
    let materials = |node: &gltf::Node<'_>| -> Vec<Option<usize>> {
        node.mesh().map_or(Vec::new(), |m| {
            m.primitives().map(|p| p.material().index()).collect()
        })
    };
    let named = |name: &str| doc.nodes().find(|n| n.name() == Some(name));
    let tub = named("cockpit_tub").map_or(Vec::new(), |n| materials(&n));
    for name in controls.iter().map(Control::node_name) {
        match named(&name).map(|n| materials(&n)).as_deref() {
            None => errors.push(format!("missing node `{name}` of a listed control")),
            Some([one]) if tub.contains(one) => {}
            Some(_) => errors.push(format!(
                "control `{name}` is not one mesh in a material of the tub"
            )),
        }
    }
    for name in doc.nodes().filter_map(|n| n.name().map(str::to_owned)) {
        if let Some(id) = name.strip_prefix("ctl_")
            && controls.find(id).is_none()
        {
            errors.push(format!("control `{name}` is not in the list"));
        }
    }
}

/// Validates a single `.glb` file against the Sortie §6.1–6.3 contract.
pub fn validate_glb(
    path: &Path,
    tier: BakeTier,
    cockpit: bool,
    max_tris_override: Option<usize>,
    expected_length_m: Option<f32>,
) -> Result<ModelReport, ValidateError> {
    let raw = fs::read(path).map_err(|source| ValidateError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let (_json, bin) = bake::split_glb(&raw, path)?;
    let doc = gltf::Gltf::from_slice(&raw).map_err(|source| ValidateError::Gltf {
        path: path.to_path_buf(),
        source,
    })?;

    let mut errors = Vec::new();
    let mut node_names = HashSet::new();
    for node in doc.nodes() {
        if let Some(name) = node.name() {
            node_names.insert(name.to_owned());
        }
    }

    if cockpit {
        for &req in REQUIRED_COCKPIT_NODES {
            if !node_names.contains(req) {
                errors.push(format!("missing required cockpit node `{req}`"));
            }
        }
        let dir = path.parent().unwrap_or(Path::new("."));
        // A jet without a display for threats alone begins with them elsewhere.
        let at_the_knees = node_names.contains("mfd_C")
            && Displays::load(dir).is_ok_and(|d| d.knees == Some(DisplayPage::Threats));
        if !at_the_knees && !["rwr", "mfd_T"].iter().any(|t| node_names.contains(*t)) {
            errors.push("missing threat display `rwr` or `mfd_T`".to_owned());
        }
        match CockpitControls::load(dir) {
            Ok(controls) => check_controls(&doc, &controls, &mut errors),
            Err(e) => errors.push(e.to_string()),
        }
    } else {
        let unarmed = path
            .file_name()
            .is_some_and(|f| f.to_string_lossy().starts_with(UNARMED));
        for req in ["root", "fuselage"] {
            if !node_names.contains(req) {
                errors.push(format!("missing required aircraft node `{req}`"));
            }
        }
        for &req in REQUIRED_EXTERNAL_EMPTIES {
            let for_weapons = matches!(req, "gun_muzzle_0" | "countermeasure_dispenser");
            if !node_names.contains(req) && !(unarmed && for_weapons) {
                errors.push(format!("missing required §6.2 empty `{req}`"));
            }
        }
        if !node_names
            .iter()
            .any(|n| n.starts_with("afterburner_plume"))
        {
            errors.push("missing `afterburner_plume*` empty".to_owned());
        }
        if !unarmed && !node_names.iter().any(|n| n.starts_with("hardpoint_")) {
            errors.push("missing `hardpoint_*` empties".to_owned());
        }
    }

    let mut triangles = 0usize;
    let mut vertices = 0usize;
    let mut primitives = 0usize;
    let mut gmin = [f32::INFINITY; 3];
    let mut gmax = [f32::NEG_INFINITY; 3];
    let mut extra_attrs = HashSet::new();

    let world = node_world_matrices(&doc);
    for node in doc.nodes() {
        let to_root = world[node.index()];
        let Some(mesh) = node.mesh() else {
            continue;
        };
        for prim in mesh.primitives() {
            primitives += 1;
            for (sem, acc) in prim.attributes() {
                let allowed = match sem {
                    gltf::Semantic::Positions
                    | gltf::Semantic::Normals
                    | gltf::Semantic::TexCoords(0) => true,
                    gltf::Semantic::Tangents => matches!(tier, BakeTier::High),
                    _ => false,
                };
                if !allowed {
                    extra_attrs.insert(format!("{sem:?}"));
                }
                if sem == gltf::Semantic::Positions {
                    vertices += acc.count();
                    if let (Some(min_v), Some(max_v)) = (acc.min(), acc.max())
                        && let (Some(min_a), Some(max_a)) = (min_v.as_array(), max_v.as_array())
                    {
                        let read = |a: &[serde_json::Value], k: usize| {
                            a.get(k)
                                .and_then(serde_json::Value::as_f64)
                                .map(|v| v as f32)
                        };
                        // The eight box corners, placed by every parent.
                        for corner in 0..8usize {
                            let pick = |k: usize| {
                                read(if corner >> k & 1 == 0 { min_a } else { max_a }, k)
                            };
                            if let (Some(x), Some(y), Some(z)) = (pick(0), pick(1), pick(2)) {
                                let p = to_root.transform_point3(Vec3::new(x, y, z)).to_array();
                                for k in 0..3 {
                                    gmin[k] = gmin[k].min(p[k]);
                                    gmax[k] = gmax[k].max(p[k]);
                                }
                            }
                        }
                    }
                }
            }
            if let Some(idx_acc) = prim.indices() {
                triangles += idx_acc.count() / 3;
            } else if let Some(pos_acc) = prim.get(&gltf::Semantic::Positions) {
                triangles += pos_acc.count() / 3;
            }
        }
    }

    if !extra_attrs.is_empty() {
        let mut sorted: Vec<String> = extra_attrs.into_iter().collect();
        sorted.sort();
        errors.push(format!("unused/disallowed vertex attributes: {sorted:?}"));
    }

    let materials = doc.materials().count();
    let max_mats = if cockpit { 6 } else { 4 };
    if (cockpit || matches!(tier, BakeTier::Potato)) && materials > max_mats {
        errors.push(format!(
            "material count {materials} exceeds limit {max_mats}"
        ));
    }

    // The exteriors of the High tier have no limit.
    let max_tris = max_tris_override.or(match (cockpit, tier) {
        (true, BakeTier::Potato) => Some(35_000),
        (true, _) => Some(120_000),
        (false, BakeTier::Potato) => Some(40_000),
        (false, _) => None,
    });
    if let Some(max_tris) = max_tris.filter(|&m| triangles > m) {
        errors.push(format!(
            "triangle count {triangles} exceeds budget {max_tris}"
        ));
    }

    let span_x_m = if gmax[0] > gmin[0] {
        gmax[0] - gmin[0]
    } else {
        0.0
    };
    let span_y_m = if gmax[1] > gmin[1] {
        gmax[1] - gmin[1]
    } else {
        0.0
    };
    let span_z_m = if gmax[2] > gmin[2] {
        gmax[2] - gmin[2]
    } else {
        0.0
    };

    if !cockpit {
        if let Some(exp_len) = expected_length_m
            && (span_z_m - exp_len).abs() / exp_len > 0.05
        {
            errors.push(format!(
                "+Z length {span_z_m:.2}m deviates >5% from expected {exp_len:.2}m"
            ));
        }
        let mid_x = 0.5 * (gmin[0] + gmax[0]);
        if mid_x.is_finite() && mid_x.abs() > 0.25 {
            errors.push(format!("airframe not centered on X=0 (mid_x={mid_x:.3}m)"));
        }
        if !(gmin[2] < 0.0 && 0.0 < gmax[2]) {
            errors.push(format!(
                "origin CG not inside +Z longitudinal span [{:.2}, {:.2}]",
                gmin[2], gmax[2]
            ));
        }
    }

    // Check embedded PNG/JPEG dimensions and calculate RGBA+mip VRAM.
    let max_tex_dim = match tier {
        BakeTier::Potato => 1024,
        BakeTier::High => 2048,
    };
    let mut vram_bytes = 0u64;
    for img in doc.images() {
        if let gltf::image::Source::View { view, .. } = img.source() {
            let off = view.offset();
            let len = view.length();
            if off + len <= bin.len()
                && let Some((w, h)) = image_dimensions(&bin[off..off + len])
            {
                if w > max_tex_dim || h > max_tex_dim {
                    errors.push(format!(
                        "image `{}` ({w}x{h}) exceeds {tier:?} cap {max_tex_dim}px",
                        img.name().unwrap_or("unnamed")
                    ));
                }
                vram_bytes += u64::from(w) * u64::from(h) * 4 * 4 / 3;
            }
        }
    }
    let tex_vram_rgba_mb = vram_bytes as f32 / (1024.0 * 1024.0);
    if matches!(tier, BakeTier::Potato) && tex_vram_rgba_mb > 128.0 {
        errors.push(format!(
            "texture VRAM {tex_vram_rgba_mb:.1} MB exceeds 128 MB Potato budget"
        ));
    }

    Ok(ModelReport {
        triangles,
        vertices,
        materials,
        primitives,
        span_x_m,
        span_y_m,
        span_z_m,
        tex_vram_rgba_mb,
        errors,
    })
}

/// Reads `(width, height)` from a PNG or JPEG header without decoding pixels.
fn image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    // PNG: 8-byte signature + 4-byte IHDR length + "IHDR" + width(BE u32) + height(BE u32)
    if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return Some((w, h));
    }
    // JPEG: walk SOI -> SOF0/SOF2 markers
    if bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        let mut i = 2;
        while i + 9 < bytes.len() {
            if bytes[i] != 0xFF {
                break;
            }
            let marker = bytes[i + 1];
            let seg_len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
            if matches!(marker, 0xC0..=0xC3) {
                let h = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]);
                let w = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]);
                return Some((u32::from(w), u32::from(h)));
            }
            if seg_len < 2 {
                break;
            }
            i += 2 + seg_len;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_png_header_dimensions() {
        let mut fake_png = vec![0u8; 24];
        fake_png[0..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        fake_png[16..20].copy_from_slice(&1024u32.to_be_bytes());
        fake_png[20..24].copy_from_slice(&512u32.to_be_bytes());
        assert_eq!(image_dimensions(&fake_png), Some((1024, 512)));
    }
}
