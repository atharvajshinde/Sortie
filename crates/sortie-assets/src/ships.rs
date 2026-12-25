//! The ships: `data/ships/ships.glb`, made by `tools/blender/ships.py`.

use std::fs;
use std::path::Path;

use crate::error::AssetError;

/// Levels of detail of each ship.
pub const SHIP_LEVELS: usize = 4;

/// One ship at one level of detail.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ShipMesh {
    /// Metres; `+X` port, `+Y` up from the waterline, `+Z` bow.
    pub positions: Vec<[f32; 3]>,
    /// Unit normals.
    pub normals: Vec<[f32; 3]>,
    /// Linear colour, and the shade of the sky in alpha; 0 marks glass.
    pub colors: Vec<[u8; 4]>,
    /// Counter-clockwise triangles.
    pub indices: Vec<u32>,
}

/// Loads every level of the ships with these names, in their order.
pub fn load_ships(path: &Path, names: &[&str]) -> Result<Vec<[ShipMesh; SHIP_LEVELS]>, AssetError> {
    let label = path.display().to_string();
    let bytes = fs::read(path).map_err(|source| AssetError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let doc = gltf::Gltf::from_slice(&bytes).map_err(|source| AssetError::Gltf {
        label: label.clone(),
        source,
    })?;
    let bad = |detail: String| AssetError::InvalidPrimitive {
        label: label.clone(),
        detail,
    };
    let bin = doc.blob.as_deref();
    let bin = bin.ok_or_else(|| bad("no binary part".to_owned()))?;
    let read = |name: &str| -> Result<ShipMesh, AssetError> {
        let mesh = doc.meshes().find(|m| m.name() == Some(name));
        let prim = mesh.and_then(|m| m.primitives().next());
        let prim = prim.ok_or_else(|| bad(format!("no mesh `{name}`")))?;
        let reader = prim.reader(|b| (b.index() == 0).then_some(bin));
        let (Some(p), Some(n), Some(c), Some(i)) = (
            reader.read_positions(),
            reader.read_normals(),
            reader.read_colors(0),
            reader.read_indices(),
        ) else {
            return Err(bad(format!(
                "`{name}` lacks positions, normals, colours or indices"
            )));
        };
        let mesh = ShipMesh {
            positions: p.collect(),
            normals: n.collect(),
            colors: c.into_rgba_u8().collect(),
            indices: i.into_u32().collect(),
        };
        let count = mesh.positions.len();
        let whole = mesh.normals.len() == count
            && mesh.colors.len() == count
            && mesh.indices.iter().all(|i| (*i as usize) < count);
        whole
            .then_some(mesh)
            .ok_or_else(|| bad(format!("`{name}` is not whole")))
    };
    names
        .iter()
        .map(|name| {
            let mut levels: [ShipMesh; SHIP_LEVELS] = Default::default();
            for (k, level) in levels.iter_mut().enumerate() {
                *level = read(&format!("{name}_lod{k}"))?;
            }
            Ok(levels)
        })
        .collect()
}
