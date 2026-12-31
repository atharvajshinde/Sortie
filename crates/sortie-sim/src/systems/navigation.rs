//! Where the jet thinks it is, and what leads it on: steerpoints, inertial and
//! satellite navigation, TACAN and the instrument landing system.
//!
//! Only the player's jet has one of these, in [`crate::combat::CombatWorld`].

use std::f64::consts::{PI, TAU};

use super::electrics::Electrics;
use super::panel::{Panel, Switch};
use super::radios::Radios;
use super::spec::Device;
use super::up_front::UpFront;

/// Seconds of a full alignment, and of one from the stored heading (estimated).
const ALIGN_S: f64 = 240.0;
const STORED_S: f64 = 90.0;
/// Seconds without power after which the platform starts anew.
const FORGETS_S: f64 = 10.0;
/// Drift of a platform that is aligned, and what is added for one that is not
/// at all, m/s (estimated).
const DRIFT_MPS: f64 = 0.4;
const ROUGH_DRIFT_MPS: f64 = 15.0;
/// Seconds in which the satellites take an error away.
const SATELLITES_S: f64 = 4.0;
/// A jet slower than this stands still, m/s.
const STILL_MPS: f64 = 0.5;
/// Most steerpoints that it holds.
pub const MOST_POINTS: usize = 25;
/// Reach of TACAN, m, and of the sight to a station per root of the height in
/// metres on both ends (the radio horizon).
const TACAN_M: f64 = 370_000.0;
const HORIZON_M: f64 = 4_120.0;
/// Reach of the localizer and the glide path, m (18 and 10 nautical miles,
/// standard ILS service volume).
const LOCALIZER_M: f64 = 33_336.0;
const GLIDE_M: f64 = 18_520.0;
/// Angle of the glide path, and half the width in which each is received.
const GLIDE_RAD: f64 = 3.0 * PI / 180.0;
const LOCALIZER_WIDE_RAD: f64 = 35.0 * PI / 180.0;
const GLIDE_WIDE_RAD: f64 = 2.3 * PI / 180.0;
/// Full scale of the two needles, radians (the usual 2.5 and 0.7 degrees).
const LOCALIZER_FULL_RAD: f64 = 2.5 * PI / 180.0;
const GLIDE_FULL_RAD: f64 = 0.7 * PI / 180.0;
/// Touchdown point behind the start of the runway, m.
const TOUCHDOWN_M: f64 = 300.0;
/// Nearest to a point at which its place can be taken over, m.
const FIX_M: f64 = 9_000.0;

/// Where the pilot steers to.
#[derive(Debug, Clone, PartialEq)]
pub struct Steerpoint {
    /// Short name.
    pub label: String,
    /// Metres north and east.
    pub at_m: [f64; 2],
    /// Height above the sea, m.
    pub altitude_m: f64,
    /// Time at which to be there, by the clock of the flight.
    pub due_s: Option<f64>,
}

/// An airfield with its radio beacons.
#[derive(Debug, Clone, PartialEq)]
pub struct Station {
    /// Three letters, which it sends in Morse code.
    pub ident: String,
    /// Middle of the runway, metres north and east.
    pub at_m: [f64; 2],
    /// Its height above the sea, m.
    pub elevation_m: f64,
    /// Along the runway, radians.
    pub heading_rad: f64,
    /// Half the runway, m.
    pub half_length_m: f64,
    /// TACAN channel.
    pub tacan: u16,
    /// Frequency of the landing system in tens of kHz, for a landing along
    /// `heading_rad` and for one the other way.
    pub ils: [u16; 2],
}

/// What a TACAN station tells.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tacan {
    /// The way to it, radians.
    pub bearing_rad: f64,
    /// Slant distance, m.
    pub distance_m: f64,
}

/// What the landing system tells. The needles are `-1.0..=1.0` of full scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Landing {
    /// Positive: the runway's line is to the right.
    pub localizer: f64,
    /// Positive: the glide path is above. `None` if it is not received.
    pub glide: Option<f64>,
    /// Heading of the runway, radians.
    pub course_rad: f64,
    /// Distance to the touchdown point, m.
    pub distance_m: f64,
}

/// What the needles on the HUD and the horizontal indicator follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Source {
    #[default]
    Steerpoint,
    Tacan,
    Landing,
}

/// The jet as the navigation feels it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Motion {
    /// Metres north and east.
    pub at_m: [f64; 2],
    /// Speed over the ground north and east, m/s.
    pub velocity_mps: [f64; 2],
    /// Height above the sea, m.
    pub altitude_m: f64,
    /// Height above the ground, m.
    pub agl_m: f64,
    /// Heading, radians.
    pub heading_rad: f64,
    /// Roll, radians.
    pub bank_rad: f64,
    /// It stands on its wheels.
    pub on_wheels: bool,
    /// Clock of the flight, s.
    pub time_s: f64,
}

