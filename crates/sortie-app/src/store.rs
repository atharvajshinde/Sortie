//! Small RON files in the player's config folder that survive crashes and
//! hand edits: written whole and renamed into place, and set aside rather
//! than overwritten when they cannot be read.

use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Reads `path`, or gives the default if it is missing or damaged. A damaged
/// file is kept beside it as `<name>.bad`.
pub fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return T::default(),
        Err(e) => {
            tracing::warn!("cannot read {}: {e}", path.display());
            return T::default();
        }
    };
    match ron::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            let bad = path.with_extension("ron.bad");
            tracing::warn!(
                "{} is damaged ({e}); kept as {}",
                path.display(),
                bad.display()
            );
            if let Err(e) = std::fs::rename(path, &bad) {
                tracing::warn!("could not set it aside: {e}");
            }
            T::default()
        }
    }
}

/// Writes `value` to `path`. Failure is logged, not fatal.
pub fn save<T: Serialize>(path: &Path, value: &T) {
    let write = || -> Result<(), Box<dyn std::error::Error>> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = ron::ser::to_string_pretty(value, ron::ser::PrettyConfig::default())?;
        let tmp = path.with_extension("ron.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    };
    if let Err(e) = write() {
        tracing::warn!("cannot save {}: {e}", path.display());
    }
}

/// Writes raw `bytes` to `path` via a temporary file and rename, so a crash
/// never leaves a half-written file behind.
pub fn save_bytes(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}
