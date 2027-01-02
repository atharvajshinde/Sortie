//! Shape between the height samples.
//!
//! The elevation data has a sample every 20 m (core) or 80 m (outer). Below
//! that this module invents ground: gullies that run down slopes, broken rock
//! on steep faces, and shallow washes and hummocks on flat land. It is a pure
//! function of the map, so the simulation, a server without a picture and the
//! renderer all stand on the same ground.
//!
//! The invented part comes from one tiling table of heights, [`Table`]. The
//! terrain shader samples the slopes of the same table with the same formula
//! (`relief_slope` in `data/shaders/ground.frag`), which is how far mountains
//! show the ridges that the mesh only has near the camera. **Change both or
//! neither.**

use std::sync::{Arc, OnceLock};

use glam::DVec2;

use crate::desc::{AirfieldDesc, Terrain};
use crate::heightfield::Heightfield;
use crate::landuse::{LandUse, LandUseMap};
use crate::noise::gradient_tiling;
use crate::par;

/// Texels along a side of the table.
pub const TABLE_SIZE: usize = 512;
/// Side of the ground that one tile of gullies covers, metres.
pub const GULLY_TILE_M: f64 = 620.0;
/// Side of the ground that one tile of broken rock covers, metres.
pub const CRAG_TILE_M: f64 = 173.0;
/// Directions between which the gullies are blended, over half a turn.
pub const GULLY_WAYS: usize = 8;
/// Deepest gully from its shoulders to its floor, metres.
pub const GULLY_M: f64 = 7.0;
/// Height of broken rock on a steep face, metres.
pub const CRAG_M: f64 = 4.2;
/// Height of the hummocks on flat, open ground, metres.
pub const HUMMOCK_M: f64 = 0.35;
/// Slopes (rise over run) between which gullies and crags grow to full size.
pub const GULLY_SLOPE: (f64, f64) = (0.06, 0.70);
pub const CRAG_SLOPE: (f64, f64) = (0.45, 1.15);

const SEED: u64 = 0x7265_6c69_6566;

/// Heights that tile, 0 at their average and about -1 to 1.
#[derive(Debug)]
pub struct Table {
    /// Ridges along v: gullies for slopes that fall along v.
    gully: Vec<f32>,
    /// Broken rock without a direction.
    crag: Vec<f32>,
}

/// Height and slope (per texel) of a table at `(u, v)` in tiles.
fn sample(t: &[f32], u: f64, v: f64) -> f64 {
    let n = TABLE_SIZE as f64;
    let (x, y) = (u * n, v * n);
    let (xf, yf) = (x.floor(), y.floor());
    let mask = TABLE_SIZE as i64 - 1;
    let (i, j) = (xf as i64, yf as i64);
    let (fx, fy) = (x - xf, y - yf);
    let at = |i: i64, j: i64| f64::from(t[((j & mask) * TABLE_SIZE as i64 + (i & mask)) as usize]);
    let top = at(i, j) + (at(i + 1, j) - at(i, j)) * fx;
    let low = at(i, j + 1) + (at(i + 1, j + 1) - at(i, j + 1)) * fx;
    top + (low - top) * fy
}