/// The player's navigation, keys and radios.
#[derive(Debug, Clone, PartialEq)]
pub struct Navigation {
    /// The way of the mission, then the airfields, then the pilot's marks.
    points: Vec<Steerpoint>,
    /// How many of `points` came from outside.
    given: usize,
    /// Points that the pilot has changed, which outside no longer moves.
    own: Vec<bool>,
    /// Where the jet is sent to while the pilot chooses nothing.
    pub(super) led_to: Option<Steerpoint>,
    /// The pilot's choice.
    pub(super) chosen: Option<usize>,
    /// Airfields with beacons.
    pub stations: Vec<Station>,
    /// Alignment of the platform, `0.0..=1.0`.
    pub aligned: f64,
    dark_s: f64,
    /// How far the jet is from where it thinks it is, m.
    pub error_m: [f64; 2],
    /// The platform has power and is switched on.
    pub works: bool,
    /// Satellites correct it.
    pub satellites: bool,
    /// TACAN channel, chosen by the pilot.
    pub(super) tacan: Option<u16>,
    /// Frequency of the landing system, chosen by the pilot.
    pub(super) ils: Option<u16>,
    /// What the stations tell now.
    pub heard_tacan: Option<Tacan>,
    /// See [`Self::heard_tacan`].
    pub heard_landing: Option<Landing>,
    /// What the needles follow.
    pub source: Source,
    /// Heading and course set by the pilot, radians.
    pub heading_set_rad: Option<f64>,
    pub course_rad: Option<f64>,
    /// Height above ground at which to warn, m.
    pub low_m: Option<f64>,
    /// Air pressure at sea level that the altimeter is set to, hPa.
    pub pressure_hpa: u16,
    /// Seconds on the stopwatch, and whether it runs.
    pub stopwatch: (f64, bool),
    /// The jet as of the last step.
    pub(super) now: Motion,
    /// The knobs that turn without an end, as they stood.
    knobs: [u8; 5],
    /// The keys below the HUD, and their display.
    pub up_front: UpFront,
    /// Radios and the answer to other jets' questions.
    pub radios: Radios,
}

impl Default for Navigation {
    fn default() -> Self {
        Self {
            points: Vec::new(),
            given: 0,
            own: Vec::new(),
            led_to: None,
            chosen: None,
            stations: Vec::new(),
            aligned: 1.0,
            dark_s: 0.0,
            error_m: [0.0; 2],
            works: true,
            satellites: true,
            tacan: None,
            ils: None,
            heard_tacan: None,
            heard_landing: None,
            source: Source::Steerpoint,
            heading_set_rad: None,
            course_rad: None,
            low_m: None,
            pressure_hpa: STANDARD_HPA,
            stopwatch: (0.0, false),
            now: Motion::default(),
            knobs: [0; 5],
            up_front: UpFront::default(),
            radios: Radios::default(),
        }
    }
}

/// Air pressure at sea level that every altimeter starts with, hPa.
pub const STANDARD_HPA: u16 = 1013;
/// Metres that one hPa moves the altimeter, near the ground.
const M_PER_HPA: f64 = 8.3;

/// Seconds between two times that a station sends its letters, and of a dot.
const IDENT_EVERY_S: f64 = 10.0;
const DOT_S: f64 = 0.12;

/// The international Morse code of a letter.
fn morse(letter: char) -> &'static str {
    const CODE: [&str; 26] = [
        ".-", "-...", "-.-.", "-..", ".", "..-.", "--.", "....", "..", ".---", "-.-", ".-..", "--",
        "-.", "---", ".--.", "--.-", ".-.", "...", "-", "..-", "...-", ".--", "-..-", "-.--",
        "--..",
    ];
    let i = u32::from(letter.to_ascii_uppercase()).wrapping_sub(u32::from('A'));
    CODE.get(i as usize).copied().unwrap_or("")
}

/// Places by which a knob without an end was turned.
fn turned(from: u8, to: u8) -> i32 {
    // Ten steps up to the last place, and one more round to the first.
    let steps = (i32::from(to) - i32::from(from)) / STEP;
    (steps + 5).rem_euclid(11) - 5
}
const STEP: i32 = super::KNOB_FULL as i32 / 10;

impl Station {
    /// The end of the runway where this landing begins: touchdown point and
    /// heading.
    fn end(&self, other_way: bool) -> ([f64; 2], f64) {
        let h = if other_way {
            (self.heading_rad + PI).rem_euclid(TAU)
        } else {
            self.heading_rad
        };
        let back = self.half_length_m - TOUCHDOWN_M;
        let [n, e] = self.at_m;
        ([n - h.cos() * back, e - h.sin() * back], h)
    }

