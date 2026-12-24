//! Trees where the land-use map says forest.
//!
//! The ground is divided into fixed tiles. Each has a buffer of 16 bytes a
//! tree, planted when it comes into range, a few tiles per frame. A tree is
//! two crossed alpha-tested cards, three within [`NEAR_M`] on Medium and High,
//! which the vertex shader builds. Tiles out of view are not drawn; beyond the
//! tier's range the forest is the terrain's macro texture.

use glam::{DVec2, DVec3, Mat4};
use sortie_gl::{
    AttribKind, BlendMode, Buffer, BufferKind, BufferUsage, CullMode, DepthMode, Filter, Gl,
    GlError, Program, ProgramDesc, Texture2d, TextureDesc, TextureFormat, Uniform, VertexArray,
    VertexAttribute, Wrap,
};
use sortie_terrain::lod::Aabb;

use super::{Rng, SCENERY_FRAG, TreeGround};
use crate::atmosphere::{AtmosphereUniforms, QualityTier};
use crate::scene::Scene;
use crate::terrain::Frustum;

const TREES_VERT: &str = include_str!("../../../../data/shaders/trees.vert");

/// Trees closer than this get a third card (Medium and High).
const NEAR_M: f64 = 350.0;
/// Spacing of the jittered grid trees are placed on, in metres.
const TREE_SPACING_M: f64 = 14.0;
/// Side of the blocks used to skip treeless ground quickly.
const BLOCK_M: f64 = 280.0;
/// Blocks along the side of a tile.
const TILE_BLOCKS: i64 = 2;
const TILE_M: f64 = BLOCK_M * TILE_BLOCKS as f64;
/// Tiles are planted this far before they come into range.
const AHEAD_M: f64 = 200.0;
/// Most tiles planted in one frame, except after a jump.
const TILES_PER_FRAME: usize = 2;
/// Camera travel after which the nearest trees are counted again.
const RECOUNT_M: f64 = 40.0;
/// Steepest ground that holds trees (rise over run).
const MAX_TREE_SLOPE: f64 = 0.9;
/// Tree atlas: two silhouettes side by side, each this wide and twice as tall.
const TREE_TILE: u32 = 64;
/// Tallest tree, metres.
const TALLEST_M: f64 = 33.0;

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
                range_m: 1500.0,
                max_trees: 2500,
                near_cards: false,
            },
            QualityTier::Medium => Self {
                range_m: 2500.0,
                max_trees: 9000,
                near_cards: true,
            },
            QualityTier::High => Self {
                range_m: 3500.0,
                max_trees: 22_000,
                near_cards: true,
            },
        }
    }
}

/// One placed tree.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Tree {
    /// Foot of the trunk in world metres.
    pub(super) base_m: DVec3,
    /// Height in metres.
    pub(super) height_m: f32,
    /// Rotation about the vertical, radians.
    pub(super) yaw: f32,
    /// Atlas silhouette, 0 or 1.
    pub(super) variant: u8,
    /// Brightness tint, around 1.
    pub(super) tint: f32,
}

