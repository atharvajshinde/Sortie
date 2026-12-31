//! `jet-views --check-lods`: do the simplified far models still look like
//! the full one? Compares outline and colour from several sides.

use sortie_gl::RgbaImage;
use sortie_render::aircraft::AircraftAnim;
use sortie_render::scene::TestScene;

use crate::args::JetViewsArgs;
use crate::harness::{Harness, HarnessError};
use crate::jet_views::{VIEWS, place_camera};

const SIDES: [&str; 5] = ["quarter", "rear-quarter", "side", "top", "below"];
/// Side of the squares whose mean colours are compared, pixels.
const CELL: usize = 12;
/// A pixel belongs to the jet when it differs this much from the empty scene.
const MASK_THRESHOLD: u8 = 2;
/// Least outline overlap (shared area over total area) for LOD1, 2 and 3.
const MIN_OVERLAP: [f64; 3] = [0.96, 0.94, 0.86];
/// Largest mean colour difference over the squares, 0 to 255. LOD3 is loose
/// because its canopy is dark instead of clear. The differences scale with
/// the strength of the sunlight, so the limits belong to the current sky.
const MAX_COLOUR: [f64; 3] = [4.0, 11.0, 18.0];

/// Renders LOD0 to LOD3 and reports whether every far model stays close.
pub fn run(a: &JetViewsArgs) -> Result<bool, HarnessError> {
    let r = &a.render;
    let mut harness = Harness::new(r.api, r.width, r.height)?;
    harness.set_aircraft(&a.aircraft);
    let scene = TestScene::AircraftChase;
    let base = scene.frame(r.time_s, r.width, r.height);
    let mut ok = true;
    for view in VIEWS.iter().filter(|v| SIDES.contains(&v.name)) {
        let mut frame = base.clone();
        frame.hud = None;
        frame.aircraft.truncate(1);
        place_camera(&mut frame, view);
        let mut empty = frame.clone();
        empty.aircraft.clear();
        let empty = harness.render_frame(scene, a.tier, &empty)?;
        let mut full = None;
        for lod in 0..4 {
            if let Some(jet) = frame.aircraft.first_mut() {
                jet.anim = AircraftAnim::default();
                jet.forced_lod = Some(lod);
            }
            let image = harness.render_frame(scene, a.tier, &frame)?;
            let mask = mask(&image, &empty);
            let Some((full_image, full_mask)) = &full else {
                full = Some((image, mask));
                continue;
            };
            let overlap = overlap(full_mask, &mask);
            let colour = colour_difference(full_image, full_mask, &image, &mask);
            let pass = overlap >= MIN_OVERLAP[lod - 1] && colour <= MAX_COLOUR[lod - 1];
            ok &= pass;
            tracing::info!(
                "{} {} LOD{lod}: outline overlap {overlap:.3}, colour difference {colour:.1}: {}",
                a.tier.name(),
                view.name,
                if pass { "ok" } else { "FAIL" }
            );
        }
    }
    Ok(ok)
}

fn mask(image: &RgbaImage, empty: &RgbaImage) -> Vec<bool> {
    let (a, b) = (
        image.pixels.as_chunks::<4>().0,
        empty.pixels.as_chunks::<4>().0,
    );
    a.iter()
        .zip(b)
        .map(|(p, q)| (0..3).any(|c| p[c].abs_diff(q[c]) > MASK_THRESHOLD))
        .collect()
}

fn overlap(a: &[bool], b: &[bool]) -> f64 {
    let both = a.iter().zip(b).filter(|(x, y)| **x && **y).count();
    let any = a.iter().zip(b).filter(|(x, y)| **x || **y).count();
    both as f64 / any.max(1) as f64
}

/// Mean difference of the squares' average colours, over the squares that
/// both outlines at least half fill.
fn colour_difference(a: &RgbaImage, mask_a: &[bool], b: &RgbaImage, mask_b: &[bool]) -> f64 {
    let (w, h) = (a.width as usize, a.height as usize);
    let average = |image: &RgbaImage, mask: &[bool], x0: usize, y0: usize| {
        let px = image.pixels.as_chunks::<4>().0;
        let (mut sum, mut n) = ([0.0f64; 3], 0usize);
        for i in (y0..y0 + CELL).flat_map(|y| (x0..x0 + CELL).map(move |x| y * w + x)) {
            if mask[i] {
                n += 1;
                for (s, v) in sum.iter_mut().zip(px[i]) {
                    *s += f64::from(v);
                }
            }
        }
        (2 * n >= CELL * CELL).then(|| sum.map(|s| s / n as f64))
    };
    let (mut total, mut cells) = (0.0, 0usize);
    for y in (0..h.saturating_sub(CELL - 1)).step_by(CELL) {
        for x in (0..w.saturating_sub(CELL - 1)).step_by(CELL) {
            if let (Some(p), Some(q)) = (average(a, mask_a, x, y), average(b, mask_b, x, y)) {
                total += (0..3).map(|c| (p[c] - q[c]).abs()).sum::<f64>() / 3.0;
                cells += 1;
            }
        }
    }
    total / cells.max(1) as f64
}
