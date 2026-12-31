//! Trees where the land-use map says forest.
//!
//! The ground is divided into fixed tiles. Each has a buffer of 16 bytes a
//! tree, planted on a worker thread before it comes into range. A tree is one
//! alpha-tested card that faces the camera far away, two crossed ones nearer
//! and three within [`NEAR_M`], which the vertex shader builds. Trees of a
//! tile lie in its buffer in random order, so that a far tile draws only the
//! first part of them. Tiles out of view are not drawn; beyond the tier's
//! range the forest is the terrain's own colour.

use std::cell::Cell;
use std::sync::Arc;

use glam::{DVec2, DVec3, Mat4};
use sortie_gl::{
    AttribKind, BlendMode, Buffer, BufferKind, BufferUsage, CullMode, DepthMode, Filter, Gl,
    GlError, Program, ProgramDesc, Texture2d, TextureDesc, TextureFormat, Uniform, VertexArray,
    VertexAttribute, Wrap,
};
use sortie_terrain::SkyPreset;
use sortie_terrain::lod::Aabb;
use sortie_terrain::woods::{BLOCK_M, PER_BLOCK, TALLEST_M, Tree, block_grows, tree_at};

use super::plants::{TREES, tree_atlas, tree_cell};
use super::{PlantShade, Rng, TreeGround};
use crate::atmosphere::{AtmosphereUniforms, QualityTier};
use crate::clouds::GroundShade;
use crate::near_ground::JUMP_M;
use crate::renderer::NOWHERE;
use crate::scene::Scene;
use crate::terrain::Frustum;
use crate::uploads::UploadLimit;
use crate::worker::Pool;

const TREES_FRAG: &str = concat!(
    "#define TREES 1\n",
    include_str!("../../../../data/shaders/common.frag"),
    include_str!("../../../../data/shaders/atmosphere.frag"),
    include_str!("../../../../data/shaders/near_lamps.frag"),
    include_str!("../../../../data/shaders/base_lights.frag"),
    include_str!("../../../../data/shaders/scenery.frag"),
);
const TREES_VERT: &str = concat!(
    include_str!("../../../../data/shaders/plant_shade.vert"),
    include_str!("../../../../data/shaders/trees.vert"),
);

/// Trees closer than this get a third card (Medium and High).
const NEAR_M: f64 = 260.0;
/// Trees farther than this are one card.
const MIDDLE_M: f64 = 900.0;
/// All trees show up to this share of the range; their number then falls to
/// [`FAR_SHARE`] at its end.
const FULL_TO: f64 = 0.35;
const FAR_SHARE: f64 = 0.45;
/// Blocks along the side of a tile.
const TILE_BLOCKS: i64 = 2;
const TILE_M: f64 = BLOCK_M * TILE_BLOCKS as f64;
/// Tiles are planted this far before they come into range.
const AHEAD_M: f64 = 200.0;
/// Most tiles handed to the driver in one frame.
const TILES_PER_FRAME: usize = 6;
/// Most tiles on their way from the workers.
const MOST_WAITING: usize = 12;
/// Camera travel after which the nearest trees are counted again.
const RECOUNT_M: f64 = 40.0;
/// Texels across one silhouette of the tree atlas, by tier.
fn atlas_side(tier: QualityTier) -> usize {
    match tier {
        QualityTier::Potato => 64,
        QualityTier::Medium => 96,
        QualityTier::High => 160,
    }
}

const ATTR_PLACE: u32 = 0;
const ATTR_BASE_Y: u32 = 1;
const ATTR_FACING: u32 = 2;
const ATTR_HEIGHT: u32 = 3;
const ATTR_LOOK: u32 = 4;
/// Bytes per tree: place in the tile (2 x u16), foot (f32), direction of the
/// first card (2 x i16), height (u16), tint and silhouette (2 x u8).
const STRIDE: usize = 16;
/// Steps of the height, per metre; as in `trees.vert`.
const HEIGHT_STEPS: f32 = 1024.0;

/// Tree range and cap for a tier.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct TreeBudget {
    /// Farthest tree from the camera, level, in metres.
    pub(super) range_m: f64,
    /// Most trees around the camera (nearest kept).
    pub(super) max_trees: usize,
    /// Whether near trees get a third card.
    pub(super) near_cards: bool,
}

