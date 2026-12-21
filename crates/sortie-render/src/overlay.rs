//! Screen-space overlay batch: coloured rectangles and bitmap text drawn in
//! one draw call over the finished frame.

use sortie_gl::{
    AttribKind, BlendMode, Buffer, BufferKind, BufferUsage, CullMode, DepthMode, Filter, Gl,
    GlError, Program, ProgramDesc, Texture2d, TextureDesc, TextureFormat, Uniform, VertexArray,
    VertexAttribute, Wrap,
};

use crate::color::Rgba8;
use crate::font::{self, FontAtlas, UvRect};
use crate::shaders;

const ATTR_POSITION: u32 = 0;
const ATTR_UV: u32 = 1;
const ATTR_COLOR: u32 = 2;
/// position (2 x f32) + uv (2 x f32) + colour (4 x u8).
const STRIDE: usize = 20;

/// CPU-side vertex list plus the GPU resources to draw it.
///
/// Usage per frame: [`Overlay::clear`], push shapes with [`Overlay::rect`]
/// and [`Overlay::text`], then [`Overlay::draw`]. Coordinates are framebuffer
/// pixels with the origin at the top-left. The vertex storage is reused
/// between frames, so steady-state frames do not allocate.
#[derive(Debug)]
pub struct Overlay {
    program: Program,
    u_viewport_px: Uniform,
    u_atlas: Uniform,
    atlas_texture: Texture2d,
    font: FontAtlas,
    vertex_buffer: Buffer,
    vao: VertexArray,
    vertices: Vec<u8>,
    vertex_count: usize,
}

impl Overlay {
    /// Builds the font atlas and overlay program.
    pub fn new(gl: &Gl) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label: "overlay",
            vertex: shaders::OVERLAY_VERT,
            fragment: shaders::OVERLAY_FRAG,
            attributes: &[
                (ATTR_POSITION, "a_position"),
                (ATTR_UV, "a_uv"),
                (ATTR_COLOR, "a_color"),
            ],
            fragment_output: "frag_color",
        })?;
        let font = FontAtlas::build();
        let atlas_texture = gl.create_texture_2d(&TextureDesc {
            width: font.width,
            height: font.height,
            format: TextureFormat::R8,
            filter: Filter::Nearest,
            wrap: Wrap::Clamp,
            anisotropy: 1.0,
            data: Some(&font.pixels),
        })?;
        let vertex_buffer = gl.create_buffer(BufferKind::Vertex, BufferUsage::Stream)?;
        let vao = gl.create_vertex_array(
            &vertex_buffer,
            None,
            STRIDE,
            &[
                VertexAttribute {
                    location: ATTR_POSITION,
                    components: 2,
                    kind: AttribKind::F32,
                    offset: 0,
                },
                VertexAttribute {
                    location: ATTR_UV,
                    components: 2,
                    kind: AttribKind::F32,
                    offset: 8,
                },
                VertexAttribute {
                    location: ATTR_COLOR,
                    components: 4,
                    kind: AttribKind::U8Norm,
                    offset: 16,
                },
            ],
        )?;
        Ok(Self {
            u_viewport_px: program.uniform("u_viewport_px"),
            u_atlas: program.uniform("u_atlas"),
            program,
            atlas_texture,
            font,
            vertex_buffer,
            vao,
            vertices: Vec::with_capacity(STRIDE * 6 * 1024),
            vertex_count: 0,
        })
    }

    /// Discards all queued shapes.
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.vertex_count = 0;
    }

    /// Queues a solid rectangle.
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Rgba8) {
        let uv = self.font.white_uv();
        self.quad(x, y, w, h, uv, color);
    }

    /// Queues one line of text at integer `scale` (font pixels per screen
    /// pixel). Returns the x coordinate just past the last glyph.
    pub fn text(&mut self, x: f32, y: f32, scale: u32, color: Rgba8, text: &str) -> f32 {
        let s = scale.max(1) as f32;
        let gw = font::GLYPH_WIDTH as f32 * s;
        let gh = font::GLYPH_HEIGHT as f32 * s;
        let advance = font::ADVANCE as f32 * s;
        // Snap to whole pixels so nearest-filtered glyphs stay crisp.
        let mut pen = x.round();
        let y = y.round();
        for ch in text.chars() {
            if ch != ' ' {
                let uv = self.font.glyph_uv(ch);
                self.quad(pen, y, gw, gh, uv, color);
            }
            pen += advance;
        }
        pen
    }

    /// Queues text with a one-pixel drop shadow, for legibility over any
    /// background.
    pub fn shadowed_text(
        &mut self,
        x: f32,
        y: f32,
        scale: u32,
        color: Rgba8,
        shadow: Rgba8,
        text: &str,
    ) -> f32 {
        let off = scale.max(1) as f32;
        self.text(x + off, y + off, scale, shadow, text);
        self.text(x, y, scale, color, text)
    }

    /// Uploads and draws everything queued since [`Overlay::clear`].
    pub fn draw(
        &mut self,
        gl: &Gl,
        viewport_width: u32,
        viewport_height: u32,
    ) -> Result<(), GlError> {
        if self.vertex_count == 0 {
            return Ok(());
        }
        self.vertex_buffer.upload(&self.vertices)?;
        gl.set_blend(BlendMode::Alpha);
        gl.set_depth(DepthMode::Disabled);
        gl.set_cull(CullMode::None);
        self.atlas_texture.bind(0)?;
        let p = &self.program;
        p.set_i32(&self.u_atlas, 0);
        p.set_vec2(
            &self.u_viewport_px,
            [viewport_width as f32, viewport_height as f32],
        );
        p.bind();
        gl.draw_triangles(&self.vao, 0, self.vertex_count)
    }

    fn quad(&mut self, x: f32, y: f32, w: f32, h: f32, uv: UvRect, color: Rgba8) {
        let (x0, y0, x1, y1) = (x, y, x + w, y + h);
        let corners = [
            (x0, y0, uv.u0, uv.v0),
            (x1, y0, uv.u1, uv.v0),
            (x1, y1, uv.u1, uv.v1),
            (x0, y0, uv.u0, uv.v0),
            (x1, y1, uv.u1, uv.v1),
            (x0, y1, uv.u0, uv.v1),
        ];
        for (px, py, u, v) in corners {
            for f in [px, py, u, v] {
                self.vertices.extend_from_slice(&f.to_ne_bytes());
            }
            self.vertices.extend_from_slice(&color.0);
        }
        self.vertex_count += 6;
    }
}
