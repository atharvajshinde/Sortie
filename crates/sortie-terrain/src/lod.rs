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
//! texture fetch, PLAN.md §5.3.3). Every vertex carries two heights: its own
//! and the height of the next-coarser level's surface at the same point (its
//! **morph target**). The vertex shader blends between them by camera
//! distance, reaching the coarser surface exactly at the level's range. A
//! node therefore turns into its parent's shape before the parent replaces
//! it, which removes popping, and along a border with a coarser neighbour the
//! fine side has already collapsed onto the coarse surface, which removes
//! cracks. [`LodRanges::validate`] checks the distance conditions that make
//! both guarantees hold; skirts hang below every quadrant edge to cover
//! sub-centimetre rounding gaps.
//!
//! Every cell is split along its north-west to south-east diagonal, at every
//! level, so a fully morphed fine cell lies exactly inside one coarse
//! triangle.

use glam::{DVec2, DVec3};

use crate::heightfield::Heightfield;

/// Cells per node side.
pub const CHUNK_CELLS: u32 = 32;
/// Vertices per node side.
pub const CHUNK_VERTS: u32 = CHUNK_CELLS + 1;
/// Grid vertices per node (without skirts).
const GRID_VERTS: u32 = CHUNK_VERTS * CHUNK_VERTS;
/// Skirt lines: the four node edges plus the middle row and column, which
/// border the quadrants.
pub(crate) const SKIRT_LINES: u32 = 6;
/// Vertices per node including skirts.
pub const NODE_VERTS: u32 = GRID_VERTS + SKIRT_LINES * CHUNK_VERTS;
/// Half a node side, in cells: one quadrant.
const HALF: u32 = CHUNK_CELLS / 2;

/// Skirt line indices.
const LINE_NORTH: u32 = 0;
const LINE_SOUTH: u32 = 1;
const LINE_WEST: u32 = 2;
const LINE_EAST: u32 = 3;
const LINE_MID_ROW: u32 = 4;
const LINE_MID_COL: u32 = 5;

/// Quadrants in ring order (north-west, north-east, south-east, south-west)
/// as `(qx, qz)` offsets. Ring order makes any run of neighbouring quadrants
/// contiguous in the index buffer (which repeats the first two quadrants
/// at the end, so a run of three starting at the last quadrant still fits).
pub const QUADRANTS: [(u32, u32); 4] = [(0, 0), (1, 0), (1, 1), (0, 1)];

/// One vertex of the shared node grid: grid X, grid Z (0..=32) and a skirt
/// flag (1 for skirt vertices).
pub type GridVertex = [u8; 4];

/// Topology shared by every node: grid vertices and the index buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkGrid {
    /// [`NODE_VERTS`] grid vertices.
    pub vertices: Vec<GridVertex>,
    /// Triangle-list indices: quadrants in ring order, then the first two
    /// quadrants again, each block [`ChunkGrid::QUADRANT_INDICES`] long. Last
    /// all four once more, without the skirts between them.
    pub indices: Vec<u16>,
}

impl ChunkGrid {
    /// Indices per quadrant block: surface plus four skirts.
    pub const QUADRANT_INDICES: usize = (HALF * HALF * 6 + 4 * HALF * 6) as usize;
    /// Indices of a whole node: surface plus the skirts along its border.
    pub const WHOLE_INDICES: usize = (4 * HALF * HALF * 6 + 8 * HALF * 6) as usize;
    /// Where those begin.
    const WHOLE_FIRST: usize = 6 * Self::QUADRANT_INDICES;