impl Table {
    /// The table every map uses. Built once, in about 50 ms.
    pub fn shared() -> &'static Self {
        static TABLE: OnceLock<Table> = OnceLock::new();
        TABLE.get_or_init(Self::build)
    }

    fn build() -> Self {
        let n = TABLE_SIZE;
        // `octaves` of noise with `cu` by `cv` cells to a tile, about -1 to 1.
        let field = |seed: u64, cu: i64, cv: i64, octaves: u32, u: f64, v: f64| {
            let (mut sum, mut all, mut amp) = (0.0, 0.0, 1.0);
            for o in 0..octaves {
                let cells = (cu << o, cv << o);
                let (x, y) = (u * cells.0 as f64, v * cells.1 as f64);
                let seed = SEED ^ (seed << 8) ^ u64::from(o);
                sum += amp * f64::from(gradient_tiling(seed, x, y, cells));
                all += amp;
                amp *= 0.5;
            }
            1.4 * sum / all
        };
        let gully = par::map_raster(n, n, |i, j| {
            let (u, v) = (i as f64 / n as f64, j as f64 / n as f64);
            // Channels wander sideways as they run down.
            let bend = 0.030 * field(1, 5, 5, 3, u, v);
            let side = 0.012 * field(2, 16, 16, 2, u, v);
            let ridge = |cells: i64, seed: u64, squeeze: i64| {
                let x = field(seed, cells, cells / squeeze, 1, u + bend + side, v);
                1.0 - (x * 2.1).abs().min(1.0)
            };
            // Sharp crests between round channels, large and small.
            let large = ridge(12, 3, 4);
            let small = ridge(32, 4, 4);
            let fine = field(5, 64, 64, 3, u + bend, v);
            (0.62 * large + 0.30 * small + 0.10 * fine) as f32
        });
        let crag = par::map_raster(n, n, |i, j| {
            let (u, v) = (i as f64 / n as f64, j as f64 / n as f64);
            let warp = 0.05 * field(6, 6, 6, 3, u, v);
            let ledge = {
                // Steps: level ledges with steep risers between them.
                let x = 3.0 * field(7, 7, 7, 4, u + warp, v - warp);
                let k = x.floor();
                let f = x - k;
                k + (f * f * (3.0 - 2.0 * f)).powi(2)
            };
            let split = 1.0 - (field(8, 14, 14, 2, u, v + warp) * 3.0).abs().min(1.0);
            let rough = field(9, 48, 48, 3, u, v);
            (0.40 * ledge - 0.38 * split.powi(3) + 0.22 * rough) as f32
        });
        let mut table = Self { gully, crag };
        for t in [&mut table.gully, &mut table.crag] {
            let mean = t.iter().sum::<f32>() / t.len() as f32;
            for x in t.iter_mut() {
                *x -= mean;
            }
        }
        table
    }

    /// Slopes for the shader: gullies along u and v, then crags, each per
    /// tile side and scaled by [`SLOPE_SCALE`] into bytes around 128.
    pub fn slope_texels(&self) -> Vec<u8> {
        let n = TABLE_SIZE;
        let mask = n - 1;
        let rows = par::map_raster(n, n, |i, j| {
            let d = |t: &[f32]| {
                let at = |i: usize, j: usize| t[(j & mask) * n + (i & mask)];
                let k = 0.5 * n as f32 * SLOPE_SCALE;
                [
                    (at(i + 1, j) - at(i + mask, j)) * k,
                    (at(i, j + 1) - at(i, j + mask)) * k,
                ]
            };
            let ([a, b], [c, d]) = (d(&self.gully), d(&self.crag));
            [a, b, c, d].map(|s| (127.5 + 127.5 * s).round().clamp(0.0, 255.0) as u8)
        });
        rows.into_flattened()
    }
}

/// A slope of 1 / this per tile side fills the byte range of
/// [`Table::slope_texels`]; in the shader it is `RELIEF_SLOPE_SCALE`.
pub const SLOPE_SCALE: f32 = 1.0 / 90.0;

