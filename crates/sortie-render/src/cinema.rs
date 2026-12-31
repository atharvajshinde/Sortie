//! Cinema mode: the world as a film camera with a wide lens sees it
//! (`cinema.frag`, `bloom.frag`), and where the lens puts things.
//!
//! The lens bends the finished picture, so everything drawn over it at a place
//! of the world, and the mouse in the cockpit, goes through [`Lens`] too.
//!
//! ESTIMATED: every strength here and in the shaders is set by eye.

use glam::{Mat3, Vec2, Vec3};
use sortie_gl::{
    ColorTarget, Gl, GlError, Program, ProgramDesc, RenderTarget, Uniform, VertexArray, Viewport,
};

use crate::hud::{HudState, HudSteering};
use crate::scene::Scene;
use crate::shaders;

/// How much farther the corners see than without the lens.
const BARREL: f32 = 0.14;
/// Pixels of the picture for each of the glow, along both sides.
const GLOW_SHARE: u32 = 8;
/// Pictures of grain each second.
const GRAIN_HZ: f32 = 24.0;

/// The bending of the picture. Places are shares of the width and height from
/// the top left. "Flat" is where something is without the lens. The middle
/// keeps its size, and the edges draw together.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lens {
    aspect: f32,
}

impl Lens {
    /// The lens for a picture this many times as wide as it is high.
    pub fn new(aspect: f32) -> Self {
        Self { aspect }
    }

    /// How much larger the tangent of the view angle has to be drawn.
    pub(crate) fn widens() -> f32 {
        1.0 + BARREL
    }

    /// Square of the distance from the middle, 1 in the corners.
    fn r2(self, p: Vec2) -> f32 {
        let a2 = self.aspect * self.aspect;
        (p.x * p.x * a2 + p.y * p.y) / (a2 + 1.0)
    }

    /// The flat place of what is seen at `uv` on the screen.
    pub fn flat(self, uv: [f32; 2]) -> [f32; 2] {
        let p = Vec2::from(uv) * 2.0 - 1.0;
        ((p * (1.0 + BARREL * self.r2(p))) * 0.5 + 0.5).to_array()
    }

    /// Where the screen shows what is at the flat place `uv`.
    pub fn seen(self, uv: [f32; 2]) -> [f32; 2] {
        let p = Vec2::from(uv) * 2.0 - 1.0;
        let flat = self.r2(p).sqrt();
        if !flat.is_finite() || flat < 1e-6 {
            return uv;
        }
        // Newton's steps for r (1 + k r²) = flat, which only rises.
        let mut r = flat;
        for _ in 0..6 {
            let miss = r * (1.0 + BARREL * r * r) - flat;
            r -= miss / (1.0 + 3.0 * BARREL * r * r);
        }
        (p * (r / flat) * 0.5 + 0.5).to_array()
    }

    /// The marks of the HUD at places of the world, moved to where these are.
    pub(crate) fn marks(self, hud: &HudState) -> HudState {
        let mut h = *hud;
        let move_to = |uv: &mut [f32; 2]| *uv = self.seen(*uv);
        if let Some(t) = &mut h.target {
            [t.screen_u, t.screen_v] = self.seen([t.screen_u, t.screen_v]);
            t.gun_pipper_uv.iter_mut().for_each(move_to);
        }
        for c in h.contacts.iter_mut().flatten() {
            [c.screen_u, c.screen_v] = self.seen([c.screen_u, c.screen_v]);
        }
        h.funnel
            .iter_mut()
            .flatten()
            .for_each(|p| move_to(&mut p.uv));
        if let Some(s) = &mut h.steerpoint {
            s.screen_uv.iter_mut().for_each(move_to);
        }
        if let Some(g) = &mut h.guide {
            move_to(&mut g.uv);
        }
        h.gun_cross_uv.iter_mut().for_each(move_to);
        h.bomb.impact_uv.iter_mut().for_each(move_to);
        if let Some(HudSteering::Circle { uv, nose_uv, .. }) = &mut h.steering {
            move_to(uv);
            nose_uv.iter_mut().for_each(move_to);
        }
        h
    }
}

/// What the final pass needs for one frame of cinema mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CinemaView {
    lens: Lens,
    tan_half_fov: Vec2,
    /// Towards the sun, camera axes (right, up, ahead).
    sun_cam: Vec3,
    /// Colour times strength of its glare in the lens, 0 without sun.
    sun: Vec3,
    /// Number of the picture of grain.
    grain: f32,
}

