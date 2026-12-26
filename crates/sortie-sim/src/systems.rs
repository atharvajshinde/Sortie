//! The jet's own systems: battery, generator, starter, hydraulics and brakes.
//!
//! The pilot sets [`Switches`]; [`SystemsState`] follows them once per tick.
//! With every switch in its flight position and the engine running, nothing
//! here changes how the jet flies.

pub mod spec;

use serde::{Deserialize, Serialize};
use sortie_core::ramp::LandingLight;

use crate::propulsion::{EngineFeed, EngineState};

/// Seconds a full battery carries the jet without a generator (estimated).
pub const BATTERY_S: f64 = 600.0;
/// Seconds of the emergency power unit in the air (estimated; the F-16's
/// is said to last 10 to 17 minutes, see docs/reference-notes/cold-start.md).
pub const EMERGENCY_S: f64 = 600.0;
/// Core speed from which the engine drives the generator (estimated).
const GENERATOR_N2: f64 = 0.50;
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

/// Places of the switches that decide whether the jet is alive, and its lights.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Switches {
    /// Battery on.
    pub battery: bool,
    /// Generator on.
    pub generator: bool,
    /// Fuel to the left and to the right engine; off is the throttle's
    /// cut-off. A jet with one engine uses the first.
    pub fuel: [bool; 2],
    /// The spring-loaded switches of the starter, one for each engine.
    pub starter: [StarterOrder; 2],
    /// Parking brake set.
    pub parking_brake: bool,
    /// Chocks under the wheels.
    pub chocks: bool,
    /// Navigation, strobe and formation lights.
    pub exterior_lights: bool,
    /// Lamp on the nose gear.
    pub landing_light: LandingLight,
}

impl Default for Switches {
    /// Ready to fly.
    fn default() -> Self {
        Self {
            battery: true,
            generator: true,
            fuel: [true; 2],
            starter: [StarterOrder::None; 2],
            parking_brake: false,
            chocks: false,
            exterior_lights: true,
            landing_light: LandingLight::Landing,
        }
    }
}

impl Switches {
    /// As the ground crew leaves a parked jet.
    pub fn parked() -> Self {
        Self {
            battery: false,
            generator: false,
            fuel: [false; 2],
            starter: [StarterOrder::None; 2],
            parking_brake: true,
            chocks: true,
            exterior_lights: false,
            landing_light: LandingLight::Off,
        }
    }

    /// Whether brake or chocks hold the main wheels at this ground speed.
    pub fn holds_wheels(&self, ground_speed_mps: f64) -> bool {
        self.parking_brake || (self.chocks && ground_speed_mps < CHOCKS_HOLD_BELOW_MPS)
    }
}

/// What feeds the electrical system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Power {
    /// Nothing: the cockpit is dark.
    None,
    /// The battery: lamps, engine gauges and flight computer only.
    Battery,
    /// A generator: everything.
    #[default]
    Full,
}

/// A starter at work. A jet has one, so a twin's engines start in turn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crank {
    /// The engine it turns, as in [`Switches::fuel`].
    pub side: usize,
    /// Seconds since it began.
    pub age_s: f64,
}

/// Live state of the systems.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SystemsState {
    /// Seconds the battery still lasts.
    pub battery_s: f64,
    /// Seconds the emergency power unit still lasts.
    pub emergency_s: f64,
    /// It is running.
    pub emergency: bool,
    /// The engine that the starter turns.
    pub crank: Option<Crank>,
    /// What feeds the electrical system.
    pub power: Power,
    /// Hydraulic pressure, `0.0..=1.0` of normal.
    pub pressure: f64,
    /// The parking brake is set or the chocks are in.
    pub wheels_held: bool,
}

impl Default for SystemsState {
    /// Everything runs.
    fn default() -> Self {
        Self {
            battery_s: BATTERY_S,
            emergency_s: EMERGENCY_S,
            emergency: false,
            crank: None,
            power: Power::Full,
            pressure: 1.0,
            wheels_held: false,
        }
    }
}

