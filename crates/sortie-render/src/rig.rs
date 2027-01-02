//! Hinged external aircraft rig.
//!
//! A model that contains the empty `rig_hinged` promises that every moving
//! node has its origin on its hinge and its local `+X` along the hinge line.
//! The other end of a two-position part (stowed gear, closed door, open
//! canopy) is an empty named `<node>_alt`. All parts of such a model are
//! drawn in one call: each vertex carries the index of its bone, and
//! [`Rig::pose`] computes the bone matrices for an [`AircraftAnim`].

use std::collections::HashMap;
use std::f32::consts::FRAC_PI_2;

use glam::{Mat4, Quat, Vec3, Vec4};
use sortie_assets::{AlphaMode, MeshVertex, ModelAsset, PrimitiveData};

use crate::aircraft::AircraftAnim;

/// Most bones a rig may have; `BONES` in `data/shaders/aircraft.vert`.
/// Three `vec4` each keep the vertex uniforms under the 256 of GLES 3.0.
pub const MAX_BONES: usize = 72;

/// Name of the empty that marks a model built for this rig.
const MARKER: &str = "rig_hinged";

/// The pilot's helmet, visor and mask are part of the fuselage mesh. They are
/// what lies this near to the centre of the helmet, given from the eye point.
const HELMET_FROM_EYE_M: Vec3 = Vec3::new(0.0, 0.005, -0.045);
const HELMET_RADIUS_M: f32 = 0.19;
/// The neck the head turns on.
const NECK_FROM_EYE_M: Vec3 = Vec3::new(0.0, -0.085, -0.095);
/// The other pieces of the outside pilot, each a closed body of its own in the
/// fuselage mesh: the corners of the boxes round them, from the eye point.
/// Straps, legs, gloves and arms, then hose, mask, visor, buckle, neck, trunk.
const CREW_M: [[[f32; 3]; 2]; 14] = [
    [[0.018, -0.540, -0.070], [0.122, -0.195, 0.095]],
    [[-0.122, -0.540, -0.070], [-0.018, -0.195, 0.095]],
    [[0.000, -0.862, -0.013], [0.229, -0.457, 0.867]],
    [[-0.229, -0.862, -0.013], [0.000, -0.457, 0.867]],
    [[0.230, -0.510, 0.290], [0.320, -0.420, 0.420]],
    [[-0.310, -0.490, 0.320], [-0.220, -0.400, 0.450]],
    [[0.129, -0.524, -0.171], [0.330, -0.206, 0.315]],
    [[-0.330, -0.525, -0.171], [-0.129, -0.206, 0.347]],
    [[-0.015, -0.426, 0.001], [0.175, -0.094, 0.141]],
    [[-0.056, -0.134, -0.007], [0.056, -0.011, 0.122]],
    [[-0.123, -0.028, 0.002], [0.123, 0.092, 0.095]],
    [[-0.030, -0.440, 0.065], [0.030, -0.390, 0.085]],
    [[-0.060, -0.217, -0.168], [0.060, -0.114, -0.037]],
    [[-0.190, -0.652, -0.225], [0.190, -0.167, 0.091]],
];
/// How far a piece of a coarser model may be off its box.
const CREW_OFF_M: f32 = 0.025;
/// Whatever lies wholly in here belongs to the seat behind them.
const SEAT_M: [[f32; 3]; 2] = [[-0.225, -0.900, -0.440], [0.225, 0.160, -0.055]];
/// The F-16C's wing tanks are part of its fuselage mesh too: closed bodies of
/// their own round these axes, port and starboard.
const TANK_AXES_M: [[f32; 2]; 2] = [[1.88, -0.82], [-1.88, -0.82]];
const TANK_RADIUS_M: f32 = 0.45;
const TANK_TOP_M: f32 = -0.40;
/// Farthest the drawn head turns: past this the hose would cut the shoulder.
const HEAD_YAW_RAD: f32 = 1.4;
const HEAD_PITCH_RAD: (f32, f32) = (-0.5, 0.8);

/// Part of the gear cycle in which the doors move.
const DOOR_PHASE: (f32, f32) = (0.0, 0.25);
/// Part in which the legs move. The simulation takes ground load above 0.85.
const LEG_PHASE: (f32, f32) = (0.25, 0.85);

