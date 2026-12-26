//! The jet's own systems: electrics, starter, hydraulics and brakes.
//!
//! The pilot sets the [`Panel`]; [`SystemsState`] follows it once per tick.
//! With every switch in its flight position and the engine running, nothing
//! here changes how the jet flies.

mod electrics;
mod fuel;
mod helper;
mod panel;
pub mod spec;
mod start;

pub use electrics::{Electrics, Place, Power};
pub use fuel::{FuelState, GRAVITY_CEILING_M, MAX_EXTERNAL, MAX_TANKS, Supply};
pub use helper::{Handling, Helper, wanted};
pub use panel::{KNOB_FULL, Panel, Switch};
pub use start::{Crank, Starter};

use serde::{Deserialize, Serialize};

use crate::propulsion::{EngineFeed, EngineState};
use spec::{Device, SystemsSpec};

/// Seconds a full battery carries the jet without a generator (estimated).
pub const BATTERY_S: f64 = 600.0;
/// Seconds of the emergency power unit in the air (estimated; the F-16's
/// is said to last 10 to 17 minutes, see docs/reference-notes/cold-start.md).
pub const EMERGENCY_S: f64 = 600.0;
/// Core speed that gives full hydraulic pressure (estimated).
const FULL_PRESSURE_N2: f64 = 0.40;
/// Seconds to build the hydraulic pressure up, and to lose it (estimated).
const PRESSURE_UP_S: f64 = 3.0;
const PRESSURE_DOWN_S: f64 = 8.0;
/// The starter lets go of the engine at this core speed.
const STARTER_OUT_N2: f64 = 0.55;
/// It also stops by itself after this time.
const STARTER_LIMIT_S: f64 = 60.0;
/// Chocks hold a jet that stands; one already rolling has jumped them.
const CHOCKS_HOLD_BELOW_MPS: f64 = 1.0;
/// Pressure below which the wheels cannot be raised.
const RAISE_GEAR_PRESSURE: f64 = 0.3;

/// How one kind of engine is started.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StartSpec {
    /// Core speed at which the starter keeps the engine turning.
    pub crank_n2: f64,
    /// Seconds the starter needs to get there.
    pub crank_s: f64,
    /// Lowest core speed at which the fuel lights properly.
    pub light_off_n2: f64,
    /// Seconds from there to idle.
    pub run_up_s: f64,
    /// The starter does not work above this height, metres.
    pub starter_ceiling_m: f64,
    /// Where the figures come from.
    pub source: String,
    /// True if some of them are estimates.
    pub estimated: bool,
}

impl StartSpec {
    /// Checks the order of the speeds for an engine with this idle.
    pub fn validate(&self, n2_idle: f64) -> Result<(), String> {
        let ordered =
            0.0 < self.light_off_n2 && self.light_off_n2 < self.crank_n2 && self.crank_n2 < n2_idle;
        if !ordered {
            return Err("engine start needs light-off < crank speed < idle".to_owned());
        }
        if !(self.crank_s > 0.0 && self.run_up_s > 0.0) {
            return Err("engine start times must be positive".to_owned());
        }
        Ok(())
    }
}

/// What the pilot asks of the starter in this tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StarterOrder {
    /// Leave it as it is.
    #[default]
    None,
    /// Start it.
    Start,
    /// Stop it.
    Stop,
}

/// Live state of the systems.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SystemsState {
    /// Generators, battery and buses.
    pub electrics: Electrics,
    /// The machine that turns the engines for a start.
    pub starter: Starter,
    /// Tanks, pumps and valves.
    pub fuel: FuelState,
    /// Every engine turns faster than the starter could turn it.
    pub engines_run: bool,
    /// Hydraulic pressure, `0.0..=1.0` of normal.
    pub pressure: f64,
    /// The parking brake is set or the chocks are in.
    pub wheels_held: bool,
}