impl SystemsState {
    /// Dead and without pressure.
    pub fn cold() -> Self {
        Self {
            power: Power::None,
            pressure: 0.0,
            wheels_held: true,
            ..Self::default()
        }
    }

    /// The starter is turning the engine.
    pub fn cranking(&self) -> bool {
        self.crank.is_some()
    }

    /// Follows the switches and the engines for one step. One engine that runs
    /// is enough for full power and pressure.
    pub fn step(
        &mut self,
        spec: &StartSpec,
        switches: &Switches,
        engines: &[EngineState],
        altitude_m: f64,
        airborne: bool,
        dt_s: f64,
    ) {
        self.wheels_held = switches.parking_brake || switches.chocks;
        let fastest_n2 = engines.iter().fold(0.0, |n: f64, e| n.max(e.n2));
        let engine_drives = fastest_n2 >= GENERATOR_N2;
        self.emergency = airborne && !engine_drives && self.emergency_s > 0.0;
        if self.emergency {
            self.emergency_s = (self.emergency_s - dt_s).max(0.0);
        }

        self.power = if (switches.generator && engine_drives) || self.emergency {
            Power::Full
        } else if switches.battery && self.battery_s > 0.0 {
            Power::Battery
        } else {
            Power::None
        };
        match self.power {
            Power::Full if switches.battery => {
                self.battery_s = (self.battery_s + dt_s).min(BATTERY_S);
            }
            Power::Battery => self.battery_s = (self.battery_s - dt_s).max(0.0),
            Power::Full | Power::None => {}
        }

        self.step_starter(spec, switches, engines, altitude_m, dt_s);

        let target = if self.emergency {
            1.0
        } else {
            (fastest_n2 / FULL_PRESSURE_N2).min(1.0)
        };
        let most = if target > self.pressure {
            dt_s / PRESSURE_UP_S
        } else {
            dt_s / PRESSURE_DOWN_S
        };
        self.pressure += (target - self.pressure).clamp(-most, most);
    }

    fn step_starter(
        &mut self,
        spec: &StartSpec,
        switches: &Switches,
        engines: &[EngineState],
        altitude_m: f64,
        dt_s: f64,
    ) {
        let able = self.power != Power::None && altitude_m <= spec.starter_ceiling_m;
        let turns = |side: usize| able && engines.get(side).is_some_and(|e| e.n2 < STARTER_OUT_N2);
        self.crank = match self.crank {
            Some(c) => {
                let goes_on = turns(c.side)
                    && switches.starter[c.side] != StarterOrder::Stop
                    && c.age_s < STARTER_LIMIT_S;
                goes_on.then_some(Crank {
                    age_s: c.age_s + dt_s,
                    ..c
                })
            }
            None => (0..2)
                .find(|&i| switches.starter[i] == StarterOrder::Start && turns(i))
                .map(|side| Crank { side, age_s: 0.0 }),
        };
    }

    /// What the engine on this side gets in this step.
    pub fn feed(&self, switches: &Switches, side: usize, fuel_kg: f64) -> EngineFeed {
        EngineFeed {
            fuel: switches.fuel[side] && fuel_kg > 0.0,
            spark: self.power != Power::None,
            cranked: self.crank.is_some_and(|c| c.side == side),
        }
    }

    /// How well the control surfaces and the nosewheel obey, `0.0..=1.0`:
    /// they need pressure and a live flight computer.
    pub fn control_power(&self) -> f64 {
        if self.power == Power::None {
            0.0
        } else {
            self.pressure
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
                switches: Switches::parked(),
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
                self.inputs.switches.starter = Default::default();
            }
        }

        fn crank(&mut self) {
            self.crank_side(0);
        }

        fn crank_side(&mut self, side: usize) {
            self.inputs.switches.battery = true;
            self.run(0.1);
            self.inputs.switches.starter[side] = StarterOrder::Start;
            let ready_s = self.spec.engine.start.crank_s + 1.0;
            self.run(ready_s);
        }

