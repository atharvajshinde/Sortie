//! The jet's own systems: electrics, starter, hydraulics and brakes.
//!
//! The pilot sets the [`Panel`]; [`SystemsState`] follows it once per tick.
//! With every switch in its flight position and the engine running, nothing
//! here changes how the jet flies.

mod air;
mod armament;
mod defence;
mod electrics;
mod engine_care;
pub mod exchange;
mod faults;
mod flight_control;
mod fuel;
mod helper;
mod hydraulics;
mod navigation;
mod panel;
mod radar;
mod radios;
pub mod spec;
mod start;
mod up_front;

pub use air::AirState;
pub use armament::{Armament, BOMB_COUNT, BOMB_FUSE_S, BOMB_SPACING_M, Refusal, fuse_s, station};
pub(crate) use armament::{Moment, bay_of, kept_shut};
pub(crate) use defence::FLAME_SEEN_M;
pub use defence::{Danger, Defence, DispenserMode, JammerState, Release};
pub use electrics::{Electrics, Place, Power};
pub use engine_care::EngineCare;
pub(crate) use engine_care::Fire;
pub use faults::{FLIGHT_CHANNELS, Failures, Faults, Part, PartBox, Rules};
pub(crate) use faults::{blasted, struck};
pub use flight_control::{Aids, FlightControl, Lateral, Vertical};
pub(crate) use flight_control::{Attitude, Stick};
pub use fuel::{FuelState, GRAVITY_CEILING_M, MAX_EXTERNAL, MAX_TANKS, Supply};
pub use helper::{Group, Groups, Handling, Helper, wanted};
pub use hydraulics::{Hydraulics, MAX_HYDRAULICS, SurfacePower, Wheel};
pub use navigation::{
    Landing, MOST_POINTS, Motion, Navigation, STANDARD_HPA, Source, Station, Steerpoint, Tacan,
};
pub use panel::{KNOB_FULL, Panel, Switch};
pub use radar::{Radar, RadarHealth, RadarMode, Track};
pub use radios::{CHANNELS, Radios, Speaker};
pub use start::{Crank, Starter};
pub use up_front::{LINES, Page, UpFront};

use serde::{Deserialize, Serialize};

use crate::propulsion::{EngineFeed, EngineState};
use spec::{Consumer, Device, SystemsSpec};

/// Seconds a full battery carries the jet without a generator (estimated).
pub const BATTERY_S: f64 = 600.0;
/// Seconds of the emergency power unit in the air (estimated; the F-16's
/// EPU typically lasts 10 to 17 minutes).
pub const EMERGENCY_S: f64 = 600.0;
/// The starter lets go of the engine at this core speed.
const STARTER_OUT_N2: f64 = 0.55;
/// It also stops by itself after this time.
const STARTER_LIMIT_S: f64 = 60.0;
/// Chocks hold a jet that stands; one already rolling has jumped them.
const CHOCKS_HOLD_BELOW_MPS: f64 = 1.0;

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
    /// Hydraulic systems, brakes and tyres.
    pub hydraulics: Hydraulics,
    /// The best hydraulic pressure there is, `0.0..=1.0` of normal.
    pub pressure: f64,
    /// Cabin, oxygen, cooling and ice.
    pub air: AirState,
    /// Engine control and fire.
    pub care: EngineCare,
    /// Trim, self-test and autopilot.
    pub flight: FlightControl,
    /// The parking brake is set or the chocks are in.
    pub wheels_held: bool,
    /// What is broken.
    pub faults: Faults,
}

impl Default for SystemsState {
    /// Everything runs.
    fn default() -> Self {
        Self {
            electrics: Electrics::default(),
            starter: Starter::ready(None),
            fuel: FuelState::default(),
            engines_run: true,
            hydraulics: Hydraulics::default(),
            pressure: 1.0,
            air: AirState::default(),
            care: EngineCare::default(),
            flight: FlightControl::default(),
            wheels_held: false,
            faults: Faults::default(),
        }
    }
}

