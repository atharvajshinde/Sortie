//! Where the low clouds of a day are.
//!
//! The layout is a fixed function of the map, the [`Weather`] and the time,
//! so the picture, the simulation, a server and all its clients agree on
//! which cloud is where. The renderer draws a [`CloudField`]; everything that
//! has to know what a cloud hides asks a [`CloudMap`] made from it.
//!
//! Coordinates are the world's: x east, y up, z south, in metres. The field
//! repeats beyond its edges and drifts with the wind as a whole, so it is laid
//! out in a frame of its own; callers take the drift off first.

use std::f64::consts::TAU;

use glam::{DVec2, DVec3};

use crate::rng::{SplitMix64, hash2, hash2_unit};
use crate::sky_state::Weather;
use crate::storms::{StormCell, Storms};

/// Kinds of low cloud.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Species {
    /// Small fair-weather puffs, wider than high.
    Humilis,
    /// The usual summer cumulus.
    Mediocris,
    /// Towers that are still growing.
    Congestus,
    /// Flat rolls that join into a deck.
    Stratocumulus,
    /// A thundercloud under its anvil.
    Cumulonimbus,
}

/// Sizes of one kind, metres: from, to.
struct Build {
    half_width_m: (f64, f64),
    /// Height of the tallest part above the base.
    dome_m: (f64, f64),
    /// Length over width, along the wind.
    stretch: f64,
    /// Share of the dome's height left at the edge: towers stay narrow.
    shoulder: f64,
    puffs: u8,
}

impl Species {
    /// Every kind.
    pub const ALL: [Self; 5] = [
        Self::Humilis,
        Self::Mediocris,
        Self::Congestus,
        Self::Stratocumulus,
        Self::Cumulonimbus,
    ];

    /// ESTIMATED from textbook sizes, then set by eye.
    fn build(self) -> Build {
        match self {
            Self::Humilis => Build {
                half_width_m: (600.0, 1100.0),
                dome_m: (350.0, 600.0),
                stretch: 1.5,
                shoulder: 0.2,
                puffs: 7,
            },
            Self::Mediocris => Build {
                half_width_m: (800.0, 2000.0),
                dome_m: (500.0, 1000.0),
                stretch: 1.4,
                shoulder: 0.0,
                puffs: 12,
            },
            Self::Congestus => Build {
                half_width_m: (1200.0, 2100.0),
                dome_m: (1900.0, 3000.0),
                stretch: 1.15,
                shoulder: 0.0,
                puffs: 20,
            },
            Self::Stratocumulus => Build {
                half_width_m: (2300.0, 3000.0),
                dome_m: (350.0, 600.0),
                stretch: 1.3,
                shoulder: 0.8,
                puffs: 14,
            },
            Self::Cumulonimbus => Build {
                half_width_m: (2600.0, 3600.0),
                dome_m: (6200.0, 6800.0),
                stretch: 1.1,
                shoulder: 0.0,
                puffs: 34,
            },
        }
    }
}

/// How the cloud field is laid out over a map.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloudSettings {
    /// Spacing of the jittered grid that places clusters, in metres.
    pub cell_m: f64,
    /// Fraction of grid cells that hold a cluster.
    pub coverage: f64,
    /// How much that fraction differs from place to place, which makes
    /// groups and gaps.
    pub patchy: f64,
    /// Share of each of [`Species::ALL`]; they need not add up to one.
    pub mix: [f64; 5],
    /// Whether a closed deck lies under and between them.
    pub deck: bool,
    /// Lowest allowed cloud base, metres MSL.
    pub min_base_m: f64,
    /// Gap between the highest terrain and the cloud base, in metres.
    pub base_clearance_m: f64,
    /// Highest cloud base, metres MSL: bad weather hides the peaks.
    pub max_base_m: f64,
    /// How much higher the base is in some places than in others, metres; at
    /// most [`BASE_RISE_M`].
    pub ragged_m: f64,
    /// How far the field reaches beyond the map edge before it repeats, in
    /// metres.
    pub margin_m: f64,
    /// Seed for the deterministic layout.
    pub seed: u64,
}

impl CloudSettings {
    /// Lowest cloud base over a map that is `terrain_max_m` high, metres MSL.
    pub fn base_over(&self, terrain_max_m: f64) -> f64 {
        (terrain_max_m + self.base_clearance_m)
            .min(self.max_base_m)
            .max(self.min_base_m)
    }