    /// Whether the radio sees it over the horizon.
    fn in_sight(&self, now: &Motion, distance_m: f64) -> bool {
        // An antenna ten metres high.
        let mine = (now.altitude_m - self.elevation_m).max(2.0).sqrt();
        distance_m < HORIZON_M * (mine + 10f64.sqrt())
    }

    fn landing(&self, now: &Motion, other_way: bool) -> Option<Landing> {
        let (to, course_rad) = self.end(other_way);
        let (n, e) = (to[0] - now.at_m[0], to[1] - now.at_m[1]);
        let (sin, cos) = course_rad.sin_cos();
        let (ahead, right) = (n * cos + e * sin, e * cos - n * sin);
        // The antenna stands beyond the far end of the runway.
        let antenna = ahead + 2.0 * self.half_length_m - TOUCHDOWN_M + 300.0;
        let off = right.atan2(antenna);
        let distance_m = ahead.hypot(right);
        if off.abs() > LOCALIZER_WIDE_RAD
            || distance_m > LOCALIZER_M
            || antenna < 0.0
            || !self.in_sight(now, distance_m)
        {
            return None;
        }
        let up = (now.altitude_m - self.elevation_m).atan2(ahead) - GLIDE_RAD;
        let glide = (ahead > 0.0 && distance_m < GLIDE_M && up.abs() < GLIDE_WIDE_RAD)
            .then(|| (-up / GLIDE_FULL_RAD).clamp(-1.0, 1.0));
        Some(Landing {
            localizer: (off / LOCALIZER_FULL_RAD).clamp(-1.0, 1.0),
            glide,
            course_rad,
            distance_m,
        })
    }
}

impl Navigation {
    /// Takes over the way of the mission and the airfields, and where the jet
    /// is sent to now. Points that the pilot has changed stay as they are.
    pub fn lead(&mut self, given: &[Steerpoint], to: Option<Steerpoint>) {
        let given = &given[..given.len().min(MOST_POINTS)];
        if given.len() != self.given {
            self.points = given.to_vec();
            (self.given, self.chosen) = (given.len(), None);
            self.own = vec![false; given.len()];
        }
        for (i, p) in given.iter().enumerate() {
            if !self.own[i] && self.points[i] != *p {
                self.points[i] = p.clone();
            }
        }
        self.led_to = to;
    }

    /// Everything that can be steered to, in order.
    pub fn points(&self) -> &[Steerpoint] {
        &self.points
    }

    /// The point that is steered to: the pilot's choice, or where the mission
    /// sends the jet.
    pub fn steerpoint(&self) -> Option<&Steerpoint> {
        match self.chosen {
            Some(i) => self.points.get(i),
            None => self.led_to.as_ref(),
        }
    }

    /// Number of the pilot's choice, from 1.
    pub fn number(&self) -> Option<usize> {
        self.chosen.map(|i| i + 1)
    }

    /// Steers to this point, counted from 1; 0 follows the mission again.
    pub fn choose(&mut self, number: usize) -> bool {
        let there = number <= self.points.len();
        if there {
            self.chosen = number.checked_sub(1);
        }
        there
    }

    /// The point before or after this one, and past the ends the mission's.
    pub(super) fn step_point(&mut self, by: i32) {
        let count = self.points.len() as i32 + 1;
        let at = self.number().unwrap_or(0) as i32;
        self.choose((at + by).rem_euclid(count) as usize);
    }

    /// The chosen point, to change it.
    pub(super) fn edit(&mut self) -> Option<&mut Steerpoint> {
        let i = self.chosen?;
        if let Some(own) = self.own.get_mut(i) {
            *own = true;
        }
        self.points.get_mut(i)
    }

    /// Keeps the place where the jet thinks it is as a new point.
    pub(super) fn mark(&mut self) -> Option<usize> {
        if self.points.len() >= MOST_POINTS || !self.works {
            return None;
        }
        let marks = self.points.len() - self.given + 1;
        self.points.push(Steerpoint {
            label: format!("MARK {marks}"),
            at_m: self.believed_m(),
            altitude_m: self.now.altitude_m,
            due_s: None,
        });
        Some(self.points.len())
    }

    /// Throws away what the pilot has put in, or all of it.
    pub(super) fn erase(&mut self, all: bool) {
        self.points.truncate(if all { 0 } else { self.given });
        if all {
            self.given = 0;
        }
        self.own.clear();
        self.own.resize(self.points.len(), false);
        self.chosen = None;
    }

