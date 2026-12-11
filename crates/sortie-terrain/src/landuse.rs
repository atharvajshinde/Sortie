//! Land use: what covers the ground, per texel.
//!
//! Stored as one byte per texel: the low four bits are the [`LandUse`] class
//! (all sixteen codes are defined)
//! and the high four bits a variant (0–15) that the baker turns into a small,
//! deterministic tint shift, so neighbouring fields of the same crop are not
//! identical. The map is square and covers exactly the heightfield's extent;
//! texel `(i, j)` has its centre at `(i + 0.5, j + 0.5)` texel widths from the
//! north-west corner. Later milestones read the same map to place trees and
//! buildings (M8) and to pick surface types for ground handling (M3).

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::TerrainError;
use crate::image_io::{self, GrayImage};

/// Land-use classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(u8)]
pub enum LandUse {
    /// Grazed grass.
    Pasture = 0,
    /// Lush, damp grassland on valley floors.
    Meadow = 1,
    /// Ripening wheat.
    Wheat = 2,
    /// Barley or oats, paler than wheat.
    Barley = 3,
    /// Freshly ploughed earth.
    Ploughed = 4,
    /// Fallow or stubble.
    Fallow = 5,
    /// Root and fodder crops: dark green rows.
    RootCrop = 6,
    /// Hedgerows and field-edge trees.
    Hedgerow = 7,
    /// Broadleaf woodland.
    Deciduous = 8,
    /// Conifer plantation.
    Conifer = 9,
    /// Rough grazing, scrub and heath on poor ground.
    Scrub = 10,
    /// Bare rock and scree on steep faces.
    Rock = 11,
    /// Orchards: rows of fruit trees over grass.
    Orchard = 12,
    /// Village houses, yards and gardens.
    Village = 13,
    /// Unmetalled roads and farm tracks.
    Road = 14,
    /// Rivers and ponds.
    Water = 15,
}

impl LandUse {
    /// Every class, in code order.
    pub const ALL: [Self; 16] = [
        Self::Pasture,
        Self::Meadow,
        Self::Wheat,
        Self::Barley,
        Self::Ploughed,
        Self::Fallow,
        Self::RootCrop,
        Self::Hedgerow,
        Self::Deciduous,
        Self::Conifer,
        Self::Scrub,
        Self::Rock,
        Self::Orchard,
        Self::Village,
        Self::Road,
        Self::Water,
    ];

    /// Number of classes.
    pub const COUNT: usize = Self::ALL.len();

    /// The class for a 4-bit code, if defined.
    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.get(usize::from(code)).copied()
    }

    /// True for classes whose surface is a tree canopy (drives the canopy
    /// detail texture and, in M8, tree placement).
    pub fn is_canopy(self) -> bool {
        matches!(
            self,
            Self::Deciduous | Self::Conifer | Self::Hedgerow | Self::Orchard
        )
    }
}

/// One texel of land use: a class plus a 0–15 variant. The default is
/// pasture, variant 0 (code 0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Cover(pub u8);

impl Cover {
    /// Packs a class and variant (the variant is masked to 4 bits).
    pub fn new(class: LandUse, variant: u8) -> Self {
        Self((class as u8) | ((variant & 0x0F) << 4))
    }

    /// The class. Every 4-bit code is defined.
    pub fn class(self) -> LandUse {
        LandUse::from_code(self.0 & 0x0F).unwrap_or(LandUse::Pasture)
    }

    /// The variant, 0–15.
    pub fn variant(self) -> u8 {
        self.0 >> 4
    }
}

/// A square land-use raster.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LandUseMap {
    size: u32,
    texels: Vec<Cover>,
}

impl LandUseMap {
    /// Wraps raw covers (row-major, `size * size`).
    pub fn from_covers(size: u32, texels: Vec<Cover>) -> Result<Self, TerrainError> {
        if size == 0 || texels.len() != (size as usize).pow(2) {
            return Err(TerrainError::Invalid(format!(
                "{} land-use texels for a {size}x{size} map",
                texels.len()
            )));
        }
        Ok(Self { size, texels })
    }

    /// Loads an 8-bit greyscale PNG.
    pub fn load_png(path: &Path) -> Result<Self, TerrainError> {
        let img = image_io::read_gray8(path)?;
        if img.width != img.height {
            return Err(TerrainError::image(
                path,
                format!(
                    "land-use map must be square, is {}x{}",
                    img.width, img.height
                ),
            ));
        }
        Self::from_covers(img.width, img.pixels.into_iter().map(Cover).collect())
    }

    /// Writes the map as an 8-bit greyscale PNG.
    pub fn save_png(&self, path: &Path) -> Result<(), TerrainError> {
        image_io::write_gray8(
            path,
            &GrayImage {
                width: self.size,
                height: self.size,
                pixels: self.texels.iter().map(|c| c.0).collect(),
            },
        )
    }

    /// Texels per side.
    pub fn size(&self) -> u32 {
        self.size
    }

    /// The cover at texel `(i, j)`, clamped to the map.
    pub fn get(&self, i: i64, j: i64) -> Cover {
        let max = i64::from(self.size) - 1;
        let (i, j) = (i.clamp(0, max) as usize, j.clamp(0, max) as usize);
        self.texels[j * self.size as usize + i]
    }

    /// All texels, row-major.
    pub fn texels(&self) -> &[Cover] {
        &self.texels
    }

    /// Fraction of texels of each class, indexed by class code.
    pub fn class_fractions(&self) -> [f64; LandUse::COUNT] {
        let mut counts = [0u64; LandUse::COUNT];
        for c in &self.texels {
            counts[c.class() as usize] += 1;
        }
        let n = self.texels.len().max(1) as f64;
        counts.map(|c| c as f64 / n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_round_trip() {
        for (i, c) in LandUse::ALL.iter().enumerate() {
            assert_eq!(*c as usize, i);
            assert_eq!(LandUse::from_code(i as u8), Some(*c));
            for v in [0u8, 7, 15] {
                let cover = Cover::new(*c, v);
                assert_eq!(cover.class(), *c);
                assert_eq!(cover.variant(), v);
            }
        }
        assert_eq!(LandUse::from_code(15), Some(LandUse::Water));
        assert_eq!(LandUse::from_code(16), None);
        assert_eq!(Cover::new(LandUse::Wheat, 0x1F).variant(), 0x0F);
    }

    #[test]
    fn png_round_trip() {
        let map = LandUseMap::from_covers(
            2,
            vec![
                Cover::new(LandUse::Wheat, 3),
                Cover::new(LandUse::Water, 15),
                Cover::new(LandUse::Pasture, 0),
                Cover::new(LandUse::Conifer, 9),
            ],
        )
        .expect("valid");
        let dir = std::env::temp_dir().join(format!("sortie-lu-{}", std::process::id()));
        let path = dir.join("lu.png");
        let saved = map.save_png(&path).is_ok();
        let back = LandUseMap::load_png(&path).ok();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(saved);
        assert_eq!(back, Some(map));
    }
}
