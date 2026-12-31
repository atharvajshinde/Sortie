//! Fences, posts, walls and the radar: what makes the base a military one.
//!
//! Potato keeps the simple shapes at any distance. The richer tiers swap
//! them for detailed ones close by.

use std::f64::consts::TAU;

use glam::Vec2;

use super::kit::{Along, Kit};
use super::signs::board;
use super::vehicles::{GREY, TAN, Vehicle};
use super::{
    BLACK, Base, CONCRETE, CONCRETE_DARK, EARTH, LAMP_WHITE, METAL, OLIVE, RED, STEEL, WHITE,
    YELLOW, plan, rgb,
};
use crate::scenery::Finish;

const SANDBAG: [u8; 4] = rgb(170, 158, 130);
const BASKET: [u8; 4] = rgb(158, 144, 116);
const NET: [u8; 4] = rgb(112, 108, 84);
const DARK: [u8; 4] = rgb(48, 50, 52);
const WIRE: [u8; 4] = rgb(150, 154, 158);

/// Gate in the landward fence where the cross road leaves the base.
const GATE: (f64, f64) = (446.0, 72.0);
/// Fence round the vehicle park and its way in.
const PARK: super::Plan = plan(346.0, 392.0, 78.0, 152.0);
const PARK_GATE: (f64, f64) = (364.0, 374.0);

