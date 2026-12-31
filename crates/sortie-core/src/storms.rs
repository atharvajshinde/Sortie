//! Thunderclouds: where rain falls under them, and when they flash.
//!
//! Like the clouds themselves this is a fixed function of the layout and the
//! time, so that everybody in an online game sees the same lightning and a
//! film of a flight shows it again. Places are in the frame of the drifting
//! cloud field, see [`crate::clouds`].

use glam::{DVec2, DVec3};

use crate::rng::{SplitMix64, hash2, hash2_unit};

/// One thundercloud.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StormCell {
    /// Its middle, x and z in metres.
    pub at_m: DVec2,
    /// Half its width without the anvil, metres.
    pub half_width_m: f64,
}

/// All thunderclouds of a weather. The pattern repeats after `side_m`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Storms {
    pub cells: Vec<StormCell>,
    pub side_m: f64,
    /// Bottom and top of the clouds, metres MSL.
    pub base_m: f64,
    pub top_m: f64,
}

/// One discharge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flash {
    /// When it begins, seconds on the clouds' clock.
    pub start_s: f64,
    /// Middle of the part of the cloud that lights up.
    pub at_m: DVec3,
    /// 0.5 to 1.
    pub strength: f64,
    /// It strikes the ground, below the place where it lights the cloud.
    pub to_ground: bool,
    /// Tells it from the others, and shapes its bolt.
    pub seed: u64,
}

/// One cell can flash once in each of these spans, seconds.
const SLOT_S: f64 = 1.5;
/// Share of the spans in which it does: once in 17 s. ESTIMATED: an ordinary
/// thunderstorm does so a few times a minute.
const FLASHES_PER_SLOT: f64 = 0.09;
/// Share of the flashes that strike the ground. In nature about a quarter.
const TO_GROUND: f64 = 0.30;
/// Longest flash with its afterglow, seconds.
pub const LONGEST_FLASH_S: f64 = 0.9;
/// Share of a cell's half width within which rain falls at its hardest, and
/// that where it ends.
const RAIN_EDGE: [f64; 2] = [0.45, 0.95];
/// Speed of sound between the clouds and the ground, m/s (ISA at 3 km).
pub const SOUND_MPS: f64 = 328.6;

impl Storms {
    /// Cells within `reach_m` of `xz`, each moved to its copy nearest there.
    pub fn near(&self, xz: DVec2, reach_m: f64) -> impl Iterator<Item = StormCell> + '_ {
        self.cells.iter().filter_map(move |c| {
            let at_m = self.nearest_copy(c.at_m, xz);
            (at_m.distance(xz) < reach_m).then_some(StormCell { at_m, ..*c })
        })
    }

    fn nearest_copy(&self, p: DVec2, to: DVec2) -> DVec2 {
        let side = self.side_m.max(1.0);
        p - ((p - to) / side).round() * side
    }

    /// How hard it rains at a place, 0 to 1.
    pub fn rain_at(&self, p: DVec3) -> f64 {
        let xz = DVec2::new(p.x, p.z);
        // It begins inside the cloud.
        let under = 1.0 - smoothstep(self.base_m, self.base_m + 500.0, p.y);
        if under <= 0.0 {
            return 0.0;
        }
        let hardest = self
            .cells
            .iter()
            .map(|c| {
                let r = self.nearest_copy(c.at_m, xz).distance(xz) / c.half_width_m;
                1.0 - smoothstep(RAIN_EDGE[0], RAIN_EDGE[1], r)
            })
            .fold(0.0, f64::max);
        hardest * under
    }

    /// Flashes that begin from `from_s` up to but not at `to_s`.
    pub fn flashes(&self, from_s: f64, to_s: f64) -> Vec<Flash> {
        let mut out = Vec::new();
        for (i, c) in (0i64..).zip(&self.cells) {
            // Every cell counts from a moment of its own, or all would flash
            // to one beat.
            let phase = f64::from(hash2_unit(0x7411_DE11, i, 0));
            let slot_at = |t_s: f64| (t_s / SLOT_S - phase).floor() as i64;
            for slot in slot_at(from_s)..=slot_at(to_s) {
                let seed = hash2(0x7411_DE12, i, slot);
                let mut rng = SplitMix64::new(seed);
                if rng.next_f64() >= FLASHES_PER_SLOT {
                    continue;
                }
                // Not at the very end of a span, so that two flashes of one
                // cell never fall together.
                let start_s = (slot as f64 + phase + 0.4 * rng.next_f64()) * SLOT_S;
                let to_ground = rng.next_f64() < TO_GROUND;
                let reach = c.half_width_m * 0.55;
                let off = DVec2::new(rng.range_f64(-1.0, 1.0), rng.range_f64(-1.0, 1.0)) * reach;
                let up = if to_ground {
                    rng.range_f64(0.05, 0.2)
                } else {
                    rng.range_f64(0.15, 0.75)
                };
                let flash = Flash {
                    start_s,
                    at_m: DVec3::new(
                        c.at_m.x + off.x,
                        self.base_m + (self.top_m - self.base_m) * up,
                        c.at_m.y + off.y,
                    ),
                    strength: rng.range_f64(0.5, 1.0),
                    to_ground,
                    seed,
                };
                if (from_s..to_s).contains(&start_s) {
                    out.push(flash);
                }
            }
        }
        out
    }

    /// Moves a flash to the copy of the field nearest to `xz`.
    pub fn seen_from(&self, flash: Flash, xz: DVec2) -> Flash {
        let at = self.nearest_copy(DVec2::new(flash.at_m.x, flash.at_m.z), xz);
        Flash {
            at_m: DVec3::new(at.x, flash.at_m.y, at.y),
            ..flash
        }
    }
}

