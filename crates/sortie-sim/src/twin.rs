//! The two engines of a twin, each with its own speed, flame, thrust and
//! damage.
//!
//! [`AircraftState::engine`] stays what everybody else reads: thrust and fuel
//! flow of both together, and the mean of the rest. Whoever writes to it, such
//! as a server's correction or the water that floods a jet, changes both
//! engines alike and leaves the difference between them as it is.

use glam::DVec3;

use crate::aircraft::AircraftState;
use crate::atmosphere::AtmosphereSample;
use crate::propulsion::{EngineFeed, EngineSpec, EngineState};
use crate::systems::spec::FuelSpec;
use crate::systems::{Panel, SystemsState};

/// Index of the left and of the right engine.
pub const LEFT: usize = 0;
/// See [`LEFT`].
pub const RIGHT: usize = 1;

/// A hit this near to the middle hurts both engines, metres (estimated).
const BETWEEN_M: f64 = 0.15;

/// Left engine, then right.
pub type Pair = [EngineState; 2];

/// Maximum number of individual engines tracked by [`MultiEngines`].
pub const MAX_MULTI_ENGINES: usize = 8;

/// Individual engines of a multi-engine aircraft with 3 to 8 engines (e.g.
/// B-1B and B-2A with 4 engines, B-52H with 8 engines).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MultiEngines {
    /// Active engine count (`3..=MAX_MULTI_ENGINES`).
    pub count: u8,
    /// Per-engine states; entries `0..count as usize` are active.
    pub engines: [EngineState; MAX_MULTI_ENGINES],
    /// Lateral thrust-line offsets in body FRD `+Y` (right) metres for each active engine.
    pub arms_m: [f64; MAX_MULTI_ENGINES],
}

impl MultiEngines {
    /// Builds `count` identical engines from an aggregate `whole` state and lateral arms.
    pub fn alike(whole: &EngineState, count: u8, arms: &[f64]) -> Self {
        let n = usize::from(count).clamp(1, MAX_MULTI_ENGINES);
        let inv = 1.0 / n as f64;
        let each = EngineState {
            thrust_n: whole.thrust_n * inv,
            fuel_flow_kg_s: whole.fuel_flow_kg_s * inv,
            ..*whole
        };
        let mut engines = [EngineState::cold(); MAX_MULTI_ENGINES];
        let mut arms_m = [0.0; MAX_MULTI_ENGINES];
        for i in 0..n {
            engines[i] = each;
            arms_m[i] = arms.get(i).copied().unwrap_or(0.0);
        }
        Self {
            count: n as u8,
            engines,
            arms_m,
        }
    }

    /// Active engines slice.
    pub fn slice(&self) -> &[EngineState] {
        &self.engines[..usize::from(self.count).min(MAX_MULTI_ENGINES)]
    }

    /// Mutable active engines slice.
    pub fn slice_mut(&mut self) -> &mut [EngineState] {
        let n = usize::from(self.count).min(MAX_MULTI_ENGINES);
        &mut self.engines[..n]
    }

    /// Lateral thrust arms for active engines.
    pub fn arms(&self) -> &[f64] {
        &self.arms_m[..usize::from(self.count).min(MAX_MULTI_ENGINES)]
    }

    /// The engines of this wing.
    fn of_side(&self, side: usize) -> impl Iterator<Item = (usize, &EngineState)> {
        let arms = self.arms();
        (self.slice().iter().enumerate()).filter(move |(i, _)| side_of(arms[*i]) == side)
    }

    /// All the engines of one wing as one: the best of them, which drives what
    /// hangs on that wing, with the thrust and fuel flow of all.
    fn bank(&self, side: usize) -> EngineState {
        let all = || self.of_side(side).map(|(_, e)| e);
        let best = all().max_by(|a, b| a.n2.total_cmp(&b.n2));
        EngineState {
            thrust_n: all().map(|e| e.thrust_n).sum(),
            fuel_flow_kg_s: all().map(|e| e.fuel_flow_kg_s).sum(),
            hung: all().any(|e| e.hung),
            ..best.copied().unwrap_or(EngineState::cold())
        }
    }