    /// The low clouds of `weather`.
    pub fn of(weather: Weather) -> Self {
        let usual = Self {
            cell_m: 6500.0,
            coverage: 0.66,
            patchy: 0.35,
            mix: [0.35, 0.58, 0.07, 0.0, 0.0],
            deck: false,
            min_base_m: 3500.0,
            base_clearance_m: 350.0,
            max_base_m: f64::INFINITY,
            ragged_m: 140.0,
            margin_m: 14_000.0,
            seed: 0x5eed_c10d,
        };
        match weather {
            Weather::Clear => Self {
                coverage: 0.16,
                patchy: 0.15,
                mix: [1.0, 0.0, 0.0, 0.0, 0.0],
                ..usual
            },
            Weather::Scattered => usual,
            Weather::Broken => Self {
                cell_m: 3700.0,
                coverage: 0.90,
                patchy: 0.20,
                mix: [0.0, 0.6, 0.25, 0.15, 0.0],
                min_base_m: 2800.0,
                ragged_m: 260.0,
                ..usual
            },
            Weather::Overcast => Self {
                cell_m: 3400.0,
                coverage: 0.0,
                patchy: 0.0,
                deck: true,
                min_base_m: 2200.0,
                max_base_m: 3200.0,
                ragged_m: 320.0,
                ..usual
            },
            Weather::Storm => Self {
                cell_m: 4000.0,
                coverage: 0.55,
                patchy: 0.25,
                mix: [0.0, 0.45, 0.45, 0.0, 0.10],
                deck: true,
                min_base_m: 1900.0,
                max_base_m: 2700.0,
                ragged_m: 550.0,
                ..usual
            },
        }
    }
}

/// Look of a puff in the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PuffKind {
    /// A billow.
    Heap,
    /// Part of a flat deck.
    Roll,
    /// Part of the ice shield on top of a thundercloud.
    Anvil,
}

/// One rounded part of a cloud.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Puff {
    /// Centre in metres.
    pub center_m: DVec3,
    /// Half its width in metres.
    pub radius_m: f64,
    /// Half its height in metres.
    pub half_height_m: f64,
    /// What it looks like.
    pub kind: PuffKind,
    /// Which of the pictures of its kind, 0..4.
    pub tile: u8,
    /// Order within its cluster, or its anvil; lower tiers draw only the
    /// first ones.
    pub rank: u8,
    /// Puffs in that.
    pub of: u8,
}

/// Height and depth of the anvils, from the top of the layer down, metres.
pub const ANVIL_DEPTH_M: f64 = 1300.0;
/// Puffs of an anvil, after those of the tower.
const ANVIL_PUFFS: u8 = 14;

/// A cloud layer with a spatial grid, so that a search near one place does not
/// depend on the size of the map.
#[derive(Debug, Clone, PartialEq)]
pub struct CloudField {
    /// All puffs, cluster by cluster.
    pub puffs: Vec<Puff>,
    /// Lowest cloud base, metres MSL.
    pub base_m: f64,
    /// Highest tops, metres MSL.
    pub top_m: f64,
    /// How far the base rises above that in places, metres.
    pub ragged_m: f64,
    /// Its thunderclouds.
    pub storms: Storms,
    /// Grid north-west corner.
    origin: DVec2,
    /// Grid cell spacing in metres.
    cell_m: f64,
    /// Grid cells per side.
    cells: i64,
    /// For each cell `iz * cells + ix`: first puff, number of puffs.
    ranges: Vec<(u32, u32)>,
    /// Farthest that a puff reaches out of its cell, metres.
    reach_m: f64,
}

