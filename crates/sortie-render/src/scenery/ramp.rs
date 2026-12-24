//! Draws the taxi line, and what the ground crew handles: one blended draw
//! for the line and one solid draw for chocks and toolboxes.

use glam::{DVec3, Vec2, Vec3};
use sortie_gl::{Gl, GlError};

use super::{Batch, Finish, Mesh};
use crate::air::luminance;
use crate::color::Srgb8;
use crate::ramp::{PropKind, RampScene};
use crate::scene::Scene;

/// Half the width of the line, metres, and at least this angle, so that it
/// does not flicker far away.
const HALF_WIDTH_M: f32 = 0.45;
const HALF_WIDTH_RAD: f32 = 0.0011;
/// The soft edge as a part of that.
const EDGE: f32 = 0.45;
/// Pale blue, unlike the yellow paint and the green HUD.
const LINE: [u8; 3] = [120, 196, 226];
const LINE_ALPHA: f32 = 0.50;
/// The line fades in and out over these distances, metres.
const FADE_IN_M: (f32, f32) = (3.0, 14.0);
const FADE_OUT_M: f32 = 70.0;
/// Longest piece of the line on a straight, metres, and the cosine of the
/// smallest bend that counts as a turn, about one degree.
const STRAIGHT_STEP_M: f64 = 32.0;
const STRAIGHT_COS: f64 = 0.9998;
/// Marks are drawn this much nearer to the eye than the ground they lie on.
/// That moves nothing on the screen and wins the depth test.
const NEARER: f32 = 0.992;
/// Chocks and toolboxes are not drawn farther away than this, metres.
const PROPS_FAR_M: f32 = 120.0;

/// Chocks: half length along the wheel's axle, height and depth, metres.
const CHOCK: (f32, f32, f32) = (0.26, 0.17, 0.20);
/// From the middle of the wheel to the near side of a chock (estimated, for
/// tyres of 0.6 to 0.9 m).
const CHOCK_GAP_M: f32 = 0.30;
/// Rope from the hand to the chocks, metres.
const HANG_M: f32 = 0.34;
/// Toolbox: half its length, height and half its width, metres.
const TOOLBOX: (f32, f32, f32) = (0.25, 0.20, 0.10);
const STEEL_RED: [u8; 4] = [138, 34, 28, 255];
const STEEL: [u8; 4] = [120, 122, 124, 255];
const RUBBER: [u8; 4] = [204, 158, 34, 255];
const ROPE: [u8; 4] = [196, 190, 170, 255];

/// The two draws, filled anew in each frame that shows something.
#[derive(Debug)]
pub(super) struct RampLayer {
    pub(super) marks: Batch,
    pub(super) solid: Batch,
}

impl RampLayer {
    pub(super) fn new(gl: &Gl) -> Result<Self, GlError> {
        Ok(Self {
            marks: Batch::new(gl)?,
            solid: Batch::new(gl)?,
        })
    }

    pub(super) fn prepare(&mut self, scene: &Scene) -> Result<(), GlError> {
        let RampScene { line, props, .. } = &scene.ramp;
        let eye = scene.camera_pos_m;
        let light = &scene.palette.light;
        let day =
            luminance(light.sun) * scene.view.sun_dir[1].max(0.0) + luminance(light.sky_ambient);
        let mut marks = Mesh::new();
        taxi_line(&mut marks, line, eye, line_colour(day));
        let mut solid = Mesh::new();
        for prop in props {
            let at = (prop.at_m - eye).as_vec3();
            if at.length() > PROPS_FAR_M {
                continue;
            }
            let axes = axes(prop.heading_rad);
            match prop.kind {
                PropKind::Chocks => chocks(&mut solid, at, axes, CHOCK_GAP_M),
                PropKind::ChocksInHand => {
                    let low = at - Vec3::Y * (HANG_M + CHOCK.1);
                    chocks(&mut solid, low, axes, 0.03);
                    strap(&mut solid, low + Vec3::Y * CHOCK.1, at, axes);
                }
                PropKind::Toolbox => toolbox(&mut solid, at, axes),
            }
        }
        self.marks.set(&marks.bytes, eye)?;
        self.solid.set(&solid.bytes, eye)
    }
}

/// The line keeps the same strength against the ground by day and by night.
fn line_colour(daylight: f32) -> [u8; 3] {
    let part = (daylight / (daylight + 0.10)).clamp(0.16, 1.0);
    let Srgb8([r, g, b]) = Srgb8(LINE);
    [r, g, b].map(|c| (f32::from(c) * (0.35 + 0.65 * part)) as u8)
}

