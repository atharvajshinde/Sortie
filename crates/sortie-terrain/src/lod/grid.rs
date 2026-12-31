//! Shared chunk grid topology: vertices, quadrant index blocks, and skirts.

/// Cells per node side.
pub const CHUNK_CELLS: u32 = 32;
/// Vertices per node side.
pub const CHUNK_VERTS: u32 = CHUNK_CELLS + 1;
/// Grid vertices per node (without skirts).
pub(super) const GRID_VERTS: u32 = CHUNK_VERTS * CHUNK_VERTS;
/// Skirt lines: the four node edges plus the middle row and column, which
/// border the quadrants.
pub(crate) const SKIRT_LINES: u32 = 6;
/// Vertices per node including skirts.
pub const NODE_VERTS: u32 = GRID_VERTS + SKIRT_LINES * CHUNK_VERTS;
/// Half a node side, in cells: one quadrant.
pub(super) const HALF: u32 = CHUNK_CELLS / 2;

/// Skirt line indices.
pub(super) const LINE_NORTH: u32 = 0;
pub(super) const LINE_SOUTH: u32 = 1;
pub(super) const LINE_WEST: u32 = 2;
pub(super) const LINE_EAST: u32 = 3;
pub(super) const LINE_MID_ROW: u32 = 4;
pub(super) const LINE_MID_COL: u32 = 5;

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
    pub(super) const WHOLE_FIRST: usize = 6 * Self::QUADRANT_INDICES;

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
