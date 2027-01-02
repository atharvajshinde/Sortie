//! The airliners' side of Srinagar: terminal, jet bridges, hangars and the
//! control tower. Outlines and places come from `sortie_core::srinagar`.

use glam::{Vec2, Vec3};
use sortie_core::solids::Solid;
use sortie_core::srinagar::{
    FRONT, TERMINAL_HIGH_M, TERMINAL_M, TOWER_HIGH_M, TOWER_M, bridges, halls, legs, terminal,
};

use super::{Base, CONCRETE, GLASS, LAMP_RED, METAL, Plan, ROOF, STEEL, Skin, WALL_PALE, WHITE};
use crate::scenery::Finish;

type Point = (f64, f64);

/// Builds it all; the frame must be that of the runway.
pub(super) fn build(b: &mut Base<'_>) {
    terminal_building(b);
    for s in bridges() {
        let g = b.ground(s.centre_m.0, s.centre_m.1);
        turned(b, &s, g, (WHITE, Finish::Windows), (ROOF, Finish::Plain));
    }
    for s in legs() {
        let g = b.ground(s.centre_m.0, s.centre_m.1);
        turned(b, &s, g, (STEEL, Finish::Plain), (STEEL, Finish::Plain));
    }
    for (k, s) in halls().enumerate() {
        let g = b.ground(s.centre_m.0, s.centre_m.1);
        let wall = if k % 3 == 2 { WALL_PALE } else { METAL };
        turned(b, &s, g, (wall, Finish::Ribbed), (ROOF, Finish::Ribbed));
        shadow(b, &s, g);
    }
    tower(b);
}

/// Corners of a turned box in the plan.
fn corners(s: &Solid) -> [Point; 4] {
    let (sin, cos) = s.turn_rad.sin_cos();
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(a, l)| {
        let (a, l) = (a * s.half_m.0, l * s.half_m.1);
        (
            s.centre_m.0 + a * cos + l * sin,
            s.centre_m.1 - a * sin + l * cos,
        )
    })
}

/// A box that is not square to the runway.
fn turned(b: &mut Base<'_>, s: &Solid, ground: f64, wall: Skin, roof: Skin) {
    let (low, high) = s.height_m;
    let (ma, ml) = s.centre_m;
    b.mesh.inside = b.p(ma, ml, ground + 0.5 * (low + high));
    let c = corners(s);
    for k in 0..4 {
        b.wall(c[k], c[(k + 1) % 4], ground, (low, high), wall);
    }
    let (w, l) = (2.0 * s.half_m.0 as f32, 2.0 * s.half_m.1 as f32);
    let uv = [(0.0, 0.0), (w, 0.0), (w, l), (0.0, l)].map(|(u, v)| Vec2::new(u, v));
    let top = c.map(|(a, l)| b.p(a, l, ground + high));
    b.mesh.face(top, uv, roof.0, roof.1);
    // Its underside, where one can walk below it.
    if low > 0.0 {
        let under = c.map(|(a, l)| b.p(a, l, ground + low));
        b.mesh.face(under, uv, STEEL, Finish::Plain);
    }
}

fn shadow(b: &mut Base<'_>, s: &Solid, ground: f64) {
    let half = (s.half_m.1, s.half_m.0);
    b.turned_footprint(s.centre_m, s.turn_rad.to_degrees(), half, s.height_m.1);
    if let Some(f) = b.footprints.last_mut() {
        f.ground_m = ground;
    }
}