impl CloudField {
    /// Lays out clusters over the square map at `origin` with side `extent`
    /// whose highest point is `terrain_max_m`.
    pub fn generate(origin: DVec2, extent: f64, terrain_max_m: f64, s: &CloudSettings) -> Self {
        let lo = origin - DVec2::splat(s.margin_m);
        let cells = ((extent + 2.0 * s.margin_m) / s.cell_m).ceil() as i64;
        let mut field = Self {
            puffs: Vec::new(),
            base_m: s.base_over(terrain_max_m),
            top_m: 0.0,
            ragged_m: s.ragged_m,
            storms: Storms::default(),
            origin: lo,
            cell_m: s.cell_m,
            cells,
            ranges: Vec::with_capacity((cells * cells) as usize),
            reach_m: 0.0,
        };
        // Tall enough for the tallest kind that this weather has.
        let tallest = Species::ALL
            .iter()
            .zip(s.mix)
            .filter(|(k, share)| {
                let deck = s.deck && **k == Species::Stratocumulus;
                deck || (*share > 0.0 && s.coverage > 0.0)
            })
            .map(|(k, _)| k.build().dome_m.1)
            .fold(0.0, f64::max);
        field.top_m = field.base_m + tallest + s.ragged_m + 150.0;
        field.storms = Storms {
            cells: Vec::new(),
            side_m: cells as f64 * s.cell_m,
            base_m: field.base_m,
            top_m: field.top_m,
        };
        for iz in 0..cells {
            for ix in 0..cells {
                let start = field.puffs.len() as u32;
                let deck = s.deck.then_some(Species::Stratocumulus);
                for (kind, salt) in [(deck, 0xDEC), (species_at(s, cells, ix, iz), 0)] {
                    let Some(kind) = kind else { continue };
                    let mut rng = SplitMix64::new(hash2(s.seed ^ salt, ix, iz));
                    let jitter = DVec2::new(rng.next_f64(), rng.next_f64());
                    // Small puffs keep closer to lines along the wind.
                    let across = if kind == Species::Humilis { 0.3 } else { 0.7 };
                    let at = DVec2::new(
                        ix as f64 + 0.15 + 0.7 * jitter.x,
                        iz as f64 + 0.5 + across * (jitter.y - 0.5),
                    );
                    field.add_cluster(kind, lo + at * s.cell_m, &mut rng);
                }
                let count = field.puffs.len() as u32 - start;
                field.ranges.push((start, count));
                let cell = lo + DVec2::new(ix as f64, iz as f64) * s.cell_m;
                for p in &field.puffs[start as usize..] {
                    let c = DVec2::new(p.center_m.x, p.center_m.z);
                    let out = (cell - c).max(c - cell - DVec2::splat(s.cell_m));
                    field.reach_m = field.reach_m.max(out.max_element() + p.radius_m);
                }
            }
        }
        field
    }

    fn add_cluster(&mut self, kind: Species, c: DVec2, rng: &mut SplitMix64) {
        let b = kind.build();
        let half_w = rng.range_f64(b.half_width_m.0, b.half_width_m.1);
        let dome = rng.range_f64(b.dome_m.0, b.dome_m.1);
        let storm = kind == Species::Cumulonimbus;
        let look = if kind == Species::Stratocumulus {
            PuffKind::Roll
        } else {
            PuffKind::Heap
        };
        let tall = dome / half_w > 1.0;
        for k in 0..b.puffs {
            // The first is the middle, so few puffs still make the cloud.
            let (a, share) = (rng.next_f64() * TAU, rng.next_f64().sqrt() * 0.85);
            let edge = if k == 0 { 0.0 } else { share };
            let mut radius_m = half_w * (0.30 + 0.22 * rng.next_f64()) * (1.0 - 0.35 * edge);
            if k == 0 {
                radius_m = half_w * 0.6;
            }
            // Rolls are flat.
            let half_height_m = if look == PuffKind::Roll {
                radius_m.min(450.0)
            } else {
                radius_m
            };
            let mut out = half_w * edge;
            let room = b.shoulder + (1.0 - b.shoulder) * (1.0 - edge * edge);
            let mut rise = dome * room * (0.35 + 0.65 * rng.next_f64());
            if tall {
                // Stacked, leaning in towards the top, in an order that makes
                // a whole tower out of any number of them.
                let up = (f64::from(k) * 0.618_034).fract();
                out *= 1.0 - 0.55 * up;
                rise = (dome - radius_m) * up;
            }
            let off = DVec2::new(a.cos() * out * b.stretch, a.sin() * out);
            let y = (self.base_m + half_height_m * 0.45 + rise)
                .min(self.top_m - half_height_m * 0.4)
                .max(self.base_m + half_height_m * 0.4);
            self.puffs.push(Puff {
                center_m: DVec3::new(c.x + off.x, y, c.y + off.y),
                radius_m,
                half_height_m,
                kind: look,
                tile: rng.below(4) as u8,
                rank: k,
                of: b.puffs,
            });
        }
        if !storm {
            return;
        }
        self.storms.cells.push(StormCell {
            at_m: c,
            half_width_m: half_w,
        });
        for k in 0..ANVIL_PUFFS {
            // The wind high up draws the ice out to one side.
            let (a, share) = (rng.next_f64() * TAU, rng.next_f64().sqrt());
            let off = DVec2::new(a.cos() * 1.5 + 0.55, a.sin()) * (half_w * 1.5 * share);
            self.puffs.push(Puff {
                center_m: DVec3::new(c.x + off.x, self.top_m - 0.55 * ANVIL_DEPTH_M, c.y + off.y),
                radius_m: half_w * rng.range_f64(0.55, 0.8),
                half_height_m: 0.5 * ANVIL_DEPTH_M,
                kind: PuffKind::Anvil,
                tile: rng.below(4) as u8,
                rank: k,
                of: ANVIL_PUFFS,
            });
        }
    }

