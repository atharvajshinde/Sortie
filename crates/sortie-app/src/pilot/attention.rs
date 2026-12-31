//! What the pilot looks at without being told to.
//!
//! It uses only what a pilot could know: things in plain sight, not behind a
//! hill or the pilot's own jet, and the bearing on the radar warning display.
//! It takes a moment to notice them and remembers for a moment where they went.
//! It only turns the head: it never steers or changes the radar lock.
//!
//! ESTIMATED: ranges and times are set by eye.

use glam::{DVec3, Vec3};
use serde::{Deserialize, Serialize};

use super::head::{Aim, MAX_YAW_RAD, REST_PITCH_RAD};

/// When the pilot looks round by themselves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AutoLook {
    /// The view moves only when the player moves it.
    #[default]
    Off,
    /// At enemies and missiles only.
    Fights,
    /// Also into turns, at the runway and at the instruments.
    Always,
}

impl AutoLook {
    pub const ALL: [Self; 3] = [Self::Off, Self::Fights, Self::Always];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Fights => "Fights only",
            Self::Always => "Always",
        }
    }
}

/// How auto look behaves, from the settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LookSettings {
    pub mode: AutoLook,
    /// How far towards the target the head turns, `0..=1`.
    pub strength: f32,
    /// Farthest it turns to the side.
    pub widest_rad: f32,
    /// Seconds after the player's own look before it takes over again.
    pub return_s: f32,
    pub missiles: bool,
    pub bandits: bool,
    pub warnings: bool,
    pub turns: bool,
    pub runway: bool,
    pub instruments: bool,
}

impl Default for LookSettings {
    fn default() -> Self {
        Self {
            mode: AutoLook::Fights,
            strength: 1.0,
            widest_rad: 150f32.to_radians(),
            return_s: 2.0,
            missiles: true,
            bandits: true,
            warnings: true,
            turns: true,
            runway: true,
            instruments: true,
        }
    }
}

/// Something that flies and may be worth a look.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flying {
    pub id: u64,
    /// Render-space position and velocity.
    pub pos_m: DVec3,
    pub vel_mps: DVec3,
    /// No hill in between.
    pub clear: bool,
    /// Aircraft: points its nose at the player from close by.
    pub attacking: bool,
    /// Aircraft: the player's radar is locked on to it.
    pub locked: bool,
}

/// The situation as it is; [`Attention`] works out what the pilot knows of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Sight {
    pub eye_m: DVec3,
    /// The jet's right, up and forward axes.
    pub right: Vec3,
    pub up: Vec3,
    pub forward: Vec3,
    pub bandits: Vec<Flying>,
    /// Missiles that home on the player.
    pub missiles: Vec<Flying>,
    /// Bearings of radars that track the player, `+` right.
    pub tracked_from_rad: Vec<f32>,
    /// Touchdown point of the runway being approached.
    pub runway_m: Option<DVec3>,
    pub agl_m: f32,
    pub climb_mps: f32,
    pub speed_mps: f32,
    pub bank_rad: f32,
    pub nz_g: f32,
    pub gear_down: bool,
    pub on_ground: bool,
    /// The gun is selected and a bandit is close ahead.
    pub aiming_gun: bool,
}

/// Kind of thing looked at, most urgent first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FocusKind {
    Missile,
    Attacker,
    Locked,
    Bandit,
    Warning,
    Runway,
    Instruments,
    Turn,
}

impl FocusKind {
    /// Label beside the view; empty for things that need none.
    pub fn label(self) -> &'static str {
        match self {
            Self::Missile => "MISSILE",
            Self::Attacker => "ATTACKER",
            Self::Locked => "TARGET",
            Self::Bandit => "BANDIT",
            Self::Warning => "RADAR WARNING",
            Self::Runway => "RUNWAY",
            Self::Instruments | Self::Turn => "",
        }
    }
}

/// What the pilot looks at now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Focus {
    pub kind: FocusKind,
    pub aim: Aim,
}