impl Base<'_> {
    /// Something solid that is simple from afar and on Potato, and detailed
    /// close by on the richer tiers.
    fn either(
        &mut self,
        at: (f64, f64),
        turn_deg: f64,
        far: impl FnOnce(&mut Kit<'_, '_>),
        near: impl FnOnce(&mut Kit<'_, '_>),
    ) {
        if self.rich() {
            self.stand_in(|b| far(&mut b.kit(at, turn_deg)));
            self.close_up(at, |b| near(&mut b.kit(at, turn_deg)));
        } else {
            far(&mut self.kit(at, turn_deg));
        }
    }

    /// Row of tall concrete wall units along the kit's `x`.
    fn blast_wall(&mut self, at: (f64, f64), turn_deg: f64, units: usize) {
        const UNIT_M: f32 = 1.5;
        let half = 0.5 * units as f32 * UNIT_M;
        self.either(
            at,
            turn_deg,
            |k| {
                k.clad(
                    (-half, half),
                    (-0.2, 3.0),
                    (-0.16, 0.16),
                    CONCRETE,
                    Finish::Panels,
                )
            },
            |k| {
                for i in 0..units {
                    let x = -half + UNIT_M * i as f32;
                    let x = (x + 0.02, x + UNIT_M - 0.02);
                    let foot = [
                        (-0.55, 0.0),
                        (0.55, 0.0),
                        (0.55, 0.14),
                        (0.16, 0.42),
                        (-0.16, 0.42),
                        (-0.55, 0.14),
                    ];
                    k.prism(Along::X, &foot, x, CONCRETE, Finish::Plain);
                    let wall = [(-0.16, 0.42), (0.16, 0.42), (0.09, 3.0), (-0.09, 3.0)];
                    k.prism(Along::X, &wall, x, CONCRETE, Finish::Plain);
                    // Lifting eyes.
                    for e in [0.35, 1.10] {
                        let e = x.0 + e;
                        k.pipe(
                            &[
                                (e, 3.0, -0.03),
                                (e, 3.09, -0.03),
                                (e, 3.09, 0.03),
                                (e, 3.0, 0.03),
                            ],
                            0.012,
                            STEEL,
                        );
                    }
                }
                k.soft(0.0, 0.0, (half, 0.55), 150);
            },
        );
        self.turned_footprint(at, turn_deg, (f64::from(half), 0.55), 3.0);
    }

    /// Row of wire baskets filled with earth.
    fn baskets(&mut self, at: (f64, f64), turn_deg: f64, length: f32, tiers: usize) {
        let half = 0.5 * length;
        let build = |k: &mut Kit<'_, '_>, rich: bool| {
            for t in 0..tiers {
                let y = t as f32;
                let w = 0.55 - 0.05 * t as f32;
                k.clad(
                    (-half, half),
                    (y - if t == 0 { 0.0 } else { 0.02 }, y + 1.0),
                    (-w, w),
                    BASKET,
                    Finish::Basket,
                );
            }
            if rich {
                // Earth heaped a little over the rim.
                let y = tiers as f32;
                let w = 0.50 - 0.05 * (tiers - 1) as f32;
                let heap = [(-w, y), (w, y), (0.5 * w, y + 0.10), (-0.4 * w, y + 0.12)];
                k.prism(
                    Along::X,
                    &heap,
                    (-half + 0.05, half - 0.05),
                    EARTH,
                    Finish::Plain,
                );
                k.soft(0.0, 0.0, (half, 0.55), 150);
            }
        };
        self.either(at, turn_deg, |k| build(k, false), |k| build(k, true));
        self.turned_footprint(at, turn_deg, (f64::from(half), 0.55), tiers as f64);
    }

    /// Fighting post: battered walls of sandbags, a firing slot to the front
    /// and the sides, and more bags on a timber roof. The way in is behind.
    fn sandbag_post(&mut self, at: (f64, f64), turn_deg: f64) {
        const TIMBER: [u8; 4] = rgb(108, 90, 64);
        let bags = |k: &mut Kit<'_, '_>, x, y, z| k.clad(x, y, z, SANDBAG, Finish::Sandbag);
        let walls = move |k: &mut Kit<'_, '_>| {
            // Thick at the foot, thinner above it; (from, to) are the
            // courses' own heights.
            for (y, out) in [((0.0, 0.64), 2.0), ((0.64, 1.12), 1.86)] {
                bags(k, (1.35, out), y, (-out, out));
                bags(k, (-out, 1.35), y, (-out, -1.35));
                bags(k, (-out, 1.35), y, (1.35, out));
                bags(k, (-out, -1.35), y, (-1.35, -0.45));
            }
            // Corners up to the roof.
            for (x, z) in [(1.0, -1.0), (1.0, 1.0), (-1.0, -1.0), (-1.0, 1.0)] {
                let span = |s: f32, half: f32| (s * 1.52 - half, s * 1.52 + half);
                bags(k, span(x, 0.32), (1.12, 1.76), span(z, 0.32));
            }
            k.slab((-1.95, 1.95), (1.76, 1.88), (-1.95, 1.95), TIMBER);
            bags(k, (-1.9, 1.9), (1.88, 2.20), (-1.9, 1.9));
            bags(k, (-1.6, 1.6), (2.20, 2.36), (-1.6, 1.6));
        };
        self.either(at, turn_deg, walls, |k| {
            walls(k);
            // Tripod, a covered gun, and cans of ammunition.
            for (x, z) in [(1.1, -0.3), (1.1, 0.3), (0.45, 0.0)] {
                k.bar((x, 0.0, z), (0.85, 1.25, 0.0), 0.02, DARK);
            }
            k.block((0.55, 1.15), (1.25, 1.38), (-0.06, 0.06), DARK);
            k.bar((1.15, 1.33, 0.0), (2.05, 1.33, 0.0), 0.018, BLACK);
            for z in [-0.75, -0.55] {
                k.block((0.30, 0.58), (0.0, 0.2), (z - 0.08, z + 0.08), OLIVE);
            }
            k.soft(0.0, 0.0, (1.95, 1.95), 160);
        });
        self.turned_footprint(at, turn_deg, (2.0, 2.0), 2.3);
    }

    /// Low concrete shelter under earth with an entrance at the front.
    fn bunker(&mut self, at: (f64, f64), turn_deg: f64) {
        let heap = |k: &mut Kit<'_, '_>| {
            let side = [
                (-3.4, 0.0),
                (3.4, 0.0),
                (1.9, 2.1),
                (1.2, 2.45),
                (-1.2, 2.45),
                (-1.9, 2.1),
            ];
            k.prism(Along::X, &side, (-3.6, 2.2), EARTH, Finish::Plain);
        };
        self.either(
            at,
            turn_deg,
            |k| {
                heap(k);
                k.block((2.2, 2.9), (0.0, 2.3), (-1.3, 1.3), CONCRETE);
            },
            |k| {
                heap(k);
                for z in [(-1.5, -0.6), (0.6, 1.5)] {
                    k.clad((2.2, 2.9), (0.0, 2.3), z, CONCRETE, Finish::Panels);
                }
                k.slab((2.2, 3.2), (2.05, 2.35), (-1.5, 1.5), CONCRETE_DARK);
                k.b.mesh.inside = k.p(-5.0, 1.0, 0.0);
                k.plate(
                    [
                        (2.25, 0.0, -0.6),
                        (2.25, 0.0, 0.6),
                        (2.25, 2.05, 0.6),
                        (2.25, 2.05, -0.6),
                    ],
                    BLACK,
                    Finish::Plain,
                );
                k.block((2.28, 2.34), (0.02, 2.0), (-0.55, 0.05), OLIVE);
                // Sandbags along the way in, and a number.
                for z in [(-2.1, -1.55), (1.55, 2.1)] {
                    k.clad((2.4, 4.0), (0.0, 0.96), z, SANDBAG, Finish::Sandbag);
                }
                k.text(
                    "B",
                    (3.21, 2.10, 0.12),
                    (0.0, 0.0, -1.0),
                    (0.0, 1.0, 0.0),
                    0.2,
                    WHITE,
                );
                k.bar((-1.0, 2.4, 0.4), (-1.0, 3.0, 0.4), 0.06, STEEL);
                k.soft(-0.4, 0.0, (3.4, 3.0), 140);
            },
        );
        self.turned_footprint(at, turn_deg, (3.3, 2.9), 2.3);
    }

    /// Watch tower: a cabin on four braced legs.
    fn watch_tower(&mut self, at: (f64, f64), turn_deg: f64) {
        let cabin = |k: &mut Kit<'_, '_>| {
            k.slab((-1.7, 1.7), (6.0, 6.12), (-1.7, 1.7), DARK);
            for (x, z) in [
                ((-1.4, 1.4), (-1.4, -1.32)),
                ((-1.4, 1.4), (1.32, 1.4)),
                ((1.32, 1.4), (-1.4, 1.4)),
                ((-1.4, -1.32), (-1.4, 1.4)),
            ] {
                k.clad(x, (6.12, 7.15), z, TAN, Finish::Ribbed);
            }
            for (x, z) in [(-1.35, -1.35), (-1.35, 1.35), (1.35, -1.35), (1.35, 1.35)] {
                k.block(
                    (x - 0.05, x + 0.05),
                    (7.1, 8.25),
                    (z - 0.05, z + 0.05),
                    STEEL,
                );
            }
            let roof = [(-1.9, 8.25), (1.9, 8.25), (0.0, 8.85)];
            k.prism(Along::Z, &roof, (-1.8, 1.8), METAL, Finish::Ribbed);
        };
        let legs = |k: &mut Kit<'_, '_>, r: f32| {
            for (x, z) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
                k.bar((x * 1.7, -0.02, z * 1.7), (x * 1.3, 6.0, z * 1.3), r, STEEL);
            }
        };
        self.either(
            at,
            turn_deg,
            |k| {
                cabin(k);
                legs(k, 0.12);
            },
            |k| {
                cabin(k);
                legs(k, 0.09);
                for (y0, y1, a, b) in [(0.3, 3.0, 1.68, 1.50), (3.0, 5.8, 1.50, 1.31)] {
                    for (sx, sz) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                        let q = |r: f32, t: f32| (sx * r + sz * r * t, sz * r + sx * r * t);
                        for t in [-1.0, 1.0] {
                            let (p, u) = (q(a, t), q(b, -t));
                            k.bar((p.0, y0, p.1), (u.0, y1, u.1), 0.03, STEEL);
                        }
                        let (p, u) = (q(b, -1.0), q(b, 1.0));
                        k.bar((p.0, y1, p.1), (u.0, y1, u.1), 0.035, STEEL);
                    }
                }
                for (x, z) in [(-1.7, -1.7), (-1.7, 1.7), (1.7, -1.7), (1.7, 1.7)] {
                    k.block(
                        (x - 0.3, x + 0.3),
                        (0.0, 0.12),
                        (z - 0.3, z + 0.3),
                        CONCRETE,
                    );
                }
                // Ladder up the back and a lamp on the roof's edge.
                for z in [-0.25, 0.25] {
                    k.bar((-1.75, 0.0, z), (-1.75, 7.1, z), 0.025, STEEL);
                }
                for i in 0..22 {
                    let y = 0.3 + 0.3 * i as f32;
                    k.bar((-1.75, y, -0.25), (-1.75, y, 0.25), 0.014, STEEL);
                }
                k.bar((1.35, 7.1, 0.0), (1.55, 7.45, 0.0), 0.03, DARK);
                k.lathe(
                    (1.45, 7.55, 0.0),
                    (0.9, -0.35, 0.0),
                    &[
                        (0.0, 0.0, DARK),
                        (0.05, 0.14, DARK),
                        (0.35, 0.22, LAMP_WHITE),
                        (0.36, 0.0, DARK),
                    ],
                );
                k.soft(0.0, 0.0, (1.9, 1.9), 80);
            },
        );
        self.turned_footprint(at, turn_deg, (1.8, 1.8), 8.0);
        self.airy(0.55);
    }

    /// Camouflage net on poles over `half` metres, `height` at its middle.
    fn net(&mut self, at: (f64, f64), turn_deg: f64, half: (f32, f32), height: f32) {
        let n = if self.rich() { 8 } else { 4 };
        let top = |x: f32, z: f32| {
            // High at the poles, hanging between them, down at the edge.
            let edge = (1.0 - x.abs().max(z.abs())) / 0.3;
            let poles = 0.5 + 0.5 * (x * 5.2).cos() * (z * 5.2).cos();
            let y = height * (0.84 + 0.16 * poles);
            0.35 + (y - 0.35) * edge.clamp(0.0, 1.0).powf(0.7)
        };
        let k = self.kit(at, turn_deg);
        for i in 0..n {
            for j in 0..n {
                let u = |i: usize| -1.0 + 2.0 * i as f32 / n as f32;
                let c = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)].map(|(i, j)| (u(i), u(j)));
                let q = c.map(|(x, z)| k.p(x * half.0, top(x, z), z * half.1));
                let uv = c.map(|(x, z)| Vec2::new(x * half.0, z * half.1));
                k.b.mesh.inside = k.p(0.0, -3.0, 0.0);
                k.b.mesh.face(q, uv, NET, Finish::Net);
            }
        }
        if self.rich() {
            self.close_up(at, |b| {
                let mut k = b.kit(at, turn_deg);
                for (x, z) in [
                    (-0.6, -0.6),
                    (-0.6, 0.6),
                    (0.6, -0.6),
                    (0.6, 0.6),
                    (0.0, 0.0),
                ] {
                    let y = top(x, z);
                    k.bar(
                        (x * half.0, 0.0, z * half.1),
                        (x * half.0, y, z * half.1),
                        0.04,
                        rgb(110, 92, 64),
                    );
                }
                for s in [-1.0, 1.0] {
                    for t in [-0.8, 0.0, 0.8] {
                        k.bar(
                            (s * half.0, 0.35, t * half.1),
                            (s * (half.0 + 0.8), 0.0, t * half.1),
                            0.012,
                            WHITE,
                        );
                        k.bar(
                            (t * half.0, 0.35, s * half.1),
                            (t * half.0, 0.0, s * (half.1 + 0.8)),
                            0.012,
                            WHITE,
                        );
                    }
                }
                k.soft(0.0, 0.0, (half.0 - 0.3, half.1 - 0.3), 90);
            });
        }
    }

    /// Chain-link fence from `p` to `q` with bays of about 13 m, and wire
    /// coils along its top close by. `open` leaves a bay out.
    pub(super) fn fence_line(
        &mut self,
        p: (f64, f64),
        q: (f64, f64),
        open: impl Fn((f64, f64)) -> bool,
    ) {
        let len = (q.0 - p.0).hypot(q.1 - p.1);
        let n = (len / 13.0).round().max(1.0) as usize;
        let at = |k: usize| {
            let t = k as f64 / n as f64;
            (p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t)
        };
        for i in 0..n {
            let (s, e) = (at(i), at(i + 1));
            let mid = (0.5 * (s.0 + e.0), 0.5 * (s.1 + e.1));
            if open(mid) {
                continue;
            }
            let (gs, ge) = (self.ground(s.0, s.1), self.ground(e.0, e.1));
            let step = (e.0 - s.0).hypot(e.1 - s.1) as f32;
            let strip = |b: &Self, y0: f64, y1: f64| {
                [
                    b.p(s.0, s.1, gs + y0),
                    b.p(s.0, s.1, gs + y1),
                    b.p(e.0, e.1, ge + y1),
                    b.p(e.0, e.1, ge + y0),
                ]
            };
            let wire = strip(self, 0.0, 2.6);
            let uv = [(0.0, 0.0), (0.0, 2.6), (step, 2.6), (step, 0.0)].map(Vec2::from);
            self.mesh.face(wire, uv, STEEL, Finish::Fence);
            if !self.rich() {
                continue;
            }
            let coil = strip(self, 2.55, 2.95);
            let turn = (e.0 - s.0).atan2(e.1 - s.1).to_degrees();
            let fine = self.fine();
            self.close_on(mid, |b| {
                let uv = [(0.0, 0.0), (0.0, 1.0), (step, 1.0), (step, 0.0)].map(Vec2::from);
                b.mesh.face(coil, uv, WIRE, Finish::Razor);
                // Round posts with arms for the coil.
                for j in 0..4 {
                    let t = f64::from(j) / 4.0;
                    let at = (s.0 + (e.0 - s.0) * t, s.1 + (e.1 - s.1) * t);
                    let mut k = b.kit_at(at, gs + (ge - gs) * t, turn);
                    k.bar((0.0, -0.05, 0.0), (0.0, 2.6, 0.0), 0.045, STEEL);
                    if fine {
                        k.bar((0.0, 2.55, 0.0), (0.0, 2.95, 0.22), 0.02, STEEL);
                        k.bar((0.0, 2.55, 0.0), (0.0, 2.95, -0.22), 0.02, STEEL);
                    }
                }
            });
        }
    }
}

