//! Built-in engine shader sources, embedded at compile time.
//!
//! Sources live in `data/shaders/` and are written in Sortie's
//! dialect-neutral GLSL (no `#version` line; see `sortie_gl::shader`).
//! Engine shaders are embedded so the binary always has a working renderer;
//! content shaders loaded from data packs arrive with the asset system.
//!
//! Fragment shaders that output scene colour are prefixed with
//! `common.frag` (highlight roll-off, sRGB encode, dither) and
//! `atmosphere.frag` (shared sky, aerial perspective and key/ambient light)
//! at compile time.

/// Attribute-less full-screen triangle at the far depth plane.
pub const FULLSCREEN_VERT: &str = include_str!("../../../data/shaders/fullscreen.vert");
/// Analytic sky and distant plain.
pub const SKY_FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/sky.frag"),
);
/// Lit opaque mesh, camera-relative.
pub const LIT_VERT: &str = include_str!("../../../data/shaders/lit.vert");
/// Key + hemisphere ambient + specular + aerial perspective.
pub const LIT_FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/lit.frag"),
);
/// Terrain geomipmap chunk, camera-relative with vertex morphing and skirts.
pub const TERRAIN_VERT: &str = include_str!("../../../data/shaders/terrain.vert");
/// Terrain macro albedo, baked surface normal/AO, tiling detail, water and haze.
pub const TERRAIN_FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/terrain.frag"),
);
/// Screen-space overlay quads.
pub const OVERLAY_VERT: &str = include_str!("../../../data/shaders/overlay.vert");
/// Overlay coverage x colour.
pub const OVERLAY_FRAG: &str = include_str!("../../../data/shaders/overlay.frag");