/// Plants block `(bx, bz)` on a jittered grid that does not depend on the
/// camera, so the same tree always stands in the same place.
fn plant(ground: &TreeGround, bx: i64, bz: i64, out: &mut Vec<Tree>) {
    let per_block = (BLOCK_M / TREE_SPACING_M).round() as i64;
    let (x0, z0) = (bx as f64 * BLOCK_M, bz as f64 * BLOCK_M);
    // Skip blocks with no woodland at their centre or corners.
    let probes = [
        (0.5, 0.5),
        (0.05, 0.05),
        (0.95, 0.05),
        (0.05, 0.95),
        (0.95, 0.95),
    ];
    if !probes
        .iter()
        .any(|&(u, v)| ground.wooded(x0 + u * BLOCK_M, z0 + v * BLOCK_M))
    {
        return;
    }
    for k in 0..per_block {
        for i in 0..per_block {
            let gx = bx * per_block + i;
            let gz = bz * per_block + k;
            let mut rng = Rng::new(0x7ee5, gx, gz);
            // Open stands: not every grid point holds a tree.
            if rng.next() > 0.7 {
                continue;
            }
            let x = (gx as f64 + 0.1 + 0.8 * rng.next()) * TREE_SPACING_M;
            let z = (gz as f64 + 0.1 + 0.8 * rng.next()) * TREE_SPACING_M;
            if !ground.contains(x, z) || !ground.wooded(x, z) {
                continue;
            }
            let h = ground.height_at(x, z);
            let sx = ground.height_at(x + 6.0, z) - ground.height_at(x - 6.0, z);
            let sz = ground.height_at(x, z + 6.0) - ground.height_at(x, z - 6.0);
            if (sx.hypot(sz) / 12.0) > MAX_TREE_SLOPE {
                continue;
            }
            let height_m = (11.0 + 17.0 * rng.next() * rng.next() + 4.0 * rng.next()) as f32;
            out.push(Tree {
                base_m: DVec3::new(x, h - 0.3, z),
                height_m,
                yaw: (rng.next() * std::f64::consts::PI) as f32,
                variant: u8::from(rng.next() > 0.5),
                tint: (0.82 + 0.3 * rng.next()) as f32,
            });
        }
    }
}

/// One tree as the vertex shader reads it, in a tile with its corner at
/// `origin`.
fn packed(t: &Tree, origin: DVec3) -> [u8; STRIDE] {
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
    b[15] = t.variant;
    b
}

/// Distance on the level from `p` to the tile `(ix, iz)`; 0 inside it.
fn distance_to(p: DVec2, (ix, iz): (i64, i64)) -> f64 {
    let gap = |c: f64, i: i64| ((c - (i as f64 + 0.5) * TILE_M).abs() - TILE_M * 0.5).max(0.0);
    gap(p.x, ix).hypot(gap(p.y, iz))
}

/// Largest radius around `center`, up to `range_m`, with no more than
/// `max_trees` of the `trees` in it.
fn reach_m(trees: impl Iterator<Item = DVec2>, center: DVec2, range_m: f64, max: usize) -> f64 {
    const BIN_M: f64 = 5.0;
    let mut bins = vec![0usize; (range_m / BIN_M).ceil() as usize];
    for t in trees {
        if let Some(n) = bins.get_mut((t.distance(center) / BIN_M) as usize) {
            *n += 1;
        }
    }
    let mut sum = 0;
    for (i, n) in bins.iter().enumerate() {
        sum += n;
        if sum > max {
            return i as f64 * BIN_M;
        }
    }
    range_m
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
        let vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Static)?;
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

    fn plant(&mut self, ground: &TreeGround, tile: (i64, i64)) -> Result<(), GlError> {
        let mut trees = Vec::new();
        for bz in 0..TILE_BLOCKS {
            for bx in 0..TILE_BLOCKS {
                let block = (tile.0 * TILE_BLOCKS + bx, tile.1 * TILE_BLOCKS + bz);
                plant(ground, block.0, block.1, &mut trees);
            }
        }
        self.tile = Some(tile);
        self.origin = DVec3::new(
            tile.0 as f64 * TILE_M,
            ground.base_level_m,
            tile.1 as f64 * TILE_M,
        );
        let feet = trees.iter().map(|t| t.base_m.y);
        let (low, high) = feet.fold((f64::MAX, f64::MIN), |(a, b), y| (a.min(y), b.max(y)));
        // Crowns lean over the edge of the tile.
        let lean = DVec3::new(TALLEST_M, 0.0, TALLEST_M) * 0.5;
        let far = self.origin + DVec3::new(TILE_M, 0.0, TILE_M);
        self.bounds = Aabb {
            min: self.origin.with_y(low) - lean,
            max: far.with_y(high + TALLEST_M) + lean,
        };
        if !trees.is_empty() {
            let bytes: Vec<u8> = trees.iter().flat_map(|t| packed(t, self.origin)).collect();
            self.vbo.upload(&bytes)?;
        }
        self.trees.clear();
        self.trees
            .extend(trees.iter().map(|t| DVec2::new(t.base_m.x, t.base_m.z)));
        Ok(())
    }
}

