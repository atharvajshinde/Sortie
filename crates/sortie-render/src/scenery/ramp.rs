//! Draws the taxi line and the ground crew: one blended draw for the line and
//! the shadows on the ground, and one solid draw for the crew and the chocks.

use glam::{DVec3, Vec2, Vec3};
use sortie_core::ramp::CrewState;
use sortie_gl::{Gl, GlError};

use super::crew::build_person;
use super::{Batch, Finish, Mesh};
use crate::air::luminance;
use crate::color::Srgb8;
use crate::ramp::{CrewScene, RampScene, Stand};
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
const STRAIGHT_STEP_M: f64 = 16.0;
const STRAIGHT_COS: f64 = 0.9998;
/// Marks are drawn this much nearer to the eye than the ground they lie on.
/// That moves nothing on the screen and wins the depth test.
const NEARER: f32 = 0.992;
/// The crew is not drawn farther away than this, metres.
const CREW_FAR_M: f32 = 400.0;

/// Chocks: half length along the wheel's axle, height and depth, metres.
const CHOCK: (f32, f32, f32) = (0.26, 0.17, 0.20);
/// From the middle of the wheel to the near side of a chock (estimated, for
/// tyres of 0.6 to 0.9 m).
const CHOCK_GAP_M: f32 = 0.30;
/// How far to the side the chocks are pulled, metres, and how long it takes.
const PULL_M: f32 = 1.3;
const PULL_S: f32 = 1.4;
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
        let RampScene { line, crew, .. } = &scene.ramp;
        let eye = scene.camera_pos_m;
        let light = &scene.palette.light;
        let day =
            luminance(light.sun) * scene.view.sun_dir[1].max(0.0) + luminance(light.sky_ambient);
        let mut marks = Mesh::new();
        taxi_line(&mut marks, line, eye, line_colour(day));
        let mut solid = Mesh::new();
        let near = |c: &&CrewScene| (c.person.at_m - eye).length() < f64::from(CREW_FAR_M);
        if let Some(c) = crew.as_ref().filter(near) {
            // Soft daylight still darkens the ground under a person.
            let dark = (110.0 * (day * 4.0).min(1.0)) as u8;
            blob(&mut marks, (c.person.at_m - eye).as_vec3(), 0.42, dark);
            build_person(&mut solid, &c.person, eye, c.state, c.for_s);
            for (stand, out) in c.chocks.iter().zip([-1.0, 1.0]) {
                chocks(&mut solid, stand, eye, out * pulled_m(c.state, c.for_s));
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

/// How far the chocks have been pulled to the side.
fn pulled_m(state: CrewState, for_s: f32) -> f32 {
    match state {
        CrewState::Away | CrewState::ChocksIn => 0.0,
        CrewState::ChocksOut => {
            let t = (for_s / PULL_S).clamp(0.0, 1.0);
            PULL_M * t * t * (3.0 - 2.0 * t)
        }
        CrewState::ClearToTaxi => PULL_M,
    }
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

/// A round soft shadow.
fn blob(mesh: &mut Mesh, at: Vec3, radius_m: f32, alpha: u8) {
    const SIDES: usize = 10;
    let rim = |k: usize| {
        let (s, c) = (k as f32 / SIDES as f32 * std::f32::consts::TAU).sin_cos();
        (at + Vec3::new(c, 0.0, s) * radius_m) * NEARER
    };
    for k in 0..SIDES {
        mesh.vertex(at * NEARER, Vec3::Y, [0, 0, 0, alpha], Vec2::ZERO);
        mesh.vertex(rim(k), Vec3::Y, [0; 4], Vec2::ZERO);
        mesh.vertex(rim(k + 1), Vec3::Y, [0; 4], Vec2::ZERO);
    }
}

/// Forward and right on the ground for a heading.
pub(super) fn axes(heading_rad: f64) -> (Vec3, Vec3) {
    let (s, c) = (heading_rad.sin() as f32, heading_rad.cos() as f32);
    (Vec3::new(s, 0.0, -c), Vec3::new(c, 0.0, s))
}

/// A pair of wedges before and behind a wheel with the rope between them,
/// `right_m` beside it.
fn chocks(mesh: &mut Mesh, wheel: &Stand, eye: DVec3, right_m: f32) {
    let (fwd, right) = axes(wheel.heading_rad);
    let base = (wheel.at_m - eye).as_vec3() + right * right_m;
    let (half, height, depth) = CHOCK;
    for way in [fwd, -fwd] {
        let near = base + way * CHOCK_GAP_M;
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
    // The rope lies on the outer side.
    let side = right * (if right_m < 0.0 { -1.0 } else { 1.0 } * (half + 0.03));
    let (a, b) = (
        base + side + fwd * CHOCK_GAP_M,
        base + side - fwd * CHOCK_GAP_M,
    );
    mesh.inside = base + side - Vec3::Y;
    let (w, y) = (right * 0.012, Vec3::Y * 0.02);
    mesh.face(
        [a - w + y, a + w + y, b + w + y, b - w + y],
        [Vec2::ZERO; 4],
        ROPE,
        Finish::Plain,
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
    fn chocks_slide_out_once_and_stay_there() {
        assert_eq!(pulled_m(CrewState::ChocksIn, 9.0), 0.0);
        assert_eq!(pulled_m(CrewState::ChocksOut, 0.0), 0.0);
        assert_eq!(pulled_m(CrewState::ChocksOut, 5.0), PULL_M);
        assert_eq!(pulled_m(CrewState::ClearToTaxi, 0.0), PULL_M);
    }
}
