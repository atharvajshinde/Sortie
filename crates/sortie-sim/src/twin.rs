//! The two engines of a twin, each with its own speed, flame, thrust and
//! damage (D-810).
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

/// Which engine something `right_m` to the right of the middle belongs to;
/// `None` if it is as much the one's as the other's.
pub fn side_at(right_m: f64) -> Option<usize> {
    (right_m.abs() > BETWEEN_M).then_some(if right_m > 0.0 { RIGHT } else { LEFT })
}

impl AircraftState {
    /// The engine on this side; the only one of a jet that has one.
    pub fn engine_on(&self, side: usize) -> &EngineState {
        self.twin.as_ref().map_or(&self.engine, |t| &t[side])
    }

    /// Both engines of a twin, or the only one.
    pub fn engines(&self) -> &[EngineState] {
        match &self.twin {
            Some(pair) => pair,
            None => std::slice::from_ref(&self.engine),
        }
    }

    /// Whether every engine of the jet runs.
    pub fn all_engines_run(&self) -> bool {
        self.engines().iter().all(|e| e.running)
    }

    /// Whether one engine of a twin pushes clearly more than the other.
    pub fn pulls_unevenly(&self) -> bool {
        self.twin.as_ref().is_some_and(|[l, r]| {
            (l.thrust_n - r.thrust_n).abs() > 0.2 * self.engine.thrust_n.abs().max(1.0)
        })
    }

    /// Health of the engine that is worst off.
    pub fn worst_engine_health(&self) -> f64 {
        self.engines().iter().fold(1.0, |h, e| h.min(e.health))
    }

    /// Takes `by` from the health of the engine on this side, or of every
    /// engine, and tells what is left of the one that has least.
    pub fn hurt_engine(&mut self, side: Option<usize>, by: f64) -> f64 {
        let less = |e: &mut EngineState| e.health = (e.health - by).max(0.0);
        let Some(pair) = &mut self.twin else {
            less(&mut self.engine);
            return self.engine.health;
        };
        follow(pair, &self.engine);
        for (i, e) in pair.iter_mut().enumerate() {
            if side.is_none_or(|s| s == i) {
                less(e);
            }
        }
        self.engine = together(pair, &self.engine);
        pair[LEFT].health.min(pair[RIGHT].health)
    }

    /// Lets a fire eat at the engine that is worse off, or at both if they are
    /// alike.
    pub fn burn_engine(&mut self, by: f64) {
        let side = self.twin.and_then(|[l, r]| {
            let worse = usize::from(r.health < l.health);
            (l.health != r.health).then_some(worse)
        });
        self.hurt_engine(side, by);
    }
}

/// Runs the engines for one step.
#[allow(clippy::too_many_arguments)]
pub(crate) fn step(
    spec: &EngineSpec,
    (whole, twin): (&mut EngineState, &mut Option<Pair>),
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
    let Some(pair) = twin else {
        let feed = feed(LEFT, whole);
        let (throttle, share) = demand(LEFT);
        whole.step(spec, throttle, atmo, mach, feed, dt_s);
        whole.thrust_n *= share;
        return;
    };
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
}

/// Thrust in body FRD axes and its moment about the centre of gravity.
pub(crate) fn thrust_body(
    spec: &EngineSpec,
    whole: &EngineState,
    twin: Option<&Pair>,
) -> (DVec3, DVec3) {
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
                let (_, moment) = thrust_body(&spec.engine, &st.engine, st.twin.as_ref());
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
    fn online_a_pair_is_one_for_the_server_and_for_its_clients() {
        for spec in twins() {
            let st = airborne(&spec);
            let (hands, cmds) = (ControlInputs::default(), PlayerCombatCommands::default());
            let mut client = CombatWorld::new(spec.clone(), st, 5);
            client.follower = true;
            client.step_tick(&hands, &cmds, &|_, _| 0.0, SIM_DT_S);
            assert!(client.player().state.twin.is_none(), "{}", spec.id);
            // Nor do the engines of a jet that is only shown here outlive the
            // message that says how it runs.
            client.player_mut().remote = crate::remote::Remote::Puppet(crate::remote::Puppet {
                next: st,
                firing: false,
            });
            client.step_tick(&hands, &cmds, &|_, _| 0.0, SIM_DT_S);
            assert!(client.player().state.twin.is_none(), "{}", spec.id);
            let mut alone = CombatWorld::new(spec.clone(), st, 5);
            alone.step_tick(&hands, &cmds, &|_, _| 0.0, SIM_DT_S);
            assert!(alone.player().state.twin.is_some(), "{}", spec.id);
        }
    }
}
