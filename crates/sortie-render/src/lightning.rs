//! Lightning as one sees it: the cloud lit from inside, a bolt to the ground,
//! and a flicker over the land. When and where it strikes is decided by
//! [`sortie_core::storms`], which thunder follows too.

use glam::{DVec2, DVec3, Vec3};
use sortie_core::rng::SplitMix64;
use sortie_core::storms::{Flash, LONGEST_FLASH_S, Storms};

use crate::cloud_light::{CloudLamp, MAX_LAMPS};
use crate::color::Rgba8;
use crate::effects::Ribbon;

// ESTIMATED: colours, strengths and sizes here are set by eye.

/// Light on the cloud beside a flash, linear, in the units of sunlight.
const IN_CLOUD: [f32; 3] = [2.1, 2.4, 3.2];
/// How far it lights the cloud, metres.
const REACH_M: f32 = 2_400.0;
/// Light on the land from a flash right above, linear. Kept low: the whole
/// picture must not flash.
const ON_LAND: [f32; 3] = [0.075, 0.085, 0.115];
/// Distance over which that falls to a third, metres.
const LAND_REACH_M: f32 = 7_000.0;
/// Flashes farther than this are not seen, metres.
const SEEN_M: f64 = 60_000.0;
/// Pieces of a bolt, and of each of its branches.
const PIECES: u32 = 16;
const BRANCH_PIECES: u32 = 5;
/// Largest sideways step of a bolt against the length of a piece.
const CROOKED: f64 = 0.55;

/// The lightning of one frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lightning {
    /// Glow in the clouds, the strongest first.
    pub lamps: Vec<CloudLamp>,
    /// Bolts.
    pub ribbons: Vec<Ribbon>,
    /// What it adds to the light from the sky.
    pub on_land: [f32; 3],
}

impl Lightning {
    /// What flashes at `time_s` for a camera at `camera_m`, both on the
    /// clouds' clock and in the world; `drift_m` is how far the wind has
    /// carried the clouds. Bolts end at `ground_m`.
    pub fn at(
        storms: &Storms,
        time_s: f64,
        drift_m: DVec2,
        camera_m: DVec3,
        ground_m: f64,
    ) -> Self {
        let mut out = Self::default();
        if storms.cells.is_empty() {
            return out;
        }
        let here = DVec2::new(camera_m.x, camera_m.z) - drift_m;
        let drift = DVec3::new(drift_m.x, 0.0, drift_m.y);
        let mut lit: Vec<(f32, Flash, Vec3)> = storms
            .flashes(time_s - LONGEST_FLASH_S, time_s + 1e-6)
            .into_iter()
            .map(|f| storms.seen_from(f, here))
            .map(|f| {
                let rel_m = (f.at_m + drift - camera_m).as_vec3();
                (f.brightness(time_s) as f32, f, rel_m)
            })
            .filter(|(level, _, rel_m)| *level > 0.004 && f64::from(rel_m.length()) < SEEN_M)
            .collect();
        let apparent = |x: &(f32, Flash, Vec3)| x.0 / (1.0 + x.2.length() / LAND_REACH_M);
        lit.sort_by(|a, b| apparent(b).total_cmp(&apparent(a)));
        for (level, flash, rel_m) in lit.into_iter().take(MAX_LAMPS) {
            out.lamps.push(CloudLamp {
                at_rel_m: rel_m,
                radius_m: REACH_M,
                color: IN_CLOUD.map(|c| c * level),
            });
            let near = level * (-rel_m.length() / LAND_REACH_M).exp();
            for (sum, c) in out.on_land.iter_mut().zip(ON_LAND) {
                *sum += c * near;
            }
            if flash.to_ground {
                let foot_m = rel_m.y - (flash.at_m.y - ground_m) as f32;
                add_bolt(&mut out.ribbons, &flash, rel_m, foot_m, level);
            }
        }
        out
    }
}

