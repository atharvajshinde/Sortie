//! What makes a flat wall a building from close by: window frames, doors,
//! gutters, pipes and ladders, and the rooms that can be looked into.

use std::f64::consts::PI;

use glam::{Vec2, Vec3};

use super::gear::{engine, fire_bottle, steps, tool_cabinet};
use super::kit::{Kit, Span};
use super::vehicles::{GREY, INERT, bomb, missile};
use super::{
    BLACK, Base, CONCRETE, CONCRETE_DARK, DOOR, LAMP_WHITE, METAL, Plan, RED, STEEL, WALL_PALE,
    WHITE, YELLOW, rgb,
};
use crate::scenery::{Finish, INDOOR};

const FRAME: [u8; 4] = rgb(196, 192, 180);
const DARK: [u8; 4] = rgb(48, 50, 52);
const LINING: [u8; 4] = rgb(176, 178, 172);
const FLOOR: [u8; 4] = rgb(150, 152, 150);
const WOOD: [u8; 4] = rgb(142, 112, 76);
const LOCKER: [u8; 4] = rgb(112, 126, 134);
const SCREEN: [u8; 4] = [70, 190, 130, 60];
/// Lamps in a room shine by day too: what is not opaque glows.
const TUBE_LIGHT: [u8; 4] = [255, 248, 228, 20];

/// Windows as `scenery.frag` paints them: every 3.2 m, 3.6 m per storey.
const BAY_M: f64 = 3.2;

/// From the start of a wall to its first window bay, so that no window is
/// cut at a corner.
pub(super) fn window_shift(len: f64) -> f64 {
    0.5 * (len - BAY_M * (len / BAY_M).round())
}

impl<'t> Base<'t> {
    /// Kit on wall `k` of a plan: `x` along the wall, `z` out of it. The
    /// fourth wall faces the apron. Also gives the wall's length.
    fn wall_kit(&mut self, at: Plan, k: usize, ground: f64) -> (Kit<'_, 't>, f64) {
        let c = at.corners();
        let (a, b) = (c[k], c[(k + 1) % 4]);
        let len = (b.0 - a.0).hypot(b.1 - a.1);
        (self.kit_at(a, ground, [90.0, 0.0, -90.0, 180.0][k]), len)
    }
}

/// Entrance of a building: two leaves with panes in a frame, a step and a
/// lamp above.
fn entrance(k: &mut Kit<'_, '_>, x: f32, sign: &str) {
    let z = 0.16;
    k.b.mesh.inside = k.p(x, 1.2, -5.0);
    for s in [-1.0, 1.0] {
        let (n, f) = (x + s * 0.02, x + s * 1.14);
        k.plate(
            [(n, 0.03, z), (f, 0.03, z), (f, 2.42, z), (n, 2.42, z)],
            DOOR,
            Finish::Plain,
        );
        let (n, f) = (x + s * 0.28, x + s * 0.90);
        k.window([
            (n, 1.15, z + 0.01),
            (f, 1.15, z + 0.01),
            (f, 2.15, z + 0.01),
            (n, 2.15, z + 0.01),
        ]);
        k.bar(
            (x + s * 0.12, 0.95, z + 0.06),
            (x + s * 0.12, 1.30, z + 0.06),
            0.018,
            STEEL,
        );
        let jamb = (x + s * 1.24 - 0.08, x + s * 1.24 + 0.08);
        k.block(jamb, (0.0, 2.56), (0.0, 0.26), FRAME);
        k.b.mesh.inside = k.p(x, 1.2, -5.0);
    }
    k.slab((x - 1.32, x + 1.32), (2.44, 2.60), (0.0, 0.28), FRAME);
    k.block((x - 1.5, x + 1.5), (0.0, 0.10), (0.0, 1.5), CONCRETE_DARK);
    // Posts below the canopy.
    for s in [-1.0, 1.0] {
        k.bar(
            (x + s * 1.9, 0.0, 2.3),
            (x + s * 1.9, 2.7, 2.3),
            0.05,
            STEEL,
        );
    }
    k.b.mesh.inside = k.p(x, 5.0, 1.2);
    k.plate(
        [
            (x - 0.5, 2.68, 1.0),
            (x + 0.5, 2.68, 1.0),
            (x + 0.5, 2.68, 1.2),
            (x - 0.5, 2.68, 1.2),
        ],
        LAMP_WHITE,
        Finish::Lit,
    );
    if !sign.is_empty() {
        // On the edge of the canopy.
        let h = 0.34;
        let w = super::kit::text_width(sign, h);
        k.slab(
            (x - 0.5 * w - 0.2, x + 0.5 * w + 0.2),
            (2.74, 3.30),
            (2.5, 2.56),
            DARK,
        );
        k.text(
            sign,
            (x - 0.5 * w, 2.85, 2.57),
            (1.0, 0.0, 0.0),
            (0.0, 1.0, 0.0),
            h,
            WHITE,
        );
    }
    k.soft(x, 0.8, (1.4, 0.8), 120);
}

