//! Batched 3D combat and atmospheric effects: tracers, missile smoke, flares,
//! fire/damage smoke, explosions, contrails and vapour.
//!
//! Renders in at most **2 draw calls** per frame, 3 with turbulent vapour (1 alpha-blended smoke/contrail
//! batch + 1 additive-blended incandescent tracer/flare/explosion batch) with
//! **0 bytes of texture memory** (analytic soft radial shader) and zero steady-
//! state heap allocations, staying well inside the Potato tier budget.

use glam::{Mat4, Vec3};
use sortie_gl::{
    AttribKind, BlendMode, Buffer, BufferKind, BufferUsage, CullMode, DepthMode, Gl, GlError,
    Program, ProgramDesc, Uniform, VertexArray, VertexAttribute,
};

use crate::atmosphere::QualityTier;
use crate::camera::CameraBasis;
use crate::color::Rgba8;
use crate::renderer::NOWHERE;
use crate::sky::SkyPalette;
use crate::vapor::{VaporLight, VaporMesh};

pub(crate) const EFFECTS_VERT: &str = include_str!("../../../data/shaders/effects.vert");
pub(crate) const EFFECTS_FRAG: &str = include_str!("../../../data/shaders/effects.frag");

pub(crate) const VAPOR_VERT: &str = include_str!("../../../data/shaders/vapor.vert");
pub(crate) const VAPOR_FRAG: &str = include_str!("../../../data/shaders/vapor.frag");

const ATTR_POSITION: u32 = 0;
const ATTR_UV: u32 = 1;
const ATTR_COLOR: u32 = 2;
const ATTR_FLOW: u32 = 3;
/// `a_position` (3×f32) + `a_uv` (2×f32) + `a_color` (4×u8) = 24 bytes.
const STRIDE: usize = 24;
/// Turbulent vapour adds `a_flow` (4×f32).
const VAPOR_STRIDE: usize = STRIDE + 16;

/// Camera-relative incandescent tracer ribbon streak.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TracerStreak {
    /// Tail point relative to camera in render Y-up metres.
    pub start_rel_m: Vec3,
    /// Head point relative to camera in render Y-up metres.
    pub end_rel_m: Vec3,
    /// Half-width in metres.
    pub half_width_m: f32,
    /// Luminous RGBA colour.
    pub color: Rgba8,
}

/// Camera-relative billboard particle (smoke puff, contrail, flare, fire or fireball).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BillboardParticle {
    /// Center position relative to camera in render Y-up metres.
    pub pos_rel_m: Vec3,
    /// Radius in metres.
    pub radius_m: f32,
    /// RGBA colour.
    pub color: Rgba8,
    /// True for additive incandescent glow (flares, fire, explosions); false for alpha smoke/contrails.
    pub additive: bool,
}

/// Piece of a flat band that faces the camera: a contrail or the smoke of a
/// missile between two of its points, or a stroke of lightning.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ribbon {
    /// Its two ends, relative to the camera, metres.
    pub ends_rel_m: [Vec3; 2],
    /// From the middle to the edge at each end, metres.
    pub sides_m: [Vec3; 2],
    /// Colour at each end. That of a contrail is multiplied by the light on it.
    pub colors: [Rgba8; 2],
    /// Glows by itself.
    pub additive: bool,
    /// Smoke, in the light of the other smoke and not of a contrail.
    pub smoke: bool,
}

/// Per-frame 3D effects payload attached to [`crate::scene::Scene`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EffectScene {
    /// Luminous gun tracer streaks.
    pub tracers: Vec<TracerStreak>,
    /// Billboards (smoke, contrails, flares, fire, explosions).
    pub particles: Vec<BillboardParticle>,
    /// Contrails, smoke of missiles and lightning, the most important first.
    pub ribbons: Vec<Ribbon>,
    /// Condensation, contrails and streaks of air.
    pub vapor: VaporMesh,
}

impl Ribbon {
    fn middle_rel_m(&self) -> Vec3 {
        0.5 * (self.ends_rel_m[0] + self.ends_rel_m[1])
    }
}

impl EffectScene {
    /// True when there are no effects to render this frame.
    pub fn is_empty(&self) -> bool {
        self.tracers.is_empty()
            && self.particles.is_empty()
            && self.ribbons.is_empty()
            && self.vapor.is_empty()
    }
}

