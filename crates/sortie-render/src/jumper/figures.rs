//! The pilot, the seat, the survival kit, the raft and the life preserver:
//! `data/escape/`, made by `tools/blender/escape.py` in the format of the
//! people of the airbase, posed and drawn the same way.
//!
//! ESTIMATED: every pose and its timing is set by eye.

use std::path::Path;

use glam::{Mat4, Quat, Vec2, Vec3};
use sortie_assets::{PeopleModel, PersonMesh};
use sortie_gl::{CompressedFormat, Gl, GlError};

use super::cloth::Detail;
use crate::atmosphere::QualityTier;
use crate::near_lamps::NearLamps;
use crate::people::{
    ColorData, Joint, Mannequin, PeopleError, PersonPose, Pictures, Rigid, Side, Skeleton, Stance,
    asset_tier, skin,
};

/// Seconds after touching down at which the pilot lies on the ground, starts
/// to get up, kneels, and stands.
const LANDS_S: [f32; 4] = [0.75, 2.3, 3.1, 4.0];

/// What the pilot does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JumperPose {
    /// In the seat.
    Seated,
    /// Under the parachute, hands on the risers.
    Hanging,
    /// Out of the seat and unconscious.
    Limp,
    /// On the ground: rolls over the shoulder, lies, and gets up.
    Landed,
    /// In the water up to the chest.
    Floating,
    /// On the ground, not getting up.
    Lying,
}

/// The eyes in the head as it is modelled, metres.
const EYES_M: Vec3 = Vec3::new(0.0, 1.720, 0.115);
/// Where the wrists go from the eye point with the hands on throttle and side
/// stick: port, up, ahead. As those of the simple pilot of the outside models.
const WRISTS_M: [Vec3; 2] = [
    Vec3::new(0.268, -0.438, 0.250),
    Vec3::new(-0.262, -0.430, 0.300),
];

/// The pilot of a jet for a camera close by, in place of the simple one that
/// is part of the jet ([`crate::aircraft::AircraftAnim::crew_apart`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aboard {
    /// Eye point of the cockpit, camera-relative, and the turn of the jet:
    /// `+Z` ahead, `+Y` up.
    pub eye: (Vec3, Quat),
    /// Where the head looks: to the right and up, radians.
    pub gaze: Vec2,
    /// How full the chest is, `0..=1`.
    pub breath: f32,
    /// Clock of what moves by itself, seconds, and how hard the jet shakes,
    /// `0..=1`.
    pub time_s: f32,
    pub shaken: f32,
}

/// What is in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(super) enum Piece {
    Pilot,
    Seat,
    Kit,
    Raft,
    Lobes,
}

const PIECES: [&str; 5] = ["Pilot", "Seat", "Kit", "Raft", "Lobes"];

/// Everything read and packed, away from the frame loop.
#[derive(Debug)]
pub(super) struct Prepared {
    model: PeopleModel,
    color: ColorData,
    pieces: Vec<(Skeleton, [PersonMesh; 3])>,
}

impl Prepared {
    pub(super) fn read(
        data: &Path,
        tier: QualityTier,
        format: Option<CompressedFormat>,
    ) -> Result<Self, PeopleError> {
        let mut model = PeopleModel::load(&data.join("escape"), asset_tier(tier))?;
        let all = std::mem::take(&mut model.people);
        let pieces = PIECES
            .iter()
            .map(|name| {
                let p = all.iter().find(|p| p.name == *name);
                let p = p.ok_or(PeopleError::Missing(name))?;
                let s = Skeleton::of(p).ok_or(PeopleError::Missing("joint"))?;
                Ok((s, p.levels.clone()))
            })
            .collect::<Result<Vec<_>, PeopleError>>()?;
        Ok(Self {
            color: ColorData::of(&model, format),
            model,
            pieces,
        })
    }

    pub(super) fn upload(self, gl: &Gl, tier: QualityTier) -> Result<(Figures, Pictures), GlError> {
        let pictures = Pictures::upload(gl, &self.model, &self.color, tier)?;
        let figures = Figures {
            pieces: self.pieces,
        };
        Ok((figures, pictures))
    }
}

/// The shapes.
#[derive(Debug)]
pub(super) struct Figures {
    pieces: Vec<(Skeleton, [PersonMesh; 3])>,
}

/// Where the body of a pilot is, for what hangs on it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Body {
    bones: [Rigid; Joint::COUNT],
    place: Rigid,
    rest: Skeleton,
}

