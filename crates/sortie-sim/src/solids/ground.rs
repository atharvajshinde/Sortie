//! The jet against the ground, against trees and in water.
//!
//! The points that stand out from it meet the ground one after the other, each with an
//! impulse at the point of touch, so a jet that lands on its tail slams its
//! nose down and one that drags a wingtip turns. The wheels have their own
//! springs (see [`crate::gear`]).

use std::fmt::Debug;

use glam::{DMat3, DVec3};

use super::{Hull, HullBox, Impact, RUB, WorldBox, bounce, give, hull_at, push, speed_at, sweep};
use crate::aircraft::{AircraftSpec, AircraftState};
use crate::breakup;
use crate::gun::HitPart;
use crate::{GRAVITY_MPS2, SIM_DT_S};

/// Friction of a jet that slides over grass and earth, which it ploughs up
/// (estimated).
const PLOUGH: f64 = 0.6;
/// Friction of a broken jet, whose torn edges dig in: one that hits at 220 m/s
/// slides for about 1.5 km (estimated).
const DIG: f64 = 1.3;
/// Contacts with the ground looked at in one tick, and how often.
const CORNERS: usize = 12;
const ROUNDS: usize = 3;
/// How deep a corner may rest in the ground, and how far it may be found in it
/// before the whole jet is lifted at once, metres.
const REST_M: f64 = 0.02;
const DEEP_M: f64 = 0.3;
/// On its back, faster than this, the canopy gives way, m/s (estimated).
const ROLLED_OVER_MPS: f64 = 3.0;

/// Thickness of a trunk, metres, and the share of the tree's height up to
/// which it is wood and not twigs (estimated).
const TRUNK_HALF_M: f64 = 0.2;
const TRUNK_SHARE: f64 = 0.8;
/// Slower than this a trunk holds, m/s (estimated).
const TRUNK_HOLDS_MPS: f64 = 8.0;
/// Impulse that breaks a trunk, N s, and the wood that must be thrown aside, kg
/// (estimated).
const TRUNK_BREAKS_NS: f64 = 2_000.0;
const TRUNK_THROWN_KG: f64 = 250.0;
/// How hard a tree is to a jet, beside concrete (estimated): a wing is torn off
/// at 52 m/s and the body breaks at 64.
const WOOD: f64 = 0.25;
/// Trees are not looked for higher than this above the ground, metres.
const TREES_M: f64 = 45.0;

/// Water, kg/m³.
const WATER_KG_M3: f64 = 1_000.0;
/// Drag of a box in water along, across and down through the jet (estimated;
/// the slices of a body shelter each other).
const WATER_CD: DVec3 = DVec3::new(0.15, 0.3, 0.5);
/// Lift of the front of the hull in the water at speed, on its bottom (estimated).
const SKIM_CL: f64 = 0.10;
/// Share of its weight that the water carries once a jet is full of it, and
/// how much more before (estimated).
const FLOATS: f64 = 0.985;
const DRY_FLOATS: f64 = 0.9;
/// An engine this ill never runs. What is left below counts how far a jet in
/// the water has filled up, which takes this long, seconds (estimated).
const DEAD_ENGINE: f64 = 0.05;
const FILLS_S: f64 = 14.0;
/// How much more than sliding over earth it hurts to be stopped by water along
/// the surface, and to fall flat into it (estimated: 18 m/s downwards break the
/// jet, and so do 98 m/s along the surface).
const WATER_TEARS: f64 = 2.5;
const WATER_SLAMS: f64 = 75.0;
/// Sinking slower than this is no fall, m/s.
const SLAM_MPS: f64 = 2.0;
/// With the canopy this deep the jet is lost, metres.
const DROWNED_M: f64 = 1.0;
/// A wreck this deep has gone for good, metres.
pub const SUNK_M: f64 = 12.0;

/// A tree as a jet meets it, in the render world's axes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TreeTrunk {
    /// Foot, metres: east, up, south.
    pub base_m: DVec3,
    /// Height, metres.
    pub height_m: f64,
}

/// What covers the ground of a map. Server and client must agree about it.
pub trait GroundCover: Debug + Send + Sync {
    /// Whether the render world's `(x, z)` is water.
    fn is_water(&self, x_m: f64, z_m: f64) -> bool;
    /// The trees within `reach_m` of `(x, z)`.
    fn trees_near(
        &self,
        x_m: f64,
        z_m: f64,
        reach_m: f64,
        ground_m: &dyn Fn(f64, f64) -> f64,
        out: &mut Vec<TreeTrunk>,
    );
}

