//! `sortie-render`: Sortie's renderer.
//!
//! Owns render passes (the analytic sky, lit meshes and the screen-space
//! overlay), the built-in profiler, verification scenes and frame capture. All GPU access goes through
//! `sortie-gl`; this crate contains no `unsafe`.

#![forbid(unsafe_code)]

pub mod camera;
pub mod capture;
pub mod color;
pub mod font;
pub mod lit;
pub mod mesh;
pub mod overlay;
pub mod profiler;
mod renderer;
pub mod scene;
mod shaders;
pub mod sky;

pub use renderer::{RenderError, Renderer};
