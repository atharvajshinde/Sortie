//! The film in the race with the moon: how the night catches the jet and then
//! stands still with it, seen by four small cameras bolted to it. Shots, light,
//! the pilot and the sound are data (`data/missions/21_moon_shadow/film.ron`);
//! this module cuts between the cameras, shows the shadow where the film needs
//! it, and flies the jet.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use glam::{DQuat, DVec3, Vec2};
use serde::Deserialize;
use sortie_core::eclipse::{MoonShadow, ShadowPlace};
use sortie_render::ui_overlay::Letterbox;
use sortie_sim::aircraft::{AircraftState, ControlInputs};

use crate::mounted::{Mount, Shake, View};

/// Name of the film's file in the folder of its mission.
const FILE: &str = "film.ron";
/// The flight panel, cards and music go within this time before the film.
pub const HUSH_S: f64 = 3.0;
/// The panel is gone this long before the first picture of the film.
const CLEAR_S: f64 = 0.5;
/// The picture fades out and in at both ends, each in this time.
const FADE_S: f64 = 0.45;
/// Height of each black bar, and the time in which they come and go.
const BAR: f64 = 0.085;
const BARS_S: f64 = 1.4;
/// For this long the lower bar says how to skip.
const HINT_S: f64 = 4.0;
/// After a skip the light finds back to where the shadow is in this time.
const LIGHT_BACK_S: f64 = 1.5;
/// The autopilot has this long to level the jet after the film.
const LEVEL_S: f64 = 6.0;
/// Whoever hardly lets the shadow come nearer sees the film from here on.
const CLOSE_M: f64 = 250.0;
/// The full shadow must reach the jet's line within this part of its radius.
const NEAR_AXIS: f64 = 0.8;
/// Nothing on the maps reaches this high, so level flight is safe there.
const SAFE_M: f64 = 6_000.0;

/// A camera of the film, and what is heard beside it, 0 to 1 each.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
struct Camera {
    mount: Mount,
    /// The engines.
    roar: f64,
    /// The air that tears at the jet.
    wind: f64,
    /// The pilot in the mask.
    breath: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct ShotScript {
    camera: String,
    length_s: f64,
}

/// Where the pilot looks from `at` on: degrees to the right and up. The head
/// takes `turns_s` to get there.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
struct Glance {
    at: f64,
    turns_s: f64,
    right: f64,
    up: f64,
}

/// A film as its file has it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FilmScript {
    totality_s: f64,
    /// File of its music, in the same folder.
    music: Option<PathBuf>,
    cameras: BTreeMap<String, Camera>,
    shots: Vec<ShotScript>,
    glances: Vec<Glance>,
    breath_out_s: Vec<f64>,
    drama: Vec<(f64, f64)>,
    /// Blows that jolt the cameras: when and how hard.
    blows: Vec<(f64, f64)>,
    jet_heard: Vec<(f64, f64)>,
    banks: Vec<(f64, f64)>,
    shadow_radius_m: f64,
    half_shadow_m: f64,
    edge_m: Vec<(f64, f64)>,
}

/// What of the jet is heard in the film, 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FilmSound {
    pub roar: f32,
    pub wind: f32,
    /// How loud the pilot's breath is, and the air through the mask, `-1` out
    /// to `1` in.
    pub breath: f32,
    pub airflow: f32,
}

/// The pilot in the film.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Acting {
    /// Where the head looks: to the right and up, radians.
    pub gaze: Vec2,
    /// How full the chest is, 0 to 1.
    pub breath: f32,
    pub time_s: f32,
    /// How hard the jet shakes, 0 to 1.
    pub shaken: f32,
}

/// The jet as the cameras on it need it.
#[derive(Debug, Clone, Copy)]
pub struct Subject {
    /// In the render world.
    pub jet_m: DVec3,
    /// Turns the axes of a model, `+Z` ahead and `+Y` up, into the world.
    pub turn: DQuat,
    pub mach: f64,
}

/// 0 to 1 without a jerk at either end.
fn ease(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * t * (t * (6.0 * t - 15.0) + 10.0)
}