/// What the air does to the effects of a frame.
pub struct EffectLight<'a> {
    /// Share of a thing at a place that clouds leave to be seen.
    pub seen: &'a dyn Fn(Vec3) -> f32,
    /// Colour of the light on smoke, 1 by day; fire and tracers have their own.
    pub smoke_tint: [f32; 3],
    /// Colour of a contrail in the light high up, as displayed.
    pub contrail_tint: [f32; 3],
    /// Share of light that the air lets through from a place.
    pub air: &'a dyn Fn(Vec3) -> f32,
}

impl std::fmt::Debug for EffectLight<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EffectLight")
            .field("smoke_tint", &self.smoke_tint)
            .finish_non_exhaustive()
    }
}

/// Maximum billboard particles per frame by quality tier (keeps Potato strictly inside budget).
pub fn max_particles_for_tier(tier: QualityTier) -> usize {
    match tier {
        QualityTier::Potato => 500,
        QualityTier::Medium => 1_200,
        QualityTier::High => 2_500,
    }
}

/// Maximum tracer ribbons per frame by quality tier.
pub fn max_tracers_for_tier(tier: QualityTier) -> usize {
    match tier {
        QualityTier::Potato => 180,
        QualityTier::Medium => 360,
        QualityTier::High => 600,
    }
}

/// Most pieces of ribbon per frame by quality tier.
pub fn max_ribbons_for_tier(tier: QualityTier) -> usize {
    match tier {
        QualityTier::Potato => 400,
        QualityTier::Medium => 900,
        QualityTier::High => 1_800,
    }
}

/// Maximum triangles of vapour per frame by quality tier.
pub fn max_vapor_triangles_for_tier(tier: QualityTier) -> usize {
    match tier {
        QualityTier::Potato => 900,
        QualityTier::Medium => 4_000,
        QualityTier::High => 8_000,
    }
}

/// Program and buffers of turbulent vapour.
#[derive(Debug)]
struct TurbulentPass {
    program: Program,
    u_view_proj: Uniform,
    u_sun_dir: Uniform,
    u_glow: Uniform,
    u_fine: Uniform,
    vbo: Buffer,
    vao: VertexArray,
    verts: Vec<u8>,
}

impl TurbulentPass {
    fn new(gl: &Gl) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label: "vapor",
            vertex: VAPOR_VERT,
            fragment: VAPOR_FRAG,
            attributes: &[
                (ATTR_POSITION, "a_position"),
                (ATTR_UV, "a_uv"),
                (ATTR_COLOR, "a_color"),
                (ATTR_FLOW, "a_flow"),
            ],
            fragment_output: "frag_color",
        })?;
        let vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Stream)?;
        let [position, uv, color] = COMMON_ATTRIBUTES;
        let flow = VertexAttribute {
            location: ATTR_FLOW,
            components: 4,
            kind: AttribKind::F32,
            offset: STRIDE,
        };
        let vao = gl.create_vertex_array(&vbo, None, VAPOR_STRIDE, &[position, uv, color, flow])?;
        Ok(Self {
            u_view_proj: program.uniform("u_view_proj"),
            u_sun_dir: program.uniform("u_sun_dir"),
            u_glow: program.uniform("u_glow"),
            u_fine: program.uniform("u_fine"),
            program,
            vbo,
            vao,
            verts: Vec::new(),
        })
    }

    /// Draws a triangle outside the picture; see [`NOWHERE`].
    fn warm_up(&mut self, gl: &Gl) -> Result<(), GlError> {
        self.program
            .set_mat4(&self.u_view_proj, &NOWHERE.to_cols_array());
        self.program.bind();
        self.vbo.upload(&[0; 3 * VAPOR_STRIDE])?;
        gl.set_blend(BlendMode::Alpha);
        gl.draw_triangles(&self.vao, 0, 3)
    }

    /// Draws `mesh`, with depth and culling set by the caller.
    fn draw(
        &mut self,
        gl: &Gl,
        mesh: &VaporMesh,
        light: &VaporLight,
        sun_dir: [f32; 3],
        view_proj: Mat4,
        tier: QualityTier,
    ) -> Result<(), GlError> {
        self.verts.clear();
        let max_vertices = max_vapor_triangles_for_tier(tier) * 3;
        for v in mesh.vertices.iter().take(max_vertices) {
            push_vertex(&mut self.verts, v.pos_rel_m, v.uv, light.color(v));
            for f in v.flow {
                self.verts.extend_from_slice(&f.to_ne_bytes());
            }
        }
        self.program
            .set_mat4(&self.u_view_proj, &view_proj.to_cols_array());
        self.program.set_vec3(&self.u_sun_dir, sun_dir);
        self.program.set_vec3(&self.u_glow, light.glow());
        let fine = tier != QualityTier::Potato;
        self.program
            .set_f32(&self.u_fine, f32::from(u8::from(fine)));
        self.program.bind();
        self.vbo.upload(&self.verts)?;
        gl.set_blend(BlendMode::Alpha);
        gl.draw_triangles(&self.vao, 0, self.verts.len() / VAPOR_STRIDE)
    }
}

