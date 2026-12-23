//! The player's own body in the cockpit.
//!
//! `<id>_pilot_<tier>.glb` is the body in one pose: hands on the stick and the
//! throttle, feet on the pedals. `pilot_joint_*` empties mark its joints. Here
//! every vertex gets one or two joints, worked out from the part it belongs to
//! and where it lies, and each frame gets a matrix per joint: hands follow the
//! controls, and elbows follow shoulders and hands.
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
    FootL,
    FootR,
}

const BONES: usize = 11;

/// Upper body starts to turn this far above the spine marker, and turns fully
/// at the second height.
const WAIST_M: (f32, f32) = (0.06, 0.32);
/// Half the length of sleeve that bends at the elbow.
const ELBOW_M: f32 = 0.055;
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
    pub torso_yaw_rad: f32,
    /// Push of G and bumps on the upper body, metres in cockpit space.
    pub push_m: Vec3,
    /// Chest, `0` empty to `1` full.
    pub breath: f32,
    /// Left hand: `0` on the throttle to `1` on the gear lever.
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

/// Joint positions of the model's own pose.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Skeleton {
    spine: Vec3,
    /// Left, right.
    arms: [Arm; 2],
    knees: [Vec3; 2],
    ankles: [Vec3; 2],
    index: Vec3,
}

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
        Some(Self {
            spine: at("spine")?,
            arms: [arm("L")?, arm("R")?],
            knees: [at("knee_L")?, at("knee_R")?],
            ankles: [at("ankle_L")?, at("ankle_R")?],
            index: at("index_R")?,
        })
    }

    /// Joints of a vertex at `p` of part `node`, and the share of the second.
    fn joints(&self, node: &str, p: Vec3) -> (Bone, Bone, f32) {
        let part = node.strip_prefix(PART).unwrap_or(node);
        let arm = |i: usize, upper, fore| {
            let a = &self.arms[i];
            let along = (a.wrist - a.elbow).normalize() - (a.shoulder - a.elbow).normalize();
            let d = (p - a.elbow).dot(along.normalize());
            (upper, fore, smooth((d + ELBOW_M) / (2.0 * ELBOW_M)))
        };
        let leg = |i: usize, foot| {
            let shin = self.ankles[i] - self.knees[i];
            let t = (p - self.knees[i]).dot(shin) / shin.length_squared();
            (Bone::Pelvis, foot, smooth(t))
        };
        match part {
            "arm_L" => arm(0, Bone::UpperL, Bone::ForeL),
            "arm_R" => arm(1, Bone::UpperR, Bone::ForeR),
            "leg_L" => leg(0, Bone::FootL),
            "leg_R" => leg(1, Bone::FootR),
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

    /// Matrix of every joint, from the model's own pose to this frame's.
    pub(crate) fn pose(&self, pose: &PilotPose, controls: &Controls) -> [Mat4; BONES] {
        let mut out = [Mat4::IDENTITY; BONES];
        let breath = pose.breath.clamp(0.0, 1.0);
        let chest = about(
            self.spine,
            Quat::from_rotation_y(-pose.torso_yaw_rad),
            self.spine + pose.push_m + Vec3::new(0.0, 0.0045, 0.0055) * breath,
        );
        out[Bone::Chest as usize] = chest;

        let left = self.left_hand(pose.reach, controls);
        for (i, hand, bones) in [
            (0, left, [Bone::UpperL, Bone::ForeL, Bone::HandL]),
            (1, controls.stick, [Bone::UpperR, Bone::ForeR, Bone::HandR]),
        ] {
            let [upper, fore] = self.arms[i].reach(chest, hand);
            for (bone, m) in bones.into_iter().zip([upper, fore, hand]) {
                out[bone as usize] = m;
            }
        }
        // The finger bends about the upright grip and rests just ahead of it.
        let open = TRIGGER_RAD * (1.0 - pose.trigger.clamp(0.0, 1.0));
        out[Bone::Index as usize] =
            controls.stick * about(self.index, Quat::from_rotation_y(-open), self.index);

        for (i, bone) in [(0, Bone::FootL), (1, Bone::FootR)] {
            // A foot slides with its pedal and stays flat on it.
            let ankle = self.ankles[i];
            out[bone as usize] =
                Mat4::from_translation(controls.pedals.transform_point3(ankle) - ankle);
        }
        out
    }

    /// Left hand on its way from the throttle to the gear lever.
    fn left_hand(&self, reach: f32, controls: &Controls) -> Mat4 {
        let t = reach.clamp(0.0, 1.0);
        let Some(knob) = controls.gear_knob.filter(|_| t > 0.0) else {
            return controls.throttle;
        };
        let grip = self.arms[0].grip;
        let from = controls.throttle.transform_point3(grip);
        let at = from.lerp(knob + FIST_FROM_KNOB_M, t)
            + Vec3::Y * (REACH_ARC_M * (std::f32::consts::PI * t).sin());
        let (_, on_throttle, _) = controls.throttle.to_scale_rotation_translation();
        let turn = on_throttle.slerp(Quat::from_rotation_x(FIST_AT_LEVER_RAD), t);
        about(grip, turn, at)
    }
}

impl Arm {
    /// Upper arm and forearm between a shoulder moved by `chest` and a wrist
    /// moved by `hand`.
    fn reach(&self, chest: Mat4, hand: Mat4) -> [Mat4; 2] {
        let wrist = hand.transform_point3(self.wrist);
        let (upper, fore) = (
            self.shoulder.distance(self.elbow),
            self.elbow.distance(self.wrist),
        );
        let mut shoulder = chest.transform_point3(self.shoulder);
        // The shoulder blade gives the last centimetres of a long reach.
        let most = 0.995 * (upper + fore);
        let span = wrist - shoulder;
        if span.length() > most {
            shoulder += span * (1.0 - most / span.length());
        }
        let span = wrist - shoulder;
        let (dist, along) = (span.length(), span.normalize());
        let rest = self.wrist - self.shoulder;
        let bend = (self.elbow - self.shoulder).reject_from(rest);
        let bend = bend.reject_from(along).normalize();
        let a = (upper * upper - fore * fore + dist * dist) / (2.0 * dist);
        let elbow = shoulder + along * a + bend * (upper * upper - a * a).max(0.0).sqrt();
        let turn =
            |rest: Vec3, now: Vec3| Quat::from_rotation_arc(rest.normalize(), now.normalize());
        [
            about(
                self.shoulder,
                turn(self.elbow - self.shoulder, elbow - shoulder),
                shoulder,
            ),
            about(
                self.elbow,
                turn(self.wrist - self.elbow, wrist - elbow),
                elbow,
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
                    for c in [f32::from(a as u8), f32::from(b as u8), w] {
                        vbytes.extend_from_slice(&c.to_le_bytes());
                    }
                }
                indices.extend(prim.indices.iter().map(|k| k + count));
                count += prim.vertices.len() as u32;
            }
        }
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
                torso_yaw_rad: 0.84 * (t - 0.5),
                push_m: Vec3::new(0.0, -0.03 * t, -0.02),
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
                assert!(slip < 0.05, "shoulder pulled out by {slip} m");
            }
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
    }

    /// Every jet has a body on both asset tiers, made for its own cockpit: the
    /// right hand is on the stick and stays there with the arm in one piece.
    #[test]
    fn every_jet_has_a_body_that_holds_its_stick() {
        use sortie_assets::{AircraftAssetTier, load_cockpit, load_pilot};
        // Farthest a centre stick leans in `cockpit.rs`.
        const LEAN_RAD: f32 = 0.15;
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft");
        for id in ["f16c", "f15c", "fa18c"] {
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
