//! Tiled geomipmapped terrain renderer (CDLOD with static height streams,
//! distance morphing, skirts, baked macro/surface/detail maps and sky-cube
//! water reflection).

mod culling;
mod draw;
mod gpu;
mod programs;
#[cfg(test)]
mod tests;

use glam::{DVec2, Mat4};
use sortie_gl::{
    AttribKind, BlendMode, CubeTarget, CullMode, DepthMode, Gl, GlError, Texture2d, VertexAttribute,
};
use sortie_terrain::lod::{Aabb, CHUNK_CELLS, ChunkDraw, NodeRegion};
use sortie_terrain::pack::TileKey;

use crate::clouds::GroundShade;
use crate::hd_tiles::Tile;
use crate::near_ground::NearDraw;
use crate::scene::Scene;
use crate::sea::{GroundLook, Reach};
use crate::uploads::UploadLimit;

pub use culling::{Frustum, lod_for_tier};
pub use gpu::TerrainGpu;
pub use programs::PackLook;

use draw::{Ground, MapPlace, bind_common_uniforms, draw_batch, draw_near, node_tile, tile_of};
use programs::ProgramSet;

/// Attribute location of the shared grid coordinates + skirt flag.
const ATTR_GRID: u32 = 0;
/// Attribute location of per-node quantised height + morph target.
const ATTR_HEIGHT: u32 = 1;

const TERRAIN_ATTRIBUTES: &[(u32, &str)] = &[(ATTR_GRID, "a_grid"), (ATTR_HEIGHT, "a_height")];

const HEIGHT_ATTRIBUTE: VertexAttribute = VertexAttribute {
    location: ATTR_HEIGHT,
    components: 2,
    kind: AttribKind::U16,
    offset: 0,
};

/// The same from the fine chunks, in metres over the chunk's base.
const NEAR_HEIGHT_ATTRIBUTE: VertexAttribute = VertexAttribute {
    kind: AttribKind::F32,
    ..HEIGHT_ATTRIBUTE
};

/// Bytes per vertex in the static height stream (`[u16; 2]`).
const HEIGHT_STRIDE_BYTES: usize = 4;

/// Terrain render pass: one set of programs for nodes on a single map, one
/// for coarse nodes that straddle the core/outer texture boundary.
#[derive(Debug)]
pub struct TerrainPass {
    look: GroundLook,
    pack: Option<PackLook>,
    single: ProgramSet,
    /// For the ground of the airfield, with its pavement and lamps.
    field: ProgramSet,
    /// Ground away from any shore and open water, on maps with a sea.
    dry: Option<ProgramSet>,
    water: Option<ProgramSet>,
    /// All of them again for ground under a tile of a pack: open ground,
    /// airfield, dry ground.
    tiled: Option<(ProgramSet, ProgramSet, Option<ProgramSet>)>,
    dual: ProgramSet,
}

impl TerrainPass {
    /// Compiles the terrain program variants for maps of this look.
    /// With `pack` also those that draw the tiles of a pack.
    pub fn new(gl: &Gl, look: GroundLook, pack: Option<PackLook>) -> Result<Self, GlError> {
        let sea = look.has_sea();
        let by_the_sea = |labels, defines: &str| {
            sea.then(|| ProgramSet::new(gl, look, labels, defines))
                .transpose()
        };
        let tiled = if let Some(pack) = pack {
            let tile = pack.defines();
            Some((
                ProgramSet::new(
                    gl,
                    look,
                    [
                        "terrain-tile",
                        "terrain-cloud-shadows-tile",
                        "terrain-rich-tile",
                        "terrain-rich-aircraft-tile",
                    ],
                    &tile,
                )?,
                ProgramSet::new(
                    gl,
                    look,
                    [
                        "terrain-field-tile",
                        "terrain-cloud-shadows-field-tile",
                        "terrain-rich-field-tile",
                        "terrain-rich-aircraft-field-tile",
                    ],
                    &format!("{tile}#define AIRFIELD 1\n"),
                )?,
                by_the_sea(
                    [
                        "terrain-dry-tile",
                        "terrain-cloud-shadows-dry-tile",
                        "terrain-rich-dry-tile",
                        "terrain-rich-aircraft-dry-tile",
                    ],
                    &format!("#undef SEA\n#define DRY 1\n{tile}"),
                )?,
            ))
        } else {
            None
        };
        Ok(Self {
            look,
            pack,
            tiled,
            dry: by_the_sea(
                [
                    "terrain-dry",
                    "terrain-cloud-shadows-dry",
                    "terrain-rich-dry",
                    "terrain-rich-aircraft-dry",
                ],
                "#undef SEA\n#define DRY 1\n",
            )?,
            water: by_the_sea(
                [
                    "terrain-water",
                    "terrain-cloud-shadows-water",
                    "terrain-rich-water",
                    "terrain-rich-aircraft-water",
                ],
                "#define OPEN_SEA 1\n",
            )?,
            single: ProgramSet::new(
                gl,
                look,
                [
                    "terrain",
                    "terrain-cloud-shadows",
                    "terrain-rich",
                    "terrain-rich-aircraft",
                ],
                "",
            )?,
            field: ProgramSet::new(
                gl,
                look,
                [
                    "terrain-field",
                    "terrain-cloud-shadows-field",
                    "terrain-rich-field",
                    "terrain-rich-aircraft-field",
                ],
                "#define AIRFIELD 1\n",
            )?,
            dual: ProgramSet::new(
                gl,
                look,
                [
                    "terrain-dual",
                    "terrain-cloud-shadows-dual",
                    "terrain-rich-dual",
                    "terrain-rich-aircraft-dual",
                ],
                "#define DUAL_MAPS 1\n",
            )?,
        })
    }

