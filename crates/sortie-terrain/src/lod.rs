//! Terrain level of detail: a quadtree of fixed-size chunks drawn from
//! static vertex buffers, with distance-based height morphing and skirts.
//!
//! # Scheme
//!
//! The heightfield (`2^n + 1` samples per side) is cut into square **nodes**
//! of [`CHUNK_CELLS`] cells. Level 0 nodes sample every heightfield point;
//! each coarser level doubles the node size and the sample stride, so every
//! node has the same 33 x 33 vertex grid. The root covers the whole map.
//!
//! Selection follows the distance-range scheme of Strugar's CDLOD (2009): a
//! node of level `L` is drawn where it lies beyond the range of level `L-1`
//! but within the range of level `L`, and each quadrant can be handed to a
//! finer child independently. Ranges double per level.
//!
//! Unlike CDLOD, heights are **baked into static vertex streams** (no vertex
//! texture fetch). Every vertex carries two heights: its own and the height
//! of the next-coarser level's surface at the same point (its **morph
//! target**). The vertex shader blends between them by camera distance,
//! reaching the coarser surface exactly at the level's range. A node
//! therefore turns into its parent's shape before the parent replaces it,
//! which removes popping, and along a border with a coarser neighbour the
//! fine side has already collapsed onto the coarse surface, which removes
//! cracks. [`LodRanges::validate`] checks the distance conditions that make
//! both guarantees hold; skirts hang below every quadrant edge to cover
//! sub-centimetre rounding gaps.
//!
//! Every cell is split along its north-west to south-east diagonal, at every
//! level, so a fully morphed fine cell lies exactly inside one coarse
//! triangle.

mod grid;
mod ranges;
#[cfg(test)]
mod tests;

use glam::{DVec2, DVec3};

use crate::heightfield::Heightfield;

use self::grid::HALF;
pub use self::grid::{CHUNK_CELLS, CHUNK_VERTS, ChunkGrid, GridVertex, NODE_VERTS, QUADRANTS};
pub(crate) use self::grid::{SKIRT_LINES, skirt_line_position};
pub use self::ranges::{ChunkDraw, LodRanges, LodSettings};

/// Precomputed per-node facts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodeInfo {
    /// Lowest vertex height in metres.
    pub min_h_m: f32,
    /// Highest vertex height in metres.
    pub max_h_m: f32,
    /// Largest difference between a vertex's height and its morph target,
    /// in metres (how far the node's shape moves while morphing).
    pub max_morph_m: f32,
    /// Lowest and highest vertex of each quadrant, in the order of
    /// [`QUADRANTS`]; its morph targets lie between them too.
    pub quadrants_m: [[f32; 2]; 4],
}

/// An axis-aligned world-space box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    /// Minimum corner.
    pub min: DVec3,
    /// Maximum corner.
    pub max: DVec3,
}

impl Aabb {
    /// Distance from `p` to the box (zero inside).
    pub fn distance_to(&self, p: DVec3) -> f64 {
        let d = (self.min - p).max(p - self.max).max(DVec3::ZERO);
        d.length()
    }

    /// Length of the box diagonal.
    pub fn diagonal(&self) -> f64 {
        (self.max - self.min).length()
    }
}

/// Which texture set a node or quadrant covers in a nested terrain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeRegion {
    /// Fully inside the high-resolution core (or the only heightfield).
    Core,
    /// Fully outside the core (outer terrain only).
    Outer,
    /// Overlaps both core and outer terrain.
    Straddles,
}

/// Active node grid range for one level of a [`LodTree`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LevelGrid {
    ix0: u32,
    iz0: u32,
    nx: u32,
    nz: u32,
    base: usize,
}

/// The node quadtree over one heightfield, or a high-resolution core nested
/// inside a coarser outer heightfield.
#[derive(Debug, Clone)]
pub struct LodTree {
    levels: u32,
    /// Finest level that actually has built nodes in `nodes`/`heights`.
    built_min_level: u32,
    /// Finest level present across the full map (0 for single-heightfield trees).
    outer_min_level: u32,
    origin_m: DVec2,
    spacing_m: f64,
    min_m: f64,
    quantum_m: f64,
    /// Core world bounds `(min_xz, max_xz)` when built with an outer terrain.
    core_bounds_xz: Option<(DVec2, DVec2)>,
    /// Per-level node grid bounds and base offset into [`Self::nodes`].
    level_grid: Vec<LevelGrid>,
    nodes: Vec<NodeInfo>,
    /// Heights and morph targets, [`NODE_VERTS`] pairs per node, node order.
    heights: Vec<[u16; 2]>,
}

