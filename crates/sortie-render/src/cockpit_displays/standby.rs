//! The two small standby screens above the main displays of a glass cockpit:
//! flight on the left, engine and fuel on the right. They run from the battery.

use super::canvas::Canvas;
use super::pages::{flow_pph, whole};
use super::{AMBER, CYAN, DIM, GREEN, RED, Rgb, WHITE};
use crate::avionics::AvionicsState;
use crate::cockpit_dials::{FT_PER_M, LB_PER_KG};
use crate::hud::HudState;

const SKY: Rgb = [58, 138, 196];
const EARTH: Rgb = [150, 66, 30];

/// Attitude ball between a speed and a height scale, as on a screen of
/// [`STANDBY_PX`](super::STANDBY_PX) pixels.
pub(super) fn flight_page(c: &mut Canvas, h: &HudState) {
    const MID: [f32; 2] = [80.0, 84.0];
    const R: f32 = 38.0;
    const PX_PER_DEG: f32 = 1.4;
    let pitch = h.pitch_rad.to_degrees();
    let (s, k) = h.roll_rad.sin_cos();
    // Right and down on the ball, seen from a place on the screen.
    let turned = |x: f32, y: f32| (x * k + y * s, y * k - x * s);
    let reach = R as i32 + 1;
    for y in -reach..=reach {
        for x in -reach..=reach {
            let (fx, fy) = (x as f32, y as f32);
            let cover = (R - fx.hypot(fy) + 0.5).clamp(0.0, 1.0);
            let below = turned(fx, fy).1 - pitch * PX_PER_DEG;
            let (px, py) = (MID[0] as i32 + x, MID[1] as i32 + y);
            c.blend(px, py, SKY, cover);
            c.blend(px, py, EARTH, cover * (below + 0.5).clamp(0.0, 1.0));
        }
    }
    // Ladder: each rung where the ball shows that pitch.
    for step in -9_i16..=9 {
        let deg = f32::from(step) * 10.0;
        let y = (pitch - deg) * PX_PER_DEG;
        if y.abs() > R - 9.0 {
            continue;
        }
        let half = if step == 0 { 34.0 } else { 11.0 };
        let half = f32::min(half, (R * R - y * y).sqrt() - 2.0);
        let at = |x: f32| (MID[0] + x * k - y * s, MID[1] + y * k + x * s);
        let ((x0, y0), (x1, y1)) = (at(-half), at(half));
        c.line(x0, y0, x1, y1, 1.2, WHITE);
    }
    // The jet itself stands still.
    for side in [-1.0, 1.0] {
        let x = MID[0] + side * 9.0;
        c.line(x, MID[1], x + side * 15.0, MID[1], 2.4, AMBER);
    }
    c.fill(MID[0] - 1.5, MID[1] - 1.5, 3.0, 3.0, AMBER);

    let heading = h.heading_deg.rem_euclid(360.0).floor();
    c.text_mid(MID[0], 16.0, 11.0, GREEN, &format!("{heading:03.0}"));
    c.rect(60.0, 7.0, 40.0, 18.0, DIM);
    for (x, name, value) in [
        (20.0, "KT", h.cas_kt),
        (140.0, "FT", h.altitude_m * FT_PER_M),
    ] {
        c.rect(x - 19.0, 74.0, 38.0, 20.0, GREEN);
        c.text_mid(x, 84.0, 9.0, WHITE, &format!("{value:.0}"));
        c.text_mid(x, 64.0, 8.0, GREEN, name);
    }
    c.text(4.0, 150.0, 9.0, GREEN, &format!("M {:4.2}", h.mach));
    let aoa = whole(h.alpha_rad.to_degrees());
    c.text_mid(84.0, 146.0, 9.0, GREEN, &format!("AOA {aoa:.0}"));
    c.text(118.0, 150.0, 9.0, GREEN, &format!("G {:3.1}", h.nz_g));
}

/// Bars for the engine, numbers for the fuel.
pub(super) fn engine_page(c: &mut Canvas, h: &HudState, a: &AvionicsState) {
    let Some(e) = a.engines().next() else {
        return;
    };
    let rpm = e.rpm_frac * 100.0;
    let hot = if e.egt_c > 1000.0 { RED } else { GREEN };
    for (x, name, share, value, col) in [
        (22.0, "RPM", rpm / 110.0, rpm, GREEN),
        (58.0, "TGT", (e.egt_c - 200.0) / 1000.0, e.egt_c, hot),
    ] {
        c.text_mid(x, 14.0, 9.0, GREEN, name);
        c.rect(x - 8.0, 24.0, 16.0, 104.0, DIM);
        let f = 102.0 * share.clamp(0.0, 1.0);
        c.fill(x - 7.0, 127.0 - f, 14.0, f, col);
        c.text_mid(x, 143.0, 10.0, col, &format!("{value:.0}"));
    }
    let fuel = h.fuel_kg * LB_PER_KG;
    for (i, (name, value, col)) in [
        ("NOZ", e.nozzle_open * 100.0, GREEN),
        ("FF", flow_pph(a), GREEN),
        ("FUEL LB", fuel, CYAN),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 18.0 + 44.0 * i as f32;
        c.text(84.0, y, 9.0, DIM, name);
        c.text(84.0, y + 18.0, 12.0, col, &format!("{value:.0}"));
    }
}