/// Frame, sill and lintel round a window from `x` and `y`.
fn window_frame(k: &mut Kit<'_, '_>, x: f32, y: f32) {
    let (w, h) = (1.7, 1.45);
    k.slab(
        (x - 0.14, x + w + 0.14),
        (y - 0.12, y - 0.02),
        (0.0, 0.17),
        FRAME,
    );
    k.slab(
        (x - 0.08, x + w + 0.08),
        (y + h, y + h + 0.09),
        (0.0, 0.10),
        FRAME,
    );
    for a in [x - 0.08, x + w] {
        k.block((a, a + 0.08), (y - 0.02, y + h), (0.0, 0.09), FRAME);
    }
    k.block(
        (x + 0.5 * w - 0.03, x + 0.5 * w + 0.03),
        (y - 0.02, y + h),
        (0.0, 0.05),
        FRAME,
    );
    if k.b.fine() {
        k.block((x, x + w), (y + 0.95, y + 1.0), (0.0, 0.04), FRAME);
        // Blinds, drawn to different heights.
        let pick = ((x * 13.7 + y * 7.1).sin() * 43.0).fract().abs();
        let low = y + h - 0.15 - 0.9 * pick;
        k.b.mesh.inside = k.p(x, y, -5.0);
        k.plate(
            [
                (x, low, 0.012),
                (x + w, low, 0.012),
                (x + w, y + h, 0.012),
                (x, y + h, 0.012),
            ],
            WALL_PALE,
            Finish::Louvre,
        );
    }
}

/// Frames, gutters, pipes, cables, air units and a ladder on the outside of
/// a building; `sign` over its door if it has one.
pub(super) fn dress(b: &mut Base<'_>, at: Plan, height: f64, windows: bool, sign: Option<&str>) {
    let (ma, ml) = at.mid();
    let g = b.ground(ma, ml);
    let h = height as f32;
    for wall in 0..4 {
        // A part of its own per wall, in the cell where the wall is.
        let c = at.corners();
        let (p, q) = (c[wall], c[(wall + 1) % 4]);
        b.close_on((0.5 * (p.0 + q.0), 0.5 * (p.1 + q.1)), |b| {
            let rich = b.rich();
            let (mut k, len) = b.wall_kit(at, wall, g);
            let l = len as f32;
            let front = wall == 3 && sign.is_some();
            if let (true, Some(sign)) = (front, sign) {
                entrance(&mut k, 0.5 * l, if rich { sign } else { "" });
            }
            if !rich {
                return;
            }
            if windows {
                let shift = window_shift(len);
                for i in 0..(len / BAY_M).round() as usize {
                    let x = (shift + 0.75 + BAY_M * i as f64) as f32;
                    let mut y = 1.05;
                    while y + 1.6 < h {
                        let by_door = front && y < 3.0 && (x + 0.85 - 0.5 * l).abs() < 2.6;
                        if !by_door {
                            window_frame(&mut k, x, y);
                            // Some rooms have an air unit under the window.
                            if (i * 5 + wall * 3 + y as usize).is_multiple_of(7) {
                                air_unit(&mut k, x + 0.4, y - 0.85);
                            }
                        }
                        y += 3.6;
                    }
                }
            }
            // Gutter below the parapet, down pipes, and a plinth.
            let y = h - 0.26;
            k.bar((0.0, y, 0.10), (l, y, 0.10), 0.06, STEEL);
            for x in [0.35, l - 0.35] {
                k.bar((x, 0.12, 0.10), (x, y, 0.10), 0.045, STEEL);
                k.bar((x, 0.12, 0.10), (x, 0.05, 0.28), 0.045, STEEL);
                let mut yb = 0.8;
                while yb < h - 0.5 {
                    k.block((x - 0.08, x + 0.08), (yb, yb + 0.05), (0.0, 0.15), STEEL);
                    yb += 1.8;
                }
            }
            k.block((0.0, l), (-0.3, 0.28), (0.0, 0.05), CONCRETE_DARK);
            // Cable duct, junction box and lamps.
            let x = 0.8;
            k.block((x, x + 0.06), (0.3, h - 0.4), (0.0, 0.05), GREY);
            k.block((x - 0.17, x + 0.23), (1.1, 1.7), (0.0, 0.16), GREY);
            if wall == 1 {
                ladder(&mut k, 1.8, h);
            }
            let mut x = 5.0;
            while x < l - 2.0 {
                k.slab((x - 0.10, x + 0.10), (3.05, 3.17), (0.0, 0.26), DARK);
                k.b.mesh.inside = k.p(x, 5.0, 0.1);
                k.plate(
                    [
                        (x - 0.08, 3.045, 0.06),
                        (x + 0.08, 3.045, 0.06),
                        (x + 0.08, 3.045, 0.24),
                        (x - 0.08, 3.045, 0.24),
                    ],
                    LAMP_WHITE,
                    Finish::Lit,
                );
                x += 12.8;
            }
        });
    }
    // Dark line where the walls meet the ground.
    b.close_on((ma, ml), |b| {
        let mut k = b.kit((ma, ml), 0.0);
        let half = (0.5 * (at.l1 - at.l0) as f32, 0.5 * (at.a1 - at.a0) as f32);
        k.soft(0.0, 0.0, (half.0 + 0.15, half.1 + 0.15), 130);
    });
}

fn air_unit(k: &mut Kit<'_, '_>, x: f32, y: f32) {
    let y = y.max(0.3);
    k.slab((x, x + 0.85), (y, y + 0.6), (0.06, 0.40), WHITE);
    k.b.mesh.inside = k.p(x, y, 0.0);
    k.lathe(
        (x + 0.34, y + 0.30, 0.40),
        (0.0, 0.0, 1.0),
        &[
            (0.0, 0.25, DARK),
            (0.02, 0.23, DARK),
            (0.02, 0.06, GREY),
            (0.03, 0.0, GREY),
        ],
    );
    k.pipe(
        &[
            (x + 0.8, y + 0.2, 0.05),
            (x + 0.95, y + 0.2, 0.05),
            (x + 0.95, y + 0.9, 0.03),
        ],
        0.02,
        WHITE,
    );
    for a in [x + 0.08, x + 0.77] {
        k.block((a - 0.02, a + 0.02), (y - 0.05, y), (0.0, 0.38), STEEL);
    }
}

