//! Packs with finer data for a map: real heights and colour in
//! square tiles, read from one file while flying.
//!
//! Tiles lie on a quadtree: level 0 is 640 m wide, each level doubles that,
//! and `(ix, iz)` count from the north-west corner of the whole map. The file:
//!
//! | Bytes | What |
//! |---|---|
//! | 8 | `SORTIEHD` |
//! | 4 | [`FORMAT`], little endian like all numbers here |
//! | 4, 4 | length of the description, number of tiles |
//! | 8 | length of the file |
//! | 4 | CRC-32 of the two parts that follow |
//! | | description, RON ([`PackInfo`]) |
//! | 32 each | index: kind, level, 2 spare, ix, iz, place (8), length, CRC-32, 4 spare |
//! | | the tiles |
//!
//! `scripts/hd/bake.py` writes it. A pack only changes the picture: whatever
//! flies, drives or crashes uses the heights of the game itself, so that
//! players with and without it can meet.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use glam::DVec2;
use serde::{Deserialize, Serialize};

/// Version of the file layout this game reads.
pub const FORMAT: u32 = 1;
/// Ending of a pack's file name.
pub const EXTENSION: &str = "sortiepack";
const MAGIC: &[u8; 8] = b"SORTIEHD";
const HEADER: usize = 32;
const ENTRY: usize = 32;
/// Side of a tile of level 0, metres.
pub const TILE_M: f64 = 640.0;
/// Texels across a colour tile, with its border.
pub const COLOUR_SIDE: usize = 512;
/// Border texels on each side, which repeat the neighbour.
pub const COLOUR_BORDER: usize = 4;
/// Samples across a height tile, with its border.
pub const HEIGHT_SIDE: usize = 261;
/// Border samples on each side.
pub const HEIGHT_BORDER: usize = 2;
/// Height cells across a tile.
const CELLS: f64 = 256.0;
/// Largest description and index that are believed.
const MOST_TEXT: usize = 1 << 20;
const MOST_TILES: usize = 1 << 20;

/// Why a pack is refused. The texts are shown to the player.
#[derive(Debug, thiserror::Error)]
pub enum PackError {
    /// The file cannot be read.
    #[error("{path} cannot be read: {source}")]
    Io {
        /// File concerned.
        path: PathBuf,
        /// Underlying error.
        source: std::io::Error,
    },
    /// Some other kind of file.
    #[error("{0} is not a pack for Sortie")]
    NotAPack(PathBuf),
    /// Another layout.
    #[error(
        "{path} has pack format {found}, this game reads {FORMAT}: get the pack that belongs to this version"
    )]
    Format {
        /// File concerned.
        path: PathBuf,
        /// Its format.
        found: u32,
    },
    /// Cut short or changed.
    #[error("{path} is damaged ({what}): download it again")]
    Damaged {
        /// File concerned.
        path: PathBuf,
        /// What does not fit.
        what: String,
    },
}

/// What a pack says about itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackInfo {
    /// Name shown to the player.
    pub title: String,
    /// Folder name of its map.
    pub map: String,
    /// Edition of the contents, counting up.
    pub edition: u32,
    /// One or two sentences on what it holds.
    pub about: String,
    /// Sources and licences, one line each.
    pub credits: Vec<String>,
    /// Whether it has colour; without it the map's own is used.
    pub colour: bool,
}

/// What a tile holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Kind {
    /// Colour in BC1 blocks with its smaller copies.
    Colour = 0,
    /// Heights.
    Height = 1,
    /// Houses: a list for a tile of level 2.
    Houses = 2,
}

/// Which tile: level, then column and row from the north-west.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TileKey {
    /// 0 is the finest.
    pub level: u8,
    /// Column.
    pub ix: u32,
    /// Row.
    pub iz: u32,
}

impl TileKey {
    /// The tile of `level` over a place this far from the map's corner.
    pub fn at(level: u8, from_corner_m: DVec2) -> Option<Self> {
        let g = from_corner_m / Self::side_m(level);
        (g.x >= 0.0 && g.y >= 0.0).then_some(Self {
            level,
            ix: g.x as u32,
            iz: g.y as u32,
        })
    }

