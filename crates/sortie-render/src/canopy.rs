//! The canopy as the pilot looks through it: where it bends the world, and
//! the sun's glare in it (`canopy.frag`, `dazzle.frag`).
//!
//! ESTIMATED: every strength here and in the shaders is set by eye.

use std::cell::Cell;

use glam::{Mat3, Vec2, Vec3};
use sortie_gl::{
    BlendMode, CullMode, DepthMode, Gl, GlError, Program, ProgramDesc, Uniform, VertexArray,
    Viewport,
};

use crate::scene::Scene;
use crate::shaders;

/// The bubble every cockpit model has (`tools/blender/cockpit_f16c.py`), from
/// the design eye point in cockpit axes: half an ellipsoid on the sill.
const CENTRE_M: Vec3 = Vec3::new(0.0, -0.284, 0.0);
const AXES_M: Vec3 = Vec3::new(0.418, 0.519, 1.32);
/// Foot of the bow in the canopies that have one (`cockpit_twins.py`).
const BOW_M: f32 = 0.66;
/// A bow that nothing is ahead of.
const NO_BOW_M: f32 = 10.0;

/// Most the glass shifts the picture at strength 1, part of its height.
const MOST_SHIFT: f32 = 0.006;
/// Strongest bending the renderer takes.
const MAX_STRENGTH: f32 = 3.0;
/// Bending by waviness at strength 1, radians.
const WAVE_RAD: f32 = 0.0065;

/// Seconds the eye takes to be dazzled, and to recover.
const DAZZLED_S: f32 = 0.12;
const RECOVERS_S: f32 = 0.9;
/// Seconds a canopy takes to get wet in heavy rain, and to blow dry.
const WETS_S: f32 = 1.2;
const DRIES_S: f32 = 4.0;
/// Airspeed at which drops start to run aft, and at which they all stream,
/// knots.
const RUNS_KT: [f32; 2] = [40.0, 260.0];
/// Fastest that water creeps along the glass, m/s.
const CREEP_MPS: f32 = 0.9;
/// The pattern of the drops repeats after this way, metres: a whole number of
/// the shader's cells, whether these are 1, 2, 3 or 4 times as long.
const RUN_REPEATS_M: f32 = 5.76;
/// A longer step than this is a cut.
const CUT_S: f32 = 0.5;

/// The view through the canopy in one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CanopyView {
    /// Camera axes (right, up, ahead) to cockpit axes.
    to_cockpit: Mat3,
    eye_m: Vec3,
    tan_half_fov: Vec2,
    /// Centre and half size of the HUD glass, NDC.
    hud: [f32; 4],
    strength: f32,
    bow_m: f32,
    /// Towards the sun in camera axes, and where its light meets the glass.
    sun_cam: Vec3,
    sun_glass: Vec2,
    glare: Vec3,
    drops: Drops,
}

/// Water on the outside of the glass.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Drops {
    /// How much there is, `0..=1`.
    amount: f32,
    /// How fast the air drives it aft, `0..=1`.
    drive: f32,
    /// Way it has run aft, metres, within [`RUN_REPEATS_M`].
    run_m: f32,
}

/// Follows the pilot's eye from frame to frame.
#[derive(Debug, Default)]
pub(crate) struct CanopyTracker {
    /// How dazzled the eye is, `0..=1`, and the time of the last frame.
    dazzle: Option<(f32, f32)>,
    /// The water, and the time of the last frame.
    drops: (Drops, f32),
}