/// Lamp on a pole; the lamp hangs over the kit's front.
fn lamp_post(b: &mut Base<'_>, at: (f64, f64), turn: f64, height: f32) {
    b.close_up(at, |b| {
        let mut k = b.kit(at, turn);
        k.block((-0.2, 0.2), (0.0, 0.25), (-0.2, 0.2), CONCRETE);
        k.bar((0.0, 0.2, 0.0), (0.0, height, 0.0), 0.06, STEEL);
        k.bar((0.0, height, 0.0), (1.1, height + 0.15, 0.0), 0.04, STEEL);
        k.slab(
            (0.8, 1.5),
            (height + 0.08, height + 0.22),
            (-0.16, 0.16),
            GREY,
        );
        k.b.mesh.inside = k.p(1.1, height + 5.0, 0.0);
        let y = height + 0.07;
        k.plate(
            [
                (0.85, y, -0.12),
                (1.45, y, -0.12),
                (1.45, y, 0.12),
                (0.85, y, 0.12),
            ],
            LAMP_WHITE,
            Finish::Lit,
        );
        k.soft(0.0, 0.0, (0.2, 0.2), 140);
    });
    b.turned_footprint(at, turn, (0.15, 0.15), f64::from(height));
    b.airy(0.5);
}

/// Guarded way out of the base: barrier, hut, blocks and a post.
fn gate(b: &mut Base<'_>) {
    let (across, along) = GATE;
    let at = (across - 2.0, along - 7.6);
    let shell = |k: &mut Kit<'_, '_>| {
        k.clad((-1.4, 1.4), (0.0, 1.05), (-1.2, 1.2), TAN, Finish::Ribbed);
        k.slab((-1.75, 1.75), (2.55, 2.72), (-1.55, 1.55), DARK);
    };
    b.either(
        at,
        90.0,
        |k| {
            shell(k);
            k.block((-1.35, 1.35), (1.05, 2.55), (-1.15, 1.15), super::GLASS);
        },
        |k| {
            k.block((-1.6, 1.6), (0.0, 0.05), (-1.4, 1.4), CONCRETE_DARK);
            shell(k);
            for (x, z) in [
                (-1.35, -1.15),
                (-1.35, 1.15),
                (1.35, -1.15),
                (1.35, 1.15),
                (0.0, 1.15),
                (0.0, -1.15),
            ] {
                k.block(
                    (x - 0.05, x + 0.05),
                    (1.05, 2.55),
                    (z - 0.05, z + 0.05),
                    WHITE,
                );
            }
            k.slab((-1.45, 1.45), (1.05, 1.10), (-1.25, 1.25), WHITE);
            let b = &mut *k;
            // Clear glass all round, a desk and a lamp inside.
            let c = [(-1.38, -1.18), (1.38, -1.18), (1.38, 1.18), (-1.38, 1.18)];
            for i in 0..4 {
                let (p, q) = (c[i], c[(i + 1) % 4]);
                let pane = [
                    b.p(p.0, 1.1, p.1),
                    b.p(p.0, 2.55, p.1),
                    b.p(q.0, 2.55, q.1),
                    b.p(q.0, 1.1, q.1),
                ];
                b.b.panes.inside = b.p(0.0, 1.8, 0.0);
                b.b.panes
                    .face(pane, [Vec2::ZERO; 4], [0, 0, 0, 60], Finish::Pane);
            }
            k.slab((0.6, 1.3), (1.10, 1.15), (-1.0, 1.0), DARK);
            k.block((0.9, 0.98), (1.15, 1.45), (-0.3, 0.3), BLACK);
            k.b.mesh.inside = k.p(0.0, 9.0, 0.0);
            k.plate(
                [
                    (-0.5, 2.54, -0.1),
                    (0.5, 2.54, -0.1),
                    (0.5, 2.54, 0.1),
                    (-0.5, 2.54, 0.1),
                ],
                LAMP_WHITE,
                Finish::Lit,
            );
            k.block((-0.4, 0.4), (2.72, 3.1), (-0.5, 0.5), GREY);
            k.soft(0.0, 0.0, (1.5, 1.3), 150);
        },
    );
    b.turned_footprint(at, 90.0, (1.6, 1.4), 2.7);
    // Barrier across the road from a counterweighted post.
    let at = (across - 2.0, along - 5.0);
    b.standing(at, 0.0, 1.1, (0.5, 0.3), |k| {
        k.block((-0.25, 0.25), (0.0, 1.05), (-0.2, 0.2), YELLOW);
        k.block((-0.9, -0.25), (0.80, 1.12), (-0.14, 0.14), DARK);
        for i in 0..9 {
            let x = 0.2 + i as f32;
            k.bar(
                (x, 0.95, 0.0),
                (x + 1.0, 0.95, 0.0),
                0.05,
                if i % 2 == 0 { RED } else { WHITE },
            );
        }
        k.block((9.1, 9.25), (0.0, 0.92), (-0.08, 0.08), STEEL);
        k.lathe(
            (4.7, 0.95, 0.055),
            (0.0, 0.0, 1.0),
            &[(0.0, 0.32, RED), (0.02, 0.32, RED), (0.02, 0.0, RED)],
        );
        k.lathe(
            (4.7, 0.95, -0.055),
            (0.0, 0.0, -1.0),
            &[(0.0, 0.32, RED), (0.02, 0.32, RED), (0.02, 0.0, RED)],
        );
        if k.rich() {
            let w = super::kit::text_width("STOP", 0.17);
            k.text(
                "STOP",
                (4.7 - 0.5 * w, 0.87, 0.08),
                (1.0, 0.0, 0.0),
                (0.0, 1.0, 0.0),
                0.17,
                WHITE,
            );
            k.text(
                "STOP",
                (4.7 + 0.5 * w, 0.87, -0.08),
                (-1.0, 0.0, 0.0),
                (0.0, 1.0, 0.0),
                0.17,
                WHITE,
            );
        }
    });
    b.turned_footprint((across - 2.0, along - 0.5), 0.0, (4.7, 0.1), 1.0);
    b.airy(0.4);
    // Blocks that make a lorry slow down, on both lanes in turn.
    for (i, a) in [418.0, 426.0, 434.0].into_iter().enumerate() {
        let l = along + if i % 2 == 0 { 2.2 } else { -2.2 };
        b.standing((a, l), 0.0, 0.8, (1.6, 0.3), |k| {
            let side = [
                (-0.30, 0.0),
                (0.30, 0.0),
                (0.30, 0.18),
                (0.12, 0.42),
                (0.09, 0.85),
                (-0.09, 0.85),
                (-0.12, 0.42),
                (-0.30, 0.18),
            ];
            k.prism(Along::X, &side, (-1.6, 1.6), CONCRETE, Finish::Plain);
            k.plate(
                [
                    (-1.5, 0.50, 0.125),
                    (1.5, 0.50, 0.125),
                    (1.5, 0.75, 0.105),
                    (-1.5, 0.75, 0.105),
                ],
                YELLOW,
                Finish::Hazard,
            );
            k.soft(0.0, 0.0, (1.6, 0.3), 140);
        });
    }
    b.sandbag_post((across - 5.0, along + 8.5), 90.0);
    b.baskets((across - 9.0, along - 9.0), 90.0, 8.0, 2);
    lamp_post(b, (across - 4.0, along - 12.0), 45.0, 5.0);
    board(
        b,
        (across + 6.0, along + 6.5),
        -90.0,
        1.5,
        "STOP",
        WHITE,
        RED,
    );
    board(
        b,
        (across + 14.0, along + 6.5),
        -90.0,
        1.5,
        "ID CHECK",
        BLACK,
        WHITE,
    );
}