impl Default for SystemsState {
    /// Everything runs.
    fn default() -> Self {
        Self {
            electrics: Electrics::default(),
            starter: Starter::ready(None),
            fuel: FuelState::default(),
            engines_run: true,
            pressure: 1.0,
            wheels_held: false,
        }
    }
}

impl SystemsState {
    /// Dead and without pressure.
    pub fn cold() -> Self {
        Self {
            electrics: Electrics::cold(),
            engines_run: false,
            pressure: 0.0,
            wheels_held: true,
            ..Self::default()
        }
    }

    /// What feeds the jet.
    pub fn power(&self) -> Power {
        self.electrics.power()
    }

    /// The starter is turning the engine, or runs up to do so.
    pub fn cranking(&self) -> bool {
        self.starter.crank.is_some()
    }

    /// Follows the switches and the engines for one step. One engine that runs
    /// is enough for full pressure. `fuel_kg` is what the jet has on board.
    pub fn step(
        &mut self,
        (spec, start): (&SystemsSpec, &StartSpec),
        panel: &Panel,
        engines: &[EngineState],
        at: &Place,
        fuel_kg: &mut f64,
        dt_s: f64,
    ) {
        self.wheels_held = panel.on(Switch::ParkingBrake) || panel.on(Switch::Chocks);
        self.engines_run = engines.iter().all(|e| e.n2 >= STARTER_OUT_N2);
        self.electrics
            .step(&spec.electrics, panel, engines, at, dt_s);
        let feeds = (self.power(), self.pressure);
        self.starter
            .step((&spec.start, start), panel, engines, feeds, at, dt_s);

        let target = if self.electrics.emergency {
            1.0
        } else {
            let fastest_n2 = engines.iter().fold(0.0, |n: f64, e| n.max(e.n2));
            (fastest_n2 / FULL_PRESSURE_N2).min(1.0)
        };
        let most = if target > self.pressure {
            dt_s / PRESSURE_UP_S
        } else {
            dt_s / PRESSURE_DOWN_S
        };
        self.pressure += (target - self.pressure).clamp(-most, most);

        let pumps = self.electrics.powers(Device::FuelPumps);
        let feeds = (pumps, self.pressure, at.altitude_m);
        self.fuel.step(&spec.fuel, panel, feeds, fuel_kg, dt_s);
    }

    /// What the engine on this side gets in this step.
    pub fn feed(&self, panel: &Panel, side: usize, supply: Supply) -> EngineFeed {
        EngineFeed {
            fuel: panel.fuel(side)
                && panel.on(Switch::engine_master(side))
                && supply.reaches[side.min(1)],
            spark: self.power() != Power::None,
            cranked: self.starter.turns(side),
        }
    }

    /// How well the control surfaces and the nosewheel obey, `0.0..=1.0`:
    /// they need pressure and a live flight computer.
    pub fn control_power(&self) -> f64 {
        // A jet without electric actuators cannot lose their power.
        let powered = [Device::FlightControls, Device::Actuators];
        if powered.into_iter().all(|d| self.electrics.powers(d)) {
            self.pressure
        } else {
            0.0
        }
    }

    /// Where the wheels are sent: without pressure they fall out but do not
    /// come up.
    pub fn gear_down(&self, lever_down: bool, deployed: f64) -> bool {
        lever_down || (deployed > 0.0 && self.pressure < RAISE_GEAR_PRESSURE)
    }
}

#[cfg(test)]
mod tests {
    use glam::DVec3;

    use super::spec::{Bus, PowerSource, StartMachine};
    use super::*;
    use crate::SIM_DT_S;
    use crate::aircraft::test_jets;
    use crate::aircraft::{AircraftSpec, AircraftState, ControlInputs, step_aircraft};

    /// A jet with the pilot's hand on its switches, on flat ground.
    struct Bench {
        spec: AircraftSpec,
        state: AircraftState,
        inputs: ControlInputs,
    }