    /// Where the jet thinks it is, metres north and east.
    pub fn believed_m(&self) -> [f64; 2] {
        [0, 1].map(|i| self.now.at_m[i] + self.error_m[i])
    }

    /// Takes the chosen point for the place below the jet.
    pub(super) fn fix(&mut self) -> bool {
        let Some(to) = self.steerpoint().map(|p| p.at_m) else {
            return false;
        };
        let off = [0, 1].map(|i| to[i] - self.now.at_m[i]);
        let near = off[0].hypot(off[1]) < FIX_M && self.works;
        if near {
            self.error_m = off;
        }
        near
    }

    /// Where the HUD and the autopilot see the steerpoint: off by as much as
    /// the jet is wrong about its own place.
    pub fn shown_m(&self) -> Option<[f64; 2]> {
        let to = self.steerpoint().filter(|_| self.works)?.at_m;
        Some([0, 1].map(|i| to[i] - self.error_m[i]))
    }

    /// Bearing and distance to the steerpoint.
    pub fn way(&self) -> Option<(f64, f64)> {
        let to = self.shown_m()?;
        let (n, e) = (to[0] - self.now.at_m[0], to[1] - self.now.at_m[1]);
        Some((e.atan2(n).rem_euclid(TAU), n.hypot(e)))
    }

    /// Height that the altimeter shows on top of the true one, m.
    pub fn altimeter_off_m(&self) -> f64 {
        (f64::from(self.pressure_hpa) - f64::from(STANDARD_HPA)) * M_PER_HPA
    }

    /// The TACAN channel, by itself that of the nearest airfield.
    pub fn tacan_channel(&self) -> Option<u16> {
        self.tacan.or_else(|| self.nearest().map(|s| s.tacan))
    }

    /// The frequency of the landing system, by itself that for a landing from
    /// this side at the nearest airfield.
    pub fn ils_frequency(&self) -> Option<u16> {
        self.ils.or_else(|| {
            let s = self.nearest()?;
            let (n, e) = (s.at_m[0] - self.now.at_m[0], s.at_m[1] - self.now.at_m[1]);
            let (sin, cos) = s.heading_rad.sin_cos();
            Some(s.ils[usize::from(n * cos + e * sin < 0.0)])
        })
    }

    fn nearest(&self) -> Option<&Station> {
        let off = |s: &Station| (s.at_m[0] - self.now.at_m[0]).hypot(s.at_m[1] - self.now.at_m[1]);
        self.stations
            .iter()
            .min_by(|a, b| off(a).total_cmp(&off(b)))
    }

    /// Whether the station of these needles sends a dot or a dash at this
    /// moment: its letters in Morse code, every ten seconds.
    pub fn sends(&self, of: Source) -> bool {
        let Some(ident) = self.ident(of) else {
            return false;
        };
        let mut unit = (self.now.time_s.rem_euclid(IDENT_EVERY_S) / DOT_S) as usize;
        // The landing system puts an I in front.
        let first = if of == Source::Landing { "I" } else { "" };
        for letter in first.chars().chain(ident.chars()) {
            for sign in morse(letter).chars() {
                let long = if sign == '-' { 3 } else { 1 };
                if unit < long {
                    return true;
                }
                // One dot of silence between signs, and three between letters.
                let Some(left) = unit.checked_sub(long + 1) else {
                    return false;
                };
                unit = left;
            }
            let Some(left) = unit.checked_sub(2) else {
                return false;
            };
            unit = left;
        }
        false
    }

    /// Letters that the station of the needles sends.
    pub fn ident(&self, of: Source) -> Option<&str> {
        let s = match of {
            Source::Steerpoint => return None,
            Source::Tacan => {
                self.heard_tacan?;
                let channel = self.tacan_channel()?;
                self.stations.iter().find(|s| s.tacan == channel)
            }
            Source::Landing => {
                self.heard_landing?;
                let ils = self.ils_frequency()?;
                self.stations.iter().find(|s| s.ils.contains(&ils))
            }
        };
        s.map(|s| s.ident.as_str())
    }

