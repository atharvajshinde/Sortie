//! An ejection: the canopy on its way, the seat, the pilot, the parachute.
//!
//! Everything of one frame is built on the CPU into one mesh and drawn with
//! the lit program, so all of it costs one draw. Sizes are those of a C-9
//! parachute, 28 gores of 8.5 m when flat, and of a seat like the ACES II;
//! colours and shapes are by eye.

use std::f32::consts::{PI, TAU};

use glam::{Mat4, Quat, Vec2, Vec3};
use sortie_gl::{Buffer, BufferKind, BufferUsage, CullMode, Gl, GlError, VertexArray};

use crate::atmosphere::QualityTier;
use crate::lit::LitPass;
use crate::mesh::Vertex;
use crate::renderer::NOWHERE;
use crate::sky::{SkyPalette, SkyView};

/// Nothing is drawn farther away than this, metres.
const SEEN_M: f32 = 9_000.0;
/// Radius and height of the open parachute, metres.
const RADIUS_M: f32 = 3.05;
const HEIGHT_M: f32 = 2.5;
/// From the pilot's shoulders to the skirt, metres.
const LINES_M: f32 = 7.0;
const GORES: usize = 28;
/// How long the fallen parachute takes to settle, seconds.
const SETTLES_S: f32 = 4.0;
/// Hips above the soles, metres.
const HIPS_M: f32 = 1.0;

type Rgb = [f32; 3];
const ORANGE: Rgb = [0.72, 0.15, 0.02];
const WHITE: Rgb = [0.72, 0.70, 0.64];
const SAND: Rgb = [0.42, 0.31, 0.17];
const GREEN: Rgb = [0.09, 0.13, 0.05];
const LINE: Rgb = [0.55, 0.54, 0.48];
const SUIT: Rgb = [0.085, 0.10, 0.052];
const HARNESS: Rgb = [0.05, 0.055, 0.04];
const BOOT: Rgb = [0.014, 0.013, 0.012];
const GLOVE: Rgb = [0.11, 0.12, 0.08];
const HELMET: Rgb = [0.50, 0.50, 0.48];
const VISOR: Rgb = [0.012, 0.013, 0.016];
const VEST: Rgb = [0.75, 0.33, 0.02];
const METAL: Rgb = [0.07, 0.075, 0.08];
const CUSHION: Rgb = [0.035, 0.04, 0.03];
const YELLOW: Rgb = [0.70, 0.45, 0.02];
const GLASS: Rgb = [0.022, 0.030, 0.036];
const FRAME: Rgb = [0.19, 0.20, 0.21];

/// What the pilot does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JumperPose {
    /// In the seat.
    Seated,
    /// Under the parachute, hands on the risers.
    Hanging,
    /// Under the parachute, unconscious.
    Limp,
    /// On the ground.
    Standing,
    /// In the water up to the chest.
    Floating,
    /// On the ground, not getting up.
    Lying,
}

/// The big parachute.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Parachute {
    /// How far it is open, `0..=1`.
    pub open: f32,
    /// From the pilot to its middle.
    pub up: Vec3,
    /// The way the wind blows it once the pilot is down.
    pub lee: Vec3,
    /// Seconds since then.
    pub down_s: Option<f32>,
    /// Rise of the ground per metre to the east and to the south there.
    pub slope: Vec2,
}

/// One ejection in camera-relative render space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Jumper {
    /// The canopy of the jet: place, and turn from `+Z` ahead, `+Y` up.
    pub canopy: (Vec3, Quat),
    /// The seat, placed the same way.
    pub seat: (Vec3, Quat),
    /// The small parachute behind the seat trails this way.
    pub drogue: Option<Vec3>,
    /// The pilot's hips.
    pub pilot: Vec3,
    /// Where the pilot faces.
    pub facing: Vec3,
    /// What the pilot does.
    pub pose: JumperPose,
    /// The parachute, once it has been fired.
    pub chute: Option<Parachute>,
}

/// Triangles being built.
#[derive(Debug, Default)]
struct Build {
    vertices: Vec<Vertex>,
    fine: bool,
}

/// Three axes at right angles and a place.
#[derive(Debug, Clone, Copy)]
struct Axes {
    at: Vec3,
    right: Vec3,
    up: Vec3,
    ahead: Vec3,
}

