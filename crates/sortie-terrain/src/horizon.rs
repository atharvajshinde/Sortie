//! Which ground lies behind nearer ground, so that it need not be drawn.
//!
//! [`LowGround`] keeps the lowest height of every block of the map, in blocks
//! of growing size. [`Horizon`] walks outwards from the eye along
//! [`COLUMNS`] directions and notes how steeply up one must look to clear the
//! ground so far. As every step takes the lowest point of an area that is as
//! wide as the direction and as the triangles drawn there, the drawn ground is
//! never below what is assumed: a box that is told to be hidden is hidden.

use std::f64::consts::TAU;

use glam::{DVec2, DVec3};

use crate::Terrain;
use crate::heightfield::Heightfield;
use crate::lod::{Aabb, LodRanges};

/// Directions round the eye.
const COLUMNS: usize = 256;
/// First step from the eye, metres.
const FIRST_M: f64 = 120.0;
/// Each step is this much farther than the last.
const STEP: f64 = 1.07;
/// Steps of a column; the last is 60 km away.
const STEPS: usize = 93;
/// Side of the smallest blocks, metres.
const BLOCK_M: f64 = 160.0;
/// The ground close by is finer than the elevation data and may be this much
/// lower than its lowest samples: 9 m of gullies in the Himalayas, 5 m by a
/// pack.
const BELOW_M: f64 = 16.0;
/// It may rise this much over the box of the coarser node that it is drawn in
/// place of, which only knows every fourth sample: 26 m, and 5 m by a pack.
const ABOVE_M: f64 = 32.0;

/// The lowest point of every block of a map.
#[derive(Debug, Clone)]
pub struct LowGround {
    origin_m: DVec2,
    /// From the smallest blocks to one; each has half as many a side.
    levels: Vec<(usize, Vec<f32>)>,
}

impl LowGround {
    /// Blocks of the whole map of `terrain`.
    pub fn new(terrain: &Terrain) -> Self {
        let whole = terrain
            .outer
            .as_ref()
            .map_or(&terrain.heightfield, |o| &o.heightfield);
        let side = ((whole.extent_m() / BLOCK_M).round() as usize).max(1);
        let origin_m = whole.origin_m();
        let mut low = vec![f32::MAX; side * side];
        lower(&mut low, side, origin_m, whole);
        lower(&mut low, side, origin_m, &terrain.heightfield);
        let mut levels = vec![(side, low)];
        while let Some((n, fine)) = levels.last().filter(|(n, _)| *n > 1) {
            let half = n.div_ceil(2);
            let mut coarse = vec![f32::MAX; half * half];
            for (k, h) in fine.iter().enumerate() {
                let to = &mut coarse[k / n / 2 * half + k % n / 2];
                *to = to.min(*h);
            }
            levels.push((half, coarse));
        }
        Self { origin_m, levels }
    }

    /// Lowest point of the four blocks of `level` nearest to `at`, which reach
    /// at least half a block from it. Off the map there is nothing.
    fn around(&self, at: DVec2, level: usize) -> f64 {
        let (n, low) = &self.levels[level.min(self.levels.len() - 1)];
        let size = BLOCK_M * f64::from(1u32 << level.min(self.levels.len() - 1));
        let g = (at - self.origin_m) / size - 0.5;
        let (x, z) = (g.x.floor(), g.y.floor());
        if x < 0.0 || z < 0.0 || x + 1.0 >= *n as f64 || z + 1.0 >= *n as f64 {
            return f64::NEG_INFINITY;
        }
        let k = z as usize * n + x as usize;
        let of = [low[k], low[k + 1], low[k + n], low[k + n + 1]];
        f64::from(of.into_iter().fold(f32::MAX, f32::min))
    }
}

/// Lowers the blocks to the samples of `hf` in them and on their edges.
fn lower(low: &mut [f32], side: usize, origin_m: DVec2, hf: &Heightfield) {
    let start = (hf.origin_m() - origin_m) / BLOCK_M;
    let step = hf.spacing_m() / BLOCK_M;
    let n = hf.size() as usize;
    // The blocks that sample `i` belongs to: two on an edge.
    let blocks = |start: f64, i: usize| {
        let at = start + i as f64 * step;
        let last = side as f64 - 1.0;
        let of = |v: f64| v.floor().clamp(0.0, last) as usize;
        [of(at - 1e-6), of(at + 1e-6)]
    };
    let across: Vec<[usize; 2]> = (0..n).map(|i| blocks(start.x, i)).collect();
    for (j, row) in hf.samples().chunks_exact(n).enumerate() {
        let [z0, z1] = blocks(start.y, j);
        for (q, [x0, x1]) in row.iter().zip(&across) {
            let h = hf.dequantise(*q) as f32;
            for k in [
                z0 * side + x0,
                z0 * side + x1,
                z1 * side + x0,
                z1 * side + x1,
            ] {
                low[k] = low[k].min(h);
            }
        }
    }
}