impl LodTree {
    /// Builds the tree and every node's vertex heights over one heightfield.
    /// The heightfield must have `32 * 2^k + 1` samples per side.
    pub fn build(hf: &Heightfield) -> Option<Self> {
        Self::build_from(hf, 0)
    }

    /// Builds a single-heightfield tree starting from `min_level` (skipping
    /// finer levels that the active tier never draws).
    pub fn build_from(hf: &Heightfield, min_level: u32) -> Option<Self> {
        let cells = hf.size() - 1;
        if cells < CHUNK_CELLS || !cells.is_power_of_two() {
            return None;
        }
        let levels = (cells / CHUNK_CELLS).trailing_zeros() + 1;
        let built_min = min_level.min(levels - 1);
        let mut level_grid = Vec::with_capacity(levels as usize);
        let mut count = 0usize;
        for level in 0..levels {
            let n = if level < built_min {
                0
            } else {
                cells / (CHUNK_CELLS << level)
            };
            level_grid.push(LevelGrid {
                ix0: 0,
                iz0: 0,
                nx: n,
                nz: n,
                base: count,
            });
            count += (n as usize) * (n as usize);
        }
        let mut nodes = Vec::with_capacity(count);
        let mut heights = Vec::with_capacity(count * NODE_VERTS as usize);
        let mut scratch = Vec::with_capacity(NODE_VERTS as usize);
        for level in built_min..levels {
            let g = level_grid[level as usize];
            for iz in 0..g.nz {
                for ix in 0..g.nx {
                    let info = node_heights(hf, levels, level, level, ix, iz, &mut scratch);
                    nodes.push(info);
                    heights.extend_from_slice(&scratch);
                }
            }
        }
        Some(Self {
            levels,
            built_min_level: built_min,
            outer_min_level: 0,
            origin_m: hf.origin_m(),
            spacing_m: hf.spacing_m(),
            min_m: hf.min_m(),
            quantum_m: hf.quantum_m(),
            core_bounds_xz: None,
            level_grid,
            nodes,
            heights,
        })
    }

    /// Builds one nested quadtree covering `outer` everywhere and `core` at
    /// finer levels inside the core square. Both heightfields must share the
    /// same `min_m`/`max_m`, `outer.spacing_m() / core.spacing_m()` must be a
    /// power of two `>= 2`, and `core` must align with node borders at the
    /// outer finest level.
    pub fn build_nested(core: &Heightfield, outer: &Heightfield) -> Option<Self> {
        Self::build_nested_from(core, outer, 0)
    }

