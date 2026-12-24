//! Shapes for things on the base that are seen from a few metres: extruded
//! profiles, turned parts, wheels and lettering, in a frame of their own.
//!
//! In a [`Kit`], `x` is forward, `y` up from the ground and `z` to the right,
//! in metres.

use std::f32::consts::TAU;

use glam::{Vec2, Vec3};

use super::{BLACK, Base, GLASS, STEEL, rgb};
use crate::atmosphere::QualityTier;
use crate::scenery::{Finish, INDOOR};

/// From and to.
pub(super) type Span = (f32, f32);

/// Direction in which a profile is drawn out.
#[derive(Debug, Clone, Copy)]
pub(super) enum Along {
    /// Profile in `(z, y)`.
    X,
    /// Profile in `(x, y)`.
    Z,
}

/// A place with a direction in which something is built.
pub(super) struct Kit<'b, 't> {
    pub(super) b: &'b mut Base<'t>,
    pub(super) at: Vec3,
    pub(super) fwd: Vec3,
    pub(super) right: Vec3,
}

/// A tyre's grey and a hub's.
const TYRE: [u8; 4] = rgb(34, 34, 35);

impl<'t> Base<'t> {
    /// A kit on the ground at `(across, along)` that faces `turn_deg`
    /// clockwise from the runway's direction.
    pub(super) fn kit(&mut self, at: (f64, f64), turn_deg: f64) -> Kit<'_, 't> {
        let g = self.ground(at.0, at.1);
        self.kit_at(at, g, turn_deg)
    }

    /// The same at a height of its own.
    pub(super) fn kit_at(&mut self, at: (f64, f64), y: f64, turn_deg: f64) -> Kit<'_, 't> {
        let (s, c) = turn_deg.to_radians().sin_cos();
        Kit {
            at: self.p(at.0, at.1, y),
            fwd: self.dir(s, c),
            right: self.dir(c, -s),
            b: self,
        }
    }

    pub(super) fn rich(&self) -> bool {
        self.tier != QualityTier::Potato
    }

    pub(super) fn fine(&self) -> bool {
        self.tier == QualityTier::High
    }

    /// Footprint of something turned: half its length and width.
    pub(super) fn turned_footprint(
        &mut self,
        at: (f64, f64),
        turn_deg: f64,
        half: (f64, f64),
        height_m: f64,
    ) {
        let (s, c) = turn_deg.to_radians().sin_cos();
        let ground_m = self.ground(at.0, at.1);
        let corners = [(1.0, 1.0), (1.0, -1.0), (-1.0, -1.0), (-1.0, 1.0)].map(|(x, z)| {
            let (x, z) = (x * half.0, z * half.1);
            self.frame.xz(at.0 + s * x + c * z, at.1 + c * x - s * z)
        });
        self.footprints.push(super::Footprint {
            corners,
            height_m,
            ground_m,
            shade: 1.0,
        });
    }
}

impl Kit<'_, '_> {
    pub(super) fn p(&self, x: f32, y: f32, z: f32) -> Vec3 {
        self.at + self.fwd * x + Vec3::Y * y + self.right * z
    }

    pub(super) fn rich(&self) -> bool {
        self.b.rich()
    }

    /// Box without a floor.
    pub(super) fn block(&mut self, x: Span, y: Span, z: Span, color: [u8; 4]) {
        self.clad(x, y, z, color, Finish::Plain);
    }

    /// Box without a floor whose walls have a finish.
    pub(super) fn clad(&mut self, x: Span, y: Span, z: Span, color: [u8; 4], finish: Finish) {
        let mid = |s: Span| 0.5 * (s.0 + s.1);
        self.b.mesh.inside = self.p(mid(x), mid(y), mid(z));
        let c = [(x.0, z.0), (x.1, z.0), (x.1, z.1), (x.0, z.1)];
        for k in 0..4 {
            let (a, b) = (c[k], c[(k + 1) % 4]);
            let len = (b.0 - a.0).hypot(b.1 - a.1);
            let pts = [
                self.p(a.0, y.0, a.1),
                self.p(a.0, y.1, a.1),
                self.p(b.0, y.1, b.1),
                self.p(b.0, y.0, b.1),
            ];
            let uv = [(0.0, y.0), (0.0, y.1), (len, y.1), (len, y.0)];
            self.b.mesh.face(pts, uv.map(Vec2::from), color, finish);
        }
        let top = c.map(|(x, z)| self.p(x, y.1, z));
        let flat = match finish {
            Finish::Louvre | Finish::Hazard | Finish::Panels => Finish::Plain,
            other => other,
        };
        let uv = c.map(|(x, z)| Vec2::new(x, z));
        self.b.mesh.face(top, uv, color, flat);
    }

