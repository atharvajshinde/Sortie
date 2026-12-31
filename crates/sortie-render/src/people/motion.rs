//! How people move: what the trunk and the arms do over time, and legs that
//! reach for places on the ground.
//!
//! The caller says where each foot is ([`FootPlace`]); the legs are bent so
//! that the soles are exactly there. A foot that stays in its place therefore
//! cannot slide, whatever the rest of the body does.
//!
//! The marshalling signals follow ICAO Annex 2, Rules of the Air, ninth
//! edition (1990), Appendix 1, section 5.1: "This bay", "Move ahead", "Turn",
//! "Stop", "Chocks", "Start engine(s)", "Slow down" and "All clear". That
//! edition has no salute; the one here is the ordinary military salute with
//! the right hand. Left and right in the names of the signals are the
//! pilot's, who faces the marshaller.

use std::f32::consts::TAU;

use glam::{Quat, Vec2, Vec3};

use super::{FOREARM_DIR, HIP_HEIGHT_M, Joint, Look, Mannequin, PersonPose, Side};

/// Something to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Act {
    /// Stands at ease, shifts the weight now and then.
    Idle,
    /// Stands with the hands on the hips.
    HandsOnHips,
    /// Speaks to somebody, one hand helping.
    Talk,
    /// On guard: hands behind the back.
    Ease,
    /// Reaches up to something at head height and works on it.
    Reach,
    /// On one knee, hands at work in front.
    Kneel,
    /// Walks with free hands.
    Walk,
    /// Walks or stands with something hanging from the right hand.
    Carry,
    /// Signal "This bay": both arms straight up.
    ThisBay,
    /// Signal "Move ahead".
    ComeAhead,
    /// Signal "Turn to your left".
    TurnLeft,
    /// Signal "Turn to your right".
    TurnRight,
    /// Signal "Slow down".
    SlowDown,
    /// Signal "Stop": arms crossed above the head.
    Stop,
    /// Signal "Chocks inserted".
    ChocksIn,
    /// Signal "Chocks removed".
    ChocksOut,
    /// Signal "Start engine", number one.
    StartEngine,
    /// Signal "All clear": right thumb up.
    ThumbUp,
    /// Salute with the right hand.
    Salute,
}

impl Act {
    /// Everything there is to do.
    pub const ALL: [Self; 19] = [
        Self::Idle,
        Self::HandsOnHips,
        Self::Talk,
        Self::Ease,
        Self::Reach,
        Self::Kneel,
        Self::Walk,
        Self::Carry,
        Self::ThisBay,
        Self::ComeAhead,
        Self::TurnLeft,
        Self::TurnRight,
        Self::SlowDown,
        Self::Stop,
        Self::ChocksIn,
        Self::ChocksOut,
        Self::StartEngine,
        Self::ThumbUp,
        Self::Salute,
    ];

    /// Short name for files and labels.
    pub fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::HandsOnHips => "hands-on-hips",
            Self::Talk => "talk",
            Self::Ease => "ease",
            Self::Reach => "reach",
            Self::Kneel => "kneel",
            Self::Walk => "walk",
            Self::Carry => "carry",
            Self::ThisBay => "this-bay",
            Self::ComeAhead => "come-ahead",
            Self::TurnLeft => "turn-left",
            Self::TurnRight => "turn-right",
            Self::SlowDown => "slow-down",
            Self::Stop => "stop",
            Self::ChocksIn => "chocks-in",
            Self::ChocksOut => "chocks-out",
            Self::StartEngine => "start-engine",
            Self::ThumbUp => "thumb-up",
            Self::Salute => "salute",
        }
    }

    /// On one knee.
    pub fn kneels(self) -> bool {
        self == Self::Kneel
    }

    /// With something in the right hand.
    pub fn carries(self) -> bool {
        self == Self::Carry
    }

    /// A marshalling signal, for which wands continue the forearms.
    pub fn signals(self) -> bool {
        matches!(
            self,
            Self::ThisBay
                | Self::ComeAhead
                | Self::TurnLeft
                | Self::TurnRight
                | Self::SlowDown
                | Self::Stop
                | Self::ChocksIn
                | Self::ChocksOut
                | Self::StartEngine
        )
    }

    /// On both feet in one place.
    pub fn stands(self) -> bool {
        !matches!(self, Self::Kneel | Self::Walk)
    }
}