impl TreeBudget {
    /// Budget for `tier`: Potato keeps trees to about 10k triangles.
    pub(super) fn for_tier(tier: QualityTier) -> Self {
        match tier {
            QualityTier::Potato => Self {
                range_m: 1900.0,
                max_trees: 3000,
                near_cards: false,
            },
            QualityTier::Medium => Self {
                range_m: 3500.0,
                max_trees: 24_000,
                near_cards: true,
            },
            QualityTier::High => Self {
                range_m: 6000.0,
                max_trees: 80_000,
                near_cards: true,
            },
        }
    }
}

/// Plants block `(bx, bz)`: the same trees that stop a jet.
fn plant(ground: &TreeGround, bx: i64, bz: i64, out: &mut Vec<Tree>) {
    if !block_grows(ground, bx, bz) {
        return;
    }
    for k in 0..PER_BLOCK {
        for i in 0..PER_BLOCK {
            out.extend(tree_at(ground, bx * PER_BLOCK + i, bz * PER_BLOCK + k));
        }
    }
}

/// One tree as the vertex shader reads it, in a tile with its corner at
/// `origin`.
fn packed(t: &Tree, origin: DVec3, north: bool) -> [u8; STRIDE] {
    let at = (t.base_m - origin) / TILE_M * 65535.0;
    let place = [at.x, at.z].map(|v| v.round().clamp(0.0, 65535.0) as u16);
    let facing = [t.yaw.cos(), t.yaw.sin()].map(|v| (v * 32767.0).round() as i16);
    let height = (t.height_m * HEIGHT_STEPS).round().clamp(0.0, 65535.0) as u16;
    let mut b = [0; STRIDE];
    b[0..2].copy_from_slice(&place[0].to_ne_bytes());
    b[2..4].copy_from_slice(&place[1].to_ne_bytes());
    b[4..8].copy_from_slice(&((t.base_m.y - origin.y) as f32).to_ne_bytes());
    b[8..10].copy_from_slice(&facing[0].to_ne_bytes());
    b[10..12].copy_from_slice(&facing[1].to_ne_bytes());
    b[12..14].copy_from_slice(&height.to_ne_bytes());
    b[14] = (186.0 * t.tint).clamp(0.0, 255.0) as u8;
    b[15] = tree_cell(north, t.broadleaf) + t.variant;
    b
}

/// Distance on the level from `p` to the tile `(ix, iz)`; 0 inside it.
fn distance_to(p: DVec2, (ix, iz): (i64, i64)) -> f64 {
    let gap = |c: f64, i: i64| ((c - (i as f64 + 0.5) * TILE_M).abs() - TILE_M * 0.5).max(0.0);
    gap(p.x, ix).hypot(gap(p.y, iz))
}

/// Share of its trees that a tile at `d` metres shows. `trees.vert` repeats it
/// for each tree.
fn shown(d: f64, range_m: f64) -> f64 {
    let t = ((d / range_m - FULL_TO) / (1.0 - FULL_TO)).clamp(0.0, 1.0);
    1.0 + (FAR_SHARE - 1.0) * t
}

/// Largest range, up to `range_m`, at which no more than `max` of the `trees`
/// around `center` are shown.
fn reach_m(trees: impl Iterator<Item = DVec2>, center: DVec2, range_m: f64, max: usize) -> f64 {
    const BIN_M: f64 = 20.0;
    let mut bins = vec![0usize; (range_m / BIN_M).ceil() as usize];
    for t in trees {
        if let Some(n) = bins.get_mut((t.distance(center) / BIN_M) as usize) {
            *n += 1;
        }
    }
    let count = |reach: f64| -> f64 {
        let last = (reach / BIN_M) as usize;
        let of = |(i, n): (usize, &usize)| *n as f64 * shown((i as f64 + 0.5) * BIN_M, reach);
        bins.iter().enumerate().take(last).map(of).sum()
    };
    let mut reach = range_m;
    while reach > BIN_M && count(reach) > max as f64 {
        reach *= 0.96;
    }
    reach
}

/// Trees of one tile, ready for its buffer.
#[derive(Debug)]
struct Planted {
    bytes: Vec<u8>,
    at: Vec<DVec2>,
    bounds: Aabb,
}

fn corner(ground: &TreeGround, tile: (i64, i64)) -> DVec3 {
    DVec3::new(
        tile.0 as f64 * TILE_M,
        ground.base_level_m,
        tile.1 as f64 * TILE_M,
    )
}

