//! Where single trees stand, and where water lies: the same for the picture,
//! for the jets that fly into them and for a server without a picture.
//!
//! Trees grow on a jittered grid that depends on nothing but the map, so the
//! same tree always stands in the same place.

use glam::{DVec2, DVec3};

use crate::{LandUse, LandUseMap, SkyPreset, Terrain};

/// Spacing of the jittered grid trees are placed on, in metres.
pub const TREE_SPACING_M: f64 = 10.0;
/// Side of the blocks used to skip treeless ground quickly.
pub const BLOCK_M: f64 = 280.0;
/// Grid points along the side of a block.
pub const PER_BLOCK: i64 = (BLOCK_M / TREE_SPACING_M) as i64;
/// Tallest tree, metres.
pub const TALLEST_M: f64 = 33.0;
/// Steepest ground that holds trees (rise over run).
const MAX_TREE_SLOPE: f64 = 0.9;

/// Small deterministic hash generator (SplitMix64) seeded per grid point.
struct Rng(u64);

impl Rng {
    fn new(seed: u64, ix: i64, iz: i64) -> Self {
        let mut r = Self(
            seed ^ (ix as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
                ^ (iz as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f),
        );
        r.next();
        r
    }

    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        (z >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Below this height the trees of a dry map are cottonwoods and willows along
/// the water, metres. ESTIMATED from the Owens Valley, whose floor lies at
/// 1,100 to 1,250 m and whose pines begin near 1,900 m.
pub const DRY_VALLEY_M: f64 = 1650.0;

/// One placed tree.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tree {
    /// Foot of the trunk in world metres.
    pub base_m: DVec3,
    /// Height in metres.
    pub height_m: f32,
    /// Rotation about the vertical, radians.
    pub yaw: f32,
    /// One of two silhouettes of its kind, 0 or 1.
    pub variant: u8,
    /// Birch, cottonwood and the like instead of spruce or pine.
    pub broadleaf: bool,
    /// Brightness tint, around 1.
    pub tint: f32,
}

/// What decides whether trees grow somewhere.
pub trait Soil {
    /// Whether `(x, z)` lies on the map.
    fn contains(&self, x: f64, z: f64) -> bool;
    /// Whether land use there grows trees.
    fn wooded(&self, x: f64, z: f64) -> bool;
    /// Height of the ground.
    fn height_at(&self, x: f64, z: f64) -> f64;
    /// Whether the trees there are broadleaved. `y` is the ground.
    fn broadleaf(&self, x: f64, z: f64, y: f64) -> bool;
}

/// Whether block `(bx, bz)` has woodland at its middle or near a corner; one
/// that has none grows no trees at all.
pub fn block_grows(soil: &impl Soil, bx: i64, bz: i64) -> bool {
    let (x0, z0) = (bx as f64 * BLOCK_M, bz as f64 * BLOCK_M);
    [
        (0.5, 0.5),
        (0.05, 0.05),
        (0.95, 0.05),
        (0.05, 0.95),
        (0.95, 0.95),
    ]
    .iter()
    .any(|&(u, v)| soil.wooded(x0 + u * BLOCK_M, z0 + v * BLOCK_M))
}

/// The tree at grid point `(gx, gz)` of a block that grows some, if any.
pub fn tree_at(soil: &impl Soil, gx: i64, gz: i64) -> Option<Tree> {
    let mut rng = Rng::new(0x7ee5, gx, gz);
    // Open stands: not every grid point holds a tree.
    if rng.next() > 0.7 {
        return None;
    }
    let x = (gx as f64 + 0.1 + 0.8 * rng.next()) * TREE_SPACING_M;
    let z = (gz as f64 + 0.1 + 0.8 * rng.next()) * TREE_SPACING_M;
    if !soil.contains(x, z) || !soil.wooded(x, z) {
        return None;
    }
    let h = soil.height_at(x, z);
    let sx = soil.height_at(x + 6.0, z) - soil.height_at(x - 6.0, z);
    let sz = soil.height_at(x, z + 6.0) - soil.height_at(x, z - 6.0);
    if (sx.hypot(sz) / 12.0) > MAX_TREE_SLOPE {
        return None;
    }
    let broadleaf = soil.broadleaf(x, z, h);
    let (a, b, c) = (rng.next(), rng.next(), rng.next());
    let height_m = if broadleaf {
        5.0 + 9.0 * a * b + 4.0 * c
    } else {
        8.0 + 20.0 * a * b + 4.0 * c
    } as f32;
    Some(Tree {
        base_m: DVec3::new(x, h - 0.3, z),
        height_m,
        yaw: (rng.next() * std::f64::consts::PI) as f32,
        variant: u8::from(rng.next() > 0.5),
        broadleaf,
        tint: (0.82 + 0.3 * rng.next()) as f32,
    })
}

/// Whether texel `k` of `lu` or one of the eight around it is water. On a map
/// with a sea nothing grows there: the shoreline is drawn smoother than its
/// texels.
pub fn next_to_water(lu: &LandUseMap, k: usize) -> bool {
    let n = lu.size() as usize;
    let (x, y) = (k % n, k / n);
    let around = |c: usize| c.saturating_sub(1)..=(c + 1).min(n - 1);
    around(y).any(|j| around(x).any(|i| lu.texels()[j * n + i].class() == LandUse::Water))
}

/// One bit per land-use texel over a square of the map.
#[derive(Debug, Clone, PartialEq)]
struct Mask {
    bits: Vec<u64>,
}

impl Mask {
    fn new(lu: &LandUseMap, wanted: impl Fn(usize, LandUse) -> bool) -> Self {
        let mut bits = vec![0u64; lu.texels().len().div_ceil(64)];
        for (k, cover) in lu.texels().iter().enumerate() {
            if wanted(k, cover.class()) {
                bits[k / 64] |= 1 << (k % 64);
            }
        }
        Self { bits }
    }

    fn get(&self, k: usize) -> bool {
        self.bits[k / 64] & (1 << (k % 64)) != 0
    }
}

/// Whether the middle of texel `k` lies on or beside a road or stream, where
/// nothing grows. The raster is the core's, `size` texels wide.
pub fn on_way(terrain: &Terrain, size: u32, k: usize) -> bool {
    let Some(ways) = &terrain.ways else {
        return false;
    };
    let hf = &terrain.heightfield;
    let texel_m = hf.extent_m() / f64::from(size);
    let at = |i: usize| (i as f64 + 0.5) * texel_m;
    let o = hf.origin_m();
    ways.clear_of_plants(o.x + at(k % size as usize), o.y + at(k / size as usize))
}

/// Woodland and water of one land-use raster.
#[derive(Debug, Clone, PartialEq)]
struct Layer {
    corner_m: DVec2,
    side_m: f64,
    size: i64,
    wood: Mask,
    leafy: Mask,
    water: Mask,
}

impl Layer {
    fn new(
        corner_m: DVec2,
        side_m: f64,
        lu: &LandUseMap,
        coast: bool,
        kept_free: impl Fn(usize) -> bool,
    ) -> Self {
        Self {
            corner_m,
            side_m,
            size: i64::from(lu.size()),
            wood: Mask::new(lu, |k, c| {
                c.is_canopy() && !(coast && next_to_water(lu, k)) && !kept_free(k)
            }),
            leafy: Mask::new(lu, |_, c| c.is_canopy() && c != LandUse::Conifer),
            water: Mask::new(lu, |_, c| c == LandUse::Water),
        }
    }

    /// The texel over `(x, z)`, if the raster reaches there.
    fn texel(&self, x: f64, z: f64) -> Option<usize> {
        let at = (DVec2::new(x, z) - self.corner_m) / self.side_m * self.size as f64;
        let (i, j) = (at.x.floor() as i64, at.y.floor() as i64);
        let inside = (0..self.size).contains(&i) && (0..self.size).contains(&j);
        inside.then_some((j * self.size + i) as usize)
    }
}

/// Trees and water of a map, without its heights.
#[derive(Debug, Clone, PartialEq)]
pub struct Woods {
    core: Layer,
    outer: Option<Layer>,
    /// The map has a sea, which goes on beyond its edge.
    sea: bool,
    /// A dry map, see [`DRY_VALLEY_M`].
    dry: bool,
}

struct WithHeights<'a, F> {
    woods: &'a Woods,
    height: &'a F,
}

impl<F: Fn(f64, f64) -> f64> Soil for WithHeights<'_, F> {
    fn contains(&self, x: f64, z: f64) -> bool {
        let whole = self.woods.outer.as_ref().unwrap_or(&self.woods.core);
        whole.texel(x, z).is_some()
    }

