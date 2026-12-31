//! What to do next to bring a cold jet to life, for the card on the screen and
//! for the key that does it all.

use sortie_core::ramp::LandingLight;
use sortie_sim::aircraft::{AircraftSpec, AircraftState};
use sortie_sim::systems::spec::StartMachine;
use sortie_sim::systems::{Power, Switch};
use sortie_sim::twin::{LEFT, RIGHT};

use super::role::{Places, Role};

/// Share of the idle speed at which the start counts as done.
const AT_IDLE: f64 = 0.97;

/// An engine with less health than this never runs again.
const DEAD: f64 = 0.05;

/// The engine that a line is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    /// The jet has one.
    Only,
    Left,
    Right,
    /// All those of a wing, which one switch starts.
    LeftWing,
    RightWing,
}

impl Which {
    /// The engines of this jet in the order in which they are started (right
    /// engine first on twins).
    fn order(spec: &AircraftSpec) -> &'static [Self] {
        match spec.engine.count {
            1 => &[Self::Only],
            2 => &[Self::Right, Self::Left],
            _ => &[Self::RightWing, Self::LeftWing],
        }
    }

    /// Its index in the simulation.
    pub fn side(self) -> usize {
        match self {
            Self::Only | Self::Left | Self::LeftWing => LEFT,
            Self::Right | Self::RightWing => RIGHT,
        }
    }
}

/// One line of the checklist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Task {
    Battery,
    /// The battery is empty: the ground crew must help.
    Flat,
    /// Another switch of the systems stands wrong and belongs in this place.
    Set(Switch, u8),
    /// Fuel came too early, so the engine burns but does not speed up.
    CutFuel(Which),
    Starter(Which),
    /// Wait until the engine turns fast enough for the fuel.
    Turning(Which),
    Fuel(Which),
    /// Wait until the engine is at idle.
    RunningUp(Which),
    Generator,
    ExteriorLights,
    Canopy,
    TaxiLight,
    ParkingBrake,
}

impl Task {
    /// Those that one does in this jet, in their order.
    pub fn steps(spec: &AircraftSpec) -> Vec<Self> {
        let engines = Which::order(spec).iter();
        std::iter::once(Self::Battery)
            .chain(engines.flat_map(|&w| [Self::Starter(w), Self::Fuel(w)]))
            .chain([
                Self::Generator,
                Self::ExteriorLights,
                Self::Canopy,
                Self::TaxiLight,
                Self::ParkingBrake,
            ])
            .collect()
    }

    /// The first thing that is still to do. `None` once the jet is ready. In
    /// the air only the engines and their generators matter.
    pub fn next(p: &Places, jet: &AircraftState, spec: &AircraftSpec) -> Option<Self> {
        let s = &p.panel;
        let engines = Which::order(spec).iter();
        if let Some(task) = engines
            .filter(|w| **w == Which::Only || jet.engine_on(w.side()).health > DEAD)
            .find_map(|w| Self::for_engine(*w, p, jet, spec))
        {
            return Some(task);
        }
        let on_ground = jet.gear.weight_on_wheels;
        if let Some((s, at)) = p.astray.other.filter(|_| on_ground) {
            return Some(Self::Set(s, at));
        }
        let open = [
            (!s.on(Switch::Generator), Self::Generator),
            (
                on_ground && !s.on(Switch::ExteriorLights),
                Self::ExteriorLights,
            ),
            (on_ground && p.canopy_open, Self::Canopy),
            (
                on_ground && s.landing_light() == LandingLight::Off,
                Self::TaxiLight,
            ),
            (on_ground && s.on(Switch::ParkingBrake), Self::ParkingBrake),
        ];
        open.into_iter().find(|o| o.0).map(|o| o.1)
    }

    /// What is still to do for one engine.
    fn for_engine(
        which: Which,
        p: &Places,
        jet: &AircraftState,
        spec: &AircraftSpec,
    ) -> Option<Self> {
        let (s, side) = (&p.panel, which.side());
        let e = jet.engine_on(side);
        let lights = e.n2 >= spec.engine.start.light_off_n2;
        if e.running {
            return (e.n2 < AT_IDLE * spec.engine.n2_idle || p.cranking == Some(side))
                .then_some(Self::RunningUp(which));
        }
        Some(if !s.on(Switch::Battery) {
            Self::Battery
        } else if let Some((s, at)) = p.astray.start {
            Self::Set(s, at)
        } else if jet.systems.power() == Power::None {
            Self::Flat
        } else if s.fuel(side) && (e.hung || !lights) {
            Self::CutFuel(which)
        } else if lights {
            Self::Fuel(which)
        } else if p.cranking == Some(side) {
            Self::Turning(which)
        } else {
            Self::Starter(which)
        })
    }

    /// Its number in [`Task::steps`], from 1; waiting belongs to the step
    /// before it.
    pub fn number(self, spec: &AircraftSpec) -> usize {
        let step = match self {
            Self::Set(s, _) if !s.stops_a_start() => Self::Generator,
            Self::Flat | Self::Set(..) => Self::Battery,
            Self::Turning(w) | Self::CutFuel(w) => Self::Starter(w),
            Self::RunningUp(w) => Self::Fuel(w),
            step => step,
        };
        1 + (Self::steps(spec).iter().position(|s| *s == step)).unwrap_or(0)
    }