/// Farthest a fighter is seen by eye, metres.
pub const SEE_JET_M: f64 = 10_000.0;
/// Farthest a missile's smoke is seen.
const SEE_MISSILE_M: f64 = 7_000.0;
/// Seconds to notice something in view, and something outside it.
const NOTICE_S: f32 = 0.35;
const NOTICE_BEHIND_S: f32 = 1.3;
/// Half angle of what the pilot sees without turning the head.
const FIELD_RAD: f32 = 1.2;
/// Seconds a lost target is still followed where it should be.
const REMEMBER_S: f32 = 2.5;
/// Least time on one target.
const HOLD_S: f32 = 1.2;
/// Looks ahead again for a moment after this long on a jet that is no threat.
const CROSS_CHECK_AFTER_S: f32 = 6.0;
const CROSS_CHECK_S: f32 = 1.1;
/// Length of a look towards a radar warning, and the pause before the next.
const WARNING_LOOK_S: f32 = 1.4;
const WARNING_PAUSE_S: f32 = 9.0;
/// The same for the instruments.
const INSTRUMENTS_LOOK_S: f32 = 0.8;
const INSTRUMENTS_PAUSE_S: (f32, f32) = (12.0, 24.0);

/// What the pilot knows about one flying thing.
#[derive(Debug, Clone, Copy)]
struct Track {
    id: u64,
    missile: bool,
    pos_m: DVec3,
    vel_mps: DVec3,
    attacking: bool,
    locked: bool,
    /// Seconds it has been in plain sight, until it is noticed.
    seen_s: f32,
    noticed: bool,
    /// Seconds since it was last seen.
    lost_s: f32,
}

/// One thing the pilot could look at.
#[derive(Debug, Clone, Copy)]
struct Candidate {
    kind: FocusKind,
    id: u64,
    distance_m: f64,
    yaw_rad: f32,
    pitch_rad: f32,
}

/// Picks what to look at. Holds what the pilot knows and has just done.
#[derive(Debug, Clone)]
pub struct Attention {
    pub settings: LookSettings,
    tracks: Vec<Track>,
    current: Option<Candidate>,
    held_s: f32,
    /// Seconds left of looking ahead between looks at a bandit.
    cross_check_s: f32,
    /// Seconds until the player's own look is over.
    steered_s: f32,
    warning_s: f32,
    instruments_s: f32,
    /// Side of the last target, so that one straight behind does not swing
    /// the head from shoulder to shoulder: `-1`, `0` or `1`.
    side: f32,
    seed: u32,
}

impl Default for Attention {
    fn default() -> Self {
        Self {
            settings: LookSettings::default(),
            tracks: Vec::new(),
            current: None,
            held_s: 0.0,
            cross_check_s: 0.0,
            steered_s: 0.0,
            warning_s: 0.0,
            instruments_s: INSTRUMENTS_PAUSE_S.0,
            side: 0.0,
            seed: 0x51C6,
        }
    }
}

impl Attention {
    /// Forgets everything, for a new flight.
    pub fn reset(&mut self) {
        *self = Self {
            settings: self.settings,
            ..Self::default()
        };
    }

    /// The player looks round themselves: auto look keeps out of it.
    pub fn steered(&mut self) {
        self.steered_s = self.settings.return_s.max(0.05);
        self.current = None;
        self.held_s = 0.0;
    }

    /// The player let go of the view: no need to wait.
    pub fn released(&mut self) {
        self.steered_s = 0.0;
    }

    /// The player's own look still counts.
    pub fn is_steered(&self) -> bool {
        self.steered_s > 0.0
    }

    /// Takes in one frame of `sight`, looking along `gaze` (yaw, pitch), and
    /// says what to look at. `None` leaves the head to the player.
    pub fn update(&mut self, sight: &Sight, gaze: (f32, f32), dt_s: f32) -> Option<Focus> {
        self.observe(sight, gaze, dt_s);
        self.steered_s = (self.steered_s - dt_s).max(0.0);
        self.cross_check_s = (self.cross_check_s - dt_s).max(0.0);
        self.warning_s = (self.warning_s - dt_s).max(0.0);
        self.instruments_s = (self.instruments_s - dt_s).max(0.0);
        if self.settings.mode == AutoLook::Off || self.is_steered() || must_look_ahead(sight) {
            self.current = None;
            return None;
        }
        let candidates = self.candidates(sight);
        self.choose(&candidates, dt_s);
        let c = self.current?;
        Some(Focus {
            kind: c.kind,
            aim: self.limited(c),
        })
    }