/// Position, disc and colour, the same in both kinds of vertex.
const COMMON_ATTRIBUTES: [VertexAttribute; 3] = [
    VertexAttribute {
        location: ATTR_POSITION,
        components: 3,
        kind: AttribKind::F32,
        offset: 0,
    },
    VertexAttribute {
        location: ATTR_UV,
        components: 2,
        kind: AttribKind::F32,
        offset: 12,
    },
    VertexAttribute {
        location: ATTR_COLOR,
        components: 4,
        kind: AttribKind::U8Norm,
        offset: 20,
    },
];

/// GPU pass drawing all batched 3D effects in up to 3 draw calls.
#[derive(Debug)]
pub struct EffectsPass {
    program: Program,
    u_view_proj: Uniform,
    vbo: Buffer,
    vao: VertexArray,
    alpha_verts: Vec<u8>,
    additive_verts: Vec<u8>,
    /// Distance ahead, and which particle or, after those, ribbon it is.
    sorted_alpha: Vec<(f32, usize)>,
    turbulent: TurbulentPass,
    /// Whether the driver has finished the programs; see [`NOWHERE`].
    warm: bool,
}

impl EffectsPass {
    /// Compiles the effects shader and allocates reusable stream buffers.
    pub fn new(gl: &Gl) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label: "effects",
            vertex: EFFECTS_VERT,
            fragment: EFFECTS_FRAG,
            attributes: &[
                (ATTR_POSITION, "a_position"),
                (ATTR_UV, "a_uv"),
                (ATTR_COLOR, "a_color"),
            ],
            fragment_output: "frag_color",
        })?;
        let vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Stream)?;
        let vao = gl.create_vertex_array(&vbo, None, STRIDE, &COMMON_ATTRIBUTES)?;
        Ok(Self {
            warm: false,
            u_view_proj: program.uniform("u_view_proj"),
            program,
            vbo,
            vao,
            alpha_verts: Vec::with_capacity(STRIDE * 6 * 512),
            additive_verts: Vec::with_capacity(STRIDE * 6 * 512),
            sorted_alpha: Vec::with_capacity(512),
            turbulent: TurbulentPass::new(gl)?,
        })
    }

    /// Draws a triangle outside the picture with everything a fight will
    /// need, so that the first shot does not wait for the driver.
    fn warm_up(&mut self, gl: &Gl) -> Result<(), GlError> {
        gl.set_depth(DepthMode::TestOnly);
        gl.set_cull(CullMode::None);
        self.turbulent.warm_up(gl)?;
        self.program
            .set_mat4(&self.u_view_proj, &NOWHERE.to_cols_array());
        self.program.bind();
        self.vbo.upload(&[0; 3 * STRIDE])?;
        for blend in [BlendMode::Alpha, BlendMode::Additive] {
            gl.set_blend(blend);
            gl.draw_triangles(&self.vao, 0, 3)?;
        }
        Ok(())
    }

    /// Batches and renders `effects` using `camera` and `view_proj`. `seen` is
    /// how much of a place the clouds before it let through: they are drawn
    /// already and leave no depth.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        gl: &Gl,
        effects: &EffectScene,
        camera: &CameraBasis,
        sun_dir: [f32; 3],
        palette: &SkyPalette,
        view_proj: Mat4,
        tier: QualityTier,
        light: &EffectLight<'_>,
    ) -> Result<(), GlError> {
        let seen = light.seen;
        if !self.warm {
            self.warm = true;
            self.warm_up(gl)?;
        }
        if effects.is_empty() {
            return Ok(());
        }

        self.alpha_verts.clear();
        self.additive_verts.clear();
        self.sorted_alpha.clear();

        let cam_right = Vec3::from(camera.right);
        let cam_up = Vec3::from(camera.up);
        let cam_fwd = Vec3::from(camera.forward);

        let max_p = max_particles_for_tier(tier);
        let max_t = max_tracers_for_tier(tier);

        // Partition billboards: sort alpha smoke back-to-front; additive needs no sort.
        let mut add_count = 0usize;
        for (idx, p) in effects.particles.iter().enumerate() {
            let depth = p.pos_rel_m.dot(cam_fwd);
            if !(0.25..=45_000.0).contains(&depth) || p.radius_m <= 0.01 {
                continue;
            }
            if p.additive {
                if add_count < max_p {
                    let p = &veiled(p, seen);
                    push_billboard(&mut self.additive_verts, p, cam_right, cam_up);
                    add_count += 1;
                }
            } else if self.sorted_alpha.len() < max_p {
                self.sorted_alpha.push((depth, idx));
            }
        }
        let particles = effects.particles.len();
        let ribbons = effects.ribbons.iter().take(max_ribbons_for_tier(tier));
        for (idx, r) in ribbons.enumerate() {
            let [a, b] = r.ends_rel_m.map(|p| p.dot(cam_fwd));
            // The GPU clips what is partly behind the camera.
            if a.max(b) < 0.25 {
                continue;
            }
            if r.additive {
                let shows = seen(r.middle_rel_m()) * (light.air)(r.middle_rel_m());
                push_ribbon(
                    &mut self.additive_verts,
                    r,
                    r.colors.map(|c| fade(c, shows)),
                );
            } else {
                self.sorted_alpha.push((0.5 * (a + b), particles + idx));
            }
        }
        self.sorted_alpha
            .sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        for &(_, idx) in &self.sorted_alpha {
            if let Some(i) = idx.checked_sub(particles) {
                let r = &effects.ribbons[i];
                let shows = seen(r.middle_rel_m()) * (light.air)(r.middle_rel_m());
                let tint = if r.smoke {
                    light.smoke_tint
                } else {
                    light.contrail_tint
                };
                let lit = r.colors.map(|c| fade(tinted(c, tint), shows));
                push_ribbon(&mut self.alpha_verts, r, lit);
                continue;
            }
            let mut p = veiled(&effects.particles[idx], seen);
            p.color = tinted(p.color, light.smoke_tint);
            push_billboard(&mut self.alpha_verts, &p, cam_right, cam_up);
        }

        // Vapour hugs the jets, so it goes over the smoke unsorted.
        let light = VaporLight::new(&palette.light);
        let max_v = max_vapor_triangles_for_tier(tier) * 3;
        if !effects.vapor.turbulent {
            for v in effects.vapor.vertices.iter().take(max_v) {
                push_vertex(&mut self.alpha_verts, v.pos_rel_m, v.uv, light.color(v));
            }
        }

        // Append incandescent tracer streaks into the additive batch.
        for tr in effects.tracers.iter().take(max_t) {
            let color = fade(tr.color, seen(tr.end_rel_m));
            push_tracer(&mut self.additive_verts, &TracerStreak { color, ..*tr });
        }

        gl.set_depth(DepthMode::TestOnly);
        gl.set_cull(CullMode::None);
        self.program
            .set_mat4(&self.u_view_proj, &view_proj.to_cols_array());
        self.program.bind();

        // Pass 1: Alpha-blended smoke, dark explosion clouds and vapour.
        let alpha_vcount = self.alpha_verts.len() / STRIDE;
        if alpha_vcount > 0 {
            self.vbo.upload(&self.alpha_verts)?;
            gl.set_blend(BlendMode::Alpha);
            gl.draw_triangles(&self.vao, 0, alpha_vcount)?;
        }

        if effects.vapor.turbulent {
            let mesh = &effects.vapor;
            self.turbulent
                .draw(gl, mesh, &light, sun_dir, view_proj, tier)?;
            self.program.bind();
        }

        // Pass 2: Additive tracers, flares, rocket flames and explosion cores.
        let add_vcount = self.additive_verts.len() / STRIDE;
        if add_vcount > 0 {
            self.vbo.upload(&self.additive_verts)?;
            gl.set_blend(BlendMode::Additive);
            gl.draw_triangles(&self.vao, 0, add_vcount)?;
        }

        Ok(())
    }
}

