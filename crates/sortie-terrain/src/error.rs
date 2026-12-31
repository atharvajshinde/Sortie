//! Terrain errors.

use std::path::PathBuf;

/// Errors from loading, saving or validating terrain data.
#[derive(Debug, thiserror::Error)]
pub enum TerrainError {
    /// A filesystem failure.
    #[error("{path}: {source}")]
    Io {
        /// File concerned.
        path: PathBuf,
        /// Underlying error.
        source: std::io::Error,
    },
    /// An image could not be decoded or encoded.
    #[error("{path}: {message}")]
    Image {
        /// File concerned.
        path: PathBuf,
        /// What went wrong.
        message: String,
    },
    /// `terrain.ron` could not be parsed.
    #[error("{path}: {message}")]
    Description {
        /// File concerned.
        path: PathBuf,
        /// Parser message.
        message: String,
    },
    /// Data is well-formed but violates a terrain invariant.
    #[error("invalid terrain: {0}")]
    Invalid(String),
}

impl TerrainError {
    pub(crate) fn io(path: &std::path::Path, source: std::io::Error) -> Self {
        Self::Io {
            path: path.to_path_buf(),
            source,
        }
    }

    pub(crate) fn image(path: &std::path::Path, message: impl Into<String>) -> Self {
        Self::Image {
            path: path.to_path_buf(),
            message: message.into(),
        }
    }
}
