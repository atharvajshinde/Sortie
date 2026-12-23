//! The jets one can fly, and loading them.

use std::path::Path;
use std::sync::Arc;

use glam::DVec3;
use sortie_assets::{
    AircraftAssetTier, CockpitControls, Control, cockpit_controls, load_cockpit,
    load_external_bundle, load_glb, load_pilot,
};
use sortie_render::stores::StorePart;
use sortie_render::{QualityTier, Renderer};
use sortie_sim::stores::StoresSpec;

use crate::AppError;
use crate::cockpit::Fittings;
use crate::hangar::ModelSize;

/// Folder names under `data/aircraft`, in the order the Hangar shows them.
pub use sortie_net::fleet::JETS;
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

/// Which models and pictures a quality tier takes.
pub fn aircraft_asset_tier(tier: QualityTier) -> AircraftAssetTier {
    match tier {
        QualityTier::Potato => AircraftAssetTier::Potato,
        QualityTier::Medium | QualityTier::High => AircraftAssetTier::High,
    }
}

/// Loads more kinds of jet to be seen from outside, beside the player's.
/// Kinds that are there already are not loaded again.
pub fn load_company(
    data_dir: &Path,
    wanted: &[&str],
    renderer: &mut Renderer,
) -> Result<(), AppError> {
    if renderer.aircraft_ids().skip(1).eq(wanted.iter().copied()) {
        return Ok(());
    }
    renderer.drop_added_aircraft();
    let assets = aircraft_asset_tier(renderer.tier());
    for id in wanted {
        let dir = data_dir.join("aircraft").join(id);
        renderer.add_aircraft(&load_external_bundle(&dir, id, assets)?)?;
        load_stores(data_dir, &dir, renderer, assets)?;
    }
    Ok(())
}

/// Hangs the stores under the jet loaded last.
fn load_stores(
    data_dir: &Path,
    dir: &Path,
    renderer: &mut Renderer,
    assets: AircraftAssetTier,
) -> Result<(), AppError> {
    let stores = StoresSpec::load(&dir.join("stores.ron"))?;
    let file = match assets {
        AircraftAssetTier::High => "stores/stores_high.glb",
        AircraftAssetTier::Potato => "stores/stores_potato.glb",
    };
    renderer.load_stores(&load_glb(&data_dir.join(file))?, &store_parts(&stores))?;
    Ok(())
}

/// What the game needs to know of a jet that is on the GPU.
#[derive(Debug, Clone)]
pub struct LoadedJet {
    /// Its dimensions.
    pub size: ModelSize,
    /// The pilot's eye in the jet.
    pub eye: glam::Vec3,
    /// Its switches; none without a cockpit.
    pub fittings: Arc<Fittings>,
}

/// Loads a jet onto the GPU.
pub fn load_jet(
    data_dir: &Path,
    id: &str,
    renderer: &mut Renderer,
    tier: QualityTier,
    with_cockpit: bool,
) -> Result<LoadedJet, AppError> {
    let dir = data_dir.join("aircraft").join(id);
    let assets = aircraft_asset_tier(tier);
    let bundle = load_external_bundle(&dir, id, assets)?;
    let cockpit = if with_cockpit {
        Some(load_cockpit(&dir, id, assets)?)
    } else {
        None
    };
    renderer.load_aircraft(&bundle, cockpit.as_ref(), tier)?;
    let fittings = match &cockpit {
        Some(model) => {
            let controls = load_controls(&dir)?;
            renderer.load_switches(model, &controls)?;
            Fittings::new(controls, model)
        }
        None => Fittings::default(),
    };
    if with_cockpit && let Some(body) = load_pilot(&dir, id, assets)? {
        renderer.load_pilot(&body)?;
    }
    load_stores(data_dir, &dir, renderer, assets)?;
    Ok(LoadedJet {
        size: ModelSize::measure(&bundle),
        eye: bundle.lods[0].empties.eye_point_cockpit,
        fittings: Arc::new(fittings),
    })
}

/// The switches of a cockpit; none if its model has only a fixed panel.
fn load_controls(aircraft_dir: &Path) -> Result<Vec<Control>, AppError> {
    if !aircraft_dir.join(cockpit_controls::FILE).is_file() {
        return Ok(Vec::new());
    }
    let list = CockpitControls::load(aircraft_dir)?;
    Ok(list.iter().cloned().collect())
}