/// Time from one act to the next, and to kneel down or get up, seconds.
const CHANGE_S: f32 = 0.6;
pub const KNEEL_S: f32 = 1.3;

/// Where a foot is, seen from the ground under the hips.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FootPlace {
    /// To the person's left and forward, metres.
    pub at_m: Vec2,
    /// Turned to the left from straight ahead, radians.
    pub turn_rad: f32,
    /// How far on it is with its step, `0..1`, or on the ground.
    pub air: Option<f32>,
}

/// Everything that decides a pose at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    /// What they do, and for how long already, seconds.
    pub act: Act,
    pub act_s: f32,
    /// What they did before, and since when.
    pub was: Act,
    pub was_s: f32,
    /// Left and right.
    pub feet: [FootPlace; 2],
    /// The head turned to the left and up, radians.
    pub gaze_rad: Vec2,
    /// Bent under a wing, `0..1`.
    pub stoop: f32,
    pub speed_mps: f32,
    /// Differs between people, so that nobody moves in step.
    pub seed: f32,
}

/// Left leg of somebody in the pose of the model, metres: hips, hip joint,
/// knee and ankle. The right one is its mirror image.
#[derive(Debug, Clone, Copy)]
struct Legs {
    hips: Vec3,
    hip: Vec3,
    knee: Vec3,
    ankle: Vec3,
}

/// From `data/people/people.glb`; a test compares them.
fn legs(look: Look) -> Legs {
    let v = Vec3::new;
    let (hip, knee, ankle) = match look {
        Look::Marshaller => (
            v(0.1097, 0.9830, -0.0193),
            v(0.1523, 0.5683, 0.0151),
            v(0.2085, 0.1043, 0.0),
        ),
        Look::CrewChief => (
            v(0.1174, 1.0042, -0.0077),
            v(0.1579, 0.5761, 0.0257),
            v(0.1895, 0.1035, 0.0),
        ),
        Look::Mechanic => (
            v(0.0945, 0.8425, -0.0143),
            v(0.1340, 0.4767, 0.0170),
            v(0.1624, 0.0989, 0.0),
        ),
        Look::Technician => (
            v(0.1073, 0.9400, -0.0224),
            v(0.1494, 0.5290, 0.0116),
            v(0.1947, 0.1006, 0.0),
        ),
        Look::Loader => (
            v(0.0986, 0.9002, -0.0103),
            v(0.1400, 0.5039, 0.0210),
            v(0.1719, 0.1020, 0.0),
        ),
        Look::Guard => (
            v(0.1129, 1.0341, -0.0173),
            v(0.1572, 0.5818, 0.0178),
            v(0.2077, 0.1071, 0.0),
        ),
    };
    Legs {
        hips: v(0.0, hip.y, hip.z),
        hip,
        knee,
        ankle,
    }
}

/// From the ankle to the ball of the foot, about which the heel rises.
const BALL_M: f32 = 0.155;
/// Most that the heel rises, radians.
const TIP_MOST_RAD: f32 = 1.25;
/// Straighter than this a leg is not stretched.
const STRETCH: f32 = 0.995;
/// The sole at the middle of a step above the ground, metres.
const LIFT_M: f32 = 0.055;

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 0 at `a`, 1 at `b`, smooth between.
fn between(a: f32, b: f32, t: f32) -> f32 {
    smooth((t - a) / (b - a))
}

/// A swing from 0 to 1 and back in every `period_s`, resting at both ends.
fn swing(t: f32, period_s: f32) -> f32 {
    0.5 - 0.5 * (t / period_s * TAU).cos()
}

fn toward(a: Vec3, b: Vec3, k: f32) -> Vec3 {
    a.lerp(b, k).normalize_or(b)
}

impl Motion {
    /// How far down on one knee, `0..1` in time.
    fn kneeling(&self) -> f32 {
        let t = (self.act_s / KNEEL_S).clamp(0.0, 1.0);
        match (self.act.kneels(), self.was.kneels()) {
            (true, _) => t,
            (false, true) => 1.0 - t,
            (false, false) => 0.0,
        }
    }

