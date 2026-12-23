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
    /// Nobody there and no chocks: in the air, on the runway or online.
    #[default]
    Away,
    /// Chocks at the main wheels; the signal for it, then waiting.
    ChocksIn,
    /// Chocks pulled away to the side; the signal for it, then waiting.
    ChocksOut,
    /// Chocks away and the way free: waves the jet forward, then salutes.
    ClearToTaxi,
}

impl CrewState {
    /// Whether the chocks hold the wheels.
    pub fn chocks_hold(self) -> bool {
        self == Self::ChocksIn
    }

    /// Whether anybody is there.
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
        let mut l = LandingLight::default();
        let seen: Vec<_> = (0..3)
            .map(|_| {
                let now = l;
                l = l.next();
                now
            })
            .collect();
        assert_eq!(
            seen,
            [LandingLight::Off, LandingLight::Taxi, LandingLight::Landing]
        );
        assert_eq!(l, LandingLight::Off);
    }

    #[test]
    fn chocks_hold_only_while_they_are_in() {
        assert!(CrewState::ChocksIn.chocks_hold());
        assert!(!CrewState::ChocksOut.chocks_hold() && !CrewState::ClearToTaxi.chocks_hold());
        assert!(!CrewState::default().present());
    }
}
