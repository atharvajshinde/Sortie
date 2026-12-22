//! Final image pass: FXAA on Medium and High, and dynamic resolution with
//! a sharpened upscale on Potato.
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

const FULLSCREEN_VERT: &str = include_str!("../../../data/shaders/fullscreen.vert");
const POST_FRAG: &str = include_str!("../../../data/shaders/post.frag");

/// Frame time the resolution controller aims for (60 Hz), in milliseconds.
pub const TARGET_FRAME_MS: f32 = 1000.0 / 60.0;
/// Lowest dynamic resolution scale.
pub const MIN_SCALE: f32 = 0.6;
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

    /// Feeds one frame: its GPU time when timer queries work, and the time
    /// since the previous frame.
    ///
    /// Without GPU time the frame interval stands in for the cost. It
    /// cannot show headroom under vsync, so the scale is then raised only
    /// by slow probing while frames arrive on time; a probe that misses
    /// steps straight back down.
    pub fn observe(&mut self, gpu: Option<Duration>, interval: Duration) {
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
        if avg > TARGET_FRAME_MS * 1.08 && self.scale > MIN_SCALE {
            self.scale = (self.scale - SCALE_STEP).max(MIN_SCALE);
            self.cooldown_s = 0.4;
        } else if avg < TARGET_FRAME_MS * raise_below && self.scale < 1.0 {
            self.scale = (self.scale + SCALE_STEP).min(1.0);
            self.cooldown_s = raise_cooldown_s;
        }
    }
}

/// The final image pass and its offscreen target.
#[derive(Debug)]
pub struct PostPass {
    program: Program,
    vao: VertexArray,
    u_scene: Uniform,
    u_texel: Uniform,
    u_uv_scale: Uniform,
    u_mode: Uniform,
    u_sharpen: Uniform,
    target: Option<RenderTarget>,
    controller: ScaleController,
    fixed_scale: Option<f32>,
    /// Set by `begin` when the scene goes offscreen this frame.
    active: Option<Active>,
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
        let program = gl.create_program(&ProgramDesc {
            label: "post",
            vertex: FULLSCREEN_VERT,
            fragment: POST_FRAG,
            attributes: &[],
            fragment_output: "frag_color",
        })?;
        Ok(Self {
            vao: gl.create_empty_vertex_array()?,
            u_scene: program.uniform("u_scene"),
            u_texel: program.uniform("u_texel"),
            u_uv_scale: program.uniform("u_uv_scale"),
            u_mode: program.uniform("u_mode"),
            u_sharpen: program.uniform("u_sharpen"),
            program,
            target: None,
            controller: ScaleController::default(),
            fixed_scale: None,
            active: None,
        })
    }

    /// Pins the Potato resolution scale (clamped to `MIN_SCALE..=1`), or
    /// returns it to the controller with `None`.
    pub fn set_fixed_scale(&mut self, scale: Option<f32>) {
        self.fixed_scale = scale.map(|s| s.clamp(MIN_SCALE, 1.0));
    }

    /// Resolution scale the next frame will use on Potato.
    pub fn scale(&self) -> f32 {
        self.fixed_scale.unwrap_or(self.controller.scale())
    }

    /// Feeds the dynamic resolution controller with a finished frame.
    pub fn observe(&mut self, gpu: Option<Duration>, interval: Duration) {
        self.controller.observe(gpu, interval);
    }

    /// Starts a frame of `width` x `height` output pixels. Binds the
    /// offscreen target when this tier needs the pass and returns the size
    /// the 3D scene should be drawn at.
    pub fn begin(
        &mut self,
        gl: &Gl,
        width: u32,
        height: u32,
        tier: QualityTier,
    ) -> Result<(u32, u32), GlError> {
        self.active = None;
        let mode = PostMode::for_tier(tier);
        let scale = match mode {
            PostMode::Direct => self.scale(),
            PostMode::Fxaa | PostMode::Graded => 1.0,
        };
        if mode == PostMode::Direct && scale >= 1.0 {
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
            // More sharpening the further the image is stretched.
            sharpen: ((1.0 - scale) / (1.0 - MIN_SCALE)).clamp(0.0, 1.0) * 0.8 + 0.2,
        });
        Ok((w, h))
    }

    /// Ends the 3D part of the frame: writes the offscreen image to the
    /// caller's framebuffer at full size. Does nothing when `begin` drew
    /// straight to the output.
    pub fn end(&mut self, gl: &Gl, width: u32, height: u32) -> Result<(), GlError> {
        let (Some(a), Some(target)) = (self.active.take(), self.target.as_ref()) else {
            return Ok(());
        };
        gl.restore_target(a.output);
        gl.set_viewport(Viewport::full(width, height))?;
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::Disabled);
        gl.set_cull(CullMode::None);
        let p = &self.program;
        p.bind();
        target.color().bind(0)?;
        p.set_i32(&self.u_scene, 0);
        let (tw, th) = (target.width() as f32, target.height() as f32);
        p.set_vec2(&self.u_texel, [1.0 / tw, 1.0 / th]);
        p.set_vec2(
            &self.u_uv_scale,
            [a.width as f32 / tw, a.height as f32 / th],
        );
        p.set_f32(&self.u_mode, a.mode);
        p.set_f32(&self.u_sharpen, a.sharpen);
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
            c.observe(Some(ms(40.0)), ms(40.0));
        }
        assert_eq!(c.scale(), MIN_SCALE);
        for _ in 0..2000 {
            c.observe(Some(ms(6.0)), ms(16.7));
        }
        assert_eq!(c.scale(), 1.0);
    }

    #[test]
    fn scale_holds_near_the_target() {
        let mut c = ScaleController::default();
        for _ in 0..600 {
            c.observe(Some(ms(15.5)), ms(16.7));
        }
        assert_eq!(c.scale(), 1.0);
    }

    #[test]
    fn without_gpu_time_the_interval_drives_the_scale() {
        let mut c = ScaleController::default();
        for _ in 0..300 {
            c.observe(None, ms(33.3));
        }
        assert!(c.scale() < 1.0);
        // On-time vsync frames probe back up to full resolution.
        for _ in 0..3000 {
            c.observe(None, ms(16.7));
        }
        assert_eq!(c.scale(), 1.0);
    }

    #[test]
    fn steps_are_paced_by_cooldown() {
        let mut c = ScaleController::default();
        // One second of 40 ms frames allows at most three steps down.
        for _ in 0..25 {
            c.observe(Some(ms(40.0)), ms(40.0));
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