impl Body {
    /// Point `p` of the model that goes with the chest or the hips.
    fn point(&self, joint: Joint, p: Vec3) -> Vec3 {
        self.place.moved(self.bones[joint as usize].moved(p))
    }

    /// The fittings of the risers on the collar bones, port first.
    pub(super) fn fittings(&self) -> [Vec3; 2] {
        let at = |j: Joint| self.rest.at[j as usize];
        [Joint::UpperArmL, Joint::UpperArmR].map(|arm| {
            let p = at(Joint::Neck).lerp(at(arm), 0.68) + Vec3::new(0.0, 0.015, 0.075);
            self.point(Joint::Chest, p)
        })
    }

    /// Where the line of the kit is hooked on, at the port hip.
    pub(super) fn hook(&self) -> Vec3 {
        let hips = self.rest.at[Joint::Hips as usize];
        self.point(Joint::Hips, hips + Vec3::new(0.15, 0.04, 0.10))
    }
}

/// Triangles to stream.
#[derive(Debug, Default)]
pub(super) struct Bodies {
    pub(super) vertices: Vec<u8>,
    pub(super) indices: Vec<u8>,
    /// Only the corners have moved: the triangles stay those of last time.
    pub(super) same: bool,
}

impl Bodies {
    pub(super) fn clear(&mut self) {
        self.vertices.clear();
        if !self.same {
            self.indices.clear();
        }
    }

    fn add(&mut self, mesh: &PersonMesh, bones: &[Rigid; Joint::COUNT], place: Rigid) {
        let first = (self.vertices.len() / crate::people::STRIDE) as u32;
        skin(
            mesh,
            bones,
            place,
            &NearLamps::default(),
            &mut self.vertices,
        );
        if self.same {
            return;
        }
        for i in &mesh.indices {
            let i = first + u32::from(*i);
            self.indices.extend_from_slice(&i.to_le_bytes());
        }
    }
}

/// The level of detail at this distance.
pub(super) fn level(detail: Detail, distance_m: f32) -> usize {
    let (close, middle) = match detail {
        // The camera looks at them alone, so they may cost more than people.
        Detail::Fine => (34.0, 110.0),
        Detail::Middle => (4.0, 60.0),
        Detail::Coarse => (0.0, 14.0),
    };
    usize::from(distance_m > close) + usize::from(distance_m > middle)
}

impl Figures {
    /// Adds something without joints, `size` times as large as it is.
    pub(super) fn add(
        &self,
        out: &mut Bodies,
        piece: Piece,
        level: usize,
        (at, turn): (Vec3, Quat),
        size: Vec3,
    ) {
        let still = [Rigid::new(Quat::IDENTITY, Vec3::ZERO); Joint::COUNT];
        let mesh = &self.pieces[piece as usize].1[level];
        let place = Rigid::new(turn, at);
        if size == Vec3::ONE {
            return out.add(mesh, &still, place);
        }
        let mut mesh = mesh.clone();
        for v in &mut mesh.vertices {
            v.position *= size;
        }
        out.add(&mesh, &still, place);
    }

    /// Adds the pilot, with the hips at `hips`.
    pub(super) fn add_pilot(
        &self,
        out: &mut Bodies,
        level: usize,
        (hips, turn): (Vec3, Quat),
        pose: &PersonPose,
        floats: bool,
    ) -> Body {
        let (rest, meshes) = &self.pieces[Piece::Pilot as usize];
        let bones = rest.solve(pose).1;
        let place = Rigid::new(turn, hips - turn * rest.at[Joint::Hips as usize]);
        out.add(&meshes[level], &bones, place);
        if floats {
            out.add(&self.pieces[Piece::Lobes as usize].1[level], &bones, place);
        }
        Body {
            bones,
            place,
            rest: *rest,
        }
    }

    /// Adds the pilot at the controls, and the seat. Returns the hips and what
    /// takes camera-relative metres to the head as it is modelled.
    pub(super) fn add_aboard(&self, out: &mut Bodies, level: usize, a: &Aboard) -> (Vec3, Mat4) {
        let (rest, meshes) = &self.pieces[Piece::Pilot as usize];
        let (eye, turn) = a.eye;
        let hips = rest.at[Joint::Hips as usize];
        // Placed by the head as it looks ahead, so that the body stays put.
        let still = rest.solve(&trunk(&Aboard::AHEAD).pose()).1;
        let up = still[Joint::Head as usize].moved(EYES_M) - hips;
        let bones = rest.solve(&at_the_controls(a, rest, hips + up)).1;
        let at = eye - turn * up;
        let place = Rigid::new(turn, at - turn * hips);
        out.add(&meshes[level], &bones, place);
        self.add(out, Piece::Seat, level, (at, turn), Vec3::ONE);
        let head = |p: Vec3| place.moved(bones[Joint::Head as usize].moved(p));
        let o = head(Vec3::ZERO);
        let axis = |v: Vec3| (head(v) - o).extend(0.0);
        let to_head = Mat4::from_cols(axis(Vec3::X), axis(Vec3::Y), axis(Vec3::Z), o.extend(1.0));
        (at, to_head.inverse())
    }

