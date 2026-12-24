//! What a jet cannot pass through: the buildings, fences and vehicles of an
//! airbase and the jets parked there.
//!
//! Jet and obstacles are boxes. A tick's movement is swept, so a fast jet
//! cannot jump over a thin wall. A contact is an impulse at the point of
//! touch, so a jet that catches a wingtip turns about it. Everything here
//! follows from the aircraft's state alone: a client that flies a tick again
//! gets what the server got.

mod hull_table;

use glam::{DMat3, DQuat, DVec2, DVec3};
use sortie_core::airfield::{PARKED_STANDS, stand_m};
use sortie_core::solids::{PARKED_TURN_RAD, Solid, base};

use crate::aircraft::{AircraftSpec, AircraftState};
use crate::damage::DamageState;
use crate::frames;
use crate::gear::Pavement;
use crate::gun::HitPart;

/// How far a parked jet's struts are pressed in.
const SQUAT_M: f64 = 0.06;
/// Nothing on a base is higher than this above the ground.
const HIGHEST_M: f64 = 60.0;
/// Part of the speed with which a jet bounces off (estimated: it crumples).
const BOUNCE: f64 = 0.05;
/// Friction of metal on metal or concrete (estimated).
const RUB: f64 = 0.4;
/// Room left between two things that touched, metres.
const GAP_M: f64 = 0.001;
/// How fast two overlapping things are pushed apart, metres per tick.
const PUSH_M: f64 = 0.02;
/// Contacts looked at in one tick.
const CONTACTS: usize = 6;

/// Slower than this a touch only scratches the paint, m/s (estimated).
const SCRATCH_MPS: f64 = 0.7;
/// A wing or tail that hits something this much faster is gone (estimated).
const SHEAR_MPS: f64 = 13.0;
/// The same for the body, which ends the jet (estimated).
const CRUSH_MPS: f64 = 16.0;
/// At this speed nothing is left that could still move (estimated).
const WRECK_MPS: f64 = 20.0;

/// One box of a jet, in body axes (forward, right, down) from its centre of
/// gravity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HullBox {
    /// What is hurt when it hits something.
    pub part: HitPart,
    /// Its middle, metres.
    pub centre_m: [f64; 3],
    /// Half its size, metres.
    pub half_m: [f64; 3],
}

/// The outside of a kind of jet as boxes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hull {
    /// The `id` in the jet's data file.
    pub id: &'static str,
    /// The tailplane begins here; farther aft a wing box is the tail.
    pub tail_from_m: f64,
    /// Its boxes.
    pub boxes: &'static [HullBox],
}

impl Hull {
    /// The hull of a kind of jet; one that has none gets the F-16C's.
    pub fn of(spec: &AircraftSpec) -> &'static Self {
        let known = hull_table::HULLS.iter().find(|h| h.id == spec.id);
        known.unwrap_or(&hull_table::HULLS[0])
    }

    /// Distance from the centre of gravity to its farthest corner, metres.
    pub fn reach_m(&self) -> f64 {
        let corner = |b: &HullBox| {
            let (c, h) = (DVec3::from(b.centre_m), DVec3::from(b.half_m));
            (c.abs() + h).length()
        };
        self.boxes.iter().map(corner).fold(0.0, f64::max)
    }
}

/// A box somewhere in the world, NED metres.
#[derive(Debug, Clone, Copy)]
struct WorldBox {
    centre: DVec3,
    axes: DMat3,
    half: DVec3,
}

impl WorldBox {
    fn corners(&self) -> [DVec3; 8] {
        std::array::from_fn(|k| {
            let sign = |bit: usize| if k >> bit & 1 == 1 { 1.0 } else { -1.0 };
            self.centre + self.axes * (self.half * DVec3::new(sign(0), sign(1), sign(2)))
        })
    }

    /// Half its extent along a direction.
    fn along(&self, dir: DVec3) -> f64 {
        (self.axes.transpose() * dir).abs().dot(self.half)
    }

    /// The point of the box nearest to `p`.
    fn nearest(&self, p: DVec3) -> DVec3 {
        let local = self.axes.transpose() * (p - self.centre);
        self.centre + self.axes * local.clamp(-self.half, self.half)
    }

    /// The middle of what its corners farthest along `dir` touch of `other`.
    fn touch(&self, dir: DVec3, other: &Self) -> DVec3 {
        const FLAT_M: f64 = 0.05;
        let corners = self.corners();
        let far = corners.iter().map(|c| c.dot(dir)).fold(f64::MIN, f64::max);
        let (sum, n) = (corners.iter().filter(|c| c.dot(dir) > far - FLAT_M))
            .fold((DVec3::ZERO, 0.0), |(s, n), c| {
                (s + other.nearest(*c), n + 1.0)
            });
        sum / n
    }
}

