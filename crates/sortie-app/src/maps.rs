//! The maps the player can fly over, found in `data/terrain/`.

use std::path::{Path, PathBuf};

use sortie_terrain::TerrainDesc;

/// What the menus need to know about a map before it is loaded.
#[derive(Debug, Clone, PartialEq)]
pub struct MapInfo {
    /// Folder name, as missions refer to it.
    pub id: String,
    /// Display name.
    pub name: String,
    pub dir: PathBuf,
    /// Name of its airfield, if it has one.
    pub airfield: Option<String>,
    /// Lowest and highest ground, metres.
    pub height_range_m: (f64, f64),
}

/// Lists every readable map, by name. A broken one is skipped with a warning
/// so it cannot stop the game from starting.
pub fn discover(data_dir: &Path) -> Vec<MapInfo> {
    let Ok(entries) = std::fs::read_dir(data_dir.join("terrain")) else {
        return Vec::new();
    };
    let mut maps: Vec<MapInfo> = entries
        .flatten()
        .filter(|e| e.path().join("terrain.ron").is_file())
        .filter_map(|e| {
            let dir = e.path();
            let path = dir.join(sortie_terrain::desc::DESC_FILE);
            let desc = std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|t| TerrainDesc::parse(&t, &path).map_err(|e| e.to_string()));
            match desc {
                Ok(desc) => Some(MapInfo {
                    id: e.file_name().to_string_lossy().into_owned(),
                    airfield: desc
                        .airfields
                        .first()
                        .map(|a| a.name.split(" (").next().unwrap_or(&a.name).to_owned()),
                    height_range_m: (desc.heightfield.min_m, desc.heightfield.max_m),
                    name: desc.name,
                    dir,
                }),
                Err(e) => {
                    tracing::warn!("skipping map {}: {e}", dir.display());
                    None
                }
            }
        })
        .collect();
    maps.sort_by(|a, b| a.name.cmp(&b.name));
    maps
}