    /// Side of a tile, metres.
    pub fn side_m(level: u8) -> f64 {
        TILE_M * f64::from(1u32 << level)
    }

    /// The tile twice as wide that this one lies in.
    pub fn parent(self) -> Self {
        Self {
            level: self.level + 1,
            ix: self.ix / 2,
            iz: self.iz / 2,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    at: u64,
    len: u32,
    crc: u32,
}

/// An open pack.
#[derive(Debug)]
pub struct Pack {
    path: PathBuf,
    info: PackInfo,
    size_bytes: u64,
    index: HashMap<(Kind, TileKey), Entry>,
    file: File,
}

/// CRC-32 as in PNG and zip, eight bytes at a time.
pub fn crc32(data: &[u8]) -> u32 {
    const TABLES: [[u32; 256]; 8] = {
        let mut t = [[0u32; 256]; 8];
        let mut i = 0;
        while i < 256 {
            let mut c = i as u32;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 != 0 {
                    0xedb8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
                k += 1;
            }
            t[0][i] = c;
            i += 1;
        }
        let mut s = 1;
        while s < 8 {
            let mut i = 0;
            while i < 256 {
                let c = t[s - 1][i];
                t[s][i] = t[0][(c & 255) as usize] ^ (c >> 8);
                i += 1;
            }
            s += 1;
        }
        t
    };
    let mut c = !0u32;
    let (words, rest) = data.as_chunks::<8>();
    for w in words {
        let lo = u32::from_le_bytes([w[0], w[1], w[2], w[3]]) ^ c;
        c = TABLES[7][(lo & 255) as usize]
            ^ TABLES[6][(lo >> 8 & 255) as usize]
            ^ TABLES[5][(lo >> 16 & 255) as usize]
            ^ TABLES[4][(lo >> 24) as usize]
            ^ TABLES[3][w[4] as usize]
            ^ TABLES[2][w[5] as usize]
            ^ TABLES[1][w[6] as usize]
            ^ TABLES[0][w[7] as usize];
    }
    for b in rest {
        c = TABLES[0][((c ^ u32::from(*b)) & 255) as usize] ^ (c >> 8);
    }
    !c
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from(u32_at(b, at)) | u64::from(u32_at(b, at + 4)) << 32
}

/// Fills `out` from `at` on. The place is part of the call, not of the file, so
/// that threads can read at the same time.
#[cfg(unix)]
fn read_at(file: &File, out: &mut [u8], at: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, out, at)
}

/// As above; Windows may deliver less than was asked for.
#[cfg(windows)]
fn read_at(file: &File, mut out: &mut [u8], mut at: u64) -> std::io::Result<()> {
    while !out.is_empty() {
        match std::os::windows::fs::FileExt::seek_read(file, out, at) {
            Ok(0) => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                out = &mut out[n..];
                at += n as u64;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

impl Pack {
    /// Opens a pack and checks its description, its index and its length.
    pub fn open(path: &Path) -> Result<Self, PackError> {
        let io = |source| PackError::Io {
            path: path.to_path_buf(),
            source,
        };
        let damaged = |what: &str| PackError::Damaged {
            path: path.to_path_buf(),
            what: what.to_owned(),
        };
        let mut file = File::open(path).map_err(io)?;
        let size = file.metadata().map_err(io)?.len();
        let mut head = [0u8; HEADER];
        if size < HEADER as u64 {
            return Err(PackError::NotAPack(path.to_path_buf()));
        }
        file.read_exact(&mut head).map_err(io)?;
        if &head[..8] != MAGIC {
            return Err(PackError::NotAPack(path.to_path_buf()));
        }
        let found = u32_at(&head, 8);
        if found != FORMAT {
            return Err(PackError::Format {
                path: path.to_path_buf(),
                found,
            });
        }
        let (text, tiles) = (u32_at(&head, 12) as usize, u32_at(&head, 16) as usize);
        if text > MOST_TEXT || tiles > MOST_TILES {
            return Err(damaged("its header"));
        }
        if u64_at(&head, 20) != size {
            return Err(damaged("it is not complete"));
        }
        let mut body = vec![0u8; text + tiles * ENTRY];
        file.read_exact(&mut body)
            .map_err(|_| damaged("it is not complete"))?;
        if crc32(&body) != u32_at(&head, 28) {
            return Err(damaged("its index"));
        }
        let info: PackInfo = std::str::from_utf8(&body[..text])
            .ok()
            .and_then(|t| ron::from_str(t).ok())
            .ok_or_else(|| damaged("its description"))?;
        let mut index = HashMap::with_capacity(tiles);
        for e in body[text..].as_chunks::<ENTRY>().0 {
            let kind = match e[0] {
                0 => Kind::Colour,
                1 => Kind::Height,
                2 => Kind::Houses,
                // Something of a later edition.
                _ => continue,
            };
            let key = TileKey {
                level: e[1],
                ix: u32_at(e, 4),
                iz: u32_at(e, 8),
            };
            let entry = Entry {
                at: u64_at(e, 12),
                len: u32_at(e, 20),
                crc: u32_at(e, 24),
            };
            if entry.at + u64::from(entry.len) > size {
                return Err(damaged("its index"));
            }
            index.insert((kind, key), entry);
        }
        Ok(Self {
            path: path.to_path_buf(),
            info,
            size_bytes: size,
            index,
            file,
        })
    }

    /// What the pack says about itself.
    pub fn info(&self) -> &PackInfo {
        &self.info
    }

    /// Where the file is.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Size of the file.
    pub fn size_bytes(&self) -> u64 {
        self.size_bytes
    }

    /// Whether the pack has this tile.
    pub fn has(&self, kind: Kind, key: TileKey) -> bool {
        self.index.contains_key(&(kind, key))
    }

    /// Tiles of one kind.
    pub fn tiles(&self, kind: Kind) -> impl Iterator<Item = TileKey> {
        self.index
            .keys()
            .filter(move |(k, _)| *k == kind)
            .map(|(_, key)| *key)
    }

    fn damaged(&self, kind: Kind, key: TileKey, why: &str) -> PackError {
        PackError::Damaged {
            path: self.path.clone(),
            what: format!("{kind:?} tile {} {} {}: {why}", key.level, key.ix, key.iz),
        }
    }

    /// The bytes of a tile, checked; `None` if the pack has none there.
    pub fn read(&self, kind: Kind, key: TileKey) -> Result<Option<Vec<u8>>, PackError> {
        let Some(e) = self.index.get(&(kind, key)) else {
            return Ok(None);
        };
        let mut data = vec![0u8; e.len as usize];
        read_at(&self.file, &mut data, e.at).map_err(|source| PackError::Io {
            path: self.path.clone(),
            source,
        })?;
        if crc32(&data) != e.crc {
            return Err(self.damaged(kind, key, "wrong checksum"));
        }
        Ok(Some(data))
    }

    /// Reads every tile and compares its checksum; `progress` hears the share
    /// done.
    pub fn verify(&self, mut progress: impl FnMut(f32)) -> Result<(), PackError> {
        let mut all: Vec<_> = self.index.iter().collect();
        all.sort_unstable_by_key(|(_, e)| e.at);
        let count = all.len();
        for (i, ((kind, key), _)) in all.into_iter().enumerate() {
            self.read(*kind, *key)?;
            if i % 64 == 0 {
                progress(i as f32 / count as f32);
            }
        }
        progress(1.0);
        Ok(())
    }

    /// Colour tile as BC1 levels from 512 texels to 1.
    pub fn colour(&self, key: TileKey) -> Result<Option<Vec<Vec<u8>>>, PackError> {
        let Some(data) = self.read(Kind::Colour, key)? else {
            return Ok(None);
        };
        let (_, _, planes) = png_bytes(&data, png::BitDepth::Eight)
            .map_err(|e| self.damaged(Kind::Colour, key, &e))?;
        let mut levels = Vec::new();
        let (mut side, mut at) = (COLOUR_SIDE, 0);
        while side > 0 {
            let blocks = side.div_ceil(4).pow(2);
            let Some(part) = planes.get(at..at + blocks * 8) else {
                return Err(self.damaged(Kind::Colour, key, "too short"));
            };
            // The file has all first bytes, then all second ones and so on,
            // which packs tighter.
            let mut level = vec![0u8; blocks * 8];
            for (k, plane) in part.chunks_exact(blocks).enumerate() {
                for (block, b) in plane.iter().enumerate() {
                    level[block * 8 + k] = *b;
                }
            }
            levels.push(level);
            at += blocks * 8;
            side /= 2;
        }
        Ok(Some(levels))
    }

    /// Height tile.
    pub fn heights(&self, key: TileKey) -> Result<Option<HeightTile>, PackError> {
        let Some(data) = self.read(Kind::Height, key)? else {
            return Ok(None);
        };
        let bad = |e: &str| self.damaged(Kind::Height, key, e);
        if data.len() < 8 {
            return Err(bad("too short"));
        }
        let f = |at| f32::from_bits(u32_at(&data, at));
        let (w, h, px) = png_bytes(&data[8..], png::BitDepth::Sixteen).map_err(|e| bad(&e))?;
        if (w, h) != (HEIGHT_SIDE, HEIGHT_SIDE) {
            return Err(bad("wrong size"));
        }
        let samples = px
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_be_bytes(*b))
            .collect();
        Ok(Some(HeightTile {
            base_m: f(0),
            step_m: f(4),
            samples,
        }))
    }

    /// Houses of a tile of level 2, by the middle of each.
    pub fn houses(&self, key: TileKey) -> Result<Vec<House>, PackError> {
        let Some(data) = self.read(Kind::Houses, key)? else {
            return Ok(Vec::new());
        };
        let f = |b: &[u8], at| f32::from_bits(u32_at(b, at));
        Ok(data
            .as_chunks::<24>()
            .0
            .iter()
            .map(|b| House {
                from_corner_m: [f(b, 0), f(b, 4)],
                size_m: [f(b, 8), f(b, 12)],
                yaw: f(b, 16),
                height_m: f(b, 20),
            })
            .collect())
    }
}

/// Size and bytes of a grey PNG.
fn png_bytes(data: &[u8], depth: png::BitDepth) -> Result<(usize, usize, Vec<u8>), String> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(data))
        .read_info()
        .map_err(|e| e.to_string())?;
    let mut out = vec![0; reader.output_buffer_size().ok_or("too large")?];
    let info = reader.next_frame(&mut out).map_err(|e| e.to_string())?;
    if info.bit_depth != depth || info.color_type != png::ColorType::Grayscale {
        return Err("wrong kind of picture".to_owned());
    }
    out.truncate(info.buffer_size());
    Ok((info.width as usize, info.height as usize, out))
}

/// A real building, simplified to a box with a roof.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct House {
    /// Its middle, metres east and south of the map's north-west corner.
    pub from_corner_m: [f32; 2],
    /// Long and short side, metres.
    pub size_m: [f32; 2],
    /// Direction of the long side, radians from east towards south.
    pub yaw: f32,
    /// Height of the walls, metres.
    pub height_m: f32,
}

