//! Flights set up to be looked at, asked for on the command line.

use glam::DVec3;
use sortie_core::ships::ShipKind;
use sortie_sim::aim::push_aim;

use super::Game;
use crate::cameras::FreeCamera;
use crate::session::{CrashDemo, EngineDemo};

impl Game {
    /// Scripted dogfight for screenshots.
    pub fn setup_combat_demo(&mut self) {
        if self.can_fight()
            && let Some(f) = &mut self.flight
        {
            f.session.setup_combat_demo();
        }
    }

    /// Puts the jet at this Mach number and height above the ground, for
    /// screenshots.
    pub fn start_at(&mut self, mach: f64, agl_m: f64) {
        if let (Some(f), Some((_, terrain))) = (&mut self.flight, &self.terrain) {
            f.session.start_at(mach, agl_m, terrain);
        }
    }

    /// Puts the aim circle off the nose, for screenshots.
    pub fn point_aim(&mut self, right_rad: f64, up_rad: f64) {
        if let Some(f) = &mut self.flight {
            let nose = f.session.world.player().state.att * DVec3::X;
            let aim = push_aim(nose, right_rad, up_rad, nose, std::f64::consts::PI);
            f.session.steering.point(aim);
        }
    }

    /// Ends the flight in this way, for pictures.
    pub fn setup_crash_demo(&mut self, demo: CrashDemo) {
        if let (Some(f), Some((_, t))) = (&mut self.flight, &self.terrain) {
            f.session.setup_crash_demo(demo, t);
        }
    }

    /// Shows the engines of a twin one by one, with numbers.
    pub fn setup_engine_demo(&mut self, demo: EngineDemo) {
        if let Some(f) = &mut self.flight {
            f.session.setup_engine_demo(demo);
        }
    }

    /// Dive at the bombing range, for screenshots.
    pub fn setup_bomb_demo(&mut self) {
        if self.can_fight()
            && let Some(f) = &mut self.flight
        {
            f.session.setup_bomb_demo();
        }
    }

    /// Dive at a ship, for screenshots.
    pub fn setup_ship_demo(&mut self, kind: ShipKind) {
        if self.can_fight()
            && let Some(f) = &mut self.flight
        {
            f.session.setup_ship_demo(kind);
        }
    }

    /// The computer taxis the jet, for screenshots.
    pub fn setup_taxi_demo(&mut self, start_m: f64, flies: bool) {
        if let (Some(f), Some((_, t))) = (&mut self.flight, &self.terrain) {
            f.session.setup_taxi_demo(t, start_m, flies);
        }
    }

    /// Fight flown by the computer on both sides, for recordings.
    pub fn setup_dogfight_demo(&mut self) {
        if self.can_fight()
            && let Some(f) = &mut self.flight
        {
            f.session.setup_dogfight_demo();
        }
    }

    /// Puts the free camera at `cam`, or beside the jet.
    pub fn place_free_camera(&mut self, cam: Option<FreeCamera>) {
        match (cam, &self.flight) {
            (Some(c), _) => self.free_cam = c,
            (None, Some(f)) => f.session.place_free_camera(&mut self.free_cam),
            (None, None) => {}
        }
    }
}