    /// As [`Self::build_nested`], skipping levels finer than `min_level` so
    /// lower tiers (e.g. Potato with `min_level = 2`) do not build or upload
    /// unused vertex blocks.
    pub fn build_nested_from(
        core: &Heightfield,
        outer: &Heightfield,
        min_level: u32,
    ) -> Option<Self> {
        let core_cells = core.size() - 1;
        let outer_cells = outer.size() - 1;
        if core_cells < CHUNK_CELLS
            || !core_cells.is_power_of_two()
            || outer_cells < CHUNK_CELLS
            || !outer_cells.is_power_of_two()
        {
            return None;
        }
        if (core.min_m() - outer.min_m()).abs() > 1e-9
            || (core.max_m() - outer.max_m()).abs() > 1e-9
        {
            return None;
        }
        let ratio_f = outer.spacing_m() / core.spacing_m();
        let ratio = ratio_f.round() as u32;
        if ratio < 2 || !ratio.is_power_of_two() || (ratio_f - f64::from(ratio)).abs() > 1e-6 {
            return None;
        }
        let outer_min_level = ratio.trailing_zeros();
        let total_cells = outer_cells.checked_mul(ratio)?;
        if total_cells < core_cells {
            return None;
        }
        let levels = (total_cells / CHUNK_CELLS).trailing_zeros() + 1;
        let built_min = min_level.min(levels - 1);

        // Core north-west offset in virtual finest-level (core) cells.
        let off_f = (core.origin_m() - outer.origin_m()) / core.spacing_m();
        let off_x = off_f.x.round() as i64;
        let off_z = off_f.y.round() as i64;
        if (off_f.x - off_x as f64).abs() > 1e-4 || (off_f.y - off_z as f64).abs() > 1e-4 {
            return None;
        }
        if off_x < 0 || off_z < 0 {
            return None;
        }
        let (off_x, off_z) = (off_x as u32, off_z as u32);
        if off_x + core_cells > total_cells || off_z + core_cells > total_cells {
            return None;
        }
        // Core must sit on exact node borders at every core-only level
        // (0..outer_min_level) and at outer_min_level itself.
        let align_cells = CHUNK_CELLS << outer_min_level;
        if !off_x.is_multiple_of(align_cells)
            || !off_z.is_multiple_of(align_cells)
            || !core_cells.is_multiple_of(align_cells)
        {
            return None;
        }

        let mut level_grid = Vec::with_capacity(levels as usize);
        let mut count = 0usize;
        for level in 0..levels {
            let (ix0, iz0, nx, nz) = if level < built_min {
                (0, 0, 0, 0)
            } else if level < outer_min_level {
                let node_cells = CHUNK_CELLS << level;
                (
                    off_x / node_cells,
                    off_z / node_cells,
                    core_cells / node_cells,
                    core_cells / node_cells,
                )
            } else {
                let n = total_cells / (CHUNK_CELLS << level);
                (0, 0, n, n)
            };
            level_grid.push(LevelGrid {
                ix0,
                iz0,
                nx,
                nz,
                base: count,
            });
            count += (nx as usize) * (nz as usize);
        }

        let mut nodes = Vec::with_capacity(count);
        let mut heights = Vec::with_capacity(count * NODE_VERTS as usize);
        let mut scratch = Vec::with_capacity(NODE_VERTS as usize);
        for level in built_min..levels {
            let g = level_grid[level as usize];
            if level < outer_min_level {
                for lz in 0..g.nz {
                    for lx in 0..g.nx {
                        let info = node_heights(core, levels, level, level, lx, lz, &mut scratch);
                        nodes.push(info);
                        heights.extend_from_slice(&scratch);
                    }
                }
            } else {
                let outer_level = level - outer_min_level;
                for iz in 0..g.nz {
                    for ix in 0..g.nx {
                        let info =
                            node_heights(outer, levels, level, outer_level, ix, iz, &mut scratch);
                        nodes.push(info);
                        heights.extend_from_slice(&scratch);
                    }
                }
            }
        }

        let core_min = core.origin_m();
        let core_max = core_min + DVec2::splat(core.extent_m());
        Some(Self {
            levels,
            built_min_level: built_min,
            outer_min_level,
            origin_m: outer.origin_m(),
            spacing_m: core.spacing_m(),
            min_m: core.min_m(),
            quantum_m: core.quantum_m(),
            core_bounds_xz: Some((core_min, core_max)),
            level_grid,
            nodes,
            heights,
        })
    }

    /// Builds a tree for `terrain` (nested when `terrain.outer` is present,
    /// single-heightfield otherwise), skipping levels finer than `min_level`.
    pub fn build_for_terrain(terrain: &crate::Terrain, min_level: u32) -> Option<Self> {
        match &terrain.outer {
            Some(outer) => {
                Self::build_nested_from(&terrain.heightfield, &outer.heightfield, min_level)
            }
            None => Self::build_from(&terrain.heightfield, min_level),
        }
    }

    /// Number of levels; the root is level `levels() - 1`.
    pub fn levels(&self) -> u32 {
        self.levels
    }

    /// Finest level that has built vertex data in this tree.
    pub fn built_min_level(&self) -> u32 {
        self.built_min_level
    }

    /// Finest level covering the whole map (0 for a single-heightfield tree).
    pub fn outer_min_level(&self) -> u32 {
        self.outer_min_level
    }

    /// The root level.
    pub fn root_level(&self) -> u32 {
        self.levels - 1
    }

    /// True if node `(level, ix, iz)` exists in this tree.
    pub fn has_node(&self, level: u32, ix: u32, iz: u32) -> bool {
        let Some(g) = self.level_grid.get(level as usize) else {
            return false;
        };
        ix >= g.ix0 && ix < g.ix0 + g.nx && iz >= g.iz0 && iz < g.iz0 + g.nz
    }

    /// Active `(ix_range, iz_range)` of nodes present at `level`.
    pub fn level_node_range(&self, level: u32) -> (std::ops::Range<u32>, std::ops::Range<u32>) {
        let g = self.level_grid[level as usize];
        (g.ix0..g.ix0 + g.nx, g.iz0..g.iz0 + g.nz)
    }

