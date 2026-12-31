//! Colour and slopes of a pack ([`sortie_terrain::pack`]) on the ground:
//! tiles read and decoded on worker threads as the camera nears
//! them, within a fixed amount of texture memory.

use std::collections::HashMap;
use std::sync::Arc;

use glam::DVec2;
use sortie_gl::{CompressedFormat, Gl, GlError, TextureFormat, TileArray, TileFormat};
use sortie_terrain::pack::{
    COLOUR_BORDER, COLOUR_SIDE, Kind, NORMAL_BORDER, NORMAL_SIDE, Pack, PackError, PackHeights,
    TileKey, halved,
};

use crate::atmosphere::QualityTier;
use crate::uploads::UploadLimit;
use crate::worker::Pool;

pub(crate) const COLOUR_UNIT: u32 = 6;
pub(crate) const SLOPE_UNIT: u32 = 7;
/// Coarsest tiles in a pack.
const COARSEST: u8 = 4;
const WORKERS: usize = 2;
const MOST_WAITING: usize = 12;
/// Most tiles handed to the driver in one frame (0.35 MB each).
const UPLOADS_PER_FRAME: usize = 1;

/// Texture memory for tiles, or `None` where packs are not used. All of it is
/// taken at once. At most 119 tiles of 0.33 MiB were in view at a time in flights
/// from 200 m to 12 km; the rest keeps what is behind the jet for the way back.
fn budget_bytes(tier: QualityTier) -> Option<usize> {
    match tier {
        QualityTier::Potato => None,
        QualityTier::Medium => Some(96 << 20),
        QualityTier::High => Some(112 << 20),
    }
}

/// A tile as the workers deliver it, each part with all its smaller levels.
#[derive(Debug)]
struct Made {
    /// BC1 blocks, or sRGB texels where the driver has no BC1.
    colour: Option<Vec<Vec<u8>>>,
    slopes: Vec<Vec<u8>>,
}

/// Reads and decodes `key`; `None` if a part of it is missing. The heights come
/// from `heights`, which the workers of ground and plants share.
fn make(
    pack: &Pack,
    heights: &PackHeights,
    key: TileKey,
    bc1: bool,
) -> Result<Option<Made>, PackError> {
    let mut colour = pack.colour(key)?;
    if colour.is_some() != pack.info().colour {
        return Ok(None);
    }
    if !bc1 && let Some(levels) = &mut colour {
        for (i, level) in levels.iter_mut().enumerate() {
            *level = bc1_texels(level, (COLOUR_SIDE >> i).max(1));
        }
    }
    Ok(heights.tile(key).map(|h| {
        let whole = h.slope_texels(key.level).as_flattened().to_vec();
        let smaller = halved(&whole, NORMAL_SIDE);
        Made {
            colour,
            slopes: std::iter::once(whole).chain(smaller).collect(),
        }
    }))
}

/// Texels of a square BC1 picture, for drivers that cannot read it.
fn bc1_texels(blocks: &[u8], side: usize) -> Vec<u8> {
    let mut out = vec![255u8; side * side * 4];
    let across = side.div_ceil(4);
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
            // The smallest levels fill only a part of their block.
            if x >= side || y >= side {
                continue;
            }
            let at = (y * side + x) * 4;
            out[at..at + 3].copy_from_slice(&texel);
        }
    }
    out
}

#[derive(Debug)]
struct Slot {
    /// Its place in the arrays; none for a tile that could not be read.
    layer: Option<u32>,
    used: u64,
}

/// A tile to draw with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Tile {
    /// Corner in the world, one over the side, metres, and the layer: what
    /// `u_hd_rect` wants.
    pub(crate) rect: [f32; 4],
}

/// Room on the graphics card for the tiles of a pack, all taken at once.
#[derive(Debug)]
struct Room {
    colour: Option<TileArray>,
    slopes: TileArray,
}

impl Room {
    fn new(gl: &Gl, colour: bool, bc1: bool, budget: usize) -> Result<Self, GlError> {
        let (side, normal) = (COLOUR_SIDE as u32, NORMAL_SIDE as u32);
        let picture = colour.then_some(if bc1 {
            TileFormat::Blocks(CompressedFormat::Bc1Srgb)
        } else {
            TileFormat::Plain(TextureFormat::Srgba8)
        });
        let slope = TileFormat::Plain(TextureFormat::Rg8);
        let each = slope.tile_bytes(normal) + picture.map_or(0, |f| f.tile_bytes(side));
        let layers = ((budget / each) as u32).min(gl.caps().max_array_layers);
        // Without BC1 the levels were never filtered at an angle.
        let sharp = if bc1 { 4.0 } else { 1.0 };
        Ok(Self {
            colour: picture
                .map(|f| gl.create_tile_array(side, layers, f, sharp))
                .transpose()?,
            slopes: gl.create_tile_array(normal, layers, slope, 2.0)?,
        })
    }
}

/// The tiles of a pack that are on the graphics card.
#[derive(Debug)]
pub(crate) struct HdTiles {
    pack: Arc<Pack>,
    origin_m: DVec2,
    pool: Pool<TileKey, Result<Option<Made>, PackError>>,
    room: Room,
    /// Layers without a tile.
    free: Vec<u32>,
    slots: HashMap<TileKey, Slot>,
    frame: u64,
    wanted: Vec<TileKey>,
    /// Tiles that could not be read.
    broken: usize,
}

