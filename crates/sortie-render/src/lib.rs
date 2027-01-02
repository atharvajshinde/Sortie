//! `sortie-render`: Sortie's renderer.
//!
//! Owns render passes (terrain, analytic sky + environment cube, lit meshes
//! and the screen-space overlay), the built-in profiler, verification scenes
//! and frame capture. All GPU access goes through `sortie-gl`; this crate
//! contains no `unsafe`.

#![forbid(unsafe_code)]

pub mod air;
pub mod airbase;
pub mod aircraft;
pub mod atmosphere;
pub mod avionics;
pub mod camera;
mod canopy;
pub mod capture;
pub mod cinema;
pub mod cloud_deck;
pub mod cloud_light;
mod cloud_quads;
pub mod cloud_volume;
pub mod clouds;
pub mod cockpit;
pub mod cockpit_dials;
pub mod cockpit_displays;
mod cockpit_glass;
mod cockpit_switches;
pub mod color;
pub mod effects;
mod far_land;
mod fasteners;
pub mod flex;
pub mod font;
mod hd_tiles;
pub mod high_clouds;
pub mod hud;
pub mod hud_glass;
pub mod jet_lights;
pub mod jumper;
pub mod lamp;
mod light_shafts;
pub mod lightning;
pub mod lit;
pub mod livery;
pub mod logo;
pub mod materials;
pub mod mesh;
pub mod motion;
mod near_ground;
pub mod near_lamps;
pub mod night;
pub mod overlay;
pub mod people;
mod pictures;
pub mod pilot_body;
pub mod post;
pub mod profiler;
mod rain;
pub mod ramp;
pub mod range;
mod renderer;
pub mod rig;
pub mod scene;
pub mod scenery;
pub mod sea;
pub mod sections;
pub mod sensor;
mod shaders;
pub mod ships;
pub mod sky;
pub mod sky_model;
#[cfg(test)]
mod solids_test;
pub mod stores;
pub mod stroke_font;
pub mod sun_map;
pub mod sun_shadow;
pub mod terrain;
pub mod texcomp;
pub mod title_card;
pub mod torn;
pub mod ui;
pub mod ui_overlay;
pub mod uploads;
pub mod vapor;
pub mod vision;
mod weld;
mod worker;

pub use atmosphere::QualityTier;
pub use renderer::{RenderError, Renderer};
