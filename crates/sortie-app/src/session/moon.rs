//! The race with the moon: the player's place in its shadow, and the film
//! that shows how the night catches the jet.

use std::path::Path;

use glam::{DVec3, Quat};
use sortie_core::eclipse::{MoonShadow, ShadowPlace};
use sortie_core::night::NightSky;
use sortie_render::aircraft::AircraftInstance;
use sortie_render::jumper::Aboard;
use sortie_render::ui_overlay::Letterbox;
use sortie_sim::combat::PlayerCombatCommands;
use sortie_sim::frames;
use sortie_terrain::Terrain;

use super::FlightSession;
use crate::cameras::CameraPose;
use crate::night_film::{Chase, FilmSound, NightFilm, Subject, autopilot};

/// A press this soon after the film began was meant for the jet, seconds.
const GRACE_S: f64 = 0.4;

impl FlightSession {
    /// The moon's shadow over this mission, and the player's place in it.
    pub fn eclipse(&self) -> Option<(MoonShadow, ShadowPlace)> {
        let at = self.world.player().state.render_pos_m();
        self.mission.as_ref()?.eclipse_at(self.world.sim_time_s, at)
    }

    /// The jet runs from the shadow in a way that can be filmed.
    fn chase(&self) -> Option<Chase> {
        let player = self.world.player();
        if self.projector.is_some()
            || !player.is_alive()
            || player.state.ejection.is_some()
            || self.ending.is_running()
        {
            return None;
        }
        let (shadow, place) = self.eclipse()?;
        let vel = frames::ned_to_render_vec(player.state.vel_ned_mps);
        Some(Chase::new(shadow, place, &player.state, vel))
    }

    pub(super) fn step_night_film(&mut self, dt_s: f64) {
        let chase = self.chase();
        let wanted = self.wants_film;
        if let Some(film) = &mut self.night_film {
            film.wanted = wanted;
            if film.step(dt_s, chase.as_ref()) {
                self.take_back_jet();
            }
        }
    }

    #[cfg(test)]
    pub fn film_time_s(&self) -> Option<f64> {
        self.night_film.as_ref().and_then(NightFilm::time_s)
    }

    /// The film is on, so the player neither flies nor looks round.
    pub fn is_filmed(&self) -> bool {
        self.night_film.as_ref().is_some_and(NightFilm::is_running)
    }

    /// A key was pressed during the film. Returns true if that ends it.
    pub fn skip_film(&mut self) -> bool {
        let chase = self.chase();
        let Some(film) = &mut self.night_film else {
            return false;
        };
        if !film.time_s().is_some_and(|t| t >= GRACE_S) {
            return false;
        }
        film.end(chase.as_ref());
        self.take_back_jet();
        true
    }

    /// Gives the jet to the player as it flies: level, and with the aim circle
    /// on the nose and not where it was before the film.
    fn take_back_jet(&mut self) {
        self.steering.reset();
    }

    /// The autopilot's hands for this tick, if the film flies the jet.
    pub(super) fn film_flies(&mut self) -> Option<PlayerCombatCommands> {
        let bank = self.film_bank_rad()?;
        let chase = self.chase()?;
        if !self.is_filmed() {
            // The aim circle stays on the nose until the player has the jet.
            self.steering.reset();
            let st = &self.world.player().state;
            let (_, pitch, roll) = st.euler_rad();
            let calm = st.omega_body_rad_s.x.abs() < 0.04;
            if calm && roll.abs() < 0.05 && pitch.abs() < 0.15 {
                (self.inputs.pitch, self.inputs.roll) = (0.0, 0.0);
                return None;
            }
        }
        let bank = Some(bank);
        self.inputs = autopilot(&self.world.player().state, &chase, bank, &self.inputs);
        Some(PlayerCombatCommands {
            master_arm: self.master_arm,
            ..PlayerCombatCommands::default()
        })
    }

    fn film_bank_rad(&self) -> Option<f64> {
        self.night_film.as_ref()?.bank_rad(self.accumulator_s)
    }

