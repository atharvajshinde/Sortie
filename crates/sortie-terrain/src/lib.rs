//! `sortie-terrain`: everything about the ground that is not drawing it.
//!
//! * [`heightfield`]: quantised elevations, height and normal queries that
//!   match the rendered surface (collision).
//! * [`landuse`]: per-texel land cover.
//! * [`bake`]: macro-colour, surface and detail texture bakes.
//! * [`desc`]: `terrain.ron` and loading a terrain directory.
//! * [`lod`]: the chunk quadtree, LOD selection and morphing.
//! * [`relief`]: the shape between the height samples.
//! * [`near`]: finer chunks around the camera.
//! * [`woods`]: single trees, and where water lies.
//! * [`generate`]: the offline procedural generator for the Vale map.
//!
//! No GL, no SDL: the dedicated server and tests use this crate headless.

#![forbid(unsafe_code)]

pub mod bake;
pub mod desc;
pub mod error;
pub mod generate;
pub mod heightfield;
mod image_io;
pub mod landuse;
pub mod lod;
pub mod near;
pub mod noise;
mod par;
pub mod relief;
pub mod sea;
pub mod ways;
pub mod woods;

pub use desc::{
    AirfieldDesc, FreeFlightStart, OuterTerrain, OuterTerrainDesc, SkyPreset, Terrain, TerrainDesc,
};
pub use error::TerrainError;
pub use heightfield::Heightfield;
pub use landuse::{Cover, LandUse, LandUseMap};
