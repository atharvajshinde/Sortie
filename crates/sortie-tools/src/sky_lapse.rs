//! `sky-lapse`: one view from late afternoon until night in small steps of the sun,
//! checking that the picture never jumps (docs/sky-plan.md, S2).

use glam::DVec3;
use sortie_core::sky_state::{HalfDay, SkyClock, SkyState, StartTime};
use sortie_core::sun::Place;
use sortie_gl::RgbaImage;
use sortie_render::QualityTier;
use sortie_render::camera::{CameraBasis, direction};
use sortie_render::capture;
use sortie_render::scene::{Scene, TestScene};

use crate::args::SkyViewsArgs;
use crate::harness::{Harness, HarnessError};
use crate::sky_views::{SPOT_XZ_M, blit};

/// The Sierra map's place (data/terrain/sierra/terrain.ron).
const PLACE: Place = Place {
    latitude_deg: 36.72,
    longitude_deg: -118.16,
    utc_offset_h: -8.0,
};
/// Time between frames: the sun crosses a tenth of a degree.
const FRAME_S: f64 = 24.0;
/// Sun heights at the start and the end. Higher up, little changes.
const START_DEG: f64 = 20.0;
const END_DEG: f64 = -9.0;
/// The picture is judged in blocks this wide, so that a small area cannot
/// jump unseen.
const BLOCK_PX: usize = 20;
/// Moments of fast change that are played again in short steps.
const REPLAYS: usize = 3;
/// The short step, and how long before the moment a replay starts: long
/// enough for every table and shadow map to be replaced at least once.
const FINE_S: f64 = 4.0;
const LEAD_S: f64 = 480.0;
/// Largest change of any block's mean over one short step, in display
/// levels, that still counts as smooth.
const MAX_STEP: f32 = 2.0;
/// Share of the change over a whole frame that one short step may make up
/// where the light changes faster than that. An even change has a sixth, a
/// jump nearly all of it.
const MAX_SHARE: f32 = 0.4;
/// Pictures on the contact sheet.
const SHEET_COLUMNS: usize = 5;
const SHEET_ROWS: usize = 5;

/// Mean of each block and colour channel.
fn blocks(img: &RgbaImage) -> Vec<f32> {
    let (w, h) = (img.width as usize, img.height as usize);
    let mut out = Vec::new();
    for y in (0..h).step_by(BLOCK_PX) {
        for x in (0..w).step_by(BLOCK_PX) {
            let (x1, y1) = ((x + BLOCK_PX).min(w), (y + BLOCK_PX).min(h));
            let mut sum = [0u32; 3];
            for py in y..y1 {
                for px in x..x1 {
                    for (c, s) in sum.iter_mut().enumerate() {
                        *s += u32::from(img.pixels[(py * w + px) * 4 + c]);
                    }
                }
            }
            let n = ((x1 - x) * (y1 - y)) as f32;
            out.extend(sum.map(|s| s as f32 / n));
        }
    }
    out
}

/// The largest change between two frames in a row.
#[derive(Debug, Clone, Copy)]
struct Change {
    at_s: f64,
    sun_deg: f64,
    levels: f32,
}

/// The view, the day and the last frame drawn.
struct Lapse {
    harness: Harness,
    frame: Scene,
    start: SkyClock,
    tier: QualityTier,
    last: Option<(Vec<f32>, RgbaImage)>,
}

impl Lapse {
    /// Draws the view `at_s` seconds into the lapse. Returns the picture, the
    /// one before it, and the mean and largest change of a block.
    #[allow(clippy::type_complexity)]
    fn step(
        &mut self,
        at_s: f64,
    ) -> Result<(RgbaImage, Option<(RgbaImage, f32, Change)>), HarnessError> {
        let sun = self.start.sun(at_s);
        self.frame.view.sun_dir = direction(sun.azimuth_rad as f32, sun.elevation_rad as f32);
        let image = self
            .harness
            .render_frame(TestScene::Terrain, self.tier, &self.frame)?;
        let now = blocks(&image);
        let change = self.last.take().map(|(before, picture)| {
            let changes = || now.iter().zip(&before).map(|(a, b)| (a - b).abs());
            let mean = changes().sum::<f32>() / now.len() as f32;
            let change = Change {
                at_s,
                sun_deg: sun.elevation_rad.to_degrees(),
                levels: changes().fold(0.0, f32::max),
            };
            (picture, mean, change)
        });
        self.last = Some((now, image.clone()));
        Ok((image, change))
    }
}

