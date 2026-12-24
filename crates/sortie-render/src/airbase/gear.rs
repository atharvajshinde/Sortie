//! Equipment of the flight line. The jets on the stands change with the
//! player's own type, so nothing here touches them: it stands in the lanes
//! between them, clear of the widest wing.

use super::kit::{Along, Kit};
use super::vehicles::{GREY, bomb, missile};
use super::{BLACK, Base, OLIVE, ORANGE, RED, STEEL, WHITE, YELLOW, rgb};
use crate::scenery::Finish;

const DARK: [u8; 4] = rgb(46, 48, 50);
const CABLE: [u8; 4] = rgb(26, 26, 27);
const RUBBER: [u8; 4] = rgb(204, 158, 34);

/// Trolley wheels at four corners.
fn castors(k: &mut Kit<'_, '_>, x: f32, z: f32, r: f32) {
    for (sx, sz) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
        k.wheel(sx * x, sz * z, r, 0.35 * r + 0.03, STEEL);
    }
}

/// Towing bar resting on the ground in front.
fn tow_bar(k: &mut Kit<'_, '_>, x: f32, y: f32) {
    for z in [-0.28, 0.28] {
        k.bar((x, y, z), (x + 0.95, 0.10, 0.0), 0.025, STEEL);
    }
    k.lathe(
        (x + 0.98, 0.0, 0.0),
        (0.0, 1.0, 0.0),
        &[(0.0, 0.06, STEEL), (0.12, 0.06, STEEL), (0.12, 0.0, STEEL)],
    );
}

/// Diesel generator that feeds a parked jet, with its cable along the
/// ground. `reach` is the way to the jet on the right, negative to the left.
pub(super) fn power_cart(k: &mut Kit<'_, '_>, reach: f32) {
    castors(k, 0.85, 0.52, 0.24);
    k.slab((-1.15, 1.15), (0.36, 0.46), (-0.62, 0.62), DARK);
    let hull = [
        (-1.1, 0.46),
        (1.1, 0.46),
        (1.1, 1.22),
        (0.95, 1.38),
        (-0.95, 1.38),
        (-1.1, 1.22),
    ];
    k.prism(Along::Z, &hull, (-0.58, 0.58), OLIVE, Finish::Plain);
    for s in [-1.0, 1.0] {
        let z = s * 0.588;
        let c = [
            (-0.95, 0.58, z),
            (-0.10, 0.58, z),
            (-0.10, 1.15, z),
            (-0.95, 1.15, z),
        ];
        k.plate(c, DARK, Finish::Louvre);
        // Control panel with its dials.
        let c = [
            (0.15, 0.72, z),
            (0.90, 0.72, z),
            (0.90, 1.15, z),
            (0.15, 1.15, z),
        ];
        k.plate(c, GREY, Finish::Plain);
        if k.rich() {
            for i in 0..4 {
                let x = 0.27 + 0.17 * i as f32;
                k.bar((x, 1.04, z), (x, 1.04, z + s * 0.015), 0.055, WHITE);
                k.bar(
                    (x, 0.84, z),
                    (x, 0.84, z + s * 0.03),
                    0.025,
                    if i == 0 { RED } else { BLACK },
                );
            }
            k.text(
                "400 HZ",
                (-s * 0.3, 1.21, z),
                (s, 0.0, 0.0),
                (0.0, 1.0, 0.0),
                0.09,
                WHITE,
            );
        }
    }
    k.bar((-0.6, 1.38, 0.25), (-0.6, 1.62, 0.25), 0.045, DARK);
    if k.rich() {
        k.b.mesh.inside = k.p(0.0, 0.9, 0.0);
        k.plate(
            [
                (1.108, 0.6, -0.45),
                (1.108, 0.6, 0.45),
                (1.108, 1.15, 0.45),
                (1.108, 1.15, -0.45),
            ],
            DARK,
            Finish::Louvre,
        );
        for z in [-0.35, 0.35] {
            k.bar((0.3, 1.36, z), (0.3, 1.46, z), 0.02, STEEL);
        }
        k.bar((0.3, 1.46, -0.35), (0.3, 1.46, 0.35), 0.02, STEEL);
    }
    tow_bar(k, 1.12, 0.42);
    // The cable: out of the panel, down, then in a bend to the jet.
    let s = reach.signum();
    let n = if k.rich() { 12 } else { 4 };
    let mut line = vec![
        (0.5, 0.62, s * 0.56),
        (0.5, 0.30, s * 0.72),
        (0.45, 0.03, s * 0.9),
    ];
    line.extend((1..=n).map(|i| {
        let t = i as f32 / n as f32;
        let sway = 0.55 * (t * 5.0).sin() * (1.0 - t);
        (0.45 + sway, 0.03, s * (0.9 + t * (reach.abs() - 0.9)))
    }));
    k.pipe(&line, 0.03, CABLE);
    k.soft(0.0, 0.0, (1.05, 0.55), 150);
}

