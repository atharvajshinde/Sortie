//! Where a flight begins.

use serde::{Deserialize, Serialize};
use sortie_script::start;
use sortie_sim::aircraft::{AircraftSpec, AircraftState, ControlInputs};
use sortie_sim::systems::Switches;
use sortie_terrain::Terrain;

/// Where the player's jet begins a flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StartPlace {
    /// In the air, at cruise power.
    #[default]
    Air,
    /// At the end of the runway with the engine running.
    Runway,
    /// On a stand with everything switched off.
    Parked,
}

impl StartPlace {
    /// The jet there, and the place it really has: a map without an airfield
    /// has only the air.
    pub fn spawn(self, spec: &AircraftSpec, terrain: &Terrain) -> (AircraftState, Self) {
        let on_ground = match self {
            Self::Air => None,
            Self::Runway => start::on_runway(spec, terrain),
            Self::Parked => start::parked(spec, terrain),
        };
        match on_ground {
            Some(state) => (state, self),
            None => (start::in_the_air(spec, terrain), Self::Air),
        }
    }

    /// Stick, throttle and switches at the start.
    pub fn inputs(self) -> ControlInputs {
        let parked = self == Self::Parked;
        ControlInputs {
            throttle: if self == Self::Air {
                start::CRUISE_THROTTLE
            } else {
                0.0
            },
            gear_down: self != Self::Air,
            canopy_open: parked,
            switches: if parked {
                Switches::parked()
            } else {
                Switches::default()
            },
            ..ControlInputs::default()
        }
    }
}
