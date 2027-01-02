//! Signs beside the taxiway, boards, and the fixtures of the lamps.

use super::kit::{Kit, text_width};
use super::{BLACK, Base, GLASS, LAMP_BLUE, LAMP_WHITE, STEEL, WHITE, YELLOW, rgb};
use crate::scenery::{Finish, STAND_IN};
use sortie_core::airfield::stand_m;
use sortie_terrain::desc::AirfieldDesc;

const DARK: [u8; 4] = rgb(40, 42, 44);

/// Board on two legs with a line of text on its front, which faces against
/// the kit's `x`.
pub(super) fn board(
    b: &mut Base<'_>,
    at: (f64, f64),
    turn: f64,
    bottom: f32,
    text: &str,
    ink: [u8; 4],
    ground: [u8; 4],
) {
    let height = 0.34;
    let half = 0.5 * text_width(text, height) + 0.18;
    b.close_up(at, |b| {
        let mut k = b.kit(at, turn);
        for s in [-1.0, 1.0] {
            let z = s * (half - 0.12);
            k.bar((0.03, 0.0, z), (0.03, bottom + 0.6, z), 0.03, STEEL);
        }
        k.slab((-0.02, 0.02), (bottom, bottom + 0.6), (-half, half), ground);
        k.text(
            text,
            (-0.03, bottom + 0.13, 0.18 - half),
            (0.0, 0.0, 1.0),
            (0.0, 1.0, 0.0),
            height,
            ink,
        );
        k.soft(0.0, 0.0, (0.05, half), 90);
    });
    b.turned_footprint(at, turn, (0.05, f64::from(half)), f64::from(bottom) + 0.6);
    b.airy(0.35);
}

/// Panels of one taxiway sign: text, its colour, and the panel's.
type Panel<'a> = (&'a str, [u8; 4], [u8; 4]);

const BOARD_RED: [u8; 4] = rgb(168, 26, 22);
const BOARD_YELLOW: [u8; 4] = rgb(226, 176, 24);

/// Low lit sign for pilots who look along the kit's `x`.
fn taxi_sign(b: &mut Base<'_>, at: (f64, f64), turn: f64, panels: &[Panel<'_>]) {
    let height = 0.46;
    let widths: Vec<f32> = panels
        .iter()
        .map(|p| text_width(p.0, height) + 0.26)
        .collect();
    let half = 0.5 * widths.iter().sum::<f32>();
    let (low, high) = (0.20, 0.96);
    let faces = |k: &mut Kit<'_, '_>, letters: bool| {
        k.slab((0.0, 0.18), (low, high), (-half, half), DARK);
        let mut z = -half;
        for (p, w) in panels.iter().zip(&widths) {
            k.b.mesh.inside = k.p(5.0, 0.5, 0.0);
            let e = 0.03;
            k.plate(
                [
                    (-0.006, low + e, z + e),
                    (-0.006, low + e, z + w - e),
                    (-0.006, high - e, z + w - e),
                    (-0.006, high - e, z + e),
                ],
                p.2,
                Finish::Lit,
            );
            if letters {
                let o = k.p(-0.014, low + 0.15, z + 0.13);
                let (run, up) = (k.right, glam::Vec3::Y);
                k.b.letters(p.0, o, run, up, height, p.1, Finish::Lit);
            }
            z += w;
        }
    };
    b.stand_in(|b| faces(&mut b.kit(at, turn), false));
    b.close_up(at, |b| {
        let mut k = b.kit(at, turn);
        faces(&mut k, true);
        k.painted((-0.25, 0.45), (-half - 0.2, half + 0.2), rgb(150, 146, 136));
        for s in [-1.0, 1.0] {
            k.block(
                (0.05, 0.13),
                (0.0, low),
                (s * 0.8 * half - 0.04, s * 0.8 * half + 0.04),
                STEEL,
            );
        }
        k.soft(0.09, 0.0, (0.12, half), 140);
    });
    b.turned_footprint(at, turn, (0.2, f64::from(half)), 0.96);
}

/// Signs at the runway's holding lines and at the turns.
pub(super) fn taxi_signs(b: &mut Base<'_>, af: &AirfieldDesc, runway: &str) {
    let length_m = af.length_m;
    let taxi = af.layout.taxi_m();
    for (k, link) in af.layout.links(0.5 * length_m).iter().enumerate() {
        let name = &*format!("A{}", k + 1);
        let along = link.along_m;
        let beside = link.half_m + 4.0;
        // Towards the runway: stop here, and where you are.
        for s in [-1.0, 1.0] {
            taxi_sign(
                b,
                (79.0, along + s * beside),
                -90.0,
                &[(name, BOARD_YELLOW, BLACK), (runway, WHITE, BOARD_RED)],
            );
        }
        // From the runway: the way out.
        let ahead = format!("{name}>");
        taxi_sign(
            b,
            (40.0, along + beside),
            90.0,
            &[(&ahead, BLACK, BOARD_YELLOW)],
        );
        // On the taxiway before the turn, from both sides, on the runway's side.
        for s in [-1.0, 1.0] {
            let from = along - s * (link.half_m + 9.0);
            if from.abs() > 0.5 * length_m - 5.0 {
                continue;
            }
            let arrow = if s > 0.0 {
                format!("<{name}")
            } else {
                format!("{name}>")
            };
            let turn = if s > 0.0 { 0.0 } else { 180.0 };
            taxi_sign(
                b,
                (taxi - 17.0, from),
                turn,
                &[("A", BOARD_YELLOW, BLACK), (&arrow, BLACK, BOARD_YELLOW)],
            );
        }
    }
}

