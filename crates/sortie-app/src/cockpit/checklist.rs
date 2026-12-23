//! What to do next to bring a cold jet to life, for the card on the screen and
//! for the key that does it all.

use sortie_core::ramp::LandingLight;
use sortie_sim::aircraft::{AircraftSpec, AircraftState};
use sortie_sim::systems::Power;

use super::role::{Places, Role};

/// Share of the idle speed at which the start counts as done.
const AT_IDLE: f64 = 0.97;

/// One line of the checklist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Task {
    Battery,
    /// The battery is empty: this jet will not start any more.
    Flat,
    /// Fuel came too early, so the engine burns but does not speed up.
    CutFuel,
    Starter,
    /// Wait until the engine turns fast enough for the fuel.
    Turning,
    Fuel,
    /// Wait until the engine is at idle.
    RunningUp,
    Generator,
    ExteriorLights,
    Canopy,
    TaxiLight,
    ParkingBrake,
}

impl Task {
    /// Those that one does, in their order.
    pub const STEPS: [Self; 8] = [
        Self::Battery,
        Self::Starter,
        Self::Fuel,
        Self::Generator,
        Self::ExteriorLights,
        Self::Canopy,
        Self::TaxiLight,
        Self::ParkingBrake,
    ];

    /// The first thing that is still to do. `None` once the jet is ready. In
    /// the air only the engine and its generator matter.
    pub fn next(p: &Places, jet: &AircraftState, spec: &AircraftSpec) -> Option<Self> {
        let (s, e) = (&p.switches, &jet.engine);
        let start = &spec.engine.start;
        let lights = e.n2 >= start.light_off_n2;
        if !e.running {
            return Some(if !s.battery {
                Self::Battery
            } else if jet.systems.power == Power::None {
                Self::Flat
            } else if s.fuel && (e.hung || !lights) {
                Self::CutFuel
            } else if lights {
                Self::Fuel
            } else if p.cranking {
                Self::Turning
            } else {
                Self::Starter
            });
        }
        if e.n2 < AT_IDLE * spec.engine.n2_idle {
            return Some(Self::RunningUp);
        }
        let on_ground = jet.gear.weight_on_wheels;
        let open = [
            (!s.generator, Self::Generator),
            (on_ground && !s.exterior_lights, Self::ExteriorLights),
            (on_ground && p.canopy_open, Self::Canopy),
            (
                on_ground && s.landing_light == LandingLight::Off,
                Self::TaxiLight,
            ),
            (on_ground && s.parking_brake, Self::ParkingBrake),
        ];
        open.into_iter().find(|o| o.0).map(|o| o.1)
    }

    /// Its number in [`Task::STEPS`], from 1; waiting belongs to the step
    /// before it.
    pub fn number(self) -> usize {
        let step = match self {
            Self::Flat => Self::Battery,
            Self::Turning | Self::CutFuel => Self::Starter,
            Self::RunningUp => Self::Fuel,
            step => step,
        };
        1 + Self::STEPS.iter().position(|s| *s == step).unwrap_or(0)
    }

    /// The control it is done with, if there is anything to do.
    pub fn role(self) -> Option<Role> {
        Some(match self {
            Self::Battery => Role::Battery,
            Self::Starter => Role::Starter,
            Self::Fuel | Self::CutFuel => Role::Fuel,
            Self::Generator => Role::Generator,
            Self::ExteriorLights => Role::ExteriorLights,
            Self::Canopy => Role::Canopy,
            Self::TaxiLight => Role::LandingLight,
            Self::ParkingBrake => Role::ParkingBrake,
            Self::Flat | Self::Turning | Self::RunningUp => return None,
        })
    }

    /// Does it.
    pub fn perform(self, p: &mut Places) {
        match self {
            Self::TaxiLight => p.switches.landing_light = LandingLight::Taxi,
            Self::Battery | Self::Starter | Self::Fuel | Self::Generator | Self::ExteriorLights => {
                self.set(p, true)
            }
            Self::CutFuel | Self::Canopy | Self::ParkingBrake => self.set(p, false),
            Self::Flat | Self::Turning | Self::RunningUp => {}
        }
    }

    fn set(self, p: &mut Places, on: bool) {
        if let Some(role) = self.role() {
            role.switch(p, on);
        }
    }

    /// Heading of the card.
    pub fn title(self) -> &'static str {
        match self {
            Self::Battery => "Battery on",
            Self::Flat => "The battery is flat",
            Self::CutFuel => "Cut the fuel",
            Self::Starter => "Start the starter",
            Self::Turning => "Wait for the starter",
            Self::Fuel => "Fuel on",
            Self::RunningUp => "Wait for idle",
            Self::Generator => "Generator on",
            Self::ExteriorLights => "Exterior lights on",
            Self::Canopy => "Close the canopy",
            Self::TaxiLight => "Taxi light on",
            Self::ParkingBrake => "Release the parking brake",
        }
    }

    /// Why, or what to watch.
    pub fn hint(self, jet: &AircraftState, spec: &AircraftSpec) -> String {
        let rpm = jet.engine.n2 * 100.0;
        match self {
            Self::Battery => "It feeds the lamps, the engine gauges and the spark.".to_owned(),
            Self::Flat => "Nothing can turn the engine now. Begin the flight again.".to_owned(),
            Self::CutFuel => {
                "It came before the engine turned fast enough. Cut it, then crank again.".to_owned()
            }
            Self::Starter => "It turns the engine until the fuel can burn.".to_owned(),
            Self::Turning => format!(
                "{rpm:.0}% rpm. The fuel lights from {:.0}%.",
                spec.engine.start.light_off_n2 * 100.0
            ),
            Self::Fuel => format!("{rpm:.0}% rpm is enough for it to light."),
            Self::RunningUp => format!(
                "{rpm:.0}% rpm. Idle is {:.0}%.",
                spec.engine.n2_idle * 100.0
            ),
            Self::Generator => "It feeds the screens, the HUD, the radar and weapons.".to_owned(),
            Self::ExteriorLights => "Others can see the jet then.".to_owned(),
            Self::Canopy => "Before the jet rolls.".to_owned(),
            Self::TaxiLight => "The ground crew pulls the chocks when they see it.".to_owned(),
            Self::ParkingBrake => "Then a little throttle, and steer with the rudder.".to_owned(),
        }
    }
}