    /// The look its programs were compiled for.
    pub fn look(&self) -> GroundLook {
        self.look
    }

    /// The pack whose tiles it can draw.
    pub fn pack_look(&self) -> Option<PackLook> {
        self.pack
    }

    /// Selects the chunks in view and draws them, darkening sunlight with
    /// `shade` and under `aircraft_shadow` (High only, together with cloud
    /// shadows). With `stream` finer ground is ordered and taken within that
    /// limit; without it, as for the small pictures of a jet's cameras, what is
    /// there has to do.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_with_shadows(
        &self,
        gl: &Gl,
        terrain: &mut TerrainGpu,
        scene: &Scene,
        view_proj: Mat4,
        sky_cube: &CubeTarget,
        shade: Option<&GroundShade<'_>>,
        aircraft_shadow: Option<(&Texture2d, crate::sun_shadow::ShadowFrame)>,
        mut stream: Option<&mut UploadLimit>,
    ) -> Result<(), GlError> {
        let aircraft_shadow = aircraft_shadow.filter(|_| shade.is_some());
        let camera_pos_m = scene.camera_pos_m;
        let frustum = Frustum::from_view_proj(view_proj);
        let horizon = &mut terrain.horizon;
        horizon.look_from(camera_pos_m);
        let mut visible =
            |aabb: &Aabb| frustum.intersects_world_aabb(aabb, camera_pos_m) && !horizon.hides(aabb);
        if let Some(limit) = &mut stream {
            terrain.near.prepare(gl, camera_pos_m, limit)?;
        }
        terrain.tree.select(
            camera_pos_m,
            &terrain.ranges,
            &mut visible,
            &mut terrain.draws,
        );
        terrain.near_draws.clear();
        for draw in &mut terrain.draws {
            terrain.near.refine(
                &terrain.tree,
                draw,
                camera_pos_m,
                &mut visible,
                &mut terrain.near_draws,
            );
        }
        for draw in &mut terrain.draws {
            terrain.tree.trim(draw, &mut visible);
        }
        terrain.draws.retain(|d| d.quadrants != 0);
        for draw in &mut terrain.near_draws {
            terrain.near.trim(draw, &mut visible);
        }
        terrain.near_draws.retain(|d| d.quadrants != 0);

        let far_only = terrain.draws.is_empty() && terrain.near_draws.is_empty();
        if far_only && terrain.far.is_none() {
            return Ok(());
        }

        // Partition draws into core-only, outer-only, and straddling (split by
        // quadrant first so Level 6 splits cleanly into core/outer draws and
        // only Levels 7-8 need the dual-map shader).
        terrain.core_draws.clear();
        terrain.outer_draws.clear();
        terrain.straddle_draws.clear();
        if terrain.outer_tex.is_some() {
            for &draw in &terrain.draws {
                match terrain.tree.node_region(draw.level, draw.ix, draw.iz) {
                    NodeRegion::Core => terrain.core_draws.push(draw),
                    NodeRegion::Outer => terrain.outer_draws.push(draw),
                    NodeRegion::Straddles => {
                        let (mut core_m, mut outer_m, mut strad_m) = (0u8, 0u8, 0u8);
                        for q in 0..4 {
                            if draw.quadrants & (1 << q) == 0 {
                                continue;
                            }
                            match terrain
                                .tree
                                .quadrant_region(draw.level, draw.ix, draw.iz, q)
                            {
                                NodeRegion::Core => core_m |= 1 << q,
                                NodeRegion::Outer => outer_m |= 1 << q,
                                NodeRegion::Straddles => strad_m |= 1 << q,
                            }
                        }
                        if core_m != 0 {
                            terrain.core_draws.push(ChunkDraw {
                                quadrants: core_m,
                                ..draw
                            });
                        }
                        if outer_m != 0 {
                            terrain.outer_draws.push(ChunkDraw {
                                quadrants: outer_m,
                                ..draw
                            });
                        }
                        if strad_m != 0 {
                            terrain.straddle_draws.push(ChunkDraw {
                                quadrants: strad_m,
                                ..draw
                            });
                        }
                    }
                }
            }
        } else {
            terrain.core_draws.extend_from_slice(&terrain.draws);
        }

        if let Some((hd, limit)) = terrain.hd.as_mut().zip(stream) {
            loop {
                for d in &terrain.near_draws {
                    hd.want(tile_of(d.key));
                }
                for d in &terrain.draws {
                    hd.want(node_tile(d));
                }
                if !(hd.prepare(limit)? && limit.is_patient()) {
                    break;
                }
            }
        }

        // Nearest first, so that a ridge spares the ground behind it the shading.
        let eye = DVec2::new(camera_pos_m.x, camera_pos_m.z);
        let away_m2 = |corner: DVec2, side_m: f64| {
            let gap = (corner - eye).max(eye - corner - DVec2::splat(side_m));
            gap.max(DVec2::ZERO).length_squared() as u64
        };
        let (near, tree) = (&terrain.near, &terrain.tree);
        terrain.near_draws.sort_by_cached_key(|d| {
            let place = near.placed(d.key);
            place.map(|at| away_m2(at.corner_m, at.cell_m * f64::from(CHUNK_CELLS)))
        });
        for draws in [&mut terrain.core_draws, &mut terrain.outer_draws] {
            draws.sort_by_cached_key(|d| {
                let side_m = tree.cell_size_m(d.level) * f64::from(CHUNK_CELLS);
                away_m2(tree.node_origin(d.level, d.ix, d.iz), side_m)
            });
        }

        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);
        gl.set_cull(CullMode::Back);

        let hidden = match &terrain.far {
            Some(far) => far.hidden(|aabb| terrain.horizon.hides(aabb)),
            None => Vec::new(),
        };
        let terrain: &TerrainGpu = terrain;
        // Which program and which tile each piece of ground needs.
        let near_lamps = &scene.palette.light.near;
        let lit = |corner: DVec2, side_m: f64| {
            let mid =
                corner + DVec2::splat(0.5 * side_m) - DVec2::new(camera_pos_m.x, camera_pos_m.z);
            let radius = side_m * std::f64::consts::FRAC_1_SQRT_2;
            near_lamps.reach_ground(mid.x as f32, mid.y as f32, radius as f32)
        };
        let kind = |corner: DVec2, side_m: f64, key: TileKey| {
            let hd = terrain.hd.as_ref().filter(|_| self.tiled.is_some());
            let tile = hd.and_then(|hd| hd.over(key));
            let ground = if terrain.on_airfield(corner, side_m, camera_pos_m) || lit(corner, side_m)
            {
                Ground::Field
            } else {
                match terrain.reach(corner, side_m) {
                    Reach::Land if self.dry.is_some() => Ground::Dry,
                    Reach::Water if self.water.is_some() => Ground::Water,
                    _ => Ground::Open,
                }
            };
            // Nothing in a pack changes the sea.
            let tile = tile.filter(|_| ground != Ground::Water);
            (ground, tile)
        };
        let near_ones: Vec<(&NearDraw, bool, Ground, Option<Tile>)> = terrain
            .near_draws
            .iter()
            .filter_map(|d| {
                let at = terrain.near.placed(d.key)?;
                let side = at.cell_m * f64::from(CHUNK_CELLS);
                let (field, tile) = kind(at.corner_m, side, tile_of(d.key));
                Some((d, terrain.near.in_core(d.key), field, tile))
            })
            .collect();
        let sorted = |draws: &[ChunkDraw]| -> Vec<(ChunkDraw, Ground, Option<Tile>)> {
            draws
                .iter()
                .map(|d| {
                    let corner = terrain.tree.node_origin(d.level, d.ix, d.iz);
                    let side = terrain.tree.cell_size_m(d.level) * f64::from(CHUNK_CELLS);
                    let (field, tile) = kind(corner, side, node_tile(d));
                    (*d, field, tile)
                })
                .collect()
        };
        let (core_ones, outer_ones) = (sorted(&terrain.core_draws), sorted(&terrain.outer_draws));
        let [tile_open, tile_field, tile_dry] = match &self.tiled {
            Some((open, field, dry)) => [Some(open), Some(field), dry.as_ref()],
            None => [None; 3],
        };
        let sets = [
            (tile_field, Ground::Field, true),
            (tile_open, Ground::Open, true),
            (tile_dry, Ground::Dry, true),
            (Some(&self.field), Ground::Field, false),
            (Some(&self.single), Ground::Open, false),
            (self.dry.as_ref(), Ground::Dry, false),
            (self.water.as_ref(), Ground::Water, false),
        ];
        for (set, ground, tiled) in sets {
            let Some(set) = set else { continue };
            let fits = move |g: Ground, t: &Option<Tile>| g == ground && t.is_some() == tiled;
            let near = |core: bool| {
                near_ones
                    .iter()
                    .filter(move |(_, c, f, t)| *c == core && fits(*f, t))
                    .map(|(d, _, _, t)| (*d, *t))
            };
            let core_on = || {
                core_ones
                    .iter()
                    .filter(|(_, f, t)| fits(*f, t))
                    .map(|(d, _, t)| (*d, *t))
            };
            let outer_on = || {
                outer_ones
                    .iter()
                    .filter(|(_, f, t)| fits(*f, t))
                    .map(|(d, _, t)| (*d, *t))
            };
            let core = near(true).next().is_some() || core_on().next().is_some();
            let outer = near(false).next().is_some() || outer_on().next().is_some();
            if !core && !outer {
                continue;
            }
            let tp = set.pick(terrain.tier, shade.is_some(), aircraft_shadow.is_some());
            bind_common_uniforms(
                tp,
                terrain,
                scene,
                view_proj,
                sky_cube,
                shade,
                aircraft_shadow,
            )?;
            if core {
                let maps = MapPlace {
                    origin_m: terrain.origin_m,
                    extent_m: terrain.extent_m,
                };
                terrain.macro_tex.bind(0)?;
                terrain.surface_tex.bind(1)?;
                tp.program
                    .set_f32(&tp.u_surface_texels, terrain.surface_tex.width() as f32);
                draw_near(gl, tp, terrain, near(true), maps, camera_pos_m)?;
                draw_batch(gl, tp, terrain, core_on(), maps, camera_pos_m)?;
            }
            if outer && let Some(o) = &terrain.outer_tex {
                let maps = MapPlace {
                    origin_m: o.origin_m,
                    extent_m: o.extent_m,
                };
                o.macro_tex.bind(0)?;
                o.surface_tex.bind(1)?;
                tp.program
                    .set_f32(&tp.u_surface_texels, o.surface_tex.width() as f32);
                draw_near(gl, tp, terrain, near(false), maps, camera_pos_m)?;
                draw_batch(gl, tp, terrain, outer_on(), maps, camera_pos_m)?;
            }
        }

        if !terrain.straddle_draws.is_empty()
            && let Some(outer) = &terrain.outer_tex
        {
            let tp_dual = self
                .dual
                .pick(terrain.tier, shade.is_some(), aircraft_shadow.is_some());
            bind_common_uniforms(
                tp_dual,
                terrain,
                scene,
                view_proj,
                sky_cube,
                shade,
                aircraft_shadow,
            )?;
            outer.macro_tex.bind(0)?;
            outer.surface_tex.bind(1)?;
            terrain.macro_tex.bind(6)?;
            terrain.surface_tex.bind(7)?;
            tp_dual
                .program
                .set_f32(&tp_dual.u_surface_texels, outer.surface_tex.width() as f32);
            tp_dual.program.set_i32(&tp_dual.u_core_macro, 6);
            tp_dual.program.set_i32(&tp_dual.u_core_surface, 7);
            tp_dual.program.set_f32(
                &tp_dual.u_core_surface_texels,
                terrain.surface_tex.width() as f32,
            );
            tp_dual.program.set_vec4(
                &tp_dual.u_core_uv_rect,
                [
                    terrain.origin_m.x as f32,
                    terrain.origin_m.y as f32,
                    (1.0 / terrain.extent_m) as f32,
                    0.0,
                ],
            );
            draw_batch(
                gl,
                tp_dual,
                terrain,
                terrain.straddle_draws.iter().map(|d| (*d, None)),
                MapPlace {
                    origin_m: outer.origin_m,
                    extent_m: outer.extent_m,
                },
                camera_pos_m,
            )?;
        }

        if let Some(far) = &terrain.far {
            far.draw(
                gl,
                scene,
                view_proj,
                terrain.ground.noise(),
                terrain.distant_plain_linear,
                &hidden,
            )?;
        }
        Ok(())
    }
}