/// Ladder to the roof, with a cage from 2.5 m up.
fn ladder(k: &mut Kit<'_, '_>, x: f32, h: f32) {
    let top = h + 1.1;
    for z in [x - 0.24, x + 0.24] {
        k.bar((z, 0.25, 0.22), (z, top, 0.22), 0.022, STEEL);
        for y in [0.5, 0.5 * h, h - 0.3] {
            k.bar((z, y, 0.0), (z, y, 0.22), 0.018, STEEL);
        }
    }
    for i in 0..((h - 0.3) / 0.3) as usize {
        let y = 0.45 + 0.3 * i as f32;
        k.bar((x - 0.24, y, 0.22), (x + 0.24, y, 0.22), 0.013, STEEL);
    }
    let hoop = [
        (-0.24, 0.22),
        (-0.36, 0.55),
        (-0.18, 0.88),
        (0.18, 0.88),
        (0.36, 0.55),
        (0.24, 0.22),
    ];
    let mut y = 2.5;
    while y < top {
        let ring: Vec<_> = hoop.iter().map(|(a, z)| (x + a, y, *z)).collect();
        k.pipe(&ring, 0.012, STEEL);
        y += 0.9;
    }
    for (a, z) in &hoop[1..5] {
        k.bar((x + a, 2.5, *z), (x + a, top, *z), 0.012, STEEL);
    }
}

/// Shape of an arched hall: how high it rises over its side walls.
#[derive(Debug, Clone, Copy)]
pub(super) struct Hall {
    pub(super) at: Plan,
    pub(super) rise: f64,
    pub(super) wall_h: f64,
    /// Half the width of the open doorway.
    pub(super) open_half_m: f64,
}

impl Hall {
    /// Point on the inner skin, `scale` of the outer one, at `t` from 0 to 1.
    fn skin(&self, scale: f64, t: f64) -> (f32, f32) {
        let half = 0.5 * (self.at.l1 - self.at.l0);
        let a = PI * t;
        let y = (self.wall_h + self.rise * a.sin()) * scale;
        ((-half * scale * a.cos()) as f32, y as f32)
    }

    /// Half the width inside at a height.
    fn half_at(&self, y: f64) -> f32 {
        let half = 0.5 * (self.at.l1 - self.at.l0) * 0.93;
        let over = ((y / 0.93 - self.wall_h) / self.rise).clamp(0.0, 1.0);
        (half * (1.0 - over * over).sqrt()) as f32
    }
}

/// The inside of a hall with its lining, ribs, lamps and floor. The kit's
/// `x` runs from the doorway to the back.
fn shell(k: &mut Kit<'_, '_>, hall: &Hall, depth: f32, finish: Finish, color: [u8; 4]) {
    let seg = if k.rich() { 28 } else { 14 };
    let ring = |i: usize, scale: f64| hall.skin(scale, i as f64 / seg as f64);
    let skin = |k: &mut Kit<'_, '_>,
                a: (f32, f32),
                b: (f32, f32),
                x: Span,
                c: [u8; 4],
                f: Finish,
                run: f32| {
        // Seen from inside: the solid lies beyond the surface.
        k.b.mesh.inside =
            k.p(0.5 * (x.0 + x.1), 1.0, 0.0) + (k.p(0.0, a.1, a.0) - k.p(0.0, 1.0, 0.0)) * 3.0;
        let pts = [
            k.p(x.0, a.1, a.0),
            k.p(x.0, b.1, b.0),
            k.p(x.1, b.1, b.0),
            k.p(x.1, a.1, a.0),
        ];
        let step = (b.0 - a.0).hypot(b.1 - a.1);
        let uv = [(x.0, run), (x.0, run + step), (x.1, run + step), (x.1, run)];
        k.b.mesh.face(pts, uv.map(Vec2::from), c, f);
    };
    let mut run = 0.0;
    let half = hall.half_at(0.0);
    let y = (hall.wall_h * 0.93) as f32;
    for s in [-1.0, 1.0] {
        if y > 0.0 {
            skin(
                k,
                (s * half, 0.0),
                (s * half, y),
                (0.0, depth),
                color,
                finish,
                0.0,
            );
        }
    }
    let ribs = if k.rich() { (depth / 5.0) as usize } else { 0 };
    for i in 0..seg {
        let (a, b) = (ring(i, 0.93), ring(i + 1, 0.93));
        skin(k, a, b, (0.0, depth), color, finish, run);
        run += (b.0 - a.0).hypot(b.1 - a.1);
        // Closed back wall, as strips down to the floor.
        k.b.mesh.inside = k.p(depth + 5.0, 2.0, 0.0);
        let back = [
            k.p(depth, 0.0, a.0),
            k.p(depth, a.1, a.0),
            k.p(depth, b.1, b.0),
            k.p(depth, 0.0, b.0),
        ];
        let uv = [(a.0, 0.0), (a.0, a.1), (b.0, b.1), (b.0, 0.0)];
        k.b.mesh.face(back, uv.map(Vec2::from), color, finish);
        for r in 0..=ribs {
            if ribs == 0 {
                break;
            }
            let x = (0.3 + r as f32 * (depth - 0.6) / ribs as f32).min(depth - 0.25);
            let (c, d) = (ring(i, 0.905), ring(i + 1, 0.905));
            skin(k, c, d, (x - 0.14, x + 0.14), STEEL, Finish::Plain, 0.0);
            for e in [x - 0.14, x + 0.14] {
                k.b.mesh.inside = k.p(x, 0.5 * (a.1 + c.1), a.0);
                let web = [
                    k.p(e, a.1, a.0),
                    k.p(e, b.1, b.0),
                    k.p(e, d.1, d.0),
                    k.p(e, c.1, c.0),
                ];
                k.b.mesh.face(web, [Vec2::ZERO; 4], STEEL, Finish::Plain);
            }
        }
    }
    for r in 0..=ribs {
        if ribs == 0 || y <= 0.0 {
            break;
        }
        let x = (0.3 + r as f32 * (depth - 0.6) / ribs as f32).min(depth - 0.25);
        for s in [-1.0, 1.0] {
            let z = (s * half, s * (half - 0.28));
            k.block(
                (x - 0.14, x + 0.14),
                (0.0, y + 0.2),
                (z.0.min(z.1), z.0.max(z.1)),
                STEEL,
            );
        }
    }
    // Floor with a yellow line round the working area.
    k.b.mesh.inside = k.p(0.0, -5.0, 0.0);
    let floor = |k: &mut Kit<'_, '_>, x: Span, z: Span, y: f32, c: [u8; 4], f: Finish| {
        k.plate(
            [(x.0, y, z.0), (x.1, y, z.0), (x.1, y, z.1), (x.0, y, z.1)],
            c,
            f,
        );
    };
    floor(k, (-1.8, depth), (-half, half), 0.0, FLOOR, Finish::Panels);
    let (w, d) = (half * 0.62, depth - 5.0);
    for (x, z) in [
        ((0.5, d), (-w, 0.12 - w)),
        ((0.5, d), (w - 0.12, w)),
        ((d - 0.12, d), (-w, w)),
        ((-1.0, d - 3.0), (-0.08, 0.08)),
    ] {
        floor(k, x, z, 0.012, YELLOW, Finish::Plain);
    }
    // Ramp down to the apron.
    k.plate(
        [
            (-1.8, 0.0, -half),
            (-1.8, 0.0, half),
            (-2.1, -0.04, half),
            (-2.1, -0.04, -half),
        ],
        CONCRETE_DARK,
        Finish::Plain,
    );
}

