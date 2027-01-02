//! Uniform binding and chunk draw submission for terrain batches.

use glam::{DVec2, DVec3, Mat4};
use sortie_gl::{CubeTarget, Gl, GlError, Texture2d};
use sortie_terrain::lod::{ChunkDraw, NODE_VERTS};
use sortie_terrain::pack::TileKey;

use crate::clouds::GroundShade;
use crate::hd_tiles::{self, Tile};
use crate::materials::{MATERIAL_UNIT, NOISE_UNIT, RELIEF_UNIT, WAYS_UNIT};
use crate::near_ground::{self, NearDraw};
use crate::scene::Scene;
use crate::sea::WAVES_UNIT;

use super::gpu::TerrainGpu;
use super::programs::TerrainProgram;
use super::{HEIGHT_ATTRIBUTE, HEIGHT_STRIDE_BYTES, NEAR_HEIGHT_ATTRIBUTE};

/// Square that the bound maps cover.
#[derive(Debug, Clone, Copy)]
pub(super) struct MapPlace {
    pub(super) origin_m: DVec2,
    pub(super) extent_m: f64,
}

/// What a piece of ground needs of its program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ground {
    /// Airfield pavement and markings, and the light of reheats at night.
    Field,
    /// Everything but those.
    Open,
    /// Neither those nor the sea.
    Dry,
    /// Only the sea.
    Water,
}

/// The tile of a pack over a chunk finer than those of the quadtree.
pub(super) fn tile_of(key: sortie_terrain::near::Key) -> TileKey {
    let down = (-key.level).max(0);
    TileKey {
        level: key.level.max(0) as u8,
        ix: (key.ix >> down) as u32,
        iz: (key.iz >> down) as u32,
    }
}

/// The tile over a node of the quadtree, which has the same squares.
pub(super) fn node_tile(d: &ChunkDraw) -> TileKey {
    TileKey {
        level: d.level as u8,
        ix: d.ix,
        iz: d.iz,
    }
}

pub(super) fn bind_common_uniforms(
    tp: &TerrainProgram,
    terrain: &TerrainGpu,
    scene: &Scene,
    view_proj: Mat4,
    sky_cube: &CubeTarget,
    shade: Option<&GroundShade<'_>>,
    aircraft_shadow: Option<(&Texture2d, crate::sun_shadow::ShadowFrame)>,
) -> Result<(), GlError> {
    let camera_pos_m = scene.camera_pos_m;
    let p = &tp.program;
    p.bind();
    tp.atmo
        .apply_to_land(p, &scene.view, &scene.palette, terrain.distant_plain_linear);
    p.set_mat4(&tp.u_view_proj, &view_proj.to_cols_array());
    p.set_f32(&tp.u_camera_alt_m, camera_pos_m.y as f32);
    match terrain.runway {
        Some(rw) => {
            p.set_vec2(&tp.u_rwy_center, rw.center_xz_m);
            p.set_vec2(&tp.u_rwy_dir, rw.dir_xz);
            p.set_vec2(&tp.u_rwy_size, rw.size_m);
            p.set_vec4(&tp.u_rwy_digits, rw.digits);
            p.set_vec4(&tp.u_base, rw.moved_m);
        }
        None => p.set_vec2(&tp.u_rwy_size, [0.0, 0.0]),
    }

    if let Some(sea) = &terrain.sea {
        sea.bind()?;
        p.set_i32(&tp.u_waves, WAVES_UNIT as i32);
        p.set_f32(&tp.u_sea_time_s, scene.time_s);
    }
    terrain.ground.bind()?;
    p.set_i32(&tp.u_materials, MATERIAL_UNIT as i32);
    p.set_i32(&tp.u_noise, NOISE_UNIT as i32);
    p.set_i32(&tp.u_relief, RELIEF_UNIT as i32);
    p.set_i32(&tp.u_ways, WAYS_UNIT as i32);
    p.set_vec3(&tp.u_ways_rect, terrain.ground.ways_rect);
    if let Some(hd) = &terrain.hd {
        hd.bind()?;
        p.set_i32(&tp.u_hd_colour, hd_tiles::COLOUR_UNIT as i32);
        p.set_i32(&tp.u_hd_slope, hd_tiles::SLOPE_UNIT as i32);
    }
    sky_cube.bind(3)?;
    p.set_i32(&tp.u_macro, 0);
    p.set_i32(&tp.u_surface, 1);
    p.set_i32(&tp.u_sky_cube, 3);
    if let Some(shade) = shade {
        shade.clouds.bind(4)?;
        p.set_i32(&tp.u_clouds, 4);
        p.set_vec4(&tp.u_clouds_rect, shade.rect);
        p.set_vec3(&tp.u_clouds_ray, shade.ray);
        p.set_f32(&tp.u_clouds_depth_m, shade.depth_m);
        if let Some((tex, rect)) = shade.mountains {
            tex.bind(8)?;
            p.set_i32(&tp.u_sun_map, 8);
            p.set_vec4(&tp.u_sun_map_rect, rect);
        }
    }
    if let Some((tex, f)) = aircraft_shadow {
        tex.bind(5)?;
        p.set_i32(&tp.u_ac_shadow, 5);
        p.set_mat4(&tp.u_ac_light, &f.light.to_cols_array());
        let c = f.center_rel_m;
        p.set_vec4(&tp.u_ac_center, [c.x, c.y, c.z, f.radius_m]);
    }
    Ok(())
}