/// Value at `t` of straight lines through `points`, each a time and a value.
/// Before the first and after the last it stays.
fn line(points: impl Iterator<Item = (f64, f64)>, t: f64) -> f64 {
    let mut before: Option<(f64, f64)> = None;
    for (at, v) in points {
        if t < at {
            return before.map_or(v, |(at0, v0)| v0 + (v - v0) * (t - at0) / (at - at0));
        }
        before = Some((at, v));
    }
    before.map_or(0.0, |b| b.1)
}

impl FilmScript {
    /// The film of the mission in `dir`; `None` if it has none, or a faulty one.
    pub fn load(dir: &Path) -> Option<Self> {
        let path = dir.join(FILE);
        let text = std::fs::read_to_string(&path).ok()?;
        match ron::from_str::<Self>(&text)
            .map_err(|e| e.to_string())
            .and_then(|s| s.checked())
        {
            Ok(mut script) => {
                script.music = script.music.map(|m| dir.join(m));
                Some(script)
            }
            Err(e) => {
                tracing::warn!("no film from {}: {e}", path.display());
                None
            }
        }
    }

    fn checked(self) -> Result<Self, String> {
        let rises = |times: &mut dyn Iterator<Item = f64>| {
            let times: Vec<f64> = times.collect();
            times.windows(2).all(|w| w[0] < w[1])
        };
        if self.shots.is_empty() || self.shots.iter().any(|s| s.length_s <= 0.0) {
            return Err("it needs shots, and each some time".to_owned());
        }
        if let Some(s) = (self.shots.iter()).find(|s| !self.cameras.contains_key(&s.camera)) {
            return Err(format!("no camera {:?}", s.camera));
        }
        let pairs = [
            &self.edge_m,
            &self.drama,
            &self.jet_heard,
            &self.banks,
            &self.blows,
        ];
        if pairs.iter().any(|p| !rises(&mut p.iter().map(|k| k.0)))
            || !rises(&mut self.glances.iter().map(|g| g.at))
            || !rises(&mut self.breath_out_s.iter().copied())
        {
            return Err("its times must rise".to_owned());
        }
        Ok(self)
    }

    pub fn length_s(&self) -> f64 {
        self.shots.iter().map(|s| s.length_s).sum()
    }

    /// The shot at `t` and the seconds it has run.
    fn shot_at(&self, t: f64) -> (usize, f64) {
        let mut from = 0.0;
        for (i, s) in self.shots.iter().enumerate() {
            if t < from + s.length_s || i + 1 == self.shots.len() {
                return (i, t - from);
            }
            from += s.length_s;
        }
        (0, t)
    }

    fn camera_at(&self, t: f64) -> Camera {
        // Checked when the file was read.
        self.cameras[&self.shots[self.shot_at(t).0].camera]
    }

    fn view(&self, t: f64, s: &Subject) -> View {
        // The film flies with full reheat.
        let mut shake = Shake::of(t, s.mach, 1.0, self.drama_at(t));
        if let Some(&(at, strength)) = self.blows.iter().rfind(|b| b.0 <= t) {
            shake = shake.hit(strength, t - at);
        }
        self.camera_at(t).mount.view(s.jet_m, s.turn, &shake)
    }

    fn drama_at(&self, t: f64) -> f64 {
        line(self.drama.iter().copied(), t).clamp(0.0, 1.0)
    }

    /// The air through the mask, `-1` out to `1` in, and how full the chest is.
    /// A breath goes out in 1.1 s at each time of the script and comes in
    /// before the next.
    fn breathing(&self, t: f64) -> (f64, f64) {
        const OUT_S: f64 = 1.1;
        const IN_S: f64 = 0.9;
        let half = |x: f64| (std::f64::consts::PI * x.clamp(0.0, 1.0)).sin();
        for &at in &self.breath_out_s {
            if (at..at + OUT_S).contains(&t) {
                let x = (t - at) / OUT_S;
                return (-half(x), 1.0 - ease(x));
            }
            if (at - IN_S..at).contains(&t) {
                let x = (t - at + IN_S) / IN_S;
                return (half(x), ease(x));
            }
        }
        // Between two breaths: empty.
        (0.0, 0.0)
    }

