//! The people of the airbase.
//!
//! `data/people/` holds six people at three levels of detail in one set of
//! pictures (`tools/blender/people.py`). Every vertex follows one or two of
//! [`Joint::COUNT`] joints. They are blended as dual quaternions, so that an
//! elbow or a knee keeps its thickness when it bends.
//!
//! Vertices are moved here and streamed, instead of in the shader: that way
//! everybody goes to the GPU in one draw call, and their contact shadows in a
//! second one, whatever poses they have.
//!
//! Person space: `+X` the person's left, `+Y` up, `+Z` forward, metres, with
//! the ground at zero. A pose turns every joint in the axes of its parent; no
//! turn at all is the pose of the model, arms held away from the body.

use std::path::Path;

use glam::{Mat3, Mat4, Quat, Vec3, Vec4};
use sortie_assets::{AircraftAssetTier, PeopleModel, Person, PersonMesh, SkinnedVertex};
use sortie_gl::{
    AttribKind, BlendMode, Buffer, BufferKind, BufferUsage, CompressedFormat,
    CompressedTextureDesc, CullMode, DepthMode, Filter, Gl, GlError, IndexType, Program,
    ProgramDesc, Texture2d, TextureDesc, TextureFormat, Uniform, VertexArray, VertexAttribute,
    Wrap,
};

use crate::atmosphere::{AtmosphereUniforms, QualityTier};
use crate::livery::block_format;
use crate::near_lamps::NearLamps;
use crate::scene::Scene;
use crate::shaders;
use crate::sky::{SkyPalette, SkyView};
use crate::texcomp::compress_srgba_mips;

pub mod motion;
mod shadows;

pub(crate) use shadows::{ShadowLight, sun_patch};

/// Who somebody is and what they wear.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Look {
    /// Reflective vest, ear defenders and lit wands.
    Marshaller,
    /// Coveralls and a headset with its cable.
    CrewChief,
    /// Coveralls, cap, gloves and a tool pouch.
    Mechanic,
    /// Camouflage uniform, cap, gloves and a tool pouch.
    Technician,
    /// Rolled sleeves, padded shell with ear cups, leather gloves.
    Loader,
    /// Helmet, body armour and a slung rifle.
    Guard,
}

impl Look {
    /// Every look, in the order of the model file.
    pub const ALL: [Self; 6] = [
        Self::Marshaller,
        Self::CrewChief,
        Self::Mechanic,
        Self::Technician,
        Self::Loader,
        Self::Guard,
    ];

    /// Name in the model file.
    pub fn name(self) -> &'static str {
        match self {
            Self::Marshaller => "Marshaller",
            Self::CrewChief => "CrewChief",
            Self::Mechanic => "Mechanic",
            Self::Technician => "Technician",
            Self::Loader => "Loader",
            Self::Guard => "Guard",
        }
    }
}

macro_rules! joints {
    ($($(#[$doc:meta])* $name:ident < $parent:ident,)*) => {
        /// A joint of a person. Each turns everything that hangs on it.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum Joint { $($(#[$doc])* $name,)* }

        impl Joint {
            /// Every joint; parents come before what hangs on them.
            pub const ALL: &'static [Self] = &[$(Self::$name,)*];
            /// Number of joints.
            pub const COUNT: usize = Self::ALL.len();

            /// The joint this one hangs on. The hips hang on themselves.
            pub fn parent(self) -> Self {
                match self { $(Self::$name => Self::$parent,)* }
            }

            /// Name in the model file.
            pub fn name(self) -> &'static str {
                match self { $(Self::$name => stringify!($name),)* }
            }
        }
    };
}

joints! {
    /// The whole body, about the line between the hip joints.
    Hips < Hips,
    /// Small of the back.
    Spine < Hips,
    /// Rib cage.
    Chest < Spine,
    /// Foot of the neck.
    Neck < Chest,
    /// Head on the neck.
    Head < Neck,
    /// Left collar bone and shoulder blade.
    ShoulderL < Chest,
    /// Left upper arm.
    UpperArmL < ShoulderL,
    /// Left forearm, at the elbow.
    ForearmL < UpperArmL,
    /// Left hand with its thumb, at the wrist.
    HandL < ForearmL,
    /// The four fingers of the left hand.
    FingersL < HandL,
    /// Right collar bone and shoulder blade.
    ShoulderR < Chest,
    /// Right upper arm.
    UpperArmR < ShoulderR,
    /// Right forearm, at the elbow.
    ForearmR < UpperArmR,
    /// Right hand with its thumb, at the wrist.
    HandR < ForearmR,
    /// The four fingers of the right hand.
    FingersR < HandR,
    /// Left thigh.
    ThighL < Hips,
    /// Left shin, at the knee.
    ShinL < ThighL,
    /// Left foot.
    FootL < ShinL,
    /// Right thigh.
    ThighR < Hips,
    /// Right shin, at the knee.
    ShinR < ThighR,
    /// Right foot.
    FootR < ShinR,
}

/// How somebody holds themselves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PersonPose {
    /// The hips away from where they are when standing, in metres of a
    /// person whose hip joints are [`HIP_HEIGHT_M`] high. Others move in
    /// proportion.
    pub root_offset_m: Vec3,
    /// Turn of each joint in the axes of its parent, by [`Joint`].
    pub joints: [Quat; Joint::COUNT],
}

/// Height of the hip joints that [`PersonPose::root_offset_m`] is meant for.
pub const HIP_HEIGHT_M: f32 = 1.0;

impl Default for PersonPose {
    fn default() -> Self {
        Self {
            root_offset_m: Vec3::ZERO,
            joints: [Quat::IDENTITY; Joint::COUNT],
        }
    }
}

impl PersonPose {
    /// The pose `t` of the way to `other`.
    pub fn blend(&self, other: &Self, t: f32) -> Self {
        let mut out = *self;
        out.root_offset_m = self.root_offset_m.lerp(other.root_offset_m, t);
        for (a, b) in out.joints.iter_mut().zip(other.joints) {
            *a = a.slerp(b, t);
        }
        out
    }
}

/// Ready-made poses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stance {
    /// Weight on one leg, arms hanging.
    Relaxed,
    /// Upright, heels together, hands at the seams.
    Attention,
    /// Feet apart, hands on the hips.
    HandsOnHips,
    /// On the right knee, hands on the work in front.
    Kneeling,
    /// Both arms up, for wands.
    ArmsRaised,
}

impl Stance {
    /// Every ready-made pose.
    pub const ALL: [Self; 5] = [
        Self::Relaxed,
        Self::Attention,
        Self::HandsOnHips,
        Self::Kneeling,
        Self::ArmsRaised,
    ];