/// Air starting unit with its thick hose coiled on top.
pub(super) fn air_cart(k: &mut Kit<'_, '_>) {
    castors(k, 0.95, 0.60, 0.30);
    k.slab((-1.3, 1.3), (0.42, 0.52), (-0.70, 0.70), DARK);
    k.block((-1.25, 0.35), (0.52, 1.45), (-0.66, 0.66), OLIVE);
    k.block((0.35, 1.25), (0.52, 1.15), (-0.66, 0.66), OLIVE);
    for s in [-1.0, 1.0] {
        let z = s * 0.668;
        k.plate(
            [
                (-1.1, 0.66, z),
                (0.2, 0.66, z),
                (0.2, 1.3, z),
                (-1.1, 1.3, z),
            ],
            DARK,
            Finish::Louvre,
        );
    }
    k.bar((-0.8, 1.45, 0.0), (-0.8, 1.78, 0.0), 0.11, STEEL);
    // Hose in two turns on the low deck.
    let turns = if k.rich() { 28 } else { 8 };
    let coil: Vec<_> = (0..=turns)
        .map(|i| {
            let t = i as f32 / turns as f32;
            let (s, c) = (t * 4.0 * std::f32::consts::PI).sin_cos();
            (0.80 + 0.32 * c, 1.21 + 0.13 * t, 0.42 * s)
        })
        .collect();
    k.pipe(&coil, 0.06, ORANGE);
    tow_bar(k, 1.28, 0.46);
    if k.rich() {
        k.text(
            "AIR START",
            (-0.2, 1.33, -0.668),
            (-1.0, 0.0, 0.0),
            (0.0, 1.0, 0.0),
            0.09,
            WHITE,
        );
    }
    k.soft(0.0, 0.0, (1.2, 0.62), 150);
}

/// Cabinet of drawers on wheels.
pub(super) fn tool_cabinet(k: &mut Kit<'_, '_>) {
    castors(k, 0.42, 0.22, 0.08);
    k.slab((-0.55, 0.55), (0.14, 1.02), (-0.30, 0.30), GREY);
    k.block((-0.57, 0.57), (1.02, 1.06), (-0.32, 0.32), BLACK);
    if k.rich() {
        for i in 0..6 {
            let y = 0.18 + 0.14 * i as f32;
            for (x0, x1) in [(-0.52, -0.02), (0.02, 0.52)] {
                for s in [-1.0, 1.0] {
                    let z = s * 0.304;
                    k.plate(
                        [(x0, y, z), (x1, y, z), (x1, y + 0.12, z), (x0, y + 0.12, z)],
                        DARK,
                        Finish::Plain,
                    );
                    let (z0, y) = (s * 0.325, y + 0.09);
                    k.bar((x0 + 0.06, y, z0), (x1 - 0.06, y, z0), 0.010, STEEL);
                    k.bar((x0 + 0.06, y, z), (x0 + 0.06, y, z0), 0.008, STEEL);
                }
            }
        }
        // Tools left on top.
        k.bar((-0.3, 1.075, 0.05), (-0.02, 1.075, 0.14), 0.014, STEEL);
        k.block((0.12, 0.36), (1.06, 1.14), (-0.12, 0.10), OLIVE);
        k.bar((0.62, 0.95, -0.25), (0.62, 0.95, 0.25), 0.016, STEEL);
        for z in [-0.25, 0.25] {
            k.bar((0.54, 0.95, z), (0.62, 0.95, z), 0.016, STEEL);
        }
    }
    k.soft(0.0, 0.0, (0.5, 0.26), 160);
}