/// Heights of one tile, `HEIGHT_SIDE` a side with the border.
#[derive(Debug, Clone, PartialEq)]
pub struct HeightTile {
    base_m: f32,
    step_m: f32,
    samples: Vec<u16>,
}

impl HeightTile {
    /// Height of a sample, metres.
    pub fn sample_m(&self, i: usize, j: usize) -> f32 {
        self.base_m + f32::from(self.samples[j * HEIGHT_SIDE + i]) * self.step_m
    }

    /// Height at a place given in shares of the tile, 0 to 1.
    pub fn at(&self, u: f64, v: f64) -> f64 {
        let g = |t: f64| t.clamp(0.0, 1.0) * CELLS + HEIGHT_BORDER as f64;
        let (x, y) = (g(u), g(v));
        let (i, j) = (x as usize, y as usize);
        let (u, v) = (x - i as f64, y - j as f64);
        let s = |i, j| f64::from(self.sample_m(i, j));
        let top = s(i, j) + (s(i + 1, j) - s(i, j)) * u;
        let low = s(i, j + 1) + (s(i + 1, j + 1) - s(i, j + 1)) * u;
        top + (low - top) * v
    }

    /// Slopes for lighting: 256 texels a side, the slope east and south as
    /// signed bytes ([`slope_byte`]), sampled so that the border of
    /// [`NORMAL_BORDER`] texels repeats the neighbours.
    pub fn slope_texels(&self, level: u8) -> Vec<[u8; 2]> {
        let cell = (TileKey::side_m(level) / CELLS) as f32;
        let n = NORMAL_SIDE;
        let inner = (n - 2 * NORMAL_BORDER) as f32;
        let mut out = Vec::with_capacity(n * n);
        // Middle of texel `t` in samples.
        let place = |t: usize| {
            (t as f32 + 0.5 - NORMAL_BORDER as f32) / inner * CELLS as f32 + HEIGHT_BORDER as f32
        };
        // At every sample but the outermost first: each is used four times.
        let mut slopes = vec![(0.0f32, 0.0f32); HEIGHT_SIDE * HEIGHT_SIDE];
        for j in 1..HEIGHT_SIDE - 1 {
            for i in 1..HEIGHT_SIDE - 1 {
                let s = |i, j| self.sample_m(i, j);
                slopes[j * HEIGHT_SIDE + i] = (
                    (s(i + 1, j) - s(i - 1, j)) / (2.0 * cell),
                    (s(i, j + 1) - s(i, j - 1)) / (2.0 * cell),
                );
            }
        }
        let slope = |i: usize, j: usize| slopes[j * HEIGHT_SIDE + i];
        for b in 0..n {
            for a in 0..n {
                let (x, y) = (place(a), place(b));
                let most = HEIGHT_SIDE as f32 - 2.001;
                let (x, y) = (x.clamp(1.0, most - 1.0), y.clamp(1.0, most - 1.0));
                let (i, j) = (x as usize, y as usize);
                let (u, v) = (x - i as f32, y - j as f32);
                let (p, q, r, s) = (
                    slope(i, j),
                    slope(i + 1, j),
                    slope(i, j + 1),
                    slope(i + 1, j + 1),
                );
                let mix = |p: f32, q: f32, r: f32, s: f32| {
                    let top = p + (q - p) * u;
                    top + (r + (s - r) * u - top) * v
                };
                out.push([
                    slope_byte(mix(p.0, q.0, r.0, s.0)),
                    slope_byte(mix(p.1, q.1, r.1, s.1)),
                ]);
            }
        }
        out
    }
}

