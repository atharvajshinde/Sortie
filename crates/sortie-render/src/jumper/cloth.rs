//! Parachutes, lines and shade, built on the CPU for every frame.
//!
//! The big one is a C-9: 28 gores, 8.5 m wide when flat, in four colours. Its
//! cloth does not stretch: a gore keeps its length from the vent to the skirt
//! whatever shape it takes, so it comes out of its pack as a long streamer,
//! fills from the top down, spreads a little too far, and settles.
//!
//! ESTIMATED: the way it fills, breathes and falls is set by eye.

use std::f32::consts::{PI, TAU};

use glam::{Quat, Vec2, Vec3};
use sortie_gl::{AttribKind, VertexAttribute};

use crate::people::attr;

/// Radius of the open parachute and length of a gore, metres.
const RADIUS_M: f32 = 2.95;
const GORE_M: f32 = 4.25;
/// Radius of the hole at the top, metres.
const VENT_M: f32 = 0.21;
/// Length of the lines and of the risers they end at, metres.
const LINES_M: f32 = 6.4;
pub(super) const RISERS_M: f32 = 0.78;
/// A little thicker than the real ones, which nobody would see.
const LINE_WIDE_M: f32 = 0.010;
const GORES: usize = 28;
/// Seconds after it was fired: the lines are out, the cloth is out of its
/// pack, and it begins to fill and is full.
const LINES_OUT_S: f32 = 0.34;
const CLOTH_OUT_S: f32 = 0.52;
const FILLS_S: (f32, f32) = (0.42, 1.6);
/// Share that a parachute fills which had no time.
const FAILED: f32 = 0.10;
/// How long the fallen parachute takes to settle, seconds.
const SETTLES_S: f32 = 4.5;
/// The drogue: its radius, and how far behind the seat it flies, metres.
const DROGUE_M: f32 = 0.66;
const DROGUE_BACK_M: f32 = 5.6;
const DROGUE_GORES: usize = 12;

pub(super) type Rgb = [f32; 3];
const ORANGE: Rgb = [0.74, 0.15, 0.02];
const WHITE: Rgb = [0.74, 0.72, 0.67];
const SAND: Rgb = [0.44, 0.32, 0.18];
const GREEN: Rgb = [0.10, 0.145, 0.055];
const LINE: Rgb = [0.66, 0.65, 0.58];
const WEB: Rgb = [0.10, 0.11, 0.06];
const BRIDLE: Rgb = [0.30, 0.29, 0.24];
const GLASS: Rgb = [0.022, 0.030, 0.036];
const FRAME: Rgb = [0.19, 0.20, 0.21];

/// What a vertex belongs to; `chute.frag` knows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i8)]
enum Kind {
    Nylon = 0,
    Ribbon = -127,
    Solid = 64,
    Line = 127,
    Shade = -64,
}

/// The big parachute.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Parachute {
    /// Seconds since it was fired.
    pub age_s: f32,
    /// It never gets the time to fill.
    pub fails: bool,
    /// From the pilot to its middle.
    pub up: Vec3,
    /// The way the wind blows it once the pilot is down.
    pub lee: Vec3,
    /// Seconds since then.
    pub down_s: Option<f32>,
    /// Rise of the ground per metre to the east and to the south there.
    pub slope: Vec2,
}

/// Where the parachute hangs on: the shoulder fittings of the pilot, port
/// first, the pilot's left, and the ground below.
#[derive(Debug, Clone, Copy)]
pub(super) struct Hold {
    pub(super) fittings: [Vec3; 2],
    pub(super) left: Vec3,
    pub(super) ground: Vec3,
}

/// How finely everything is built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Detail {
    Coarse,
    Middle,
    Fine,
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Triangles being built.
#[derive(Debug)]
pub(super) struct Cloth {
    /// Drawn with the solid things.
    pub(super) solid: Vec<u8>,
    /// Blended over the finished sky: lines and shade.
    pub(super) blended: Vec<u8>,
    pub(super) detail: Detail,
    /// Width of a pixel at one metre.
    pub(super) pixel: f32,
}