impl CanopyTracker {
    /// The next frame's view, or `None` outside a cockpit or with the glass
    /// off and dry. `hud_px` is the HUD glass as `[min_x, min_y, max_x, max_y]`,
    /// and `wet` how hard it rains on the canopy, `0..=1`.
    pub(crate) fn advance(
        &mut self,
        scene: &Scene,
        aircraft: &str,
        hud_px: Option<[f32; 4]>,
        size: [u32; 2],
        strength: f32,
        wet: f32,
    ) -> Option<CanopyView> {
        // An open canopy is out of the way.
        let shut = scene.cockpit.as_ref().map_or(0.0, |c| {
            1.0 - (c.controls.canopy_open * 4.0).clamp(0.0, 1.0)
        });
        let strength = strength.clamp(0.0, MAX_STRENGTH) * shut;
        let Some(cockpit) = &scene.cockpit else {
            *self = Self::default();
            return None;
        };
        let drops = self.water(scene.time_s, wet * shut, cockpit.hud.cas_kt);
        if strength <= 0.0 && drops.amount <= 0.01 {
            self.dazzle = None;
            return None;
        }
        let b = &scene.view.camera;
        let camera = Mat3::from_cols(Vec3::from(b.right), Vec3::from(b.up), Vec3::from(b.forward));
        let to_cockpit = Mat3::from_quat(cockpit.rotation.inverse()) * camera;
        let sun_cam = camera.transpose() * Vec3::from(scene.view.sun_dir);
        let sun_hit = canopy_hit(cockpit.head_offset_m, to_cockpit * sun_cam);
        let tan = (scene.view.vertical_fov_rad * 0.5).tan();

        // The eye reacts to the sun ahead, not to one behind.
        let goal = smoothstep(0.35, 0.85, sun_cam.z);
        let now = scene.time_s;
        let dazzle = match self.dazzle {
            Some((was, at)) if (0.0..CUT_S).contains(&(now - at)) => {
                let takes_s = if goal > was { DAZZLED_S } else { RECOVERS_S };
                was + (goal - was) * (1.0 - (-(now - at) / takes_s).exp())
            }
            _ => goal,
        };
        self.dazzle = Some((dazzle, now));

        let sun = Vec3::from(scene.palette.light.sun);
        let level = sun.max_element();
        let glare = if level > 1e-4 && scene.view.sun_dir[1] > -0.02 {
            sun / level * smoothstep(0.02, 0.7, level) * dazzle * strength.min(1.4)
        } else {
            Vec3::ZERO
        };
        Some(CanopyView {
            to_cockpit,
            eye_m: cockpit.head_offset_m,
            tan_half_fov: Vec2::new(tan * scene.view.aspect, tan),
            hud: hud_px.map_or([0.0, 0.0, -10.0, -10.0], |r| to_ndc(r, size)),
            strength,
            bow_m: if matches!(aircraft, "f16c" | "f22a") {
                NO_BOW_M
            } else {
                BOW_M
            },
            sun_cam,
            sun_glass: on_glass(sun_hit),
            glare,
            drops,
        })
    }

    /// Moves the water on the glass on to the time `now`.
    fn water(&mut self, now: f32, wet: f32, cas_kt: f32) -> Drops {
        let (was, at) = self.drops;
        let dt = now - at;
        let drive = smoothstep(RUNS_KT[0], RUNS_KT[1], cas_kt);
        let drops = if (0.0..CUT_S).contains(&dt) {
            let takes_s = if wet > was.amount { WETS_S } else { DRIES_S };
            Drops {
                amount: was.amount + (wet - was.amount) * (1.0 - (-dt / takes_s).exp()),
                drive,
                run_m: (was.run_m + CREEP_MPS * drive * dt).rem_euclid(RUN_REPEATS_M),
            }
        } else {
            Drops {
                amount: wet,
                drive,
                run_m: was.run_m,
            }
        };
        self.drops = (drops, now);
        drops
    }
}

pub(crate) fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Centre and half size in NDC of a rectangle in pixels from the top left.
fn to_ndc([x0, y0, x1, y1]: [f32; 4], [w, h]: [u32; 2]) -> [f32; 4] {
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    [
        (x0 + x1) / w - 1.0,
        1.0 - (y0 + y1) / h,
        (x1 - x0) / w,
        (y1 - y0) / h,
    ]
}

/// Where a look from `eye_m` along `dir` meets the bubble.
fn canopy_hit(eye_m: Vec3, dir: Vec3) -> Vec3 {
    let o = (eye_m - CENTRE_M) / AXES_M;
    let v = dir / AXES_M;
    let (a, b, c) = (v.dot(v), o.dot(v), (o.dot(o) - 1.0).min(0.0));
    eye_m + dir * ((-b + (b * b - a * c).sqrt()) / a)
}

/// Place on the glass: along the arc from side to side, and forward, metres.
fn on_glass(p: Vec3) -> Vec2 {
    Vec2::new(p.x.atan2(p.y - CENTRE_M.y) * 0.45, p.z)
}

