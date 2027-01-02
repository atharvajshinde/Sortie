//! What moved between two frames, for motion blur.
//!
//! The world is blurred by the camera's own motion. Jets are never blurred,
//! whatever they do: they are what the player looks at.

use glam::{DVec3, Mat4, Vec3};

use crate::aircraft::AircraftInstance;
use crate::lit::view_projection;
use crate::scene::Scene;

/// Jets that are kept sharp; farther ones are a few pixels wide.
pub const MAX_JETS: usize = 8;
/// A camera that jumps farther than this in one frame was cut, not flown.
const CUT_DISTANCE_M: f64 = 120.0;
/// Cosine of the turn in one frame that counts as a cut (30 degrees).
const CUT_COS: f32 = 0.866;

/// Default F-16C-sized box (center, half-extents) that is kept sharp, in jet axes, metres.
pub const DEFAULT_JET_BOX: (Vec3, Vec3) = (Vec3::new(0.0, 1.0, 0.5), Vec3::new(5.4, 2.7, 9.0));

/// Where a nearby jet is: nothing in this box blurs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SharpJet {
    /// Camera space to the axes of the jet.
    pub local: Mat4,
    pub center: Vec3,
    pub half: Vec3,
}

/// Motion of the frame being drawn relative to the one before it. All
/// matrices take camera-space points (x right, y up, -z ahead, metres).
#[derive(Debug, Clone, PartialEq)]
pub struct Motion {
    /// Camera space to the previous frame's clip space.
    pub world_to_previous: Mat4,
    /// The nearby jets, which stay sharp.
    pub jets: Vec<SharpJet>,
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
}

/// Remembers the last frame.
#[derive(Debug, Default)]
pub struct MotionTracker {
    previous: Option<Pose>,
}

impl MotionTracker {
    /// Takes the next frame and returns its motion, or `None` when there is
    /// nothing to compare it with: the first frame, a menu backdrop or a cut.
    pub fn advance(
        &mut self,
        scene: &Scene,
        jet_box: impl Fn(u8) -> (Vec3, Vec3),
    ) -> Option<Motion> {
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

        let mut near: Vec<&AircraftInstance> = scene.aircraft.iter().collect();
        near.sort_by(|a, b| {
            let d = |j: &AircraftInstance| j.position_rel_m.length_squared();
            d(a).total_cmp(&d(b))
        });
        let jets = near
            .into_iter()
            .take(MAX_JETS)
            .map(|a| {
                let pose = Mat4::from_rotation_translation(a.rotation, a.position_rel_m);
                let (center, half) = jet_box(a.model);
                SharpJet {
                    local: pose.inverse() * axes,
                    center,
                    half,
                }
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
        assert!(t.advance(&scene(), |_| DEFAULT_JET_BOX).is_none());
        let m = t.advance(&scene(), |_| DEFAULT_JET_BOX).expect("motion");
        let d = ndc(m.world_to_previous, POINT) - here(&m, POINT);
        assert!(d.length() < 1e-4, "{d}");
    }

    #[test]
    fn jets_stay_sharp_however_they_move_while_the_world_streaks() {
        let mut t = MotionTracker::default();
        let mut s = scene();
        t.advance(&s, |_| DEFAULT_JET_BOX);
        s.camera_pos_m += Vec3::from(s.view.camera.right).as_dvec3() * 4.0;
        // The jet comes from far away and turns, too.
        s.aircraft[0].position_rel_m.x += 900.0;
        s.aircraft[0].rotation *= glam::Quat::from_rotation_z(0.4);
        let m = t.advance(&s, |_| DEFAULT_JET_BOX).expect("motion");
        let world = ndc(m.world_to_previous, POINT) - here(&m, POINT);
        assert!(world.x > 0.02, "{world}");
        // What lies in this box is left out of the blur.
        let nose = Vec3::new(0.0, 0.0, 6.0);
        let jet = m.jets[0];
        let a = &s.aircraft[0];
        let rel = a.position_rel_m + a.rotation * nose;
        let c = &s.view.camera;
        let on = |v: [f32; 3]| Vec3::from(v).dot(rel);
        let seen = Vec3::new(on(c.right), on(c.up), -on(c.forward));
        assert!((jet.local.transform_point3(seen) - nose).length() < 1e-2);
        assert!((nose - jet.center).abs().cmplt(jet.half).all());
    }

    #[test]
    fn cuts_and_menus_do_not_blur() {
        let mut t = MotionTracker::default();
        let mut s = scene();
        t.advance(&s, |_| DEFAULT_JET_BOX);
        s.camera_pos_m.x += 5_000.0;
        assert!(t.advance(&s, |_| DEFAULT_JET_BOX).is_none());
        assert!(t.advance(&s, |_| DEFAULT_JET_BOX).is_some());
        t.reset();
        assert!(t.advance(&s, |_| DEFAULT_JET_BOX).is_none());
    }

    #[test]
    fn each_model_receives_its_own_bounds() {
        let mut t = MotionTracker::default();
        let mut s = TestScene::AircraftChase.frame(1.0, 1280, 720);
        s.aircraft.truncate(2);
        if s.aircraft.len() < 2 {
            let mut second = s.aircraft[0];
            second.position_rel_m += Vec3::new(30.0, 0.0, 0.0);
            s.aircraft.push(second);
        }
        s.aircraft[0].model = 0;
        s.aircraft[1].model = 1;
        let fighter = (Vec3::new(0.0, 1.0, 0.2), Vec3::new(7.8, 3.0, 10.5));
        let bomber = (Vec3::new(0.0, 3.5, -1.0), Vec3::new(29.2, 6.5, 25.0));
        let lookup = |m| if m == 1 { bomber } else { fighter };
        t.advance(&s, lookup);
        let motion = t.advance(&s, lookup).expect("motion");
        assert_eq!(motion.jets.len(), 2);
        assert!(motion.jets.iter().any(|j| (j.center, j.half) == fighter));
        assert!(motion.jets.iter().any(|j| (j.center, j.half) == bomber));
    }
}
