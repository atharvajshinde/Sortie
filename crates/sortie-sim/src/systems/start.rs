//! The machine that turns the engines for a start: jet fuel starter, auxiliary
//! power unit or integrated power package.

use crate::propulsion::EngineState;

use super::electrics::{Place, Power};
use super::panel::{Panel, Switch};
use super::spec::{StartMachine, StartMachineSpec};
use super::{STARTER_LIMIT_S, STARTER_OUT_N2, StartSpec, StarterOrder};

/// Seconds the machine needs to run down (estimated).
const RUN_DOWN_S: f64 = 8.0;
/// Core speed of a running engine that gives enough air to turn the other
/// (estimated).
const CROSSBLEED_N2: f64 = 0.75;
/// Seconds to fill a bottle again, from the hydraulic system or by the ground
/// crew's hand pump (estimated).
const REFILL_S: f64 = 45.0;
/// Share of the hydraulic pressure that fills them.
const REFILL_PRESSURE: f64 = 0.9;

/// A starter at work. A jet has one, so a twin's engines start in turn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crank {
    /// The engine it turns, as in [`Panel::fuel`].
    pub side: usize,
    /// Seconds since it took hold of the engine; 0 while the machine still
    /// runs up.
    pub age_s: f64,
}

/// Live state of the machine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Starter {
    /// The engine that it turns, or will turn once it runs.
    pub crank: Option<Crank>,
    /// Its speed, `0.0..=1.0`; at 1 it can turn an engine. Stays 0 in a jet
    /// whose starter switch does it all.
    pub speed: f64,
    /// Pressure bottles that are full.
    pub bottles: u8,
    pub(super) refill_s: f64,
    /// It has hold of the engine in `crank`.
    pub(super) pulls: bool,
}

impl Starter {
    /// At rest, with full bottles.
    pub(super) fn ready(spec: Option<&StartMachineSpec>) -> Self {
        Self {
            crank: None,
            speed: 0.0,
            bottles: match spec.map(|s| s.machine) {
                Some(StartMachine::Jfs { bottles }) => bottles,
                _ => 2,
            },
            refill_s: 0.0,
            pulls: false,
        }
    }

    /// Follows the switches for one step.
    pub(super) fn step(
        &mut self,
        (spec, engine): (&StartMachineSpec, &StartSpec),
        panel: &Panel,
        engines: &[EngineState],
        (power, pressure, works): (Power, f64, bool),
        at: &Place,
        dt_s: f64,
    ) {
        let able = works && power != Power::None && at.altitude_m <= engine.starter_ceiling_m;
        let slow = |e: &EngineState| e.n2 < STARTER_OUT_N2;
        self.refill(spec, pressure, at, dt_s);

        // The machine itself, if it has a switch of its own.
        let wanted = able && panel.on(Switch::Apu) && engines.iter().any(slow);
        if spec.own_switch {
            let begins = self.speed == 0.0 && wanted;
            if wanted && (!begins || self.take_bottle(spec)) {
                self.speed = (self.speed + dt_s / spec.ready_s).min(1.0);
            } else {
                self.speed = (self.speed - dt_s / RUN_DOWN_S).max(0.0);
            }
        }
        let air_from_other = |side: usize| {
            spec.crossbleed && engines.get(1 - side).is_some_and(|e| e.n2 >= CROSSBLEED_N2)
        };
        let has_air = |side: usize| !spec.own_switch || self.speed >= 1.0 || air_from_other(side);
        let runs_up = spec.own_switch && self.speed > 0.0 && wanted;

        let turns = |side: usize| {
            able && panel.on(Switch::engine_master(side)) && engines.get(side).is_some_and(slow)
        };
        self.crank = match self.crank {
            Some(c) => {
                let goes_on = turns(c.side)
                    && panel.starter(c.side) != StarterOrder::Stop
                    && c.age_s < STARTER_LIMIT_S
                    && (has_air(c.side) || runs_up);
                goes_on.then_some(Crank {
                    age_s: c.age_s + if has_air(c.side) { dt_s } else { 0.0 },
                    ..c
                })
            }
            None => (0..2)
                .find(|&i| {
                    panel.starter(i) == StarterOrder::Start && turns(i) && (has_air(i) || runs_up)
                })
                .filter(|_| spec.own_switch || self.take_bottle(spec))
                .map(|side| Crank { side, age_s: 0.0 }),
        };
        self.pulls = self
            .crank
            .is_some_and(|c| !spec.own_switch || self.speed >= 1.0 || air_from_other(c.side));
    }

    /// Whether the machine turns this engine now.
    pub(super) fn turns(&self, side: usize) -> bool {
        self.pulls && self.crank.is_some_and(|c| c.side == side)
    }

    /// Uses a bottle, if the machine needs one. False if they are empty.
    fn take_bottle(&mut self, spec: &StartMachineSpec) -> bool {
        if !matches!(spec.machine, StartMachine::Jfs { .. }) {
            return true;
        }
        let full = self.bottles > 0;
        self.bottles -= u8::from(full);
        full
    }

    fn refill(&mut self, spec: &StartMachineSpec, pressure: f64, at: &Place, dt_s: f64) {
        let StartMachine::Jfs { bottles } = spec.machine else {
            return;
        };
        if self.bottles >= bottles || !(at.standing || pressure >= REFILL_PRESSURE) {
            self.refill_s = 0.0;
            return;
        }
        self.refill_s += dt_s;
        if self.refill_s >= REFILL_S {
            self.refill_s = 0.0;
            self.bottles += 1;
        }
    }
}
