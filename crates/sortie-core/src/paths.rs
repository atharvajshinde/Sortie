//! Locating Sortie's data directory.

use std::path::{Path, PathBuf};

/// Environment variable that overrides the data directory.
pub const DATA_DIR_ENV: &str = "SORTIE_DATA";

/// Finds the `data/` directory: `$SORTIE_DATA` if set, else the one that
/// belongs to the executable (see [`beside`]), else `./data`. The
/// executable's own data comes first: the current directory may be another
/// checkout, whose files an older or newer build cannot read. A candidate
/// counts only if it contains a `terrain/` directory, so a stray `data/`
/// elsewhere is not picked up by accident.
pub fn find_data_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(DATA_DIR_ENV) {
        return Some(PathBuf::from(dir));
    }
    std::env::current_exe()
        .map(|exe| beside(&exe))
        .unwrap_or_default()
        .into_iter()
        .chain([PathBuf::from("data")])
        .find(|c| c.join("terrain").is_dir())
}

/// Where the data of the program `exe` may be: `data/` in its own directory or
/// up to three above it (a release archive, and `target/{debug,release}/` in a
/// source checkout), then `../share/sortie` (an installed package).
fn beside(exe: &Path) -> Vec<PathBuf> {
    let above = || exe.ancestors().skip(1);
    let mut found: Vec<_> = above().take(4).map(|d| d.join("data")).collect();
    found.extend(above().nth(1).map(|d| d.join("share/sortie")));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_is_found_from_a_checkout_an_archive_and_a_package() {
        let has = |exe: &str, data: &str| beside(Path::new(exe)).contains(&PathBuf::from(data));
        assert!(has("/src/sortie/target/release/sortie", "/src/sortie/data"));
        assert!(has(
            "/games/sortie-0.1.0/sortie",
            "/games/sortie-0.1.0/data"
        ));
        assert!(has("/usr/bin/sortie", "/usr/share/sortie"));
        assert!(has("/app/bin/sortie-server", "/app/share/sortie"));
    }
}