    /// The control it is done with, if there is anything to do.
    pub fn role(self) -> Option<Role> {
        Some(match self {
            Self::Battery => Role::Panel(Switch::Battery),
            Self::Set(s, _) => Role::Panel(s),
            Self::Starter(w) => Role::Panel(Switch::starter(w.side())),
            Self::Fuel(w) | Self::CutFuel(w) => Role::Panel(Switch::fuel(w.side())),
            Self::Generator => Role::Panel(Switch::Generator),
            Self::ExteriorLights => Role::Panel(Switch::ExteriorLights),
            Self::Canopy => Role::Canopy,
            Self::TaxiLight => Role::Panel(Switch::LandingLight),
            Self::ParkingBrake => Role::Panel(Switch::ParkingBrake),
            Self::Flat | Self::Turning(_) | Self::RunningUp(_) => return None,
        })
    }

    /// Does it.
    pub fn perform(self, p: &mut Places) {
        match self {
            Self::TaxiLight => p.panel.set_landing_light(LandingLight::Taxi),
            Self::Set(s, at) => p.panel.set(s, at),
            Self::Battery
            | Self::Starter(_)
            | Self::Fuel(_)
            | Self::Generator
            | Self::ExteriorLights => self.set(p, true),
            Self::CutFuel(_) | Self::Canopy | Self::ParkingBrake => self.set(p, false),
            Self::Flat | Self::Turning(_) | Self::RunningUp(_) => {}
        }
    }

    fn set(self, p: &mut Places, on: bool) {
        if let Some(role) = self.role() {
            role.switch(p, on);
        }
    }

    /// Heading of the card.
    pub fn title(self) -> &'static str {
        let of = |w: Which, names: [&'static str; 5]| names[w as usize];
        match self {
            Self::Battery => "Battery on",
            Self::Flat => "The battery is flat",
            Self::Set(s, at) => match (s, at) {
                (Switch::Apu, 1) => "Starting unit on",
                (Switch::Apu, _) => "Starting unit off",
                (Switch::ExternalPower, 1) => "Let the outside power in",
                (Switch::Generator2, 1) => "Right generator on",
                (Switch::LightStrobe, 1) => "Anti-collision light on",
                (Switch::EngineMaster | Switch::EngineMaster2, _) => "Engine master on",
                (Switch::PowerMissionComputer, _) => "Mission computer on",
                (Switch::PowerStores, _) => "Weapon stations on",
                (Switch::PowerDisplays, _) => "Screens on",
                (Switch::PowerUpFront, _) => "Up-front keys on",
                (Switch::ElectricReset, _) => "Reset the generator",
                _ => "Put this switch back",
            },
            Self::CutFuel(w) => of(
                w,
                [
                    "Cut the fuel",
                    "Cut the fuel of the left engine",
                    "Cut the fuel of the right engine",
                    "Cut the fuel of the left engines",
                    "Cut the fuel of the right engines",
                ],
            ),
            Self::Starter(w) => of(
                w,
                [
                    "Start the starter",
                    "Crank the left engine",
                    "Crank the right engine",
                    "Crank the left engines",
                    "Crank the right engines",
                ],
            ),
            Self::Turning(w) => of(
                w,
                [
                    "Wait for the starter",
                    "Wait for the left engine",
                    "Wait for the right engine",
                    "Wait for the left engines",
                    "Wait for the right engines",
                ],
            ),
            Self::Fuel(w) => of(
                w,
                [
                    "Fuel on",
                    "Left engine, fuel on",
                    "Right engine, fuel on",
                    "Left engines, fuel on",
                    "Right engines, fuel on",
                ],
            ),
            Self::RunningUp(w) => of(
                w,
                [
                    "Wait for idle",
                    "Left engine, wait for idle",
                    "Right engine, wait for idle",
                    "Left engines, wait for idle",
                    "Right engines, wait for idle",
                ],
            ),
            Self::Generator => "Generator on",
            Self::ExteriorLights => "Exterior lights on",
            Self::Canopy => "Close the canopy",
            Self::TaxiLight => "Taxi light on",
            Self::ParkingBrake => "Release the parking brake",
        }
    }

    /// Why, or what to watch.
    pub fn hint(self, jet: &AircraftState, spec: &AircraftSpec) -> String {
        let rpm = |w: Which| jet.engine_on(w.side()).n2 * 100.0;
        match self {
            Self::Battery => "It feeds the lamps, the engine gauges and the spark.".to_owned(),
            Self::Flat if jet.systems.wheels_held => {
                "The ground crew brings a power cart. Wait a moment.".to_owned()
            }
            Self::Flat => "Nothing can turn the engine now. Begin the flight again.".to_owned(),
            Self::Set(Switch::Apu, 1) => match spec.systems.start.machine {
                StartMachine::Jfs { .. } => "The jet fuel starter turns the engines.",
                StartMachine::Apu => "Its air turns the engines.",
                StartMachine::Ipp => "The integrated power package turns the engine.",
            }
            .to_owned(),
            Self::Set(Switch::ExternalPower, 1) => "The power cart is plugged in.".to_owned(),
            Self::Set(..) => "It is not where it belongs in flight.".to_owned(),
            Self::CutFuel(_) => {
                "It came before the engine turned fast enough. Cut it, then crank again.".to_owned()
            }
            Self::Starter(Which::Left) => {
                "There is one starter for both engines, so this one comes second.".to_owned()
            }
            Self::Starter(Which::LeftWing) => {
                "The other wing is running, so this one comes second.".to_owned()
            }
            Self::Starter(_) => "It turns the engine until the fuel can burn.".to_owned(),
            Self::Turning(w) => format!(
                "{:.0}% rpm. The fuel lights from {:.0}%.",
                rpm(w),
                spec.engine.start.light_off_n2 * 100.0
            ),
            Self::Fuel(w) => format!("{:.0}% rpm is enough for it to light.", rpm(w)),
            Self::RunningUp(w) => format!(
                "{:.0}% rpm. Idle is {:.0}%.",
                rpm(w),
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
