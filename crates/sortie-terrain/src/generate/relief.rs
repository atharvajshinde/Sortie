//! Large-scale relief: the shape of the land before erosion.

use glam::DVec2;

use crate::noise::Fractal;
use crate::par;

use super::ValeParams;

/// A meandering river centre line, west to east, as a polyline.
#[derive(Debug, Clone)]
pub(crate) struct River {
    /// Points west to east, at most a few hundred metres apart.
    pub points: Vec<DVec2>,
}

impl River {
    /// Builds the centre line across a map of half-extent `half_m`.
    pub fn new(p: &ValeParams, half_m: f64) -> Self {
        let seed = p.seed ^ 0x5249_5645;
        let wander = Fractal::fbm(4);
        let n = 1200;
        let points = (0..=n)
            .map(|k| {
                let x = -half_m * 1.1 + 2.2 * half_m * f64::from(k) / f64::from(n);
                // A broad swing, slow wandering, then tight meanders whose
                // phase drifts so loops are irregular.
                let swing = p.river_swing_m * (x / 11_000.0 + 0.9).sin();
                let drift = 1600.0 * f64::from(wander.sample(seed, x / 6000.0, 3.7));
                let phase = x / 900.0 + 2.5 * f64::from(wander.sample(seed + 1, x / 4000.0, 9.1));
                let meander = p.river_meander_m
                    * (0.6 + 0.4 * f64::from(wander.sample(seed + 2, x / 5000.0, 1.3)))
                    * phase.sin();
                DVec2::new(x, p.river_offset_z_m + swing + drift + meander)
            })
            .collect();
        Self { points }
    }

    /// Distance from `q` to the centre line, and the position along the
    /// river (0 at the west edge, 1 at the east) of the nearest point.
    pub fn distance(&self, q: DVec2, window_m: f64) -> (f64, f64) {
        let (mut best, mut along) = (f64::INFINITY, 0.0);
        let n = self.points.len() - 1;
        // The points advance monotonically in X; only segments near q.x can
        // be closest within `window_m`.
        let x0 = self.points[0].x;
        let dx = (self.points[n].x - x0) / n as f64;
        let k_lo = (((q.x - window_m - x0) / dx).floor().max(0.0) as usize).min(n - 1);
        let k_hi = (((q.x + window_m - x0) / dx).ceil().max(0.0) as usize).min(n - 1);
        for k in k_lo..=k_hi {
            let (a, b) = (self.points[k], self.points[k + 1]);
            let ab = b - a;
            let t = ((q - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
            let d = (a + ab * t).distance(q);
            if d < best {
                best = d;
                along = (k as f64 + t) / n as f64;
            }
        }
        (best, along)
    }
}

/// How much of the map's own relief survives at world `(x, z)`: 1 inside,
/// falling smoothly to 0 (the edge plain) over the edge band.
pub(crate) fn edge_factor(p: &ValeParams, x: f64, z: f64) -> f64 {
    let half = p.extent_m() * 0.5;
    let edge = (half - x.abs()).min(half - z.abs());
    smoothstep(0.0, p.edge_falloff_m, edge)
}

pub(crate) fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Heights in metres for a `size x size` grid, row-major, before erosion.
pub(crate) fn relief(p: &ValeParams, river: &River) -> Vec<f32> {
    let size = p.size as usize;
    let half = p.extent_m() * 0.5;
    let step = p.spacing_m;
    let s = p.seed;
    let warp = Fractal::fbm(3);
    let broad = Fractal::fbm(4);
    let ridges = Fractal {
        octaves: 6,
        lacunarity: 2.03,
        gain: 0.5,
    };
    let rolling = Fractal::fbm(5);
    let fine = Fractal::fbm(4);
    let mask = Fractal::fbm(3);
    par::map_raster(size, size, |ix, iz| {
        let x = -half + ix as f64 * step;
        let z = -half + iz as f64 * step;
        // Domain warp so nothing lines up with the noise lattice.
        let wx = x + 1800.0 * f64::from(warp.sample(s + 1, x / 9000.0, z / 9000.0));
        let wz = z + 1800.0 * f64::from(warp.sample(s + 2, x / 9000.0 + 5.2, z / 9000.0 + 1.3));
        // Broad undulation: low basins and gentle plateaux.
        let base =
            p.base_m + p.broad_m * f64::from(broad.sample(s + 3, wx / 16_000.0, wz / 16_000.0));
        // Uplands towards the south-east, with a ragged boundary.
        let diag = (x + z) / (std::f64::consts::SQRT_2 * half);
        let up = smoothstep(
            -0.2,
            0.55,
            0.55 * f64::from(mask.sample(s + 4, wx / 14_000.0, wz / 14_000.0)) + 0.6 * diag,
        );
        let ridge = f64::from(ridges.ridged(s + 5, wx / 4200.0, wz / 4200.0));
        let hills = ridge.powf(1.4) * p.upland_m * up;
        let roll = p.rolling_m
            * (0.55 + 0.45 * up)
            * f64::from(rolling.sample(s + 6, wx / 1900.0, wz / 1900.0));
        let detail = p.fine_m * f64::from(fine.sample(s + 7, x / 420.0, z / 420.0));
        let mut h = base + hills + roll + detail;

        // The river valley: a flat floodplain falling gently downstream,
        // with sides that steepen into the uplands.
        let (dist, along) =
            river.distance(DVec2::new(x, z), p.valley_floor_half_m + p.valley_side_m);
        let floor = p.river_source_m
            + (p.river_mouth_m - p.river_source_m) * along
            + 3.0 * f64::from(fine.sample(s + 8, x / 900.0, z / 900.0));
        let width_noise = 1.0 + 0.35 * f64::from(mask.sample(s + 9, x / 5000.0, z / 5000.0));
        let floor_half = p.valley_floor_half_m * width_noise;
        let t = smoothstep(floor_half, floor_half + p.valley_side_m * width_noise, dist);
        h = floor + (h.max(floor) - floor) * t.powf(0.85);

        // Blend down to the surrounding plain at the map edge.
        h = p.base_level_m + (h - p.base_level_m) * edge_factor(p, x, z);
        h as f32
    })
}
