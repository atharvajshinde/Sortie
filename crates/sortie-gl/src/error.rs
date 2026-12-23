//! Error type for the GL layer.

/// Errors produced by the GL layer.
#[derive(Debug, thiserror::Error)]
pub enum GlError {
    /// The running context is older than the minimum Sortie supports.
    #[error(
        "unsupported GL version {found}; Sortie needs desktop OpenGL 3.3 or OpenGL ES 3.0 or newer"
    )]
    UnsupportedVersion {
        /// The `GL_VERSION` string reported by the driver.
        found: String,
    },

    /// The windowing layer reported that the GL context is not current.
    #[error("the GL context is not current on this thread")]
    ContextNotCurrent,

    /// The driver failed to allocate a GL object.
    #[error("failed to create GL {kind}: {message}")]
    Create {
        /// What kind of object was being created.
        kind: &'static str,
        /// Driver-provided detail.
        message: String,
    },

    /// A shader stage failed to compile.
    #[error("shader `{label}` ({stage}) failed to compile:\n{log}")]
    ShaderCompile {
        /// Program label given by the caller.
        label: String,
        /// `vertex` or `fragment`.
        stage: &'static str,
        /// Driver info log.
        log: String,
    },

    /// A program failed to link.
    #[error("program `{label}` failed to link:\n{log}")]
    ProgramLink {
        /// Program label given by the caller.
        label: String,
        /// Driver info log.
        log: String,
    },

    /// Data passed for an upload does not match the declared dimensions.
    #[error("{what}: expected {expected} bytes, got {actual}")]
    SizeMismatch {
        /// What was being uploaded.
        what: &'static str,
        /// Bytes required by the declared size and format.
        expected: usize,
        /// Bytes provided.
        actual: usize,
    },

    /// A dimension or count does not fit the range GL accepts.
    #[error("{what} out of range: {value}")]
    OutOfRange {
        /// What was out of range.
        what: &'static str,
        /// The offending value.
        value: u64,
    },

    /// `glGetError` reported an error after an operation.
    #[error("GL error 0x{code:04X} ({name}) after {label}")]
    Driver {
        /// Raw `GLenum` error code.
        code: u32,
        /// Symbolic name of the error code.
        name: &'static str,
        /// Operation after which the error was observed.
        label: String,
    },
}

/// Converts a host size into the `GLsizei`/`GLint` range.
pub(crate) fn to_gl_i32(what: &'static str, value: usize) -> Result<i32, GlError> {
    i32::try_from(value).map_err(|_| GlError::OutOfRange {
        what,
        value: value as u64,
    })
}

/// Symbolic name for a `glGetError` code.
pub(crate) fn error_name(code: u32) -> &'static str {
    match code {
        glow::INVALID_ENUM => "GL_INVALID_ENUM",
        glow::INVALID_VALUE => "GL_INVALID_VALUE",
        glow::INVALID_OPERATION => "GL_INVALID_OPERATION",
        glow::INVALID_FRAMEBUFFER_OPERATION => "GL_INVALID_FRAMEBUFFER_OPERATION",
        glow::OUT_OF_MEMORY => "GL_OUT_OF_MEMORY",
        _ => "unknown",
    }
}
