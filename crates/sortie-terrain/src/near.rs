//! Chunks finer than the height samples, around the camera.
//!
//! The quadtree of [`crate::lod`] ends at the spacing of the elevation data.
//! These chunks go on below it with the same 32 by 32 cells, down to a few
//! metres, and take their heights from a [`Surface`]: the map with its
//! invented shape, or the finer data of a pack. They are made while flying,
//! so a chunk that is not ready yet is covered by the coarser one.

use glam::{DVec2, DVec3};

use crate::Terrain;
use crate::far::FarGround;
use crate::heightfield::Heightfield;
use crate::lod::{Aabb, CHUNK_CELLS, CHUNK_VERTS, NODE_VERTS, SKIRT_LINES, skirt_line_position};
use crate::pack::PackHeights;
use crate::relief::Relief;

/// The heights of a map for drawing. Cheap enough to clone once per worker.
#[derive(Debug, Clone)]
pub struct Surface {
    core: Heightfield,
    outer: Option<Heightfield>,
    far: Option<FarGround>,
    relief: Option<Relief>,
    origin_m: DVec2,
    extent_m: f64,
    pack: Option<PackHeights>,
}

/// How far the drawn ground may leave the ground of the simulation where a
/// pack knows better, metres: next to nothing on level ground, where wheels
/// and boots would show it, more the steeper it is.
fn leeway_m(grade: f64) -> f64 {
    0.12 + 6.0 * (grade - 0.06).clamp(0.0, 0.8)
}

/// `d` as it is while small, never more than `most`.
fn eased(d: f64, most: f64) -> f64 {
    most * (d / most).tanh()
}

impl Surface {
    /// Copies the heights of `terrain`.
    pub fn new(terrain: &Terrain) -> Self {
        Self {
            core: terrain.heightfield.clone(),
            outer: terrain.outer.as_ref().map(|o| o.heightfield.clone()),
            far: terrain.far.clone(),
            relief: terrain.relief.clone(),
            origin_m: terrain.origin_m(),
            extent_m: terrain.extent_m(),
            pack: None,
        }
    }

    /// The same ground drawn with the heights of a pack. Only the picture
    /// follows them, within a small leeway: the simulation knows nothing of
    /// packs.
    #[must_use]
    pub fn with_pack(mut self, pack: Option<PackHeights>) -> Self {
        self.pack = pack;
        self
    }

    /// The heights of its pack, if it is drawn with one.
    pub fn pack_heights(&self) -> Option<&PackHeights> {
        self.pack.as_ref()
    }

    /// Whether `(x, z)` lies on the map.
    pub fn contains(&self, x: f64, z: f64) -> bool {
        self.outer.as_ref().unwrap_or(&self.core).contains(x, z)
    }

    /// Whether `(x, z)` lies on the finer part in the middle of the map.
    pub fn in_core(&self, x: f64, z: f64) -> bool {
        self.core.contains(x, z)
    }

    /// Height of the ground, the same as [`Terrain::height_at`].
    pub fn height_at(&self, x: f64, z: f64) -> f64 {
        if let Some(far) = self.far.as_ref().filter(|_| !self.contains(x, z)) {
            return far.height_at(x, z);
        }
        let Some(relief) = &self.relief else {
            return self.sampled_height_at(x, z);
        };
        let ground = relief.ground_at(&self.core, self.outer.as_ref(), x, z);
        let h = ground.height_m;
        match &self.pack {
            Some(p) if ground.free > 0.0 => p
                .height_at(DVec2::new(x, z) - self.origin_m)
                .map_or(h, |real| {
                    h + ground.free * eased(real - h, leeway_m(ground.grade))
                }),
            _ => h,
        }
    }

    /// Height of the triangles between the samples of the map.
    pub fn sampled_height_at(&self, x: f64, z: f64) -> f64 {
        match &self.outer {
            Some(o) if !self.core.contains(x, z) => o.height_at(x, z),
            _ => self.core.height_at(x, z),
        }
    }

    /// Height of the ground as triangles of `cell_m` between points of it.
    /// Small things stand on this, since it is what is drawn close by.
    pub fn drawn_height_at(&self, x: f64, z: f64, cell_m: f64) -> f64 {
        on_cells(self.origin_m, cell_m, x, z, |x, z| self.height_at(x, z))
    }

    /// North-west corner of the map.
    pub fn origin_m(&self) -> DVec2 {
        self.origin_m
    }

    /// Side of the map.
    pub fn extent_m(&self) -> f64 {
        self.extent_m
    }
}