/// Air search radar on its trailer inside a ring of baskets.
fn radar(b: &mut Base<'_>, at: (f64, f64)) {
    let body = |k: &mut Kit<'_, '_>| {
        k.clad((-3.0, 1.2), (0.95, 3.2), (-1.2, 1.2), OLIVE, Finish::Ribbed);
        k.slab((-3.2, 3.2), (0.75, 0.95), (-1.2, 1.2), DARK);
        k.block((1.9, 2.7), (0.95, 2.4), (-0.4, 0.4), GREY);
    };
    b.either(
        at,
        35.0,
        |k| {
            body(k);
            k.block((2.2, 2.4), (2.4, 5.4), (-3.2, 3.2), STEEL);
        },
        |k| {
            body(k);
            for x in [-2.2, 2.4] {
                for z in [-1.0, 1.0] {
                    k.wheel(x, z, 0.42, 0.3, OLIVE);
                }
                k.bar((x, 0.42, -0.9), (x, 0.42, 0.9), 0.06, DARK);
                k.block((x - 0.08, x + 0.08), (0.42, 0.78), (-0.5, 0.5), DARK);
            }
            for (x, z) in [(-3.0, -1.5), (-3.0, 1.5), (3.0, -1.5), (3.0, 1.5)] {
                k.bar((x, 0.0, z), (x, 0.9, z), 0.05, STEEL);
                k.lathe(
                    (x, 0.0, z),
                    (0.0, 1.0, 0.0),
                    &[(0.0, 0.18, STEEL), (0.04, 0.18, STEEL), (0.04, 0.0, STEEL)],
                );
                k.bar((x, 0.85, z), (x, 0.85, z.signum() * 1.1), 0.05, STEEL);
            }
            // Turntable and a curved lattice reflector with its feed.
            k.lathe(
                (2.3, 2.4, 0.0),
                (0.0, 1.0, 0.0),
                &[
                    (0.0, 0.42, STEEL),
                    (0.25, 0.42, STEEL),
                    (0.35, 0.2, STEEL),
                    (0.8, 0.16, STEEL),
                ],
            );
            let face =
                |u: f32, v: f32| (2.35 + 0.9 * u * u + 0.35 * v * v, 4.1 + 1.25 * v, 3.2 * u);
            let across = if k.b.fine() { 16 } else { 10 };
            for j in 0..=8 {
                let v = -1.0 + 0.25 * j as f32;
                let row: Vec<_> = (0..=across)
                    .map(|i| face(-1.0 + 2.0 * i as f32 / across as f32, v))
                    .collect();
                k.pipe(&row, if j % 8 == 0 { 0.035 } else { 0.018 }, STEEL);
            }
            for i in 0..=across {
                let u = -1.0 + 2.0 * i as f32 / across as f32;
                let r = if i % across == 0 { 0.035 } else { 0.018 };
                k.pipe(
                    &[
                        face(u, -1.0),
                        face(u, -0.5),
                        face(u, 0.0),
                        face(u, 0.5),
                        face(u, 1.0),
                    ],
                    r,
                    STEEL,
                );
            }
            for u in [-0.5, 0.0, 0.5] {
                k.bar((2.3, 3.0, 0.0), face(u, 0.0), 0.04, STEEL);
                k.bar((2.3, 3.0, 0.0), face(u, -1.0), 0.03, STEEL);
            }
            k.pipe(
                &[(2.3, 3.0, 0.0), (3.6, 2.9, 0.0), (4.5, 3.9, 0.0)],
                0.04,
                DARK,
            );
            k.block((4.35, 4.65), (3.8, 4.15), (-0.7, 0.7), GREY);
            // Cabin door, steps, air unit and a cable to the ground.
            k.plate(
                [
                    (-2.6, 1.05, 1.21),
                    (-1.8, 1.05, 1.21),
                    (-1.8, 3.0, 1.21),
                    (-2.6, 3.0, 1.21),
                ],
                DARK,
                Finish::Plain,
            );
            for i in 0..3 {
                let y = 0.25 + 0.28 * i as f32;
                let z = 1.95 - 0.25 * i as f32;
                k.slab((-2.6, -1.8), (y - 0.03, y), (z - 0.15, z + 0.12), STEEL);
            }
            for x in [-2.58, -1.82] {
                k.bar((x, 0.0, 2.05), (x, 0.98, 1.2), 0.025, STEEL);
            }
            k.block((-0.9, 0.3), (1.5, 2.4), (1.2, 1.5), GREY);
            k.plate(
                [
                    (-0.85, 1.55, 1.51),
                    (0.25, 1.55, 1.51),
                    (0.25, 2.35, 1.51),
                    (-0.85, 2.35, 1.51),
                ],
                DARK,
                Finish::Louvre,
            );
            k.pipe(
                &[
                    (-3.0, 1.2, -0.6),
                    (-3.4, 0.5, -0.6),
                    (-3.8, 0.03, -0.8),
                    (-6.0, 0.03, -1.4),
                ],
                0.035,
                BLACK,
            );
            k.soft(0.0, 0.0, (3.1, 1.2), 140);
        },
    );
    b.turned_footprint(at, 35.0, (3.4, 3.2), 5.0);
    b.airy(0.6);
    for (da, dl, turn) in [(0.0, -9.0, 90.0), (0.0, 9.0, 90.0), (9.0, 0.0, 0.0)] {
        b.baskets((at.0 + da, at.1 + dl), turn, 12.0, 2);
    }
}

