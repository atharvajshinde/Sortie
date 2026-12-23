//! What a frame shows of taxiing: the line to follow, the ground crew with
//! its chocks, and the light of the player's own jet.

use glam::DVec3;
use sortie_core::ramp::CrewState;

use crate::lamp::OwnLight;

/// A place on the ground and a direction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stand {
    /// Render world, metres.
    pub at_m: DVec3,
    /// 0 = north, clockwise, radians.
    pub heading_rad: f64,
}

/// The crew member and the chocks of the player's jet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrewScene {
    /// Not `Away`.
    pub state: CrewState,
    /// Seconds in this state.
    pub for_s: f32,
    /// Where the crew member stands and looks.
    pub person: Stand,
    /// Under the left and the right main wheel.
    pub chocks: [Stand; 2],
}

/// Everything about taxiing in one frame. The default shows nothing.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RampScene {
    /// The way to the runway from the jet on, on the ground. It fades in at
    /// its first metres and out at its last.
    pub line: Vec<DVec3>,
    /// The ground crew, while it is there.
    pub crew: Option<CrewScene>,
    /// The landing or taxi light of the player's jet, for the ground.
    pub light: Option<OwnLight>,
}