    /// Follows the locked target or else the nearest bandit, whatever the auto
    /// look settings say. For the padlock view.
    pub fn padlock(&mut self, sight: &Sight, gaze: (f32, f32), dt_s: f32) -> Option<Focus> {
        self.observe(sight, gaze, dt_s);
        let best = self
            .tracks
            .iter()
            .filter(|t| !t.missile)
            .min_by(|a, b| {
                b.locked.cmp(&a.locked).then_with(|| {
                    let d = |t: &Track| t.pos_m.distance_squared(sight.eye_m);
                    d(a).total_cmp(&d(b))
                })
            })
            .copied()?;
        let c = self.candidate(&best, sight);
        self.current = Some(c);
        Some(Focus {
            kind: c.kind,
            aim: Aim {
                yaw_rad: c.yaw_rad,
                pitch_rad: c.pitch_rad,
                steered: false,
            }
            .clamped(),
        })
    }

    /// Updates what the pilot knows.
    fn observe(&mut self, sight: &Sight, gaze: (f32, f32), dt_s: f32) {
        for t in &mut self.tracks {
            t.lost_s += dt_s;
            t.pos_m += t.vel_mps * f64::from(dt_s);
        }
        let all = sight.missiles.iter().map(|f| (f, true));
        for (f, missile) in all.chain(sight.bandits.iter().map(|f| (f, false))) {
            let reach = if missile { SEE_MISSILE_M } else { SEE_JET_M };
            let (yaw, pitch) = direction(sight, f.pos_m);
            let near = f.pos_m.distance(sight.eye_m) < reach;
            // A locked target is found with the box in the HUD.
            if !f.clear || !near || hidden_by_own_jet(yaw, pitch) {
                continue;
            }
            let i = self
                .tracks
                .iter()
                .position(|t| t.id == f.id && t.missile == missile)
                .unwrap_or_else(|| {
                    self.tracks.push(Track {
                        id: f.id,
                        missile,
                        pos_m: f.pos_m,
                        vel_mps: f.vel_mps,
                        attacking: false,
                        locked: false,
                        seen_s: 0.0,
                        noticed: false,
                        lost_s: 0.0,
                    });
                    self.tracks.len() - 1
                });
            let t = &mut self.tracks[i];
            t.pos_m = f.pos_m;
            t.vel_mps = f.vel_mps;
            t.attacking = f.attacking;
            t.locked = f.locked;
            t.lost_s = 0.0;
            t.seen_s += dt_s;
            let needed = if angle_between((yaw, pitch), gaze) < FIELD_RAD {
                NOTICE_S
            } else {
                NOTICE_BEHIND_S
            };
            t.noticed |= t.locked || t.seen_s >= needed;
        }
        // Gone for good: a jet that stopped existing is forgotten at once.
        self.tracks.retain(|t| {
            let list = if t.missile {
                &sight.missiles
            } else {
                &sight.bandits
            };
            let exists = list.iter().any(|f| f.id == t.id);
            exists && t.lost_s < if t.noticed { REMEMBER_S } else { 0.2 }
        });
    }

    fn candidate(&self, t: &Track, sight: &Sight) -> Candidate {
        let (yaw_rad, pitch_rad) = direction(sight, t.pos_m);
        let kind = match t {
            _ if t.missile => FocusKind::Missile,
            _ if t.attacking => FocusKind::Attacker,
            _ if t.locked => FocusKind::Locked,
            _ => FocusKind::Bandit,
        };
        Candidate {
            kind,
            id: t.id,
            distance_m: t.pos_m.distance(sight.eye_m),
            yaw_rad: one_side(yaw_rad, self.side),
            pitch_rad,
        }
    }