/// Fenced park of the base's military vehicles.
fn vehicle_park(b: &mut Base<'_>) {
    let c = PARK.corners();
    for i in 0..4 {
        let (p, q) = (c[i], c[(i + 1) % 4]);
        if i == 0 {
            // The way in from the cross road.
            b.fence_line(p, (PARK_GATE.0, p.1), |_| false);
            b.fence_line((PARK_GATE.1, p.1), q, |_| false);
        } else {
            b.fence_line(p, q, |_| false);
        }
    }
    use Vehicle::{Cargo, Loader, Tanker, Tug, Utility};
    // Bays 5 m wide in two rows, painted by `terrain.frag`.
    let row = |i: usize| 86.5 + 5.0 * i as f64;
    let west = [
        (0, Cargo),
        (1, Cargo),
        (3, Cargo),
        (5, Tanker),
        (6, Tanker),
        (9, Cargo),
        (10, Cargo),
    ];
    for (i, kind) in west {
        let number = format!("{}{:02}", i % 4 + 1, 3 * i + 7);
        b.vehicle(
            (354.0, row(i)),
            90.0,
            kind,
            if i % 3 == 0 { TAN } else { OLIVE },
            &number,
        );
    }
    let east = [
        (0, Utility),
        (1, Utility),
        (2, Utility),
        (4, Utility),
        (6, Tug),
        (7, Loader),
    ];
    for (i, kind) in east {
        let number = format!("{}{:02}", i % 3 + 5, 7 * i + 11);
        b.vehicle(
            (385.0, row(i)),
            -90.0,
            kind,
            if i % 2 == 0 { OLIVE } else { TAN },
            &number,
        );
    }
    // Two lorries under a net in the far corner.
    for l in [138.0, 144.5] {
        b.vehicle((383.0, l), -90.0, Cargo, OLIVE, "214");
    }
    b.net((383.5, 141.2), 90.0, (7.0, 7.6), 4.4);
    lamp_post(b, (369.0, 149.0), 180.0, 8.5);
    lamp_post(b, (377.0, 81.0), 0.0, 8.5);
    board(b, (377.5, 77.2), 0.0, 1.4, "MOTOR POOL", WHITE, OLIVE);
    // Drums and pallets by the fence.
    for (i, (a, l)) in [
        (349.0, 146.0),
        (349.9, 146.2),
        (349.3, 147.0),
        (350.6, 146.9),
    ]
    .into_iter()
    .enumerate()
    {
        b.standing((a, l), 0.0, 0.9, (0.3, 0.3), |k| {
            let c = if i % 2 == 0 { OLIVE } else { GREY };
            let drum = [
                (0.0, 0.29, c),
                (0.28, 0.29, c),
                (0.30, 0.305, c),
                (0.32, 0.29, c),
                (0.58, 0.29, c),
                (0.60, 0.305, c),
                (0.62, 0.29, c),
                (0.88, 0.29, c),
                (0.88, 0.0, c),
            ];
            if k.rich() {
                k.lathe((0.0, 0.0, 0.0), (0.0, 1.0, 0.0), &drum);
            } else {
                k.lathe(
                    (0.0, 0.0, 0.0),
                    (0.0, 1.0, 0.0),
                    &[drum[0], drum[7], drum[8]],
                );
            }
            k.soft(0.0, 0.0, (0.28, 0.28), 150);
        });
    }
}

