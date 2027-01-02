//! The player's own body in the cockpit.
//!
//! `<id>_pilot_<tier>.glb` is the body in one pose: hands on the stick and the
//! throttle, feet on the pedals. `pilot_joint_*` empties mark its joints. Here
//! every vertex gets one or two joints, worked out from the part it belongs to
//! and where it lies, and each frame gets a matrix per joint: hands follow the
//! controls, elbows follow shoulders and hands, and knees follow the feet.
//!
//! Cockpit space: `+X` left, `+Y` up, `+Z` forward, metres.

use glam::{Mat4, Quat, Vec3};
use sortie_assets::{MaterialData, MeshVertex, ModelAsset};
use sortie_gl::{
    AttribKind, Buffer, BufferKind, BufferUsage, Gl, GlError, IndexType, Texture2d, VertexArray,
    VertexAttribute,
};

use crate::aircraft::upload_model_images;
use crate::atmosphere::QualityTier;
use crate::weld::{ShadowShape, weld};

/// Prefixes of the parts and of the joint markers in the model.
const PART: &str = "pilot_";
const JOINT: &str = "pilot_joint_";

/// Joints, in the order the shader gets their matrices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Bone {
    Pelvis,
    Chest,
    UpperL,
    ForeL,
    HandL,
    UpperR,
    ForeR,
    HandR,
    Index,
    ThighL,
    ShinL,
    FootL,
    ThighR,
    ShinR,
    FootR,
}

const BONES: usize = 15;

/// Left hip from the spine marker; the right one mirrors it. The same for all
/// jets, as in `tools/blender/pilot_f16c.py`.
const HIP_FROM_SPINE_M: Vec3 = Vec3::new(0.098, 0.032, 0.060);

/// Upper body starts to turn this far above the spine marker, and turns fully
/// at the second height.
const WAIST_M: (f32, f32) = (0.06, 0.32);
/// Half the length of sleeve that bends at the elbow.
const ELBOW_M: f32 = 0.055;
/// The same for a trouser leg at the knee.
const KNEE_M: f32 = 0.075;
/// Travel of the trigger finger.
const TRIGGER_RAD: f32 = 0.16;
/// Height of the arc of a hand between two controls.
const REACH_ARC_M: f32 = 0.05;
/// Fist from the knob of the gear lever, so that the fingers are on it.
const FIST_FROM_KNOB_M: Vec3 = Vec3::new(0.0, 0.012, -0.022);
/// Turn of the fist on the way to the gear lever: the knuckles rise to the
/// upright panel.
const FIST_AT_LEVER_RAD: f32 = -0.42;

/// What the body does at this moment.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PilotPose {
    /// Turn of the shoulders, radians, `+` right.
    pub turn_rad: f32,
    /// Lean of the chest from the waist, radians, `+` forward.
    pub lean_rad: f32,
    /// Tilt of the chest to the side, radians, `+` right.
    pub tilt_rad: f32,
    /// Push of G and bumps on the upper body, metres in cockpit space.
    pub push_m: Vec3,
    /// Shoulders hang this far below where the chest carries them, metres.
    pub sag_m: f32,
    /// Swing of the elbows about the line from shoulder to wrist, metres.
    pub elbow_sway_m: Vec3,
    /// The same for the left and right knee.
    pub knee_sway_m: [Vec3; 2],
    /// Chest, `0` empty to `1` full.
    pub breath: f32,
    /// The hand on the throttle, mostly the left: `0` there to `1` on the gear lever.
    pub reach: f32,
    /// Trigger finger: `0` resting to `1` pulled.
    pub trigger: f32,
}

/// Places in the cockpit that hands and feet follow this frame. Matrices move
/// a control from its rest position.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Controls {
    pub stick: Mat4,
    pub throttle: Mat4,
    pub pedals: Mat4,
    /// Knob of the landing gear lever.
    pub gear_knob: Option<Vec3>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Arm {
    shoulder: Vec3,
    elbow: Vec3,
    wrist: Vec3,
    grip: Vec3,
}

/// Two bones and the joint between them, in the model's own pose.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Limb {
    root: Vec3,
    middle: Vec3,
    end: Vec3,
}

