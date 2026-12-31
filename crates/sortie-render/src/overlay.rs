//! Screen-space overlay batch: rectangles, anti-aliased lines and circles,
//! and distance-field text, all drawn in one draw call over the finished
//! frame.
//!
//! Every vertex carries a coverage term so one shader serves all shapes:
//! text reads its edge from the distance-field atlas, lines compute theirs
//! from a pixel distance interpolated across the stroke, and rectangles
//! sample the atlas's solid cell.

use sortie_gl::{
    AttribKind, BlendMode, Buffer, BufferKind, BufferUsage, CullMode, DepthMode, Filter, Gl,
    GlError, Program, ProgramDesc, Texture2d, TextureDesc, TextureFormat, Uniform, VertexArray,
    VertexAttribute, Wrap,
};

use crate::cinema::Lens;
use crate::color::Rgba8;
use crate::font::{Face, FontAtlas, UvRect};
use crate::logo::Logo;
use crate::pictures::{Pictures, Placed};
use crate::shaders;
use crate::ui::Rect;

const ATTR_POSITION: u32 = 0;
const ATTR_UV: u32 = 1;
const ATTR_COLOR: u32 = 2;
const ATTR_EDGE: u32 = 3;
/// position (2 x f32) + uv (2 x f32) + colour (4 x u8) + edge (3 x f32).
const STRIDE: usize = 32;
/// Half-width given to shapes that need no stroke edge: wide enough that the
/// stroke term is always 1.
const NO_STROKE: f32 = 1.0e4;
/// Distance-field threshold of a glyph's own outline.
const GLYPH_EDGE: f32 = 0.5;

/// CPU-side vertex list plus the GPU resources to draw it.
///
/// Usage per frame: [`Overlay::clear`], push shapes, then [`Overlay::draw`].
/// Coordinates are framebuffer pixels with the origin at the top-left. The
/// vertex storage is reused between frames, so steady-state frames do not
/// allocate.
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
    opacity: f32,
    /// Top and bottom that nothing queued now is drawn beyond.
    clip: Option<[f32; 2]>,
    /// Bends everything queued now, with the size of the screen.
    lens: Option<(Lens, [f32; 2])>,
    pictures: Pictures,
    /// Pictures of this frame, each with the vertices that lie under it.
    placed: Vec<(usize, Placed)>,
}