    impl Bench {
        fn parked(spec: AircraftSpec) -> Self {
            let state = AircraftState::parked_cold(&spec, 0.0, 0.0, 0.0, 0.0, 0.65);
            let inputs = ControlInputs {
                throttle: 0.0,
                gear_down: true,
                panel: Panel::parked(),
                ..ControlInputs::default()
            };
            Self {
                spec,
                state,
                inputs,
            }
        }

        fn flying(spec: AircraftSpec) -> Self {
            let at = DVec3::new(0.0, 0.0, -5_000.0);
            let state = AircraftState::airborne(&spec, at, 0.0, 240.0, 0.5, 0.7);
            let inputs = ControlInputs {
                throttle: 0.7,
                ..ControlInputs::default()
            };
            Self {
                spec,
                state,
                inputs,
            }
        }

        fn run(&mut self, seconds: f64) {
            for _ in 0..(seconds / SIM_DT_S) as usize {
                let ground = |_: f64, _: f64| 0.0;
                step_aircraft(
                    &self.spec,
                    &mut self.state,
                    &self.inputs,
                    DVec3::ZERO,
                    &ground,
                    SIM_DT_S,
                );
                self.inputs.panel.release();
            }
        }

        fn crank(&mut self) {
            self.crank_side(0);
        }

        fn crank_side(&mut self, side: usize) {
            self.inputs.panel.turn(Switch::Battery, true);
            self.inputs.panel.turn(Switch::Apu, true);
            self.run(0.1);
            self.inputs.panel.set_starter(side, StarterOrder::Start);
            let machine = &self.spec.systems.start;
            let left = 1.0 - self.state.systems.starter.speed;
            let runs_up_s = if machine.own_switch {
                left * machine.ready_s
            } else {
                0.0
            };
            self.run(runs_up_s + self.spec.engine.start.crank_s + 1.0);
        }

        /// Starts every engine, one after the other.
        fn start(&mut self) {
            for side in 0..self.state.engines().len() {
                self.crank_side(side);
                self.inputs.panel.turn(Switch::fuel(side), true);
                self.inputs.panel.turn(Switch::Generator, true);
                self.run(self.spec.engine.start.run_up_s + 8.0);
            }
        }
    }

    #[test]
    fn every_jet_starts_from_cold_in_under_a_minute() {
        for spec in test_jets() {
            let id = spec.id.clone();
            let mut jet = Bench::parked(spec);
            jet.run(1.0);
            assert_eq!(jet.state.systems.power(), Power::None, "{id}");
            assert!(jet.state.engine.n2 < 1e-6 && jet.state.engine.thrust_n == 0.0);
            jet.crank();
            let s = &jet.spec.engine.start;
            let turned = jet.state.engine_on(0);
            assert!(turned.n2 > s.light_off_n2, "{id}");
            assert!(!turned.running, "{id} runs without fuel");
            assert!(jet.spec.engine.count == 1 || jet.state.engine_on(1).n2 == 0.0);
            assert!(s.crank_s + s.run_up_s < 50.0, "{id}");
            jet.start();
            for e in jet.state.engines() {
                assert!(e.running && e.n2 > 0.98 * jet.spec.engine.n2_idle, "{id}");
            }
            assert_eq!(jet.state.systems.power(), Power::Full, "{id}");
            assert_eq!(jet.state.systems.pressure, 1.0, "{id}");
            assert!(!jet.state.systems.cranking(), "{id} still cranks");
        }
    }

    #[test]
    fn fuel_too_early_hangs_the_start_until_it_is_cut_off() {
        for spec in test_jets() {
            let mut jet = Bench::parked(spec);
            jet.inputs.panel.set_fuel(true);
            jet.crank();
            jet.run(20.0);
            let e = *jet.state.engine_on(0);
            assert!(e.hung && !e.running, "{}", jet.spec.id);
            assert!(e.n2 < jet.spec.engine.n2_idle * 0.6 && e.egt_c > 700.0);
            jet.inputs.panel.set_fuel(false);
            jet.run(1.0);
            assert!(!jet.state.engine.hung);
            jet.start();
            assert!(jet.state.engine.running, "{}", jet.spec.id);
        }
    }