    fn step_platform(&mut self, panel: &Panel, powered: bool, dt_s: f64) {
        let mode = panel.at(Switch::InertialMode);
        self.works = powered && mode != INERTIAL_OFF;
        let slow = self.now.velocity_mps[0].hypot(self.now.velocity_mps[1]) < STILL_MPS;
        if self.works {
            self.dark_s = 0.0;
            if self.now.on_wheels && slow {
                let whole = mode == INERTIAL_ALIGN || mode == INERTIAL_CALIBRATE;
                self.aligned += dt_s / if whole { ALIGN_S } else { STORED_S };
                self.aligned = self.aligned.min(1.0);
            }
        } else {
            self.dark_s += dt_s;
            if self.dark_s > FORGETS_S {
                self.aligned = 0.0;
            }
        }
        self.satellites =
            self.works && !panel.on(Switch::Satellites) && !panel.on(Switch::NavigationUpdate);
        if self.satellites {
            let kept = 1.0 - (dt_s / SATELLITES_S).min(1.0);
            self.error_m = self.error_m.map(|m| m * kept);
        } else if self.works && !slow {
            let drift = DRIFT_MPS + ROUGH_DRIFT_MPS * (1.0 - self.aligned);
            // The platform swings once in 84 minutes, but the drift goes one
            // way for as long as a flight lasts.
            self.error_m[0] += 0.8 * drift * dt_s;
            self.error_m[1] += 0.6 * drift * dt_s;
        }
    }

    /// One step. `sees` is the answer to whether a device has power.
    pub fn step(&mut self, panel: &Panel, power: &Electrics, now: Motion, dt_s: f64) {
        self.now = now;
        self.step_platform(panel, power.powers(Device::Navigation), dt_s);

        let beacons = power.powers(Device::Beacons);
        self.heard_tacan = None;
        self.heard_landing = None;
        if beacons {
            let channel = self.tacan_channel();
            self.heard_tacan = (self.stations.iter())
                .find(|s| Some(s.tacan) == channel)
                .and_then(|s| {
                    let (n, e) = (s.at_m[0] - now.at_m[0], s.at_m[1] - now.at_m[1]);
                    let distance_m = n.hypot(e).hypot(now.altitude_m - s.elevation_m);
                    (distance_m < TACAN_M && s.in_sight(&now, distance_m)).then(|| Tacan {
                        bearing_rad: e.atan2(n).rem_euclid(TAU),
                        distance_m,
                    })
                });
        }
        if beacons && !panel.on(Switch::LandingPower) {
            let ils = self.ils_frequency();
            self.heard_landing = self.stations.iter().find_map(|s| {
                let other_way = s.ils.iter().position(|f| Some(*f) == ils)? == 1;
                s.landing(&now, other_way)
            });
        }
        self.source = match panel.at(Switch::NavigationSource) {
            1 => Source::Tacan,
            2 => Source::Landing,
            _ => Source::Steerpoint,
        };

        let ends = [
            Switch::HeadingSet,
            Switch::CourseSet,
            Switch::SteerpointKnob,
            Switch::Channel1,
            Switch::Channel2,
        ];
        let at = ends.map(|s| panel.at(s));
        let by: [i32; 5] = std::array::from_fn(|i| turned(self.knobs[i], at[i]));
        self.knobs = at;
        for (set, by) in [
            (&mut self.heading_set_rad, by[0]),
            (&mut self.course_rad, by[1]),
        ] {
            if by != 0 {
                // Ten degrees for each click, from the heading of the moment.
                let ten = 10f64.to_radians();
                let from = set.unwrap_or(now.heading_rad);
                *set = Some((((from / ten).round() + f64::from(by)) * ten).rem_euclid(TAU));
            }
        }
        if by[2] != 0 {
            self.step_point(by[2]);
        }
        for (i, by) in [by[3], by[4]].into_iter().enumerate() {
            if by != 0 {
                self.radios.step_channel(i, by);
            }
        }
        if self.stopwatch.1 {
            self.stopwatch.0 += dt_s;
        }
        self.radios.step(panel, power.powers(Device::Radios), dt_s);
        if power.powers(Device::UpFront) {
            UpFront::step(self, panel, dt_s);
        }
        if panel.on(Switch::DataLoad) {
            self.erase(true);
            self.radios.fill();
        }
        if panel.on(Switch::Zeroize) {
            self.erase(false);
            self.radios.zeroize();
        }
    }
}

/// Places of [`Switch::InertialMode`].
const INERTIAL_OFF: u8 = 1;
const INERTIAL_ALIGN: u8 = 2;
const INERTIAL_CALIBRATE: u8 = 3;

#[cfg(test)]
mod tests {
    use glam::DVec3;

    use super::super::{KNOB_FULL, Page, Speaker};
    use super::*;
    use crate::aircraft::{AircraftSpec, AircraftState, ControlInputs, test_jets};
    use crate::combat::{CombatWorld, PlayerCombatCommands};
    use crate::{GRAVITY_MPS2, SIM_DT_S};

    fn point(label: &str, n: f64, e: f64) -> Steerpoint {
        Steerpoint {
            label: label.to_owned(),
            at_m: [n, e],
            altitude_m: 2_000.0,
            due_s: None,
        }
    }

