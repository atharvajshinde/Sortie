//! Locating Sortie's data directory.

use std::path::{Path, PathBuf};

/// Environment variable that overrides the data directory.
pub const DATA_DIR_ENV: &str = "SORTIE_DATA";

/// Finds the `data/` directory: `$SORTIE_DATA` if set, else `./data`, else
/// `data/` beside the executable or up to three directories above it (which
/// covers `target/{debug,release}/` in a source checkout). A candidate counts
/// only if it contains a `terrain/` directory, so a stray `data/` elsewhere is
/// not picked up by accident.
pub fn find_data_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(DATA_DIR_ENV) {
        return Some(PathBuf::from(dir));
    }
    let mut candidates = vec![PathBuf::from("data")];
    if let Ok(exe) = std::env::current_exe() {
        let mut dir = exe.parent().map(Path::to_path_buf);
        for _ in 0..4 {
            let Some(d) = dir else { break };
            candidates.push(d.join("data"));
            dir = d.parent().map(Path::to_path_buf);
        }
    }
    candidates.into_iter().find(|c| c.join("terrain").is_dir())
}