fn plant_tile(ground: &TreeGround, tile: (i64, i64)) -> Planted {
    let mut trees = Vec::new();
    for bz in 0..TILE_BLOCKS {
        for bx in 0..TILE_BLOCKS {
            let block = (tile.0 * TILE_BLOCKS + bx, tile.1 * TILE_BLOCKS + bz);
            plant(ground, block.0, block.1, &mut trees);
        }
    }
    let mut rng = Rng::new(0x5f1e, tile.0, tile.1);
    for i in (1..trees.len()).rev() {
        trees.swap(i, (rng.next() * (i + 1) as f64) as usize);
    }
    let origin = corner(ground, tile);
    let feet = trees.iter().map(|t| t.base_m.y);
    let (low, high) = feet.fold((f64::MAX, f64::MIN), |(a, b), y| (a.min(y), b.max(y)));
    // Crowns lean over the edge of the tile.
    let lean = DVec3::new(TALLEST_M, 0.0, TALLEST_M) * 0.5;
    let far = origin + DVec3::new(TILE_M, 0.0, TILE_M);
    let north = ground.sky == SkyPreset::Nordic;
    Planted {
        bytes: trees
            .iter()
            .flat_map(|t| packed(t, origin, north))
            .collect(),
        at: trees
            .iter()
            .map(|t| DVec2::new(t.base_m.x, t.base_m.z))
            .collect(),
        bounds: Aabb {
            min: origin.with_y(low) - lean,
            max: far.with_y(high + TALLEST_M) + lean,
        },
    }
}

/// One tile of the forest. Slots are reused as the camera moves.
#[derive(Debug)]
struct Slot {
    vbo: Buffer,
    vao: VertexArray,
    tile: Option<(i64, i64)>,
    /// Corner of the tile at the base level of the map.
    origin: DVec3,
    bounds: Aabb,
    trees: Vec<DVec2>,
}

impl Slot {
    fn new(gl: &Gl) -> Result<Self, GlError> {
        let mut vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Static)?;
        // Something to read for the first draw; see [`NOWHERE`].
        vbo.upload(&[0; STRIDE])?;
        let at = |location, components, kind, offset| VertexAttribute {
            location,
            components,
            kind,
            offset,
        };
        let vao = gl.create_instance_array(
            &vbo,
            STRIDE,
            &[
                at(ATTR_PLACE, 2, AttribKind::U16, 0),
                at(ATTR_BASE_Y, 1, AttribKind::F32, 4),
                at(ATTR_FACING, 2, AttribKind::I16Norm, 8),
                at(ATTR_HEIGHT, 1, AttribKind::U16, 12),
                at(ATTR_LOOK, 2, AttribKind::U8, 14),
            ],
        )?;
        Ok(Self {
            vbo,
            vao,
            tile: None,
            origin: DVec3::ZERO,
            bounds: Aabb {
                min: DVec3::ZERO,
                max: DVec3::ZERO,
            },
            trees: Vec::new(),
        })
    }

    fn fill(&mut self, tile: (i64, i64), origin: DVec3, p: Planted) -> Result<(), GlError> {
        self.tile = Some(tile);
        self.origin = origin;
        self.bounds = p.bounds;
        self.trees = p.at;
        if !p.bytes.is_empty() {
            self.vbo.upload(&p.bytes)?;
        }
        Ok(())
    }
}

/// The trees around the camera.
#[derive(Debug)]
pub(super) struct Forest {
    budget: TreeBudget,
    program: Program,
    atmo: AtmosphereUniforms,
    shade: PlantShade,
    u_view_proj: Uniform,
    u_origin_rel_m: Uniform,
    u_tile_m: Uniform,
    u_reach_m: Uniform,
    u_cards: Uniform,
    u_count: Uniform,
    u_trees: Uniform,
    u_mode: Uniform,
    atlas: Texture2d,
    slots: Vec<Slot>,
    ground: Arc<TreeGround>,
    pool: Pool<(i64, i64), Planted>,
    seen_from: Option<DVec2>,
    /// Trees are drawn up to this distance from the camera.
    reach_m: f64,
    /// Where the trees were last counted.
    counted_at: Option<DVec2>,
    /// Whether the driver has finished the program; see [`NOWHERE`].
    warm: Cell<bool>,
}