    /// The engine of this wing nearest to the body, whose oil the side's tank
    /// holds.
    fn inner(&self, side: usize) -> Option<usize> {
        let arms = self.arms();
        self.of_side(side)
            .map(|(i, _)| i)
            .min_by(|a, b| arms[*a].abs().total_cmp(&arms[*b].abs()))
    }

    /// The engine that a fire eats at: the most damaged one that still has
    /// something left, or else any that is burnt out.
    fn burning(&self) -> usize {
        let hurt = |e: &EngineState| e.health < 1.0;
        let all = || self.slice().iter().enumerate();
        let worst = all()
            .filter(|(_, e)| hurt(e) && e.health > 0.0)
            .min_by(|(_, a), (_, b)| a.health.total_cmp(&b.health));
        let worst = worst.or_else(|| all().find(|(_, e)| hurt(e)));
        // Fuel burns beside an inboard engine.
        worst.map_or(self.slice().len() / 2, |(i, _)| i)
    }

    /// Index of the active engine nearest to lateral offset `right_m` (+Y right).
    pub fn nearest_at(&self, right_m: f64) -> Option<usize> {
        self.arms()
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| (*a - right_m).abs().total_cmp(&(*b - right_m).abs()))
            .map(|(i, _)| i)
    }
}

/// Values between 0 and 1 of which the whole is the mean.
const SHARES: [fn(&mut EngineState) -> &mut f64; 5] = [
    |e| &mut e.n2,
    |e| &mut e.afterburner,
    |e| &mut e.nozzle_open,
    |e| &mut e.health,
    |e| &mut e.starved,
];

/// Two engines that run alike and together do what `whole` does.
pub fn alike(whole: &EngineState) -> Pair {
    [EngineState {
        thrust_n: 0.5 * whole.thrust_n,
        fuel_flow_kg_s: 0.5 * whole.fuel_flow_kg_s,
        ..*whole
    }; 2]
}

/// What both engines are together. Where the nozzles point is not theirs: it
/// is kept from `before`.
fn together(pair: &Pair, before: &EngineState) -> EngineState {
    let [a, b] = pair;
    let mean = |x: f64, y: f64| 0.5 * (x + y);
    EngineState {
        n2: mean(a.n2, b.n2),
        afterburner: mean(a.afterburner, b.afterburner),
        thrust_n: a.thrust_n + b.thrust_n,
        fuel_flow_kg_s: a.fuel_flow_kg_s + b.fuel_flow_kg_s,
        nozzle_open: mean(a.nozzle_open, b.nozzle_open),
        egt_c: mean(a.egt_c, b.egt_c),
        health: mean(a.health, b.health),
        starved: mean(a.starved, b.starved),
        running: a.running || b.running,
        hung: a.hung || b.hung,
        vector_rad: before.vector_rad,
        vector_yaw_rad: before.vector_yaw_rad,
        vector_split_rad: before.vector_split_rad,
    }
}

/// Aggregate state for 3 to 8 engines.
fn together_many(engines: &[EngineState], before: &EngineState) -> EngineState {
    if engines.is_empty() {
        return *before;
    }
    let inv = 1.0 / engines.len() as f64;
    let mut sum_n2 = 0.0;
    let mut sum_ab = 0.0;
    let mut sum_thrust = 0.0;
    let mut sum_flow = 0.0;
    let mut sum_nozzle = 0.0;
    let mut sum_egt = 0.0;
    let mut sum_health = 0.0;
    let mut sum_starved = 0.0;
    let mut running = false;
    let mut hung = false;
    for e in engines {
        sum_n2 += e.n2;
        sum_ab += e.afterburner;
        sum_thrust += e.thrust_n;
        sum_flow += e.fuel_flow_kg_s;
        sum_nozzle += e.nozzle_open;
        sum_egt += e.egt_c;
        sum_health += e.health;
        sum_starved += e.starved;
        running |= e.running;
        hung |= e.hung;
    }
    EngineState {
        n2: sum_n2 * inv,
        afterburner: sum_ab * inv,
        thrust_n: sum_thrust,
        fuel_flow_kg_s: sum_flow,
        nozzle_open: sum_nozzle * inv,
        egt_c: sum_egt * inv,
        health: sum_health * inv,
        starved: sum_starved * inv,
        running,
        hung,
        vector_rad: before.vector_rad,
        vector_yaw_rad: before.vector_yaw_rad,
        vector_split_rad: before.vector_split_rad,
    }
}

