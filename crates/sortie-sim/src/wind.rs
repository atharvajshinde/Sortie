//! Wind and turbulence.
//!
//! The moving air is a fixed function of place and time, so every jet, shell
//! and missile meets the same gusts and a replay meets them again.
//!
//! Gust strengths near the ground follow MIL-F-8785C, section 3.7 (the
//! vertical gusts are a tenth of the wind at 6 m, the others stronger the
//! lower one flies). Its spectra are replaced by three sizes of smooth noise.
//! Strengths high up are estimates.

use glam::DVec3;
use sortie_core::rng::{hash2, mix64};

/// How much the air moves: a player setting.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum WindLevel {
    /// Still air.
    Calm,
    /// 4 m/s at the windsock, 8 knots.
    #[default]
    Light,
    /// 12 m/s at the windsock, 23 knots.
    Strong,
}

impl WindLevel {
    /// Every level, from least to most.
    pub const ALL: [Self; 3] = [Self::Calm, Self::Light, Self::Strong];

    /// Wind at 6 m, and gusts far above the ground, both m/s.
    fn strength(self) -> (f64, f64) {
        match self {
            Self::Calm => (0.0, 0.0),
            Self::Light => (4.0, 0.5),
            Self::Strong => (12.0, 2.0),
        }
    }
}

/// The wind of one flight.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wind {
    /// Strength.
    pub level: WindLevel,
    /// Direction it blows to, radians from north. The windsocks of the air
    /// bases show it: along runway 34, a little across.
    pub toward_rad: f64,
    /// Chooses the gusts.
    pub seed: u64,
}

impl Default for Wind {
    fn default() -> Self {
        Self::new(WindLevel::Calm, 0)
    }
}

/// Height at which wind reports are made, m.
const SOCK_M: f64 = 6.0;
/// Roughness of open ground with low scrub, m.
const ROUGHNESS_M: f64 = 0.05;
/// Top of the layer that the ground slows and stirs, m.
const GROUND_LAYER_M: f64 = 300.0;
/// Sizes of the gusts, m, and their shares: large ones carry the most.
const GUSTS: [(f64, f64); 3] = [(600.0, 0.77), (200.0, 0.53), (60.0, 0.36)];

impl Wind {
    /// The usual direction with the given strength.
    pub fn new(level: WindLevel, seed: u64) -> Self {
        Self {
            level,
            toward_rad: 350f64.to_radians(),
            seed,
        }
    }

    /// Wind without the gusts, `agl_m` above the ground and `altitude_m`
    /// above the sea.
    pub fn steady_ned_mps(&self, altitude_m: f64, agl_m: f64) -> DVec3 {
        let (at_sock, _) = self.level.strength();
        let log_share =
            |h: f64| (h.max(2.0 * ROUGHNESS_M) / ROUGHNESS_M).ln() / (SOCK_M / ROUGHNESS_M).ln();
        // It keeps growing with height and doubles by 11 km (estimated).
        let high = 1.0 + (altitude_m / 11_000.0).clamp(0.0, 1.0);
        let speed = at_sock * log_share(agl_m.min(GROUND_LAYER_M)) * high;
        DVec3::new(self.toward_rad.cos(), self.toward_rad.sin(), 0.0) * speed
    }

    /// Movement of the air at a place, gusts included.
    pub fn at(&self, pos_ned_m: DVec3, agl_m: f64, time_s: f64) -> DVec3 {
        if self.level == WindLevel::Calm {
            return DVec3::ZERO;
        }
        let steady = self.steady_ned_mps(-pos_ned_m.z, agl_m);
        let (at_sock, aloft) = self.level.strength();
        let up_low = 0.1 * at_sock;
        let feet = agl_m.clamp(3.0, GROUND_LAYER_M) / 0.3048;
        let side_low = up_low / (0.177 + 0.000_823 * feet).powf(0.4);
        let t = (agl_m / GROUND_LAYER_M).clamp(0.0, 1.0);
        let side = side_low + (aloft - side_low) * t;
        // Nothing blows through the ground.
        let up = (up_low + (aloft - up_low) * t) * (agl_m / 10.0).clamp(0.0, 1.0);

        // The gusts drift with the wind.
        let p = pos_ned_m - steady * time_s;
        let mut gust = DVec3::ZERO;
        for (k, (size_m, share)) in GUSTS.iter().enumerate() {
            gust += smooth_noise(mix64(self.seed ^ (k as u64 + 1)), p / *size_m) * *share;
        }
        steady + gust * DVec3::new(side, side, up)
    }
}

