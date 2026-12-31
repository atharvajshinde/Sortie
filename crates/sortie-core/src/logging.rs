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

/// Environment variable naming a file that takes the log instead of stderr.
/// Android shows nobody what a program writes to stderr.
pub const LOG_FILE_ENV: &str = "SORTIE_LOG";

/// Installs a formatted, human-readable logger on stderr, or in the file that
/// [`LOG_FILE_ENV`] names. The file is begun anew each time.
///
/// The filter is read from `RUST_LOG` (standard `tracing` directive syntax,
/// e.g. `RUST_LOG=sortie_gl=debug`) and falls back to [`DEFAULT_FILTER`].
pub fn init() -> Result<(), LoggingError> {
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILTER));
    let logger = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(true);
    let file = std::env::var_os(LOG_FILE_ENV).and_then(|p| std::fs::File::create(p).ok());
    let done = match file {
        Some(f) => logger
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(f))
            .try_init(),
        None => logger.with_writer(std::io::stderr).try_init(),
    };
    done.map_err(|_| LoggingError::AlreadyInitialised)
}