    /// Short name for files and labels.
    pub fn name(self) -> &'static str {
        match self {
            Self::Relaxed => "relaxed",
            Self::Attention => "attention",
            Self::HandsOnHips => "hands-on-hips",
            Self::Kneeling => "kneeling",
            Self::ArmsRaised => "arms-raised",
        }
    }

    /// True if both soles are on the ground.
    pub fn standing(self) -> bool {
        self != Self::Kneeling
    }

    /// The pose itself.
    pub fn pose(self) -> PersonPose {
        let mut m = Mannequin::default();
        let v = Vec3::new;
        match self {
            Self::Relaxed => {
                m.root = v(-0.022, -0.002, 0.0);
                m.turn(Joint::Hips, 0.0, 3.0, 2.2);
                m.turn(Joint::Spine, 1.5, 0.0, -1.5);
                m.turn(Joint::Chest, 1.5, -1.5, -1.6);
                m.turn(Joint::Neck, 2.0, 0.0, 0.0);
                m.turn(Joint::Head, 0.0, 6.0, 1.0);
                m.leg(
                    Side::Left,
                    v(0.135, -1.0, 0.105),
                    v(0.105, -1.0, -0.075),
                    9.0,
                );
                m.leg(
                    Side::Right,
                    v(0.055, -1.0, 0.170),
                    v(0.040, -1.0, -0.210),
                    7.0,
                );
                for (side, upper, fore) in [
                    (Side::Left, v(0.15, -1.0, -0.02), v(0.04, -1.0, 0.27)),
                    (Side::Right, v(0.17, -1.0, -0.05), v(0.05, -1.0, 0.20)),
                ] {
                    m.shoulder(side, -8.0);
                    m.arm(side, upper, fore);
                    m.hand(side, v(-0.02, -1.0, 0.22), v(-0.35, 0.2, 1.0));
                }
            }
            Self::Attention => {
                m.root = v(0.0, 0.009, 0.0);
                m.turn(Joint::Chest, -2.0, 0.0, 0.0);
                m.leg(
                    Side::Left,
                    v(-0.004, -1.0, 0.03),
                    v(-0.012, -1.0, -0.055),
                    18.0,
                );
                m.leg(
                    Side::Right,
                    v(-0.004, -1.0, 0.03),
                    v(-0.012, -1.0, -0.055),
                    18.0,
                );
                for side in [Side::Left, Side::Right] {
                    m.shoulder(side, -8.0);
                    m.arm(side, v(0.13, -1.0, -0.06), v(0.03, -1.0, 0.09));
                    m.hand(side, v(-0.02, -1.0, 0.05), v(-0.12, 0.0, 1.0));
                    m.fingers(side, -14.0);
                }
            }
            Self::HandsOnHips => {
                m.root = v(0.0, 0.0055, 0.0);
                m.turn(Joint::Chest, -1.0, 0.0, 0.0);
                m.leg(
                    Side::Left,
                    v(0.115, -1.0, 0.04),
                    v(0.105, -1.0, -0.06),
                    12.0,
                );
                m.leg(
                    Side::Right,
                    v(0.115, -1.0, 0.04),
                    v(0.105, -1.0, -0.06),
                    12.0,
                );
                for side in [Side::Left, Side::Right] {
                    m.shoulder(side, -4.0);
                    m.arm(side, v(0.70, -0.86, -0.42), v(-0.58, -0.62, 0.45));
                    m.hand(side, v(-0.44, -0.50, 0.74), v(-0.15, 0.85, 0.50));
                }
            }
            Self::Kneeling => {
                m.root = v(0.0, -0.457, 0.0);
                m.turn(Joint::Hips, 6.0, 0.0, 0.0);
                m.turn(Joint::Spine, 9.0, 0.0, 0.0);
                m.turn(Joint::Chest, 9.0, 0.0, 0.0);
                m.turn(Joint::Neck, 6.0, 0.0, 0.0);
                m.turn(Joint::Head, 4.0, 0.0, 0.0);
                m.leg(Side::Left, v(0.16, 0.05, 1.0), v(0.03, -1.0, -0.02), 6.0);
                m.leg(Side::Right, v(0.10, -1.0, -0.36), v(0.02, -0.06, -1.0), 0.0);
                // The instep lies on the ground.
                m.foot(Side::Right, 145.0);
                // One hand rests on the knee, the other is at the work.
                m.shoulder(Side::Left, -5.0);
                m.arm(Side::Left, v(0.20, -0.92, 0.36), v(-0.10, -0.40, 0.92));
                m.hand(Side::Left, v(-0.12, -0.42, 0.90), v(-0.95, 0.10, 0.10));
                m.shoulder(Side::Right, -5.0);
                m.arm(Side::Right, v(0.14, -0.90, 0.40), v(-0.24, -0.15, 1.0));
                m.hand(Side::Right, v(-0.24, -0.16, 1.0), v(-0.92, 0.40, 0.0));
            }
            Self::ArmsRaised => {
                m.root = v(0.0, 0.0075, 0.0);
                m.turn(Joint::Chest, -3.0, 0.0, 0.0);
                m.leg(
                    Side::Left,
                    v(0.085, -1.0, 0.04),
                    v(0.075, -1.0, -0.06),
                    10.0,
                );
                m.leg(
                    Side::Right,
                    v(0.085, -1.0, 0.04),
                    v(0.075, -1.0, -0.06),
                    10.0,
                );
                for side in [Side::Left, Side::Right] {
                    m.shoulder(side, 16.0);
                    m.arm(side, v(0.88, 0.12, 0.34), v(0.12, 0.90, 0.42));
                    // Fists forward and thumbs up, so that wands point at the sky.
                    m.hand(side, v(0.03, 0.52, 0.85), v(-0.06, 0.85, -0.52));
                }
            }
        }
        m.pose()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
}

impl Side {
    fn pick(self, left: Joint, right: Joint) -> Joint {
        match self {
            Self::Left => left,
            Self::Right => right,
        }
    }

    /// `v` is written for the left side.
    fn mirror(self, v: Vec3) -> Vec3 {
        match self {
            Self::Left => v,
            Self::Right => Vec3::new(-v.x, v.y, v.z),
        }
    }

    /// A turn about an axis that lies in the body's middle plane.
    fn sign(self) -> f32 {
        match self {
            Self::Left => 1.0,
            Self::Right => -1.0,
        }
    }
}