    /// Height of the pilot's hips above whatever part of the body is lowest,
    /// metres.
    pub(super) fn hips_m(&self, pose: &PersonPose) -> f32 {
        let (rest, meshes) = &self.pieces[Piece::Pilot as usize];
        let mut out = Vec::new();
        let place = Rigid::new(Quat::IDENTITY, Vec3::ZERO);
        let bones = rest.solve(pose).1;
        skin(&meshes[2], &bones, place, &NearLamps::default(), &mut out);
        let low = out
            .chunks(crate::people::STRIDE)
            .map(|v| f32::from_le_bytes([v[4], v[5], v[6], v[7]]))
            .fold(f32::MAX, f32::min);
        rest.at[Joint::Hips as usize].y - low
    }
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

const fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

const SIDES: [Side; 2] = [Side::Left, Side::Right];

/// The pose `t` seconds into what the pilot does.
pub(super) fn pose(what: JumperPose, t: f32) -> PersonPose {
    match what {
        JumperPose::Seated => seated(t),
        JumperPose::Hanging => {
            let thrown = thrown(t).blend(&hanging(t), smooth(1.0, 2.6, t));
            seated(0.4).blend(&thrown, smooth(0.0, 0.45, t))
        }
        JumperPose::Limp => seated(0.4).blend(&limp(t), smooth(0.0, 0.5, t)),
        JumperPose::Landed => landed(t),
        JumperPose::Floating => hanging(9.0).blend(&floating(t), smooth(0.0, 0.9, t)),
        JumperPose::Lying => limp(9.0).blend(&on_the_back(false), smooth(0.0, 0.55, t)),
    }
}

impl Aboard {
    /// Middle and radius, in metres, of a ball that holds pilot and seat.
    pub(super) fn reach(&self) -> (Vec3, f32) {
        let (eye, turn) = self.eye;
        (eye + turn * Vec3::new(0.0, -0.45, 0.25), 1.05)
    }

