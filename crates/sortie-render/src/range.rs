//! The bombing range: painted rings, vehicles and containers to aim at.
//! They join the airbase's vertex batch, so they cost no draw call.

use glam::{DVec2, DVec3, Vec2, Vec3};

use crate::airbase::Footprint;
use crate::scenery::{Finish, Mesh};

/// What stands or is painted on the range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RangePropKind {
    /// Lorry, 8 m long.
    Truck,
    /// Armoured vehicle, 7 m long.
    Armour,
    /// Shipping container, 12.2 m long.
    Container,
    /// Painted ring.
    Ring {
        /// Outer radius in metres.
        radius_m: f32,
        /// Width of the paint in metres.
        width_m: f32,
    },
}

/// One thing on the range.
#[derive(Debug, Clone, PartialEq)]
pub struct RangeProp {
    /// What it is.
    pub kind: RangePropKind,
    /// Ground under its centre, render world metres.
    pub ground_m: DVec3,
    /// Heading of its length, radians.
    pub heading_rad: f64,
    /// Burnt out.
    pub wrecked: bool,
    /// Heights of the ground round a ring, relative to `ground_m`, at the
    /// outer and inner edge of [`RING_STEPS`] equal steps. Empty if flat.
    pub rim_m: Vec<[f32; 2]>,
}

/// Straight pieces in a ring.
pub const RING_STEPS: usize = 48;

/// Point `k` of a ring of `radius` as x/z offsets.
pub fn ring_point(k: usize, radius: f64) -> DVec2 {
    let a = std::f64::consts::TAU * k as f64 / RING_STEPS as f64;
    DVec2::new(a.cos(), a.sin()) * radius
}

const SAND: [u8; 4] = [170, 152, 112, 255];
const CANVAS: [u8; 4] = [104, 104, 78, 255];
const OLIVE: [u8; 4] = [92, 96, 68, 255];
const GLASS: [u8; 4] = [40, 54, 64, 255];
const RUST: [u8; 4] = [166, 74, 44, 255];
const BLUE: [u8; 4] = [66, 96, 122, 255];
const BLACK: [u8; 4] = [26, 26, 27, 255];
const BURNT: [u8; 4] = [38, 34, 31, 255];
const ASH: [u8; 4] = [66, 58, 52, 255];
const PAINT: [u8; 4] = [226, 224, 214, 255];

struct Builder<'a> {
    mesh: &'a mut Mesh,
    at: Vec3,
    along: Vec3,
    across: Vec3,
    wrecked: bool,
}

impl Builder<'_> {
    fn p(&self, x: f32, y: f32, z: f32) -> Vec3 {
        self.at + self.along * x + self.across * z + Vec3::Y * y
    }

    /// Box from `x.0` to `x.1` along, `w` wide, `y.0` to `y.1` high.
    fn part(&mut self, x: (f32, f32), w: f32, y: (f32, f32), color: [u8; 4], finish: Finish) {
        let color = match (self.wrecked, color == BLACK || color == GLASS) {
            (true, false) => ASH,
            (true, true) => BURNT,
            _ => color,
        };
        let h = 0.5 * w;
        self.mesh.inside = self.p(0.5 * (x.0 + x.1), 0.5 * (y.0 + y.1), 0.0);
        let c = [(x.0, -h), (x.1, -h), (x.1, h), (x.0, h)];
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
            self.mesh
                .face(pts, uv.map(|(u, v)| Vec2::new(u, v)), color, finish);
        }
        let top = c.map(|(a, b)| self.p(a, y.1, b));
        self.mesh.face(top, [Vec2::ZERO; 4], color, Finish::Plain);
    }
}

