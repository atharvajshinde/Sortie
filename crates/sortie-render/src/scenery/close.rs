//! Detail of the airbase that is only drawn close up, and the cells that
//! keep what is out of sight from being drawn.
//!
//! Parts are grouped into square cells that share one vertex buffer. Only
//! cells near the camera and in view are drawn, and `scenery.frag` dissolves
//! each pixel before the end of the range, so nothing pops.

use glam::{DVec3, IVec2, Mat4, Vec3, Vec4};
use sortie_gl::{Gl, GlError};

use super::{Batch, STRIDE};
use crate::atmosphere::QualityTier;

/// Side of a cell of close detail, metres.
const CELL_M: f32 = 32.0;
/// Side of a cell of the base seen from afar, metres.
const FAR_CELL_M: f32 = 128.0;
/// A far lamp is drawn larger than its place; its cell must be too.
const LAMP_ROOM_M: f32 = 10.0;
/// Most draws for the solid things, the ground marks and the panes.
const MOST_DRAWS: [usize; 3] = [3, 2, 1];

/// Something small on the base, relative to the airfield's centre.
#[derive(Debug, Clone, Default)]
pub(crate) struct ClosePart {
    /// Ground under it; decides its cell.
    pub(crate) at_m: Vec3,
    /// Vertices in the scenery layout.
    pub(crate) bytes: Vec<u8>,
    /// Blended marks on the ground under it.
    pub(crate) marks: Vec<u8>,
    /// Blended panes, drawn last.
    pub(crate) panes: Vec<u8>,
    /// Stands on the ground, not on a building.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the tests ask what must touch the ground")
    )]
    pub(crate) stands: bool,
}

/// How far close detail is seen, metres.
pub(crate) const fn range_m(tier: QualityTier) -> f32 {
    match tier {
        QualityTier::Potato => 60.0,
        QualityTier::Medium => 100.0,
        QualityTier::High => 200.0,
    }
}

/// Parts that are drawn together.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Cell {
    /// Box round every vertex.
    min_m: Vec3,
    max_m: Vec3,
    first: usize,
    count: usize,
}

impl Cell {
    fn distance_m(&self, eye_m: Vec3) -> f32 {
        eye_m.distance(eye_m.clamp(self.min_m, self.max_m))
    }

    /// Whether some of the box may be on the screen. `view_proj` takes places
    /// relative to the camera.
    fn in_view(&self, eye_m: Vec3, view_proj: &Mat4) -> bool {
        let corners: [Vec4; 8] = std::array::from_fn(|k| {
            let pick = |bit: usize, lo: f32, hi: f32| if k & bit == 0 { lo } else { hi };
            let (a, b) = (self.min_m - eye_m, self.max_m - eye_m);
            *view_proj
                * Vec3::new(pick(1, a.x, b.x), pick(2, a.y, b.y), pick(4, a.z, b.z)).extend(1.0)
        });
        let beyond = |side: &dyn Fn(&Vec4) -> bool| corners.iter().all(side);
        !(beyond(&|c| c.x < -c.w)
            || beyond(&|c| c.x > c.w)
            || beyond(&|c| c.y < -c.w)
            || beyond(&|c| c.y > c.w))
    }
}

fn position(v: &[u8]) -> Vec3 {
    let f = |k: usize| f32::from_ne_bytes([v[k], v[k + 1], v[k + 2], v[k + 3]]);
    Vec3::new(f(0), f(4), f(8))
}