/// The horizon round one eye.
#[derive(Debug)]
pub struct Horizon {
    ground: LowGround,
    /// Block level that covers the ground drawn at each step.
    levels: [usize; STEPS],
    eye: DVec3,
    /// The eye is inside a mountain, where nothing of this holds.
    buried: bool,
    /// Per direction, how steep the ground is up to each step; empty until
    /// somebody asks for that direction.
    columns: Vec<[f32; STEPS]>,
    made: [bool; COLUMNS],
}

impl Horizon {
    /// For ground drawn with `ranges`, whose level 0 has cells of `cell_m`.
    pub fn new(ground: LowGround, ranges: &LodRanges, levels: u32, cell_m: f64) -> Self {
        let of_step = |k: usize| {
            let r = distance_m(k);
            let level = (0..levels - 1)
                .find(|&l| l >= ranges.finest_level() && r <= ranges.range_m(l))
                .unwrap_or(levels - 1);
            // Half a block must be as long as a cell, which is then also
            // half of the next level's, that it morphs to; and as wide as
            // half a direction.
            let cell = cell_m * f64::from(1u32 << level);
            let half = cell.max(r * TAU / COLUMNS as f64 * 0.5 * 1.05);
            (2.0 * half / BLOCK_M).log2().ceil().max(0.0) as usize
        };
        Self {
            ground,
            levels: std::array::from_fn(of_step),
            eye: DVec3::ZERO,
            buried: false,
            columns: vec![[0.0; STEPS]; COLUMNS],
            made: [false; COLUMNS],
        }
    }

    /// Moves the eye.
    pub fn look_from(&mut self, eye: DVec3) {
        if self.eye != eye {
            self.eye = eye;
            self.buried = self.ground.around(DVec2::new(eye.x, eye.z), 0) > eye.y;
            self.made = [false; COLUMNS];
        }
    }

    fn column(&mut self, c: usize) -> &[f32; STEPS] {
        if !self.made[c] {
            self.made[c] = true;
            let (sin, cos) = ((c as f64 + 0.5) / COLUMNS as f64 * TAU).sin_cos();
            let from = DVec2::new(self.eye.x, self.eye.z);
            let mut steepest = f64::NEG_INFINITY;
            for k in 0..STEPS {
                let r = distance_m(k);
                let low = self
                    .ground
                    .around(from + DVec2::new(cos, sin) * r, self.levels[k]);
                let up = low - BELOW_M - self.eye.y;
                // The direction is wider than its middle, so its edges reach
                // the same ground a little farther out.
                steepest = steepest.max(if up > 0.0 { up / (r * 1.001) } else { up / r });
                self.columns[c][k] = steepest as f32;
            }
        }
        &self.columns[c]
    }

    /// Whether nearer ground hides all of `bounds`.
    pub fn hides(&mut self, bounds: &Aabb) -> bool {
        if self.buried {
            return false;
        }
        let gap = |lo: f64, hi: f64, at: f64| (lo - at).max(at - hi).max(0.0);
        let near = gap(bounds.min.x, bounds.max.x, self.eye.x).hypot(gap(
            bounds.min.z,
            bounds.max.z,
            self.eye.z,
        ));
        // The last step before the box.
        let Some(k) = (near > FIRST_M).then(|| (near / FIRST_M).log(STEP) as usize) else {
            return false;
        };
        let k = k.min(STEPS - 1);
        let corners = [
            (bounds.min.x, bounds.min.z),
            (bounds.max.x, bounds.min.z),
            (bounds.max.x, bounds.max.z),
            (bounds.min.x, bounds.max.z),
        ]
        .map(|(x, z)| DVec2::new(x - self.eye.x, z - self.eye.z));
        let far = corners.iter().fold(0.0, |m: f64, c| m.max(c.length()));
        let up = bounds.max.y + ABOVE_M - self.eye.y;
        let top = up / if up > 0.0 { near } else { far };
        // Directions from the middle, so that none wraps round.
        let mid = corners.iter().sum::<DVec2>() * 0.25;
        let (mut left, mut right) = (0.0f64, 0.0f64);
        for c in corners {
            let turn = mid.perp_dot(c).atan2(mid.dot(c));
            (left, right) = (left.min(turn), right.max(turn));
        }
        let of = |turn: f64| ((mid.y.atan2(mid.x) + turn) / TAU * COLUMNS as f64).floor() as i64;
        (of(left)..=of(right)).all(|c| {
            let c = c.rem_euclid(COLUMNS as i64) as usize;
            f64::from(self.column(c)[k]) > top
        })
    }
}

