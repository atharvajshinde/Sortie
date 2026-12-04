//! Built-in engine shader sources, embedded at compile time.
//!
//! Sources live in `data/shaders/` and are written in Sortie's
//! dialect-neutral GLSL (no `#version` line; see `sortie_gl::shader`).
//! Engine shaders are embedded so the binary always has a working renderer;
//! content shaders loaded from data packs arrive with the asset system.
//!
//! Fragment shaders that output scene colour are prefixed with
//! `common.frag` (highlight roll-off, sRGB encode, dither) at compile time.

/// Attribute-less full-screen triangle.
pub const FULLSCREEN_VERT: &str = include_str!("../../../data/shaders/fullscreen.vert");
/// Analytic sky and distant haze.
pub const SKY_FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/sky.frag"),
);
/// Lit opaque mesh, camera-relative.
pub const LIT_VERT: &str = include_str!("../../../data/shaders/lit.vert");
/// Key + hemisphere ambient + specular + aerial perspective.
pub const LIT_FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/lit.frag"),
);
/// Screen-space overlay quads.
pub const OVERLAY_VERT: &str = include_str!("../../../data/shaders/overlay.vert");
/// Overlay coverage x colour.
pub const OVERLAY_FRAG: &str = include_str!("../../../data/shaders/overlay.frag");