    #[test]
    fn nothing_turns_without_a_battery_and_fuel_alone_does_nothing() {
        for spec in test_jets() {
            let mut jet = Bench::parked(spec);
            jet.inputs.panel.set_fuel(true);
            jet.inputs.panel.set_starter(0, StarterOrder::Start);
            jet.run(5.0);
            let e = jet.state.engine;
            assert!(!e.running && !e.hung && e.n2 == 0.0);
            // With a battery but no starter the engine still stands.
            jet.inputs.panel.turn(Switch::Battery, true);
            jet.run(5.0);
            assert!(!jet.state.engine.running && !jet.state.engine.hung);
        }
    }

    #[test]
    fn the_starter_can_be_stopped_and_gives_up_by_itself() {
        let spec = test_jets().remove(0);
        let mut jet = Bench::parked(spec);
        jet.crank();
        assert!(jet.state.systems.cranking());
        jet.inputs.panel.set_starter(0, StarterOrder::Stop);
        jet.run(0.1);
        assert!(!jet.state.systems.cranking());
        jet.inputs.panel.set_starter(0, StarterOrder::Start);
        jet.run(STARTER_LIMIT_S - 1.0);
        assert!(jet.state.systems.cranking());
        jet.run(2.0);
        assert!(!jet.state.systems.cranking());
    }

    #[test]
    fn a_forgotten_battery_runs_flat() {
        let spec = test_jets().remove(0);
        let mut jet = Bench::parked(spec);
        jet.inputs.panel.turn(Switch::Battery, true);
        jet.run(1.0);
        assert_eq!(jet.state.systems.power(), Power::Battery);
        jet.state.systems.electrics.battery_s = 2.0;
        jet.run(3.0);
        assert_eq!(jet.state.systems.power(), Power::None);
    }

    #[test]
    fn the_surfaces_stand_still_without_pressure() {
        for spec in test_jets() {
            let mut jet = Bench::parked(spec);
            jet.inputs.panel.turn(Switch::Battery, true);
            jet.inputs.pitch = 1.0;
            jet.inputs.roll = 1.0;
            jet.inputs.yaw = 1.0;
            jet.run(3.0);
            let s = jet.state.fbw.surfaces;
            assert_eq!(
                (s.stabilator_rad, s.aileron_rad, s.rudder_rad),
                (0.0, 0.0, 0.0)
            );
            assert_eq!(jet.state.gear.steer_rad, 0.0);
            jet.start();
            assert!(jet.state.fbw.surfaces.stabilator_rad.abs() > 0.1);
            assert!(jet.state.gear.steer_rad > 0.1);
        }
    }

    #[test]
    fn brake_and_chocks_hold_at_idle_and_the_jet_rolls_without_them() {
        for spec in test_jets() {
            let id = spec.id.clone();
            let mut jet = Bench::parked(spec);
            jet.start();
            let from = jet.state.pos_ned_m;
            jet.inputs.throttle = 0.1;
            jet.run(5.0);
            jet.inputs.panel.turn(Switch::ParkingBrake, false);
            jet.run(5.0);
            let crept = jet.state.pos_ned_m.distance(from);
            assert!(crept < 0.25, "{id}: moved {crept:.2} m on its chocks");
            jet.inputs.panel.turn(Switch::Chocks, false);
            jet.inputs.throttle = 0.35;
            jet.run(20.0);
            assert!(jet.state.tas_mps > 2.0, "{id}: {}", jet.state.tas_mps);
        }
    }

