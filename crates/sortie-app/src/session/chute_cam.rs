//! The view from outside after the player has ejected: it goes along with the
//! pilot, slowly round them, and moves back while the parachute opens.
//!
//! ESTIMATED: every distance and time here is set by eye.

use glam::DVec3;
use sortie_render::camera::CameraBasis;
use sortie_sim::escape::Escape;
use sortie_sim::frames;

use crate::cameras::CameraPose;

/// Distance from the pilot in the seat and under the parachute, metres.
const NEAR_M: f64 = 6.5;
const FAR_M: f64 = 17.5;
/// Height of the middle of the picture above the pilot, metres.
const OVER_M: f64 = 4.2;
/// How quickly it moves back, 1/s.
const EASES_PER_S: f64 = 1.8;
/// How far back it stays once the pilot is down, `0..=1`, and how quickly it
/// closes in, 1/s.
const DOWN: f64 = 0.15;
const CLOSES_PER_S: f64 = 0.8;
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
    /// Where the parachute is from the pilot, NED.
    up: DVec3,
}

impl ChuteCam {
    /// Moves `pose` to look at a pilot who is drawn at `pilot`.
    pub fn film(
        &mut self,
        pose: &mut CameraPose,
        e: &Escape,
        pilot: DVec3,
        ground: &impl Fn(f64, f64) -> f64,
        dt_s: f64,
    ) {
        // Behind and to the side, so that the jet flies on out of the picture.
        let round = self.round_rad.get_or_insert(e.heading_rad + 2.3);
        *round += ROUND_RAD_S * dt_s;
        // Before the parachute fills, so that it opens in the picture.
        let (wanted, eases) = match e.down_s {
            Some(_) => (DOWN, CLOSES_PER_S),
            None if e.has_chute() => (1.0, EASES_PER_S),
            None => (0.0, EASES_PER_S),
        };
        self.back += (wanted - self.back) * (eases * dt_s).min(1.0);
        let (sin, cos) = round.sin_cos();
        let away = NEAR_M + (FAR_M - NEAR_M) * self.back;
        // It goes on smoothly when the parachute swings or falls over.
        let up = if e.down_s.is_some() {
            DVec3::NEG_Z * 0.4
        } else {
            e.up
        };
        self.up += (up - self.up) * (EASES_PER_S * dt_s).min(1.0);
        let middle = pilot + frames::ned_to_render_vec(self.up) * OVER_M * self.back;
        let mut eye = pilot + DVec3::new(sin, 0.12, -cos) * away;
        eye.y = eye.y.max(ground(eye.x, eye.z) + LOWEST_M);
        pose.pos_m = eye;
        pose.basis = CameraBasis::look_at(eye, middle, DVec3::Y);
        pose.vertical_fov_rad = FOV_DEG.to_radians();
        pose.head_offset_m = glam::Vec3::ZERO;
        pose.draw_cockpit = false;
    }
}