/// Wheeled steps to the cockpit sill, 2.6 m high, climbed along `x`.
pub(super) fn steps(k: &mut Kit<'_, '_>) {
    let (h, len) = (2.45, 1.9);
    for z in [-0.36, 0.36] {
        k.bar((-0.9, 0.12, z), (len - 0.9, h, z), 0.032, YELLOW);
        k.bar((len - 0.9, h, z), (len - 0.55, 0.12, z), 0.032, YELLOW);
        k.bar((-0.9, 0.12, z), (len - 0.55, 0.12, z), 0.032, YELLOW);
        k.bar((-0.55, 1.35, z), (len - 0.9, h + 0.9, z), 0.022, STEEL);
        k.bar((-0.55, 1.35, z), (-0.55, 0.55, z), 0.022, STEEL);
        k.bar((len - 0.9, h + 0.9, z), (len - 0.9, h, z), 0.022, STEEL);
        if k.rich() {
            k.wheel(-0.7, z * 1.12, 0.09, 0.05, STEEL);
            k.wheel(len - 0.7, z * 1.12, 0.09, 0.05, STEEL);
        } else {
            k.block((-0.8, -0.6), (0.0, 0.12), (z - 0.03, z + 0.03), BLACK);
            k.block(
                (len - 0.75, len - 0.5),
                (0.0, 0.12),
                (z - 0.03, z + 0.03),
                BLACK,
            );
        }
    }
    let n = if k.rich() { 8 } else { 4 };
    for i in 1..=n {
        let t = i as f32 / n as f32;
        let (x, y) = (-0.9 + len * t, 0.12 + (h - 0.12) * t);
        k.slab((x - 0.12, x + 0.10), (y - 0.03, y), (-0.36, 0.36), DARK);
    }
    k.soft(0.15, 0.0, (1.0, 0.36), 110);
}

/// Pair of chocks on their rope, laid beside a stand.
pub(super) fn chocks(k: &mut Kit<'_, '_>) {
    for x in [-0.32, 0.32] {
        let wedge = [
            (x - 0.11, 0.0),
            (x + 0.11, 0.0),
            (x + 0.03, 0.15),
            (x - 0.03, 0.15),
        ];
        k.prism(Along::Z, &wedge, (-0.25, 0.25), RUBBER, Finish::Plain);
    }
    k.pipe(
        &[
            (-0.32, 0.08, 0.25),
            (-0.1, 0.012, 0.42),
            (0.15, 0.012, 0.40),
            (0.32, 0.08, 0.25),
        ],
        0.012,
        WHITE,
    );
    k.soft(0.0, 0.0, (0.42, 0.25), 130);
}

/// Shallow tray for drips below the engine, with a little oil in it.
pub(super) fn drip_tray(k: &mut Kit<'_, '_>) {
    for (x, z) in [
        ((-0.6, 0.6), (-0.45, -0.42)),
        ((-0.6, 0.6), (0.42, 0.45)),
        ((-0.6, -0.57), (-0.42, 0.42)),
        ((0.57, 0.6), (-0.42, 0.42)),
    ] {
        k.block(x, (0.0, 0.06), z, STEEL);
    }
    k.block((-0.57, 0.57), (0.0, 0.015), (-0.42, 0.42), GREY);
    k.painted_ring((0.1, 0.05), (0.0, 0.2), BLACK);
}