impl Axes {
    /// From a turn that maps `+X` to port, `+Y` up and `+Z` ahead.
    fn turned(at: Vec3, q: Quat) -> Self {
        Self {
            at,
            right: q * Vec3::NEG_X,
            up: q * Vec3::Y,
            ahead: q * Vec3::Z,
        }
    }

    /// Upright along `up`, looking as nearly along `ahead` as it can.
    fn along(at: Vec3, up: Vec3, ahead: Vec3) -> Self {
        let up = up.normalize_or(Vec3::Y);
        let right = ahead.cross(up).normalize_or(up.any_orthonormal_vector());
        Self {
            at,
            right,
            up,
            ahead: up.cross(right),
        }
    }

    fn p(&self, right: f32, up: f32, ahead: f32) -> Vec3 {
        self.at + self.right * right + self.up * up + self.ahead * ahead
    }
}

impl Build {
    fn tri(&mut self, p: [Vec3; 3], n: [Vec3; 3], color: Rgb, ao: f32) {
        for (p, n) in p.into_iter().zip(n) {
            let v = Vertex::new(p.to_array(), n.to_array(), color, ao);
            self.vertices.push(v);
        }
    }

    fn quad(&mut self, p: [Vec3; 4], n: [Vec3; 4], color: Rgb, ao: f32) {
        self.tri([p[0], p[1], p[2]], [n[0], n[1], n[2]], color, ao);
        self.tri([p[0], p[2], p[3]], [n[0], n[2], n[3]], color, ao);
    }

    fn flat(&mut self, p: [Vec3; 4], color: Rgb) {
        let n = (p[2] - p[0]).cross(p[3] - p[1]).normalize_or(Vec3::Y);
        self.quad(p, [n; 4], color, 1.0);
    }

    /// Box about `c` (right, up, ahead) with half sizes `h`.
    fn block(&mut self, a: &Axes, c: Vec3, h: Vec3, color: Rgb) {
        let p = |x: f32, y: f32, z: f32| a.p(c.x + x * h.x, c.y + y * h.y, c.z + z * h.z);
        for s in [-1.0, 1.0] {
            let sides = [
                [p(s, -1., -1.), p(s, 1., -1.), p(s, 1., 1.), p(s, -1., 1.)],
                [p(-1., s, -1.), p(1., s, -1.), p(1., s, 1.), p(-1., s, 1.)],
                [p(-1., -1., s), p(1., -1., s), p(1., 1., s), p(-1., 1., s)],
            ];
            for side in sides {
                self.flat(side, color);
            }
        }
    }

    /// Tapered round bar.
    fn bar(&mut self, a: Vec3, b: Vec3, (ra, rb): (f32, f32), color: Rgb) {
        let sides = if self.fine { 9 } else { 5 };
        let along = (b - a).normalize_or(Vec3::Y);
        let (u, v) = along.any_orthonormal_pair();
        let ring = |k: usize| {
            let (s, c) = (TAU * k as f32 / sides as f32).sin_cos();
            u * c + v * s
        };
        for k in 0..sides {
            let (n, m) = (ring(k), ring(k + 1));
            let p = [a + n * ra, a + m * ra, b + m * rb, b + n * rb];
            self.quad(p, [n, m, m, n], color, 1.0);
        }
    }

    /// Ball stretched to the radii `r` (right, up, ahead).
    fn ball(&mut self, a: &Axes, c: Vec3, r: Vec3, color: Rgb) {
        let (rows, cols) = if self.fine { (7, 12) } else { (4, 6) };
        let at = |i: usize, k: usize| {
            let (st, ct) = (PI * i as f32 / rows as f32).sin_cos();
            let (sp, cp) = (TAU * k as f32 / cols as f32).sin_cos();
            Vec3::new(st * cp, ct, st * sp)
        };
        let place = |d: Vec3| {
            let q = c + d * r;
            a.p(q.x, q.y, q.z)
        };
        let normal = |d: Vec3| {
            let d = d / r;
            (a.right * d.x + a.up * d.y + a.ahead * d.z).normalize_or(a.up)
        };
        for i in 0..rows {
            for k in 0..cols {
                let d = [at(i, k), at(i, k + 1), at(i + 1, k + 1), at(i + 1, k)];
                self.quad(d.map(place), d.map(normal), color, 1.0);
            }
        }
    }