/// Left limbs in the model's own pose, from the base mesh's skeleton.
const UPPER_ARM_DIR: Vec3 = Vec3::new(0.635, -0.772, -0.009);
const FOREARM_DIR: Vec3 = Vec3::new(0.460, -0.500, 0.733);
const HAND_DIR: Vec3 = Vec3::new(0.360, -0.627, 0.690);
/// From the little finger's knuckle to the index finger's.
const THUMB_DIR: Vec3 = Vec3::new(-0.390, 0.420, 0.810);
const THIGH_DIR: Vec3 = Vec3::new(0.114, -0.992, 0.047);
const SHIN_DIR: Vec3 = Vec3::new(0.163, -0.983, -0.086);

/// Builds a pose from directions of limbs and turns of the trunk.
#[derive(Debug, Default)]
pub(crate) struct Mannequin {
    pub(crate) root: Vec3,
    /// Turn of a joint in person space, where one is set.
    pub(crate) turns: [Option<Quat>; Joint::COUNT],
}

impl Mannequin {
    fn world(&self, joint: Joint) -> Quat {
        match self.turns[joint as usize] {
            Some(q) => q,
            None if joint.parent() == joint => Quat::IDENTITY,
            None => self.world(joint.parent()),
        }
    }

    fn set(&mut self, joint: Joint, q: Quat) {
        self.turns[joint as usize] = Some(q);
    }

    /// Turns a joint of the trunk, degrees: bow forward, turn left, lean right.
    pub(crate) fn turn(&mut self, joint: Joint, bow: f32, left: f32, lean: f32) {
        let q = Quat::from_rotation_y(left.to_radians())
            * Quat::from_rotation_x(bow.to_radians())
            * Quat::from_rotation_z(lean.to_radians());
        let parent = if joint.parent() == joint {
            Quat::IDENTITY
        } else {
            self.world(joint.parent())
        };
        self.set(joint, parent * q);
    }

    pub(crate) fn shoulder(&mut self, side: Side, up_deg: f32) {
        let j = side.pick(Joint::ShoulderL, Joint::ShoulderR);
        let q = Quat::from_rotation_z(side.sign() * up_deg.to_radians());
        self.set(j, self.world(Joint::Chest) * q);
    }

    /// Points an arm along two directions given for the left side.
    pub(crate) fn arm(&mut self, side: Side, upper: Vec3, fore: Vec3) {
        let up = Quat::from_rotation_arc(
            side.mirror(UPPER_ARM_DIR).normalize(),
            side.mirror(upper).normalize(),
        );
        self.set(side.pick(Joint::UpperArmL, Joint::UpperArmR), up);
        let now = up * side.mirror(FOREARM_DIR).normalize();
        let turn = Quat::from_rotation_arc(now, side.mirror(fore).normalize()) * up;
        self.set(side.pick(Joint::ForearmL, Joint::ForearmR), turn);
    }

    /// Points a hand along `dir` with its thumb side towards `thumb`, after
    /// [`Mannequin::arm`].
    pub(crate) fn hand(&mut self, side: Side, dir: Vec3, thumb: Vec3) {
        let frame = |along: Vec3, thumb: Vec3| {
            let y = side.mirror(along).normalize();
            let x = y.cross(side.mirror(thumb)).normalize();
            Quat::from_mat3(&Mat3::from_cols(x, y, x.cross(y)))
        };
        let hand = frame(dir, thumb) * frame(HAND_DIR, THUMB_DIR).inverse();
        self.set(side.pick(Joint::HandL, Joint::HandR), hand);
        // Half of the roll is in the forearm, as the two bones there cross.
        let j = side.pick(Joint::ForearmL, Joint::ForearmR);
        let fore = self.world(j);
        let axis = fore * side.mirror(FOREARM_DIR).normalize();
        let bend = hand * fore.inverse();
        let mut roll = 2.0 * bend.xyz().dot(axis).atan2(bend.w);
        if roll.abs() > std::f32::consts::PI {
            roll -= roll.signum() * std::f32::consts::TAU;
        }
        self.set(j, Quat::from_axis_angle(axis, 0.5 * roll) * fore);
    }

    /// Closes the fingers further, degrees.
    pub(crate) fn fingers(&mut self, side: Side, close: f32) {
        let hand = self.world(side.pick(Joint::HandL, Joint::HandR));
        let axis = side.mirror(KNUCKLES).normalize();
        let q = Quat::from_axis_angle(axis, side.sign() * close.to_radians());
        self.set(side.pick(Joint::FingersL, Joint::FingersR), hand * q);
    }

    /// Points a leg along two directions given for the left side, with the
    /// sole flat on the ground and the toes `out` degrees outwards.
    pub(crate) fn leg(&mut self, side: Side, thigh: Vec3, shin: Vec3, out: f32) {
        let yaw = Quat::from_rotation_y(side.sign() * (out - TOES_OUT_DEG).to_radians());
        let up = yaw * side.mirror(THIGH_DIR).normalize();
        let up = Quat::from_rotation_arc(up, side.mirror(thigh).normalize()) * yaw;
        self.set(side.pick(Joint::ThighL, Joint::ThighR), up);
        let now = up * side.mirror(SHIN_DIR).normalize();
        let low = Quat::from_rotation_arc(now, side.mirror(shin).normalize()) * up;
        self.set(side.pick(Joint::ShinL, Joint::ShinR), low);
        self.set(side.pick(Joint::FootL, Joint::FootR), yaw);
    }

    /// Tips the toes of a foot down, degrees; over 90 they point back.
    pub(crate) fn foot(&mut self, side: Side, tip: f32) {
        self.set(
            side.pick(Joint::FootL, Joint::FootR),
            Quat::from_rotation_x(tip.to_radians()),
        );
    }

    pub(crate) fn pose(&self) -> PersonPose {
        let mut out = PersonPose {
            root_offset_m: self.root,
            ..PersonPose::default()
        };
        for &j in Joint::ALL {
            out.joints[j as usize] = if j.parent() == j {
                self.world(j)
            } else {
                (self.world(j.parent()).inverse() * self.world(j)).normalize()
            };
        }
        out
    }
}

/// Line through the left knuckles, about which the fingers close.
const KNUCKLES: Vec3 = Vec3::new(0.37, -0.42, -0.83);
/// How far the toes of the model point outwards.
const TOES_OUT_DEG: f32 = 5.0;

/// Somebody in the world.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PersonInstance {
    /// Who it is.
    pub look: Look,
    /// The ground under them relative to the camera, metres.
    pub position_rel_m: Vec3,
    /// Where they face: 0 is `-Z` (north), clockwise seen from above.
    pub heading_rad: f32,
    /// How they hold themselves.
    pub pose: PersonPose,
}

impl PersonInstance {
    /// Person space to camera-relative space.
    fn facing(&self) -> Quat {
        Quat::from_rotation_y(std::f32::consts::PI - self.heading_rad)
    }
}