/// Where a moving box meets a standing one.
#[derive(Debug, Clone, Copy)]
struct Meeting {
    /// Part of the way at which they touch; 0 if they already overlap.
    at: f64,
    /// Away from the standing box.
    normal: DVec3,
    /// How far they overlap at the start.
    depth_m: f64,
    /// Where they touch.
    point: DVec3,
}

/// Sweeps `moving` by `way` against `still`: separating axes, each with the
/// part of the way during which the two overlap along it.
fn sweep(moving: &WorldBox, way: DVec3, still: &WorldBox) -> Option<Meeting> {
    let apart = moving.centre - still.centre;
    let (mut enter, mut leave) = (f64::MIN, f64::INFINITY);
    let mut first = (DVec3::ZERO, 0usize);
    let mut least = (f64::INFINITY, DVec3::ZERO, 0usize);
    let faces = (0..3)
        .map(|i| (still.axes.col(i), 0))
        .chain((0..3).map(|i| (moving.axes.col(i), 1)));
    let edges = (0..9).filter_map(|k| {
        let axis = still.axes.col(k / 3).cross(moving.axes.col(k % 3));
        (axis.length_squared() > 1e-4).then(|| (axis.normalize(), 2))
    });
    for (axis, kind) in faces.chain(edges) {
        let reach = moving.along(axis) + still.along(axis);
        let (at, by) = (apart.dot(axis), way.dot(axis));
        let away = axis * at.signum();
        if at.abs() >= reach {
            if at * by >= 0.0 {
                return None;
            }
            let t = (at.abs() - reach) / by.abs();
            // An edge must win clearly against a face, or they would flicker.
            if t > enter + if kind == 2 { 1e-6 } else { 0.0 } {
                enter = t;
                first = (away, kind);
            }
            leave = leave.min((at.abs() + reach) / by.abs());
        } else {
            let depth = reach - at.abs();
            if depth < least.0 * if kind == 2 { 0.95 } else { 1.0 } {
                least = (depth, away, kind);
            }
            if by.abs() > 1e-12 {
                leave = leave.min((reach - at * by.signum()) / by.abs());
            }
        }
        if enter > 1.0 || enter > leave {
            return None;
        }
    }
    let (at, normal, kind, depth_m) = if enter >= 0.0 {
        (enter, first.0, first.1, 0.0)
    } else {
        (0.0, least.1, least.2, least.0)
    };
    let there = WorldBox {
        centre: moving.centre + way * at,
        ..*moving
    };
    let point = if kind == 1 {
        still.touch(normal, &there)
    } else {
        there.touch(-normal, still)
    };
    Some(Meeting {
        at,
        normal,
        depth_m,
        point,
    })
}

/// The hardest touch of one tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Impact {
    /// Speed at which the jet ran into the thing, m/s.
    pub speed_mps: f64,
    /// Part of the jet that hit it.
    pub part: HitPart,
    /// Where, NED metres.
    pub pos_ned_m: DVec3,
}

impl Impact {
    /// How hard it was for a part that breaks at `breaks_mps`, 0 to 1.
    fn share(&self, breaks_mps: f64) -> f64 {
        ((self.speed_mps - SCRATCH_MPS).max(0.0) / breaks_mps).powi(2)
    }

    /// Whether it did more than scratch the paint.
    pub fn hurts(&self) -> bool {
        self.speed_mps > SCRATCH_MPS
    }

    /// What it does to the parts of the aircraft. A client works this out as
    /// the server does.
    fn bend(&self, state: &mut AircraftState) {
        let less = |health: &mut f64, by: f64| *health = (*health - by).max(0.0);
        let sheared = self.share(SHEAR_MPS);
        match self.part {
            HitPart::WingLeft => less(&mut state.health.wing_l, sheared),
            HitPart::WingRight => less(&mut state.health.wing_r, sheared),
            HitPart::Stabilator => {
                let on_jet = state.att.conjugate() * (self.pos_ned_m - state.pos_ned_m);
                state.health.hurt_tail(on_jet.y, sheared);
            }
            HitPart::Fin => less(&mut state.health.fin, sheared),
            HitPart::Engine => less(&mut state.engine.health, self.share(CRUSH_MPS)),
            HitPart::Fuselage | HitPart::Cockpit => {}
        }
        state.gear.crashed |= self.speed_mps > WRECK_MPS;
    }