/// Errors creating the overlay.
#[derive(Debug, thiserror::Error)]
pub enum OverlayError {
    /// GPU resource creation failed.
    #[error(transparent)]
    Gl(#[from] GlError),
    /// The embedded font atlas did not decode.
    #[error(transparent)]
    Font(#[from] crate::font::FontError),
}

/// The part of a strip from `y[0]` to `y[1]` inside `clip`, with its share of
/// the picture coordinates `v`; `None` if nothing is left.
fn clipped(clip: [f32; 2], y: [f32; 2], v: [f32; 2]) -> Option<([f32; 2], [f32; 2])> {
    let cut = y.map(|e| e.clamp(clip[0], clip[1]));
    if cut[1] <= cut[0] {
        return None;
    }
    let at = |e: f32| v[0] + (v[1] - v[0]) * (e - y[0]) / (y[1] - y[0]);
    Some((cut, cut.map(at)))
}

impl Overlay {
    /// Decodes the font atlas and builds the overlay program.
    pub fn new(gl: &Gl) -> Result<Self, OverlayError> {
        let program = gl.create_program(&ProgramDesc {
            label: "overlay",
            vertex: shaders::OVERLAY_VERT,
            fragment: shaders::OVERLAY_FRAG,
            attributes: &[
                (ATTR_POSITION, "a_position"),
                (ATTR_UV, "a_uv"),
                (ATTR_COLOR, "a_color"),
                (ATTR_EDGE, "a_edge"),
            ],
            fragment_output: "frag_color",
        })?;
        let font = FontAtlas::load()?;
        let atlas_texture = gl.create_texture_2d(&TextureDesc {
            width: font.width,
            height: font.height,
            format: TextureFormat::R8,
            // Bilinear is what a distance field needs; no mipmaps, so small
            // text is not blurred by averaging distances across glyphs.
            filter: Filter::Linear,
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
                VertexAttribute {
                    location: ATTR_EDGE,
                    components: 3,
                    kind: AttribKind::F32,
                    offset: 20,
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
            vertices: Vec::with_capacity(STRIDE * 6 * 2048),
            vertex_count: 0,
            opacity: 1.0,
            clip: None,
            lens: None,
            pictures: Pictures::new(gl)?,
            placed: Vec::new(),
        })
    }

    /// The font metrics, for layout.
    pub fn font(&self) -> &FontAtlas {
        &self.font
    }

    /// Width of `text` at `size_px` pixels per em.
    pub fn text_width(&self, face: Face, size_px: f32, text: &str) -> f32 {
        self.font.text_width(face, size_px, text)
    }

    /// Discards all queued shapes.
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.vertex_count = 0;
        self.opacity = 1.0;
        self.clip = None;
        self.lens = None;
        self.placed.clear();
    }

    /// Waits for the files of pictures (for screenshots) or leaves their
    /// place empty until they are read (for play).
    pub fn set_patient(&mut self, patient: bool) {
        self.pictures.patient = patient;
    }

    /// Queues a part of a picture (left, top, right and bottom, as shares of
    /// it), over what is queued already and under what comes later.
    pub fn picture(&mut self, name: &str, rect: Rect, part: [f32; 4]) {
        let (mut rect, mut part) = (rect, part);
        if let Some(clip) = self.clip {
            let Some(([y0, y1], [v0, v1])) =
                clipped(clip, [rect.y, rect.bottom()], [part[1], part[3]])
            else {
                return;
            };
            (rect.y, rect.h) = (y0, y1 - y0);
            (part[1], part[3]) = (v0, v1);
        }
        let [x0, y0] = self.bent(rect.x, rect.y);
        let [x1, y1] = self.bent(rect.x + rect.w, rect.y + rect.h);
        (rect.x, rect.y, rect.w, rect.h) = (x0, y0, x1 - x0, y1 - y0);
        let placed = Placed {
            name: name.to_owned(),
            rect,
            part,
            opacity: self.opacity,
        };
        self.placed.push((self.vertex_count, placed));
    }

    /// Scales the opacity of everything queued from now on, until the next
    /// call or [`Overlay::clear`]. The HUD brightness setting uses it.
    pub fn set_opacity(&mut self, opacity: f32) {
        self.opacity = opacity.clamp(0.0, 1.0);
    }

    /// Cuts everything queued from now on off above `top` and below `bottom`,
    /// until the next call or [`Overlay::clear`]. For lists that scroll.
    pub fn set_clip(&mut self, clip: Option<[f32; 2]>) {
        self.clip = clip;
    }

    /// Bends everything queued from now on as `lens` bends the world on a
    /// screen of `size` pixels, until the next call or [`Overlay::clear`]. For
    /// what is fixed to the world or the cockpit.
    pub fn set_lens(&mut self, lens: Option<Lens>, size: [f32; 2]) {
        self.lens = lens.map(|l| (l, size));
    }

    /// Where the lens, if there is one, puts this pixel.
    fn bent(&self, x: f32, y: f32) -> [f32; 2] {
        let Some((lens, [w, h])) = self.lens else {
            return [x, y];
        };
        let [u, v] = lens.seen([x / w, y / h]);
        [u * w, v * h]
    }

    /// Queues a solid rectangle.
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Rgba8) {
        let uv = self.font.solid_uv();
        self.quad(x, y, w, h, uv, color, GLYPH_EDGE);
    }

    /// Queues a finished drawing with its top left corner at `x`, `y`.
    pub fn drawing(&mut self, x: f32, y: f32, logo: &Logo, color: Rgba8) {
        let left = x.round();
        let [r, g, b, a] = color.0;
        for run in &logo.runs {
            let alpha = (u32::from(a) * u32::from(run.alpha) / 255) as u8;
            self.rect(
                left + run.x as f32,
                y.round() + run.y as f32,
                run.width as f32,
                1.0,
                Rgba8([r, g, b, alpha]),
            );
        }
    }

    /// Queues a rectangle outline of thickness `t` drawn inside the bounds.
    pub fn rect_outline(&mut self, x: f32, y: f32, w: f32, h: f32, t: f32, color: Rgba8) {
        self.rect(x, y, w, t, color);
        self.rect(x, y + h - t, w, t, color);
        self.rect(x, y + t, t, h - 2.0 * t, color);
        self.rect(x + w - t, y + t, t, h - 2.0 * t, color);
    }

    /// Queues an anti-aliased line segment `width` pixels wide with square
    /// ends extended by half a pixel, so joined segments leave no gap.
    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: Rgba8) {
        let (dx, dy) = (x1 - x0, y1 - y0);
        let len = dx.hypot(dy);
        if len < 1.0e-3 {
            return;
        }
        let (ux, uy) = (dx / len, dy / len);
        let (nx, ny) = (-uy, ux);
        let half = width * 0.5;
        // One pixel of fringe each side for the coverage ramp.
        let e = half + 1.0;
        let ext = 0.5;
        let (ax, ay) = (x0 - ux * ext, y0 - uy * ext);
        let (bx, by) = (x1 + ux * ext, y1 + uy * ext);
        let uv = self.font.solid_uv();
        let a_pos = (ax + nx * e, ay + ny * e, e);
        let a_neg = (ax - nx * e, ay - ny * e, -e);
        let b_pos = (bx + nx * e, by + ny * e, e);
        let b_neg = (bx - nx * e, by - ny * e, -e);
        for (px, py, d) in [a_pos, b_pos, b_neg, a_pos, b_neg, a_neg] {
            self.vertex(px, py, uv.u0, uv.v0, color, [d, half, GLYPH_EDGE]);
        }
        self.vertex_count += 6;
    }

