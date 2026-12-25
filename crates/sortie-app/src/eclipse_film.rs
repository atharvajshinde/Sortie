//! The cutscene that runs when the sun goes out in the race with the moon: one
//! slow camera move without a cut. It leaves the player's view, drifts along
//! the side of the jet, comes round behind it below the black sun and goes
//! back into the player's view. An autopilot keeps the jet in the shadow.

use glam::DVec3;
use sortie_core::eclipse::{Eclipse, MOON_RATIO, MoonShadow, ShadowPlace};
use sortie_render::camera::CameraBasis;
use sortie_render::ui_overlay::Letterbox;
use sortie_sim::aircraft::{AircraftState, ControlInputs};

/// Height of the black bars, part of the picture.
const BAR: f64 = 0.10;
/// The bars and the colder light come and go in this time, seconds.
const FADE_S: f64 = 2.0;
/// In its first and last moments the camera is still in the cockpit, seconds.
const HOME_S: f64 = 0.1;

/// Where the camera stands at one time.
struct Key {
    at_s: f64,
    /// Behind the jet, to its right and above it, metres.
    place: [f64; 3],
    /// It looks at this height above the jet, metres.
    lift: f64,
    fov_deg: f64,
}

const fn key(at_s: f64, place: [f64; 3], lift: f64, fov_deg: f64) -> Key {
    Key {
        at_s,
        place,
        lift,
        fov_deg,
    }
}

/// Between the player's view at the start and at [`END_S`].
const KEYS: [Key; 7] = [
    key(1.8, [-1.0, 12.0, 5.0], 0.5, 44.0),
    key(4.0, [-3.0, 32.0, 0.8], 0.0, 30.0),
    key(6.6, [8.0, 31.0, 0.4], 0.0, 30.0),
    key(8.8, [24.0, 18.0, -0.8], 1.5, 38.0),
    key(10.8, [31.0, 4.0, -2.2], 4.5, 46.0),
    key(12.8, [37.0, 0.0, -3.0], 6.5, 46.0),
    key(14.4, [17.0, 1.5, 7.0], 3.0, 50.0),
];
const END_S: f64 = 16.0;

/// The film in progress.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EclipseFilm {
    time_s: f64,
}

/// The jet as the camera needs it, render-world.
#[derive(Debug, Clone, Copy)]
pub struct Subject {
    pub jet_m: DVec3,
    pub forward: DVec3,
    /// The view the player had and gets back.
    pub own: Shot,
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

impl EclipseFilm {
    /// Moves on; false once it is over.
    pub fn advance(&mut self, dt_s: f64) -> bool {
        self.time_s += dt_s;
        self.time_s < END_S
    }

    /// The camera is in the player's own view, whose cockpit may be drawn.
    pub fn is_home(&self) -> bool {
        self.time_s < HOME_S || self.time_s > END_S - HOME_S
    }

    /// Strength of the cold, hard, grainy look.
    pub fn look(&self) -> f32 {
        smooth(self.time_s.min(END_S - self.time_s) / FADE_S) as f32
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
        let own = Shot {
            // From the jet, so that all of it moves with it.
            pos_m: s.own.pos_m - s.jet_m,
            look: s.own.look.normalize_or(ahead),
            ..s.own
        };
        // All that the camera does at key `i`; the first and last are home.
        let at = |i: usize| -> (f64, Shot) {
            if i == 0 {
                return (0.0, own);
            }
            let Some(k) = KEYS.get(i - 1) else {
                return (END_S, own);
            };
            let [back, side, high] = k.place;
            let pos_m = right * side + up * high - ahead * back;
            let shot = Shot {
                pos_m,
                look: (up * k.lift - pos_m).normalize_or(ahead),
                vertical_fov_deg: k.fov_deg,
            };
            (k.at_s, shot)
        };
        let last = KEYS.len() + 1;
        let i = KEYS
            .iter()
            .position(|k| self.time_s < k.at_s)
            .unwrap_or(KEYS.len());
        let ((t0, a), (t1, b)) = (at(i), at(i + 1));
        let span = t1 - t0;
        let t = ((self.time_s - t0) / span).clamp(0.0, 1.0);
        // The speed at a key is that from the one before to the one after; the
        // camera starts and ends at rest. So nothing jerks.
        let speed = |i: usize| -> (DVec3, DVec3, f64) {
            if i == 0 || i == last {
                return (DVec3::ZERO, DVec3::ZERO, 0.0);
            }
            let ((t0, a), (t1, b)) = (at(i - 1), at(i + 1));
            let k = 1.0 / (t1 - t0);
            (
                (b.pos_m - a.pos_m) * k,
                (b.look - a.look) * k,
                (b.vertical_fov_deg - a.vertical_fov_deg) * k,
            )
        };
        let (va, vb) = (speed(i), speed(i + 1));
        let (t2, t3) = (t * t, t * t * t);
        let (h0, h1) = (2.0 * t3 - 3.0 * t2 + 1.0, 3.0 * t2 - 2.0 * t3);
        let (g0, g1) = ((t3 - 2.0 * t2 + t) * span, (t3 - t2) * span);
        Shot {
            pos_m: s.jet_m + a.pos_m * h0 + b.pos_m * h1 + va.0 * g0 + vb.0 * g1,
            look: a.look * h0 + b.look * h1 + va.1 * g0 + vb.1 * g1,
            vertical_fov_deg: a.vertical_fov_deg * h0
                + b.vertical_fov_deg * h1
                + va.2 * g0
                + vb.2 * g1,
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

    #[test]
    fn it_is_one_calm_move_out_of_the_cockpit_and_back() {
        let jet_m = DVec3::new(100.0, 14_500.0, -50.0);
        let forward = DVec3::new(0.97, 0.02, -0.2);
        let own = Shot {
            pos_m: jet_m + forward * 5.0 + DVec3::Y,
            look: forward,
            vertical_fov_deg: 60.0,
        };
        let s = Subject {
            jet_m,
            forward,
            own,
        };
        let dt_s = 1.0 / 60.0;
        let mut film = EclipseFilm::default();
        let mut last = film.shot(&s);
        assert!(last.pos_m.distance(own.pos_m) < 1e-6);
        while film.advance(dt_s) {
            let shot = film.shot(&s);
            let mps = shot.pos_m.distance(last.pos_m) / dt_s;
            let turn = shot.look.angle_between(last.look).to_degrees() / dt_s;
            assert!(
                mps < 35.0 && turn < 110.0,
                "{film:?}: {mps} m/s, {turn} deg/s"
            );
            last = shot;
        }
        assert!(last.pos_m.distance(own.pos_m) < 0.2, "{last:?}");
    }
}
