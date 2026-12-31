//! Quads for soft things in the sky: puffs, whiteout, shreds and rain. They
//! are laid out on the CPU relative to the camera, blended, and drawn in one
//! call (`cloud.vert`).

use glam::Vec3;
use sortie_gl::{
    AttribKind, BlendMode, Buffer, BufferKind, BufferUsage, CullMode, DepthMode, Gl, GlError,
    Program, ProgramDesc, VertexArray, VertexAttribute,
};

use crate::camera::CameraBasis;

const VERT: &str = include_str!("../../../data/shaders/cloud.vert");
const ATTR_POSITION: u32 = 0;
const ATTR_CORNER: u32 = 1;
const ATTR_PARAMS: u32 = 2;
/// Bytes per vertex: position (3 x f32), corner (2 x f32), params (4 x u8).
const STRIDE: usize = 24;

/// What a quad shows.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Look {
    /// Column and row in the atlas of puffs, or which curtain of rain.
    pub tile: [u8; 2],
    /// Strength, 0 to 1.
    pub fade: f32,
    /// Part of the even cloud round the camera.
    pub near: bool,
}

/// Quads collected for one draw call, the farthest first.
#[derive(Debug)]
pub(crate) struct CloudQuads {
    verts: Vec<u8>,
    vbo: Buffer,
    vao: VertexArray,
}

impl CloudQuads {
    pub(crate) fn new(gl: &Gl) -> Result<Self, GlError> {
        let vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Stream)?;
        let attribute = |location, components, kind, offset| VertexAttribute {
            location,
            components,
            kind,
            offset,
        };
        let vao = gl.create_vertex_array(
            &vbo,
            None,
            STRIDE,
            &[
                attribute(ATTR_POSITION, 3, AttribKind::F32, 0),
                attribute(ATTR_CORNER, 2, AttribKind::F32, 12),
                attribute(ATTR_PARAMS, 4, AttribKind::U8Norm, 20),
            ],
        )?;
        Ok(Self {
            verts: Vec::new(),
            vbo,
            vao,
        })
    }

    /// A program that colours such quads.
    pub(crate) fn program(gl: &Gl, label: &str, fragment: &str) -> Result<Program, GlError> {
        gl.create_program(&ProgramDesc {
            label,
            vertex: VERT,
            fragment,
            attributes: &[
                (ATTR_POSITION, "a_position"),
                (ATTR_CORNER, "a_corner"),
                (ATTR_PARAMS, "a_params"),
            ],
            fragment_output: "frag_color",
        })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.verts.is_empty()
    }

    /// Adds a quad by its corners relative to the camera, metres: bottom left
    /// and right, then top right and left.
    pub(crate) fn push(&mut self, corners: [Vec3; 4], look: Look) {
        const UV: [[f32; 2]; 4] = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
        let params = [
            look.tile[0],
            look.tile[1],
            (look.fade.clamp(0.0, 1.0) * 255.0).round() as u8,
            if look.near { 255 } else { 0 },
        ];
        for i in [0, 1, 2, 0, 2, 3] {
            let (at, uv) = (corners[i], UV[i]);
            for f in [at.x, at.y, at.z, uv[0], uv[1]] {
                self.verts.extend_from_slice(&f.to_ne_bytes());
            }
            self.verts.extend_from_slice(&params);
        }
    }

    /// Adds a quad that faces the camera at `rel` from it. Its half sizes are
    /// across the picture, along the ground and straight up, metres.
    pub(crate) fn push_facing(
        &mut self,
        camera: &CameraBasis,
        rel: Vec3,
        [wide, long, high]: [f32; 3],
        look: Look,
    ) {
        let right = Vec3::from_array(camera.right);
        let up = Vec3::from_array(camera.up);
        // A flat puff shows its full width from above and little from the side.
        let half = |v: Vec3, flat: f32| (flat * v.x.hypot(v.z)).hypot(high * v.y);
        let (across, along) = (right * half(right, wide), up * half(up, long));
        self.push(
            [
                rel - across - along,
                rel + across - along,
                rel + across + along,
                rel - across + along,
            ],
            look,
        );
    }

    /// Draws the quads collected so far with the bound program, blended and
    /// behind what is solid, and forgets them.
    pub(crate) fn draw(&mut self, gl: &Gl) -> Result<(), GlError> {
        self.vbo.upload(&self.verts)?;
        gl.set_blend(BlendMode::Alpha);
        gl.set_depth(DepthMode::TestOnly);
        gl.set_cull(CullMode::None);
        gl.draw_triangles(&self.vao, 0, self.verts.len() / STRIDE)?;
        self.verts.clear();
        Ok(())
    }
}
