//! Pages of the camera and of the radar's view of the ground.

use super::canvas::Canvas;
use super::{AMBER, CYAN, DIM, GREEN, M_PER_NM, Rgb, WHITE};
use crate::avionics::{AvionicsState, GROUND_STEP_M, ScreenView, TextLine};
use crate::hud::HudState;
use crate::sensor::Picture;

/// Range of the ground pages if the pilot chose none, NM.
const RANGE_NM: f32 = 20.0;
/// Corner and width of the picture on the page.
const LEFT: f32 = 34.0;
const WIDE: f32 = 188.0;
/// Points of the picture along each side of the page.
const POINTS: usize = 94;

/// Brightness of a point after gain and level.
pub(crate) fn toned(v: u8, gain: f32, level: f32, inverted: bool) -> f32 {
    let v = f32::from(v) / 255.0;
    let v = if inverted { 1.0 - v } else { v };
    // Both rockers in the middle leave it as it is.
    ((v - 0.5) * (0.25 + 1.5 * gain) + level).clamp(0.0, 1.0)
}

/// What the camera for targets sees.
pub(super) fn sensor_page(
    c: &mut Canvas,
    a: &AvionicsState,
    v: &ScreenView,
    picture: Option<&Picture>,
) {
    let s = &a.sensor;
    let (mid, half) = (128.0, 0.5 * WIDE);
    if !s.state.as_str().is_empty() {
        c.text_mid(mid, 120.0, 11.0, AMBER, s.state.as_str());
        return;
    }
    if let Some(p) = picture {
        let ink = std::mem::replace(&mut c.ink, 1.0);
        let step = WIDE / POINTS as f32;
        let gain = (s.gain + v.tune.gain - 0.5).clamp(0.0, 1.0);
        for iy in 0..POINTS {
            for ix in 0..POINTS {
                let at = [ix, iy].map(|i| (i as f32 + 0.5) / POINTS as f32);
                let grey = 235.0 * toned(p.at(at[0], at[1]), gain, s.level, s.inverted);
                let rgb: Rgb = [grey as u8; 3];
                let [x, y] = [ix, iy].map(|i| LEFT + step * i as f32);
                c.fill(x, y, step, step, rgb);
            }
        }
        c.ink = ink;
    } else {
        c.rect(LEFT, LEFT, WIDE, WIDE, DIM);
    }
    for [x, y] in s.marks.iter().flatten() {
        let (x, y) = (LEFT + x * WIDE, LEFT + y * WIDE);
        for (p, q) in [
            ((0.0, -6.0), (6.0, 0.0)),
            ((6.0, 0.0), (0.0, 6.0)),
            ((0.0, 6.0), (-6.0, 0.0)),
            ((-6.0, 0.0), (0.0, -6.0)),
        ] {
            c.line(x + p.0, y + p.1, x + q.0, y + q.1, 1.4, CYAN);
        }
    }
    if s.onboard {
        c.text(40.0, 46.0, 9.0, GREEN, s.name.as_str());
        return;
    }
    for side in [-1.0, 1.0] {
        c.line(
            mid + side * 10.0,
            mid,
            mid + side * half * 0.6,
            mid,
            1.4,
            GREEN,
        );
        c.line(
            mid,
            mid + side * 10.0,
            mid,
            mid + side * half * 0.4,
            1.4,
            GREEN,
        );
    }
    if s.tracks {
        c.rect(mid - 9.0, mid - 9.0, 18.0, 18.0, WHITE);
    }
    c.text(40.0, 46.0, 9.0, GREEN, s.name.as_str());
    c.text(40.0, 212.0, 9.0, GREEN, &format!("{:.1}", s.fov_deg));
    let [right, up] = s.off_deg;
    c.text(150.0, 46.0, 9.0, GREEN, &format!("{right:+.0} {up:+.0}"));
    match s.laser_m {
        Some(m) => c.text(140.0, 212.0, 9.0, AMBER, &format!("L {:.1}", m / M_PER_NM)),
        None => c.text(140.0, 212.0, 9.0, DIM, "NO LASER"),
    }
}