    /// Looking ahead, with nothing that moves.
    pub(super) const AHEAD: Self = Self {
        eye: (Vec3::ZERO, Quat::IDENTITY),
        gaze: Vec2::ZERO,
        breath: 0.0,
        time_s: 0.0,
        shaken: 0.0,
    };
}

/// Everything but the arms of a pilot who flies.
fn trunk(a: &Aboard) -> Mannequin {
    let mut m = Mannequin::default();
    m.root.y = 0.055;
    let shake = |w: f32, p: f32| (a.time_s * w + p).sin() * a.shaken;
    // Nobody holds the head quite still.
    let drift = |w: f32, p: f32| (a.time_s * w + p).sin();
    let (right, up) = (a.gaze.x.to_degrees(), a.gaze.y.to_degrees());
    m.turn(Joint::Hips, -18.0, 0.0, 0.0);
    m.turn(Joint::Spine, 3.0, -0.04 * right, 0.0);
    m.turn(
        Joint::Chest,
        3.0 - 1.3 * a.breath,
        -0.10 * right,
        0.25 * shake(31.0, 0.3),
    );
    m.turn(Joint::Neck, 9.0 - 0.35 * up, -0.36 * right, 0.0);
    m.turn(
        Joint::Head,
        3.0 - 0.65 * up + 0.5 * drift(0.9, 0.0) - 0.4 * a.breath + 0.35 * shake(37.0, 1.0),
        -0.50 * right + 0.7 * drift(0.67, 1.0),
        // A head that turns far tips a little, too.
        0.06 * right + 0.4 * drift(0.53, 2.0) + 0.35 * shake(43.0, 0.0),
    );
    for side in SIDES {
        m.leg(side, v(0.14, 0.12, 1.0), v(0.02, -0.72, 0.62), 4.0);
        m.foot(side, -12.0);
        m.shoulder(side, -4.0 + 1.6 * a.breath);
    }
    m
}

/// One hand on the throttle, the other on the stick. `eye` is the eye point
/// in the space of the body.
fn at_the_controls(a: &Aboard, rest: &Skeleton, eye: Vec3) -> PersonPose {
    // The shoulders give a little when the arms move, so it reaches, looks how
    // far the hands are off, and reaches again.
    let mut aims = WRISTS_M.map(|w| eye + w);
    for _ in 0..2 {
        let at = rest.solve(&reaching(a, rest, aims)).0;
        for ((aim, wrist), hand) in
            (aims.iter_mut().zip(WRISTS_M)).zip([Joint::HandL, Joint::HandR])
        {
            *aim += eye + wrist - at[hand as usize];
        }
    }
    reaching(a, rest, aims)
}

fn reaching(a: &Aboard, rest: &Skeleton, wrists: [Vec3; 2]) -> PersonPose {
    let mut m = trunk(a);
    let joints = rest.solve(&m.pose()).0;
    let long = |a: Joint, b: Joint| rest.at[a as usize].distance(rest.at[b as usize]);
    let (upper, fore) = (
        long(Joint::UpperArmL, Joint::ForearmL),
        long(Joint::ForearmL, Joint::HandL),
    );
    for ((side, wrist), arm) in SIDES
        .into_iter()
        .zip(wrists)
        .zip([Joint::UpperArmL, Joint::UpperArmR])
    {
        // Directions are written for the left side.
        let to_left = |p: Vec3| {
            if side == Side::Left {
                p
            } else {
                Vec3::new(-p.x, p.y, p.z)
            }
        };
        let from = to_left(joints[arm as usize]);
        let way = to_left(wrist) - from;
        let far = way.length().clamp(0.1, 0.995 * (upper + fore));
        let ahead = way.normalize_or(Vec3::Z);
        // Two sides and the angle between them; the elbow hangs out and down.
        let along = (upper * upper - fore * fore + far * far) / (2.0 * far);
        let off = (upper * upper - along * along).max(0.0).sqrt();
        let out = v(0.55, -1.0, -0.2);
        let out = (out - ahead * out.dot(ahead)).normalize_or(Vec3::NEG_Y);
        let elbow = ahead * along + out * off;
        m.arm(side, elbow, ahead * far - elbow);
        let (dir, thumb, close) = match side {
            Side::Left => (v(-0.05, -0.22, 1.0), v(-0.9, 0.5, 0.0), 30.0),
            Side::Right => (v(-0.12, -0.16, 1.0), v(-0.35, 1.0, 0.25), 48.0),
        };
        m.hand(side, dir, thumb);
        m.fingers(side, close);
    }
    m.pose()
}

/// Both hands on the handle between the knees, pressed down by the rocket.
fn seated(t: f32) -> PersonPose {
    let mut m = Mannequin::default();
    // On the cushion, which gives by 3 cm.
    m.root.y = 0.055;
    // The back of the seat leans by 15 degrees.
    m.turn(Joint::Hips, -18.0, 0.0, 0.0);
    // The rocket pushes for a third of a second, then the wind shakes.
    let pressed = smooth(0.0, 0.05, t) * (1.0 - smooth(0.30, 0.55, t));
    let blast = smooth(0.12, 0.3, t) * (-0.9 * t).exp();
    let shake = |w: f32, p: f32| (t * w + p).sin() * blast;
    m.turn(Joint::Spine, 3.0 + 3.0 * pressed, 0.0, 0.0);
    m.turn(
        Joint::Chest,
        3.0 + 3.0 * pressed,
        0.0,
        1.5 * shake(47.0, 0.3),
    );
    m.turn(Joint::Neck, 12.0 + 6.0 * pressed, 0.0, 0.0);
    m.turn(
        Joint::Head,
        2.0 + 12.0 * pressed - 6.0 * blast,
        5.0 * shake(41.0, 0.0),
        6.0 * shake(53.0, 1.0),
    );
    for (side, p) in [(Side::Left, 0.0), (Side::Right, 2.0)] {
        let kick = 0.10 * shake(38.0, p);
        m.leg(
            side,
            v(0.10, 0.10, 1.0),
            v(0.03 + kick, -1.0, 0.16 + kick),
            6.0,
        );
        m.foot(side, 8.0 + 60.0 * kick);
        m.shoulder(side, -6.0 + 5.0 * pressed);
        m.arm(
            side,
            v(0.10 + kick, -0.78, 0.36),
            v(-0.40, -0.34, 0.62 + kick),
        );
        m.hand(side, v(-0.36, -0.52, 0.66), v(-0.45, 0.80, 0.30));
        m.fingers(side, 28.0);
    }
    m.pose()
}

/// Limbs flung forward and up as the parachute pulls.
fn thrown(t: f32) -> PersonPose {
    let mut m = Mannequin::default();
    let w = |f: f32, p: f32| (t * f + p).sin();
    m.turn(Joint::Hips, 8.0, 0.0, 0.0);
    m.turn(Joint::Spine, 10.0, 4.0 * w(6.0, 0.0), 0.0);
    m.turn(Joint::Chest, 6.0, 5.0 * w(6.0, 0.5), 4.0 * w(8.0, 0.0));
    m.turn(Joint::Neck, 14.0, 0.0, 0.0);
    m.turn(Joint::Head, 16.0, 6.0 * w(7.0, 1.0), 5.0 * w(9.0, 0.0));
    for (side, p) in [(Side::Left, 0.0), (Side::Right, 1.7)] {
        let k = 0.18 * w(9.0, p);
        m.leg(
            side,
            v(0.22, -0.62 + k, 0.70),
            v(0.12, -1.0, 0.10 + 2.0 * k),
            6.0,
        );
        m.foot(side, 28.0);
        m.shoulder(side, 4.0);
        m.arm(
            side,
            v(0.80, -0.20 + k, 0.45),
            v(0.30, 0.35 + 2.0 * k, 0.85),
        );
        m.hand(side, v(0.20, 0.45, 0.80), v(-0.6, 0.6, -0.2));
        m.fingers(side, -12.0);
    }
    m.pose()
}

/// Hands on the risers. The pilot looks whether the parachute is whole, then
/// down at where it goes.
fn hanging(t: f32) -> PersonPose {
    let mut m = Mannequin::default();
    let looks_up = smooth(2.2, 2.9, t) * (1.0 - smooth(4.6, 5.6, t));
    let looks_down = smooth(5.4, 6.4, t);
    let sway = |f: f32, p: f32| (t * f + p).sin();
    m.turn(Joint::Hips, 5.0, 0.0, 0.8 * sway(1.1, 0.0));
    m.turn(Joint::Spine, -2.0, 1.5 * sway(0.7, 0.0), 0.0);
    m.turn(Joint::Chest, -3.0, 1.5 * sway(0.7, 0.4), 0.0);
    m.turn(Joint::Neck, 5.0 * looks_down - 16.0 * looks_up, 0.0, 0.0);
    m.turn(
        Joint::Head,
        3.0 + 11.0 * looks_down - 26.0 * looks_up,
        16.0 * looks_down * sway(0.55, 1.0),
        0.0,
    );
    for (side, p) in [(Side::Left, 0.0), (Side::Right, 2.3)] {
        // Heavy boots swing a little, each for itself.
        let k = 0.055 * sway(1.7, p) + 0.02 * sway(3.1, 2.0 * p);
        m.leg(
            side,
            v(0.11, -1.0, 0.20 + k),
            v(0.05, -1.0, -0.16 + 1.6 * k),
            8.0,
        );
        m.foot(side, 30.0);
        m.shoulder(side, 20.0);
        m.arm(side, v(0.58, 0.42, 0.40), v(-0.68, 0.84, -0.16));
        m.hand(side, v(-0.10, 0.98, -0.05), v(-0.25, -0.10, -0.95));
        m.fingers(side, 34.0);
    }
    m.pose()
}

fn limp(t: f32) -> PersonPose {
    let mut m = Mannequin::default();
    let sway = |f: f32, p: f32| (t * f + p).sin();
    m.turn(Joint::Spine, 8.0, 0.0, 3.0);
    m.turn(Joint::Chest, 10.0, 0.0, 3.0);
    m.turn(Joint::Neck, 24.0, 0.0, 4.0);
    m.turn(Joint::Head, 24.0, 8.0 + 3.0 * sway(1.2, 0.0), 10.0);
    for (side, p) in [(Side::Left, 0.0), (Side::Right, 1.9)] {
        let k = 0.06 * sway(1.5, p);
        m.leg(
            side,
            v(0.10, -1.0, 0.13 + k),
            v(0.10, -1.0, -0.10 + k),
            14.0,
        );
        m.foot(side, 42.0);
        m.shoulder(side, -10.0);
        m.arm(side, v(0.16, -1.0, 0.10 + k), v(0.04, -1.0, 0.28 + 1.5 * k));
        m.hand(side, v(-0.02, -1.0, 0.20), v(-0.30, 0.1, 1.0));
    }
    m.pose()
}

/// On the back; `wakes` with a hand going to the buckles.
fn on_the_back(wakes: bool) -> PersonPose {
    let mut m = Mannequin {
        root: v(0.0, -0.825, 0.0),
        ..Mannequin::default()
    };
    m.turn(Joint::Hips, -90.0, 0.0, 0.0);
    m.turn(Joint::Neck, if wakes { 12.0 } else { -2.0 }, 0.0, 0.0);
    m.turn(Joint::Head, if wakes { 16.0 } else { 0.0 }, 14.0, 6.0);
    m.leg(Side::Left, v(0.16, 0.03, 1.0), v(0.18, -0.06, 1.0), 0.0);
    m.foot(Side::Left, -62.0);
    if wakes {
        m.leg(Side::Right, v(0.20, 0.52, 0.80), v(0.10, -0.55, 0.80), 0.0);
        m.foot(Side::Right, -12.0);
    } else {
        m.leg(Side::Right, v(0.26, 0.03, 1.0), v(0.10, -0.06, 1.0), 0.0);
        m.foot(Side::Right, -58.0);
    }
    m.arm(Side::Left, v(0.94, -0.10, -0.10), v(0.62, -0.02, -0.70));
    m.hand(Side::Left, v(0.55, -0.05, -0.80), v(-0.5, 0.2, -0.4));
    if wakes {
        m.arm(Side::Right, v(0.62, 0.10, 0.70), v(-0.80, 0.52, -0.20));
        m.hand(Side::Right, v(-0.90, 0.10, -0.25), v(0.1, 0.4, -0.9));
    } else {
        m.arm(Side::Right, v(0.80, -0.10, 0.55), v(0.60, -0.04, 0.80));
        m.hand(Side::Right, v(0.55, -0.05, 0.80), v(-0.8, 0.2, 0.5));
    }
    m.pose()
}

/// The landing fall as it is taught: feet together, over calf, thigh and
/// shoulder, and up again.
fn landed(t: f32) -> PersonPose {
    let mut touch = Mannequin {
        root: v(0.0, -0.10, 0.0),
        ..Mannequin::default()
    };
    touch.turn(Joint::Hips, 10.0, 0.0, 0.0);
    touch.turn(Joint::Chest, 10.0, 0.0, 0.0);
    touch.turn(Joint::Head, 22.0, 0.0, 0.0);
    let mut fold = Mannequin {
        root: v(-0.10, -0.62, -0.12),
        ..Mannequin::default()
    };
    fold.turn(Joint::Hips, 12.0, 35.0, 48.0);
    fold.turn(Joint::Chest, 18.0, 0.0, 14.0);
    fold.turn(Joint::Head, 26.0, 0.0, 0.0);
    for (m, thigh, shin) in [
        (&mut touch, v(0.03, -1.0, 0.42), v(0.02, -1.0, -0.38)),
        (&mut fold, v(-0.10, -0.25, 1.0), v(-0.10, -0.95, -0.30)),
    ] {
        for side in SIDES {
            m.leg(side, thigh, shin, 2.0);
            m.shoulder(side, 10.0);
            // Elbows in, hands before the face.
            m.arm(side, v(0.30, 0.10, 0.95), v(-0.30, 0.94, 0.02));
            m.hand(side, v(-0.10, 0.98, 0.0), v(-0.2, -0.1, -0.95));
            m.fingers(side, 34.0);
        }
    }
    // It takes a moment to come round.
    let [lies, rises, kneels, stands] = LANDS_S;
    let steps = [
        (0.0, 0.10, touch.pose()),
        (0.10, 0.38, fold.pose()),
        (0.38, lies, on_the_back(false)),
        (1.2, 1.7, on_the_back(true)),
        (rises, kneels, Stance::Kneeling.pose()),
        (kneels, stands, Stance::Relaxed.pose()),
    ];
    let mut out = hanging(9.0);
    for (from_s, to_s, p) in steps {
        out = out.blend(&p, smooth(from_s, to_s, t));
    }
    out
}

/// Held up by the life preserver, legs treading water.
fn floating(t: f32) -> PersonPose {
    let mut m = Mannequin::default();
    let w = |f: f32, p: f32| (t * f + p).sin();
    m.turn(
        Joint::Hips,
        -16.0 + 3.0 * w(1.3, 0.0),
        0.0,
        3.0 * w(0.9, 0.5),
    );
    m.turn(Joint::Chest, 4.0, 0.0, 0.0);
    m.turn(Joint::Head, 10.0, 22.0 * w(0.5, 0.0), 0.0);
    for (side, p) in [(Side::Left, 0.0), (Side::Right, 3.1)] {
        let k = 0.35 * w(2.2, p);
        m.leg(
            side,
            v(0.20, -0.85, 0.50 + k),
            v(0.12, -1.0, -0.20 + k),
            10.0,
        );
        m.foot(side, 35.0);
        m.shoulder(side, 8.0);
        m.arm(
            side,
            v(0.80, -0.30, 0.42 + 0.3 * k),
            v(0.10 - 0.4 * k, 0.12, 0.95),
        );
        m.hand(side, v(0.0, -0.05, 1.0), v(-1.0, 0.1, 0.0));
        m.fingers(side, -10.0);
    }
    m.pose()
}

#[cfg(test)]
mod tests {
    use std::sync::OnceLock;

