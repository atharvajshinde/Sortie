//! Final image pass: FXAA on Medium and High, reduced 3D resolution with a
//! sharpened upscale, motion blur, and the canopy's bending and glare.
//!
//! When a pass is active the 3D scene is drawn into an offscreen target
//! (at a reduced size when the resolution scale is below 1), then one
//! full-screen triangle writes it to whatever framebuffer the caller had
//! bound; the HUD and menus are drawn afterwards at full resolution. On
//! Potato at scale 1 the scene is drawn straight to the output, so the
//! pass costs nothing until the frame time demands it.

use std::time::Duration;

use sortie_gl::{
    BlendMode, CullMode, DepthMode, Gl, GlError, Program, ProgramDesc, RenderTarget, TargetBinding,
    Uniform, VertexArray, Viewport,
};

use crate::atmosphere::QualityTier;
use crate::canopy::{CanopyUniforms, CanopyView};
use crate::lit::{FAR_PLANE_M, NEAR_PLANE_M};
use crate::motion::{MAX_JETS, Motion};
use crate::shaders;

const FULLSCREEN_VERT: &str = include_str!("../../../data/shaders/fullscreen.vert");
const POST_FRAG: &str = include_str!("../../../data/shaders/post.frag");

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
    /// By motion blur and canopy: `[plain, blurred, canopy, both]`. All but
    /// the first are compiled by [`PostPass::prepare`] when first needed.
    programs: [Option<PostProgram>; 4],
    vao: VertexArray,
    target: Option<RenderTarget>,
    controller: ScaleController,
    fixed_scale: Option<f32>,
    /// Set by `begin` when the scene goes offscreen this frame.
    active: Option<Active>,
}

#[derive(Debug)]
struct PostProgram {
    program: Program,
    u_scene: Uniform,
    u_depth: Uniform,
    u_texel: Uniform,
    u_uv_scale: Uniform,
    u_mode: Uniform,
    u_sharpen: Uniform,
    u_film: Uniform,
    blur: Option<BlurUniforms>,
    canopy: Option<CanopyUniforms>,
}

