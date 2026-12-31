//! Error types returned by `sortie-assets`.

use std::path::PathBuf;

/// Failure while loading or decoding a runtime glTF 2.0 (`.glb`) asset.
#[derive(Debug, thiserror::Error)]
pub enum AssetError {
    /// Reading a file from disk failed.
    #[error("I/O error on `{path}`: {source}")]
    Io {
        /// File being accessed.
        path: PathBuf,
        /// Underlying OS error.
        #[source]
        source: std::io::Error,
    },
    /// Parsing the glTF container or schema failed.
    #[error("failed to parse glTF `{label}`: {source}")]
    Gltf {
        /// Logical asset label or file path.
        label: String,
        /// Underlying parser error.
        #[source]
        source: gltf::Error,
    },
    /// The `.glb` binary chunk was missing or truncated.
    #[error("asset `{label}` has missing or out-of-bounds buffer data: {detail}")]
    InvalidBuffer {
        /// Logical asset label or file path.
        label: String,
        /// Specific failure description.
        detail: String,
    },
    /// A mesh primitive had invalid or unsupported geometry data.
    #[error("asset `{label}` has invalid primitive `{detail}`")]
    InvalidPrimitive {
        /// Logical asset label or file path.
        label: String,
        /// Specific failure description.
        detail: String,
    },
    /// Decoding an embedded PNG texture failed.
    #[error("failed to decode image `{image}` in `{label}`: {detail}")]
    ImageDecode {
        /// Logical asset label or file path.
        label: String,
        /// Embedded image name.
        image: String,
        /// Decoder error description.
        detail: String,
    },
    /// An embedded image used a MIME type that is not supported without extra codecs.
    #[error("unsupported embedded image format `{mime_type}` for `{image}` in `{label}`")]
    UnsupportedImageFormat {
        /// Logical asset label or file path.
        label: String,
        /// Embedded image name.
        image: String,
        /// Declared or sniffed MIME type.
        mime_type: String,
    },
    /// `cockpit_controls.ron` of a jet has a mistake.
    #[error("bad cockpit controls in `{path}`: {detail}")]
    CockpitControls {
        /// The file.
        path: PathBuf,
        /// What is wrong.
        detail: String,
    },
    /// `displays.ron` cannot be used.
    #[error("{path}: {detail}")]
    Displays {
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        detail: String,
    },

    /// The list of liveries of a jet is wrong.
    #[error("bad liveries in `{path}`: {detail}")]
    Liveries {
        /// The `liveries.ron` file.
        path: PathBuf,
        /// What is wrong with it.
        detail: String,
    },
}