/// Lamp with a reflector hanging from the roof, and its cable.
fn high_bay(k: &mut Kit<'_, '_>, x: f32, y: f32, z: f32, roof: f32) {
    k.bar((x, y, z), (x, roof, z), 0.012, BLACK);
    let p = [(0.0, 0.08, GREY), (0.10, 0.10, GREY), (0.38, 0.30, GREY)];
    k.lathe((x, y, z), (0.0, -1.0, 0.0), &p);
    k.lathe(
        (x, y - 0.36, z),
        (0.0, -1.0, 0.0),
        &[(0.0, 0.27, TUBE_LIGHT), (0.01, 0.0, TUBE_LIGHT)],
    );
}

/// Row of lockers with their backs to the wall behind them; `x` along it.
fn lockers(k: &mut Kit<'_, '_>, n: usize) {
    let w = 0.45;
    let l = n as f32 * w;
    k.block((0.0, l), (0.0, 1.95), (-0.5, 0.0), LOCKER);
    if !k.rich() {
        return;
    }
    k.b.mesh.inside = k.p(0.5 * l, 1.0, -0.25);
    for i in 0..n {
        let x = i as f32 * w;
        k.plate(
            [
                (x, 0.05, 0.006),
                (x + 0.015, 0.05, 0.006),
                (x + 0.015, 1.92, 0.006),
                (x, 1.92, 0.006),
            ],
            DARK,
            Finish::Plain,
        );
        k.plate(
            [
                (x + 0.10, 1.60, 0.006),
                (x + 0.35, 1.60, 0.006),
                (x + 0.35, 1.84, 0.006),
                (x + 0.10, 1.84, 0.006),
            ],
            DARK,
            Finish::Louvre,
        );
        k.bar((x + 0.38, 0.95, 0.02), (x + 0.38, 1.10, 0.02), 0.010, STEEL);
    }
}

/// Work bench with a vice, a lamp, and tools on a board behind it.
fn bench(k: &mut Kit<'_, '_>) {
    k.slab((0.0, 2.6), (0.84, 0.90), (-0.75, 0.0), WOOD);
    for x in [0.06, 2.54] {
        for z in [-0.70, -0.06] {
            k.block(
                (x - 0.04, x + 0.04),
                (0.0, 0.84),
                (z - 0.04, z + 0.04),
                STEEL,
            );
        }
    }
    if !k.rich() {
        return;
    }
    k.slab((0.1, 2.5), (0.22, 0.26), (-0.72, -0.05), STEEL);
    k.block((0.3, 0.9), (0.26, 0.55), (-0.6, -0.15), INERT);
    k.block((1.3, 1.8), (0.26, 0.48), (-0.6, -0.2), GREY);
    k.block((0.2, 0.42), (0.90, 1.08), (-0.28, -0.05), STEEL);
    k.bar((0.31, 1.0, -0.05), (0.31, 1.0, 0.12), 0.016, STEEL);
    k.slab((0.0, 2.6), (1.10, 1.95), (-0.80, -0.76), GREY);
    for i in 0..9 {
        let x = 0.25 + 0.26 * i as f32;
        let l = 0.18 + 0.05 * (i * 3 % 4) as f32;
        k.bar(
            (x, 1.80, -0.74),
            (x, 1.80 - l, -0.74),
            0.014,
            if i % 3 == 0 { RED } else { STEEL },
        );
        k.block(
            (x - 0.03, x + 0.03),
            (1.76 - l, 1.80 - l),
            (-0.76, -0.72),
            STEEL,
        );
    }
    k.slab((0.8, 1.9), (2.02, 2.08), (-0.6, -0.4), WHITE);
    k.b.mesh.inside = k.p(1.3, 5.0, -0.5);
    k.plate(
        [
            (0.85, 2.015, -0.57),
            (1.85, 2.015, -0.57),
            (1.85, 2.015, -0.43),
            (0.85, 2.015, -0.43),
        ],
        TUBE_LIGHT,
        Finish::Plain,
    );
    for x in [0.9, 1.8] {
        k.bar((x, 2.05, -0.5), (x, 1.93, -0.77), 0.012, STEEL);
    }
}