/// Joint positions of the model's own pose.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Skeleton {
    spine: Vec3,
    /// Left, right.
    arms: [Arm; 2],
    knees: [Vec3; 2],
    ankles: [Vec3; 2],
    index: Vec3,
    /// Which arm belongs to the throttle, `0` left: the right one if the levers
    /// stand between two seats, and then the left hand holds the wheel.
    lever_arm: usize,
}

/// A left grip closer to the middle than this holds the wheel, metres.
const WHEEL_GRIP_M: f32 = 0.25;

impl Skeleton {
    fn from_model(model: &ModelAsset) -> Option<Self> {
        let at = |name: &str| {
            let i = model.find_node(&format!("{JOINT}{name}"))?;
            Some(model.rest_world_matrix(i).w_axis.truncate())
        };
        let arm = |side: &str| {
            Some(Arm {
                shoulder: at(&format!("shoulder_{side}"))?,
                elbow: at(&format!("elbow_{side}"))?,
                wrist: at(&format!("wrist_{side}"))?,
                grip: at(&format!("grip_{side}"))?,
            })
        };
        let arms = [arm("L")?, arm("R")?];
        Some(Self {
            spine: at("spine")?,
            lever_arm: usize::from(arms[0].grip.x < WHEEL_GRIP_M),
            arms,
            knees: [at("knee_L")?, at("knee_R")?],
            ankles: [at("ankle_L")?, at("ankle_R")?],
            index: at("index_R")?,
        })
    }

    /// Joints of a vertex at `p` of part `node`, and the share of the second.
    fn joints(&self, node: &str, p: Vec3) -> (Bone, Bone, f32) {
        let part = node.strip_prefix(PART).unwrap_or(node);
        let arm = |i: usize, upper, fore| {
            let share = self.arms[i].limb().share_of_second(p, ELBOW_M);
            (upper, fore, share)
        };
        let leg = |i: usize, thigh, shin| {
            let share = self.leg(i).share_of_second(p, KNEE_M);
            (thigh, shin, share)
        };
        match part {
            "arm_L" => arm(0, Bone::UpperL, Bone::ForeL),
            "arm_R" => arm(1, Bone::UpperR, Bone::ForeR),
            "leg_L" => leg(0, Bone::ThighL, Bone::ShinL),
            "leg_R" => leg(1, Bone::ThighR, Bone::ShinR),
            "hand_L" => (Bone::HandL, Bone::HandL, 0.0),
            "hand_R" => (Bone::HandR, Bone::HandR, 0.0),
            "index_R" => (Bone::Index, Bone::Index, 0.0),
            "foot_L" => (Bone::FootL, Bone::FootL, 0.0),
            "foot_R" => (Bone::FootR, Bone::FootR, 0.0),
            _ => {
                let up = p.y - self.spine.y - WAIST_M.0;
                (
                    Bone::Pelvis,
                    Bone::Chest,
                    smooth(up / (WAIST_M.1 - WAIST_M.0)),
                )
            }
        }
    }

    /// Hip, knee and ankle: left `0`, right `1`.
    fn leg(&self, i: usize) -> Limb {
        let side = if i == 0 { 1.0 } else { -1.0 };
        Limb {
            root: self.spine + HIP_FROM_SPINE_M * Vec3::new(side, 1.0, 1.0),
            middle: self.knees[i],
            end: self.ankles[i],
        }
    }

