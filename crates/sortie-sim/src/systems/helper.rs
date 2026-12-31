//! The assistant that works the switches which the pilot leaves alone.

use serde::{Deserialize, Serialize};

use super::SystemsState;
use super::panel::{Panel, Switch};
use super::spec::{PowerSource, StartMachine, SystemsSpec};

/// Cabin height above which the helper opens the emergency oxygen, m.
const THIN_AIR_M: f64 = 3_000.0;

/// Who works the switches of the systems.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Handling {
    /// The helper sets every switch that the pilot does not touch, save those
    /// of a start.
    #[default]
    Assisted,
    /// Nobody helps.
    Full,
}

/// Switches that a pilot learns together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum Group {
    Start,
    Fuel,
    Air,
    Navigation,
    Defence,
}

impl Group {
    pub const ALL: [Self; 5] = [
        Self::Start,
        Self::Fuel,
        Self::Air,
        Self::Navigation,
        Self::Defence,
    ];

    /// As it is called within a sentence.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Start => "electrics and start",
            Self::Fuel => "fuel",
            Self::Air => "air and oxygen",
            Self::Navigation => "navigation and radios",
            Self::Defence => "defence",
        }
    }

    /// The group of a switch. `None` for those that the helper keeps as long
    /// as it works at all, and for the pilot's own.
    pub const fn of(s: Switch) -> Option<Self> {
        if !s.is_helped() {
            return None;
        }
        Some(match s {
            Switch::Generator2
            | Switch::BusTie
            | Switch::ElectricReset
            | Switch::ExternalPower
            | Switch::EmergencyPowerOn
            | Switch::EmergencyPowerOff
            | Switch::EmergencyPowerTest
            | Switch::EmergencyGenerator
            | Switch::PowerMissionComputer
            | Switch::PowerStores
            | Switch::PowerDisplays
            | Switch::PowerUpFront
            | Switch::Apu
            | Switch::EngineMaster
            | Switch::EngineMaster2
            | Switch::EngineControl
            | Switch::EngineControl2
            | Switch::EngineMaxPower
            | Switch::AfterburnerReset => Self::Start,
            Switch::FuelWingTanks
            | Switch::FuelCentreTank
            | Switch::FuelTransfer
            | Switch::FuelDump
            | Switch::AirRefuel
            | Switch::EngineFuel => Self::Fuel,
            Switch::AirSource
            | Switch::AirMode
            | Switch::CabinPressure
            | Switch::SuitSupply
            | Switch::OxygenEmergency
            | Switch::OxygenDiluter
            | Switch::OxygenSupply
            | Switch::OxygenGenerator
            | Switch::OxygenMaster
            | Switch::OxygenTest
            | Switch::AntiIce
            | Switch::AntiIce2
            | Switch::ProbeHeat
            | Switch::WindshieldHeat => Self::Air,
            Switch::RadarAltimeter
            | Switch::InertialMode
            | Switch::Satellites
            | Switch::NavigationUpdate
            | Switch::LandingPower
            | Switch::RadioPower
            | Switch::RadioRelay
            | Switch::RadioAntenna
            | Switch::GuardReceiver
            | Switch::GuardTransmit
            | Switch::SecureMode
            | Switch::SecureKey
            | Switch::SecureFill
            | Switch::HotMic
            | Switch::IdentMaster
            | Switch::IdentReply
            | Switch::IdentMode1
            | Switch::IdentMode3
            | Switch::IdentMode4
            | Switch::IdentAntenna
            | Switch::DatalinkPower
            | Switch::DatalinkMode => Self::Navigation,
            Switch::EmissionSilent
            | Switch::EmissionLevel
            | Switch::RwrPower
            | Switch::MissileWarning
            | Switch::LaunchWarning
            | Switch::DispenserPower
            | Switch::DispenserMode
            | Switch::DispenserLoad
            | Switch::JammerPower
            | Switch::JammerEnable
            | Switch::JammerMode
            | Switch::JammerSet
            | Switch::JammerTransmit
            | Switch::JammerReceive
            | Switch::JammerStandby => Self::Defence,
            _ => return None,
        })
    }
}

/// Some of the groups: those that the helper has handed over to the pilot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Groups(u8);

impl Groups {
    pub const NONE: Self = Self(0);

    #[must_use]
    pub const fn with(self, g: Group) -> Self {
        Self(self.0 | 1 << g as u8)
    }