/// The smaller copies of square texels of two bytes, halved down to one texel:
/// the levels of a texture after the first, `side` a power of two.
pub fn halved(texels: &[u8], side: usize) -> Vec<Vec<u8>> {
    let mut levels: Vec<Vec<u8>> = Vec::new();
    let mut n = side;
    while n > 1 {
        let from = levels.last().map_or(texels, Vec::as_slice);
        let half = n / 2;
        let mut out = Vec::with_capacity(half * half * 2);
        for y in 0..half {
            for x in 0..half {
                let at = (y * 2 * n + x * 2) * 2;
                for c in at..at + 2 {
                    let sum: u16 = [c, c + 2, c + n * 2, c + n * 2 + 2]
                        .iter()
                        .map(|&k| u16::from(from[k]))
                        .sum();
                    out.push(((sum + 2) / 4) as u8);
                }
            }
        }
        levels.push(out);
        n = half;
    }
    levels
}

/// Texels across a tile of slopes, and its border.
pub const NORMAL_SIDE: usize = 256;
/// Border texels on each side.
pub const NORMAL_BORDER: usize = 2;

/// Slope in a byte: finer near level ground. `terrain.frag` undoes it.
pub fn slope_byte(s: f32) -> u8 {
    let t = s / (1.0 + s.abs());
    (127.5 + 127.5 * t).round().clamp(0.0, 255.0) as u8
}