    /// Thin line that never gets narrower than most of a pixel.
    fn line(&mut self, a: Vec3, b: Vec3, wide_m: f32, color: Rgb) {
        let middle = a.midpoint(b);
        let half = 0.5 * wide_m.max(middle.length() * 0.001_4);
        let side = (b - a).cross(middle).normalize_or(Vec3::X) * half;
        let n = -middle.normalize_or(Vec3::Y);
        self.quad([a - side, a + side, b + side, b - side], [n; 4], color, 1.0);
    }

    fn jet_canopy(&mut self, (at, turn): (Vec3, Quat)) {
        let a = Axes::turned(at, turn);
        let (rows, cols) = if self.fine { (10, 10) } else { (5, 6) };
        // Along the length, then over the arch.
        let point = |i: usize, k: usize| {
            let t = i as f32 / rows as f32;
            let (s, c) = (PI * k as f32 / cols as f32).sin_cos();
            let full = (1.0 - (2.0 * t - 0.85).abs().powf(2.6)).max(0.06).sqrt();
            let p = Vec3::new(0.42 * c * full, 0.56 * s * full - 0.28, 1.25 - 2.5 * t);
            (p, Vec3::new(c / 0.42, s / 0.56, 0.4 * (1.0 - 2.0 * t)))
        };
        for i in 0..rows {
            for k in 0..cols {
                let q = [(i, k), (i, k + 1), (i + 1, k + 1), (i + 1, k)].map(|(i, k)| point(i, k));
                let rim = k == 0 || k + 1 == cols || i == 0 || i + 1 == rows;
                self.quad(
                    q.map(|(p, _)| a.p(p.x, p.y, p.z)),
                    q.map(|(_, n)| (a.right * n.x + a.up * n.y + a.ahead * n.z).normalize()),
                    if rim { FRAME } else { GLASS },
                    1.0,
                );
            }
        }
    }

    /// The seat about its middle; the pilot's hips are at its origin.
    fn seat(&mut self, (at, turn): (Vec3, Quat)) {
        let a = Axes::turned(at, turn);
        let v = Vec3::new;
        self.block(&a, v(0.0, 0.18, -0.30), v(0.23, 0.55, 0.07), METAL);
        self.block(&a, v(0.0, 0.20, -0.215), v(0.17, 0.36, 0.025), CUSHION);
        self.block(&a, v(0.0, 0.79, -0.25), v(0.16, 0.13, 0.09), METAL);
        self.block(&a, v(0.0, -0.32, 0.03), v(0.23, 0.17, 0.27), METAL);
        self.block(&a, v(0.0, -0.13, 0.05), v(0.18, 0.03, 0.24), CUSHION);
        for s in [-1.0, 1.0] {
            self.block(&a, v(s * 0.25, -0.12, 0.04), v(0.022, 0.12, 0.27), METAL);
            self.block(&a, v(s * 0.21, 0.02, 0.27), v(0.02, 0.05, 0.05), YELLOW);
            // Rails that ran in the jet.
            self.bar(
                a.p(s * 0.17, -0.5, -0.4),
                a.p(s * 0.17, 0.85, -0.4),
                (0.025, 0.025),
                FRAME,
            );
        }
    }

