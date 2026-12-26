//! What systems a jet has: `systems.ron` beside its `aircraft.ron`.
//!
//! Electrics and start are at work. The rest is a draft that the flight does not
//! read yet (`docs/cockpit-simulation-plan.md`).

use std::path::Path;

use super::fuel::{MAX_EXTERNAL, MAX_TANKS};
use super::hydraulics::MAX_HYDRAULICS;
use serde::{Deserialize, Serialize};

use super::electrics::Wiring;
use super::faults::{Part, PartBox};
use crate::SimError;

/// Farthest that full internal tanks may move the centre of gravity, metres.
/// `aircraft.ron` gives the jet's balance with its fuel in it.
const FULL_TANKS_SHIFT_M: f64 = 0.01;

/// Where a figure comes from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Origin {
    /// Source in words; links are in `docs/reference-notes/cockpit-systems.md`.
    pub source: String,
    /// True if some of the figures are estimates.
    pub estimated: bool,
}

/// A rail that devices take their power from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Bus {
    /// Lost first.
    Main,
    /// Kept by one generator or a standby one.
    Essential,
    /// Kept by the emergency generator.
    Emergency,
    /// Alive as long as the battery.
    Battery,
}

/// What makes electricity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PowerSource {
    /// Generator of the left or only engine (0) or the right one (1).
    Main(u8),
    /// Smaller one on the engine that takes over from the main one.
    Standby,
    /// Runs without the engine: from hydrazine, air, hydraulics or the IPP.
    Emergency,
    /// Stored.
    Battery,
    /// The cart of the ground crew.
    External,
}

/// One source and the buses it can carry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PowerSourceSpec {
    /// Which one.
    pub source: PowerSource,
    /// What it can give for long.
    pub power_w: f64,
    /// Buses it feeds.
    pub buses: Vec<Bus>,
}

/// What takes electricity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Device {
    /// Flight computer.
    FlightControls,
    /// Motors of the control surfaces, in a jet that moves them by electricity.
    Actuators,
    /// Digital control of the engines.
    EngineControl,
    /// Fuel pumps.
    FuelPumps,
    /// Radar.
    Radar,
    /// Radar warning receiver, jammer and dispenser.
    Defence,
    /// Screens.
    Displays,
    /// Head-up display or helmet.
    Hud,
    /// Up-front keys and their display.
    UpFront,
    /// Mission computer.
    MissionComputer,
    /// Inertial and satellite navigation.
    Navigation,
    /// TACAN and ILS receivers.
    Beacons,
    /// Radios, intercom and IFF.
    Radios,
    /// Computer and stations for the stores.
    Stores,
    /// Valves and controls of the cabin air.
    CabinAir,
    /// Heaters of probes and windscreen.
    Heaters,
    /// Lamps outside.
    ExteriorLights,
    /// Lamps of the cockpit.
    InteriorLights,
    /// Warning lamps and engine gauges.
    Warnings,
    /// Standby instruments.
    StandbyInstruments,
    /// Recorder and transmitter of a test jet.
    TestRecorder,
}

impl Device {
    /// How many kinds there are.
    pub const COUNT: usize = Self::TestRecorder as usize + 1;
}

/// One device on its bus.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoadSpec {
    /// Which one.
    pub device: Device,
    /// Bus it hangs on.
    pub bus: Bus,
    /// What it draws.
    pub power_w: f64,
}

/// Electrical system.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ElectricsSpec {
    /// Sources, the first that works carries its buses.
    pub sources: Vec<PowerSourceSpec>,
    /// Devices.
    pub loads: Vec<LoadSpec>,
    /// Power from outside flows only after a switch in the cockpit lets it in.
    pub external_reset: bool,
    /// Origin of the figures.
    pub origin: Origin,
    /// The same, quicker to go through.
    #[serde(skip)]
    pub(crate) wiring: Wiring,
}

/// The machine that turns the engines for a start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartMachine {
    /// Jet fuel starter, itself started from pressure bottles.
    Jfs {
        /// Number of bottles.
        bottles: u8,
    },
    /// Auxiliary power unit, itself started from the battery.
    Apu,
    /// Integrated power package, which also cools and gives emergency power.
    Ipp,
}

