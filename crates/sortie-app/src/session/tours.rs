//! A camera and a hand in the cockpit (`--tour`) in a session.

use glam::{DVec3, Quat, Vec3};
use sortie_render::camera::CameraBasis;

use super::FlightSession;
use crate::cameras::CameraPose;
use crate::cockpit::Push;
use crate::tour::Touch;

impl FlightSession {
    pub(super) fn step_tour(&mut self, dt_s: f64) {
        let Some(mut tour) = self.tour.take() else {
            return;
        };
        if tour.step(dt_s as f32) {
            self.cockpit.let_go();
        }
        while let Some((id, touch)) = tour.take_touch() {
            let push = match touch {
                Touch::Next | Touch::Hold(_) => Push::Next,
                Touch::Back => Push::Back,
                Touch::Up => Push::Up,
                Touch::Down => Push::Down,
            };
            let holds = matches!(touch, Touch::Hold(_));
            let mut p = self.places();
            if !self.cockpit.touch(&id, push, holds, &mut p) {
                tracing::warn!("the tour names an unknown control: {id}");
            }
            self.take_places(&p);
        }
        self.tour = Some(tour);
    }

    /// Puts the camera of the tour in the cockpit.
    pub(super) fn tour_view(&self, pose: &mut CameraPose, jet_m: DVec3, turn: Quat) {
        let Some(tour) = &self.tour else {
            return;
        };
        let (eye, aim, fov) = tour.view();
        let forward = (aim - eye).normalize_or(Vec3::Z);
        let right = forward.cross(Vec3::Y).normalize_or(Vec3::NEG_X);
        let axis = |v: Vec3| (turn * v).normalize().to_array();
        pose.pos_m = jet_m + (turn * (self.eye_point_local + eye)).as_dvec3();
        pose.basis = CameraBasis {
            right: axis(right),
            up: axis(right.cross(forward)),
            forward: axis(forward),
        };
        pose.vertical_fov_rad = fov.to_radians();
        pose.head_offset_m = eye;
        pose.draw_cockpit = true;
    }
}