    /// The pose of `look` at this moment.
    pub fn pose(&self, look: Look) -> PersonPose {
        let now = self.upper(look, self.act, self.act_s);
        let kneeling = self.kneeling();
        let change_s = if self.act.kneels() || self.was.kneels() {
            KNEEL_S
        } else {
            CHANGE_S
        };
        let mut pose = if self.act_s < change_s {
            let was = self.upper(look, self.was, self.was_s);
            was.blend(&now, smooth(self.act_s / change_s))
        } else {
            now
        };
        self.look_round(&mut pose);
        let k = between(0.0, 1.0, kneeling);
        pose.root_offset_m.y -= 0.485 * k + 0.13 * self.stoop;
        self.stand(look, &mut pose, kneeling);
        pose
    }

    /// Trunk and arms.
    fn upper(&self, look: Look, act: Act, t: f32) -> PersonPose {
        let mut m = Mannequin::default();
        let v = Vec3::new;
        let slow = (t * 0.55 + self.seed * 9.0).sin();
        let breath = (t * 1.5 + self.seed * 5.0).sin();
        // The weight goes from one leg to the other every few seconds.
        let sway = ((t * 0.23 + self.seed * 17.0).sin() * 2.5).clamp(-1.0, 1.0);
        let both = [Side::Left, Side::Right];
        match act {
            Act::Idle | Act::Talk | Act::Ease | Act::HandsOnHips => {
                let much = if act == Act::Ease { 0.25 } else { 1.0 };
                m.root = v(0.024 * sway * much, -0.004, 0.0);
                m.turn(Joint::Hips, 0.0, 2.0 * slow * much, -2.2 * sway * much);
                m.turn(Joint::Spine, 1.0, 0.0, 1.5 * sway * much);
                m.turn(Joint::Chest, 1.0 + 0.5 * breath, 0.0, 1.5 * sway * much);
            }
            Act::Kneel => {
                m.turn(Joint::Hips, 6.0, 0.0, 0.0);
                m.turn(Joint::Spine, 9.0, 1.5 * slow, 0.0);
                m.turn(Joint::Chest, 9.0 + 0.5 * breath, 2.0 * slow, 0.0);
                m.turn(Joint::Neck, 6.0, 0.0, 0.0);
                m.turn(Joint::Head, 4.0, 0.0, 0.0);
            }
            Act::Walk | Act::Carry => {
                let stride = self.feet[0].at_m.y - self.feet[1].at_m.y;
                let pace = (self.speed_mps / 1.3).clamp(0.0, 1.0);
                // The hips turn with the leading leg, the chest against it.
                let turn = -9.0 * stride;
                m.root = v(0.0, -0.028 * pace - 0.045 * stride.abs(), 0.0);
                m.turn(Joint::Hips, 1.5 * pace, turn, 0.0);
                m.turn(Joint::Spine, 1.5 * pace, -turn, 0.0);
                m.turn(Joint::Chest, 1.0, -turn, 0.0);
            }
            _ => {
                m.root = v(0.0, -0.003, 0.0);
                m.turn(Joint::Chest, -2.0 + 0.5 * breath, 0.0, 0.0);
            }
        }
        let hang = |m: &mut Mannequin, side| {
            m.shoulder(side, -8.0);
            m.arm(side, v(0.16, -1.0, -0.03), v(0.04, -1.0, 0.23));
            m.hand(side, v(-0.02, -1.0, 0.22), v(-0.35, 0.2, 1.0));
        };
        match act {
            Act::Idle => both.into_iter().for_each(|s| hang(&mut m, s)),
            Act::HandsOnHips => {
                for side in both {
                    m.shoulder(side, -4.0);
                    m.arm(side, v(0.70, -0.86, -0.42), v(-0.58, -0.62, 0.45));
                    m.hand(side, v(-0.44, -0.50, 0.74), v(-0.15, 0.85, 0.50));
                }
            }
            Act::Talk => {
                let beat = swing(t + self.seed * 3.0, 1.3) * (0.5 + 0.5 * slow);
                hang(&mut m, Side::Left);
                // The open hand shows its palm.
                limb(
                    &mut m,
                    Side::Right,
                    v(0.28, -1.0, 0.22 + 0.12 * beat),
                    toward(v(0.10, -0.25, 1.0), v(0.35, 0.35, 0.9), beat),
                    v(0.8, 0.6, 0.0),
                );
            }
            Act::Ease => {
                for side in both {
                    m.arm(side, v(0.42, -1.0, -0.36), v(-0.60, -0.80, -0.06));
                    m.hand(side, v(-0.80, -0.55, 0.0), v(-0.4, 0.8, 0.2));
                }
            }
            Act::Reach => {
                let work = 0.10 * (t * 2.1 + self.seed).sin();
                let thumb = v(-1.0, 0.0, 0.0);
                limb(
                    &mut m,
                    Side::Left,
                    v(0.25, 0.10, 0.9),
                    v(-0.1, 0.75, 0.6),
                    thumb,
                );
                limb(
                    &mut m,
                    Side::Right,
                    v(0.30, 0.02 + work, 0.9),
                    v(-0.15 + work, 0.7, 0.7),
                    thumb,
                );
            }
            Act::Kneel => {
                let work = 0.12 * (t * 2.6 + self.seed).sin();
                // One hand rests on the knee, the other is at the work.
                m.shoulder(Side::Left, -5.0);
                m.arm(Side::Left, v(0.20, -0.92, 0.36), v(-0.10, -0.40, 0.92));
                m.hand(Side::Left, v(-0.12, -0.42, 0.90), v(-0.95, 0.10, 0.10));
                m.shoulder(Side::Right, -5.0);
                limb(
                    &mut m,
                    Side::Right,
                    v(0.14, -0.90, 0.40 + work),
                    v(-0.24 + work, -0.15, 1.0),
                    v(-0.92, 0.40, 0.0),
                );
            }
            Act::Walk | Act::Carry => {
                for (k, side) in both.into_iter().enumerate() {
                    if act == Act::Carry && side == Side::Right {
                        let fore = v(0.10, -1.0, 0.05);
                        limb(&mut m, side, v(0.20, -1.0, -0.02), fore, Vec3::Z);
                        m.fingers(side, 60.0);
                        continue;
                    }
                    // Each arm swings with the other leg.
                    let ahead = self.feet[1 - k].at_m.y - self.feet[k].at_m.y;
                    let a = (0.75 * ahead).clamp(-0.55, 0.6);
                    m.shoulder(side, -8.0);
                    limb(
                        &mut m,
                        side,
                        v(0.16, -1.0, 0.8 * a - 0.05),
                        v(0.03, -1.0, 0.24 + 1.1 * a.max(-0.15)),
                        v(-0.35, 0.2, 1.0),
                    );
                }
            }
            Act::ThisBay => {
                for side in both {
                    m.shoulder(side, 18.0);
                    let fore = v(0.04, 1.0, 0.10);
                    limb(&mut m, side, v(0.34, 1.0, 0.12), fore, Vec3::NEG_Z);
                }
            }
            Act::ComeAhead => {
                for side in both {
                    beckon(&mut m, side, swing(t, 1.15));
                }
            }
            Act::TurnLeft | Act::TurnRight => {
                let (waves, points) = if act == Act::TurnLeft {
                    (Side::Left, Side::Right)
                } else {
                    (Side::Right, Side::Left)
                };
                beckon(&mut m, waves, swing(t, 1.05));
                let fore = v(0.72, -0.70, 0.16);
                limb(&mut m, points, v(0.72, -0.70, 0.10), fore, Vec3::Z);
            }
            Act::SlowDown => {
                let k = swing(t, 1.5);
                for side in both {
                    // Palms to the ground.
                    limb(
                        &mut m,
                        side,
                        toward(v(0.50, -0.80, 0.25), v(0.60, -0.55, 0.45), k),
                        toward(v(0.36, -0.85, 0.50), v(0.42, 0.02, 0.90), k),
                        Vec3::NEG_X,
                    );
                }
            }
            Act::Stop => {
                // Crosses three times, then holds the cross.
                let k = if t > 2.5 { 1.0 } else { swing(t, 1.0) };
                for (side, z) in [(Side::Left, 0.0), (Side::Right, 0.20)] {
                    let fore = toward(v(0.45, 0.95, 0.1 + z), v(-1.15, 0.72, 0.1 + z), k);
                    m.shoulder(side, 14.0);
                    limb(
                        &mut m,
                        side,
                        toward(v(0.62, 0.80, 0.2 + z), v(0.20, 1.0, 0.15 + z), k),
                        fore,
                        Vec3::NEG_Z,
                    );
                }
            }
            Act::ChocksIn | Act::ChocksOut => {
                // Slowly the way that is meant, quickly back.
                let p = (t / 1.5).fract();
                let there = if p < 0.65 {
                    smooth(p / 0.65)
                } else {
                    1.0 - smooth((p - 0.65) / 0.35)
                };
                let out = if act == Act::ChocksOut {
                    there
                } else {
                    1.0 - there
                };
                // Palms the way they move.
                let thumb = if act == Act::ChocksOut {
                    v(0.3, 0.0, -1.0)
                } else {
                    Vec3::Z
                };
                for side in both {
                    limb(
                        &mut m,
                        side,
                        toward(v(0.20, -1.0, 0.16), v(0.78, -0.72, 0.16), out),
                        toward(v(-0.06, -1.0, 0.34), v(0.80, -0.62, 0.20), out),
                        thumb,
                    );
                }
            }
            Act::StartEngine => {
                m.shoulder(Side::Left, 16.0);
                let fore = v(0.02, 1.0, 0.12);
                limb(&mut m, Side::Left, v(0.40, 1.0, 0.15), fore, Vec3::NEG_Z);
                let (s, c) = (t / 0.9 * TAU).sin_cos();
                limb(
                    &mut m,
                    Side::Right,
                    v(0.72, 0.02 + 0.06 * s, 0.50 + 0.06 * c),
                    v(0.12 + 0.30 * c, 1.0, 0.25 + 0.30 * s),
                    Vec3::NEG_Z,
                );
            }
            Act::ThumbUp => {
                hang(&mut m, Side::Left);
                m.arm(Side::Right, v(0.40, -0.72, 0.55), v(0.10, 0.55, 0.84));
                m.hand(Side::Right, v(-0.25, 0.25, 1.0), Vec3::Y);
                m.fingers(Side::Right, 85.0);
            }
            Act::Salute => {
                hang(&mut m, Side::Left);
                m.arm(Side::Right, v(0.93, -0.02, 0.36), v(-0.78, 0.60, 0.16));
                m.hand(Side::Right, v(-0.76, 0.62, 0.10), v(-0.2, -0.3, -1.0));
                m.fingers(Side::Right, -14.0);
            }
        }
        if look == Look::Marshaller && act.signals() {
            both.into_iter().for_each(|s| straighten_wand(&mut m, s));
        }
        m.pose()
    }

