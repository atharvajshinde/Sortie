//! Grey-out, blackout and red-out over the finished picture.

use std::cell::Cell;

use sortie_gl::{
    BlendMode, CullMode, DepthMode, Gl, GlError, Program, ProgramDesc, Uniform, VertexArray,
    Viewport,
};

use crate::shaders;

/// Weakest effect worth drawing.
const LEAST: f32 = 0.02;

/// One blended full-screen triangle, drawn only while G affects the pilot.
#[derive(Debug)]
pub struct VisionPass {
    program: Program,
    u_effect: Uniform,
    u_aspect: Uniform,
    u_fog: Uniform,
    vao: VertexArray,
    /// Whether the driver has finished the program.
    warm: Cell<bool>,
}

impl VisionPass {
    pub fn new(gl: &Gl) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label: "vision",
            vertex: shaders::FULLSCREEN_VERT,
            fragment: shaders::VISION_FRAG,
            attributes: &[],
            fragment_output: "frag_color",
        })?;
        Ok(Self {
            u_effect: program.uniform("u_effect"),
            u_aspect: program.uniform("u_aspect"),
            u_fog: program.uniform("u_fog"),
            program,
            vao: gl.create_empty_vertex_array()?,
            warm: Cell::new(false),
        })
    }

    /// Whether to draw `effect`: if it changes the picture, and once unseen,
    /// so that the first hard turn does not wait for the driver.
    pub fn due(&self, effect: f32, fog: f32) -> bool {
        effect.abs() > LEAST || fog > LEAST || !self.warm.get()
    }

    /// Draws the veil for `effect`, `1` blackout to `-1` red-out, and over it
    /// `fog` on the glass, `0.0..=1.0`.
    pub fn draw(
        &self,
        gl: &Gl,
        width: u32,
        height: u32,
        effect: f32,
        fog: f32,
    ) -> Result<(), GlError> {
        self.warm.set(true);
        gl.set_viewport(Viewport::full(width, height))?;
        gl.set_blend(BlendMode::Alpha);
        gl.set_depth(DepthMode::Disabled);
        gl.set_cull(CullMode::None);
        self.program.bind();
        self.program
            .set_f32(&self.u_effect, effect.clamp(-1.0, 1.0));
        self.program
            .set_f32(&self.u_aspect, width as f32 / height.max(1) as f32);
        self.program.set_f32(&self.u_fog, fog.clamp(0.0, 1.0));
        gl.draw_triangles(&self.vao, 0, 3)
    }
}