/// A turn and a move as a dual quaternion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rigid {
    turn: Vec4,
    shift: Vec4,
}

impl Rigid {
    pub(crate) fn new(turn: Quat, shift: Vec3) -> Self {
        let half = Quat::from_xyzw(shift.x, shift.y, shift.z, 0.0) * turn;
        Self {
            turn: turn.into(),
            shift: Vec4::from(half) * 0.5,
        }
    }

    /// `k` of this one and the rest of `other`.
    fn blend(self, other: Self, k: f32) -> Self {
        let j = if self.turn.dot(other.turn) < 0.0 {
            k - 1.0
        } else {
            1.0 - k
        };
        let turn = self.turn * k + other.turn * j;
        let shift = self.shift * k + other.shift * j;
        let n = turn.length_recip();
        Self {
            turn: turn * n,
            shift: shift * n,
        }
    }

    fn turned(self, v: Vec3) -> Vec3 {
        let q = self.turn.truncate();
        v + 2.0 * q.cross(q.cross(v) + v * self.turn.w)
    }

    pub(crate) fn moved(self, p: Vec3) -> Vec3 {
        let (q, d) = (self.turn.truncate(), self.shift.truncate());
        let shift = 2.0 * (d * self.turn.w - q * self.shift.w + q.cross(d));
        self.turned(p) + shift
    }
}

/// Joints of one person in the model's own pose.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Skeleton {
    pub(crate) at: [Vec3; Joint::COUNT],
}

impl Skeleton {
    pub(crate) fn of(person: &Person) -> Option<Self> {
        let mut at = [Vec3::ZERO; Joint::COUNT];
        if person.joints.len() != Joint::COUNT {
            return None;
        }
        for (&j, (name, p)) in Joint::ALL.iter().zip(&person.joints) {
            if name != j.name() {
                return None;
            }
            at[j as usize] = *p;
        }
        Some(Self { at })
    }

    /// Where `pose` puts every joint, and how each one moves what hangs on it.
    pub(crate) fn solve(&self, pose: &PersonPose) -> ([Vec3; Joint::COUNT], [Rigid; Joint::COUNT]) {
        let hips = self.at[Joint::Hips as usize];
        let mut at = [Vec3::ZERO; Joint::COUNT];
        let mut turn = [Quat::IDENTITY; Joint::COUNT];
        let mut out = [Rigid::new(Quat::IDENTITY, Vec3::ZERO); Joint::COUNT];
        for &j in Joint::ALL {
            let (i, p) = (j as usize, j.parent() as usize);
            if i == p {
                turn[i] = pose.joints[i];
                at[i] = hips + pose.root_offset_m * (hips.y / HIP_HEIGHT_M);
            } else {
                turn[i] = (turn[p] * pose.joints[i]).normalize();
                at[i] = at[p] + turn[p] * (self.at[i] - self.at[p]);
            }
            out[i] = Rigid::new(turn[i], at[i] - turn[i] * self.at[i]);
        }
        (at, out)
    }
}

/// Bytes of a streamed vertex: position, packed normal and Potato's lamplight,
/// texture place.
pub(crate) const STRIDE: usize = 20;

/// How `bones` move `v`.
fn moved(v: &SkinnedVertex, bones: &[Rigid; Joint::COUNT]) -> Rigid {
    let a = bones[usize::from(v.joints[0]) % Joint::COUNT];
    if v.weight > 0.999 {
        a
    } else {
        a.blend(bones[usize::from(v.joints[1]) % Joint::COUNT], v.weight)
    }
}

/// Adds the vertices of `mesh` in the pose of `bones` to `out`, moved into
/// camera-relative space by `place`. `lamps` light them here on Potato.
pub(crate) fn skin(
    mesh: &PersonMesh,
    bones: &[Rigid; Joint::COUNT],
    place: Rigid,
    lamps: &NearLamps,
    out: &mut Vec<u8>,
) {
    out.reserve(mesh.vertices.len() * STRIDE);
    for v in &mesh.vertices {
        let m = moved(v, bones);
        let p = place.moved(m.moved(v.position));
        let n = place.turned(m.turned(v.normal));
        let lit = if lamps.dark() {
            0.0
        } else {
            lamps.light(p, n).max_element().min(1.0)
        };
        let n = n * 127.0;
        let uv = v.uv.map(|c| (c.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16);
        let mut b = [0_u8; STRIDE];
        b[0..4].copy_from_slice(&p.x.to_le_bytes());
        b[4..8].copy_from_slice(&p.y.to_le_bytes());
        b[8..12].copy_from_slice(&p.z.to_le_bytes());
        b[12] = (n.x as i8).to_le_bytes()[0];
        b[13] = (n.y as i8).to_le_bytes()[0];
        b[14] = (n.z as i8).to_le_bytes()[0];
        b[15] = (lit * 127.0) as u8;
        b[16..18].copy_from_slice(&uv[0].to_le_bytes());
        b[18..20].copy_from_slice(&uv[1].to_le_bytes());
        out.extend_from_slice(&b);
    }
}

/// Distance by which ground crew fade out, matching the airbase close-detail fade.
pub fn fade_end_m(tier: QualityTier) -> f32 {
    match tier {
        QualityTier::Potato => 90.0,
        QualityTier::Medium => 140.0,
        QualityTier::High => 200.0,
    }
}

/// Most triangles of all people together.
pub fn triangle_budget(tier: QualityTier) -> usize {
    match tier {
        QualityTier::Potato => 3_000,
        QualityTier::Medium => 20_000,
        QualityTier::High => 50_000,
    }
}

/// Nearest first, the finest level allowed at each distance, metres.
fn wanted_level(tier: QualityTier, distance_m: f32) -> usize {
    match tier {
        QualityTier::Potato => 2,
        QualityTier::Medium if distance_m < 32.0 => 1,
        QualityTier::High if distance_m < 11.0 => 0,
        QualityTier::High if distance_m < 48.0 => 1,
        QualityTier::Medium | QualityTier::High => 2,
    }
}

/// A level for each of `distances_m`, which must rise. `sizes` are the most
/// triangles of a person at each level. Whoever would break the budget gets a
/// coarser level; nobody is left out.
fn choose_levels(tier: QualityTier, distances_m: &[f32], sizes: [usize; 3]) -> Vec<usize> {
    let mut left = triangle_budget(tier).saturating_sub(distances_m.len() * sizes[2]);
    distances_m
        .iter()
        .map(|&d| {
            let level = (wanted_level(tier, d)..2)
                .find(|&k| sizes[k].saturating_sub(sizes[2]) <= left)
                .unwrap_or(2);
            left -= sizes[level].saturating_sub(sizes[2]).min(left);
            level
        })
        .collect()
}

#[derive(Debug)]
pub(crate) struct PeopleProgram {
    pub(crate) program: Program,
    pub(crate) atmo: AtmosphereUniforms,
    u_view_proj: Uniform,
    u_color_tex: Uniform,
    u_detail_tex: Uniform,
    u_fade_end_m: Uniform,
}

impl PeopleProgram {
    pub(crate) fn new(gl: &Gl, potato: bool) -> Result<Self, GlError> {
        Self::with(gl, if potato { "#define POTATO 1\n" } else { "" })
    }

    /// The variant that `define` names.
    pub(crate) fn with(gl: &Gl, define: &str) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label: "people",
            vertex: &format!("{define}{}", shaders::PEOPLE_VERT),
            fragment: &format!("{define}{}", shaders::PEOPLE_FRAG),
            attributes: &[(0, "a_position"), (1, "a_normal"), (2, "a_uv")],
            fragment_output: "frag_color",
        })?;
        Ok(Self {
            atmo: AtmosphereUniforms::new(&program),
            u_view_proj: program.uniform("u_view_proj"),
            u_color_tex: program.uniform("u_color_tex"),
            u_detail_tex: program.uniform("u_detail_tex"),
            u_fade_end_m: program.uniform("u_fade_end_m"),
            program,
        })
    }

    /// Everything that is the same for all that is drawn next.
    pub(crate) fn begin(
        &self,
        view: &SkyView,
        palette: &SkyPalette,
        view_proj: Mat4,
        end_m: f32,
        pictures: &Pictures,
    ) -> Result<(), GlError> {
        self.program.bind();
        self.program
            .set_mat4(&self.u_view_proj, &view_proj.to_cols_array());
        self.atmo.apply(&self.program, view, palette, [0.0; 3]);
        self.program.set_f32(&self.u_fade_end_m, end_m);
        pictures.color.bind(0)?;
        self.program.set_i32(&self.u_color_tex, 0);
        if let Some(detail) = &pictures.detail {
            detail.bind(1)?;
            self.program.set_i32(&self.u_detail_tex, 1);
        }
        Ok(())
    }
}