    /// Same as `block`, open to be seen from below.
    pub(super) fn slab(&mut self, x: Span, y: Span, z: Span, color: [u8; 4]) {
        self.block(x, y, z, color);
        self.b.mesh.inside = self.p(0.5 * (x.0 + x.1), y.1, 0.5 * (z.0 + z.1));
        let c = [(x.0, z.0), (x.1, z.0), (x.1, z.1), (x.0, z.1)];
        let c = c.map(|(x, z)| self.p(x, y.0, z));
        self.b.mesh.quad(c[0], c[1], c[2], c[3], color);
    }

    /// Convex profile drawn out from `w.0` to `w.1`.
    pub(super) fn prism(
        &mut self,
        along: Along,
        profile: &[(f32, f32)],
        w: Span,
        color: [u8; 4],
        finish: Finish,
    ) {
        let at = |s: &Self, (u, v): (f32, f32), w: f32| match along {
            Along::X => s.p(w, v, u),
            Along::Z => s.p(u, v, w),
        };
        let n = profile.len();
        let sum = profile
            .iter()
            .fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
        let mid = (sum.0 / n as f32, sum.1 / n as f32);
        self.b.mesh.inside = at(self, mid, 0.5 * (w.0 + w.1));
        let mut run = 0.0;
        for k in 0..n {
            let (a, b) = (profile[k], profile[(k + 1) % n]);
            let next = run + (b.0 - a.0).hypot(b.1 - a.1);
            let pts = [
                at(self, a, w.0),
                at(self, b, w.0),
                at(self, b, w.1),
                at(self, a, w.1),
            ];
            let uv = [(w.0, run), (w.0, next), (w.1, next), (w.1, run)];
            self.b.mesh.face(pts, uv.map(Vec2::from), color, finish);
            run = next;
        }
        for end in [w.0, w.1] {
            let hub = at(self, profile[0], end);
            for k in 1..n - 1 {
                let (a, b) = (at(self, profile[k], end), at(self, profile[k + 1], end));
                self.b.mesh.triangle(hub, a, b, color);
            }
        }
    }

    /// Bar of round section.
    pub(super) fn bar(&mut self, a: (f32, f32, f32), b: (f32, f32, f32), r: f32, color: [u8; 4]) {
        let (a, b) = (self.p(a.0, a.1, a.2), self.p(b.0, b.1, b.2));
        self.b.tube(a, b, r, color);
    }

    /// Bent bar through several points.
    pub(super) fn pipe(&mut self, points: &[(f32, f32, f32)], r: f32, color: [u8; 4]) {
        for w in points.windows(2) {
            self.bar(w[0], w[1], r, color);
        }
    }

    /// Turned part: `profile` holds the way along `dir` and the radius there,
    /// and the colour up to the next point.
    pub(super) fn lathe(
        &mut self,
        from: (f32, f32, f32),
        dir: (f32, f32, f32),
        profile: &[(f32, f32, [u8; 4])],
    ) {
        let a = self.p(from.0, from.1, from.2);
        let d = self.fwd * dir.0 + Vec3::Y * dir.1 + self.right * dir.2;
        self.b.turned(a, d, profile);
    }