/// The trees around the camera.
#[derive(Debug)]
pub(super) struct Forest {
    budget: TreeBudget,
    program: Program,
    atmo: AtmosphereUniforms,
    u_view_proj: Uniform,
    u_origin_rel_m: Uniform,
    u_tile_m: Uniform,
    u_reach_m: Uniform,
    u_trees: Uniform,
    u_mode: Uniform,
    atlas: Texture2d,
    slots: Vec<Slot>,
    /// Trees are drawn up to this distance from the camera.
    reach_m: f64,
    /// Where the trees were last counted.
    counted_at: Option<DVec2>,
}

impl Forest {
    pub(super) fn new(gl: &Gl, tier: QualityTier) -> Result<Self, GlError> {
        let budget = TreeBudget::for_tier(tier);
        let program = gl.create_program(&ProgramDesc {
            label: "trees",
            vertex: TREES_VERT,
            fragment: SCENERY_FRAG,
            attributes: &[
                (ATTR_PLACE, "a_place"),
                (ATTR_BASE_Y, "a_base_y"),
                (ATTR_FACING, "a_facing"),
                (ATTR_HEIGHT, "a_height"),
                (ATTR_LOOK, "a_look"),
            ],
            fragment_output: "frag_color",
        })?;
        let atlas = gl.create_texture_2d(&TextureDesc {
            width: TREE_TILE * 2,
            height: TREE_TILE * 2,
            format: TextureFormat::Srgba8,
            filter: Filter::Trilinear,
            wrap: Wrap::Clamp,
            anisotropy: 1.0,
            data: Some(&tree_atlas(TREE_TILE)),
        })?;
        let side = Self::side(&budget);
        let slots = (0..side * side)
            .map(|_| Slot::new(gl))
            .collect::<Result<_, GlError>>()?;
        Ok(Self {
            budget,
            atmo: AtmosphereUniforms::new(&program),
            u_view_proj: program.uniform("u_view_proj"),
            u_origin_rel_m: program.uniform("u_origin_rel_m"),
            u_tile_m: program.uniform("u_tile_m"),
            u_reach_m: program.uniform("u_reach_m"),
            u_trees: program.uniform("u_trees"),
            u_mode: program.uniform("u_mode"),
            program,
            atlas,
            slots,
            reach_m: 0.0,
            counted_at: None,
        })
    }

    /// Tiles from the camera's own to the farthest that can be in range.
    fn tiles_out(budget: &TreeBudget) -> i64 {
        ((budget.range_m + AHEAD_M) / TILE_M).ceil() as i64
    }

    fn side(budget: &TreeBudget) -> i64 {
        2 * Self::tiles_out(budget) + 1
    }

    /// Plants the nearest missing tiles.
    pub(super) fn prepare(&mut self, ground: &TreeGround, cam: DVec3) -> Result<(), GlError> {
        let (range, out) = (self.budget.range_m, Self::tiles_out(&self.budget));
        let side = Self::side(&self.budget);
        let at = DVec2::new(cam.x, cam.z);
        let here = (at / TILE_M).floor();
        let mut missing: Vec<(f64, (i64, i64), usize)> = Vec::new();
        for iz in here.y as i64 - out..=here.y as i64 + out {
            for ix in here.x as i64 - out..=here.x as i64 + out {
                let slot = (iz.rem_euclid(side) * side + ix.rem_euclid(side)) as usize;
                let d = distance_to(at, (ix, iz));
                if self.slots[slot].tile != Some((ix, iz)) && d < range + AHEAD_M {
                    missing.push((d, (ix, iz), slot));
                }
            }
        }
        missing.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        // Those in range already are late: at the start or after a jump.
        let late = missing.iter().filter(|m| m.0 < range).count();
        let planted = missing.len().min(late.max(TILES_PER_FRAME));
        for (_, tile, slot) in missing.into_iter().take(planted) {
            self.slots[slot].plant(ground, tile)?;
        }
        let moved = self.counted_at.is_none_or(|c| c.distance(at) > RECOUNT_M);
        if moved || planted > 0 {
            self.counted_at = Some(at);
            let near = |s: &&Slot| s.tile.is_some_and(|t| distance_to(at, t) < range);
            let trees = || self.slots.iter().filter(near).flat_map(|s| &s.trees);
            self.reach_m = if trees().count() > self.budget.max_trees {
                reach_m(trees().copied(), at, range, self.budget.max_trees)
            } else {
                range
            };
        }
        Ok(())
    }

