//! Where every switch and knob of the cockpit stands.
//!
//! [`Switch`] names the controls that do something, for all jets together, and
//! [`Panel`] holds one byte for each. A position is the same number in every
//! jet: the stops of a control are matched by their names, because jets
//! arrange and label them differently.

use sortie_core::ramp::LandingLight;

use super::{CHOCKS_HOLD_BELOW_MPS, StarterOrder};

/// Position of a knob that is turned up all the way. Tenths of it are whole.
pub const KNOB_FULL: u8 = 250;

/// What the stops of a control are called, one list for each position. The
/// first name is the one that is shown.
type Stops = &'static [&'static [&'static str]];

/// Off, then on.
const OFF_ON: Stops = &[&["off"], &["on"]];

/// How a control moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Motion {
    /// From stop to stop.
    Stops(Stops),
    /// Freely, from 0 to [`KNOB_FULL`].
    Knob,
}

/// What there is to know about a switch.
struct Row {
    id: &'static str,
    motion: Motion,
    /// Position in flight, with everything set right.
    flight: u8,
    /// Position in a jet that the ground crew has left.
    parked: u8,
}

macro_rules! switches {
    ($($(#[$doc:meta])* $name:ident: $id:literal, $motion:expr, $flight:expr, $parked:expr;)+) => {
        /// A control of the cockpit that does something in the simulation.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum Switch {
            $($(#[$doc])* $name,)+
        }

        impl Switch {
            /// All of them, in the order of [`Switch::index`].
            pub const ALL: &'static [Self] = &[$(Self::$name,)+];

            const fn row(self) -> Row {
                match self {
                    $(Self::$name => Row {
                        id: $id,
                        motion: $motion,
                        flight: $flight,
                        parked: $parked,
                    },)+
                }
            }
        }
    };
}

// Name: id in `cockpit_controls.ron`, motion, position in flight, parked.
switches! {
    /// Battery.
    Battery: "battery", Motion::Stops(OFF_ON), 1, 0;
    /// Generator.
    Generator: "generator", Motion::Stops(OFF_ON), 1, 0;
    /// Spring-loaded switch of the starter, for the left or only engine.
    Starter: "starter", STARTER, 0, 0;
    /// The same for the right engine.
    Starter2: "starter_2", STARTER, 0, 0;
    /// Fuel to the left or only engine; off is the throttle's cut-off.
    Fuel: "fuel_cutoff", FUEL, 1, 0;
    /// Fuel to the right engine.
    Fuel2: "fuel_cutoff_2", FUEL, 1, 0;
    /// Parking brake.
    ParkingBrake: "parking_brake", Motion::Stops(&[&["off"], &["set"]]), 0, 1;
    /// Chocks under the wheels. No control: the ground crew pulls them.
    Chocks: "chocks", Motion::Stops(OFF_ON), 0, 1;
    /// Navigation, strobe and formation lights.
    ExteriorLights: "lights_exterior", Motion::Stops(OFF_ON), 1, 0;
    /// Lamp on the nose gear.
    LandingLight: "lights_landing", Motion::Stops(&[&["off"], &["taxi"], &["landing"]]), 2, 0;
    /// Brightness of the instrument lights.
    PanelLight: "lights_panel", Motion::Knob, KNOB_FULL, KNOB_FULL;
    /// Brightness of the head-up display.
    HudBrightness: "hud_brightness", Motion::Knob, KNOB_FULL, KNOB_FULL;
}

/// The starter's switch has a third position that no jet labels: a second
/// click stops the starter.
const STARTER: Motion = Motion::Stops(&[&["off"], &["start"], &["stop"]]);
const FUEL: Motion = Motion::Stops(&[&["cut off"], &["idle"]]);

impl Switch {
    /// How many there are.
    pub const COUNT: usize = Self::ALL.len();

    /// The control with this id.
    pub fn by_id(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|s| s.id() == id)
    }

    /// Its id in `cockpit_controls.ron`.
    pub const fn id(self) -> &'static str {
        self.row().id
    }

    /// Its place in [`Switch::ALL`].
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Position in flight, with everything set right.
    pub const fn flight(self) -> u8 {
        self.row().flight
    }

    /// Whether it turns freely.
    pub const fn is_knob(self) -> bool {
        matches!(self.row().motion, Motion::Knob)
    }

    /// Whether it is only on or off.
    pub const fn is_on_off(self) -> bool {
        matches!(self.row().motion, Motion::Stops(s) if s.len() == 2)
    }

    /// Whether it can stand at `at`.
    pub const fn can_be(self, at: u8) -> bool {
        let last = match self.row().motion {
            Motion::Stops(s) => s.len() - 1,
            Motion::Knob => KNOB_FULL as usize,
        };
        at as usize <= last
    }

    /// The position that a stop with this name means.
    pub fn at_stop(self, name: &str) -> Option<u8> {
        let Motion::Stops(stops) = self.row().motion else {
            return None;
        };
        let is_named = |names: &&[&str]| names.iter().any(|n| n.eq_ignore_ascii_case(name));
        (stops.iter().position(is_named)).and_then(|i| u8::try_from(i).ok())
    }

    /// The starter's switch for this engine, as in [`Panel::fuel`].
    pub const fn starter(side: usize) -> Self {
        if side == 0 {
            Self::Starter
        } else {
            Self::Starter2
        }
    }

    /// The fuel lever of this engine.
    pub const fn fuel(side: usize) -> Self {
        if side == 0 { Self::Fuel } else { Self::Fuel2 }
    }
}

/// The position of every control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Panel {
    at: [u8; Switch::COUNT],
}

impl Default for Panel {
    /// Ready to fly.
    fn default() -> Self {
        Self::FLIGHT
    }
}