    use super::*;

    const WHAT: [JumperPose; 6] = [
        JumperPose::Seated,
        JumperPose::Hanging,
        JumperPose::Limp,
        JumperPose::Landed,
        JumperPose::Floating,
        JumperPose::Lying,
    ];

    fn figures() -> &'static Figures {
        static F: OnceLock<Figures> = OnceLock::new();
        F.get_or_init(|| {
            let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
            let all = Prepared::read(&data, QualityTier::Potato, None).expect("data/escape");
            Figures { pieces: all.pieces }
        })
    }

    /// Every vertex of the pilot, hips at the origin.
    fn posed(level: usize, p: &PersonPose) -> Vec<Vec3> {
        let mut out = Bodies::default();
        figures().add_pilot(&mut out, level, (Vec3::ZERO, Quat::IDENTITY), p, false);
        let f = |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        out.vertices
            .chunks(crate::people::STRIDE)
            .map(|v| Vec3::new(f(&v[0..]), f(&v[4..]), f(&v[8..])))
            .collect()
    }

    #[test]
    fn everything_is_there_within_its_budget() {
        for (k, most) in [
            (Piece::Pilot, [33_500, 7_800, 1_200]),
            (Piece::Seat, [26_000, 12_000, 700]),
            (Piece::Kit, [900, 340, 60]),
            (Piece::Raft, [2_200, 700, 130]),
            (Piece::Lobes, [900, 300, 60]),
        ] {
            for (mesh, most) in figures().pieces[k as usize].1.iter().zip(most) {
                let n = mesh.triangles();
                assert!(n > 20 && n <= most, "{k:?}: {n}");
            }
        }
        // One ejection on Potato, near the camera and far away.
        let sizes = |level: usize| -> usize {
            let all = figures().pieces.iter();
            all.map(|(_, m)| m[level].triangles()).sum()
        };
        assert!(sizes(level(Detail::Coarse, 23.0)) < 1_950);
        assert!(sizes(level(Detail::Coarse, 9.0)) < 21_000);
    }

