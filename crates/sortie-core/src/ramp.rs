//! Plain states of a jet on the ground, shared by whatever decides them and
//! whatever draws or sounds them.

/// The switch of the lamp on the nose gear.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LandingLight {
    /// Dark.
    #[default]
    Off,
    /// Low and wide, for the ground just ahead.
    Taxi,
    /// Far and narrow, for the runway on the approach.
    Landing,
}

impl LandingLight {
    /// The next position of the switch: off, taxi, landing and off again.
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::Taxi,
            Self::Taxi => Self::Landing,
            Self::Landing => Self::Off,
        }
    }
}

/// What the ground crew of the player's jet is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CrewState {
    /// Nothing to do for this jet: it is in the air, on its way to the runway
    /// or online.
    #[default]
    Away,
    /// Chocks at the main wheels, or on their way there.
    ChocksIn,
    /// The chocks are being taken away.
    ChocksOut,
    /// Chocks away and the way free: guides the jet to the taxiway.
    ClearToTaxi,
    /// The jet is back from a flight: guides it onto the stand.
    Receiving,
    /// It stands on the stop bar and waits for its chocks.
    Stopped,
}

impl CrewState {
    /// Whether the crew is busy with the player's jet.
    pub fn present(self) -> bool {
        self != Self::Away
    }
}

/// Kinds of cockpit control, by the sound they make.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SwitchKind {
    /// Lever that snaps from one position to the next.
    Toggle,
    /// Hinged cover over a switch.
    Guard,
    /// One detent of a rotary knob.
    Knob,
    /// Push-button.
    Button,
    /// Relay behind the panels that takes up or drops a load.
    Relay,
}

impl SwitchKind {
    /// All of them.
    pub const ALL: [Self; 5] = [
        Self::Toggle,
        Self::Guard,
        Self::Knob,
        Self::Button,
        Self::Relay,
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_light_switch_goes_round() {
        let off = LandingLight::default();
        let seen = [off, off.next(), off.next().next()];
        assert_eq!(
            seen,
            [LandingLight::Off, LandingLight::Taxi, LandingLight::Landing]
        );
        assert_eq!(seen[2].next(), off);
    }
}