impl SystemsState {
    /// Dead and without pressure.
    pub fn cold() -> Self {
        Self {
            electrics: Electrics::cold(),
            engines_run: false,
            hydraulics: Hydraulics::cold(),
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

    /// Follows the switches and the engines for one step. `fuel_kg` is what
    /// the jet has on board.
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
            .step(&spec.electrics, (panel, &self.faults), engines, at, dt_s);
        self.air.step(
            &spec.air,
            (panel, &self.electrics, &self.faults),
            engines,
            at,
            dt_s,
        );
        if self.air.hot {
            self.electrics.cut_hot();
        }
        let whole = !self.faults.has(Part::Starter);
        let feeds = (self.power(), self.pressure, whole);
        self.starter
            .step((&spec.start, start), panel, engines, feeds, at, dt_s);

        let hydraulics = &spec.hydraulics;
        for i in 0..hydraulics.systems.len() {
            if self.faults.has(Part::Pump(i as u8)) {
                self.hydraulics.drain(i);
            }
        }
        let emergency = self.electrics.emergency;
        self.hydraulics.step(hydraulics, engines, emergency, dt_s);
        self.pressure = self.hydraulics.best(hydraulics);

        let pumps = self.electrics.powers(Device::FuelPumps);
        let door = self.hydraulics.power(hydraulics, Consumer::AirRefuel);
        let feeds = (pumps, door, at.altitude_m);
        self.fuel.step(&spec.fuel, panel, feeds, fuel_kg, dt_s);
    }

    /// What the engine on this side gets in this step.
    pub fn feed(&self, panel: &Panel, side: usize, supply: Supply) -> EngineFeed {
        EngineFeed {
            fuel: panel.fuel(side)
                && panel.on(Switch::engine_master(side))
                && !panel.on(Switch::EngineFuel)
                && supply.reaches[side.min(1)],
            spark: self.power() != Power::None,
            cranked: self.starter.turns(side),
        }
    }

    /// How well each control surface obeys: they need pressure or motors, and
    /// a live flight computer.
    pub fn surface_power(&self, spec: &SystemsSpec) -> SurfacePower {
        let motors = if self.electrics.powers(Device::Actuators) {
            self.faults.motors()
        } else {
            0.0
        };
        let p = self.hydraulics.surfaces(&spec.hydraulics, motors);
        let alive = if self.electrics.powers(Device::FlightControls) {
            self.faults.computer()
        } else {
            0.0
        };
        SurfacePower {
            tail: p.tail * alive,
            roll: p.roll * alive,
            rudder: p.rudder * alive,
            leading: p.leading * alive,
            flaps: if self.faults.has(Part::Flaps) {
                0.0
            } else {
                p.flaps * alive
            },
            airbrake: p.airbrake * alive,
            canards: p.canards * alive,
        }
    }

    /// Whether something heavy on the hydraulics still moves.
    pub fn moves(&self, spec: &SystemsSpec, what: Consumer) -> bool {
        self.hydraulics.moves(&spec.hydraulics, what)
    }

    /// How well the nosewheel obeys the pedals.
    pub fn steering_power(&self, spec: &SystemsSpec) -> f64 {
        let alive = self.electrics.powers(Device::FlightControls);
        let p = self.hydraulics.power(&spec.hydraulics, Consumer::Steering);
        if alive {
            p * self.faults.computer()
        } else {
            0.0
        }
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

        /// Stick and pedals move the jet.
        fn obeys(&self) -> bool {
            let p = self.state.systems.surface_power(&self.spec.systems);
            p.tail > 0.3 && p.roll > 0.3 && p.rudder > 0.3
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
            for side in 0..self.state.banks().1 {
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
            let e = jet.state.engine_on(0);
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
            // The battery alone runs the F-35A's electric motors.
            let motors = !jet.spec.systems.hydraulics.electric.is_empty();
            for angle in [s.stabilator_rad, s.aileron_rad, s.rudder_rad] {
                assert_eq!(angle != 0.0, motors, "{}", jet.spec.id);
            }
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
            // The same share of dry thrust for engines without afterburner.
            let dry = if jet.spec.engine.has_afterburner() {
                1.0
            } else {
                1.0 / 0.95
            };
            jet.inputs.throttle = 0.35 * dry;
            jet.run(20.0);
            let least_mps = if jet.state.multi.is_some() { 0.8 } else { 2.0 };
            assert!(jet.state.tas_mps > least_mps, "{id}: {}", jet.state.tas_mps);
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
            assert!(jet.obeys(), "{id}");
            for side in 0..jet.state.banks().1 {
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
            assert!(jet.obeys());
            jet.state.systems.electrics.emergency_s = 0.0;
            jet.run(0.1);
            assert_powered(&jet, &[Bus::Battery], "without emergency power");
            jet.state.systems.electrics.battery_s = 0.0;
            jet.run(0.1);
            assert_powered(&jet, &[], "with nothing left");
            assert!(!jet.obeys());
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
            for side in (0..jet.state.banks().1).rev() {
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

    /// What hangs on the systems of this jet, each thing once.
    fn consumers(spec: &AircraftSpec) -> Vec<Consumer> {
        let mut all = Vec::new();
        for c in spec
            .systems
            .hydraulics
            .systems
            .iter()
            .flat_map(|s| &s.consumers)
        {
            if !all.contains(c) {
                all.push(*c);
            }
        }
        all
    }

    /// A flying jet whose systems named in `lost` ran dry.
    fn drained(spec: &AircraftSpec, lost: &[usize]) -> Bench {
        let mut jet = Bench::flying(spec.clone());
        lost.iter()
            .for_each(|i| jet.state.systems.hydraulics.drain(*i));
        jet.run(9.0);
        jet
    }

    #[test]
    fn a_lost_system_takes_what_hangs_on_it_and_nothing_else() {
        for spec in test_jets() {
            let (id, h) = (&spec.id, &spec.systems.hydraulics);
            let count = h.systems.len();
            // Every system alone, and every set of them.
            for set in 1..1usize << count {
                let lost: Vec<_> = (0..count).filter(|i| set >> i & 1 == 1).collect();
                let jet = drained(&spec, &lost);
                for c in consumers(&spec) {
                    let on: Vec<_> = (0..count)
                        .filter(|i| h.systems[*i].consumers.contains(&c))
                        .collect();
                    let gone = on.iter().filter(|i| lost.contains(i)).count();
                    let power = jet.state.systems.hydraulics.power(h, c);
                    let when = format!("{id} without {lost:?}: {c:?} has {power}");
                    if gone == 0 {
                        assert_eq!(power, 1.0, "{when}");
                    } else if gone == on.len() {
                        assert_eq!(power, 0.0, "{when}");
                    } else {
                        assert!((0.5..0.95).contains(&power), "{when}");
                    }
                }
            }
        }
    }

    #[test]
    fn surfaces_slow_down_with_one_system_and_stop_with_the_last() {
        for spec in test_jets() {
            let all: Vec<_> = (0..spec.systems.hydraulics.systems.len()).collect();
            let moved = |lost: &[usize]| {
                let mut jet = drained(&spec, lost);
                let was = jet.state.fbw.surfaces.aileron_rad;
                jet.inputs.roll = 1.0;
                jet.run(3.0 * SIM_DT_S);
                (jet.state.fbw.surfaces.aileron_rad - was).abs()
            };
            let (full, one, none) = (moved(&[]), moved(&[0]), moved(&all));
            let id = &spec.id;
            assert!(full > 0.0);
            if spec.systems.hydraulics.electric.is_empty() {
                assert!(one < 0.95 * full && one > 0.4 * full, "{id}: {one} {full}");
                assert_eq!(none, 0.0, "{id}");
            } else {
                assert!((one - full).abs() < 0.1 * full && none > 0.9 * full, "{id}");
            }
        }
    }

    #[test]
    fn wheels_fall_but_do_not_come_up_without_pressure() {
        for spec in test_jets() {
            let id = spec.id.clone();
            let all: Vec<_> = (0..spec.systems.hydraulics.systems.len()).collect();
            let mut jet = drained(&spec, &all);
            assert_eq!(
                jet.state.gear.deploy, 0.0,
                "{id}: raised wheels stay raised"
            );
            jet.inputs.gear_down = true;
            jet.run(1.0);
            // Only the F-16C has a button for it.
            assert_eq!(jet.state.gear.deploy == 0.0, id == "f16c", "{id}");
            assert_eq!(jet.state.systems.hydraulics.needs_release, id == "f16c");
            jet.inputs.panel.turn(Switch::GearRelease, true);
            jet.run(12.0);
            assert_eq!(jet.state.gear.deploy, 1.0, "{id}");
            jet.inputs.gear_down = false;
            jet.run(3.0);
            assert_eq!(jet.state.gear.deploy, 1.0, "{id}: they came up");
        }
    }

    #[test]
    fn the_helper_lets_the_wheels_fall() {
        let spec = test_jets().remove(0);
        assert_eq!(spec.id, "f16c");
        let mut jet = drained(&spec, &[0, 1]);
        jet.inputs.gear_down = true;
        jet.run(0.1);
        Helper::default().step(
            &mut jet.inputs.panel,
            &jet.state.systems,
            &spec.systems,
            |_| true,
        );
        jet.run(12.0);
        assert_eq!(jet.state.gear.deploy, 1.0);
    }

    #[test]
    fn a_dead_engine_takes_the_system_that_it_drives() {
        for spec in test_jets() {
            if spec.systems.engines() < 2 {
                continue;
            }
            let mut jet = Bench::flying(spec);
            jet.inputs.panel.turn(Switch::Fuel, false);
            jet.run(60.0);
            let h = &jet.spec.systems.hydraulics;
            let left: Vec<_> = jet.state.systems.hydraulics.pressures(h).collect();
            assert!(
                left[0] < 1.0 && left[1..].iter().all(|p| *p == 1.0),
                "{left:?}"
            );
        }
    }

    /// A jet that rolls at this speed on level ground.
    fn rolling(spec: AircraftSpec, speed_mps: f64) -> Bench {
        let state = AircraftState::on_runway(&spec, 0.0, 0.0, 0.0, 0.0, 0.5);
        let inputs = ControlInputs {
            throttle: 0.0,
            gear_down: true,
            ..ControlInputs::default()
        };
        let mut jet = Bench {
            spec,
            state,
            inputs,
        };
        jet.run(1.0);
        jet.state.vel_ned_mps = jet.state.att * DVec3::X * speed_mps;
        jet
    }

    #[test]
    fn the_accumulator_brakes_a_counted_number_of_times() {
        for spec in test_jets() {
            let id = spec.id.clone();
            let all = 0..spec.systems.hydraulics.systems.len();
            let mut jet = rolling(spec, 30.0);
            all.for_each(|i| jet.state.systems.hydraulics.drain(i));
            jet.run(9.0);
            let uses = jet.spec.systems.hydraulics.brake_uses;
            for n in 0..=uses {
                jet.state.vel_ned_mps = jet.state.att * DVec3::X * 30.0;
                jet.inputs.brake_l = 1.0;
                jet.inputs.brake_r = 1.0;
                jet.run(1.0);
                let braked = jet.state.vel_ned_mps.length() < 28.0;
                assert_eq!(braked, n < uses, "{id}: use {n}");
                jet.inputs.brake_l = 0.0;
                jet.inputs.brake_r = 0.0;
                jet.run(0.2);
            }
            let h = &jet.spec.systems.hydraulics;
            assert_eq!(jet.state.systems.hydraulics.brake_uses_left(h), 0);
        }
    }

    #[test]
    fn without_anti_skid_the_tyres_lock_and_burst() {
        for spec in test_jets() {
            let id = spec.id.clone();
            let stop = |off: bool| {
                let mut jet = rolling(spec.clone(), 60.0);
                jet.inputs.panel.turn(Switch::AntiSkid, off);
                jet.inputs.brake_l = 1.0;
                jet.inputs.brake_r = 1.0;
                jet.run(4.0);
                (jet.state.vel_ned_mps.length(), jet.state.systems.hydraulics)
            };
            let ((held, sound), (slid, locked)) = (stop(false), stop(true));
            assert!(slid > held + 1.0, "{id}: {slid} {held}");
            assert!((0..2).all(|s| locked.tyre_burst(s) && !sound.tyre_burst(s)));
        }
    }

    #[test]
    fn each_brake_channel_hangs_on_its_bus() {
        let mut jet = rolling(test_jets().remove(0), 30.0);
        // Without engine and generator the essential bus is dead.
        jet.inputs.panel.set_fuel(false);
        jet.run(15.0);
        let obey = |jet: &Bench| {
            let s = &jet.state.systems;
            Hydraulics::brakes_obey(
                &jet.spec.systems.hydraulics,
                &jet.inputs.panel,
                &s.electrics,
            )
        };
        assert!(!jet.state.systems.electrics.live(Bus::Essential) && !obey(&jet));
        let (s, spec) = (&jet.state.systems, &jet.spec.systems);
        assert_eq!(
            wanted(Switch::BrakeChannel, &jet.inputs.panel, s, spec),
            Some(1)
        );
        jet.inputs.panel.turn(Switch::BrakeChannel, true);
        assert!(obey(&jet));
    }

    #[test]
    fn the_launch_bar_comes_down_on_the_ground_and_keeps_the_wheels_out() {
        let spec = test_jets().into_iter().find(|s| s.id == "fa18c");
        let spec = spec.expect("there is an F/A-18C");
        let mut up = Bench::flying(spec.clone());
        up.inputs.panel.turn(Switch::LaunchBar, true);
        up.run(3.0);
        assert_eq!(up.state.systems.hydraulics.launch_bar, 0.0);
        let mut jet = rolling(spec, 0.0);
        jet.inputs.panel.turn(Switch::LaunchBar, true);
        jet.run(3.0);
        assert_eq!(jet.state.systems.hydraulics.launch_bar, 1.0);
        up.state.gear.deploy = 1.0;
        up.state.systems.hydraulics = jet.state.systems.hydraulics;
        up.run(2.0);
        assert_eq!(up.state.gear.deploy, 1.0);
        up.inputs.panel.turn(Switch::LaunchBar, false);
        up.run(12.0);
        assert_eq!(up.state.gear.deploy, 0.0);
    }
    /// A jet that flies level at this height.
    fn high(spec: AircraftSpec, altitude_m: f64) -> Bench {
        let at = DVec3::new(0.0, 0.0, -altitude_m);
        let mut jet = Bench::flying(spec);
        jet.state = AircraftState::airborne(&jet.spec, at, 0.0, 250.0, 0.8, 0.7);
        jet.inputs.throttle = 0.9;
        jet
    }

    #[test]
    fn the_cabin_keeps_its_height_until_its_air_is_lost() {
        for spec in test_jets() {
            let id = spec.id.clone();
            let mut jet = high(spec, 6_500.0);
            jet.run(5.0);
            let kept_m = jet.state.systems.air.cabin_altitude_m();
            assert!((2_300.0..2_700.0).contains(&kept_m), "{id}: {kept_m}");
            assert!(jet.state.systems.air.blind() == 0.0 && jet.state.systems.air.suit);
            jet.inputs.panel.set(Switch::AirSource, 2);
            jet.run(5.0);
            let air = jet.state.systems.air;
            assert!(air.fog > 0.5, "{id} has no fog");
            assert!(air.cabin_altitude_m() > 5_500.0, "{id}");
            // The mask still gives oxygen.
            assert_eq!(air.hypoxia, 0.0, "{id}");
            jet.inputs.panel.set(Switch::AirSource, 1);
            jet.run(30.0);
            let air = jet.state.systems.air;
            assert!(air.fog == 0.0 && air.cabin_altitude_m() < 3_500.0, "{id}");
        }
    }

    #[test]
    fn a_pilot_without_oxygen_faints_and_the_bottle_brings_them_back() {
        for spec in test_jets() {
            let id = spec.id.clone();
            let mut jet = high(spec, 11_000.0);
            jet.inputs.panel.set(Switch::AirSource, 2);
            jet.inputs.panel.turn(Switch::OxygenSupply, true);
            jet.run(90.0);
            assert_eq!(jet.state.systems.air.hypoxia, 1.0, "{id}");
            let (state, spec) = (&jet.state.systems, &jet.spec.systems);
            let bottle = wanted(Switch::OxygenEmergency, &jet.inputs.panel, state, spec);
            assert_eq!(bottle, Some(0));
            // Nobody flew it meanwhile.
            jet.state.pos_ned_m.z = -9_000.0;
            jet.state.vel_ned_mps = DVec3::X * 250.0;
            jet.inputs.panel.set(Switch::OxygenEmergency, 0);
            jet.run(20.0);
            let air = jet.state.systems.air;
            assert!(air.breathes && !air.supplied && air.hypoxia == 0.0, "{id}");
            let air_spec = &jet.spec.systems.air;
            assert!(
                air.emergency_left_s(air_spec) < air_spec.emergency_oxygen_s,
                "{id}"
            );
        }
    }

    #[test]
    fn avionics_without_cooling_shut_down_and_come_back() {
        for spec in test_jets() {
            let id = spec.id.clone();
            let mut jet = high(spec, 3_000.0);
            jet.inputs.panel.set(Switch::AirSource, 0);
            jet.run(200.0);
            assert!(jet.state.systems.electrics.powers(Device::Displays), "{id}");
            jet.run(110.0);
            assert!(
                !jet.state.systems.electrics.powers(Device::Displays),
                "{id}"
            );
            assert!(jet.state.systems.electrics.powers(Device::FlightControls));
            jet.inputs.panel.set(Switch::AirSource, 1);
            jet.run(40.0);
            assert!(jet.state.systems.electrics.powers(Device::Displays), "{id}");
        }
    }

    #[test]
    fn ice_forms_only_in_cold_cloud_without_heat() {
        for spec in test_jets() {
            let id = spec.id.clone();
            let iced = |altitude_m: f64, cloud: bool, heated: bool| {
                let mut jet = high(spec.clone(), altitude_m);
                if !heated {
                    for s in [Switch::AntiIce, Switch::AntiIce2] {
                        jet.inputs.panel.set(s, 2);
                    }
                    jet.inputs.panel.set(Switch::ProbeHeat, 1);
                    jet.inputs.panel.set(Switch::WindshieldHeat, 0);
                }
                jet.state.systems.air.in_cloud = cloud;
                jet.run(40.0);
                (jet.state.systems.air, jet.state.engine.thrust_n)
            };
            let (clear, whole_n) = iced(4_000.0, true, true);
            assert!(
                clear.probe_ice == 0.0 && clear.engine_ice == [0.0; 2],
                "{id}"
            );
            assert_eq!(iced(4_000.0, false, false).0.blind(), 0.0, "{id}: no cloud");
            assert_eq!(iced(1_000.0, true, false).0.blind(), 0.0, "{id}: warm");
            let (bad, less_n) = iced(4_000.0, true, false);
            assert!(bad.probe_share() < 0.3 && bad.blind() > 0.3, "{id}");
            assert!(less_n < 0.85 * whole_n, "{id}: {less_n} of {whole_n}");
        }
    }

    #[test]
    fn a_fire_dies_without_fuel_and_at_once_with_the_bottle() {
        use crate::damage::{DamageState, step_damage};
        for spec in test_jets() {
            let id = spec.id.clone();
            // How long it burns, or `None` if it goes on; and what it has cut.
            let burns = |cut: bool, bottle: bool| {
                let mut jet = Bench::flying(spec.clone());
                let mut damage = DamageState {
                    on_fire: true,
                    ..DamageState::default()
                };
                jet.inputs.panel.set_fuel(!cut);
                jet.inputs
                    .panel
                    .set(Switch::FireExtinguisher, u8::from(bottle));
                for tick in 0..(18.0 / SIM_DT_S) as usize {
                    jet.run(1.5 * SIM_DT_S);
                    step_damage(&mut jet.state, &mut damage, 1.0, SIM_DT_S);
                    if !damage.on_fire {
                        return (Some(tick as f64 * SIM_DT_S), jet);
                    }
                }
                (None, jet)
            };
            let (alone, jet) = burns(false, true);
            // A crew with many engines shuts the burnt one down in the end.
            let burnt_out = jet.state.multi.is_some() && alone.is_some_and(|s| s > 5.0);
            assert!(
                alone.is_none() || burnt_out,
                "{id}: the bottle alone is not enough"
            );
            let h = &jet.spec.systems.hydraulics;
            let least = jet.state.systems.hydraulics.pressures(h);
            assert!(least.fold(1.0, f64::min) < 0.5, "{id}: it cut no line");
            let (starved, _) = burns(true, false);
            assert!(starved.is_some_and(|s| (14.0..16.0).contains(&s)), "{id}");
            assert!(burns(true, true).0.is_some_and(|s| s < 0.1), "{id}");
        }
    }

    #[test]
    fn the_backup_gives_less_and_stalls_when_the_throttle_is_thrown_open() {
        for spec in test_jets() {
            let id = spec.id.clone();
            let thrust = |backup: bool| {
                let mut jet = Bench::flying(spec.clone());
                for side in 0..2 {
                    let s = Switch::engine_control(side);
                    jet.inputs.panel.turn(s, backup);
                }
                jet.inputs.throttle = 1.0;
                jet.run(8.0);
                (jet.state.engine.thrust_n, jet.state.engine.afterburner)
            };
            let ((full_n, burner), (less_n, none)) = (thrust(false), thrust(true));
            let reheats = spec.engine.has_afterburner();
            let share = if reheats { 0.75 } else { 0.95 };
            assert_eq!(burner > 0.9, reheats, "{id}");
            assert!(none == 0.0 && less_n < share * full_n, "{id}");

            let mut care = SystemsState::default();
            let mut panel = Panel::default();
            panel.turn(Switch::EngineControl, true);
            let slow = (0.45, 100.0);
            care.step_care(&panel, 0.2, slow, SIM_DT_S);
            assert!(!care.care.stalled(0));
            care.step_care(&panel, 0.4, slow, SIM_DT_S);
            assert!(care.care.stalled(0) && !care.care.stalled(1), "{id}");
            (0..400).for_each(|_| care.step_care(&panel, 0.4, slow, SIM_DT_S));
            assert!(!care.care.stalled(0) && care.care.burner_locked[0]);
            assert_eq!(
                wanted(Switch::AfterburnerReset, &panel, &care, &spec.systems),
                Some(1)
            );
            panel.turn(Switch::AfterburnerReset, true);
            care.step_care(&panel, 0.4, slow, SIM_DT_S);
            assert!(!care.care.burner_locked[0]);
        }
    }
    #[test]
    fn the_autopilot_holds_height_and_heading_for_ten_minutes() {
        for spec in test_jets() {
            let id = spec.id.clone();
            let mut jet = high(spec, 5_000.0);
            // A heavy jet cruises with much of its thrust.
            jet.inputs.throttle = if jet.state.multi.is_some() { 0.78 } else { 0.6 };
            jet.run(10.0);
            let (h, _, _) = jet.state.euler_rad();
            let height_m = jet.state.altitude_m();
            jet.inputs.panel.turn(Switch::Autopilot, true);
            for minute in 0..10 {
                jet.run(60.0);
                let off_m = jet.state.altitude_m() - height_m;
                assert!(off_m.abs() < 30.0, "{id}: {off_m} m after {minute} min");
                assert!(jet.state.systems.flight.holds.is_some(), "{id} let go");
            }
            let off = (jet.state.euler_rad().0 - h).sin();
            assert!(off.abs() < 0.03, "{id}: {off} rad");
            // The stick takes the jet back.
            jet.inputs.pitch = 0.5;
            jet.run(0.1);
            assert!(jet.state.systems.flight.holds.is_none(), "{id}");
        }
    }

    #[test]
    fn its_switches_hold_what_they_say_and_fall_back() {
        let mut jet = high(test_jets().remove(0), 5_000.0);
        jet.inputs.throttle = 0.7;
        jet.inputs.roll = 0.3;
        jet.run(0.8);
        jet.inputs.roll = 0.0;
        jet.run(0.5);
        let bank = jet.state.euler_rad().2;
        assert!(bank > 0.2);
        jet.inputs.panel.set(Switch::AutopilotPitch, 2);
        jet.run(30.0);
        assert!((jet.state.euler_rad().2 - bank).abs() < 0.1);
        jet.inputs.panel.set(Switch::AutopilotRoll, 1);
        jet.run(30.0);
        assert!(
            jet.state.euler_rad().2.abs() < 0.1,
            "a heading needs level wings"
        );
        jet.inputs.roll = 0.6;
        jet.run(0.1);
        assert!(jet.state.systems.flight.dropped);
        jet.inputs.roll = 0.0;
        jet.run(0.5);
        assert!(
            jet.state.systems.flight.holds.is_none(),
            "it came back by itself"
        );
        jet.inputs.panel.set(Switch::AutopilotPitch, 0);
        jet.inputs.panel.set(Switch::AutopilotRoll, 0);
        jet.run(0.1);
        assert!(!jet.state.systems.flight.dropped);
    }

    #[test]
    fn the_button_recovers_a_jet_that_dives_on_its_back() {
        for spec in test_jets() {
            let id = spec.id.clone();
            let mut jet = high(spec, 3_000.0);
            jet.inputs.throttle = 0.3;
            jet.inputs.pitch = -0.2;
            jet.inputs.roll = 1.0;
            jet.run(1.5);
            (jet.inputs.pitch, jet.inputs.roll) = (0.0, 0.0);
            jet.inputs.panel.turn(Switch::AutoRecover, true);
            jet.run(12.0);
            let (_, pitch, bank) = jet.state.euler_rad();
            assert!(bank.abs() < 0.3 && pitch > -0.1, "{id}: {pitch} {bank}");
            assert!(
                jet.state.altitude_m() > 1_500.0 && !jet.state.gear.crashed,
                "{id}"
            );
        }
    }

    #[test]
    fn trim_limits_and_the_control_panel_change_the_flight() {
        for spec in test_jets() {
            let id = spec.id.clone();
            let after = |roll: f64, set: &dyn Fn(&mut Panel)| {
                let mut jet = high(spec.clone(), 5_000.0);
                set(&mut jet.inputs.panel);
                jet.inputs.roll = roll;
                jet.run(1.0);
                jet.state
            };
            let free = after(0.0, &|_| {}).euler_rad().2;
            let right = after(0.0, &|p| p.set(Switch::TrimRoll, 2)).euler_rad().2;
            let cut = after(0.0, &|p| {
                p.set(Switch::TrimRoll, 2);
                p.turn(Switch::TrimDisconnect, true);
            });
            assert!(right > free + 0.005, "{id}: {right} {free}");
            assert!((cut.euler_rad().2 - free).abs() < 1e-9, "{id}");
            let rate = |set: &dyn Fn(&mut Panel)| after(1.0, set).omega_body_rad_s.x;
            let full = rate(&|_| {});
            assert!(
                rate(&|p| p.turn(Switch::StoresCategory, true)) < 0.8 * full,
                "{id}"
            );
            assert!(
                rate(&|p| p.set(Switch::StickForce, KNOB_FULL)) < 0.8 * full,
                "{id}"
            );
            assert!(
                (rate(&|p| p.turn(Switch::CasRoll, true)) - full).abs() > 0.01,
                "{id}"
            );
        }
    }

    #[test]
    fn the_self_test_moves_each_surface_on_the_ground_only() {
        for spec in test_jets() {
            let id = spec.id.clone();
            let mut jet = rolling(spec, 0.0);
            jet.inputs.panel.turn(Switch::ParkingBrake, true);
            jet.inputs.panel.turn(Switch::ControlTest, true);
            let mut most = [0.0f64; 3];
            for _ in 0..90 {
                jet.run(0.1);
                let s = jet.state.fbw.surfaces;
                for (m, now) in most
                    .iter_mut()
                    .zip([s.stabilator_rad, s.aileron_rad, s.rudder_rad])
                {
                    *m = m.max(now.abs());
                }
            }
            assert!(most.iter().all(|m| *m > 0.1), "{id}: {most:?}");
            assert!(jet.state.systems.flight.tested, "{id}");
            let mut up = high(jet.spec.clone(), 3_000.0);
            up.inputs.panel.turn(Switch::ControlTest, true);
            up.run(9.0);
            assert!(!up.state.systems.flight.tested, "{id}");
        }
    }
    #[test]
    fn it_steers_to_the_point_and_a_held_button_works_once() {
        let mut jet = high(test_jets().remove(0), 5_000.0);
        jet.inputs.throttle = 0.7;
        jet.state.systems.flight.steer_to = Some((0.0, 60_000.0));
        jet.inputs.panel.set(Switch::AutopilotPitch, 1);
        jet.inputs.panel.set(Switch::AutopilotRoll, 2);
        // A quarter of a turn takes 70 s.
        jet.run(120.0);
        let to = (60_000.0 - jet.state.pos_ned_m.y).atan2(-jet.state.pos_ned_m.x);
        let h = jet.state.euler_rad().0;
        assert!(
            (h - to).abs() < 0.05,
            "{h} {to} {:?}",
            jet.state.systems.flight
        );

        let mut jet = high(test_jets().remove(0), 5_000.0);
        // The panel drops a held button after every step, and every frame
        // presses it again.
        for _ in 0..60 {
            jet.inputs.panel.turn(Switch::Autopilot, true);
            jet.run(SIM_DT_S);
            jet.inputs.panel.release();
            jet.run(SIM_DT_S);
            assert!(jet.state.systems.flight.holds.is_some());
        }
        jet.run(0.5);
        jet.inputs.panel.turn(Switch::Autopilot, true);
        jet.run(0.1);
        assert!(
            jet.state.systems.flight.holds.is_none(),
            "a second press ends it"
        );
    }
}