/// The colour picture of a model file, ready for the GPU.
#[derive(Debug)]
pub(crate) enum ColorData {
    /// Compressed, with every smaller size.
    Blocks(CompressedFormat, Vec<Vec<u8>>),
    /// As it was read.
    Plain,
}

impl ColorData {
    /// Compresses the picture if the GPU knows a `format`. Takes a while, and
    /// needs no GL.
    pub(crate) fn of(model: &PeopleModel, format: Option<CompressedFormat>) -> Self {
        let c = &model.color;
        format.map_or(Self::Plain, |f| {
            Self::Blocks(f, compress_srgba_mips(&c.rgba, c.width, c.height, f))
        })
    }
}

/// The two pictures that everybody in a model file shares.
#[derive(Debug)]
pub(crate) struct Pictures {
    color: Texture2d,
    /// Potato has none.
    detail: Option<Texture2d>,
}

impl Pictures {
    pub(crate) fn upload(
        gl: &Gl,
        model: &PeopleModel,
        color: &ColorData,
        tier: QualityTier,
    ) -> Result<Self, GlError> {
        let anisotropy = if tier == QualityTier::Potato {
            1.0
        } else {
            4.0
        };
        let plain = |image: &sortie_assets::DecodedImage, format| {
            gl.create_texture_2d(&TextureDesc {
                width: image.width,
                height: image.height,
                format,
                filter: Filter::Trilinear,
                wrap: Wrap::Clamp,
                anisotropy,
                data: Some(&image.rgba),
            })
        };
        let color = match color {
            ColorData::Blocks(format, levels) => {
                gl.create_compressed_texture_2d(&CompressedTextureDesc {
                    width: model.color.width,
                    height: model.color.height,
                    format: *format,
                    levels,
                    wrap: Wrap::Clamp,
                    anisotropy,
                })?
            }
            ColorData::Plain => plain(&model.color, TextureFormat::Srgba8)?,
        };
        let detail = match &model.detail {
            Some(image) => Some(plain(image, TextureFormat::Rgba8)?),
            None => None,
        };
        Ok(Self { color, detail })
    }

    /// One grey dot, until the real ones are there.
    pub(crate) fn blank(gl: &Gl, tier: QualityTier) -> Result<Self, GlError> {
        let dot = |format| {
            gl.create_texture_2d(&TextureDesc {
                width: 1,
                height: 1,
                format,
                filter: Filter::Trilinear,
                wrap: Wrap::Clamp,
                anisotropy: 1.0,
                data: Some(&[128, 128, 128, 255]),
            })
        };
        Ok(Self {
            color: dot(TextureFormat::Srgba8)?,
            detail: match tier {
                QualityTier::Potato => None,
                QualityTier::Medium | QualityTier::High => Some(dot(TextureFormat::Rgba8)?),
            },
        })
    }
}

/// Which pictures a tier gets.
pub(crate) fn asset_tier(tier: QualityTier) -> AircraftAssetTier {
    match tier {
        QualityTier::Potato => AircraftAssetTier::Potato,
        QualityTier::Medium | QualityTier::High => AircraftAssetTier::High,
    }
}

/// Where the parts of a streamed vertex of a person are.
pub(crate) const BODY_ATTRIBUTES: [VertexAttribute; 3] = [
    attr(0, 3, AttribKind::F32, 0),
    attr(1, 4, AttribKind::I8Norm, 12),
    attr(2, 2, AttribKind::U16, 16),
];

pub(crate) const fn attr(
    location: u32,
    components: u8,
    kind: AttribKind,
    offset: usize,
) -> VertexAttribute {
    VertexAttribute {
        location,
        components,
        kind,
        offset,
    }
}

/// A streamed mesh.
#[derive(Debug)]
pub(crate) struct Stream {
    pub(crate) vao: VertexArray,
    pub(crate) vbo: Buffer,
    ibo: Buffer,
}

impl Stream {
    pub(crate) fn new(
        gl: &Gl,
        stride: usize,
        attributes: &[VertexAttribute],
    ) -> Result<Self, GlError> {
        let vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Stream)?;
        let ibo = gl.create_buffer(BufferKind::Index, BufferUsage::Stream)?;
        let vao = gl.create_vertex_array(&vbo, Some((&ibo, IndexType::U32)), stride, attributes)?;
        Ok(Self { vao, vbo, ibo })
    }

    pub(crate) fn draw(&mut self, gl: &Gl, vertices: &[u8], indices: &[u8]) -> Result<(), GlError> {
        self.upload(vertices, indices)?;
        gl.draw_indexed_triangles(&self.vao, 0, indices.len() / 4)
    }

    pub(crate) fn upload(&mut self, vertices: &[u8], indices: &[u8]) -> Result<(), GlError> {
        self.vbo.upload(vertices)?;
        self.ibo.upload(indices)
    }
}