    /// The pilot. `a` stands at the hips.
    fn pilot(&mut self, a: &Axes, pose: JumperPose) {
        let v = Vec3::new;
        // Knee, foot, elbow and hand of the right side: right, up, ahead.
        let (knee, foot, elbow, hand) = match pose {
            JumperPose::Seated => (
                v(0.13, 0.06, 0.44),
                v(0.12, -0.38, 0.52),
                v(0.25, 0.22, 0.10),
                v(0.16, 0.06, 0.32),
            ),
            JumperPose::Hanging => (
                v(0.13, -0.42, 0.14),
                v(0.12, -0.86, 0.0),
                v(0.31, 0.56, 0.12),
                v(0.20, 0.86, 0.05),
            ),
            JumperPose::Limp | JumperPose::Lying => (
                v(0.10, -0.44, 0.06),
                v(0.13, -0.89, 0.03),
                v(0.27, 0.20, 0.0),
                v(0.29, -0.08, 0.05),
            ),
            JumperPose::Standing => (
                v(0.13, -0.46, 0.04),
                v(0.15, -0.92, -0.02),
                v(0.28, 0.21, -0.03),
                v(0.25, -0.03, 0.10),
            ),
            JumperPose::Floating => (
                v(0.16, -0.36, 0.24),
                v(0.18, -0.78, 0.1),
                v(0.42, 0.30, 0.16),
                v(0.50, 0.34, 0.42),
            ),
        };
        let at = |q: Vec3| a.p(q.x, q.y, q.z);
        self.bar(
            at(v(0.0, -0.05, 0.0)),
            at(v(0.0, 0.26, 0.0)),
            (0.155, 0.15),
            SUIT,
        );
        self.bar(
            at(v(0.0, 0.22, 0.0)),
            at(v(0.0, 0.50, -0.01)),
            (0.17, 0.155),
            HARNESS,
        );
        self.bar(
            at(v(0.0, 0.50, -0.01)),
            at(v(0.0, 0.57, 0.0)),
            (0.155, 0.06),
            HARNESS,
        );
        self.block(a, v(0.0, 0.33, -0.17), v(0.15, 0.2, 0.05), HARNESS);
        for s in [-1.0, 1.0] {
            let side = |q: Vec3| at(q * Vec3::new(s, 1.0, 1.0));
            let (hip, shoulder) = (side(v(0.09, -0.03, 0.0)), side(v(0.17, 0.47, 0.0)));
            self.bar(hip, side(knee), (0.092, 0.066), SUIT);
            let ankle = knee.lerp(foot, 0.72);
            self.bar(side(knee), side(ankle), (0.066, 0.05), SUIT);
            self.bar(side(ankle), side(foot), (0.056, 0.056), BOOT);
            self.bar(
                side(foot - v(0.0, 0.0, 0.05)),
                side(foot + v(0.0, -0.02, 0.18)),
                (0.05, 0.04),
                BOOT,
            );
            self.bar(shoulder, side(elbow), (0.065, 0.05), SUIT);
            self.bar(side(elbow), side(hand), (0.05, 0.036), SUIT);
            self.ball(a, hand * Vec3::new(s, 1.0, 1.0), Vec3::splat(0.05), GLOVE);
        }
        let head = match pose {
            JumperPose::Limp => v(0.02, 0.66, 0.10),
            JumperPose::Hanging => v(0.0, 0.70, 0.02),
            _ => v(0.0, 0.71, 0.01),
        };
        self.ball(a, head, v(0.135, 0.15, 0.155), HELMET);
        self.ball(a, head + v(0.0, 0.015, 0.045), v(0.122, 0.085, 0.13), VISOR);
        self.ball(
            a,
            head + v(0.0, -0.085, 0.10),
            v(0.055, 0.06, 0.075),
            HARNESS,
        );
        if pose == JumperPose::Floating {
            for s in [-1.0, 1.0] {
                self.ball(a, v(s * 0.17, 0.46, 0.08), v(0.12, 0.11, 0.17), VEST);
            }
        }
    }

    fn drogue(&mut self, seat: Vec3, trails: Vec3) {
        let a = Axes::along(seat + trails * 5.2, trails, Vec3::Y);
        let n = if self.fine { 14 } else { 8 };
        let ring = |k: usize, r: f32, h: f32| {
            let (s, c) = (TAU * k as f32 / n as f32).sin_cos();
            (
                a.p(r * c, h, r * s),
                (a.right * c + a.ahead * s).normalize(),
            )
        };
        for k in 0..n {
            let (low, low2) = (ring(k, 0.72, 0.0), ring(k + 1, 0.72, 0.0));
            let (top, top2) = (ring(k, 0.30, 0.42), ring(k + 1, 0.30, 0.42));
            let up = |n: Vec3| (n + a.up * 0.7).normalize();
            let normals = [low.1, low2.1, up(top2.1), up(top.1)];
            self.quad([low.0, low2.0, top2.0, top.0], normals, WHITE, 1.0);
            if k % 2 == 0 {
                self.line(seat, low.0, 0.012, LINE);
            }
        }
    }

