//! The view from outside after the player has ejected: it goes along with the
//! pilot, slowly round them, and moves back while the parachute opens.
//!
//! ESTIMATED: every distance and time here is set by eye.

use glam::DVec3;
use sortie_render::camera::CameraBasis;

use crate::cameras::CameraPose;

/// Distance from the pilot in the seat and under the parachute, metres.
const NEAR_M: f64 = 9.0;
const FAR_M: f64 = 23.0;
/// Height of the middle of the picture above the pilot, metres.
const OVER_M: f64 = 4.2;
/// How quickly it moves back, 1/s.
const EASES_PER_S: f64 = 0.9;
/// How quickly it goes round, rad/s.
const ROUND_RAD_S: f64 = 0.07;
/// Lowest height above the ground, metres.
const LOWEST_M: f64 = 1.4;
const FOV_DEG: f32 = 50.0;

/// Where the camera is on its way round the pilot.
#[derive(Debug, Clone, Copy, Default)]
pub struct ChuteCam {
    /// Direction from the pilot, radians from north; none until it is used.
    round_rad: Option<f64>,
    /// How far it has moved back, `0..=1`.
    back: f64,
}

impl ChuteCam {
    /// Moves `pose` to look at a pilot at `pilot` who left a jet that flew
    /// along `heading_rad`. `open` is how far the parachute is.
    pub fn film(
        &mut self,
        pose: &mut CameraPose,
        pilot: DVec3,
        heading_rad: f64,
        open: f64,
        ground: &impl Fn(f64, f64) -> f64,
        dt_s: f64,
    ) {
        // Behind and to the side, so that the jet flies on out of the picture.
        let round = self.round_rad.get_or_insert(heading_rad + 2.3);
        *round += ROUND_RAD_S * dt_s;
        self.back += (open - self.back) * (EASES_PER_S * dt_s).min(1.0);
        let (sin, cos) = round.sin_cos();
        let away = NEAR_M + (FAR_M - NEAR_M) * self.back;
        let middle = pilot + DVec3::Y * OVER_M * self.back;
        let mut eye = pilot + DVec3::new(sin, 0.12, -cos) * away;
        eye.y = eye.y.max(ground(eye.x, eye.z) + LOWEST_M);
        pose.pos_m = eye;
        pose.basis = CameraBasis::look_at(eye, middle, DVec3::Y);
        pose.vertical_fov_rad = FOV_DEG.to_radians();
        pose.head_offset_m = glam::Vec3::ZERO;
        pose.draw_cockpit = false;
    }
}