/// Everybody's shapes and pictures, ready to draw.
#[derive(Debug)]
pub(crate) struct PeoplePass {
    tier: QualityTier,
    people: Vec<(Skeleton, [PersonMesh; 3])>,
    sizes: [usize; 3],
    pictures: Pictures,
    program: PeopleProgram,
    shade: Program,
    shade_u_view_proj: Uniform,
    shade_u_fade_end_m: Uniform,
    bodies: Stream,
    blobs: Stream,
    shadows: Option<shadows::PeopleShadows>,
    vertices: Vec<u8>,
    indices: Vec<u8>,
}

impl PeoplePass {
    /// Reads `<data>/people` and uploads it.
    pub(crate) fn load(gl: &Gl, data: &Path, tier: QualityTier) -> Result<Self, PeopleError> {
        let model = PeopleModel::load(&data.join("people"), asset_tier(tier))?;
        let people = Look::ALL
            .iter()
            .map(|look| {
                let p = model.people.iter().find(|p| p.name == look.name());
                let p = p.ok_or(PeopleError::Missing(look.name()))?;
                let s = Skeleton::of(p).ok_or(PeopleError::Missing("joint"))?;
                Ok((s, p.levels.clone()))
            })
            .collect::<Result<Vec<_>, PeopleError>>()?;
        let mut sizes = [0; 3];
        for (_, levels) in &people {
            for (most, m) in sizes.iter_mut().zip(levels) {
                *most = m.triangles().max(*most);
            }
        }
        let color = ColorData::of(&model, block_format(gl, tier));
        let pictures = Pictures::upload(gl, &model, &color, tier)?;
        let shade = gl.create_program(&ProgramDesc {
            label: "people-shade",
            vertex: shaders::PEOPLE_SHADE_VERT,
            fragment: shaders::PEOPLE_SHADE_FRAG,
            attributes: &[(0, "a_position"), (1, "a_place")],
            fragment_output: "frag_color",
        })?;
        Ok(Self {
            tier,
            people,
            sizes,
            pictures,
            program: PeopleProgram::new(gl, tier == QualityTier::Potato)?,
            shade_u_view_proj: shade.uniform("u_view_proj"),
            shade_u_fade_end_m: shade.uniform("u_fade_end_m"),
            shade,
            bodies: Stream::new(gl, STRIDE, &BODY_ATTRIBUTES)?,
            blobs: Stream::new(
                gl,
                24,
                &[
                    attr(0, 3, AttribKind::F32, 0),
                    attr(1, 3, AttribKind::F32, 12),
                ],
            )?,
            shadows: shadows::PeopleShadows::new(gl, tier)?,
            vertices: Vec::new(),
            indices: Vec::new(),
        })
    }

    pub(crate) fn tier(&self) -> QualityTier {
        self.tier
    }

    /// Draws everybody in `scene` that can be seen, all at `forced_level` if
    /// one is given, and their shadows into the picture of `size` pixels.
    pub(crate) fn draw(
        &mut self,
        gl: &Gl,
        scene: &Scene,
        view_proj: Mat4,
        size: (u32, u32),
        forced_level: Option<usize>,
        light: &ShadowLight<'_>,
    ) -> Result<(), GlError> {
        if let Some(shadows) = &mut self.shadows {
            let people = &self.people;
            shadows.draw(gl, scene, view_proj, size, light, |who| {
                let (skeleton, meshes) = people.get(who.look as usize)?;
                Some((&meshes[2], skeleton.solve(&who.pose).1))
            })?;
        }
        let end_m = fade_end_m(self.tier);
        let mut seen: Vec<(f32, &PersonInstance)> = scene
            .people
            .iter()
            .map(|p| (p.position_rel_m.length(), p))
            .filter(|(d, p)| *d < end_m && in_view(view_proj, p.position_rel_m + Vec3::Y * 0.95))
            .collect();
        if seen.is_empty() {
            return Ok(());
        }
        seen.sort_by(|a, b| a.0.total_cmp(&b.0));
        let distances: Vec<f32> = seen.iter().map(|(d, _)| *d).collect();
        let levels = choose_levels(self.tier, &distances, self.sizes);

        self.vertices.clear();
        self.indices.clear();
        let mut blobs = Blobs::default();
        let mut first = 0_u32;
        let potato = self.tier == QualityTier::Potato;
        // Everybody's part of the indices, and the lamps near them.
        let mut lit: Vec<(usize, NearLamps)> = Vec::new();
        for ((_, who), level) in seen.iter().zip(levels) {
            let Some((skeleton, meshes)) = self.people.get(who.look as usize) else {
                continue;
            };
            let mesh = &meshes[forced_level.unwrap_or(level).min(2)];
            let (at, bones) = skeleton.solve(&who.pose);
            let place = Rigid::new(who.facing(), who.position_rel_m);
            let near = (light.lamps).near(who.position_rel_m + Vec3::Y * 1.1, &[]);
            let baked = if potato { near } else { NearLamps::default() };
            skin(mesh, &bones, place, &baked, &mut self.vertices);
            lit.push((mesh.indices.len(), near));
            for i in &mesh.indices {
                let i = first + u32::from(*i);
                self.indices.extend_from_slice(&i.to_le_bytes());
            }
            first += mesh.vertices.len() as u32;
            blobs.add(&at, who);
        }

        gl.set_depth(DepthMode::TestAndWrite);
        gl.set_blend(BlendMode::Opaque);
        // Collars and hems are open below, so both sides show.
        gl.set_cull(CullMode::None);
        let p = &self.program;
        let (view, palette) = (&scene.view, &scene.palette);
        p.begin(view, palette, view_proj, end_m, &self.pictures)?;
        if potato || lit.iter().all(|(_, near)| near.dark()) {
            p.atmo
                .light_object(&p.program, &scene.palette, &NearLamps::default(), true);
            self.bodies.draw(gl, &self.vertices, &self.indices)?;
        } else {
            self.bodies.upload(&self.vertices, &self.indices)?;
            let mut from = 0;
            for (count, near) in &lit {
                p.atmo.light_object(&p.program, &scene.palette, near, true);
                gl.draw_indexed_triangles(&self.bodies.vao, from, *count)?;
                from += count;
            }
        }

        gl.set_depth(DepthMode::TestOnly);
        gl.set_blend(BlendMode::Alpha);
        self.shade.bind();
        self.shade
            .set_mat4(&self.shade_u_view_proj, &view_proj.to_cols_array());
        self.shade.set_f32(&self.shade_u_fade_end_m, end_m);
        self.blobs.draw(gl, &blobs.vertices, &blobs.indices)?;
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);
        gl.set_cull(CullMode::Back);
        Ok(())
    }
}