    /// A runway to the north at the middle of a flat map.
    fn field() -> Station {
        Station {
            ident: "TST".to_owned(),
            at_m: [0.0, 0.0],
            elevation_m: 0.0,
            heading_rad: 0.0,
            half_length_m: 1_500.0,
            tacan: 47,
            ils: [10_930, 11_050],
        }
    }

    /// Bank, radians, and climb, m/s, for an approach on the needles alone.
    fn follow_landing(nav: &Navigation, heading_rad: f64, tas_mps: f64) -> Option<(f64, f64)> {
        let l = nav.heard_landing?;
        // The needle tells the angle; the distance turns it into metres.
        let off_m = l.localizer * LOCALIZER_FULL_RAD * l.distance_m.max(1_000.0);
        let intercept = (off_m * 0.0006).clamp(-0.6, 0.6);
        let turn = around(l.course_rad + intercept - heading_rad);
        let bank = (0.12 * turn * tas_mps / GRAVITY_MPS2).clamp(-0.45, 0.45);
        let along = -tas_mps * GLIDE_RAD.tan();
        let climb = l.glide.map_or(0.0, |g| along * (1.0 - 0.8 * g));
        Some((bank, climb))
    }

    /// An angle as the shorter way, `-PI..PI`.
    fn around(a: f64) -> f64 {
        (a + PI).rem_euclid(TAU) - PI
    }

    struct Flight {
        world: CombatWorld,
        inputs: ControlInputs,
        way: Vec<Steerpoint>,
    }

    impl Flight {
        fn new(spec: AircraftSpec, at: [f64; 3], heading_rad: f64) -> Self {
            let at = DVec3::new(at[0], at[1], -at[2]);
            let jet = AircraftState::airborne(&spec, at, heading_rad, 180.0, 0.6, 0.7);
            let mut world = CombatWorld::new(spec, jet, 1);
            world.nav.stations = vec![field()];
            Self {
                world,
                inputs: ControlInputs {
                    throttle: 0.6,
                    ..ControlInputs::default()
                },
                way: Vec::new(),
            }
        }

        fn step(&mut self) {
            let first = self.way.first().cloned();
            self.world.nav.lead(&self.way, first);
            let none = PlayerCombatCommands::default();
            (self.world).step_tick(&self.inputs, &none, &|_, _| 0.0, SIM_DT_S);
        }

        fn run(&mut self, seconds: f64) {
            for _ in 0..(seconds / SIM_DT_S) as usize {
                self.step();
            }
        }

        /// Presses a key as a finger does, for a tenth of a second.
        fn press(&mut self, key: Switch) {
            self.press_to(key, 1);
        }

        fn press_to(&mut self, key: Switch, at: u8) {
            for _ in 0..6 {
                self.inputs.panel.set(key, at);
                self.step();
                self.inputs.panel.release();
                self.step();
            }
            self.run(0.2);
        }

        fn type_in(&mut self, digits: &str) {
            for d in digits.chars() {
                let key = Switch::by_id(&format!("key_{d}")).expect("key");
                self.press(key);
            }
            self.press(Switch::KeyEnter);
        }

        fn lines(&self) -> [String; 5] {
            (self.world.nav.page_lines(2_000.0, 0.5)).expect("a page is open")
        }
    }

