//! Detail of the airbase that is only drawn close up.
//!
//! Parts are grouped into square cells that share one vertex buffer. Only
//! cells near the camera are drawn, and `scenery.frag` dissolves each pixel
//! before the end of the range, so nothing pops.

use glam::{DVec3, IVec2, Vec3};
use sortie_gl::{Gl, GlError};

use super::{Batch, STRIDE};
use crate::atmosphere::QualityTier;

/// Side of a cell, metres.
const CELL_M: f32 = 32.0;

/// Something small on the base, relative to the airfield's centre.
#[derive(Debug, Clone)]
pub(crate) struct ClosePart {
    /// Ground under it; decides its cell.
    pub(crate) at_m: Vec3,
    /// Vertices in the scenery layout.
    pub(crate) bytes: Vec<u8>,
}

/// How far close detail is seen, metres.
pub(crate) const fn range_m(tier: QualityTier) -> f32 {
    match tier {
        QualityTier::Potato => 90.0,
        QualityTier::Medium => 140.0,
        QualityTier::High => 200.0,
    }
}

/// Parts that are drawn together.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Cell {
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
}

/// Sorts parts into cells; returns their vertices and the cells in order.
fn into_cells(parts: &[ClosePart]) -> (Vec<u8>, Vec<Cell>) {
    let key = |p: &ClosePart| {
        let c = IVec2::new(
            (p.at_m.x / CELL_M).floor() as i32,
            (p.at_m.z / CELL_M).floor() as i32,
        );
        (c.x, c.y)
    };
    let mut sorted: Vec<&ClosePart> = parts.iter().filter(|p| !p.bytes.is_empty()).collect();
    sorted.sort_by_key(|p| key(p));
    let mut bytes = Vec::new();
    let mut cells = Vec::new();
    for group in sorted.chunk_by(|a, b| key(a) == key(b)) {
        let from = bytes.len();
        for part in group {
            bytes.extend_from_slice(&part.bytes);
        }
        let (mut min_m, mut max_m) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for v in bytes[from..].as_chunks::<STRIDE>().0 {
            let f = |k: usize| f32::from_ne_bytes([v[k], v[k + 1], v[k + 2], v[k + 3]]);
            let p = Vec3::new(f(0), f(4), f(8));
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

/// Vertex ranges `(first, count)` to draw from `eye_m`, neighbours joined.
fn visible(cells: &[Cell], eye_m: Vec3, range_m: f32) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for c in cells.iter().filter(|c| c.distance_m(eye_m) < range_m) {
        match out.last_mut() {
            Some(last) if last.0 + last.1 == c.first => last.1 += c.count,
            _ => out.push((c.first, c.count)),
        }
    }
    out
}

/// The close detail of one base on the GPU.
#[derive(Debug)]
pub(crate) struct CloseLayer {
    batch: Batch,
    cells: Vec<Cell>,
    range_m: f32,
}

impl CloseLayer {
    pub(crate) fn new(
        gl: &Gl,
        parts: &[ClosePart],
        origin: DVec3,
        tier: QualityTier,
    ) -> Result<Self, GlError> {
        let (bytes, cells) = into_cells(parts);
        let mut batch = Batch::new(gl)?;
        batch.set(&bytes, origin)?;
        tracing::info!(
            "close detail: {} triangles in {} cells",
            batch.count / 3,
            cells.len()
        );
        Ok(Self {
            batch,
            cells,
            range_m: range_m(tier),
        })
    }

    pub(super) fn batch(&self) -> &Batch {
        &self.batch
    }

    pub(crate) fn range_m(&self) -> f32 {
        self.range_m
    }

    /// Draws what is near `camera_m`. `set_up` runs first, and only if
    /// something is near.
    pub(crate) fn draw(
        &self,
        gl: &Gl,
        camera_m: DVec3,
        set_up: impl FnOnce(),
    ) -> Result<(), GlError> {
        let eye = (camera_m - self.batch.origin).as_vec3();
        let ranges = visible(&self.cells, eye, self.range_m);
        if ranges.is_empty() {
            return Ok(());
        }
        set_up();
        for (first, count) in ranges {
            gl.draw_triangles(&self.batch.vao, first, count)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(x: f32, z: f32) -> ClosePart {
        let mut bytes = Vec::new();
        for k in 0..3 {
            for f in [x + k as f32, 0.0, z] {
                bytes.extend_from_slice(&f.to_ne_bytes());
            }
            bytes.extend_from_slice(&[0; STRIDE - 12]);
        }
        ClosePart {
            at_m: Vec3::new(x, 0.0, z),
            bytes,
        }
    }

    #[test]
    fn only_cells_near_the_eye_are_drawn() {
        let (bytes, cells) = into_cells(&[part(900.0, 5.0), part(5.0, 5.0), part(9.0, 8.0)]);
        assert_eq!(bytes.len(), 9 * STRIDE);
        assert_eq!(cells.len(), 2);
        assert_eq!(visible(&cells, Vec3::ZERO, 90.0), [(0, 6)]);
        assert_eq!(visible(&cells, Vec3::new(850.0, 2.0, 0.0), 90.0), [(6, 3)]);
        assert!(visible(&cells, Vec3::new(0.0, 500.0, 0.0), 90.0).is_empty());
    }

    #[test]
    fn neighbouring_cells_join_into_one_draw() {
        let (_, cells) = into_cells(&[part(5.0, 5.0), part(5.0, 40.0), part(40.0, 5.0)]);
        assert_eq!(cells.len(), 3);
        assert_eq!(visible(&cells, Vec3::ZERO, 90.0), [(0, 9)]);
    }
}