impl PostProgram {
    fn new(gl: &Gl, blurred: bool, canopy: bool) -> Result<Self, GlError> {
        let mut fragment = String::new();
        if blurred {
            fragment += &format!("#define MOTION_BLUR 1\n#define MAX_JETS {MAX_JETS}\n");
        }
        if canopy {
            fragment += "#define CANOPY 1\n";
            fragment += shaders::CANOPY_FRAG;
        }
        fragment += POST_FRAG;
        let program = gl.create_program(&ProgramDesc {
            label: match (blurred, canopy) {
                (false, false) => "post",
                (true, false) => "post-motion-blur",
                (false, true) => "post-canopy",
                (true, true) => "post-canopy-motion-blur",
            },
            vertex: if canopy {
                shaders::CANOPY_POST_VERT
            } else {
                FULLSCREEN_VERT
            },
            fragment: &fragment,
            attributes: &[],
            fragment_output: "frag_color",
        })?;
        Ok(Self {
            u_scene: program.uniform("u_scene"),
            u_depth: program.uniform("u_depth"),
            u_texel: program.uniform("u_texel"),
            u_uv_scale: program.uniform("u_uv_scale"),
            u_mode: program.uniform("u_mode"),
            u_sharpen: program.uniform("u_sharpen"),
            u_film: program.uniform("u_film"),
            blur: blurred.then(|| BlurUniforms::new(&program)),
            canopy: canopy.then(|| CanopyUniforms::new(&program)),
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
    u_jets: Vec<(Uniform, Uniform)>,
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
        for ((u_local, u_prev), (local, prev)) in self.u_jets.iter().zip(&m.jets) {
            p.set_mat4(u_local, &local.to_cols_array());
            p.set_mat4(u_prev, &prev.to_cols_array());
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Active {
    output: TargetBinding,
    width: u32,
    height: u32,
    mode: f32,
    sharpen: f32,
}

impl PostPass {
    /// Compiles the pass; the target is created on first use.
    pub fn new(gl: &Gl) -> Result<Self, GlError> {
        Ok(Self {
            programs: [Some(PostProgram::new(gl, false, false)?), None, None, None],
            vao: gl.create_empty_vertex_array()?,
            target: None,
            controller: ScaleController::default(),
            fixed_scale: None,
            active: None,
        })
    }

    /// Compiles what frames with this blur and canopy glass need, so that no
    /// frame waits for it.
    pub fn prepare(&mut self, gl: &Gl, blurred: bool, canopy: bool) -> Result<(), GlError> {
        for i in 0..self.programs.len() {
            let (b, c) = (i & 1 != 0, i & 2 != 0);
            if (blurred || !b) && (canopy || !c) && self.programs[i].is_none() {
                self.programs[i] = Some(PostProgram::new(gl, b, c)?);
            }
        }
        Ok(())
    }

    /// Pins the 3D resolution scale (clamped to `MIN_FIXED_SCALE..=1`). With
    /// `None` the controller sets it on Potato, and it is 1 elsewhere.
    pub fn set_fixed_scale(&mut self, scale: Option<f32>) {
        self.fixed_scale = scale.map(|s| s.clamp(MIN_FIXED_SCALE, 1.0));
    }

    /// Resolution scale the next frame will use on `tier`.
    pub fn scale(&self, tier: QualityTier) -> f32 {
        self.fixed_scale.unwrap_or(match tier {
            QualityTier::Potato => self.controller.scale(),
            QualityTier::Medium | QualityTier::High => 1.0,
        })
    }

    /// Feeds the dynamic resolution controller with a finished frame.
    pub fn observe(&mut self, gpu: Option<Duration>, interval: Duration, target_ms: f32) {
        self.controller.observe(gpu, interval, target_ms);
    }

    /// Starts a frame of `width` x `height` output pixels. Binds the
    /// offscreen target when this tier needs the pass and returns the size
    /// the 3D scene should be drawn at. `film` asks for the pass on any tier.
    pub fn begin(
        &mut self,
        gl: &Gl,
        width: u32,
        height: u32,
        tier: QualityTier,
        film: bool,
    ) -> Result<(u32, u32), GlError> {
        self.active = None;
        let mode = PostMode::for_tier(tier);
        let scale = self.scale(tier);
        if mode == PostMode::Direct && scale >= 1.0 && !film {
            return Ok((width, height));
        }
        let w = ((width as f32 * scale).round() as u32).max(1);
        let h = ((height as f32 * scale).round() as u32).max(1);
        // Saved first: creating a target leaves the window bound.
        let output = gl.current_target();
        // The target is sized for the full output and reused at any scale.
        let fits = self
            .target
            .as_ref()
            .is_some_and(|t| t.width() == width && t.height() == height);
        if !fits {
            self.target = Some(gl.create_render_target(width, height)?);
        }
        gl.bind_render_target(self.target.as_ref());
        self.active = Some(Active {
            output,
            width: w,
            height: h,
            mode: match mode {
                PostMode::Fxaa => 1.0,
                PostMode::Direct => 2.0,
                PostMode::Graded => 3.0,
            },
            // More sharpening the further the image is stretched, but
            // little enough that slanted edges do not turn into steps.
            sharpen: if scale < 1.0 {
                ((1.0 - scale) / (1.0 - MIN_SCALE)).clamp(0.0, 1.0) * 0.3 + 0.15
            } else {
                0.0
            },
        });
        Ok((w, h))
    }

    /// The offscreen target of the frame begun last, if it has one.
    pub fn target(&self) -> Option<&RenderTarget> {
        self.target.as_ref().filter(|_| self.active.is_some())
    }

    /// Ends the 3D part of the frame: writes the offscreen image to the
    /// caller's framebuffer at full size. Does nothing when `begin` drew
    /// straight to the output. `blur` is the frame's motion and how much of
    /// the frame the shutter stays open for, `0..=1`. Blur and `canopy` are
    /// left out unless [`PostPass::prepare`] was called for them. `film` is the
    /// strength of the film look and the time that moves its grain.
    pub(crate) fn end(
        &mut self,
        gl: &Gl,
        width: u32,
        height: u32,
        blur: Option<(&Motion, f32)>,
        canopy: Option<&CanopyView>,
        film: [f32; 2],
    ) -> Result<(), GlError> {
        let (Some(a), Some(target)) = (self.active.take(), self.target.as_ref()) else {
            return Ok(());
        };
        gl.restore_target(a.output);
        gl.set_viewport(Viewport::full(width, height))?;
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::Disabled);
        gl.set_cull(CullMode::None);
        let wanted = usize::from(blur.is_some()) + 2 * usize::from(canopy.is_some());
        let Some(post) = self.programs[wanted].as_ref().or(self.programs[0].as_ref()) else {
            return Ok(());
        };
        let p = &post.program;
        p.bind();
        if post.blur.is_some() || post.canopy.is_some() {
            target.bind_depth(1)?;
            p.set_i32(&post.u_depth, 1);
        }
        if let (Some((motion, shutter)), Some(u)) = (blur, &post.blur) {
            u.apply(p, motion, shutter);
        }
        if let (Some(view), Some(u)) = (canopy, &post.canopy) {
            u.apply(p, view);
        }
        target.color().bind(0)?;
        p.set_i32(&post.u_scene, 0);
        let (tw, th) = (target.width() as f32, target.height() as f32);
        p.set_vec2(&post.u_texel, [1.0 / tw, 1.0 / th]);
        p.set_vec2(
            &post.u_uv_scale,
            [a.width as f32 / tw, a.height as f32 / th],
        );
        p.set_f32(&post.u_mode, a.mode);
        p.set_f32(&post.u_sharpen, a.sharpen);
        p.set_vec2(&post.u_film, film);
        gl.draw_triangles(&self.vao, 0, 3)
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
    fn tiers_choose_their_pass() {
        assert_eq!(PostMode::for_tier(QualityTier::Potato), PostMode::Direct);
        assert_eq!(PostMode::for_tier(QualityTier::Medium), PostMode::Fxaa);
        assert_eq!(PostMode::for_tier(QualityTier::High), PostMode::Graded);
    }
}
