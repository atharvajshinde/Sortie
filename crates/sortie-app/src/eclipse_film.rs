//! The cutscene that runs when the sun goes out in the race with the moon: the
//! flyby camera in slow motion. It waits in the air and lets the jet come past
//! three times: close by, across the burning horizon, and over its
//! shoulder into the black sun. An autopilot keeps the jet in the shadow.

use glam::DVec3;
use sortie_core::eclipse::{Eclipse, MOON_RATIO, MoonShadow, ShadowPlace};
use sortie_render::camera::CameraBasis;
use sortie_render::ui_overlay::Letterbox;
use sortie_sim::aircraft::{AircraftState, ControlInputs};

/// Height of the black bars, part of the picture.
const BAR: f64 = 0.10;
/// The bars and the colder light come in this time and go in that, seconds.
const FADE_S: [f64; 2] = [1.0, 0.25];
/// When the camera jumps ahead for the next pass, and the end, seconds.
const CUTS_S: [f64; 3] = [5.0, 9.6, 16.5];
const END_S: f64 = CUTS_S[2];
/// Behind the jet the camera ends on the line from the sun through it, metres.
const INTO_SUN_M: f64 = 430.0;

/// The film in progress.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EclipseFilm {
    time_s: f64,
}

/// The jet and the sun as the camera needs them, render-world.
#[derive(Debug, Clone, Copy)]
pub struct Subject {
    pub jet_m: DVec3,
    pub forward: DVec3,
    /// Unit vector towards the sun.
    pub sun: DVec3,
}

/// Where the camera is and what it sees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shot {
    pub pos_m: DVec3,
    pub look: DVec3,
    pub vertical_fov_deg: f64,
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The way through a pass: fast at both ends, slow where the jet is near.
fn slow_middle(t: f64) -> f64 {
    let turn = std::f64::consts::TAU;
    t + 0.55 * (turn * t).sin() / turn
}

/// The angle that fits `height_m` at `away_m`, degrees.
fn lens_deg(height_m: f64, away_m: f64) -> f64 {
    (2.0 * (0.5 * height_m).atan2(away_m)).to_degrees()
}

impl EclipseFilm {
    /// Moves on; false once it is over.
    pub fn advance(&mut self, dt_s: f64) -> bool {
        self.time_s += dt_s;
        self.time_s < END_S
    }

    /// The jet is just now closest to the camera in its first or last pass.
    pub fn roars_past(&self, dt_s: f64) -> bool {
        [0.5 * CUTS_S[0], CUTS_S[1] + 1.4]
            .iter()
            .any(|at| (self.time_s - dt_s..self.time_s).contains(at))
    }

    /// Strength of the cold, hard, grainy look.
    pub fn look(&self) -> f32 {
        smooth((self.time_s / FADE_S[0]).min((END_S - self.time_s) / FADE_S[1])) as f32
    }

    /// The film may begin with the song, a moment before the last of the sun is
    /// gone: then it fades here.
    pub fn eclipse(&self, seen: Eclipse) -> Eclipse {
        if seen.is_total() || self.time_s > END_S * 0.5 {
            return seen;
        }
        let gone = smooth(self.time_s / 0.8) as f32;
        let [a, b] = seen.moon_off;
        let whole = 0.95 * (MOON_RATIO as f32 - 1.0) / a.hypot(b).max(1e-6);
        let k = 1.0 + (whole - 1.0) * gone;
        Eclipse {
            moon_off: [a * k, b * k],
            covered: seen.covered + (1.0 - seen.covered) * gone,
        }
    }

    pub fn shot(&self, s: &Subject) -> Shot {
        let up = DVec3::Y;
        let ahead = DVec3::new(s.forward.x, 0.0, s.forward.z).normalize_or(DVec3::X);
        let right = ahead.cross(up);
        let from_jet = |far: f64, side: f64, high: f64| ahead * far + right * side + up * high;
        let pass = CUTS_S
            .iter()
            .position(|cut| self.time_s < *cut)
            .unwrap_or(CUTS_S.len() - 1);
        let from_s = if pass == 0 { 0.0 } else { CUTS_S[pass - 1] };
        let t = ((self.time_s - from_s) / (CUTS_S[pass] - from_s)).clamp(0.0, 1.0);
        // From the jet, so that the camera falls back along it at a fraction of
        // its speed: past a camera that stands still it is gone in a second.
        let (place, aim, fov) = match pass {
            // Out of the glow behind, close by, and off towards the sun.
            0 => {
                let place = from_jet(260.0 - 520.0 * slow_middle(t), 23.0, -4.0);
                (place, DVec3::ZERO, lens_deg(24.0, place.length()).max(8.0))
            }
            // From the other side, across the horizon through the frame.
            1 => {
                let place = from_jet(34.0 - 68.0 * t, -78.0, -5.0);
                (place, from_jet(22.0 - 44.0 * t, 0.0, -5.0), 24.0)
            }
            // Over the camera's shoulder, and into the black sun, where it stays.
            _ => {
                // Gentle after the cut, and it settles long before the end.
                let gone = smooth((t / 0.85).powf(0.8));
                let (from, to) = (from_jet(130.0, 42.0, -5.0), -s.sun * INTO_SUN_M);
                let mut place = from.lerp(to, gone);
                // It sinks late, so that the glow stays behind the jet.
                place.y = from.y + (to.y - from.y) * gone * gone;
                (place, DVec3::ZERO, lens_deg(27.0, place.length()).max(8.5))
            }
        };
        Shot {
            pos_m: s.jet_m + place,
            look: (aim - place).normalize_or(ahead),
            vertical_fov_deg: fov.min(62.0),
        }
    }

