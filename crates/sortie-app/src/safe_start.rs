//! Goes back to automatic quality when the game stopped while it started on a
//! better one. A phone ends a game that takes too much memory without a word,
//! and the menu to choose less would never come up again.

use std::path::{Path, PathBuf};

use crate::settings::{Quality, Settings};

/// Lies in the settings folder while the game starts.
const FILE: &str = "starting";
/// Once this many frames are drawn the start has worked.
const FRAMES: u64 = 120;

/// Watches over one start.
#[derive(Debug)]
pub struct SafeStart {
    mark: Option<PathBuf>,
}

impl SafeStart {
    /// Call before anything large is loaded.
    pub fn begin(config_dir: &Path, settings: &mut Settings) -> Self {
        let mark = config_dir.join(FILE);
        let better = |s: &Settings| matches!(s.quality, Quality::Medium | Quality::High);
        if mark.exists() && better(settings) {
            tracing::warn!("the last start did not finish: quality is automatic again");
            settings.quality = Quality::Automatic;
            settings.save(config_dir);
        }
        let wanted = better(settings);
        let written = wanted && std::fs::write(&mark, "").is_ok();
        if !written {
            remove(&mark);
        }
        Self {
            mark: written.then_some(mark),
        }
    }

    /// Call after every frame.
    pub fn drawn(&mut self, frames: u64) {
        if frames >= FRAMES {
            self.end();
        }
    }

    /// The start has worked, or the player ended it.
    pub fn end(&mut self) {
        if let Some(mark) = self.mark.take() {
            remove(&mark);
        }
    }
}

fn remove(mark: &Path) {
    if mark.exists()
        && let Err(e) = std::fs::remove_file(mark)
    {
        tracing::warn!("cannot remove {}: {e}", mark.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_that_never_finished_lowers_the_quality_once() {
        let dir = std::env::temp_dir().join(format!("sortie-safe-start-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("folder");
        let mut s = Settings {
            quality: Quality::High,
            ..Settings::default()
        };
        // The first start works.
        let mut start = SafeStart::begin(&dir, &mut s);
        assert!(dir.join(FILE).exists());
        start.drawn(FRAMES);
        assert!(!dir.join(FILE).exists());
        // The second is ended by the phone.
        drop(SafeStart::begin(&dir, &mut s));
        assert_eq!(s.quality, Quality::High);
        SafeStart::begin(&dir, &mut s);
        assert_eq!(s.quality, Quality::Automatic);
        assert!(!dir.join(FILE).exists());
        assert_eq!(Settings::load(&dir).quality, Quality::Automatic);
        std::fs::remove_dir_all(&dir).expect("clean up");
    }
}