fn fade(color: Rgba8, seen: f32) -> Rgba8 {
    let [r, g, b, a] = color.0;
    Rgba8([r, g, b, (f32::from(a) * seen).round() as u8])
}

fn tinted(mut color: Rgba8, tint: [f32; 3]) -> Rgba8 {
    for (c, t) in color.0.iter_mut().zip(tint) {
        *c = (f32::from(*c) * t).round() as u8;
    }
    color
}

fn veiled(p: &BillboardParticle, seen: &dyn Fn(Vec3) -> f32) -> BillboardParticle {
    // A flat picture right at the eye would cover all, even the cockpit.
    let clear = (p.pos_rel_m.length() - 2.5) / (2.5 + p.radius_m);
    BillboardParticle {
        color: fade(p.color, seen(p.pos_rel_m) * clear.clamp(0.0, 1.0)),
        ..*p
    }
}

fn push_vertex(buf: &mut Vec<u8>, pos: Vec3, uv: [f32; 2], color: Rgba8) {
    for f in [pos.x, pos.y, pos.z, uv[0], uv[1]] {
        buf.extend_from_slice(&f.to_ne_bytes());
    }
    buf.extend_from_slice(&color.0);
}

fn push_billboard(buf: &mut Vec<u8>, p: &BillboardParticle, cam_right: Vec3, cam_up: Vec3) {
    let rx = cam_right * p.radius_m;
    let ry = cam_up * p.radius_m;
    let p0 = p.pos_rel_m - rx - ry;
    let p1 = p.pos_rel_m + rx - ry;
    let p2 = p.pos_rel_m + rx + ry;
    let p3 = p.pos_rel_m - rx + ry;
    let c = p.color;
    push_vertex(buf, p0, [-1.0, -1.0], c);
    push_vertex(buf, p1, [1.0, -1.0], c);
    push_vertex(buf, p2, [1.0, 1.0], c);
    push_vertex(buf, p0, [-1.0, -1.0], c);
    push_vertex(buf, p2, [1.0, 1.0], c);
    push_vertex(buf, p3, [-1.0, 1.0], c);
}