/// Height tiles kept for the workers that build ground, 0.14 MB each. The trees
/// of the highest tier alone reach over more than a hundred.
const KEPT: usize = 256;
/// Tiles that each thread remembers for itself. A piece of ground lies on four
/// at most.
const AT_HAND: usize = 4;

/// A tile that a thread used last, with the [`PackHeights`] it is of.
type AtHand = (u64, TileKey, Option<Arc<HeightTile>>);

thread_local! {
    /// Newest first. A piece of ground asks for thousands of heights on the
    /// same few tiles; this spares all but the first a lock that every worker
    /// wants.
    static HAND: RefCell<Vec<AtHand>> = const { RefCell::new(Vec::new()) };
}

/// Heights of a pack at any place, from the finest tile there.
#[derive(Debug, Clone)]
pub struct PackHeights {
    pack: Arc<Pack>,
    kept: Arc<Mutex<Kept>>,
    /// Tells the tiles of one pack from those of the next.
    id: u64,
}

#[derive(Debug, Default)]
struct Kept {
    tiles: HashMap<TileKey, (u64, Option<Arc<HeightTile>>)>,
    clock: u64,
}

impl PackHeights {
    /// Reads from `pack` when asked.
    pub fn new(pack: Arc<Pack>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self {
            pack,
            kept: Arc::default(),
            id: NEXT.fetch_add(1, Ordering::Relaxed),
        }
    }

