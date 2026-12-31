//! A total eclipse of the sun over a map: where the moon's shadow is, and
//! what somebody at one place sees of it.
//!
//! The shadow is given at the height of flight and moves in a straight line at
//! constant speed. It is far smaller than a real one, so that its edges
//! can be met on a map: that of 30 June 1973 was some 250 km wide.

use serde::{Deserialize, Serialize};

/// The moon's radius against the sun's on 30 June 1973 over Mauritania
/// (NASA, F. Espenak, path table: ratio of the diameters at 10:43 UT).
pub const MOON_RATIO: f64 = 1.076;

/// The moon's shadow over a map.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MoonShadow {
    /// Its middle at the start, render-world east and south, metres.
    pub start_x_m: f64,
    pub start_z_m: f64,
    /// Where it goes (`0` = north).
    pub heading_deg: f64,
    pub speed_mps: f64,
    /// Radius of the full shadow, where the sun is covered.
    pub umbra_radius_m: f64,
    /// Radius out to which the sun is partly covered.
    pub penumbra_radius_m: f64,
}

/// The moon's shadow as it lies round a camera: what is dark in the picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowNear {
    /// Its middle from the camera, metres east and south.
    pub middle_rel_m: [f32; 2],
    pub umbra_radius_m: f32,
    pub penumbra_radius_m: f32,
}

/// What is seen of the eclipse at one place.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Eclipse {
    /// Middle of the moon from that of the sun, in radii of the sun: along the
    /// shadow's way, and to the right of it.
    pub moon_off: [f32; 2],
    /// Share of the sun's face that is covered, 0 to 1.
    pub covered: f32,
}

impl Eclipse {
    /// Nothing of the sun's face is left.
    pub fn is_total(&self) -> bool {
        self.covered >= 1.0
    }
}

/// A place in the shadow's own terms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowPlace {
    /// Metres ahead of the shadow's middle, along its way.
    pub ahead_m: f64,
    /// Metres to the right of its way.
    pub right_m: f64,
    pub eclipse: Eclipse,
}

impl MoonShadow {
    /// East and south parts of its direction.
    pub fn direction(&self) -> [f64; 2] {
        let (sin, cos) = self.heading_deg.to_radians().sin_cos();
        [sin, -cos]
    }

    /// Its middle after `time_s` seconds.
    pub fn centre(&self, time_s: f64) -> [f64; 2] {
        let [x, z] = self.direction();
        let gone = self.speed_mps * time_s;
        [self.start_x_m + x * gone, self.start_z_m + z * gone]
    }

    /// What is seen `time_s` seconds after the start from `x_m`, `z_m`.
    pub fn at(&self, time_s: f64, x_m: f64, z_m: f64) -> ShadowPlace {
        let ([cx, cz], [dx, dz]) = (self.centre(time_s), self.direction());
        let (x, z) = (x_m - cx, z_m - cz);
        self.seen_from(x * dx + z * dz, z * dx - x * dz)
    }

    /// The place that lies this far ahead and to the right of its middle.
    pub fn seen_from(&self, ahead_m: f64, right_m: f64) -> ShadowPlace {
        let away = ahead_m.hypot(right_m);
        // The moon just covers the sun at the edge of the umbra, and just
        // touches it at that of the penumbra.
        let inner = MOON_RATIO - 1.0;
        let off = if away <= self.umbra_radius_m {
            inner * away / self.umbra_radius_m
        } else {
            inner
                + 2.0 * (away - self.umbra_radius_m)
                    / (self.penumbra_radius_m - self.umbra_radius_m)
        };
        // Seen from ahead of the shadow, the moon still lies behind the sun.
        let part = |v: f64| (-v / away.max(1.0) * off) as f32;
        ShadowPlace {
            ahead_m,
            right_m,
            eclipse: Eclipse {
                moon_off: [part(ahead_m), part(right_m)],
                covered: if away <= self.umbra_radius_m {
                    1.0
                } else {
                    covered(off) as f32
                },
            },
        }
    }
}

impl ShadowPlace {
    /// The shadow round a camera `cam_m` east and south of this place.
    pub fn round(&self, shadow: &MoonShadow, cam_m: [f64; 2]) -> ShadowNear {
        let [dx, dz] = shadow.direction();
        let east = -(self.ahead_m * dx - self.right_m * dz);
        let south = -(self.ahead_m * dz + self.right_m * dx);
        ShadowNear {
            middle_rel_m: [(east - cam_m[0]) as f32, (south - cam_m[1]) as f32],
            umbra_radius_m: shadow.umbra_radius_m as f32,
            penumbra_radius_m: shadow.penumbra_radius_m as f32,
        }
    }
}

/// Share of the sun's disc behind a moon `off` sun radii from its middle.
fn covered(off: f64) -> f64 {
    let r = MOON_RATIO;
    if off >= 1.0 + r {
        return 0.0;
    }
    if off <= r - 1.0 {
        return 1.0;
    }
    // Two circles overlap in two segments.
    let a = ((off * off + 1.0 - r * r) / (2.0 * off)).clamp(-1.0, 1.0);
    let b = ((off * off + r * r - 1.0) / (2.0 * off * r)).clamp(-1.0, 1.0);
    let kite = ((1.0 + r - off) * (off + 1.0 - r) * (off - 1.0 + r) * (off + 1.0 + r))
        .max(0.0)
        .sqrt();
    ((a.acos() + r * r * b.acos() - 0.5 * kite) / std::f64::consts::PI).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EAST: MoonShadow = MoonShadow {
        start_x_m: -1_000.0,
        start_z_m: 500.0,
        heading_deg: 90.0,
        speed_mps: 600.0,
        umbra_radius_m: 6_000.0,
        penumbra_radius_m: 26_000.0,
    };

    #[test]
    fn it_moves_and_knows_its_sides() {
        let p = EAST.at(10.0, 7_000.0, 1_500.0);
        assert!((p.ahead_m - 2_000.0).abs() < 1e-6);
        // South is to the right of east.
        assert!((p.right_m - 1_000.0).abs() < 1e-6);
        assert!(p.eclipse.is_total());
        // From there the shadow's middle lies back to the west and north.
        let near = p.round(&EAST, [100.0, 0.0]);
        assert_eq!(near.middle_rel_m, [-2_100.0, -1_000.0]);
        // The moon has yet to pass on to the front.
        assert!(p.eclipse.moon_off[0] < 0.0);
    }

    #[test]
    fn the_sun_goes_evenly_from_whole_to_covered() {
        let seen = |away: f64| EAST.at(0.0, -1_000.0 + away, 500.0).eclipse;
        assert_eq!(seen(26_001.0).covered, 0.0);
        assert!(seen(6_000.0).is_total() && !seen(6_050.0).is_total());
        let mut last = 1.0;
        for step in 0..=400 {
            let now = seen(6_000.0 + 50.0 * f64::from(step)).covered;
            assert!(
                now <= last && last - now < 0.01,
                "step {step}: {last} {now}"
            );
            last = now;
        }
        // Equal areas by hand: moons apart by one radius leave about 0.44.
        assert!((covered(1.0) - 0.44).abs() < 0.03);
    }
}