fn smoothstep(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much invented shape the ground takes, for one square of a map.
#[derive(Debug, Clone)]
struct Layer {
    /// One value per height cell corner: 0 where water, a runway or a base
    /// must stay flat, 255 on open ground.
    freedom: Arc<Vec<u8>>,
    /// Share of rock around the corner.
    rock: Arc<Vec<u8>>,
    size: i64,
    spacing_m: f64,
    origin_m: DVec2,
}

/// Open width around a runway and its base where the ground stays as the map
/// has it: across from and to the runway's middle line, and beyond its ends.
const BASE_ACROSS_M: (f64, f64) = (-140.0, 640.0);
const BASE_BEYOND_M: f64 = 420.0;
/// The invented shape fades in over this distance outside of it.
const BASE_FADE_M: f64 = 260.0;
/// Spacing of the heights of a core map.
const CORE_POINT_M: f64 = 20.0;

/// 0 on the airfield, 1 well away from it.
fn off_base(fields: &[AirfieldDesc], x: f64, z: f64) -> f64 {
    fields.iter().fold(1.0, |free, af| {
        let (s, c) = af.heading_deg.to_radians().sin_cos();
        let d = DVec2::new(x - af.center_x_m, z - af.center_z_m);
        let (a, l) = (d.x * c + d.y * s, d.x * s - d.y * c);
        let along = l.abs() - (af.length_m * 0.5 + BASE_BEYOND_M);
        let across = (BASE_ACROSS_M.0 - a).max(a - BASE_ACROSS_M.1);
        let mut outside = along.max(across);
        if let Some((a0, a1, l0, l1)) = af.layout.clear_m() {
            // Two more points of the map's heights, as they are blended.
            let beside = (a0 - a).max(a - a1).max(l0 - l).max(l - l1) - 2.0 * CORE_POINT_M;
            outside = outside.min(beside);
        }
        free.min(smoothstep(0.0, BASE_FADE_M, outside))
    })
}

impl Layer {
    fn new(hf: &Heightfield, lu: &LandUseMap, fields: &[AirfieldDesc]) -> Self {
        let size = hf.size() as usize;
        let per = lu.size() as usize / (size - 1);
        let n = lu.size() as usize;
        let texels = lu.texels();
        // Share of a class in the land-use texels around a height sample.
        let share = |i: usize, j: usize, reach: usize, class: LandUse| {
            let span = |c: usize| (c * per).saturating_sub(reach)..(c * per + reach).min(n);
            let mut hits = 0;
            let mut all = 0;
            for row in span(j) {
                for t in &texels[row * n + span(i).start..row * n + span(i).end] {
                    hits += usize::from(t.class() == class);
                    all += 1;
                }
            }
            hits as f64 / all.max(1) as f64
        };
        let spacing = hf.spacing_m();
        let origin = hf.origin_m();
        let freedom = par::map_raster(size, size, |i, j| {
            let p = origin + DVec2::new(i as f64, j as f64) * spacing;
            // Any water in reach of the cells that use this corner.
            let wet = share(i, j, per + 1, LandUse::Water) > 0.0;
            if wet {
                return 0;
            }
            (off_base(fields, p.x, p.y) * 255.0).round() as u8
        });
        let rock = par::map_raster(size, size, |i, j| {
            (share(i, j, per.max(2), LandUse::Rock) * 255.0).round() as u8
        });
        Self {
            freedom: Arc::new(freedom),
            rock: Arc::new(rock),
            size: size as i64,
            spacing_m: spacing,
            origin_m: origin,
        }
    }

    /// Freedom and rock share at `(x, z)`, blended between corners.
    fn at(&self, x: f64, z: f64) -> (f64, f64) {
        let max = (self.size - 1) as f64;
        let gx = ((x - self.origin_m.x) / self.spacing_m).clamp(0.0, max);
        let gz = ((z - self.origin_m.y) / self.spacing_m).clamp(0.0, max);
        let (i, j) = (gx.floor().min(max - 1.0), gz.floor().min(max - 1.0));
        let (u, v) = (gx - i, gz - j);
        let k = (j as i64 * self.size + i as i64) as usize;
        let n = self.size as usize;
        let mix = |t: &[u8]| {
            let at = |k: usize| f64::from(t[k]);
            let top = at(k) + (at(k + 1) - at(k)) * u;
            let low = at(k + n) + (at(k + n + 1) - at(k + n)) * u;
            (top + (low - top) * v) / 255.0
        };
        (mix(&self.freedom), mix(&self.rock))
    }
}

/// Ground at one place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shaped {
    /// Height, metres.
    pub height_m: f64,
    /// 0 where the ground must be exactly as mapped (airfields, water), 1
    /// where it may differ.
    pub free: f64,
    /// Slope of the mapped ground, rise over run.
    pub grade: f64,
}