    fn acting(&self, t: f64) -> Acting {
        let mut gaze = Vec2::ZERO;
        for g in self.glances.iter().take_while(|g| g.at <= t) {
            let to = Vec2::new(g.right.to_radians() as f32, g.up.to_radians() as f32);
            gaze = gaze.lerp(to, ease((t - g.at) / g.turns_s.max(0.05)) as f32);
        }
        Acting {
            gaze,
            breath: self.breathing(t).1 as f32,
            time_s: t as f32,
            shaken: self.drama_at(t) as f32,
        }
    }

    fn sound_at(&self, t: f64) -> FilmSound {
        let c = self.camera_at(t);
        let jet = line(self.jet_heard.iter().copied(), t).clamp(0.0, 1.0);
        FilmSound {
            roar: (jet * c.roar) as f32,
            wind: (jet * c.wind) as f32,
            breath: c.breath as f32,
            airflow: self.breathing(t).0 as f32,
        }
    }
}

/// The shadow as it is seen from the jet.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Look {
    /// Of the full shadow.
    radius_m: f64,
    /// Width of the half shadow round it.
    half_m: f64,
    /// Way from its edge to the jet, below 0 inside.
    gap_m: f64,
    right_m: f64,
}

impl Look {
    fn of(shadow: &MoonShadow, place: &ShadowPlace) -> Self {
        let half = shadow.umbra_radius_m.powi(2) - place.right_m.powi(2);
        Self {
            radius_m: shadow.umbra_radius_m,
            half_m: shadow.penumbra_radius_m - shadow.umbra_radius_m,
            gap_m: place.ahead_m - half.max(0.0).sqrt(),
            right_m: place.right_m,
        }
    }

    fn mix(&self, to: &Self, t: f64) -> Self {
        let part = |a: f64, b: f64| a + (b - a) * t;
        Self {
            radius_m: part(self.radius_m, to.radius_m),
            half_m: part(self.half_m, to.half_m),
            gap_m: part(self.gap_m, to.gap_m),
            right_m: part(self.right_m, to.right_m),
        }
    }
}

/// How the film stands in this flight.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    /// Still to come.
    Waiting,
    /// It has run for this long, seconds.
    Running(f64),
    /// Over for this long; the light goes back from how it was last.
    Over { since_s: f64, last: Look },
}

/// The film of one flight.
#[derive(Debug, Clone, PartialEq)]
pub struct NightFilm {
    script: FilmScript,
    stage: Stage,
    /// The player wants to see it.
    pub wanted: bool,
    /// Seconds until it begins, if it is about to.
    due_s: Option<f64>,
}

/// The jet in the shadow, for the decision when to begin.
#[derive(Debug, Clone, Copy)]
pub struct Chase {
    pub shadow: MoonShadow,
    pub place: ShadowPlace,
    /// Speed of the jet along the shadow's way.
    pub along_mps: f64,
    /// It flies high enough and level enough for the autopilot.
    pub fit: bool,
}

impl Chase {
    pub fn new(shadow: MoonShadow, place: ShadowPlace, st: &AircraftState, vel: DVec3) -> Self {
        let [x, z] = shadow.direction();
        let (_, pitch, roll) = st.euler_rad();
        Self {
            shadow,
            place,
            along_mps: vel.x * x + vel.z * z,
            fit: st.altitude_m() > SAFE_M && pitch.abs() < 0.5 && roll.abs() < 1.2,
        }
    }

    /// Way from the edge of the full shadow to the jet, below 0 inside.
    fn gap_m(&self) -> f64 {
        Look::of(&self.shadow, &self.place).gap_m
    }
}

impl NightFilm {
    pub fn new(script: FilmScript) -> Self {
        Self {
            script,
            stage: Stage::Waiting,
            wanted: true,
            due_s: None,
        }
    }

    pub fn is_running(&self) -> bool {
        matches!(self.stage, Stage::Running(_))
    }

    /// Seconds it has run, below 0 while it is about to begin.
    pub fn time_s(&self) -> Option<f64> {
        match self.stage {
            Stage::Waiting => self.due_s.map(|s| -s),
            Stage::Running(t) => Some(t),
            Stage::Over { .. } => None,
        }
    }

