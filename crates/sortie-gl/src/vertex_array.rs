//! Vertex array objects: how vertex buffers feed shader attributes.

use glow::HasContext;

use crate::buffer::{Buffer, BufferKind};
use crate::context::Gl;
use crate::error::{GlError, to_gl_i32};

/// Component type of a vertex attribute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttribKind {
    /// 32-bit float components.
    F32,
    /// Unsigned bytes normalised to `0.0..=1.0` (e.g. RGBA8 colours).
    U8Norm,
}

impl AttribKind {
    fn size_bytes(self) -> usize {
        match self {
            Self::F32 => 4,
            Self::U8Norm => 1,
        }
    }
}

/// One attribute within an interleaved vertex.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VertexAttribute {
    /// Attribute location (bound by name in [`crate::ProgramDesc`]).
    pub location: u32,
    /// Number of components, 1 to 4.
    pub components: u8,
    /// Component type.
    pub kind: AttribKind,
    /// Byte offset within the vertex.
    pub offset: usize,
}

/// A vertex array object.
///
/// It records which buffer feeds each attribute. An array with no
/// attributes is valid and is used for attribute-less draws that compute
/// positions from `gl_VertexID` (e.g. full-screen triangles).
#[derive(Debug)]
pub struct VertexArray {
    gl: Gl,
    pub(crate) raw: glow::VertexArray,
}

impl Gl {
    /// Creates a vertex array with no attributes.
    pub fn create_empty_vertex_array(&self) -> Result<VertexArray, GlError> {
        // SAFETY: (current) creating a VAO name has no other preconditions.
        let raw =
            unsafe { self.raw().create_vertex_array() }.map_err(|message| GlError::Create {
                kind: "vertex array",
                message,
            })?;
        Ok(VertexArray {
            gl: self.clone(),
            raw,
        })
    }

    /// Creates a vertex array reading interleaved vertices from `vertices`.
    ///
    /// Each attribute must fit within `stride` bytes.
    pub fn create_vertex_array(
        &self,
        vertices: &Buffer,
        stride: usize,
        attributes: &[VertexAttribute],
    ) -> Result<VertexArray, GlError> {
        if vertices.kind() != BufferKind::Vertex {
            return Err(GlError::Create {
                kind: "vertex array",
                message: "attribute source must be a vertex buffer".to_owned(),
            });
        }
        let stride_gl = to_gl_i32("vertex stride", stride)?;
        for a in attributes {
            let end = a.offset + usize::from(a.components) * a.kind.size_bytes();
            if !(1..=4).contains(&a.components) || end > stride {
                return Err(GlError::OutOfRange {
                    what: "vertex attribute layout",
                    value: end as u64,
                });
            }
        }
        let vao = self.create_empty_vertex_array()?;
        let gl = self.raw();
        // SAFETY: (current) (owned) `vao.raw` and `vertices.raw` are live; the
        // layout was validated above so every attribute lies inside a vertex;
        // the VAO is unbound again before returning.
        unsafe {
            gl.bind_vertex_array(Some(vao.raw));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vertices.raw));
            for a in attributes {
                let offset = to_gl_i32("attribute offset", a.offset)?;
                let size = i32::from(a.components);
                gl.enable_vertex_attrib_array(a.location);
                match a.kind {
                    AttribKind::F32 => gl.vertex_attrib_pointer_f32(
                        a.location,
                        size,
                        glow::FLOAT,
                        false,
                        stride_gl,
                        offset,
                    ),
                    AttribKind::U8Norm => gl.vertex_attrib_pointer_f32(
                        a.location,
                        size,
                        glow::UNSIGNED_BYTE,
                        true,
                        stride_gl,
                        offset,
                    ),
                }
            }
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
        }
        Ok(vao)
    }

    /// Draws `vertex_count` vertices as a triangle list.
    ///
    /// The program must already be bound ([`crate::Program::bind`]).
    pub fn draw_triangles(
        &self,
        vertex_array: &VertexArray,
        first: usize,
        vertex_count: usize,
    ) -> Result<(), GlError> {
        if vertex_count == 0 {
            return Ok(());
        }
        let first_gl = to_gl_i32("first vertex", first)?;
        let count_gl = to_gl_i32("vertex count", vertex_count)?;
        // SAFETY: (current) (owned) the VAO is live. Every enabled attribute
        // sources a GPU buffer object (no client-side arrays are ever set up),
        // so an out-of-range vertex can only read undefined *values*, never
        // host memory.
        unsafe {
            self.raw().bind_vertex_array(Some(vertex_array.raw));
            self.raw().draw_arrays(glow::TRIANGLES, first_gl, count_gl);
            self.raw().bind_vertex_array(None);
        }
        self.add_stats(1, (vertex_count / 3) as u64);
        Ok(())
    }
}

impl Drop for VertexArray {
    fn drop(&mut self) {
        // SAFETY: (current) (owned) the VAO is live and dropped exactly once.
        unsafe { self.gl.raw().delete_vertex_array(self.raw) };
    }
}
