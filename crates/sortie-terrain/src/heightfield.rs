//! The heightfield: a square grid of quantised elevations.
//!
//! World convention (shared with the renderer, `docs/decisions.md` D-031):
//! right-handed, **Y up**, X east, **Z south** (heading 0 looks along −Z,
//! north). Sample `(ix, iz)` sits at world
//! `(origin_x + ix * spacing, origin_z + iz * spacing)`; row `iz = 0` is the
//! northern edge.
//!
//! Elevations are stored as `u16` within a declared metre range, exactly as
//! the GPU receives them, so collision queries and the rendered surface agree
//! to the last bit. Each grid cell is split into two triangles along the
//! diagonal from its north-west corner `(ix, iz)` to its south-east corner
//! `(ix + 1, iz + 1)`; [`Heightfield::height_at`] interpolates on those
//! triangles, so it returns the height of the finest rendered mesh.

use std::path::Path;

use glam::{DVec2, DVec3};

use crate::error::TerrainError;
use crate::image_io::{self, GrayImage};

/// A square, quantised heightfield.
#[derive(Debug, Clone, PartialEq)]
pub struct Heightfield {
    size: u32,
    spacing_m: f64,
    origin_m: DVec2,
    min_m: f64,
    max_m: f64,
    samples: Vec<u16>,
}

impl Heightfield {
    /// Wraps raw quantised samples. `size` is samples per side (at least 2);
    /// a sample value `q` means `min_m + q / 65535 * (max_m - min_m)` metres.
    pub fn from_samples(
        size: u32,
        spacing_m: f64,
        origin_m: DVec2,
        min_m: f64,
        max_m: f64,
        samples: Vec<u16>,
    ) -> Result<Self, TerrainError> {
        if size < 2 {
            return Err(TerrainError::Invalid(format!(
                "heightfield needs at least 2x2 samples, got {size}"
            )));
        }
        if samples.len() != (size as usize).pow(2) {
            return Err(TerrainError::Invalid(format!(
                "{} samples for a {size}x{size} heightfield",
                samples.len()
            )));
        }
        if !(spacing_m > 0.0 && spacing_m.is_finite()) {
            return Err(TerrainError::Invalid(format!(
                "sample spacing {spacing_m} m"
            )));
        }
        if !(max_m > min_m && min_m.is_finite() && max_m.is_finite()) {
            return Err(TerrainError::Invalid(format!(
                "height range {min_m}..{max_m} m"
            )));
        }
        Ok(Self {
            size,
            spacing_m,
            origin_m,
            min_m,
            max_m,
            samples,
        })
    }

    /// Quantises floating-point heights (row-major, `size * size`) into the
    /// range `min_m..=max_m`; values outside it are clamped.
    pub fn from_heights(
        size: u32,
        spacing_m: f64,
        origin_m: DVec2,
        min_m: f64,
        max_m: f64,
        heights_m: &[f32],
    ) -> Result<Self, TerrainError> {
        let scale = 65_535.0 / (max_m - min_m);
        let samples = heights_m
            .iter()
            .map(|&h| {
                ((f64::from(h) - min_m) * scale)
                    .round()
                    .clamp(0.0, 65_535.0) as u16
            })
            .collect();
        Self::from_samples(size, spacing_m, origin_m, min_m, max_m, samples)
    }

    /// Loads a 16-bit greyscale PNG of `size x size` samples.
    pub fn load_png(
        path: &Path,
        spacing_m: f64,
        origin_m: DVec2,
        min_m: f64,
        max_m: f64,
    ) -> Result<Self, TerrainError> {
        let img = image_io::read_gray16(path)?;
        if img.width != img.height {
            return Err(TerrainError::image(
                path,
                format!(
                    "heightfield must be square, is {}x{}",
                    img.width, img.height
                ),
            ));
        }
        Self::from_samples(img.width, spacing_m, origin_m, min_m, max_m, img.pixels)
    }

    /// Writes the samples as a 16-bit greyscale PNG.
    pub fn save_png(&self, path: &Path) -> Result<(), TerrainError> {
        image_io::write_gray16(
            path,
            &GrayImage {
                width: self.size,
                height: self.size,
                pixels: self.samples.clone(),
            },
        )
    }

    /// The same heightfield placed with sample `(0, 0)` at `origin_m`.
    pub fn with_origin(mut self, origin_m: DVec2) -> Self {
        self.origin_m = origin_m;
        self
    }

    /// Samples per side.
    pub fn size(&self) -> u32 {
        self.size
    }

    /// Distance between neighbouring samples in metres.
    pub fn spacing_m(&self) -> f64 {
        self.spacing_m
    }

    /// World X/Z of sample `(0, 0)` (the north-west corner).
    pub fn origin_m(&self) -> DVec2 {
        self.origin_m
    }

    /// Side length of the covered square in metres.
    pub fn extent_m(&self) -> f64 {
        f64::from(self.size - 1) * self.spacing_m
    }