    fn parachute(&mut self, pilot: Vec3, c: &Parachute, far: bool) {
        let shut = 1.0 - c.open;
        // It is drawn out of its pack before it fills.
        let drawn = (c.open * 5.0).clamp(0.05, 1.0);
        let a = Axes::along(pilot, c.up, Vec3::X);
        let shoulders = pilot + a.up * 0.55;
        let wide = RADIUS_M * (0.07 + 0.93 * c.open.powf(1.4)) * drawn;
        let high = (HEIGHT_M + 2.6 * shut) * drawn;
        let skirt = LINES_M * drawn;
        // Fallen, it lies downwind of the pilot, a little crumpled.
        let settled = c.down_s.map_or(0.0, |s| {
            let t = (s / SETTLES_S).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        });
        let ground = pilot - Vec3::Y * HIPS_M;
        let lee = c.lee.with_y(0.0).normalize_or(Vec3::X);
        let across = lee.cross(Vec3::Y);
        let fallen = |angle: f32, out: f32| {
            let r = RADIUS_M * (0.15 + 1.05 * out);
            let (s, co) = angle.sin_cos();
            let p = lee * (LINES_M + 1.5 + r * co * 1.1) + across * (r * s * 0.9);
            let folds = (angle * 5.0 + 1.0).sin() * (out * 7.0 + 0.6).sin();
            let rise = 0.06 + (0.30 * (1.0 - out) + 0.16) * folds.abs();
            ground + p + Vec3::Y * (rise + p.x * c.slope.x + p.z * c.slope.y)
        };
        let place = |angle: f32, s: f32, bulge: f32| {
            // `s` runs from the vent at the top to the skirt.
            let bend = 0.12 + s * (1.72 - 0.12);
            let r = wide * bend.sin() * (1.0 + bulge * bend.sin());
            let h = skirt + high * bend.cos().max(-0.15);
            let flying = shoulders + a.up * h + (a.right * angle.cos() + a.ahead * angle.sin()) * r;
            if settled <= 0.0 {
                return flying;
            }
            // The top goes over with the wind, and the rest follows.
            let slump = (settled * 1.35 - 0.35 * s).clamp(0.0, 1.0);
            let mut p = flying.lerp(fallen(angle, s), slump);
            p.y += (slump * (1.0 - slump)) * 1.5 * (angle * 3.0).sin().abs();
            p
        };
        let (rows, half) = match (far, self.fine) {
            (true, _) => (3, 1),
            (_, false) => (4, 1),
            (_, true) => (8, 2),
        };
        let gores = if self.fine && !far { GORES } else { GORES / 2 };
        let cols = gores * half;
        let point = |k: usize, i: usize| {
            let bulge = if half == 2 && k % 2 == 1 { 0.075 } else { 0.0 };
            place(TAU * k as f32 / cols as f32, i as f32 / rows as f32, bulge)
        };
        let mut skirt_at = Vec::with_capacity(gores);
        for k in 0..cols {
            let gore = k / half;
            // Quarters of the C-9 in its four colours.
            let color = [ORANGE, WHITE, SAND, GREEN][(gore * 4 / gores) % 4];
            for i in 0..rows {
                let p = [
                    point(k, i),
                    point(k + 1, i),
                    point(k + 1, i + 1),
                    point(k, i + 1),
                ];
                // The inside of the seams lies deeper.
                let ao = if i == 0 { 0.8 } else { 1.0 };
                let n = (p[2] - p[0]).cross(p[3] - p[1]).normalize_or(a.up);
                self.quad(p, [n; 4], color, ao);
            }
            if k % half == 0 {
                skirt_at.push(point(k, rows));
            }
        }
        for (k, to) in skirt_at.iter().enumerate() {
            let side = if k * 2 < gores { 0.16 } else { -0.16 };
            let riser = shoulders + a.ahead * side + a.up * 0.55;
            let riser = riser.lerp(ground + lee * 1.2 + Vec3::Y * 0.1, settled);
            self.line(riser, *to, 0.006, LINE);
        }
        if settled < 0.5 {
            for side in [-0.16, 0.16] {
                let from = shoulders + a.right * 0.8 * side;
                let to = shoulders + a.ahead * side + a.up * 0.55;
                self.line(from, to, 0.03, HARNESS);
            }
        }
    }

