//! Process-wide `tracing` subscriber setup.

use tracing_subscriber::EnvFilter;

/// Errors raised while installing the global logger.
#[derive(Debug, thiserror::Error)]
pub enum LoggingError {
    /// A global subscriber was already installed (for example by a test harness).
    #[error("a global tracing subscriber is already installed")]
    AlreadyInitialised,
}

/// Default filter used when `RUST_LOG` is not set.
pub const DEFAULT_FILTER: &str = "info";

/// Installs a formatted, human-readable logger on stderr.
///
/// The filter is read from `RUST_LOG` (standard `tracing` directive syntax,
/// e.g. `RUST_LOG=sortie_gl=debug`) and falls back to [`DEFAULT_FILTER`].
pub fn init() -> Result<(), LoggingError> {
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILTER));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_target(true)
        .try_init()
        .map_err(|_| LoggingError::AlreadyInitialised)
}
