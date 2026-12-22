//! The jets one can fly, and loading them.

use std::path::Path;

use glam::DVec3;
use sortie_assets::{AircraftAssetTier, load_cockpit, load_external_bundle, load_glb, load_pilot};
use sortie_render::stores::StorePart;
use sortie_render::{QualityTier, Renderer};
use sortie_sim::stores::StoresSpec;

use crate::AppError;
use crate::hangar::ModelSize;

/// Folder names under `data/aircraft`, in the order the Hangar shows them.
pub const JETS: [&str; 3] = ["f16c", "f15c", "fa18c"];
/// The jet of a new player and of every fixed-length run.
pub const DEFAULT_JET: &str = "f16c";

/// Every loadout's parts as the renderer takes them.
fn store_parts(spec: &StoresSpec) -> Vec<Vec<StorePart>> {
    let part = |(model, at, slot): (String, DVec3, Option<u8>)| StorePart {
        model,
        position_m: at.as_vec3(),
        slot,
    };
    (0..spec.loadouts.len())
        .map(|i| spec.parts(i).into_iter().map(part).collect())
        .collect()
}

fn aircraft_asset_tier(tier: QualityTier) -> AircraftAssetTier {
    match tier {
        QualityTier::Potato => AircraftAssetTier::Potato,
        QualityTier::Medium | QualityTier::High => AircraftAssetTier::High,
    }
}

/// Loads a jet onto the GPU; gives its size and cockpit eye point.
pub fn load_jet(
    data_dir: &Path,
    id: &str,
    renderer: &mut Renderer,
    tier: QualityTier,
    with_cockpit: bool,
) -> Result<(ModelSize, glam::Vec3), AppError> {
    let dir = data_dir.join("aircraft").join(id);
    let assets = aircraft_asset_tier(tier);
    let bundle = load_external_bundle(&dir, id, assets)?;
    let cockpit = if with_cockpit {
        Some(load_cockpit(&dir, id, assets)?)
    } else {
        None
    };
    renderer.load_aircraft(&bundle, cockpit.as_ref(), tier)?;
    if with_cockpit && let Some(body) = load_pilot(&dir, id, assets)? {
        renderer.load_pilot(&body)?;
    }
    let stores = StoresSpec::load(&dir.join("stores.ron"))?;
    let file = match assets {
        AircraftAssetTier::High => "stores/stores_high.glb",
        AircraftAssetTier::Potato => "stores/stores_potato.glb",
    };
    renderer.load_stores(&load_glb(&data_dir.join(file))?, &store_parts(&stores))?;
    let eye = bundle.lods[0].empties.eye_point_cockpit;
    Ok((ModelSize::measure(&bundle), eye))
}