    fn wooded(&self, x: f64, z: f64) -> bool {
        self.woods.look(x, z).is_some_and(|(l, k)| l.wood.get(k))
    }

    fn height_at(&self, x: f64, z: f64) -> f64 {
        (self.height)(x, z)
    }

    fn broadleaf(&self, x: f64, z: f64, y: f64) -> bool {
        (self.woods.dry && y < DRY_VALLEY_M)
            || self.woods.look(x, z).is_some_and(|(l, k)| l.leafy.get(k))
    }
}

impl Woods {
    /// Reads the land use of a map.
    pub fn new(terrain: &Terrain) -> Self {
        let hf = &terrain.heightfield;
        let sea = terrain.desc.sea_level_m.is_some();
        Self {
            core: Layer::new(hf.origin_m(), hf.extent_m(), &terrain.land_use, sea, |k| {
                on_way(terrain, terrain.land_use.size(), k)
            }),
            outer: terrain.outer.as_ref().map(|o| {
                let hf = &o.heightfield;
                Layer::new(hf.origin_m(), hf.extent_m(), &o.land_use, sea, |_| false)
            }),
            sea,
            dry: terrain.desc.sky == SkyPreset::HighDesert,
        }
    }

    fn look(&self, x: f64, z: f64) -> Option<(&Layer, usize)> {
        let of = |l| Layer::texel(l, x, z).map(|k| (l, k));
        of(&self.core).or_else(|| self.outer.as_ref().and_then(of))
    }

    /// Whether `(x, z)` is water. A sea has no end.
    pub fn is_water(&self, x: f64, z: f64) -> bool {
        self.look(x, z).map_or(self.sea, |(l, k)| l.water.get(k))
    }

    /// Calls `each` with every tree within `reach_m` of `(x, z)`, on ground of
    /// this height.
    pub fn trees_near<F>(
        &self,
        x: f64,
        z: f64,
        reach_m: f64,
        height: &F,
        mut each: impl FnMut(Tree),
    ) where
        F: Fn(f64, f64) -> f64,
    {
        let soil = WithHeights {
            woods: self,
            height,
        };
        let from = |c: f64| ((c - reach_m) / TREE_SPACING_M).floor() as i64;
        let to = |c: f64| ((c + reach_m) / TREE_SPACING_M).floor() as i64;
        let mut last_block = None;
        for gz in from(z)..=to(z) {
            for gx in from(x)..=to(x) {
                let block = (gx.div_euclid(PER_BLOCK), gz.div_euclid(PER_BLOCK));
                let grows = match last_block {
                    Some((b, grows)) if b == block => grows,
                    _ => block_grows(&soil, block.0, block.1),
                };
                last_block = Some((block, grows));
                if grows && let Some(t) = tree_at(&soil, gx, gz) {
                    each(t);
                }
            }
        }
    }
}
