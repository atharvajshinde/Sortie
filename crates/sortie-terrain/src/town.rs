//! The buildings of a map whose towns are part of it: `houses.bin`, written by
//! `scripts/fetch_kashmir_houses.py`, which explains the format. They are
//! part of the picture only, like the houses of a pack.

use std::path::Path;

use crate::error::TerrainError;

/// File name inside a terrain directory. A map may go without.
pub const TOWN_FILE: &str = "houses.bin";
/// Metres per step of a side, and of a height.
const SIDE_STEP_M: f32 = 0.3;
const HEIGHT_STEP_M: f32 = 0.1;
/// Looks that are no houses: a pier and the deck of a bridge.
pub const PIER: u8 = 254;
/// See [`PIER`].
pub const DECK: u8 = 255;
const RECORD: usize = 9;

/// One building or piece of a bridge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Home {
    /// Its middle in its cell, in 1/65536 of the cell's side, east and south.
    pub at: [u16; 2],
    /// Long and short side, metres.
    pub size_m: [f32; 2],
    /// Direction of the long side in 1/256 of half a turn, from east towards
    /// south.
    pub turn: u8,
    /// Height of the walls, or of the top of a deck over the ground, metres.
    pub height_m: f32,
    /// Roof in bits 0 to 2, wall in bits 3 to 5, bit 6 for a flat roof; or
    /// [`PIER`] or [`DECK`].
    pub look: u8,
}

/// All buildings of a map in square cells over its core.
#[derive(Debug, Clone, PartialEq)]
pub struct Town {
    /// Cells along a side of the core.
    pub side: usize,
    /// Side of a cell, metres.
    pub cell_m: f64,
    /// Where each cell ends in `homes`, row by row from the north-west.
    ends: Vec<usize>,
    homes: Vec<Home>,
}

impl Town {
    /// Reads the buildings of the map in `dir`; `None` if it has none.
    pub fn load(dir: &Path) -> Result<Option<Self>, TerrainError> {
        let path = dir.join(TOWN_FILE);
        if !path.is_file() {
            return Ok(None);
        }
        let raw = std::fs::read(&path).map_err(|e| TerrainError::io(&path, e))?;
        Self::parse(&raw)
            .map(Some)
            .ok_or_else(|| TerrainError::Invalid(format!("{} is damaged", path.display())))
    }

    fn parse(raw: &[u8]) -> Option<Self> {
        let word = |at: usize| Some(u32::from_le_bytes(raw.get(at..at + 4)?.try_into().ok()?));
        if raw.get(..4)? != b"HOUS" || word(4)? != 1 {
            return None;
        }
        let side = word(8)? as usize;
        let cell_m = f64::from(f32::from_bits(word(12)?));
        if !(1..=256).contains(&side) || !(1.0..1.0e5).contains(&cell_m) {
            return None;
        }
        let mut ends = Vec::with_capacity(side * side);
        let mut sum = 0usize;
        for k in 0..side * side {
            sum = sum.checked_add(word(16 + 4 * k)? as usize)?;
            ends.push(sum);
        }
        let (rows, rest) = raw.get(16 + 4 * side * side..)?.as_chunks::<RECORD>();
        if rows.len() != sum || !rest.is_empty() {
            return None;
        }
        let homes = rows
            .iter()
            .map(|b| Home {
                at: [
                    u16::from_le_bytes([b[0], b[1]]),
                    u16::from_le_bytes([b[2], b[3]]),
                ],
                size_m: [f32::from(b[4]) * SIDE_STEP_M, f32::from(b[5]) * SIDE_STEP_M],
                turn: b[6],
                height_m: f32::from(b[7]) * HEIGHT_STEP_M,
                look: b[8],
            })
            .collect();
        Some(Self {
            side,
            cell_m,
            ends,
            homes,
        })
    }

    /// Number of buildings.
    pub fn len(&self) -> usize {
        self.homes.len()
    }

    /// Whether there is none.
    pub fn is_empty(&self) -> bool {
        self.homes.is_empty()
    }

    /// The buildings of cell `(ix, iz)`: pieces of bridges, then houses, the
    /// largest first.
    pub fn cell(&self, ix: usize, iz: usize) -> &[Home] {
        let k = iz * self.side + ix;
        let from = if k == 0 { 0 } else { self.ends[k - 1] };
        &self.homes[from..self.ends[k]]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> Vec<u8> {
        let mut raw = b"HOUS".to_vec();
        for w in [1, 2, 1280f32.to_bits(), 0, 1, 0, 1] {
            raw.extend_from_slice(&w.to_le_bytes());
        }
        raw.extend_from_slice(&[0, 128, 0, 64, 40, 20, 128, 60, 9]);
        raw.extend_from_slice(&[0, 0, 0, 0, 1, 1, 0, 1, DECK]);
        raw
    }

    #[test]
    fn cells_hold_their_houses() {
        let t = Town::parse(&file()).expect("a good file");
        assert_eq!(t.len(), 2);
        assert!(t.cell(0, 0).is_empty() && t.cell(0, 1).is_empty());
        let h = t.cell(1, 0)[0];
        assert_eq!(h.at, [32768, 16384]);
        assert!((h.size_m[0] - 12.0).abs() < 1e-4 && (h.height_m - 6.0).abs() < 1e-4);
        assert_eq!(t.cell(1, 1)[0].look, DECK);
    }

    #[test]
    fn a_damaged_file_is_refused() {
        let good = file();
        for cut in [0, 3, 20, good.len() - 1] {
            assert!(Town::parse(&good[..cut]).is_none());
        }
        let mut wrong = good.clone();
        wrong[16] = 200;
        assert!(Town::parse(&wrong).is_none());
    }
}