    /// Moves on. `None` for `chase` says that the jet cannot be filmed.
    /// Returns true in the step in which the film ends.
    pub fn step(&mut self, dt_s: f64, chase: Option<&Chase>) -> bool {
        match &mut self.stage {
            Stage::Waiting => {
                self.due_s = chase
                    .filter(|_| self.wanted)
                    .and_then(|c| self.begins_in_s(c))
                    .filter(|s| *s < HUSH_S);
                if self.due_s.is_some_and(|s| s <= 0.0) {
                    self.due_s = None;
                    self.stage = Stage::Running(0.0);
                }
            }
            Stage::Running(t) => {
                *t += dt_s;
                if *t >= self.script.length_s() || chase.is_none() {
                    self.end(chase);
                    return true;
                }
            }
            Stage::Over { since_s, .. } => *since_s += dt_s,
        }
        false
    }

    /// Ends it now, at any moment of it.
    pub fn end(&mut self, chase: Option<&Chase>) {
        if self.is_running() {
            // Without a jet to film there is nothing to go back from.
            self.stage = chase.map_or(
                Stage::Over {
                    since_s: LIGHT_BACK_S,
                    last: Look {
                        radius_m: 0.0,
                        half_m: 0.0,
                        gap_m: 0.0,
                        right_m: 0.0,
                    },
                },
                |c| {
                    let (shadow, place) = self.shown(&c.shadow, &c.place);
                    Stage::Over {
                        since_s: 0.0,
                        last: Look::of(&shadow, &place),
                    }
                },
            );
        }
    }

    /// Seconds until the film should begin, so that the sun goes out in the
    /// world well before its end.
    fn begins_in_s(&self, c: &Chase) -> Option<f64> {
        let gap_m = c.gap_m();
        let near = c.place.right_m.abs() < NEAR_AXIS * c.shadow.umbra_radius_m;
        if !c.fit || !near || gap_m <= 0.0 {
            return None;
        }
        if gap_m <= CLOSE_M {
            return Some(0.0);
        }
        let closing = c.shadow.speed_mps - c.along_mps;
        // A little later than the picture, and never after the film.
        let lead_s = self.script.totality_s + 3.0;
        (closing > 1.0).then(|| (gap_m / closing - lead_s).max(0.0))
    }

    fn edge_at(&self, t: f64) -> f64 {
        line(self.script.edge_m.iter().copied(), t)
    }

    /// The shadow as the picture has it, and the jet's place in that. The film
    /// sets its size and pace; both ends of it are black, so nobody sees the
    /// light change there.
    pub fn shown(&self, shadow: &MoonShadow, place: &ShadowPlace) -> (MoonShadow, ShadowPlace) {
        let look = match self.stage {
            Stage::Waiting => return (*shadow, *place),
            Stage::Running(t) => Look {
                radius_m: self.script.shadow_radius_m,
                half_m: self.script.half_shadow_m,
                gap_m: self.edge_at(t),
                right_m: 0.0,
            },
            Stage::Over { since_s, last } => {
                let back = ease(since_s / LIGHT_BACK_S);
                if back >= 1.0 {
                    return (*shadow, *place);
                }
                last.mix(&Look::of(shadow, place), back)
            }
        };
        let shown = MoonShadow {
            umbra_radius_m: look.radius_m,
            penumbra_radius_m: look.radius_m + look.half_m,
            ..*shadow
        };
        let half = look.radius_m.powi(2) - look.right_m.powi(2);
        let place = shown.seen_from(look.gap_m + half.max(0.0).sqrt(), look.right_m);
        (shown, place)
    }

    /// The camera, while the film runs.
    pub fn view(&self, s: &Subject) -> Option<View> {
        match self.stage {
            Stage::Running(t) => Some(self.script.view(t, s)),
            _ => None,
        }
    }

    /// The pilot, while the film runs.
    pub fn acting(&self) -> Option<Acting> {
        match self.stage {
            Stage::Running(t) => Some(self.script.acting(t)),
            _ => None,
        }
    }

    /// How far the film rolls the jet to the right now, radians. After a skip
    /// in a turn it still brings the wings level. `None` while it has no say.
    /// The flight is still `behind_s` behind the picture, so that a turn is
    /// as smooth with few pictures a second.
    pub fn bank_rad(&self, behind_s: f64) -> Option<f64> {
        match self.stage {
            Stage::Running(t) => {
                let t = t - behind_s + ROLL_LATE_S;
                Some(line(self.script.banks.iter().copied(), t).to_radians())
            }
            Stage::Over { since_s, .. } if since_s < LEVEL_S => Some(0.0),
            _ => None,
        }
    }