    #[test]
    fn a_dead_engine_in_the_air_leaves_control_and_can_be_lit_again() {
        for spec in test_jets() {
            let id = spec.id.clone();
            let mut jet = Bench::flying(spec);
            jet.inputs.panel.set_fuel(false);
            jet.run(20.0);
            assert!(!jet.state.engine.running && jet.state.engine.thrust_n == 0.0);
            assert!(jet.state.systems.electrics.emergency, "{id}");
            assert_eq!(jet.state.systems.control_power(), 1.0, "{id}");
            for side in 0..jet.state.engines().len() {
                jet.crank_side(side);
                jet.inputs.panel.turn(Switch::fuel(side), true);
                jet.run(jet.spec.engine.start.run_up_s + 5.0);
            }
            assert!(jet.state.all_engines_run(), "{id} did not light again");
            assert!(!jet.state.systems.electrics.emergency && !jet.state.gear.crashed);
        }
    }

    #[test]
    fn the_starter_needs_dense_air() {
        let spec = test_jets().remove(0);
        let mut jet = Bench::flying(spec);
        jet.state.pos_ned_m.z = -12_000.0;
        jet.inputs.panel.set_fuel(false);
        jet.run(5.0);
        jet.inputs.panel.set_starter(0, StarterOrder::Start);
        jet.run(0.5);
        assert!(!jet.state.systems.cranking());
    }

    /// What the jet's `systems.ron` hangs on these buses.
    fn hangs_on(spec: &AircraftSpec, buses: &[Bus]) -> Vec<Device> {
        let loads = spec.systems.electrics.loads.iter();
        let on = loads.filter(|l| buses.contains(&l.bus));
        on.map(|l| l.device).collect()
    }

    fn assert_powered(jet: &Bench, buses: &[Bus], when: &str) {
        let live = hangs_on(&jet.spec, buses);
        for l in &jet.spec.systems.electrics.loads {
            let works = jet.state.systems.electrics.powers(l.device);
            let id = &jet.spec.id;
            assert_eq!(works, live.contains(&l.device), "{id}, {when}: {l:?}");
        }
    }

    #[test]
    fn every_device_of_every_jet_goes_out_with_its_bus() {
        let all = [Bus::Main, Bus::Essential, Bus::Emergency, Bus::Battery];
        for spec in test_jets() {
            let mut jet = Bench::parked(spec.clone());
            jet.run(0.1);
            assert_powered(&jet, &[], "cold");
            jet.inputs.panel.turn(Switch::Battery, true);
            jet.run(0.1);
            assert_powered(&jet, &[Bus::Battery], "on battery");

            let mut jet = Bench::flying(spec);
            jet.run(0.1);
            assert_powered(&jet, &all, "in flight");
            for side in 0..2 {
                jet.inputs.panel.turn(Switch::generator(side), false);
            }
            jet.run(0.1);
            let sources = &jet.spec.systems.electrics.sources;
            let standby = sources.iter().find(|s| s.source == PowerSource::Standby);
            let kept = standby.map_or(vec![Bus::Emergency, Bus::Battery], |s| s.buses.clone());
            assert_powered(&jet, &kept, "without its generators");
            assert_eq!(jet.state.systems.electrics.emergency, standby.is_none());

            jet.inputs.panel.set_fuel(false);
            jet.run(20.0);
            assert_powered(&jet, &[Bus::Emergency, Bus::Battery], "gliding");
            assert_eq!(jet.state.systems.control_power(), 1.0);
            jet.state.systems.electrics.emergency_s = 0.0;
            jet.run(0.1);
            assert_powered(&jet, &[Bus::Battery], "without emergency power");
            jet.state.systems.electrics.battery_s = 0.0;
            jet.run(0.1);
            assert_powered(&jet, &[], "with nothing left");
            assert_eq!(jet.state.systems.control_power(), 0.0);
        }
    }

    #[test]
    fn one_generator_of_a_twin_feeds_everything_while_the_tie_is_closed() {
        for spec in test_jets().into_iter().filter(|s| s.engine.count == 2) {
            for side in 0..2 {
                let mut jet = Bench::flying(spec.clone());
                jet.inputs.panel.turn(Switch::generator(side), false);
                jet.run(0.1);
                assert_eq!(jet.state.systems.power(), Power::Full, "{}", spec.id);
                jet.inputs.panel.turn(Switch::BusTie, true);
                jet.run(0.1);
                let live = |b| jet.state.systems.electrics.live(b);
                assert_eq!(live(Bus::Main), side == 1, "{}", spec.id);
                assert_eq!(live(Bus::Essential), side == 0, "{}", spec.id);
            }
        }
    }