    /// Turns the head, and a little of the chest, to what is looked at.
    fn look_round(&self, pose: &mut PersonPose) {
        // At work the eyes stay on the work, mostly.
        let much = match self.act {
            Act::Kneel | Act::Reach => 0.5,
            _ => 1.0,
        };
        for (joint, part) in [
            (Joint::Chest, 0.15),
            (Joint::Neck, 0.35),
            (Joint::Head, 0.5),
        ] {
            let q = Quat::from_rotation_y(self.gaze_rad.x * part * much)
                * Quat::from_rotation_x(-self.gaze_rad.y * part * much);
            pose.joints[joint as usize] = (q * pose.joints[joint as usize]).normalize();
        }
        if self.stoop > 0.0 {
            for (joint, bow) in [
                (Joint::Hips, 14.0_f32),
                (Joint::Spine, 14.0),
                (Joint::Chest, 10.0),
                (Joint::Neck, -8.0),
                (Joint::Head, -10.0),
            ] {
                let q = Quat::from_rotation_x((bow * self.stoop).to_radians());
                pose.joints[joint as usize] = (q * pose.joints[joint as usize]).normalize();
            }
        }
    }

    /// Bends the legs so that the feet are where they belong.
    fn stand(&self, look: Look, pose: &mut PersonPose, kneeling: f32) {
        let l = legs(look);
        let size = l.hips.y / HIP_HEIGHT_M;
        let hips = l.hips + pose.root_offset_m * size;
        let trunk = pose.joints[Joint::Hips as usize];
        for (side, place) in [Side::Left, Side::Right].into_iter().zip(self.feet) {
            let mut at = Vec3::new(place.at_m.x, 0.0, place.at_m.y);
            let (mut lift, mut tip) = (0.0, 0.0_f32);
            if let Some(t) = place.air {
                lift = LIFT_M * (std::f32::consts::PI * t).sin().powi(2);
                let pace = (self.speed_mps / 1.2).clamp(0.0, 1.0);
                // Off the toes, and down on the heel.
                tip = pace * (0.55 * (1.0 - between(0.0, 0.55, t)));
            }
            if kneeling > 0.0 {
                // One foot steps forward, then the other back onto its toes.
                let (from, to, way) = match side {
                    Side::Left => (0.10, 0.60, 0.42),
                    Side::Right => (0.45, 0.95, -0.62),
                };
                let t = between(from, to, kneeling);
                at.z += way * size * t;
                lift += LIFT_M * 4.0 * t * (1.0 - t);
                if side == Side::Right {
                    tip = tip.max(TIP_MOST_RAD * t);
                }
            }
            let hip = hips + trunk * side.mirror(l.hip - l.hips);
            let (thigh, shin) = (side.mirror(l.knee - l.hip), side.mirror(l.ankle - l.knee));
            let (a, b) = (thigh.length(), shin.length());
            let yaw = Quat::from_rotation_y(place.turn_rad);
            let ankle_at = |tip: f32| {
                let (s, c) = tip.sin_cos();
                let h = l.ankle.y;
                let back = Vec3::new(0.0, BALL_M * s + h * c, -BALL_M * c + h * s);
                at + yaw * (Vec3::Z * BALL_M + back) + Vec3::Y * lift
            };
            // The heel rises as far as the leg needs it.
            let reaches = |tip: f32| ankle_at(tip).distance(hip) <= STRETCH * (a + b);
            if !reaches(tip) {
                let mut far = TIP_MOST_RAD.max(tip);
                for _ in 0..14 {
                    let half = 0.5 * (tip + far);
                    if reaches(half) {
                        far = half;
                    } else {
                        tip = half;
                    }
                }
            }
            let ankle = ankle_at(tip);
            let way = ankle - hip;
            let d = way.length().clamp(0.2, STRETCH * (a + b));
            let dir = way.normalize_or(Vec3::NEG_Y);
            // The knee bends forward, over the toes.
            let ahead = yaw * Vec3::Z + trunk * Vec3::Z;
            let ahead = (ahead - dir * ahead.dot(dir)).normalize_or(Vec3::Z);
            let along = (a * a - b * b + d * d) / (2.0 * d);
            let knee = dir * along + ahead * (a * a - along * along).max(0.0).sqrt();
            let turned = Quat::from_rotation_y(place.turn_rad * 0.6);
            let up = turned * thigh.normalize();
            let up = Quat::from_rotation_arc(up, knee.normalize()) * turned;
            let now = up * shin.normalize();
            let low = Quat::from_rotation_arc(now, (dir * d - knee).normalize()) * up;
            let foot = yaw * Quat::from_rotation_x(tip);
            let joint = |l, r| side.pick(l, r) as usize;
            pose.joints[joint(Joint::ThighL, Joint::ThighR)] = (trunk.inverse() * up).normalize();
            pose.joints[joint(Joint::ShinL, Joint::ShinR)] = (up.inverse() * low).normalize();
            pose.joints[joint(Joint::FootL, Joint::FootR)] = (low.inverse() * foot).normalize();
        }
    }
}