/// Shelves with boxes and cans.
fn shelves(k: &mut Kit<'_, '_>) {
    for x in [0.0, 1.2, 2.4] {
        for z in [-0.55, -0.02] {
            k.block(
                (x - 0.03, x + 0.03),
                (0.0, 2.3),
                (z - 0.03, z + 0.03),
                STEEL,
            );
        }
    }
    for (row, y) in [0.25, 0.95, 1.65].into_iter().enumerate() {
        k.slab((0.0, 2.4), (y - 0.04, y), (-0.58, 0.0), GREY);
        if k.rich() {
            for i in 0..5 {
                let x = 0.12 + 0.46 * i as f32;
                let tall = 0.22 + 0.08 * ((i + row * 2) % 4) as f32;
                let c = [WOOD, rgb(92, 96, 72), GREY, RED][(i * 3 + row) % 4];
                k.block((x, x + 0.34), (y, y + tall), (-0.5, -0.08), c);
            }
        }
    }
}

/// Fits out the hangar whose door stands open.
pub(super) fn hangar_inside(b: &mut Base<'_>, hall: Hall) {
    let at = hall.at;
    let (ma, ml) = at.mid();
    let g = b.ground(ma, ml) + 0.04;
    let depth = (at.a1 - at.a0 - 2.4) as f32;
    b.close_on((ma, ml), |b| {
        b.mesh.flag = INDOOR;
        let mut k = b.kit_at((at.a0 + 2.0, ml), g, 90.0);
        // The kit's right is now against the runway's direction.
        shell(&mut k, &hall, depth, Finish::Ribbed, LINING);
        let half = hall.half_at(0.0);
        let top = hall.skin(0.93, 0.5).1;
        let rows: &[f32] = if k.rich() { &[-0.5, 0.0, 0.5] } else { &[0.0] };
        let columns = if k.rich() { 5 } else { 2 };
        for i in 0..columns {
            let x = depth * (i as f32 + 0.5) / columns as f32;
            for r in rows {
                let z = r * half;
                let roof = hall.skin(0.93, 0.5 - f64::from(*r) * 0.33).1;
                high_bay(&mut k, x, top - 3.2, z, roof);
            }
        }
        // Crane beam across the hall with its trolley and hook.
        let (x, y) = (0.58 * depth, top - 4.3);
        k.slab(
            (x - 0.2, x + 0.2),
            (y, y + 0.55),
            (-half + 0.3, half - 0.3),
            YELLOW,
        );
        k.slab((x - 0.4, x + 0.4), (y - 0.3, y), (1.6, 2.4), DARK);
        k.bar((x, y - 0.3, 2.0), (x, 3.4, 2.0), 0.02, STEEL);
        k.lathe(
            (x, 3.4, 2.0),
            (0.0, -1.0, 0.0),
            &[
                (0.0, 0.05, YELLOW),
                (0.05, 0.16, YELLOW),
                (0.3, 0.16, YELLOW),
                (0.35, 0.05, STEEL),
                (0.6, 0.03, STEEL),
            ],
        );
        if k.rich() {
            k.text(
                "5 T",
                (x - 0.21, y + 0.12, -0.6),
                (0.0, 0.0, 1.0),
                (0.0, 1.0, 0.0),
                0.32,
                BLACK,
            );
        }
        // Door and lit window of the office in the back wall, and a sign.
        let z = -0.45 * half;
        k.block((depth - 0.12, depth), (0.0, 2.15), (z - 0.5, z + 0.5), DOOR);
        k.b.mesh.inside = k.p(depth + 4.0, 1.0, 0.0);
        let x = depth - 0.03;
        k.plate(
            [
                (x, 1.0, z + 1.2),
                (x, 1.0, z + 3.6),
                (x, 2.2, z + 3.6),
                (x, 2.2, z + 1.2),
            ],
            [255, 226, 168, 110],
            Finish::Plain,
        );
        for i in 0..4 {
            let zz = z + 1.2 + 0.8 * i as f32;
            k.block((x - 0.06, x), (0.95, 2.25), (zz - 0.04, zz + 0.04), STEEL);
        }
        if k.rich() {
            let w = super::kit::text_width("NO SMOKING", 0.7);
            k.text(
                "NO SMOKING",
                (depth - 0.05, 5.0, -0.5 * w),
                (0.0, 0.0, 1.0),
                (0.0, 1.0, 0.0),
                0.7,
                RED,
            );
        }
        // Flag with an invented badge: a falling hawk in a ring.
        k.block(
            (depth - 0.04, depth),
            (3.2, 5.6),
            (0.42 * half, 0.42 * half + 3.4),
            rgb(34, 50, 84),
        );
        k.b.mesh.inside = k.p(depth + 4.0, 1.0, 0.0);
        badge(&mut k, (depth - 0.06, 4.4, 0.42 * half + 1.7), 0.9);
    });
    // Furniture along both walls and an engine on its trolley.
    let half = f64::from(hall.half_at(1.9));
    let put = |b: &mut Base<'_>, x: f64, z: f64, turn: f64, build: &dyn Fn(&mut Kit<'_, '_>)| {
        let p = (at.a0 + 2.0 + x, ml - z);
        b.close_on(p, |b| {
            b.mesh.flag = INDOOR;
            build(&mut b.kit_at(p, g, turn));
        });
    };
    let edge = half - 0.75;
    // Kits here look along the wall, their right towards the hall's middle.
    put(b, 6.0, edge, 90.0, &|k| mirrored(k, &|k| lockers(k, 12)));
    put(b, 14.0, edge, 90.0, &|k| mirrored(k, &bench));
    put(b, 18.0, -edge, 90.0, &|k| lockers(k, 8));
    put(b, 24.0, -0.35 * half, 90.0, &engine);
    put(b, 30.0, 0.30 * half, 60.0, &steps);
    if b.rich() {
        put(b, 19.0, edge, 90.0, &|k| mirrored(k, &bench));
        put(b, 9.0, -edge, 90.0, &shelves);
        put(b, 13.0, -edge, 90.0, &shelves);
        put(b, 24.0, -0.62 * half, 90.0, &tool_cabinet);
        put(b, 12.0, 0.70 * half, 90.0, &tool_cabinet);
        put(b, 2.5, 0.78 * half, 0.0, &fire_bottle);
    }
    door_leaves(b, &hall, g);
}