    /// Matrix of every joint, from the model's own pose to this frame's.
    pub(crate) fn pose(&self, pose: &PilotPose, controls: &Controls) -> [Mat4; BONES] {
        let mut out = [Mat4::IDENTITY; BONES];
        let breath = pose.breath.clamp(0.0, 1.0);
        let chest = about(
            self.spine,
            Quat::from_rotation_z(pose.tilt_rad)
                * Quat::from_rotation_x(pose.lean_rad)
                * Quat::from_rotation_y(-pose.turn_rad),
            self.spine + pose.push_m + Vec3::new(0.0, 0.0045, 0.0055) * breath,
        );
        out[Bone::Chest as usize] = chest;

        let mut hands = [controls.stick; 2];
        hands[self.lever_arm] = self.lever_hand(pose.reach, controls);
        for (i, bones) in [
            (0, [Bone::UpperL, Bone::ForeL, Bone::HandL]),
            (1, [Bone::UpperR, Bone::ForeR, Bone::HandR]),
        ] {
            let hand = hands[i];
            let arm = self.arms[i].limb();
            let shoulder = chest.transform_point3(arm.root) - Vec3::Y * pose.sag_m;
            let wrist = hand.transform_point3(arm.end);
            let [upper, fore] = arm.bend(shoulder, wrist, pose.elbow_sway_m);
            for (bone, m) in bones.into_iter().zip([upper, fore, hand]) {
                out[bone as usize] = m;
            }
        }
        // The finger bends about the upright grip and rests just ahead of it.
        let open = TRIGGER_RAD * (1.0 - pose.trigger.clamp(0.0, 1.0));
        let finger = match self.lever_arm {
            0 => about(self.index, Quat::from_rotation_y(-open), self.index),
            _ => Mat4::IDENTITY,
        };
        out[Bone::Index as usize] = hands[1] * finger;

        for (i, bones) in [
            (0, [Bone::ThighL, Bone::ShinL, Bone::FootL]),
            (1, [Bone::ThighR, Bone::ShinR, Bone::FootR]),
        ] {
            // A foot slides with its pedal and stays flat on it.
            let leg = self.leg(i);
            let ankle = controls.pedals.transform_point3(leg.end);
            let [thigh, shin] = leg.bend(leg.root, ankle, pose.knee_sway_m[i]);
            let foot = Mat4::from_translation(ankle - leg.end);
            for (bone, m) in bones.into_iter().zip([thigh, shin, foot]) {
                out[bone as usize] = m;
            }
        }
        out
    }

    /// The hand on its way from the throttle to the gear lever.
    fn lever_hand(&self, reach: f32, controls: &Controls) -> Mat4 {
        let t = reach.clamp(0.0, 1.0);
        let Some(knob) = controls.gear_knob.filter(|_| t > 0.0) else {
            return controls.throttle;
        };
        let grip = self.arms[self.lever_arm].grip;
        let from = controls.throttle.transform_point3(grip);
        let at = from.lerp(knob + FIST_FROM_KNOB_M, t)
            + Vec3::Y * (REACH_ARC_M * (std::f32::consts::PI * t).sin());
        let (_, on_throttle, _) = controls.throttle.to_scale_rotation_translation();
        let turn = on_throttle.slerp(Quat::from_rotation_x(FIST_AT_LEVER_RAD), t);
        about(grip, turn, at)
    }
}

impl Arm {
    fn limb(&self) -> Limb {
        Limb {
            root: self.shoulder,
            middle: self.elbow,
            end: self.wrist,
        }
    }
}

impl Limb {
    /// How far a vertex at `p` follows the second bone. Cloth bends over
    /// `half_m` to either side of the joint.
    fn share_of_second(&self, p: Vec3, half_m: f32) -> f32 {
        let along = (self.end - self.middle).normalize() - (self.root - self.middle).normalize();
        let d = (p - self.middle).dot(along.normalize());
        smooth((d + half_m) / (2.0 * half_m))
    }

    /// Both bones with the root and the end at new places. `sway_m` pulls the
    /// joint between them round the line from root to end.
    fn bend(&self, mut root: Vec3, end: Vec3, sway_m: Vec3) -> [Mat4; 2] {
        let (first, second) = (
            self.root.distance(self.middle),
            self.middle.distance(self.end),
        );
        // The shoulder blade gives the last centimetres of a long reach.
        let most = 0.995 * (first + second);
        let span = end - root;
        if span.length() > most {
            root += span * (1.0 - most / span.length());
        }
        let span = end - root;
        let (dist, along) = (span.length(), span.normalize());
        let rest = self.end - self.root;
        let side = (self.middle - self.root).reject_from(rest) + sway_m;
        let side = side.reject_from(along).normalize();
        let a = (first * first - second * second + dist * dist) / (2.0 * dist);
        let middle = root + along * a + side * (first * first - a * a).max(0.0).sqrt();
        let turn =
            |rest: Vec3, now: Vec3| Quat::from_rotation_arc(rest.normalize(), now.normalize());
        [
            about(
                self.root,
                turn(self.middle - self.root, middle - root),
                root,
            ),
            about(
                self.middle,
                turn(self.end - self.middle, end - middle),
                middle,
            ),
        ]
    }
}