/// Along the wand in the marshaller's left hand, in the pose of the model.
const WAND_DIR: Vec3 = Vec3::new(-0.24, 0.42, 0.87);

/// Turns the forearm and bends the wrist, as far as they go, so that the wand
/// continues the forearm.
fn straighten_wand(m: &mut Mannequin, side: Side) {
    const ROLL_MOST_RAD: f32 = 0.5;
    const BEND_MOST_RAD: f32 = 1.0;
    let fore = side.pick(Joint::ForearmL, Joint::ForearmR);
    let hand = side.pick(Joint::HandL, Joint::HandR);
    let along = m.world(fore) * side.mirror(FOREARM_DIR).normalize();
    let wand = |m: &Mannequin| (m.world(hand) * side.mirror(WAND_DIR)).normalize();
    // Upright forearms roll until the wrist bends outwards, not backwards.
    let level = |v: Vec3| (v - along * v.dot(along)).normalize_or_zero();
    let (is, inward) = (level(wand(m)), level(side.mirror(Vec3::NEG_X)));
    let roll = is.cross(inward).dot(along).atan2(is.dot(inward));
    let roll = Quat::from_axis_angle(along, roll.clamp(-ROLL_MOST_RAD, ROLL_MOST_RAD));
    m.set(hand, roll * m.world(hand));
    let bend = Quat::from_rotation_arc(wand(m), along);
    let (axis, angle) = bend.to_axis_angle();
    let bend = Quat::from_axis_angle(axis, angle.min(BEND_MOST_RAD));
    m.set(hand, bend * m.world(hand));
}

