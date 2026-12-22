//! Camera orientation helpers.
//!
//! World convention for rendering: right-handed, **Y up**, and a heading
//! (azimuth) of zero looks along **-Z**, increasing clockwise when seen from
//! above (towards +X). Angles are radians.

use glam::DVec3;

/// Unit direction for an azimuth/elevation pair.
pub fn direction(azimuth_rad: f32, elevation_rad: f32) -> [f32; 3] {
    let (sa, ca) = azimuth_rad.sin_cos();
    let (se, ce) = elevation_rad.sin_cos();
    [sa * ce, se, -ca * ce]
}

/// An orthonormal camera basis in world space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraBasis {
    /// Screen-right direction.
    pub right: [f32; 3],
    /// Screen-up direction.
    pub up: [f32; 3],
    /// Viewing direction.
    pub forward: [f32; 3],
}

impl CameraBasis {
    /// Basis for a camera with the given heading and pitch and no roll.
    pub fn from_heading_pitch(heading_rad: f32, pitch_rad: f32) -> Self {
        let forward = direction(heading_rad, pitch_rad);
        let (s, c) = heading_rad.sin_cos();
        let right = [c, 0.0, s];
        let up = cross(right, forward);
        Self { right, up, forward }
    }

    /// Builds an orthonormal right-handed camera basis looking from `eye` toward
    /// `target`, using `up_hint` to resolve roll (with an automatic fallback if
    /// looking straight along `up_hint`).
    pub fn look_at(eye: DVec3, target: DVec3, up_hint: DVec3) -> Self {
        let dir = target - eye;
        let forward = if dir.length_squared() > 1e-12 {
            dir.normalize()
        } else {
            DVec3::NEG_Z
        };
        let hint = if up_hint.length_squared() > 1e-12 {
            up_hint.normalize()
        } else {
            DVec3::Y
        };
        let mut right = forward.cross(hint);
        if right.length_squared() < 1e-8 {
            // Looking straight up or down: pick a stable horizontal reference.
            let fallback = if forward.x.abs() < 0.9 {
                DVec3::X
            } else {
                DVec3::Z
            };
            right = forward.cross(fallback);
        }
        let right = right.normalize();
        let up = right.cross(forward).normalize();
        Self {
            right: [right.x as f32, right.y as f32, right.z as f32],
            up: [up.x as f32, up.y as f32, up.z as f32],
            forward: [forward.x as f32, forward.y as f32, forward.z as f32],
        }
    }
}

/// Ensures a world-space camera position stays at least `clearance_m` above `ground_y_m`.
#[inline]
pub fn clamp_above_terrain(mut pos: DVec3, ground_y_m: f64, clearance_m: f64) -> DVec3 {
    let min_y = ground_y_m + clearance_m.max(0.5);
    if pos.y < min_y {
        pos.y = min_y;
    }
    pos
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6)
    }

    #[test]
    fn heading_zero_looks_down_negative_z() {
        assert!(close(direction(0.0, 0.0), [0.0, 0.0, -1.0]));
        assert!(close(
            direction(std::f32::consts::FRAC_PI_2, 0.0),
            [1.0, 0.0, 0.0]
        ));
        assert!(close(
            direction(0.0, std::f32::consts::FRAC_PI_2),
            [0.0, 1.0, 0.0]
        ));
    }

    #[test]
    fn basis_is_orthonormal_and_right_handed() {
        for &(h, p) in &[(0.0, 0.0), (0.7, 0.2), (-2.5, -0.4), (3.0, 1.2)] {
            let b = CameraBasis::from_heading_pitch(h, p);
            for v in [b.right, b.up, b.forward] {
                assert!((dot(v, v) - 1.0).abs() < 1e-5);
            }
            assert!(dot(b.right, b.up).abs() < 1e-5);
            assert!(dot(b.right, b.forward).abs() < 1e-5);
            assert!(dot(b.up, b.forward).abs() < 1e-5);
            // right x up = -forward for a right-handed camera looking down -Z.
            let back = cross(b.right, b.up);
            assert!(close(back, b.forward.map(|c| -c)));
            // No roll: right stays horizontal, up has a positive Y component.
            assert!(b.right[1].abs() < 1e-6);
            assert!(b.up[1] > 0.0);
        }
    }

    #[test]
    fn look_at_is_orthonormal_including_zenith() {
        for target in [
            DVec3::new(10.0, 5.0, -20.0),
            DVec3::new(0.0, 100.0, 0.0),
            DVec3::new(0.0, -100.0, 0.0),
        ] {
            let b = CameraBasis::look_at(DVec3::ZERO, target, DVec3::Y);
            for v in [b.right, b.up, b.forward] {
                assert!((dot(v, v) - 1.0).abs() < 1e-5);
            }
            assert!(dot(b.right, b.up).abs() < 1e-5);
            assert!(dot(b.right, b.forward).abs() < 1e-5);
            assert!(dot(b.up, b.forward).abs() < 1e-5);
            let back = cross(b.right, b.up);
            assert!(close(back, b.forward.map(|c| -c)));
        }
    }

    #[test]
    fn terrain_clamp_raises_underground_camera() {
        let p = clamp_above_terrain(DVec3::new(100.0, 50.0, 200.0), 120.0, 3.0);
        assert_eq!(p.y, 123.0);
        let p2 = clamp_above_terrain(DVec3::new(100.0, 250.0, 200.0), 120.0, 3.0);
        assert_eq!(p2.y, 250.0);
    }
}