    #[test]
    fn a_hit_throws_the_generator_off_until_it_is_reset() {
        let mut jet = Bench::flying(test_jets().remove(0));
        jet.run(0.1);
        jet.state.engine.health = 0.8;
        jet.run(0.1);
        assert_eq!(jet.state.systems.electrics.tripped, [true, false]);
        assert!(!jet.state.systems.electrics.powers(Device::Radar));
        jet.inputs.panel.set(Switch::ElectricReset, 1);
        jet.run(0.1);
        assert_eq!(jet.state.systems.power(), Power::Full);
        // An engine that is all but gone has no generator to take back.
        jet.state.engine.health = 0.2;
        jet.run(0.1);
        jet.inputs.panel.set(Switch::ElectricReset, 1);
        jet.run(0.1);
        assert_ne!(jet.state.systems.power(), Power::Full);
    }

    #[test]
    fn the_emergency_unit_obeys_its_switches_and_saves_fuel_on_engine_air() {
        let mut jet = Bench::parked(test_jets().remove(0));
        jet.start();
        assert!(!jet.state.systems.electrics.emergency);
        jet.inputs.panel.turn(Switch::EmergencyPowerTest, true);
        jet.run(2.0);
        let e = jet.state.systems.electrics;
        assert!(e.emergency && e.emergency_s == EMERGENCY_S);
        jet.inputs.panel.turn(Switch::EmergencyPowerTest, false);
        jet.inputs.panel.set_fuel(false);
        jet.inputs.panel.turn(Switch::EmergencyPowerOn, true);
        jet.run(40.0);
        let e = jet.state.systems.electrics;
        assert!(e.emergency && e.emergency_s < EMERGENCY_S);
        jet.inputs.panel.turn(Switch::EmergencyPowerOff, true);
        jet.run(0.1);
        assert!(!jet.state.systems.electrics.emergency);
    }

    #[test]
    fn a_jet_with_a_flat_battery_gets_a_cart() {
        for spec in test_jets() {
            let id = spec.id.clone();
            let mut jet = Bench::parked(spec);
            jet.state.systems.electrics.battery_s = 0.0;
            jet.inputs.panel.turn(Switch::Battery, true);
            jet.run(25.0);
            assert!(jet.state.systems.electrics.cart, "{id}");
            if jet.spec.systems.electrics.external_reset {
                assert_eq!(jet.state.systems.power(), Power::None, "{id}");
                jet.inputs.panel.turn(Switch::ExternalPower, true);
                jet.run(0.1);
                jet.inputs.panel.turn(Switch::ExternalPower, false);
            }
            jet.start();
            assert!(jet.state.all_engines_run(), "{id}");
            jet.inputs.panel.turn(Switch::Chocks, false);
            jet.run(0.1);
            assert!(!jet.state.systems.electrics.cart, "{id}: it is taken away");
        }
    }

    #[test]
    fn a_jet_fuel_starter_has_only_as_many_tries_as_bottles() {
        let mut jet = Bench::flying(test_jets().remove(0));
        jet.inputs.panel.set_fuel(false);
        jet.run(20.0);
        let mut tries = 0;
        while tries < 5 {
            jet.inputs.panel.set_starter(0, StarterOrder::Start);
            jet.run(0.1);
            if !jet.state.systems.cranking() {
                break;
            }
            tries += 1;
            jet.inputs.panel.set_starter(0, StarterOrder::Stop);
            jet.run(0.1);
        }
        assert_eq!(tries, 2);
        // The emergency unit's pressure fills them again.
        jet.run(50.0);
        assert_eq!(jet.state.systems.starter.bottles, 1);
    }

