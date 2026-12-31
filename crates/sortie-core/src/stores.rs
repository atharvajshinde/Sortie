//! The kinds of things that hang on a jet.

use serde::{Deserialize, Serialize};

/// A weapon that can hang on a station.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StoreKind {
    /// AIM-9M infrared missile.
    #[default]
    Aim9m,
    /// AIM-120C active-radar missile.
    Aim120c,
    /// Mk 82 500 lb free-fall bomb.
    Mk82,
    /// Fuel tank under a wing, with its pylon.
    WingTank,
    /// Fuel tank under the body, with its pylon.
    CentreTank,
    /// Wing tank that flies empty: the F-16C's model has a pair of them.
    DryTank,
}

impl StoreKind {
    /// Name of its model in `data/stores`.
    /// Tanks differ from jet to jet: its `stores.ron` names theirs.
    pub fn part(self) -> &'static str {
        match self {
            Self::Aim9m => "aim9m",
            Self::Aim120c => "aim120c",
            Self::Mk82 => "mk82",
            Self::WingTank | Self::CentreTank | Self::DryTank => "tank_300",
        }
    }

    /// Whether it holds fuel for the jet.
    pub const fn is_tank(self) -> bool {
        matches!(self, Self::WingTank | Self::CentreTank | Self::DryTank)
    }

    /// All of them, in the order of `self as usize`.
    pub const ALL: [Self; 6] = [
        Self::Aim9m,
        Self::Aim120c,
        Self::Mk82,
        Self::WingTank,
        Self::CentreTank,
        Self::DryTank,
    ];

    /// How strongly the air slows it as it falls, against a Mk 82 (estimated
    /// from size, blunt ends and mass).
    pub const fn drag_beside_mk82(self) -> f64 {
        match self {
            Self::Mk82 => 1.0,
            Self::Aim9m | Self::Aim120c => 1.5,
            Self::WingTank | Self::CentreTank | Self::DryTank => 20.0,
        }
    }
}
