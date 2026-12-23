//! Taking the pictures out of a baked `.glb`.
//!
//! The game reads an exterior's pictures from its LOD0 file only and shares
//! them with LOD1 to LOD3, so copies in those files are dead weight.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::bake::{self, BakeError};

/// Material entries that point at a texture, and where they are.
const PBR_TEXTURES: [&str; 2] = ["baseColorTexture", "metallicRoughnessTexture"];
const TEXTURES: [&str; 3] = ["normalTexture", "occlusionTexture", "emissiveTexture"];

/// `glb` without its pictures. The meshes keep their bytes and the materials
/// their numbers and order. Also gives the new content hash.
pub fn without_pictures(glb: &[u8], path: &Path) -> Result<(Vec<u8>, String), BakeError> {
    let (mut root, bin) = bake::split_glb(glb, path)?;
    let bad = |message: &str| BakeError::InvalidGlb {
        path: path.to_path_buf(),
        message: message.to_owned(),
    };
    let map = root
        .as_object_mut()
        .ok_or_else(|| bad("JSON root is no object"))?;
    for key in ["images", "textures", "samplers"] {
        map.remove(key);
    }
    for material in items(map, "materials") {
        let Some(material) = material.as_object_mut() else {
            continue;
        };
        for key in TEXTURES {
            material.remove(key);
        }
        if let Some(pbr) = material
            .get_mut("pbrMetallicRoughness")
            .and_then(Value::as_object_mut)
        {
            for key in PBR_TEXTURES {
                pbr.remove(key);
            }
        }
    }

    // Keep the views that vertices and indices use, in the order of use.
    let views = items(map, "bufferViews").to_vec();
    let (mut kept, mut moved, mut out) = (Vec::new(), HashMap::new(), Vec::new());
    for accessor in items(map, "accessors") {
        let Some(old) = accessor.get("bufferView").and_then(Value::as_u64) else {
            continue;
        };
        let new = match moved.get(&old) {
            Some(new) => *new,
            None => {
                let mut view = views
                    .get(old as usize)
                    .cloned()
                    .ok_or_else(|| bad("accessor without a buffer view"))?;
                let number = |key: &str| view.get(key).and_then(Value::as_u64).unwrap_or(0);
                let start = number("byteOffset") as usize;
                let bytes = bin
                    .get(start..start + number("byteLength") as usize)
                    .ok_or_else(|| bad("buffer view out of bounds"))?;
                bake::pad_to_4(&mut out, 0);
                view["byteOffset"] = json!(out.len());
                out.extend_from_slice(bytes);
                kept.push(view);
                moved.insert(old, kept.len() - 1);
                kept.len() - 1
            }
        };
        accessor["bufferView"] = json!(new);
    }
    bake::pad_to_4(&mut out, 0);
    map.insert("bufferViews".to_owned(), Value::Array(kept));
    map.insert("buffers".to_owned(), json!([{ "byteLength": out.len() }]));

    let hash = bake::content_hash(&out);
    if let Some(extras) = root.pointer_mut("/asset/extras") {
        extras["sortie_content_hash"] = json!(hash);
    }
    Ok((bake::join_glb(&root, &out)?, hash))
}

fn items<'a>(map: &'a mut Map<String, Value>, key: &str) -> &'a mut [Value] {
    map.get_mut(key)
        .and_then(Value::as_array_mut)
        .map_or(&mut [], Vec::as_mut_slice)
}

/// Takes the pictures out of the LOD1 to LOD3 files in `dir` that an earlier
/// `bake` put there, and brings their manifests up to date.
pub fn strip_far_models(dir: &Path) -> Result<(), BakeError> {
    let io = |path: &Path| {
        let path = path.to_path_buf();
        move |source| BakeError::Io { path, source }
    };
    let mut paths: Vec<_> = fs::read_dir(dir)
        .map_err(io(dir))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    paths.sort();
    let mut saved = 0;
    for path in paths {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let Some((model, lod)) = name
            .strip_suffix(".glb")
            .and_then(|n| n.rsplit_once("_lod"))
        else {
            continue;
        };
        if !matches!(lod, "1" | "2" | "3") {
            continue;
        }
        let old = fs::read(&path).map_err(io(&path))?;
        let (new, hash) = without_pictures(&old, &path)?;
        fs::write(&path, &new).map_err(io(&path))?;
        saved += old.len().saturating_sub(new.len());
        tracing::info!("{name}: {} -> {} bytes", old.len(), new.len());

        let manifest = dir.join(format!("{model}_manifest.ron"));
        let text = fs::read_to_string(&manifest).map_err(io(&manifest))?;
        let text = update_manifest(&text, name, new.len(), &hash);
        fs::write(&manifest, text).map_err(io(&manifest))?;
    }
    tracing::info!("{} bytes saved in {}", saved, dir.display());
    Ok(())
}