    /// Puts the eclipse into the sky, as the player or the film sees it.
    pub(super) fn eclipse_sky(&self, night: &mut NightSky) {
        let Some((shadow, place)) = self.eclipse() else {
            return;
        };
        let (shadow, shown) = match &self.night_film {
            Some(film) => film.shown(&shadow, &place),
            None => (shadow, place),
        };
        night.eclipse = shown.eclipse;
        // From the jet; the camera's own place is added once it is known.
        night.shadow = Some(shown.round(&shadow, [0.0; 2]));
    }

    /// Moves the camera to where the film has it, on the jet as it is drawn.
    pub(super) fn film_view(&self, pose: &mut CameraPose, jet_m: DVec3, turn: Quat) {
        let subject = Subject {
            jet_m,
            turn: turn.as_dquat().normalize(),
            mach: self.world.player().state.mach,
        };
        if let Some(v) = self.night_film.as_ref().and_then(|f| f.view(&subject)) {
            pose.pos_m = v.pos_m;
            pose.basis = v.basis;
            pose.vertical_fov_rad = v.fov_rad as f32;
            pose.draw_cockpit = false;
        }
    }

    /// The pilot of the film, in the seat of `jet`, which then leaves out its
    /// own. The film also lights the afterburners in full.
    pub(super) fn film_pilot(&self, jet: &mut AircraftInstance) -> Option<Aboard> {
        if let Some(reel) = &self.reel {
            return self.reel_pilot(reel, jet);
        }
        let acts = self.night_film.as_ref()?.acting()?;
        jet.anim.crew_apart = true;
        jet.anim.afterburner_plume = 1.0;
        jet.anim.plume_apart = 0.0;
        jet.anim.nozzle_open = 1.0;
        let eye = jet.position_rel_m + jet.rotation * self.eye_point_local;
        Some(Aboard {
            eye: (eye, jet.rotation),
            gaze: acts.gaze,
            breath: acts.breath,
            time_s: acts.time_s,
            shaken: acts.shaken,
        })
    }

    /// The file with the music of the film of this mission.
    pub fn film_music(&self) -> Option<&Path> {
        self.night_film.as_ref()?.music()
    }

    /// How far panel, cards and the player's music have gone for the film.
    pub fn film_hush(&self) -> f32 {
        self.night_film.as_ref().map_or(0.0, NightFilm::hush)
    }

    /// Time of the film and what is heard of the jet, while it runs.
    pub(super) fn film_sound(&self) -> Option<(f64, FilmSound)> {
        let film = self.night_film.as_ref()?;
        film.time_s().zip(film.sound())
    }

    pub fn film_letterbox(&self) -> Option<Letterbox> {
        self.night_film.as_ref()?.letterbox()
    }