/// Uniforms of `canopy.frag` in the final pass.
#[derive(Debug)]
pub(crate) struct CanopyUniforms {
    to_cockpit: Uniform,
    eye: Uniform,
    tan: Uniform,
    hud: Uniform,
    bend: Uniform,
    sun_cam: Uniform,
    sun_glass: Uniform,
    glare: Uniform,
    drops: Uniform,
}

impl CanopyUniforms {
    pub(crate) fn new(p: &Program) -> Self {
        Self {
            to_cockpit: p.uniform("u_to_cockpit"),
            eye: p.uniform("u_eye"),
            tan: p.uniform("u_glass_tan"),
            hud: p.uniform("u_hud_rect"),
            bend: p.uniform("u_bend"),
            sun_cam: p.uniform("u_sun_cam"),
            sun_glass: p.uniform("u_sun_glass"),
            glare: p.uniform("u_glare"),
            drops: p.uniform("u_drops"),
        }
    }

    pub(crate) fn apply(&self, p: &Program, v: &CanopyView) {
        p.set_mat3(&self.to_cockpit, &v.to_cockpit.to_cols_array());
        p.set_vec3(&self.eye, v.eye_m.to_array());
        p.set_vec2(&self.tan, v.tan_half_fov.to_array());
        p.set_vec4(&self.hud, v.hud);
        p.set_vec3(
            &self.bend,
            // The shader divides by the first.
            [
                (MOST_SHIFT * v.strength).max(1e-6),
                WAVE_RAD * v.strength,
                v.bow_m,
            ],
        );
        p.set_vec3(&self.sun_cam, v.sun_cam.to_array());
        p.set_vec2(&self.sun_glass, v.sun_glass.to_array());
        p.set_vec3(&self.glare, v.glare.to_array());
        let d = v.drops;
        p.set_vec3(&self.drops, [d.amount, d.drive, d.run_m]);
    }
}

/// The sun's veil on Potato.
#[derive(Debug)]
pub(crate) struct DazzlePass {
    program: Program,
    u_tan: Uniform,
    u_sun: Uniform,
    u_glare: Uniform,
    vao: VertexArray,
    /// Whether the driver has finished the program.
    warm: Cell<bool>,
}

