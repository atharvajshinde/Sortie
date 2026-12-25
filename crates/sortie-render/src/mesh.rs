//! Static meshes: the interleaved vertex format, CPU-side mesh data, and its
//! GPU upload.
//!
//! The vertex is 20 bytes: position as three `f32`, the normal as four signed
//! normalised bytes (the fourth is padding), and a linear albedo plus baked
//! ambient occlusion as four unsigned normalised bytes. Packing normals and
//! colours into bytes keeps vertex bandwidth low on Potato-tier hardware.

use std::f32::consts::TAU;

use sortie_gl::{
    AttribKind, Buffer, BufferKind, BufferUsage, Gl, GlError, IndexType, VertexArray,
    VertexAttribute,
};

/// Attribute location of [`Vertex::position`].
pub const ATTR_POSITION: u32 = 0;
/// Attribute location of [`Vertex::normal`].
pub const ATTR_NORMAL: u32 = 1;
/// Attribute location of [`Vertex::color`].
pub const ATTR_COLOR: u32 = 2;

/// Attribute names bound to the locations above, for `ProgramDesc`.
pub const ATTRIBUTE_BINDINGS: &[(u32, &str)] = &[
    (ATTR_POSITION, "a_position"),
    (ATTR_NORMAL, "a_normal"),
    (ATTR_COLOR, "a_color"),
];

/// One interleaved static-mesh vertex.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vertex {
    /// Object-space position in metres.
    pub position: [f32; 3],
    /// Unit normal, quantised to signed bytes (`-127..=127` maps to `-1..=1`).
    pub normal: [i8; 3],
    /// Linear albedo (rgb) and ambient occlusion (a), `0..=255` maps to `0..=1`.
    pub color: [u8; 4],
}

impl Vertex {
    /// Size of one vertex in the GPU buffer.
    pub const STRIDE: usize = 20;

    /// Builds a vertex from a float normal and a linear-light albedo + AO.
    pub fn new(position: [f32; 3], normal: [f32; 3], albedo_linear: [f32; 3], ao: f32) -> Self {
        Self {
            position,
            normal: normal.map(quantise_snorm8),
            color: [
                quantise_unorm8(albedo_linear[0]),
                quantise_unorm8(albedo_linear[1]),
                quantise_unorm8(albedo_linear[2]),
                quantise_unorm8(ao),
            ],
        }
    }

    pub(crate) fn write(&self, out: &mut Vec<u8>) {
        for c in self.position {
            out.extend_from_slice(&c.to_le_bytes());
        }
        out.extend(self.normal.map(|c| c.to_le_bytes()[0]));
        out.push(0);
        out.extend_from_slice(&self.color);
    }

    pub(crate) fn attributes() -> [VertexAttribute; 3] {
        [
            VertexAttribute {
                location: ATTR_POSITION,
                components: 3,
                kind: AttribKind::F32,
                offset: 0,
            },
            VertexAttribute {
                location: ATTR_NORMAL,
                components: 3,
                kind: AttribKind::I8Norm,
                offset: 12,
            },
            VertexAttribute {
                location: ATTR_COLOR,
                components: 4,
                kind: AttribKind::U8Norm,
                offset: 16,
            },
        ]
    }
}

fn quantise_snorm8(v: f32) -> i8 {
    // Clamped to the representable range first, so the cast cannot saturate
    // unexpectedly.
    (v.clamp(-1.0, 1.0) * 127.0).round() as i8
}

fn quantise_unorm8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// A triangle-list mesh in host memory.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MeshData {
    /// Vertices.
    pub vertices: Vec<Vertex>,
    /// Counter-clockwise triangles, three indices each.
    pub indices: Vec<u32>,
}

impl MeshData {
    /// Number of triangles.
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Smallest index type that addresses every vertex.
    pub fn index_type(&self) -> IndexType {
        if self.vertices.len() <= usize::from(u16::MAX) + 1 {
            IndexType::U16
        } else {
            IndexType::U32
        }
    }

