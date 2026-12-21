//! Coordinate-frame conversions between simulation NED/FRD, render world
//! (Y-up, -Z north) and glTF model space (+Z forward, +Y up, -X right; D-052).
//!
//! Keeping every axis permutation in this single audited module prevents
//! sign-convention bugs across physics, terrain queries and rendering.

use glam::{DMat3, DQuat, DVec3, Quat};

/// Converts a simulation NED world position `(north, east, down)` in metres
/// to Sortie's Y-up render world `(east, up, south)` where heading 0 is `-Z`.
#[inline]
pub fn ned_to_render_pos(ned: DVec3) -> DVec3 {
    DVec3::new(ned.y, -ned.z, -ned.x)
}

/// Converts a Y-up render world position `(east, up, south)` in metres
/// back to simulation NED `(north, east, down)`.
#[inline]
pub fn render_to_ned_pos(render: DVec3) -> DVec3 {
    DVec3::new(-render.z, render.x, -render.y)
}

/// Converts a simulation NED vector (velocity, acceleration, direction) to
/// render Y-up coordinates.
#[inline]
pub fn ned_to_render_vec(v: DVec3) -> DVec3 {
    DVec3::new(v.y, -v.z, -v.x)
}

/// Converts a render Y-up vector back to simulation NED coordinates.
#[inline]
pub fn render_to_ned_vec(v: DVec3) -> DVec3 {
    DVec3::new(-v.z, v.x, -v.y)
}

/// Builds a NED-from-FRD body attitude quaternion from aerospace 3-2-1 Euler
/// angles: `heading_rad` (0 = north, +pi/2 = east), `pitch_rad` (+nose up),
/// `roll_rad` (+right wing down).
pub fn quat_from_euler_ned(heading_rad: f64, pitch_rad: f64, roll_rad: f64) -> DQuat {
    let q_yaw = DQuat::from_rotation_z(heading_rad);
    let q_pitch = DQuat::from_rotation_y(pitch_rad);
    let q_roll = DQuat::from_rotation_x(roll_rad);
    (q_yaw * q_pitch * q_roll).normalize()
}

/// Extracts aerospace 3-2-1 Euler angles `(heading_rad, pitch_rad, roll_rad)`
/// from a NED-from-FRD quaternion.
///
/// * `heading_rad` in `0..TAU` (0 = north, pi/2 = east)
/// * `pitch_rad` in `-pi/2..=pi/2` (+nose up)
/// * `roll_rad` in `-pi..=pi` (+right wing down)
pub fn euler_from_quat_ned(q: DQuat) -> (f64, f64, f64) {
    let fwd = q * DVec3::X;
    let right = q * DVec3::Y;
    let down = q * DVec3::Z;
    let pitch = (-fwd.z).clamp(-1.0, 1.0).asin();
    let heading = fwd.y.atan2(fwd.x).rem_euclid(std::f64::consts::TAU);
    let roll = right.z.atan2(down.z);
    (heading, pitch, roll)
}

/// Converts a simulation attitude quaternion (`q_ned_from_frd`) into the
/// render-space orientation for a canonical glTF aircraft model whose local
/// axes are **+Z forward, +Y up, -X right** (D-052).
///
/// Identity NED/FRD (wings level, nose north along render `-Z`) maps glTF `+Z`
/// to render `-Z`, glTF `+Y` to render `+Y`, and glTF `+X` (left wing) to
/// render `-X` (west).
pub fn sim_quat_to_render_gltf(q_ned_from_frd: DQuat) -> Quat {
    // Aircraft basis vectors in render world:
    let fwd_r = ned_to_render_vec(q_ned_from_frd * DVec3::X);
    let right_r = ned_to_render_vec(q_ned_from_frd * DVec3::Y);
    let up_r = ned_to_render_vec(q_ned_from_frd * (-DVec3::Z));
    // glTF model axes: +X = left (-right_r), +Y = up (up_r), +Z = forward (fwd_r).
    let m = DMat3::from_cols(-right_r, up_r, fwd_r);
    DQuat::from_mat3(&m).normalize().as_quat()
}

/// Converts a simulation attitude quaternion (`q_ned_from_frd`) into a render
/// camera basis `(right, up, forward)` in Y-up render world.
pub fn sim_quat_to_render_basis(q_ned_from_frd: DQuat) -> ([f32; 3], [f32; 3], [f32; 3]) {
    let fwd = ned_to_render_vec(q_ned_from_frd * DVec3::X).normalize();
    let right = ned_to_render_vec(q_ned_from_frd * DVec3::Y).normalize();
    let up = ned_to_render_vec(q_ned_from_frd * (-DVec3::Z)).normalize();
    (
        [right.x as f32, right.y as f32, right.z as f32],
        [up.x as f32, up.y as f32, up.z as f32],
        [fwd.x as f32, fwd.y as f32, fwd.z as f32],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use std::f64::consts::FRAC_PI_2;

    #[test]
    fn ned_render_round_trip_and_axes() {
        // 100 m north, 250 m east, 1500 m altitude (down = -1500)
        let ned = DVec3::new(100.0, 250.0, -1500.0);
        let ren = ned_to_render_pos(ned);
        assert_eq!(ren, DVec3::new(250.0, 1500.0, -100.0));
        assert_eq!(render_to_ned_pos(ren), ned);
    }

    #[test]
    fn euler_round_trip() {
        for &(h, p, r) in &[(0.0, 0.0, 0.0), (1.2, 0.3, -0.5), (5.5, -0.4, 0.8)] {
            let q = quat_from_euler_ned(h, p, r);
            let (hh, pp, rr) = euler_from_quat_ned(q);
            assert!((hh - h).abs() < 1e-10, "heading {hh} vs {h}");
            assert!((pp - p).abs() < 1e-10, "pitch {pp} vs {p}");
            assert!((rr - r).abs() < 1e-10, "roll {rr} vs {r}");
        }
    }

    #[test]
    fn gltf_model_axes_map_to_render_world_correctly() {
        // Level flight due North (heading 0): glTF +Z (nose) -> render -Z (north),
        // glTF +Y (up) -> render +Y (up), glTF -X (right wing) -> render +X (east).
        let q_north = sim_quat_to_render_gltf(DQuat::IDENTITY);
        assert!((q_north * Vec3::Z - Vec3::NEG_Z).length() < 1e-5);
        assert!((q_north * Vec3::Y - Vec3::Y).length() < 1e-5);
        assert!((q_north * Vec3::NEG_X - Vec3::X).length() < 1e-5);

        // Level flight due East (heading 90 deg): glTF +Z (nose) -> render +X (east).
        let q_east = sim_quat_to_render_gltf(quat_from_euler_ned(FRAC_PI_2, 0.0, 0.0));
        assert!((q_east * Vec3::Z - Vec3::X).length() < 1e-5);
        assert!((q_east * Vec3::Y - Vec3::Y).length() < 1e-5);

        // Nose pitched up 30 deg flying North: glTF +Z points up and north.
        let q_climb = sim_quat_to_render_gltf(quat_from_euler_ned(0.0, 30f64.to_radians(), 0.0));
        let nose = q_climb * Vec3::Z;
        assert!((nose.y - 0.5).abs() < 1e-5);
        assert!(nose.z < -0.85);
    }
}
