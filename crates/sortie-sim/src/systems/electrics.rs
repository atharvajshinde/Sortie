//! Generators, battery and buses: what has electrical power.
//!
//! A source carries the buses that `systems.ron` gives it, and each bus takes
//! the first source of the list that works. Everything else asks one question:
//! [`Electrics::powers`].

use crate::propulsion::EngineState;

use super::faults::{Faults, Part};
use super::panel::{Panel, Switch};
use super::spec::{Bus, Device, ElectricsSpec, PowerSource};
use super::{BATTERY_S, EMERGENCY_S};

/// Core speed from which an engine drives its generator (estimated).
const GENERATOR_N2: f64 = 0.50;
/// Losing this much of an engine's health at once throws its generator off
/// the bus (estimated).
const TRIP_HEALTH: f64 = 0.05;
/// An engine worse off than this has taken its generator with it (estimated).
const BROKEN_HEALTH: f64 = 0.35;
/// Seconds that the ground crew needs to bring a power cart (estimated).
const CART_S: f64 = 20.0;

/// The switches that cut single devices off, in jets that have them.
const DEVICE_SWITCHES: [(Device, Switch); 4] = [
    (Device::Displays, Switch::PowerDisplays),
    (Device::Stores, Switch::PowerStores),
    (Device::UpFront, Switch::PowerUpFront),
    (Device::MissionComputer, Switch::PowerMissionComputer),
];

/// What feeds the jet, as one word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Power {
    /// Nothing: the cockpit is dark.
    None,
    /// At least the battery's own bus: lamps, engine gauges, flight computer.
    Battery,
    /// Every bus.
    #[default]
    Full,
}

/// Where the jet is, as far as its systems care.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// Height above the sea.
    pub altitude_m: f64,
    /// It flies.
    pub airborne: bool,
    /// It stands on its wheels.
    pub standing: bool,
    /// True airspeed.
    pub airspeed_mps: f64,
}

/// `systems.ron` in a form that is quick to go through.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Wiring {
    /// Each source with a bit for every bus it carries.
    sources: Vec<(PowerSource, u8)>,
    /// Bus of each device, as a bit; 0 for one that the jet has not got.
    devices: [u8; Device::COUNT],
}

const fn bit(bus: Bus) -> u8 {
    1 << bus as u8
}

/// Every bus.
const ALL_BUSES: u8 =
    bit(Bus::Main) | bit(Bus::Essential) | bit(Bus::Emergency) | bit(Bus::Battery);

impl Wiring {
    pub(crate) fn of(spec: &ElectricsSpec) -> Self {
        let mut devices = [0; Device::COUNT];
        for l in &spec.loads {
            devices[l.device as usize] = bit(l.bus);
        }
        let mask = |buses: &[Bus]| buses.iter().fold(0, |m, b| m | bit(*b));
        let sources = spec.sources.iter();
        Self {
            sources: sources.map(|s| (s.source, mask(&s.buses))).collect(),
            devices,
        }
    }
}

/// Live state of the electrical system.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Electrics {
    /// Seconds the battery still lasts.
    pub battery_s: f64,
    /// Seconds of fuel for the emergency power unit.
    pub emergency_s: f64,
    /// The emergency power unit or generator runs.
    pub emergency: bool,
    /// Generators thrown off the bus until they are reset.
    pub tripped: [bool; 2],
    /// The first source at work: the one that carries the most.
    pub source: Option<PowerSource>,
    /// The power cart of the ground crew is plugged in.
    pub cart: bool,
    pub(super) cart_s: f64,
    pub(super) cart_accepted: bool,
    buses: u8,
    devices: u32,
    pub(super) health: [f64; 2],
}

impl Default for Electrics {
    /// Everything is fed.
    fn default() -> Self {
        Self {
            battery_s: BATTERY_S,
            emergency_s: EMERGENCY_S,
            emergency: false,
            tripped: [false; 2],
            source: Some(PowerSource::Main(0)),
            cart: false,
            cart_s: 0.0,
            cart_accepted: false,
            buses: ALL_BUSES,
            devices: u32::MAX,
            health: [1.0; 2],
        }
    }
}

impl Electrics {
    /// Nothing is fed.
    pub fn cold() -> Self {
        Self {
            source: None,
            buses: 0,
            devices: 0,
            ..Self::default()
        }
    }

    /// Whether a bus has power.
    pub fn live(&self, bus: Bus) -> bool {
        self.buses & bit(bus) != 0
    }

    /// Whether a device has power: its bus is live and its switch, if it has
    /// one, is on.
    pub fn powers(&self, device: Device) -> bool {
        self.devices >> device as u32 & 1 != 0
    }

    /// Cuts off what has grown too hot.
    pub(super) fn cut_hot(&mut self) {
        for d in [Device::Displays, Device::Radar] {
            self.devices &= !(1 << d as u32);
        }
    }