    /// Lowest representable height.
    pub fn min_m(&self) -> f64 {
        self.min_m
    }

    /// Highest representable height.
    pub fn max_m(&self) -> f64 {
        self.max_m
    }

    /// Metres per quantisation step.
    pub fn quantum_m(&self) -> f64 {
        (self.max_m - self.min_m) / 65_535.0
    }

    /// Raw quantised samples, row-major.
    pub fn samples(&self) -> &[u16] {
        &self.samples
    }

    /// The quantised sample at grid `(ix, iz)`, clamped to the grid.
    pub fn sample(&self, ix: i64, iz: i64) -> u16 {
        let max = i64::from(self.size - 1);
        let (x, z) = (ix.clamp(0, max) as usize, iz.clamp(0, max) as usize);
        self.samples[z * self.size as usize + x]
    }

    /// Converts a quantised value to metres.
    pub fn dequantise(&self, q: u16) -> f64 {
        self.min_m + f64::from(q) * self.quantum_m()
    }

    /// Height in metres at grid `(ix, iz)`, clamped to the grid.
    pub fn height_at_sample(&self, ix: i64, iz: i64) -> f64 {
        self.dequantise(self.sample(ix, iz))
    }

    /// World X/Z of grid `(ix, iz)`.
    pub fn sample_position(&self, ix: i64, iz: i64) -> DVec2 {
        self.origin_m + DVec2::new(ix as f64, iz as f64) * self.spacing_m
    }

    /// Converts world X/Z to continuous grid coordinates.
    pub fn to_grid(&self, x: f64, z: f64) -> DVec2 {
        (DVec2::new(x, z) - self.origin_m) / self.spacing_m
    }

    /// True if world X/Z lies on the heightfield.
    pub fn contains(&self, x: f64, z: f64) -> bool {
        let g = self.to_grid(x, z);
        let max = f64::from(self.size - 1);
        (0.0..=max).contains(&g.x) && (0.0..=max).contains(&g.y)
    }

    /// Height of the finest rendered surface at world X/Z, in metres.
    /// Outside the grid the edge heights extend outwards.
    pub fn height_at(&self, x: f64, z: f64) -> f64 {
        self.height_at_grid(self.to_grid(x, z))
    }

    /// [`Self::height_at`] in continuous grid coordinates.
    pub fn height_at_grid(&self, g: DVec2) -> f64 {
        let max = f64::from(self.size - 1);
        let gx = g.x.clamp(0.0, max);
        let gz = g.y.clamp(0.0, max);
        // The last cell owns the far edge.
        let ix = gx.floor().min(max - 1.0);
        let iz = gz.floor().min(max - 1.0);
        let (u, v) = (gx - ix, gz - iz);
        let (ix, iz) = (ix as i64, iz as i64);
        let ha = self.height_at_sample(ix, iz);
        let hb = self.height_at_sample(ix + 1, iz);
        let hc = self.height_at_sample(ix, iz + 1);
        let hd = self.height_at_sample(ix + 1, iz + 1);
        if u >= v {
            // Triangle (a, b, d): north-east half.
            ha + (hb - ha) * u + (hd - hb) * v
        } else {
            // Triangle (a, c, d): south-west half.
            ha + (hc - ha) * v + (hd - hc) * u
        }
    }

    /// Unit surface normal of the finest rendered triangle at world X/Z
    /// (faceted, matching collision).
    pub fn facet_normal_at(&self, x: f64, z: f64) -> DVec3 {
        let max = f64::from(self.size - 1);
        let g = self.to_grid(x, z);
        let gx = g.x.clamp(0.0, max);
        let gz = g.y.clamp(0.0, max);
        let ix = gx.floor().min(max - 1.0);
        let iz = gz.floor().min(max - 1.0);
        let (u, v) = (gx - ix, gz - iz);
        let (ix, iz) = (ix as i64, iz as i64);
        let ha = self.height_at_sample(ix, iz);
        let hb = self.height_at_sample(ix + 1, iz);
        let hc = self.height_at_sample(ix, iz + 1);
        let hd = self.height_at_sample(ix + 1, iz + 1);
        let s = self.spacing_m;
        // Slopes dh/dx and dh/dz of the containing triangle.
        let (dx, dz) = if u >= v {
            (hb - ha, hd - hb)
        } else {
            (hd - hc, hc - ha)
        };
        DVec3::new(-dx / s, 1.0, -dz / s).normalize()
    }

    /// Smooth normal at grid sample `(ix, iz)` from central differences.
    pub fn smooth_normal_at_sample(&self, ix: i64, iz: i64) -> DVec3 {
        let dx = self.height_at_sample(ix + 1, iz) - self.height_at_sample(ix - 1, iz);
        let dz = self.height_at_sample(ix, iz + 1) - self.height_at_sample(ix, iz - 1);
        let s2 = 2.0 * self.spacing_m;
        DVec3::new(-dx / s2, 1.0, -dz / s2).normalize()
    }