    fn add(&mut self, j: &Jumper) {
        let near = |p: Vec3| p.length() < SEEN_M;
        if near(j.canopy.0) {
            self.jet_canopy(j.canopy);
        }
        if near(j.seat.0) {
            self.seat(j.seat);
            if let Some(trails) = j.drogue {
                // Its lines come out behind the head.
                self.drogue(Axes::turned(j.seat.0, j.seat.1).p(0.0, 0.7, -0.36), trails);
            }
        }
        if !near(j.pilot) {
            return;
        }
        let up = match (j.pose, &j.chute) {
            (JumperPose::Hanging | JumperPose::Limp, Some(c)) => c.up,
            _ => Vec3::Y,
        };
        let axes = match j.pose {
            JumperPose::Seated => Axes::turned(j.pilot, j.seat.1),
            // On the back, on the ground.
            JumperPose::Lying => {
                Axes::along(j.pilot - Vec3::Y * (HIPS_M - 0.16), j.facing, Vec3::Y)
            }
            _ => Axes::along(j.pilot, up, j.facing),
        };
        if j.pilot.length() < 1_500.0 {
            self.pilot(&axes, j.pose);
        }
        if let Some(c) = &j.chute {
            self.parachute(j.pilot, c, j.pilot.length() > 500.0);
        }
    }
}

/// Draws every ejection of a frame in one call.
#[derive(Debug)]
pub(crate) struct JumperPass {
    vbo: Buffer,
    vao: VertexArray,
    bytes: Vec<u8>,
    /// Whether the driver has finished the program; see [`NOWHERE`].
    warm: bool,
}

impl JumperPass {
    pub(crate) fn new(gl: &Gl) -> Result<Self, GlError> {
        let vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Stream)?;
        let vao = gl.create_vertex_array(&vbo, None, Vertex::STRIDE, &Vertex::attributes())?;
        Ok(Self {
            vbo,
            vao,
            bytes: Vec::new(),
            warm: false,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw(
        &mut self,
        gl: &Gl,
        lit: &LitPass,
        jumpers: &[Jumper],
        tier: QualityTier,
        view: &SkyView,
        palette: &SkyPalette,
        ground_linear: [f32; 3],
        view_proj: Mat4,
    ) -> Result<(), GlError> {
        let mut b = Build {
            fine: tier != QualityTier::Potato,
            ..Build::default()
        };
        for j in jumpers {
            b.add(j);
        }
        let mut view_proj = view_proj;
        if b.vertices.is_empty() {
            if self.warm {
                return Ok(());
            }
            view_proj = NOWHERE;
            b.vertices = vec![Vertex::new([0.0; 3], [0.0; 3], [0.0; 3], 0.0); 3];
        }
        self.warm = true;
        self.bytes.clear();
        for v in &b.vertices {
            v.write(&mut self.bytes);
        }
        self.vbo.upload(&self.bytes)?;
        lit.begin(gl, view, palette, ground_linear, view_proj);
        lit.place(Vec3::ZERO, Quat::IDENTITY);
        gl.set_cull(CullMode::None);
        gl.draw_triangles(&self.vao, 0, b.vertices.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jumper(open: f32, down_s: Option<f32>, pose: JumperPose) -> Jumper {
        Jumper {
            canopy: (Vec3::new(9.0, 2.0, 30.0), Quat::IDENTITY),
            seat: (Vec3::new(0.0, -5.0, 25.0), Quat::IDENTITY),
            drogue: Some(Vec3::Z),
            pilot: Vec3::new(0.0, 0.0, 22.0),
            facing: Vec3::X,
            pose,
            chute: Some(Parachute {
                open,
                up: Vec3::Y,
                lee: Vec3::X,
                down_s,
                slope: Vec2::ZERO,
            }),
        }
    }

    #[test]
    fn an_ejection_is_cheap() {
        for (fine, most) in [(false, 1_700), (true, 4_500)] {
            let mut b = Build {
                fine,
                ..Build::default()
            };
            b.add(&jumper(1.0, None, JumperPose::Hanging));
            let n = b.vertices.len() / 3;
            assert!(n < most, "{n} triangles");
        }
    }

    #[test]
    fn a_parachute_hangs_over_the_pilot_and_falls_downwind() {
        let middle = |j: &Jumper| {
            let mut b = Build::default();
            b.parachute(j.pilot, &j.chute.expect("parachute"), false);
            let sum: Vec3 = b.vertices.iter().map(|v| Vec3::from(v.position)).sum();
            sum / b.vertices.len() as f32 - j.pilot
        };
        let flies = middle(&jumper(1.0, None, JumperPose::Hanging));
        assert!(flies.y > 5.0 && flies.x.abs() < 0.5, "{flies}");
        let fell = middle(&jumper(1.0, Some(20.0), JumperPose::Standing));
        assert!(fell.y < 0.0 && fell.x > 5.0, "{fell}");
    }
}