/// The height of the ground of a map, with the shape between its samples.
#[derive(Debug, Clone)]
pub struct Relief {
    core: Layer,
    outer: Option<Layer>,
    /// Open sea level, from which the shape fades in above the shore.
    sea_m: Option<f64>,
}

/// Catmull-Rom weights of four samples and of their slope at `t`.
fn cubic(t: f64) -> ([f64; 4], [f64; 4]) {
    let (t2, t3) = (t * t, t * t * t);
    (
        [
            -0.5 * t + t2 - 0.5 * t3,
            1.0 - 2.5 * t2 + 1.5 * t3,
            0.5 * t + 2.0 * t2 - 1.5 * t3,
            -0.5 * t2 + 0.5 * t3,
        ],
        [
            -0.5 + 2.0 * t - 1.5 * t2,
            -5.0 * t + 4.5 * t2,
            0.5 + 4.0 * t - 4.5 * t2,
            -t + 1.5 * t2,
        ],
    )
}

/// Height through the samples without the edges of their triangles, and its
/// slope in x and z.
fn smooth(hf: &Heightfield, x: f64, z: f64) -> (f64, DVec2) {
    let max = f64::from(hf.size() - 1);
    let g = hf.to_grid(x, z);
    let (gx, gz) = (g.x.clamp(0.0, max), g.y.clamp(0.0, max));
    let (i, j) = (gx.floor().min(max - 1.0), gz.floor().min(max - 1.0));
    let ((wx, dx), (wz, dz)) = (cubic(gx - i), cubic(gz - j));
    let (i, j) = (i as i64, j as i64);
    let (mut h, mut sx, mut sz) = (0.0, 0.0, 0.0);
    for b in 0..4 {
        let (mut row, mut slope) = (0.0, 0.0);
        for a in 0..4 {
            let s = f64::from(hf.sample(i + a as i64 - 1, j + b as i64 - 1));
            row += wx[a] * s;
            slope += dx[a] * s;
        }
        h += wz[b] * row;
        sx += wz[b] * slope;
        sz += dz[b] * row;
    }
    let q = hf.quantum_m();
    let k = q / hf.spacing_m();
    (hf.min_m() + h * q, DVec2::new(sx * k, sz * k))
}

/// Invented height for ground that falls by `slope`, before the map's own
/// limits: gullies along the slope, crags where it is steep or rocky.
fn shape(x: f64, z: f64, slope: DVec2, rock: f64) -> f64 {
    let table = Table::shared();
    let steep = slope.length();
    let gully = smoothstep(GULLY_SLOPE.0, GULLY_SLOPE.1, steep);
    let crag = smoothstep(CRAG_SLOPE.0, CRAG_SLOPE.1, steep) * (0.35 + 0.65 * rock);
    let mut h = 0.0;
    if gully > 0.0 {
        // The two nearest of the fixed directions, by the angle of the fall.
        let step = std::f64::consts::PI / GULLY_WAYS as f64;
        let turn = slope.y.atan2(slope.x).rem_euclid(std::f64::consts::PI) / step;
        let way = turn.floor();
        let f = smoothstep(0.25, 0.75, turn - way);
        let run = |k: f64| {
            let (s, c) = (k * step).sin_cos();
            let along = x * c + z * s;
            let across = -x * s + z * c;
            // Another part of the table for each direction.
            sample(
                &table.gully,
                across / GULLY_TILE_M + 0.37 * k,
                along / GULLY_TILE_M + 0.61 * k,
            )
        };
        let mut g = 0.0;
        if f < 1.0 {
            g += (1.0 - f) * run(way);
        }
        if f > 0.0 {
            g += f * run((way + 1.0) % GULLY_WAYS as f64);
        }
        h += GULLY_M * gully * g;
    }
    let bumps = sample(&table.crag, x / CRAG_TILE_M, z / CRAG_TILE_M);
    h + (CRAG_M * crag + HUMMOCK_M * (1.0 - crag)) * bumps
}

