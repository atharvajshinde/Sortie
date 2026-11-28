//! Camera orientation helpers.
//!
//! World convention for rendering: right-handed, **Y up**, and a heading
//! (azimuth) of zero looks along **-Z**, increasing clockwise when seen from
//! above (towards +X). Angles are radians.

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
}