impl Flash {
    /// Brightness at `time_s`, 0 to 1: a stroke and up to two weaker ones
    /// after it. Never more than three in a second, for eyes that react badly
    /// to flicker.
    pub fn brightness(&self, time_s: f64) -> f64 {
        let t = time_s - self.start_s;
        if !(0.0..LONGEST_FLASH_S).contains(&t) {
            return 0.0;
        }
        let mut rng = SplitMix64::new(self.seed ^ 0xF1A5);
        let strokes = 1 + rng.below(3);
        let (mut at, mut sum) = (0.0, 0.0);
        for k in 0..strokes {
            let share = if k == 0 { 1.0 } else { rng.range_f64(0.3, 0.6) };
            if t >= at {
                sum += share * (-(t - at) / 0.075).exp();
            }
            at += rng.range_f64(0.16, 0.26);
        }
        let end = 1.0 - smoothstep(0.7 * LONGEST_FLASH_S, LONGEST_FLASH_S, t);
        self.strength * sum.min(1.0) * end
    }
}

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clouds::{CloudField, CloudSettings};
    use crate::sky_state::Weather;

    fn storms(w: Weather) -> Storms {
        CloudField::generate(
            DVec2::splat(-20_480.0),
            40_960.0,
            1_500.0,
            &CloudSettings::of(w),
        )
        .storms
    }

    #[test]
    fn only_a_storm_has_thunderclouds() {
        for w in Weather::ALL {
            let n = storms(w).cells.len();
            assert_eq!(n > 3, w == Weather::Storm, "{w:?}: {n}");
        }
    }

    #[test]
    fn flashes_do_not_depend_on_how_time_is_cut() {
        let s = storms(Weather::Storm);
        let whole = s.flashes(100.0, 160.0);
        let mut cut: Vec<Flash> = (0..3_600)
            .flat_map(|k| {
                let at = |k: i32| 100.0 + f64::from(k) / 60.0;
                s.flashes(at(k), at(k + 1))
            })
            .collect();
        assert!(whole.len() > 10, "{}", whole.len());
        let mut whole = whole;
        whole.sort_by(|a, b| a.start_s.total_cmp(&b.start_s));
        cut.sort_by(|a, b| a.start_s.total_cmp(&b.start_s));
        assert_eq!(whole, cut);
    }

    #[test]
    fn a_flash_flickers_at_most_three_times_a_second() {
        let s = storms(Weather::Storm);
        for f in s.flashes(0.0, 200.0) {
            let level = |k: i32| f.brightness(f.start_s + f64::from(k) * 0.004);
            let rises = (0..250).filter(|&k| level(k + 1) > level(k) + 0.05).count();
            assert!(rises <= 2, "{rises} after the first stroke");
            assert_eq!(f.brightness(f.start_s - 0.01), 0.0);
            assert_eq!(f.brightness(f.start_s + LONGEST_FLASH_S), 0.0);
        }
    }

    #[test]
    fn rain_falls_under_a_cell_and_under_its_copies_only() {
        let s = Storms {
            cells: vec![StormCell {
                at_m: DVec2::ZERO,
                half_width_m: 3_000.0,
            }],
            side_m: 60_000.0,
            base_m: 2_000.0,
            top_m: 9_000.0,
        };
        let at = |x: f64, y: f64| s.rain_at(DVec3::new(x, y, 0.0));
        assert_eq!(at(0.0, 500.0), 1.0);
        assert_eq!(at(60_000.0, 500.0), 1.0);
        assert_eq!(at(3_000.0, 500.0), 0.0);
        assert_eq!(at(0.0, 3_000.0), 0.0);
        let near: Vec<_> = s.near(DVec2::new(58_000.0, 0.0), 5_000.0).collect();
        assert_eq!(near.len(), 1);
        assert_eq!(near[0].at_m.x, 60_000.0);
    }
}