impl HdTiles {
    /// Shows the pack of `heights` on a map whose north-west corner is
    /// `origin_m`; `None` on tiers that go without, or if the driver has no
    /// room for it.
    pub(crate) fn new(
        gl: &Gl,
        pack: Arc<Pack>,
        heights: PackHeights,
        origin_m: DVec2,
        tier: QualityTier,
    ) -> Option<Self> {
        let budget = budget_bytes(tier)?;
        let colour = pack.info().colour;
        let mut bc1 = gl.caps().has_bc1_srgb() && !gl.caps().software_renderer;
        let mut room = Room::new(gl, colour, bc1, budget);
        if room.is_err() && bc1 {
            // Some drivers know BC1 but not in arrays.
            bc1 = false;
            room = Room::new(gl, colour, bc1, budget);
        }
        let room = room
            .inspect_err(|e| tracing::warn!("the pack is not shown: {e}"))
            .ok()?;
        let source = pack.clone();
        Some(Self {
            pool: Pool::new("pack-worker", WORKERS, move |key| {
                make(&source, &heights, key, bc1)
            }),
            pack,
            origin_m,
            free: (0..room.slopes.layers()).rev().collect(),
            room,
            slots: HashMap::new(),
            frame: 0,
            wanted: Vec::new(),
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
                if slot.layer.is_some() {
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

    /// Orders what [`Self::want`] noted and takes what is ready, within
    /// `limit`; a patient one until nothing is missing. True if anything came.
    pub(crate) fn prepare(&mut self, limit: &mut UploadLimit) -> Result<bool, GlError> {
        let wait = limit.is_patient();
        // Stable: within a level the nearest ground comes first.
        self.wanted.sort_by_key(|k| std::cmp::Reverse(k.level));
        for &key in &self.wanted {
            if self.pool.waiting() >= MOST_WAITING && !wait {
                break;
            }
            self.pool.order(key);
        }
        self.wanted.clear();
        let mut taken = 0;
        while wait || (taken < UPLOADS_PER_FRAME && limit.has_room()) {
            let Some(layer) = self.free_layer() else {
                break;
            };
            let Some((key, made)) = self.pool.take(wait) else {
                self.free.push(layer);
                break;
            };
            self.store(key, layer, made, limit)?;
            taken += 1;
        }
        self.frame += 1;
        Ok(taken > 0)
    }

    fn store(
        &mut self,
        key: TileKey,
        layer: u32,
        made: Result<Option<Made>, PackError>,
        limit: &mut UploadLimit,
    ) -> Result<(), GlError> {
        let made = made.unwrap_or_else(|e| {
            self.broken += 1;
            if self.broken <= 5 {
                tracing::warn!("{e}");
            }
            // Drawn as if the pack had nothing there.
            None
        });
        let filled = made.is_some();
        if let Some(made) = made {
            if let (Some(array), Some(levels)) = (&self.room.colour, &made.colour) {
                array.fill(layer, levels)?;
            }
            self.room.slopes.fill(layer, &made.slopes)?;
            let parts = made.colour.iter().flatten().chain(&made.slopes);
            limit.spend(parts.map(Vec::len).sum());
        } else {
            self.free.push(layer);
        }
        self.slots.insert(
            key,
            Slot {
                layer: filled.then_some(layer),
                used: self.frame,
            },
        );
        Ok(())
    }

    /// A layer for the next tile: an empty one, or that of the tile that was
    /// not seen for the longest time. `None` while all are in view.
    fn free_layer(&mut self) -> Option<u32> {
        if let Some(layer) = self.free.pop() {
            return Some(layer);
        }
        let held = self.slots.iter().filter(|(_, s)| s.layer.is_some());
        let (&key, slot) = held.min_by_key(|(_, s)| s.used)?;
        if slot.used + 2 >= self.frame {
            return None;
        }
        self.slots.remove(&key).and_then(|s| s.layer)
    }

    /// Binds the arrays that hold every tile.
    pub(crate) fn bind(&self) -> Result<(), GlError> {
        if let Some(colour) = &self.room.colour {
            colour.bind(COLOUR_UNIT)?;
        }
        self.room.slopes.bind(SLOPE_UNIT)
    }

    /// The finest tile over `key` that is there.
    pub(crate) fn over(&self, key: TileKey) -> Option<Tile> {
        let mut k = key;
        while k.level <= COARSEST {
            if let Some(layer) = self.slots.get(&k).and_then(|s| s.layer) {
                let side = TileKey::side_m(k.level);
                let corner = self.origin_m + DVec2::new(f64::from(k.ix), f64::from(k.iz)) * side;
                return Some(Tile {
                    rect: [
                        corner.x as f32,
                        corner.y as f32,
                        (1.0 / side) as f32,
                        layer as f32,
                    ],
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
        assert_eq!(bc1_texels(&block, 1), [255, 0, 0, 255]);
        assert_eq!(bc1_texels(&block, 2).len(), 16);
    }

    #[test]
    fn the_border_stays_outside() {
        let [scale, offset, ..] = inner_parts();
        assert!((offset * 512.0 - 4.0).abs() < 1e-4);
        assert!(((offset + scale) * 512.0 - 508.0).abs() < 1e-3);
    }
}