/// Changes the size and hash in the entry of `file`, and nothing else.
fn update_manifest(text: &str, file: &str, bytes: usize, hash: &str) -> String {
    let entry = format!("file: \"{file}\"");
    let mut inside = false;
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let body = line.trim_start();
        if body.starts_with("file: ") {
            inside = body.starts_with(&entry);
        }
        let indent = &line[..line.len() - body.len()];
        if inside && body.starts_with("file_bytes: ") {
            out.push_str(&format!("{indent}file_bytes: {bytes},\n"));
        } else if inside && body.starts_with("content_hash: ") {
            out.push_str(&format!("{indent}content_hash: \"{hash}\",\n"));
        } else {
            out.push_str(line);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_go_and_the_mesh_stays() {
        let mut bin = vec![9_u8; 8];
        let corners: [f32; 9] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        bin.extend(corners.iter().flat_map(|c| c.to_le_bytes()));
        let root = json!({
            "asset": { "version": "2.0", "extras": { "sortie_content_hash": "old" } },
            "images": [{ "bufferView": 0, "mimeType": "image/png" }],
            "samplers": [{}],
            "textures": [{ "sampler": 0, "source": 0 }],
            "materials": [{
                "name": "paint",
                "normalTexture": { "index": 0 },
                "pbrMetallicRoughness": { "baseColorTexture": { "index": 0 }, "metallicFactor": 0.5 },
            }],
            "nodes": [{ "mesh": 0 }],
            "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 }, "material": 0 }] }],
            "accessors": [{
                "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3",
                "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 0.0],
            }],
            "bufferViews": [
                { "buffer": 0, "byteOffset": 0, "byteLength": 8 },
                { "buffer": 0, "byteOffset": 8, "byteLength": 36 },
            ],
            "buffers": [{ "byteLength": bin.len() }],
        });
        let glb = bake::join_glb(&root, &bin).expect("glb");
        let (out, hash) = without_pictures(&glb, Path::new("test")).expect("strips");
        let (json, left) = bake::split_glb(&out, Path::new("test")).expect("splits");
        assert_eq!(left, &bin[8..]);
        assert_eq!(json["asset"]["extras"]["sortie_content_hash"], json!(hash));
        let doc = gltf::Gltf::from_slice(&out).expect("valid glTF");
        assert_eq!(doc.images().count(), 0);
        let paint = doc.materials().next().expect("material");
        assert_eq!(paint.name(), Some("paint"));
        assert_eq!(paint.pbr_metallic_roughness().metallic_factor(), 0.5);
        assert!(paint.normal_texture().is_none());
        // Doing it again changes nothing.
        assert_eq!(
            without_pictures(&out, Path::new("test")).expect("strips").0,
            out
        );
    }

    #[test]
    fn only_the_named_manifest_entry_changes() {
        let text = "(\n        file: \"a_lod0.glb\",\n        file_bytes: 5,\n        content_hash: \"x\",\n        file: \"a_lod1.glb\",\n        file_bytes: 6,\n        content_hash: \"y\",\n)";
        let want = "(\n        file: \"a_lod0.glb\",\n        file_bytes: 5,\n        content_hash: \"x\",\n        file: \"a_lod1.glb\",\n        file_bytes: 2,\n        content_hash: \"z\",\n)";
        assert_eq!(update_manifest(text, "a_lod1.glb", 2, "z"), want);
    }

    #[test]
    fn shipped_far_models_carry_no_pictures() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft");
        let mut seen = 0;
        for jet in fs::read_dir(&data).expect("data").flatten() {
            for file in fs::read_dir(jet.path()).into_iter().flatten().flatten() {
                let name = file.file_name().to_string_lossy().into_owned();
                if (1..4).any(|l| name.ends_with(&format!("_lod{l}.glb"))) {
                    let raw = fs::read(file.path()).expect("model");
                    let (json, _) = bake::split_glb(&raw, &file.path()).expect("glb");
                    assert!(json.get("images").is_none(), "{name} has pictures");
                    seen += 1;
                }
            }
        }
        assert!(seen >= 18, "{seen} far models");
    }
}