/// Whether there is water under the jet.
pub(super) fn over_water(cover: Option<&dyn GroundCover>, at: DVec3) -> bool {
    cover.is_some_and(|c| c.is_water(at.y, -at.x))
}

/// The harder of two touches, with the wear of both.
pub(super) fn harder(a: Option<Impact>, b: Impact) -> Option<Impact> {
    Some(match a {
        Some(a) if a.speed_mps >= b.speed_mps => Impact {
            rubbed_j_per_kg: a.rubbed_j_per_kg + b.rubbed_j_per_kg,
            ..a
        },
        Some(a) => Impact {
            rubbed_j_per_kg: a.rubbed_j_per_kg + b.rubbed_j_per_kg,
            ..b
        },
        None => b,
    })
}

/// Points this close to the ground bear a jet that lies on it, metres.
const BEARS_M: f64 = 0.10;

/// Whether the hull lies on points all round its middle, so that it cannot tip
/// over any more.
pub fn lies_firmly<F>(spec: &AircraftSpec, state: &AircraftState, ground_m: &F) -> bool
where
    F: Fn(f64, f64) -> f64,
{
    let mut ways: Vec<f64> = Vec::new();
    for p in breakup::outline(spec, state.torn) {
        let arm = state.att * p.at_m;
        let at = state.pos_ned_m + arm;
        if ground_m(at.y, -at.x) + at.z > -BEARS_M {
            ways.push(arm.y.atan2(arm.x));
        }
    }
    ways.sort_by(f64::total_cmp);
    let (Some(first), Some(last)) = (ways.first(), ways.last()) else {
        return false;
    };
    let round = first + std::f64::consts::TAU - last;
    let widest = ways.windows(2).map(|w| w[1] - w[0]).fold(round, f64::max);
    widest <= std::f64::consts::PI
}

/// More than this is a blow, and [`Impact`] counts what it breaks, g.
const FELT_G: f64 = 3.0;

/// The ground or the water carries the jet now, and the pilot feels it.
fn feel_push(state: &mut AircraftState, before_mps: DVec3) {
    let push = state.att.inverse() * (state.vel_ned_mps - before_mps);
    state.nz_g += (-push.z / (SIM_DT_S * GRAVITY_MPS2)).clamp(0.0, FELT_G);
}