/// What the recorder has written, the newest at the right edge.
pub(super) fn recorder_page(c: &mut Canvas, a: &AvionicsState) {
    let Some(r) = &a.recorder else {
        c.text_mid(128.0, 120.0, 11.0, DIM, "NO RECORDER");
        return;
    };
    let live = r.state.as_str() == "RECORDING";
    let col = if live { GREEN } else { AMBER };
    c.text(40.0, 46.0, 10.0, col, r.state.as_str());
    c.text(150.0, 46.0, 10.0, WHITE, r.name.as_str());
    let (x0, y0, w, h) = (56.0, 62.0, 160.0, 100.0);
    c.rect(x0, y0, w, h, DIM);
    let [low, high] = r.scale;
    let y_of = |v: f32| y0 + h * (1.0 - ((v - low) / (high - low)).clamp(0.0, 1.0));
    c.text(36.0, y0 + 8.0, 7.0, DIM, &format!("{high:.0}"));
    c.text(36.0, y0 + h, 7.0, DIM, &format!("{low:.0}"));
    if low < 0.0 {
        c.line(x0, y_of(0.0), x0 + w, y_of(0.0), 1.0, DIM);
    }
    let x_of = |k: usize| x0 + w * k as f32 / (r.trace.len() - 1) as f32;
    for (k, pair) in r.trace.windows(2).enumerate() {
        if let [Some(p), Some(q)] = pair {
            c.line(x_of(k), y_of(*p), x_of(k + 1), y_of(*q), 1.6, GREEN);
        }
    }
    for k in (0..r.marks.len()).filter(|&k| r.marks[k]) {
        c.line(x_of(k), y0, x_of(k), y0 + h, 1.2, WHITE);
    }
    match r.trace.iter().flatten().last() {
        Some(now) => c.text(56.0, 182.0, 12.0, WHITE, &format!("{now:.1}")),
        None => c.text(56.0, 182.0, 12.0, DIM, "NO DATA"),
    }
    let linked = r.link.as_str() == "GROUND LISTENS";
    let col = if linked { GREEN } else { AMBER };
    c.text(40.0, 206.0, 10.0, GREEN, &format!("CH {}", r.link_channel));
    c.text(92.0, 206.0, 10.0, col, r.link.as_str());
}

/// The ground as the radar paints it: bright where a slope faces the jet, dark
/// over water and behind hills. What moves is marked.
pub(super) fn ground_page(c: &mut Canvas, h: &HudState, a: &AvionicsState, v: &ScreenView) {
    const COLUMNS: usize = 48;
    const ROWS: usize = 48;
    let (x0, y0, wide, high) = (50.0, 222.0, 172.0, 180.0);
    let range_m = v.range_nm.unwrap_or(RANGE_NM) * M_PER_NM;
    let gain = 0.4 + 1.2 * v.tune.gain;
    let moving_only = a.radar.moving.iter().flatten().next().is_some();
    if let Some(g) = &a.ground {
        for i in 0..COLUMNS {
            let across = (i as f32 + 0.5) / COLUMNS as f32 * 2.0 - 1.0;
            let bearing = h.heading_deg.to_radians() + across * 60f32.to_radians();
            let (s, k) = bearing.sin_cos();
            let mut steepest = f32::NEG_INFINITY;
            let mut last_m = None;
            for j in 0..ROWS {
                let far = (j as f32 + 0.5) / ROWS as f32 * range_m;
                let Some((row, column)) = g.cell_at([far * k + g.off_m[0], far * s + g.off_m[1]])
                else {
                    continue;
                };
                let height_m = f32::from(g.cells[row][column]) * GROUND_STEP_M;
                let steep = (height_m - h.altitude_m) / far;
                let rise = height_m - last_m.unwrap_or(height_m);
                last_m = Some(height_m);
                let hidden = steep < steepest;
                steepest = steepest.max(steep);
                if hidden || height_m <= 0.0 {
                    continue;
                }
                let echo = (0.25 + rise / (0.06 * range_m)).clamp(0.08, 1.0) * gain;
                let dim = if moving_only { 0.4 } else { 1.0 };
                let rgb = [50.0, 210.0, 90.0].map(|v| (v * echo * dim).min(255.0) as u8);
                let (w, t) = (wide / COLUMNS as f32, high / ROWS as f32);
                c.fill(x0 + w * i as f32, y0 - t * (j + 1) as f32, w, t, rgb);
            }
        }
    }
    for [bearing_rad, far_m] in a.radar.moving.iter().flatten() {
        let share = bearing_rad.to_degrees() / 60.0;
        if share.abs() > 1.0 || *far_m > range_m {
            continue;
        }
        let (x, y) = (x0 + 0.5 * wide * (1.0 + share), y0 - high * far_m / range_m);
        c.fill(x - 4.0, y - 4.0, 8.0, 8.0, WHITE);
    }
    c.rect(x0, y0 - high, wide, high, DIM);
    c.text(
        4.0,
        62.0,
        11.0,
        GREEN,
        &format!("{:.0}", range_m / M_PER_NM),
    );
    c.text(4.0, 80.0, 9.0, GREEN, a.radar.state.as_str());
}

/// Dispenser and jammer below the threats.
pub(super) fn defence_lines(c: &mut Canvas, a: &AvionicsState) {
    let d = &a.defence;
    c.text(26.0, 212.0, 9.0, GREEN, d.dispenser.as_str());
    // The unarmed jet has no dispenser.
    if d.dispenser != TextLine::default() {
        c.text(26.0, 197.0, 9.0, GREEN, &format!("FLR {}", a.stores.flares));
    }
    let col = if d.jammer.as_str() == "JAM SENDS" {
        AMBER
    } else {
        GREEN
    };
    c.text(172.0, 212.0, 9.0, col, d.jammer.as_str());
}