/// Adds `props` to `mesh`, whose origin is `origin`, and their shadows to
/// `footprints`.
pub(crate) fn build_range(
    props: &[RangeProp],
    origin: DVec3,
    mesh: &mut Mesh,
    footprints: &mut Vec<Footprint>,
) {
    for prop in props {
        let at = (prop.ground_m - origin).as_vec3();
        let (s, c) = prop.heading_rad.sin_cos();
        let along = Vec3::new(s as f32, 0.0, -c as f32);
        let mut b = Builder {
            mesh,
            at,
            along,
            across: Vec3::new(c as f32, 0.0, s as f32),
            wrecked: prop.wrecked,
        };
        let plain = Finish::Plain;
        let (length, width, height) = match prop.kind {
            RangePropKind::Truck => {
                b.part((-4.0, 4.0), 1.3, (0.6, 1.0), BLACK, plain);
                if !prop.wrecked {
                    b.part((-4.0, 1.5), 2.5, (1.0, 3.0), CANVAS, plain);
                }
                b.part((-4.0, 1.5), 2.5, (0.95, 1.5), SAND, plain);
                b.part((1.8, 4.0), 2.4, (0.8, 1.7), SAND, plain);
                b.part((1.9, 3.3), 2.3, (1.7, 2.5), GLASS, plain);
                b.part((1.9, 3.3), 2.35, (2.45, 2.6), SAND, plain);
                for x in [-3.1, -1.7, 2.9] {
                    b.part((x - 0.5, x + 0.5), 2.45, (0.0, 1.0), BLACK, plain);
                }
                (8.0, 2.5, if prop.wrecked { 1.6 } else { 3.0 })
            }
            RangePropKind::Armour => {
                b.part((-3.5, 3.4), 3.4, (0.0, 0.95), BLACK, plain);
                b.part((-3.4, 3.2), 3.2, (0.75, 1.35), OLIVE, plain);
                b.part((-2.4, 2.2), 2.6, (1.35, 1.6), OLIVE, plain);
                b.part((-1.4, 1.2), 2.2, (1.6, 2.4), OLIVE, plain);
                b.part((1.2, 5.0), 0.2, (1.85, 2.05), BLACK, plain);
                (7.0, 3.4, 2.4)
            }
            RangePropKind::Container => {
                let paint = if prop.ground_m.x.rem_euclid(2.0) < 1.0 {
                    RUST
                } else {
                    BLUE
                };
                let top = if prop.wrecked { 1.5 } else { 2.6 };
                b.part((-6.1, 6.1), 2.44, (0.0, top), paint, Finish::Ribbed);
                (12.2, 2.44, f64::from(top))
            }
            RangePropKind::Ring { radius_m, width_m } => {
                let r = f64::from(radius_m);
                let inner = r - f64::from(width_m);
                // Off the ground a little, against flicker at a distance.
                let point = |k: usize, edge: usize| {
                    let k = k % RING_STEPS;
                    let p = ring_point(k, if edge == 0 { r } else { inner });
                    let y = prop.rim_m.get(k).map_or(0.0, |h| h[edge]) + 0.35;
                    at + Vec3::new(p.x as f32, y, p.y as f32)
                };
                b.mesh.inside = at - Vec3::Y * 1000.0;
                for k in 0..RING_STEPS {
                    b.mesh.quad(
                        point(k, 0),
                        point(k + 1, 0),
                        point(k + 1, 1),
                        point(k, 1),
                        PAINT,
                    );
                }
                continue;
            }
        };
        let flat = DVec2::new(f64::from(at.x), f64::from(at.z));
        let (l, w) = (
            DVec2::new(s, -c) * (0.5 * length),
            DVec2::new(c, s) * (0.5 * width),
        );
        footprints.push(Footprint {
            corners: [flat - l - w, flat + l - w, flat + l + w, flat - l + w],
            height_m: height,
            ground_m: f64::from(at.y),
            shade: 1.0,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_range_is_cheap_and_wrecks_are_lower() {
        let prop = |kind, wrecked| RangeProp {
            kind,
            ground_m: DVec3::new(100.0, 10.0, -50.0),
            heading_rad: 0.4,
            wrecked,
            rim_m: Vec::new(),
        };
        let top = |kind, wrecked| {
            let (mut mesh, mut feet) = (Mesh::new(), Vec::new());
            build_range(&[prop(kind, wrecked)], DVec3::ZERO, &mut mesh, &mut feet);
            (mesh.bytes.len() / 28 / 3, feet[0].height_m)
        };
        for kind in [RangePropKind::Truck, RangePropKind::Container] {
            assert!(top(kind, true).1 < top(kind, false).1);
        }
        let tris: usize = [RangePropKind::Truck; 5]
            .into_iter()
            .chain([RangePropKind::Armour; 3])
            .map(|k| top(k, false).0)
            .sum();
        assert!(tris < 1_500, "{tris} triangles");
    }
}