/// True if a person round `middle` may be on the screen.
fn in_view(view_proj: Mat4, middle: Vec3) -> bool {
    in_view_within(view_proj, middle, 1.35)
}

/// The same for anything within `radius_m` of `middle`.
pub(crate) fn in_view_within(view_proj: Mat4, middle: Vec3, radius_m: f32) -> bool {
    let row = |i: usize| view_proj.row(i);
    [
        row(3) + row(0),
        row(3) - row(0),
        row(3) + row(1),
        row(3) - row(1),
        row(3) + row(2),
    ]
    .iter()
    .all(|plane| plane.dot(middle.extend(1.0)) > -radius_m * plane.truncate().length())
}

/// Soft dark patches where somebody touches the ground.
#[derive(Debug, Default)]
struct Blobs {
    vertices: Vec<u8>,
    indices: Vec<u8>,
    count: u32,
}

impl Blobs {
    /// Height of the patches above the ground, against flicker.
    const LIFT_M: f32 = 0.012;

    fn add(&mut self, at: &[Vec3; Joint::COUNT], who: &PersonInstance) {
        let p = |j: Joint| at[j as usize];
        let facing = who.facing();
        // Feet and knees darken the ground they touch; the body above only
        // dims the sky.
        let ahead = Vec3::Z * 0.075;
        for (middle, wide, long, dark) in [
            (p(Joint::FootL) + ahead, 0.13, 0.22, 0.62),
            (p(Joint::FootR) + ahead, 0.13, 0.22, 0.62),
            (p(Joint::ShinL), 0.14, 0.16, 0.55),
            (p(Joint::ShinR), 0.14, 0.16, 0.55),
            (
                (p(Joint::FootL) + p(Joint::FootR) + p(Joint::Hips)) / 3.0,
                0.50,
                0.46,
                0.30,
            ),
        ] {
            let high = if wide > 0.3 { 0.0 } else { middle.y - 0.13 };
            let dark = dark * (1.0 - high.max(0.0) / 0.16).clamp(0.0, 1.0);
            if dark < 0.02 {
                continue;
            }
            for (x, z) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0_f32)] {
                let q = Vec3::new(middle.x + x * wide, Self::LIFT_M, middle.z + z * long);
                let q = facing * q + who.position_rel_m;
                for c in [q.x, q.y, q.z, x, z, dark] {
                    self.vertices.extend_from_slice(&c.to_le_bytes());
                }
            }
            for i in [0, 1, 2, 0, 2, 3] {
                self.indices
                    .extend_from_slice(&(self.count + i).to_le_bytes());
            }
            self.count += 4;
        }
    }
}

/// Why the people cannot be drawn.
#[derive(Debug, thiserror::Error)]
pub enum PeopleError {
    /// A file is missing or broken.
    #[error(transparent)]
    Asset(#[from] sortie_assets::AssetError),
    /// The model file lacks somebody or something.
    #[error("data/people has no `{0}`")]
    Missing(&'static str),
    /// A GL failure.
    #[error(transparent)]
    Gl(#[from] GlError),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::OnceLock;

    fn everybody() -> &'static [Person] {
        static P: OnceLock<Vec<Person>> = OnceLock::new();
        P.get_or_init(|| {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/people");
            sortie_assets::people::load_people(&dir.join("people.glb")).expect("people load")
        })
    }

    fn posed(person: &Person, level: usize, pose: &PersonPose) -> Vec<Vec3> {
        let bones = Skeleton::of(person).expect("joints").solve(pose).1;
        let place = |v: &SkinnedVertex| {
            let [a, b] = v.joints.map(|j| bones[usize::from(j)]);
            a.blend(b, v.weight).moved(v.position)
        };
        person.levels[level].vertices.iter().map(place).collect()
    }

    #[test]
    fn everybody_is_there_with_every_joint() {
        assert_eq!(everybody().len(), Look::ALL.len());
        for (look, p) in Look::ALL.iter().zip(everybody()) {
            assert_eq!(p.name, look.name());
            let names: Vec<&str> = p.joints.iter().map(|(n, _)| n.as_str()).collect();
            let want: Vec<&str> = Joint::ALL.iter().map(|j| j.name()).collect();
            assert_eq!(names, want);
            // Every joint moves something close up.
            for j in 0..Joint::COUNT {
                let moves = |v: &SkinnedVertex| {
                    (usize::from(v.joints[0]) == j && v.weight > 0.4)
                        || (usize::from(v.joints[1]) == j && v.weight < 0.6)
                };
                assert!(p.levels[0].vertices.iter().any(moves), "{} {j}", p.name);
            }
        }
        for (i, j) in Joint::ALL.iter().enumerate() {
            assert_eq!(*j as usize, i);
            assert!(j.parent() as usize <= i, "{} before its parent", j.name());
        }
    }

    #[test]
    fn triangles_stay_within_the_budgets() {
        for p in everybody() {
            for (level, most) in [12_000, 2_500, 500].into_iter().enumerate() {
                let n = p.levels[level].triangles();
                assert!(n <= most && n > most / 2, "{} level {level}: {n}", p.name);
            }
        }
        let all: usize = everybody().iter().map(|p| p.levels[2].triangles()).sum();
        assert!(all <= triangle_budget(QualityTier::Potato), "{all}");
    }

    #[test]
    fn a_crowd_stays_within_the_budget_of_its_tier() {
        let sizes = [12_000, 2_500, 500];
        for tier in [QualityTier::Potato, QualityTier::Medium, QualityTier::High] {
            for n in [1, 3, 6] {
                let near = vec![3.0; n];
                let levels = choose_levels(tier, &near, sizes);
                let sum: usize = levels.iter().map(|k| sizes[*k]).sum();
                assert!(sum <= triangle_budget(tier), "{tier:?} {n}: {sum}");
                assert!(levels.is_sorted(), "the nearest are the finest");
            }
        }
        assert_eq!(choose_levels(QualityTier::High, &[2.0], sizes), [0]);
        assert_eq!(choose_levels(QualityTier::High, &[20.0], sizes), [1]);
        assert_eq!(choose_levels(QualityTier::High, &[90.0], sizes), [2]);
        assert_eq!(choose_levels(QualityTier::Medium, &[2.0], sizes), [1]);
    }

    #[test]
    fn two_weights_add_up_to_one() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/people/people.glb");
        let bytes = std::fs::read(path).expect("file");
        let doc = gltf_weights(&bytes);
        assert!(doc.len() > 10_000);
        for w in doc {
            assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-5, "{w:?}");
            assert_eq!(w[2..], [0.0, 0.0], "more than two joints");
        }
        for v in everybody().iter().flat_map(|p| &p.levels[0].vertices) {
            assert!((0.5 - 1e-4..=1.0).contains(&v.weight));
        }
    }