/// Smooth noise with three independent parts, each of RMS 1.
fn smooth_noise(seed: u64, p: DVec3) -> DVec3 {
    let cell = p.floor();
    let f = p - cell;
    let s = f * f * (DVec3::splat(3.0) - 2.0 * f);
    let (x, y, z) = (cell.x as i64, cell.y as i64, cell.z as i64);
    let mut sum = DVec3::ZERO;
    for (dz, wz) in [(0, 1.0 - s.z), (1, s.z)] {
        let layer = mix64(seed ^ (z + dz) as u64);
        for (dy, wy) in [(0, 1.0 - s.y), (1, s.y)] {
            for (dx, wx) in [(0, 1.0 - s.x), (1, s.x)] {
                let h = hash2(layer, x + dx, y + dy);
                let part = |shift: u32| ((h >> shift) & 0x1F_FFFF) as f64 / 1_048_575.5 - 1.0;
                sum += DVec3::new(part(0), part(21), part(42)) * (wx * wy * wz);
            }
        }
    }
    // Corner values have variance 1/3; blending them keeps (26/35)^3 of it.
    sum * (3.0 / (26.0f64 / 35.0).powi(3)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gusts_have_the_stated_strength_and_no_steady_part() {
        let wind = Wind::new(WindLevel::Strong, 7);
        let (mut sum, mut square, n) = (DVec3::ZERO, DVec3::ZERO, 40_000);
        for i in 0..n {
            let p = DVec3::new(f64::from(i) * 37.0, f64::from(i % 200) * 91.0, -2000.0);
            let g = wind.at(p, 1500.0, 0.0) - wind.steady_ned_mps(2000.0, 1500.0);
            sum += g;
            square += g * g;
        }
        let rms = (square / f64::from(n)).map(f64::sqrt);
        assert!(
            (sum / f64::from(n)).length() < 0.15,
            "mean {:?}",
            sum / f64::from(n)
        );
        assert!(
            (rms - DVec3::splat(2.0)).abs().max_element() < 0.25,
            "rms {rms:?}"
        );
    }

    #[test]
    fn the_air_has_no_jumps() {
        let wind = Wind::new(WindLevel::Strong, 3);
        let mut before = wind.at(DVec3::new(0.0, 0.0, -100.0), 100.0, 0.0);
        for i in 1..5000 {
            // Mach 1 at 120 steps per second.
            let t = f64::from(i) / 120.0;
            let now = wind.at(DVec3::new(340.0 * t, 5.0 * t, -100.0), 100.0, t);
            assert!((now - before).length() < 0.8, "{:?}", now - before);
            before = now;
        }
    }

    #[test]
    fn wind_is_what_the_level_says() {
        assert_eq!(Wind::default().at(DVec3::ONE, 5.0, 9.0), DVec3::ZERO);
        let speed = |l| Wind::new(l, 1).steady_ned_mps(0.0, SOCK_M).length();
        assert!((speed(WindLevel::Light) - 4.0).abs() < 1e-9);
        assert!((speed(WindLevel::Strong) - 12.0).abs() < 1e-9);
        let high = Wind::new(WindLevel::Light, 1).steady_ned_mps(9000.0, 7000.0);
        assert!(high.length() > 8.0 && high.length() < 20.0, "{high:?}");
    }
}
