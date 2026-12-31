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
/// The same with the sea instead of the plain; needs `SEA` defined in
/// front of it.
pub const SKY_SEA_FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/sea.frag"),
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
/// Terrain: materials, satellite tint, surface normal/AO, water and haze.
pub const TERRAIN_FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/near_lamps.frag"),
    include_str!("../../../data/shaders/base_lights.frag"),
    include_str!("../../../data/shaders/noise.frag"),
    include_str!("../../../data/shaders/ground.frag"),
    include_str!("../../../data/shaders/terrain.frag"),
);
/// The same with the open sea; needs `SEA` defined in front of it.
pub const TERRAIN_SEA_FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/sea.frag"),
    include_str!("../../../data/shaders/near_lamps.frag"),
    include_str!("../../../data/shaders/base_lights.frag"),
    include_str!("../../../data/shaders/noise.frag"),
    include_str!("../../../data/shaders/ground.frag"),
    include_str!("../../../data/shaders/terrain.frag"),
);
/// A ship.
pub const SHIP_VERT: &str = include_str!("../../../data/shaders/ship.vert");
/// Its paint, glass and soot.
pub const SHIP_FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/ship_solids.frag"),
    include_str!("../../../data/shaders/ship.frag"),
);
/// Strips of water behind ships.
pub const SHIP_WAKE_VERT: &str = include_str!("../../../data/shaders/ship_wake.vert");
/// Foam and waves on them.
pub const SHIP_WAKE_FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/ship_wake.frag"),
);
/// The water round a near ship.
pub const SHIP_WATER_VERT: &str = include_str!("../../../data/shaders/ship_water.vert");
/// The ship's mirror image and shadow on it.
pub const SHIP_WATER_FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/ship_solids.frag"),
    include_str!("../../../data/shaders/ship_water.frag"),
);
/// Screen-space overlay quads.
pub const OVERLAY_VERT: &str = include_str!("../../../data/shaders/overlay.vert");
/// Overlay coverage x colour.
pub const OVERLAY_FRAG: &str = include_str!("../../../data/shaders/overlay.frag");
/// Pictures on menu cards.
pub const PICTURE_VERT: &str = include_str!("../../../data/shaders/picture.vert");
/// Copies the picture.
pub const PICTURE_FRAG: &str = include_str!("../../../data/shaders/picture.frag");
/// Textured aircraft / 3D cockpit (Medium/High lite-PBR path).
pub const AIRCRAFT_VERT: &str = include_str!("../../../data/shaders/aircraft.vert");
/// Textured aircraft / 3D cockpit lite-PBR + sky-cube reflection + aerial haze.
pub const AIRCRAFT_FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/near_lamps.frag"),
    include_str!("../../../data/shaders/aircraft.frag"),
);
/// Textured aircraft / 3D cockpit (Potato per-vertex lit path).
pub const AIRCRAFT_POTATO_VERT: &str = concat!(
    include_str!("../../../data/shaders/near_lamps.frag"),
    include_str!("../../../data/shaders/aircraft_potato.vert"),
);
/// Textured aircraft / 3D cockpit Potato fragment shader.
pub const AIRCRAFT_POTATO_FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/aircraft_potato.frag"),
);
/// Additive afterburner plume cone.
pub const AFTERBURNER_VERT: &str = include_str!("../../../data/shaders/afterburner.vert");
/// Incandescent afterburner plasma with Mach shock diamonds.
pub const AFTERBURNER_FRAG: &str = include_str!("../../../data/shaders/afterburner.frag");
/// Potato-tier soft blob shadow decal.
pub const BLOB_SHADOW_VERT: &str = include_str!("../../../data/shaders/blob_shadow.vert");
/// Soft radial darkening mask for Potato blob shadows.
pub const BLOB_SHADOW_FRAG: &str = include_str!("../../../data/shaders/blob_shadow.frag");
/// People of the airbase, posed on the processor.
pub const PEOPLE_VERT: &str = include_str!("../../../data/shaders/people.vert");
/// Their skin, cloth and equipment.
pub const PEOPLE_FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/near_lamps.frag"),
    include_str!("../../../data/shaders/people.frag"),
);
/// Outlines of people seen from what throws their shadows.
pub const PEOPLE_CAST_VERT: &str = include_str!("../../../data/shaders/people_cast.vert");
/// Fills those outlines.
pub const PEOPLE_CAST_FRAG: &str = include_str!("../../../data/shaders/ac_shadow.frag");
/// The shadows on the ground.
pub const PEOPLE_SHADOW_VERT: &str = include_str!("../../../data/shaders/people_shadow.vert");
/// Their darkness, softer away from the feet.
pub const PEOPLE_SHADOW_FRAG: &str = include_str!("../../../data/shaders/people_shadow.frag");
/// Contact shadows of people.
pub const PEOPLE_SHADE_VERT: &str = include_str!("../../../data/shaders/people_shade.vert");
/// Soft edge of those shadows.
pub const PEOPLE_SHADE_FRAG: &str = include_str!("../../../data/shaders/people_shade.frag");
/// The ground under an ejected pilot.
pub const FIGURE_SHADOW_VERT: &str = include_str!("../../../data/shaders/figure_shadow.vert");
/// Their shadow on it.
pub const FIGURE_SHADOW_FRAG: &str = include_str!("../../../data/shaders/figure_shadow.frag");
/// Parachutes and their lines, in place already.
pub const CHUTE_VERT: &str = include_str!("../../../data/shaders/chute.vert");
/// Light through nylon, seams, soft-edged lines and shade.
pub const CHUTE_FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/chute.frag"),
);
/// 3D cockpit (Medium/High): normal map, sun shadow, displays and glass.
pub const COCKPIT_FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/near_lamps.frag"),
    include_str!("../../../data/shaders/cockpit.frag"),
);
/// Pane of the head-up display.
pub const HUD_GLASS_VERT: &str = include_str!("../../../data/shaders/hud_glass.vert");
/// Pane of the head-up display.
pub const HUD_GLASS_FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/hud_glass.frag"),
);
/// Cockpit depth pass from the sun.
pub const COCKPIT_SHADOW_VERT: &str = include_str!("../../../data/shaders/cockpit_shadow.vert");
/// Cockpit depth pass from the sun.
pub const COCKPIT_SHADOW_FRAG: &str = include_str!("../../../data/shaders/cockpit_shadow.frag");
/// What G does to the pilot's sight, over the finished picture.
pub const VISION_FRAG: &str = include_str!("../../../data/shaders/vision.frag");
/// The canopy in the final pass, and the pass's vertex shader for it.
pub const CANOPY_FRAG: &str = include_str!("../../../data/shaders/canopy.frag");
/// Full-screen triangle that also finds how much of the sun shows.
pub const CANOPY_POST_VERT: &str = include_str!("../../../data/shaders/canopy_post.vert");
/// The sun's veil on Potato.
pub const DAZZLE_FRAG: &str = include_str!("../../../data/shaders/dazzle.frag");
/// Lens, glare, grade and grain of cinema mode, in front of the final pass.
pub const CINEMA_FRAG: &str = include_str!("../../../data/shaders/cinema.frag");
/// The glow of cinema mode; needs `BRIGHT` or `SPREAD` defined in front of it.
pub const BLOOM_FRAG: &str = include_str!("../../../data/shaders/bloom.frag");
/// Matrix palette prepended to the vertex shaders of hinged aircraft.
pub const BONES_VERT: &str = include_str!("../../../data/shaders/bones.vert");
/// Skin prepended to the cockpit's vertex shaders for the pilot's body.
pub const PILOT_VERT: &str = include_str!("../../../data/shaders/pilot.vert");
/// Loose screw heads, prepended to the cockpit's own vertex shaders.
pub const LOOSE_VERT: &str = include_str!("../../../data/shaders/loose.vert");
/// Blended canopy glass of hinged external aircraft.
pub const AIRCRAFT_GLASS_FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/near_lamps.frag"),
    include_str!("../../../data/shaders/aircraft_glass.frag"),
);