    /// Black bars that slide in and out.
    pub fn letterbox(&self) -> Letterbox {
        Letterbox {
            bar: (BAR * f64::from(self.look())) as f32,
            fade: 0.0,
            logo: 0.0,
            hint: None,
        }
    }
}

/// The view along `look`, level.
pub fn basis_along(look: DVec3) -> CameraBasis {
    let d = look.normalize_or(DVec3::NEG_Z);
    let heading = d.x.atan2(-d.z);
    CameraBasis::from_heading_pitch(heading as f32, d.y.clamp(-1.0, 1.0).asin() as f32)
}

/// Seconds until the full shadow reaches somebody at `place` who flies with
/// `along_mps` in its direction. `None` if it does not come nearer.
pub fn time_to_totality_s(shadow: &MoonShadow, place: &ShadowPlace, along_mps: f64) -> Option<f64> {
    if place.eclipse.is_total() {
        return Some(0.0);
    }
    let half = shadow.umbra_radius_m.powi(2) - place.right_m.powi(2);
    let gap_m = place.ahead_m - half.max(0.0).sqrt();
    let closing = shadow.speed_mps - along_mps;
    (half > 0.0 && gap_m > 0.0 && closing > 1.0).then_some(gap_m / closing)
}

/// Keeps the jet level, on the way of the shadow and near its middle. `now`
/// gives the switches, which stay as they are.
pub fn hold_in_shadow(
    st: &AircraftState,
    shadow: &MoonShadow,
    place: &ShadowPlace,
    now: &ControlInputs,
) -> ControlInputs {
    let (heading, _, roll) = st.euler_rad();
    let turn =
        shadow.heading_deg.to_radians() - heading - (place.right_m / 20_000.0).clamp(-0.3, 0.3);
    let turn = turn.sin().atan2(turn.cos());
    let sink = -st.climb_rate_mps().clamp(-60.0, 60.0);
    let faster = st.tas_mps - shadow.speed_mps;
    ControlInputs {
        pitch: (sink * 0.02 - st.omega_body_rad_s.y * 0.3).clamp(-0.3, 0.4),
        roll: (((turn * 2.0).clamp(-0.6, 0.6) - roll) * 1.5 - st.omega_body_rad_s.x * 0.4)
            .clamp(-0.6, 0.6),
        yaw: 0.0,
        // The burners stay lit for the picture.
        throttle: (0.8 + (-0.015 * place.ahead_m - faster) * 0.05).clamp(0.82, 1.0),
        airbrake: 0.0,
        ..*now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn subject() -> Subject {
        Subject {
            jet_m: DVec3::new(100.0, 14_500.0, -50.0),
            forward: DVec3::new(0.97, 0.02, -0.2),
            sun: DVec3::new(0.93, 0.31, -0.20).normalize(),
        }
    }

    #[test]
    fn the_jet_comes_past_without_a_jerk_and_never_touches_the_camera() {
        let s = subject();
        let dt_s = 1.0 / 60.0;
        let mut film = EclipseFilm::default();
        let mut last = film.shot(&s);
        let mut cuts = 0;
        while film.advance(dt_s) {
            let shot = film.shot(&s);
            assert!(shot.pos_m.distance(s.jet_m) > 14.0, "{film:?}: too near");
            let mps = shot.pos_m.distance(last.pos_m) / dt_s;
            if CUTS_S
                .iter()
                .any(|c| (film.time_s - dt_s..film.time_s).contains(c))
            {
                cuts += 1;
            } else {
                assert!(mps < 300.0, "{film:?}: {mps} m/s");
            }
            last = shot;
        }
        assert_eq!(cuts, 2);
    }

    #[test]
    fn it_ends_with_the_jet_before_the_sun() {
        let s = subject();
        let film = EclipseFilm {
            time_s: END_S - 1e-3,
        };
        let off = film.shot(&s).look.angle_between(s.sun).to_degrees();
        assert!(off < 0.1, "{off}");
    }
}
