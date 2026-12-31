//! What a frame shows of taxiing: the line to follow, what the ground crew
//! handles, and the light of the player's own jet. The people themselves are
//! in [`crate::scene::Scene::people`].

use glam::DVec3;

use crate::lamp::OwnLight;

/// Things that people move about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropKind {
    /// A pair of chocks before and behind a wheel, joined by a rope.
    Chocks,
    /// The same pair hanging by its rope from a hand.
    ChocksInHand,
    /// A steel toolbox hanging by its handle from a hand.
    Toolbox,
}

/// One of them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prop {
    /// What it is.
    pub kind: PropKind,
    /// Render world, metres: the ground under the wheel, or the hand.
    pub at_m: DVec3,
    /// 0 = north, clockwise, radians.
    pub heading_rad: f64,
}

/// Everything about taxiing in one frame. The default shows nothing.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RampScene {
    /// The way to the runway from the jet on, on the ground. It fades in at
    /// its first metres and out at its last.
    pub line: Vec<DVec3>,
    /// What the ground crew handles.
    pub props: Vec<Prop>,
    /// The landing or taxi light of the player's jet, for the ground.
    pub light: Option<OwnLight>,
}