/// Red covers for intakes and nozzles, stacked while the jet is worked on.
pub(super) fn covers(k: &mut Kit<'_, '_>) {
    for i in 0..3 {
        let y = 0.12 * i as f32;
        let x = 0.05 * (i % 2) as f32;
        let r = 0.44 - 0.05 * i as f32;
        let p = [
            (0.0, r, RED),
            (0.10, r, RED),
            (0.12, r - 0.03, RED),
            (0.12, 0.0, RED),
        ];
        k.lathe((x, y, 0.0), (0.0, 1.0, 0.0), &p);
    }
    if k.rich() {
        k.b.mesh.inside = k.p(0.0, -1.0, 0.0);
        // Streamer over the edge.
        k.plate(
            [
                (0.0, 0.365, -0.05),
                (0.0, 0.365, 0.05),
                (0.36, 0.365, 0.05),
                (0.36, 0.365, -0.05),
            ],
            RED,
            Finish::Plain,
        );
        k.b.mesh.inside = k.p(0.0, 0.1, 0.0);
        k.plate(
            [
                (0.46, 0.02, -0.05),
                (0.46, 0.02, 0.05),
                (0.36, 0.365, 0.05),
                (0.36, 0.365, -0.05),
            ],
            RED,
            Finish::Plain,
        );
    }
    k.soft(0.0, 0.0, (0.38, 0.38), 150);
}

/// Low trailer: bed, wheels and tow bar.
fn trailer(k: &mut Kit<'_, '_>, half: (f32, f32)) {
    let (l, w) = half;
    for z in [-1.0, 1.0] {
        for x in [-0.62 * l, 0.62 * l] {
            k.wheel(x, z * (w - 0.10), 0.27, 0.20, WHITE);
        }
        let z = (z * (w - 0.32) - 0.06, z * (w - 0.32) + 0.06);
        k.slab((-l, l), (0.44, 0.58), z, OLIVE);
    }
    for x in [-0.62 * l, 0.62 * l] {
        k.bar((x, 0.27, 0.15 - w), (x, 0.27, w - 0.15), 0.04, DARK);
        k.bar((x, 0.27, 0.0), (x, 0.5, 0.0), 0.05, DARK);
    }
    for x in [-0.95 * l, -0.35 * l, 0.35 * l, 0.95 * l] {
        k.slab((x - 0.05, x + 0.05), (0.50, 0.58), (-w, w), OLIVE);
    }
    tow_bar(k, l, 0.5);
    k.soft(0.0, 0.0, (l, w - 0.05), 150);
}

/// Trailer with four practice missiles.
pub(super) fn missile_trailer(k: &mut Kit<'_, '_>) {
    trailer(k, (1.9, 0.95));
    for z in [-0.66, -0.22, 0.22, 0.66] {
        for x in [-1.0, 0.9] {
            k.slab(
                (x - 0.06, x + 0.06),
                (0.58, 0.72),
                (z - 0.10, z + 0.10),
                STEEL,
            );
        }
        missile(k, -1.8, 0.80, z, 3.6);
    }
    if k.rich() {
        k.text(
            "INERT",
            (0.2, 0.46, -0.692),
            (-1.0, 0.0, 0.0),
            (0.0, 1.0, 0.0),
            0.10,
            WHITE,
        );
    }
}

/// Trailer with three practice bombs.
pub(super) fn bomb_trailer(k: &mut Kit<'_, '_>) {
    trailer(k, (1.6, 0.95));
    for z in [-0.58, 0.0, 0.58] {
        for x in [-0.35, 0.55] {
            k.slab(
                (x - 0.06, x + 0.06),
                (0.58, 0.68),
                (z - 0.16, z + 0.16),
                STEEL,
            );
        }
        bomb(k, -1.1, 0.81, z);
    }
    if k.rich() {
        k.text(
            "INERT",
            (0.2, 0.46, -0.692),
            (-1.0, 0.0, 0.0),
            (0.0, 1.0, 0.0),
            0.10,
            WHITE,
        );
    }
}