/// Sorts pieces of a mesh, each with its place, into cells; returns their
/// vertices and the cells in order.
fn into_cells(mut pieces: Vec<(Vec3, &[u8])>, cell_m: f32) -> (Vec<u8>, Vec<Cell>) {
    let key = |at: Vec3| {
        let c = IVec2::new(
            (at.x / cell_m).floor() as i32,
            (at.z / cell_m).floor() as i32,
        );
        (c.x, c.y)
    };
    pieces.retain(|p| !p.1.is_empty());
    pieces.sort_by_key(|p| key(p.0));
    let mut bytes = Vec::new();
    let mut cells = Vec::new();
    for group in pieces.chunk_by(|a, b| key(a.0) == key(b.0)) {
        let from = bytes.len();
        for (_, piece) in group {
            bytes.extend_from_slice(piece);
        }
        let (mut min_m, mut max_m) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for v in bytes[from..].as_chunks::<STRIDE>().0 {
            let p = position(v);
            min_m = min_m.min(p);
            max_m = max_m.max(p);
        }
        cells.push(Cell {
            min_m,
            max_m,
            first: from / STRIDE,
            count: (bytes.len() - from) / STRIDE,
        });
    }
    (bytes, cells)
}

/// Any mesh in squares of `side_m`.
pub(super) fn cells_of(mesh: &[u8], side_m: f32) -> (Vec<u8>, Vec<Cell>) {
    let pieces = mesh.chunks(3 * STRIDE).map(|t| (position(t), t)).collect();
    into_cells(pieces, side_m)
}

/// The base seen from afar in cells.
pub(super) fn far_cells(mesh: &[u8]) -> (Vec<u8>, Vec<Cell>) {
    let pieces = mesh.chunks(3 * STRIDE).map(|t| (position(t), t)).collect();
    let (bytes, mut cells) = into_cells(pieces, FAR_CELL_M);
    for c in &mut cells {
        c.min_m -= Vec3::splat(LAMP_ROOM_M);
        c.max_m += Vec3::splat(LAMP_ROOM_M);
    }
    (bytes, cells)
}

/// Vertex ranges `(first, count)` to draw from `eye_m`. Neighbours are
/// joined, and so are the ranges with the least between them until `most`
/// are left.
pub(super) fn visible(
    cells: &[Cell],
    eye_m: Vec3,
    view_proj: &Mat4,
    range_m: f32,
    most: usize,
) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    let shown = |c: &&Cell| c.distance_m(eye_m) < range_m && c.in_view(eye_m, view_proj);
    for c in cells.iter().filter(shown) {
        match out.last_mut() {
            Some(last) if last.0 + last.1 == c.first => last.1 += c.count,
            _ => out.push((c.first, c.count)),
        }
    }
    while out.len() > most.max(1) {
        let gap = |i: &usize| out[i + 1].0 - (out[*i].0 + out[*i].1);
        let Some(i) = (0..out.len() - 1).min_by_key(gap) else {
            break;
        };
        let next = out.remove(i + 1);
        out[i].1 = next.0 + next.1 - out[i].0;
    }
    out
}

/// One kind of close detail on the GPU.
#[derive(Debug)]
pub(super) struct Stratum {
    batch: Batch,
    cells: Vec<Cell>,
    most_draws: usize,
}

impl Stratum {
    fn new(
        gl: &Gl,
        parts: &[ClosePart],
        origin: DVec3,
        most_draws: usize,
        of: impl Fn(&ClosePart) -> &[u8],
    ) -> Result<Self, GlError> {
        let pieces = parts.iter().map(|p| (p.at_m, of(p))).collect();
        let (bytes, cells) = into_cells(pieces, CELL_M);
        let mut batch = Batch::new(gl)?;
        batch.set(&bytes, origin)?;
        Ok(Self {
            batch,
            cells,
            most_draws,
        })
    }

    /// Draws what is near `eye_m` and in view.
    pub(super) fn draw(
        &self,
        gl: &Gl,
        eye_m: Vec3,
        view_proj: &Mat4,
        range_m: f32,
    ) -> Result<(), GlError> {
        for (first, count) in visible(&self.cells, eye_m, view_proj, range_m, self.most_draws) {
            gl.draw_triangles(&self.batch.vao, first, count)?;
        }
        Ok(())
    }
}

/// The close detail of one base on the GPU.
#[derive(Debug)]
pub(crate) struct CloseLayer {
    pub(super) solid: Stratum,
    pub(super) marks: Stratum,
    pub(super) panes: Stratum,
    range_m: f32,
}

