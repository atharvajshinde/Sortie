//! GPU buffers (vertex and index data).

use glow::HasContext;

use crate::context::Gl;
use crate::error::{GlError, to_gl_i32};

/// What a buffer holds, which decides its bind target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BufferKind {
    /// `GL_ARRAY_BUFFER`.
    Vertex,
    /// `GL_ELEMENT_ARRAY_BUFFER`.
    Index,
}

impl BufferKind {
    pub(crate) fn target(self) -> u32 {
        match self {
            Self::Vertex => glow::ARRAY_BUFFER,
            Self::Index => glow::ELEMENT_ARRAY_BUFFER,
        }
    }
}

/// Expected update pattern, passed to the driver as a usage hint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BufferUsage {
    /// Uploaded once, drawn many times.
    Static,
    /// Updated occasionally.
    Dynamic,
    /// Rewritten every frame.
    Stream,
}

impl BufferUsage {
    fn gl_enum(self) -> u32 {
        match self {
            Self::Static => glow::STATIC_DRAW,
            Self::Dynamic => glow::DYNAMIC_DRAW,
            Self::Stream => glow::STREAM_DRAW,
        }
    }
}

/// A GPU buffer object.
#[derive(Debug)]
pub struct Buffer {
    gl: Gl,
    pub(crate) raw: glow::Buffer,
    kind: BufferKind,
    usage: BufferUsage,
    len_bytes: usize,
}

impl Gl {
    /// Creates an empty buffer.
    pub fn create_buffer(&self, kind: BufferKind, usage: BufferUsage) -> Result<Buffer, GlError> {
        // SAFETY: (current) creating a buffer name has no other preconditions.
        let raw = unsafe { self.raw().create_buffer() }.map_err(|message| GlError::Create {
            kind: "buffer",
            message,
        })?;
        Ok(Buffer {
            gl: self.clone(),
            raw,
            kind,
            usage,
            len_bytes: 0,
        })
    }
}

impl Buffer {
    /// What the buffer holds.
    pub fn kind(&self) -> BufferKind {
        self.kind
    }

    /// Size of the current data store in bytes.
    pub fn len_bytes(&self) -> usize {
        self.len_bytes
    }

    /// Replaces the whole data store with `data`.
    ///
    /// This re-specifies storage (`glBufferData`), which also "orphans" the
    /// previous store so streaming uploads never stall on in-flight draws.
    ///
    /// Index buffers are bound through the currently bound vertex array, so
    /// this unbinds any vertex array first to avoid silently re-pointing one.
    pub fn upload(&mut self, data: &[u8]) -> Result<(), GlError> {
        to_gl_i32("buffer size", data.len())?;
        let gl = self.gl.raw();
        let target = self.kind.target();
        // SAFETY: (current) (owned) `self.raw` is live; `data` is a valid
        // slice whose length GL reads exactly.
        unsafe {
            if self.kind == BufferKind::Index {
                gl.bind_vertex_array(None);
            }
            gl.bind_buffer(target, Some(self.raw));
            gl.buffer_data_u8_slice(target, data, self.usage.gl_enum());
            gl.bind_buffer(target, None);
        }
        self.len_bytes = data.len();
        Ok(())
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        // SAFETY: (current) (owned) the buffer is live and dropped exactly once.
        unsafe { self.gl.raw().delete_buffer(self.raw) };
    }
}