    /// What it does to the airframe as a whole, which only the machine that
    /// decides about damage works out.
    pub fn harm(&self, damage: &mut DamageState) {
        if damage.destroyed || !self.hurts() {
            return;
        }
        let body = matches!(
            self.part,
            HitPart::Fuselage | HitPart::Cockpit | HitPart::Engine
        );
        let share = self.share(CRUSH_MPS);
        let by = if body { share } else { 0.4 * share };
        damage.airframe_hp = (damage.airframe_hp - by).max(0.0);
        // Fuel is in the wings and the body (estimated).
        if by > 0.06 {
            damage.fuel_leak_kg_s += 4.0 * by;
        }
        damage.flcs_degraded |= !body && self.share(SHEAR_MPS) > 0.35;
        damage.hits_taken += 1;
    }
}

/// A box that stands in the world, without its height above the sea.
#[derive(Debug, Clone, Copy)]
struct Standing {
    /// North and east, metres.
    at: DVec2,
    axes: DMat3,
    half: DVec3,
    /// Its middle above the ground.
    middle_m: f64,
    /// Half its longest line.
    reach_m: f64,
}

/// Everything solid on an airbase.
#[derive(Debug, Clone, Default)]
pub struct Solids {
    boxes: Vec<Standing>,
    /// North, east and heading of the parked jets.
    parked: Vec<(DVec2, f64)>,
    /// A circle round everything: north and east of its middle, and radius.
    around: (DVec2, f64),
}

impl Solids {
    /// The base beside this runway.
    pub fn of(field: &Pavement) -> Self {
        let place = |(across, along): (f64, f64)| {
            let [x, z] = field.world_xz(across, along);
            DVec2::new(-z, x)
        };
        let stand = |s: Solid| {
            // Across is the box's x, along its y, and z points down.
            let (sin, cos) = (field.heading_rad + s.turn_rad).sin_cos();
            let half_height = 0.5 * (s.height_m.1 - s.height_m.0);
            let half = DVec3::new(s.half_m.0, s.half_m.1, half_height);
            Standing {
                at: place(s.centre_m),
                axes: DMat3::from_cols(
                    DVec3::new(-sin, cos, 0.0),
                    DVec3::new(cos, sin, 0.0),
                    DVec3::Z,
                ),
                half,
                middle_m: 0.5 * (s.height_m.0 + s.height_m.1),
                reach_m: half.length(),
            }
        };
        let boxes: Vec<Standing> = base().into_iter().map(stand).collect();
        let parked: Vec<_> = (PARKED_STANDS.iter())
            .map(|s| (place(stand_m(*s)), field.heading_rad + PARKED_TURN_RAD))
            .collect();
        let ats = || boxes.iter().map(|b| b.at).chain(parked.iter().map(|p| p.0));
        let middle = ats().sum::<DVec2>() / ats().count().max(1) as f64;
        // Large enough for half the longest building or jet at the edge.
        let radius = ats().map(|a| a.distance(middle)).fold(0.0, f64::max) + 40.0;
        Self {
            boxes,
            parked,
            around: (middle, radius),
        }
    }

    /// The obstacles that this jet could touch on its way.
    fn near<F>(&self, spec: &AircraftSpec, at: DVec3, reach_m: f64, ground_m: &F) -> Vec<WorldBox>
    where
        F: Fn(f64, f64) -> f64,
    {
        let mut out = Vec::new();
        for b in &self.boxes {
            if b.at.distance(at.truncate()) < reach_m + b.reach_m {
                let ground = ground_m(b.at.y, -b.at.x);
                out.push(WorldBox {
                    centre: b.at.extend(-(ground + b.middle_m)),
                    axes: b.axes,
                    half: b.half,
                });
            }
        }
        // The others in the squadron fly what this pilot flies.
        let hull = Hull::of(spec);
        for (place, heading) in &self.parked {
            if place.distance(at.truncate()) < reach_m + hull.reach_m() {
                let height = spec.gear.main_l.contact_body_m[2] - SQUAT_M;
                let ground = ground_m(place.y, -place.x);
                let att = frames::quat_from_euler_ned(*heading, 0.0, 0.0);
                out.extend(hull_at(hull, place.extend(-(ground + height)), att));
            }
        }
        out
    }