    /// Queues a polyline through `points`.
    pub fn polyline(&mut self, points: &[[f32; 2]], width: f32, color: Rgba8) {
        for pair in points.windows(2) {
            self.line(pair[0][0], pair[0][1], pair[1][0], pair[1][1], width, color);
        }
    }

    /// Queues an anti-aliased circle outline.
    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, width: f32, color: Rgba8) {
        // About 4 px per segment keeps the outline round at any radius.
        let segments = ((std::f32::consts::TAU * r / 4.0).ceil() as usize).clamp(12, 96);
        let mut prev = [cx + r, cy];
        for i in 1..=segments {
            let a = i as f32 / segments as f32 * std::f32::consts::TAU;
            let p = [cx + r * a.cos(), cy + r * a.sin()];
            self.line(prev[0], prev[1], p[0], p[1], width, color);
            prev = p;
        }
    }

    /// Queues a filled triangle. Its edges are not smoothed, so keep it small.
    pub fn triangle(&mut self, points: [[f32; 2]; 3], color: Rgba8) {
        let uv = self.font.solid_uv();
        let (u, v) = ((uv.u0 + uv.u1) * 0.5, (uv.v0 + uv.v1) * 0.5);
        for [x, y] in points {
            self.vertex(x, y, u, v, color, [0.0, NO_STROKE, GLYPH_EDGE]);
        }
        self.vertex_count += 3;
    }

    /// Queues one line of text. `y` is the top of the line box (the baseline
    /// sits `ascent * size_px` below it). Returns the x just past the text.
    pub fn text(
        &mut self,
        x: f32,
        y: f32,
        face: Face,
        size_px: f32,
        color: Rgba8,
        text: &str,
    ) -> f32 {
        let threshold = self.text_threshold(size_px);
        self.glyph_run(x, y, face, size_px, color, threshold, text)
    }

    /// Queues text over a soft halo `halo_px` wide, readable on any
    /// background. The halo is drawn first, from the same glyph quads with a
    /// lower distance threshold.
    #[allow(clippy::too_many_arguments)]
    pub fn text_halo(
        &mut self,
        x: f32,
        y: f32,
        face: Face,
        size_px: f32,
        color: Rgba8,
        halo: Rgba8,
        halo_px: f32,
        text: &str,
    ) -> f32 {
        let field_per_px = self.font.em_px / size_px.max(1.0) / (2.0 * self.font.spread_px);
        let halo_threshold = (GLYPH_EDGE - halo_px * field_per_px).max(0.02);
        self.glyph_run(x, y, face, size_px, halo, halo_threshold, text);
        self.text(x, y, face, size_px, color, text)
    }

    /// Text right-aligned so it ends at `right`.
    pub fn text_right(
        &mut self,
        right: f32,
        y: f32,
        face: Face,
        size_px: f32,
        color: Rgba8,
        text: &str,
    ) -> f32 {
        let w = self.text_width(face, size_px, text);
        self.text(right - w, y, face, size_px, color, text)
    }

    /// Uploads and draws everything queued since [`Overlay::clear`].
    pub fn draw(
        &mut self,
        gl: &Gl,
        viewport_width: u32,
        viewport_height: u32,
    ) -> Result<(), GlError> {
        if self.placed.is_empty() {
            self.pictures.rest();
        }
        if self.vertex_count == 0 {
            return Ok(());
        }
        self.vertex_buffer.upload(&self.vertices)?;
        gl.set_blend(BlendMode::Alpha);
        gl.set_depth(DepthMode::Disabled);
        gl.set_cull(CullMode::None);
        let viewport_px = [viewport_width as f32, viewport_height as f32];
        let mut first = 0;
        for (under, placed) in &self.placed {
            self.draw_shapes(gl, viewport_px, first, *under)?;
            self.pictures.draw(gl, viewport_px, placed)?;
            first = *under;
        }
        self.draw_shapes(gl, viewport_px, first, self.vertex_count)
    }

    /// Draws the uploaded vertices from `first` up to `end`.
    fn draw_shapes(
        &self,
        gl: &Gl,
        viewport_px: [f32; 2],
        first: usize,
        end: usize,
    ) -> Result<(), GlError> {
        if first == end {
            return Ok(());
        }
        self.atlas_texture.bind(0)?;
        let p = &self.program;
        p.set_i32(&self.u_atlas, 0);
        p.set_vec2(&self.u_viewport_px, viewport_px);
        p.bind();
        gl.draw_triangles(&self.vao, first, end - first)
    }

    /// Small text gets a slightly lower threshold: thin stems lose
    /// contrast below about 16 px once they are only one or two pixels wide.
    fn text_threshold(&self, size_px: f32) -> f32 {
        let field_per_px = self.font.em_px / size_px.max(1.0) / (2.0 * self.font.spread_px);
        let embolden_px = ((18.0 - size_px) / 18.0).clamp(0.0, 0.12);
        GLYPH_EDGE - embolden_px * field_per_px
    }

    #[allow(clippy::too_many_arguments)]
    fn glyph_run(
        &mut self,
        x: f32,
        y: f32,
        face: Face,
        size_px: f32,
        color: Rgba8,
        threshold: f32,
        text: &str,
    ) -> f32 {
        // Whole-pixel baseline keeps horizontal stems crisp at small sizes.
        let baseline = (y + self.font.ascent(face) * size_px).round();
        let mut pen = x.round();
        for ch in text.chars() {
            let g = *self.font.glyph(face, ch);
            if g.inked {
                let gx = pen + g.x0 * size_px;
                let gy = baseline + g.y0 * size_px;
                let gw = (g.x1 - g.x0) * size_px;
                let gh = (g.y1 - g.y0) * size_px;
                self.quad(gx, gy, gw, gh, g.uv, color, threshold);
            }
            pen += g.advance * size_px;
        }
        pen
    }

    #[allow(clippy::too_many_arguments)]
    fn quad(&mut self, x: f32, y: f32, w: f32, h: f32, uv: UvRect, color: Rgba8, threshold: f32) {
        let (x0, mut y0, x1, mut y1) = (x, y, x + w, y + h);
        let mut uv = uv;
        if let Some(clip) = self.clip {
            let Some((ys, vs)) = clipped(clip, [y0, y1], [uv.v0, uv.v1]) else {
                return;
            };
            [y0, y1] = ys;
            [uv.v0, uv.v1] = vs;
        }
        let corners = [
            (x0, y0, uv.u0, uv.v0),
            (x1, y0, uv.u1, uv.v0),
            (x1, y1, uv.u1, uv.v1),
            (x0, y0, uv.u0, uv.v0),
            (x1, y1, uv.u1, uv.v1),
            (x0, y1, uv.u0, uv.v1),
        ];
        for (px, py, u, v) in corners {
            self.vertex(px, py, u, v, color, [0.0, NO_STROKE, threshold]);
        }
        self.vertex_count += 6;
    }

    fn vertex(&mut self, x: f32, y: f32, u: f32, v: f32, color: Rgba8, edge: [f32; 3]) {
        // Rectangles are cut exactly before; small arrows only end here.
        let y = self.clip.map_or(y, |[top, bottom]| y.clamp(top, bottom));
        let [x, y] = self.bent(x, y);
        for f in [x, y, u, v] {
            self.vertices.extend_from_slice(&f.to_ne_bytes());
        }
        let [r, g, b, a] = color.0;
        let a = (f32::from(a) * self.opacity).round() as u8;
        self.vertices.extend_from_slice(&[r, g, b, a]);
        for f in edge {
            self.vertices.extend_from_slice(&f.to_ne_bytes());
        }
    }
}