/// Builds with the kit's right turned to its left.
fn mirrored(k: &mut Kit<'_, '_>, build: &dyn Fn(&mut Kit<'_, '_>)) {
    k.right = -k.right;
    build(k);
    k.right = -k.right;
}

/// Invented squadron badge: a ring and a diving bird of three shapes, on a
/// wall that faces the kit's back.
fn badge(k: &mut Kit<'_, '_>, at: (f32, f32, f32), r: f32) {
    let (x, y, z) = at;
    let gold = rgb(212, 170, 60);
    let n = k.b.sides(r);
    let point = |i: usize, r: f32| {
        let (s, c) = (std::f32::consts::TAU * i as f32 / n as f32).sin_cos();
        (x, y + r * s, z + r * c)
    };
    for i in 0..n {
        k.plate(
            [
                point(i, r),
                point(i + 1, r),
                point(i + 1, 0.86 * r),
                point(i, 0.86 * r),
            ],
            gold,
            Finish::Plain,
        );
    }
    let q = |u: f32, v: f32| (x, y + v * r, z + u * r);
    k.plate(
        [q(0.0, -0.62), q(0.12, 0.1), q(0.0, 0.5), q(-0.12, 0.1)],
        WHITE,
        Finish::Plain,
    );
    for s in [-1.0, 1.0] {
        k.plate(
            [
                q(s * 0.08, 0.05),
                q(s * 0.72, 0.42),
                q(s * 0.55, 0.05),
                q(s * 0.08, -0.22),
            ],
            WHITE,
            Finish::Plain,
        );
    }
}

/// Rails and frames of the hall's sliding door, and lamps beside it.
fn door_leaves(b: &mut Base<'_>, hall: &Hall, g: f64) {
    let at = hall.at;
    let ml = at.mid().1;
    let front = (at.a0 + 1.0, ml);
    let open = hall.open_half_m as f32;
    b.close_on(front, |b| {
        let mut k = b.kit_at((at.a0 + 2.0, ml), g - 0.04, 90.0);
        let half = hall.half_at(0.0);
        // Two rails flush with the floor.
        for x in [-0.55, -0.25] {
            k.block((x - 0.03, x + 0.03), (0.0, 0.035), (-half, half), STEEL);
        }
        for s in [-1.0, 1.0] {
            // Edge post and braces of the outermost open leaf.
            let z = s * (open + 0.12);
            let y = hall
                .skin(
                    0.93,
                    (0.5 + f64::from(z) * 0.5 / f64::from(half)).clamp(0.05, 0.95),
                )
                .1;
            k.block((-0.65, -0.05), (0.03, y - 0.25), (z - 0.12, z + 0.12), DOOR);
            let mut yy = 1.5;
            while k.rich() && yy < y - 0.6 {
                let out = s * (half - 0.4);
                k.block(
                    (-0.12, -0.02),
                    (yy, yy + 0.12),
                    (z.min(out), z.max(out)),
                    STEEL,
                );
                yy += 1.5;
            }
            // Lamp on the frame, where that is upright.
            if hall.wall_h <= 0.0 {
                continue;
            }
            let zz = s * (half + 0.2);
            k.slab((-2.5, -2.0), (4.4, 4.6), (zz - 0.2, zz + 0.2), DARK);
            k.b.mesh.inside = k.p(-2.2, 9.0, zz);
            k.plate(
                [
                    (-2.45, 4.39, zz - 0.16),
                    (-2.05, 4.39, zz - 0.16),
                    (-2.05, 4.39, zz + 0.16),
                    (-2.45, 4.39, zz + 0.16),
                ],
                LAMP_WHITE,
                Finish::Lit,
            );
        }
    });
}

