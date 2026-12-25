//! Colour and slopes of a pack ([`sortie_terrain::pack`]) on the ground
//! (D-857): tiles read and decoded on worker threads as the camera nears
//! them, within a fixed amount of texture memory.

use std::collections::HashMap;
use std::sync::Arc;

use glam::DVec2;
use sortie_gl::{
    CompressedFormat, CompressedTextureDesc, Filter, Gl, GlError, Texture2d, TextureDesc,
    TextureFormat, Wrap,
};
use sortie_terrain::pack::{
    COLOUR_BORDER, COLOUR_SIDE, Kind, NORMAL_BORDER, NORMAL_SIDE, Pack, PackError, TileKey,
};

use crate::atmosphere::QualityTier;
use crate::worker::Pool;

pub(crate) const COLOUR_UNIT: u32 = 6;
pub(crate) const SLOPE_UNIT: u32 = 7;
/// Coarsest tiles in a pack.
const COARSEST: u8 = 4;
const WORKERS: usize = 2;
const MOST_WAITING: usize = 12;
/// Most tiles handed to the driver in one frame (0.35 MB each).
const UPLOADS_PER_FRAME: usize = 1;

/// Texture memory for tiles, or `None` where packs are not used.
fn budget_bytes(tier: QualityTier) -> Option<usize> {
    match tier {
        QualityTier::Potato => None,
        QualityTier::Medium => Some(96 << 20),
        QualityTier::High => Some(224 << 20),
    }
}

/// A tile as the workers deliver it.
#[derive(Debug)]
struct Made {
    /// BC1 levels, or one level of sRGB texels where the driver has no BC1.
    colour: Option<Vec<Vec<u8>>>,
    slopes: Option<Vec<u8>>,
}

fn make(pack: &Pack, key: TileKey, bc1: bool) -> Result<Made, PackError> {
    let mut colour = pack.colour(key)?;
    if !bc1 && let Some(levels) = &mut colour {
        let whole = levels.first().map(|l| bc1_texels(l, COLOUR_SIDE));
        *levels = whole.into_iter().collect();
    }
    let slopes = pack
        .heights(key)?
        .map(|h| h.slope_texels(key.level).as_flattened().to_vec());
    Ok(Made { colour, slopes })
}

/// Texels of a square BC1 picture, for drivers that cannot read it.
fn bc1_texels(blocks: &[u8], side: usize) -> Vec<u8> {
    let mut out = vec![255u8; side * side * 4];
    let across = side / 4;
    for (n, b) in blocks.as_chunks::<8>().0.iter().enumerate() {
        let ends = [
            u16::from_le_bytes([b[0], b[1]]),
            u16::from_le_bytes([b[2], b[3]]),
        ];
        let rgb = ends.map(|e| {
            let part = |shift: u32, most: u16| u32::from(e >> shift & most) * 255 / u32::from(most);
            [part(11, 31), part(5, 63), part(0, 31)]
        });
        let bits = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
        let four = ends[0] > ends[1];
        for k in 0..16 {
            let of = |a: u32, b: u32| {
                [0, 1, 2].map(|c| ((rgb[0][c] * a + rgb[1][c] * b) / (a + b).max(1)) as u8)
            };
            let texel = match (bits >> (2 * k) & 3, four) {
                (0, _) => of(1, 0),
                (1, _) => of(0, 1),
                (2, true) => of(2, 1),
                (2, false) => of(1, 1),
                (_, true) => of(1, 2),
                (_, false) => [0; 3],
            };
            let (x, y) = (n % across * 4 + k % 4, n / across * 4 + k / 4);
            let at = (y * side + x) * 4;
            out[at..at + 3].copy_from_slice(&texel);
        }
    }
    out
}

#[derive(Debug)]
struct Slot {
    colour: Option<Texture2d>,
    slopes: Option<Texture2d>,
    bytes: usize,
    used: u64,
}

impl Slot {
    /// Whether it can be drawn with the programs of its pack.
    fn fits(&self, colour: bool) -> bool {
        self.slopes.is_some() && self.colour.is_some() == colour
    }
}

