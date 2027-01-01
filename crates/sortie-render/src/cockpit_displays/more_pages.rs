//! Fuel, flight controls, situation, map and the pages that are lists.

use sortie_assets::displays::{PAD, PAD_STEP, pad_middle};

use super::canvas::Canvas;
use super::pages::flow_pph;
use super::{AMBER, CYAN, DIM, GREEN, M_PER_NM, PAGE, RED, Rgb, WHITE};
use crate::avionics::{AvionicsState, EntryReadout, GROUND_STEP_M, ScreenView, TextBlock};
use crate::cockpit_dials::LB_PER_KG;
use crate::hud::HudState;

/// Range of the situation and the map until the pilot chooses another, NM.
const RANGE_NM: f32 = 20.0;
/// Lines that are done with.
const QUIET: Rgb = [52, 176, 92];
/// Lines of a list that fit on a screen.
const LINES_SHOWN: usize = 8;

/// What is set, above the keys that set it.
pub(super) fn entry_page(c: &mut Canvas, e: &EntryReadout) {
    for (i, line) in e.lines.lines().enumerate() {
        // The line that the digits go to.
        let col = if line.starts_with('>') { WHITE } else { GREEN };
        c.text(20.0, 28.0 + 15.0 * i as f32, 9.0, col, line);
    }
    let [w, h] = PAD_STEP.map(|s| s * PAGE - 4.0);
    for (i, key) in PAD.iter().enumerate() {
        let [x, y] = pad_middle(i).map(|s| s * PAGE);
        let col = if e.lit >> i & 1 != 0 { WHITE } else { GREEN };
        c.rect(
            x - 0.5 * w,
            y - 0.5 * h,
            w,
            h,
            if col == WHITE { WHITE } else { DIM },
        );
        let cap = if key.label.len() == 1 { 13.0 } else { 9.0 };
        c.text_mid(x, y, cap, col, key.label);
    }
}

/// Every tank with what is in it.
pub(super) fn fuel_page(c: &mut Canvas, h: &HudState, a: &AvionicsState) {
    c.text_mid(128.0, 24.0, 11.0, GREEN, "FUEL LB");
    let mut y = 46.0;
    for t in a.tanks.iter().flatten() {
        c.text(34.0, y, 9.0, GREEN, t.name.as_str());
        let share = (t.kg / t.full_kg.max(1.0)).clamp(0.0, 1.0);
        c.rect(120.0, y - 9.0, 58.0, 10.0, DIM);
        let low = if share < 0.1 { AMBER } else { GREEN };
        c.fill(121.0, y - 8.0, 56.0 * share, 8.0, low);
        c.text(184.0, y, 9.0, GREEN, &format!("{:5.0}", t.kg * LB_PER_KG));
        y += 16.0;
    }
    let low = if a.lamps.fuel_low { AMBER } else { GREEN };
    let total = h.fuel_kg * LB_PER_KG;
    c.text(34.0, 210.0, 10.0, low, &format!("TOTAL {total:5.0}"));
    let pph = flow_pph(a);
    if pph > 1.0 {
        let minutes = (total / pph * 60.0).min(999.0);
        c.text(34.0, 226.0, 10.0, GREEN, &format!("FLOW {pph:5.0} PPH"));
        c.text(172.0, 210.0, 10.0, GREEN, &format!("{minutes:3.0} MIN"));
    }
}