/// How the jet starts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartMachineSpec {
    /// Kind.
    pub machine: StartMachine,
    /// It has a switch of its own; else the starter's switch does it all.
    pub own_switch: bool,
    /// Seconds until it can turn an engine.
    pub ready_s: f64,
    /// A running engine can start the other with its air.
    pub crossbleed: bool,
    /// Origin of the figures.
    pub origin: Origin,
}

/// One fuel tank.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TankSpec {
    /// Short name.
    pub id: String,
    /// What it holds.
    pub capacity_kg: f64,
    /// Middle of it, ahead of the centre of gravity and to the right, metres.
    pub at_m: (f64, f64),
    /// Engines it feeds directly; none for one that empties into the others.
    pub feeds: Vec<u8>,
    /// Which of the pilot's switches keeps the fuel in it.
    #[serde(default)]
    pub valve: Option<FuelValve>,
}

/// A switch that stops a tank from emptying.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FuelValve {
    /// That of the wing tanks.
    Wing,
    /// That of the tank in the middle.
    Centre,
}

/// How a jet takes fuel in flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refuelling {
    /// A door opens over a receptacle for the tanker's boom.
    Slipway,
    /// A probe swings out.
    Probe,
}

/// Fuel system.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FuelSpec {
    /// Tanks inside; those that feed no engine are emptied in this order.
    pub tanks: Vec<TankSpec>,
    /// Tanks that can hang outside, emptied before the others.
    pub external: Vec<TankSpec>,
    /// How it is refuelled in flight.
    pub refuelling: Option<Refuelling>,
    /// What the dump pipe lets out, kg/s; zero for a jet without one.
    pub dump_kg_s: f64,
    /// Origin of the figures.
    pub origin: Origin,
}

/// What oil under pressure moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Consumer {
    /// Tailplanes.
    Stabilators,
    /// Ailerons or flaperons.
    Ailerons,
    /// Rudders.
    Rudders,
    /// Flaps at the leading edge.
    LeadingEdge,
    /// Flaps at the trailing edge that are not ailerons.
    Flaps,
    /// Foreplanes.
    Canards,
    /// Nozzles that turn the thrust.
    TurningNozzles,
    /// Air brake.
    SpeedBrake,
    /// Landing gear.
    Gear,
    /// Wheel brakes.
    Brakes,
    /// Nosewheel steering.
    Steering,
    /// Arrester hook, where oil raises it.
    Hook,
    /// Cannon drive.
    Gun,
    /// Doors of the weapon bays.
    WeaponBays,
    /// Door or probe for refuelling in flight.
    AirRefuel,
}

/// One hydraulic system.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HydraulicSystemSpec {
    /// Name in the cockpit.
    pub id: String,
    /// Engines that drive its pumps.
    pub engines: Vec<u8>,
    /// An emergency pump runs it without an engine.
    pub emergency_pump: bool,
    /// What hangs on it.
    pub consumers: Vec<Consumer>,
}

/// Hydraulics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HydraulicsSpec {
    /// Working pressure.
    pub pressure_pa: f64,
    /// Systems.
    pub systems: Vec<HydraulicSystemSpec>,
    /// Surfaces that electric motors move instead.
    pub electric: Vec<Consumer>,
    /// Uses of the wheel brakes that the accumulator holds.
    pub brake_uses: u8,
    /// Buses of the two brake channels, in a jet whose pilot chooses one.
    #[serde(default)]
    pub brake_channels: Option<(Bus, Bus)>,
    /// Letting the wheels fall without pressure takes a button of its own;
    /// elsewhere the lever does it (estimated).
    #[serde(default)]
    pub gear_release: bool,
    /// Origin of the figures.
    pub origin: Origin,
}

/// Where the pilot's oxygen comes from.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum OxygenSource {
    /// A bottle of liquid oxygen.
    Liquid {
        /// Litres when full.
        litres: f64,
    },
    /// Made on board from the engines' air.
    Generator,
}

/// Cabin air and oxygen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AirSpec {
    /// Height that the cabin keeps while the difference allows it.
    pub cabin_altitude_m: f64,
    /// Largest difference between inside and outside.
    pub max_difference_pa: f64,
    /// Oxygen.
    pub oxygen: OxygenSource,
    /// Seconds in the emergency bottle.
    pub emergency_oxygen_s: f64,
    /// Origin of the figures.
    pub origin: Origin,
}