/// A tile to draw with.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Tile<'a> {
    pub(crate) colour: Option<&'a Texture2d>,
    pub(crate) slopes: &'a Texture2d,
    /// Corner in the world and one over the side, metres.
    pub(crate) rect: [f32; 3],
    /// Level, 0 is the finest.
    pub(crate) level: u8,
}

/// The tiles of a pack that are on the graphics card.
#[derive(Debug)]
pub(crate) struct HdTiles {
    pack: Arc<Pack>,
    origin_m: DVec2,
    pool: Pool<TileKey, Result<Made, PackError>>,
    slots: HashMap<TileKey, Slot>,
    budget: usize,
    bytes: usize,
    frame: u64,
    wanted: Vec<TileKey>,
    bc1: bool,
    /// Tiles that could not be read.
    broken: usize,
}

impl HdTiles {
    /// Shows `pack` on a map whose north-west corner is `origin_m`; `None`
    /// on tiers that go without.
    pub(crate) fn new(
        gl: &Gl,
        pack: Arc<Pack>,
        origin_m: DVec2,
        tier: QualityTier,
    ) -> Option<Self> {
        let budget = budget_bytes(tier)?;
        let bc1 = gl.caps().has_bc1_srgb() && !gl.caps().software_renderer;
        let source = pack.clone();
        Some(Self {
            pool: Pool::new("pack-worker", WORKERS, move |key| make(&source, key, bc1)),
            pack,
            origin_m,
            slots: HashMap::new(),
            budget,
            bytes: 0,
            frame: 0,
            wanted: Vec::new(),
            bc1,
            broken: 0,
        })
    }

    fn has(&self, key: TileKey) -> bool {
        self.pack.has(Kind::Height, key)
    }

    /// Notes that the ground of `key` is in view.
    pub(crate) fn want(&mut self, key: TileKey) {
        let mut k = key;
        let mut finest = None;
        let mut coarsest = None;
        while k.level <= COARSEST {
            if let Some(slot) = self.slots.get_mut(&k) {
                slot.used = self.frame;
                if slot.fits(self.pack.info().colour) {
                    break;
                }
                // Unreadable: the ground takes the tile above it.
            } else if self.has(k) {
                finest = finest.or(Some(k));
                coarsest = Some(k);
            }
            k = k.parent();
        }
        // Something rough soon rather than something sharp later.
        let next = if k.level > COARSEST { coarsest } else { finest };
        if let Some(next) = next
            && !self.wanted.contains(&next)
        {
            self.wanted.push(next);
        }
    }

    /// Orders what [`Self::want`] noted and takes what is ready; with `wait`
    /// until nothing is missing.
    pub(crate) fn prepare(&mut self, gl: &Gl, wait: bool) -> Result<bool, GlError> {
        // Stable: within a level the nearest ground comes first.
        self.wanted.sort_by_key(|k| std::cmp::Reverse(k.level));
        let mut wanted = std::mem::take(&mut self.wanted);
        for key in wanted.drain(..) {
            if self.pool.waiting() >= MOST_WAITING && !wait {
                break;
            }
            self.pool.order(key);
        }
        wanted.clear();
        self.wanted = wanted;
        let mut taken = 0;
        while wait || taken < UPLOADS_PER_FRAME {
            let Some((key, made)) = self.pool.take(wait) else {
                break;
            };
            self.store(gl, key, made)?;
            taken += 1;
        }
        self.make_room();
        self.frame += 1;
        Ok(taken > 0)
    }

