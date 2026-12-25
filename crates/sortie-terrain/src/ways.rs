//! Roads and streams over the core of a map (D-855): `ways.png`, written by
//! `scripts/fetch_ways.py`. Every texel holds the way to the nearest line, so
//! a line stays sharp between texels.

use std::path::Path;

use glam::DVec2;

use crate::bake::{RgbaRaster, load_raster};
use crate::error::TerrainError;

/// File name inside a terrain directory. A map may go without.
pub const WAYS_FILE: &str = "ways.png";
/// Ground kept free of plants on both sides of a road or stream, metres.
const VERGE_M: f64 = 5.5;
/// Below this the kind of a texel is nothing.
const LEAST_KIND: u8 = 30;

/// Lines on the ground.
#[derive(Debug, Clone, PartialEq)]
pub struct Ways {
    /// Red and green: offset in half metres east and south, 128 is none.
    /// Blue: kind. Alpha: half width in tenths of a metre.
    pub raster: RgbaRaster,
    corner_m: DVec2,
    side_m: f64,
}

/// A line beside some place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Way {
    /// Distance to its middle, metres.
    pub distance_m: f64,
    /// Half its width, metres.
    pub half_width_m: f64,
}

impl Ways {
    /// Reads the lines of the map in `dir`, whose core has this north-west
    /// corner and side. `None` if it has none.
    pub fn load(dir: &Path, corner_m: DVec2, side_m: f64) -> Result<Option<Self>, TerrainError> {
        let path = dir.join(WAYS_FILE);
        if !path.is_file() {
            return Ok(None);
        }
        Ok(Some(Self {
            raster: load_raster(&path)?,
            corner_m,
            side_m,
        }))
    }

    /// The line nearest to `(x, z)`, if one is within about 60 m.
    pub fn nearest(&self, x: f64, z: f64) -> Option<Way> {
        let (w, h) = (i64::from(self.raster.width), i64::from(self.raster.height));
        let g = (DVec2::new(x, z) - self.corner_m) / self.side_m * w as f64;
        let (i, j) = (g.x.floor() as i64, g.y.floor() as i64);
        if i < 0 || j < 0 || i >= w || j >= h {
            return None;
        }
        let [r, gr, kind, wide] = self.raster.texels[(j * w + i) as usize];
        if kind < LEAST_KIND {
            return None;
        }
        // From the middle of the texel, then on to the place itself.
        let texel_m = self.side_m / w as f64;
        let off = DVec2::new(f64::from(r) - 128.0, f64::from(gr) - 128.0) * 0.5;
        let here = (g - g.floor() - 0.5) * texel_m;
        let rest = off - here;
        let long = off.length();
        // Along the line there is no distance; across it is what counts.
        let distance_m = if long > 0.75 {
            (rest.dot(off) / long).abs()
        } else {
            rest.length().min(texel_m * 0.5)
        };
        Some(Way {
            distance_m,
            half_width_m: f64::from(wide) * 0.1,
        })
    }

    /// Whether plants keep off `(x, z)`.
    pub fn clear_of_plants(&self, x: f64, z: f64) -> bool {
        self.nearest(x, z)
            .is_some_and(|w| w.distance_m < w.half_width_m + VERGE_M)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One road along z at x = 21 m, on 8 texels of 10 m.
    fn road() -> Ways {
        let texels = (0..64)
            .map(|k| {
                let x = f64::from(k % 8) * 10.0 + 5.0;
                let off = ((21.0 - x) * 2.0 + 128.0).round() as u8;
                [off, 128, 180, 30]
            })
            .collect();
        Ways {
            raster: RgbaRaster {
                width: 8,
                height: 8,
                texels,
            },
            corner_m: DVec2::ZERO,
            side_m: 80.0,
        }
    }

    #[test]
    fn distance_is_across_the_road() {
        let w = road();
        for (x, d) in [(21.5, 0.5), (28.0, 7.0), (13.0, 8.0), (41.0, 20.0)] {
            let got = w.nearest(x, 33.0).expect("a road").distance_m;
            assert!((got - d).abs() < 0.6, "{x}: {got} for {d}");
        }
        assert!(w.nearest(-1.0, 0.0).is_none());
    }

    #[test]
    fn plants_keep_off_the_road() {
        let w = road();
        assert!(w.clear_of_plants(24.0, 40.0));
        assert!(!w.clear_of_plants(41.0, 40.0));
    }
}