/// Makes the pair follow a whole that somebody else wrote to. Nothing changes
/// if nobody did.
fn follow(pair: &mut Pair, whole: &EngineState) {
    let mut was = together(pair, whole);
    let mut now = *whole;
    let [a, b] = pair;
    for of in SHARES {
        let mean = *of(&mut now);
        if mean == *of(&mut was) {
            continue;
        }
        // Neither engine may leave the range from 0 to 1.
        let room = mean.min(1.0 - mean).max(0.0);
        let half = (0.5 * (*of(b) - *of(a))).clamp(-room, room);
        (*of(a), *of(b)) = (mean - half, mean + half);
    }
    for e in [a, b] {
        if whole.running != was.running {
            e.running = whole.running;
        }
        if whole.hung != was.hung {
            e.hung = whole.hung;
        }
    }
}

/// Propagates external writes to the aggregate `whole` state into 3..=8 engines.
fn follow_many(engines: &mut [EngineState], whole: &EngineState) {
    let mut was = together_many(engines, whole);
    let mut now = *whole;
    for of in SHARES {
        let target = *of(&mut now);
        let old = *of(&mut was);
        if (target - old).abs() <= 1e-12 {
            continue;
        }
        let delta = target - old;
        for e in engines.iter_mut() {
            let v = of(e);
            *v = (*v + delta).clamp(0.0, 1.0);
        }
    }
    for e in engines.iter_mut() {
        if whole.running != was.running {
            e.running = whole.running;
        }
        if whole.hung != was.hung {
            e.hung = whole.hung;
        }
    }
}

/// Which engine something `right_m` to the right of the middle belongs to;
/// `None` if it is as much the one's as the other's.
pub fn side_at(right_m: f64) -> Option<usize> {
    (right_m.abs() > BETWEEN_M).then_some(if right_m > 0.0 { RIGHT } else { LEFT })
}

impl AircraftState {
    /// The engine on this side, or what all the engines of that wing are
    /// together; the only one of a jet that has one.
    pub fn engine_on(&self, side: usize) -> EngineState {
        match (&self.twin, &self.multi) {
            (Some(t), _) => t[side],
            (None, Some(m)) => m.bank(side),
            (None, None) => self.engine,
        }
    }

    /// The engines as the systems know them: one or two banks, grouping
    /// multi-engine wings together.
    pub fn banks(&self) -> ([EngineState; 2], usize) {
        let one = self.twin.is_none() && self.multi.is_none();
        (
            [0, 1].map(|side| self.engine_on(side)),
            if one { 1 } else { 2 },
        )
    }

    /// All individual engines of the aircraft (1, 2, 4 or 8).
    pub fn engines(&self) -> &[EngineState] {
        if let Some(pair) = &self.twin {
            pair
        } else if let Some(multi) = &self.multi {
            multi.slice()
        } else {
            std::slice::from_ref(&self.engine)
        }
    }

    /// Whether every engine of the jet runs.
    pub fn all_engines_run(&self) -> bool {
        self.engines().iter().all(|e| e.running)
    }

    /// Whether one side's engines push clearly more than the other's.
    pub fn pulls_unevenly(&self) -> bool {
        if let Some([l, r]) = &self.twin {
            return (l.thrust_n - r.thrust_n).abs() > 0.2 * self.engine.thrust_n.abs().max(1.0);
        }
        if let Some(m) = &self.multi {
            let (mut left_n, mut right_n) = (0.0, 0.0);
            for (e, &arm) in m.slice().iter().zip(m.arms()) {
                if arm < 0.0 {
                    left_n += e.thrust_n;
                } else {
                    right_n += e.thrust_n;
                }
            }
            return (left_n - right_n).abs() > 0.12 * self.engine.thrust_n.abs().max(1.0);
        }
        false
    }

    /// Health of the engine that is worst off.
    pub fn worst_engine_health(&self) -> f64 {
        self.engines().iter().fold(1.0, |h, e| h.min(e.health))
    }