    #[test]
    fn poses_are_smooth_in_time() {
        for what in WHAT {
            let mut before = pose(what, 0.0);
            for k in 1..1_200 {
                let now = pose(what, k as f32 / 120.0);
                for (j, (a, b)) in before.joints.iter().zip(now.joints).enumerate() {
                    let turned = a.angle_between(b);
                    assert!(turned < 0.22, "{what:?} joint {j} at {k}: {turned}");
                }
                assert!((now.root_offset_m - before.root_offset_m).length() < 0.04);
                before = now;
            }
        }
    }

    #[test]
    fn a_pilot_who_has_landed_stays_on_the_ground_and_stands_up() {
        for k in 0..50 {
            let t = k as f32 * 0.1;
            let p = pose(JumperPose::Landed, t);
            let hips = figures().hips_m(&p);
            let low = posed(0, &p).iter().map(|p| p.y).fold(9.0, f32::min) + hips;
            assert!((-0.05..0.03).contains(&low), "{low} m at {t} s");
        }
        for what in [JumperPose::Landed, JumperPose::Lying] {
            let at = posed(1, &pose(what, 5.0));
            let hips = figures().hips_m(&pose(what, 5.0));
            let top = at.iter().map(|p| p.y + hips).fold(0.0, f32::max);
            assert_eq!(top > 1.7, what == JumperPose::Landed, "{what:?}: {top}");
        }
    }