    /// Wheel with its axle along `z`: its middle at `(x, z)`, tyre on the
    /// ground, the hub on the side away from the vehicle's middle.
    pub(super) fn wheel(&mut self, x: f32, z: f32, r: f32, width: f32, hub: [u8; 4]) {
        let out = if z < 0.0 { -1.0 } else { 1.0 };
        let inner = z - out * 0.5 * width;
        let (from, dir) = ((x, r, inner), (0.0, 0.0, out));
        if self.rich() {
            let rim = [
                (0.0, 0.0, BLACK),
                (0.0, 0.94 * r, TYRE),
                (0.08 * width, r, TYRE),
                (0.92 * width, r, TYRE),
                (width, 0.94 * r, TYRE),
                (width, 0.60 * r, hub),
                (0.80 * width, 0.54 * r, hub),
                (0.80 * width, 0.24 * r, hub),
                (1.02 * width, 0.20 * r, hub),
                (1.02 * width, 0.0, hub),
            ];
            self.lathe(from, dir, &rim);
            // Wheel nuts.
            if self.b.fine() && r > 0.3 {
                for k in 0..6 {
                    let (s, c) = (TAU * k as f32 / 6.0).sin_cos();
                    let (y, l) = (r + 0.38 * r * s, x + 0.38 * r * c);
                    let z0 = inner + out * 0.80 * width;
                    self.bar((l, y, z0), (l, y, z0 + out * 0.03), 0.018, STEEL);
                }
            }
        } else if r < 0.3 {
            self.lathe(
                from,
                dir,
                &[(0.0, r, TYRE), (width, r, TYRE), (width, 0.0, hub)],
            );
        } else {
            let rim = [
                (0.0, 0.0, TYRE),
                (0.0, r, TYRE),
                (width, r, TYRE),
                (width, 0.55 * r, hub),
                (width, 0.0, hub),
            ];
            self.lathe(from, dir, &rim);
        }
    }

    /// Flat quad in one colour, facing away from the middle of the kit at
    /// height `inside_y`.
    pub(super) fn plate(&mut self, c: [(f32, f32, f32); 4], color: [u8; 4], finish: Finish) {
        let p = c.map(|(x, y, z)| self.p(x, y, z));
        let u = (p[1] - p[0]).length();
        let v = (p[3] - p[0]).length();
        let uv = if finish == Finish::Glass {
            [Vec2::splat(0.5); 4]
        } else {
            [(0.0, 0.0), (u, 0.0), (u, v), (0.0, v)].map(Vec2::from)
        };
        self.b.mesh.face(p, uv, color, finish);
    }

    /// Dark window.
    pub(super) fn window(&mut self, c: [(f32, f32, f32); 4]) {
        self.plate(c, GLASS, Finish::Glass);
    }

    /// Lettering on a surface: the lower left corner, the way it runs and
    /// its up, as kit directions.
    pub(super) fn text(
        &mut self,
        s: &str,
        at: (f32, f32, f32),
        run: (f32, f32, f32),
        up: (f32, f32, f32),
        height: f32,
        color: [u8; 4],
    ) {
        let d = |k: &Self, v: (f32, f32, f32)| k.fwd * v.0 + Vec3::Y * v.1 + k.right * v.2;
        let (run, up, o) = (d(self, run), d(self, up), self.p(at.0, at.1, at.2));
        self.b.letters(s, o, run, up, height, color, Finish::Plain);
    }

    /// Soft dark patch on the ground under a thing of this half length and
    /// width about `(x, z)`.
    pub(super) fn soft(&mut self, x: f32, z: f32, half: (f32, f32), strength: u8) {
        let edge = 0.18 + 0.25 * half.0.min(half.1).min(1.0);
        let (l, w) = (half.0 + edge, half.1 + edge);
        let n = Vec3::new((1.6 * edge / l).min(1.0), 0.0, (1.6 * edge / w).min(1.0));
        let c = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
        for k in [0, 1, 2, 0, 2, 3] {
            let (u, v) = c[k];
            let at = self.p(x + u * l, 0.01, z + v * w);
            let layer = if self.b.mesh.flag == INDOOR {
                &mut self.b.panes
            } else {
                &mut self.b.marks
            };
            layer.finished(at, n, [0, 0, 0, strength], Vec2::new(u, v), Finish::Soft);
        }
    }

    /// Painted rectangle on the ground.
    pub(super) fn painted(&mut self, x: Span, z: Span, color: [u8; 4]) {
        let c = [(x.0, z.0), (x.1, z.0), (x.1, z.1), (x.0, z.1)];
        let c = c.map(|(x, z)| self.p(x, 0.01, z));
        self.b.marks.face(c, [Vec2::ZERO; 4], color, Finish::Paint);
    }

