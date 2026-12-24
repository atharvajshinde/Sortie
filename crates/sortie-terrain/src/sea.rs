//! What the shader needs to draw a sea: a tiling patch of waves, and how far
//! every place on the map is from the shore.

use std::f32::consts::TAU;

use sortie_core::rng::hash2_unit;

use crate::bake::RgbaRaster;
use crate::landuse::{LandUse, LandUseMap};
use crate::par;

/// Root mean square slope that the waves are scaled to. The shader scales
/// each layer to its own steepness again.
pub const WAVE_RMS_SLOPE: f32 = 0.3;
/// Part of a wave patch that is white. ESTIMATED: the shader only shows it
/// where two layers break together, which leaves about 1% of the sea.
const FOAM_SHARE: f32 = 0.06;
/// Shortest and longest waves of a patch, in waves per side.
const WAVES_PER_SIDE: (i32, i32) = (2, 44);

const SEED_WAVES: u64 = 0x5EA0_57A7;

/// A tiling patch of wind waves that run towards +u. R and G are the slopes
/// along u and v (0.5 = level, 0 and 1 = -1 and +1), B the sum of their
/// squares, A where crests break. Averaging B in the mip chain, and
/// taking away the square of the averaged slopes, gives how rough the waves
/// are that have become too small to see.
///
/// The heights follow a k^-4 spectrum (Phillips 1958), which gives every
/// octave of wavelength the same share of the slope.
pub fn waves(size: u32) -> RgbaRaster {
    let n = size as usize;
    let (kmin, kmax) = WAVES_PER_SIDE;
    // Waves (kx, kz) with kx >= 0; the other half is their mirror image.
    struct Wave {
        kx: usize,
        kz: i32,
        re: f32,
        im: f32,
        k: f32,
    }
    let mut list = Vec::new();
    for kx in 1..=kmax {
        for kz in -kmax..=kmax {
            let k = ((kx * kx + kz * kz) as f32).sqrt();
            if k < kmin as f32 || k > kmax as f32 {
                continue;
            }
            // Most of them run with the wind, few across it.
            let along = kx as f32 / k;
            let u = hash2_unit(SEED_WAVES, i64::from(kx), i64::from(kz)).max(1e-6);
            let gauss = (-2.0 * u.ln()).sqrt();
            let amp = gauss * along.powi(2) / (k * k);
            let phase = TAU * hash2_unit(SEED_WAVES ^ 1, i64::from(kx), i64::from(kz));
            list.push(Wave {
                kx: kx as usize,
                kz,
                re: amp * phase.cos(),
                im: amp * phase.sin(),
                k,
            });
        }
    }
    // Slopes in u and v, and how sharp the crest is.
    let mut field = vec![[0.0f32; 3]; n * n];
    par::for_each_row(&mut field, n, |j, row| {
        // Sum over kz first: one complex number per kx for this row.
        let mut col = vec![[[0.0f32; 2]; 3]; kmax as usize + 1];
        for w in &list {
            let turns = (w.kz as i64 * j as i64).rem_euclid(n as i64) as f32 / n as f32;
            let (s, c) = (TAU * turns).sin_cos();
            let (re, im) = (w.re * c - w.im * s, w.re * s + w.im * c);
            let col = &mut col[w.kx];
            // d/du and d/dv multiply by i * k.
            let (kx, kz) = (w.kx as f32, w.kz as f32);
            col[0] = [col[0][0] - kx * im, col[0][1] + kx * re];
            col[1] = [col[1][0] - kz * im, col[1][1] + kz * re];
            col[2] = [col[2][0] + w.k * re, col[2][1] + w.k * im];
        }
        for (i, out) in row.iter_mut().enumerate() {
            for (kx, col) in col.iter().enumerate().skip(1) {
                let (s, c) = (TAU * ((kx * i) % n) as f32 / n as f32).sin_cos();
                for (o, a) in out.iter_mut().zip(col) {
                    *o += a[0] * c - a[1] * s;
                }
            }
        }
    });
    let count = field.len() as f32;
    let square = field.iter().map(|f| f[0] * f[0] + f[1] * f[1]).sum::<f32>() / count;
    let scale = WAVE_RMS_SLOPE / square.sqrt().max(1e-12);
    let mut sharp: Vec<f32> = field.iter().map(|f| f[2]).collect();
    sharp.sort_unstable_by(f32::total_cmp);
    let at = |share: f32| sharp[(((1.0 - share) * count) as usize).min(sharp.len() - 1)];
    let (foam_lo, foam_hi) = (at(FOAM_SHARE * 1.6), at(FOAM_SHARE * 0.4));
    let byte = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    let texels = field
        .iter()
        .map(|f| {
            let s = [f[0] * scale, f[1] * scale];
            let foam = ((f[2] - foam_lo) / (foam_hi - foam_lo).max(1e-12)).clamp(0.0, 1.0);
            [
                byte(0.5 + 0.5 * s[0]),
                byte(0.5 + 0.5 * s[1]),
                byte(s[0] * s[0] + s[1] * s[1]),
                byte(foam),
            ]
        })
        .collect();
    RgbaRaster {
        width: size,
        height: size,
        texels,
    }
}