    /// Draws the tiles in view, nearest first.
    pub(super) fn draw(
        &self,
        gl: &Gl,
        scene: &Scene,
        view_proj: Mat4,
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
        if tiles.is_empty() {
            return Ok(());
        }
        tiles.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let p = &self.program;
        p.bind();
        self.atmo
            .apply(p, &scene.view, &scene.palette, ground_linear);
        p.set_mat4(&self.u_view_proj, &view_proj.to_cols_array());
        p.set_f32(&self.u_tile_m, TILE_M as f32);
        p.set_f32(&self.u_mode, 1.0);
        self.atlas.bind(0)?;
        p.set_i32(&self.u_trees, 0);
        gl.set_cull(CullMode::None);
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);
        for (d, slot) in tiles {
            let near = self.budget.near_cards && d < NEAR_M;
            let near_m = if near { NEAR_M as f32 } else { 0.0 };
            p.set_vec2(&self.u_reach_m, [self.reach_m as f32, near_m]);
            p.set_vec3(
                &self.u_origin_rel_m,
                (slot.origin - cam).as_vec3().to_array(),
            );
            let vertices = if near { 18 } else { 12 };
            gl.draw_triangle_instances(&slot.vao, vertices, slot.trees.len())?;
        }
        gl.set_cull(CullMode::Back);
        Ok(())
    }
}