impl Panel {
    /// Every switch in its flight position.
    const FLIGHT: Self = {
        let (mut at, mut i) = ([0; Switch::COUNT], 0);
        while i < Switch::COUNT {
            at[i] = Switch::ALL[i].row().flight;
            i += 1;
        }
        Self { at }
    };

    /// As the ground crew leaves a parked jet.
    const PARKED: Self = {
        let (mut at, mut i) = ([0; Switch::COUNT], 0);
        while i < Switch::COUNT {
            at[i] = Switch::ALL[i].row().parked;
            i += 1;
        }
        Self { at }
    };

    /// As the ground crew leaves a parked jet.
    pub const fn parked() -> Self {
        Self::PARKED
    }

    /// Where a control stands.
    pub const fn at(&self, s: Switch) -> u8 {
        self.at[s.index()]
    }

    /// Moves a control. A position that it does not have changes nothing.
    pub const fn set(&mut self, s: Switch, at: u8) {
        if s.can_be(at) {
            self.at[s.index()] = at;
        }
    }

    /// Whether a control is on: anywhere but at its first stop.
    pub const fn on(&self, s: Switch) -> bool {
        self.at(s) != 0
    }

    /// Switches a control on or off.
    pub const fn turn(&mut self, s: Switch, on: bool) {
        self.set(s, on as u8);
    }

    /// How far a knob is turned up, `0.0..=1.0`.
    pub fn knob(&self, s: Switch) -> f32 {
        f32::from(self.at(s)) / f32::from(KNOB_FULL)
    }

    /// Fuel to the left or only engine (0) or the right one (1).
    pub const fn fuel(&self, side: usize) -> bool {
        self.on(Switch::fuel(side))
    }

    /// Fuel on or off for every engine.
    pub const fn set_fuel(&mut self, on: bool) {
        self.turn(Switch::Fuel, on);
        self.turn(Switch::Fuel2, on);
    }

    /// What is asked of the starter for this engine.
    pub const fn starter(&self, side: usize) -> StarterOrder {
        match self.at(Switch::starter(side)) {
            1 => StarterOrder::Start,
            2 => StarterOrder::Stop,
            _ => StarterOrder::None,
        }
    }

    /// Holds the starter's switch for this engine.
    pub const fn set_starter(&mut self, side: usize, order: StarterOrder) {
        self.set(Switch::starter(side), order as u8);
    }

    /// Lets go of everything that springs back.
    pub const fn release(&mut self) {
        self.set_starter(0, StarterOrder::None);
        self.set_starter(1, StarterOrder::None);
    }

    /// Lamp on the nose gear.
    pub const fn landing_light(&self) -> LandingLight {
        match self.at(Switch::LandingLight) {
            0 => LandingLight::Off,
            1 => LandingLight::Taxi,
            _ => LandingLight::Landing,
        }
    }

    /// Switches the lamp on the nose gear.
    pub const fn set_landing_light(&mut self, light: LandingLight) {
        let at = match light {
            LandingLight::Off => 0,
            LandingLight::Taxi => 1,
            LandingLight::Landing => 2,
        };
        self.set(Switch::LandingLight, at);
    }

    /// Whether brake or chocks hold the main wheels at this ground speed.
    pub fn holds_wheels(&self, ground_speed_mps: f64) -> bool {
        self.on(Switch::ParkingBrake)
            || (self.on(Switch::Chocks) && ground_speed_mps < CHOCKS_HOLD_BELOW_MPS)
    }

    /// The controls that stand elsewhere than in `before`.
    pub fn moved_since(&self, before: &Self) -> impl Iterator<Item = (Switch, u8)> {
        let (now, before) = (*self, *before);
        (Switch::ALL.iter())
            .map(move |&s| (s, now.at(s), before.at(s)))
            .filter_map(|(s, now, was)| (now != was).then_some((s, now)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_switch_is_found_by_its_id_and_starts_where_it_can_stand() {
        for (i, &s) in Switch::ALL.iter().enumerate() {
            assert_eq!(s.index(), i);
            assert_eq!(Switch::by_id(s.id()), Some(s), "{s:?} shares its id");
            for panel in [Panel::default(), Panel::parked()] {
                assert!(s.can_be(panel.at(s)), "{s:?}");
            }
        }
        assert_eq!(Switch::by_id("weapon_mode"), None);
    }

    #[test]
    fn a_control_cannot_stand_where_it_has_no_stop() {
        let mut p = Panel::default();
        p.set(Switch::Battery, 2);
        assert!(p == Panel::default());
        p.set(Switch::PanelLight, KNOB_FULL + 1);
        assert_eq!(p.knob(Switch::PanelLight), 1.0);
        for (name, at) in [("off", 0), ("Taxi", 1), ("landing", 2)] {
            assert_eq!(Switch::LandingLight.at_stop(name), Some(at));
        }
        assert_eq!(Switch::LandingLight.at_stop("on"), None);
    }

    #[test]
    fn only_what_moved_is_told() {
        let (from, to) = (Panel::parked(), Panel::default());
        let mut p = from;
        let mut count = 0;
        for (s, at) in to.moved_since(&from) {
            p.set(s, at);
            count += 1;
        }
        assert!(p == to && count > 5);
        assert_eq!(to.moved_since(&to).count(), 0);
    }

    #[test]
    fn a_spring_lets_go() {
        let mut p = Panel::parked();
        p.set_starter(1, StarterOrder::Stop);
        assert_eq!(p.starter(1), StarterOrder::Stop);
        assert_eq!(p.starter(0), StarterOrder::None);
        p.release();
        assert!(p == Panel::parked());
    }
}
