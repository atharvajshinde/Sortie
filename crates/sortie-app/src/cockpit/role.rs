//! What each control of a cockpit does.

use sortie_assets::{Control, ControlKind};
use sortie_core::ramp::LandingLight;
use sortie_render::hud::HudMode;
use sortie_sim::systems::{StarterOrder, Switches};

/// Everything the pilot can set with a control, as the flight has it now.
/// A click changes a copy; the flight then takes it over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Places {
    /// Battery, engine, brakes and lights.
    pub switches: Switches,
    /// The engine that the starter is turning, by its side.
    pub cranking: Option<usize>,
    pub gear_down: bool,
    pub hook_down: bool,
    pub canopy_open: bool,
    pub master_arm: bool,
    /// The flight computer passes the stick straight on.
    pub direct_law: bool,
    pub weapon: HudMode,
    /// The jet took off with AIM-120s, and with bombs.
    pub carries: [bool; 2],
    /// A flare was asked for.
    pub flare: bool,
    /// The jet can carry weapons.
    pub armed: bool,
    /// The server runs the jet's systems, always switched on.
    pub online: bool,
}

impl Places {
    /// A parked jet.
    pub fn parked() -> Self {
        Self {
            switches: Switches::parked(),
            cranking: None,
            gear_down: true,
            hook_down: false,
            canopy_open: true,
            master_arm: false,
            direct_law: false,
            weapon: HudMode::Nav,
            carries: [false; 2],
            flare: false,
            armed: true,
            online: false,
        }
    }

    /// Selects the next weapon the jet took off with, or the one before.
    pub fn step_weapon(&mut self, forward: bool) {
        let [aim120s, bombs] = self.carries;
        let next = |w: HudMode| w.next(aim120s, bombs);
        let mut to = next(self.weapon);
        while !forward && next(to) != self.weapon {
            to = next(to);
        }
        self.weapon = to;
    }
}

/// What a control is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Battery,
    Generator,
    /// Of the left or only engine (0) or the right one (1).
    Starter(usize),
    Fuel(usize),
    ParkingBrake,
    Gear,
    Hook,
    Canopy,
    MasterArm,
    /// Flight computer: normal or direct.
    FlightLaw,
    ExteriorLights,
    LandingLight,
    /// Knob of the instrument lights.
    PanelLight,
    HudBrightness,
    CautionReset,
    Weapon,
    Flare,
    /// Button beside the left (0) or right (1) screen.
    Screen(usize),
    /// Hinged cover over another switch.
    Cover,
    /// Moves, but the game has nothing behind it.
    Inert,
}

/// Names of the stops at which something is on.
const ON: [&str; 10] = [
    "on", "arm", "armed", "down", "open", "direct", "set", "start", "run", "idle",
];
/// And off.
const OFF: [&str; 8] = [
    "off", "safe", "up", "close", "closed", "normal", "norm", "cut off",
];

impl Role {
    /// Whether it is for weapons or flares.
    pub fn is_weapon(self) -> bool {
        matches!(self, Self::MasterArm | Self::Weapon | Self::Flare)
    }

    /// The role that a control's id asks for.
    pub fn of(control: &Control) -> Self {
        if control.kind == ControlKind::Guard {
            return Self::Cover;
        }
        if !control.simulated {
            return Self::Inert;
        }
        match control.id.as_str() {
            "battery" => Self::Battery,
            "generator" => Self::Generator,
            "starter" => Self::Starter(0),
            "starter_2" => Self::Starter(1),
            "fuel_cutoff" => Self::Fuel(0),
            "fuel_cutoff_2" => Self::Fuel(1),
            "parking_brake" => Self::ParkingBrake,
            "gear_handle" => Self::Gear,
            "hook" => Self::Hook,
            "canopy_switch" => Self::Canopy,
            "master_arm" => Self::MasterArm,
            "fcs_mode" => Self::FlightLaw,
            "lights_exterior" => Self::ExteriorLights,
            "lights_landing" => Self::LandingLight,
            "lights_panel" => Self::PanelLight,
            "hud_brightness" => Self::HudBrightness,
            "caution_reset" => Self::CautionReset,
            "weapon_mode" => Self::Weapon,
            "flare" => Self::Flare,
            id if id.starts_with("osb_L_") => Self::Screen(0),
            id if id.starts_with("osb_R_") => Self::Screen(1),
            id => {
                tracing::warn!("cockpit control `{id}` is unknown");
                Self::Inert
            }
        }
    }