        /// Starts every engine, one after the other.
        fn start(&mut self) {
            for side in 0..self.state.engines().len() {
                self.crank_side(side);
                self.inputs.switches.fuel[side] = true;
                self.inputs.switches.generator = true;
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
            assert_eq!(jet.state.systems.power, Power::None, "{id}");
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
            assert_eq!(jet.state.systems.power, Power::Full, "{id}");
            assert_eq!(jet.state.systems.pressure, 1.0, "{id}");
            assert!(!jet.state.systems.cranking(), "{id} still cranks");
        }
    }

    #[test]
    fn fuel_too_early_hangs_the_start_until_it_is_cut_off() {
        for spec in test_jets() {
            let mut jet = Bench::parked(spec);
            jet.inputs.switches.fuel = [true; 2];
            jet.crank();
            jet.run(20.0);
            let e = *jet.state.engine_on(0);
            assert!(e.hung && !e.running, "{}", jet.spec.id);
            assert!(e.n2 < jet.spec.engine.n2_idle * 0.6 && e.egt_c > 700.0);
            jet.inputs.switches.fuel = [false; 2];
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
            jet.inputs.switches.fuel = [true; 2];
            jet.inputs.switches.starter[0] = StarterOrder::Start;
            jet.run(5.0);
            let e = jet.state.engine;
            assert!(!e.running && !e.hung && e.n2 == 0.0);
            // With a battery but no starter the engine still stands.
            jet.inputs.switches.battery = true;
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
        jet.inputs.switches.starter[0] = StarterOrder::Stop;
        jet.run(0.1);
        assert!(!jet.state.systems.cranking());
        jet.inputs.switches.starter[0] = StarterOrder::Start;
        jet.run(STARTER_LIMIT_S - 1.0);
        assert!(jet.state.systems.cranking());
        jet.run(2.0);
        assert!(!jet.state.systems.cranking());
    }

    #[test]
    fn a_forgotten_battery_runs_flat() {
        let spec = test_jets().remove(0);
        let mut jet = Bench::parked(spec);
        jet.inputs.switches.battery = true;
        jet.run(1.0);
        assert_eq!(jet.state.systems.power, Power::Battery);
        jet.state.systems.battery_s = 2.0;
        jet.run(3.0);
        assert_eq!(jet.state.systems.power, Power::None);
    }

    #[test]
    fn the_surfaces_stand_still_without_pressure() {
        for spec in test_jets() {
            let mut jet = Bench::parked(spec);
            jet.inputs.switches.battery = true;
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
            jet.inputs.switches.parking_brake = false;
            jet.run(5.0);
            let crept = jet.state.pos_ned_m.distance(from);
            assert!(crept < 0.25, "{id}: moved {crept:.2} m on its chocks");
            jet.inputs.switches.chocks = false;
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
            jet.inputs.switches.fuel = [false; 2];
            jet.run(20.0);
            assert!(!jet.state.engine.running && jet.state.engine.thrust_n == 0.0);
            assert!(jet.state.systems.emergency, "{id}");
            assert_eq!(jet.state.systems.control_power(), 1.0, "{id}");
            for side in 0..jet.state.engines().len() {
                jet.inputs.switches.starter[side] = StarterOrder::Start;
                jet.run(jet.spec.engine.start.crank_s + 1.0);
                jet.inputs.switches.fuel[side] = true;
                jet.run(jet.spec.engine.start.run_up_s + 5.0);
            }
            assert!(jet.state.all_engines_run(), "{id} did not light again");
            assert!(!jet.state.systems.emergency && !jet.state.gear.crashed);
        }
    }

    #[test]
    fn the_starter_needs_dense_air() {
        let spec = test_jets().remove(0);
        let mut jet = Bench::flying(spec);
        jet.state.pos_ned_m.z = -12_000.0;
        jet.inputs.switches.fuel = [false; 2];
        jet.run(5.0);
        jet.inputs.switches.starter[0] = StarterOrder::Start;
        jet.run(0.5);
        assert!(!jet.state.systems.cranking());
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
