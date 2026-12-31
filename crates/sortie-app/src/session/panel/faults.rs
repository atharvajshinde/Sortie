//! Fault names, master-caution bitsets, warning lamps, and the fault page.

use sortie_render::avionics::{OxygenReadout, WarningLamps};
use sortie_sim::systems::spec::{Device, SystemsSpec};
use sortie_sim::systems::{LINES, Part};

use crate::session::FlightSession;

/// What the pages call a broken part.
pub(in crate::session) fn part_name(part: Part, spec: &SystemsSpec) -> String {
    let two = spec.engines() == 2;
    let side = |s: u8, what: &str| match (two, s) {
        (false, _) => what.to_owned(),
        (_, 0) => format!("L {what}"),
        _ => format!("R {what}"),
    };
    let of = |s: u8, what: &str| format!("{} {what}", if s == 0 { "L" } else { "R" });
    let name = match part {
        Part::Generator(s) => return side(s, "GEN FAIL"),
        Part::Oil(s) => return side(s, "OIL PRESS"),
        Part::Pump(i) => {
            let named = spec.hydraulics.systems.get(usize::from(i));
            return format!("HYD {} EMPTY", named.map_or("", |s| s.id.as_str()));
        }
        Part::Tank(i) => {
            let tank = spec.fuel.tanks.get(usize::from(i));
            let id = tank.map_or(String::new(), |t| t.id.replace('_', " "));
            return format!("LEAK {}", id.to_uppercase());
        }
        Part::Channel(i) => return format!("FLCS CHANNEL {}", i + 1),
        Part::Motors(i) => return format!("ACTUATOR POWER {}", i + 1),
        Part::Hooks(s) => return of(s, "STORES HUNG"),
        Part::Brake(s) => return of(s, "BRAKE FAIL"),
        Part::StandbyGenerator => "STBY GEN FAIL",
        Part::EmergencyUnit => "EMER GEN FAIL",
        Part::Battery => "BATTERY FAIL",
        Part::Starter => "STARTER FAIL",
        Part::Oxygen => "OXYGEN SUPPLY",
        Part::Cooling => "AIR CONDITIONING",
        Part::Gear => "GEAR DRIVE",
        Part::Flaps => "FLAP DRIVE",
        Part::Device(d) => match d {
            Device::FlightControls => "FLIGHT COMPUTER",
            Device::Actuators => "ACTUATORS",
            Device::EngineControl => "ENGINE CONTROL",
            Device::FuelPumps => "FUEL PUMPS",
            Device::Radar => "RADAR FAIL",
            Device::Defence => "DEFENCE FAIL",
            Device::Displays => "SCREENS FAIL",
            Device::Hud => "HUD FAIL",
            Device::UpFront => "UP-FRONT FAIL",
            Device::MissionComputer => "MISSION COMPUTER",
            Device::Navigation => "NAVIGATION FAIL",
            Device::Beacons => "TACAN AND ILS",
            Device::Radios => "RADIOS FAIL",
            Device::Stores => "STORES COMPUTER",
            Device::CabinAir => "CABIN AIR VALVES",
            Device::Heaters => "HEATERS FAIL",
            Device::ExteriorLights => "OUTSIDE LIGHTS",
            Device::InteriorLights => "COCKPIT LIGHTS",
            Device::Warnings => "WARNING LAMPS",
            Device::StandbyInstruments => "STBY INSTRUMENTS",
            Device::TestRecorder => "RECORDER FAIL",
        },
    };
    name.to_owned()
}