/// Fits out the open hardened shelter.
pub(super) fn shelter_inside(b: &mut Base<'_>, hall: Hall) {
    let at = hall.at;
    let (ma, ml) = at.mid();
    let g = b.ground(ma, ml) + 0.04;
    let depth = (at.a1 - at.a0 - 2.4) as f32;
    b.close_on((ma, ml), |b| {
        b.mesh.flag = INDOOR;
        let mut k = b.kit_at((at.a0 + 2.0, ml), g, 90.0);
        shell(&mut k, &hall, depth, Finish::Panels, CONCRETE);
        let top = hall.skin(0.93, 0.5).1;
        for i in 0..5 {
            let x = depth * (i as f32 + 0.5) / 5.0;
            for z in [-3.2, 3.2] {
                let roof = top * (1.0 - (z / 11.2_f32).powi(2)).sqrt();
                let y = roof - 0.9;
                k.slab(
                    (x - 0.8, x + 0.8),
                    (y, y + 0.08),
                    (z - 0.14, z + 0.14),
                    GREY,
                );
                k.b.mesh.inside = k.p(x, y + 5.0, z);
                k.plate(
                    [
                        (x - 0.75, y - 0.01, z - 0.10),
                        (x + 0.75, y - 0.01, z - 0.10),
                        (x + 0.75, y - 0.01, z + 0.10),
                        (x - 0.75, y - 0.01, z + 0.10),
                    ],
                    TUBE_LIGHT,
                    Finish::Plain,
                );
                for e in [x - 0.7, x + 0.7] {
                    k.bar((e, y + 0.05, z), (e, roof, z), 0.012, STEEL);
                }
            }
        }
        // Air duct along one side, held by straps.
        let duct = (hall.half_at(4.4) - 0.7, 4.4);
        k.bar(
            (0.5, duct.1, duct.0),
            (depth - 0.4, duct.1, duct.0),
            0.38,
            METAL,
        );
        for i in 0..6 {
            let x = 1.0 + 5.4 * i as f32;
            k.bar(
                (x, duct.1, duct.0),
                (x, duct.1 + 1.6, duct.0 - 0.9),
                0.025,
                STEEL,
            );
        }
        let w = super::kit::text_width("SHELTER 2", 0.6);
        k.text(
            "SHELTER 2",
            (depth - 0.05, 4.6, -0.5 * w),
            (0.0, 0.0, 1.0),
            (0.0, 1.0, 0.0),
            0.6,
            DARK,
        );
        k.block((depth - 0.10, depth), (0.0, 2.1), (3.4, 4.4), DOOR);
        k.b.mesh.inside = k.p(depth + 4.0, 1.0, 0.0);
        badge(&mut k, (depth - 0.06, 3.2, 0.0), 0.8);
    });
    let put = |b: &mut Base<'_>, x: f64, z: f64, turn: f64, build: &dyn Fn(&mut Kit<'_, '_>)| {
        let p = (at.a0 + 2.0 + x, ml - z);
        b.close_on(p, |b| {
            b.mesh.flag = INDOOR;
            build(&mut b.kit_at(p, g, turn));
        });
    };
    let edge = f64::from(hall.half_at(2.3)) - 0.8;
    put(b, 8.0, edge, 90.0, &|k| mirrored(k, &|k| lockers(k, 9)));
    put(b, 14.0, edge, 90.0, &|k| mirrored(k, &bench));
    put(b, 20.0, -edge, 90.0, &shelves);
    put(b, 3.0, edge, 0.0, &fire_bottle);
    put(b, 24.0, 5.0, 90.0, &tool_cabinet);
    put(b, 25.5, -4.0, 60.0, &steps);
    // Rack of practice missiles and two bombs on trestles.
    put(b, 10.0, -edge + 0.4, 90.0, &|k| {
        for x in [-1.1, 1.1] {
            for z in [-0.35, 0.35] {
                k.bar((x, 0.0, z), (x, 1.7, z), 0.04, STEEL);
            }
            for y in [0.5, 1.05, 1.6] {
                k.slab((x - 0.05, x + 0.05), (y - 0.05, y), (-0.38, 0.38), YELLOW);
            }
        }
        for y in [0.585, 1.135] {
            missile(k, -1.8, y, 0.0, 3.6);
        }
    });
    put(b, 15.5, -edge + 0.5, 90.0, &|k| {
        for x in [-0.45, 0.5] {
            k.slab((x - 0.06, x + 0.06), (0.0, 0.62), (-0.6, 0.6), WOOD);
        }
        for z in [-0.32, 0.32] {
            bomb(k, -1.2, 0.757, z);
        }
    });
    door_leaves(b, &hall, g);
}