/// Soft towards both edges, even along the middle.
fn push_ribbon(buf: &mut Vec<u8>, r: &Ribbon, colors: [Rgba8; 2]) {
    for (end, side) in [
        (0, -1.0),
        (0, 1.0),
        (1, 1.0),
        (0, -1.0),
        (1, 1.0),
        (1, -1.0),
    ] {
        let at = r.ends_rel_m[end] + r.sides_m[end] * side;
        push_vertex(buf, at, [side, 0.0], colors[end]);
    }
}

fn push_tracer(buf: &mut Vec<u8>, tr: &TracerStreak) {
    let dir = tr.end_rel_m - tr.start_rel_m;
    let len = dir.length();
    if len < 0.05 {
        return;
    }
    let mid = 0.5 * (tr.start_rel_m + tr.end_rel_m);
    let to_cam = (-mid).try_normalize().unwrap_or(Vec3::Z);
    let axis = dir / len;
    let side = axis
        .cross(to_cam)
        .try_normalize()
        .unwrap_or_else(|| axis.any_orthogonal_vector())
        * tr.half_width_m;
    let tail_col = Rgba8([
        tr.color.0[0],
        tr.color.0[1],
        tr.color.0[2],
        tr.color.0[3] / 4,
    ]);
    let head_col = tr.color;
    let p0 = tr.start_rel_m - side;
    let p1 = tr.start_rel_m + side;
    let p2 = tr.end_rel_m + side;
    let p3 = tr.end_rel_m - side;
    push_vertex(buf, p0, [-0.5, -0.9], tail_col);
    push_vertex(buf, p1, [0.5, -0.9], tail_col);
    push_vertex(buf, p2, [0.5, 0.2], head_col);
    push_vertex(buf, p0, [-0.5, -0.9], tail_col);
    push_vertex(buf, p2, [0.5, 0.2], head_col);
    push_vertex(buf, p3, [-0.5, 0.2], head_col);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn potato_caps_stay_well_within_budget() {
        // Max Potato effects: (500 alpha + 500 add + 180 tracers + 400 ribbons)
        // * 2 tris + 900 of vapour = 4,060 tris, 2 draw calls.
        let max_tris = (max_particles_for_tier(QualityTier::Potato) * 2
            + max_tracers_for_tier(QualityTier::Potato)
            + max_ribbons_for_tier(QualityTier::Potato))
            * 2
            + max_vapor_triangles_for_tier(QualityTier::Potato);
        assert!(
            max_tris < 4_500,
            "unexpectedly heavy Potato effect cap: {max_tris}"
        );
    }

    #[test]
    fn push_billboard_and_tracer_encode_24_byte_vertices() {
        let mut buf = Vec::new();
        let p = BillboardParticle {
            pos_rel_m: Vec3::new(0.0, 0.0, -50.0),
            radius_m: 3.0,
            color: Rgba8([255, 200, 100, 220]),
            additive: true,
        };
        push_billboard(&mut buf, &p, Vec3::X, Vec3::Y);
        assert_eq!(buf.len(), 6 * STRIDE);

        let tr = TracerStreak {
            start_rel_m: Vec3::new(0.0, 0.0, -40.0),
            end_rel_m: Vec3::new(0.0, 0.0, -60.0),
            half_width_m: 0.2,
            color: Rgba8([255, 220, 120, 255]),
        };
        push_tracer(&mut buf, &tr);
        assert_eq!(buf.len(), 12 * STRIDE);
    }
}