    /// Corner of the field and the side after which it repeats, in metres.
    pub fn tile_m(&self) -> (DVec2, f64) {
        (self.origin, self.cells as f64 * self.cell_m)
    }

    /// Calls `f(puff_index, shift)` for every puff that may touch the
    /// rectangle from `min_xz` to `max_xz`, and some beyond it. `shift` moves
    /// the puff to the copy of the field that is meant.
    pub fn for_each_in_rect(&self, min_xz: DVec2, max_xz: DVec2, mut f: impl FnMut(usize, DVec2)) {
        let pad = DVec2::splat(self.reach_m);
        let lo = ((min_xz - pad - self.origin) / self.cell_m).floor();
        let hi = ((max_xz + pad - self.origin) / self.cell_m).floor();
        let n = self.cells;
        for iz in lo.y as i64..=hi.y as i64 {
            for ix in lo.x as i64..=hi.x as i64 {
                let (wx, wz) = (ix.rem_euclid(n), iz.rem_euclid(n));
                let (start, count) = self.ranges[(wz * n + wx) as usize];
                let shift = DVec2::new((ix - wx) as f64, (iz - wz) as f64) * self.cell_m;
                for i in start..start + count {
                    f(i as usize, shift);
                }
            }
        }
    }
}

/// What grows in a grid cell, if anything.
fn species_at(s: &CloudSettings, cells: i64, ix: i64, iz: i64) -> Option<Species> {
    let (thin, choice) = (0x7A1u64, 0x3C7u64);
    // Slow variation over groups of three cells, which repeats as the field does.
    let g = DVec2::new(ix as f64, iz as f64) / 3.0;
    let (i, j) = (g.x.floor() as i64, g.y.floor() as i64);
    let f = g - g.floor();
    let wrap = (cells / 3).max(1);
    let at = |di: i64, dj: i64| {
        let (x, z) = ((i + di).rem_euclid(wrap), (j + dj).rem_euclid(wrap));
        f64::from(hash2_unit(s.seed ^ thin, x, z))
    };
    let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let near = lerp(at(0, 0), at(1, 0), f.x);
    let far = lerp(at(0, 1), at(1, 1), f.x);
    let here = s.coverage + s.patchy * (2.0 * lerp(near, far, f.y) - 1.0);
    if f64::from(hash2_unit(s.seed, ix, iz)) >= here {
        return None;
    }
    let mut pick = f64::from(hash2_unit(s.seed ^ choice, ix, iz)) * s.mix.iter().sum::<f64>();
    for (k, share) in Species::ALL.into_iter().zip(s.mix) {
        pick -= share;
        if pick < 0.0 {
            return Some(k);
        }
    }
    None
}

/// Loss of light in the thickest cloud, per metre. The ray march in
/// `cloud_volume.frag` has the same number.
pub const EXTINCTION_PER_M: f64 = 0.016;
/// Depth over which a cloud closes up below its outline, metres; also in the
/// shader.
const RIM_M: f64 = 730.0;
/// Highest rise of the base, metres, which the texture stores as 1; also in
/// the shader.
pub const BASE_RISE_M: f64 = 600.0;
/// Heights against the base between which a cloud begins; also in the shader.
const FLOOR_M: (f64, f64) = (-40.0, 230.0);
/// Sizes of the bulges of the base, metres, and their shares.
const BULGES: [(f64, f64); 3] = [(7_000.0, 0.5), (2_600.0, 0.32), (900.0, 0.18)];
/// What the billows eat of a cloud on average; in the shader it is noise.
const EATEN: f64 = 0.34;
/// Optical depth through which nothing can be made out: 5% of the contrast
/// is left.
pub const HIDING_DEPTH: f64 = 3.0;

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Farthest that an outline is bent, metres, times two.
const BEND_M: f64 = 1_900.0;