/// Turns about `from` and carries that point to `to`.
fn about(from: Vec3, turn: Quat, to: Vec3) -> Mat4 {
    Mat4::from_rotation_translation(turn, to) * Mat4::from_translation(-from)
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Rows of the joint matrices as the shader takes them.
pub(crate) fn rows(bones: &[Mat4; BONES]) -> [[f32; 4]; 3 * BONES] {
    let mut out = [[0.0; 4]; 3 * BONES];
    for (i, m) in bones.iter().enumerate() {
        let t = m.transpose();
        for (k, row) in [t.x_axis, t.y_axis, t.z_axis].into_iter().enumerate() {
            out[3 * i + k] = row.to_array();
        }
    }
    out
}

/// The body on the GPU: one mesh and one material, so one draw call.
#[derive(Debug)]
pub(crate) struct PilotBody {
    pub(crate) skeleton: Skeleton,
    pub(crate) vao: VertexArray,
    _vbo: Buffer,
    _ibo: Buffer,
    pub(crate) index_count: usize,
    /// For the shadow map, which Potato has not.
    pub(crate) shadow: Option<ShadowShape>,
    pub(crate) images: Vec<Texture2d>,
    pub(crate) material: Option<MaterialData>,
}

impl PilotBody {
    /// Uploads `model`, or `None` if it has no pilot skeleton.
    pub(crate) fn upload(
        gl: &Gl,
        model: &ModelAsset,
        tier: QualityTier,
    ) -> Result<Option<Self>, GlError> {
        let Some(skeleton) = Skeleton::from_model(model) else {
            return Ok(None);
        };
        let mut material = None;
        let (mut vbytes, mut count) = (Vec::new(), 0_u32);
        let mut places: Vec<u8> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        for (i, node) in model.nodes.iter().enumerate() {
            let place = model.rest_world_matrix(i);
            for prim in &node.primitives {
                material = material.or(prim.material);
                for v in &prim.vertices {
                    let p = place.transform_point3(Vec3::from_array(v.position));
                    let n = Vec3::from_array(v.normal.map(|c| f32::from(c) / 127.0));
                    let n = place.transform_vector3(n).normalize_or_zero();
                    MeshVertex::new(p.to_array(), n.to_array(), v.uv).write_le(&mut vbytes);
                    let (a, b, w) = skeleton.joints(&node.name, p);
                    let joints = [f32::from(a as u8), f32::from(b as u8), w];
                    vbytes.extend(joints.iter().flat_map(|c| c.to_le_bytes()));
                    let floats = p.to_array().into_iter().chain(joints);
                    places.extend(floats.flat_map(f32::to_le_bytes));
                }
                indices.extend(prim.indices.iter().map(|k| k + count));
                count += prim.vertices.len() as u32;
            }
        }
        let shadow = if tier == QualityTier::Potato {
            None
        } else {
            Some(ShadowShape::upload(gl, &places, true, indices.clone())?)
        };
        // The model file has three vertices of its own for every triangle.
        let vbytes = weld(&vbytes, MeshVertex::STRIDE + 12, &mut indices);
        let ibytes: Vec<u8> = indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let mut vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Static)?;
        vbo.upload(&vbytes)?;
        let mut ibo = gl.create_buffer(BufferKind::Index, BufferUsage::Static)?;
        ibo.upload(&ibytes)?;
        let attr = |location, components, kind, offset| VertexAttribute {
            location,
            components,
            kind,
            offset,
        };
        let vao = gl.create_vertex_array(
            &vbo,
            Some((&ibo, IndexType::U32)),
            MeshVertex::STRIDE + 12,
            &[
                attr(0, 3, AttribKind::F32, 0),
                attr(1, 3, AttribKind::I8Norm, 12),
                attr(2, 2, AttribKind::F32, 16),
                attr(3, 3, AttribKind::F32, MeshVertex::STRIDE),
            ],
        )?;
        let anisotropy = if tier == QualityTier::Potato {
            1.0
        } else {
            4.0
        };
        Ok(Some(Self {
            skeleton,
            vao,
            _vbo: vbo,
            _ibo: ibo,
            index_count: indices.len(),
            shadow,
            images: upload_model_images(gl, model, anisotropy)?,
            material: material.and_then(|m| model.materials.get(m).cloned()),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skeleton() -> Skeleton {
        let arm = |s: f32| Arm {
            shoulder: Vec3::new(0.178 * s, 0.658, -0.095),
            elbow: Vec3::new(0.32 * s, 0.406, -0.054),
            wrist: Vec3::new(0.38 * s, 0.455, 0.197),
            grip: Vec3::new(0.37 * s, 0.44, 0.31),
        };
        Skeleton {
            spine: Vec3::new(0.0, 0.22, 0.0),
            arms: [arm(1.0), arm(-1.0)],
            knees: [Vec3::new(0.17, 0.35, 0.5), Vec3::new(-0.17, 0.35, 0.5)],
            ankles: [Vec3::new(0.14, 0.06, 0.78), Vec3::new(-0.14, 0.06, 0.78)],
            index: Vec3::new(-0.4, 0.5, 0.38),
            lever_arm: 0,
        }
    }

    fn at_rest() -> Controls {
        Controls {
            stick: Mat4::IDENTITY,
            throttle: Mat4::IDENTITY,
            pedals: Mat4::IDENTITY,
            gear_knob: Some(Vec3::new(0.233, 0.45, 0.47)),
        }
    }

    #[test]
    fn rest_pose_leaves_the_model_as_it_was_made() {
        let pose = PilotPose {
            trigger: 1.0,
            ..PilotPose::default()
        };
        for m in skeleton().pose(&pose, &at_rest()) {
            assert!(m.abs_diff_eq(Mat4::IDENTITY, 1e-4), "{m}");
        }
    }

    #[test]
    fn arms_stay_joined_and_keep_their_length_in_every_pose() {
        let s = skeleton();
        for k in 0..=20 {
            let t = k as f32 / 20.0;
            let pose = PilotPose {
                turn_rad: 0.84 * (t - 0.5),
                lean_rad: 0.2 * (t - 0.3),
                tilt_rad: 0.3 * (0.5 - t),
                push_m: Vec3::new(0.0, -0.03 * t, 0.0),
                sag_m: 0.03 * t,
                elbow_sway_m: Vec3::new(0.17 * (t - 0.5), -0.08 * t, 0.05),
                knee_sway_m: [Vec3::X * 0.09 * (t - 0.5), Vec3::X * 0.09 * (0.5 - t)],
                breath: t,
                reach: t,
                trigger: t,
            };
            let mut c = at_rest();
            c.throttle = about(
                Vec3::new(0.38, 0.175, 0.3),
                Quat::from_rotation_x(0.2 - 0.4 * t),
                Vec3::new(0.38, 0.175, 0.3),
            );
            let m = s.pose(&pose, &c);
            for (arm, [upper, fore, hand]) in s.arms.iter().zip([
                [Bone::UpperL, Bone::ForeL, Bone::HandL],
                [Bone::UpperR, Bone::ForeR, Bone::HandR],
            ]) {
                let by = |b: Bone, p: Vec3| m[b as usize].transform_point3(p);
                let elbow = by(upper, arm.elbow).distance(by(fore, arm.elbow));
                let wrist = by(fore, arm.wrist).distance(by(hand, arm.wrist));
                assert!(elbow < 1e-3 && wrist < 1e-3, "{t}: {elbow} {wrist}");
                let slip = by(upper, arm.shoulder).distance(by(Bone::Chest, arm.shoulder));
                assert!(slip < 0.06, "shoulder pulled out by {slip} m");
            }
            for (i, [thigh, shin, foot]) in [
                [Bone::ThighL, Bone::ShinL, Bone::FootL],
                [Bone::ThighR, Bone::ShinR, Bone::FootR],
            ]
            .into_iter()
            .enumerate()
            {
                let by = |b: Bone, p: Vec3| m[b as usize].transform_point3(p);
                let leg = s.leg(i);
                assert!(by(thigh, leg.root).distance(leg.root) < 1e-3, "hip moved");
                assert!(by(thigh, leg.middle).distance(by(shin, leg.middle)) < 1e-3);
                assert!(by(shin, leg.end).distance(by(foot, leg.end)) < 1e-3);
            }
        }
    }

    #[test]
    fn leaning_and_swinging_go_the_way_they_are_named() {
        let s = skeleton();
        let moved = |pose: PilotPose, bone: Bone, p: Vec3| {
            s.pose(&pose, &at_rest())[bone as usize].transform_point3(p) - p
        };
        let neck = Vec3::new(0.0, 0.75, -0.05);
        let lean = PilotPose {
            lean_rad: 0.1,
            ..PilotPose::default()
        };
        assert!(moved(lean, Bone::Chest, neck).z > 0.04, "forward is +Z");
        let tilt = PilotPose {
            tilt_rad: 0.1,
            ..PilotPose::default()
        };
        assert!(moved(tilt, Bone::Chest, neck).x < -0.04, "right is -X");
        let swing = PilotPose {
            elbow_sway_m: Vec3::X * -0.06,
            knee_sway_m: [Vec3::X * -0.04; 2],
            ..PilotPose::default()
        };
        for (i, upper, thigh) in [
            (0, Bone::UpperL, Bone::ThighL),
            (1, Bone::UpperR, Bone::ThighR),
        ] {
            assert!(moved(swing, upper, s.arms[i].elbow).x < -0.01);
            assert!(moved(swing, thigh, s.knees[i]).x < -0.01);
        }
    }

    #[test]
    fn left_hand_reaches_the_gear_lever() {
        let s = skeleton();
        let c = at_rest();
        let pose = PilotPose {
            reach: 1.0,
            ..PilotPose::default()
        };
        let m = s.pose(&pose, &c)[Bone::HandL as usize];
        let knob = c.gear_knob.expect("knob");
        assert!(m.transform_point3(s.arms[0].grip).distance(knob) < 0.03);
    }

    #[test]
    fn cloth_blends_across_the_elbow_and_the_waist() {
        let s = skeleton();
        let a = s.arms[0];
        let share = |p| s.joints("pilot_arm_L", p).2;
        assert!(share(a.shoulder) < 1e-3 && share(a.wrist) > 0.999);
        assert!((share(a.elbow) - 0.5).abs() < 1e-3);
        let torso = |y| s.joints("pilot_torso", Vec3::new(0.0, y, 0.0)).2;
        assert!(torso(0.2) < 1e-3 && torso(0.7) > 0.999);
        assert_eq!(s.joints("pilot_foot_R", Vec3::ZERO).0, Bone::FootR);
        let leg = s.leg(0);
        let share = |p| s.joints("pilot_leg_L", p).2;
        assert!(share(leg.root) < 1e-3 && share(leg.end) > 0.999);
    }

    /// Every jet has a body on both asset tiers, made for its own cockpit: the
    /// right hand is on the stick and stays there with the arm in one piece.
    #[test]
    fn every_jet_has_a_body_that_holds_its_stick() {
        use sortie_assets::{AircraftAssetTier, load_cockpit, load_pilot};
        // Farthest a centre stick leans in `cockpit.rs`.
        const LEAN_RAD: f32 = 0.15;
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft");
        for id in ["f16c", "f15c", "fa18c", "f22a", "f35a", "tejas", "xf15"] {
            for tier in [AircraftAssetTier::High, AircraftAssetTier::Potato] {
                let dir = data.join(id);
                let body = load_pilot(&dir, id, tier).expect("loads").expect(id);
                let s = Skeleton::from_model(&body).expect("all joints");
                let cockpit = load_cockpit(&dir, id, tier).expect("cockpit");
                let stick = cockpit.find_node("stick").expect("stick");
                let pivot = cockpit.rest_world_matrix(stick).w_axis.truncate();
                let arm = s.arms[1];
                let off = arm.grip - pivot;
                assert!(off.x.abs() < 0.01, "{id}: hand {off} from the stick");
                assert!((0.05..0.35).contains(&off.y), "{id}: hand {off}");
                assert!(off.z.abs() < 0.02, "{id}: hand {off}");
                if off.y < 0.2 {
                    continue; // The side stick hardly moves.
                }
                for (pitch, roll) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
                    let turn = Quat::from_rotation_x(pitch * LEAN_RAD)
                        * Quat::from_rotation_z(roll * LEAN_RAD);
                    let mut c = at_rest();
                    c.stick = about(pivot, turn, pivot);
                    let m = s.pose(&PilotPose::default(), &c);
                    let by = |b: Bone, p: Vec3| m[b as usize].transform_point3(p);
                    let wrist = by(Bone::ForeR, arm.wrist).distance(by(Bone::HandR, arm.wrist));
                    let slip =
                        by(Bone::UpperR, arm.shoulder).distance(by(Bone::Chest, arm.shoulder));
                    assert!(wrist < 1e-3, "{id}: wrist apart by {wrist} m");
                    assert!(slip < 0.05, "{id}: shoulder pulled out by {slip} m");
                }
            }
        }
    }
}
