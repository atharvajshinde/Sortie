//! Fewer vertices for the same triangles: vertices that are equal byte for
//! byte become one, so the GPU works each out once and reuses it.

use std::collections::HashMap;

use sortie_gl::{
    AttribKind, Buffer, BufferKind, BufferUsage, Gl, GlError, IndexType, VertexArray,
    VertexAttribute,
};

/// Joins equal vertices of `stride` bytes and points `indices` at what is
/// left. Triangles keep their order. An index past the end stays there.
pub(crate) fn weld(vertices: &[u8], stride: usize, indices: &mut [u32]) -> Vec<u8> {
    let mut kept = Vec::new();
    let mut at: HashMap<&[u8], u32> = HashMap::new();
    let places: Vec<u32> = vertices
        .chunks_exact(stride)
        .map(|v| {
            *at.entry(v).or_insert_with(|| {
                kept.extend_from_slice(v);
                (kept.len() / stride - 1) as u32
            })
        })
        .collect();
    for i in indices {
        *i = places.get(*i as usize).copied().unwrap_or(u32::MAX);
    }
    kept
}

/// A shape for shadow maps: places only, so corners that differ in normal or
/// texture are one vertex.
#[derive(Debug)]
pub(crate) struct ShadowShape {
    pub(crate) vao: VertexArray,
    _vbo: Buffer,
    _ibo: Buffer,
    pub(crate) index_count: usize,
}

impl ShadowShape {
    /// `vertices` begin with a position of three floats; `joints` says that
    /// three more floats, the joints of a skin, follow it.
    pub(crate) fn upload(
        gl: &Gl,
        vertices: &[u8],
        joints: bool,
        mut indices: Vec<u32>,
    ) -> Result<Self, GlError> {
        let stride = if joints { 24 } else { 12 };
        let kept = weld(vertices, stride, &mut indices);
        let mut vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Static)?;
        vbo.upload(&kept)?;
        let mut ibo = gl.create_buffer(BufferKind::Index, BufferUsage::Static)?;
        let bytes: Vec<u8> = indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        ibo.upload(&bytes)?;
        let floats = |location, offset| VertexAttribute {
            location,
            components: 3,
            kind: AttribKind::F32,
            offset,
        };
        let attributes = [floats(0, 0), floats(3, 12)];
        let vao = gl.create_vertex_array(
            &vbo,
            Some((&ibo, IndexType::U32)),
            stride,
            &attributes[..if joints { 2 } else { 1 }],
        )?;
        Ok(Self {
            vao,
            _vbo: vbo,
            _ibo: ibo,
            index_count: indices.len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn welding_keeps_every_triangle() {
        let vertices = [1_u8, 1, 2, 2, 1, 1, 3, 3, 2, 2];
        let mut indices = [0, 1, 3, 2, 4, 3];
        let before: Vec<&[u8]> = indices
            .iter()
            .map(|&i| &vertices[i as usize * 2..][..2])
            .collect();
        let kept = weld(&vertices, 2, &mut indices);
        assert_eq!(kept, [1, 1, 2, 2, 3, 3]);
        let after: Vec<&[u8]> = indices
            .iter()
            .map(|&i| &kept[i as usize * 2..][..2])
            .collect();
        assert_eq!(before, after);
    }
}