/// Height of the base over its lowest place, `0..=1`, on a grid of `n`² that
/// repeats after `side_m`.
fn bulges(n: usize, side_m: f64, seed: u64) -> Vec<f32> {
    let mut out = vec![0.0f32; n * n];
    for (k, (size_m, share)) in BULGES.into_iter().enumerate() {
        let across = (side_m / size_m).round().max(1.0);
        let corner = |x: f64, z: f64| {
            let (i, j) = ((x % across) as i64, (z % across) as i64);
            f64::from(hash2_unit(seed + k as u64, i, j))
        };
        for (at, v) in out.iter_mut().enumerate() {
            let p = DVec2::new((at % n) as f64, (at / n) as f64) * (across / n as f64);
            let c = p.floor();
            let t = p - c;
            let t = t * t * (DVec2::splat(3.0) - 2.0 * t);
            let near = corner(c.x, c.y) * (1.0 - t.x) + corner(c.x + 1.0, c.y) * t.x;
            let far = corner(c.x, c.y + 1.0) * (1.0 - t.x) + corner(c.x + 1.0, c.y + 1.0) * t.x;
            *v += ((near + (far - near) * t.y) * share) as f32;
        }
    }
    out
}

/// A value of a grid of `n`² that repeats, `g` cells from its corner.
fn blend(values: &[f32], n: usize, g: DVec2) -> f64 {
    let n = n as i64;
    let g = g - 0.5;
    let (i, j) = (g.x.floor() as i64, g.y.floor() as i64);
    let f = g - g.floor();
    let at = |i: i64, j: i64| {
        let k = j.rem_euclid(n) * n + i.rem_euclid(n);
        f64::from(values.get(k as usize).copied().unwrap_or(0.0))
    };
    let near = at(i, j) + (at(i + 1, j) - at(i, j)) * f.x;
    let far = at(i, j + 1) + (at(i + 1, j + 1) - at(i, j + 1)) * f.x;
    near + (far - near) * f.y
}

/// Map of the clouds from above: how high they reach and where the anvils
/// are. It repeats beyond its edges.
#[derive(Clone, PartialEq)]
pub struct CloudMap {
    /// Cloud tops above `base_m`, metres, row by row.
    pub tops_m: Vec<f32>,
    /// Where the clouds begin above `base_m`, metres.
    pub floors_m: Vec<f32>,
    /// Thickness of the anvil, `0..=1`; empty where the weather has none.
    pub anvils: Vec<f32>,
    /// Texels per side.
    pub size: usize,
    /// Lowest cloud base, metres MSL.
    pub base_m: f64,
    /// Top of the layer, metres MSL.
    pub top_m: f64,
    /// The thunderclouds among them.
    pub storms: Storms,
    origin: DVec2,
    side_m: f64,
}

impl std::fmt::Debug for CloudMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CloudMap")
            .field("size", &self.size)
            .field("base_m", &self.base_m)
            .field("top_m", &self.top_m)
            .finish_non_exhaustive()
    }
}

impl CloudMap {
    /// Texels per side for asking questions; pictures use finer maps.
    pub const SIZE: usize = 1024;

    /// Looks at `field` from above.
    pub fn new(field: &CloudField, size: usize) -> Self {
        let (origin, side_m) = field.tile_m();
        Self::over(field, origin, side_m, size)
    }

