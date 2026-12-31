//! Small cameras bolted to a jet. They turn and roll with its whole attitude,
//! and what they show shakes finely with its engines and the air.

use glam::{DQuat, DVec3};
use serde::Deserialize;
use sortie_render::camera::CameraBasis;

/// Where a camera sits on the jet: metres ahead of its middle, to its right and
/// up.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Mount {
    pub eye: (f64, f64, f64),
    /// The point it looks at, in the same three directions.
    pub aim: (f64, f64, f64),
    /// Height of the picture, degrees.
    pub fov: f64,
}

/// A camera: its place in the render world, its axes and the height of its
/// picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub pos_m: DVec3,
    pub basis: CameraBasis,
    pub fov_rad: f64,
}

/// How a mounted camera shakes at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Shake {
    /// Clock of the shaking, seconds. It alone gives the place in the swing, so
    /// the picture does not depend on the frame rate.
    pub time_s: f64,
    /// 0 is a camera on the ground, 1 the hardest; a blow goes beyond.
    pub level: f64,
}

/// Turn at the hardest, degrees, and way, metres. Small, and quicker than what
/// makes people sick, which is slower than 1 Hz (set by eye).
const TURN_DEG: f64 = 0.55;
const WAY_M: f64 = 0.005;
/// A blow is gone to a third in this time, seconds.
const BLOW_S: f64 = 0.16;
/// Swings that never fit each other, Hz, and their shares.
const SWINGS: [(f64, f64); 4] = [(5.3, 0.30), (8.9, 0.32), (12.7, 0.24), (14.6, 0.14)];

impl Shake {
    /// How hard the jet shakes a camera: with the speed of sound twice over,
    /// full reheat and all of the `drama` it is 1.
    pub fn of(time_s: f64, mach: f64, reheat: f64, drama: f64) -> Self {
        let level = 0.08 + 0.08 * (mach / 2.0).min(1.0) + 0.09 * reheat + 0.75 * drama;
        Self {
            time_s,
            level: level.clamp(0.0, 1.0),
        }
    }

    /// The same after a blow of `strength` some `since_s` ago.
    pub fn hit(self, strength: f64, since_s: f64) -> Self {
        let blow = strength * (-since_s / BLOW_S).exp();
        Self {
            level: self.level + if since_s >= 0.0 { blow } else { 0.0 },
            ..self
        }
    }

    /// One of the ways it can swing, `-1..=1` at the hardest.
    fn swing(&self, way: u32) -> f64 {
        let off = f64::from(way) * 1.93;
        let sum = SWINGS.iter().zip(0..).map(|(&(hz, share), k)| {
            let hz = hz * (1.0 + 0.031 * f64::from(way));
            share * (std::f64::consts::TAU * hz * self.time_s + off * f64::from(k + 1)).sin()
        });
        self.level * sum.sum::<f64>()
    }
}

/// Metres ahead, right and up in the axes of a model: `+Z` ahead, `+Y` up.
fn on_jet((ahead, right, up): (f64, f64, f64)) -> DVec3 {
    DVec3::new(-right, up, ahead)
}

/// The picture from `eye` towards `aim` in the axes of a model that is at
/// `jet_m` and turned by `turn`.
fn picture(jet_m: DVec3, turn: DQuat, (eye, aim): (DVec3, DVec3), fov: f64, shake: &Shake) -> View {
    let ahead = (aim - eye).normalize_or(DVec3::Z);
    let right = ahead.cross(DVec3::Y).normalize_or(DVec3::NEG_X);
    let up = right.cross(ahead);
    let small = |way| shake.swing(way) * TURN_DEG.to_radians();
    // The horizon tips less than it nods.
    let shaken = DQuat::from_axis_angle(right, small(0))
        * DQuat::from_axis_angle(up, small(1))
        * DQuat::from_axis_angle(ahead, 0.6 * small(2));
    let axis = |v: DVec3| (turn * (shaken * v)).normalize().as_vec3().to_array();
    let way = DVec3::new(shake.swing(3), shake.swing(4), shake.swing(5)) * WAY_M;
    View {
        pos_m: jet_m + turn * (eye + way),
        basis: CameraBasis {
            right: axis(right),
            up: axis(up),
            forward: axis(ahead),
        },
        fov_rad: fov.to_radians(),
    }
}

/// The picture of a camera that stands at `from_m` and looks at `at_m`.
pub fn look(from_m: DVec3, at_m: DVec3, fov: f64, shake: &Shake) -> View {
    picture(
        from_m,
        DQuat::IDENTITY,
        (DVec3::ZERO, at_m - from_m),
        fov,
        shake,
    )
}

impl Mount {
    /// The picture of this camera on a jet at `jet_m` that is turned by `turn`.
    pub fn view(&self, jet_m: DVec3, turn: DQuat, shake: &Shake) -> View {
        picture(
            jet_m,
            turn,
            (on_jet(self.eye), on_jet(self.aim)),
            self.fov,
            shake,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDE: Mount = Mount {
        eye: (7.6, -1.25, 0.6),
        aim: (-8.0, -3.6, 0.2),
        fov: 74.0,
    };

    #[test]
    fn it_is_bolted_on() {
        let still = Shake::default();
        let jet = DVec3::new(4_000.0, 9_000.0, -7_000.0);
        let home = SIDE.view(DVec3::ZERO, DQuat::IDENTITY, &still);
        for k in 0..40 {
            let t = f64::from(k);
            let turn = DQuat::from_rotation_y(t) * DQuat::from_rotation_z(0.3 * t);
            let v = SIDE.view(jet, turn, &still);
            // In the axes of the jet nothing ever moves.
            let back = |v: DVec3| turn.inverse() * v;
            assert!(back(v.pos_m - jet).distance(home.pos_m) < 1e-9);
            for (a, b) in [
                (v.basis.forward, home.basis.forward),
                (v.basis.up, home.basis.up),
                (v.basis.right, home.basis.right),
            ] {
                let far =
                    back(glam::Vec3::from(a).as_dvec3()).distance(glam::Vec3::from(b).as_dvec3());
                assert!(far < 1e-6, "{far}");
            }
        }
        // To the left of the jet, looking back.
        assert!(home.pos_m.x > 1.0 && home.basis.forward[2] < -0.9 && home.basis.up[1] > 0.9);
    }

    #[test]
    fn it_shakes_finely_and_the_same_at_every_frame_rate() {
        let at = |t: f64, level: f64| {
            let shake = Shake { time_s: t, level };
            SIDE.view(DVec3::ZERO, DQuat::IDENTITY, &shake)
        };
        let still = at(0.0, 0.0);
        let mut most = 0.0_f32;
        for k in 0..2_000 {
            let v = at(f64::from(k) / 240.0, 1.0);
            let look = glam::Vec3::from(v.basis.forward);
            most = most.max(look.angle_between(still.basis.forward.into()));
            assert!(v.pos_m.distance(still.pos_m) < 0.012);
        }
        // Up to some twelve lines of a picture of 1080.
        assert!((0.30..0.95).contains(&most.to_degrees()), "{most} rad");
        let (calm, hard) = (Shake::of(0.0, 0.8, 0.0, 0.0), Shake::of(0.0, 2.0, 1.0, 1.0));
        assert!(calm.level < 0.3 && (hard.level - 1.0).abs() < 1e-9);
    }
}
