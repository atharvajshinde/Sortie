//! Coarse but real land behind the edge of a map.

use glam::DVec2;

use crate::heightfield::Heightfield;

/// Heights of the far land. Its points lie kilometres apart and only some of
/// them on the edge of the map, so over the first of its cells it leans from
/// the real edge of the map to its own shape: nobody flies into a step there.
#[derive(Debug, Clone)]
pub struct FarGround {
    heights: Heightfield,
    /// The map inside.
    from_m: DVec2,
    extent_m: f64,
    /// How much higher the map is along its west, east, north and south edge,
    /// every `spacing_m`.
    rims: [Vec<f32>; 4],
    spacing_m: f64,
}

impl FarGround {
    /// The land of `heights` round `map`.
    pub fn new(heights: Heightfield, map: &Heightfield) -> Self {
        let last = i64::from(map.size()) - 1;
        let (from_m, spacing_m) = (map.origin_m(), map.spacing_m());
        let rim = |at: &dyn Fn(i64) -> (i64, i64)| {
            (0..=last)
                .map(|k| {
                    let (i, j) = at(k);
                    let p = from_m + DVec2::new(i as f64, j as f64) * spacing_m;
                    (map.height_at_sample(i, j) - heights.height_at(p.x, p.y)) as f32
                })
                .collect()
        };
        Self {
            rims: [
                rim(&|k| (0, k)),
                rim(&|k| (last, k)),
                rim(&|k| (k, 0)),
                rim(&|k| (k, last)),
            ],
            heights,
            from_m,
            extent_m: map.extent_m(),
            spacing_m,
        }
    }

    /// Its points, without the lean to the edge of the map.
    pub fn heights(&self) -> &Heightfield {
        &self.heights
    }

    /// Height at a place on the edge of the map or outside it.
    pub fn height_at(&self, x: f64, z: f64) -> f64 {
        let own = self.heights.height_at(x, z);
        let p = DVec2::new(x, z) - self.from_m;
        // How far outside, and along which edge. Off a corner there is no lean:
        // the corners are points of both.
        let out = |v: f64| (-v).max(v - self.extent_m);
        let (rim, along, away) = match (out(p.x) >= 0.0, out(p.y) >= 0.0) {
            (true, false) => (usize::from(p.x > 0.0), p.y, out(p.x)),
            (false, true) => (2 + usize::from(p.y > 0.0), p.x, out(p.y)),
            _ => return own,
        };
        let part = 1.0 - away / self.heights.spacing_m();
        if part <= 0.0 {
            return own;
        }
        let rim = &self.rims[rim];
        let at = (along / self.spacing_m).clamp(0.0, (rim.len() - 1) as f64);
        let k = (at as usize).min(rim.len() - 2);
        let t = at - k as f64;
        own + part * (f64::from(rim[k]) * (1.0 - t) + f64::from(rim[k + 1]) * t)
    }
}
