//! Parts that break off a jet: which, when, and what is left of it.
//!
//! A part goes when it runs into something itself, or when a blow to the rest
//! of the jet jerks it off. Everything follows from the state of the aircraft
//! alone, so server, client and film agree. Where a jet breaks is in
//! [`sortie_core::breakup`]; how the pieces fly on is in [`crate::loose`].

use glam::DVec3;
use sortie_core::breakup::{Breaks, Section, Sections, Shape};

use crate::aircraft::{AircraftSpec, AircraftState};
use crate::gun::{BodyPose, HitPart};
use crate::loose::{Loose, Surroundings};
use crate::solids::{Hull, HullBox, SCRATCH_MPS, SHEAR_MPS, WRECK_MPS};

/// Share of a blow that a part passes on to the jet while it breaks (estimated).
pub const TEARING_PUSHES: f64 = 0.35;
/// Water rips off what it meets this fast, and a surface that falls flat into
/// it this fast, m/s (estimated).
const WATER_RIPS_MPS: f64 = 95.0;
const WATER_FLAT_MPS: f64 = 28.0;

/// A part that itself runs into something this fast breaks off, m/s: the
/// speeds at which the part, or the jet, was lost before.
pub fn breaks_at_mps(s: Section) -> f64 {
    match s {
        Section::Nose => WRECK_MPS,
        _ => SHEAR_MPS + SCRATCH_MPS,
    }
}

/// A part breaks off when the rest of the jet changes its speed by this much
/// in one tick, m/s (estimated: long wings go first, the stiff nose last).
fn jerks_off_mps(s: Section) -> f64 {
    match s {
        Section::WingL | Section::WingR => 28.0,
        Section::TailL | Section::TailR => 36.0,
        Section::FinL | Section::FinR => 42.0,
        Section::Nose => 55.0,
    }
}

/// The section with this place of the jet, in body axes. `part` is what the
/// hull calls it.
pub fn section_at(spec: &AircraftSpec, part: HitPart, at_m: DVec3) -> Option<Section> {
    let breaks = Breaks::of(&spec.id);
    let right = at_m.y > 0.0;
    let of = |l, r| if right { r } else { l };
    match part {
        HitPart::WingLeft | HitPart::WingRight | HitPart::Stabilator => {
            let tail = breaks.shape(Section::TailR);
            let tail_ends = tail.middle_m[1] + tail.half_m[1] + 0.1;
            if at_m.x < Hull::of(spec).tail_from_m && at_m.y.abs() < tail_ends {
                Some(of(Section::TailL, Section::TailR))
            } else {
                (at_m.y.abs() >= breaks.wing_from_m).then(|| of(Section::WingL, Section::WingR))
            }
        }
        HitPart::Fin => (-at_m.z >= breaks.fin_from_m).then(|| breaks.fin(at_m.y)),
        HitPart::Cockpit | HitPart::Fuselage => {
            (at_m.x >= breaks.nose_from_m).then_some(Section::Nose)
        }
        HitPart::Engine => None,
    }
}

/// The section that a box of the hull belongs to.
pub(crate) fn section_of(spec: &AircraftSpec, part: &HullBox) -> Option<Section> {
    section_at(spec, part.part, DVec3::from(part.centre_m))
}

/// Whether a box of the hull has broken off.
pub(crate) fn is_gone(spec: &AircraftSpec, torn: Sections, part: &HullBox) -> bool {
    !torn.is_empty() && section_of(spec, part).is_some_and(|s| torn.has(s))
}

/// A point of a jet, as it is now, that can touch the ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Edge {
    /// What is hurt when it touches something.
    pub part: HitPart,
    /// Where it is in body axes, metres.
    pub at_m: DVec3,
    /// The section it goes with; none for the body and for torn edges.
    pub section: Option<Section>,
}

/// The points of a jet that has lost `torn`: those still there, and the ends
/// of the torn edges.
pub(crate) fn outline(spec: &AircraftSpec, torn: Sections) -> impl Iterator<Item = Edge> {
    let whole = Hull::of(spec).points.iter().map(|p| {
        let at_m = DVec3::from(p.at_m);
        Edge {
            part: p.part,
            at_m,
            section: section_at(spec, p.part, at_m),
        }
    });
    let breaks = Breaks::of(&spec.id);
    let stubs = torn.iter().flat_map(|s| {
        let part = match s {
            Section::WingL => HitPart::WingLeft,
            Section::WingR => HitPart::WingRight,
            Section::TailL | Section::TailR => HitPart::Stabilator,
            Section::FinL | Section::FinR => HitPart::Fin,
            Section::Nose => HitPart::Cockpit,
        };
        breaks.shape(s).stub_m.iter().map(move |p| Edge {
            part,
            at_m: DVec3::from(*p),
            section: None,
        })
    });
    whole
        .filter(move |e| e.section.is_none_or(|s| !torn.has(s)))
        .chain(stubs)
}