    /// All of it in one word.
    pub fn power(&self) -> Power {
        if self.buses == ALL_BUSES {
            Power::Full
        } else if self.live(Bus::Battery) {
            Power::Battery
        } else {
            Power::None
        }
    }

    /// Whether the generator of this engine turns fast enough and is whole.
    fn turns(engines: &[EngineState], side: usize) -> bool {
        (engines.get(side)).is_some_and(|e| e.n2 >= GENERATOR_N2 && e.health >= BROKEN_HEALTH)
    }

    /// Throws generators off the bus when their engine is hit, and takes them
    /// back when the pilot resets them.
    fn step_trips(&mut self, panel: &Panel, engines: &[EngineState]) {
        for (side, e) in engines.iter().take(2).enumerate() {
            if self.health[side] - e.health > TRIP_HEALTH {
                self.tripped[side] = true;
            }
            self.health[side] = e.health;
            if panel.on(Switch::ElectricReset) || !panel.on(Switch::generator(side)) {
                self.tripped[side] = false;
            }
        }
    }

    fn step_cart(&mut self, spec: &ElectricsSpec, panel: &Panel, at: &Place, dt_s: f64) {
        if !at.standing || !panel.on(Switch::Chocks) {
            (self.cart, self.cart_s, self.cart_accepted) = (false, 0.0, false);
            return;
        }
        if !self.cart && self.battery_s <= 0.0 {
            self.cart_s += dt_s;
            self.cart = self.cart_s >= CART_S;
        }
        self.cart_accepted = self.cart
            && (self.cart_accepted || !spec.external_reset || panel.on(Switch::ExternalPower));
    }

    /// Follows the switches and the engines for one step.
    pub(super) fn step(
        &mut self,
        spec: &ElectricsSpec,
        (panel, faults): (&Panel, &Faults),
        engines: &[EngineState],
        at: &Place,
        dt_s: f64,
    ) {
        self.step_trips(panel, engines);
        self.step_cart(spec, panel, at, dt_s);
        let drives = (0..engines.len()).any(|i| Self::turns(engines, i));
        let standby = drives && !faults.has(Part::StandbyGenerator);
        let main = |side: usize| {
            Self::turns(engines, side)
                && panel.on(Switch::generator(side))
                && !self.tripped[side.min(1)]
                && !faults.has(Part::Generator(side as u8))
        };
        let has = |s| spec.wiring.sources.iter().any(|o| o.0 == s);
        let ordinary = main(0) || main(1) || (standby && has(PowerSource::Standby));

        // It starts by itself in flight when nothing else feeds the jet.
        let wanted = (at.airborne && !ordinary)
            || panel.on(Switch::EmergencyPowerOn)
            || panel.on(Switch::EmergencyPowerTest)
            || panel.on(Switch::EmergencyGenerator);
        // A running engine gives it air, so it saves its own fuel.
        self.emergency = wanted
            && !faults.has(Part::EmergencyUnit)
            && !panel.on(Switch::EmergencyPowerOff)
            && (drives || self.emergency_s > 0.0);
        if self.emergency && !drives {
            self.emergency_s = (self.emergency_s - dt_s).max(0.0);
        }

        let works = |s: PowerSource| match s {
            PowerSource::Main(side) => main(usize::from(side)),
            PowerSource::Standby => standby,
            PowerSource::Emergency => self.emergency,
            PowerSource::Battery => {
                panel.on(Switch::Battery) && self.battery_s > 0.0 && !faults.has(Part::Battery)
            }
            PowerSource::External => self.cart_accepted,
        };
        let tie_open = panel.on(Switch::BusTie);
        let (mut buses, mut source) = (0, None);
        for &(s, carries) in &spec.wiring.sources {
            if !works(s) {
                continue;
            }
            // With the tie open each generator keeps to its own side.
            let carries = match s {
                PowerSource::Main(0) if tie_open => carries & bit(Bus::Main),
                PowerSource::Main(_) if tie_open => carries & !bit(Bus::Main),
                _ => carries,
            };
            if source.is_none() || (source == Some(PowerSource::Battery) && carries & !buses != 0) {
                source = Some(s);
            }
            buses |= carries;
        }
        (self.buses, self.source) = (buses, source);

        match source {
            Some(PowerSource::Battery) => self.battery_s = (self.battery_s - dt_s).max(0.0),
            Some(_) if panel.on(Switch::Battery) => {
                self.battery_s = (self.battery_s + dt_s).min(BATTERY_S);
            }
            _ => {}
        }

        let mut devices = 0;
        for (i, &bus) in spec.wiring.devices.iter().enumerate() {
            // What a jet has not got cannot fail it.
            devices |= u32::from(bus == 0 || buses & bus != 0) << i;
        }
        for (device, switch) in DEVICE_SWITCHES {
            if !panel.on(switch) {
                devices &= !(1 << device as u32);
            }
        }
        self.devices = devices & !faults.devices();
    }
}