/// The jet's radar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RadarSpec {
    /// Its name.
    pub name: String,
    /// Range against an echo of 1 m², in the scale of the game.
    pub range_m: f64,
    /// Farthest it looks to either side.
    pub half_width_rad: f64,
    /// Speed of the beam from side to side; none for a fixed electronic antenna.
    pub scan_rad_s: Option<f64>,
    /// Two letters for it on the warning receiver of another jet.
    pub symbol: String,
    /// Origin of the figures.
    pub origin: Origin,
}

impl RadarSpec {
    /// [`Self::symbol`], filled up with blanks.
    pub fn symbol(&self) -> [u8; 2] {
        let mut letters = self.symbol.bytes().filter(u8::is_ascii_graphic);
        [(); 2].map(|()| letters.next().unwrap_or(b' '))
    }
}

/// What protects a jet, beside flares, chaff and a warning receiver, which
/// every armed one has.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefenceSpec {
    /// Time until its jammer is ready, if it has one.
    pub jammer_warm_s: Option<f64>,
    /// It has a sensor that sees the flames of missiles.
    pub missile_warning: bool,
    /// Origin of the figures.
    pub origin: Option<Origin>,
}

/// Every system of one kind of jet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SystemsSpec {
    /// Electrical system.
    pub electrics: ElectricsSpec,
    /// Start.
    pub start: StartMachineSpec,
    /// Fuel.
    pub fuel: FuelSpec,
    /// Hydraulics.
    pub hydraulics: HydraulicsSpec,
    /// Cabin air and oxygen.
    pub air: AirSpec,
    /// Radar, if it has one.
    pub radar: Option<RadarSpec>,
    /// What protects it.
    #[serde(default)]
    pub defence: DefenceSpec,
    /// Where its parts are.
    #[serde(default)]
    pub inside: Vec<PartBox>,
    /// The digits below the HUD open the pages that their labels name.
    #[serde(default)]
    pub digits_open_pages: bool,
}

impl Default for SystemsSpec {
    /// A jet with nothing in it, until its `systems.ron` is read.
    fn default() -> Self {
        let origin = || Origin {
            source: String::new(),
            estimated: true,
        };
        Self {
            digits_open_pages: false,
            inside: Vec::new(),
            defence: DefenceSpec::default(),
            electrics: ElectricsSpec {
                sources: Vec::new(),
                loads: Vec::new(),
                external_reset: false,
                origin: origin(),
                wiring: Wiring::default(),
            },
            start: StartMachineSpec {
                machine: StartMachine::Apu,
                own_switch: false,
                ready_s: 1.0,
                crossbleed: false,
                origin: origin(),
            },
            fuel: FuelSpec {
                tanks: Vec::new(),
                external: Vec::new(),
                refuelling: None,
                dump_kg_s: 0.0,
                origin: origin(),
            },
            hydraulics: HydraulicsSpec {
                pressure_pa: 0.0,
                systems: Vec::new(),
                electric: Vec::new(),
                brake_uses: 0,
                brake_channels: None,
                gear_release: false,
                origin: origin(),
            },
            air: AirSpec {
                cabin_altitude_m: 0.0,
                max_difference_pa: 0.0,
                oxygen: OxygenSource::Generator,
                emergency_oxygen_s: 0.0,
                origin: origin(),
            },
            radar: None,
        }
    }
}