/// Height at `(x, z)` on triangles between points `cell_m` apart.
fn on_cells(origin: DVec2, cell_m: f64, x: f64, z: f64, height: impl Fn(f64, f64) -> f64) -> f64 {
    let g = (DVec2::new(x, z) - origin) / cell_m;
    let c = g.floor();
    let (u, v) = (g.x - c.x, g.y - c.y);
    let h = |i: f64, j: f64| {
        let p = origin + (c + DVec2::new(i, j)) * cell_m;
        height(p.x, p.y)
    };
    let (a, d) = (h(0.0, 0.0), h(1.0, 1.0));
    if u >= v {
        let b = h(1.0, 0.0);
        a + (b - a) * u + (d - b) * v
    } else {
        let b = h(0.0, 1.0);
        a + (b - a) * v + (d - b) * u
    }
}

impl Terrain {
    /// As [`Surface::drawn_height_at`].
    pub fn drawn_height_at(&self, x: f64, z: f64, cell_m: f64) -> f64 {
        on_cells(self.origin_m(), cell_m, x, z, |x, z| self.height_at(x, z))
    }
}

/// Which chunk: `level` counts halvings of the core's sample spacing, like the
/// levels of the quadtree but going on below zero, and `(ix, iz)` count chunks
/// of that size from the map's north-west corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key {
    /// Level: cells are the core spacing times two to the power of this.
    pub level: i32,
    /// Column.
    pub ix: i32,
    /// Row.
    pub iz: i32,
}

impl Key {
    /// The chunk of half the size in quadrant `(qx, qz)`.
    pub fn child(self, (qx, qz): (u32, u32)) -> Self {
        Self {
            level: self.level - 1,
            ix: self.ix * 2 + qx as i32,
            iz: self.iz * 2 + qz as i32,
        }
    }
}

/// Sizes and places of chunks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
    /// North-west corner of the map.
    pub origin_m: DVec2,
    /// Cell size at level 0.
    pub spacing_m: f64,
}

impl Grid {
    /// Cell size of `level`.
    pub fn cell_m(&self, level: i32) -> f64 {
        self.spacing_m * 2f64.powi(level)
    }

    /// Side of a chunk of `level`.
    pub fn size_m(&self, level: i32) -> f64 {
        self.cell_m(level) * f64::from(CHUNK_CELLS)
    }

    /// North-west corner of `key`.
    pub fn corner_m(&self, key: Key) -> DVec2 {
        self.origin_m + DVec2::new(f64::from(key.ix), f64::from(key.iz)) * self.size_m(key.level)
    }

    /// The chunk of `level` over `(x, z)`.
    pub fn over(&self, level: i32, x: f64, z: f64) -> Key {
        let g = ((DVec2::new(x, z) - self.origin_m) / self.size_m(level)).floor();
        Key {
            level,
            ix: g.x as i32,
            iz: g.y as i32,
        }
    }

    /// Level distance from `p` to `key`, 0 above it.
    pub fn distance_m(&self, key: Key, p: DVec2) -> f64 {
        let (a, s) = (self.corner_m(key), self.size_m(key.level));
        let gap = (a - p).max(p - a - DVec2::splat(s)).max(DVec2::ZERO);
        gap.length()
    }
}

/// A finished chunk.
#[derive(Debug, Clone, PartialEq)]
pub struct Chunk {
    /// Height that the values are counted from, metres.
    pub base_m: f64,
    /// Own height and the height of the coarser level at each vertex over
    /// `base_m`, in the order of [`crate::lod::ChunkGrid`].
    pub heights: Vec<[f32; 2]>,
    /// Box around both shapes.
    pub bounds: Aabb,
    /// Farthest a vertex moves while morphing, metres.
    pub max_morph_m: f32,
}

/// Makes chunk `key`. `height` gives the ground and `coarse` the heights of the
/// next level's vertices, which is the ground too unless that level is part of
/// the quadtree.
pub fn chunk(
    grid: &Grid,
    key: Key,
    height: impl Fn(f64, f64) -> f64,
    coarse: impl Fn(f64, f64) -> f64,
) -> Chunk {
    let corner = grid.corner_m(key);
    let cell = grid.cell_m(key.level);
    let at = |i: u32, j: u32| corner + DVec2::new(f64::from(i), f64::from(j)) * cell;
    let base_m = {
        let mid = at(CHUNK_CELLS / 2, CHUNK_CELLS / 2);
        height(mid.x, mid.y)
    };
    let half = CHUNK_CELLS / 2 + 1;
    let above: Vec<f64> = (0..half * half)
        .map(|k| {
            let p = at(k % half * 2, k / half * 2);
            coarse(p.x, p.y)
        })
        .collect();
    let above = |i: u32, j: u32| above[(j * half + i) as usize];
    let mut heights = Vec::with_capacity(NODE_VERTS as usize);
    let (mut lo, mut hi, mut morph) = (f64::MAX, f64::MIN, 0.0f64);
    for j in 0..CHUNK_VERTS {
        for i in 0..CHUNK_VERTS {
            let p = at(i, j);
            let h = height(p.x, p.y);
            // On the coarser level's triangles, split from north-west to
            // south-east like every cell.
            let (a, b) = (i / 2, j / 2);
            let target = match (i % 2 == 1, j % 2 == 1) {
                (false, false) => above(a, b),
                (true, false) => 0.5 * (above(a, b) + above(a + 1, b)),
                (false, true) => 0.5 * (above(a, b) + above(a, b + 1)),
                (true, true) => 0.5 * (above(a, b) + above(a + 1, b + 1)),
            };
            lo = lo.min(h).min(target);
            hi = hi.max(h).max(target);
            morph = morph.max((h - target).abs());
            heights.push([(h - base_m) as f32, (target - base_m) as f32]);
        }
    }
    for line in 0..SKIRT_LINES {
        for t in 0..CHUNK_VERTS {
            let (i, j) = skirt_line_position(line, t);
            heights.push(heights[(j * CHUNK_VERTS + i) as usize]);
        }
    }
    let far = corner + DVec2::splat(grid.size_m(key.level));
    Chunk {
        base_m,
        heights,
        bounds: Aabb {
            min: DVec3::new(corner.x, lo, corner.y),
            max: DVec3::new(far.x, hi, far.y),
        },
        max_morph_m: morph as f32,
    }
}