/// Where the surfaces stand and what the flight computer does.
pub(super) fn controls_page(c: &mut Canvas, h: &HudState, a: &AvionicsState) {
    let s = &a.surfaces;
    let sheet = |c: &mut Canvas, x: f32, y: f32, name: &str, deg: f32, most: f32| {
        c.text_mid(x, y - 30.0, 8.0, GREEN, name);
        c.line(x, y - 20.0, x, y + 20.0, 1.2, DIM);
        c.line(x - 5.0, y, x + 5.0, y, 1.2, DIM);
        let at = y + 20.0 * (deg / most).clamp(-1.0, 1.0);
        c.line(x - 9.0, at, x + 9.0, at, 3.0, GREEN);
        c.text_mid(
            x,
            y + 32.0,
            9.0,
            GREEN,
            &format!("{:+.0}", deg.round() + 0.0),
        );
    };
    let [slat, flap_l, flap_r, stab_l, stab_r] = s.edges_deg;
    sheet(c, 60.0, 58.0, "LEF", slat, 30.0);
    sheet(c, 106.0, 58.0, "L FLP", flap_l, 30.0);
    sheet(c, 152.0, 58.0, "R FLP", flap_r, 30.0);
    sheet(c, 198.0, 58.0, "BRAKE", s.brake_deg, 60.0);
    sheet(c, 60.0, 142.0, "L STB", stab_l, 30.0);
    sheet(c, 106.0, 142.0, "R STB", stab_r, 30.0);
    // The rudder goes sideways.
    c.text_mid(175.0, 112.0, 8.0, GREEN, "RUDDER");
    c.line(145.0, 142.0, 205.0, 142.0, 1.2, DIM);
    let at = 175.0 - s.rudder_deg.clamp(-30.0, 30.0);
    c.line(at, 133.0, at, 151.0, 3.0, GREEN);
    let deg = s.rudder_deg.round() + 0.0;
    c.text_mid(175.0, 174.0, 9.0, GREEN, &format!("{deg:+.0}"));
    let [pitch, roll, yaw] = s.trim;
    let trim = format!("TRIM P{pitch:+.0} R{roll:+.0} Y{yaw:+.0}");
    c.text(34.0, 200.0, 10.0, GREEN, &trim);
    let (law, col) = match a.systems.controls {
        Some((text, true)) => (text, AMBER),
        Some((text, false)) => (text, CYAN),
        None if h.fbw_normal => ("LAW NORM", GREEN),
        None => ("LAW DIRECT", AMBER),
    };
    c.text(34.0, 222.0, 10.0, col, law);
}

/// A point near the jet, `[north, east]` metres, on a page with the nose up.
fn seen(h: &HudState, [north, east]: [f32; 2], px_per_m: f32) -> (f32, f32) {
    let (s, k) = h.heading_deg.to_radians().sin_cos();
    (
        (east * k - north * s) * px_per_m,
        -(north * k + east * s) * px_per_m,
    )
}

/// The steerpoints, and lines between those of the mission.
fn route(c: &mut Canvas, h: &HudState, a: &AvionicsState, mid: (f32, f32), r: f32, px: f32) {
    for p in a.situation.points.iter().flatten() {
        let (x, y) = seen(h, p.at_m, px);
        if x.hypot(y) > r {
            continue;
        }
        let (x, y) = (mid.0 + x, mid.1 + y);
        let col = if p.chosen { WHITE } else { GREEN };
        c.circle(x, y, 4.0, 1.6, col);
        if p.chosen {
            c.circle(x, y, 8.0, 1.4, col);
        }
        c.text(x + 8.0, y - 4.0, 7.0, col, p.label.as_str());
    }
}