    /// Painted ring or disc on the ground.
    pub(super) fn painted_ring(&mut self, at: (f32, f32), r: Span, color: [u8; 4]) {
        let n = self.b.sides(r.1);
        let point = |k: &Self, i: usize, r: f32| {
            let (s, c) = (TAU * i as f32 / n as f32).sin_cos();
            k.p(at.0 + r * c, 0.01, at.1 + r * s)
        };
        for i in 0..n {
            let q = [
                point(self, i, r.0),
                point(self, i, r.1),
                point(self, i + 1, r.1),
                point(self, i + 1, r.0),
            ];
            self.b.marks.face(q, [Vec2::ZERO; 4], color, Finish::Paint);
        }
    }
}

impl Base<'_> {
    /// Sides of a round thing of this radius, seen from a few metres.
    pub(super) fn sides(&self, radius_m: f32) -> usize {
        let step = if radius_m < 0.05 {
            0
        } else if radius_m < 0.25 {
            1
        } else {
            2
        };
        match self.tier {
            QualityTier::Potato => [3, 5, 6][step],
            QualityTier::Medium => [4, 10, 16][step],
            QualityTier::High => [6, 14, 28][step],
        }
    }

    /// Turned part about the line from `a` along `dir`, smooth round it.
    pub(super) fn turned(&mut self, a: Vec3, dir: Vec3, profile: &[(f32, f32, [u8; 4])]) {
        let axis = dir.normalize_or_zero();
        let widest = profile.iter().fold(0.0_f32, |m, p| m.max(p.1));
        let n = self.sides(widest);
        let u = axis.any_orthonormal_vector();
        let v = axis.cross(u);
        let spoke = |k: usize| {
            let (s, c) = (TAU * k as f32 / n as f32).sin_cos();
            u * c + v * s
        };
        for w in profile.windows(2) {
            let ((s0, r0, color), (s1, r1, _)) = (w[0], w[1]);
            if r0 <= 0.0 && r1 <= 0.0 {
                continue;
            }
            let slope = Vec2::new(s1 - s0, r1 - r0).normalize_or_zero();
            for k in 0..n {
                let (p, q) = (spoke(k), spoke(k + 1));
                let point = |d: Vec3, s: f32, r: f32| a + axis * s + d * r;
                let normal = |d: Vec3| d * slope.x - axis * slope.y;
                let c = [
                    (point(p, s0, r0), normal(p)),
                    (point(q, s0, r0), normal(q)),
                    (point(q, s1, r1), normal(q)),
                    (point(p, s1, r1), normal(p)),
                ];
                let mut tri = |i: [usize; 3]| {
                    for i in i {
                        let (at, n) = c[i];
                        self.mesh.finished(at, n, color, Vec2::ZERO, Finish::Plain);
                    }
                };
                if r0 > 0.0 {
                    tri([0, 1, 2]);
                }
                if r1 > 0.0 {
                    tri([0, 2, 3]);
                }
            }
        }
    }

    /// Round bar or drum from `a` to `b`, closed if it is thick enough for
    /// its ends to be seen.
    pub(super) fn tube(&mut self, a: Vec3, b: Vec3, r: f32, color: [u8; 4]) {
        let len = a.distance(b);
        let all = [
            (0.0, 0.0, color),
            (0.0, r, color),
            (len, r, color),
            (len, 0.0, color),
        ];
        let part = if r > 0.04 { &all[..] } else { &all[1..3] };
        self.turned(a, b - a, part);
    }

    /// Lettering of strokes from `o` along `run`.
    #[expect(
        clippy::too_many_arguments,
        reason = "a plain list of what a line of text needs"
    )]
    pub(super) fn letters(
        &mut self,
        s: &str,
        o: Vec3,
        run: Vec3,
        up: Vec3,
        height: f32,
        color: [u8; 4],
        finish: Finish,
    ) {
        let unit = height / 6.8;
        let half = 0.42;
        let mesh = if finish == Finish::Paint {
            &mut self.marks
        } else {
            &mut self.mesh
        };
        mesh.inside = o - run.cross(up);
        for (i, ch) in s.chars().enumerate() {
            let left = i as f32 * ADVANCE + half;
            for line in strokes(ch).split('|') {
                let point = |t: &str| {
                    let mut d = t.bytes().map(|c| f32::from(c.wrapping_sub(b'0')));
                    Vec2::new(d.next().unwrap_or(0.0), d.next().unwrap_or(0.0))
                };
                let mut last: Option<Vec2> = None;
                for q in line.split(' ').filter(|t| !t.is_empty()).map(point) {
                    if let Some(p) = last {
                        let along = (q - p).normalize_or_zero() * half;
                        let side = Vec2::new(-along.y, along.x);
                        let c = [
                            p - along - side,
                            p - along + side,
                            q + along + side,
                            q + along - side,
                        ];
                        let c = c.map(|c| o + (run * (left + c.x) + up * (c.y + half)) * unit);
                        mesh.face(c, [Vec2::ZERO; 4], color, finish);
                    }
                    last = Some(q);
                }
            }
        }
    }
}

