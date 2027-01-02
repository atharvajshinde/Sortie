//! Bending of wings, tailplanes and fins under aerodynamic load.
//!
//! `bones.vert` moves every finished vertex of a hinged jet by where it lies
//! on the airframe, so flaps, missiles and pylons follow the wing that
//! carries them. [`FlexShape::at`] is the same sum for things placed by the
//! CPU, such as lights.

use glam::Vec3;
use sortie_assets::{ModelAsset, ModelNode};

/// How far the tips are bent. Left comes first.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AirframeFlex {
    /// Rise of the wingtips, metres.
    pub wing_m: [f32; 2],
    /// Twist of the wingtips, leading edge up, radians.
    pub twist_rad: [f32; 2],
    /// Rise of the tailplanes' tips, metres.
    pub tail_m: [f32; 2],
    /// Shift of the fins' tips to port, metres. A single fin takes the mean.
    pub fin_m: [f32; 2],
}

/// Where the bending parts of a jet begin and end, in model axes (`+X` port,
/// `+Y` up, `+Z` nose), metres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FlexShape {
    wing_root_x: f32,
    wing_tip_x: f32,
    /// Line the wing twists about.
    wing_axis_z: f32,
    /// Everything behind this is tail. Outboard of the tailplane's root the
    /// line runs aft by `tail_sweep` per metre.
    tail_z: f32,
    tail_sweep: f32,
    tail_root_x: f32,
    tail_tip_x: f32,
    fin_root_y: f32,
    fin_tip_y: f32,
    /// Nothing nearer to the middle belongs to a fin; zero for a single fin.
    fin_min_x: f32,
}

/// A delta's elevons hinge on one line, less than this apart, metres.
const ONE_HINGE_LINE_M: f32 = 0.5;
/// Behind every jet.
const NO_TAIL_Z: f32 = -1.0e3;

/// Aileron hinge to the line the wing twists about.
const AXIS_AHEAD_OF_HINGE_M: f32 = 0.85;

impl FlexShape {
    /// Measures a hinged model. `None` if a surface it needs is missing.
    pub(crate) fn from_model(model: &ModelAsset) -> Option<Self> {
        let find = |name: &str| model.find_node(name);
        let points = |i: usize| {
            let m = model.rest_world_matrix(i);
            let node: &ModelNode = &model.nodes[i];
            node.primitives
                .iter()
                .flat_map(|p| &p.vertices)
                .map(move |v| m.transform_point3(Vec3::from_array(v.position)))
        };
        let least = |i, f: fn(Vec3) -> f32| points(i).map(f).fold(f32::INFINITY, f32::min);
        let most = |i, f: fn(Vec3) -> f32| points(i).map(f).fold(f32::NEG_INFINITY, f32::max);

        let aileron = find("flaperon_L")?;
        let tail = find("stabilator_L")?;
        let twin_rudder = find("rudder_L");
        let rudder = twin_rudder.or_else(|| find("rudder"))?;
        let fuselage = find("fuselage")?;
        let hinge = |i| model.rest_world_matrix(i).w_axis.truncate();
        let tail_root_x = hinge(tail).x;
        // Without a tailplane the "stabilators" are the inner part of the wing.
        let tailless = (hinge(tail).z - hinge(aileron).z).abs() < ONE_HINGE_LINE_M;
        let inboard = if tailless {
            tail
        } else {
            find("flap_L").unwrap_or(aileron)
        };
        let (tail_z, tail_sweep) = if tailless {
            (NO_TAIL_Z, 0.0)
        } else {
            let wing: Vec<Vec3> = points(aileron).chain(points(inboard)).collect();
            tail_line(&wing, &points(tail).collect::<Vec<_>>(), tail_root_x)
        };
        let shape = Self {
            wing_root_x: least(inboard, |p| p.x),
            wing_tip_x: model.empties.contrail_l?.x,
            wing_axis_z: hinge(aileron).z + AXIS_AHEAD_OF_HINGE_M,
            tail_z,
            tail_sweep,
            tail_root_x,
            tail_tip_x: most(tail, |p| p.x),
            fin_root_y: least(rudder, |p| p.y),
            fin_tip_y: points(fuselage)
                .filter(|p| p.z < 0.0)
                .map(|p| p.y)
                .fold(f32::NEG_INFINITY, f32::max),
            fin_min_x: twin_rudder.map_or(0.0, |r| 0.5 * least(r, |p| p.x)),
        };
        let sound = shape.wing_tip_x > shape.wing_root_x + 0.5
            && shape.tail_tip_x > shape.tail_root_x + 0.5
            && shape.fin_tip_y > shape.fin_root_y + 0.5;
        sound.then_some(shape)
    }