/// Compass with the nose up, steerpoints, chosen heading and course, beacons.
pub(super) fn situation_page(c: &mut Canvas, h: &HudState, a: &AvionicsState, v: &ScreenView) {
    let (mid, r) = ((128.0, 138.0), 82.0);
    let range = v.range_nm.unwrap_or(RANGE_NM);
    let on_rose = |deg: f32, r: f32| {
        let (s, k) = (deg - h.heading_deg).to_radians().sin_cos();
        (mid.0 + s * r, mid.1 - k * r)
    };
    let n = &a.situation;
    c.circle(mid.0, mid.1, r, 1.4, GREEN);
    for i in 0..36 {
        let deg = i as f32 * 10.0;
        let ((x0, y0), (x1, y1)) = (on_rose(deg, r), on_rose(deg, r - 5.0));
        c.line(x0, y0, x1, y1, 1.2, GREEN);
        if i % 9 == 0 {
            let (x, y) = on_rose(deg, r - 14.0);
            c.text_mid(x, y, 9.0, GREEN, ["N", "E", "S", "W"][i / 9]);
        }
    }
    c.line(mid.0, mid.1 - r - 8.0, mid.0, mid.1 - r, 2.4, WHITE);
    if let Some(deg) = n.heading_set_deg {
        for side in [-3.0, 3.0] {
            let ((x0, y0), (x1, y1)) = (on_rose(deg + side, r), on_rose(deg + side, r + 8.0));
            c.line(x0, y0, x1, y1, 2.6, CYAN);
        }
    }
    if let Some(deg) = n.course_deg {
        // The needle in halves; the middle moves to the side by the error.
        for part in [-1.0, 1.0] {
            let ((x0, y0), (x1, y1)) = (on_rose(deg, r * part), on_rose(deg, r * part * 0.5));
            c.line(x0, y0, x1, y1, 2.2, CYAN);
        }
        let ((hx, hy), (l, m)) = (
            on_rose(deg, r * 0.86),
            (on_rose(deg - 5.0, r * 0.74), on_rose(deg + 5.0, r * 0.74)),
        );
        c.line(hx, hy, l.0, l.1, 2.2, CYAN);
        c.line(hx, hy, m.0, m.1, 2.2, CYAN);
        let (sx, sy) = on_rose(deg + 90.0, r * 0.4 * n.deviation.clamp(-1.0, 1.0));
        let (dx, dy) = (sx - mid.0, sy - mid.1);
        let ((x0, y0), (x1, y1)) = (on_rose(deg, r * 0.46), on_rose(deg, -r * 0.46));
        c.line(x0 + dx, y0 + dy, x1 + dx, y1 + dy, 2.2, CYAN);
    }
    if let Some(p) = &h.steerpoint {
        let ((x, y), (l, m)) = (
            on_rose(p.bearing_deg, r - 1.0),
            (
                on_rose(p.bearing_deg - 5.0, r + 10.0),
                on_rose(p.bearing_deg + 5.0, r + 10.0),
            ),
        );
        c.line(x, y, l.0, l.1, 1.8, WHITE);
        c.line(x, y, m.0, m.1, 1.8, WHITE);
        c.text(34.0, 35.0, 9.0, WHITE, p.label.as_str());
        let text = format!("{:03.0}/{:.1}", p.bearing_deg, p.distance_m / M_PER_NM);
        c.text(34.0, 47.0, 9.0, WHITE, &text);
    }
    if let Some((bearing, distance_m)) = n.tacan {
        c.text(172.0, 35.0, 9.0, GREEN, "TCN");
        let text = format!("{bearing:03.0}/{:.1}", distance_m / M_PER_NM);
        c.text(172.0, 47.0, 9.0, GREEN, &text);
    }
    if !v.declutter {
        route(c, h, a, mid, r - 8.0, r / (range * M_PER_NM));
    }
    own_ship(c, mid);
    c.text(4.0, 66.0, 9.0, GREEN, &format!("{range:.0}"));
}

fn own_ship(c: &mut Canvas, (x, y): (f32, f32)) {
    c.line(x, y - 7.0, x, y + 7.0, 2.0, WHITE);
    c.line(x - 7.0, y, x + 7.0, y, 2.0, WHITE);
    c.line(x - 3.0, y + 7.0, x + 3.0, y + 7.0, 2.0, WHITE);
}

/// Colour of ground at this height for a jet at `own_m`: water, low, and what
/// is as high as the jet.
fn ground_colour(height_m: f32, own_m: f32, gain: f32) -> Rgb {
    let part = |rgb: Rgb, k: f32| rgb.map(|v| (f32::from(v) * k * gain).min(255.0) as u8);
    if height_m <= 0.0 {
        return part([14, 40, 70], 1.0);
    }
    let k = 0.35 + 0.65 * (height_m / 3_000.0).min(1.0);
    if height_m > own_m {
        part(RED, 0.6)
    } else if height_m > own_m - 150.0 {
        part(AMBER, 0.6)
    } else {
        part([60, 104, 58], k)
    }
}