/// Breaks a section off, with what the jet loses by it.
pub(crate) fn tear(spec: &AircraftSpec, state: &mut AircraftState, s: Section) {
    let breaks = Breaks::of(&spec.id);
    if state.torn.has(s) || !breaks.has(s) {
        return;
    }
    state.torn.add(s);
    let health = &mut state.health;
    match s {
        Section::WingL => health.wing_l = 0.0,
        Section::WingR => health.wing_r = 0.0,
        Section::TailL => health.tail_l = 0.0,
        Section::TailR => health.tail_r = 0.0,
        Section::FinL | Section::FinR => {
            let other = state.torn.has(Section::FinL) && state.torn.has(Section::FinR);
            let left = if breaks.has(Section::FinR) && !other {
                0.5
            } else {
                0.0
            };
            health.fin = health.fin.min(left);
        }
        // The controls and the pilot's instruments went with it.
        Section::Nose => state.gear.crashed = true,
    }
}

/// Lets a blow that changed the jet's speed from `before_mps` jerk parts off.
pub(crate) fn jolt(spec: &AircraftSpec, state: &mut AircraftState, before_mps: DVec3) {
    let by_mps = state.vel_ned_mps.distance(before_mps);
    for s in Section::ALL {
        if by_mps > jerks_off_mps(s) {
            tear(spec, state, s);
        }
    }
}

/// Whether water that flows past a part like this, in body axes, rips it off.
pub(crate) fn water_tears(flow_mps: DVec3) -> bool {
    flow_mps.length() > WATER_RIPS_MPS || flow_mps.z.abs() > WATER_FLAT_MPS
}

/// The pieces of one jet, each at the number of its section.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Pieces([Option<Loose>; Section::COUNT]);

/// Mass of a surface for each square metre of it, and of the nose with its
/// radar, kg (estimated).
const SURFACE_KG_M2: f64 = 42.0;
const NOSE_KG_M2: f64 = 125.0;

fn density_kg_m2(s: Section) -> f64 {
    if s == Section::Nose {
        NOSE_KG_M2
    } else {
        SURFACE_KG_M2
    }
}

impl Pieces {
    /// The piece of this section, once it has broken off.
    pub fn get(&self, s: Section) -> Option<&Loose> {
        self.0[s as usize].as_ref()
    }

    /// Every piece there is.
    pub fn iter(&self) -> impl Iterator<Item = (Section, &Loose)> {
        Section::ALL
            .into_iter()
            .zip(&self.0)
            .filter_map(|(s, p)| Some((s, p.as_ref()?)))
    }

    /// Lets go of what has broken off in this tick. `was` is the jet before
    /// it, whose speed the pieces keep, and `seed` makes jets differ.
    pub fn follow(&mut self, breaks: &Breaks, torn: Sections, was: &BodyPose, seed: u32) {
        for s in Section::ALL {
            let piece = &mut self.0[s as usize];
            if !torn.has(s) {
                *piece = None;
            } else if piece.is_none() && breaks.has(s) {
                *piece = Some(let_go(breaks.shape(s), s, was, seed));
            }
        }
    }

    /// Moves all of them on by one tick.
    pub fn step<G, W>(&mut self, breaks: &Breaks, around: &Surroundings<'_, G, W>, dt_s: f64)
    where
        G: Fn(f64, f64) -> f64,
        W: Fn(DVec3) -> DVec3,
    {
        for s in Section::ALL {
            if let Some(p) = &mut self.0[s as usize] {
                p.step(breaks.shape(s), density_kg_m2(s), around, dt_s);
            }
        }
    }
}

fn let_go(shape: &Shape, s: Section, was: &BodyPose, seed: u32) -> Loose {
    let arm = DVec3::from(shape.middle_m);
    let spin = was.omega_body_rad_s;
    let speed = was.vel_ned_mps.length();
    // It springs away from the jet, the faster the harder the jet hit
    // (estimated).
    let out = match s {
        Section::Nose => DVec3::new(0.3, 0.0, -1.0),
        Section::FinL | Section::FinR => DVec3::new(-0.3, arm.y.signum() * 0.4, -0.6),
        _ => DVec3::new(-0.2, arm.y.signum(), -0.5),
    };
    let mut rng = sortie_core::rng::SplitMix64::new(u64::from(seed) << 8 | s as u64);
    let mut some = || 2.0 * rng.next_f64() - 1.0;
    let tumble = DVec3::new(some(), some(), 0.6 * some()) * (1.0 + 0.05 * speed).min(9.0);
    let kick = out * (1.0 + 0.045 * speed);
    Loose::new(
        was.pos_ned_m + was.att * arm,
        was.vel_ned_mps + was.att * (spin.cross(arm) + kick),
        was.att,
        spin + tumble,
    )
}

#[cfg(test)]
mod tests;
