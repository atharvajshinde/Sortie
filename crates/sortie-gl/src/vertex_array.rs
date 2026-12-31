//! Vertex array objects: how vertex (and index) buffers feed shader
//! attributes, plus the draw calls that use them.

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
    /// Signed bytes normalised to `-1.0..=1.0` (e.g. packed normals).
    I8Norm,
    /// Unsigned bytes converted to float without normalising (`0.0..=255.0`),
    /// e.g. small grid coordinates.
    U8,
    /// Unsigned 16-bit integers converted to float without normalising
    /// (`0.0..=65535.0`, exact), e.g. quantised heights.
    U16,
    /// Signed 16-bit integers normalised to `-1.0..=1.0`, e.g. directions.
    I16Norm,
}

impl AttribKind {
    fn size_bytes(self) -> usize {
        match self {
            Self::F32 => 4,
            Self::U8Norm | Self::I8Norm | Self::U8 => 1,
            Self::U16 | Self::I16Norm => 2,
        }
    }

    fn gl_type(self) -> (u32, bool) {
        match self {
            Self::F32 => (glow::FLOAT, false),
            Self::U8Norm => (glow::UNSIGNED_BYTE, true),
            Self::I8Norm => (glow::BYTE, true),
            Self::U8 => (glow::UNSIGNED_BYTE, false),
            Self::U16 => (glow::UNSIGNED_SHORT, false),
            Self::I16Norm => (glow::SHORT, true),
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

/// Index element type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexType {
    /// 16-bit indices (up to 65 536 vertices per mesh).
    U16,
    /// 32-bit indices (core in both GL 3.1 and GLES 3.0).
    U32,
}

impl IndexType {
    fn gl_enum(self) -> u32 {
        match self {
            Self::U16 => glow::UNSIGNED_SHORT,
            Self::U32 => glow::UNSIGNED_INT,
        }
    }

    /// Bytes per index.
    pub fn size_bytes(self) -> usize {
        match self {
            Self::U16 => 2,
            Self::U32 => 4,
        }
    }
}

/// A vertex array object.
///
/// It records which buffers feed each attribute and, optionally, the index
/// buffer. An array with no attributes is valid and is used for
/// attribute-less draws that compute positions from `gl_VertexID`.
#[derive(Debug)]
pub struct VertexArray {
    gl: Gl,
    pub(crate) raw: glow::VertexArray,
    index_type: Option<IndexType>,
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
            index_type: None,
        })
    }

    /// Creates a vertex array reading interleaved vertices from `vertices`
    /// and, if given, indices of the given type from an index buffer.
    ///
    /// Each attribute must fit within `stride` bytes.
    pub fn create_vertex_array(
        &self,
        vertices: &Buffer,
        indices: Option<(&Buffer, IndexType)>,
        stride: usize,
        attributes: &[VertexAttribute],
    ) -> Result<VertexArray, GlError> {
        if vertices.kind() != BufferKind::Vertex {
            return Err(GlError::Create {
                kind: "vertex array",
                message: "attribute source must be a vertex buffer".to_owned(),
            });
        }
        if let Some((ib, _)) = indices
            && ib.kind() != BufferKind::Index
        {
            return Err(GlError::Create {
                kind: "vertex array",
                message: "index source must be an index buffer".to_owned(),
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
        let mut vao = self.create_empty_vertex_array()?;
        vao.index_type = indices.map(|(_, t)| t);
        self.bind_vertex_array_raw(Some(vao.raw));
        let gl = self.raw();
        let mut offsets = Vec::with_capacity(attributes.len());
        for a in attributes {
            offsets.push(to_gl_i32("attribute offset", a.offset)?);
        }
        // SAFETY: (current) (owned) `vao.raw`, `vertices.raw` and the index
        // buffer are live; the layout was validated above so every attribute
        // lies inside a vertex. The element-array binding is recorded in the
        // VAO, which is bound (through the cache) above.
        unsafe {
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vertices.raw));
            if let Some((ib, _)) = indices {
                gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ib.raw));
            }
            for (a, offset) in attributes.iter().zip(offsets) {
                let (ty, normalized) = a.kind.gl_type();
                gl.enable_vertex_attrib_array(a.location);
                gl.vertex_attrib_pointer_f32(
                    a.location,
                    i32::from(a.components),
                    ty,
                    normalized,
                    stride_gl,
                    offset,
                );
            }
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
        }
        Ok(vao)
    }

    /// Creates a vertex array that reads one `stride` of `instances` for each
    /// copy drawn by [`Gl::draw_triangle_instances`]. The vertices of a copy
    /// come from `gl_VertexID`.
    pub fn create_instance_array(
        &self,
        instances: &Buffer,
        stride: usize,
        attributes: &[VertexAttribute],
    ) -> Result<VertexArray, GlError> {
        let vao = self.create_vertex_array(instances, None, stride, attributes)?;
        self.bind_vertex_array_raw(Some(vao.raw));
        for a in attributes {
            // SAFETY: (current) (owned) the VAO is live and bound. Divisors
            // are core in GL 3.3 and GLES 3.0, the least `meets_minimum`
            // lets through.
            unsafe { self.raw().vertex_attrib_divisor(a.location, 1) };
        }
        Ok(vao)
    }

    /// Re-points one attribute of `vertex_array` at `buffer`, starting
    /// `base_offset` bytes in, with the given stride. Used to draw many
    /// blocks of one large vertex buffer with a shared index buffer, which
    /// GL 3.1 / GLES 3.0 cannot do with a base-vertex draw.
    ///
    /// The caller guarantees the draws that follow read only vertices that
    /// lie inside `buffer` from `base_offset`; reads beyond the store are
    /// GPU-side and yield undefined values, never host memory.
    pub fn set_vertex_attribute_source(
        &self,
        vertex_array: &VertexArray,
        buffer: &Buffer,
        attribute: &VertexAttribute,
        stride: usize,
        base_offset: usize,
    ) -> Result<(), GlError> {
        if buffer.kind() != BufferKind::Vertex {
            return Err(GlError::Create {
                kind: "vertex attribute",
                message: "attribute source must be a vertex buffer".to_owned(),
            });
        }
        let end =
            attribute.offset + usize::from(attribute.components) * attribute.kind.size_bytes();
        if !(1..=4).contains(&attribute.components) || end > stride {
            return Err(GlError::OutOfRange {
                what: "vertex attribute layout",
                value: end as u64,
            });
        }
        let offset = to_gl_i32("attribute offset", base_offset + attribute.offset)?;
        if base_offset + end > buffer.len_bytes() {
            return Err(GlError::OutOfRange {
                what: "attribute base offset",
                value: base_offset as u64,
            });
        }
        let stride_gl = to_gl_i32("vertex stride", stride)?;
        self.bind_vertex_array_raw(Some(vertex_array.raw));
        let (ty, normalized) = attribute.kind.gl_type();
        let gl = self.raw();
        // SAFETY: (current) (owned) the VAO and buffer are live and the VAO is
        // bound; the attribute layout and offset were validated above.
        unsafe {
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer.raw));
            gl.enable_vertex_attrib_array(attribute.location);
            gl.vertex_attrib_pointer_f32(
                attribute.location,
                i32::from(attribute.components),
                ty,
                normalized,
                stride_gl,
                offset,
            );
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
        }
        Ok(())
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
        self.bind_vertex_array_raw(Some(vertex_array.raw));
        // SAFETY: (current) (owned) the VAO is live and bound. Every enabled
        // attribute sources a GPU buffer object (no client-side arrays are
        // ever set up), so an out-of-range vertex can only read undefined
        // *values*, never host memory.
        unsafe { self.raw().draw_arrays(glow::TRIANGLES, first_gl, count_gl) };
        self.add_stats(1, (vertex_count / 3) as u64);
        Ok(())
    }

    /// Draws `instances` copies of `vertex_count` vertices as triangle lists,
    /// with an array from [`Gl::create_instance_array`].
    ///
    /// The program must already be bound ([`crate::Program::bind`]).
    pub fn draw_triangle_instances(
        &self,
        vertex_array: &VertexArray,
        vertex_count: usize,
        instances: usize,
    ) -> Result<(), GlError> {
        if vertex_count == 0 || instances == 0 {
            return Ok(());
        }
        let count_gl = to_gl_i32("vertex count", vertex_count)?;
        let instances_gl = to_gl_i32("instance count", instances)?;
        self.bind_vertex_array_raw(Some(vertex_array.raw));
        // SAFETY: (current) (owned) as in `draw_triangles`; instances past
        // the end of the buffer read undefined values, never host memory.
        unsafe {
            self.raw()
                .draw_arrays_instanced(glow::TRIANGLES, 0, count_gl, instances_gl)
        };
        self.add_stats(1, (vertex_count / 3 * instances) as u64);
        Ok(())
    }

    /// Draws `index_count` indices, starting at index `first_index`, from the
    /// vertex array's index buffer as a triangle list.
    ///
    /// The program must already be bound ([`crate::Program::bind`]).
    pub fn draw_indexed_triangles(
        &self,
        vertex_array: &VertexArray,
        first_index: usize,
        index_count: usize,
    ) -> Result<(), GlError> {
        let Some(index_type) = vertex_array.index_type else {
            return Err(GlError::Create {
                kind: "indexed draw",
                message: "vertex array has no index buffer".to_owned(),
            });
        };
        if index_count == 0 {
            return Ok(());
        }
        let count_gl = to_gl_i32("index count", index_count)?;
        let offset_gl = to_gl_i32("index offset", first_index * index_type.size_bytes())?;
        self.bind_vertex_array_raw(Some(vertex_array.raw));
        // SAFETY: (current) (owned) the VAO is live and bound and records a
        // live index buffer. Indices are read from that GPU buffer at a byte
        // offset, not from host memory.
        unsafe {
            self.raw()
                .draw_elements(glow::TRIANGLES, count_gl, index_type.gl_enum(), offset_gl)
        };
        self.add_stats(1, (index_count / 3) as u64);
        Ok(())
    }
}

impl Drop for VertexArray {
    fn drop(&mut self) {
        crate::state::forget(&self.gl.inner.cache.vertex_array, self.raw);
        // SAFETY: (current) (owned) the VAO is live and dropped exactly once.
        unsafe { self.gl.raw().delete_vertex_array(self.raw) };
    }
}
