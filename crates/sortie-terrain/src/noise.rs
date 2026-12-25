//! Seeded 2D gradient noise and fractal sums for terrain and texture
//! generation.
//!
//! Gradient ("Perlin-style") noise: each integer lattice point gets a
//! pseudo-random unit gradient from a hash of its coordinates; the value at a
//! point is the quintic-faded blend of the four surrounding gradients' dot
//! products. The output is zero on lattice points and lies within about
//! ±0.7, so callers scale it themselves. A periodic variant wraps the lattice
//! so textures built from it tile seamlessly.

use sortie_core::rng::hash2;

/// Sixteen evenly spaced unit gradients. A fixed table (rather than a hashed
/// angle) keeps evaluation cheap and bit-for-bit reproducible.
const GRADIENTS: [[f32; 2]; 16] = {
    let mut g = [[0.0f32; 2]; 16];
    // cos/sin of k * 22.5 degrees, written out so the table is const.
    let c = [
        1.0,
        0.923_879_5,
        0.707_106_77,
        0.382_683_43,
        0.0,
        -0.382_683_43,
        -0.707_106_77,
        -0.923_879_5,
        -1.0,
        -0.923_879_5,
        -0.707_106_77,
        -0.382_683_43,
        0.0,
        0.382_683_43,
        0.707_106_77,
        0.923_879_5,
    ];
    let mut k = 0;
    while k < 16 {
        g[k] = [c[k], c[(k + 12) % 16]];
        k += 1;
    }
    g
};

fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn grad_dot(seed: u64, ix: i64, iy: i64, dx: f32, dy: f32) -> f32 {
    let g = GRADIENTS[(hash2(seed, ix, iy) >> 60) as usize];
    g[0] * dx + g[1] * dy
}

/// Gradient noise at `(x, y)` in lattice units. Roughly in `[-0.7, 0.7]`.
pub fn gradient(seed: u64, x: f64, y: f64) -> f32 {
    let (fx, fy) = (x.floor(), y.floor());
    let (ix, iy) = (fx as i64, fy as i64);
    let (dx, dy) = ((x - fx) as f32, (y - fy) as f32);
    blend(dx, dy, |ox, oy| {
        grad_dot(seed, ix + ox, iy + oy, dx - ox as f32, dy - oy as f32)
    })
}

/// Gradient noise whose lattice repeats every `period` cells on both axes,
/// so a texture sampling `0..period` tiles without seams.
pub fn gradient_periodic(seed: u64, x: f64, y: f64, period: i64) -> f32 {
    let period = period.max(1);
    let (fx, fy) = (x.floor(), y.floor());
    let (ix, iy) = (fx as i64, fy as i64);
    let (dx, dy) = ((x - fx) as f32, (y - fy) as f32);
    blend(dx, dy, |ox, oy| {
        grad_dot(
            seed,
            (ix + ox).rem_euclid(period),
            (iy + oy).rem_euclid(period),
            dx - ox as f32,
            dy - oy as f32,
        )
    })
}

/// Gradient noise that repeats after `px` cells in x and `py` in y.
pub fn gradient_tiling(seed: u64, x: f64, y: f64, (px, py): (i64, i64)) -> f32 {
    let (fx, fy) = (x.floor(), y.floor());
    let (ix, iy) = (fx as i64, fy as i64);
    let (dx, dy) = ((x - fx) as f32, (y - fy) as f32);
    blend(dx, dy, |ox, oy| {
        grad_dot(
            seed,
            (ix + ox).rem_euclid(px.max(1)),
            (iy + oy).rem_euclid(py.max(1)),
            dx - ox as f32,
            dy - oy as f32,
        )
    })
}

fn blend(dx: f32, dy: f32, corner: impl Fn(i64, i64) -> f32) -> f32 {
    let (u, v) = (fade(dx), fade(dy));
    let a = corner(0, 0);
    let b = corner(1, 0);
    let c = corner(0, 1);
    let d = corner(1, 1);
    let top = a + (b - a) * u;
    let bottom = c + (d - c) * u;
    top + (bottom - top) * v
}

/// Parameters of a fractal (multi-octave) sum.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fractal {
    /// Number of octaves.
    pub octaves: u32,
    /// Frequency multiplier between octaves.
    pub lacunarity: f64,
    /// Amplitude multiplier between octaves.
    pub gain: f32,
}

impl Fractal {
    /// Classic fBm: lacunarity 2, gain 0.5.
    pub const fn fbm(octaves: u32) -> Self {
        Self {
            octaves,
            lacunarity: 2.0,
            gain: 0.5,
        }
    }

    /// Fractional Brownian motion: a sum of noise octaves, normalised so the
    /// result stays roughly within `[-1, 1]`. Each octave is rotated by an
    /// irrational angle and offset so lattice artefacts do not line up.
    pub fn sample(&self, seed: u64, x: f64, y: f64) -> f32 {
        let (mut sum, mut norm, mut amp) = (0.0f32, 0.0f32, 1.0f32);
        let (mut px, mut py) = (x, y);
        for o in 0..self.octaves {
            sum += amp * gradient(seed.wrapping_add(u64::from(o) * 0x9E37), px, py);
            norm += amp;
            amp *= self.gain;
            (px, py) = rotate_scale(px, py, self.lacunarity);
        }
        // Single-octave gradient noise peaks near 0.7; rescale to ~[-1, 1].
        sum / norm.max(1e-6) * 1.4
    }