impl FlightSession {
    /// What is wrong with the jet, the worst first, and a bit for each that
    /// calls for the pilot.
    fn trouble(&self) -> Vec<(u128, String)> {
        let me = self.world.player();
        let (s, jet) = (&me.state.systems, &me.state);
        let r = self.systems_readout();
        let flies = !jet.gear.weight_on_wheels;
        let all = [
            (me.damage.on_fire, "ENG FIRE"),
            (jet.engines().iter().any(|e| !e.running), "ENG OFF"),
            (s.flight.fault || me.damage.flcs_degraded, "FLCS FAULT"),
            (r.lowest_pressure() < 0.5, "HYD PRESS LOW"),
            (me.damage.fuel_leak_kg_s > 0.0, "FUEL LEAK"),
            (r.engine_backup, "ENG BACKUP"),
            (s.electrics.tripped.contains(&true), "GEN OFF BUS"),
            (r.emergency, "EMERGENCY POWER"),
            (r.oxygen == OxygenReadout::Failed, "OXYGEN"),
            (r.too_hot, "AVIONICS HOT"),
            (r.tyre_burst, "TYRE BURST"),
            (r.probes_cold, "PROBE HEAT"),
            (!self.world.nav.satellites, "GPS OFF"),
            (self.swept_to_land(), "WINGS SWEPT"),
        ];
        let spec = &self.world.airframe.spec.systems;
        let parts = s.faults.broken(spec);
        let parts = parts.map(|p| (u128::from(p.bit()), part_name(p, spec)));
        // On the ground these belong to a jet that has not been started.
        let quiet = |i: usize| !flies || matches!(i, 1 | 12);
        (all.into_iter().enumerate())
            .filter(|(_, f)| f.0)
            .map(|(i, f)| (if quiet(i) { 0 } else { 1 << (64 + i) }, f.1.to_owned()))
            .chain(parts)
            .collect()
    }

    /// What is wrong with the jet, the worst first.
    pub(in crate::session) fn faults(&self) -> Vec<String> {
        self.trouble().into_iter().map(|f| f.1).collect()
    }

    /// The same as bits, for the lamp that calls the pilot.
    pub(in crate::session) fn fault_bits(&self) -> u128 {
        self.trouble().into_iter().fold(0, |b, f| b | f.0)
    }

    /// Lamps of what is broken inside.
    pub(in crate::session) fn part_lamps(&self) -> WarningLamps {
        let spec = &self.world.airframe.spec.systems;
        let mut l = WarningLamps {
            landing: self.swept_to_land(),
            ..WarningLamps::default()
        };
        for part in self.world.player().state.systems.faults.broken(spec) {
            match part {
                Part::Generator(_)
                | Part::StandbyGenerator
                | Part::EmergencyUnit
                | Part::Battery
                | Part::Starter
                | Part::Device(
                    Device::ExteriorLights
                    | Device::InteriorLights
                    | Device::Heaters
                    | Device::FuelPumps,
                ) => {
                    l.electrics = true;
                }
                Part::Pump(_) | Part::Oil(_) => l.oil = true,
                Part::Channel(_) | Part::Motors(_) => l.flcs_fault = true,
                Part::Cooling | Part::Device(Device::CabinAir) => l.cabin = true,
                Part::Hooks(_) | Part::Device(Device::Stores) => l.hooks = true,
                Part::Gear | Part::Flaps => l.landing = true,
                Part::Brake(_) => l.brakes = true,
                Part::Device(Device::MissionComputer) => (l.computer, l.avionics) = (true, true),
                Part::Device(Device::Radios) => (l.radios, l.avionics) = (true, true),
                // These light lamps by what they no longer do.
                Part::Tank(_)
                | Part::Oxygen
                | Part::Device(
                    Device::EngineControl
                    | Device::Warnings
                    | Device::FlightControls
                    | Device::Actuators,
                ) => {}
                Part::Device(_) => l.avionics = true,
            }
        }
        l
    }

    /// The same for the display below the HUD.
    pub(super) fn fault_page(&self) -> [String; LINES] {
        let mut found = self.faults().into_iter();
        std::array::from_fn(|i| match i {
            0 => "FAULTS".to_owned(),
            1 => found.next().unwrap_or_else(|| "NONE".to_owned()),
            _ => found.next().unwrap_or_default(),
        })
    }
}