    #[test]
    fn five_steerpoints_and_a_landing_on_instruments_alone() {
        for spec in test_jets() {
            let id = spec.id.clone();
            let mut f = Flight::new(spec, [-45_000.0, -20_000.0, 1_100.0], 0.0);
            f.way = vec![
                point("A", -30_000.0, -20_000.0),
                point("B", -20_000.0, -5_000.0),
                point("C", -30_000.0, 12_000.0),
                point("D", -45_000.0, 14_000.0),
                point("E", -50_000.0, -2_000.0),
            ];
            f.run(0.1);
            f.press(Switch::PageNavigation);
            f.inputs.panel.set(Switch::AutopilotPitch, 1);
            f.inputs.panel.set(Switch::AutopilotRoll, 2);
            for number in 1..=5 {
                f.type_in(&number.to_string());
                assert_eq!(f.world.nav.number(), Some(number), "{id}");
                let mut seconds = 0.0;
                while f.world.nav.way().expect("steers").1 > 900.0 {
                    f.run(0.5);
                    seconds += 0.5;
                    let off = f.world.nav.way().expect("steers");
                    assert!(seconds < 400.0, "{id}: point {number}, {off:?}");
                    // The pilot holds the speed.
                    let tas = f.world.player().state.tas_mps;
                    f.inputs.throttle = (0.5 + 0.02 * (180.0 - tas)).clamp(0.1, 0.75);
                }
            }
            // From here on only what the instruments show.
            f.inputs.panel.set(Switch::AutopilotPitch, 0);
            f.inputs.panel.set(Switch::AutopilotRoll, 0);
            f.inputs.panel.set(Switch::NavigationSource, 2);
            // Heavier jets come in faster.
            let spec = f.world.player().airframe.spec.clone();
            let approach_mps = 78.0f64.max(1.16 * spec.targets.stall_speed_clean_sl_mps);
            let mut seconds = 0.0;
            loop {
                let s = f.world.player().state;
                let (heading, _, bank) = s.euler_rad();
                let nav = &f.world.nav;
                let (tacan, landing) = (nav.heard_tacan, nav.heard_landing);
                let near = landing.is_some_and(|l| l.distance_m < 16_000.0);
                f.inputs.gear_down = near;
                let want_mps = if near { approach_mps } else { 150.0 };
                let (roll_to, climb) = match follow_landing(nav, heading, s.tas_mps) {
                    // Level at 900 m until the glide path comes down to it.
                    Some((bank, climb)) => {
                        let level = (0.15 * (900.0 - s.altitude_m())).clamp(-10.0, 8.0);
                        let glides = landing.is_some_and(|l| l.glide.is_some_and(|g| g < 0.5));
                        (bank, if glides || near { climb } else { level })
                    }
                    None => {
                        // TACAN leads to the field until the localizer is heard.
                        let to = tacan.expect("hears TACAN").bearing_rad;
                        (around(to - heading).clamp(-0.5, 0.5), 0.0)
                    }
                };
                let flares = s.agl_m < 15.0;
                let climb = if flares { -1.0 } else { climb };
                let roll_to = if flares { 0.0 } else { roll_to };
                if s.gear.weight_on_wheels {
                    f.inputs.throttle = 0.0;
                    f.inputs.pitch = 0.0;
                    f.inputs.roll = 0.0;
                    f.inputs.airbrake = 1.0;
                    f.inputs.yaw = (-3.0 * around(heading)).clamp(-1.0, 1.0);
                    (f.inputs.brake_l, f.inputs.brake_r) = (0.7, 0.7);
                } else {
                    let error = climb - s.climb_rate_mps();
                    f.inputs.pitch = (0.12 * error).clamp(-0.4, 0.6);
                    let rate = 1.5 * (roll_to - bank) - 0.3 * s.omega_body_rad_s.x;
                    f.inputs.roll = rate.clamp(-0.4, 0.4);
                    f.inputs.throttle = (0.45 + 0.04 * (want_mps - s.tas_mps)).clamp(0.0, 0.75);
                }
                f.step();
                seconds += SIM_DT_S;
                let s = &f.world.player().state;
                assert!(!s.gear.crashed, "{id} crashed at {:?}", s.pos_ned_m);
                assert!(seconds < 900.0, "{id} is still at {:?}", s.pos_ned_m);
                if s.gear.weight_on_wheels && s.vel_ned_mps.length() < 5.0 {
                    let [n, e] = [s.pos_ned_m.x, s.pos_ned_m.y];
                    assert!(n.abs() < 1_500.0 && e.abs() < 22.0, "{id}: {n} {e}");
                    break;
                }
            }
        }
    }

    #[test]
    fn a_platform_without_satellites_drifts_and_a_fix_corrects_it() {
        let mut f = Flight::new(test_jets().remove(0), [0.0, 0.0, 3_000.0], 0.0);
        f.way = vec![point("A", 12_000.0, 0.0)];
        f.run(30.0);
        assert_eq!(f.world.nav.error_m, [0.0; 2], "satellites hold it");
        f.inputs.panel.turn(Switch::Satellites, true);
        f.run(20.0);
        let off = f.world.nav.error_m[0].hypot(f.world.nav.error_m[1]);
        assert!((4.0..12.0).contains(&off), "{off}");
        f.world.nav.error_m = [900.0, -400.0];
        let [n, _] = f.world.nav.shown_m().expect("steers");
        assert!((n - 11_100.0).abs() < 20.0, "the HUD points beside it");
        f.press(Switch::Key8);
        assert_eq!(f.world.nav.up_front.page, Page::Fix);
        f.press(Switch::KeyEnter);
        let [n, _] = f.world.nav.shown_m().expect("steers");
        let me = f.world.player().state.pos_ned_m.x;
        assert!((n - me).abs() < 200.0, "it was told that it is there");
        f.inputs.panel.set(Switch::InertialMode, INERTIAL_OFF);
        f.run(0.1);
        assert!(f.world.nav.shown_m().is_none());
    }