    /// Builds the shared grid.
    pub fn new() -> Self {
        let mut vertices = Vec::with_capacity(NODE_VERTS as usize);
        for j in 0..CHUNK_VERTS {
            for i in 0..CHUNK_VERTS {
                vertices.push([i as u8, j as u8, 0, 0]);
            }
        }
        for line in 0..SKIRT_LINES {
            for t in 0..CHUNK_VERTS {
                let (i, j) = skirt_line_position(line, t);
                vertices.push([i as u8, j as u8, 1, 0]);
            }
        }
        let mut blocks: Vec<Vec<u16>> = QUADRANTS
            .iter()
            .map(|&(qx, qz)| quadrant_indices(qx, qz))
            .collect();
        let first_two = [blocks[0].clone(), blocks[1].clone()];
        blocks.extend(first_two);
        let mut whole = Vec::with_capacity(Self::WHOLE_INDICES);
        let inside = |k: u16| {
            let line = u32::from(k).checked_sub(GRID_VERTS);
            line.is_some_and(|k| k / CHUNK_VERTS >= LINE_MID_ROW.min(LINE_MID_COL))
        };
        for t in blocks[..4].iter().flat_map(|b| b.as_chunks::<3>().0) {
            if !t.iter().any(|&k| inside(k)) {
                whole.extend_from_slice(t);
            }
        }
        blocks.push(whole);
        Self {
            vertices,
            indices: blocks.concat(),
        }
    }
}

impl Default for ChunkGrid {
    fn default() -> Self {
        Self::new()
    }
}

/// Grid position of point `t` along skirt line `line`.
pub(crate) fn skirt_line_position(line: u32, t: u32) -> (u32, u32) {
    match line {
        LINE_NORTH => (t, 0),
        LINE_SOUTH => (t, CHUNK_CELLS),
        LINE_WEST => (0, t),
        LINE_EAST => (CHUNK_CELLS, t),
        LINE_MID_ROW => (t, HALF),
        _ => (HALF, t),
    }
}

fn grid_index(i: u32, j: u32) -> u16 {
    (j * CHUNK_VERTS + i) as u16
}

fn skirt_index(line: u32, t: u32) -> u16 {
    (GRID_VERTS + line * CHUNK_VERTS + t) as u16
}