    /// Stops a jet that ran into something in the last tick, which it began
    /// at `from_ned_m`, and bends what hit it. `None` if it touched nothing.
    pub fn stop<F>(
        &self,
        spec: &AircraftSpec,
        state: &mut AircraftState,
        from_ned_m: DVec3,
        ground_m: &F,
    ) -> Option<Impact>
    where
        F: Fn(f64, f64) -> f64,
    {
        let hull = Hull::of(spec);
        let reach = hull.reach_m() + from_ned_m.distance(state.pos_ned_m);
        let away = self.around.0.distance(from_ned_m.truncate());
        if self.boxes.is_empty() || state.agl_m > HIGHEST_M || away > self.around.1 + reach {
            return None;
        }
        let near = self.near(spec, from_ned_m, reach, ground_m);
        if near.is_empty() {
            return None;
        }
        let mut hardest: Option<Impact> = None;
        for _ in 0..CONTACTS {
            let way = state.pos_ned_m - from_ned_m;
            let mut found: Option<(Meeting, &HullBox)> = None;
            for (part, moving) in hull.boxes.iter().zip(hull_at(hull, from_ned_m, state.att)) {
                let far = moving.half.length() + way.length();
                for still in &near {
                    let gap = moving.centre.distance(still.centre);
                    if gap > far + still.half.length() {
                        continue;
                    }
                    let Some(m) = sweep(&moving, way, still) else {
                        continue;
                    };
                    // The first touch, or the deepest of those under way.
                    let sooner =
                        |f: &Meeting| m.at < f.at || (m.at == f.at && m.depth_m > f.depth_m);
                    if found.as_ref().is_none_or(|(f, _)| sooner(f)) {
                        found = Some((m, part));
                    }
                }
            }
            let Some((m, part)) = found else { break };
            let arm = m.point - (from_ned_m + way * m.at);
            let speed_mps = bounce(spec, state, arm, m.normal);
            // Takes back the way into the obstacle and leaves the way along it.
            let into = (-way.dot(m.normal)).max(0.0) * (1.0 - m.at);
            state.pos_ned_m += m.normal * (into + m.depth_m.min(PUSH_M) + GAP_M);
            if hardest.is_none_or(|h| speed_mps > h.speed_mps) {
                let on_jet = state.att.conjugate() * arm;
                let wing = matches!(part.part, HitPart::WingLeft | HitPart::WingRight);
                hardest = Some(Impact {
                    speed_mps,
                    part: if wing && on_jet.x < hull.tail_from_m {
                        HitPart::Stabilator
                    } else {
                        part.part
                    },
                    pos_ned_m: m.point,
                });
            }
        }
        if let Some(h) = hardest {
            h.bend(state);
        }
        hardest
    }
}

/// The boxes of a jet at a place, NED metres.
fn hull_at(hull: &'static Hull, pos: DVec3, att: DQuat) -> impl Iterator<Item = WorldBox> {
    let axes = DMat3::from_quat(att);
    hull.boxes.iter().map(move |b| WorldBox {
        centre: pos + axes * DVec3::from(b.centre_m),
        axes,
        half: DVec3::from(b.half_m),
    })
}

/// Changes the jet's movement by the push of a contact at `arm` from its
/// centre of gravity. Returns how fast it ran in, m/s.
fn bounce(spec: &AircraftSpec, state: &mut AircraftState, arm: DVec3, normal: DVec3) -> f64 {
    let mass = state.total_mass_kg(spec);
    let inertia = DVec3::from(spec.mass.inertia_kg_m2) * (mass / spec.mass.inertia_ref_mass_kg);
    let (att, back) = (state.att, state.att.conjugate());
    // Turning that an impulse of 1 N s along `dir` makes, body rad/s.
    let turn = |dir: DVec3| (back * arm.cross(dir)) / inertia;
    // Change of the speed of the point along `dir` for the same impulse.
    let give = |dir: DVec3| 1.0 / mass + (att * turn(dir)).cross(arm).dot(dir);
    let speed = |s: &AircraftState| s.vel_ned_mps + (s.att * s.omega_body_rad_s).cross(arm);
    let into = -speed(state).dot(normal);
    if into <= 0.0 {
        return 0.0;
    }
    let push = |state: &mut AircraftState, dir: DVec3, impulse: f64| {
        state.vel_ned_mps += dir * (impulse / mass);
        state.omega_body_rad_s += turn(dir) * impulse;
    };
    let hard = (1.0 + BOUNCE) * into / give(normal);
    push(state, normal, hard);
    let v = speed(state);
    let along = v - normal * v.dot(normal);
    let slip = along.length();
    if slip > 1e-6 {
        let dir = -along / slip;
        push(state, dir, (RUB * hard).min(slip / give(dir)));
    }
    into
}

#[cfg(test)]
mod tests;