    /// Flies on by itself, unseen, until the film has run for `time_s`; below 0
    /// it is still to begin. For pictures, and to see the film at once.
    pub fn go_to_film(&mut self, time_s: f64, terrain: &Terrain) {
        const STEP_S: f64 = 1.0 / 60.0;
        const LONGEST_S: f64 = 200.0;
        let mut left = (LONGEST_S / STEP_S) as u32;
        while self
            .night_film
            .as_ref()
            .is_some_and(|f| f.time_s().is_none_or(|t| t + STEP_S < time_s))
            && left > 0
        {
            if let Some(chase) = self.chase() {
                let bank = self.film_bank_rad();
                self.inputs = autopilot(&self.world.player().state, &chase, bank, &self.inputs);
            }
            self.step_sim(terrain, STEP_S, None);
            left -= 1;
        }
        self.steering.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::mission_in;
    use super::*;

    const DT_S: f64 = 1.0 / 60.0;

    fn covered(s: &FlightSession) -> f32 {
        let mut night = NightSky::default();
        s.eclipse_sky(&mut night);
        night.eclipse.covered
    }

    #[test]
    fn a_skip_at_any_moment_gives_back_a_jet_in_safe_flight() {
        for at_s in [0.5, 4.0, 7.4, 12.0, 16.1, 16.3, 21.0, 25.9] {
            let (terrain, mut s) = mission_in("xf15", "21_moon_shadow");
            s.go_to_film(at_s, &terrain);
            assert!(s.is_filmed(), "{at_s} s");
            let shown = covered(&s);
            assert!(s.skip_film() && !s.is_filmed(), "{at_s} s");
            assert!(
                (covered(&s) - shown).abs() < 1e-3,
                "{at_s} s: a jump of the light"
            );
            let from_m = s.world.player().state.altitude_m();
            // Hands off, with the throttle where the film left it.
            for _ in 0..(12.0 / DT_S) as u32 {
                s.step_sim(&terrain, DT_S, None);
                assert!(!s.is_filmed(), "{at_s} s: it began again");
            }
            let st = &s.world.player().state;
            let (_, pitch, roll) = st.euler_rad();
            assert!(s.world.player().is_alive());
            assert!(
                pitch.abs() < 0.2 && roll.abs() < 0.2,
                "{at_s} s: {pitch} {roll}"
            );
            assert!(
                (st.altitude_m() - from_m).abs() < 400.0,
                "{at_s} s: {}",
                st.altitude_m()
            );
            assert!(st.mach > 1.3, "{at_s} s: Mach {}", st.mach);
        }
    }

    #[test]
    fn it_plays_in_full_once_and_leaves_the_jet_in_the_shadow() {
        let (terrain, mut s) = mission_in("xf15", "21_moon_shadow");
        s.go_to_film(0.0, &terrain);
        let mut film_s = 0.0;
        for _ in 0..(60.0 / DT_S) as u32 {
            s.step_sim(&terrain, DT_S, None);
            film_s += if s.is_filmed() { DT_S } else { 0.0 };
            if !s.is_filmed() && film_s > 0.0 {
                break;
            }
        }
        let length_s = s.night_film.as_ref().expect("a film").length_s();
        assert!((film_s - length_s).abs() < 0.2, "{film_s} of {length_s} s");
        assert!(s.eclipse().expect("shadow").1.eclipse.is_total());
        for _ in 0..(5.0 / DT_S) as u32 {
            s.step_sim(&terrain, DT_S, None);
        }
        assert!(!s.is_filmed() && !s.skip_film());
    }

    #[test]
    fn the_film_turns_once_and_calmly_and_loses_nothing_of_the_race() {
        let (terrain, mut s) = mission_in("xf15", "21_moon_shadow");
        s.go_to_film(0.0, &terrain);
        let from_m = s.world.player().state.altitude_m();
        let (mut right, mut left, mut most_g, mut off_m) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
        while s.film_time_s().is_none_or(|t| t < 31.9) {
            s.step_sim(&terrain, DT_S, None);
            let st = &s.world.player().state;
            let roll = st.euler_rad().2.to_degrees();
            (right, left) = (right.max(roll), left.min(roll));
            most_g = most_g.max(st.nz_g);
            off_m = off_m.max((st.altitude_m() - from_m).abs());
            if s.film_time_s().is_some_and(|t| t > 11.0) {
                assert!(roll.abs() < 4.0, "{:?} s: {roll}", s.film_time_s());
            }
        }
        assert!((25.0..35.0).contains(&right), "{right}");
        assert!(left > -5.0, "{left}");
        assert!(most_g < 1.8, "{most_g} g");
        assert!(off_m < 500.0, "{off_m} m");
        let (_, place) = s.eclipse().expect("shadow");
        assert!(place.right_m.abs() < 1_500.0, "{} m beside", place.right_m);
    }

    #[test]
    fn a_player_who_wants_no_film_gets_none() {
        let (terrain, mut s) = mission_in("xf15", "21_moon_shadow");
        s.wants_film = false;
        s.go_to_film(1.0, &terrain);
        assert!(!s.is_filmed() && s.film_hush() == 0.0);
    }
}