impl Forest {
    pub(super) fn new(
        gl: &Gl,
        ground: &Arc<TreeGround>,
        tier: QualityTier,
    ) -> Result<Self, GlError> {
        let budget = TreeBudget::for_tier(tier);
        let program = gl.create_program(&ProgramDesc {
            label: "trees",
            vertex: TREES_VERT,
            fragment: TREES_FRAG,
            attributes: &[
                (ATTR_PLACE, "a_place"),
                (ATTR_BASE_Y, "a_base_y"),
                (ATTR_FACING, "a_facing"),
                (ATTR_HEIGHT, "a_height"),
                (ATTR_LOOK, "a_look"),
            ],
            fragment_output: "frag_color",
        })?;
        let side = atlas_side(tier);
        let atlas = gl.create_texture_2d(&TextureDesc {
            width: (side * TREES) as u32,
            height: (side * 2) as u32,
            format: TextureFormat::Srgba8,
            filter: Filter::Trilinear,
            wrap: Wrap::Clamp,
            anisotropy: 1.0,
            data: Some(&tree_atlas(side)),
        })?;
        let side = Self::side(&budget);
        let slots = (0..side * side)
            .map(|_| Slot::new(gl))
            .collect::<Result<_, GlError>>()?;
        Ok(Self {
            budget,
            atmo: AtmosphereUniforms::new(&program),
            shade: PlantShade::new(&program),
            u_view_proj: program.uniform("u_view_proj"),
            u_origin_rel_m: program.uniform("u_origin_rel_m"),
            u_tile_m: program.uniform("u_tile_m"),
            u_reach_m: program.uniform("u_reach_m"),
            u_cards: program.uniform("u_cards"),
            u_count: program.uniform("u_count"),
            u_trees: program.uniform("u_trees"),
            u_mode: program.uniform("u_mode"),
            program,
            atlas,
            slots,
            pool: {
                let ground = ground.clone();
                Pool::new("tree-worker", 1, move |tile| plant_tile(&ground, tile))
            },
            ground: ground.clone(),
            seen_from: None,
            reach_m: 0.0,
            counted_at: None,
            warm: Cell::new(false),
        })
    }

    /// Tiles from the camera's own to the farthest that can be in range.
    fn tiles_out(budget: &TreeBudget) -> i64 {
        ((budget.range_m + AHEAD_M) / TILE_M).ceil() as i64
    }

    fn side(budget: &TreeBudget) -> i64 {
        2 * Self::tiles_out(budget) + 1
    }

    /// Orders the nearest missing tiles and takes those that are ready.
    pub(super) fn prepare(&mut self, cam: DVec3, limit: &mut UploadLimit) -> Result<(), GlError> {
        let (range, out) = (self.budget.range_m, Self::tiles_out(&self.budget));
        let side = Self::side(&self.budget);
        let at = DVec2::new(cam.x, cam.z);
        let here = (at / TILE_M).floor();
        // The first frame belongs to the loading of the map; after a jump the
        // trees come nearest first.
        let wait = limit.is_patient() || self.seen_from.is_none();
        if self.seen_from.is_some_and(|p| p.distance(at) > JUMP_M) {
            self.pool.forget();
        }
        self.seen_from = Some(at);
        let slot_of =
            |(ix, iz): (i64, i64)| (iz.rem_euclid(side) * side + ix.rem_euclid(side)) as usize;
        let mut missing: Vec<(f64, (i64, i64))> = Vec::new();
        for iz in here.y as i64 - out..=here.y as i64 + out {
            for ix in here.x as i64 - out..=here.x as i64 + out {
                let tile = (ix, iz);
                let d = distance_to(at, tile);
                if self.slots[slot_of(tile)].tile != Some(tile)
                    && d < range + AHEAD_M
                    && !self.pool.is_waiting(&tile)
                {
                    missing.push((d, tile));
                }
            }
        }
        missing.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let room = if wait {
            missing.len()
        } else {
            MOST_WAITING.saturating_sub(self.pool.waiting())
        };
        for (_, tile) in missing.into_iter().take(room) {
            self.pool.order(tile);
        }
        let mut planted = 0;
        while wait || (planted < TILES_PER_FRAME && limit.has_room()) {
            let Some((tile, made)) = self.pool.take(wait) else {
                break;
            };
            // Something that was left behind meanwhile.
            if distance_to(at, tile) > range + AHEAD_M {
                continue;
            }
            limit.spend(made.bytes.len());
            let origin = corner(&self.ground, tile);
            self.slots[slot_of(tile)].fill(tile, origin, made)?;
            planted += 1;
        }
        let moved = self.counted_at.is_none_or(|c| c.distance(at) > RECOUNT_M);
        if moved || planted > 0 {
            self.counted_at = Some(at);
            let near = |s: &&Slot| s.tile.is_some_and(|t| distance_to(at, t) < range);
            let trees = self.slots.iter().filter(near).flat_map(|s| &s.trees);
            self.reach_m = reach_m(trees.copied(), at, range, self.budget.max_trees);
        }
        Ok(())
    }