/// The ground round the jet with the nose up.
pub(super) fn map_page(c: &mut Canvas, h: &HudState, a: &AvionicsState, v: &ScreenView) {
    let (mid, half) = ((128.0, 128.0), 92.0);
    let range = v.range_nm.unwrap_or(RANGE_NM);
    let m_per_px = range * M_PER_NM / half;
    if let Some(g) = &a.ground {
        let (s, k) = h.heading_deg.to_radians().sin_cos();
        let gain = 0.5 + v.tune.gain;
        // Every place on the page takes one of these.
        let colours = g.cells.map(|row| {
            row.map(|cell| ground_colour(f32::from(cell) * GROUND_STEP_M, h.altitude_m, gain))
        });
        // Two units of the page at a time.
        for iy in -46..46 {
            for ix in -46..46 {
                let (x, y) = (2.0 * ix as f32 + 1.0, 2.0 * iy as f32 + 1.0);
                let (ahead, right) = (-y * m_per_px, x * m_per_px);
                let north = ahead * k - right * s + g.off_m[0];
                let east = ahead * s + right * k + g.off_m[1];
                let Some((row, column)) = g.cell_at([north, east]) else {
                    continue;
                };
                c.fill(
                    mid.0 + x - 1.0,
                    mid.1 + y - 1.0,
                    2.0,
                    2.0,
                    colours[row][column],
                );
            }
        }
    } else {
        c.text_mid(128.0, 100.0, 10.0, DIM, "NO MAP");
    }
    c.rect(mid.0 - half, mid.1 - half, 2.0 * half, 2.0 * half, DIM);
    if !v.declutter {
        c.circle(mid.0, mid.1, 0.5 * half, 1.0, GREEN);
        route(c, h, a, mid, half - 6.0, 1.0 / m_per_px);
    }
    own_ship(c, mid);
    c.text(4.0, 66.0, 9.0, GREEN, &format!("{range:.0}"));
}

/// A list, from the line to which the pilot has moved it.
pub(super) fn list_page<const N: usize>(
    c: &mut Canvas,
    title: &str,
    list: &TextBlock<N>,
    v: &ScreenView,
) {
    c.text_mid(128.0, 26.0, 11.0, GREEN, title);
    let count = list.lines().filter(|l| !l.is_empty()).count();
    let from = usize::from(v.from).min(count.saturating_sub(LINES_SHOWN));
    for (i, line) in list.lines().skip(from).take(LINES_SHOWN).enumerate() {
        // A mark at the front gives the colour.
        let (col, text) = match line.split_at_checked(1) {
            Some(("!", rest)) => (AMBER, rest),
            Some((">", rest)) => (WHITE, rest),
            Some(("-", rest)) => (QUIET, rest),
            _ => (GREEN, line),
        };
        c.text(34.0, 52.0 + 22.0 * i as f32, 9.0, col, text);
    }
    if count > from + LINES_SHOWN {
        c.text_mid(128.0, 230.0, 8.0, QUIET, "MORE");
    }
}

/// Labels beside the buttons, and a box round that of the page.
pub(super) fn button_labels(c: &mut Canvas, v: &ScreenView) {
    for (i, label) in v.labels.iter().enumerate() {
        let text = label.as_str();
        if text.is_empty() {
            continue;
        }
        let along = 40.0 + 44.0 * (i % 5) as f32;
        let wide = 5.6 * 1.5 * text.len() as f32;
        let (x, y) = match i / 5 {
            0 => (along, 12.0),
            1 => (252.0 - 0.5 * wide, along),
            2 => (256.0 - along, 244.0),
            _ => (4.0 + 0.5 * wide, 256.0 - along),
        };
        c.text_mid(x, y, 9.0, GREEN, text);
        if v.boxed == Some(i as u8) {
            c.rect(x - 19.0, y - 8.0, 38.0, 16.0, GREEN);
        }
    }
}