    #[test]
    fn hands_reach_the_handle_and_the_risers() {
        let (rest, _) = &figures().pieces[Piece::Pilot as usize];
        let hips = rest.at[Joint::Hips as usize];
        let hand = |p: &PersonPose, j: Joint| rest.solve(p).0[j as usize] - hips;
        let l = hand(&seated(0.0), Joint::FingersL);
        assert!(l.x.abs() < 0.12 && (0.2..0.5).contains(&l.z), "{l}");
        let up = hand(&hanging(9.0), Joint::HandL);
        assert!((0.10..0.36).contains(&up.x) && up.y > 0.62, "{up}");
    }

    #[test]
    fn a_pilot_who_flies_has_the_eyes_at_the_eye_point_and_hands_on_the_controls() {
        let (rest, _) = &figures().pieces[Piece::Pilot as usize];
        let mut a = Aboard::AHEAD;
        let hips = rest.at[Joint::Hips as usize];
        let up = rest.solve(&trunk(&a).pose()).1[Joint::Head as usize].moved(EYES_M) - hips;
        // Hips lie on a seat about 0.7 m below the eyes.
        assert!((0.62..0.80).contains(&up.y), "{up}");
        let mut before: Option<PersonPose> = None;
        for k in 0..240 {
            let t = k as f32 / 60.0;
            a.gaze = Vec2::new(1.1 * (t * 1.5).sin(), 0.4 * (t * 2.0).cos());
            (a.breath, a.time_s) = (0.5 + 0.5 * (t * 2.0).sin(), t);
            let pose = at_the_controls(&a, rest, hips + up);
            let at = rest.solve(&pose).0;
            for (j, want) in [Joint::HandL, Joint::HandR].into_iter().zip(WRISTS_M) {
                let off = at[j as usize].distance(hips + up + want);
                assert!(off < 0.02, "{j:?} {off} m off at {t} s");
            }
            if let Some(b) = before {
                for (x, y) in b.joints.iter().zip(pose.joints) {
                    assert!(x.angle_between(y) < 0.1);
                }
            }
            before = Some(pose);
        }
    }