    #[test]
    fn a_running_engine_starts_the_other_where_the_jet_can_do_that() {
        for spec in test_jets().into_iter().filter(|s| s.engine.count == 2) {
            let (id, able) = (spec.id.clone(), spec.systems.start.crossbleed);
            let mut jet = Bench::flying(spec);
            jet.inputs.panel.turn(Switch::Apu, false);
            jet.inputs.panel.turn(Switch::Fuel2, false);
            jet.run(20.0);
            jet.inputs.panel.set_starter(1, StarterOrder::Start);
            jet.run(0.1);
            assert_eq!(jet.state.systems.cranking(), able, "{id}");
        }
    }

    #[test]
    fn with_a_helper_a_start_needs_no_more_hands_than_it_did() {
        for spec in test_jets() {
            let id = spec.id.clone();
            let mut jet = Bench::parked(spec);
            let mut helper = Helper::default();
            let mut run = |jet: &mut Bench, seconds: f64| {
                for _ in 0..(seconds / SIM_DT_S) as usize {
                    let (state, spec) = (&jet.state.systems, &jet.spec.systems);
                    helper.step(&mut jet.inputs.panel, state, spec, |_| true);
                    jet.run(1.5 * SIM_DT_S);
                }
            };
            jet.inputs.panel.turn(Switch::Battery, true);
            run(&mut jet, 1.0);
            for side in (0..jet.state.engines().len()).rev() {
                jet.inputs.panel.set_starter(side, StarterOrder::Start);
                run(&mut jet, 35.0);
                jet.inputs.panel.turn(Switch::fuel(side), true);
                run(&mut jet, jet_run_up_s(&id));
            }
            jet.inputs.panel.turn(Switch::Generator, true);
            jet.inputs.panel.turn(Switch::ExteriorLights, true);
            run(&mut jet, 0.1);
            assert!(jet.state.all_engines_run(), "{id}");
            assert_eq!(jet.state.systems.power(), Power::Full, "{id}");
            // Everything stands as in a jet that begins in the air.
            let machine = jet.spec.systems.start.machine;
            for (s, at) in Panel::default().moved_since(&jet.inputs.panel) {
                let own = !s.is_helped() || s == Switch::Apu && machine == StartMachine::Apu;
                assert!(own, "{id}: {s:?} should be at {at}");
            }
        }
    }

    fn jet_run_up_s(id: &str) -> f64 {
        let jets = test_jets();
        let spec = jets.iter().find(|s| s.id == id).expect("a jet");
        spec.engine.start.run_up_s + 8.0
    }

    #[test]
    fn the_helper_leaves_alone_what_the_pilot_touched_and_resets_generators() {
        for spec in test_jets().into_iter().take(2) {
            let mut jet = Bench::flying(spec);
            let mut helper = Helper::default();
            jet.inputs.panel.turn(Switch::Generator2, false);
            helper.touch(Switch::Generator2);
            jet.state.systems.electrics.tripped[0] = true;
            // The first jet has a reset button, the second has not.
            let button = jet.spec.id == "f16c";
            for _ in 0..4 {
                let (state, spec) = (&jet.state.systems, &jet.spec.systems);
                let has = |s| button || s != Switch::ElectricReset;
                helper.step(&mut jet.inputs.panel, state, spec, has);
                jet.run(1.5 * SIM_DT_S);
            }
            assert_eq!(jet.state.systems.electrics.tripped, [false; 2]);
            assert!(jet.inputs.panel.on(Switch::Generator));
            assert!(!jet.inputs.panel.on(Switch::Generator2));
        }
    }

    #[test]
    fn wheels_do_not_come_up_without_pressure() {
        let mut dead = SystemsState::cold();
        assert!(dead.gear_down(false, 1.0));
        assert!(!dead.gear_down(false, 0.0), "raised wheels stay raised");
        dead.pressure = 1.0;
        assert!(!dead.gear_down(false, 1.0));
    }
}