impl CloseLayer {
    pub(crate) fn new(
        gl: &Gl,
        parts: &[ClosePart],
        origin: DVec3,
        tier: QualityTier,
    ) -> Result<Self, GlError> {
        let [solid, marks, panes] = MOST_DRAWS;
        let layer = Self {
            solid: Stratum::new(gl, parts, origin, solid, |p| &p.bytes)?,
            marks: Stratum::new(gl, parts, origin, marks, |p| &p.marks)?,
            panes: Stratum::new(gl, parts, origin, panes, |p| &p.panes)?,
            range_m: range_m(tier),
        };
        tracing::info!(
            "close detail: {} triangles in {} cells, {} on the ground, {} of glass",
            layer.solid.batch.count / 3,
            layer.solid.cells.len(),
            layer.marks.batch.count / 3,
            layer.panes.batch.count / 3
        );
        Ok(layer)
    }

    pub(crate) fn range_m(&self) -> f32 {
        self.range_m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(x: f32, z: f32) -> (Vec3, Vec<u8>) {
        let mut bytes = Vec::new();
        for k in 0..3 {
            for f in [x + k as f32, 0.0, z] {
                bytes.extend_from_slice(&f.to_ne_bytes());
            }
            bytes.extend_from_slice(&[0; STRIDE - 12]);
        }
        (Vec3::new(x, 0.0, z), bytes)
    }

    fn cells(places: &[(f32, f32)]) -> Vec<Cell> {
        let parts: Vec<_> = places.iter().map(|(x, z)| part(*x, *z)).collect();
        let pieces = parts.iter().map(|(at, b)| (*at, b.as_slice())).collect();
        let (bytes, cells) = into_cells(pieces, CELL_M);
        assert_eq!(bytes.len(), 3 * places.len() * STRIDE);
        cells
    }

    /// Sees everything: every corner lands in the middle of the screen.
    fn all_round() -> Mat4 {
        Mat4::from_cols(Vec4::ZERO, Vec4::ZERO, Vec4::ZERO, Vec4::W)
    }

    #[test]
    fn only_cells_near_the_eye_are_drawn() {
        let cells = cells(&[(900.0, 5.0), (5.0, 5.0), (9.0, 8.0)]);
        assert_eq!(cells.len(), 2);
        let seen = |eye| visible(&cells, eye, &all_round(), 90.0, 9);
        assert_eq!(seen(Vec3::ZERO), [(0, 6)]);
        assert_eq!(seen(Vec3::new(850.0, 2.0, 0.0)), [(6, 3)]);
        assert!(seen(Vec3::new(0.0, 500.0, 0.0)).is_empty());
    }

    #[test]
    fn neighbours_and_then_the_nearest_ranges_join() {
        let row = cells(&[(5.0, 5.0), (5.0, 40.0), (40.0, 5.0)]);
        assert_eq!(row.len(), 3);
        assert_eq!(visible(&row, Vec3::ZERO, &all_round(), 90.0, 9), [(0, 9)]);
        let gaps = cells(&[
            (0.0, 0.0),
            (0.0, 200.0),
            (0.0, 40.0),
            (0.0, 240.0),
            (0.0, 280.0),
        ]);
        let eye = Vec3::new(0.0, 0.0, 120.0);
        // Cells lie at 0, 40, 200, 240 and 280; the last is out of range.
        assert_eq!(visible(&gaps, eye, &all_round(), 125.0, 9), [(0, 12)]);
    }

    #[test]
    fn what_is_behind_the_camera_is_not_drawn() {
        let c = cells(&[(0.0, -50.0), (0.0, 50.0)]);
        // Looks along -z with a square view, 90 degrees wide.
        let ahead = Mat4::from_cols(Vec4::X, Vec4::Y, Vec4::NEG_Z - Vec4::W, Vec4::ZERO);
        assert_eq!(visible(&c, Vec3::ZERO, &ahead, 90.0, 9), [(0, 3)]);
    }
}