    /// `u_flex` of `bones.vert`.
    pub(crate) fn rows(&self, f: &AirframeFlex) -> [[f32; 4]; 5] {
        let [fin_l, fin_r] = self.fins(f);
        [
            [
                self.wing_root_x,
                1.0 / (self.wing_tip_x - self.wing_root_x),
                self.wing_axis_z,
                self.tail_z,
            ],
            [
                self.tail_root_x,
                1.0 / (self.tail_tip_x - self.tail_root_x),
                self.fin_root_y,
                1.0 / (self.fin_tip_y - self.fin_root_y),
            ],
            [f.wing_m[0], f.wing_m[1], f.twist_rad[0], f.twist_rad[1]],
            [f.tail_m[0], f.tail_m[1], fin_l, fin_r],
            [self.fin_min_x, self.tail_sweep, 0.0, 0.0],
        ]
    }

    fn fins(&self, f: &AirframeFlex) -> [f32; 2] {
        if self.fin_min_x > 0.0 {
            f.fin_m
        } else {
            [0.5 * (f.fin_m[0] + f.fin_m[1]); 2]
        }
    }

    /// Where the point `p` of the unbent jet is now.
    pub(crate) fn at(&self, f: &AirframeFlex, p: Vec3) -> Vec3 {
        let side = usize::from(p.x < 0.0);
        let out = p.x.abs();
        let mut q = p;
        if p.z > self.tail_z - self.tail_sweep * (out - self.tail_root_x).max(0.0) {
            let s = ((out - self.wing_root_x) / (self.wing_tip_x - self.wing_root_x)).max(0.0);
            q.y += f.wing_m[side] * cantilever(s)
                + f.twist_rad[side] * s.min(1.0) * (p.z - self.wing_axis_z) * ease_in(s);
        } else {
            let s = ((out - self.tail_root_x) / (self.tail_tip_x - self.tail_root_x)).max(0.0);
            q.y += f.tail_m[side] * cantilever(s);
        }
        if p.z < 0.0 && out >= self.fin_min_x {
            let s = ((p.y - self.fin_root_y) / (self.fin_tip_y - self.fin_root_y)).max(0.0);
            q.x += self.fins(f)[side] * cantilever(s);
        }
        q
    }
}

/// The line between wing and tail: its place at the tailplane's root and how far
/// it runs aft per metre outboard. It is straight across unless the tailplane
/// reaches forward past the back of the wing, as on the F-22 and F-35.
fn tail_line(wing: &[Vec3], tail: &[Vec3], root_x: f32) -> (f32, f32) {
    let sweeps = (0..=30).map(|i| i as f32 * 0.05);
    let fit = |sweep: f32| {
        let level = |p: &Vec3| p.z + sweep * (p.x - root_x).max(0.0);
        let back = wing.iter().map(level).fold(f32::INFINITY, f32::min);
        let front = tail.iter().map(level).fold(f32::NEG_INFINITY, f32::max);
        (sweep, back, front)
    };
    let mut best = fit(0.0);
    for (sweep, back, front) in sweeps.map(fit) {
        if back > front {
            return (front, sweep);
        }
        if back - front > best.1 - best.2 {
            best = (sweep, back, front);
        }
    }
    // They overlap whatever the line. The wing hardly bends that near its root.
    (best.1, best.0)
}