impl Relief {
    /// Reads where the ground of `terrain` may change shape.
    pub fn new(
        heightfield: &Heightfield,
        land_use: &LandUseMap,
        outer: Option<(&Heightfield, &LandUseMap)>,
        fields: &[AirfieldDesc],
        sea_m: Option<f64>,
    ) -> Self {
        Self {
            core: Layer::new(heightfield, land_use, fields),
            outer: outer.map(|(hf, lu)| Layer::new(hf, lu, fields)),
            sea_m,
        }
    }

    /// Freedom (0 to 1) of the ground at `(x, z)` and the share of rock.
    fn limits(&self, in_core: bool, x: f64, z: f64) -> (f64, f64) {
        match &self.outer {
            Some(outer) if !in_core => outer.at(x, z),
            _ => self.core.at(x, z),
        }
    }

    /// Height of `hf` at `(x, z)` with the shape between its samples.
    fn shaped(&self, hf: &Heightfield, in_core: bool, x: f64, z: f64) -> Shaped {
        let (free, rock) = self.limits(in_core, x, z);
        if free <= 0.0 {
            return Shaped {
                height_m: hf.height_at(x, z),
                free: 0.0,
                grade: 0.0,
            };
        }
        let flat = hf.height_at(x, z);
        let (round, slope) = smooth(hf, x, z);
        // The seam between the two maps is straight in both of them.
        let edge = if self.outer.is_some() {
            let half = self.core.spacing_m * (self.core.size - 1) as f64 * 0.5;
            let c = self.core.origin_m + half;
            let off = ((x - c.x).abs().max((z - c.y).abs()) - half).abs();
            // So is the edge of the whole map, where the land behind begins.
            let end = if in_core {
                f64::INFINITY
            } else {
                let p = DVec2::new(x, z) - hf.origin_m();
                let side = hf.extent_m();
                p.x.min(p.y).min(side - p.x).min(side - p.y)
            };
            smoothstep(0.0, 80.0, off.min(end))
        } else {
            1.0
        };
        let shore = self
            .sea_m
            .map_or(1.0, |sea| smoothstep(1.0, 14.0, flat - sea));
        let free = free * edge * shore;
        Shaped {
            height_m: flat + free * (round - flat + shape(x, z, slope, rock)),
            free,
            grade: slope.length(),
        }
    }

    /// Ground height of the map at `(x, z)`.
    pub fn height_at(
        &self,
        core: &Heightfield,
        outer: Option<&Heightfield>,
        x: f64,
        z: f64,
    ) -> f64 {
        self.ground_at(core, outer, x, z).height_m
    }

    /// Ground of the map at `(x, z)`, with how free it is to differ.
    pub fn ground_at(
        &self,
        core: &Heightfield,
        outer: Option<&Heightfield>,
        x: f64,
        z: f64,
    ) -> Shaped {
        match outer {
            Some(outer) if !core.contains(x, z) => self.shaped(outer, false, x, z),
            _ => self.shaped(core, true, x, z),
        }
    }
}