    /// Draws the tiles in view, nearest first.
    pub(super) fn draw(
        &self,
        gl: &Gl,
        scene: &Scene,
        view_proj: Mat4,
        shade: Option<&GroundShade<'_>>,
        ground_linear: [f32; 3],
    ) -> Result<(), GlError> {
        let cam = scene.camera_pos_m;
        let at = DVec2::new(cam.x, cam.z);
        let frustum = Frustum::from_view_proj(view_proj);
        let mut tiles: Vec<(f64, &Slot)> = self
            .slots
            .iter()
            .filter(|s| !s.trees.is_empty())
            .filter_map(|s| Some((distance_to(at, s.tile?), s)))
            .filter(|(d, s)| *d < self.reach_m && frustum.intersects_world_aabb(&s.bounds, cam))
            .collect();
        let first = self.slots.first().filter(|_| !self.warm.get());
        if tiles.is_empty() && first.is_none() {
            return Ok(());
        }
        tiles.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let p = &self.program;
        p.bind();
        self.atmo
            .apply_to_land(p, &scene.view, &scene.palette, ground_linear);
        self.shade.apply(p, cam, shade)?;
        p.set_mat4(&self.u_view_proj, &view_proj.to_cols_array());
        p.set_f32(&self.u_tile_m, TILE_M as f32);
        p.set_f32(&self.u_mode, 1.0);
        self.atlas.bind(0)?;
        p.set_i32(&self.u_trees, 0);
        gl.set_cull(CullMode::None);
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);
        if let Some(slot) = first {
            self.warm.set(true);
            p.set_mat4(&self.u_view_proj, &NOWHERE.to_cols_array());
            gl.draw_triangle_instances(&slot.vao, 3, 1)?;
            p.set_mat4(&self.u_view_proj, &view_proj.to_cols_array());
        }
        for (d, slot) in tiles {
            let near = self.budget.near_cards && d < NEAR_M;
            let near_m = if near { NEAR_M as f32 } else { 0.0 };
            p.set_vec2(&self.u_reach_m, [self.reach_m as f32, near_m]);
            p.set_vec3(
                &self.u_origin_rel_m,
                (slot.origin - cam).as_vec3().to_array(),
            );
            let cards = if near {
                3
            } else if d < MIDDLE_M {
                2
            } else {
                1
            };
            let all = slot.trees.len();
            let count = ((shown(d, self.reach_m) * all as f64).ceil() as usize).min(all);
            p.set_f32(&self.u_cards, cards as f32);
            p.set_f32(&self.u_count, all as f32);
            gl.draw_triangle_instances(&slot.vao, cards * 6, count)?;
        }
        gl.set_cull(CullMode::Back);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sortie_terrain::Terrain;

