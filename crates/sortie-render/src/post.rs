//! Final image pass: FXAA on Medium and High, reduced 3D resolution with
//! AMD's FSR 1 upscaling, motion blur, the canopy's bending and glare, and
//! cinema mode.
//!
//! When a pass is active the 3D scene is drawn into an offscreen target,
//! then one full-screen triangle writes it to whatever framebuffer the caller
//! had bound; the HUD and menus are drawn afterwards at full resolution. When
//! the resolution scale is below 1, the scene and this pass are drawn at the
//! reduced size, and two more triangles stretch and sharpen the picture. On
//! Potato at scale 1 the scene is drawn straight to the output, so the
//! pass costs nothing until the frame time demands it.

use std::time::Duration;

use sortie_gl::{
    BlendMode, ColorTarget, CullMode, DepthMode, Gl, GlError, Program, ProgramDesc, RenderTarget,
    TargetBinding, Texture2d, Uniform, VertexArray, Viewport,
};

use crate::atmosphere::QualityTier;
use crate::canopy::{CanopyUniforms, CanopyView};
use crate::cinema::{CinemaUniforms, CinemaView, Glow};
use crate::lit::{FAR_PLANE_M, NEAR_PLANE_M};
use crate::motion::{MAX_JETS, Motion};
use crate::shaders;

const FULLSCREEN_VERT: &str = include_str!("../../../data/shaders/fullscreen.vert");
const POST_FRAG: &str = include_str!("../../../data/shaders/post.frag");
const EASU_FRAG: &str = include_str!("../../../data/shaders/fsr1_easu.frag");
const RCAS_FRAG: &str = include_str!("../../../data/shaders/fsr1_rcas.frag");
/// Sharpening after the upscale, 1 being the most. AMD's default of 0.87 gives
/// our pictures more fine contrast than they have at full resolution.
const SHARPNESS: f32 = 0.5;

/// Frame time the resolution controller aims for (60 Hz), in milliseconds.
pub const TARGET_FRAME_MS: f32 = 1000.0 / 60.0;
/// Lowest scale the controller chooses by itself.
pub const MIN_SCALE: f32 = 0.6;
/// Lowest scale the player can choose.
pub const MIN_FIXED_SCALE: f32 = 0.4;
/// Scale change per controller step.
const SCALE_STEP: f32 = 0.05;
/// Smoothing of the frame-cost average (weight of the newest frame).
const COST_SMOOTHING: f32 = 0.1;

/// What the final pass does on a tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostMode {
    /// Draw the scene straight to the output unless the scale drops.
    Direct,
    /// Fast approximate anti-aliasing at full resolution.
    Fxaa,
    /// Anti-aliasing and the High-tier colour grade.
    Graded,
}

impl PostMode {
    /// Medium and High anti-alias; Potato scales resolution instead.
    pub fn for_tier(tier: QualityTier) -> Self {
        match tier {
            QualityTier::Potato => Self::Direct,
            QualityTier::Medium => Self::Fxaa,
            QualityTier::High => Self::Graded,
        }
    }

    /// `u_mode` in post.frag.
    fn number(self) -> f32 {
        match self {
            Self::Direct => 0.0,
            Self::Fxaa => 1.0,
            Self::Graded => 3.0,
        }
    }
}

/// Dynamic resolution controller: an average of recent frame cost moves
/// the scale in steps, down quickly when over budget and up slowly when
/// well under it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScaleController {
    scale: f32,
    cost_ms: Option<f32>,
    cooldown_s: f32,
}

impl Default for ScaleController {
    fn default() -> Self {
        Self {
            scale: 1.0,
            cost_ms: None,
            cooldown_s: 0.0,
        }
    }
}