    fn candidates(&mut self, sight: &Sight) -> Vec<Candidate> {
        let s = self.settings;
        let mut out: Vec<Candidate> = self
            .tracks
            .iter()
            .filter(|t| t.noticed && if t.missile { s.missiles } else { s.bandits })
            .map(|t| self.candidate(t, sight))
            // Between looks at a jet that is no threat, the pilot looks ahead.
            .filter(|c| self.cross_check_s <= 0.0 || c.kind <= FocusKind::Attacker)
            .collect();
        let looking_at = self.current.map(|c| c.kind);
        let point = |kind, id, yaw_rad, pitch_rad| Candidate {
            kind,
            id,
            distance_m: 0.0,
            yaw_rad,
            pitch_rad,
        };

        if s.warnings && self.tracks.iter().all(|t| !t.noticed) {
            let on_it = looking_at == Some(FocusKind::Warning);
            if self.warning_s <= 0.0 && !on_it && !sight.tracked_from_rad.is_empty() {
                self.warning_s = WARNING_PAUSE_S;
            }
            if self.warning_s > WARNING_PAUSE_S - WARNING_LOOK_S
                && let Some(yaw) = sight.tracked_from_rad.first()
            {
                out.push(point(
                    FocusKind::Warning,
                    0,
                    one_side(*yaw, self.side),
                    0.05,
                ));
            }
        }
        if s.mode != AutoLook::Always || sight.on_ground {
            return out;
        }
        if s.runway
            && sight.gear_down
            && let Some(at) = sight.runway_m
        {
            let (yaw, pitch) = direction(sight, at);
            if !hidden_by_own_jet(yaw, pitch) {
                out.push(point(FocusKind::Runway, 0, yaw, pitch.max(-0.3)));
            }
        }
        if s.turns && sight.nz_g > 1.8 && sight.bank_rad.abs() > 0.5 {
            // In a turn the jet goes where its roof points: look up, and a
            // little to the inside.
            let pull = ((sight.nz_g - 1.8) / 4.0).clamp(0.0, 1.0);
            let yaw = 0.28 * sight.bank_rad.sin() * pull;
            out.push(point(FocusKind::Turn, 0, yaw, 0.12 + 0.36 * pull));
        }
        if s.instruments {
            if self.instruments_s <= 0.0 {
                self.instruments_s = self.pause(INSTRUMENTS_PAUSE_S) + INSTRUMENTS_LOOK_S;
                self.seed ^= 1 << 20;
                let side = if self.seed & 1 == 0 { -1.0 } else { 1.0 };
                let mut look = point(FocusKind::Instruments, 0, side * 0.24, -0.50);
                look.distance_m = f64::from(self.instruments_s - INSTRUMENTS_LOOK_S);
                out.push(look);
            } else if let Some(c) = self.current
                && c.kind == FocusKind::Instruments
                && f64::from(self.instruments_s) > c.distance_m
            {
                out.push(c);
            }
        }
        out
    }

    /// Changes target only for a good reason.
    fn choose(&mut self, candidates: &[Candidate], dt_s: f32) {
        let best = candidates.iter().min_by(|a, b| {
            a.kind
                .cmp(&b.kind)
                .then(a.distance_m.total_cmp(&b.distance_m))
        });
        let flying = |k: FocusKind| k <= FocusKind::Bandit;
        // The same thing may have become a threat, so match it by id.
        let same = self.current.and_then(|now| {
            candidates.iter().find(|c| {
                c.id == now.id
                    && flying(c.kind) == flying(now.kind)
                    && (c.kind == FocusKind::Missile) == (now.kind == FocusKind::Missile)
                    && (flying(c.kind) || c.kind == now.kind)
            })
        });
        let next = match (same, best) {
            (Some(now), Some(best)) => {
                let urgent = best.kind == FocusKind::Missile && now.kind != FocusKind::Missile;
                let better = best.kind < now.kind
                    || (best.kind == now.kind && best.distance_m < 0.7 * now.distance_m);
                if urgent || (better && self.held_s > HOLD_S) {
                    Some(*best)
                } else {
                    Some(*now)
                }
            }
            (_, best) => best.copied(),
        };
        let kept = match (&self.current, &next) {
            (Some(a), Some(b)) => a.id == b.id && flying(a.kind) == flying(b.kind),
            _ => false,
        };
        self.held_s = if kept { self.held_s + dt_s } else { 0.0 };
        self.current = next;
        if let Some(c) = next {
            if c.yaw_rad.abs() > 0.3 {
                self.side = c.yaw_rad.signum();
            }
            let watched = matches!(c.kind, FocusKind::Locked | FocusKind::Bandit);
            if watched && self.held_s > CROSS_CHECK_AFTER_S {
                self.cross_check_s = CROSS_CHECK_S;
            }
        }
    }

    /// The aim at `c` within the settings.
    fn limited(&self, c: Candidate) -> Aim {
        let s = self.settings;
        let part = s.strength.clamp(0.0, 1.0);
        let widest = s.widest_rad.min(MAX_YAW_RAD);
        Aim {
            yaw_rad: (c.yaw_rad * part).clamp(-widest, widest),
            pitch_rad: REST_PITCH_RAD + (c.pitch_rad - REST_PITCH_RAD) * part,
            steered: false,
        }
        .clamped()
    }