/// Chunks of `level` within `range_m` of `eye` (level distance), nearest
/// first, on a map of side `extent_m`.
pub fn around(grid: &Grid, extent_m: f64, level: i32, eye: DVec2, range_m: f64) -> Vec<(f64, Key)> {
    let size = grid.size_m(level);
    let last = (extent_m / size).round() as i32 - 1;
    let g = (eye - grid.origin_m) / size;
    let r = range_m / size;
    let span = |c: f64| ((c - r).floor() as i32).max(0)..=((c + r).floor() as i32).min(last);
    let mut out: Vec<(f64, Key)> = Vec::new();
    for iz in span(g.y) {
        for ix in span(g.x) {
            let key = Key { level, ix, iz };
            let d = grid.distance_m(key, eye);
            if d <= range_m {
                out.push((d, key));
            }
        }
    }
    out.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRID: Grid = Grid {
        origin_m: DVec2::new(-1000.0, -2000.0),
        spacing_m: 20.0,
    };

    #[test]
    fn neighbours_and_levels_meet() {
        let h = |x: f64, z: f64| (x * 0.013).sin() * 30.0 + z * 0.1;
        let a = chunk(
            &GRID,
            Key {
                level: -2,
                ix: 3,
                iz: 5,
            },
            h,
            h,
        );
        let b = chunk(
            &GRID,
            Key {
                level: -2,
                ix: 4,
                iz: 5,
            },
            h,
            h,
        );
        assert_eq!(a.heights.len(), NODE_VERTS as usize);
        for j in 0..CHUNK_VERTS {
            let left = a.heights[(j * CHUNK_VERTS + CHUNK_CELLS) as usize];
            let right = b.heights[(j * CHUNK_VERTS) as usize];
            for k in 0..2 {
                let (l, r) = (
                    a.base_m + f64::from(left[k]),
                    b.base_m + f64::from(right[k]),
                );
                assert!((l - r).abs() < 1e-3);
            }
        }
        // Fully morphed, it is the coarser chunk.
        let up = chunk(
            &GRID,
            Key {
                level: -1,
                ix: 1,
                iz: 2,
            },
            h,
            h,
        );
        let from = a.heights[(4 * CHUNK_VERTS + 6) as usize][1];
        let (i, j) = (CHUNK_CELLS / 2 + 3, CHUNK_CELLS / 2 + 2);
        let to = up.heights[(j * CHUNK_VERTS + i) as usize][0];
        assert!((a.base_m + f64::from(from) - up.base_m - f64::from(to)).abs() < 1e-3);
    }

    #[test]
    fn a_pack_moves_level_ground_less_than_a_boot() {
        for d in [-80.0, -1.0, 0.0, 0.05, 3.0, 500.0] {
            assert!(eased(d, leeway_m(0.0)).abs() <= 0.12);
            assert!(eased(d, leeway_m(5.0)).abs() <= 5.0);
        }
        assert!((eased(0.02, 0.12) - 0.02).abs() < 0.001);
    }

    #[test]
    fn finds_what_is_around() {
        let key = GRID.over(-3, -990.0, -1990.0);
        assert_eq!(
            key,
            Key {
                level: -3,
                ix: 0,
                iz: 0
            }
        );
        let near = around(&GRID, 5120.0, -3, DVec2::new(-990.0, -1990.0), 100.0);
        assert_eq!(near[0].1, key);
        assert!(near.windows(2).all(|w| w[0].0 <= w[1].0));
        assert!(
            near.iter()
                .all(|(d, k)| *d <= 100.0 && k.ix >= 0 && k.iz >= 0)
        );
        assert_eq!(
            key.child((1, 0)),
            Key {
                level: -4,
                ix: 1,
                iz: 0
            }
        );
    }
}