/// How far each flap of a square nozzle opens.
const NOZZLE_FLAP_RAD: f32 = 0.14;

/// Left main, right main or nose gear.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Leg {
    Nose,
    MainL,
    MainR,
}

impl Leg {
    fn of(name: &str) -> Option<Self> {
        if name.contains("nose") {
            Some(Self::Nose)
        } else if name.contains("main_L") {
            Some(Self::MainL)
        } else if name.contains("main_R") {
            Some(Self::MainR)
        } else {
            None
        }
    }

    fn deploy(self, a: &AircraftAnim) -> f32 {
        match self {
            Self::Nose => a.gear_nose_deploy,
            Self::MainL => a.gear_main_l_deploy,
            Self::MainR => a.gear_main_r_deploy,
        }
    }

    fn compress_m(self, a: &AircraftAnim) -> f32 {
        match self {
            Self::Nose => a.gear_nose_compress_m,
            Self::MainL => a.gear_main_l_compress_m,
            Self::MainR => a.gear_main_r_compress_m,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Motion {
    Fixed,
    FlaperonL,
    FlaperonR,
    /// Flap of a jet with separate ailerons: takes what both sides share.
    Flap,
    LefL,
    LefR,
    StabilatorL,
    StabilatorR,
    Rudder,
    AirbrakeL,
    AirbrakeR,
    /// One panel on the back that opens by the whole angle.
    AirbrakeTop,
    Canopy,
    /// Petal of the nozzle in the middle (`0.0`), to port (`1.0`) or to
    /// starboard (`-1.0`).
    Petal(f32),
    Tailhook,
    /// Door of a side or a main weapon bay.
    BaySide,
    BayMain,
    /// Variable-sweep outer wing (`wing_L` / `wing_R`), interpolating rest (spread) to alt (swept).
    WingSweep,
    CanardL,
    CanardR,
    /// Round nozzle that swings every way, to port (`1.0`) or starboard.
    RoundNozzle(f32),
    /// Upper (`1.0`) or lower (`-1.0`) flap of a square nozzle, to port or to
    /// starboard as [`Motion::Petal`].
    NozzleFlap(f32, f32),
    /// First and second missile to leave the rails.
    Missile(u8),
    Door(Leg),
    /// Leg or axle that swings between its two poses.
    Swing(Leg),
    /// Sliding piston; `lift` is slide per metre of vertical wheel travel.
    Oleo {
        leg: Leg,
        lift: f32,
    },
    /// Nose wheel. On some jets it also turns flat as the leg folds.
    Steer {
        flat: bool,
    },
    Wheel {
        leg: Leg,
        radius_m: f32,
    },
    /// Brace that keeps pointing at, and reaching to, the node `aim`.
    Brace {
        leg: Leg,
        aim: usize,
        length_m: f32,
    },
    /// Two arms that meet at a knee; placed after everything else.
    Link(Leg),
}

#[derive(Debug, Clone)]
struct RigNode {
    parent: Option<usize>,
    rest: (Vec3, Quat),
    alt: Option<(Vec3, Quat)>,
    motion: Motion,
    /// Turn per radian of airbrake, on jets that brake with other surfaces.
    brake: f32,
    bone: Option<u8>,
}

/// Torque-link pair between a leg and its piston.
#[derive(Debug, Clone, Copy)]
struct Links {
    upper: usize,
    lower: usize,
    len_upper_m: f32,
    len_lower_m: f32,
    /// Direction, in the upper arm's parent frame, to which the knee bends.
    bend: Vec3,
}

/// Head of the pilot, cut out of the node it was modelled in.
#[derive(Debug, Clone, Copy)]
struct PilotHead {
    /// Fuselage node with the pilot.
    node: usize,
    bone: u8,
    helmet: Vec3,
    neck: Vec3,
    /// Bone of the body and the seat, if there is one to spare, and the eye
    /// point.
    crew: Option<u8>,
    eye: Vec3,
    /// The eye point in the axes of the jet.
    eye_in_jet: Vec3,
}

/// Whether each point of a mesh is on the pilot or the seat; `eye` is the eye
/// point in the space of the mesh. Bodies are told apart by where they touch.
fn crew_of(prim: &PrimitiveData, eye: Vec3) -> Vec<bool> {
    let from_eye = |v: &MeshVertex| Vec3::from(v.position) - eye;
    let mut out = vec![false; prim.vertices.len()];
    // Few points are near the seat, and only those can be on it.
    let near = |p: Vec3| p.x.abs() < 0.5 && (-1.1..0.4).contains(&p.y) && p.z.abs() < 1.1;
    let mut first: HashMap<[i32; 3], usize> = HashMap::new();
    let mut root: Vec<usize> = (0..prim.vertices.len()).collect();
    for (i, v) in prim.vertices.iter().enumerate() {
        let p = from_eye(v);
        if near(p) {
            let cell = (p * 1.0e4).round().to_array().map(|c| c as i32);
            root[i] = *first.entry(cell).or_insert(i);
        }
    }
    fn top(root: &mut [usize], mut i: usize) -> usize {
        while root[i] != i {
            root[i] = root[root[i]];
            i = root[i];
        }
        i
    }
    for t in prim.indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| top(&mut root, i as usize));
        root[a] = b;
        let b = top(&mut root, b);
        root[b] = top(&mut root, c);
    }
    let mut boxes: HashMap<usize, (Vec3, Vec3)> = HashMap::new();
    for (i, v) in prim.vertices.iter().enumerate() {
        let p = from_eye(v);
        let of = boxes.entry(top(&mut root, i)).or_insert((p, p));
        *of = (of.0.min(p), of.1.max(p));
    }
    let is_crew = |(low, high): (Vec3, Vec3)| {
        let fits = |[a, b]: &[[f32; 3]; 2]| {
            let off = (low - Vec3::from(*a))
                .abs()
                .max((high - Vec3::from(*b)).abs());
            off.max_element() < CREW_OFF_M
        };
        let [a, b] = SEAT_M.map(Vec3::from);
        CREW_M.iter().any(fits) || low.cmpge(a).all() && high.cmple(b).all()
    };
    for (i, o) in out.iter_mut().enumerate() {
        *o = near(from_eye(&prim.vertices[i])) && is_crew(boxes[&top(&mut root, i)]);
    }
    out
}

/// Which tank a point of the fuselage belongs to, if any.
fn tank_at(p: Vec3) -> Option<usize> {
    let near = |[x, y]: [f32; 2]| (p.x - x).hypot(p.y - y) < TANK_RADIUS_M;
    (TANK_AXES_M.into_iter().position(near)).filter(|_| p.y < TANK_TOP_M)
}

/// The tank of each point of a mesh. A triangle belongs to a tank as a whole or
/// not at all: the feet of the pylons, which reach into them, stay on the jet.
fn tanks_of(prim: &PrimitiveData) -> Vec<Option<usize>> {
    let points = prim.vertices.iter();
    let mut of: Vec<_> = points.map(|v| tank_at(Vec3::from(v.position))).collect();
    if of.iter().all(Option::is_none) {
        return of;
    }
    loop {
        let mut torn = false;
        for t in prim.indices.as_chunks::<3>().0 {
            let [a, b, c] = t.map(|i| i as usize);
            if of[a] != of[b] || of[a] != of[c] {
                (of[a], of[b], of[c]) = (None, None, None);
                torn = true;
            }
        }
        if !torn {
            return of;
        }
    }
}

/// Whether the fuselage at `node` has both tanks in it.
fn has_tanks(model: &ModelAsset, node: usize) -> bool {
    let all = model.nodes[node].primitives.iter().flat_map(tanks_of);
    let mut there = [false; 2];
    for side in all.flatten() {
        there[side] = true;
    }
    there == [true; 2]
}

/// Animation skeleton shared by every LOD of one aircraft type.
#[derive(Debug, Clone)]
pub struct Rig {
    nodes: Vec<RigNode>,
    /// Node indices with parents before children.
    order: Vec<usize>,
    links: Vec<Links>,
    head: Option<PilotHead>,
    /// Fuselage node and the first of two bones of the tanks in it.
    tanks: Option<(usize, u8)>,
    bones: usize,
}

/// Bone matrices of one posed aircraft, in model space.
#[derive(Debug, Clone)]
pub struct Pose {
    pub(crate) bones: Vec<Mat4>,
}

impl Pose {
    /// Rows of the affine matrices, as the shaders take them.
    pub fn rows(&self) -> Vec<[f32; 4]> {
        let mut out = Vec::with_capacity(self.bones.len() * 3);
        for m in &self.bones {
            let t = m.transpose();
            out.extend([
                t.x_axis.to_array(),
                t.y_axis.to_array(),
                t.z_axis.to_array(),
            ]);
        }
        out
    }
}

/// Merged geometry of one LOD.
#[derive(Debug, Default)]
pub struct Skinned {
    /// Vertices with the bone of each.
    pub vertices: Vec<(MeshVertex, u8)>,
    /// Triangle list.
    pub indices: Vec<u32>,
    /// Material shared by the whole mesh.
    pub material: Option<usize>,
}

fn smoothstep(range: (f32, f32), x: f32) -> f32 {
    let t = ((x - range.0) / (range.1 - range.0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn motion_of(model: &ModelAsset, idx: usize) -> Motion {
    let name = model.nodes[idx].name.as_str();
    let world = model.rest_world_matrix(idx);
    match name {
        "flaperon_L" => return Motion::FlaperonL,
        "flaperon_R" => return Motion::FlaperonR,
        "lef_L" => return Motion::LefL,
        "lef_R" => return Motion::LefR,
        "stabilator_L" => return Motion::StabilatorL,
        "stabilator_R" => return Motion::StabilatorR,
        "canard_L" => return Motion::CanardL,
        "canard_R" => return Motion::CanardR,
        "nozzle_L" => return Motion::RoundNozzle(1.0),
        "nozzle_R" => return Motion::RoundNozzle(-1.0),
        "flap_L" | "flap_R" => return Motion::Flap,
        "rudder" | "rudder_L" | "rudder_R" => return Motion::Rudder,
        "airbrake" => return Motion::AirbrakeTop,
        "airbrake_upper_L" | "airbrake_lower_L" => return Motion::AirbrakeL,
        "airbrake_upper_R" | "airbrake_lower_R" => return Motion::AirbrakeR,
        "canopy" => return Motion::Canopy,
        "tailhook" => return Motion::Tailhook,
        // The simulation fires the starboard rail first.
        "missile_tip_R" => return Motion::Missile(1),
        "missile_tip_L" => return Motion::Missile(2),
        "gear_nose_steer" => return Motion::Steer { flat: true },
        "gear_nose_fork" => return Motion::Steer { flat: false },
        "wing_L" | "wing_R" => return Motion::WingSweep,
        _ => {}
    }
    if name.starts_with("nozzle_petal_") {
        return Motion::Petal(if name.starts_with("nozzle_petal_L") {
            1.0
        } else if name.starts_with("nozzle_petal_R") {
            -1.0
        } else {
            0.0
        });
    }
    if name.starts_with("nozzle_flap_") {
        let upper = name.contains("upper");
        let side = if name.ends_with("_L") {
            1.0
        } else if name.ends_with("_R") {
            -1.0
        } else {
            0.0
        };
        return Motion::NozzleFlap(if upper { 1.0 } else { -1.0 }, side);
    }
    if !name.ends_with("_alt") {
        if name.starts_with("bay_side_") {
            return Motion::BaySide;
        }
        if name.starts_with("bay_main_") {
            return Motion::BayMain;
        }
    }
    let Some(leg) = Leg::of(name).filter(|_| name.starts_with("gear_")) else {
        return Motion::Fixed;
    };
    if name.starts_with("gear_door_") {
        Motion::Door(leg)
    } else if name.ends_with("_oleo") {
        let up = world.transform_vector3(Vec3::Y).normalize().y;
        Motion::Oleo {
            leg,
            lift: 1.0 / up.max(0.3),
        }
    } else if name.ends_with("_wheel") {
        let radius_m = model.nodes[idx]
            .primitives
            .iter()
            .flat_map(|p| &p.vertices)
            .map(|v| v.position[1].hypot(v.position[2]))
            .fold(0.0, f32::max);
        Motion::Wheel {
            leg,
            radius_m: radius_m.max(0.05),
        }
    } else if name.ends_with("_brace") || name.ends_with("_strut") {
        match model.find_node(&format!("{name}_aim")) {
            Some(aim) => {
                let to = model.rest_world_matrix(aim).w_axis - world.w_axis;
                Motion::Brace {
                    leg,
                    aim,
                    length_m: to.truncate().length().max(1e-3),
                }
            }
            None => Motion::Fixed,
        }
    } else if name.ends_with("_link_a") || name.ends_with("_link_b") {
        Motion::Link(leg)
    } else if name.ends_with("_aim") || name.ends_with("_knee") || name.ends_with("_alt") {
        Motion::Fixed
    } else {
        Motion::Swing(leg)
    }
}

/// How far a surface turns for the airbrake, for a jet without one: the
/// rudders swing outward, and on a wing with separate flaps those go down and
/// the flaperons up.
fn brake_share(name: &str, has_flaps: bool) -> f32 {
    match name {
        "rudder_L" => -0.40,
        "rudder_R" => 0.40,
        "flap_L" | "flap_R" => -0.35,
        "flaperon_L" | "flaperon_R" if has_flaps => 0.30,
        _ => 0.0,
    }
}

impl Rig {
    /// Reads the skeleton of `model`, or `None` for a model without the
    /// marker (or with more parts than the shaders can take).
    pub fn from_model(model: &ModelAsset) -> Option<Self> {
        model.find_node(MARKER)?;
        let own_airbrake = model.nodes.iter().any(|n| n.name.starts_with("airbrake"));
        let has_flaps = model.find_node("flap_L").is_some();
        let mut nodes: Vec<RigNode> = model
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| RigNode {
                parent: n.parent,
                rest: (n.local_translation, n.local_rotation),
                alt: model
                    .find_node(&format!("{}_alt", n.name))
                    .map(|a| &model.nodes[a])
                    .map(|a| (a.local_translation, a.local_rotation)),
                motion: motion_of(model, i),
                brake: if own_airbrake {
                    0.0
                } else {
                    brake_share(&n.name, has_flaps)
                },
                bone: None,
            })
            .collect();
        let mut bones = 0usize;
        for (node, src) in nodes.iter_mut().zip(&model.nodes) {
            if !src.primitives.is_empty() {
                node.bone = u8::try_from(bones).ok();
                bones += 1;
            }
        }
        if bones > MAX_BONES {
            tracing::error!("aircraft rig has {bones} parts, limit {MAX_BONES}");
            return None;
        }
        let head = model
            .find_node("fuselage")
            .filter(|&n| nodes[n].bone.is_some() && bones < MAX_BONES)
            .zip(u8::try_from(bones).ok())
            .map(|(node, bone)| {
                let to_node = model.rest_world_matrix(node).inverse();
                let eye = model.empties.eye_point_cockpit;
                PilotHead {
                    node,
                    bone,
                    helmet: to_node.transform_point3(eye + HELMET_FROM_EYE_M),
                    neck: to_node.transform_point3(eye + NECK_FROM_EYE_M),
                    crew: (bones + 1 < MAX_BONES).then_some(bone + 1),
                    eye: to_node.transform_point3(eye),
                    eye_in_jet: eye,
                }
            });
        bones += head.map_or(0, |h| 1 + usize::from(h.crew.is_some()));
        let tanks = model
            .find_node("fuselage")
            .filter(|&n| nodes[n].bone.is_some() && bones + 2 <= MAX_BONES && has_tanks(model, n))
            .zip(u8::try_from(bones).ok());
        bones += if tanks.is_some() { 2 } else { 0 };
        let mut order = Vec::with_capacity(nodes.len());
        let mut stack: Vec<usize> = (0..nodes.len())
            .filter(|&i| nodes[i].parent.is_none())
            .collect();
        while let Some(i) = stack.pop() {
            order.push(i);
            stack.extend(&model.nodes[i].children);
        }
        let mut links = Vec::new();
        for prefix in ["gear_nose", "gear_main_L", "gear_main_R"] {
            let find = |s: &str| model.find_node(&format!("{prefix}_{s}"));
            if let (Some(upper), Some(lower), Some(knee)) =
                (find("link_a"), find("link_b"), find("knee"))
            {
                let at = |i: usize| model.rest_world_matrix(i).w_axis.truncate();
                let (a, b, k) = (at(upper), at(lower), at(knee));
                let u = (b - a).normalize_or_zero();
                let side = (k - a) - u * (k - a).dot(u);
                let parent = model.nodes[upper]
                    .parent
                    .map_or(Mat4::IDENTITY, |p| model.rest_world_matrix(p));
                links.push(Links {
                    upper,
                    lower,
                    len_upper_m: a.distance(k),
                    len_lower_m: b.distance(k),
                    bend: parent.inverse().transform_vector3(side).normalize_or_zero(),
                });
            }
        }
        Some(Self {
            nodes,
            order,
            links,
            head,
            tanks,
            bones,
        })
    }

    /// Merges a LOD of the model this rig came from into an opaque and a
    /// glass mesh. LODs share the node table, so bone numbers carry over.
    pub fn skin(&self, model: &ModelAsset) -> [Skinned; 2] {
        let mut out = [Skinned::default(), Skinned::default()];
        for (i, (node, src)) in self.nodes.iter().zip(&model.nodes).enumerate() {
            let Some(bone) = node.bone else { continue };
            let head = self.head.filter(|h| h.node == i);
            let bone_of = |v: &MeshVertex| match head {
                Some(h) if h.helmet.distance(Vec3::from(v.position)) < HELMET_RADIUS_M => h.bone,
                _ => bone,
            };
            for prim in &src.primitives {
                let blend = prim
                    .material
                    .and_then(|m| model.materials.get(m))
                    .is_some_and(|m| m.alpha_mode == AlphaMode::Blend);
                let dst = &mut out[usize::from(blend)];
                let base = dst.vertices.len() as u32;
                dst.material = prim.material;
                let first = dst.vertices.len();
                dst.vertices
                    .extend(prim.vertices.iter().map(|v| (*v, bone_of(v))));
                if let Some((h, crew)) = head.and_then(|h| Some((h, h.crew?))) {
                    let on = crew_of(prim, h.eye);
                    for (v, on) in dst.vertices[first..].iter_mut().zip(on) {
                        // The part of the hose at the mask turns with the head.
                        if on && v.1 == bone {
                            v.1 = crew;
                        }
                    }
                }
                if let Some((_, tank)) = self.tanks.filter(|t| t.0 == i) {
                    for (v, side) in dst.vertices[first..].iter_mut().zip(tanks_of(prim)) {
                        v.1 = side.map_or(v.1, |side| tank + side as u8);
                    }
                }
                dst.indices.extend(prim.indices.iter().map(|i| base + i));
            }
        }
        out
    }

    /// The eye point, in the axes of the jet, of a model whose pilot and seat
    /// can be left out ([`AircraftAnim::crew_apart`]).
    pub(crate) fn free_seat(&self) -> Option<Vec3> {
        self.head.filter(|h| h.crew.is_some()).map(|h| h.eye_in_jet)
    }

    /// Bone matrices for `anim`. Hidden parts collapse to a point.
    pub fn pose(&self, anim: &AircraftAnim) -> Pose {
        let world = self.worlds(anim);
        let mut bones = vec![Mat4::ZERO; self.bones];
        for (node, m) in self.nodes.iter().zip(&world) {
            if let Some(b) = node.bone
                && !hidden(node.motion, anim)
            {
                bones[usize::from(b)] = match (node.motion, anim.canopy_off) {
                    (Motion::Canopy, Some((shift, turn))) if anim.ejected => {
                        Mat4::from_rotation_translation(turn, shift) * *m
                    }
                    _ => *m,
                };
            }
        }
        if let Some((h, crew)) = self.head.and_then(|h| Some((h, h.crew?)))
            && !anim.crew_apart
            && !anim.ejected
        {
            bones[usize::from(crew)] = world[h.node];
        }
        if let Some(h) = self.head.filter(|_| !anim.ejected && !anim.crew_apart) {
            let turn = Quat::from_rotation_y(-anim.head_yaw_rad.clamp(-HEAD_YAW_RAD, HEAD_YAW_RAD))
                * Quat::from_rotation_x(
                    -anim
                        .head_pitch_rad
                        .clamp(HEAD_PITCH_RAD.0, HEAD_PITCH_RAD.1),
                );
            bones[usize::from(h.bone)] = world[h.node]
                * Mat4::from_rotation_translation(turn, h.neck)
                * Mat4::from_translation(-h.neck);
        }
        if let Some((node, first)) = self.tanks {
            for (side, gone) in anim.tanks_gone.into_iter().enumerate() {
                if !gone {
                    bones[usize::from(first) + side] = world[node];
                }
            }
        }
        Pose { bones }
    }

    /// Name of the part of each bone, and its matrix in the pose without any
    /// deflection. The pilot's head goes with the fuselage.
    pub(crate) fn rest_bones(&self, model: &ModelAsset) -> Vec<(String, Mat4)> {
        let rest = self.pose(&AircraftAnim::default());
        let mut out: Vec<(String, Mat4)> =
            (rest.bones.into_iter().map(|m| ("pilot".to_owned(), m))).collect();
        for (node, src) in self.nodes.iter().zip(&model.nodes) {
            if let Some(b) = node.bone {
                out[usize::from(b)].0.clone_from(&src.name);
            }
        }
        out
    }

    fn worlds(&self, anim: &AircraftAnim) -> Vec<Mat4> {
        let mut world = vec![Mat4::IDENTITY; self.nodes.len()];
        for &i in &self.order {
            let n = &self.nodes[i];
            let parent = n.parent.map_or(Mat4::IDENTITY, |p| world[p]);
            world[i] = parent * local_matrix(n, anim);
        }
        // Braces and links depend on nodes placed above.
        for (i, n) in self.nodes.iter().enumerate() {
            if let Motion::Brace { aim, length_m, .. } = n.motion {
                let to = (world[aim].w_axis - world[i].w_axis).truncate();
                let stretch = Vec3::new(1.0, 1.0, to.length() / length_m);
                world[i] = aim_z(world[i], to) * Mat4::from_scale(stretch);
            }
        }
        for l in &self.links {
            let a = world[l.upper].w_axis.truncate();
            let b = world[l.lower].w_axis.truncate();
            let parent = self.nodes[l.upper]
                .parent
                .map_or(Mat4::IDENTITY, |p| world[p]);
            let knee = knee_point(
                a,
                b,
                l.len_upper_m,
                l.len_lower_m,
                parent.transform_vector3(l.bend),
            );
            world[l.upper] = aim_z(world[l.upper], knee - a);
            world[l.lower] = aim_z(world[l.lower], knee - b);
        }
        world
    }
}

/// Where two arms of lengths `la` and `lb` from `a` and `b` meet, bent
/// towards `bend`.
fn knee_point(a: Vec3, b: Vec3, la: f32, lb: f32, bend: Vec3) -> Vec3 {
    let d = a.distance(b).max(1e-4);
    let u = (b - a) / d;
    let along = (la * la - lb * lb + d * d) / (2.0 * d);
    let out = (la * la - along * along).max(0.0).sqrt();
    a + u * along + (bend - u * bend.dot(u)).normalize_or_zero() * out
}

/// Turns `m` about its origin so its local `+Z` points along `to`.
fn aim_z(m: Mat4, to: Vec3) -> Mat4 {
    let from = m.z_axis.truncate().normalize_or_zero();
    let to = to.normalize_or_zero();
    if from == Vec3::ZERO || to == Vec3::ZERO {
        return m;
    }
    let origin = m.w_axis;
    let mut out = Mat4::from_quat(Quat::from_rotation_arc(from, to))
        * Mat4::from_cols(m.x_axis, m.y_axis, m.z_axis, Vec4::W);
    out.w_axis = origin;
    out
}

fn hidden(motion: Motion, a: &AircraftAnim) -> bool {
    match motion {
        Motion::Missile(n) => a.missiles_fired >= n,
        Motion::Canopy => a.ejected && a.canopy_off.is_none(),
        Motion::Swing(leg)
        | Motion::Oleo { leg, .. }
        | Motion::Wheel { leg, .. }
        | Motion::Brace { leg, .. }
        | Motion::Link(leg) => leg.deploy(a) <= 0.001,
        Motion::Steer { .. } => a.gear_nose_deploy <= 0.001,
        _ => false,
    }
}

fn local_matrix(n: &RigNode, a: &AircraftAnim) -> Mat4 {
    let (t, r) = n.rest;
    let turned = |angle: f32| {
        let angle = angle + n.brake * a.airbrake_l_rad;
        Mat4::from_rotation_translation(r * Quat::from_rotation_x(angle), t)
    };
    let between = |k: f32| match n.alt {
        Some((t1, r1)) => Mat4::from_rotation_translation(r.slerp(r1, k), t.lerp(t1, k)),
        None => Mat4::from_rotation_translation(r, t),
    };
    // A positive turn about a hinge pointing to port raises the trailing
    // edge and lowers the leading edge.
    match n.motion {
        Motion::Fixed | Motion::Brace { .. } | Motion::Link(_) | Motion::Missile(_) => turned(0.0),
        Motion::FlaperonL => turned(-a.flaperon_l_rad),
        Motion::FlaperonR => turned(-a.flaperon_r_rad),
        Motion::Flap => turned(-0.5 * (a.flaperon_l_rad + a.flaperon_r_rad)),
        Motion::LefL => turned(a.lef_l_rad),
        Motion::LefR => turned(a.lef_r_rad),
        Motion::StabilatorL => turned(-a.stabilator_l_rad),
        Motion::StabilatorR => turned(-a.stabilator_r_rad),
        Motion::CanardL => turned(-a.canard_l_rad),
        Motion::CanardR => turned(-a.canard_r_rad),
        Motion::RoundNozzle(side) => Mat4::from_rotation_translation(r * a.nozzle_turn(side), t),
        // The rudder's hinge points up.
        Motion::Rudder => turned(-a.rudder_rad),
        // The quoted opening is the angle between the two petals.
        Motion::AirbrakeL => turned(0.5 * a.airbrake_l_rad),
        Motion::AirbrakeR => turned(0.5 * a.airbrake_r_rad),
        Motion::AirbrakeTop => turned(a.airbrake_l_rad),
        Motion::Canopy => between(a.canopy_open.clamp(0.0, 1.0)),
        Motion::Petal(side) => between(a.nozzle_on(side)),
        Motion::BaySide => between(a.bay_side_open.clamp(0.0, 1.0)),
        Motion::BayMain => between(a.bay_main_open.clamp(0.0, 1.0)),
        Motion::WingSweep => between(a.wing_sweep.clamp(0.0, 1.0)),
        Motion::NozzleFlap(up, side) => {
            turned(a.nozzle_vector_rad + up * NOZZLE_FLAP_RAD * a.nozzle_on(side))
        }
        Motion::Tailhook => between(a.tailhook_deploy.clamp(0.0, 1.0)),
        Motion::Door(leg) => between(1.0 - smoothstep(DOOR_PHASE, leg.deploy(a))),
        Motion::Swing(leg) => between(1.0 - smoothstep(LEG_PHASE, leg.deploy(a))),
        Motion::Oleo { leg, lift } => {
            let up = r * Vec3::Y * (leg.compress_m(a).max(0.0) * lift);
            Mat4::from_rotation_translation(r, t + up)
        }
        Motion::Steer { flat } => {
            let down = smoothstep(LEG_PHASE, a.gear_nose_deploy);
            let stowed = if flat { FRAC_PI_2 } else { 0.0 };
            let yaw = -a.gear_nose_steer_rad * down + (1.0 - down) * stowed;
            Mat4::from_rotation_translation(r * Quat::from_rotation_y(yaw), t)
        }
        Motion::Wheel { radius_m, .. } => turned(a.wheel_travel_m / radius_m),
    }
}

#[cfg(test)]
mod tests;