    /// The file of its music.
    pub fn music(&self) -> Option<&Path> {
        self.script.music.as_deref()
    }

    /// How far panel, cards and the player's music are gone, 0 to 1.
    pub fn hush(&self) -> f32 {
        match self.stage {
            Stage::Waiting => {
                let to_go = |s: f64| (s - CLEAR_S) / (HUSH_S - CLEAR_S);
                self.due_s.map_or(0.0, |s| (1.0 - to_go(s)).clamp(0.0, 1.0)) as f32
            }
            Stage::Running(_) => 1.0,
            Stage::Over { since_s, .. } => (1.0 - since_s / 1.2).clamp(0.0, 1.0) as f32,
        }
    }

    #[cfg(test)]
    pub fn length_s(&self) -> f64 {
        self.script.length_s()
    }

    /// What is heard of the jet while the film runs.
    pub fn sound(&self) -> Option<FilmSound> {
        match self.stage {
            Stage::Running(t) => Some(self.script.sound_at(t)),
            _ => None,
        }
    }

    /// Black bars, and the fades at both ends.
    pub fn letterbox(&self) -> Option<Letterbox> {
        let dark = |s: f64| ease(1.0 - s.max(0.0) / FADE_S);
        let (bar, fade, hint) = match self.stage {
            Stage::Waiting => (0.0, self.due_s.map_or(0.0, dark), false),
            Stage::Running(t) => {
                let left_s = self.script.length_s() - t;
                // They are there from the first picture on and leave with the last.
                let bars = ease(left_s / BARS_S);
                (bars, dark(t).max(dark(left_s)), t < HINT_S)
            }
            Stage::Over { since_s, .. } => (0.0, dark(since_s), false),
        };
        (bar > 0.0 || fade > 0.0).then(|| Letterbox {
            bar: (BAR * bar) as f32,
            fade: fade as f32,
            hint: hint.then(|| "Any key skips".to_owned()),
        })
    }
}

/// The bank from which on the film pulls, and does not steer, radians.
const BANKED_RAD: f64 = 0.005;
/// Stick for each radian the roll is off, and against each radian a second it
/// rolls. With 3.5 a jolt at the start of a turn set the jet rocking by 12
/// degrees round its bank.
const ROLL_STICK: f64 = 1.5;
const ROLL_DAMP: f64 = 0.4;
/// The roll comes this much later than the bank that is asked for, seconds
/// (measured), so the film asks for it that much earlier.
const ROLL_LATE_S: f64 = 0.40;

/// Stick for each g beyond level flight (tried out in the simulation).
const TURN_PULL: f64 = 0.13;

/// The same turn between half a circle left and right.
fn wrapped(rad: f64) -> f64 {
    rad.sin().atan2(rad.cos())
}