    /// Total number of nodes over all levels.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Flat index of node `(level, ix, iz)` (also its vertex block number).
    pub fn node_index(&self, level: u32, ix: u32, iz: u32) -> usize {
        let g = self.level_grid[level as usize];
        debug_assert!(ix >= g.ix0 && ix < g.ix0 + g.nx && iz >= g.iz0 && iz < g.iz0 + g.nz);
        g.base + ((iz - g.iz0) * g.nx + (ix - g.ix0)) as usize
    }

    /// Which texture set node `(level, ix, iz)` belongs to.
    pub fn node_region(&self, level: u32, ix: u32, iz: u32) -> NodeRegion {
        let o = self.node_origin(level, ix, iz);
        let s = self.node_size_m(level);
        self.rect_region(o, o + DVec2::splat(s))
    }

    /// Which texture set quadrant `q` (ring order) of node `(level, ix, iz)` belongs to.
    pub fn quadrant_region(&self, level: u32, ix: u32, iz: u32, q: usize) -> NodeRegion {
        let o = self.node_origin(level, ix, iz);
        let half = self.node_size_m(level) * 0.5;
        let (qx, qz) = QUADRANTS[q];
        let min = o + DVec2::new(f64::from(qx) * half, f64::from(qz) * half);
        self.rect_region(min, min + DVec2::splat(half))
    }

    fn rect_region(&self, min: DVec2, max: DVec2) -> NodeRegion {
        let Some((cmin, cmax)) = self.core_bounds_xz else {
            return NodeRegion::Core;
        };
        const EPS: f64 = 1e-3;
        if min.x >= cmin.x - EPS
            && min.y >= cmin.y - EPS
            && max.x <= cmax.x + EPS
            && max.y <= cmax.y + EPS
        {
            NodeRegion::Core
        } else if max.x <= cmin.x + EPS
            || max.y <= cmin.y + EPS
            || min.x >= cmax.x - EPS
            || min.y >= cmax.y - EPS
        {
            NodeRegion::Outer
        } else {
            NodeRegion::Straddles
        }
    }

    /// Facts about a node.
    pub fn node(&self, level: u32, ix: u32, iz: u32) -> &NodeInfo {
        &self.nodes[self.node_index(level, ix, iz)]
    }

    /// Height and morph-target pairs for every node, [`NODE_VERTS`] per node
    /// in [`Self::node_index`] order: the GPU vertex stream.
    pub fn vertex_heights(&self) -> &[[u16; 2]] {
        &self.heights
    }

    /// Cell size at `level` in metres.
    pub fn cell_size_m(&self, level: u32) -> f64 {
        self.spacing_m * f64::from(1u32 << level)
    }

    /// Node side length at `level` in metres.
    pub fn node_size_m(&self, level: u32) -> f64 {
        self.cell_size_m(level) * f64::from(CHUNK_CELLS)
    }

    /// World X/Z of node `(level, ix, iz)`'s north-west corner.
    pub fn node_origin(&self, level: u32, ix: u32, iz: u32) -> DVec2 {
        self.origin_m + DVec2::new(f64::from(ix), f64::from(iz)) * self.node_size_m(level)
    }

    /// Longest diagonal of a node of `level`, height included, metres.
    pub fn widest_node_m(&self, level: u32) -> f64 {
        let (xs, zs) = self.level_node_range(level);
        zs.flat_map(|iz| xs.clone().map(move |ix| (ix, iz)))
            .map(|(ix, iz)| self.node_bounds(level, ix, iz).diagonal())
            .fold(0.0, f64::max)
    }

    /// World bounds of a node.
    pub fn node_bounds(&self, level: u32, ix: u32, iz: u32) -> Aabb {
        let o = self.node_origin(level, ix, iz);
        let s = self.node_size_m(level);
        let n = self.node(level, ix, iz);
        Aabb {
            min: DVec3::new(o.x, f64::from(n.min_h_m), o.y),
            max: DVec3::new(o.x + s, f64::from(n.max_h_m), o.y + s),
        }
    }