/// Wheeled fire bottle, handle to the back.
pub(super) fn fire_bottle(k: &mut Kit<'_, '_>) {
    let tank = [
        (0.0, 0.10, RED),
        (0.05, 0.17, RED),
        (0.86, 0.17, RED),
        (0.98, 0.08, RED),
        (1.02, 0.045, STEEL),
        (1.12, 0.045, STEEL),
        (1.12, 0.0, STEEL),
    ];
    if k.rich() {
        k.lathe((0.0, 0.14, 0.0), (0.0, 1.0, 0.0), &tank);
    } else {
        k.lathe(
            (0.0, 0.14, 0.0),
            (0.0, 1.0, 0.0),
            &[tank[1], tank[2], tank[6]],
        );
    }
    for s in [-1.0, 1.0] {
        k.wheel(-0.12, s * 0.26, 0.2, 0.08, STEEL);
        k.bar((-0.12, 0.2, s * 0.19), (-0.30, 1.3, s * 0.19), 0.018, STEEL);
        k.bar((0.02, 0.0, s * 0.12), (0.02, 0.2, s * 0.12), 0.02, STEEL);
    }
    k.bar((-0.12, 0.2, -0.26), (-0.12, 0.2, 0.26), 0.02, STEEL);
    k.bar((-0.30, 1.3, -0.19), (-0.30, 1.3, 0.19), 0.018, STEEL);
    if k.rich() {
        let coil: Vec<_> = (0..=20)
            .map(|i| {
                let (s, c) = (i as f32 * 0.9).sin_cos();
                (0.20, 0.72 + 0.15 * s, 0.13 * c)
            })
            .collect();
        k.pipe(&coil, 0.018, BLACK);
        k.bar((0.17, 0.72, 0.0), (0.21, 0.72, 0.0), 0.03, STEEL);
        k.pipe(
            &[(0.0, 1.2, 0.0), (0.16, 1.2, 0.0), (0.20, 0.87, 0.0)],
            0.018,
            BLACK,
        );
        k.b.mesh.inside = k.p(0.0, 0.7, 0.0);
        k.plate(
            [
                (-0.176, 0.55, -0.07),
                (-0.176, 0.55, 0.07),
                (-0.176, 0.75, 0.07),
                (-0.176, 0.75, -0.07),
            ],
            WHITE,
            Finish::Plain,
        );
    }
    k.soft(-0.05, 0.0, (0.26, 0.26), 160);
}

/// Everything on and behind the stands.
pub(super) fn flight_line(b: &mut Base<'_>) {
    use sortie_core::airfield::{PARKED_STANDS, PLAYER_STAND, stand_m};
    // Nose to the taxiway; the kit's right is then along the runway.
    const NOSE: f64 = -90.0;
    for stand in PARKED_STANDS {
        let (across, along) = stand_m(stand);
        // The lane beside the jet that no taxiing wing needs.
        let lane = if stand == -2 || stand == 3 { 9.4 } else { -9.4 };
        let side = |x: f64, z: f64| (across - x, along + z);
        b.standing(side(7.5, 6.5), 0.0, 1.2, (0.3, 0.3), fire_bottle);
        b.standing(side(1.0, lane), NOSE, 1.3, (1.1, 0.65), |k| {
            power_cart(k, -lane.signum() as f32 * 7.6);
        });
        b.standing(side(-3.0, lane), NOSE, 1.0, (0.55, 0.32), tool_cabinet);
        b.standing(side(5.2, lane), NOSE, 2.4, (1.1, 0.45), steps);
        b.airy(0.3);
        b.close_up(side(8.6, 0.6 * lane), |b| {
            chocks(&mut b.kit(side(8.6, 0.6 * lane), -70.0))
        });
        if !b.rich() {
            continue;
        }
        b.close_up(side(-6.4, 0.0), |b| {
            drip_tray(&mut b.kit(side(-6.4, 0.0), NOSE))
        });
        b.close_up(side(-4.6, lane), |b| {
            covers(&mut b.kit(side(-4.6, lane), NOSE))
        });
    }
    b.standing((204.0, -58.0), 0.0, 0.9, (2.0, 0.95), missile_trailer);
    b.standing((203.0, 66.0), 0.0, 1.4, (1.3, 0.7), air_cart);
    if b.rich() {
        b.standing((207.5, 72.0), 15.0, 1.4, (1.3, 0.7), air_cart);
        b.standing((205.0, -70.0), 0.0, 0.9, (1.7, 0.95), bomb_trailer);
        b.standing((203.5, 12.0), 0.0, 0.9, (1.7, 0.95), bomb_trailer);
    }

    for stand in [-3, -2, PLAYER_STAND, 1, 2, 3] {
        let at = stand_m(stand);
        b.close_up(at, |b| {
            let mut k = b.kit(at, NOSE);
            // Tie-down rings in their cups, and the grounding point.
            let cups = [
                (3.5, -2.8),
                (3.5, 2.8),
                (-4.0, -2.8),
                (-4.0, 2.8),
                (-0.5, -5.5),
                (-0.5, 5.5),
            ];
            for (x, z) in cups.into_iter().take(if k.rich() { 6 } else { 0 }) {
                k.painted_ring((x, z), (0.0, 0.11), DARK);
                k.painted_ring((x, z), (0.055, 0.075), STEEL);
            }
            k.painted_ring((1.5, -3.6), (0.14, 0.24), YELLOW);
            k.painted_ring((1.5, -3.6), (0.0, 0.05), STEEL);
            // Number of the stand, read from the cockpit on the way in.
            let number = if stand < 0 { stand + 4 } else { stand + 3 };
            k.painted_ring((13.6, 3.6), (1.35, 1.5), YELLOW);
            turned_text(&mut k, &number.to_string(), (13.6, 3.6), 1.6, YELLOW);
            if k.rich() {
                turned_text(&mut k, "NO SMOKING", (10.95, -5.6), 0.42, RED);
                turned_text(&mut k, "CHECK FOD", (-9.7, 5.0), 0.42, WHITE);
            }
        });
    }
}

