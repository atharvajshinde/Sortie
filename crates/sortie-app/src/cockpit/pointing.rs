//! Finds the control under the pointer.
//!
//! Everything here is in the cockpit's own axes, with the design eye point as
//! the origin: x to the left, y up, z forward, metres.

use glam::{Quat, Vec3};
use sortie_assets::ControlSite;
use sortie_render::cinema::Lens;

use crate::cameras::CameraPose;

/// The pilot's eye and what it sees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Eye {
    pos_m: Vec3,
    right: Vec3,
    up: Vec3,
    forward: Vec3,
    /// Tangents of half the angle of view, across and up.
    tan_half: [f32; 2],
    /// What bends the picture in cinema mode.
    lens: Option<Lens>,
}

/// Where a control is on the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OnScreen {
    /// Shares of the width and the height, from the top left corner.
    pub at: [f32; 2],
    /// Its size as a share of the height.
    pub radius: f32,
}

impl OnScreen {
    /// It lies inside the picture.
    pub fn is_visible(&self) -> bool {
        self.at.iter().all(|v| (0.0..=1.0).contains(v))
    }
}

impl Eye {
    /// The eye of a camera in the cockpit of a jet with this attitude.
    pub fn new(pose: &CameraPose, jet: Quat, aspect: f32, cinema: bool) -> Self {
        let own = jet.inverse();
        let tan_y = (0.5 * pose.vertical_fov_rad).tan();
        Self {
            pos_m: pose.head_offset_m,
            right: own * Vec3::from(pose.basis.right),
            up: own * Vec3::from(pose.basis.up),
            forward: own * Vec3::from(pose.basis.forward),
            tan_half: [tan_y * aspect, tan_y],
            lens: cinema.then(|| Lens::new(aspect)),
        }
    }

    /// Direction of the ray through this point of the screen.
    fn ray(&self, at: [f32; 2]) -> Vec3 {
        let at = self.lens.map_or(at, |l| l.flat(at));
        let x = (2.0 * at[0] - 1.0) * self.tan_half[0];
        let y = (1.0 - 2.0 * at[1]) * self.tan_half[1];
        (self.forward + self.right * x + self.up * y).normalize()
    }

    /// Where a control is on the screen. `None` if it is behind the eye.
    pub fn project(&self, site: &ControlSite) -> Option<OnScreen> {
        let to = site.centre_m - self.pos_m;
        let depth = to.dot(self.forward);
        if depth < 0.01 {
            return None;
        }
        let x = to.dot(self.right) / (depth * self.tan_half[0]);
        let y = to.dot(self.up) / (depth * self.tan_half[1]);
        let flat = [0.5 + 0.5 * x, 0.5 - 0.5 * y];
        Some(OnScreen {
            at: self.lens.map_or(flat, |l| l.seen(flat)),
            radius: 0.5 * site.radius_m / (depth * self.tan_half[1]),
        })
    }