impl ScaleController {
    /// Current scale in `MIN_SCALE..=1`.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Feeds one frame: its GPU time when timer queries work, the time
    /// since the previous frame, and the frame time to aim for.
    ///
    /// Without GPU time the frame interval stands in for the cost. It
    /// cannot show headroom under vsync, so the scale is then raised only
    /// by slow probing while frames arrive on time; a probe that misses
    /// steps straight back down.
    pub fn observe(&mut self, gpu: Option<Duration>, interval: Duration, target_ms: f32) {
        let ms = gpu.unwrap_or(interval).as_secs_f32() * 1000.0;
        let avg = match self.cost_ms {
            Some(a) => a + (ms - a) * COST_SMOOTHING,
            None => ms,
        };
        self.cost_ms = Some(avg);
        self.cooldown_s -= interval.as_secs_f32();
        if self.cooldown_s > 0.0 {
            return;
        }
        let (raise_below, raise_cooldown_s) = if gpu.is_some() {
            (0.75, 1.5)
        } else {
            (1.04, 4.0)
        };
        if avg > target_ms * 1.08 && self.scale > MIN_SCALE {
            self.scale = (self.scale - SCALE_STEP).max(MIN_SCALE);
            self.cooldown_s = 0.4;
        } else if avg < target_ms * raise_below && self.scale < 1.0 {
            self.scale = (self.scale + SCALE_STEP).min(1.0);
            self.cooldown_s = raise_cooldown_s;
        }
    }
}

/// The final image pass and its offscreen target.
#[derive(Debug)]
pub struct PostPass {
    /// By [`Look::number`]. All but the first, which has nothing, are compiled
    /// by [`PostPass::prepare`] when first needed.
    programs: [Option<PostProgram>; 8],
    /// Made with the programs of cinema mode.
    glow: Option<Glow>,
    vao: VertexArray,
    target: Option<RenderTarget>,
    upscale: Upscale,
    dlss_requested: bool,
    dlss: Option<Reconstruction>,
    controller: ScaleController,
    fixed_scale: Option<f32>,
    /// Whether the driver has prepared the upscaling.
    warm: bool,
    /// Set by `begin` when the scene goes offscreen this frame.
    active: Option<Active>,
}

#[derive(Debug)]
struct Reconstruction {
    engine: sortie_gl::Dlss,
    inputs: PostProgram,
    phase: usize,
    jitter: [f32; 2],
    fresh: bool,
}

/// What the final pass does besides anti-aliasing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Look {
    /// Motion blur.
    pub blurred: bool,
    /// The bending, glare and drops of the canopy.
    pub canopy: bool,
    /// The lens, glare, grade and grain of cinema mode.
    pub cinema: bool,
}

impl Look {
    fn number(self) -> usize {
        usize::from(self.blurred) + 2 * usize::from(self.canopy) + 4 * usize::from(self.cinema)
    }

    fn numbered(i: usize) -> Self {
        Self {
            blurred: i & 1 != 0,
            canopy: i & 2 != 0,
            cinema: i & 4 != 0,
        }
    }

    /// Everything in `self` is in `all` too.
    fn is_within(self, all: Self) -> bool {
        self.number() & !all.number() == 0
    }
}

#[derive(Debug)]
struct PostProgram {
    program: Program,
    u_scene: Uniform,
    u_depth: Uniform,
    u_texel: Uniform,
    u_uv_scale: Uniform,
    u_mode: Uniform,
    blur: Option<BlurUniforms>,
    canopy: Option<CanopyUniforms>,
    cinema: Option<CinemaUniforms>,
}

impl PostProgram {
    fn new(gl: &Gl, look: Look) -> Result<Self, GlError> {
        Self::compile(gl, look, false)
    }

    fn compile(gl: &Gl, look: Look, dlss: bool) -> Result<Self, GlError> {
        let Look {
            blurred,
            canopy,
            cinema,
        } = look;
        let mut fragment = String::new();
        if dlss {
            fragment += "#define DLSS_INPUTS 1\n";
        }
        if blurred {
            fragment += &format!("#define MOTION_BLUR 1\n#define MAX_JETS {MAX_JETS}\n");
        }
        if canopy {
            fragment += "#define CANOPY 1\n";
            fragment += shaders::CANOPY_FRAG;
        }
        if cinema {
            fragment += "#define CINEMA 1\n";
            fragment += shaders::CINEMA_FRAG;
        }
        fragment += POST_FRAG;
        let program = gl.create_program(&ProgramDesc {
            label: match (blurred, canopy, cinema) {
                (false, false, false) => "post",
                (true, false, false) => "post-motion-blur",
                (false, true, false) => "post-canopy",
                (true, true, false) => "post-canopy-motion-blur",
                (false, false, true) => "post-cinema",
                (true, false, true) => "post-cinema-motion-blur",
                (false, true, true) => "post-cinema-canopy",
                (true, true, true) => "post-cinema-canopy-motion-blur",
            },
            // Both need to know how much of the sun shows.
            vertex: if canopy || cinema {
                shaders::CANOPY_POST_VERT
            } else {
                FULLSCREEN_VERT
            },
            fragment: &fragment,
            attributes: &[],
            fragment_output: if dlss { "frag_color[0]" } else { "frag_color" },
        })?;
        Ok(Self {
            u_scene: program.uniform("u_scene"),
            u_depth: program.uniform("u_depth"),
            u_texel: program.uniform("u_texel"),
            u_uv_scale: program.uniform("u_uv_scale"),
            u_mode: program.uniform("u_mode"),
            blur: blurred.then(|| BlurUniforms::new(&program)),
            canopy: canopy.then(|| CanopyUniforms::new(&program)),
            cinema: cinema.then(|| CinemaUniforms::new(&program)),
            program,
        })
    }
}