    /// Ridged multifractal (after Musgrave): sharp crests where the noise
    /// crosses zero, with each octave weighted by the previous one so ridges
    /// gain detail and valleys stay smooth. Output in about `[0, 1]`.
    pub fn ridged(&self, seed: u64, x: f64, y: f64) -> f32 {
        let (mut sum, mut norm, mut amp, mut weight) = (0.0f32, 0.0f32, 1.0f32, 1.0f32);
        let (mut px, mut py) = (x, y);
        for o in 0..self.octaves {
            let n = gradient(seed.wrapping_add(u64::from(o) * 0x9E37), px, py) * 1.4;
            let mut r = 1.0 - n.abs().min(1.0);
            r *= r;
            r *= weight;
            weight = (r * 2.0).clamp(0.0, 1.0);
            sum += r * amp;
            norm += amp;
            amp *= self.gain;
            (px, py) = rotate_scale(px, py, self.lacunarity);
        }
        sum / norm.max(1e-6)
    }

    /// Periodic fBm in `[−1, 1]`: tiles every `period` base-octave cells.
    /// Octaves use integer lacunarity (rounded) so every octave tiles too.
    pub fn sample_periodic(&self, seed: u64, x: f64, y: f64, period: i64) -> f32 {
        let lac = self.lacunarity.round().max(1.0) as i64;
        let (mut sum, mut norm, mut amp) = (0.0f32, 0.0f32, 1.0f32);
        let (mut px, mut py, mut p) = (x, y, period);
        for o in 0..self.octaves {
            sum += amp * gradient_periodic(seed.wrapping_add(u64::from(o) * 0x9E37), px, py, p);
            norm += amp;
            amp *= self.gain;
            px *= lac as f64;
            py *= lac as f64;
            p *= lac;
        }
        sum / norm.max(1e-6) * 1.4
    }
}

/// Rotates by about 36.87 degrees (a 3-4-5 triangle, so exact in binary
/// floating point up to rounding) and scales, then offsets: decorrelates
/// successive octaves.
fn rotate_scale(x: f64, y: f64, s: f64) -> (f64, f64) {
    let (c, sn) = (0.8, 0.6);
    ((c * x - sn * y) * s + 17.31, (sn * x + c * y) * s - 41.73)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gradients_are_unit_length() {
        for g in GRADIENTS {
            assert!((g[0] * g[0] + g[1] * g[1] - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn zero_on_lattice_points_and_deterministic() {
        for (x, y) in [(0.0, 0.0), (3.0, -7.0), (-12.0, 5.0)] {
            assert_eq!(gradient(5, x, y), 0.0);
        }
        assert_eq!(gradient(5, 1.3, 2.7), gradient(5, 1.3, 2.7));
        assert_ne!(gradient(5, 1.3, 2.7), gradient(6, 1.3, 2.7));
    }

    #[test]
    fn bounded_and_continuous() {
        let mut max = 0.0f32;
        let mut prev = gradient(1, 0.0, 0.37);
        for i in 1..20_000 {
            let x = f64::from(i) * 0.001;
            let v = gradient(1, x, 0.37);
            max = max.max(v.abs());
            assert!((v - prev).abs() < 0.01, "jump at {x}");
            prev = v;
        }
        assert!(max < 1.0 && max > 0.2, "max {max}");
    }

    #[test]
    fn periodic_noise_tiles() {
        let p = 8;
        for i in 0..50 {
            let x = f64::from(i) * 0.173;
            let y = f64::from(i) * 0.291;
            let a = gradient_periodic(3, x, y, p);
            let b = gradient_periodic(3, x + 8.0, y, p);
            let c = gradient_periodic(3, x, y - 16.0, p);
            assert!((a - b).abs() < 1e-6 && (a - c).abs() < 1e-6);
            let fa = Fractal::fbm(4).sample_periodic(3, x, y, p);
            let fb = Fractal::fbm(4).sample_periodic(3, x + 8.0, y + 8.0, p);
            assert!((fa - fb).abs() < 1e-5);
        }
    }

    #[test]
    fn fractal_ranges() {
        let f = Fractal::fbm(6);
        let (mut lo, mut hi, mut rlo, mut rhi) = (0.0f32, 0.0f32, 1.0f32, 0.0f32);
        for i in 0..5000 {
            let x = f64::from(i) * 0.137;
            let y = f64::from(i % 71) * 0.311;
            let v = f.sample(11, x, y);
            lo = lo.min(v);
            hi = hi.max(v);
            let r = f.ridged(11, x, y);
            rlo = rlo.min(r);
            rhi = rhi.max(r);
        }
        assert!(lo > -1.3 && hi < 1.3 && hi - lo > 0.8, "fbm {lo}..{hi}");
        assert!(
            rlo >= 0.0 && rhi <= 1.0 && rhi - rlo > 0.3,
            "ridged {rlo}..{rhi}"
        );
    }
}