/// Lays a tile of a pack over what is drawn next, for programs with
/// `HD_TILE`.
fn lay_tile(tp: &TerrainProgram, tile: Option<Tile>) {
    if let Some(tile) = tile {
        tp.program.set_vec4(&tp.u_hd_rect, tile.rect);
    }
}

pub(super) fn draw_batch(
    gl: &Gl,
    tp: &TerrainProgram,
    terrain: &TerrainGpu,
    draws: impl Iterator<Item = (ChunkDraw, Option<Tile>)>,
    map: MapPlace,
    camera_pos_m: DVec3,
) -> Result<(), GlError> {
    let p = &tp.program;
    let inv_extent = 1.0 / map.extent_m;
    let node_bytes = NODE_VERTS as usize * HEIGHT_STRIDE_BYTES;
    p.set_f32(
        &tp.u_height_base_rel_m,
        (terrain.tree.height_offset_m() - camera_pos_m.y) as f32,
    );
    p.set_f32(
        &tp.u_height_quantum_m,
        terrain.tree.height_quantum_m() as f32,
    );

    for (draw, tile) in draws {
        let level = draw.level;
        let node_origin = terrain.tree.node_origin(level, draw.ix, draw.iz);
        let cell_m = terrain.tree.cell_size_m(level);
        let info = terrain.tree.node(level, draw.ix, draw.iz);
        let (m_start, m_end) = terrain.ranges.morph_zone_m(level);
        let morph_uniform = if m_end.is_finite() {
            [m_start as f32, m_end as f32]
        } else {
            [1.0e12, 2.0e12]
        };
        let skirt_m = ((cell_m * 0.35) as f32).max(info.max_morph_m + 1.5);

        p.set_vec2(
            &tp.u_node_origin_rel_m,
            [
                (node_origin.x - camera_pos_m.x) as f32,
                (node_origin.y - camera_pos_m.z) as f32,
            ],
        );
        p.set_vec2(
            &tp.u_node_origin_uv,
            [
                ((node_origin.x - map.origin_m.x) * inv_extent) as f32,
                ((node_origin.y - map.origin_m.y) * inv_extent) as f32,
            ],
        );
        p.set_vec2(
            &tp.u_node_origin_world_m,
            [node_origin.x as f32, node_origin.y as f32],
        );
        p.set_f32(&tp.u_cell_m, cell_m as f32);
        p.set_f32(&tp.u_cell_uv, (cell_m * inv_extent) as f32);
        p.set_vec2(&tp.u_morph_m, morph_uniform);
        p.set_f32(&tp.u_skirt_m, skirt_m);

        lay_tile(tp, tile);
        let node_idx = terrain.tree.node_index(level, draw.ix, draw.iz);
        gl.set_vertex_attribute_source(
            &terrain.vao,
            &terrain.heights_vbo,
            &HEIGHT_ATTRIBUTE,
            HEIGHT_STRIDE_BYTES,
            node_idx * node_bytes,
        )?;

        for (first, count) in draw.runs() {
            gl.draw_indexed_triangles(&terrain.vao, first, count)?;
        }
    }
    Ok(())
}

/// Draws the fine chunks around the camera with the maps already bound.
pub(super) fn draw_near<'a>(
    gl: &Gl,
    tp: &TerrainProgram,
    terrain: &TerrainGpu,
    draws: impl Iterator<Item = (&'a NearDraw, Option<Tile>)>,
    map: MapPlace,
    camera_pos_m: DVec3,
) -> Result<(), GlError> {
    let p = &tp.program;
    let inv_extent = 1.0 / map.extent_m;
    p.set_f32(&tp.u_height_quantum_m, 1.0);
    for (draw, tile) in draws {
        let Some(at) = terrain.near.placed(draw.key) else {
            continue;
        };
        lay_tile(tp, tile);
        let rel = at.corner_m - DVec2::new(camera_pos_m.x, camera_pos_m.z);
        let uv = (at.corner_m - map.origin_m) * inv_extent;
        p.set_vec2(&tp.u_node_origin_rel_m, rel.as_vec2().to_array());
        p.set_vec2(&tp.u_node_origin_uv, uv.as_vec2().to_array());
        p.set_vec2(&tp.u_node_origin_world_m, at.corner_m.as_vec2().to_array());
        p.set_f32(&tp.u_cell_m, at.cell_m as f32);
        p.set_f32(&tp.u_cell_uv, (at.cell_m * inv_extent) as f32);
        p.set_vec2(&tp.u_morph_m, at.morph_m);
        p.set_f32(&tp.u_skirt_m, at.skirt_m);
        p.set_f32(&tp.u_height_base_rel_m, (at.base_m - camera_pos_m.y) as f32);
        gl.set_vertex_attribute_source(
            &terrain.vao,
            at.vbo,
            &NEAR_HEIGHT_ATTRIBUTE,
            near_ground::STRIDE,
            0,
        )?;
        for (first, count) in draw.runs() {
            gl.draw_indexed_triangles(&terrain.vao, first, count)?;
        }
    }
    Ok(())
}