/// From one letter to the next, in units of the letters' grid.
const ADVANCE: f32 = 6.0;

/// Width of a line of text.
pub(super) fn text_width(s: &str, height: f32) -> f32 {
    (s.chars().count() as f32 * ADVANCE - 1.2).max(0.0) * height / 6.8
}

/// Strokes of a letter on a grid 4 wide and 6 high: points as two digits,
/// lines parted by `|`. `<`, `>` and `^` are arrows.
const fn strokes(ch: char) -> &'static str {
    match ch {
        'A' => "00 04 26 44 40|02 42",
        'B' => "00 06 36 45 44 33 03|33 42 41 30 00",
        'C' => "45 36 16 05 01 10 30 41",
        'D' => "00 06 26 45 41 20 00",
        'E' => "40 00 06 46|03 33",
        'F' => "00 06 46|03 33",
        'G' => "45 36 16 05 01 10 30 41 43 23",
        'H' => "00 06|40 46|03 43",
        'I' => "20 26",
        'J' => "46 41 30 10 01",
        'K' => "00 06|46 03 40",
        'L' => "06 00 40",
        'M' => "00 06 23 46 40",
        'N' => "00 06 40 46",
        'O' | '0' => "10 01 05 16 36 45 41 30 10",
        'P' => "00 06 36 45 44 33 03",
        'Q' => "10 01 05 16 36 45 41 30 10|22 40",
        'R' => "00 06 36 45 44 33 03|23 40",
        'S' => "45 36 16 05 04 13 33 42 41 30 10 01",
        'T' => "06 46|26 20",
        'U' => "06 01 10 30 41 46",
        'V' => "06 20 46",
        'W' => "06 10 23 30 46",
        'X' => "00 46|06 40",
        'Y' => "06 23 46|23 20",
        'Z' => "06 46 00 40",
        '1' => "15 26 20|10 30",
        '2' => "05 16 36 45 44 00 40",
        '3' => "05 16 36 45 44 33 13|33 42 41 30 10 01",
        '4' => "30 36 02 42",
        '5' => "46 06 03 33 42 41 30 10 01",
        '6' => "45 36 16 05 01 10 30 41 42 33 03",
        '7' => "06 46 10",
        '8' => "13 04 05 16 36 45 44 33 13 02 01 10 30 41 42 33",
        '9' => "43 13 04 05 16 36 45 41 30 10 01",
        '-' => "13 33",
        '/' => "00 46",
        '<' => "43 03|25 03 21",
        '>' => "03 43|25 43 21",
        '^' => "20 26|04 26 44",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_letter_on_the_base_can_be_drawn() {
        for ch in ('A'..='Z').chain('0'..='9').chain("-/<>^".chars()) {
            let s = strokes(ch);
            assert!(!s.is_empty(), "{ch}");
            for t in s.split([' ', '|']) {
                let b = t.as_bytes();
                assert!(
                    b.len() == 2 && (b'0'..=b'4').contains(&b[0]) && (b'0'..=b'6').contains(&b[1]),
                    "{ch}: {t}"
                );
            }
        }
        assert!(text_width("AB", 1.0) > text_width("A", 1.0));
    }
}
