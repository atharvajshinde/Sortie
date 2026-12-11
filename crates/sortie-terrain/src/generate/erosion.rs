//! Particle (droplet) hydraulic erosion.
//!
//! The method follows the droplet model described by Hans Theobald Beyer
//! ("Implementation of a method for hydraulic erosion", TU Munich, 2015),
//! implemented here from the description: each droplet starts at a random
//! point, rolls downhill with some inertia, picks up sediment up to a
//! capacity that grows with slope, speed and water volume, and drops it when
//! it slows, overflows or climbs. Erosion is spread over a small disc so it
//! carves smooth channels instead of single-cell pits; deposition goes to the
//! four cells around the droplet. Water evaporates each step.
//!
//! Heights are processed in units of the grid spacing so the slope terms are
//! dimensionless and the parameters do not depend on the map's scale.

use sortie_core::rng::SplitMix64;

/// Erosion tunables.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ErosionParams {
    /// Number of droplets per grid cell.
    pub droplets_per_cell: f64,
    /// How much a droplet keeps its direction (0 = follows the slope).
    pub inertia: f32,
    /// Sediment capacity multiplier.
    pub capacity: f32,
    /// Capacity floor, as a slope, so flats still carry a little sediment.
    pub min_slope: f32,
    /// Fraction of excess sediment deposited per step.
    pub deposit: f32,
    /// Fraction of spare capacity eroded per step.
    pub erode: f32,
    /// Fraction of water lost per step.
    pub evaporate: f32,
    /// Acceleration down slopes.
    pub gravity: f32,
    /// Steps before a droplet dies.
    pub max_steps: u32,
    /// Erosion brush radius in cells.
    pub radius: i32,
}

impl Default for ErosionParams {
    fn default() -> Self {
        Self {
            droplets_per_cell: 0.3,
            inertia: 0.05,
            capacity: 4.0,
            min_slope: 0.01,
            deposit: 0.3,
            erode: 0.3,
            evaporate: 0.015,
            gravity: 4.0,
            max_steps: 72,
            radius: 3,
        }
    }
}

/// Erodes `heights_m` (row-major, `size x size`, grid spacing `spacing_m`)
/// in place. Deterministic for a given seed.
pub(crate) fn erode(
    heights_m: &mut [f32],
    size: usize,
    spacing_m: f64,
    p: &ErosionParams,
    seed: u64,
) {
    let inv = 1.0 / spacing_m as f32;
    let mut h: Vec<f32> = heights_m.iter().map(|v| v * inv).collect();
    let brush = Brush::new(p.radius);
    let mut rng = SplitMix64::new(seed);
    let cells = (size - 1) * (size - 1);
    let droplets = (cells as f64 * p.droplets_per_cell) as usize;
    let max = (size - 2) as f32;
    for _ in 0..droplets {
        let mut x = rng.next_f32() * max;
        let mut y = rng.next_f32() * max;
        let (mut dx, mut dy) = (0.0f32, 0.0f32);
        let (mut speed, mut water, mut sediment) = (1.0f32, 1.0f32, 0.0f32);
        for _ in 0..p.max_steps {
            let (ix, iy) = (x as usize, y as usize);
            let (u, v) = (x - ix as f32, y - iy as f32);
            let (height, gx, gy) = height_gradient(&h, size, ix, iy, u, v);
            dx = dx * p.inertia - gx * (1.0 - p.inertia);
            dy = dy * p.inertia - gy * (1.0 - p.inertia);
            let len = (dx * dx + dy * dy).sqrt();
            if len < 1e-9 {
                break;
            }
            dx /= len;
            dy /= len;
            let (nx, ny) = (x + dx, y + dy);
            if !(0.0..max).contains(&nx) || !(0.0..max).contains(&ny) {
                break;
            }
            let (new_h, _, _) =
                height_gradient(&h, size, nx as usize, ny as usize, nx.fract(), ny.fract());
            let diff = new_h - height;
            let capacity = (-diff).max(p.min_slope) * speed * water * p.capacity;
            if sediment > capacity || diff > 0.0 {
                // Uphill: fill the pit behind, at most up to the new height.
                let amount = if diff > 0.0 {
                    diff.min(sediment)
                } else {
                    (sediment - capacity) * p.deposit
                };
                sediment -= amount;
                deposit(&mut h, size, ix, iy, u, v, amount);
            } else {
                let amount = ((capacity - sediment) * p.erode).min(-diff);
                sediment += brush.erode(&mut h, size, ix, iy, amount);
            }
            speed = (speed * speed + diff * p.gravity).max(0.0).sqrt();
            water *= 1.0 - p.evaporate;
            x = nx;
            y = ny;
        }
    }
    for (out, v) in heights_m.iter_mut().zip(&h) {
        *out = v * spacing_m as f32;
    }
}

