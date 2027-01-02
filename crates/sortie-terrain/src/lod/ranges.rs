//! Draw descriptors and per-level distance / morph ranges.

use super::LodTree;
use super::grid::{ChunkGrid, QUADRANTS};

/// One node to draw, with the quadrants it covers itself (the rest are
/// covered by finer children or culled).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkDraw {
    /// Level.
    pub level: u32,
    /// Node column.
    pub ix: u32,
    /// Node row.
    pub iz: u32,
    /// Bit `q` set when quadrant `q` (ring order, [`QUADRANTS`]) is drawn.
    pub quadrants: u8,
}

impl ChunkDraw {
    /// Mask with every quadrant set.
    pub const ALL_QUADRANTS: u8 = 0b1111;

    /// Index ranges to draw, as `(first, count)` pairs into
    /// [`ChunkGrid::indices`]. Runs of ring-adjacent quadrants are
    /// merged (the buffer repeats blocks 0 and 1 after block 3), so most masks need
    /// one draw and only diagonal pairs need two.
    pub fn runs(&self) -> impl Iterator<Item = (usize, usize)> {
        let m = self.quadrants & 0b1111;
        let mut runs = [(0usize, 0usize); 2];
        let mut n = 0;
        if m == 0b1111 {
            runs[0] = (ChunkGrid::WHOLE_FIRST, ChunkGrid::WHOLE_INDICES);
            n = 1;
        } else if m != 0 {
            // Start each run at a set quadrant whose ring predecessor is
            // clear; with at most three set there is always such a start.
            for start in 0..4 {
                let prev = (start + 3) % 4;
                if m & (1 << start) != 0 && m & (1 << prev) == 0 {
                    let mut len = 0;
                    while len < 4 && m & (1 << ((start + len) % 4)) != 0 {
                        len += 1;
                    }
                    let q = ChunkGrid::QUADRANT_INDICES;
                    runs[n] = (start * q, len * q);
                    n += 1;
                }
            }
        }
        runs.into_iter().take(n)
    }

    /// True if the point at world X/Z lies in a quadrant this draw covers.
    pub fn covers(&self, tree: &LodTree, x: f64, z: f64) -> bool {
        let o = tree.node_origin(self.level, self.ix, self.iz);
        let s = tree.node_size_m(self.level);
        let (fx, fz) = ((x - o.x) / s, (z - o.y) / s);
        if !(0.0..1.0).contains(&fx) || !(0.0..1.0).contains(&fz) {
            return false;
        }
        let q = QUADRANTS
            .iter()
            .position(|&(qx, qz)| (fx >= 0.5) == (qx == 1) && (fz >= 0.5) == (qz == 1))
            .unwrap_or(0);
        self.quadrants & (1 << q) != 0
    }
}

/// Distance ranges and morph zones per level.
#[derive(Debug, Clone, PartialEq)]
pub struct LodRanges {
    finest: u32,
    range: Vec<f64>,
    morph_start: Vec<f64>,
}

/// Tunables for [`LodRanges`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LodSettings {
    /// Finest level drawn (0 = full heightfield resolution).
    pub finest_level: u32,
    /// Range of the finest level in metres; each coarser level doubles it.
    pub finest_range_m: f64,
    /// Where morphing starts within each level's band, as a fraction from
    /// the previous range to this one (0.7 = the last 30 %).
    pub morph_start_ratio: f64,
}

impl LodRanges {
    /// Ranges for `levels` levels.
    pub fn new(levels: u32, s: &LodSettings) -> Self {
        let finest = s.finest_level.min(levels.saturating_sub(1));
        let mut range = Vec::with_capacity(levels as usize);
        let mut morph_start = Vec::with_capacity(levels as usize);
        for level in 0..levels {
            let r = if level + 1 == levels {
                f64::INFINITY
            } else if level <= finest {
                s.finest_range_m
            } else {
                s.finest_range_m * f64::from(1u32 << (level - finest))
            };
            let prev = if level <= finest {
                0.0
            } else {
                range[level as usize - 1]
            };
            range.push(r);
            morph_start.push(prev + (r - prev) * s.morph_start_ratio);
        }
        Self {
            finest,
            range,
            morph_start,
        }
    }

    /// Ranges for `tree` that are no longer than [`Self::validate`] asks for.
    /// With doubled ranges one steep node of the finest level pushes out every
    /// level; here each band is only as wide as its own steepest node needs.
    pub fn tight(tree: &LodTree, s: &LodSettings) -> Self {
        let mut r = Self::new(tree.levels(), s);
        for level in r.finest.max(tree.built_min_level())..tree.root_level() {
            let k = level as usize;
            let band_m = 1.03 * tree.widest_node_m(level) / s.morph_start_ratio;
            if r.range[k + 1].is_finite() {
                r.range[k + 1] = r.range[k] + band_m;
            }
            r.morph_start[k + 1] = r.range[k] + band_m * s.morph_start_ratio;
        }
        r
    }

    /// The same ranges with still finer chunks ([`crate::near`]) in front of
    /// the finest level, which then starts to morph later, like the others.
    pub fn with_finer(mut self, morph_start_ratio: f64) -> Self {
        let k = self.finest as usize;
        if self.range[k].is_finite() {
            self.morph_start[k] = self.range[k] * (0.5 + 0.5 * morph_start_ratio);
        }
        self
    }

    /// Finest level drawn.
    pub fn finest_level(&self) -> u32 {
        self.finest
    }

    /// Range of `level` in metres (infinite for the root).
    pub fn range_m(&self, level: u32) -> f64 {
        self.range[level as usize]
    }

    /// Morph zone of `level`: `(start, end)` in metres. Infinite for the
    /// root, which has nothing to morph into.
    pub fn morph_zone_m(&self, level: u32) -> (f64, f64) {
        (self.morph_start[level as usize], self.range[level as usize])
    }

    /// Morph factor of a vertex of `level` at `distance_m` from the camera:
    /// 0 = own height, 1 = coarser level's surface.
    pub fn morph(&self, level: u32, distance_m: f64) -> f64 {
        let (start, end) = self.morph_zone_m(level);
        if !end.is_finite() {
            return 0.0;
        }
        ((distance_m - start) / (end - start)).clamp(0.0, 1.0)
    }

    /// Checks the distance conditions behind the no-crack, no-pop guarantee
    /// for every level of `tree`: a node of level `L` reaches at most one
    /// node diagonal beyond `range(L)`, and that distance must still lie
    /// before level `L+1` starts morphing. This also keeps neighbouring
    /// levels within one of each other.
    pub fn validate(&self, tree: &LodTree) -> Result<(), String> {
        let start_level = self.finest.max(tree.built_min_level());
        for level in start_level..tree.root_level() {
            let reach = self.range[level as usize] + tree.widest_node_m(level);
            let next_start = self.morph_start[level as usize + 1];
            if reach > next_start {
                return Err(format!(
                    "level {level}: nodes reach {reach:.0} m but level {} starts morphing at {next_start:.0} m; raise the finest range",
                    level + 1
                ));
            }
        }
        Ok(())
    }
}