/// The room at the top of the control tower, seen through clear panes.
/// `ring(side, radius)` gives the corners of its eight sides.
pub(super) fn tower_cab(
    b: &mut Base<'_>,
    mid: (f64, f64),
    g: f64,
    ring: &dyn Fn(usize, f64) -> (f64, f64),
) {
    b.close_on(mid, |b| {
        let rich = b.rich();
        let lift = |b: &Base<'_>, q: (f64, f64), y: f64| b.p(q.0, q.1, g + y);
        for s in 0..8 {
            let (l0, l1) = (ring(s, 4.3), ring(s + 1, 4.3));
            let (h0, h1) = (ring(s, 5.1), ring(s + 1, 5.1));
            let pane = [
                lift(b, l0, 22.6),
                lift(b, h0, 25.6),
                lift(b, h1, 25.6),
                lift(b, l1, 22.6),
            ];
            b.panes.inside = lift(b, mid, 24.0);
            b.panes
                .face(pane, [Vec2::ZERO; 4], [0, 0, 0, 64], Finish::Pane);
            // Posts between the panes, and the rails above and below.
            b.tube(pane[0], pane[1], 0.07, FRAME);
            b.tube(pane[0], pane[3], 0.06, FRAME);
            b.tube(pane[1], pane[2], 0.06, FRAME);
            b.mesh.flag = INDOOR;
            let (i0, i1) = (ring(s, 4.22), ring(s + 1, 4.22));
            let (d0, d1) = (ring(s, 3.3), ring(s + 1, 3.3));
            let quad = |b: &mut Base<'_>, q: [Vec3; 4], inside: Vec3, c: [u8; 4]| {
                b.mesh.inside = inside;
                b.mesh.quad(q[0], q[1], q[2], q[3], c);
            };
            // Wall lining, desk top and its front, floor and ceiling.
            let far = lift(b, (2.0 * i0.0 - mid.0, 2.0 * i0.1 - mid.1), 22.0);
            let q = [
                lift(b, i0, 21.6),
                lift(b, i0, 22.6),
                lift(b, i1, 22.6),
                lift(b, i1, 21.6),
            ];
            quad(b, q, far, LINING);
            let low = lift(b, mid, 10.0);
            let q = [
                lift(b, i0, 22.45),
                lift(b, i1, 22.45),
                lift(b, d1, 22.38),
                lift(b, d0, 22.38),
            ];
            quad(b, q, low, DARK);
            let q = [
                lift(b, d0, 21.64),
                lift(b, d0, 22.38),
                lift(b, d1, 22.38),
                lift(b, d1, 21.64),
            ];
            quad(b, q, far, GREY);
            let centre = lift(b, mid, 21.64);
            let (f0, f1) = (lift(b, i0, 21.64), lift(b, i1, 21.64));
            b.mesh.inside = low;
            b.mesh.triangle(centre, f0, f1, rgb(70, 78, 84));
            let (c0, c1) = (ring(s, 5.0), ring(s + 1, 5.0));
            let (c0, c1) = (lift(b, c0, 25.55), lift(b, c1, 25.55));
            b.mesh.inside = lift(b, mid, 40.0);
            let centre = lift(b, mid, 25.55);
            b.mesh.triangle(centre, c0, c1, WHITE);
            if rich && s % 2 == 0 {
                // Screen and a chair at every other side.
                let half = |a: (f64, f64), b: (f64, f64)| (0.5 * (a.0 + b.0), 0.5 * (a.1 + b.1));
                let m = half(d0, d1);
                let out = (m.0 - mid.0, m.1 - mid.1);
                let turn = out.0.atan2(out.1).to_degrees();
                let mut k = b.kit_at((mid.0 + out.0 * 1.1, mid.1 + out.1 * 1.1), g + 22.40, turn);
                k.b.mesh.flag = INDOOR;
                for z in [-0.42, 0.42] {
                    k.slab((0.0, 0.05), (0.04, 0.42), (z - 0.32, z + 0.32), BLACK);
                    k.b.mesh.inside = k.p(3.0, 0.2, z);
                    k.plate(
                        [
                            (-0.006, 0.07, z - 0.29),
                            (-0.006, 0.07, z + 0.29),
                            (-0.006, 0.39, z + 0.29),
                            (-0.006, 0.39, z - 0.29),
                        ],
                        SCREEN,
                        Finish::Plain,
                    );
                    k.bar((0.03, 0.0, z), (0.03, 0.06, z), 0.03, BLACK);
                }
                let mut k = b.kit_at(
                    (mid.0 + out.0 * 0.72, mid.1 + out.1 * 0.72),
                    g + 21.64,
                    turn,
                );
                k.bar((0.0, 0.0, 0.0), (0.0, 0.45, 0.0), 0.03, STEEL);
                k.lathe(
                    (0.0, 0.0, 0.0),
                    (0.0, 1.0, 0.0),
                    &[(0.0, 0.26, BLACK), (0.05, 0.24, BLACK), (0.05, 0.0, BLACK)],
                );
                k.slab((-0.24, 0.24), (0.45, 0.53), (-0.24, 0.24), DARK);
                k.slab((-0.26, -0.20), (0.60, 1.05), (-0.22, 0.22), DARK);
                k.bar((-0.23, 0.50, 0.0), (-0.23, 0.70, 0.0), 0.025, STEEL);
            }
            b.mesh.flag = 0;
        }
        // Gallery rail with posts.
        if rich {
            let plan = Plan::about(mid.0, mid.1, (13.6 - 3.4, 13.6 - 3.4));
            for wall in 0..4 {
                let (mut k, len) = b.wall_kit(plan, wall, g + 21.6);
                let l = len as f32;
                for y in [0.5, 1.0] {
                    k.bar((0.0, y, 0.0), (l, y, 0.0), 0.025, STEEL);
                }
                for i in 0..=6 {
                    let x = l * i as f32 / 6.0;
                    k.bar((x, 0.0, 0.0), (x, 1.0, 0.0), 0.025, STEEL);
                }
            }
        }
    });
}

/// Door, lamps, stair windows and cables on the tower's shaft.
pub(super) fn tower_shaft(b: &mut Base<'_>, shaft: Plan, g: f64) {
    b.close_on(shaft.mid(), |b| {
        let rich = b.rich();
        let (mut k, l) = b.wall_kit(shaft, 3, g);
        let x = 0.5 * l as f32;
        entrance(&mut k, x, if rich { "TOWER" } else { "" });
        if !rich {
            return;
        }
        k.slab((x - 2.1, x + 2.1), (2.7, 2.95), (0.0, 2.5), CONCRETE_DARK);
        for i in 0..5 {
            let y = 5.0 + 3.0 * i as f32;
            k.window([
                (x - 0.35, y, 0.01),
                (x + 0.35, y, 0.01),
                (x + 0.35, y + 1.2, 0.01),
                (x - 0.35, y + 1.2, 0.01),
            ]);
            k.slab((x - 0.5, x + 0.5), (y - 0.12, y), (0.0, 0.16), FRAME);
            for a in [x - 0.42, x + 0.35] {
                k.block((a, a + 0.07), (y, y + 1.2), (0.0, 0.08), FRAME);
            }
            k.slab(
                (x - 0.42, x + 0.42),
                (y + 1.2, y + 1.28),
                (0.0, 0.10),
                FRAME,
            );
        }
        let (mut k, l) = b.wall_kit(shaft, 2, g);
        ladder(&mut k, 1.2, 20.0);
        for i in 0..4 {
            let x = l as f32 - 0.6 - 0.12 * i as f32;
            k.bar((x, 0.3, 0.06), (x, 20.9, 0.06), 0.03, GREY);
        }
        k.block(
            (l as f32 - 1.3, l as f32 - 0.4),
            (0.8, 1.9),
            (0.0, 0.3),
            GREY,
        );
    });
    b.close_on(shaft.mid(), |b| {
        let mut k = b.kit(shaft.mid(), 0.0);
        k.soft(0.0, 0.0, (3.65, 3.65), 130);
    });
}