    /// Bilinear height in continuous grid coordinates (smooth, for bakes
    /// and generation, not collision).
    pub fn bilinear_at_grid(&self, g: DVec2) -> f64 {
        let max = f64::from(self.size - 1);
        let gx = g.x.clamp(0.0, max);
        let gz = g.y.clamp(0.0, max);
        let ix = gx.floor().min(max - 1.0);
        let iz = gz.floor().min(max - 1.0);
        let (u, v) = (gx - ix, gz - iz);
        let (ix, iz) = (ix as i64, iz as i64);
        let top = lerp(
            self.height_at_sample(ix, iz),
            self.height_at_sample(ix + 1, iz),
            u,
        );
        let bottom = lerp(
            self.height_at_sample(ix, iz + 1),
            self.height_at_sample(ix + 1, iz + 1),
            u,
        );
        lerp(top, bottom, v)
    }

    /// Lowest and highest sample in metres.
    pub fn sample_range_m(&self) -> (f64, f64) {
        let lo = self.samples.iter().copied().min().unwrap_or(0);
        let hi = self.samples.iter().copied().max().unwrap_or(0);
        (self.dequantise(lo), self.dequantise(hi))
    }
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 3x3 grid with heights 0..8 m (row-major), spacing 10 m.
    fn ramp() -> Heightfield {
        let h: Vec<f32> = (0..9).map(|i| i as f32).collect();
        Heightfield::from_heights(3, 10.0, DVec2::new(-10.0, -10.0), 0.0, 100.0, &h).expect("valid")
    }

    #[test]
    fn rejects_bad_shapes() {
        let o = DVec2::ZERO;
        assert!(Heightfield::from_samples(1, 1.0, o, 0.0, 1.0, vec![0]).is_err());
        assert!(Heightfield::from_samples(2, 1.0, o, 0.0, 1.0, vec![0; 3]).is_err());
        assert!(Heightfield::from_samples(2, 0.0, o, 0.0, 1.0, vec![0; 4]).is_err());
        assert!(Heightfield::from_samples(2, 1.0, o, 1.0, 1.0, vec![0; 4]).is_err());
    }

    #[test]
    fn quantisation_is_within_half_a_step() {
        let hf = ramp();
        for iz in 0..3 {
            for ix in 0..3 {
                let want = (iz * 3 + ix) as f64;
                assert!((hf.height_at_sample(ix, iz) - want).abs() <= hf.quantum_m() * 0.5 + 1e-12);
            }
        }
    }

    #[test]
    fn height_at_matches_samples_and_triangles() {
        let hf = ramp();
        // Sample (1, 1) is at world (0, 0) with height 4.
        assert!((hf.height_at(0.0, 0.0) - 4.0).abs() < 1e-3);
        // A linear ramp (h = x + 3z in grid units) is reproduced exactly by
        // either triangle.
        for &(x, z) in &[(-7.5, -2.0), (-2.0, -7.5), (3.3, 8.8), (9.0, 1.0)] {
            let g = hf.to_grid(x, z);
            let want = g.x + 3.0 * g.y;
            assert!((hf.height_at(x, z) - want).abs() < 1e-3, "{x},{z}");
        }
        // Outside the grid, edges extend.
        assert!((hf.height_at(-50.0, -50.0) - 0.0).abs() < 1e-3);
        assert!((hf.height_at(50.0, 50.0) - 8.0).abs() < 1e-3);
    }

    #[test]
    fn triangle_split_follows_nw_se_diagonal() {
        // One raised corner (north-east) shows which diagonal splits the cell.
        let mut h = vec![0.0f32; 4];
        h[1] = 10.0; // (ix=1, iz=0)
        let hf = Heightfield::from_heights(2, 1.0, DVec2::ZERO, 0.0, 10.0, &h).expect("valid");
        // On the NW-SE diagonal the height comes only from a and d: zero.
        assert!(hf.height_at(0.5, 0.5).abs() < 1e-3);
        // North-east half rises towards b; south-west half stays flat.
        assert!(hf.height_at(0.75, 0.25) > 4.0);
        assert!(hf.height_at(0.25, 0.75).abs() < 1e-3);
        let n = hf.facet_normal_at(0.25, 0.75);
        assert!((n.y - 1.0).abs() < 1e-9);
        let n = hf.facet_normal_at(0.75, 0.25);
        assert!(
            n.x < 0.0 && n.y > 0.0,
            "slope rising to the east faces west: {n}"
        );
    }

    #[test]
    fn png_round_trip() {
        let hf = ramp();
        let dir = std::env::temp_dir().join(format!("sortie-hf-{}", std::process::id()));
        let path = dir.join("h.png");
        let saved = hf.save_png(&path).is_ok();
        let back = Heightfield::load_png(&path, 10.0, DVec2::new(-10.0, -10.0), 0.0, 100.0);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(saved);
        assert_eq!(back.ok(), Some(hf));
    }
}