/// The points a line needs: close together in turns and where it fades in,
/// `STRAIGHT_STEP_M` apart on straights.
fn thinned(points: &[DVec3]) -> Vec<DVec3> {
    let mut kept: Vec<DVec3> = Vec::with_capacity(points.len());
    let mut way_m = 0.0;
    for (i, &p) in points.iter().enumerate() {
        way_m += p.distance(points[i.saturating_sub(1)]);
        let needed = match (kept.last(), points.get(i + 1)) {
            (Some(&last), Some(&next)) => {
                let turns = (p - last)
                    .normalize_or_zero()
                    .dot((next - p).normalize_or_zero());
                way_m < f64::from(FADE_IN_M.1) + 2.0
                    || turns < STRAIGHT_COS
                    || next.distance(last) > STRAIGHT_STEP_M
            }
            _ => true,
        };
        if needed {
            kept.push(p);
        }
    }
    kept
}

/// A band along `points` with soft edges.
fn taxi_line(mesh: &mut Mesh, points: &[DVec3], eye: DVec3, colour: [u8; 3]) {
    let rel: Vec<Vec3> = thinned(points)
        .iter()
        .map(|p| (*p - eye).as_vec3())
        .collect();
    let mut way = vec![0.0; rel.len()];
    for i in 1..rel.len() {
        way[i] = way[i - 1] + rel[i].distance(rel[i - 1]);
    }
    let Some(&end) = way.last() else { return };
    // Four rails: clear, full, full, clear.
    let rails: Vec<([Vec3; 4], u8)> = (0..rel.len())
        .map(|i| {
            let (a, b) = (rel[i.saturating_sub(1)], rel[(i + 1).min(rel.len() - 1)]);
            let right = (b - a).cross(Vec3::Y).normalize_or_zero();
            let half = HALF_WIDTH_M.max(HALF_WIDTH_RAD * rel[i].length());
            let ramp = |from: f32, to: f32, x: f32| ((x - from) / (to - from)).clamp(0.0, 1.0);
            let shown =
                ramp(FADE_IN_M.0, FADE_IN_M.1, way[i]) * ramp(0.0, FADE_OUT_M, end - way[i]);
            let alpha = (255.0 * LINE_ALPHA * shown) as u8;
            let at = [-1.0 - EDGE, EDGE - 1.0, 1.0 - EDGE, 1.0 + EDGE]
                .map(|k| (rel[i] + right * (half * k)) * NEARER);
            (at, alpha)
        })
        .collect();
    let [r, g, b] = colour;
    for w in rails.windows(2) {
        let ((p, pa), (q, qa)) = (&w[0], &w[1]);
        if *pa == 0 && *qa == 0 {
            continue;
        }
        for k in 0..3 {
            let edge = |j: usize, a: u8| [r, g, b, if j == 0 || j == 3 { 0 } else { a }];
            let corner = [
                (p[k], edge(k, *pa)),
                (p[k + 1], edge(k + 1, *pa)),
                (q[k + 1], edge(k + 1, *qa)),
                (q[k], edge(k, *qa)),
            ];
            for i in [0, 1, 2, 0, 2, 3] {
                let (at, colour) = corner[i];
                mesh.vertex(at, Vec3::Y, colour, Vec2::ZERO);
            }
        }
    }
}

/// Forward and right on the ground for a heading.
fn axes(heading_rad: f64) -> (Vec3, Vec3) {
    let (s, c) = (heading_rad.sin() as f32, heading_rad.cos() as f32);
    (Vec3::new(s, 0.0, -c), Vec3::new(c, 0.0, s))
}

/// A pair of wedges before and behind `base`, each `gap_m` away from it, with
/// the rope between them.
fn chocks(mesh: &mut Mesh, base: Vec3, (fwd, right): (Vec3, Vec3), gap_m: f32) {
    let (half, height, depth) = CHOCK;
    for way in [fwd, -fwd] {
        let near = base + way * gap_m;
        let (l, r) = (near - right * half, near + right * half);
        let up = Vec3::Y * height;
        // Steep towards the wheel, sloping away from it.
        let top = way * (0.35 * depth);
        let (lt, rt) = (l + top + up, r + top + up);
        let (lf, rf) = (l + way * depth, r + way * depth);
        mesh.inside = near + top + up * 0.4;
        mesh.quad(l, r, rt, lt, RUBBER);
        mesh.quad(lt, rt, rf, lf, RUBBER);
        mesh.triangle(l, lt, lf, RUBBER);
        mesh.triangle(r, rt, rf, RUBBER);
    }
    let side = right * (half + 0.03);
    let (a, b) = (base + side + fwd * gap_m, base + side - fwd * gap_m);
    mesh.inside = base + side - Vec3::Y;
    let (w, y) = (right * 0.012, Vec3::Y * 0.02);
    mesh.face(
        [a - w + y, a + w + y, b + w + y, b - w + y],
        [Vec2::ZERO; 4],
        ROPE,
        Finish::Plain,
    );
}