/// A grid of points on cloth, with the normals of its surface.
struct Sheet {
    points: Vec<Vec3>,
    rows: usize,
}

impl Sheet {
    fn at(&self, col: usize, row: usize) -> Vec3 {
        self.points[col * (self.rows + 1) + row]
    }

    fn normal(&self, cols: usize, col: usize, row: usize) -> Vec3 {
        let across = self.at((col + 1).min(cols), row) - self.at(col.saturating_sub(1), row);
        let along = self.at(col, (row + 1).min(self.rows)) - self.at(col, row.saturating_sub(1));
        along.cross(across).normalize_or(Vec3::Y)
    }
}

impl Cloth {
    pub(super) const STRIDE: usize = 24;
    pub(super) const ATTRIBUTES: [VertexAttribute; 4] = [
        attr(0, 3, AttribKind::F32, 0),
        attr(1, 4, AttribKind::I8Norm, 12),
        attr(2, 4, AttribKind::U8Norm, 16),
        attr(3, 2, AttribKind::U16, 20),
    ];

    pub(super) fn new(detail: Detail, pixel: f32) -> Self {
        Self {
            solid: Vec::new(),
            blended: Vec::new(),
            detail,
            pixel,
        }
    }

    fn vertex(&mut self, kind: Kind, p: Vec3, n: Vec3, color: Rgb, cover: f32, uv: [f32; 2]) {
        let out = match kind {
            Kind::Line | Kind::Shade => &mut self.blended,
            Kind::Nylon | Kind::Ribbon | Kind::Solid => &mut self.solid,
        };
        for c in p.to_array() {
            out.extend_from_slice(&c.to_le_bytes());
        }
        let n = (n * 127.0).round();
        out.extend([n.x as i8, n.y as i8, n.z as i8, kind as i8].map(|c| c.to_le_bytes()[0]));
        let [r, g, b] = color;
        out.extend([r, g, b, cover].map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8));
        for c in uv {
            // Whole numbers are quick for every GPU; the shader divides.
            let c = (c.clamp(0.0, 1.0) * 65_535.0).round() as u16;
            out.extend_from_slice(&c.to_le_bytes());
        }
    }

    /// `corners` round a quad: place, normal and texture place.
    fn quad(&mut self, kind: Kind, corners: [(Vec3, Vec3, [f32; 2]); 4], color: Rgb, cover: f32) {
        for k in [0, 1, 2, 0, 2, 3] {
            let (p, n, uv) = corners[k];
            self.vertex(kind, p, n, color, cover, uv);
        }
    }

    /// A line `wide_m` wide. Farther away than it can be drawn, it gets
    /// fainter instead of breaking up.
    pub(super) fn line(&mut self, a: Vec3, b: Vec3, wide_m: f32, color: Rgb) {
        let middle = a.midpoint(b);
        let side = |p: Vec3| {
            let across = (b - a).cross(p).normalize_or(Vec3::X);
            let px = (p.length() * self.pixel).max(1e-6);
            let wide = wide_m / px;
            // One pixel more than it has, for its soft edges.
            let half = 0.5 * wide.max(1.0) + 0.6;
            (across * (half * px), half / 64.0, wide.min(1.0))
        };
        let ((sa, ha, ca), (sb, hb, cb)) = (side(a), side(b));
        let n = -middle.normalize_or(Vec3::Y);
        let round = [
            (a - sa, 0.0, ha, ca),
            (a + sa, 1.0, ha, ca),
            (b + sb, 1.0, hb, cb),
            (b - sb, 0.0, hb, cb),
        ];
        for k in [0, 1, 2, 0, 2, 3] {
            let (p, u, v, cover) = round[k];
            self.vertex(Kind::Line, p, n, color, cover, [u, v]);
        }
    }

    /// A line that hangs through by `sag_m` in its middle.
    fn slack(&mut self, a: Vec3, b: Vec3, sag_m: f32, wide_m: f32, color: Rgb) {
        const PARTS: usize = 5;
        if sag_m < 0.02 {
            return self.line(a, b, wide_m, color);
        }
        let at = |k: usize| {
            let t = k as f32 / PARTS as f32;
            a.lerp(b, t) - Vec3::Y * (4.0 * t * (1.0 - t) * sag_m)
        };
        for k in 0..PARTS {
            self.line(at(k), at(k + 1), wide_m, color);
        }
    }

    /// A soft dark patch on the ground.
    pub(super) fn shade(&mut self, at: Vec3, half_m: Vec2, dark: f32, slope: Vec2) {
        let corner = |x: f32, z: f32| {
            let d = Vec3::new(x * half_m.x, 0.0, z * half_m.y);
            let lift = d.x * slope.x + d.z * slope.y + 0.03;
            (
                at + d + Vec3::Y * lift,
                Vec3::Y,
                [0.5 + 0.5 * x, 0.5 + 0.5 * z],
            )
        };
        let round = [
            corner(-1.0, -1.0),
            corner(1.0, -1.0),
            corner(1.0, 1.0),
            corner(-1.0, 1.0),
        ];
        self.quad(Kind::Shade, round, [0.0; 3], dark);
    }

    /// Cloth between seams: `place(gore, u, v)` for `gores` gores.
    fn gores(
        &mut self,
        kind: Kind,
        (gores, cols, rows): (usize, usize, usize),
        place: &dyn Fn(usize, f32, f32) -> Vec3,
        color: &dyn Fn(usize) -> Rgb,
        ao: f32,
    ) {
        for gore in 0..gores {
            let mut points = Vec::with_capacity((cols + 1) * (rows + 1));
            for c in 0..=cols {
                for r in 0..=rows {
                    let (u, v) = (c as f32 / cols as f32, r as f32 / rows as f32);
                    points.push(place(gore, u, v));
                }
            }
            let sheet = Sheet { points, rows };
            let corner = |c: usize, r: usize| {
                let uv = [c as f32 / cols as f32, r as f32 / rows as f32];
                (sheet.at(c, r), sheet.normal(cols, c, r), uv)
            };
            for c in 0..cols {
                for r in 0..rows {
                    let round = [
                        corner(c, r),
                        corner(c + 1, r),
                        corner(c + 1, r + 1),
                        corner(c, r + 1),
                    ];
                    self.quad(kind, round, color(gore), ao);
                }
            }
        }
    }

    /// The canopy that was blown off, where the jet itself does not draw it.
    pub(super) fn jet_canopy(&mut self, (at, turn): (Vec3, Quat)) {
        let (rows, cols) = match self.detail {
            Detail::Coarse => (5, 6),
            Detail::Middle | Detail::Fine => (10, 10),
        };
        // Along the length, then over the arch.
        let point = |i: usize, k: usize| {
            let t = i as f32 / rows as f32;
            let (s, c) = (PI * k as f32 / cols as f32).sin_cos();
            let full = (1.0 - (2.0 * t - 0.85).abs().powf(2.6)).max(0.06).sqrt();
            let p = Vec3::new(0.42 * c * full, 0.56 * s * full - 0.28, 1.25 - 2.5 * t);
            let n = Vec3::new(c / 0.42, s / 0.56, 0.4 * (1.0 - 2.0 * t));
            (at + turn * p, turn * n.normalize(), [0.5; 2])
        };
        for i in 0..rows {
            for k in 0..cols {
                let q = [(i, k), (i, k + 1), (i + 1, k + 1), (i + 1, k)].map(|(i, k)| point(i, k));
                let rim = k == 0 || k + 1 == cols || i == 0 || i + 1 == rows;
                self.quad(Kind::Solid, q, if rim { FRAME } else { GLASS }, 1.0);
            }
        }
    }

    /// The drogue behind a seat, on its bridle from `corners`.
    pub(super) fn drogue(&mut self, corners: [Vec3; 2], trails: Vec3, age_s: f32) {
        if age_s <= 0.0 {
            return;
        }
        let from = corners[0].midpoint(corners[1]);
        // A slug pulls it out, and it fills at once.
        let out = 1.0 - (1.0 - (age_s / 0.13).min(1.0)).powi(2);
        let fill = smooth(0.10, 0.24, age_s);
        let up = trails.normalize_or(Vec3::Y);
        let (side, over) = up.any_orthonormal_pair();
        // It never flies quite still.
        let weave = side * (age_s * 21.0).sin() + over * (age_s * 16.0 + 1.0).sin();
        let up = (up + weave * 0.035).normalize();
        let skirt = from + up * (DROGUE_BACK_M * out);
        let ring = |gore: usize, u: f32| {
            let (s, c) = (TAU * (gore as f32 + u) / DROGUE_GORES as f32).sin_cos();
            side * c + over * s
        };
        let shake = age_s * 60.0;
        let place = |gore: usize, u: f32, v: f32| {
            let full = (0.12 + 1.30 * v).sin();
            let pleat = 1.0 + 0.05 * fill * (PI * u).sin();
            let shiver = 1.0 + 0.03 * v * (shake + gore as f32 * 2.1).sin();
            let r = DROGUE_M * full * (0.12 + 0.88 * fill) * pleat * shiver;
            let h = (1.30_f32 + 0.12 - (0.12 + 1.30 * v)).sin() * DROGUE_M * (1.9 - 0.9 * fill);
            skirt + up * h + ring(gore, u) * r
        };
        let size = match self.detail {
            Detail::Coarse => (DROGUE_GORES, 1, 3),
            Detail::Middle | Detail::Fine => (DROGUE_GORES, 2, 6),
        };
        self.gores(Kind::Ribbon, size, &place, &|_| WHITE, 1.0);
        let knot = from + up * (DROGUE_BACK_M * 0.42 * out);
        for c in corners {
            self.line(c, knot, 0.022, BRIDLE);
        }
        for gore in 0..DROGUE_GORES {
            self.line(knot, place(gore, 0.0, 1.0), LINE_WIDE_M, LINE);
        }
    }

    /// The big parachute, its lines and risers, over the pilot at `hold`.
    pub(super) fn parachute(&mut self, hold: &Hold, c: &Parachute) {
        let age = c.age_s;
        let up = c.up.normalize_or(Vec3::Y);
        let left = (hold.left - up * hold.left.dot(up)).normalize_or(up.any_orthonormal_vector());
        let ahead = left.cross(up);
        let foot = hold.fittings[0].midpoint(hold.fittings[1]);
        // Fallen, it lies downwind of the pilot, crumpled.
        let settled = c.down_s.map_or(0.0, |s| smooth(0.0, SETTLES_S, s));

        let lines_out = smooth(0.0, LINES_OUT_S, age).max(0.03);
        let cloth_out = smooth(0.16, CLOTH_OUT_S, age).max(0.05);
        let most = if c.fails { FAILED } else { 1.0 };
        let fill = ((age - FILLS_S.0) / (FILLS_S.1 - FILLS_S.0)).clamp(0.0, 1.0) * most;
        // It spreads too far, springs back, and then breathes.
        let full_s = (age - FILLS_S.1).max(0.0);
        let breath = if c.fails {
            1.0
        } else {
            let spring = 0.115 * (full_s * 6.2).sin() * (-1.7 * full_s).exp();
            1.0 + spring + 0.012 * (age * 2.9).sin() * full_s.min(1.0)
        };
        let filled = |v: f32| smooth(0.0, 1.0, fill * 2.0 - v);

        // Profile of a seam from the vent to the skirt: radius and height
        // below the vent. The cloth keeps its length.
        const STEPS: usize = 24;
        let mut profile = [(0.0_f32, 0.0_f32); STEPS + 1];
        let ds = GORE_M / STEPS as f32;
        for k in 0..=STEPS {
            let v = k as f32 / STEPS as f32;
            let open = RADIUS_M * (0.072 + v * 1.44).sin() * (1.0 - 0.05 * v.powi(6));
            let shut = 0.06 + 0.13 * v + 0.05 * (v * 9.0 - age * 17.0).sin() * v;
            let r = (shut + (open - shut) * filled(v)) * breath;
            profile[k] = if k == 0 {
                (r.max(VENT_M * filled(0.0)), 0.0)
            } else {
                let (r0, h0) = profile[k - 1];
                let r = r.clamp(r0 - 0.98 * ds, r0 + 0.98 * ds).max(0.03);
                let fall = (ds * ds - (r - r0) * (r - r0)).max(0.0).sqrt();
                (r, h0 + fall * cloth_out)
            };
        }
        let (skirt_r, high) = profile[STEPS];
        let reach = LINES_M * lines_out;
        let skirt = RISERS_M * lines_out + (reach * reach - skirt_r * skirt_r).max(0.01).sqrt();
        let profile_at = |v: f32| {
            let x = v.clamp(0.0, 1.0) * STEPS as f32;
            let k = (x as usize).min(STEPS - 1);
            let (a, b) = (profile[k], profile[k + 1]);
            let t = x - k as f32;
            (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
        };

        let lee = c.lee.with_y(0.0).normalize_or(Vec3::X);
        let across = lee.cross(Vec3::Y);
        let fallen = |angle: f32, v: f32| {
            // Flat cloth is wider than an open parachute, and lies in folds.
            let r = 0.25 + 3.1 * v;
            let (s, co) = angle.sin_cos();
            let p = lee * (LINES_M + 1.2 + r * co) + across * (r * s * 0.86);
            let folds = (angle * 5.0 + 1.0 + v * 2.0).sin() * (v * 6.0 + 0.6).sin();
            let small = (angle * 14.0 + v * 9.0).sin();
            let blows = 0.5 + 0.5 * (age * 1.3 + p.x * 0.6).sin();
            let rise = 0.07 + (0.20 + 0.14 * blows * v) * folds.abs() + 0.045 * small.abs() * v;
            hold.ground + p + Vec3::Y * (rise + p.x * c.slope.x + p.z * c.slope.y)
        };
        let place = |gore: usize, u: f32, v: f32| {
            let angle = TAU * (gore as f32 + u) / GORES as f32;
            let (r, below) = profile_at(v);
            let f = filled(v);
            // Each gore bulges out between its seams. Before it is full, the
            // cloth hangs in folds between them.
            let arch = (PI * u).sin();
            let bulge = 1.0 + arch * (0.062 * f * smooth(0.0, 0.25, v) - 0.42 * (1.0 - f));
            let wave = (age * 13.0 + gore as f32 * 2.399).sin() * (age * 5.3 + gore as f32).cos();
            let flutter = wave * v.powi(5) * (0.018 + 0.16 * (1.0 - f));
            let r = r * (bulge + flutter);
            // The skirt is a little higher in the middle of each gore.
            let h = skirt + high - below + 0.055 * arch * f * v.powi(4);
            let flying = foot + up * h + (left * angle.cos() + ahead * angle.sin()) * r;
            if settled <= 0.0 {
                return flying;
            }
            // The top goes over with the wind, and the rest follows.
            let slump = (settled * 1.4 - 0.4 * v).clamp(0.0, 1.0);
            let slump = slump * slump * (3.0 - 2.0 * slump);
            let mut p = flying.lerp(fallen(angle, v), slump);
            p.y += slump * (1.0 - slump) * 1.6 * (angle * 3.0 + v * 2.0).sin().abs();
            p
        };
        let (cols, rows) = match self.detail {
            Detail::Coarse => (1, 6),
            Detail::Middle => (2, 10),
            Detail::Fine => (4, 16),
        };
        // Quarters of the C-9 in its four colours.
        let color = |gore: usize| [ORANGE, WHITE, SAND, GREEN][gore * 4 / GORES];
        self.gores(Kind::Nylon, (GORES, cols, rows), &place, &color, 1.0);

        self.pilot_chute(place(0, 0.0, 0.0), place(14, 0.0, 0.0), up, age, settled);
        self.lines(hold, c, (left, ahead, up), settled, lines_out, &place);
        if settled > 0.5 {
            let middle = hold.ground + lee * (LINES_M + 1.4);
            let middle = middle + Vec3::Y * (lee.x * c.slope.x + lee.z * c.slope.y) * LINES_M;
            let dark = 0.55 * smooth(0.5, 1.0, settled);
            self.shade(middle, Vec2::splat(4.3), dark, c.slope);
        }
    }

    /// The small one that pulls the big one out, and then lies on its top.
    fn pilot_chute(&mut self, a: Vec3, b: Vec3, up: Vec3, age: f32, settled: f32) {
        let top = a.midpoint(b);
        // Without wind it falls over and hangs down beside the vent.
        let stands = 1.0 - smooth(1.0, 2.4, age);
        let (side, over) = up.any_orthonormal_pair();
        let aim = (up * (0.15 + 0.85 * stands) + side * (1.0 - stands)).normalize_or(up);
        let middle = top + aim * (0.55 + 0.75 * stands) + Vec3::Y * (0.05 * settled);
        let r = 0.34 * (0.30 + 0.70 * stands);
        let place = |gore: usize, u: f32, v: f32| {
            let (s, c) = (TAU * (gore as f32 + u) / 8.0).sin_cos();
            let bend = v * 1.45;
            let shiver = 1.0 + 0.06 * v * (age * 44.0 + gore as f32 * 1.7).sin();
            middle + aim * (bend.cos() * 0.30) + (side * c + over * s) * (bend.sin() * r * shiver)
        };
        let size = match self.detail {
            Detail::Coarse => (8, 1, 2),
            Detail::Middle | Detail::Fine => (8, 1, 4),
        };
        self.gores(Kind::Ribbon, size, &place, &|_| SAND, 1.0);
        self.line(top, middle, 0.02, BRIDLE);
    }

    fn lines(
        &mut self,
        hold: &Hold,
        c: &Parachute,
        (left, ahead, up): (Vec3, Vec3, Vec3),
        settled: f32,
        lines_out: f32,
        place: &dyn Fn(usize, f32, f32) -> Vec3,
    ) {
        let foot = hold.fittings[0].midpoint(hold.fittings[1]);
        let lee = c.lee.with_y(0.0).normalize_or(Vec3::X);
        // Two risers from each shoulder, one going to the front lines.
        let end = |port: bool, front: bool| {
            let (x, z) = (
                if port { 0.21 } else { -0.21 },
                if front { 0.10 } else { -0.08 },
            );
            let flies = foot + up * (RISERS_M * lines_out) + left * x + ahead * z;
            let lies = hold.ground + lee * (1.0 + z) + left * x + Vec3::Y * 0.06;
            flies.lerp(lies, smooth(0.25, 0.8, settled))
        };
        for port in [true, false] {
            for front in [true, false] {
                let from = hold.fittings[usize::from(!port)];
                self.slack(from, end(port, front), 0.25 * settled, 0.042, WEB);
            }
        }
        // They are slack until the cloth pulls, and once it lies.
        let loose = (1.0 - lines_out) * 0.5 + 0.35 * settled * (1.0 - settled) * 4.0;
        let lies = smooth(0.7, 1.0, settled);
        let step = if self.detail == Detail::Coarse { 2 } else { 1 };
        for gore in (0..GORES).step_by(step) {
            let (s, co) = (TAU * gore as f32 / GORES as f32).sin_cos();
            let from = end(co >= 0.0, s >= 0.0);
            let to = place(gore, 0.0, 1.0);
            let sag = loose * (0.6 + 0.4 * (gore as f32 * 1.9).sin()) * (1.0 - lies);
            self.slack(from, to, sag, LINE_WIDE_M, LINE);
        }
    }

    /// A line with a kit or a raft on its end.
    pub(super) fn lanyard(&mut self, from: Vec3, to: Vec3, sag_m: f32) {
        self.slack(from, to, sag_m, 0.016, WEB);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chute(age_s: f32, down_s: Option<f32>) -> Parachute {
        Parachute {
            age_s,
            fails: false,
            up: Vec3::Y,
            lee: Vec3::X,
            down_s,
            slope: Vec2::ZERO,
        }
    }

    const PILOT: Vec3 = Vec3::new(0.0, 0.0, 22.0);

    fn hold() -> Hold {
        Hold {
            fittings: [
                PILOT + Vec3::new(0.13, 0.5, 0.0),
                PILOT + Vec3::new(-0.13, 0.5, 0.0),
            ],
            left: Vec3::X,
            ground: PILOT - Vec3::Y,
        }
    }

    fn build(c: &Parachute, detail: Detail) -> Cloth {
        let mut b = Cloth::new(detail, 0.001);
        b.parachute(&hold(), c);
        b
    }

    fn places(bytes: &[u8]) -> Vec<Vec3> {
        let f = |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        bytes
            .chunks(Cloth::STRIDE)
            .map(|v| Vec3::new(f(&v[0..]), f(&v[4..]), f(&v[8..])) - PILOT)
            .collect()
    }

    #[test]
    fn a_parachute_is_cheap() {
        for (detail, most) in [
            (Detail::Coarse, 800),
            (Detail::Middle, 1_800),
            (Detail::Fine, 4_500),
        ] {
            let mut b = build(&chute(9.0, None), detail);
            b.drogue([Vec3::X, Vec3::NEG_X], Vec3::Y, 1.0);
            let n = (b.solid.len() + b.blended.len()) / Cloth::STRIDE / 3;
            assert!(n < most, "{detail:?}: {n} triangles");
        }
    }

    #[test]
    fn it_streams_fills_and_hangs_over_the_pilot() {
        let wide = |age_s: f32| {
            let all = places(&build(&chute(age_s, None), Detail::Fine).solid);
            all.iter().map(|p| p.x.hypot(p.z)).fold(0.0, f32::max)
        };
        assert!(wide(0.45) < 0.9, "a streamer: {}", wide(0.45));
        assert!((0.9..2.6).contains(&wide(0.95)), "{}", wide(0.95));
        assert!((2.8..3.4).contains(&wide(12.0)), "{}", wide(12.0));
        // It spreads farther at first than it does later.
        assert!(wide(1.85) > wide(12.0) + 0.1);
        let all = places(&build(&chute(12.0, None), Detail::Fine).solid);
        let low = all.iter().map(|p| p.y).fold(99.0, f32::min);
        assert!((5.5..8.0).contains(&low), "the skirt is at {low} m");
    }

    #[test]
    fn a_failed_one_stays_a_streamer() {
        let c = Parachute {
            fails: true,
            ..chute(6.0, None)
        };
        let all = places(&build(&c, Detail::Fine).solid);
        assert!(all.iter().all(|p| p.x.hypot(p.z) < 1.2));
    }

    #[test]
    fn it_falls_downwind_and_onto_the_ground() {
        let all = places(&build(&chute(40.0, Some(20.0)), Detail::Fine).solid);
        let middle = all.iter().sum::<Vec3>() / all.len() as f32;
        assert!(middle.x > 5.0 && middle.y < -0.5, "{middle}");
        assert!(
            all.iter().all(|p| p.y > -1.0),
            "none of it is in the ground"
        );
    }

    #[test]
    fn lines_get_fainter_with_distance_but_no_thinner_than_a_pixel() {
        let mut b = Cloth::new(Detail::Fine, 0.001);
        let at = Vec3::new(0.0, 0.0, 200.0);
        b.line(at, at + Vec3::Y, 0.005, LINE);
        // 5 mm where a pixel is 200 mm.
        assert!(b.blended[19] < 12, "{}", b.blended[19]);
        let all = places(&b.blended);
        let wide = (all[0] - all[1]).length();
        assert!(wide > 0.2, "{wide}");
    }
}