impl DazzlePass {
    pub(crate) fn new(gl: &Gl) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label: "dazzle",
            vertex: shaders::FULLSCREEN_VERT,
            fragment: shaders::DAZZLE_FRAG,
            attributes: &[],
            fragment_output: "frag_color",
        })?;
        Ok(Self {
            u_tan: program.uniform("u_glass_tan"),
            u_sun: program.uniform("u_sun_cam"),
            u_glare: program.uniform("u_glare"),
            program,
            vao: gl.create_empty_vertex_array()?,
            warm: Cell::new(false),
        })
    }

    /// Draws the veil, if the sun shines into the cockpit from the front.
    pub(crate) fn draw(
        &self,
        gl: &Gl,
        width: u32,
        height: u32,
        v: &CanopyView,
    ) -> Result<(), GlError> {
        // Without a depth picture the sill is all that can hide the sun, and
        // it does so softly.
        let above_sill = smoothstep(-0.32, -0.12, (v.to_cockpit * v.sun_cam).y);
        let at = v.sun_cam.truncate() / (v.sun_cam.z.max(0.05) * v.tan_half_fov);
        let in_view = 1.0 - smoothstep(1.0, 1.3, at.abs().max_element());
        let glare = v.glare * above_sill * in_view;
        let shows = glare.max_element() >= 0.02 && v.sun_cam.z > 0.05;
        // Drawn once unseen, so that no frame in flight waits for the driver.
        if !shows && self.warm.get() {
            return Ok(());
        }
        self.warm.set(true);
        let glare = if shows { glare } else { Vec3::ZERO };
        gl.set_viewport(Viewport::full(width, height))?;
        gl.set_blend(BlendMode::Alpha);
        gl.set_depth(DepthMode::Disabled);
        gl.set_cull(CullMode::None);
        self.program.bind();
        self.program
            .set_vec2(&self.u_tan, v.tan_half_fov.to_array());
        self.program.set_vec3(&self.u_sun, v.sun_cam.to_array());
        self.program.set_vec3(&self.u_glare, glare.to_array());
        gl.draw_triangles(&self.vao, 0, 3)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::TestScene;

    const SIZE: [u32; 2] = [1280, 720];

    fn looking_at_the_sun() -> Scene {
        let mut s = TestScene::AircraftCockpit.frame(1.0, SIZE[0], SIZE[1]);
        s.view.sun_dir = s.view.camera.forward;
        s.palette.light.sun = [3.0, 2.8, 2.5];
        s
    }

    fn view(t: &mut CanopyTracker, s: &Scene, strength: f32) -> Option<CanopyView> {
        t.advance(s, "f16c", None, SIZE, strength, 0.0)
    }

    #[test]
    fn rain_wets_the_glass_and_the_wind_dries_it() {
        let mut t = CanopyTracker::default();
        let mut s = looking_at_the_sun();
        let mut amount = |s: &mut Scene, wet: f32, seconds: f32| {
            let mut last = None;
            for _ in 0..(seconds * 20.0) as usize {
                s.time_s += 0.05;
                last = t.advance(s, "f16c", None, SIZE, 0.0, wet);
            }
            last.map_or(0.0, |v| v.drops.amount)
        };
        assert_eq!(amount(&mut s, 0.0, 1.0), 0.0);
        // The drops show even with the glass itself switched off.
        assert!(amount(&mut s, 1.0, 5.0) > 0.9);
        assert!(amount(&mut s, 0.0, 2.0) > 0.4);
        assert_eq!(amount(&mut s, 0.0, 30.0), 0.0);
    }

    #[test]
    fn looks_meet_the_bubble_on_its_surface() {
        let eye = Vec3::new(0.08, 0.03, 0.10);
        for d in [Vec3::X, Vec3::Y, Vec3::Z, Vec3::new(-0.5, 0.4, -0.7)] {
            let p = canopy_hit(eye, d.normalize());
            let on = ((p - CENTRE_M) / AXES_M).length();
            assert!((on - 1.0).abs() < 1e-4, "{d}: {on}");
            assert!((p - eye).dot(d) > 0.0);
        }
    }

    #[test]
    fn the_glass_has_the_shape_of_the_shader() {
        let shader = include_str!("../../../data/shaders/canopy.frag");
        for (name, v) in [("CENTRE", CENTRE_M), ("AXES", AXES_M)] {
            let line = format!("CANOPY_{name} = vec3({:?}, {:?}, {:?})", v.x, v.y, v.z);
            assert!(shader.contains(&line), "{line}");
        }
    }

    #[test]
    fn only_a_shut_cockpit_has_glass() {
        let mut t = CanopyTracker::default();
        let mut s = looking_at_the_sun();
        assert!(view(&mut t, &s, 1.0).is_some());
        assert!(view(&mut t, &s, 0.0).is_none());
        if let Some(c) = &mut s.cockpit {
            c.controls.canopy_open = 1.0;
        }
        assert!(view(&mut t, &s, 1.0).is_none());
        s.cockpit = None;
        assert!(view(&mut t, &s, 1.0).is_none());
    }

    #[test]
    fn the_eye_is_dazzled_fast_and_recovers_slowly() {
        let mut t = CanopyTracker::default();
        let mut s = looking_at_the_sun();
        let ahead = s.view.sun_dir;
        let behind = ahead.map(|v| -v);
        let mut glare = |s: &Scene| view(&mut t, s, 1.0).expect("glass").glare.max_element();
        // Up, so that only the direction of the look matters.
        s.view.sun_dir = behind;
        s.view.sun_dir[1] = s.view.sun_dir[1].abs();
        assert_eq!(glare(&s), 0.0);
        s.view.sun_dir = ahead;
        s.view.sun_dir[1] = s.view.sun_dir[1].abs();
        s.time_s += 0.25;
        let hit = glare(&s);
        assert!(hit > 0.5, "{hit}");
        s.view.sun_dir = behind;
        s.view.sun_dir[1] = s.view.sun_dir[1].abs();
        s.time_s += 0.25;
        let after = glare(&s);
        assert!(after > 0.5 * hit && after < hit, "{after} of {hit}");
    }

    #[test]
    fn pixels_become_the_same_place_on_screen() {
        let r = to_ndc([640.0, 0.0, 1280.0, 360.0], SIZE);
        assert_eq!(r, [0.5, 0.5, 0.5, 0.5]);
    }
}
