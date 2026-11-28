//! `sortie-render`: Sortie's renderer.
//!
//! Owns render passes (currently the analytic sky and the screen-space
//! overlay) and the built-in profiler. All GPU access goes through
//! `sortie-gl`; this crate contains no `unsafe`.

#![forbid(unsafe_code)]

pub mod camera;
pub mod color;
pub mod font;
pub mod overlay;
pub mod profiler;
mod renderer;
mod shaders;
pub mod sky;

pub use renderer::{RenderError, Renderer};