/// Everything that guards the base.
pub(super) fn build(b: &mut Base<'_>) {
    for w in [
        (300.0, -440.0),
        (446.0, -440.0),
        (446.0, 548.0),
        (300.0, 548.0),
    ]
    .windows(2)
    {
        b.fence_line(w[0], w[1], |mid| {
            mid.0 > 445.0 && (62.0..82.0).contains(&mid.1)
        });
    }
    gate(b);
    vehicle_park(b);
    radar(b, (428.0, 140.0));
    for (at, turn) in [
        ((438.0, -431.0), 45.0),
        ((438.0, 539.0), -45.0),
        ((439.0, 250.0), 90.0),
    ] {
        b.watch_tower(at, turn);
    }
    // Walls and posts behind the flight line, off every taxi route.
    b.blast_wall((219.0, 47.0), 0.0, 14);
    b.blast_wall((219.0, -48.0), 0.0, 14);
    b.sandbag_post((221.0, -64.0), -90.0);
    b.sandbag_post((221.0, 66.0), -90.0);
    b.bunker((229.0, 48.0), -90.0);
    b.bunker((229.0, -48.0), -90.0);
    b.baskets((281.0, -60.0), 0.0, 16.0, 2);
    b.baskets((295.5, -60.0), 0.0, 10.0, 1);
    // Magazines behind a bank of baskets.
    b.baskets((316.0, -346.0), 0.0, 24.0, 2);
    b.sandbag_post((321.0, -312.0), 0.0);
    b.net((290.0, -262.0), 0.0, (6.0, 5.0), 4.0);
    b.vehicle((290.0, -262.0), 0.0, Vehicle::Cargo, OLIVE, "118");
    for (at, turn) in [
        ((445.5, 20.0), -90.0),
        ((445.5, 150.0), -90.0),
        ((445.5, -200.0), -90.0),
    ] {
        board(b, at, turn, 1.5, "RESTRICTED AREA", RED, WHITE);
    }
}