fn quadrant_indices(qx: u32, qz: u32) -> Vec<u16> {
    let (i0, j0) = (qx * HALF, qz * HALF);
    let mut out = Vec::with_capacity(ChunkGrid::QUADRANT_INDICES);
    for j in j0..j0 + HALF {
        for i in i0..i0 + HALF {
            let a = grid_index(i, j);
            let b = grid_index(i + 1, j);
            let c = grid_index(i, j + 1);
            let d = grid_index(i + 1, j + 1);
            // Counter-clockwise seen from above, split along a-d (NW-SE).
            out.extend_from_slice(&[a, c, d, a, d, b]);
        }
    }
    // Skirts: for an edge walked a -> b with "outward x down" pointing away
    // from the quadrant, triangles (a, b, b') and (a, b', a') face outwards.
    let north = if qz == 0 { LINE_NORTH } else { LINE_MID_ROW };
    let south = if qz == 0 { LINE_MID_ROW } else { LINE_SOUTH };
    let west = if qx == 0 { LINE_WEST } else { LINE_MID_COL };
    let east = if qx == 0 { LINE_MID_COL } else { LINE_EAST };
    let mut skirt = |a: (u16, u16), b: (u16, u16)| {
        // (grid index, skirt index) pairs.
        out.extend_from_slice(&[a.0, b.0, b.1, a.0, b.1, a.1]);
    };
    for k in 0..HALF {
        // North edge, walked towards +X (outward is -Z).
        let (ia, ib) = (i0 + k, i0 + k + 1);
        skirt(
            (grid_index(ia, j0), skirt_index(north, ia)),
            (grid_index(ib, j0), skirt_index(north, ib)),
        );
        // South edge, walked towards -X (outward is +Z).
        let (ia, ib) = (i0 + k + 1, i0 + k);
        let js = j0 + HALF;
        skirt(
            (grid_index(ia, js), skirt_index(south, ia)),
            (grid_index(ib, js), skirt_index(south, ib)),
        );
        // West edge, walked towards -Z (outward is -X).
        let (ja, jb) = (j0 + k + 1, j0 + k);
        skirt(
            (grid_index(i0, ja), skirt_index(west, ja)),
            (grid_index(i0, jb), skirt_index(west, jb)),
        );
        // East edge, walked towards +Z (outward is +X).
        let (ja, jb) = (j0 + k, j0 + k + 1);
        let ie = i0 + HALF;
        skirt(
            (grid_index(ie, ja), skirt_index(east, ja)),
            (grid_index(ie, jb), skirt_index(east, jb)),
        );
    }
    out
}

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

    /// Virtual nodes per side at `level` across the whole map.
    pub fn nodes_per_side(&self, level: u32) -> u32 {
        1 << (self.root_level() - level)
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
            let (xs, zs) = tree.level_node_range(level);
            let mut diag: f64 = 0.0;
            for iz in zs {
                for ix in xs.clone() {
                    diag = diag.max(tree.node_bounds(level, ix, iz).diagonal());
                }
            }
            let reach = self.range[level as usize] + diag;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::noise::Fractal;

    /// A 257 x 257 hilly test heightfield (4 levels), 20 m spacing.
    fn hills() -> Heightfield {
        let n = 257u32;
        let f = Fractal::fbm(5);
        let h: Vec<f32> = (0..n * n)
            .map(|k| {
                let (x, z) = (f64::from(k % n), f64::from(k / n));
                150.0 + 120.0 * f.sample(4, x / 40.0, z / 40.0)
            })
            .collect();
        Heightfield::from_heights(n, 20.0, DVec2::splat(-2560.0), 0.0, 400.0, &h).expect("valid")
    }

    fn settings() -> LodSettings {
        LodSettings {
            finest_level: 0,
            finest_range_m: 1400.0,
            morph_start_ratio: 0.7,
        }
    }

    #[test]
    fn grid_topology() {
        let g = ChunkGrid::new();
        assert_eq!(g.vertices.len(), NODE_VERTS as usize);
        assert_eq!(
            g.indices.len(),
            ChunkGrid::WHOLE_FIRST + ChunkGrid::WHOLE_INDICES
        );
        assert!(g.indices.iter().all(|&i| u32::from(i) < NODE_VERTS));
        // The repeated blocks equal the first two.
        let q = ChunkGrid::QUADRANT_INDICES;
        assert_eq!(g.indices[..2 * q], g.indices[4 * q..6 * q]);
    }

    #[test]
    fn a_whole_node_is_its_quadrants_without_the_skirts_between_them() {
        let g = ChunkGrid::new();
        let whole = &g.indices[ChunkGrid::WHOLE_FIRST..];
        let on_border = |k: u16| {
            let [i, j, ..] = g.vertices[usize::from(k)].map(u32::from);
            i == 0 || j == 0 || i == CHUNK_CELLS || j == CHUNK_CELLS
        };
        let skirt = |t: &&[u16; 3]| t.iter().any(|&k| g.vertices[usize::from(k)][2] == 1);
        let tris = whole.as_chunks::<3>().0;
        assert_eq!(
            tris.iter().filter(|t| !skirt(t)).count(),
            (CHUNK_CELLS * CHUNK_CELLS * 2) as usize
        );
        let skirts: Vec<_> = tris.iter().filter(skirt).collect();
        assert_eq!(skirts.len(), (4 * CHUNK_CELLS * 2) as usize);
        assert!(skirts.iter().all(|t| t.iter().all(|&k| on_border(k))));
    }

    #[test]
    fn surface_faces_up_and_skirts_face_out_of_their_quadrant() {
        let g = ChunkGrid::new();
        let pos = |k: u16| {
            let v = g.vertices[k as usize];
            DVec3::new(f64::from(v[0]), -f64::from(v[2]), f64::from(v[1]))
        };
        let q = ChunkGrid::QUADRANT_INDICES;
        for (block, &(qx, qz)) in QUADRANTS.iter().enumerate() {
            let centre = DVec3::new(
                (f64::from(qx) + 0.5) * f64::from(HALF),
                0.0,
                (f64::from(qz) + 0.5) * f64::from(HALF),
            );
            for tri in g.indices[block * q..(block + 1) * q].as_chunks::<3>().0 {
                let [a, b, c] = tri.map(pos);
                let n = (b - a).cross(c - a);
                let skirt = tri.iter().any(|&k| g.vertices[k as usize][2] == 1);
                if skirt {
                    // Outward: away from the quadrant centre, horizontal.
                    let mid = (a + b + c) / 3.0;
                    let out = DVec3::new(mid.x - centre.x, 0.0, mid.z - centre.z);
                    assert!(n.dot(out) > 0.0, "skirt faces inwards in quadrant {block}");
                    assert!(n.y.abs() < 1e-9);
                } else {
                    assert!(n.y > 0.0, "surface triangle faces down");
                }
            }
        }
    }

    #[test]
    fn tree_shape_and_morph_targets() {
        let hf = hills();
        let tree = LodTree::build(&hf).expect("valid size");
        assert_eq!(tree.levels(), 4);
        assert_eq!(tree.node_count(), 64 + 16 + 4 + 1);
        assert_eq!(
            tree.vertex_heights().len(),
            tree.node_count() * NODE_VERTS as usize
        );
        // Level 0 vertices sample the heightfield directly; even vertices
        // are their own morph target.
        let block = &tree.vertex_heights()[tree.node_index(0, 2, 3) * NODE_VERTS as usize..];
        let v = block[(4 * CHUNK_VERTS + 6) as usize];
        assert_eq!(v[0], hf.sample(2 * 32 + 6, 3 * 32 + 4));
        assert_eq!(v[0], v[1]);
        // The root does not morph.
        let root = tree.node(3, 0, 0);
        assert_eq!(root.max_morph_m, 0.0);
        assert!(tree.node(0, 0, 0).max_morph_m > 0.0);
        // Skirt vertices copy their edge vertex.
        let skirt = block[(GRID_VERTS + LINE_EAST * CHUNK_VERTS + 7) as usize];
        assert_eq!(skirt, block[(7 * CHUNK_VERTS + 32) as usize]);
        // Bounds contain every vertex.
        for (k, info) in tree.nodes.iter().enumerate() {
            let hs = &tree.vertex_heights()[k * NODE_VERTS as usize..(k + 1) * NODE_VERTS as usize];
            for &[h, _] in hs {
                let m = hf.dequantise(h) as f32;
                assert!(m >= info.min_h_m - 1e-3 && m <= info.max_h_m + 1e-3);
            }
        }
        assert!(
            LodTree::build(
                &Heightfield::from_heights(5, 1.0, DVec2::ZERO, 0.0, 1.0, &[0.0; 25])
                    .expect("valid")
            )
            .is_none()
        );
    }

    #[test]
    fn morph_ranges() {
        let r = LodRanges::new(4, &settings());
        assert_eq!(r.range_m(0), 1400.0);
        assert_eq!(r.range_m(2), 5600.0);
        assert!(r.range_m(3).is_infinite());
        assert_eq!(r.morph(0, 0.0), 0.0);
        // The zone starts at 0.7 * 1400 = 980 m.
        assert_eq!(r.morph(0, 979.0), 0.0);
        assert!((r.morph(0, 1190.0) - 0.5).abs() < 1e-9);
        assert_eq!(r.morph(0, 1400.0), 1.0);
        assert_eq!(r.morph(3, 1e9), 0.0);
        let coarse = LodRanges::new(
            4,
            &LodSettings {
                finest_level: 1,
                ..settings()
            },
        );
        assert_eq!(coarse.range_m(0), 1400.0);
        assert_eq!(coarse.range_m(1), 1400.0);
        assert_eq!(coarse.range_m(2), 2800.0);
    }

    #[test]
    fn validation_rejects_short_ranges() {
        let tree = LodTree::build(&hills()).expect("valid");
        assert!(LodRanges::new(4, &settings()).validate(&tree).is_ok());
        let short = LodSettings {
            finest_range_m: 600.0,
            ..settings()
        };
        assert!(LodRanges::new(4, &short).validate(&tree).is_err());
    }

    #[test]
    fn runs_merge_ring_neighbours() {
        let runs = |m: u8| {
            ChunkDraw {
                level: 0,
                ix: 0,
                iz: 0,
                quadrants: m,
            }
            .runs()
            .map(|(first, count)| {
                let q = ChunkGrid::QUADRANT_INDICES;
                assert_eq!((first % q, count % q), (0, 0));
                (first / q, count / q)
            })
            .collect::<Vec<_>>()
        };
        assert_eq!(runs(0b0001), vec![(0, 1)]);
        assert_eq!(runs(0b0011), vec![(0, 2)]);
        assert_eq!(runs(0b1001), vec![(3, 2)]);
        assert_eq!(runs(0b1101), vec![(2, 3)]);
        assert_eq!(runs(0b0101), vec![(0, 1), (2, 1)]);
        assert_eq!(runs(0), vec![]);
        assert_eq!(runs(0b1011), vec![(3, 3)]);
    }

    /// Every mask's runs stay inside the index buffer and draw exactly the
    /// quadrants in the mask, once each.
    #[test]
    fn runs_fit_the_index_buffer() {
        let q = ChunkGrid::QUADRANT_INDICES;
        let blocks = ChunkGrid::WHOLE_FIRST / q;
        let whole = ChunkDraw {
            level: 0,
            ix: 0,
            iz: 0,
            quadrants: ChunkDraw::ALL_QUADRANTS,
        };
        assert_eq!(
            whole.runs().collect::<Vec<_>>(),
            [(ChunkGrid::WHOLE_FIRST, ChunkGrid::WHOLE_INDICES)]
        );
        for m in 0u8..15 {
            let draw = ChunkDraw {
                level: 0,
                ix: 0,
                iz: 0,
                quadrants: m,
            };
            let mut drawn = 0u8;
            for (first, count) in draw.runs().map(|(f, n)| (f / q, n / q)) {
                assert!(
                    first + count <= blocks,
                    "mask {m:04b} run ({first}, {count})"
                );
                for b in first..first + count {
                    let bit = 1u8 << (b % 4);
                    assert_eq!(
                        drawn & bit,
                        0,
                        "mask {m:04b} draws quadrant {} twice",
                        b % 4
                    );
                    drawn |= bit;
                }
            }
            assert_eq!(drawn, m, "mask {m:04b}");
        }
    }

    /// Every point of the map is covered by exactly one drawn quadrant.
    fn assert_partition(tree: &LodTree, draws: &[ChunkDraw]) {
        let n = 64;
        let ext = tree.node_size_m(tree.root_level());
        for a in 0..n {
            for b in 0..n {
                let x = tree.origin_m.x + (f64::from(a) + 0.37) / f64::from(n) * ext;
                let z = tree.origin_m.y + (f64::from(b) + 0.61) / f64::from(n) * ext;
                let c = draws.iter().filter(|d| d.covers(tree, x, z)).count();
                assert_eq!(c, 1, "point {x},{z} covered {c} times");
            }
        }
    }

    fn cameras() -> Vec<DVec3> {
        vec![
            DVec3::new(0.0, 300.0, 0.0),
            DVec3::new(-2400.0, 180.0, 1900.0),
            DVec3::new(900.0, 2500.0, -700.0),
            DVec3::new(5000.0, 400.0, 0.0),
            DVec3::new(-1234.5, 260.0, -2020.25),
        ]
    }

    #[test]
    fn selection_partitions_the_map() {
        let tree = LodTree::build(&hills()).expect("valid");
        let ranges = LodRanges::new(tree.levels(), &settings());
        let mut draws = Vec::new();
        for cam in cameras() {
            tree.select(cam, &ranges, &mut |_| true, &mut draws);
            assert!(!draws.is_empty());
            assert_partition(&tree, &draws);
            // Near the camera the finest level is used.
            let below = draws.iter().find(|d| {
                d.covers(
                    &tree,
                    cam.x.clamp(-2559.0, 2559.0),
                    cam.z.clamp(-2559.0, 2559.0),
                )
            });
            if cam.y < 1000.0 && cam.x.abs() < 2560.0 {
                assert_eq!(below.map(|d| d.level), Some(0));
            }
        }
    }

    #[test]
    fn culling_skips_invisible_boxes() {
        let tree = LodTree::build(&hills()).expect("valid");
        let ranges = LodRanges::new(tree.levels(), &settings());
        let mut all = Vec::new();
        let mut east = Vec::new();
        let cam = DVec3::new(0.0, 300.0, 0.0);
        tree.select(cam, &ranges, &mut |_| true, &mut all);
        tree.select(cam, &ranges, &mut |b| b.max.x > 0.0, &mut east);
        assert!(east.len() < all.len());
        for d in &east {
            let o = tree.node_origin(d.level, d.ix, d.iz);
            assert!(o.x + tree.node_size_m(d.level) > 0.0);
        }
    }

    /// The rendered surface on both sides of every border between drawn
    /// regions agrees (no cracks), for several cameras.
    #[test]
    fn borders_are_watertight() {
        let hf = hills();
        let tree = LodTree::build(&hf).expect("valid");
        let ranges = LodRanges::new(tree.levels(), &settings());
        let tol = 2.0 * tree.height_quantum_m() + 1e-6;
        let mut draws = Vec::new();
        for cam in cameras() {
            tree.select(cam, &ranges, &mut |_| true, &mut draws);
            let mut worst: f64 = 0.0;
            let mut level_gap = 0;
            // Walk every quadrant border; sample points just either side.
            for d in &draws {
                let o = tree.node_origin(d.level, d.ix, d.iz);
                let s = tree.node_size_m(d.level);
                let step = tree.cell_size_m(0) * 0.5;
                let steps = (s / step) as u32;
                for k in 0..=steps {
                    let t = f64::from(k) * step;
                    for (x, z, nx, nz) in [
                        (o.x + t, o.y, 0.0, -1.0),
                        (o.x + t, o.y + s, 0.0, 1.0),
                        (o.x, o.y + t, -1.0, 0.0),
                        (o.x + s, o.y + t, 1.0, 0.0),
                        (o.x + t, o.y + s * 0.5, 0.0, 1.0),
                        (o.x + s * 0.5, o.y + t, 1.0, 0.0),
                    ] {
                        let eps = 1e-4;
                        let (xi, zi) = (x - nx * eps, z - nz * eps);
                        let (xo, zo) = (x + nx * eps, z + nz * eps);
                        let inside = draws.iter().find(|e| e.covers(&tree, xi, zi));
                        let outside = draws.iter().find(|e| e.covers(&tree, xo, zo));
                        let (Some(a), Some(b)) = (inside, outside) else {
                            continue;
                        };
                        if a == b {
                            continue;
                        }
                        level_gap = level_gap.max(a.level.abs_diff(b.level));
                        let ha = tree.rendered_height(a, &ranges, cam, xi, zi);
                        let hb = tree.rendered_height(b, &ranges, cam, xo, zo);
                        worst = worst.max((ha - hb).abs());
                    }
                }
            }
            assert!(
                level_gap <= 1,
                "neighbours {level_gap} levels apart at {cam}"
            );
            assert!(worst <= tol, "crack of {worst:.4} m at camera {cam}");
        }
    }

    /// The surface under fixed ground points changes smoothly as the camera
    /// moves: no LOD pops. The same check without morphing must fail, which
    /// shows the test can see pops.
    #[test]
    fn surface_is_continuous_while_flying() {
        let hf = hills();
        let tree = LodTree::build(&hf).expect("valid");
        let ranges = LodRanges::new(tree.levels(), &settings());
        let probes: Vec<(f64, f64)> = (0..40)
            .map(|k| {
                let a = f64::from(k) * 0.7;
                (
                    a.cos() * (300.0 + 55.0 * f64::from(k)),
                    a.sin() * (300.0 + 50.0 * f64::from(k)),
                )
            })
            .collect();
        let height_under = |cam: DVec3, x: f64, z: f64, morph: bool, draws: &[ChunkDraw]| {
            let d = draws.iter().find(|d| d.covers(&tree, x, z)).copied();
            d.map(|d| {
                if morph {
                    tree.rendered_height(&d, &ranges, cam, x, z)
                } else {
                    // Unmorphed: each level's own vertices.
                    let flat = LodRanges::new(
                        tree.levels(),
                        &LodSettings {
                            finest_range_m: 1e12,
                            ..settings()
                        },
                    );
                    tree.rendered_height(&d, &flat, cam, x, z)
                }
            })
        };
        let mut draws = Vec::new();
        for morph in [true, false] {
            let mut prev: Option<Vec<Option<f64>>> = None;
            let mut worst: f64 = 0.0;
            // Fly 4 km east at 220 m in 2 m steps.
            for step in 0..2000 {
                let cam = DVec3::new(-2000.0 + f64::from(step) * 2.0, 220.0, 150.0);
                tree.select(cam, &ranges, &mut |_| true, &mut draws);
                let now: Vec<Option<f64>> = probes
                    .iter()
                    .map(|&(x, z)| height_under(cam, x, z, morph, &draws))
                    .collect();
                if let Some(p) = &prev {
                    for (a, b) in p.iter().zip(&now) {
                        if let (Some(a), Some(b)) = (a, b) {
                            worst = worst.max((a - b).abs());
                        }
                    }
                }
                prev = Some(now);
            }
            if morph {
                assert!(worst < 0.25, "surface jumped {worst:.3} m in one 2 m step");
            } else {
                assert!(
                    worst > 1.0,
                    "control: expected pops without morphing, worst {worst:.3}"
                );
            }
        }
    }

    /// Builds a synthetic nested (core + outer) pair matching the Sierra
    /// layout at 1/4 linear scale: outer 513^2 @ 80 m (40.96 km), core 513^2
    /// @ 20 m (10.24 km, starting at outer cell 192).
    fn nested_hills() -> (Heightfield, Heightfield) {
        let f = Fractal::fbm(4);
        let n = 513u32;
        let outer_ext = f64::from(n - 1) * 80.0; // 40,960 m
        let core_ext = f64::from(n - 1) * 20.0; // 10,240 m
        let outer_orig = DVec2::splat(-outer_ext * 0.5);
        let core_orig = DVec2::splat(-core_ext * 0.5);
        let off = 192usize; // (20480 - 5120) / 80 = 192

        let sample_h = |x: f64, z: f64| -> f32 {
            600.0
                + 400.0 * f.sample(7, x / 2400.0, z / 2400.0)
                + 80.0 * f.sample(11, x / 400.0, z / 400.0)
        };
        let mut core_h = vec![0.0f32; (n * n) as usize];
        for j in 0..n {
            for i in 0..n {
                let x = core_orig.x + f64::from(i) * 20.0;
                let z = core_orig.y + f64::from(j) * 20.0;
                core_h[(j * n + i) as usize] = sample_h(x, z);
            }
        }
        let mut outer_h = vec![0.0f32; (n * n) as usize];
        for j in 0..n {
            for i in 0..n {
                let x = outer_orig.x + f64::from(i) * 80.0;
                let z = outer_orig.y + f64::from(j) * 80.0;
                outer_h[(j * n + i) as usize] = sample_h(x, z);
            }
        }
        // Shared samples inside core
        for j in 0..=(n - 1) / 4 {
            for i in 0..=(n - 1) / 4 {
                outer_h[((off + j as usize) * n as usize) + (off + i as usize)] =
                    core_h[((j * 4) * n + (i * 4)) as usize];
            }
        }
        let min_m = 0.0;
        let max_m = 1500.0;
        let outer_hf =
            Heightfield::from_heights(n, 80.0, outer_orig, min_m, max_m, &outer_h).expect("outer");
        let core_hf_raw =
            Heightfield::from_heights(n, 20.0, core_orig, min_m, max_m, &core_h).expect("core");
        let mut q_core = core_hf_raw.samples().to_vec();
        let avg = |a: u16, b: u16| ((u32::from(a) + u32::from(b)).div_ceil(2)) as u16;
        // Enforce div_ceil(2) border halving on all 4 core edges
        let fix = |samples: &mut [u16], get_idx: &dyn Fn(usize) -> usize| {
            for k in (0..(n as usize - 1)).step_by(4) {
                let a = samples[get_idx(k)];
                let b = samples[get_idx(k + 4)];
                let m = avg(a, b);
                samples[get_idx(k + 2)] = m;
                samples[get_idx(k + 1)] = avg(a, m);
                samples[get_idx(k + 3)] = avg(m, b);
            }
        };
        let nu = n as usize;
        fix(&mut q_core, &|i| i);
        fix(&mut q_core, &|i| (nu - 1) * nu + i);
        fix(&mut q_core, &|j| j * nu);
        fix(&mut q_core, &|j| j * nu + (nu - 1));
        let core_hf =
            Heightfield::from_samples(n, 20.0, core_orig, min_m, max_m, q_core).expect("core q");
        (core_hf, outer_hf)
    }

    #[test]
    fn nested_tree_partitions_and_borders_are_watertight() {
        let (core, outer) = nested_hills();
        let full = LodTree::build_nested(&core, &outer).expect("nested");
        let potato = LodTree::build_nested_from(&core, &outer, 2).expect("potato");
        // Levels 0..=6: core L0=16x16 (256), L1=8x8 (64); outer L2..L6 = 256+64+16+4+1 = 341
        assert_eq!(full.levels(), 7);
        assert_eq!(full.node_count(), 256 + 64 + 341);
        assert_eq!(potato.node_count(), 341);

        let cams = [
            DVec3::new(5120.0, 700.0, 0.0),       // right on east core border
            DVec3::new(5120.0, 700.0, 5120.0),    // right on SE corner
            DVec3::new(-5100.0, 2500.0, -5100.0), // above NW corner
            DVec3::new(15000.0, 3000.0, 2000.0),  // far outside core
            DVec3::new(0.0, 1200.0, 0.0),         // centre of core
        ];
        for (tree, finest, range_m, ratio) in [
            (&full, 0, 2200.0, 0.50),
            (&full, 1, 4200.0, 0.50),
            (&potato, 2, 7500.0, 0.62),
        ] {
            let ranges = LodRanges::new(
                tree.levels(),
                &LodSettings {
                    finest_level: finest,
                    finest_range_m: range_m,
                    morph_start_ratio: ratio,
                },
            );
            assert!(ranges.validate(tree).is_ok(), "{:?}", ranges.validate(tree));
            let mut draws = Vec::new();
            for cam in cams {
                tree.select(cam, &ranges, &mut |_| true, &mut draws);
                assert_partition(tree, &draws);
                // Check rendered_height agreement along all 4 core borders
                let half = 5120.0;
                let eps = 0.02;
                let mut worst = 0.0_f64;
                for k in 0..=128 {
                    let t = -half + f64::from(k) * (2.0 * half / 128.0);
                    let pairs = [
                        (t, -half + eps, t, -half - eps),
                        (t, half - eps, t, half + eps),
                        (-half + eps, t, -half - eps, t),
                        (half - eps, t, half + eps, t),
                    ];
                    for (ax, az, bx, bz) in pairs {
                        let da = draws.iter().find(|d| d.covers(tree, ax, az)).expect("a");
                        let db = draws.iter().find(|d| d.covers(tree, bx, bz)).expect("b");
                        let ha = tree.rendered_height(da, &ranges, cam, ax, az);
                        let hb = tree.rendered_height(db, &ranges, cam, bx, bz);
                        worst = worst.max((ha - hb).abs());
                    }
                }
                assert!(
                    worst < 0.1,
                    "core border crack {worst:.4} m at finest={finest}, cam={cam}"
                );
            }
        }
    }
}