/// Holds the jet at its height, level or turning with the bank of a film, in the middle of the shadow's way, and
/// lets the full shadow come over it. The switches stay as they are in `now`.
pub fn autopilot(
    st: &AircraftState,
    chase: &Chase,
    film_bank_rad: Option<f64>,
    now: &ControlInputs,
) -> ControlInputs {
    let (heading, _, roll) = st.euler_rad();
    let way = chase.shadow.heading_deg.to_radians();
    let turn = way - heading - (chase.place.right_m / 20_000.0).clamp(-0.25, 0.25);
    let turn = wrapped(turn);
    let sink_mps = -st.climb_rate_mps().clamp(-60.0, 60.0);
    // Outside it waits for the shadow; inside it goes for the middle and
    // then keeps up.
    let slower_mps = (chase.place.ahead_m * 0.016).clamp(-20.0, 110.0);
    let want_mps = chase.shadow.speed_mps - slower_mps;
    // On film a jet that leans for no reason looks like a fault.
    let gentle = if film_bank_rad.is_some() { 0.012 } else { 0.35 };
    let bank_rad = film_bank_rad.unwrap_or(0.0);
    let filmed = wrapped(bank_rad).abs() > BANKED_RAD;
    let bank = if filmed {
        bank_rad
    } else {
        (turn * 2.0).clamp(-gentle, gentle)
    };
    // In a turn the lift has to carry the jet and to bend its way.
    // Upside down it only waits.
    let upright = roll.cos().max(0.0);
    let carry = if upright > 0.0 {
        1.0 / upright.max(0.22) - 1.0
    } else {
        0.0
    };
    let (most, hardest) = if filmed { (1.0, 1.0) } else { (0.4, 0.6) };
    ControlInputs {
        pitch: (sink_mps * 0.02 * upright.sqrt() + carry * TURN_PULL - st.omega_body_rad_s.y * 0.3)
            .clamp(-0.3, most),
        roll: (wrapped(bank - roll) * ROLL_STICK - st.omega_body_rad_s.x * ROLL_DAMP)
            .clamp(-hardest, hardest),
        yaw: 0.0,
        throttle: (0.88 + (want_mps - chase.along_mps) * 0.02).clamp(0.78, 1.0),
        airbrake: 0.0,
        ..*now
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const SHADOW: MoonShadow = MoonShadow {
        start_x_m: 0.0,
        start_z_m: 0.0,
        heading_deg: 78.0,
        speed_mps: 605.0,
        umbra_radius_m: 6_000.0,
        penumbra_radius_m: 20_000.0,
    };
    const DT_S: f64 = 1.0 / 60.0;

    fn script() -> FilmScript {
        let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        FilmScript::load(&data.join("missions/21_moon_shadow")).expect("a sound film")
    }

    fn chase(gap_m: f64, along_mps: f64) -> Chase {
        Chase {
            shadow: SHADOW,
            place: SHADOW.seen_from(gap_m + 6_000.0, 0.0),
            along_mps,
            fit: true,
        }
    }

    fn subject() -> Subject {
        Subject {
            jet_m: DVec3::new(100.0, 14_500.0, -50.0),
            turn: DQuat::from_rotation_y(1.2) * DQuat::from_rotation_z(0.2),
            mach: 2.0,
        }
    }

    #[test]
    fn every_picture_is_from_a_camera_on_the_jet() {
        let (script, s) = (script(), subject());
        assert!((30.0..=34.0).contains(&script.length_s()));
        for i in 0..(script.length_s() / DT_S) as u32 {
            let t = f64::from(i) * DT_S;
            let v = script.view(t, &s);
            let on_jet = s.turn.inverse() * (v.pos_m - s.jet_m);
            let nearest = (script.cameras.values())
                .map(|c| {
                    let (ahead, right, up) = c.mount.eye;
                    on_jet.distance(DVec3::new(-right, up, ahead))
                })
                .fold(f64::MAX, f64::min);
            assert!(nearest < 0.03, "{t:.2} s: {nearest} m from its place");
        }
    }

    #[test]
    fn shots_get_shorter_and_cut_on_the_beat_until_the_sun_is_out() {
        let script = script();
        let (mut at, mut last) = (0.0, f64::MAX);
        for s in &script.shots {
            assert_eq!((at * 2.0_f64).fract(), 0.0, "{at} s is between two beats");
            if at + s.length_s <= script.totality_s {
                assert!(s.length_s <= last, "at {at} s");
                last = s.length_s;
            }
            at += s.length_s;
        }
        // It goes out before a camera that sees it, and that camera stays.
        let (shot, since) = script.shot_at(script.totality_s);
        assert!(script.shots[shot].camera == "visor" && since >= 1.0);
        assert!(script.shots[shot].length_s - since >= 2.0);
    }

    #[test]
    fn day_is_full_at_the_start_and_only_falls() {
        let film = |t| {
            let mut f = NightFilm::new(script());
            f.stage = Stage::Running(t);
            f.shown(&SHADOW, &SHADOW.seen_from(9_000.0, 2_000.0))
                .1
                .eclipse
                .covered
        };
        assert!(film(0.0) < 0.01, "{} at the start", film(0.0));
        let mut before = film(0.0);
        for i in 0..(32.0 / DT_S) as u32 {
            let now = film(f64::from(i) * DT_S);
            assert!(now >= before - 1e-9 && now - before < 0.02);
            before = now;
        }
        let dark = script().totality_s;
        assert!(film(dark - 0.5) < 1.0 && film(dark + DT_S) > 0.9999);
    }

    #[test]
    fn the_pilot_moves_without_a_jerk_and_breathes_in_the_silence() {
        let script = script();
        let mut last = script.acting(0.0);
        for i in 1..(script.length_s() / DT_S) as u32 {
            let t = f64::from(i) * DT_S;
            let now = script.acting(t);
            assert!(now.gaze.distance(last.gaze) < 0.05, "{t:.2} s");
            assert!((now.breath - last.breath).abs() < 0.05, "{t:.2} s");
            last = now;
        }
        let silent = script.totality_s..script.totality_s + 2.0;
        let quiet = |t: &f64| script.sound_at(*t).roar == 0.0 && script.sound_at(*t).wind == 0.0;
        let times: Vec<f64> = (1..20).map(|k| silent.start + 0.1 * f64::from(k)).collect();
        assert!(times.iter().all(quiet));
        let breathes = times
            .iter()
            .any(|t| script.sound_at(*t).airflow.abs() > 0.5);
        assert!(breathes && times.iter().all(|t| script.sound_at(*t).breath == 1.0));
    }

    #[test]
    fn both_ends_of_the_film_are_black() {
        let mut film = NightFilm::new(script());
        let length_s = film.script.length_s();
        let fade = |f: &NightFilm| f.letterbox().map_or(0.0, |l| l.fade);
        for (stage, black) in [
            (Stage::Running(0.0), true),
            (Stage::Running(1.0), false),
            (Stage::Running(length_s - 1e-6), true),
        ] {
            film.stage = stage;
            assert_eq!(fade(&film) > 0.99, black, "{stage:?}");
        }
        film.stage = Stage::Running(12.0);
        film.end(Some(&chase(4_000.0, 500.0)));
        assert!(fade(&film) > 0.99, "a skip cuts to black");
    }

    #[test]
    fn the_light_jumps_only_where_it_is_black_and_ends_in_the_truth() {
        // Fast and slow chasers, and one beside the middle of the way.
        for (closing, right_m) in [(133.0, 0.0), (60.0, 3_000.0), (15.0, -2_000.0)] {
            let mut film = NightFilm::new(script());
            let mut place = SHADOW.seen_from(16_000.0, right_m);
            let mut before = place.eclipse.covered;
            let mut seen = false;
            for _ in 0..(900.0 / DT_S) as u32 {
                place = SHADOW.seen_from(place.ahead_m - closing * DT_S, right_m);
                let c = Chase {
                    place,
                    ..chase(0.0, 605.0 - closing)
                };
                film.step(DT_S, Some(&c));
                seen |= film.is_running();
                let shown = film.shown(&SHADOW, &place).1.eclipse.covered;
                let fade = film.letterbox().map_or(0.0, |l| l.fade);
                assert!(
                    (shown - before).abs() < 0.02 || fade > 0.9,
                    "{closing}: {before} {shown}"
                );
                before = shown;
                if matches!(film.stage, Stage::Over { since_s, .. } if since_s > 3.0) {
                    break;
                }
            }
            assert!(seen, "{closing}");
            assert_eq!(film.shown(&SHADOW, &place), (SHADOW, place));
        }
    }

    #[test]
    fn it_can_be_switched_off_and_needs_a_jet_that_flies_level() {
        let mut film = NightFilm::new(script());
        film.wanted = false;
        film.step(DT_S, Some(&chase(100.0, 500.0)));
        assert!(!film.is_running());
        film.wanted = true;
        let steep = Chase {
            fit: false,
            ..chase(100.0, 500.0)
        };
        film.step(DT_S, Some(&steep));
        film.step(DT_S, None);
        // It is in the shadow already, or runs away from it.
        film.step(DT_S, Some(&chase(-100.0, 500.0)));
        film.step(DT_S, Some(&chase(4_000.0, 700.0)));
        assert!(!film.is_running() && film.hush() == 0.0);
        film.step(DT_S, Some(&chase(100.0, 500.0)));
        assert!(film.is_running());
    }

    #[test]
    fn a_line_goes_through_its_points_and_stays_at_the_ends() {
        let p = [(0.0, 1.0), (1.0, 3.0), (4.0, -2.0)];
        for (t, v) in [
            (-1.0, 1.0),
            (0.0, 1.0),
            (0.5, 2.0),
            (4.0, -2.0),
            (9.0, -2.0),
        ] {
            assert!((line(p.iter().copied(), t) - v).abs() < 1e-9, "{t}");
        }
    }
}