    /// The weights as stored, read without the loader.
    fn gltf_weights(bytes: &[u8]) -> Vec<[f32; 4]> {
        let doc = sortie_assets::people::raw_weights(bytes);
        doc.expect("weights")
    }

    #[test]
    fn heights_are_those_of_adults() {
        let mut heights = Vec::new();
        for p in everybody() {
            for level in &p.levels {
                let top = level.vertices.iter().map(|v| v.position.y);
                let top = top.fold(0.0, f32::max);
                // A cap or a helmet adds to 1.60 to 1.90 m.
                assert!((1.60..1.97).contains(&top), "{}: {top} m", p.name);
            }
            let s = Skeleton::of(p).expect("joints");
            // The joint of the head is 0.075 of the height below the middle
            // of the skull; hips are at 53 to 58%.
            let head = s.at[Joint::Head as usize].y;
            heights.push(head);
            let hips = s.at[Joint::Hips as usize].y / (head * 1.105);
            assert!((0.50..0.60).contains(&hips), "{}: hips at {hips}", p.name);
        }
        let (low, high) = heights
            .iter()
            .fold((9.0_f32, 0.0_f32), |(a, b), h| (a.min(*h), b.max(*h)));
        assert!(high - low > 0.12, "all of one height");
    }

    #[test]
    fn soles_are_on_the_ground_in_every_standing_pose() {
        for p in everybody() {
            for stance in Stance::ALL.into_iter().filter(|s| s.standing()) {
                for level in 0..3 {
                    let at = posed(p, level, &stance.pose());
                    let foot = |j: Joint| {
                        at.iter()
                            .zip(&p.levels[level].vertices)
                            .filter(|(_, v)| {
                                usize::from(v.joints[0]) == j as usize && v.weight > 0.9
                            })
                            .map(|(q, _)| q.y)
                            .fold(9.0, f32::min)
                    };
                    for j in [Joint::FootL, Joint::FootR] {
                        let y = foot(j);
                        assert!(
                            y.abs() < 0.012,
                            "{} {} level {level} {}: {y} m",
                            p.name,
                            stance.name(),
                            j.name()
                        );
                    }
                }
            }
            let at = posed(p, 0, &Stance::Kneeling.pose());
            let low = at.iter().map(|q| q.y).fold(9.0, f32::min);
            assert!(low.abs() < 0.03, "{} kneels at {low} m", p.name);
            // The other foot stands, and the back foot lies on the ground.
            for (j, most) in [(Joint::FootL, 0.016), (Joint::FootR, 0.03)] {
                let low = at
                    .iter()
                    .zip(&p.levels[0].vertices)
                    .filter(|(_, v)| usize::from(v.joints[0]) == j as usize && v.weight > 0.9)
                    .map(|(q, _)| q.y)
                    .fold(9.0, f32::min);
                assert!(
                    low.abs() < most,
                    "{} kneels, {} at {low} m",
                    p.name,
                    j.name()
                );
            }
        }
    }

    /// Edges of the mesh may stretch at a joint, but not tear, and a limb
    /// keeps its thickness.
    #[test]
    fn joints_neither_tear_nor_collapse() {
        for p in everybody() {
            for stance in Stance::ALL {
                let mesh = &p.levels[1];
                let at = posed(p, 1, &stance.pose());
                for t in mesh.indices.as_chunks::<3>().0 {
                    for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                        let (a, b) = (usize::from(a), usize::from(b));
                        let was = mesh.vertices[a]
                            .position
                            .distance(mesh.vertices[b].position);
                        let is = at[a].distance(at[b]);
                        assert!(
                            is < was * 2.2 + 0.06,
                            "{} {}: an edge of {was} m is {is} m at {}",
                            p.name,
                            stance.name(),
                            at[a]
                        );
                    }
                }
            }
        }
        // A tube bent by 120 degrees keeps its radius in the middle.
        let bent = Rigid::new(Quat::from_rotation_x(2.1), Vec3::ZERO);
        let straight = Rigid::new(Quat::IDENTITY, Vec3::ZERO);
        let side = straight.blend(bent, 0.5).moved(Vec3::X * 0.05);
        assert!((side.length() - 0.05).abs() < 1e-5);
        let outer = straight.blend(bent, 0.5).moved(Vec3::Z * 0.05);
        assert!((outer.length() - 0.05).abs() < 1e-5);
    }

    #[test]
    fn dual_quaternions_move_like_matrices() {
        let (q, t) = (
            Quat::from_euler(glam::EulerRot::XYZ, 0.4, -1.2, 2.0),
            Vec3::new(0.3, -2.0, 5.0),
        );
        let p = Vec3::new(0.7, 1.1, -0.4);
        let r = Rigid::new(q, t);
        assert!(r.moved(p).distance(q * p + t) < 1e-5);
        assert!(r.turned(p).distance(q * p) < 1e-5);
    }

    #[test]
    fn blending_goes_from_one_pose_to_the_other() {
        let (a, b) = (Stance::Relaxed.pose(), Stance::Kneeling.pose());
        let same = |x: &PersonPose, y: &PersonPose| {
            x.root_offset_m.distance(y.root_offset_m) < 1e-5
                && x.joints
                    .iter()
                    .zip(y.joints)
                    .all(|(p, q)| p.dot(q).abs() > 1.0 - 1e-5)
        };
        assert!(same(&a.blend(&b, 0.0), &a) && same(&a.blend(&b, 1.0), &b));
        let half = a.blend(&b, 0.5).root_offset_m.y;
        assert!(half < a.root_offset_m.y && half > b.root_offset_m.y);
    }

    #[test]
    fn heading_zero_faces_north() {
        let mut who = PersonInstance {
            look: Look::Guard,
            position_rel_m: Vec3::ZERO,
            heading_rad: 0.0,
            pose: PersonPose::default(),
        };
        assert!((who.facing() * Vec3::Z).distance(Vec3::NEG_Z) < 1e-5);
        who.heading_rad = std::f32::consts::FRAC_PI_2;
        assert!((who.facing() * Vec3::Z).distance(Vec3::X) < 1e-5, "east");
    }
}