/// A crooked line from `top` down to the height `foot_m`, with branches.
fn add_bolt(out: &mut Vec<Ribbon>, flash: &Flash, top: Vec3, foot_m: f32, level: f32) {
    let mut rng = SplitMix64::new(flash.seed ^ 0xB017);
    let piece_m = (top.y - foot_m) / PIECES as f32;
    if piece_m <= 0.0 {
        return;
    }
    let mut step = |lean: Vec3| {
        let mut across = || (rng.range_f64(-CROOKED, CROOKED) as f32) * piece_m;
        lean + Vec3::new(across(), -piece_m, across())
    };
    let mut at = top;
    for k in 0..PIECES {
        let next = at + step(Vec3::ZERO);
        add_stroke(out, at, next, 1.0, level);
        if k % 5 == 3 {
            let side = if k % 2 == 0 { 1.0 } else { -1.0 };
            let lean = Vec3::new(side, 0.3, -side) * piece_m * 0.7;
            let mut twig = next;
            for j in 0..BRANCH_PIECES {
                let end = twig + step(lean) * 0.6;
                if end.y < foot_m {
                    break;
                }
                let thin = 0.5 * (1.0 - j as f32 / BRANCH_PIECES as f32);
                add_stroke(out, twig, end, thin, level);
                twig = end;
            }
        }
        at = next;
    }
}

/// One straight piece: a white core in a violet glow.
fn add_stroke(out: &mut Vec<Ribbon>, a: Vec3, b: Vec3, share: f32, level: f32) {
    let across = (b - a).cross(a + b).try_normalize().unwrap_or(Vec3::X);
    // A channel is centimetres wide, but its glare is what one sees.
    let half_m = (0.0011 * (0.5 * (a + b)).length()).max(0.8);
    for (wide, rgb, strength) in [
        (7.0, [120, 130, 255], 0.30),
        (1.3 * share.max(0.6), [245, 246, 255], 1.0),
    ] {
        let alpha = (255.0 * strength * share * (level * 1.6).min(1.0)) as u8;
        let [r, g, b_] = rgb;
        out.push(Ribbon {
            ends_rel_m: [a, b],
            sides_m: [across * half_m * wide; 2],
            colors: [Rgba8([r, g, b_, alpha]); 2],
            additive: true,
            smoke: false,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sortie_core::storms::StormCell;

    fn storm() -> Storms {
        Storms {
            cells: vec![StormCell {
                at_m: DVec2::ZERO,
                half_width_m: 3_000.0,
            }],
            side_m: 70_000.0,
            base_m: 2_000.0,
            top_m: 9_000.0,
        }
    }

    #[test]
    fn bolts_start_in_the_cloud_and_end_on_the_ground() {
        let s = storm();
        let camera = DVec3::new(9_000.0, 1_500.0, 0.0);
        let drift = DVec2::new(400.0, 0.0);
        let strike = s
            .flashes(0.0, 600.0)
            .into_iter()
            .find(|f| f.to_ground)
            .expect("one in ten minutes");
        let now = Lightning::at(&s, strike.start_s, drift, camera, 1_000.0);
        assert!(!now.lamps.is_empty() && now.on_land[2] > 0.0);
        let heights = now
            .ribbons
            .iter()
            .flat_map(|r| r.ends_rel_m)
            .map(|p| p.y + 1_500.0);
        let (lo, hi) = heights.fold((f32::MAX, f32::MIN), |(l, h), y| (l.min(y), h.max(y)));
        assert!((lo - 1_000.0).abs() < 5.0, "{lo}");
        assert!(hi > 2_000.0, "{hi}");
        // The strongest lamp stands where the wind has carried the cell.
        let x = f64::from(now.lamps[0].at_rel_m.x) + camera.x - drift.x;
        assert!(x.abs() < 3_000.0, "{x}");
    }

    #[test]
    fn a_sky_without_storms_stays_dark() {
        let now = Lightning::at(&Storms::default(), 5.0, DVec2::ZERO, DVec3::ZERO, 0.0);
        assert_eq!(now, Lightning::default());
    }
}
