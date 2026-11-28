//! Built-in engine shader sources, embedded at compile time.
//!
//! Sources live in `data/shaders/` and are written in Sortie's
//! dialect-neutral GLSL (no `#version` line; see `sortie_gl::shader`).
//! Engine shaders are embedded so the binary always has a working renderer;
//! content shaders loaded from data packs arrive with the asset system.

/// Attribute-less full-screen triangle.
pub const FULLSCREEN_VERT: &str = include_str!("../../../data/shaders/fullscreen.vert");
/// Analytic sky and distant haze.
pub const SKY_FRAG: &str = include_str!("../../../data/shaders/sky.frag");
/// Screen-space overlay quads.
pub const OVERLAY_VERT: &str = include_str!("../../../data/shaders/overlay.vert");
/// Overlay coverage x colour.
pub const OVERLAY_FRAG: &str = include_str!("../../../data/shaders/overlay.frag");