    /// Takes `by` from the health of the engine nearest to `right_m` (+Y right in FRD),
    /// or every engine if the hit lies on the centreline of a twin.
    pub fn hurt_engine_at(&mut self, right_m: f64, by: f64) -> f64 {
        if let Some(m) = &self.multi {
            let idx = m.nearest_at(right_m);
            self.hurt_engine(idx, by)
        } else {
            self.hurt_engine(side_at(right_m), by)
        }
    }

    /// Takes `by` from the health of the engine on this side, or of every
    /// engine, and tells what is left of the one that has least.
    pub fn hurt_engine(&mut self, side: Option<usize>, by: f64) -> f64 {
        let less = |e: &mut EngineState| e.health = (e.health - by).max(0.0);
        if let Some(pair) = &mut self.twin {
            follow(pair, &self.engine);
            for (i, e) in pair.iter_mut().enumerate() {
                if side.is_none_or(|s| s == i) {
                    less(e);
                }
            }
            self.engine = together(pair, &self.engine);
            return pair[LEFT].health.min(pair[RIGHT].health);
        }
        if let Some(multi) = &mut self.multi {
            follow_many(multi.slice_mut(), &self.engine);
            for (i, e) in multi.slice_mut().iter_mut().enumerate() {
                if side.is_none_or(|s| s == i) {
                    less(e);
                }
            }
            self.engine = together_many(multi.slice(), &self.engine);
            return multi.slice().iter().fold(1.0, |h, e| h.min(e.health));
        }
        less(&mut self.engine);
        self.engine.health
    }

    /// Wears what runs without oil or burns in a hung start on this side.
    pub(crate) fn wear_side(&mut self, side: usize, by: f64) {
        let Some(m) = &self.multi else {
            self.hurt_engine(Some(side), by);
            return;
        };
        let hung = |i: &usize| m.engines[*i].hung;
        let mut worn: Vec<usize> = m.of_side(side).map(|(i, _)| i).filter(hung).collect();
        if worn.is_empty() {
            worn.extend(m.inner(side));
        }
        for i in worn {
            self.hurt_engine(Some(i), by);
        }
    }

    /// Lets a fire eat at the engine that is worse off, or at all if they are
    /// alike.
    pub fn burn_engine(&mut self, by: f64) {
        if let Some([l, r]) = self.twin {
            let worse = usize::from(r.health < l.health);
            let side = (l.health != r.health).then_some(worse);
            self.hurt_engine(side, by);
            return;
        }
        let engine = self.multi.as_ref().map(MultiEngines::burning);
        self.hurt_engine(engine, by);
    }

    /// The side, or bank, whose engine burns in a fire.
    pub(crate) fn burning_side(&self) -> usize {
        match &self.multi {
            Some(m) => side_of(m.arms_m[m.burning()]),
            None => usize::from(self.engine_on(1).health < self.engine_on(0).health),
        }
    }

    /// Whether the engine that burnt has nothing left to burn. In an aircraft
    /// with many the crew has shut it down by then, and the fire ends with it.
    pub(crate) fn burnt_out(&self) -> bool {
        (self.multi.as_ref()).is_some_and(|m| m.engines[m.burning()].health <= 0.0)
    }
}

/// Bank of an engine that pushes this far right of the middle.
pub(crate) fn side_of(arm_m: f64) -> usize {
    if arm_m < 0.0 { LEFT } else { RIGHT }
}