    pub const fn has(self, g: Group) -> bool {
        self.0 & 1 << g as u8 != 0
    }

    /// Whether this switch is in one of them.
    pub fn hold(self, s: Switch) -> bool {
        Group::of(s).is_some_and(|g| self.has(g))
    }

    /// Those that `before` has not.
    #[must_use]
    pub const fn beyond(self, before: Self) -> Self {
        Self(self.0 & !before.0)
    }

    pub fn is_empty(self) -> bool {
        self == Self::NONE
    }

    /// Their names, as in "fuel, air and oxygen".
    pub fn names(self) -> String {
        let names = Group::ALL.into_iter().filter(|g| self.has(*g));
        names.map(Group::name).collect::<Vec<_>>().join(", ")
    }
}

impl FromIterator<Group> for Groups {
    fn from_iter<T: IntoIterator<Item = Group>>(groups: T) -> Self {
        groups.into_iter().fold(Self::NONE, Self::with)
    }
}

/// Works switches for one pilot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Helper {
    /// Switches that the pilot has worked keep their place.
    touched: [bool; Switch::COUNT],
    /// Generators it has switched off to take them back on the bus.
    resetting: [bool; 2],
    /// Switches that are the pilot's, touched or not.
    pub leaves: Groups,
}

impl Default for Helper {
    fn default() -> Self {
        Self {
            touched: [false; Switch::COUNT],
            resetting: [false; 2],
            leaves: Groups::NONE,
        }
    }
}

impl Helper {
    /// The pilot has worked this switch, so the helper leaves it alone.
    pub fn touch(&mut self, s: Switch) {
        self.touched[s.index()] = true;
    }

    /// Sets the switches for one step. `has` says which the jet has.
    pub fn step(
        &mut self,
        panel: &mut Panel,
        systems: &SystemsState,
        spec: &SystemsSpec,
        has: impl Fn(Switch) -> bool,
    ) {
        for &s in Switch::ALL {
            if self.touched[s.index()] || self.leaves.hold(s) || !has(s) {
                continue;
            }
            if let Some(at) = wanted(s, panel, systems, spec) {
                panel.set(s, at);
            }
        }
        if self.leaves.has(Group::Start) {
            return;
        }
        // A jet without a reset button takes a generator back when its switch
        // goes off and on again.
        for side in 0..2 {
            let s = Switch::generator(side);
            if self.resetting[side] {
                self.resetting[side] = false;
                panel.turn(s, true);
            } else if systems.electrics.tripped[side] && panel.on(s) && !has(Switch::ElectricReset)
            {
                self.resetting[side] = true;
                panel.turn(s, false);
            }
        }
    }
}

/// Where a switch belongs at this moment. `None` for those that are the
/// pilot's own business.
pub fn wanted(s: Switch, panel: &Panel, systems: &SystemsState, spec: &SystemsSpec) -> Option<u8> {
    if !s.is_helped() {
        return None;
    }
    let awake = panel.on(Switch::Battery);
    Some(match s {
        Switch::Generator2 => panel.at(Switch::Generator),
        Switch::LightStrobe => u8::from(panel.on(Switch::ExteriorLights)),
        // The switch of an auxiliary power unit falls back once the engines
        // run, and nobody holds it.
        Switch::Apu if spec.start.machine == StartMachine::Apu => {
            u8::from(awake && !systems.engines_run)
        }
        Switch::Apu => u8::from(awake),
        // Oxygen that has failed while it is needed.
        Switch::OxygenEmergency => {
            let thin = systems.air.cabin_altitude_m() > THIN_AIR_M;
            u8::from(systems.air.supplied || !thin)
        }
        Switch::AfterburnerReset => u8::from(systems.care.burner_locked.contains(&true)),
        // The F-15 has no other reset.
        Switch::ControlReset | Switch::CasPitch => u8::from(systems.flight.fault),
        Switch::GearRelease => u8::from(systems.hydraulics.needs_release),
        // The first channel, unless only the second has power.
        Switch::BrakeChannel => u8::from(
            spec.hydraulics
                .brake_channels
                .is_some_and(|(a, b)| !systems.electrics.live(a) && systems.electrics.live(b)),
        ),
        Switch::ElectricReset => u8::from(systems.electrics.tripped.contains(&true)),
        Switch::ExternalPower => u8::from(
            systems.electrics.cart && systems.electrics.source != Some(PowerSource::External),
        ),
        _ => s.flight(),
    })
}