/// Glass towards the apron under a wide white roof, plain walls behind.
fn terminal_building(b: &mut Base<'_>) {
    let g = b.ground(-345.0, -1925.0);
    let n = TERMINAL_M.len();
    for k in 0..n {
        let (p, q) = (TERMINAL_M[k], TERMINAL_M[(k + 1) % n]);
        let long = f64::hypot(q.0 - p.0, q.1 - p.1);
        // The building lies to the left of the way round it.
        let (ia, il) = ((q.1 - p.1) / long, -(q.0 - p.0) / long);
        let (ma, ml) = (0.5 * (p.0 + q.0), 0.5 * (p.1 + q.1));
        b.mesh.inside = b.p(ma + ia, ml + il, g + 6.0);
        if k + 1 < FRONT {
            let stone = (CONCRETE, Finish::Panels);
            b.wall(p, q, g, (-1.0, 1.0), stone);
            b.wall(p, q, g, (1.0, 11.0), (GLASS, Finish::Glass));
            b.wall(p, q, g, (11.0, TERMINAL_HIGH_M), (WHITE, Finish::Plain));
            // The roof stands out over the glass.
            let out = |p: Point, by: f64| (p.0 - ia * by, p.1 - il * by);
            let rim = [p, q, out(q, 3.5), out(p, 3.5)];
            for y in [TERMINAL_HIGH_M - 0.9, TERMINAL_HIGH_M] {
                let f = rim.map(|(a, l)| b.p(a, l, g + y));
                b.mesh.inside = b.p(ma, ml, g + TERMINAL_HIGH_M - 0.45);
                b.mesh.quad(f[0], f[1], f[2], f[3], WHITE);
            }
            let edge = (TERMINAL_HIGH_M - 0.9, TERMINAL_HIGH_M);
            b.wall(rim[3], rim[2], g, edge, (WHITE, Finish::Plain));
        } else {
            let wall = (WALL_PALE, Finish::Windows);
            b.wall(p, q, g, (-1.0, TERMINAL_HIGH_M), wall);
        }
    }
    b.mesh.inside = b.p(-345.0, -1925.0, g);
    for [i, j, k] in triangles(&TERMINAL_M) {
        let at = |k: usize| b.p(TERMINAL_M[k].0, TERMINAL_M[k].1, g + TERMINAL_HIGH_M);
        let (p, q, r) = (at(i), at(j), at(k));
        b.mesh.triangle(p, q, r, WHITE);
    }
    // Roof lights along the round side, and a shadow behind every piece.
    for s in terminal() {
        let light = Solid {
            half_m: (3.0, 0.72 * s.half_m.1),
            height_m: (TERMINAL_HIGH_M, TERMINAL_HIGH_M + 1.6),
            ..s
        };
        turned(b, &light, g, (GLASS, Finish::Glass), (METAL, Finish::Plain));
        shadow(b, &s, g);
    }
}

/// Cuts a simple polygon into triangles, one ear after the other.
fn triangles(outline: &[Point]) -> Vec<[usize; 3]> {
    let cross =
        |o: Point, a: Point, b: Point| (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0);
    let n = outline.len();
    let area: f64 = (0..n)
        .map(|k| cross((0.0, 0.0), outline[k], outline[(k + 1) % n]))
        .sum();
    let way = area.signum();
    let mut left: Vec<usize> = (0..n).collect();
    let mut out = Vec::new();
    while left.len() > 2 {
        let m = left.len();
        let ear = (0..m).find(|&k| {
            let t = [left[(k + m - 1) % m], left[k], left[(k + 1) % m]];
            let [p, q, r] = t.map(|i| outline[i]);
            way * cross(p, q, r) > 0.0
                && left.iter().filter(|i| !t.contains(i)).all(|&i| {
                    let x = outline[i];
                    way * cross(p, q, x) < 0.0
                        || way * cross(q, r, x) < 0.0
                        || way * cross(r, p, x) < 0.0
                })
        });
        let Some(k) = ear else { break };
        out.push([left[(k + m - 1) % m], left[k], left[(k + 1) % m]]);
        left.remove(k);
    }
    out
}

/// A concrete shaft with a glazed cab.
fn tower(b: &mut Base<'_>) {
    let (a, l) = TOWER_M;
    let g = b.ground(a, l);
    let (top, cab) = TOWER_HIGH_M;
    let shaft = Plan::about(a, l, (6.0, 6.0));
    let wall = (CONCRETE, Finish::Panels);
    b.solid(shaft, g, (-1.0, top), wall, (ROOF, Finish::Plain));
    b.cylinder((a, l), 4.6, g, (top, top + 1.1), (WHITE, Finish::Plain));
    b.cylinder((a, l), 4.9, g, (top + 1.1, cab), (GLASS, Finish::Glass));
    b.cylinder((a, l), 5.3, g, (cab, cab + 0.8), (WHITE, Finish::Plain));
    let lamp = b.p(a, l, g + cab + 1.4);
    b.mesh.lamp(lamp, Vec3::Y, LAMP_RED, Finish::Lamp);
    b.footprint(shaft, cab, g);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_roof_covers_the_whole_terminal() {
        let t = triangles(&TERMINAL_M);
        assert_eq!(t.len(), TERMINAL_M.len() - 2);
        let area = |p: &[Point]| {
            let n = p.len();
            let twice: f64 = (0..n)
                .map(|k| p[k].0 * p[(k + 1) % n].1 - p[k].1 * p[(k + 1) % n].0)
                .sum();
            0.5 * twice.abs()
        };
        let sum: f64 = t.iter().map(|t| area(&t.map(|k| TERMINAL_M[k]))).sum();
        assert!((sum - area(&TERMINAL_M)).abs() < 1.0);
    }
}