    fn over(field: &CloudField, origin: DVec2, side_m: f64, size: usize) -> Self {
        let mut tops_m = vec![0.0f32; size * size];
        let iced = field.puffs.iter().any(|p| p.kind == PuffKind::Anvil);
        let mut anvils = vec![0.0f32; if iced { size * size } else { 0 }];
        let texel = side_m / size as f64;
        let depth = field.top_m - field.base_m;
        let wrap = |k: i64| k.rem_euclid(size as i64) as usize;
        for p in &field.puffs {
            // Wider than the puff: the billows eat the rim.
            let r = p.radius_m * 1.7;
            let c = (DVec2::new(p.center_m.x, p.center_m.z) - origin) / texel;
            let rt = r / texel;
            let height = p.center_m.y - field.base_m + p.half_height_m * 0.9;
            // Low clouds are mounds; the parts of a tower have steep sides.
            let steep = 0.8 - 0.45 * smoothstep(1200.0, 2400.0, height);
            for j in (c.y - rt).floor() as i64..=(c.y + rt).ceil() as i64 {
                for i in (c.x - rt).floor() as i64..=(c.x + rt).ceil() as i64 {
                    let d = DVec2::new(i as f64 + 0.5, j as f64 + 0.5).distance(c) * texel;
                    if d >= r {
                        continue;
                    }
                    let rim = 1.0 - (d / r).powi(2);
                    let at = wrap(j) * size + wrap(i);
                    if p.kind == PuffKind::Anvil {
                        anvils[at] = anvils[at].max(rim as f32);
                        continue;
                    }
                    let share = match p.kind {
                        PuffKind::Roll => 0.95,
                        _ => 0.72 + 0.2 * smoothstep(1200.0, 2400.0, height),
                    };
                    let v = height * share * rim.powf(steep);
                    // Overlapping puffs add up softly, so a cluster is one
                    // mound with the tallest part where they crowd.
                    let old = f64::from(tops_m[at]);
                    let (lo, hi) = (old.min(v), old.max(v));
                    let limit = 0.95 * depth;
                    let sum = hi + 0.22 * lo * (1.0 - (hi / 1100.0).min(1.0));
                    tops_m[at] = sum.min(limit) as f32;
                }
            }
        }
        let coarse = size.min(512);
        // No cloud is round: big swellings bend every outline.
        let bend = [0xBE2Du64, 0xBE3D].map(|seed| bulges(coarse, side_m, seed));
        let bent = |values: &[f32]| -> Vec<f32> {
            let texel_of = |i: usize| DVec2::new((i % size) as f64, (i / size) as f64) + 0.5;
            (0..values.len())
                .map(|i| {
                    let g = texel_of(i);
                    let at = g * (coarse as f64 / size as f64);
                    let [x, z] = [0, 1].map(|k| blend(&bend[k], coarse, at) - 0.5);
                    blend(values, size, g + DVec2::new(x, z) * (BEND_M / texel)) as f32
                })
                .collect()
        };
        let (mut tops_m, anvils) = (bent(&tops_m), bent(&anvils));
        // Under a thundercloud the base hangs lowest.
        let rises = bulges(coarse, side_m, 0xBA5E);
        let floors_m = (0..size * size)
            .map(|i| {
                let g = DVec2::new((i % size) as f64, (i / size) as f64) + 0.5;
                let rise = blend(&rises, coarse, g * (coarse as f64 / size as f64));
                let hangs = smoothstep(1_800.0, 4_200.0, f64::from(tops_m[i]));
                (field.ragged_m * rise * (1.0 - hangs)) as f32
            })
            .collect::<Vec<f32>>();
        // The clouds keep their thickness.
        for (top, floor) in tops_m.iter_mut().zip(&floors_m) {
            if *top > 0.0 {
                *top += floor;
            }
        }
        Self {
            tops_m,
            floors_m,
            anvils,
            size,
            base_m: field.base_m,
            top_m: field.top_m,
            storms: field.storms.clone(),
            origin,
            side_m,
        }
    }

    /// Corner of the map and its side, metres.
    pub fn tile_m(&self) -> (DVec2, f64) {
        (self.origin, self.side_m)
    }

    fn sample(&self, values: &[f32], xz: DVec2) -> f64 {
        let g = (xz - self.origin) / self.side_m * self.size as f64;
        blend(values, self.size, g)
    }

    /// Thickness of the cloud at a place in the field's frame: 0 is clear
    /// air, 1 the densest.
    pub fn density(&self, at: DVec3) -> f64 {
        if at.y <= self.base_m + FLOOR_M.0 || at.y >= self.top_m {
            return 0.0;
        }
        let xz = DVec2::new(at.x, at.z);
        let y = at.y - self.base_m;
        let floor = smoothstep(FLOOR_M.0, FLOOR_M.1, y - self.sample(&self.floors_m, xz));
        let body = ((self.sample(&self.tops_m, xz) - y) / RIM_M).clamp(0.0, 1.0) * floor;
        let heap = smoothstep(0.0, 0.22, body - EATEN);
        let below_top = self.top_m - at.y;
        if self.anvils.is_empty() || below_top > ANVIL_DEPTH_M {
            return heap;
        }
        // Thick in the middle, a wedge towards the rim.
        let deep = ANVIL_DEPTH_M * self.sample(&self.anvils, xz).sqrt();
        let ice = (below_top.min(deep - below_top) / 350.0).clamp(0.0, 1.0);
        heap.max(0.6 * smoothstep(0.15, 0.6, ice))
    }