/// Tree atlas (sRGB RGBA, `2 * tile` wide, `2 * tile` tall): two conifer
/// silhouettes with whorled, ragged crowns, darker inside, a short trunk.
fn tree_atlas(tile: u32) -> Vec<u8> {
    let (w, h) = (tile * 2, tile * 2);
    let mut out = vec![0u8; (w * h * 4) as usize];
    for v in 0..2u32 {
        let whorls = if v == 0 { 9.0 } else { 7.0 };
        let crown_base = if v == 0 { 0.10 } else { 0.16 };
        let mut rng = Rng::new(0x7ee5_a71a, i64::from(v), 0);
        let jag: Vec<f64> = (0..64).map(|_| rng.next()).collect();
        for j in 0..h {
            // Row 0 is the bottom of the tree (t = 0 at the uv origin).
            let y = (f64::from(j) + 0.5) / f64::from(h);
            for i in 0..tile {
                let x = (f64::from(i) + 0.5) / f64::from(tile) - 0.5;
                let mut a = 0.0;
                let mut shade = 0.0;
                let mut rgb = [0.0; 3];
                if y > crown_base {
                    let t = (y - crown_base) / (1.0 - crown_base);
                    let whorl = (t * whorls).fract();
                    let k = ((t * 63.0) as usize).min(63);
                    let half =
                        0.46 * (1.0 - t).powf(0.95) * (0.62 + 0.38 * whorl) * (0.85 + 0.3 * jag[k]);
                    if x.abs() < half {
                        let inner = 1.0 - x.abs() / half.max(1e-6);
                        // Gaps between branches let light through.
                        let hole = ((x * 97.0 + y * 61.0 + f64::from(v) * 13.0).sin() * 0.5 + 0.5)
                            > 0.86
                            && inner < 0.6;
                        if !hole {
                            a = 1.0;
                            shade = 0.72 + 0.28 * whorl - 0.18 * inner;
                            rgb = [0.25, 0.33, 0.22];
                        }
                    }
                }
                if a == 0.0 && y < crown_base + 0.12 && x.abs() < 0.035 {
                    a = 1.0;
                    shade = 0.8;
                    rgb = [0.33, 0.25, 0.19];
                }
                let o = ((j * w + v * tile + i) * 4) as usize;
                for c in 0..3 {
                    out[o + c] = ((rgb[c] * shade).clamp(0.0, 1.0) * 255.0).round() as u8;
                }
                out[o + 3] = (a * 255.0) as u8;
            }
        }
    }
    out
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
        let g = TreeGround::new(&t);
        // A valley-floor stand of trees found in the land-use map.
        let trees = trees_around(&g, -1600.0, -9280.0);
        assert!(trees.len() > 100, "{}", trees.len());
        for tr in &trees {
            assert!(g.wooded(tr.base_m.x, tr.base_m.z));
            let ground = t.height_at(tr.base_m.x, tr.base_m.z);
            assert!((tr.base_m.y - ground).abs() < 1.0);
            assert!((9.0..=TALLEST_M as f32).contains(&tr.height_m));
        }
    }

    #[test]
    fn nothing_stands_in_the_sea() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let t = Terrain::load(&dir.join("../../data/terrain/nordland")).expect("nordland");
        let g = TreeGround::new(&t);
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
                if !g.wooded(x, z) && g.open_rock(x, z).is_none() {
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
        let trees = trees_around(&TreeGround::new(&t), af.center_x_m, af.center_z_m);
        assert!(trees.is_empty(), "{} trees on the airfield", trees.len());
    }

    #[test]
    fn the_nearest_trees_are_kept() {
        let row = |n: usize| (0..n).map(|i| DVec2::new(i as f64 * 10.0 + 1.0, 0.0));
        assert_eq!(reach_m(row(50), DVec2::ZERO, 1500.0, 100), 1500.0);
        let r = reach_m(row(150), DVec2::ZERO, 1500.0, 100);
        let within = row(150).filter(|t| t.length() < r).count();
        assert!((99..=100).contains(&within), "{within} within {r} m");
    }

    #[test]
    fn potato_tree_triangles_fit_the_budget() {
        let b = TreeBudget::for_tier(QualityTier::Potato);
        // Two cards of two triangles each.
        assert!(!b.near_cards && b.max_trees * 4 <= 10_000);
    }

    #[test]
    fn a_packed_tree_stays_within_centimetres() {
        let origin = DVec3::new(-560.0, 900.0, 1120.0);
        let t = Tree {
            base_m: DVec3::new(-3.21, 1234.5, 1130.77),
            height_m: 23.456,
            yaw: 2.0,
            variant: 1,
            tint: 1.0,
        };
        let b = packed(&t, origin);
        let u = |i: usize| f64::from(u16::from_ne_bytes([b[i], b[i + 1]]));
        assert!((u(0) / 65535.0 * TILE_M - 556.79).abs() < 0.01);
        assert!((u(2) / 65535.0 * TILE_M - 10.77).abs() < 0.01);
        assert!((u(12) / f64::from(HEIGHT_STEPS) - 23.456).abs() < 0.001);
        assert_eq!((b[14], b[15]), (186, 1));
    }

    #[test]
    fn tree_atlas_has_crowns_and_clear_sky() {
        let a = tree_atlas(32);
        let w = 64usize;
        let alpha = |i: usize, j: usize| a[(j * w + i) * 4 + 3];
        for v in 0..2usize {
            // Middle of the crown is solid, top corners are clear.
            assert_eq!(alpha(v * 32 + 16, 24), 255);
            assert_eq!(alpha(v * 32 + 1, 62), 0);
            assert_eq!(alpha(v * 32 + 30, 62), 0);
        }
    }
}