    /// Bounds of quadrant `q` (ring order) of a node.
    fn quadrant_bounds(&self, level: u32, ix: u32, iz: u32, q: usize) -> Aabb {
        let mut b = self.node_bounds(level, ix, iz);
        let half = self.node_size_m(level) * 0.5;
        let (qx, qz) = QUADRANTS[q];
        b.min.x += f64::from(qx) * half;
        b.min.z += f64::from(qz) * half;
        b.max.x = b.min.x + half;
        b.max.z = b.min.z + half;
        let [low, high] = self.node(level, ix, iz).quadrants_m[q];
        b.min.y = f64::from(low);
        b.max.y = f64::from(high);
        b
    }

    /// Leaves out the quadrants of `draw` that `visible` rejects.
    pub fn trim(&self, draw: &mut ChunkDraw, visible: &mut dyn FnMut(&Aabb) -> bool) {
        for q in 0..4 {
            if draw.quadrants & (1 << q) != 0
                && !visible(&self.quadrant_bounds(draw.level, draw.ix, draw.iz, q))
            {
                draw.quadrants &= !(1 << q);
            }
        }
    }

    /// Height of the quantisation zero, in metres.
    pub fn height_offset_m(&self) -> f64 {
        self.min_m
    }

    /// Metres per height step.
    pub fn height_quantum_m(&self) -> f64 {
        self.quantum_m
    }

    /// Selects the nodes to draw for a camera at `camera` (world metres),
    /// appending them to `out` (cleared first). `visible` decides whether a
    /// box can be seen (frustum culling); boxes it rejects are skipped.
    pub fn select(
        &self,
        camera: DVec3,
        ranges: &LodRanges,
        visible: &mut dyn FnMut(&Aabb) -> bool,
        out: &mut Vec<ChunkDraw>,
    ) {
        out.clear();
        let root = self.root_level();
        // The root's range is unbounded, so the whole map is always covered.
        self.select_node(root, 0, 0, camera, ranges, visible, out);
    }

    /// Returns true when the node's area has been handled (drawn or culled),
    /// false when it lies beyond this level's range and the parent must draw
    /// it.
    #[allow(clippy::too_many_arguments)]
    fn select_node(
        &self,
        level: u32,
        ix: u32,
        iz: u32,
        camera: DVec3,
        ranges: &LodRanges,
        visible: &mut dyn FnMut(&Aabb) -> bool,
        out: &mut Vec<ChunkDraw>,
    ) -> bool {
        let bounds = self.node_bounds(level, ix, iz);
        let dist = bounds.distance_to(camera);
        if dist > ranges.range_m(level) {
            return false;
        }
        if !visible(&bounds) {
            return true;
        }
        let finest = ranges
            .finest_level()
            .max(self.built_min_level)
            .min(self.root_level());
        if level <= finest || dist > ranges.range_m(level - 1) {
            out.push(ChunkDraw {
                level,
                ix,
                iz,
                quadrants: ChunkDraw::ALL_QUADRANTS,
            });
            return true;
        }
        // In a nested tree, outer nodes at `outer_min_level` have no children
        // outside the core; draw them directly even when the camera is close.
        let any_child = QUADRANTS
            .iter()
            .any(|&(qx, qz)| self.has_node(level - 1, ix * 2 + qx, iz * 2 + qz));
        if !any_child {
            out.push(ChunkDraw {
                level,
                ix,
                iz,
                quadrants: ChunkDraw::ALL_QUADRANTS,
            });
            return true;
        }
        let mut own = 0u8;
        for (q, &(qx, qz)) in QUADRANTS.iter().enumerate() {
            let (cx, cz) = (ix * 2 + qx, iz * 2 + qz);
            let handled = if self.has_node(level - 1, cx, cz) {
                self.select_node(level - 1, cx, cz, camera, ranges, visible, out)
            } else {
                false
            };
            if !handled && visible(&self.quadrant_bounds(level, ix, iz, q)) {
                own |= 1 << q;
            }
        }
        if own != 0 {
            out.push(ChunkDraw {
                level,
                ix,
                iz,
                quadrants: own,
            });
        }
        true
    }