    /// A torus around the Y axis, painted as a two-tone test object.
    ///
    /// `major_m` is the distance from the centre to the tube centre and
    /// `minor_m` the tube radius. The upper surface is olive drab and the
    /// underside a pale sky grey, divided where the surface normal is
    /// horizontal, like a period camouflage scheme. Ambient occlusion is
    /// darkest on the inner rim, where the hole hides most of the sky.
    pub fn livery_torus(major_m: f32, minor_m: f32, rings: u32, sides: u32) -> Self {
        // Linear albedos of the two paint colours (sRGB 86, 84, 58 and
        // 160, 166, 160), kept here as the M1 test palette.
        const UPPER: [f32; 3] = [0.093, 0.088, 0.042];
        const LOWER: [f32; 3] = [0.352, 0.381, 0.352];
        let rings = rings.max(3);
        let sides = sides.max(3);
        let mut mesh = Self::default();
        // One extra row and column duplicate the seam vertices so a future
        // texture mapping can wrap; normals there are identical.
        for i in 0..=rings {
            let u = i as f32 / rings as f32 * TAU;
            let (su, cu) = u.sin_cos();
            for j in 0..=sides {
                let v = j as f32 / sides as f32 * TAU;
                let (sv, cv) = v.sin_cos();
                let normal = [cu * cv, sv, su * cv];
                let r = major_m + minor_m * cv;
                let position = [r * cu, minor_m * sv, r * su];
                // Soft paint boundary over a narrow band either side of the
                // equator, avoiding a stair-stepped line on coarse meshes.
                let upper = smoothstep(-0.08, 0.08, sv);
                let albedo = std::array::from_fn(|k| LOWER[k] + (UPPER[k] - LOWER[k]) * upper);
                // cv = -1 on the inner rim, +1 on the outer.
                let ao = 0.62 + 0.38 * (0.5 + 0.5 * cv);
                mesh.vertices
                    .push(Vertex::new(position, normal, albedo, ao));
            }
        }
        let row = sides + 1;
        for i in 0..rings {
            for j in 0..sides {
                let a = i * row + j;
                let b = (i + 1) * row + j;
                // Winding is counter-clockwise seen from outside the tube.
                mesh.indices
                    .extend_from_slice(&[a, a + 1, b, b, a + 1, b + 1]);
            }
        }
        mesh
    }
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A mesh uploaded to the GPU.
#[derive(Debug)]
pub struct GpuMesh {
    vao: VertexArray,
    // Kept alive for the VAO, which references them.
    _vertices: Buffer,
    _indices: Buffer,
    index_count: usize,
}

impl GpuMesh {
    /// Uploads `mesh` as static data.
    pub fn upload(gl: &Gl, mesh: &MeshData) -> Result<Self, GlError> {
        let mut vertex_bytes = Vec::with_capacity(mesh.vertices.len() * Vertex::STRIDE);
        for v in &mesh.vertices {
            v.write(&mut vertex_bytes);
        }
        let index_type = mesh.index_type();
        let index_bytes: Vec<u8> = match index_type {
            IndexType::U16 => mesh
                .indices
                .iter()
                .flat_map(|&i| u16::try_from(i).unwrap_or(u16::MAX).to_le_bytes())
                .collect(),
            IndexType::U32 => mesh.indices.iter().flat_map(|i| i.to_le_bytes()).collect(),
        };
        let mut vertices = gl.create_buffer(BufferKind::Vertex, BufferUsage::Static)?;
        vertices.upload(&vertex_bytes)?;
        let mut indices = gl.create_buffer(BufferKind::Index, BufferUsage::Static)?;
        indices.upload(&index_bytes)?;
        let vao = gl.create_vertex_array(
            &vertices,
            Some((&indices, index_type)),
            Vertex::STRIDE,
            &Vertex::attributes(),
        )?;
        Ok(Self {
            vao,
            _vertices: vertices,
            _indices: indices,
            index_count: mesh.indices.len(),
        })
    }

    /// Draws the whole mesh with the currently bound program.
    pub fn draw(&self, gl: &Gl) -> Result<(), GlError> {
        gl.draw_indexed_triangles(&self.vao, 0, self.index_count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn torus() -> MeshData {
        MeshData::livery_torus(1.0, 0.35, 48, 24)
    }

    #[test]
    fn vertex_encoding_is_twenty_bytes_little_endian() {
        let v = Vertex::new([1.0, -2.0, 0.5], [0.0, -1.0, 0.0], [1.0, 0.5, 0.0], 0.25);
        let mut out = Vec::new();
        v.write(&mut out);
        assert_eq!(out.len(), Vertex::STRIDE);
        assert_eq!(&out[0..4], &1.0f32.to_le_bytes());
        assert_eq!(&out[4..8], &(-2.0f32).to_le_bytes());
        assert_eq!(out[12..16], [0, 0x81, 0, 0]); // -127 as two's complement
        assert_eq!(out[16..20], [255, 128, 0, 64]);
    }

    #[test]
    fn torus_topology() {
        let m = torus();
        assert_eq!(m.vertices.len(), 49 * 25);
        assert_eq!(m.triangle_count(), 48 * 24 * 2);
        assert!(m.indices.iter().all(|&i| (i as usize) < m.vertices.len()));
        assert_eq!(m.index_type(), IndexType::U16);
    }

    #[test]
    fn torus_normals_are_unit_and_point_outwards() {
        let (major, minor) = (1.0, 0.35);
        let m = MeshData::livery_torus(major, minor, 48, 24);
        for v in &m.vertices {
            let n = v.normal.map(|c| f32::from(c) / 127.0);
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            assert!((len - 1.0).abs() < 0.02, "normal length {len}");
            // Outward: from the nearest tube-centre point to the vertex.
            let p = v.position;
            let radial = (p[0] * p[0] + p[2] * p[2]).sqrt();
            let centre = [p[0] / radial * major, 0.0, p[2] / radial * major];
            let out = [p[0] - centre[0], p[1], p[2] - centre[2]];
            let dot = out[0] * n[0] + out[1] * n[1] + out[2] * n[2];
            assert!(dot > 0.9 * minor, "normal points inwards: {dot}");
        }
    }

    #[test]
    fn torus_triangles_wind_counter_clockwise_from_outside() {
        let m = torus();
        for tri in m.indices.as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|i| m.vertices[i as usize]);
            let e1 = sub(b.position, a.position);
            let e2 = sub(c.position, a.position);
            let face = cross(e1, e2);
            let n = a.normal.map(|c| f32::from(c) / 127.0);
            assert!(dot(face, n) > 0.0, "clockwise triangle {tri:?}");
        }
    }

    #[test]
    fn livery_is_dark_on_top_and_pale_underneath() {
        let m = torus();
        let top = m
            .vertices
            .iter()
            .max_by(|a, b| a.position[1].total_cmp(&b.position[1]));
        let bottom = m
            .vertices
            .iter()
            .min_by(|a, b| a.position[1].total_cmp(&b.position[1]));
        let (Some(top), Some(bottom)) = (top, bottom) else {
            panic!("empty mesh");
        };
        assert!(top.color[1] < 30);
        assert!(bottom.color[1] > 90);
    }

    fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
        [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
    }
    fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    }
    fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }
}