impl CinemaView {
    /// The view of a scene whose angle has been widened for the lens.
    pub(crate) fn of(scene: &Scene) -> Self {
        let b = &scene.view.camera;
        let camera = Mat3::from_cols(Vec3::from(b.right), Vec3::from(b.up), Vec3::from(b.forward));
        let tan = (scene.view.vertical_fov_rad * 0.5).tan();
        let sun = Vec3::from(scene.palette.light.sun);
        let level = sun.max_element();
        let up = scene.view.sun_dir[1] > -0.02;
        Self {
            lens: Lens::new(scene.view.aspect),
            tan_half_fov: Vec2::new(tan * scene.view.aspect, tan),
            sun_cam: camera.transpose() * Vec3::from(scene.view.sun_dir),
            sun: if up && level > 1e-4 {
                sun / level * (level / 0.7).min(1.0)
            } else {
                Vec3::ZERO
            },
            grain: (scene.time_s * GRAIN_HZ).floor().rem_euclid(997.0),
        }
    }

    /// Number of the picture of grain, and pixels to a grain in a picture of
    /// this height.
    pub(crate) fn grain(&self, height: u32) -> [f32; 2] {
        [self.grain, (height as f32 / 1080.0).max(1.0)]
    }
}

/// Uniforms of `cinema.frag` in the final pass.
#[derive(Debug)]
pub(crate) struct CinemaUniforms {
    lens: Uniform,
    tan: Uniform,
    sun_cam: Uniform,
    sun: Uniform,
    glow: Uniform,
    grain: Uniform,
}

impl CinemaUniforms {
    pub(crate) fn new(p: &Program) -> Self {
        Self {
            lens: p.uniform("u_lens"),
            tan: p.uniform("u_glass_tan"),
            sun_cam: p.uniform("u_sun_cam"),
            sun: p.uniform("u_lens_sun"),
            glow: p.uniform("u_glow"),
            grain: p.uniform("u_grain"),
        }
    }

    /// Sets them all; the glow is read from texture unit `glow_unit`. Without
    /// `grain` somebody else adds it later.
    pub(crate) fn apply(&self, p: &Program, v: &CinemaView, glow_unit: i32, grain: [f32; 2]) {
        let a2 = v.lens.aspect * v.lens.aspect;
        p.set_vec3(&self.lens, [BARREL, a2, 1.0 / (a2 + 1.0)]);
        p.set_vec2(&self.tan, v.tan_half_fov.to_array());
        p.set_vec3(&self.sun_cam, v.sun_cam.to_array());
        p.set_vec3(&self.sun, v.sun.to_array());
        p.set_i32(&self.glow, glow_unit);
        p.set_vec2(&self.grain, grain);
    }
}

/// The glow around bright things, made at an eighth of the size.
#[derive(Debug)]
pub(crate) struct Glow {
    bright: Program,
    bright_scene: Uniform,
    u_part: Uniform,
    u_step: Uniform,
    spread: Program,
    spread_scene: Uniform,
    u_way: Uniform,
    pictures: Option<[ColorTarget; 2]>,
}