fn distance_m(step: usize) -> f64 {
    FIRST_M * STEP.powi(step as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lod::{LodSettings, LodTree};

    /// What is told to be hidden lies behind the ground as it is drawn, along
    /// lines from the eye to all over the top of its box.
    #[test]
    fn hidden_boxes_are_behind_drawn_ground() {
        for (map, eyes) in [
            // Height over the ground at x, z.
            (
                "sierra",
                [
                    [9_000.0, 60.0, 9_000.0],
                    [-9_000.0, 60.0, 2_000.0],
                    [-15_000.0, 300.0, -9_000.0],
                ],
            ),
            (
                "nordland",
                [
                    [3_000.0, 60.0, 1_000.0],
                    [12_000.0, 60.0, -9_000.0],
                    [16_000.0, 400.0, 8_000.0],
                ],
            ),
            (
                "himalayas",
                [
                    [3_000.0, 60.0, -2_000.0],
                    [60_000.0, 100.0, 0.0],
                    [100_000.0, 300.0, 9_000.0],
                ],
            ),
        ] {
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../data/terrain")
                .join(map);
            let terrain = Terrain::load(&dir).expect("map");
            let tree = LodTree::build_for_terrain(&terrain, 2).expect("tree");
            let settings = LodSettings {
                finest_level: 2,
                finest_range_m: 5_000.0,
                morph_start_ratio: 0.72,
            };
            let ranges = LodRanges::new(tree.levels(), &settings);
            let ground = LowGround::new(&terrain);
            let mut horizon = Horizon::new(ground, &ranges, tree.levels(), tree.cell_size_m(0));
            let mut found = 0;
            for [x, over_m, z] in eyes {
                let eye = DVec3::new(x, terrain.height_at(x, z) + over_m, z);
                horizon.look_from(eye);
                let mut draws = Vec::new();
                let mut hidden = Vec::new();
                tree.select(eye, &ranges, &mut |_| true, &mut draws);
                let drawn = |x: f64, z: f64| {
                    let d = draws.iter().find(|d| d.covers(&tree, x, z));
                    d.map_or(f64::MIN, |d| tree.rendered_height(d, &ranges, eye, x, z))
                };
                for d in &draws {
                    let b = tree.node_bounds(d.level, d.ix, d.iz);
                    if horizon.hides(&b) {
                        hidden.push(b);
                    }
                }
                found += hidden.len();
                for b in hidden.iter().step_by(hidden.len() / 12 + 1) {
                    for k in 0..9 {
                        let at = |k: i32, lo: f64, hi: f64| lo + (hi - lo) * f64::from(k) * 0.5;
                        let to = DVec3::new(
                            at(k % 3, b.min.x, b.max.x),
                            b.max.y,
                            at(k / 3, b.min.z, b.max.z),
                        );
                        let steps = ((to - eye).length() / 40.0) as i32;
                        let behind = (1..steps).any(|s| {
                            let p = eye.lerp(to, f64::from(s) / f64::from(steps));
                            drawn(p.x, p.z) > p.y
                        });
                        assert!(behind, "{map}: {to} can be seen from {eye}");
                    }
                }
            }
            assert!(found > 3, "{map}: only {found} hidden");
        }
    }

    /// The ground close by is finer than the data, but stays within the margins.
    #[test]
    fn the_margins_cover_the_shape_between_the_samples() {
        for map in ["sierra", "nordland", "himalayas"] {
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../data/terrain")
                .join(map);
            let terrain = Terrain::load(&dir).expect("map");
            let low = LowGround::new(&terrain);
            let surface = crate::near::Surface::new(&terrain);
            let tree = LodTree::build_for_terrain(&terrain, 2).expect("tree");
            let node_m = tree.node_size_m(2);
            let (from, side) = (surface.origin_m(), surface.extent_m());
            let (mut below, mut above) = (0.0f64, 0.0f64);
            let n = 1_400;
            for k in 0..n * n {
                let step = |k: i32| (f64::from(k) + 0.37) / f64::from(n) * side;
                let at = from + DVec2::new(step(k % n), step(k / n));
                let h = surface.height_at(at.x, at.y);
                let block = low.around(at, 0);
                if block > f64::NEG_INFINITY {
                    below = below.max(block - h);
                }
                let node = ((at - from) / node_m).as_uvec2();
                if tree.has_node(2, node.x, node.y) {
                    above = above.max(h - tree.node_bounds(2, node.x, node.y).max.y);
                }
            }
            // A pack may move it by another 5 m.
            assert!(below + 5.0 < BELOW_M, "{map}: {below}");
            assert!(above + 5.0 < ABOVE_M, "{map}: {above}");
        }
    }
}