/// Text on the ground centred on a place, read by someone who comes from the
/// taxiway, against the kit's own direction.
fn turned_text(k: &mut Kit<'_, '_>, s: &str, at: (f32, f32), height: f32, color: [u8; 4]) {
    let width = super::kit::text_width(s, height);
    let o = k.p(at.0 + 0.5 * height, 0.01, at.1 + 0.5 * width);
    let (run, up) = (-k.right, -k.fwd);
    k.b.letters(s, o, run, up, height, color, Finish::Paint);
}

/// Spare engine on its trolley.
pub(super) fn engine(k: &mut Kit<'_, '_>) {
    castors(k, 1.5, 0.55, 0.16);
    for z in [-0.5, 0.5] {
        k.slab((-1.8, 1.8), (0.24, 0.34), (z - 0.05, z + 0.05), YELLOW);
        for x in [-1.2, 1.1] {
            k.bar((x, 0.34, z), (x, 0.95, z * 0.9), 0.04, YELLOW);
        }
    }
    let shell = rgb(150, 142, 128);
    let core = [
        (0.0, 0.40, BLACK),
        (0.25, 0.43, shell),
        (0.28, 0.46, STEEL),
        (0.36, 0.46, shell),
        (1.4, 0.44, STEEL),
        (1.48, 0.44, shell),
        (2.4, 0.50, STEEL),
        (2.5, 0.50, rgb(112, 100, 88)),
        (3.7, 0.52, STEEL),
        (3.8, 0.50, DARK),
        (4.3, 0.36, BLACK),
        (4.1, 0.0, BLACK),
    ];
    k.lathe((2.2, 1.25, 0.0), (-1.0, 0.0, 0.0), &core);
    k.lathe(
        (2.2, 1.25, 0.0),
        (-1.0, 0.0, 0.0),
        &[(0.0, 0.40, STEEL), (0.15, 0.30, DARK), (0.15, 0.0, DARK)],
    );
    if k.rich() {
        k.lathe(
            (2.25, 1.25, 0.0),
            (-1.0, 0.0, 0.0),
            &[(0.0, 0.0, STEEL), (0.15, 0.10, STEEL), (0.3, 0.12, STEEL)],
        );
        for i in 0..5 {
            let y = 0.80 + 0.05 * i as f32;
            let z = 0.30 + 0.05 * i as f32;
            for s in [-1.0, 1.0] {
                k.pipe(
                    &[
                        (1.7, y, s * z),
                        (0.4, y - 0.02, s * z),
                        (0.1, y + 0.03, s * (z + 0.03)),
                        (-0.8, y, s * z),
                    ],
                    0.018,
                    STEEL,
                );
            }
        }
        k.block((0.2, 1.1), (0.62, 0.86), (-0.22, 0.22), DARK);
    }
    k.soft(0.0, 0.0, (1.9, 0.55), 150);
}