    /// Which way to look for a control that is not in the picture.
    pub fn way_to(&self, site: &ControlSite) -> &'static str {
        let to = site.centre_m - self.pos_m;
        let (x, y) = (to.dot(self.right), to.dot(self.up));
        let across = x.abs() > 0.5 * y.abs();
        let along = y.abs() > 0.5 * x.abs();
        match (across, along, x > 0.0, y > 0.0) {
            (true, true, true, true) => "up and right",
            (true, true, true, false) => "down and right",
            (true, true, false, true) => "up and left",
            (true, true, false, false) => "down and left",
            (true, false, true, _) => "right",
            (true, false, false, _) => "left",
            (false, _, _, true) => "up",
            (false, _, _, false) => "down",
        }
    }

    /// The control nearest to the middle of the pointer's ray, measured in
    /// the control's own size, so that small ones win beside large ones.
    pub fn pick(&self, at: [f32; 2], sites: &[Option<ControlSite>]) -> Option<usize> {
        let ray = self.ray(at);
        sites
            .iter()
            .enumerate()
            .filter_map(|(i, site)| {
                let site = site.as_ref()?;
                let to = site.centre_m - self.pos_m;
                let along = to.dot(ray);
                let miss = (to - ray * along).length() / site.radius_m;
                (along > 0.0 && miss < 1.0).then_some((i, miss))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use sortie_render::camera::CameraBasis;

    /// Looks ahead and a little down, in a jet that banks and climbs.
    pub fn eye(yaw_rad: f32, pitch_rad: f32) -> Eye {
        eye_with(yaw_rad, pitch_rad, false)
    }

    fn eye_with(yaw_rad: f32, pitch_rad: f32, cinema: bool) -> Eye {
        let jet = Quat::from_euler(glam::EulerRot::YXZ, 1.1, -0.3, 0.7);
        let head = Quat::from_rotation_y(yaw_rad) * Quat::from_rotation_x(-pitch_rad);
        let axis = |v: Vec3| (jet * head * v).to_array();
        let pose = CameraPose {
            pos_m: glam::DVec3::new(9000.0, 1200.0, -4000.0),
            basis: CameraBasis {
                right: axis(-Vec3::X),
                up: axis(Vec3::Y),
                forward: axis(Vec3::Z),
            },
            vertical_fov_rad: 1.1,
            draw_cockpit: true,
            head_offset_m: Vec3::new(0.02, -0.01, 0.03),
            label: "",
        };
        Eye::new(&pose, jet, 16.0 / 9.0, cinema)
    }

    fn site(x: f32, y: f32, z: f32, radius_m: f32) -> Option<ControlSite> {
        Some(ControlSite {
            centre_m: Vec3::new(x, y, z),
            radius_m,
        })
    }

    #[test]
    fn a_control_is_picked_where_it_is_seen() {
        let sites = [
            site(0.2, -0.3, 0.6, 0.015),
            site(0.17, -0.3, 0.6, 0.015),
            None,
            site(0.0, 0.0, -0.5, 0.05),
        ];
        let e = eye(0.0, -0.4);
        for i in 0..2 {
            let seen = e.project(&sites[i].expect("there")).expect("ahead");
            assert!(seen.is_visible());
            assert_eq!(e.pick(seen.at, &sites), Some(i));
        }
        assert_eq!(e.pick([0.9, 0.1], &sites), None);
        assert_eq!(e.project(&sites[3].expect("there")), None, "behind");
    }

    #[test]
    fn the_lens_of_cinema_mode_does_not_mislead_the_mouse() {
        // Small and near the edge of the picture, where the lens bends most.
        let sites = [site(0.50, -0.42, 0.6, 0.006)];
        let place = |cinema| {
            let e = eye_with(0.0, -0.15, cinema);
            let seen = e.project(&sites[0].expect("there")).expect("ahead");
            assert!(seen.is_visible(), "{seen:?}");
            (e, seen.at)
        };
        let ((plain, flat), (bent, seen)) = (place(false), place(true));
        assert_ne!(flat, seen);
        assert_eq!(bent.pick(seen, &sites), Some(0));
        assert_eq!(plain.pick(seen, &sites), None, "a lens nobody told of");
    }

    #[test]
    fn a_small_button_wins_beside_a_large_one() {
        let sites = [site(0.0, -0.2, 0.6, 0.10), site(0.03, -0.2, 0.6, 0.01)];
        let e = eye(0.0, -0.3);
        let small = e.project(&sites[1].expect("there")).expect("ahead");
        assert_eq!(e.pick(small.at, &sites), Some(1));
    }

    #[test]
    fn the_way_to_a_hidden_control_is_told() {
        let e = eye(0.0, 0.0);
        let way = |x, y, z| e.way_to(&site(x, y, z, 0.01).expect("there"));
        assert_eq!(way(0.5, -0.5, 0.1), "down and left");
        assert_eq!(way(-0.5, 0.0, 0.1), "right");
        assert_eq!(way(0.0, -0.6, 0.1), "down");
    }
}
