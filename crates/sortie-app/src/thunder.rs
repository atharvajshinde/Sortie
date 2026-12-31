//! Thunder: every flash of lightning is heard when its sound arrives.

use glam::{DVec2, DVec3};
use sortie_core::storms::{SOUND_MPS, Storms};

/// Thunder is rarely heard from farther away, metres.
const HEARD_M: f64 = 15_000.0;

/// Listens for the thunder of the day's storms.
#[derive(Debug, Clone, Copy, Default)]
pub struct Thunder {
    /// Time and place at which it listened last, on the clouds' clock and in
    /// their drifting frame.
    last: Option<(f64, DVec3)>,
}

impl Thunder {
    /// Moves on to `time_s` with the ears at `at_m`. Returns how near the
    /// flash was whose thunder has arrived since, 1 being right here and 0
    /// at the edge of hearing.
    pub fn listen(&mut self, storms: &Storms, time_s: f64, at_m: DVec3) -> Option<f32> {
        let (before_s, before_m) = self.last.replace((time_s, at_m))?;
        let nearest_m = storms
            .flashes(time_s - HEARD_M / SOUND_MPS, time_s)
            .into_iter()
            .filter_map(|f| {
                let flash = storms.seen_from(f, DVec2::new(at_m.x, at_m.z));
                let away_m = flash.at_m.distance(at_m);
                let ahead_m = |now_s: f64, ear_m: DVec3| {
                    ear_m.distance(flash.at_m) - (now_s - flash.start_s) * SOUND_MPS
                };
                let arrives = ahead_m(before_s, before_m) > 0.0 && ahead_m(time_s, at_m) <= 0.0;
                (arrives && away_m < HEARD_M).then_some(away_m)
            })
            .min_by(f64::total_cmp)?;
        Some((1.0 - nearest_m / HEARD_M) as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sortie_core::storms::StormCell;

    #[test]
    fn thunder_follows_every_near_flash_once_and_late() {
        let storms = Storms {
            cells: vec![StormCell {
                at_m: DVec2::ZERO,
                half_width_m: 2_000.0,
            }],
            side_m: 100_000.0,
            base_m: 2_000.0,
            top_m: 9_000.0,
        };
        let ear = DVec3::new(6_000.0, 1_000.0, 0.0);
        let mut thunder = Thunder::default();
        let mut heard = Vec::new();
        for k in 0..60 * 300 {
            let now = f64::from(k) / 60.0;
            if thunder.listen(&storms, now, ear).is_some() {
                heard.push(now);
            }
        }
        let mut due: Vec<f64> = storms
            // Some of it is from before the flight.
            .flashes(-60.0, 300.0)
            .iter()
            .map(|f| f.start_s + f.at_m.distance(ear) / SOUND_MPS)
            .filter(|t| (0.01..299.9).contains(t))
            .collect();
        due.sort_by(f64::total_cmp);
        assert!(due.len() > 10);
        assert_eq!(heard.len(), due.len());
        for (h, d) in heard.iter().zip(due) {
            assert!((h - d).abs() < 0.02, "{h} {d}");
        }
    }
}
