//! What the player sees when Sortie cannot go on. Started from a desktop menu
//! there is no terminal, so the reason goes into a window and a file.

use std::backtrace::Backtrace;
use std::fmt::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use sdl2::messagebox::{MessageBoxFlag, show_simple_message_box};

const FILE: &str = "crash.txt";

/// Why the program ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// One or two sentences for the player.
    pub reason: String,
    /// Where it happened, for whoever repairs it.
    details: String,
}

/// Runs the program. An error or a panic in it becomes a [`Failure`].
pub fn guard<E: std::fmt::Display>(run: impl FnOnce() -> Result<(), E>) -> Result<(), Failure> {
    let caught = Arc::new(Mutex::new(None));
    let seen = Arc::clone(&caught);
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let failure = Failure {
            reason: "Sortie has crashed because of a fault in the program.".to_owned(),
            details: format!("{info}\n\n{}", Backtrace::force_capture()),
        };
        tracing::error!("{info}");
        // The first panic is the cause; others only follow from it.
        seen.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert(failure);
    }));
    let result = catch_unwind(AssertUnwindSafe(run));
    std::panic::set_hook(before);
    match result {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(Failure {
            reason: e.to_string(),
            details: String::new(),
        }),
        Err(_) => Err(caught
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .unwrap_or_else(|| Failure {
                reason: "Sortie has crashed.".to_owned(),
                details: String::new(),
            })),
    }
}

impl Failure {
    /// Writes the report into the player's folder and returns where it is.
    pub fn write(&self, config_dir: &Path) -> Option<PathBuf> {
        let mut text = format!(
            "Sortie {} on {} {}\n{}\n",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            self.reason
        );
        if !self.details.is_empty() {
            let _ = write!(text, "\n{}\n", self.details);
        }
        let path = config_dir.join(FILE);
        std::fs::create_dir_all(config_dir)
            .and_then(|()| std::fs::write(&path, text))
            .map_err(|e| tracing::warn!("no crash report: {e}"))
            .ok()
            .map(|()| path)
    }

    /// Shows the reason in a window of its own.
    pub fn show(&self, report: Option<&Path>) {
        let mut text = format!("Sortie had to stop.\n\n{}", self.reason);
        if let Some(p) = report {
            let _ = write!(text, "\n\nA report is in {}", p.display());
        }
        if let Err(e) = show_simple_message_box(MessageBoxFlag::ERROR, "Sortie", &text, None) {
            tracing::warn!("no error window: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_and_panics_leave_a_report() {
        assert_eq!(guard(|| Ok::<_, String>(())), Ok(()));
        let e = guard(|| Err::<(), _>("no data")).expect_err("error");
        assert_eq!(e.reason, "no data");

        let e = guard(|| -> Result<(), String> { panic!("wing fell off") }).expect_err("panic");
        assert!(e.reason.contains("crashed"));
        let dir = std::env::temp_dir().join(format!("sortie-crash-{}", std::process::id()));
        let path = e.write(&dir).expect("report");
        let text = std::fs::read_to_string(&path).expect("text");
        assert!(text.contains("wing fell off") && text.contains("crash.rs"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