    /// Optical depth of the cloud between two places in the field's frame, or
    /// `enough` as soon as it is that much.
    pub fn depth_between(&self, a: DVec3, b: DVec3, enough: f64) -> f64 {
        /// Shortest step, metres, and most steps.
        const STEP_M: f64 = 70.0;
        const MOST: f64 = 200.0;
        // Only the part inside the layer.
        let (lo, hi) = (self.base_m + FLOOR_M.0, self.top_m);
        let rise = b.y - a.y;
        let (mut t0, mut t1) = (0.0f64, 1.0f64);
        if rise.abs() < 1e-6 {
            if a.y <= lo || a.y >= hi {
                return 0.0;
            }
        } else {
            let (u, v) = ((lo - a.y) / rise, (hi - a.y) / rise);
            t0 = t0.max(u.min(v));
            t1 = t1.min(u.max(v));
        }
        let length = (b - a).length() * (t1 - t0);
        if t1 <= t0 || length <= 0.0 {
            return 0.0;
        }
        let steps = (length / STEP_M).ceil().clamp(1.0, MOST);
        let ds = length / steps;
        let mut depth = 0.0;
        for k in 0..steps as u32 {
            let t = t0 + (t1 - t0) * (f64::from(k) + 0.5) / steps;
            depth += self.density(a.lerp(b, t)) * EXTINCTION_PER_M * ds;
            if depth >= enough {
                return enough;
            }
        }
        depth
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAP: (f64, f64, f64) = (-20_480.0, 40_960.0, 1_500.0);

    fn field(w: Weather) -> CloudField {
        let (lo, side, top) = MAP;
        CloudField::generate(DVec2::splat(lo), side, top, &CloudSettings::of(w))
    }

    fn map(w: Weather) -> CloudMap {
        CloudMap::new(&field(w), 512)
    }

    /// Share of straight looks up through the layer that meet a cloud.
    fn cover(m: &CloudMap) -> f64 {
        let (o, side) = m.tile_m();
        let n = 48;
        let met = (0..n * n)
            .filter(|k| {
                let g = DVec2::new(f64::from(k % n), f64::from(k / n)) + 0.5;
                let p = o + g * (side / f64::from(n));
                let from = DVec3::new(p.x, 0.0, p.y);
                let to = from + DVec3::Y * 20_000.0;
                m.depth_between(from, to, 1.0) >= 1.0
            })
            .count();
        met as f64 / f64::from(n * n)
    }

    #[test]
    fn worse_weather_covers_more_of_the_sky() {
        let c = Weather::ALL.map(|w| cover(&map(w)));
        assert!(c[0] < 0.06, "clear {}", c[0]);
        assert!((0.08..0.40).contains(&c[1]), "scattered {}", c[1]);
        assert!((0.45..0.88).contains(&c[2]), "broken {}", c[2]);
        assert!(c[3] > 0.93, "overcast {}", c[3]);
        assert!(c[4] > 0.75, "storm {}", c[4]);
    }

    #[test]
    fn layers_clear_the_highest_terrain_and_hold_every_puff() {
        for w in Weather::ALL {
            let (lo, side, _) = MAP;
            let f = CloudField::generate(DVec2::splat(lo), side, 4440.0, &CloudSettings::of(w));
            // Only bad weather comes down on the peaks.
            let low = matches!(w, Weather::Overcast | Weather::Storm);
            assert_eq!(f.base_m < 4440.0, low, "{w:?}");
            assert!((1900.0..=4440.0 + 350.0).contains(&f.base_m));
            assert!(f.ragged_m <= BASE_RISE_M);
            for p in &f.puffs {
                assert!(p.center_m.y >= f.base_m && p.center_m.y <= f.top_m, "{p:?}");
                assert!(p.tile < 4 && p.rank < p.of, "{p:?}");
            }
            assert_eq!(
                f,
                CloudField::generate(DVec2::splat(lo), side, 4440.0, &CloudSettings::of(w))
            );
        }
    }

    #[test]
    fn only_a_storm_reaches_the_upper_air() {
        for w in Weather::ALL {
            let f = field(w);
            assert_eq!(f.top_m - f.base_m > 5_000.0, w == Weather::Storm, "{w:?}");
            assert_eq!(!map(w).anvils.is_empty(), w == Weather::Storm);
        }
    }

    #[test]
    fn no_two_places_of_a_storm_have_the_same_ceiling() {
        let m = map(Weather::Storm);
        let (lo, hi) = m
            .floors_m
            .iter()
            .fold((f32::MAX, 0.0f32), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
        assert!(lo < 60.0 && hi > 350.0, "{lo} to {hi}");
        // It rises and falls gently, over the seam of the map too.
        for i in 0..m.size {
            let (a, b) = (m.floors_m[i], m.floors_m[i + m.size]);
            assert!((a - b).abs() < 160.0);
            let far = m.floors_m[i + (m.size - 1) * m.size];
            assert!((a - far).abs() < 160.0);
        }
    }

    #[test]
    fn a_cloud_hides_what_is_behind_it_and_nothing_beside_it() {
        let f = CloudField {
            puffs: vec![Puff {
                center_m: DVec3::new(0.0, 5200.0, 0.0),
                radius_m: 800.0,
                half_height_m: 800.0,
                kind: PuffKind::Heap,
                tile: 0,
                rank: 0,
                of: 1,
            }],
            base_m: 4800.0,
            top_m: 5900.0,
            ragged_m: 0.0,
            storms: Storms::default(),
            origin: DVec2::splat(-10_000.0),
            cell_m: 20_000.0,
            cells: 1,
            ranges: vec![(0, 1)],
            reach_m: 0.0,
        };
        let m = CloudMap::new(&f, 256);
        let hides = |a: [f64; 3], b: [f64; 3]| {
            m.depth_between(DVec3::from(a), DVec3::from(b), HIDING_DEPTH) >= HIDING_DEPTH
        };
        assert!(hides([-4_000.0, 5_000.0, 0.0], [4_000.0, 5_000.0, 0.0]));
        assert!(hides([0.0, 3_000.0, 0.0], [0.0, 8_000.0, 0.0]));
        // Below, above, beside, and on the near side of it.
        assert!(!hides([-4_000.0, 4_500.0, 0.0], [4_000.0, 4_500.0, 0.0]));
        assert!(!hides([-4_000.0, 5_950.0, 0.0], [4_000.0, 5_950.0, 0.0]));
        assert!(!hides(
            [-4_000.0, 5_000.0, 3_000.0],
            [4_000.0, 5_000.0, 3_000.0]
        ));
        assert!(!hides([-4_000.0, 5_000.0, 0.0], [-2_000.0, 5_000.0, 0.0]));
        // The next copy of the field hides as well.
        assert!(hides([16_000.0, 5_000.0, 0.0], [24_000.0, 5_000.0, 0.0]));
        // It is the same from both ends.
        let (a, b) = (
            DVec3::new(-900.0, 4_700.0, 200.0),
            DVec3::new(500.0, 5_400.0, 0.0),
        );
        let (there, back) = (m.depth_between(a, b, 99.0), m.depth_between(b, a, 99.0));
        assert!((there - back).abs() < 1e-6 && there > 0.0);
    }

    #[test]
    fn the_grid_finds_every_puff_near_a_place() {
        for w in [Weather::Scattered, Weather::Storm] {
            let f = field(w);
            let (_, side) = f.tile_m();
            let near = 6_000.0;
            // In the middle, over the seam between two copies, far outside.
            for c in [
                DVec2::new(1_234.0, -3_456.0),
                DVec2::new(-34_000.0, 34_000.0),
                DVec2::splat(3.0 * side),
            ] {
                let touches = |to: DVec2, r: f64| to.abs().max_element() < near + r;
                let mut found = Vec::new();
                f.for_each_in_rect(c - near, c + near, |i, shift| {
                    let p = &f.puffs[i];
                    let at = DVec2::new(p.center_m.x, p.center_m.z) + shift;
                    if touches(at - c, p.radius_m) {
                        found.push(i);
                    }
                });
                let mut all: Vec<usize> = (0..f.puffs.len())
                    .filter(|&i| {
                        let p = &f.puffs[i];
                        let to = DVec2::new(p.center_m.x, p.center_m.z) - c;
                        touches(to - (to / side).round() * side, p.radius_m)
                    })
                    .collect();
                found.sort_unstable();
                all.sort_unstable();
                assert!(!all.is_empty());
                assert_eq!(found, all, "{w:?} {c}");
            }
        }
    }
}