    /// Part of the jet's systems, which only a flight without a server can
    /// switch off.
    pub fn is_system(self) -> bool {
        matches!(
            self,
            Self::Battery | Self::Generator | Self::Starter(_) | Self::Fuel(_) | Self::ParkingBrake
        )
    }

    /// Whether it is on; `None` if it is not that kind of control.
    pub fn is_on(self, p: &Places) -> Option<bool> {
        let s = &p.switches;
        Some(match self {
            Self::Battery => s.battery,
            Self::Generator => s.generator,
            // It is held in place until the engine runs by itself.
            Self::Starter(side) => p.cranking == Some(side),
            Self::Fuel(side) => s.fuel[side],
            Self::ParkingBrake => s.parking_brake,
            Self::Gear => p.gear_down,
            Self::Hook => p.hook_down,
            Self::Canopy => p.canopy_open,
            Self::MasterArm => p.master_arm,
            Self::FlightLaw => p.direct_law,
            Self::ExteriorLights => s.exterior_lights,
            _ => return None,
        })
    }

    /// Switches it on or off, if it is that kind of control.
    pub fn switch(self, p: &mut Places, on: bool) {
        let s = &mut p.switches;
        match self {
            Self::Battery => s.battery = on,
            Self::Generator => s.generator = on,
            Self::Starter(side) if on => s.starter[side] = StarterOrder::Start,
            Self::Starter(side) => s.starter[side] = StarterOrder::Stop,
            Self::Fuel(side) => s.fuel[side] = on,
            Self::ParkingBrake => s.parking_brake = on,
            Self::Gear => p.gear_down = on,
            Self::Hook => p.hook_down = on,
            Self::Canopy => p.canopy_open = on,
            Self::MasterArm => p.master_arm = on,
            Self::FlightLaw => p.direct_law = on,
            Self::ExteriorLights => s.exterior_lights = on,
            _ => {}
        }
    }

    /// The stop at which `control` stands. `None` if the flight does not say,
    /// so that the cockpit itself remembers it.
    pub fn stop(self, control: &Control, p: &Places) -> Option<usize> {
        let last = control.stops.len() - 1;
        if let Some(on) = self.is_on(p) {
            let names: &[&str] = if on { &ON } else { &OFF };
            return Some(named(control, names).unwrap_or(if on { last } else { 0 }));
        }
        let (names, order): (&[&str], usize) = match self {
            Self::LandingLight => match p.switches.landing_light {
                LandingLight::Off => (&["off"], 0),
                LandingLight::Taxi => (&["taxi"], 1),
                LandingLight::Landing => (&["landing"], 2),
            },
            Self::Weapon if !control.spring_back => match p.weapon {
                HudMode::Nav => (&["nav", "off"], 0),
                HudMode::Gun => (&["gun"], 1),
                HudMode::Aim9 => (&["aim9", "aim-9", "srm"], 2),
                HudMode::Aim120 => (&["aim120", "aim-120", "mrm"], 3),
                HudMode::Bomb => (&["bomb", "ccip"], 4),
            },
            _ => return None,
        };
        Some(named(control, names).unwrap_or(order.min(last)))
    }
}

/// The first stop of `control` with one of these names.
fn named(control: &Control, names: &[&str]) -> Option<usize> {
    control
        .stops
        .iter()
        .position(|(name, _)| names.iter().any(|n| name.eq_ignore_ascii_case(n)))
}

/// The switch of the landing light one stop on, or back.
pub fn next_light(light: LandingLight, forward: bool) -> LandingLight {
    if forward {
        light.next()
    } else {
        light.next().next()
    }
}