/// Stops the hull at the ground.
pub(super) fn scrape<F>(
    spec: &AircraftSpec,
    state: &mut AircraftState,
    ground_m: &F,
) -> Option<Impact>
where
    F: Fn(f64, f64) -> f64,
{
    let hull = Hull::of(spec);
    let mass = state.total_mass_kg(spec);
    let ground = |p: DVec3| ground_m(p.y, -p.x);
    let above_m = -state.pos_ned_m.z - ground(state.pos_ned_m);
    // Slopes up to 45 degrees reach the wings from here.
    if above_m > 1.8 * hull.reach_m() {
        return None;
    }
    // Points in the ground, as arms from the centre of gravity.
    let mut found: Vec<(f64, DVec3, breakup::Edge)> = Vec::new();
    for p in breakup::outline(spec, state.torn) {
        let arm = state.att * p.at_m;
        let at = state.pos_ned_m + arm;
        let depth = ground(at) + at.z;
        if depth > 0.0 {
            found.push((depth, arm, p));
        }
    }
    if found.is_empty() {
        return None;
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found.truncate(CORNERS);
    let under = state.pos_ned_m + found[0].1;
    let step = 2.0;
    let slope = |d: DVec3| (ground(under + d * step) - ground(under - d * step)) / (2.0 * step);
    // Up is -z.
    let normal = DVec3::new(-slope(DVec3::X), -slope(DVec3::Y), -1.0).normalize();
    let rub = match (state.gear.crashed, state.gear.soft_ground) {
        (true, _) => DIG,
        (_, true) => PLOUGH,
        _ => RUB,
    };

    let before = state.vel_ned_mps;
    let mut hardest: Option<Impact> = None;
    for _ in 0..ROUNDS {
        for (_, arm, edge) in &found {
            if edge.section.is_some_and(|s| state.torn.has(s)) {
                continue;
            }
            let was = (state.vel_ned_mps, state.omega_body_rad_s);
            let (speed_mps, rubbed_j) = bounce(spec, state, *arm, normal, rub);
            if speed_mps <= 0.0 {
                continue;
            }
            if let Some(s) = edge.section
                && speed_mps > breakup::breaks_at_mps(s)
            {
                // What gives way pushes the rest less.
                breakup::tear(spec, state, s);
                state.vel_ned_mps = was.0.lerp(state.vel_ned_mps, breakup::TEARING_PUSHES);
                state.omega_body_rad_s =
                    was.1.lerp(state.omega_body_rad_s, breakup::TEARING_PUSHES);
            }
            hardest = harder(
                hardest,
                Impact {
                    speed_mps,
                    rubbed_j_per_kg: rubbed_j / mass,
                    part: hull.part_at(edge.part, *arm, state),
                    pos_ned_m: state.pos_ned_m + *arm,
                },
            );
        }
    }
    feel_push(state, before);
    breakup::jolt(spec, state, before);

    // Broken parts do not hold the rest up any more.
    let holds = |e: &breakup::Edge| e.section.is_none_or(|s| !state.torn.has(s));
    let depth = (found.iter().find(|f| holds(&f.2))).map_or(0.0, |f| f.0);
    let lift = (depth - DEEP_M).max(((depth - REST_M) * 0.2).clamp(0.0, 0.03));
    state.pos_ned_m += normal * lift;

    let on_its_back = (state.att * DVec3::Z).z < -0.3;
    let hit = hardest.unwrap_or(Impact {
        speed_mps: 0.0,
        rubbed_j_per_kg: 0.0,
        part: HitPart::Fuselage,
        pos_ned_m: under,
    });
    if on_its_back && state.vel_ned_mps.length() > ROLLED_OVER_MPS {
        state.gear.crashed = true;
    }
    Some(hit)
}

/// Stops the jet at slender trunks and breaks thicker ones off at speed.
pub(super) fn fell_trees<F>(
    cover: &dyn GroundCover,
    spec: &AircraftSpec,
    state: &mut AircraftState,
    from_ned_m: DVec3,
    ground_m: &F,
) -> Option<Impact>
where
    F: Fn(f64, f64) -> f64,
{
    if state.agl_m > TREES_M {
        return None;
    }
    let hull = Hull::of(spec);
    let way = state.pos_ned_m - from_ned_m;
    let mut trees = Vec::new();
    let reach = hull.reach_m() + way.length();
    cover.trees_near(from_ned_m.y, -from_ned_m.x, reach, ground_m, &mut trees);
    let mut hardest = None;
    for t in &trees {
        let half = 0.5 * TRUNK_SHARE * t.height_m;
        let trunk = WorldBox {
            centre: DVec3::new(-t.base_m.z, t.base_m.x, -(t.base_m.y + half)),
            axes: DMat3::IDENTITY,
            half: DVec3::new(TRUNK_HALF_M, TRUNK_HALF_M, half),
        };
        let mut first: Option<(super::Meeting, &HullBox)> = None;
        let mut inside = false;
        for (part, b) in hull.boxes.iter().zip(hull_at(hull, from_ned_m, state.att)) {
            if breakup::is_gone(spec, state.torn, part) {
                continue;
            }
            if let Some(m) = sweep(&b, way, &trunk) {
                inside |= m.depth_m > 0.0;
                if first.as_ref().is_none_or(|(f, _)| m.at < f.at) {
                    first = Some((m, part));
                }
            }
        }
        let Some((m, part)) = first else { continue };
        let arm = m.point - (from_ned_m + way * m.at);
        let level = DVec3::new(m.normal.x, m.normal.y, 0.0);
        let normal = level.normalize_or(m.normal);
        let into = -speed_at(state, arm).dot(normal);
        if into > TRUNK_HOLDS_MPS {
            // One tree hits once, not again with every box behind the first.
            if inside {
                continue;
            }
            let most = into / give(spec, state, arm, normal);
            let impulse = (TRUNK_BREAKS_NS + TRUNK_THROWN_KG * into).min(most);
            push(spec, state, arm, normal, impulse);
        } else {
            bounce(spec, state, arm, normal, RUB);
            let back = (-way.dot(normal)).max(0.0) * (1.0 - m.at);
            state.pos_ned_m += normal * (back + m.depth_m.min(super::PUSH_M) + super::GAP_M);
        }
        let hit = Impact {
            speed_mps: into.max(0.0) * WOOD,
            rubbed_j_per_kg: 0.0,
            part: hull.part_at(part.part, arm, state),
            pos_ned_m: m.point,
        };
        hit.bend(spec, state);
        hardest = harder(hardest, hit);
    }
    hardest
}

/// Brakes and carries a jet in water, which floods it.
pub(super) fn wade<F>(
    spec: &AircraftSpec,
    state: &mut AircraftState,
    ground_m: &F,
) -> Option<Impact>
where
    F: Fn(f64, f64) -> f64,
{
    let hull = Hull::of(spec);
    let mass = state.total_mass_kg(spec);
    let surface_m = ground_m(state.pos_ned_m.y, -state.pos_ned_m.x);
    let before = state.vel_ned_mps;
    let dry = (state.engine.health / DEAD_ENGINE).clamp(0.0, 1.0);
    let floats = if state.gear.crashed {
        FLOATS
    } else {
        FLOATS + DRY_FLOATS * dry
    };
    let volume = |b: &HullBox| b.half_m.iter().product::<f64>();
    let torn = state.torn;
    let left = |b: &&HullBox| !breakup::is_gone(spec, torn, b);
    let whole: f64 = hull.boxes.iter().filter(left).map(volume).sum();
    let mut lowest: Option<(f64, DVec3, HitPart)> = None;
    for (part, b) in hull
        .boxes
        .iter()
        .zip(hull_at(hull, state.pos_ned_m, state.att))
    {
        if breakup::is_gone(spec, torn, part) {
            continue;
        }
        let reach = b.along(DVec3::Z);
        let wet = ((surface_m - (-b.centre.z - reach)) / (2.0 * reach)).clamp(0.0, 1.0);
        if wet <= 0.0 {
            continue;
        }
        let arm = b.centre - state.pos_ned_m;
        let flow = b.axes.transpose() * speed_at(state, arm);
        let depth = surface_m + b.centre.z + reach;
        if let Some(s) = breakup::section_of(spec, part)
            && wet > 0.3
            && breakup::water_tears(flow)
        {
            breakup::tear(spec, state, s);
        }
        if lowest.is_none_or(|l| depth > l.0) {
            lowest = Some((depth, b.centre, hull.part_at(part.part, arm, state)));
        }
        let h = b.half;
        let face = DVec3::new(h.y * h.z, h.x * h.z, h.x * h.y) * 4.0;
        for (i, axis) in [DVec3::X, DVec3::Y, DVec3::Z].into_iter().enumerate() {
            let v = flow[i];
            if v.abs() < 1e-6 {
                continue;
            }
            let dir = b.axes * axis * -v.signum();
            let drag_n = 0.5 * WATER_KG_M3 * WATER_CD[i] * face[i] * wet * flow.length() * v.abs();
            let most = 0.5 * v.abs() / give(spec, state, arm, dir);
            push(spec, state, arm, dir, (drag_n * SIM_DT_S).min(most));
        }
        // A hull that skims throws water down and rides on it, until it is under.
        let ahead = state.vel_ned_mps.with_z(0.0).length_squared();
        if matches!(part.part, HitPart::Cockpit | HitPart::Fuselage) {
            let skims = wet * (1.0 - 0.8 * wet) * SKIM_CL * 0.5 * WATER_KG_M3 * ahead * face.z;
            push(spec, state, arm, DVec3::NEG_Z, skims * SIM_DT_S);
        }
        let carried = floats * mass * GRAVITY_MPS2 * wet * volume(part) / whole;
        push(spec, state, arm, DVec3::NEG_Z, carried * SIM_DT_S);
        if wet > 0.4 && part.part == HitPart::Engine {
            // Water does not ask which engine of a twin it fills.
            let left = state.engine.health.min(DEAD_ENGINE);
            state.engine.health = (left - DEAD_ENGINE * SIM_DT_S / FILLS_S).max(0.0);
        }
        if part.part == HitPart::Cockpit && surface_m > -b.centre.z + reach + DROWNED_M {
            state.gear.crashed = true;
        }
    }
    let (_, pos_ned_m, part) = lowest?;
    feel_push(state, before);
    let after = state.vel_ned_mps;
    let lost = |a: DVec3, b: DVec3| 0.5 * (a.length_squared() - b.length_squared()).max(0.0);
    let along = lost(before.with_z(0.0), after.with_z(0.0));
    // A jet that only sinks is not slammed.
    let down = if before.z > SLAM_MPS {
        lost(DVec3::Z * before.z, DVec3::Z * after.z)
    } else {
        0.0
    };
    Some(Impact {
        speed_mps: 0.0,
        rubbed_j_per_kg: WATER_TEARS * along + WATER_SLAMS * down,
        part,
        pos_ned_m,
    })
}

#[cfg(test)]
mod tests;