/// Renders the lapse into a contact sheet and a table of changes, then plays
/// the moments of fastest change again in short steps: a smooth change gets
/// smaller with the step, a jump does not. Returns false if there is a jump,
/// and saves the frames either side of the largest change.
pub fn run(a: &SkyViewsArgs) -> Result<bool, HarnessError> {
    let r = &a.render;
    let tier = a.tier.name();
    let mut frame = TestScene::Terrain.frame(r.time_s, r.width, r.height);
    // Up the valley side towards the crest, with the evening sun in view.
    frame.camera_pos_m = DVec3::new(SPOT_XZ_M[0], 2_600.0, SPOT_XZ_M[1]);
    frame.view.camera_altitude_m = 2_600.0;
    frame.view.camera = CameraBasis::from_heading_pitch(285f32.to_radians(), 4f32.to_radians());
    frame.view.vertical_fov_rad = 70f32.to_radians();
    let day = SkyState::default();
    let evening = |elevation_deg| {
        let half = HalfDay::Evening;
        let time = StartTime::SunAt {
            elevation_deg,
            half,
        };
        SkyState { time, ..day }.at(PLACE)
    };
    let start = evening(START_DEG);
    let end = evening(END_DEG);
    let mut lapse = Lapse {
        harness: Harness::new(r.api, r.width, r.height)?,
        frame,
        start,
        tier: a.tier,
        last: None,
    };

    let frames = ((end.local_time_s(0.0) - start.local_time_s(0.0)) / FRAME_S) as usize;
    let (w, h) = (r.width as usize, r.height as usize);
    let shown = SHEET_COLUMNS * SHEET_ROWS;
    let mut sheet = RgbaImage {
        width: (w * SHEET_COLUMNS) as u32,
        height: (h * SHEET_ROWS) as u32,
        pixels: vec![0; w * h * shown * 4],
    };
    let mut table =
        String::from("local_time_h,sun_elevation_deg,mean_change,largest_block_change\n");
    let mut fast: Vec<Change> = Vec::new();
    let mut placed = 0;
    for i in 0..=frames {
        let at_s = i as f64 * FRAME_S;
        let (image, change) = lapse.step(at_s)?;
        if let Some((_, mean, c)) = change {
            table += &format!(
                "{:.4},{:.2},{mean:.3},{:.2}\n",
                start.local_time_s(at_s) / 3_600.0,
                c.sun_deg,
                c.levels
            );
            fast.push(c);
        }
        let part = placed as f64 / (shown - 1) as f64;
        if placed < shown && i as f64 >= (part * frames as f64).floor() {
            let (x, y) = (placed % SHEET_COLUMNS * w, placed / SHEET_COLUMNS * h);
            blit(&mut sheet, &image, x, y);
            placed += 1;
        }
    }
    let path = r.out_dir.join(format!("lapse-{tier}.png"));
    capture::write_png(&path, &sheet)?;
    let csv = r.out_dir.join(format!("lapse-{tier}.csv"));
    if let Err(e) = std::fs::write(&csv, table) {
        tracing::warn!("cannot write {}: {e}", csv.display());
    }

    let mut worst: Option<(Change, [RgbaImage; 2])> = None;
    let mut ok = true;
    for coarse in fastest(fast) {
        // A far-off sun first, so that nothing is left from the last replay.
        lapse.step(-4.0 * 3_600.0)?;
        lapse.last = None;
        let mut largest = 0.0f32;
        for k in 0..=((LEAD_S + FRAME_S) / FINE_S) as usize {
            let at_s = coarse.at_s - FRAME_S - LEAD_S + k as f64 * FINE_S;
            let (image, change) = lapse.step(at_s)?;
            let Some((before, _, c)) = change else {
                continue;
            };
            largest = largest.max(c.levels);
            if worst.as_ref().is_none_or(|(w, _)| c.levels > w.levels) {
                worst = Some((c, [before, image]));
            }
        }
        ok &= largest <= MAX_STEP.max(MAX_SHARE * coarse.levels);
        tracing::info!(
            "sun at {:.1} deg: {:.2} levels in {FRAME_S} s, at most {largest:.2} in {FINE_S} s",
            coarse.sun_deg,
            coarse.levels
        );
    }
    let Some((worst, pictures)) = worst else {
        return Ok(true);
    };
    for (image, when) in pictures.iter().zip(["before", "after"]) {
        capture::write_png(&r.out_dir.join(format!("lapse-{tier}-{when}.png")), image)?;
    }
    tracing::info!(
        "{} {tier}: {frames} frames, then at most {:.2} levels in {FINE_S} s with the sun at {:.2} deg (limit {MAX_STEP}, or {MAX_SHARE} of the change in {FRAME_S} s) -> {}",
        if ok { "smooth" } else { "JUMP" },
        worst.levels,
        worst.sun_deg,
        path.display()
    );
    Ok(ok)
}

/// The largest changes, no two within the time that one replay covers.
fn fastest(mut changes: Vec<Change>) -> Vec<Change> {
    changes.sort_by(|a, b| b.levels.total_cmp(&a.levels));
    let mut out: Vec<Change> = Vec::new();
    for c in changes {
        if out.len() == REPLAYS {
            break;
        }
        if out.iter().all(|o| (o.at_s - c.at_s).abs() > LEAD_S) {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_means_cover_the_whole_picture() {
        let mut img = RgbaImage {
            width: 50,
            height: 30,
            pixels: vec![100; 50 * 30 * 4],
        };
        let before = blocks(&img);
        assert_eq!(before.len(), 3 * 2 * 3);
        assert!(before.iter().all(|&v| v == 100.0));
        // A change in the last, partial block shows up in full.
        for y in 20..30 {
            for x in 40..50 {
                img.pixels[(y * 50 + x) * 4] = 110;
            }
        }
        let after = blocks(&img);
        assert_eq!(after[15] - before[15], 10.0);
    }

    #[test]
    fn replays_are_the_largest_changes_and_kept_apart() {
        let c = |at_s, levels| Change {
            at_s,
            sun_deg: 0.0,
            levels,
        };
        let picked = fastest(vec![c(0.0, 1.0), c(24.0, 9.0), c(48.0, 8.0), c(900.0, 3.0)]);
        let at: Vec<f64> = picked.iter().map(|c| c.at_s).collect();
        assert_eq!(at, [24.0, 900.0]);
    }
}