    /// The next pause in `range`, different each time but the same every run.
    fn pause(&mut self, range: (f32, f32)) -> f32 {
        self.seed = self
            .seed
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        let t = (self.seed >> 8) as f32 / (1u32 << 24) as f32;
        range.0 + (range.1 - range.0) * t
    }
}

/// Moments when looking away could kill: aiming the gun, close to the ground
/// or coming down on to it.
fn must_look_ahead(s: &Sight) -> bool {
    if s.aiming_gun {
        return true;
    }
    if s.on_ground {
        return s.speed_mps > 15.0;
    }
    let seconds_to_ground = s.agl_m / (-s.climb_mps).max(0.1);
    let low = s.agl_m < 45.0 && s.speed_mps > 60.0;
    low || seconds_to_ground < 5.0 || (s.gear_down && s.agl_m < 90.0)
}

/// Yaw and pitch of a point as seen from the pilot's seat.
fn direction(s: &Sight, at_m: DVec3) -> (f32, f32) {
    let d = (at_m - s.eye_m).as_vec3();
    let (x, y, z) = (d.dot(s.right), d.dot(s.up), d.dot(s.forward));
    (x.atan2(z), y.atan2(x.hypot(z)))
}

fn angle_between(a: (f32, f32), b: (f32, f32)) -> f32 {
    let v = |(yaw, pitch): (f32, f32)| {
        Vec3::new(
            yaw.sin() * pitch.cos(),
            pitch.sin(),
            yaw.cos() * pitch.cos(),
        )
    };
    v(a).dot(v(b)).clamp(-1.0, 1.0).acos()
}

/// Whether the jet itself is in the way. The view over the F-16's nose ends
/// 15 degrees down and over its sides 40 degrees down (published figures);
/// the view back past the seat and over the wings is estimated.
fn hidden_by_own_jet(yaw: f32, pitch: f32) -> bool {
    let (a, p) = (yaw.abs().to_degrees(), pitch.to_degrees());
    let lowest = if a < 90.0 {
        -15.0 - 25.0 * a / 90.0
    } else {
        -40.0 + 35.0 * ((a - 90.0) / 70.0).min(1.0)
    };
    // The seat hides what is straight behind.
    p < lowest || (a > 170.0 && p < 15.0)
}

