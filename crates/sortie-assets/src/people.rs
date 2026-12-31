//! The people of the airbase: `data/people/people.glb` and its pictures, made
//! by `tools/blender/people.py`.

use std::fs;
use std::path::Path;

use glam::Vec3;

use crate::error::AssetError;
use crate::image_decode::decode_embedded_image;
use crate::types::{AircraftAssetTier, DecodedImage};

/// Levels of detail of each person.
pub const LEVELS: usize = 3;

/// A vertex that follows two joints.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkinnedVertex {
    /// Metres; `+X` the person's left, `+Y` up, `+Z` forward, ground at 0.
    pub position: Vec3,
    /// Unit normal.
    pub normal: Vec3,
    /// Texture place, `(0, 0)` at the top left.
    pub uv: [f32; 2],
    /// The two joints.
    pub joints: [u8; 2],
    /// Share of the first joint; the second has the rest.
    pub weight: f32,
}

/// One person at one level of detail.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PersonMesh {
    /// Vertices in the pose in which the person was made.
    pub vertices: Vec<SkinnedVertex>,
    /// Counter-clockwise triangles.
    pub indices: Vec<u16>,
}

impl PersonMesh {
    /// Number of triangles.
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }
}

/// One person: skeleton and meshes.
#[derive(Debug, Clone, PartialEq)]
pub struct Person {
    /// Name in the file.
    pub name: String,
    /// Name and place of each joint in the pose of the meshes, metres.
    pub joints: Vec<(String, Vec3)>,
    /// From close to far.
    pub levels: [PersonMesh; LEVELS],
}

/// Everybody, and the pictures they share.
#[derive(Debug, Clone, PartialEq)]
pub struct PeopleModel {
    /// The people in the order of the file.
    pub people: Vec<Person>,
    /// Colour, sRGB. Alpha 0 marks what glows.
    pub color: DecodedImage,
    /// Normal in red and green, roughness in blue, occlusion in alpha. Potato
    /// has the shade in the colour instead.
    pub detail: Option<DecodedImage>,
}

impl PeopleModel {
    /// Loads everybody from `dir` with the pictures of `tier`.
    pub fn load(dir: &Path, tier: AircraftAssetTier) -> Result<Self, AssetError> {
        let picture = |name: &str| {
            let path = dir.join(name);
            decode_embedded_image(&path.display().to_string(), name, None, &read(&path)?)
        };
        let (color, detail) = match tier {
            AircraftAssetTier::High => (
                picture("people_high.png")?,
                Some(picture("people_high_detail.png")?),
            ),
            AircraftAssetTier::Potato => (picture("people_potato.png")?, None),
        };
        Ok(Self {
            people: load_people(&dir.join("people.glb"))?,
            color,
            detail,
        })
    }
}

fn read(path: &Path) -> Result<Vec<u8>, AssetError> {
    fs::read(path).map_err(|source| AssetError::Io {
        path: path.to_path_buf(),
        source,
    })
}

/// Loads the meshes and skeletons only.
pub fn load_people(path: &Path) -> Result<Vec<Person>, AssetError> {
    let label = path.display().to_string();
    let doc = gltf::Gltf::from_slice(&read(path)?).map_err(|source| AssetError::Gltf {
        label: label.clone(),
        source,
    })?;
    let bad = |detail: &str| AssetError::InvalidPrimitive {
        label: label.clone(),
        detail: detail.to_owned(),
    };
    let bin = doc.blob.as_deref().ok_or_else(|| bad("no binary part"))?;
    let mut people: Vec<Person> = doc
        .skins()
        .map(|skin| {
            let name = skin.name().unwrap_or_default().to_owned();
            let prefix = format!("{name}_");
            let joints = skin
                .joints()
                .map(|j| {
                    let full = j.name().unwrap_or_default();
                    let short = full.strip_prefix(&prefix).unwrap_or(full);
                    let (at, _, _) = j.transform().decomposed();
                    (short.to_owned(), Vec3::from_array(at))
                })
                .collect();
            Person {
                name,
                joints,
                levels: Default::default(),
            }
        })
        .collect();
    for node in doc.nodes() {
        let (Some(mesh), Some(skin)) = (node.mesh(), node.skin()) else {
            continue;
        };
        let level = node
            .name()
            .and_then(|n| n.rsplit_once("_lod"))
            .and_then(|(_, k)| k.parse::<usize>().ok())
            .filter(|k| *k < LEVELS)
            .ok_or_else(|| bad("a mesh is not named `<person>_lod<0-2>`"))?;
        let prim = mesh.primitives().next().ok_or_else(|| bad("empty mesh"))?;
        let reader = prim.reader(|b| (b.index() == 0).then_some(bin));
        let (Some(p), Some(n), Some(uv), Some(j), Some(w), Some(i)) = (
            reader.read_positions(),
            reader.read_normals(),
            reader.read_tex_coords(0),
            reader.read_joints(0),
            reader.read_weights(0),
            reader.read_indices(),
        ) else {
            return Err(bad(
                "a mesh lacks positions, normals, uv, joints or weights",
            ));
        };
        let vertices: Vec<SkinnedVertex> = p
            .zip(n)
            .zip(uv.into_f32())
            .zip(j.into_u16().zip(w.into_f32()))
            .map(|(((p, n), uv), (j, w))| SkinnedVertex {
                position: p.into(),
                normal: n.into(),
                uv,
                joints: [j[0] as u8, j[1] as u8],
                weight: w[0],
            })
            .collect();
        let person = people
            .get_mut(skin.index())
            .ok_or_else(|| bad("unknown skin"))?;
        let indices: Vec<u16> = i.into_u32().filter_map(|i| u16::try_from(i).ok()).collect();
        let known = |v: &SkinnedVertex| {
            v.joints
                .iter()
                .all(|j| usize::from(*j) < person.joints.len())
        };
        if !vertices.iter().all(known) || indices.iter().any(|i| usize::from(*i) >= vertices.len())
        {
            return Err(bad("a joint or an index is out of range"));
        }
        person.levels[level] = PersonMesh { vertices, indices };
    }
    Ok(people)
}

/// Every stored vertex weight, unread by the loader above; for tests.
#[doc(hidden)]
pub fn raw_weights(bytes: &[u8]) -> Option<Vec<[f32; 4]>> {
    let doc = gltf::Gltf::from_slice(bytes).ok()?;
    let bin = doc.blob.as_deref()?;
    let mut out = Vec::new();
    for prim in doc.meshes().flat_map(|m| m.primitives()) {
        out.extend(prim.reader(|_| Some(bin)).read_weights(0)?.into_f32());
    }
    Some(out)
}