/// Uniforms that only the final pass with motion blur has.
#[derive(Debug)]
struct BlurUniforms {
    u_planes: Uniform,
    u_tan_half_fov: Uniform,
    u_shutter: Uniform,
    u_in_cockpit: Uniform,
    u_world_prev: Uniform,
    u_jet_count: Uniform,
    u_jets: Vec<(Uniform, Uniform, Uniform, Uniform)>,
}

impl BlurUniforms {
    fn new(p: &Program) -> Self {
        Self {
            u_planes: p.uniform("u_planes"),
            u_tan_half_fov: p.uniform("u_tan_half_fov"),
            u_shutter: p.uniform("u_shutter"),
            u_in_cockpit: p.uniform("u_in_cockpit"),
            u_world_prev: p.uniform("u_world_prev"),
            u_jet_count: p.uniform("u_jet_count"),
            u_jets: (0..MAX_JETS)
                .map(|i| {
                    (
                        p.uniform(&format!("u_jet_local[{i}]")),
                        p.uniform(&format!("u_jet_prev[{i}]")),
                        p.uniform(&format!("u_jet_center[{i}]")),
                        p.uniform(&format!("u_jet_half[{i}]")),
                    )
                })
                .collect(),
        }
    }

    fn apply(&self, p: &Program, m: &Motion, shutter: f32) {
        p.set_vec2(&self.u_planes, [NEAR_PLANE_M, FAR_PLANE_M]);
        p.set_vec2(&self.u_tan_half_fov, m.tan_half_fov);
        p.set_f32(&self.u_shutter, shutter);
        p.set_f32(&self.u_in_cockpit, if m.in_cockpit { 1.0 } else { 0.0 });
        p.set_mat4(&self.u_world_prev, &m.world_to_previous.to_cols_array());
        p.set_i32(&self.u_jet_count, m.jets.len() as i32);
        for ((u_local, u_prev, u_center, u_half), jet) in self.u_jets.iter().zip(&m.jets) {
            p.set_mat4(u_local, &jet.local.to_cols_array());
            p.set_mat4(u_prev, &jet.prev.to_cols_array());
            p.set_vec3(u_center, jet.center.to_array());
            p.set_vec3(u_half, jet.half.to_array());
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Active {
    output: TargetBinding,
    width: u32,
    height: u32,
    mode: PostMode,
}

/// FSR 1: stretches a picture of reduced size to the full one and sharpens it.
#[derive(Debug)]
struct Upscale {
    easu: Program,
    easu_scene: Uniform,
    u_input: Uniform,
    u_step: Uniform,
    rcas: Program,
    rcas_scene: Uniform,
    u_sharpen: Uniform,
    u_grain: Uniform,
    /// The scene after anti-aliasing and the rest, still at the reduced size
    /// in the corner. Made only when something needs it.
    finished: Option<ColorTarget>,
    /// The stretched picture, when it is still to be sharpened.
    stretched: Option<ColorTarget>,
}

impl Upscale {
    fn new(gl: &Gl) -> Result<Self, GlError> {
        let easu = gl.create_program(&ProgramDesc {
            label: "fsr1-easu",
            vertex: FULLSCREEN_VERT,
            fragment: EASU_FRAG,
            attributes: &[],
            fragment_output: "frag_color",
        })?;
        let rcas = gl.create_program(&ProgramDesc {
            label: "fsr1-rcas",
            vertex: FULLSCREEN_VERT,
            fragment: &format!(
                "#define UPSCALED 1\n{}{RCAS_FRAG}{POST_FRAG}",
                shaders::CINEMA_FRAG
            ),
            attributes: &[],
            fragment_output: "frag_color",
        })?;
        Ok(Self {
            easu_scene: easu.uniform("u_scene"),
            u_input: easu.uniform("u_input"),
            u_step: easu.uniform("u_step"),
            easu,
            rcas_scene: rcas.uniform("u_scene"),
            u_sharpen: rcas.uniform("u_sharpen"),
            u_grain: rcas.uniform("u_grain"),
            rcas,
            finished: None,
            stretched: None,
        })
    }

    /// Makes the pictures in between for an output of `width` x `height`.
    fn fit(
        &mut self,
        gl: &Gl,
        (width, height): (u32, u32),
        finished: bool,
        stretched: bool,
    ) -> Result<(), GlError> {
        for (slot, needed) in [
            (&mut self.finished, finished),
            (&mut self.stretched, stretched),
        ] {
            let fits = slot
                .as_ref()
                .is_some_and(|t| t.width() == width && t.height() == height);
            if needed && !fits {
                *slot = Some(gl.create_color_target(width, height)?);
            }
        }
        Ok(())
    }

    /// Draws the picture in the corner of `source`, `input` texels large, to
    /// all of `output`, `size` pixels large. With `last` it goes through
    /// `stretched` and gets that sharpening and grain.
    fn draw(
        &self,
        gl: &Gl,
        vao: &VertexArray,
        (source, input): (&Texture2d, (u32, u32)),
        (output, size): (TargetBinding, (u32, u32)),
        last: Option<(f32, [f32; 2])>,
    ) -> Result<(), GlError> {
        let last = last.zip(self.stretched.as_ref());
        match last {
            Some((_, stretched)) => gl.bind_color_target(stretched),
            None => gl.restore_target(output),
        }
        gl.set_viewport(Viewport::full(size.0, size.1))?;
        let (w, h) = (input.0 as f32, input.1 as f32);
        self.easu.bind();
        source.bind(0)?;
        self.easu.set_i32(&self.easu_scene, 0);
        self.easu.set_vec2(&self.u_input, [w, h]);
        self.easu
            .set_vec2(&self.u_step, [w / size.0 as f32, h / size.1 as f32]);
        gl.draw_triangles(vao, 0, 3)?;
        let Some(((sharpness, grain), stretched)) = last else {
            return Ok(());
        };
        gl.restore_target(output);
        self.rcas.bind();
        stretched.color().bind(0)?;
        self.rcas.set_i32(&self.rcas_scene, 0);
        self.rcas.set_f32(&self.u_sharpen, sharpness);
        self.rcas.set_vec2(&self.u_grain, grain);
        gl.draw_triangles(vao, 0, 3)
    }
}

impl PostPass {
    /// Compiles the pass; the target is created on first use.
    pub fn new(gl: &Gl) -> Result<Self, GlError> {
        let mut plain = Some(PostProgram::new(gl, Look::default())?);
        Ok(Self {
            programs: std::array::from_fn(|i| if i == 0 { plain.take() } else { None }),
            glow: None,
            vao: gl.create_empty_vertex_array()?,
            target: None,
            upscale: Upscale::new(gl)?,
            dlss_requested: std::env::var("SORTIE_DLSS").as_deref() == Ok("1"),
            dlss: None,
            controller: ScaleController::default(),
            fixed_scale: None,
            warm: false,
            active: None,
        })
    }

    /// Compiles what frames with this look or less of it need, so that no
    /// frame waits for it.
    pub fn prepare(&mut self, gl: &Gl, wanted: Look) -> Result<(), GlError> {
        for i in 0..self.programs.len() {
            let look = Look::numbered(i);
            if look.is_within(wanted) && self.programs[i].is_none() {
                self.programs[i] = Some(PostProgram::new(gl, look)?);
            }
        }
        if wanted.cinema && self.glow.is_none() {
            self.glow = Some(Glow::new(gl)?);
        }
        Ok(())
    }

    /// Pins the 3D resolution scale (clamped to `MIN_FIXED_SCALE..=1`). With
    /// `None` the controller sets it on Potato and on phones, and it is 1
    /// elsewhere.
    pub fn set_fixed_scale(&mut self, scale: Option<f32>) {
        self.fixed_scale = scale.map(|s| s.clamp(MIN_FIXED_SCALE, 1.0));
    }

    /// Resolution scale the next frame will use on `tier`.
    pub fn scale(&self, tier: QualityTier) -> f32 {
        self.fixed_scale.unwrap_or(match tier {
            QualityTier::Potato => self.controller.scale(),
            // The screen of a phone has more pixels than its GPU can keep up with.
            _ if cfg!(target_os = "android") => self.controller.scale(),
            QualityTier::Medium | QualityTier::High => 1.0,
        })
    }

    /// Feeds the dynamic resolution controller with a finished frame.
    pub fn observe(&mut self, gpu: Option<Duration>, interval: Duration, target_ms: f32) {
        self.controller.observe(gpu, interval, target_ms);
    }

    /// Starts a frame of `width` x `height` output pixels. Binds the
    /// offscreen target when this tier needs the pass and returns the size
    /// the 3D scene should be drawn at. `cinema` needs the pass on any tier.
    pub fn begin(
        &mut self,
        gl: &Gl,
        width: u32,
        height: u32,
        tier: QualityTier,
        cinema: bool,
    ) -> Result<(u32, u32), GlError> {
        self.active = None;
        let mode = PostMode::for_tier(tier);
        let eligible = self.dlss_requested
            && mode != PostMode::Direct
            && !cinema
            && width >= 320
            && height >= 180;
        if !eligible
            || self
                .target
                .as_ref()
                .is_none_or(|t| (t.width(), t.height()) != (width, height))
        {
            self.dlss = None;
        }
        if eligible && self.dlss.is_none() {
            let input = [width, height].map(|n| (n as f32 * (2. / 3.)).round() as u32);
            if let Some(engine) = sortie_gl::Dlss::new(gl, input, [width, height])
                && let Ok(inputs) = PostProgram::compile(
                    gl,
                    Look {
                        blurred: true,
                        ..Default::default()
                    },
                    true,
                )
            {
                self.dlss = Some(Reconstruction {
                    engine,
                    inputs,
                    phase: 0,
                    jitter: [0.; 2],
                    fresh: true,
                });
                tracing::info!("DLSS Quality initialized: {input:?} to {width}x{height}");
            } else {
                tracing::warn!("DLSS unavailable, using configured resolution");
                self.dlss_requested = false;
            }
        }
        let scale = if self.dlss.is_some() {
            2. / 3.
        } else {
            self.scale(tier)
        };
        let whole = mode == PostMode::Direct && scale >= 1.0 && !cinema;
        // The resolution may drop at any time in flight: be ready for it.
        let warm_up = !self.warm && mode == PostMode::Direct && self.fixed_scale.is_none();
        if whole && !warm_up {
            return Ok((width, height));
        }
        let output = gl.current_target();
        // The target is sized for the full output and reused at any scale.
        let fits = self
            .target
            .as_ref()
            .is_some_and(|t| t.width() == width && t.height() == height);
        if !fits {
            self.target = Some(gl.create_render_target(width, height)?);
        }
        if warm_up {
            self.warm_up(gl, width, height, output)?;
            if whole {
                return Ok((width, height));
            }
        }
        let w = ((width as f32 * scale).round() as u32).max(1);
        let h = ((height as f32 * scale).round() as u32).max(1);
        gl.bind_render_target(self.target.as_ref());
        self.active = Some(Active {
            output,
            width: w,
            height: h,
            mode,
        });
        Ok((w, h))
    }

    pub(crate) fn jitter(&mut self) -> Option<[f32; 2]> {
        let d = self.dlss.as_mut()?;
        // Eight centered Halton samples in render pixels.
        const SAMPLES: [[f32; 2]; 8] = [
            [0., -1. / 6.],
            [-0.25, 1. / 6.],
            [0.25, -7. / 18.],
            [-0.375, -1. / 18.],
            [0.125, 5. / 18.],
            [-0.125, -5. / 18.],
            [0.375, 1. / 18.],
            [-0.4375, 7. / 18.],
        ];
        d.jitter = SAMPLES[d.phase];
        d.phase = (d.phase + 1) % SAMPLES.len();
        Some(d.jitter)
    }

    /// Draws the upscaling once, so that the driver has it ready before the
    /// first frame that needs it. What it draws is drawn over.
    fn warm_up(
        &mut self,
        gl: &Gl,
        width: u32,
        height: u32,
        output: TargetBinding,
    ) -> Result<(), GlError> {
        self.warm = true;
        let Some(target) = &self.target else {
            return Ok(());
        };
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::Disabled);
        gl.set_cull(CullMode::None);
        self.upscale.draw(
            gl,
            &self.vao,
            (target.color(), (1, 1)),
            (output, (width, height)),
            None,
        )
    }

    /// The offscreen target of the frame begun last, if it has one.
    pub fn target(&self) -> Option<&RenderTarget> {
        self.target.as_ref().filter(|_| self.active.is_some())
    }

    /// Ends the 3D part of the frame: writes the offscreen image to the
    /// caller's framebuffer at full size. Does nothing when `begin` drew
    /// straight to the output. `blur` is the frame's motion and how much of
    /// the frame the shutter stays open for, `0..=1`. Blur, `canopy` and
    /// `cinema` are left out unless [`PostPass::prepare`] was called for them.
    pub(crate) fn end(
        &mut self,
        gl: &Gl,
        width: u32,
        height: u32,
        blur: Option<(&Motion, f32)>,
        canopy: Option<&CanopyView>,
        cinema: Option<&CinemaView>,
    ) -> Result<(), GlError> {
        let (Some(a), Some(target)) = (self.active.take(), self.target.as_ref()) else {
            return Ok(());
        };
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::Disabled);
        gl.set_cull(CullMode::None);
        let reduced = (a.width, a.height) != (width, height);
        // On Potato nothing comes between the scene and the upscale.
        let finish = !reduced
            || a.mode != PostMode::Direct
            || blur.is_some()
            || canopy.is_some()
            || cinema.is_some();
        // Potato goes without sharpening: it costs a pass over every pixel and
        // brought the picture no closer to one at full resolution.
        let sharpness = if a.mode == PostMode::Direct {
            0.0
        } else {
            SHARPNESS
        };
        // Without that pass the grain comes before the upscale, a little coarser.
        let grain = cinema.map_or([0.0; 2], |c| c.grain(height));
        let last = (sharpness > 0.0).then_some((sharpness, grain));
        let grain_now = if reduced && last.is_some() {
            [0.0; 2]
        } else {
            grain
        };
        if reduced {
            self.upscale
                .fit(gl, (width, height), finish, last.is_some())?;
        }
        if let (Some(_), Some(glow)) = (cinema, &mut self.glow) {
            glow.draw(gl, &self.vao, target, (a.width, a.height))?;
        }
        let finished = self.upscale.finished.as_ref().filter(|_| reduced && finish);
        if finish {
            match finished {
                Some(t) => gl.bind_color_target(t),
                None => gl.restore_target(a.output),
            }
            gl.set_viewport(Viewport::full(a.width, a.height))?;
        }
        if finish {
            let wanted = Look {
                blurred: blur.is_some_and(|(_, shutter)| shutter > 0.),
                canopy: canopy.is_some(),
                cinema: cinema.is_some(),
            };
            let Some(post) = self.programs[wanted.number()]
                .as_ref()
                .or(self.programs[0].as_ref())
            else {
                return Ok(());
            };
            let p = &post.program;
            p.bind();
            if post.blur.is_some() || post.canopy.is_some() || post.cinema.is_some() {
                target.bind_depth(1)?;
                p.set_i32(&post.u_depth, 1);
            }
            if let (Some((motion, shutter)), Some(u)) = (blur, &post.blur) {
                u.apply(p, motion, shutter);
            }
            if let (Some(view), Some(u)) = (canopy, &post.canopy) {
                u.apply(p, view);
            }
            if let (Some(view), Some(u), Some(glow)) = (cinema, &post.cinema, &self.glow) {
                glow.bind(2)?;
                u.apply(p, view, 2, grain_now);
            }
            target.color().bind(0)?;
            p.set_i32(&post.u_scene, 0);
            let (tw, th) = (target.width() as f32, target.height() as f32);
            p.set_vec2(&post.u_texel, [1.0 / tw, 1.0 / th]);
            p.set_vec2(
                &post.u_uv_scale,
                [a.width as f32 / tw, a.height as f32 / th],
            );
            // Let temporal reconstruction handle edges without a preceding FXAA pass.
            p.set_f32(
                &post.u_mode,
                if self.dlss.is_some() {
                    -a.mode.number()
                } else {
                    a.mode.number()
                },
            );
            gl.draw_triangles(&self.vao, 0, 3)?;
        }
        if !reduced {
            return Ok(());
        }
        let source = finished.map_or(target.color(), ColorTarget::color);
        if let Some(d) = self.dlss.as_mut() {
            gl.restore_target(a.output);
            source.bind(0)?;
            target.bind_depth(1)?;
            let p = &d.inputs.program;
            p.bind();
            p.set_i32(&d.inputs.u_scene, 0);
            p.set_i32(&d.inputs.u_depth, 1);
            p.set_vec2(&d.inputs.u_texel, [1. / width as f32, 1. / height as f32]);
            p.set_vec2(
                &d.inputs.u_uv_scale,
                [
                    a.width as f32 / width as f32,
                    a.height as f32 / height as f32,
                ],
            );
            p.set_vec2(&p.uniform("u_jitter"), d.jitter);
            let reset = d.fresh || blur.is_none();
            p.set_i32(&p.uniform("u_reset"), i32::from(reset));
            if let (Some((motion, _)), Some(u)) = (blur, &d.inputs.blur) {
                u.apply(p, motion, 0.);
            }
            if d.engine.evaluate(d.jitter, reset) {
                if d.fresh {
                    tracing::info!("DLSS Super Resolution evaluated");
                }
                d.fresh = false;
                gl.set_viewport(Viewport::full(width, height))?;
                return Ok(());
            }
            tracing::warn!("DLSS evaluation failed, reverting to spatial scaling");
            self.dlss = None;
            self.dlss_requested = false;
        }
        self.upscale.draw(
            gl,
            &self.vao,
            (source, (a.width, a.height)),
            (a.output, (width, height)),
            last,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(v: f32) -> Duration {
        Duration::from_secs_f32(v / 1000.0)
    }

    #[test]
    fn scale_drops_under_load_and_recovers_with_headroom() {
        let mut c = ScaleController::default();
        for _ in 0..600 {
            c.observe(Some(ms(40.0)), ms(40.0), TARGET_FRAME_MS);
        }
        assert_eq!(c.scale(), MIN_SCALE);
        for _ in 0..2000 {
            c.observe(Some(ms(6.0)), ms(16.7), TARGET_FRAME_MS);
        }
        assert_eq!(c.scale(), 1.0);
    }

    #[test]
    fn scale_holds_near_the_target() {
        let mut c = ScaleController::default();
        for _ in 0..600 {
            c.observe(Some(ms(15.5)), ms(16.7), TARGET_FRAME_MS);
        }
        assert_eq!(c.scale(), 1.0);
    }

    #[test]
    fn without_gpu_time_the_interval_drives_the_scale() {
        let mut c = ScaleController::default();
        for _ in 0..300 {
            c.observe(None, ms(33.3), TARGET_FRAME_MS);
        }
        assert!(c.scale() < 1.0);
        // On-time vsync frames probe back up to full resolution.
        for _ in 0..3000 {
            c.observe(None, ms(16.7), TARGET_FRAME_MS);
        }
        assert_eq!(c.scale(), 1.0);
    }

    #[test]
    fn a_lower_frame_rate_limit_allows_slower_frames() {
        let mut c = ScaleController::default();
        for _ in 0..600 {
            c.observe(Some(ms(30.0)), ms(33.3), 1000.0 / 30.0);
        }
        assert_eq!(c.scale(), 1.0);
    }

    #[test]
    fn steps_are_paced_by_cooldown() {
        let mut c = ScaleController::default();
        // One second of 40 ms frames allows at most three steps down.
        for _ in 0..25 {
            c.observe(Some(ms(40.0)), ms(40.0), TARGET_FRAME_MS);
        }
        assert!(c.scale() >= 1.0 - 3.0 * SCALE_STEP - 1e-6, "{}", c.scale());
    }

    #[test]
    fn a_look_contains_the_lesser_ones() {
        let all: Vec<Look> = (0..8).map(Look::numbered).collect();
        assert!(all.iter().enumerate().all(|(i, l)| l.number() == i));
        let cinema = Look {
            cinema: true,
            ..Look::default()
        };
        let within = all.iter().filter(|l| l.is_within(cinema)).count();
        assert_eq!(within, 2, "itself and the plain one");
    }

    #[test]
    fn tiers_choose_their_pass() {
        assert_eq!(PostMode::for_tier(QualityTier::Potato), PostMode::Direct);
        assert_eq!(PostMode::for_tier(QualityTier::Medium), PostMode::Fxaa);
        assert_eq!(PostMode::for_tier(QualityTier::High), PostMode::Graded);
    }
}