/// Bilinear height and gradient inside cell `(ix, iy)` at offset `(u, v)`.
fn height_gradient(
    h: &[f32],
    size: usize,
    ix: usize,
    iy: usize,
    u: f32,
    v: f32,
) -> (f32, f32, f32) {
    let i = iy * size + ix;
    let (nw, ne, sw, se) = (h[i], h[i + 1], h[i + size], h[i + size + 1]);
    let gx = (ne - nw) * (1.0 - v) + (se - sw) * v;
    let gy = (sw - nw) * (1.0 - u) + (se - ne) * u;
    let height = nw * (1.0 - u) * (1.0 - v) + ne * u * (1.0 - v) + sw * (1.0 - u) * v + se * u * v;
    (height, gx, gy)
}

fn deposit(h: &mut [f32], size: usize, ix: usize, iy: usize, u: f32, v: f32, amount: f32) {
    let i = iy * size + ix;
    h[i] += amount * (1.0 - u) * (1.0 - v);
    h[i + 1] += amount * u * (1.0 - v);
    h[i + size] += amount * (1.0 - u) * v;
    h[i + size + 1] += amount * u * v;
}

/// Precomputed erosion weights over a disc, summing to one.
struct Brush {
    offsets: Vec<(i32, i32, f32)>,
}

impl Brush {
    fn new(radius: i32) -> Self {
        let r = radius.max(1);
        let mut offsets = Vec::new();
        let mut sum = 0.0;
        for oy in -r..=r {
            for ox in -r..=r {
                let d = ((ox * ox + oy * oy) as f32).sqrt();
                if d <= r as f32 {
                    let w = 1.0 - d / (r as f32 + 0.5);
                    offsets.push((ox, oy, w));
                    sum += w;
                }
            }
        }
        for o in &mut offsets {
            o.2 /= sum;
        }
        Self { offsets }
    }

    /// Removes `amount` spread over the disc around `(ix, iy)` and returns
    /// what was actually removed (less where the disc leaves the grid).
    fn erode(&self, h: &mut [f32], size: usize, ix: usize, iy: usize, amount: f32) -> f32 {
        let mut removed = 0.0;
        for &(ox, oy, w) in &self.offsets {
            let (x, y) = (ix as i32 + ox, iy as i32 + oy);
            if x < 0 || y < 0 || x >= size as i32 || y >= size as i32 {
                continue;
            }
            let k = y as usize * size + x as usize;
            let take = amount * w;
            h[k] -= take;
            removed += take;
        }
        removed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brush_weights_sum_to_one() {
        let b = Brush::new(3);
        let s: f32 = b.offsets.iter().map(|o| o.2).sum();
        assert!((s - 1.0).abs() < 1e-5);
    }

    #[test]
    fn erosion_conserves_material_roughly_and_is_deterministic() {
        // A cone: droplets run off it, carving and depositing.
        let n = 65usize;
        let cone: Vec<f32> = (0..n * n)
            .map(|k| {
                let (x, y) = ((k % n) as f32 - 32.0, (k / n) as f32 - 32.0);
                (200.0 - 6.0 * (x * x + y * y).sqrt()).max(0.0)
            })
            .collect();
        let p = ErosionParams {
            droplets_per_cell: 2.0,
            ..ErosionParams::default()
        };
        let mut a = cone.clone();
        erode(&mut a, n, 20.0, &p, 9);
        let mut b = cone.clone();
        erode(&mut b, n, 20.0, &p, 9);
        assert_eq!(a, b, "same seed, same result");
        assert_ne!(a, cone, "something eroded");
        let before: f64 = cone.iter().map(|&v| f64::from(v)).sum();
        let after: f64 = a.iter().map(|&v| f64::from(v)).sum();
        // Droplets leaving the grid take their sediment with them, so mass
        // may drop, but never appear from nowhere.
        assert!(after <= before + 1e-3 * before, "{before} -> {after}");
        assert!(after > 0.9 * before, "{before} -> {after}");
        assert!(a.iter().all(|v| v.is_finite()));
    }
}