    fn store(
        &mut self,
        gl: &Gl,
        key: TileKey,
        made: Result<Made, PackError>,
    ) -> Result<(), GlError> {
        let made = made.unwrap_or_else(|e| {
            self.broken += 1;
            if self.broken <= 5 {
                tracing::warn!("{e}");
            }
            // Drawn as if the pack had nothing there.
            Made {
                colour: None,
                slopes: None,
            }
        });
        let side = COLOUR_SIDE as u32;
        let colour = match &made.colour {
            Some(levels) if self.bc1 => {
                Some(gl.create_compressed_texture_2d(&CompressedTextureDesc {
                    width: side,
                    height: side,
                    format: CompressedFormat::Bc1Srgb,
                    levels,
                    wrap: Wrap::Clamp,
                    anisotropy: 4.0,
                })?)
            }
            Some(levels) => Some(gl.create_texture_2d(&TextureDesc {
                width: side,
                height: side,
                format: TextureFormat::Srgba8,
                filter: Filter::Trilinear,
                wrap: Wrap::Clamp,
                anisotropy: 1.0,
                data: levels.first().map(Vec::as_slice),
            })?),
            None => None,
        };
        let slopes = match &made.slopes {
            Some(texels) => Some(gl.create_texture_2d(&TextureDesc {
                width: NORMAL_SIDE as u32,
                height: NORMAL_SIDE as u32,
                format: TextureFormat::Rg8,
                filter: Filter::Trilinear,
                wrap: Wrap::Clamp,
                anisotropy: 2.0,
                data: Some(texels),
            })?),
            None => None,
        };
        let bytes = colour.as_ref().map_or(0, Texture2d::size_bytes)
            + slopes.as_ref().map_or(0, Texture2d::size_bytes);
        self.bytes += bytes;
        self.slots.insert(
            key,
            Slot {
                colour,
                slopes,
                bytes,
                used: self.frame,
            },
        );
        Ok(())
    }

    /// Lets go of the tiles that were not seen for the longest time.
    fn make_room(&mut self) {
        while self.bytes > self.budget {
            let old = self.slots.iter().min_by_key(|(_, s)| s.used);
            let Some((&key, slot)) = old else { return };
            if slot.used + 2 >= self.frame {
                // All in view: better over the limit than flickering.
                return;
            }
            self.bytes -= slot.bytes;
            self.slots.remove(&key);
        }
    }

    /// The finest tile over `key` that is there.
    pub(crate) fn over(&self, key: TileKey) -> Option<Tile<'_>> {
        let mut k = key;
        while k.level <= COARSEST {
            if let Some(slot) = self.slots.get(&k)
                && slot.fits(self.pack.info().colour)
                && let Some(slopes) = &slot.slopes
            {
                let side = TileKey::side_m(k.level);
                let corner = self.origin_m + DVec2::new(f64::from(k.ix), f64::from(k.iz)) * side;
                return Some(Tile {
                    colour: slot.colour.as_ref(),
                    slopes,
                    rect: [corner.x as f32, corner.y as f32, (1.0 / side) as f32],
                    level: k.level,
                });
            }
            k = k.parent();
        }
        None
    }
}

/// Where the tile lies in a texture with this side and border: scale, offset.
pub(crate) fn inner(side: usize, border: usize) -> [f32; 2] {
    let s = side as f32;
    [(s - 2.0 * border as f32) / s, border as f32 / s]
}

/// [`inner`] of the colour and of the slopes.
pub(crate) fn inner_parts() -> [f32; 4] {
    let (c, n) = (
        inner(COLOUR_SIDE, COLOUR_BORDER),
        inner(NORMAL_SIDE, NORMAL_BORDER),
    );
    [c[0], c[1], n[0], n[1]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_decode() {
        // Red and blue ends, first row of texels 0 1 2 3.
        let block = [0x00, 0xf8, 0x1f, 0x00, 0b1110_0100, 0, 0, 0];
        let t = bc1_texels(&block, 4);
        assert_eq!(&t[..4], &[255, 0, 0, 255]);
        assert_eq!(&t[4..8], &[0, 0, 255, 255]);
        assert_eq!(&t[8..12], &[170, 0, 85, 255]);
        assert_eq!(&t[12..16], &[85, 0, 170, 255]);
    }

    #[test]
    fn the_border_stays_outside() {
        let [scale, offset, ..] = inner_parts();
        assert!((offset * 512.0 - 4.0).abs() < 1e-4);
        assert!(((offset + scale) * 512.0 - 508.0).abs() < 1e-3);
    }
}
