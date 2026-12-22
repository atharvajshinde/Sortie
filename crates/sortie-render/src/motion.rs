//! What moved between two frames, for motion blur.
//!
//! The world is blurred by the camera's own motion. Each nearby jet carries
//! its own motion instead, so the jet a chase camera follows, or a bandit the
//! padlock view tracks, stays sharp while the ground streaks past.

use glam::{DVec3, Mat4, Quat, Vec3};

use crate::lit::view_projection;
use crate::scene::Scene;

/// Jets that carry their own motion; farther ones are a few pixels wide.
pub const MAX_JETS: usize = 4;
/// A camera that jumps farther than this in one frame was cut, not flown.
const CUT_DISTANCE_M: f64 = 120.0;
/// Cosine of the turn in one frame that counts as a cut (30 degrees).
const CUT_COS: f32 = 0.866;
/// A jet farther than this from where it was is another jet.
const SAME_JET_M: f64 = 120.0;

/// Motion of the frame being drawn relative to the one before it. All
/// matrices take camera-space points (x right, y up, -z ahead, metres).
#[derive(Debug, Clone, PartialEq)]
pub struct Motion {
    /// Camera space to the previous frame's clip space.
    pub world_to_previous: Mat4,
    /// For each nearby jet: camera space to the jet's own axes, and from
    /// those to the previous frame's clip space.
    pub jets: Vec<(Mat4, Mat4)>,
    /// The cockpit fills the near field; it never blurs.
    pub in_cockpit: bool,
    /// Tangents of half the horizontal and vertical field of view.
    pub tan_half_fov: [f32; 2],
}

#[derive(Debug, Clone)]
struct Pose {
    view_proj: Mat4,
    camera_m: DVec3,
    forward: Vec3,
    in_cockpit: bool,
    jets: Vec<(DVec3, Quat)>,
}

/// Remembers the last frame.
#[derive(Debug, Default)]
pub struct MotionTracker {
    previous: Option<Pose>,
}

impl MotionTracker {
    /// Takes the next frame and returns its motion, or `None` when there is
    /// nothing to compare it with: the first frame, a menu backdrop or a cut.
    pub fn advance(&mut self, scene: &Scene) -> Option<Motion> {
        if scene.studio.is_some() {
            self.previous = None;
            return None;
        }
        let basis = &scene.view.camera;
        let now = Pose {
            view_proj: view_projection(&scene.view),
            camera_m: scene.camera_pos_m,
            forward: Vec3::from(basis.forward),
            in_cockpit: scene.cockpit.is_some(),
            jets: scene
                .aircraft
                .iter()
                .map(|a| (scene.camera_pos_m + a.position_rel_m.as_dvec3(), a.rotation))
                .collect(),
        };
        let old = self.previous.replace(now.clone())?;
        let cut = old.in_cockpit != now.in_cockpit
            || old.camera_m.distance(now.camera_m) > CUT_DISTANCE_M
            || old.forward.dot(now.forward) < CUT_COS;
        if cut {
            return None;
        }
        let axes = Mat4::from_cols(
            Vec3::from(basis.right).extend(0.0),
            Vec3::from(basis.up).extend(0.0),
            (-now.forward).extend(0.0),
            glam::Vec4::W,
        );
        let moved = Mat4::from_translation((now.camera_m - old.camera_m).as_vec3());

        let mut near: Vec<&(DVec3, Quat)> = now.jets.iter().collect();
        near.sort_by(|a, b| {
            let d = |j: &(DVec3, Quat)| j.0.distance_squared(now.camera_m);
            d(a).total_cmp(&d(b))
        });
        let jets = near
            .into_iter()
            .take(MAX_JETS)
            .filter_map(|&(at, rotation)| {
                let (was_at, was_rotation) = old
                    .jets
                    .iter()
                    .min_by(|a, b| a.0.distance(at).total_cmp(&b.0.distance(at)))
                    .filter(|j| j.0.distance(at) < SAME_JET_M)?;
                let pose = Mat4::from_rotation_translation(rotation, (at - now.camera_m).as_vec3());
                let was = Mat4::from_rotation_translation(
                    *was_rotation,
                    (*was_at - old.camera_m).as_vec3(),
                );
                Some((pose.inverse() * axes, old.view_proj * was))
            })
            .collect();
        let tan_v = (scene.view.vertical_fov_rad * 0.5).tan();
        Some(Motion {
            world_to_previous: old.view_proj * moved * axes,
            jets,
            in_cockpit: now.in_cockpit,
            tan_half_fov: [tan_v * scene.view.aspect, tan_v],
        })
    }

    /// Forgets the last frame, so the next one does not blur.
    pub fn reset(&mut self) {
        self.previous = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::TestScene;
    use glam::Vec2;

    fn scene() -> Scene {
        let mut s = TestScene::AircraftChase.frame(1.0, 1280, 720);
        s.aircraft.truncate(1);
        s
    }

    /// Screen position (NDC) of a camera-space point under `m`.
    fn ndc(m: Mat4, p: Vec3) -> Vec2 {
        let c = m * p.extend(1.0);
        Vec2::new(c.x, c.y) / c.w
    }

    fn here(m: &Motion, p: Vec3) -> Vec2 {
        Vec2::new(
            p.x / -p.z / m.tan_half_fov[0],
            p.y / -p.z / m.tan_half_fov[1],
        )
    }

    const POINT: Vec3 = Vec3::new(12.0, -7.0, -80.0);

    #[test]
    fn the_first_frame_and_a_still_camera_do_not_blur() {
        let mut t = MotionTracker::default();
        assert!(t.advance(&scene()).is_none());
        let m = t.advance(&scene()).expect("motion");
        let d = ndc(m.world_to_previous, POINT) - here(&m, POINT);
        assert!(d.length() < 1e-4, "{d}");
    }

    #[test]
    fn a_followed_jet_stays_sharp_while_the_world_moves() {
        let mut t = MotionTracker::default();
        let mut s = scene();
        t.advance(&s);
        // Camera and jet both move 4 m sideways; the jet's place relative to
        // the camera does not change.
        s.camera_pos_m += Vec3::from(s.view.camera.right).as_dvec3() * 4.0;
        let m = t.advance(&s).expect("motion");
        let world = ndc(m.world_to_previous, POINT) - here(&m, POINT);
        assert!(world.x > 0.02, "{world}");
        let (to_jet, to_previous) = m.jets[0];
        let nose = Vec3::new(0.0, 0.0, 6.0);
        let p = to_jet.inverse().transform_point3(nose);
        assert!((ndc(to_previous, nose) - here(&m, p)).length() < 1e-4);
    }

    #[test]
    fn cuts_and_menus_do_not_blur() {
        let mut t = MotionTracker::default();
        let mut s = scene();
        t.advance(&s);
        s.camera_pos_m.x += 5_000.0;
        assert!(t.advance(&s).is_none());
        assert!(t.advance(&s).is_some());
        t.reset();
        assert!(t.advance(&s).is_none());
    }

    #[test]
    fn a_new_jet_far_from_the_old_one_has_no_motion() {
        let mut t = MotionTracker::default();
        let mut s = scene();
        t.advance(&s);
        s.aircraft[0].position_rel_m.x += 900.0;
        assert!(t.advance(&s).expect("motion").jets.is_empty());
    }
}