/// Runs the engines for one step.
pub(crate) fn step(
    spec: &EngineSpec,
    (whole, twin, multi): (
        &mut EngineState,
        &mut Option<Pair>,
        &mut Option<MultiEngines>,
    ),
    (systems, panel, fuel): (&SystemsState, &Panel, &FuelSpec),
    throttle: f64,
    nz_g: f64,
    (atmo, mach): (&AtmosphereSample, f64),
    dt_s: f64,
) {
    let supply = systems.fuel.supply(fuel);
    // Without pumps too little flows for the afterburner.
    let throttle = if supply.pumped {
        throttle
    } else {
        throttle.min(spec.mil_detent)
    };
    // What the engine's control makes of the throttle, and what comes out.
    let demand = |side: usize| {
        let d = systems.demand(panel, side, throttle, mach);
        let most = if d.burner { 1.0 } else { spec.mil_detent };
        (throttle.min(most), d.share)
    };
    let feed = |side: usize, e: &mut EngineState| {
        let fed = e.fed(spec, nz_g, dt_s);
        let mut feed: EngineFeed = systems.feed(panel, side, supply);
        feed.fuel &= fed;
        feed
    };
    if let Some(pair) = twin {
        follow(pair, whole);
        for (side, e) in pair.iter_mut().enumerate() {
            let feed = feed(side, e);
            let (throttle, share) = demand(side);
            e.step(spec, throttle, atmo, mach, feed, dt_s);
            e.thrust_n *= share;
            // The figures of the data file are those of both engines.
            e.thrust_n *= 0.5;
            e.fuel_flow_kg_s *= 0.5;
        }
        *whole = together(pair, whole);
        return;
    }
    if let Some(m) = multi {
        follow_many(m.slice_mut(), whole);
        let n = m.slice().len().max(1);
        let inv_n = 1.0 / n as f64;
        for i in 0..n {
            // The systems know two banks, one for each wing.
            let bank = side_of(m.arms_m[i]);
            let e = &mut m.engines[i];
            let feed = feed(bank, e);
            let (throttle, share) = demand(bank);
            e.step(spec, throttle, atmo, mach, feed, dt_s);
            e.thrust_n *= share * inv_n;
            e.fuel_flow_kg_s *= inv_n;
        }
        *whole = together_many(m.slice(), whole);
        return;
    }
    let feed = feed(LEFT, whole);
    let (throttle, share) = demand(LEFT);
    whole.step(spec, throttle, atmo, mach, feed, dt_s);
    whole.thrust_n *= share;
}