impl SystemsSpec {
    /// Loads and checks `systems.ron`.
    pub fn load(path: &Path) -> Result<Self, SimError> {
        let text = std::fs::read_to_string(path).map_err(|source| SimError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let mut spec: Self = ron::from_str(&text).map_err(|e| SimError::Parse {
            path: path.to_path_buf(),
            message: e.to_string(),
        })?;
        spec.validate().map_err(SimError::Invalid)?;
        spec.electrics.wiring = Wiring::of(&spec.electrics);
        Ok(spec)
    }

    /// Number of engines, each with its own generator.
    pub fn engines(&self) -> usize {
        let sources = self.electrics.sources.iter();
        sources
            .filter(|s| matches!(s.source, PowerSource::Main(_)))
            .count()
    }

    /// What all internal tanks hold together.
    pub fn internal_fuel_kg(&self) -> f64 {
        self.fuel.tanks.iter().map(|t| t.capacity_kg).sum()
    }

    fn validate(&self) -> Result<(), String> {
        self.validate_electrics()?;
        self.validate_fuel()?;
        self.validate_hydraulics()?;
        self.validate_inside()?;
        let origins = [
            &self.electrics.origin,
            &self.start.origin,
            &self.fuel.origin,
            &self.hydraulics.origin,
            &self.air.origin,
        ];
        let radar = self.radar.iter().map(|r| &r.origin);
        if origins
            .into_iter()
            .chain(radar)
            .any(|o| o.source.is_empty())
        {
            return Err("a system names no source".to_owned());
        }
        let mut figures = vec![
            self.start.ready_s,
            self.air.cabin_altitude_m,
            self.air.max_difference_pa,
            self.air.emergency_oxygen_s,
        ];
        if let OxygenSource::Liquid { litres } = self.air.oxygen {
            figures.push(litres);
        }
        if let Some(r) = &self.radar {
            figures.extend([r.range_m, r.half_width_rad]);
            figures.extend(r.scan_rad_s);
        }
        if !figures.into_iter().all(positive) {
            return Err("figures of start, air and radar must be positive".to_owned());
        }
        Ok(())
    }

    fn validate_electrics(&self) -> Result<(), String> {
        let e = &self.electrics;
        if !(e.sources.iter().map(|s| s.power_w))
            .chain(e.loads.iter().map(|l| l.power_w))
            .all(positive)
        {
            return Err("electrical power must be positive".to_owned());
        }
        for (i, s) in e.sources.iter().enumerate() {
            if e.sources[..i].iter().any(|o| o.source == s.source) {
                return Err(format!("{:?} is listed twice", s.source));
            }
            // A generator alone carries its buses.
            let load: f64 = (e.loads.iter())
                .filter(|l| s.buses.contains(&l.bus))
                .map(|l| l.power_w)
                .sum();
            if load > s.power_w {
                return Err(format!("{:?} cannot carry {load} W", s.source));
            }
        }
        for (i, l) in e.loads.iter().enumerate() {
            if e.loads[..i].iter().any(|o| o.device == l.device) {
                return Err(format!("{:?} is listed twice", l.device));
            }
            if !e.sources.iter().any(|s| s.buses.contains(&l.bus)) {
                return Err(format!("{:?} hangs on a bus without a source", l.device));
            }
        }
        Ok(())
    }

    fn validate_fuel(&self) -> Result<(), String> {
        let f = &self.fuel;
        let all = || f.tanks.iter().chain(&f.external);
        if f.external.len() > MAX_EXTERNAL || all().count() > MAX_TANKS {
            return Err("too many fuel tanks".to_owned());
        }
        for (i, t) in all().enumerate() {
            if !positive(t.capacity_kg) {
                return Err(format!("tank `{}` holds nothing", t.id));
            }
            if all().take(i).any(|o| o.id == t.id) {
                return Err(format!("tank `{}` is listed twice", t.id));
            }
        }
        for engine in 0..self.engines() {
            if !(f.tanks.iter()).any(|t| t.feeds.iter().any(|e| usize::from(*e) == engine)) {
                return Err(format!("no tank feeds engine {engine}"));
            }
        }
        let total = self.internal_fuel_kg();
        let moment = |of: fn(&TankSpec) -> f64| -> f64 {
            f.tanks.iter().map(|t| t.capacity_kg * of(t)).sum()
        };
        for shift in [moment(|t| t.at_m.0) / total, moment(|t| t.at_m.1) / total] {
            if !shift.is_finite() || shift.abs() > FULL_TANKS_SHIFT_M {
                return Err(format!("full tanks move the balance by {shift} m"));
            }
        }
        if !(f.dump_kg_s >= 0.0 && f.dump_kg_s.is_finite()) {
            return Err("fuel cannot be dumped backwards".to_owned());
        }
        Ok(())
    }

    /// Every part of the jet has its place, and nothing else has.
    fn validate_inside(&self) -> Result<(), String> {
        let parts = Part::all(self);
        if let Some(p) = (parts.iter()).find(|p| !self.inside.iter().any(|b| b.part == **p)) {
            return Err(format!("{p:?} has no place in the jet"));
        }
        if let Some(b) = self.inside.iter().find(|b| !parts.contains(&b.part)) {
            return Err(format!("the jet has no {:?}", b.part));
        }
        let sound = |b: &PartBox| {
            b.half_m.into_iter().all(positive) && b.at_m.iter().all(|v| v.is_finite())
        };
        if !self.inside.iter().all(sound) {
            return Err("a part takes no room".to_owned());
        }
        Ok(())
    }

    fn validate_hydraulics(&self) -> Result<(), String> {
        let h = &self.hydraulics;
        if h.systems.is_empty() || !positive(h.pressure_pa) {
            return Err("no hydraulic pressure".to_owned());
        }
        if h.systems.len() > MAX_HYDRAULICS {
            return Err("too many hydraulic systems".to_owned());
        }
        for s in &h.systems {
            if s.engines.is_empty() || s.engines.iter().any(|e| usize::from(*e) >= self.engines()) {
                return Err(format!("hydraulic system `{}` has no such engine", s.id));
            }
        }
        for must in [
            Consumer::Stabilators,
            Consumer::Ailerons,
            Consumer::Rudders,
            Consumer::Gear,
            Consumer::Brakes,
            Consumer::Steering,
        ] {
            if !h.electric.contains(&must) && !h.systems.iter().any(|s| s.consumers.contains(&must))
            {
                return Err(format!("nothing moves {must:?}"));
            }
        }
        let motors = (self.electrics.loads.iter()).any(|l| l.device == Device::Actuators);
        if motors == h.electric.is_empty() {
            return Err("electric surfaces and `Actuators` go together".to_owned());
        }
        Ok(())
    }
}

fn positive(v: f64) -> bool {
    v > 0.0 && v.is_finite()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aircraft::AircraftSpec;
    use crate::stores::StoresSpec;

    const JETS: [(&str, usize); 6] = [
        ("f16c", 1),
        ("f15c", 2),
        ("fa18c", 2),
        ("f22a", 2),
        ("f35a", 1),
        ("xf15", 2),
    ];

    fn dir(jet: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../data/aircraft/{jet}"))
    }

    fn load(jet: &str) -> SystemsSpec {
        SystemsSpec::load(&dir(jet).join("systems.ron")).unwrap_or_else(|e| panic!("{jet}: {e}"))
    }

    #[test]
    fn every_jet_has_systems_that_fit_its_airframe() {
        for (jet, engines) in JETS {
            let s = load(jet);
            assert_eq!(s.engines(), engines, "{jet}");
            let air = AircraftSpec::load(&dir(jet).join("aircraft.ron")).expect("aircraft.ron");
            let gap = s.internal_fuel_kg() - air.mass.max_internal_fuel_kg;
            assert!(gap.abs() < 1e-6, "{jet}: tanks are off by {gap} kg");
            let stores = StoresSpec::load(&dir(jet).join("stores.ron")).expect("stores.ron");
            let armed = !stores.unarmed;
            assert_eq!(s.radar.is_some(), armed, "{jet} radar");
            let has = |d| s.electrics.loads.iter().any(|l| l.device == d);
            assert_eq!(has(Device::Radar), armed, "{jet} radar power");
            assert_eq!(has(Device::Stores), armed, "{jet} stores power");
            let bays =
                (s.hydraulics.systems.iter()).any(|h| h.consumers.contains(&Consumer::WeaponBays));
            assert_eq!(bays, stores.bays.is_some(), "{jet} bays");
        }
    }

    #[test]
    fn faults_in_the_file_are_named() {
        let good = load("f16c");
        good.validate().expect("valid");
        let fault = |change: fn(&mut SystemsSpec)| {
            let mut s = good.clone();
            change(&mut s);
            s.validate().expect_err("must fail")
        };
        assert!(fault(|s| s.electrics.sources[0].power_w = 100.0).contains("cannot carry"));
        assert!(fault(|s| s.fuel.tanks[0].at_m.0 += 1.0).contains("balance"));
        assert!(fault(|s| s.fuel.tanks[0].at_m.0 = f64::NAN).contains("balance"));
        assert!(fault(|s| s.fuel.tanks.iter_mut().for_each(|t| t.feeds.clear())).contains("feeds"));
        assert!(fault(|s| s.hydraulics.systems.truncate(1)).contains("nothing moves"));
        assert!(fault(|s| s.hydraulics.systems[0].engines = vec![1]).contains("no such engine"));
        assert!(fault(|s| s.air.origin.source.clear()).contains("no source"));
    }
}
