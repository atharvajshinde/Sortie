//! `--reel`: a flight for the camera. A small file says which camera sees the
//! jet when, how the jet flies, and when it shoots. The trailer is recorded
//! with it (`scripts/trailer.py`); nothing in the game uses it.

use std::path::Path;

use glam::{DQuat, DVec2, DVec3, Vec2};
use serde::Deserialize;
use sortie_sim::aircraft::{AircraftState, ControlInputs};

use crate::mounted::{Mount, Shake, View, look};

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub enum Camera {
    /// Bolted to the player's jet.
    On(Mount),
    /// Bolted to the first other aircraft.
    OnFoe(Mount),
    /// Flies along with the jet and stays level: places on its course.
    Beside(Mount),
    /// The same beside the first other aircraft.
    BesideFoe(Mount),
    /// Bolted to the player's first missile in the air.
    OnMissile(Mount),
    /// Goes along with the pilot who has ejected and stays level: places on
    /// the course of the jet, from the pilot's hips.
    BesidePilot(Mount),
    /// Stands where the jet would be after `lead_s`, `right` and `up` metres
    /// from there, and looks after it.
    Stands {
        lead_s: f64,
        right: f64,
        up: f64,
        fov: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
struct Shot {
    at: f64,
    camera: Camera,
    /// 0 to 1.
    #[serde(default)]
    drama: f64,
}

/// How the jet flies from `at` on, in straight lines between.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
struct Flight {
    at: f64,
    /// Degrees to the right; more than 180 rolls round.
    #[serde(default)]
    bank: f64,
    /// Degrees of the nose above the horizon.
    #[serde(default)]
    climb: f64,
    /// Metres above the sea to hold instead of `climb`; 0 leaves it to that.
    #[serde(default)]
    height: f64,
    /// Stick pulled on top of that, 0 to 1.
    #[serde(default)]
    pull: f64,
    #[serde(default)]
    throttle: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum Act {
    Gun,
    Missile,
    Flare,
    Eject,
    GearUp,
}

/// Where the pilot looks from `at` on, degrees right and up.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
struct Glance {
    at: f64,
    right: f64,
    up: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename = "Reel")]
struct Script {
    shots: Vec<Shot>,
    /// Without it the flight goes on as it would.
    #[serde(default)]
    flight: Vec<Flight>,
    #[serde(default)]
    glances: Vec<Glance>,
    /// What is done from when to when.
    #[serde(default)]
    acts: Vec<(f64, f64, Act)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reel {
    script: Script,
    time_s: f64,
    /// Shot and place of the camera that stands.
    stands: Option<(usize, DVec3)>,
    /// Where on the runway the jet stood at the start, north and east, and the
    /// way it pointed, radians.
    line: Option<(DVec2, f64)>,
}

/// An aircraft before the camera: its place, how a model is turned, its speed.
#[derive(Debug, Clone, Copy)]
pub struct Seen {
    pub at_m: DVec3,
    pub turn: DQuat,
    pub vel_mps: DVec3,
}

/// What a camera of a reel can see besides the player's jet.
#[derive(Debug, Clone, Copy, Default)]
pub struct Others {
    pub foe: Option<Seen>,
    pub missile: Option<Seen>,
    pub pilot: Option<Seen>,
}

/// Stick for each radian the roll is off, and against each radian a second it
/// rolls; the same as in the film of the eclipse. With 3.5 the jet rocked.
const ROLL_STICK: f64 = 1.5;
const ROLL_DAMP: f64 = 0.4;
/// The roll comes this much later than the bank that is asked for, seconds.
const ROLL_LATE_S: f64 = 0.40;
/// Stick for each g beyond level flight.
const TURN_PULL: f64 = 0.13;
/// The time in which a pilot on the runway wants to be back on the line,
/// seconds, the pedal for each radian the way there is off, and against each
/// radian a second the nose swings.
const LINE_S: f64 = 2.5;
const LINE_PEDAL: f64 = 5.0;
const YAW_DAMP: f64 = 1.5;

impl Reel {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        Self::read(&text)
    }

    fn read(text: &str) -> Result<Self, String> {
        let script: Script = ron::from_str(text).map_err(|e| e.to_string())?;
        if script.shots.first().is_none_or(|s| s.at > 0.0) {
            return Err("its first shot must be at 0".to_owned());
        }
        Ok(Self {
            script,
            time_s: 0.0,
            stands: None,
            line: None,
        })
    }

    pub fn time_s(&self) -> f64 {
        self.time_s
    }

    fn shot(&self) -> (usize, &Shot) {
        let n = (self.script.shots.iter())
            .rposition(|s| s.at <= self.time_s + 1e-6)
            .unwrap_or(0);
        (n, &self.script.shots[n])
    }

    /// `land_m` is the height of the ground at a place.
    pub fn step(&mut self, dt_s: f64, jet: &Seen, land_m: impl Fn(f64, f64) -> f64) {
        self.time_s += dt_s;
        let (n, shot) = self.shot();
        if let Camera::Stands {
            lead_s, right, up, ..
        } = shot.camera
            && self.stands.is_none_or(|(of, _)| of != n)
        {
            let along = jet.vel_mps.normalize_or(DVec3::NEG_Z);
            let side = along.cross(DVec3::Y).normalize_or(DVec3::X);
            let mut at = jet.at_m + jet.vel_mps * lead_s + side * right + DVec3::Y * up;
            at.y = at.y.max(land_m(at.x, at.z) + 2.0);
            self.stands = Some((n, at));
        }
    }

    /// A shot of something that is not there shows the jet.
    pub fn view(&self, jet: &Seen, others: &Others, mach: f64) -> View {
        let (n, shot) = self.shot();
        let shake = Shake::of(self.time_s, mach, 1.0, shot.drama);
        let foe = others.foe.as_ref().unwrap_or(jet);
        let level = |s: &Seen| {
            let flat = DVec3::new(s.vel_mps.x, 0.0, s.vel_mps.z).normalize_or(DVec3::Z);
            DQuat::from_rotation_y(flat.x.atan2(flat.z))
        };
        match shot.camera {
            Camera::On(m) => m.view(jet.at_m, jet.turn, &shake),
            Camera::OnFoe(m) => m.view(foe.at_m, foe.turn, &shake),
            Camera::Beside(m) => m.view(jet.at_m, level(jet), &shake),
            Camera::BesideFoe(m) => m.view(foe.at_m, level(foe), &shake),
            Camera::OnMissile(m) => {
                let missile = others.missile.as_ref().unwrap_or(jet);
                m.view(missile.at_m, missile.turn, &shake)
            }
            Camera::BesidePilot(m) => {
                let pilot = others.pilot.as_ref().unwrap_or(jet);
                m.view(pilot.at_m, level(jet), &shake)
            }
            Camera::Stands { fov, .. } => {
                let from = self
                    .stands
                    .filter(|s| s.0 == n)
                    .map_or(jet.at_m + DVec3::Y * 20.0, |s| s.1);
                look(from, jet.at_m, fov, &shake)
            }
        }
    }

    /// True while the camera flies along with an aircraft.
    pub fn rides(&self) -> bool {
        !matches!(self.shot().1.camera, Camera::Stands { .. })
    }

    /// How hard the picture shakes, 0 to 1.
    pub fn drama(&self) -> f32 {
        self.shot().1.drama as f32
    }

    pub fn acts(&self, act: Act) -> bool {
        let now = |a: &&(f64, f64, Act)| a.2 == act && (a.0..a.1).contains(&self.time_s);
        self.script.acts.iter().any(|a| now(&a))
    }

    /// Where the pilot looks, radians to the right and up.
    pub fn gaze(&self) -> Vec2 {
        const TURNS_S: f64 = 0.45;
        let mut gaze = Vec2::ZERO;
        for g in self
            .script
            .glances
            .iter()
            .take_while(|g| g.at <= self.time_s)
        {
            let to = Vec2::new(g.right.to_radians() as f32, g.up.to_radians() as f32);
            let x = ((self.time_s - g.at) / TURNS_S).clamp(0.0, 1.0) as f32;
            gaze = gaze.lerp(to, x * x * (3.0 - 2.0 * x));
        }
        gaze
    }

    /// The keys of the flight before and after `at_s`, and how far it is from
    /// one to the other: it leaves and arrives softly, so that nothing jolts.
    fn keys(&self, at_s: f64) -> Option<(Flight, Flight, f64)> {
        let keys = &self.script.flight;
        let last = *keys.last()?;
        let (a, b) = match keys.iter().position(|k| k.at > at_s) {
            Some(0) => (keys[0], keys[0]),
            Some(i) => (keys[i - 1], keys[i]),
            None => (last, last),
        };
        let x = ((at_s - a.at) / (b.at - a.at).max(1e-3)).clamp(0.0, 1.0);
        Some((a, b, x * x * (3.0 - 2.0 * x)))
    }

    /// How far the jet is right of the line it started on, metres, and how fast
    /// that grows, m/s.
    fn beside(&self, st: &AircraftState) -> Option<(f64, f64)> {
        let (from, heading) = self.line?;
        let right = DVec2::new(-heading.sin(), heading.cos());
        Some((
            (st.pos_ned_m.truncate() - from).dot(right),
            st.vel_ned_mps.truncate().dot(right),
        ))
    }

    /// The feet of a pilot who holds the middle of the runway: the wind and the
    /// wheels push every jet aside.
    fn feet(&self, st: &AircraftState) -> f64 {
        let (Some((_, heading)), Some((off_m, off_mps))) = (self.line, self.beside(st)) else {
            return 0.0;
        };
        if !st.gear.weight_on_wheels {
            return 0.0;
        }
        let speed = st.vel_ned_mps.truncate().length().max(8.0);
        // Towards the line, but never sharply.
        let to = ((-off_m / LINE_S - off_mps) / speed).clamp(-0.08, 0.08);
        let (yaw, ..) = st.euler_rad();
        let turned = (yaw - heading).sin();
        let slow = 1.0 - (speed / 40.0).min(1.0);
        ((to - slow * turned) * LINE_PEDAL - st.omega_body_rad_s.z * YAW_DAMP).clamp(-0.6, 0.6)
    }

    /// The hands on the controls, if the file has the jet fly.
    pub fn flies(&mut self, st: &AircraftState, now: &ControlInputs) -> Option<ControlInputs> {
        let (a, b, x) = self.keys(self.time_s)?;
        if self.line.is_none() && st.gear.weight_on_wheels {
            self.line = Some((st.pos_ned_m.truncate(), st.euler_rad().0));
        }
        let mix = |a: f64, b: f64| a + (b - a) * x;
        let (_, pitch, roll) = st.euler_rad();
        let (from, to, y) = self.keys(self.time_s + ROLL_LATE_S)?;
        let bank = (from.bank + (to.bank - from.bank) * y).to_radians();
        let off = (bank - roll).sin().atan2((bank - roll).cos());
        let rates = st.omega_body_rad_s;
        let upright = roll.cos().max(0.0);
        let nose = if a.height > 0.0 && b.height > 0.0 {
            let up_mps = ((mix(a.height, b.height) - st.altitude_m()) * 0.7).clamp(-40.0, 40.0);
            // In a turn the lift has to carry the jet and to bend its way.
            let carry = if upright > 0.0 {
                1.0 / upright.max(0.22) - 1.0
            } else {
                0.0
            };
            (up_mps - st.climb_rate_mps()) * 0.02 * upright.sqrt() + carry * TURN_PULL
        } else {
            (mix(a.climb, b.climb).to_radians() - pitch) * 2.2 * roll.cos()
        };
        Some(ControlInputs {
            pitch: (nose + mix(a.pull, b.pull) - rates.y * 0.3).clamp(-1.0, 1.0),
            roll: (off * ROLL_STICK - rates.x * ROLL_DAMP).clamp(-1.0, 1.0),
            yaw: self.feet(st),
            throttle: mix(a.throttle, b.throttle).clamp(0.0, 1.0),
            airbrake: 0.0,
            gear_down: now.gear_down && !self.acts(Act::GearUp),
            eject: now.eject || self.acts(Act::Eject),
            ..*now
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sortie_sim::aircraft::AircraftSpec;

    const TEXT: &str = "Reel(
        shots: [
            (at: 0.0, camera: On((eye: (5.0, 0.0, 1.0), aim: (0.0, 0.0, 1.0), fov: 60.0))),
            (at: 1.0, camera: Stands(lead_s: 1.0, right: 20.0, up: -500.0, fov: 40.0), drama: 0.5),
        ],
        flight: [(at: 0.0, throttle: 1.0), (at: 2.0, bank: 90.0, throttle: 1.0)],
        acts: [(0.5, 0.8, Gun)],
    )";

    #[test]
    fn a_reel_cuts_flies_and_shoots_in_time() {
        let mut reel = Reel::read(TEXT).expect("a sound reel");
        let mut jet = Seen {
            at_m: DVec3::new(0.0, 100.0, 0.0),
            turn: DQuat::IDENTITY,
            vel_mps: DVec3::new(0.0, 0.0, 200.0),
        };
        let jet_ron =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft/f16c/aircraft.ron");
        let spec = AircraftSpec::load(&jet_ron).expect("a jet");
        let st = AircraftState::airborne(&spec, DVec3::NEG_Z * 100.0, 0.0, 200.0, 0.5, 0.8);
        let mut stood = None;
        for k in 1..=120 {
            jet.at_m += jet.vel_mps / 60.0;
            reel.step(1.0 / 60.0, &jet, |_, _| 90.0);
            let t = f64::from(k) / 60.0;
            assert_eq!(reel.acts(Act::Gun), (0.5..0.8).contains(&reel.time_s()));
            assert_eq!(reel.rides(), t < 1.0 - 1e-6, "{t}");
            let v = reel.view(&jet, &Others::default(), 0.6);
            if reel.rides() {
                assert!(v.pos_m.distance(jet.at_m) < 6.0);
            } else {
                let first = *stood.get_or_insert(v.pos_m);
                assert!(v.pos_m.distance(first) < 0.05 && v.pos_m.y > 91.9);
            }
            let hands = reel.flies(&st, &ControlInputs::default()).expect("flies");
            assert!(hands.throttle > 0.99 && hands.roll >= 0.0);
        }
        assert!(stood.is_some());
        assert!(Reel::read("Reel(shots: [])").is_err());
    }
}