    /// As [`Self::tile`], from what this thread has at hand if it can.
    fn with_tile<T>(&self, key: TileKey, f: impl FnOnce(&HeightTile) -> T) -> Option<T> {
        HAND.with_borrow_mut(|hand| {
            match hand
                .iter()
                .position(|(id, k, _)| (*id, *k) == (self.id, key))
            {
                Some(0) => {}
                Some(i) => hand.swap(0, i),
                None => {
                    let tile = self.tile(key);
                    hand.truncate(AT_HAND - 1);
                    hand.insert(0, (self.id, key, tile));
                }
            }
            hand.first().and_then(|(_, _, t)| t.as_deref()).map(f)
        })
    }

    /// The heights of a tile, read once for all who ask.
    pub fn tile(&self, key: TileKey) -> Option<Arc<HeightTile>> {
        {
            let mut kept = self
                .kept
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            kept.clock += 1;
            let now = kept.clock;
            if let Some((used, tile)) = kept.tiles.get_mut(&key) {
                *used = now;
                return tile.clone();
            }
        }
        let tile = match self.pack.heights(key) {
            Ok(t) => t.map(Arc::new),
            Err(e) => {
                tracing::warn!("{e}");
                None
            }
        };
        let mut kept = self
            .kept
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = kept.clock;
        kept.tiles.insert(key, (now, tile.clone()));
        if kept.tiles.len() > KEPT {
            let old = kept.tiles.iter().min_by_key(|(_, (used, _))| *used);
            if let Some(key) = old.map(|(k, _)| *k) {
                kept.tiles.remove(&key);
            }
        }
        tile
    }