    fn sierra() -> Terrain {
        Terrain::load(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../data/terrain/sierra"
        )))
        .expect("sierra terrain")
    }

    fn trees_of(t: &Terrain) -> TreeGround {
        TreeGround::new(t, Arc::new(sortie_terrain::near::Surface::new(t)))
    }

    fn trees_around(g: &TreeGround, x: f64, z: f64) -> Vec<Tree> {
        let mut out = Vec::new();
        let (bx, bz) = ((x / BLOCK_M).floor() as i64, (z / BLOCK_M).floor() as i64);
        for k in -3..=3 {
            for i in -3..=3 {
                plant(g, bx + i, bz + k, &mut out);
            }
        }
        out
    }

    #[test]
    fn trees_grow_only_on_wooded_gentle_ground() {
        let t = sierra();
        let g = trees_of(&t);
        // A valley-floor stand of trees found in the land-use map.
        let trees = trees_around(&g, -1600.0, -9280.0);
        assert!(trees.len() > 100, "{}", trees.len());
        for tr in &trees {
            assert!(g.wooded(tr.base_m.x, tr.base_m.z));
            let ground = t.height_at(tr.base_m.x, tr.base_m.z);
            assert!((tr.base_m.y - ground).abs() < 1.0);
            assert!((5.0..=TALLEST_M as f32).contains(&tr.height_m));
        }
    }

    #[test]
    fn the_trees_that_stop_a_jet_are_those_one_sees() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let nordland = Terrain::load(&dir.join("../../data/terrain/nordland")).expect("nordland");
        // Nordland's place is a wooded shore, where trees keep off the water.
        for (t, x, z, reach_m) in [
            (sierra(), -1600.0, -9280.0, 200.0),
            (nordland, 3_000.0, 12_000.0, 3_000.0),
        ] {
            let ground = trees_of(&t);
            let woods = sortie_terrain::woods::Woods::new(&t);
            let near = |tr: &Tree| (tr.base_m.x - x).hypot(tr.base_m.z - z) < reach_m;
            let mut seen = Vec::new();
            let block = |v: f64| (v / BLOCK_M).floor() as i64;
            for bz in block(z - reach_m)..=block(z + reach_m) {
                for bx in block(x - reach_m)..=block(x + reach_m) {
                    plant(&ground, bx, bz, &mut seen);
                }
            }
            let mut solid = Vec::new();
            woods.trees_near(x, z, reach_m, &|x, z| t.height_at(x, z), |tr| {
                solid.push(tr)
            });
            seen.retain(near);
            solid.retain(near);
            let by_place = |a: &Tree, b: &Tree| {
                (a.base_m.x.total_cmp(&b.base_m.x)).then(a.base_m.z.total_cmp(&b.base_m.z))
            };
            seen.sort_by(by_place);
            solid.sort_by(by_place);
            assert!(seen.len() > 50, "{}", seen.len());
            assert!(seen == solid, "{} seen, {} solid", seen.len(), solid.len());
        }
    }

    #[test]
    fn nothing_stands_in_the_sea() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let t = Terrain::load(&dir.join("../../data/terrain/nordland")).expect("nordland");
        let g = trees_of(&t);
        let texel_m = t.heightfield.extent_m() / f64::from(t.land_use.size());
        let water = |x: f64, z: f64| {
            let at = |v: f64, o: f64| ((v - o) / texel_m).floor() as i64;
            let o = t.heightfield.origin_m();
            t.land_use.get(at(x, o.x), at(z, o.y)).class() == sortie_terrain::LandUse::Water
        };
        // Every few metres over 40 km2 of wooded shore round the airfield.
        let mut checked = 0;
        for k in 0..1_000 {
            for i in 0..1_000 {
                let (x, z) = (f64::from(i) * 6.3, 9_000.0 + f64::from(k) * 6.3);
                if !g.wooded(x, z) && g.growth(x, z).is_none() {
                    continue;
                }
                checked += 1;
                for (dx, dz) in [(9.0, 0.0), (-9.0, 0.0), (0.0, 9.0), (0.0, -9.0)] {
                    assert!(!water(x + dx, z + dz), "water beside {x}, {z}");
                }
            }
        }
        assert!(checked > 10_000, "{checked}");
    }

    #[test]
    fn no_trees_on_the_desert_airfield() {
        let t = sierra();
        let af = t.desc.airfields.first().expect("airfield");
        let trees = trees_around(&trees_of(&t), af.center_x_m, af.center_z_m);
        assert!(trees.is_empty(), "{} trees on the airfield", trees.len());
    }

    #[test]
    fn the_nearest_trees_are_kept() {
        let row = |n: usize| (0..n).map(|i| DVec2::new(i as f64 * 10.0 + 1.0, 0.0));
        assert_eq!(reach_m(row(50), DVec2::ZERO, 1500.0, 100), 1500.0);
        let r = reach_m(row(150), DVec2::ZERO, 1500.0, 100);
        let within = row(150).filter(|t| t.length() < r).count();
        assert!((90..=140).contains(&within), "{within} within {r} m");
    }

    #[test]
    fn potato_tree_triangles_fit_the_budget() {
        let b = TreeBudget::for_tier(QualityTier::Potato);
        // Two cards of two triangles each.
        assert!(!b.near_cards && b.max_trees * 4 <= 20_000);
    }

    #[test]
    fn a_packed_tree_stays_within_centimetres() {
        let origin = DVec3::new(-560.0, 900.0, 1120.0);
        let t = Tree {
            base_m: DVec3::new(-3.21, 1234.5, 1130.77),
            height_m: 23.456,
            yaw: 2.0,
            variant: 1,
            broadleaf: true,
            tint: 1.0,
        };
        let b = packed(&t, origin, true);
        let u = |i: usize| f64::from(u16::from_ne_bytes([b[i], b[i + 1]]));
        assert!((u(0) / 65535.0 * TILE_M - 556.79).abs() < 0.01);
        assert!((u(2) / 65535.0 * TILE_M - 10.77).abs() < 0.01);
        assert!((u(12) / f64::from(HEIGHT_STEPS) - 23.456).abs() < 0.001);
        assert_eq!((b[14], b[15]), (186, 7));
    }
}