/// One arm of "Move ahead": a little aside, moved upward and backward from
/// shoulder height.
fn beckon(m: &mut Mannequin, side: Side, k: f32) {
    let v = Vec3::new;
    // Palms in and up, then back to the shoulder.
    limb(
        m,
        side,
        toward(v(0.72, -0.18, 0.62), v(0.80, 0.02, 0.50), k),
        toward(v(0.22, 0.06, 1.0), v(0.10, 1.0, -0.22), k),
        toward(v(0.4, 1.0, 0.0), v(0.7, 0.2, -0.8), k),
    );
}

/// An arm with the hand straight on from the forearm, and where its thumb
/// side is.
fn limb(m: &mut Mannequin, side: Side, upper: Vec3, fore: Vec3, thumb: Vec3) {
    m.arm(side, upper, fore);
    m.hand(side, fore, thumb);
}

/// Where something hangs from the right hand of `look` who does
/// [`Act::Carry`]: metres to the right of the middle, and up to the grip.
pub fn hangs_from_m(look: Look) -> (f32, f32) {
    let hip = legs(look).hip.y;
    (0.30 * hip, 0.86 * hip)
}

/// The balls of the feet of `look` in `pose`, left and right, seen from the
/// ground under the hips: metres to the left, up and forward.
pub fn balls_m(look: Look, pose: &PersonPose) -> [Vec3; 2] {
    let l = legs(look);
    let hips = l.hips + pose.root_offset_m * (l.hips.y / HIP_HEIGHT_M);
    let turn = |j: Joint| pose.joints[j as usize];
    [Side::Left, Side::Right].map(|side| {
        let trunk = turn(Joint::Hips);
        let thigh = trunk * turn(side.pick(Joint::ThighL, Joint::ThighR));
        let shin = thigh * turn(side.pick(Joint::ShinL, Joint::ShinR));
        let foot = shin * turn(side.pick(Joint::FootL, Joint::FootR));
        hips + trunk * side.mirror(l.hip - l.hips)
            + thigh * side.mirror(l.knee - l.hip)
            + shin * side.mirror(l.ankle - l.knee)
            + foot * Vec3::new(0.0, -l.ankle.y, BALL_M)
    })
}

