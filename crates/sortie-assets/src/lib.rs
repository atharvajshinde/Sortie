//! `sortie-assets`: runtime glTF 2.0 `.glb` loader for Sortie aircraft and
//! 3D cockpit bundles (`PLAN.md §6.1–6.3`, `docs/decisions.md` D-052).
//!
//! Decodes embedded PNG textures via `png` 0.18, preserves the §6.2 node
//! hierarchy and animated pivots, extracts attachment empties, and extracts
//! cockpit display quad metadata without any `unsafe` code.

#![forbid(unsafe_code)]

pub mod cockpit_controls;
mod control_sites;
pub mod displays;
pub mod error;
pub mod image_decode;
pub mod liveries;
pub mod loader;
pub mod people;
pub mod ships;
pub mod types;

pub use cockpit_controls::{CockpitControls, Control, ControlKind};
pub use control_sites::ControlSite;
pub use error::AssetError;
pub use liveries::{Liveries, Livery};
pub use loader::{
    load_cockpit, load_external_bundle, load_glb, load_glb_bytes, load_glb_without_images,
    load_pilot,
};
pub use people::{PeopleModel, Person, PersonMesh, SkinnedVertex};
pub use ships::{SHIP_LEVELS, ShipMesh, load_ships};
pub use types::{
    AircraftAssetTier, AircraftEmpties, AircraftExternalBundle, AlphaMode, DecodedImage,
    DisplayQuad, MaterialData, MeshVertex, ModelAsset, ModelNode, PrimitiveData,
};

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn f16c_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft/f16c")
    }

    #[test]
    fn loads_f16c_external_high_and_potato_bundles() {
        let dir = f16c_dir();
        for tier in [AircraftAssetTier::High, AircraftAssetTier::Potato] {
            let bundle = load_external_bundle(&dir, "f16c", tier).expect("bundle loads");
            assert_eq!(bundle.id, "f16c");
            assert_eq!(bundle.tier, tier);
            assert!(bundle.lods[0].total_triangles > 20_000);
            assert!(bundle.lods[1].total_triangles < bundle.lods[0].total_triangles);
            assert!(bundle.lods[2].total_triangles < bundle.lods[1].total_triangles);
            assert!(bundle.lods[3].total_triangles < 1_000);

            // Images are decoded once on lod0 only and shared across lod1..lod3.
            let expected_images = match tier {
                AircraftAssetTier::High => 3,
                AircraftAssetTier::Potato => 1,
            };
            assert_eq!(bundle.lods[0].images.len(), expected_images);
            for lod in &bundle.lods[1..] {
                assert!(lod.images.is_empty());
            }

            let e = &bundle.lods[0].empties;
            assert!(!e.nozzle_centers.is_empty());
            assert!(!e.afterburner_plumes.is_empty());
            assert!(e.contrail_l.is_some() && e.contrail_r.is_some());
            assert_eq!(e.hardpoints.len(), 9);
            assert_eq!(e.wheel_contacts.len(), 3);
            assert!(e.eye_point_cockpit.z > 2.0);
            assert!(bundle.lods[0].find_node("flaperon_L").is_some());
            assert!(bundle.lods[0].find_node("flaperon_R").is_some());
            assert!(bundle.lods[0].find_node("stabilator_L").is_some());
            assert!(bundle.lods[0].find_node("stabilator_R").is_some());
            assert!(bundle.lods[0].find_node("rudder").is_some());
        }
    }

    #[test]
    fn loads_f16c_cockpit_with_display_quads() {
        let dir = f16c_dir();
        for tier in [AircraftAssetTier::High, AircraftAssetTier::Potato] {
            let cp = load_cockpit(&dir, "f16c", tier).expect("cockpit loads");
            let limit = match tier {
                AircraftAssetTier::High => 120_000,
                AircraftAssetTier::Potato => 34_000,
            };
            assert!((15_000..=limit).contains(&cp.total_triangles));
            assert!(cp.find_node("stick").is_some());
            assert!(cp.find_node("throttle").is_some());
            assert!(cp.find_node("pedals").is_some());
            assert!(cp.find_node("canopy").is_some());
            assert!(cp.empties.eye_point_cockpit.y > 0.5);
            let names: Vec<&str> = cp.display_quads.iter().map(|q| q.name.as_str()).collect();
            for req in ["hud_combiner", "mfd_L", "mfd_R", "rwr", "ded"] {
                assert!(
                    names.contains(&req),
                    "missing display quad {req}: {names:?}"
                );
            }
        }
    }

    #[test]
    fn rejects_invalid_glb_bytes() {
        let err = load_glb_bytes(b"not a glb", "bad.glb", true).expect_err("must fail");
        assert!(matches!(err, AssetError::Gltf { .. }));
    }

    #[test]
    fn loads_the_other_jets_potato_bundles() {
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft");
        // Two of them have a live screen between the knees too.
        for (id, screens) in [
            ("f15c", 5),
            ("fa18c", 6),
            ("f22a", 6),
            ("f35a", 5),
            ("xf15", 5),
        ] {
            let bundle = load_external_bundle(&base.join(id), id, AircraftAssetTier::Potato)
                .expect("bundle loads");
            assert!(bundle.lods[0].total_triangles > 5_000);
            assert!(bundle.lods[3].total_triangles < 1_000);
            let cp =
                load_cockpit(&base.join(id), id, AircraftAssetTier::Potato).expect("cockpit loads");
            assert_eq!(cp.display_quads.len(), screens);
        }
    }
}