/// Numbers of the stands on boards behind them.
pub(super) fn stand_numbers(b: &mut Base<'_>) {
    for stand in [-3, -2, -1, 1, 2, 3] {
        let along = stand_m(stand).1;
        let number = if stand < 0 { stand + 4 } else { stand + 3 };
        let at = (214.0, along);
        b.close_up(at, |b| {
            let mut k = b.kit(at, 90.0);
            k.bar((0.06, 0.0, 0.0), (0.06, 2.9, 0.0), 0.05, STEEL);
            k.block(
                (-0.15, 0.27),
                (0.0, 0.12),
                (-0.21, 0.21),
                rgb(150, 146, 136),
            );
            k.slab((-0.02, 0.02), (1.9, 2.9), (-0.45, 0.45), YELLOW);
            let w = text_width("0", 0.72);
            k.text(
                &number.to_string(),
                (-0.03, 2.04, -0.5 * w),
                (0.0, 0.0, 1.0),
                (0.0, 1.0, 0.0),
                0.72,
                BLACK,
            );
            k.soft(0.06, 0.0, (0.2, 0.2), 130);
        });
        b.turned_footprint(at, 90.0, (0.1, 0.45), 2.9);
        b.airy(0.35);
    }
}

/// Body of a lamp that stands beside the pavement, under its light.
pub(super) fn edge_lamp(b: &mut Base<'_>, across: f64, along: f64, blue: bool) {
    let at = (across, along);
    b.close_up(at, |b| {
        let mut k = b.kit(at, 0.0);
        let glass = if blue { LAMP_BLUE } else { LAMP_WHITE };
        if k.rich() {
            let p = [
                (0.0, 0.15, STEEL),
                (0.03, 0.15, YELLOW),
                (0.03, 0.05, YELLOW),
                (0.24, 0.05, YELLOW),
                (0.26, 0.09, DARK),
                (0.30, 0.09, glass),
                (0.38, 0.08, glass),
                (0.43, 0.0, glass),
            ];
            k.lathe((0.0, 0.0, 0.0), (0.0, 1.0, 0.0), &p);
            k.soft(0.0, 0.0, (0.12, 0.12), 110);
        } else {
            k.lathe(
                (0.0, 0.0, 0.0),
                (0.0, 1.0, 0.0),
                &[(0.0, 0.045, YELLOW), (0.36, 0.045, YELLOW)],
            );
        }
    });
}

/// Head, ladder and foot of a flood light 17 m high that shines against
/// `across`.
pub(super) fn flood_head(b: &mut Base<'_>, across: f64, along: f64) {
    let at = (across, along);
    b.mesh.flag = if b.rich() { STAND_IN } else { 0 };
    {
        let mut k = b.kit(at, -90.0);
        k.block((0.0, 0.6), (16.4, 17.6), (-2.3, 2.3), WHITE);
        k.b.mesh.inside = k.p(0.0, 17.0, 0.0);
        k.plate(
            [
                (0.62, 16.6, -2.1),
                (0.62, 16.6, 2.1),
                (0.62, 17.4, 2.1),
                (0.62, 17.4, -2.1),
            ],
            GLASS,
            Finish::Lit,
        );
    }
    b.mesh.flag = 0;
    if !b.rich() {
        return;
    }
    b.close_on(at, |b| {
        let mut k = b.kit(at, -90.0);
        k.block((-0.6, 0.6), (0.0, 0.5), (-0.6, 0.6), rgb(150, 146, 136));
        k.block((-0.35, -0.2), (0.9, 1.6), (-0.25, 0.25), STEEL);
        k.slab((0.15, 0.27), (16.35, 16.47), (-2.4, 2.4), STEEL);
        k.slab((0.15, 0.27), (17.35, 17.47), (-2.4, 2.4), STEEL);
        for z in [-2.1, -0.7, 0.7, 2.1] {
            k.bar((0.21, 16.4, z), (0.21, 17.4, z), 0.04, STEEL);
        }
        for y in [16.62, 17.62] {
            for i in 0..4 {
                let z = -1.8 + 1.2 * i as f32;
                // Reflector tipped down towards the apron.
                let d = (0.83, -0.55, 0.0);
                k.lathe(
                    (0.22, y, z),
                    d,
                    &[
                        (0.0, 0.10, DARK),
                        (0.14, 0.16, DARK),
                        (0.40, 0.33, STEEL),
                        (0.42, 0.33, STEEL),
                    ],
                );
                k.lathe(
                    (0.22 + 0.36 * d.0, y + 0.36 * d.1, z),
                    d,
                    &[(0.0, 0.30, LAMP_WHITE), (0.02, 0.0, LAMP_WHITE)],
                );
                k.b.mesh.inside = k.p(-3.0, y + 2.0, z);
                let c = |a: f32, r: f32| {
                    (
                        0.22 + 0.41 * d.0 + r * a.sin() * 0.55,
                        y + 0.41 * d.1 + r * a.sin() * 0.83,
                        z + r * a.cos(),
                    )
                };
                let q = [0.785, 2.356, 3.927, 5.498].map(|a| c(a, 0.29));
                k.plate(q, LAMP_WHITE, Finish::Lit);
            }
        }
        if k.rich() {
            for i in 0..52 {
                let y = 0.8 + 0.3 * i as f32;
                k.bar((-0.2, y, -0.22), (-0.2, y, 0.22), 0.014, STEEL);
            }
            for i in 0..6 {
                let y = 0.9 + 3.0 * i as f32;
                for z in [-0.22, 0.22] {
                    k.bar((-0.2, y, z), (0.0, y, 0.0), 0.012, STEEL);
                }
            }
            for z in [-0.22, 0.22] {
                k.bar((-0.2, 0.6, z), (-0.2, 16.3, z), 0.018, STEEL);
            }
        }
        k.soft(0.0, 0.0, (0.6, 0.6), 150);
    });
}