/// Keeps a direction nearly straight behind on the side already looked to.
fn one_side(yaw: f32, side: f32) -> f32 {
    if side * yaw < 0.0 && yaw.abs() > 2.5 {
        side * std::f32::consts::PI
    } else {
        yaw
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    fn sight() -> Sight {
        Sight {
            eye_m: DVec3::new(0.0, 3000.0, 0.0),
            right: Vec3::X,
            up: Vec3::Y,
            forward: Vec3::NEG_Z,
            bandits: Vec::new(),
            missiles: Vec::new(),
            tracked_from_rad: Vec::new(),
            runway_m: None,
            agl_m: 3000.0,
            climb_mps: 0.0,
            speed_mps: 250.0,
            bank_rad: 0.0,
            nz_g: 1.0,
            gear_down: false,
            on_ground: false,
            aiming_gun: false,
        }
    }

    /// A thing at `yaw_deg` and `pitch_deg` from the nose.
    fn at(id: u64, yaw_deg: f64, pitch_deg: f64, distance_m: f64) -> Flying {
        let (y, p) = (yaw_deg.to_radians(), pitch_deg.to_radians());
        let d = DVec3::new(y.sin() * p.cos(), p.sin(), -y.cos() * p.cos());
        Flying {
            id,
            pos_m: sight().eye_m + d * distance_m,
            vel_mps: DVec3::ZERO,
            clear: true,
            attacking: false,
            locked: false,
        }
    }

    fn run(a: &mut Attention, s: &Sight, seconds: f32) -> Option<Focus> {
        let mut out = None;
        for _ in 0..(seconds / DT) as u32 {
            let gaze = out.map_or((0.0, 0.0), |f: Focus| (f.aim.yaw_rad, f.aim.pitch_rad));
            out = a.update(s, gaze, DT);
        }
        out
    }

    #[test]
    fn threats_come_before_other_targets() {
        let mut s = sight();
        s.bandits = vec![at(1, 30.0, 5.0, 2000.0)];
        let mut a = Attention::default();
        let kind = |f: Option<Focus>| f.map(|f| f.kind);
        assert_eq!(kind(run(&mut a, &s, 1.5)), Some(FocusKind::Bandit));
        let mut locked = at(2, -40.0, 5.0, 6000.0);
        locked.locked = true;
        s.bandits.push(locked);
        assert_eq!(kind(run(&mut a, &s, 1.5)), Some(FocusKind::Locked));
        let mut attacker = at(3, 60.0, 10.0, 3000.0);
        attacker.attacking = true;
        s.bandits.push(attacker);
        assert_eq!(kind(run(&mut a, &s, 2.0)), Some(FocusKind::Attacker));
        s.missiles = vec![at(9, -70.0, 0.0, 3000.0)];
        let f = run(&mut a, &s, 1.5).expect("missile");
        assert_eq!(f.kind, FocusKind::Missile);
        assert!((f.aim.yaw_rad.to_degrees() + 70.0).abs() < 1.0);
    }

    #[test]
    fn it_takes_a_moment_to_notice() {
        let mut s = sight();
        s.bandits = vec![at(1, 20.0, 5.0, 2000.0)];
        let mut a = Attention::default();
        assert_eq!(run(&mut a, &s, 0.2), None);
        assert!(run(&mut a, &s, 0.3).is_some());
        s.bandits = vec![at(1, 140.0, 20.0, 2000.0)];
        let mut a = Attention::default();
        assert_eq!(run(&mut a, &s, 1.0), None, "behind takes longer");
        assert!(run(&mut a, &s, 0.6).is_some());
    }

    #[test]
    fn hills_and_the_own_jet_block_the_view() {
        for blocked in [
            Flying {
                clear: false,
                ..at(1, 20.0, 5.0, 2000.0)
            },
            at(1, 0.0, -30.0, 2000.0),
            at(1, 178.0, 0.0, 2000.0),
            at(1, 20.0, 5.0, 14_000.0),
        ] {
            let mut s = sight();
            s.bandits = vec![blocked];
            assert_eq!(run(&mut Attention::default(), &s, 3.0), None);
            let mut a = Attention::default();
            assert_eq!(a.padlock(&s, (0.0, 0.0), DT), None);
        }
    }

    #[test]
    fn a_lost_target_is_followed_for_a_moment() {
        let mut s = sight();
        s.bandits = vec![at(1, 20.0, 5.0, 2000.0)];
        s.bandits[0].vel_mps = DVec3::X * 200.0;
        let mut a = Attention::default();
        let before = run(&mut a, &s, 1.0).expect("seen").aim.yaw_rad;
        s.bandits[0].clear = false;
        let after = run(&mut a, &s, 2.0).expect("remembered").aim.yaw_rad;
        assert!(after > before + 0.1, "follows where it should be");
        assert_eq!(run(&mut a, &s, 1.0), None);
    }

    #[test]
    fn a_target_passing_behind_does_not_flip_the_head() {
        let mut s = sight();
        let mut a = Attention::default();
        let (mut last, mut flips) = (None::<f32>, 0);
        // It weaves across the tail, 172 degrees to one side and the other.
        for k in 0..1800 {
            let yaw = 172.0 + 16.0 * (f64::from(k) * 0.05).sin();
            let mut b = at(1, yaw, 25.0, 1500.0);
            b.attacking = true;
            s.bandits = vec![b];
            if let Some(f) = a.update(&s, (2.0, 0.3), DT) {
                if last.is_some_and(|l| l * f.aim.yaw_rad < 0.0) {
                    flips += 1;
                }
                last = Some(f.aim.yaw_rad);
            }
        }
        assert!(last.is_some());
        assert_eq!(flips, 0);
    }

    #[test]
    fn two_bandits_at_like_range_do_not_make_it_flicker() {
        let mut s = sight();
        let mut a = Attention::default();
        let (mut last, mut changes) = (None, 0);
        for k in 0..300 {
            let wobble = 100.0 * (f64::from(k) * 0.4).sin();
            s.bandits = vec![
                at(1, 40.0, 5.0, 2000.0 + wobble),
                at(2, -40.0, 5.0, 2000.0 - wobble),
            ];
            if let Some(f) = a.update(&s, (0.0, 0.0), DT) {
                let side = f.aim.yaw_rad > 0.0;
                changes += u32::from(last.is_some_and(|l| l != side));
                last = Some(side);
            }
        }
        assert_eq!(changes, 0);
    }

    #[test]
    fn the_players_own_look_wins_and_auto_look_comes_back() {
        let mut s = sight();
        s.bandits = vec![at(1, 40.0, 5.0, 2000.0)];
        let mut a = Attention::default();
        assert!(run(&mut a, &s, 1.0).is_some());
        a.steered();
        assert_eq!(a.update(&s, (0.0, 0.0), DT), None);
        assert_eq!(run(&mut a, &s, 1.8), None);
        assert!(run(&mut a, &s, 0.4).is_some());
    }

    #[test]
    fn it_looks_ahead_when_that_matters_more() {
        let mut base = sight();
        base.missiles = vec![at(9, 90.0, 10.0, 2000.0)];
        base.bandits = vec![at(1, 60.0, 5.0, 2000.0)];
        let cases: [fn(&mut Sight); 4] = [
            |s| s.aiming_gun = true,
            |s| {
                s.agl_m = 400.0;
                s.climb_mps = -120.0;
            },
            |s| s.agl_m = 30.0,
            |s| {
                s.gear_down = true;
                s.agl_m = 80.0;
            },
        ];
        assert!(run(&mut Attention::default(), &base, 2.0).is_some());
        for change in cases {
            let mut s = base.clone();
            change(&mut s);
            assert_eq!(run(&mut Attention::default(), &s, 2.0), None);
        }
    }

    #[test]
    fn it_looks_ahead_now_and_then_while_following_a_bandit() {
        let mut s = sight();
        s.bandits = vec![at(1, 50.0, 5.0, 4000.0)];
        let mut a = Attention::default();
        let ahead = (0..900)
            .filter(|_| a.update(&s, (0.0, 0.0), DT).is_none())
            .count() as f32
            * DT;
        assert!((1.0..4.0).contains(&ahead), "{ahead} s of 15 s");
    }

    #[test]
    fn a_radar_warning_gets_a_short_look() {
        let mut s = sight();
        s.tracked_from_rad = vec![1.4];
        let mut a = Attention::default();
        let looks = (0..480)
            .filter_map(|_| a.update(&s, (0.0, 0.0), DT))
            .filter(|f| f.kind == FocusKind::Warning)
            .count() as f32
            * DT;
        assert!((1.2..1.6).contains(&looks), "{looks} s");
    }

    #[test]
    fn turns_runway_and_instruments_only_count_in_always() {
        let mut s = sight();
        s.bank_rad = 1.2;
        s.nz_g = 5.0;
        let mut a = Attention::default();
        assert_eq!(run(&mut a, &s, 3.0), None);
        a.settings.mode = AutoLook::Always;
        let f = run(&mut a, &s, 0.5).expect("turn");
        assert!(f.aim.yaw_rad > 0.1 && f.aim.pitch_rad > 0.2);

        let mut s = sight();
        let mut glances = 0.0;
        for _ in 0..3600 {
            if let Some(f) = a.update(&s, (0.0, 0.0), DT) {
                assert_eq!(f.kind, FocusKind::Instruments);
                glances += DT;
            }
        }
        assert!((1.5..5.0).contains(&glances), "{glances} s in a minute");

        s.gear_down = true;
        s.agl_m = 400.0;
        s.runway_m = Some(s.eye_m + DVec3::new(900.0, -300.0, -3000.0));
        let f = run(&mut a, &s, 0.5).expect("runway");
        assert_eq!(f.kind, FocusKind::Runway);
    }

    #[test]
    fn strength_and_width_limit_the_turn() {
        let mut s = sight();
        s.bandits = vec![at(1, 120.0, 20.0, 2000.0)];
        let mut a = Attention::default();
        a.settings.strength = 0.5;
        let f = run(&mut a, &s, 2.0).expect("half way");
        assert!((f.aim.yaw_rad.to_degrees() - 60.0).abs() < 1.0);
        a.settings.strength = 1.0;
        a.settings.widest_rad = 80f32.to_radians();
        let f = run(&mut a, &s, 0.1).expect("limited");
        assert!((f.aim.yaw_rad.to_degrees() - 80.0).abs() < 0.1);
        a.settings.mode = AutoLook::Off;
        assert_eq!(run(&mut a, &s, 2.0), None);
    }
}