/// Thrust in body FRD axes and its moment about the centre of gravity.
pub(crate) fn thrust_body(
    spec: &EngineSpec,
    whole: &EngineState,
    twin: Option<&Pair>,
    multi: Option<&MultiEngines>,
) -> (DVec3, DVec3) {
    if let Some(m) = multi {
        let mut sum = (DVec3::ZERO, DVec3::ZERO);
        for (e, &arm_m) in m.slice().iter().zip(m.arms()) {
            let force = DVec3::new(e.thrust_n, 0.0, 0.0);
            sum.0 += force;
            sum.1 += DVec3::new(0.0, arm_m, 0.0).cross(force);
        }
        return sum;
    }
    let [left_n, right_n] = twin.map_or([0.5 * whole.thrust_n; 2], |t| t.map(|e| e.thrust_n));
    whole.thrust_of_two(spec, left_n, right_n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SIM_DT_S;
    use crate::aircraft::{AircraftSpec, ControlInputs, step_aircraft, test_jets};
    use crate::combat::{CombatWorld, PlayerCombatCommands};
    use crate::systems::Switch;

    fn twins() -> Vec<AircraftSpec> {
        let mut jets = test_jets();
        jets.retain(|s| s.engine.count == 2);
        jets
    }

    fn airborne(spec: &AircraftSpec) -> AircraftState {
        AircraftState::airborne(spec, DVec3::NEG_Z * 3_000.0, 0.0, 220.0, 0.7, 0.6)
    }

    fn fly(spec: &AircraftSpec, st: &mut AircraftState, inputs: &ControlInputs, seconds: f64) {
        for _ in 0..(seconds / SIM_DT_S) as usize {
            step_aircraft(spec, st, inputs, DVec3::ZERO, &|_, _| -9_000.0, SIM_DT_S);
        }
    }

    #[test]
    fn every_twin_and_no_other_jet_has_a_pair() {
        for spec in test_jets() {
            let pair = airborne(&spec).twin.is_some();
            assert_eq!(pair, spec.engine.count == 2, "{}", spec.id);
        }
    }

    #[test]
    fn two_that_run_alike_fly_as_one_did() {
        for spec in twins() {
            let (mut two, mut one) = (airborne(&spec), airborne(&spec));
            one.twin = None;
            let hands = ControlInputs {
                throttle: 1.0,
                pitch: 0.3,
                roll: 0.2,
                ..ControlInputs::default()
            };
            fly(&spec, &mut two, &hands, 10.0);
            fly(&spec, &mut one, &hands, 10.0);
            let off = (two.pos_ned_m - one.pos_ned_m).length();
            assert!(off < 1e-6, "{}: {off} m apart", spec.id);
            assert!((two.engine.thrust_n - one.engine.thrust_n).abs() < 1e-3);
        }
    }

    #[test]
    fn a_dead_engine_halves_the_thrust_and_pulls_the_nose_to_its_side() {
        for spec in twins() {
            for (side, toward) in [(LEFT, -1.0), (RIGHT, 1.0)] {
                let mut st = airborne(&spec);
                let mut hands = ControlInputs {
                    throttle: 1.0,
                    ..ControlInputs::default()
                };
                fly(&spec, &mut st, &hands, 6.0);
                let both_n = st.engine.thrust_n;
                hands.panel.turn(Switch::fuel(side), false);
                fly(&spec, &mut st, &hands, 12.0);
                assert!(!st.engine_on(side).running, "{}", spec.id);
                assert!(st.engine_on(1 - side).running && st.engine.running);
                let share = st.engine.thrust_n / both_n;
                assert!((0.40..0.60).contains(&share), "{}: {share}", spec.id);
                let (_, moment) = thrust_body(
                    &spec.engine,
                    &st.engine,
                    st.twin.as_ref(),
                    st.multi.as_ref(),
                );
                assert!(moment.z * toward > 10_000.0, "{}: {moment}", spec.id);
                // The computer keeps the jet in hand.
                assert!(
                    st.beta_rad.to_degrees().abs() < 8.0,
                    "{}: {:.1}",
                    spec.id,
                    st.beta_rad.to_degrees()
                );
                assert!(st.omega_body_rad_s.length() < 0.2, "{}", spec.id);
            }
        }
    }

    #[test]
    fn who_writes_to_the_whole_keeps_the_difference() {
        let mut whole = EngineState::cold();
        let mut pair = alike(&whole);
        (pair[LEFT].n2, pair[RIGHT].n2) = (0.2, 0.8);
        (pair[LEFT].health, pair[RIGHT].health) = (1.0, 0.4);
        whole = together(&pair, &whole);
        let before = pair;
        follow(&mut pair, &whole);
        assert_eq!(pair, before, "nobody wrote");
        whole.n2 = 0.6;
        whole.health = 0.0;
        whole.running = true;
        follow(&mut pair, &whole);
        assert!((pair[LEFT].n2 - 0.3).abs() < 1e-12 && (pair[RIGHT].n2 - 0.9).abs() < 1e-12);
        assert_eq!((pair[LEFT].health, pair[RIGHT].health), (0.0, 0.0));
        assert!(pair[LEFT].running && pair[RIGHT].running);
    }

    #[test]
    fn a_hit_hurts_the_engine_it_strikes() {
        for spec in twins() {
            let mut st = airborne(&spec);
            let left = st.hurt_engine(side_at(0.7), 0.5);
            assert_eq!(left, 0.5);
            assert_eq!(st.engine_on(LEFT).health, 1.0);
            assert_eq!(st.engine.health, 0.75);
            // A fire goes on eating at the one that is hurt.
            st.burn_engine(0.1);
            assert!((st.engine_on(RIGHT).health - 0.4).abs() < 1e-12);
            assert_eq!(st.engine_on(LEFT).health, 1.0);
            // Between them it is both.
            st.hurt_engine(side_at(0.05), 0.1);
            assert!((st.engine_on(LEFT).health - 0.9).abs() < 1e-12);
        }
    }

    #[test]
    fn online_the_own_pair_is_two_and_that_of_others_one() {
        for spec in twins() {
            let st = airborne(&spec);
            let (hands, cmds) = (ControlInputs::default(), PlayerCombatCommands::default());
            let mut client = CombatWorld::new(spec.clone(), st, 5);
            client.follower = true;
            client.step_tick(&hands, &cmds, &|_, _| 0.0, SIM_DT_S);
            assert!(client.player().state.twin.is_some(), "{}", spec.id);
            // But the engines of a jet that is only shown here do not outlive the
            // message that says how it runs.
            client.player_mut().remote = crate::remote::Remote::Puppet(crate::remote::Puppet {
                next: st,
                firing: false,
            });
            client.step_tick(&hands, &cmds, &|_, _| 0.0, SIM_DT_S);
            assert!(client.player().state.twin.is_none(), "{}", spec.id);
        }
    }
}