    #[test]
    fn keys_change_a_point_and_refuse_nonsense() {
        let mut f = Flight::new(test_jets().remove(0), [0.0, 0.0, 3_000.0], 0.0);
        f.way = vec![point("A", 12_000.0, 0.0), point("B", 5_000.0, 0.0)];
        f.run(0.1);
        assert!(f.world.nav.page_lines(0.0, 0.0).is_none());
        f.press(Switch::Key4);
        assert!(f.lines()[0].starts_with(">STPT AUTO  A"), "{:?}", f.lines());
        f.type_in("2");
        assert_eq!(f.lines()[0], ">STPT 2  B");
        f.type_in("9");
        assert_eq!(f.lines()[0], ">STPT ERROR");
        f.press_to(Switch::DataControl, 1);
        f.type_in("0123");
        assert_eq!(
            f.world.nav.points()[1].at_m[0],
            -12_300.0,
            "a zero is a minus"
        );
        f.way[1].at_m[0] = 7.0;
        f.run(0.1);
        assert_eq!(
            f.world.nav.points()[1].at_m[0],
            -12_300.0,
            "it stays the pilot's"
        );
        f.press_to(Switch::DataControl, 2);
        assert_eq!(f.world.nav.up_front.page, Page::Home);

        f.press(Switch::Key7);
        f.press(Switch::KeyEnter);
        assert_eq!(f.world.nav.points().len(), 3, "a held key marks once");
        f.press(Switch::KeyClear);
        f.press(Switch::Key2);
        f.type_in("1000");
        assert!((f.world.nav.low_m.expect("set") - 304.8).abs() < 0.1);
        f.press(Switch::KeyClear);
        f.press(Switch::Key1);
        f.type_in("99");
        assert_eq!(f.world.nav.tacan_channel(), Some(99));
        assert!(
            f.world.nav.heard_tacan.is_none(),
            "nobody is on that channel"
        );
        for page in ROUND_OF_PAGES {
            f.press(page);
            let long = f.lines().into_iter().find(|l| l.len() > 26);
            assert!(long.is_none(), "{long:?}");
        }
        // Each knob click is ten degrees, also past the end.
        f.inputs.panel.set(Switch::HeadingSet, KNOB_FULL);
        f.run(0.1);
        assert_eq!(
            f.world.nav.heading_set_rad.map(|h| h.to_degrees().round()),
            Some(350.0)
        );
    }

    const ROUND_OF_PAGES: [Switch; 6] = [
        Switch::PageNavigation,
        Switch::PageTacan,
        Switch::PageRadio1,
        Switch::PageRadio2,
        Switch::PageIdentity,
        Switch::PageList,
    ];

    #[test]
    fn a_radio_on_the_wrong_channel_hears_nobody_without_the_helper() {
        let mut f = Flight::new(test_jets().remove(0), [0.0, 0.0, 3_000.0], 0.0);
        f.run(0.1);
        let hears = |f: &Flight, who| f.world.nav.radios.loudness(&f.inputs.panel, who, true);
        assert_eq!(hears(&f, Speaker::Tower), 1.0);
        assert_eq!(hears(&f, Speaker::Flight), 1.0);
        f.press(Switch::PageRadio2);
        f.type_in("7");
        assert_eq!(hears(&f, Speaker::Flight), 1.0, "the helper is there");
        f.world.nav.radios.assisted = false;
        assert_eq!(hears(&f, Speaker::Flight), 0.0);
        f.type_in("2");
        assert_eq!(hears(&f, Speaker::Flight), 1.0);
        f.inputs.panel.turn(Switch::SecureMode, true);
        assert_eq!(hears(&f, Speaker::Flight), 1.0);
        assert_eq!(hears(&f, Speaker::Tower), 0.0, "it speaks in the clear");
        assert!(f.world.nav.radios.answers);
        f.inputs.panel.turn(Switch::Zeroize, true);
        f.run(0.1);
        assert_eq!(hears(&f, Speaker::Flight), 0.0, "the code is gone");
        assert!(!f.world.nav.radios.answers);
    }

    #[test]
    fn a_station_sends_its_letters_in_morse_code() {
        let mut f = Flight::new(test_jets().remove(0), [-9_000.0, 0.0, 1_000.0], 0.0);
        f.run(0.1);
        assert!(f.world.nav.heard_landing.is_some());
        let mut heard = |of| {
            let signs = (0..60).map(|i| {
                f.world.nav.now.time_s = 20.0 + (f64::from(i) + 0.5) * DOT_S;
                if f.world.nav.sends(of) { '=' } else { ' ' }
            });
            signs.collect::<String>().trim_end().to_owned()
        };
        // T, S, T
        assert_eq!(heard(Source::Tacan), "===   = = =   ===");
        assert_eq!(heard(Source::Landing), "= =   ===   = = =   ===");
        assert_eq!(heard(Source::Steerpoint), "");
    }
}