/// Shape of an evenly loaded beam held at `0`; 1 at its end.
fn cantilever(s: f32) -> f32 {
    s * s * (6.0 - 4.0 * s + s * s) / 3.0
}

/// Keeps the twist from starting with a crease at the root.
fn ease_in(s: f32) -> f32 {
    (4.0 * s).min(1.0)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use sortie_assets::load_glb_without_images;

    use super::*;

    const JETS: [&str; 7] = ["f16c", "f15c", "fa18c", "f22a", "f35a", "tejas", "xf15"];

    fn jet(id: &str) -> (ModelAsset, FlexShape) {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../data/aircraft/{id}/{id}_high_lod0.glb"));
        let model = load_glb_without_images(&path).expect("baked model");
        let shape = FlexShape::from_model(&model).expect("shape");
        (model, shape)
    }

    fn pulled() -> AirframeFlex {
        AirframeFlex {
            wing_m: [0.2, 0.1],
            twist_rad: [-0.03, -0.03],
            tail_m: [-0.05, 0.05],
            fin_m: [0.05, -0.05],
        }
    }

    #[test]
    fn every_jet_has_wings_a_tail_and_fins_that_bend() {
        for id in JETS {
            let (model, shape) = jet(id);
            let tip = model.empties.contrail_l.expect("tip");
            let rest = shape.at(&AirframeFlex::default(), tip);
            assert_eq!(rest, tip, "{id}: unbent jets keep their shape");
            let f = AirframeFlex {
                wing_m: [0.2, 0.0],
                ..AirframeFlex::default()
            };
            assert!((shape.at(&f, tip).y - tip.y - 0.2).abs() < 1e-3, "{id}");
            let other = model.empties.contrail_r.expect("tip");
            assert_eq!(shape.at(&f, other), other, "{id}");
        }
    }

    #[test]
    fn only_the_stealth_jets_need_a_slanted_line_before_the_tail() {
        for id in JETS {
            let (_, shape) = jet(id);
            let slanted = shape.tail_sweep > 0.0;
            assert_eq!(slanted, ["f22a", "f35a"].contains(&id), "{id}: {shape:?}");
        }
    }

    #[test]
    fn the_body_the_pilot_and_the_wheels_stay_put() {
        for id in JETS {
            let (model, shape) = jet(id);
            let e = &model.empties;
            let wheels = e.wheel_contacts.iter().map(|(_, p)| *p);
            for p in wheels.chain([e.eye_point_cockpit, e.cg]) {
                let moved = shape.at(&pulled(), p).distance(p);
                assert!(moved < 0.004, "{id}: {p} moved {moved} m");
            }
        }
    }

    /// Vertices next to each other must stay so: the longest edge of the
    /// fuselage mesh may not stretch by more than the slope of the bend.
    #[test]
    fn bending_tears_nothing_apart() {
        for id in JETS {
            let (model, shape) = jet(id);
            let f = pulled();
            for name in ["fuselage", "flaperon_L", "lef_L", "stabilator_L"] {
                let Some(i) = model.find_node(name) else {
                    continue;
                };
                let m = model.rest_world_matrix(i);
                for prim in &model.nodes[i].primitives {
                    let at = |k: u32| {
                        let v = prim.vertices[k as usize].position;
                        m.transform_point3(Vec3::from_array(v))
                    };
                    for t in prim.indices.as_chunks::<3>().0 {
                        let (a, b) = (at(t[0]), at(t[1]));
                        let shift = (shape.at(&f, a) - a).distance(shape.at(&f, b) - b);
                        assert!(
                            shift < 0.16 * a.distance(b) + 0.003,
                            "{id} {name}: {a} {b} parted by {shift} m"
                        );
                    }
                }
            }
        }
    }
}