/// Obstruction lamp and lattice detail for the mast, and pipes at the tanks.
pub(super) fn plant(b: &mut Base<'_>) {
    if !b.rich() {
        return;
    }
    for along in [430.0, 462.0, 494.0] {
        let at = (323.0, along);
        b.close_on(at, |b| {
            let mut k = b.kit(at, 90.0);
            // Manifold with valves, up to the tank's wall.
            for z in [-0.8, 0.8] {
                k.pipe(
                    &[
                        (-3.0, 0.45, z),
                        (2.2, 0.45, z),
                        (2.2, 1.1, z),
                        (3.3, 1.1, z),
                    ],
                    0.12,
                    GREY,
                );
                for x in [-1.8, 0.6] {
                    k.lathe(
                        (x - 0.03, 0.45, z),
                        (1.0, 0.0, 0.0),
                        &[
                            (0.0, 0.0, STEEL),
                            (0.0, 0.2, STEEL),
                            (0.06, 0.2, STEEL),
                            (0.06, 0.0, STEEL),
                        ],
                    );
                    k.bar((x, 0.45, z), (x, 0.95, z), 0.03, STEEL);
                    k.lathe(
                        (x, 0.95, z),
                        (0.0, 1.0, 0.0),
                        &[
                            (0.0, 0.18, RED),
                            (0.03, 0.18, RED),
                            (0.03, 0.13, RED),
                            (0.0, 0.13, RED),
                        ],
                    );
                }
                for x in [-2.5, 0.0] {
                    k.block(
                        (x - 0.1, x + 0.1),
                        (0.0, 0.36),
                        (z - 0.1, z + 0.1),
                        CONCRETE,
                    );
                }
            }
            k.soft(-0.4, 0.0, (2.6, 1.0), 110);
        });
        // Stair that winds up the tank.
        b.close_on((337.0, along), |b| {
            let g = b.ground(337.0, along);
            let n = 40;
            let point = |i: usize, r: f64| {
                let t = PI_START + 1.6 * f64::from(i as u32) / f64::from(n);
                (
                    337.0 + r * t.cos(),
                    along + r * t.sin(),
                    9.0 * f64::from(i as u32) / f64::from(n),
                )
            };
            for i in 0..n as usize {
                let (p, q) = (point(i, 11.05), point(i, 11.95));
                let (r, s) = (point(i + 1, 11.05), point(i + 1, 11.95));
                let v = |b: &Base<'_>, c: (f64, f64, f64), y: f64| b.p(c.0, c.1, g + y);
                b.mesh.inside = v(b, p, -5.0);
                let tread = [
                    v(b, p, p.2 + 0.2),
                    v(b, q, p.2 + 0.2),
                    v(b, s, p.2 + 0.2),
                    v(b, r, p.2 + 0.2),
                ];
                b.mesh.quad(tread[0], tread[1], tread[2], tread[3], STEEL);
                let (a, c) = (v(b, q, q.2 + 1.2), v(b, s, s.2 + 1.2));
                b.tube(a, c, 0.025, YELLOW);
                if i % 4 == 0 {
                    let foot = v(b, q, q.2 + 0.2);
                    b.tube(foot, a, 0.02, YELLOW);
                }
            }
        });
        b.close_up((329.0, along + 15.0), |b| {
            let mut k = b.kit((329.0, along + 15.0), 0.0);
            super::gear::fire_bottle(&mut k);
        });
    }
}

/// Where the tanks' stairs begin, radians round the tank.
const PI_START: f64 = 0.45 * TAU;