impl Glow {
    pub(crate) fn new(gl: &Gl) -> Result<Self, GlError> {
        let program = |label: &'static str, define: &str| {
            gl.create_program(&ProgramDesc {
                label,
                vertex: shaders::FULLSCREEN_VERT,
                fragment: &format!("#define {define} 1\n{}", shaders::BLOOM_FRAG),
                attributes: &[],
                fragment_output: "frag_color",
            })
        };
        let bright = program("cinema-bright", "BRIGHT")?;
        let spread = program("cinema-spread", "SPREAD")?;
        Ok(Self {
            bright_scene: bright.uniform("u_scene"),
            u_part: bright.uniform("u_part"),
            u_step: bright.uniform("u_step"),
            bright,
            spread_scene: spread.uniform("u_scene"),
            u_way: spread.uniform("u_way"),
            spread,
            pictures: None,
        })
    }

    /// Works out the glow of the picture in the corner of `scene`, `part`
    /// texels large. Leaves another target and viewport bound.
    pub(crate) fn draw(
        &mut self,
        gl: &Gl,
        vao: &VertexArray,
        scene: &RenderTarget,
        part: (u32, u32),
    ) -> Result<(), GlError> {
        let w = scene.width().div_ceil(GLOW_SHARE);
        let h = scene.height().div_ceil(GLOW_SHARE);
        let fits = |p: &[ColorTarget; 2]| p[0].width() == w && p[0].height() == h;
        if !self.pictures.as_ref().is_some_and(fits) {
            self.pictures = Some([gl.create_color_target(w, h)?, gl.create_color_target(w, h)?]);
        }
        let Some([a, b]) = &self.pictures else {
            return Ok(());
        };
        gl.set_viewport(Viewport::full(w, h))?;
        gl.bind_color_target(a);
        self.bright.bind();
        scene.color().bind(0)?;
        let size = Vec2::new(scene.width() as f32, scene.height() as f32);
        let part = Vec2::new(part.0 as f32, part.1 as f32);
        self.bright.set_i32(&self.bright_scene, 0);
        self.bright.set_vec4(&self.u_part, {
            let (share, last) = (part / size, (part - 0.5) / size);
            [share.x, share.y, last.x, last.y]
        });
        // Sixteen taps between texels see each of 8 x 8 of them.
        let step = part / Vec2::new(w as f32, h as f32) / (GLOW_SHARE as f32) * 2.0 / size;
        self.bright.set_vec2(&self.u_step, step.to_array());
        gl.draw_triangles(vao, 0, 3)?;

        self.spread.bind();
        self.spread.set_i32(&self.spread_scene, 0);
        for (from, to, way) in [(a, b, [1.0 / w as f32, 0.0]), (b, a, [0.0, 1.0 / h as f32])] {
            gl.bind_color_target(to);
            from.color().bind(0)?;
            self.spread.set_vec2(&self.u_way, way);
            gl.draw_triangles(vao, 0, 3)?;
        }
        Ok(())
    }

    /// Lets shaders read the glow from this texture unit.
    pub(crate) fn bind(&self, unit: u32) -> Result<(), GlError> {
        match &self.pictures {
            Some([a, _]) => a.color().bind(unit),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hud::{HudRadarContact, HudTargetCue, MAX_HUD_CONTACTS};

    const LENS: Lens = Lens { aspect: 16.0 / 9.0 };

    #[test]
    fn what_is_seen_leads_back_to_where_it_is() {
        for uv in [
            [0.5, 0.5],
            [0.52, 0.49],
            [0.0, 0.0],
            [1.0, 0.3],
            [0.2, 1.0],
            [1.3, -0.4],
        ] {
            let back = LENS.flat(LENS.seen(uv));
            let off = Vec2::from(back).distance(Vec2::from(uv));
            assert!(off < 1e-4, "{uv:?}: {back:?}");
        }
    }

    #[test]
    fn the_middle_keeps_its_size_and_the_edges_draw_together() {
        let near = LENS.seen([0.51, 0.5])[0] - 0.5;
        assert!((near - 0.01).abs() < 1e-5, "{near}");
        let corner = LENS.flat([1.0, 0.0]);
        let reach = 0.5 + 0.5 * (1.0 + BARREL);
        assert!((corner[0] - reach).abs() < 1e-5 && (corner[1] - 1.0 + reach).abs() < 1e-5);
        // The widened view ends exactly there: no black corners.
        assert!((Lens::widens() - (2.0 * reach - 1.0)).abs() < 1e-5);
    }

    #[test]
    fn marks_far_away_stay_finite() {
        for uv in [[-9.0, -9.0], [4.0e3, 0.5], [f32::INFINITY, 0.5]] {
            let s = LENS.seen(uv);
            assert_eq!(s[0].is_finite(), uv[0].is_finite(), "{uv:?}: {s:?}");
        }
        let far = LENS.seen([-9.0, 0.5])[0];
        assert!(far < 0.0, "still outside the picture: {far}");
    }

    #[test]
    fn every_mark_of_the_hud_moves() {
        let edge = [0.95, 0.10];
        let mut contacts = [None; MAX_HUD_CONTACTS];
        contacts[1] = Some(HudRadarContact {
            screen_u: edge[0],
            screen_v: edge[1],
            range_m: 9000.0,
            friendly: false,
        });
        let hud = HudState {
            contacts,
            target: Some(HudTargetCue {
                screen_u: edge[0],
                screen_v: edge[1],
                in_front: true,
                range_m: 900.0,
                closure_mps: 50.0,
                off_boresight_deg: 20.0,
                gun_pipper_uv: Some(edge),
                gun_hits: false,
                friendly: false,
                jammed: false,
            }),
            gun_cross_uv: Some(edge),
            steering: Some(HudSteering::Circle {
                uv: edge,
                in_front: true,
                nose_uv: Some(edge),
            }),
            ..HudState::default()
        };
        let moved = LENS.marks(&hud);
        let seen = LENS.seen(edge);
        assert!(seen[0] < edge[0] && seen[1] > edge[1]);
        assert_eq!(moved.gun_cross_uv, Some(seen));
        let target = moved
            .target
            .map(|t| ([t.screen_u, t.screen_v], t.gun_pipper_uv));
        assert_eq!(target, Some((seen, Some(seen))));
        assert_eq!(
            moved.contacts[1].map(|c| [c.screen_u, c.screen_v]),
            Some(seen)
        );
        assert_eq!(
            moved.steering,
            Some(HudSteering::Circle {
                uv: seen,
                in_front: true,
                nose_uv: Some(seen),
            })
        );
    }
}