/// A rope from the chocks up to the hand, seen from both sides.
fn strap(mesh: &mut Mesh, low: Vec3, hand: Vec3, (fwd, right): (Vec3, Vec3)) {
    for (wide, out) in [(fwd * 0.012, right), (right * 0.012, fwd)] {
        for way in [out, -out] {
            mesh.inside = low - way;
            mesh.quad(low - wide, low + wide, hand + wide, hand - wide, ROPE);
        }
    }
}

/// A box with a lid that slopes to both sides, and a handle in the hand.
fn toolbox(mesh: &mut Mesh, hand: Vec3, (fwd, right): (Vec3, Vec3)) {
    let (long, high, wide) = TOOLBOX;
    let top = hand - Vec3::Y * 0.07;
    let at = |f: f32, r: f32, y: f32| top + fwd * (f * long) + right * (r * wide) + Vec3::Y * y;
    mesh.inside = top - Vec3::Y * (0.5 * high);
    let (low, rim) = (-high, -0.05);
    for s in [-1.0, 1.0] {
        mesh.quad(
            at(-1.0, s, low),
            at(1.0, s, low),
            at(1.0, s, rim),
            at(-1.0, s, rim),
            STEEL_RED,
        );
        mesh.quad(
            at(s, -1.0, low),
            at(s, 1.0, low),
            at(s, 1.0, rim),
            at(s, -1.0, rim),
            STEEL_RED,
        );
        mesh.quad(
            at(-1.0, s, rim),
            at(1.0, s, rim),
            at(1.0, 0.0, 0.0),
            at(-1.0, 0.0, 0.0),
            STEEL_RED,
        );
        mesh.triangle(
            at(s, -1.0, rim),
            at(s, 1.0, rim),
            at(s, 0.0, 0.0),
            STEEL_RED,
        );
    }
    for s in [-0.4, 0.4] {
        strap(mesh, at(s, 0.0, 0.0), hand + fwd * (s * long), (fwd, right));
    }
    let (a, b) = (hand - fwd * (0.42 * long), hand + fwd * (0.42 * long));
    mesh.inside = hand - Vec3::Y;
    mesh.quad(
        a - right * 0.012,
        a + right * 0.012,
        b + right * 0.012,
        b - right * 0.012,
        STEEL,
    );
}

#[cfg(test)]
mod tests {
    use super::super::STRIDE;
    use super::*;

    fn alphas(m: &Mesh) -> impl Iterator<Item = u8> + '_ {
        m.bytes.chunks(STRIDE).map(|v| v[19])
    }

    #[test]
    fn the_line_fades_at_both_ends_and_is_cheap() {
        let points: Vec<_> = (0..250)
            .map(|i| DVec3::new(0.0, 100.0, -2.0 * f64::from(i)))
            .collect();
        let mut m = Mesh::new();
        taxi_line(&mut m, &points, DVec3::new(0.0, 103.0, 5.0), LINE);
        let tris = m.bytes.len() / STRIDE / 3;
        assert!((120..350).contains(&tris), "{tris}");
        assert_eq!(alphas(&m).next(), Some(0));
        assert_eq!(alphas(&m).last(), Some(0));
        let most = alphas(&m).max().expect("vertices");
        assert_eq!(most, (255.0 * LINE_ALPHA) as u8);
    }

    #[test]
    fn no_line_without_a_way() {
        let mut m = Mesh::new();
        taxi_line(&mut m, &[], DVec3::ZERO, LINE);
        taxi_line(&mut m, &[DVec3::ZERO], DVec3::Y, LINE);
        assert!(m.bytes.is_empty());
    }

    #[test]
    fn what_people_carry_costs_little() {
        let mut m = Mesh::new();
        chocks(&mut m, Vec3::ZERO, axes(0.3), 0.03);
        strap(&mut m, Vec3::ZERO, Vec3::Y, axes(0.3));
        toolbox(&mut m, Vec3::Y, axes(0.3));
        let tris = m.bytes.len() / STRIDE / 3;
        assert!((40..80).contains(&tris), "{tris}");
    }
}
