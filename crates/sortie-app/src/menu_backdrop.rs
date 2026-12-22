//! Camera for the start-menu backdrop: a slow orbit around the player's
//! F-16C, framed so the jet sits to the right of the menu column.

use glam::DVec3;
use sortie_render::camera::{CameraBasis, clamp_above_terrain};

use crate::cameras::CameraPose;

/// One full turn every 90 s: slow enough to read as a calm hero shot.
const ORBIT_PERIOD_S: f64 = 90.0;
/// Distance from the jet's reference point, metres. The F-16C is 15 m long.
const ORBIT_RADIUS_M: f64 = 26.0;
/// Camera height above the jet, metres (about 9 degrees down onto it).
const ORBIT_HEIGHT_M: f64 = 4.0;
/// First frame looks at the front three-quarter view.
const START_ANGLE_RAD: f64 = 0.65;
const FOV_DEG: f32 = 38.0;
/// Shifts the aim point left of the jet so the jet sits at about 64% of the
/// screen width, clear of the 440 px menu column at 1280 x 720.
const FRAME_SHIFT: f64 = 0.24;

/// Orbit pose at `time_s` around a jet at `jet_pos` with render-space basis
/// `(right, up, forward)`.
pub fn orbit_pose(
    jet_pos: DVec3,
    jet_basis: ([f32; 3], [f32; 3], [f32; 3]),
    time_s: f64,
    ground_height_m: &impl Fn(f64, f64) -> f64,
) -> CameraPose {
    let fwd = DVec3::from(jet_basis.2.map(f64::from));
    // Orbit in the horizontal plane around the jet's heading so the framing
    // is the same whichever way the jet points.
    let fwd_h = DVec3::new(fwd.x, 0.0, fwd.z)
        .try_normalize()
        .unwrap_or(DVec3::NEG_Z);
    let right_h = DVec3::new(-fwd_h.z, 0.0, fwd_h.x);
    let a = START_ANGLE_RAD + time_s / ORBIT_PERIOD_S * std::f64::consts::TAU;
    let offset = (fwd_h * a.cos() + right_h * a.sin()) * ORBIT_RADIUS_M;
    let eye = jet_pos + offset + DVec3::Y * ORBIT_HEIGHT_M;
    let eye = clamp_above_terrain(eye, ground_height_m(eye.x, eye.z), 6.0);
    let centred = CameraBasis::look_at(eye, jet_pos, DVec3::Y);
    let right = DVec3::from(centred.right.map(f64::from));
    let target = jet_pos - right * ORBIT_RADIUS_M * FRAME_SHIFT;
    CameraPose {
        pos_m: eye,
        basis: CameraBasis::look_at(eye, target, DVec3::Y),
        vertical_fov_rad: FOV_DEG.to_radians(),
        draw_cockpit: false,
        label: "MENU",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orbit_keeps_its_distance_and_stays_above_ground() {
        let jet = DVec3::new(100.0, 2000.0, -50.0);
        let basis = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]);
        for t in [0.0, 10.0, 45.0, 89.0] {
            let p = orbit_pose(jet, basis, t, &|_, _| 0.0);
            let d = (p.pos_m - jet).length();
            assert!(
                (d - ORBIT_RADIUS_M.hypot(ORBIT_HEIGHT_M)).abs() < 1e-6,
                "{d}"
            );
        }
        let low = orbit_pose(DVec3::new(0.0, 3.0, 0.0), basis, 0.0, &|_, _| 2.0);
        assert!(low.pos_m.y >= 8.0 - 1e-9);
    }

    #[test]
    fn jet_sits_right_of_centre() {
        let jet = DVec3::new(0.0, 2000.0, 0.0);
        let basis = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]);
        let p = orbit_pose(jet, basis, 0.0, &|_, _| 0.0);
        let rel = jet - p.pos_m;
        let right = DVec3::from(p.basis.right.map(f64::from));
        assert!(rel.dot(right) > 0.0);
    }
}