    #[test]
    fn what_goes_to_the_head_finds_the_eyes() {
        let mut a = Aboard::AHEAD;
        a.eye = (
            v(1.0, 2.0, -3.0),
            Quat::from_rotation_y(0.7) * Quat::from_rotation_z(0.3),
        );
        let (_, to_head) = figures().add_aboard(&mut Bodies::default(), 1, &a);
        let eyes = to_head.transform_point3(a.eye.0);
        assert!(eyes.distance(EYES_M) < 1e-3, "{eyes}");
    }

    #[test]
    fn the_ball_round_a_pilot_who_flies_holds_all_of_it() {
        let mut a = Aboard::AHEAD;
        a.eye = (v(3.0, -2.0, 5.0), Quat::from_rotation_x(0.8));
        for gaze in [Vec2::ZERO, Vec2::new(1.2, 0.5), Vec2::new(-1.2, -0.5)] {
            (a.gaze, a.breath) = (gaze, 1.0);
            let (middle, radius_m) = a.reach();
            for level in 0..2 {
                let mut out = Bodies::default();
                figures().add_aboard(&mut out, level, &a);
                let f = |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                let far = (out.vertices.chunks(crate::people::STRIDE))
                    .map(|b| middle.distance(Vec3::new(f(b), f(&b[4..]), f(&b[8..]))))
                    .fold(0.0, f32::max);
                assert!(far < radius_m && far > 0.7 * radius_m, "{far}");
            }
        }
    }

    #[test]
    fn the_seat_carries_the_pilot() {
        let seat = &figures().pieces[Piece::Seat as usize].1[0];
        let top = seat
            .vertices
            .iter()
            .map(|v| v.position.y)
            .fold(0.0, f32::max);
        assert!((0.7..1.0).contains(&top), "{top}");
        // The thighs press into the cushion a little, but not through it.
        let under = |p: &Vec3| (0.05..0.25).contains(&p.z) && p.x.abs() < 0.12;
        let cushion = (seat.vertices.iter())
            .map(|v| v.position)
            // Belts lie on it, and its frame is below.
            .filter(|p| under(p) && (-0.16..-0.13).contains(&p.y))
            .map(|p| p.y)
            .fold(-9.0, f32::max);
        let body = posed(0, &seated(0.0));
        let low = (body.iter().filter(|p| under(p)))
            .map(|p| p.y)
            .fold(9.0, f32::min);
        assert!((0.0..0.05).contains(&(cushion - low)), "{cushion} {low}");
    }
}