/// Level of a shore byte on the shoreline itself.
const SHORE_LEVEL: f32 = 128.0;
/// Metres off the shore up to which a level is one metre; beyond, it is
/// [`SHORE_FAR_STEP_M`].
const SHORE_NEAR_M: f32 = 80.0;
const SHORE_FAR_STEP_M: f32 = 8.0;
/// Farthest distance a shore byte can hold.
pub const SHORE_MAX_M: f32 = SHORE_NEAR_M + 47.0 * SHORE_FAR_STEP_M;

/// Shore byte for a place `m` metres out from the shore (negative on land).
/// `terrain.frag` undoes it.
fn shore_byte(m: f32) -> u8 {
    let far = (m.abs() - SHORE_NEAR_M).max(0.0) / SHORE_FAR_STEP_M;
    let level = m.abs().min(SHORE_NEAR_M) + far;
    (SHORE_LEVEL + level.copysign(m)).round().clamp(1.0, 255.0) as u8
}

/// Distance from the shore of `size` x `size` places from edge to edge of a
/// square map `extent_m` wide, as shore bytes. Water of any kind counts.
///
/// Between texels the distance is smooth, so the shoreline drawn where it
/// crosses zero has none of the steps of the land-use texels.
pub fn shore_distance(land_use: &LandUseMap, extent_m: f64, size: u32) -> Vec<u8> {
    let n = land_use.size() as usize;
    let texel_m = (extent_m / n as f64) as f32;
    let reach = ((SHORE_MAX_M / texel_m).ceil() as usize + 1).min(254);
    let far = reach as u8 + 1;
    // Texels to the nearest one of the other kind in the same row: to land
    // (0) and to water (1).
    let texels = land_use.texels();
    let mut rows = vec![[far; 2]; n * n];
    par::for_each_row(&mut rows, n, |j, row| {
        let line = &texels[j * n..(j + 1) * n];
        let mut sweep = |order: &mut dyn Iterator<Item = usize>| {
            let mut gap = [far; 2];
            for i in order {
                gap[usize::from(line[i].class() == LandUse::Water)] = 0;
                for (o, g) in row[i].iter_mut().zip(&mut gap) {
                    *o = (*o).min(*g);
                    *g = g.saturating_add(1).min(far);
                }
            }
        };
        sweep(&mut (0..n));
        sweep(&mut (0..n).rev());
    });
    let out = size as usize;
    par::map_raster(out, out, |x, z| {
        // Place in texels; texel centres lie at whole numbers.
        let to_texel = |k: usize| k as f32 / (out - 1) as f32 * n as f32 - 0.5;
        let (px, pz) = (to_texel(x), to_texel(z));
        // The columns on both sides of it: whatever is nearest in a row is
        // reached through one of them.
        let left = (px.floor().max(0.0) as usize).min(n - 1);
        let sides = [left, (left + 1).min(n - 1)].map(|i| (i, (px - i as f32).abs()));
        let mut best = [(reach * reach) as f32; 2];
        let near = pz.round().max(0.0) as i64;
        for dz in 0..=reach as i64 {
            let gap = (dz as f32 - 0.5).max(0.0);
            if gap * gap > best[0].max(best[1]) {
                break;
            }
            for j in [near - dz, near + dz] {
                if j < 0 || j >= n as i64 {
                    continue;
                }
                let across = j as f32 - pz;
                for (i, side) in sides {
                    for (b, g) in best.iter_mut().zip(rows[j as usize * n + i]) {
                        if g < far {
                            let along = f32::from(g) + side;
                            *b = b.min(along * along + across * across);
                        }
                    }
                }
            }
        }
        // Half a texel lies between a centre and the shoreline.
        let [land, water] = best.map(|b| (b.sqrt() - 0.5).max(0.0) * texel_m);
        shore_byte(if land >= water { land } else { -water })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::landuse::Cover;

    fn metres(b: u8) -> f32 {
        let level = f32::from(b) - SHORE_LEVEL;
        let far = (level.abs() - SHORE_NEAR_M).max(0.0) * (SHORE_FAR_STEP_M - 1.0);
        (level.abs() + far).copysign(level)
    }

    #[test]
    fn waves_are_level_on_average_and_tile() {
        let w = waves(128);
        let n = w.width as usize;
        let mean = |c: usize| {
            w.texels.iter().map(|t| f64::from(t[c])).sum::<f64>() / (n * n) as f64 / 255.0
        };
        assert!((mean(0) - 0.5).abs() < 0.01 && (mean(1) - 0.5).abs() < 0.01);
        // B holds the squared slope that the scale promises.
        let want = f64::from(WAVE_RMS_SLOPE).powi(2);
        assert!((mean(2) / want - 1.0).abs() < 0.1, "{}", mean(2));
        assert!((0.02..0.10).contains(&mean(3)), "foam {}", mean(3));
        // The step across the seam is no larger than steps inside.
        let at = |i: usize, j: usize| i32::from(w.texels[j * n + i][0]);
        let step = |a: usize, b: usize| (0..n).map(|j| (at(a, j) - at(b, j)).abs()).max();
        let inside = (1..n).filter_map(|i| step(i, i - 1)).max();
        assert!(step(0, n - 1) <= inside);
    }

    #[test]
    fn shore_bytes_keep_metres() {
        for m in [
            -456.0, -100.0, -80.0, -3.0, 0.0, 1.0, 40.0, 79.0, 88.0, 440.0,
        ] {
            let back = metres(shore_byte(m));
            assert!((back - m).abs() <= 4.0, "{m} came back as {back}");
        }
    }

    #[test]
    fn distance_grows_from_a_straight_shore() {
        // Land west of texel 32, water from there on; texels of 10 m.
        let n = 64;
        let texels = (0..n * n)
            .map(|k| {
                let class = if k % n < 32 {
                    LandUse::Rock
                } else {
                    LandUse::Water
                };
                Cover::new(class, 0)
            })
            .collect();
        let lu = LandUseMap::from_covers(n as u32, texels).expect("map");
        let size = 33;
        let d = shore_distance(&lu, 640.0, size);
        for x in 0..size as usize {
            let want = (x as f32 * 20.0 - 320.0).clamp(-SHORE_MAX_M, SHORE_MAX_M);
            for z in [0, 16, 32] {
                let got = metres(d[z * size as usize + x]);
                assert!((got - want).abs() <= 5.0, "x {x}: {got} instead of {want}");
            }
        }
    }

    #[test]
    fn a_map_without_land_is_all_open_sea() {
        let lu =
            LandUseMap::from_covers(16, vec![Cover::new(LandUse::Water, 0); 256]).expect("map");
        assert!(shore_distance(&lu, 160.0, 9).iter().all(|b| *b >= 128 + 15));
    }
}