    /// Height this far from the map's north-west corner, if the pack has any.
    pub fn height_at(&self, from_corner_m: DVec2) -> Option<f64> {
        for level in 0..=4 {
            let key = TileKey::at(level, from_corner_m)?;
            if !self.pack.has(Kind::Height, key) {
                continue;
            }
            let side = TileKey::side_m(level);
            let g = from_corner_m / side - DVec2::new(f64::from(key.ix), f64::from(key.iz));
            if let Some(h) = self.with_tile(key, |tile| tile.at(g.x, g.y)) {
                return Some(h);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/sample.sortiepack")
    }

    fn scratch(name: &str, bytes: &[u8]) -> PathBuf {
        let path = std::env::temp_dir().join(format!("sortie-{}-{name}", std::process::id()));
        std::fs::write(&path, bytes).expect("writes");
        path
    }

    #[test]
    fn checksum_is_the_common_one() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn sample_pack_opens_and_is_whole() {
        let p = Pack::open(&sample()).expect("opens");
        p.verify(|_| {}).expect("whole");
        assert_eq!(p.info().map, "sierra");
        assert!(!p.info().credits.is_empty());
        let key = p.tiles(Kind::Height).next().expect("a height tile");
        let h = p.heights(key).expect("reads").expect("is there");
        assert!((0.0..4500.0).contains(&h.at(0.5, 0.5)));
        assert_eq!(h.slope_texels(key.level).len(), NORMAL_SIDE * NORMAL_SIDE);
        let key = p.tiles(Kind::Colour).next().expect("a colour tile");
        let c = p.colour(key).expect("reads").expect("is there");
        assert_eq!(c.len(), 10);
        assert_eq!(c[0].len(), 128 * 128 * 8);
        assert_eq!(c[9].len(), 8);
    }

    #[test]
    fn threads_read_at_the_same_time_and_agree() {
        let pack = Arc::new(Pack::open(&sample()).expect("opens"));
        let shared = PackHeights::new(pack.clone());
        let keys: Vec<TileKey> = pack.tiles(Kind::Height).collect();
        std::thread::scope(|s| {
            for t in 0..4 {
                let (pack, shared, keys) = (&pack, &shared, &keys);
                s.spawn(move || {
                    for i in 0..200 {
                        let key = keys[(i * 7 + t) % keys.len()];
                        let side = TileKey::side_m(key.level);
                        let share = DVec2::new(0.3, 0.7);
                        let corner = DVec2::new(f64::from(key.ix), f64::from(key.iz));
                        let got = shared.height_at((corner + share) * side);
                        // The finest tile there answers.
                        let finest = (0..=4)
                            .filter_map(|l| TileKey::at(l, (corner + share) * side))
                            .find(|k| pack.has(Kind::Height, *k))
                            .expect("one at least");
                        let g = (corner + share) * side / TileKey::side_m(finest.level)
                            - DVec2::new(f64::from(finest.ix), f64::from(finest.iz));
                        let own = pack.heights(finest).expect("reads").expect("is there");
                        assert_eq!(got, Some(own.at(g.x, g.y)));
                    }
                });
            }
        });
    }

    #[test]
    fn halves_are_means_down_to_one_texel() {
        let texels: Vec<u8> = (0..16u8).flat_map(|i| [i * 4, 100]).collect();
        let levels = halved(&texels, 4);
        assert_eq!(levels.len(), 2);
        // Texels 0, 1, 4 and 5.
        assert_eq!(levels[0][..2], [10, 100]);
        assert_eq!(levels[1], [30, 100]);
    }

    #[test]
    fn a_changed_byte_is_found() {
        let whole = std::fs::read(sample()).expect("reads");
        let last = whole.len() - 100;
        let mut bad = whole.clone();
        bad[last] ^= 1;
        let path = scratch("tile", &bad);
        let pack = Pack::open(&path).expect("header and index are fine");
        assert!(matches!(
            pack.verify(|_| {}),
            Err(PackError::Damaged { .. })
        ));
        let mut bad = whole.clone();
        bad[HEADER + 5] ^= 1;
        let index = scratch("index", &bad);
        assert!(matches!(Pack::open(&index), Err(PackError::Damaged { .. })));
        let short = scratch("short", &whole[..whole.len() / 2]);
        let e = Pack::open(&short).expect_err("cut short");
        assert!(e.to_string().contains("not complete"), "{e}");
        for p in [path, index, short] {
            let _ = std::fs::remove_file(p);
        }
    }

    #[test]
    fn other_files_and_formats_are_refused() {
        let text = scratch("text", &[b'x'; 200]);
        assert!(matches!(Pack::open(&text), Err(PackError::NotAPack(_))));
        let mut other = std::fs::read(sample()).expect("reads");
        other[8] = 99;
        let other = scratch("other", &other);
        assert!(matches!(
            Pack::open(&other),
            Err(PackError::Format { found: 99, .. })
        ));
        for p in [text, other] {
            let _ = std::fs::remove_file(p);
        }
    }

    #[test]
    fn heights_meet_at_tile_edges() {
        let slope = |i: usize| (i * 10) as u16;
        let tile = HeightTile {
            base_m: 100.0,
            step_m: 0.1,
            samples: (0..HEIGHT_SIDE * HEIGHT_SIDE)
                .map(|k| slope(k % HEIGHT_SIDE))
                .collect(),
        };
        // One metre up a cell, so 256 over the tile.
        assert!((tile.at(1.0, 0.3) - tile.at(0.0, 0.7) - 256.0).abs() < 0.01);
        let s = tile.slope_texels(0);
        let expected = slope_byte(1.0 / 2.5);
        assert!(
            s.iter()
                .all(|t| t[0].abs_diff(expected) <= 1 && t[1].abs_diff(128) <= 1)
        );
    }
}