impl Terrain {
    /// Works out where this map takes invented shape.
    pub(crate) fn make_relief(&self) -> Relief {
        Relief::new(
            &self.heightfield,
            &self.land_use,
            self.outer.as_ref().map(|o| (&o.heightfield, &o.land_use)),
            &self.desc.airfields,
            self.desc.sea_level_m,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::landuse::Cover;

    const SIZE: u32 = 257;

    /// A slope of `rise` towards +x, with a pond in the middle.
    fn hill(rise: f64) -> (Heightfield, LandUseMap) {
        let n = SIZE as usize;
        let heights: Vec<f32> = (0..n * n)
            .map(|k| (500.0 + rise * 20.0 * (k % n) as f64) as f32)
            .collect();
        let half = f64::from(SIZE - 1) * 10.0;
        let hf = Heightfield::from_heights(SIZE, 20.0, DVec2::splat(-half), 0.0, 6000.0, &heights)
            .expect("heights");
        let m = 2 * (n - 1);
        let covers = (0..m * m)
            .map(|k| {
                let (i, j) = (k % m, k / m);
                let pond = i.abs_diff(m / 2) < 10 && j.abs_diff(m / 2) < 10;
                Cover::new(if pond { LandUse::Water } else { LandUse::Scrub }, 0)
            })
            .collect();
        (
            hf,
            LandUseMap::from_covers(m as u32, covers).expect("covers"),
        )
    }

    fn runway() -> AirfieldDesc {
        AirfieldDesc {
            name: "test".to_owned(),
            center_x_m: -1500.0,
            center_z_m: 0.0,
            elevation_m: 0.0,
            heading_deg: 0.0,
            length_m: 600.0,
            width_m: 45.0,
            number: None,
            layout: Default::default(),
            beacons: None,
        }
    }

    #[test]
    fn table_tiles_and_averages_to_nothing() {
        let t = Table::shared();
        for part in [&t.gully, &t.crag] {
            let mean = part.iter().sum::<f32>() / part.len() as f32;
            assert!(mean.abs() < 1e-3);
            let (lo, hi) = part
                .iter()
                .fold((f32::MAX, f32::MIN), |(a, b), &x| (a.min(x), b.max(x)));
            assert!(hi - lo > 0.6 && hi - lo < 3.0, "{lo} to {hi}");
            // Across the edge it is as smooth as inside.
            let step = |u: f64| (sample(part, u, 0.3) - sample(part, u + 1e-4, 0.3)).abs();
            assert!(step(0.99995) < 0.05);
        }
        assert_eq!(t.slope_texels().len(), TABLE_SIZE * TABLE_SIZE * 4);
    }

    #[test]
    fn water_and_runway_keep_the_height_of_the_map() {
        let (hf, lu) = hill(0.5);
        let r = Relief::new(&hf, &lu, None, &[runway()], None);
        for (x, z) in [(0.0, 0.0), (55.0, -80.0), (-1500.0, 0.0), (-1200.0, 200.0)] {
            assert_eq!(r.height_at(&hf, None, x, z), hf.height_at(x, z), "{x} {z}");
        }
    }

    #[test]
    fn slopes_get_shape_and_plains_hardly_any() {
        let most = |rise: f64| {
            let (hf, lu) = hill(rise);
            let r = Relief::new(&hf, &lu, None, &[], None);
            (0..4000)
                .map(|k| {
                    let (x, z) = (600.0 + f64::from(k % 61) * 23.7, f64::from(k / 61) * 19.3);
                    (r.height_at(&hf, None, x, z) - hf.height_at(x, z)).abs()
                })
                .fold(0.0, f64::max)
        };
        assert!(most(0.0) < 0.6, "flat ground moves by {}", most(0.0));
        let steep = most(0.8);
        assert!((1.5..9.0).contains(&steep), "a slope moves by {steep}");
    }

    #[test]
    fn has_no_steps() {
        let (hf, lu) = hill(0.6);
        let r = Relief::new(&hf, &lu, None, &[runway()], Some(0.0));
        for k in 0..20_000 {
            let x = -2500.0 + f64::from(k) * 0.25;
            let a = r.height_at(&hf, None, x, 37.0);
            let b = r.height_at(&hf, None, x + 0.05, 37.0);
            assert!((a - b).abs() < 0.35, "step of {} at {x}", (a - b).abs());
        }
    }
}