    /// The height a drawn node shows at world X/Z for a camera at `camera`,
    /// computed exactly as the vertex shader does (morph by vertex distance,
    /// then interpolation on the node's triangles). For tests and tools.
    pub fn rendered_height(
        &self,
        draw: &ChunkDraw,
        ranges: &LodRanges,
        camera: DVec3,
        x: f64,
        z: f64,
    ) -> f64 {
        let level = draw.level;
        let o = self.node_origin(level, draw.ix, draw.iz);
        let cell = self.cell_size_m(level);
        let gx = ((x - o.x) / cell).clamp(0.0, f64::from(CHUNK_CELLS));
        let gz = ((z - o.y) / cell).clamp(0.0, f64::from(CHUNK_CELLS));
        let i = gx.floor().min(f64::from(CHUNK_CELLS - 1));
        let j = gz.floor().min(f64::from(CHUNK_CELLS - 1));
        let (u, v) = (gx - i, gz - j);
        let (i, j) = (i as u32, j as u32);
        let base = self.node_index(level, draw.ix, draw.iz) * NODE_VERTS as usize;
        let h = |ii: u32, jj: u32| {
            let [q, qm] = self.heights[base + (jj * CHUNK_VERTS + ii) as usize];
            let h0 = self.min_m + f64::from(q) * self.quantum_m;
            let hm = self.min_m + f64::from(qm) * self.quantum_m;
            let p = DVec3::new(o.x + f64::from(ii) * cell, h0, o.y + f64::from(jj) * cell);
            let m = ranges.morph(level, p.distance(camera));
            h0 + (hm - h0) * m
        };
        let (ha, hb, hc, hd) = (h(i, j), h(i + 1, j), h(i, j + 1), h(i + 1, j + 1));
        if u >= v {
            ha + (hb - ha) * u + (hd - hb) * v
        } else {
            ha + (hc - ha) * v + (hd - hc) * u
        }
    }
}

/// Builds one node's height pairs into `out` and returns its facts.
/// `tree_level` is the level in the full quadtree (used to detect the root);
/// `hf_level` is the sample-stride exponent within `hf` (`0` = every sample).
fn node_heights(
    hf: &Heightfield,
    levels: u32,
    tree_level: u32,
    hf_level: u32,
    ix: u32,
    iz: u32,
    out: &mut Vec<[u16; 2]>,
) -> NodeInfo {
    out.clear();
    let stride = 1i64 << hf_level;
    let x0 = i64::from(ix * CHUNK_CELLS) * stride;
    let z0 = i64::from(iz * CHUNK_CELLS) * stride;
    let q = |i: i64, j: i64| hf.sample(x0 + i * stride, z0 + j * stride);
    let avg = |a: u16, b: u16| ((u32::from(a) + u32::from(b)).div_ceil(2)) as u16;
    let is_root = tree_level + 1 == levels;
    let (mut lo, mut hi, mut morph) = (u16::MAX, 0u16, 0u16);
    for j in 0..i64::from(CHUNK_VERTS) {
        for i in 0..i64::from(CHUNK_VERTS) {
            let h = q(i, j);
            // The coarser level's surface at this vertex: the vertex itself
            // where it survives, else the midpoint of the coarse edge or
            // NW-SE diagonal it lies on.
            let target = if is_root {
                h
            } else {
                match (i % 2 == 1, j % 2 == 1) {
                    (false, false) => h,
                    (true, false) => avg(q(i - 1, j), q(i + 1, j)),
                    (false, true) => avg(q(i, j - 1), q(i, j + 1)),
                    (true, true) => avg(q(i - 1, j - 1), q(i + 1, j + 1)),
                }
            };
            lo = lo.min(h);
            hi = hi.max(h);
            morph = morph.max(h.abs_diff(target));
            out.push([h, target]);
        }
    }
    for line in 0..SKIRT_LINES {
        for t in 0..CHUNK_VERTS {
            let (i, j) = skirt_line_position(line, t);
            out.push(out[(j * CHUNK_VERTS + i) as usize]);
        }
    }
    let half = i64::from(HALF);
    let quadrants_m = QUADRANTS.map(|(qx, qz)| {
        let (i0, j0) = (i64::from(qx) * half, i64::from(qz) * half);
        let (mut lo, mut hi) = (u16::MAX, 0u16);
        for j in j0..=j0 + half {
            for i in i0..=i0 + half {
                let h = out[(j * i64::from(CHUNK_VERTS) + i) as usize][0];
                (lo, hi) = (lo.min(h), hi.max(h));
            }
        }
        [lo, hi].map(|h| hf.dequantise(h) as f32)
    });
    NodeInfo {
        quadrants_m,
        min_h_m: hf.dequantise(lo) as f32,
        max_h_m: hf.dequantise(hi) as f32,
        max_morph_m: (f64::from(morph) * hf.quantum_m()) as f32,
    }
}