#[cfg(test)]
mod tests {
    use super::super::Skeleton;
    use super::*;

    fn still(act: Act, act_s: f32) -> Motion {
        let foot = |x: f32| FootPlace {
            at_m: Vec2::new(x, 0.0),
            turn_rad: x.signum() * 0.16,
            air: None,
        };
        Motion {
            act,
            act_s,
            was: Act::Idle,
            was_s: 3.0 + act_s,
            feet: [foot(0.115), foot(-0.115)],
            gaze_rad: Vec2::ZERO,
            stoop: 0.0,
            speed_mps: 0.0,
            seed: 0.4,
        }
    }

    fn skeletons() -> Vec<(Look, Skeleton)> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/people");
        let people = sortie_assets::people::load_people(&dir.join("people.glb")).expect("people");
        (Look::ALL.into_iter())
            .map(|look| {
                let p = people.iter().find(|p| p.name == look.name());
                (look, Skeleton::of(p.expect("look")).expect("skeleton"))
            })
            .collect()
    }

    #[test]
    fn the_legs_are_those_of_the_model() {
        for (look, s) in skeletons() {
            let l = legs(look);
            for (j, p) in [
                (Joint::Hips, l.hips),
                (Joint::ThighL, l.hip),
                (Joint::ShinL, l.knee),
                (Joint::FootL, l.ankle),
                (Joint::ThighR, Side::Right.mirror(l.hip)),
                (Joint::ShinR, Side::Right.mirror(l.knee)),
                (Joint::FootR, Side::Right.mirror(l.ankle)),
            ] {
                let is = s.at[j as usize];
                assert!(
                    is.distance(p) < 1e-3,
                    "{look:?} {}: {is}, not {p}",
                    j.name()
                );
            }
        }
    }

    #[test]
    fn planted_feet_stay_in_place_whatever_the_body_does() {
        for look in Look::ALL {
            for act in Act::ALL.into_iter().filter(|a| a.stands()) {
                let first = balls_m(look, &still(act, 0.0).pose(look));
                for i in 0..200 {
                    let mut m = still(act, i as f32 * 0.05);
                    m.gaze_rad = Vec2::new(0.8, 0.2);
                    let now = balls_m(look, &m.pose(look));
                    for (a, b) in first.iter().zip(now) {
                        let slid = a.distance(b);
                        assert!(slid < 0.004, "{look:?} {} slides {slid} m", act.name());
                        assert!(b.y.abs() < 0.006, "{look:?} {}: {b}", act.name());
                    }
                }
            }
        }
    }

    #[test]
    fn acts_flow_into_each_other() {
        for act in Act::ALL {
            let mut before = still(act, 0.0).pose(Look::Marshaller);
            for i in 1..600 {
                let now = still(act, i as f32 / 120.0).pose(Look::Marshaller);
                for &j in Joint::ALL {
                    let turned = before.joints[j as usize].angle_between(now.joints[j as usize]);
                    let deg_s = turned.to_degrees() * 120.0;
                    assert!(
                        deg_s < 1_000.0,
                        "{} {} turns {deg_s:.0} deg/s",
                        act.name(),
                        j.name()
                    );
                }
                before = now;
            }
        }
    }

    #[test]
    fn signals_point_the_way_the_pilot_must_turn() {
        // The marshaller faces the pilot, so the pilot's left is on the
        // marshaller's right.
        let skeletons = skeletons();
        let (_, s) = &skeletons[0];
        let hands = |act: Act, t: f32| {
            let (at, _) = s.solve(&still(act, t).pose(Look::Marshaller));
            [at[Joint::HandL as usize], at[Joint::HandR as usize]]
        };
        for i in 0..40 {
            let t = 1.0 + 0.1 * i as f32;
            let [left, right] = hands(Act::TurnLeft, t);
            assert!(
                right.x < -0.45 && right.y < 1.25 && left.y > 1.3,
                "{t}: {left} {right}"
            );
            let [left, right] = hands(Act::TurnRight, t);
            assert!(
                left.x > 0.45 && left.y < 1.25 && right.y > 1.3,
                "{t}: {left} {right}"
            );
        }
        let [left, right] = hands(Act::Stop, 4.0);
        assert!(
            left.x < right.x && left.y > 1.75 && right.y > 1.75,
            "{left} {right}"
        );
        let head = s.at[Joint::Head as usize];
        let [_, right] = hands(Act::Salute, 2.0);
        assert!(
            right.distance(head) < 0.33 && right.x < 0.0,
            "{right} {head}"
        );
    }

    #[test]
    fn a_knee_comes_down_to_the_ground() {
        for (look, s) in skeletons() {
            let (at, _) = s.solve(&still(Act::Kneel, 5.0).pose(look));
            let knee = at[Joint::ShinR as usize].y;
            assert!((0.02..0.11).contains(&knee), "{look:?}: {knee} m");
        }
    }
}
