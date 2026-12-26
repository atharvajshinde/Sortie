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

/// Works switches for one pilot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Helper {
    /// Switches that the pilot has worked keep their place.
    touched: [bool; Switch::COUNT],
    /// Generators it has switched off to take them back on the bus.
    resetting: [bool; 2],
}

impl Default for Helper {
    fn default() -> Self {
        Self {
            touched: [false; Switch::COUNT],
            resetting: [false; 2],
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
            if self.touched[s.index()] || !has(s) {
                continue;
            }
            if let Some(at) = wanted(s, panel, systems, spec) {
                panel.set(s, at);
            }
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
