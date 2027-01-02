//! One kind of jet, shared by every aircraft of that kind in a world.

use std::path::Path;
use std::sync::Arc;

use glam::DVec3;

use crate::SimError;
use crate::aircraft::AircraftSpec;
use crate::bays::BaySpec;
use crate::echo::EchoSpec;
use crate::gun::{HitVolume, hit_volumes};
use crate::stores::{GunFit, MissileMake, StoresSpec};

/// Where the first two AIM-9Ms hang if nothing else is known: the wingtips of
/// the F-16C, metres from the middle.
const WINGTIP_RAIL_M: f64 = 4.7;

/// What the world needs to know about a kind of jet.
#[derive(Debug, Clone)]
pub struct Airframe {
    /// How it flies.
    pub spec: AircraftSpec,
    /// How far out from the middle the first two AIM-9Ms hang, metres.
    pub rail_half_span_m: f64,
    /// Whether the picture of the jet has that pair already.
    pub pair_in_model: bool,
    /// Bays that hold its missiles, if it has any.
    pub bays: Option<BaySpec>,
    /// How it echoes a radar, unless it does so like any ordinary jet.
    pub radar_echo: Option<EchoSpec>,
    /// External and bay stores and loadouts, when loaded from `stores.ron`.
    pub stores: Option<StoresSpec>,
    /// Where rounds and fragments can hit it.
    pub hit_volumes: Vec<HitVolume>,
    /// No part of it that a round can hit is farther than this from its
    /// middle, metres.
    pub reach_m: f64,
}

/// Reach of every fighter, metres.
const FIGHTER_REACH_M: f64 = 11.0;

/// A jet with boxes of its own reaches as far as they do.
fn reach_m(spec: &AircraftSpec) -> f64 {
    let corner = |v: &HitVolume| {
        let far = |i: usize| v.center_body_m[i].abs() + v.half_extents_m[i];
        DVec3::new(far(0), far(1), far(2)).length()
    };
    let boxes = spec.hit_volumes.iter().map(corner);
    boxes.fold(FIGHTER_REACH_M, f64::max)
}

impl Airframe {
    /// Reads one from its folder under `data/aircraft`.
    pub fn load(dir: &Path) -> Result<Self, SimError> {
        let spec = AircraftSpec::load(&dir.join("aircraft.ron"))?;
        Ok(Self::new(spec, &StoresSpec::load(&dir.join("stores.ron"))?))
    }

    /// Puts one together from its two data files.
    pub fn new(spec: AircraftSpec, stores: &StoresSpec) -> Self {
        Self {
            rail_half_span_m: stores.pair_pos_m.0,
            pair_in_model: stores.pair_in_model,
            bays: stores.bays,
            radar_echo: stores.radar_echo.clone(),
            stores: Some(stores.clone()),
            ..Self::from(spec)
        }
    }

    /// False for a jet that has nothing to fire or drop, and no flares.
    pub fn armed(&self) -> bool {
        self.stores.as_ref().is_none_or(|s| !s.unarmed)
    }

    /// Whether it carries only bombs, without a cannon or missiles.
    pub fn bombs_only(&self) -> bool {
        self.stores.as_ref().is_some_and(|s| s.bombs_only)
    }

    /// Its cannon, if that is not the F-16C's.
    pub fn gun(&self) -> Option<&GunFit> {
        self.stores.as_ref()?.gun.as_ref()
    }

    /// Whose missiles it fires.
    pub fn missiles(&self) -> MissileMake {
        self.stores
            .as_ref()
            .map_or_else(MissileMake::default, |s| s.missiles)
    }

    /// Number of valid loadouts for this jet (at least 1: the bare pair).
    pub fn loadout_count(&self) -> usize {
        self.stores.as_ref().map_or(1, |s| s.loadouts.len())
    }

    /// True if `loadout` is a valid loadout index for this jet.
    pub fn has_loadout(&self, loadout: u8) -> bool {
        usize::from(loadout) < self.loadout_count()
    }
}

impl From<AircraftSpec> for Airframe {
    fn from(spec: AircraftSpec) -> Self {
        Self {
            rail_half_span_m: WINGTIP_RAIL_M,
            pair_in_model: true,
            bays: None,
            radar_echo: None,
            stores: None,
            reach_m: reach_m(&spec),
            hit_volumes: if spec.hit_volumes.is_empty() {
                hit_volumes(spec.aero.wingspan_m)
            } else {
                spec.hit_volumes.clone()
            },
            spec,
        }
    }
}

impl From<AircraftSpec> for Arc<Airframe> {
    fn from(spec: AircraftSpec) -> Self {
        Self::new(spec.into())
    }
}
