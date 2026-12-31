//! What gives the pilot weight: masses on damped springs, and the forces that
//! move them.
//!
//! Forces are in G and act on the seat, in cockpit space (`+X` left, `+Y` up,
//! `+Z` forward). A pilot sitting still feels `(0, 1, 0)`; the body lags the
//! other way.

use glam::Vec3;

/// Longest step the springs take, seconds.
pub const MAX_STEP_S: f32 = 1.0 / 240.0;

/// What a pilot feels who sits still or flies straight and level.
pub const AT_REST_G: Vec3 = Vec3::Y;

/// Number and length of the steps that make up `dt_s`.
pub fn steps(dt_s: f32) -> (u32, f32) {
    let n = (dt_s / MAX_STEP_S).ceil().clamp(1.0, 60.0);
    (n as u32, dt_s / n)
}

/// A mass on a damped spring in three directions. What the numbers measure,
/// metres or radians, is up to the owner.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Sprung {
    pub at: Vec3,
    pub speed: Vec3,
}

impl Sprung {
    pub fn resting(at: Vec3) -> Self {
        Self {
            at,
            speed: Vec3::ZERO,
        }
    }

    /// Moves on by `h` seconds, at most [`MAX_STEP_S`]. `rate` is the spring's
    /// natural frequency in rad/s, `damping` its damping ratio.
    pub fn step(&mut self, rest: Vec3, rate: f32, damping: f32, h: f32) {
        let pull = (rest - self.at) * (rate * rate) - self.speed * (2.0 * damping * rate);
        self.speed += pull * h;
        self.at += self.speed * h;
    }
}

/// `x` near zero, never past `limit`: straps give a little, then hold.
pub fn soft(x: f32, limit: f32) -> f32 {
    limit * (x / limit).tanh()
}

/// Share of the way to a target covered in `dt_s` at `per_s`.
pub fn approach(per_s: f32, dt_s: f32) -> f32 {
    1.0 - (-per_s * dt_s).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_light_damping_swings_past_and_settles() {
        let mut s = Sprung::default();
        let mut most = 0.0_f32;
        for _ in 0..960 {
            s.step(Vec3::X, 10.0, 0.45, MAX_STEP_S);
            most = most.max(s.at.x);
        }
        // Overshoot of a second-order system: exp(-pi z / sqrt(1 - z²)).
        assert!((most - 1.205).abs() < 0.03, "{most}");
        assert!((s.at.x - 1.0).abs() < 1e-3 && s.speed.length() < 1e-2);
    }

    #[test]
    fn straps_hold() {
        assert!((soft(0.001, 0.1) - 0.001).abs() < 1e-5);
        assert!(soft(50.0, 0.1) <= 0.1 && soft(-50.0, 0.1) >= -0.1);
    }
}
