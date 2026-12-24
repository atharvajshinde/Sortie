//! The airbase beside the first airfield's apron, and the runway's lights,
//! signs and windsock (D-292).
//!
//! Everything is laid out in runway space (metres): `across` to the right of
//! the runway heading, `along` it, from the runway's midpoint. Shared positions
//! are in `sortie_core::airfield`. The pavement, roads and markings underneath
//! are painted by `terrain.frag`, so other positions must agree with it.

use std::f64::consts::{PI, TAU};

use glam::{DVec2, DVec3, Vec2, Vec3};
use sortie_terrain::Terrain;
use sortie_terrain::desc::AirfieldDesc;

use sortie_core::airfield::{PARKED_STANDS, TAXI_OFFSET_M, stand_m};

use crate::atmosphere::QualityTier;
use crate::scenery::close::ClosePart;
use crate::scenery::{Finish, Mesh};

/// A building footprint in runway space and its height, for its shadow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Footprint {
    /// Corners in world x/z metres relative to the airfield centre.
    pub corners: [DVec2; 4],
    /// Effective shadow-casting height in metres.
    pub height_m: f64,
    /// Ground height relative to the airfield elevation.
    pub ground_m: f64,
}

/// Mesh and shadow casters of the airbase, relative to the airfield centre.
pub(crate) struct Airbase {
    pub(crate) mesh: Vec<u8>,
    pub(crate) footprints: Vec<Footprint>,
    /// Outline of the parked jets as triangles that do not overlap.
    pub(crate) silhouettes: Vec<[DVec2; 3]>,
    /// Detail that is only drawn close up.
    pub(crate) close: Vec<ClosePart>,
}

/// A jet standing on the apron.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParkedJet {
    /// Ground under its centre, render world metres.
    pub ground_m: DVec3,
    /// Heading of the nose, radians.
    pub heading_rad: f64,
}

/// Jets parked on the apron, noses to the taxiway.
pub fn parked_jets(af: &AirfieldDesc) -> [ParkedJet; 4] {
    let frame = Frame::new(af);
    PARKED_STANDS.map(|stand| {
        let (across, along) = stand_m(stand);
        let p = frame.xz(across, along);
        ParkedJet {
            ground_m: DVec3::new(af.center_x_m + p.x, af.elevation_m, af.center_z_m + p.y),
            heading_rad: af.heading_deg.to_radians() - 0.5 * PI,
        }
    })
}

/// Runway frame: across (right of the heading) and along the heading.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Frame {
    pub(crate) right: DVec2,
    pub(crate) along: DVec2,
}

impl Frame {
    pub(crate) fn new(af: &AirfieldDesc) -> Self {
        let h = af.heading_deg.to_radians();
        Self {
            right: DVec2::new(h.cos(), h.sin()),
            along: DVec2::new(h.sin(), -h.cos()),
        }
    }

    /// World x/z offset of runway-space `(across, along)`.
    fn xz(&self, across: f64, along: f64) -> DVec2 {
        self.right * across + self.along * along
    }
}

/// Plan rectangle in runway space.
#[derive(Debug, Clone, Copy)]
struct Plan {
    a0: f64,
    a1: f64,
    l0: f64,
    l1: f64,
}

const fn plan(a0: f64, a1: f64, l0: f64, l1: f64) -> Plan {
    Plan { a0, a1, l0, l1 }
}

impl Plan {
    /// Rectangle `(across, along)` metres in size about a centre.
    fn about(across: f64, along: f64, size: (f64, f64)) -> Self {
        plan(
            across - 0.5 * size.0,
            across + 0.5 * size.0,
            along - 0.5 * size.1,
            along + 0.5 * size.1,
        )
    }

    fn mid(&self) -> (f64, f64) {
        (0.5 * (self.a0 + self.a1), 0.5 * (self.l0 + self.l1))
    }

    fn grown(&self, by: f64) -> Self {
        plan(self.a0 - by, self.a1 + by, self.l0 - by, self.l1 + by)
    }

    fn corners(&self) -> [(f64, f64); 4] {
        let Self { a0, a1, l0, l1 } = *self;
        [(a0, l0), (a1, l0), (a1, l1), (a0, l1)]
    }
}

/// Colour and finish of a surface.
type Skin = ([u8; 4], Finish);

const fn rgb(r: u8, g: u8, b: u8) -> [u8; 4] {
    [r, g, b, 255]
}

/// Building palette (sRGB).
const CONCRETE: [u8; 4] = rgb(168, 162, 150);
const CONCRETE_DARK: [u8; 4] = rgb(124, 120, 112);
const METAL: [u8; 4] = rgb(158, 162, 156);
const METAL_TAN: [u8; 4] = rgb(178, 166, 142);
const ROOF: [u8; 4] = rgb(126, 124, 118);
const DOOR: [u8; 4] = rgb(104, 110, 108);
const WALL: [u8; 4] = rgb(200, 188, 164);
const WALL_PALE: [u8; 4] = rgb(210, 204, 190);
const GLASS: [u8; 4] = rgb(40, 54, 64);
const WHITE: [u8; 4] = rgb(222, 222, 216);
const RED: [u8; 4] = rgb(176, 46, 34);
const ORANGE: [u8; 4] = rgb(224, 104, 30);
const BLACK: [u8; 4] = rgb(24, 25, 27);
const STEEL: [u8; 4] = rgb(112, 114, 116);
const EARTH: [u8; 4] = rgb(150, 136, 112);
const OLIVE: [u8; 4] = rgb(92, 96, 72);
const YELLOW: [u8; 4] = rgb(206, 164, 40);

/// Lamp colours.
const LAMP_WHITE: [u8; 4] = rgb(255, 246, 220);
const LAMP_GREEN: [u8; 4] = rgb(60, 255, 130);
const LAMP_RED: [u8; 4] = rgb(255, 50, 30);
const LAMP_BLUE: [u8; 4] = rgb(70, 110, 255);

/// Builder for the airbase in runway space.
struct Base<'a> {
    mesh: Mesh,
    frame: Frame,
    terrain: &'a Terrain,
    center: DVec3,
    footprints: Vec<Footprint>,
    silhouettes: Vec<[DVec2; 3]>,
    close: Vec<ClosePart>,
    tier: QualityTier,
}

impl Base<'_> {
    /// Builds something about `(across, along)` that is only drawn close up.
    /// Its triangles do not count against the base seen from the air.
    fn close_up(&mut self, at: (f64, f64), build: impl FnOnce(&mut Self)) {
        let far = std::mem::replace(&mut self.mesh, Mesh::new());
        build(self);
        let near = std::mem::replace(&mut self.mesh, far);
        self.close.push(ClosePart {
            at_m: self.p(at.0, at.1, self.ground(at.0, at.1)),
            bytes: near.bytes,
        });
    }

    /// Sides of a round thing seen from a few metres.
    fn sides(&self) -> usize {
        match self.tier {
            QualityTier::Potato => 6,
            QualityTier::Medium => 10,
            QualityTier::High => 16,
        }
    }

    /// Round bar or drum from `a` to `b` with flat ends.
    fn tube(&mut self, a: Vec3, b: Vec3, radius_m: f32, color: [u8; 4]) {
        let axis = (b - a).normalize_or_zero();
        let u = axis.any_orthonormal_vector() * radius_m;
        let v = axis.cross(u);
        let n = self.sides();
        self.mesh.inside = (a + b) * 0.5;
        let rim = |k: usize| {
            let t = std::f32::consts::TAU * k as f32 / n as f32;
            u * t.cos() + v * t.sin()
        };
        for k in 0..n {
            let (p, q) = (rim(k), rim(k + 1));
            self.mesh.quad(a + p, a + q, b + q, b + p, color);
            self.mesh.triangle(a, a + p, a + q, color);
            self.mesh.triangle(b, b + p, b + q, color);
        }
    }

    /// Local ground height (relative to the airfield) under a runway point.
    fn ground(&self, across: f64, along: f64) -> f64 {
        let p = self.frame.xz(across, along);
        let (x, z) = (self.center.x + p.x, self.center.z + p.y);
        if self.terrain.contains(x, z) {
            self.terrain.height_at(x, z) - self.center.y
        } else {
            0.0
        }
    }

    /// Point in batch space from runway space and height.
    fn p(&self, across: f64, along: f64, y: f64) -> Vec3 {
        let xz = self.frame.xz(across, along);
        Vec3::new(xz.x as f32, y as f32, xz.y as f32)
    }

    /// Unit vector along `(across, along)` on the ground.
    fn dir(&self, across: f64, along: f64) -> Vec3 {
        self.p(across, along, 0.0).normalize_or_zero()
    }

    fn footprint(&mut self, at: Plan, height_m: f64, ground_m: f64) {
        let corners = at.corners().map(|(a, l)| self.frame.xz(a, l));
        self.footprints.push(Footprint {
            corners,
            height_m,
            ground_m,
        });
    }

    /// Vertical wall between two ground points, `y0..y1` above `ground`.
    fn wall(&mut self, a: (f64, f64), b: (f64, f64), ground: f64, y: (f64, f64), skin: Skin) {
        let len = (b.0 - a.0).hypot(b.1 - a.1) as f32;
        let pts = [
            self.p(a.0, a.1, ground + y.0),
            self.p(a.0, a.1, ground + y.1),
            self.p(b.0, b.1, ground + y.1),
            self.p(b.0, b.1, ground + y.0),
        ];
        let (v0, v1) = (y.0 as f32, y.1 as f32);
        let uv = [(0.0, v0), (0.0, v1), (len, v1), (len, v0)].map(|(u, v)| Vec2::new(u, v));
        self.mesh.face(pts, uv, skin.0, skin.1);
    }

    /// Box from `y.0` to `y.1` above `ground`, without a floor or a shadow.
    fn solid(&mut self, at: Plan, ground: f64, y: (f64, f64), wall: Skin, roof: Skin) {
        let m = at.mid();
        self.mesh.inside = self.p(m.0, m.1, ground + 0.5 * (y.0 + y.1));
        let c = at.corners();
        for k in 0..4 {
            self.wall(c[k], c[(k + 1) % 4], ground, y, wall);
        }
        let pts = c.map(|(a, l)| self.p(a, l, ground + y.1));
        let uv = c.map(|(a, l)| Vec2::new((a - at.a0) as f32, (l - at.l0) as f32));
        self.mesh.face(pts, uv, roof.0, roof.1);
    }

    /// Plain box in one colour.
    fn cube(&mut self, at: Plan, ground: f64, y: (f64, f64), color: [u8; 4]) {
        self.solid(
            at,
            ground,
            y,
            (color, Finish::Plain),
            (color, Finish::Plain),
        );
    }

    /// Flat-roofed building: walls, parapet, roof plant and a shadow.
    fn building(&mut self, at: Plan, height: f64, wall: Skin) {
        let m = at.mid();
        let g = self.ground(m.0, m.1);
        self.solid(at, g, (-1.0, height), wall, (ROOF, Finish::Panels));
        self.solid(
            at.grown(0.25),
            g,
            (height - 0.15, height + 0.5),
            (CONCRETE_DARK, Finish::Plain),
            (ROOF, Finish::Panels),
        );
        // Air handling units along the roof.
        let long = at.l1 - at.l0;
        let n = (long / 14.0).ceil().max(1.0) as usize;
        for k in 0..n {
            let l = at.l0 + long * (k as f64 + 0.5) / n as f64;
            let shift = if k % 2 == 0 { 3.0 } else { -4.0 };
            let unit = Plan::about(m.0 + shift, l, (2.6, 3.4));
            self.solid(
                unit,
                g,
                (height + 0.5, height + 2.0),
                (METAL, Finish::Ribbed),
                (STEEL, Finish::Plain),
            );
        }
        // Entrance facing the apron, with a canopy.
        let door = Plan::about(at.a0 - 0.05, m.1, (0.2, 2.4));
        self.cube(door, g, (0.0, 2.5), BLACK);
        let canopy = Plan::about(at.a0 - 1.2, m.1, (2.6, 4.2));
        self.cube(canopy, g, (2.7, 2.95), CONCRETE_DARK);
        self.footprint(at, height, g);
    }

    /// Arched shell over `at` whose open end faces the apron, with the door
    /// set back behind a frame.
    fn arch(&mut self, at: Plan, rise: f64, wall_h: f64, shell: Skin, door: Door) {
        const SEG: usize = 14;
        let (ma, ml) = at.mid();
        let g = self.ground(ma, ml);
        let half = 0.5 * (at.l1 - at.l0);
        let ring = |scale: f64| -> Vec<(f64, f64)> {
            let mut v = vec![(ml - half * scale, -1.0)];
            v.extend((0..=SEG).map(|s| {
                let t = PI * s as f64 / SEG as f64;
                (
                    ml - half * scale * t.cos(),
                    (wall_h + rise * t.sin()) * scale,
                )
            }));
            v.push((ml + half * scale, -1.0));
            v
        };
        let (outer, inner) = (ring(1.0), ring(0.93));
        let depth = (at.a1 - at.a0) as f32;
        self.mesh.inside = self.p(ma, ml, g);
        let recess = at.a0 + 2.0;
        let mut run = 0.0_f32;
        for k in 0..outer.len() - 1 {
            let ((la, ya), (lb, yb)) = (outer[k], outer[k + 1]);
            let next = run + (lb - la).hypot(yb - ya) as f32;
            let pts = [
                self.p(at.a0, la, g + ya),
                self.p(at.a0, lb, g + yb),
                self.p(at.a1, lb, g + yb),
                self.p(at.a1, la, g + ya),
            ];
            let uv = [(0.0, run), (0.0, next), (depth, next), (depth, run)];
            let uv = uv.map(|(u, v)| Vec2::new(u, v));
            self.mesh.face(pts, uv, shell.0, shell.1);
            run = next;
            // Frame round the opening and its reveal.
            let ((ia, ja), (ib, jb)) = (inner[k], inner[k + 1]);
            let front = |s: &Self, l: f64, y: f64| s.p(at.a0, l, g + y);
            let (p0, p1) = (front(self, la, ya), front(self, lb, yb));
            let (q0, q1) = (front(self, ia, ja), front(self, ib, jb));
            self.mesh.quad(p0, p1, q1, q0, CONCRETE_DARK);
            let (r0, r1) = (self.p(recess, ia, g + ja), self.p(recess, ib, g + jb));
            self.mesh.quad(q0, q1, r1, r0, rgb(70, 70, 68));
            // Closed back end.
            let back = |s: &Self, l: f64, y: f64| s.p(at.a1, l, g + y);
            let b = [
                back(self, la, -1.0),
                back(self, la, ya),
                back(self, lb, yb),
                back(self, lb, -1.0),
            ];
            let uv = [(la, -1.0), (la, ya), (lb, yb), (lb, -1.0)]
                .map(|(l, y)| Vec2::new((l - at.l0) as f32, y as f32));
            self.mesh.face(b, uv, shell.0, shell.1);
            // Door, or the dark inside where its leaves stand open.
            let open = door.open_half_m > 0.0 && (0.5 * (ia + ib) - ml).abs() < door.open_half_m;
            let skin = if open {
                (rgb(30, 31, 33), Finish::Plain)
            } else {
                (door.color, Finish::Door)
            };
            let d = [
                self.p(recess, ia, g - 1.0),
                self.p(recess, ia, g + ja),
                self.p(recess, ib, g + jb),
                self.p(recess, ib, g - 1.0),
            ];
            let uv = [(ia, -1.0), (ia, ja), (ib, jb), (ib, -1.0)]
                .map(|(l, y)| Vec2::new((l - ml) as f32, y as f32));
            self.mesh.face(d, uv, skin.0, skin.1);
        }
        self.footprint(at, (wall_h + rise) * 0.8, g);
    }

    /// Vertical cylinder `y.0..y.1` above `ground` with a low cone on top.
    fn cylinder(&mut self, at: (f64, f64), radius: f64, ground: f64, y: (f64, f64), skin: Skin) {
        const SIDES: usize = 14;
        self.mesh.inside = self.p(at.0, at.1, ground + 0.5 * (y.0 + y.1));
        let top = self.p(at.0, at.1, ground + y.1 + 0.08 * radius);
        let ring = |s: usize| {
            let t = TAU * s as f64 / SIDES as f64;
            (at.0 + radius * t.cos(), at.1 + radius * t.sin())
        };
        for s in 0..SIDES {
            let (a, b) = (ring(s), ring(s + 1));
            self.wall(a, b, ground, y, skin);
            let (ta, tb) = (
                self.p(a.0, a.1, ground + y.1),
                self.p(b.0, b.1, ground + y.1),
            );
            self.mesh.triangle(ta, top, tb, skin.0);
        }
    }

    /// White radar dome on a drum.
    fn radome(&mut self, at: (f64, f64), radius: f64) {
        const AROUND: usize = 14;
        const UP: usize = 6;
        let g = self.ground(at.0, at.1);
        self.cylinder(
            at,
            radius * 0.72,
            g,
            (-1.0, 5.0),
            (CONCRETE, Finish::Panels),
        );
        let centre = g + 5.0 + radius * 0.62;
        self.mesh.inside = self.p(at.0, at.1, centre);
        let point = |s: &Self, i: usize, j: usize| {
            let lat = -0.68 + (0.5 * PI + 0.68) * j as f64 / UP as f64;
            let t = TAU * i as f64 / AROUND as f64;
            let r = radius * lat.cos();
            let y = centre + radius * lat.sin();
            s.p(at.0 + r * t.cos(), at.1 + r * t.sin(), y)
        };
        for j in 0..UP {
            for i in 0..AROUND {
                let q = [(i, j), (i, j + 1), (i + 1, j + 1), (i + 1, j)];
                let q = q.map(|(i, j)| point(self, i, j));
                // Panels alternate a little, like the real triangulated skins.
                let c = if (i + j) % 2 == 0 {
                    WHITE
                } else {
                    rgb(210, 211, 207)
                };
                self.mesh.quad(q[0], q[1], q[2], q[3], c);
            }
        }
        self.footprint(
            Plan::about(at.0, at.1, (1.6 * radius, 1.6 * radius)),
            13.0,
            g,
        );
    }

    /// Slender square mast in alternating colours with a red lamp on top.
    fn mast(&mut self, at: (f64, f64), height: f64, width: f64, bands: [[u8; 4]; 2]) {
        let g = self.ground(at.0, at.1);
        let n = 6;
        for k in 0..n {
            let y = |k: usize| height * k as f64 / f64::from(n as u32);
            let w = width * (1.0 - 0.5 * k as f64 / f64::from(n as u32));
            self.cube(
                Plan::about(at.0, at.1, (w, w)),
                g,
                (y(k), y(k + 1)),
                bands[k % 2],
            );
        }
        let top = self.p(at.0, at.1, g + height + 0.4);
        self.mesh.lamp(top, Vec3::Y, LAMP_RED, Finish::Lamp);
    }

    /// Apron floodlight: a pole with a bank of lights facing the stands.
    fn floodlight(&mut self, across: f64, along: f64) {
        let g = self.ground(across, along);
        self.cube(
            Plan::about(across, along, (0.4, 0.4)),
            g,
            (0.0, 17.0),
            STEEL,
        );
        self.cube(
            Plan::about(across - 0.3, along, (0.6, 4.6)),
            g,
            (16.4, 17.6),
            WHITE,
        );
        self.cube(
            Plan::about(across - 0.65, along, (0.1, 4.2)),
            g,
            (16.6, 17.4),
            GLASS,
        );
    }

    /// Vehicle about a point, nose along `along` (`turned`: along `across`).
    fn vehicle(&mut self, at: (f64, f64), turned: bool, kind: Vehicle, color: [u8; 4]) {
        let g = self.ground(at.0, at.1);
        // Part: from and to along its length, width, bottom, top.
        let mut part = |x0: f64, x1: f64, w: f64, y0: f64, y1: f64, c: [u8; 4]| {
            let p = if turned {
                plan(at.0 + x0, at.0 + x1, at.1 - 0.5 * w, at.1 + 0.5 * w)
            } else {
                plan(at.0 - 0.5 * w, at.0 + 0.5 * w, at.1 + x0, at.1 + x1)
            };
            self.cube(p, g, (y0, y1), c);
        };
        let (len, height) = match kind {
            Vehicle::Car => {
                part(-2.2, 2.2, 1.8, 0.35, 0.95, color);
                part(-1.5, 0.9, 1.55, 0.95, 1.5, GLASS);
                (4.4, 1.3)
            }
            Vehicle::Pickup => {
                part(-2.7, 2.7, 1.9, 0.45, 1.1, color);
                part(-0.3, 1.4, 1.75, 1.1, 1.85, GLASS);
                (5.4, 1.5)
            }
            Vehicle::Tanker => {
                part(-4.8, 4.8, 2.3, 0.6, 1.0, BLACK);
                part(-4.8, 2.0, 2.4, 1.0, 2.9, color);
                part(2.4, 4.8, 2.4, 1.0, 2.8, color);
                part(3.6, 4.85, 2.2, 1.8, 2.6, GLASS);
                (9.6, 2.8)
            }
            Vehicle::FireTruck => {
                part(-4.6, 4.6, 2.6, 0.6, 3.0, color);
                part(3.0, 4.65, 2.5, 1.7, 2.7, GLASS);
                part(-4.2, 2.4, 1.0, 3.0, 3.4, STEEL);
                (9.2, 3.0)
            }
            Vehicle::Tug => {
                part(-1.6, 1.6, 1.8, 0.3, 1.1, color);
                part(-1.0, -0.2, 1.3, 1.1, 1.7, BLACK);
                (3.2, 1.2)
            }
        };
        for x in [-0.32, 0.32] {
            part(x * len - 0.4, x * len + 0.4, 2.0, 0.0, 0.75, BLACK);
        }
        let size = if turned { (len, 2.1) } else { (2.1, len) };
        self.footprint(Plan::about(at.0, at.1, size), height, g);
    }

    /// One seven-segment digit facing a viewer who looks along `s`.
    fn digit(&mut self, d: usize, across: f64, along: f64, y: f64, h: f64, s: f64) {
        // Segments: x and y extents in units of width and height.
        const SEG: [[f64; 4]; 7] = [
            [0.0, 1.0, 0.86, 1.0],
            [0.78, 1.0, 0.5, 1.0],
            [0.78, 1.0, 0.0, 0.5],
            [0.0, 1.0, 0.0, 0.14],
            [0.0, 0.22, 0.0, 0.5],
            [0.0, 0.22, 0.5, 1.0],
            [0.0, 1.0, 0.43, 0.57],
        ];
        const LIT: [u8; 10] = [0x3F, 0x06, 0x5B, 0x4F, 0x66, 0x6D, 0x7D, 0x07, 0x7F, 0x6F];
        let w = 0.6 * h;
        self.mesh.inside = self.p(across, along + s, y);
        for (k, [x0, x1, y0, y1]) in SEG.into_iter().enumerate() {
            if LIT[d % 10] & (1 << k) != 0 {
                let at =
                    |b: &Self, x: f64, v: f64| b.p(across + s * w * (x - 0.5), along, y + h * v);
                let q = [
                    at(self, x0, y0),
                    at(self, x0, y1),
                    at(self, x1, y1),
                    at(self, x1, y0),
                ];
                self.mesh.quad(q[0], q[1], q[2], q[3], WHITE);
            }
        }
    }

    /// Outline of a parked jet, nose towards the taxiway, for its shadow.
    fn jet_silhouette(&mut self, across: f64, along: f64) {
        // (distance ahead of the centre, half width) of the F-16's planform.
        let mut quad = |a: (f64, f64, f64), b: (f64, f64, f64)| {
            let p = |x: f64, y: f64| self.frame.xz(across - x, along + y);
            let (a0, a1) = (p(a.0, a.1), p(a.0, a.2));
            let (b0, b1) = (p(b.0, b.1), p(b.0, b.2));
            self.silhouettes.push([a0, a1, b1]);
            self.silhouettes.push([a0, b1, b0]);
        };
        quad((8.4, -0.05, 0.05), (5.0, -0.6, 0.6));
        quad((5.0, -0.6, 0.6), (1.6, -1.1, 1.1));
        quad((1.6, -1.1, 1.1), (-6.2, -0.9, 0.9));
        for s in [-1.0, 1.0] {
            // Wing with its tip rail, then the tailplane.
            quad((1.6, s * 1.1, s * 1.1), (-1.4, s * 1.05, s * 4.8));
            quad((-1.4, s * 1.05, s * 4.9), (-2.6, s * 1.0, s * 4.9));
            quad((-4.0, s * 0.95, s * 1.0), (-5.4, s * 0.92, s * 2.8));
            quad((-5.4, s * 0.92, s * 2.8), (-6.6, s * 0.9, s * 2.8));
        }
    }
}

/// Kinds of ground vehicle.
#[derive(Debug, Clone, Copy)]
enum Vehicle {
    Car,
    Pickup,
    Tanker,
    FireTruck,
    Tug,
}

/// Door of an arched building.
#[derive(Debug, Clone, Copy)]
struct Door {
    color: [u8; 4],
    /// Half the width left open in the middle; 0 is shut.
    open_half_m: f64,
}

/// Builds the airbase of `af` with the runway furniture.
pub(crate) fn build_airbase(terrain: &Terrain, af: &AirfieldDesc, tier: QualityTier) -> Airbase {
    let mut b = Base {
        mesh: Mesh::new(),
        frame: Frame::new(af),
        terrain,
        center: DVec3::new(af.center_x_m, af.elevation_m, af.center_z_m),
        footprints: Vec::new(),
        silhouettes: Vec::new(),
        close: Vec::new(),
        tier,
    };
    flight_line(&mut b);
    tower(&mut b);
    support_area(&mut b);
    vehicles(&mut b);
    runway_furniture(&mut b, af);
    Airbase {
        mesh: b.mesh.bytes,
        footprints: b.footprints,
        silhouettes: b.silhouettes,
        close: b.close,
    }
}

/// Shelters, hangars, floodlights and parked jets' shadows by the apron.
fn flight_line(b: &mut Base<'_>) {
    let shut = Door {
        color: DOOR,
        open_half_m: 0.0,
    };
    for along in [-290.0, -235.0, 235.0, 290.0] {
        let at = plan(232.0, 266.0, along - 12.0, along + 12.0);
        b.arch(at, 9.0, 0.0, (CONCRETE, Finish::Panels), shut);
        // Blast walls beside the door.
        for s in [-1.0, 1.0] {
            let l = along + s * 14.5;
            let g = b.ground(228.0, l);
            let wall = (CONCRETE, Finish::Panels);
            b.solid(
                plan(222.0, 236.0, l - 0.5, l + 0.5),
                g,
                (-1.0, 3.6),
                wall,
                wall,
            );
        }
    }
    for (along, open) in [(-120.0, 15.0), (120.0, 0.0)] {
        let at = plan(228.0, 278.0, along - 28.0, along + 28.0);
        let door = Door {
            color: DOOR,
            open_half_m: open,
        };
        b.arch(at, 7.0, 7.0, (METAL, Finish::Ribbed), door);
        // Lean-to workshop along the side away from the middle of the base.
        let l = along + 32.0 * f64::signum(along);
        let side = Plan::about(254.0, l, (36.0, 8.0));
        let g = b.ground(254.0, l);
        let wall = (METAL_TAN, Finish::Windows);
        b.solid(side, g, (-1.0, 4.4), wall, (ROOF, Finish::Ribbed));
        b.footprint(side, 4.4, g);
        // Roof ridge vents.
        for a in [238.0, 253.0, 268.0] {
            let vent = Plan::about(a, along, (5.0, 2.4));
            b.solid(
                vent,
                g,
                (13.6, 15.0),
                (STEEL, Finish::Ribbed),
                (STEEL, Finish::Plain),
            );
        }
    }
    for along in [-200.0, -78.0, 78.0, 200.0] {
        b.floodlight(219.0, along);
    }
    for stand in PARKED_STANDS {
        let (across, along) = stand_m(stand);
        b.jet_silhouette(across, along);
        fire_bottle(b, across - 7.5, along + 6.5);
    }
}

/// Wheeled fire bottle beside a stand, handle away from the jet.
fn fire_bottle(b: &mut Base<'_>, across: f64, along: f64) {
    b.close_up((across, along), |b| {
        let g = b.ground(across, along);
        let at = |b: &Base<'_>, a: f64, l: f64, y: f64| b.p(across + a, along + l, g + y);
        // Tank, neck and valve.
        let (foot, top) = (at(b, 0.0, 0.0, 0.16), at(b, 0.0, 0.0, 1.12));
        b.tube(foot, top, 0.17, RED);
        b.tube(top, at(b, 0.0, 0.0, 1.24), 0.07, STEEL);
        // Two wheels on an axle behind the tank.
        for s in [-1.0, 1.0] {
            let (i, o) = (at(b, s * 0.22, 0.12, 0.2), at(b, s * 0.31, 0.12, 0.2));
            b.tube(i, o, 0.2, BLACK);
            let (low, high) = (at(b, s * 0.19, 0.12, 0.2), at(b, s * 0.19, 0.3, 1.3));
            b.tube(low, high, 0.018, STEEL);
        }
        let (l, r) = (at(b, -0.19, 0.3, 1.3), at(b, 0.19, 0.3, 1.3));
        b.tube(l, r, 0.018, STEEL);
        // Hose coiled on its front, and the nozzle.
        for k in 0..3 {
            let y = 0.62 + 0.07 * f64::from(k);
            let (l, r) = (at(b, -0.19, -0.19, y), at(b, 0.19, -0.19, y));
            b.tube(l, r, 0.022, BLACK);
        }
        let (l, r) = (at(b, 0.21, -0.12, 0.5), at(b, 0.21, -0.12, 0.95));
        b.tube(l, r, 0.03, BLACK);
    });
}

/// Control tower: base building, shaft, glazed cab, gallery and aerials.
fn tower(b: &mut Base<'_>) {
    let g = b.ground(250.0, 0.0);
    b.building(plan(240.0, 262.0, -20.0, 4.0), 7.0, (WALL, Finish::Windows));
    let shaft = plan(245.5, 252.5, 7.0, 14.0);
    b.solid(
        shaft,
        g,
        (-1.0, 21.0),
        (CONCRETE, Finish::Panels),
        (ROOF, Finish::Plain),
    );
    b.cube(shaft.grown(1.8), g, (21.0, 21.6), CONCRETE_DARK);
    // Gallery rail.
    let rail = shaft.grown(1.7);
    let c = rail.corners();
    for k in 0..4 {
        let (p, q) = (c[k], c[(k + 1) % 4]);
        b.wall(p, q, g, (22.55, 22.65), (STEEL, Finish::Plain));
    }
    // Eight-sided cab leaning outwards.
    let (ma, ml) = shaft.mid();
    b.mesh.inside = b.p(ma, ml, g + 24.0);
    let ring = |s: usize, r: f64| {
        let t = TAU * (s as f64 + 0.5) / 8.0;
        (ma + r * t.cos(), ml + r * t.sin())
    };
    for s in 0..8 {
        let (l0, l1) = (ring(s, 4.3), ring(s + 1, 4.3));
        let (h0, h1) = (ring(s, 5.1), ring(s + 1, 5.1));
        b.wall(l0, l1, g, (21.6, 22.6), (WALL_PALE, Finish::Plain));
        let pts = [
            b.p(l0.0, l0.1, g + 22.6),
            b.p(h0.0, h0.1, g + 25.6),
            b.p(h1.0, h1.1, g + 25.6),
            b.p(l1.0, l1.1, g + 22.6),
        ];
        let uv = [(0.1, 0.1), (0.1, 2.9), (3.1, 2.9), (3.1, 0.1)].map(|(u, v)| Vec2::new(u, v));
        b.mesh.face(pts, uv, GLASS, Finish::Glass);
    }
    b.cylinder((ma, ml), 5.6, g, (25.6, 26.3), (WALL_PALE, Finish::Plain));
    b.cube(Plan::about(ma, ml, (2.4, 2.4)), g, (26.3, 28.2), METAL);
    for (da, dl, h) in [(-2.6, 0.0, 33.0), (2.2, 2.0, 31.0), (1.4, -2.6, 30.0)] {
        b.cube(
            Plan::about(ma + da, ml + dl, (0.12, 0.12)),
            g,
            (26.4, h),
            STEEL,
        );
    }
    let top = b.p(ma, ml, g + 28.7);
    b.mesh.lamp(top, Vec3::Y, LAMP_RED, Finish::Lamp);
    b.footprint(shaft.grown(0.8), 26.0, g);
}

/// Everything behind the flight line, east of the service road.
fn support_area(b: &mut Base<'_>) {
    // Operations, workshops, stores, headquarters.
    for (at, h, wall) in [
        (
            plan(300.0, 336.0, -60.0, -20.0),
            7.2,
            (WALL, Finish::Windows),
        ),
        (
            plan(300.0, 340.0, 170.0, 200.0),
            8.0,
            (METAL_TAN, Finish::Ribbed),
        ),
        (
            plan(300.0, 322.0, -200.0, -168.0),
            5.0,
            (METAL, Finish::Ribbed),
        ),
        (
            plan(352.0, 380.0, -40.0, 30.0),
            7.2,
            (WALL_PALE, Finish::Windows),
        ),
        (
            plan(296.0, 312.0, 360.0, 400.0),
            4.5,
            (WALL, Finish::Windows),
        ),
    ] {
        b.building(at, h, wall);
    }
    // Fire station: a hall with three red doors to the road.
    let hall = plan(306.0, 332.0, 20.0, 60.0);
    let g = b.ground(319.0, 40.0);
    b.building(hall, 6.5, (WALL_PALE, Finish::Panels));
    for l in [27.0, 34.0, 46.0, 53.0] {
        let d = Plan::about(305.9, l, (0.3, 5.0));
        b.solid(d, g, (0.0, 4.6), (RED, Finish::Door), (RED, Finish::Plain));
    }
    // Two-storey quarters.
    for along in [-150.0, -118.0, 180.0, 212.0] {
        let at = plan(402.0, 430.0, along - 7.0, along + 7.0);
        b.building(at, 7.2, (WALL, Finish::Windows));
    }
    // Fuel farm inside a low wall.
    for (k, along) in [430.0, 462.0, 494.0].into_iter().enumerate() {
        let at = (337.0, along);
        let g = b.ground(at.0, at.1);
        let r = 11.0;
        b.cylinder(at, r, g, (-1.0, 9.0), (WHITE, Finish::Panels));
        b.footprint(Plan::about(at.0, at.1, (1.7 * r, 1.7 * r)), 9.0, g);
        b.cube(
            Plan::about(at.0 - 14.0, at.1, (6.0, 0.4)),
            g,
            (0.3, 0.8),
            YELLOW,
        );
        // Stair up the side of each tank.
        let s = Plan::about(at.0 - r - 0.4, at.1 + k as f64, (0.8, 6.0));
        b.cube(s, g, (4.0, 4.3), STEEL);
    }
    let g = b.ground(337.0, 462.0);
    for wall in [
        plan(316.0, 358.0, 412.0, 412.5),
        plan(316.0, 358.0, 511.5, 512.0),
        plan(316.0, 316.5, 412.0, 512.0),
        plan(357.5, 358.0, 412.0, 512.0),
    ] {
        b.solid(
            wall,
            g,
            (-1.0, 1.4),
            (CONCRETE, Finish::Panels),
            (CONCRETE, Finish::Plain),
        );
    }
    // Earth-covered magazines away from everything else.
    for along in [-330.0, -362.0, -394.0] {
        let at = plan(334.0, 356.0, along - 9.0, along + 9.0);
        let door = Door {
            color: STEEL,
            open_half_m: 0.0,
        };
        b.arch(at, 5.0, 0.0, (EARTH, Finish::Plain), door);
    }
    b.radome((416.0, -40.0), 7.5);
    b.mast((414.0, 40.0), 36.0, 1.4, [RED, WHITE]);
    // Water tower: a tank on four legs.
    let g = b.ground(414.0, 90.0);
    for (da, dl) in [(-3.0, -3.0), (3.0, -3.0), (3.0, 3.0), (-3.0, 3.0)] {
        b.cube(
            Plan::about(414.0 + da, 90.0 + dl, (0.5, 0.5)),
            g,
            (-1.0, 20.0),
            WHITE,
        );
    }
    b.cylinder((414.0, 90.0), 5.5, g, (20.0, 26.0), (WHITE, Finish::Panels));
    b.footprint(Plan::about(414.0, 90.0, (8.0, 8.0)), 26.0, g);
    fence(b);
}

/// Chain-link fence round the landward side, with a gate on the road.
fn fence(b: &mut Base<'_>) {
    let corners: [(f64, f64); 4] = [
        (300.0, -440.0),
        (446.0, -440.0),
        (446.0, 548.0),
        (300.0, 548.0),
    ];
    for w in corners.windows(2) {
        let (p, q) = (w[0], w[1]);
        let len = (q.0 - p.0).hypot(q.1 - p.1);
        let n = (len / 13.0).round() as usize;
        let at = |k: usize| {
            let t = k as f64 / n as f64;
            (p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t)
        };
        for k in 0..n {
            let (s, e) = (at(k), at(k + 1));
            // The gate where the cross road leaves the base.
            if s.0 > 445.0 && (62.0..82.0).contains(&(0.5 * (s.1 + e.1))) {
                continue;
            }
            let (gs, ge) = (b.ground(s.0, s.1), b.ground(e.0, e.1));
            let step = (e.0 - s.0).hypot(e.1 - s.1) as f32;
            let pts = [
                b.p(s.0, s.1, gs),
                b.p(s.0, s.1, gs + 2.6),
                b.p(e.0, e.1, ge + 2.6),
                b.p(e.0, e.1, ge),
            ];
            let uv = [(0.0, 0.0), (0.0, 2.6), (step, 2.6), (step, 0.0)];
            let uv = uv.map(|(u, v)| Vec2::new(u, v));
            b.mesh.face(pts, uv, STEEL, Finish::Fence);
        }
    }
}

/// Vehicles about the apron, the fire station and the car park.
fn vehicles(b: &mut Base<'_>) {
    b.vehicle((206.0, 33.0), false, Vehicle::Tanker, OLIVE);
    b.vehicle((224.0, -170.0), true, Vehicle::Tanker, OLIVE);
    b.vehicle((204.0, -28.0), false, Vehicle::Tug, YELLOW);
    b.vehicle((222.0, -108.0), true, Vehicle::Tug, YELLOW);
    b.vehicle((208.0, -55.0), true, Vehicle::Pickup, WHITE);
    b.vehicle((224.0, 60.0), false, Vehicle::Pickup, OLIVE);
    b.vehicle((299.0, 27.0), true, Vehicle::FireTruck, RED);
    b.vehicle((299.0, 53.0), true, Vehicle::FireTruck, RED);
    b.vehicle((288.0, -230.0), false, Vehicle::Pickup, OLIVE);
    b.vehicle((288.0, 330.0), false, Vehicle::Tanker, OLIVE);
    // The car park's bays are 3 m wide, in two rows (`terrain.frag`).
    let paint = [
        WHITE,
        STEEL,
        RED,
        BLACK,
        rgb(52, 78, 112),
        rgb(170, 160, 140),
    ];
    for k in 0..44_usize {
        // About half the bays, in no visible order.
        let mix = (k * 7 + k * k * 3) % 11;
        if mix < 5 {
            continue;
        }
        let (row, bay) = (k / 22, k % 22);
        let across = if row == 0 { 351.0 } else { 381.0 };
        let along = 84.0 + 3.0 * (bay as f64 + 0.5);
        let kind = if mix == 7 {
            Vehicle::Pickup
        } else {
            Vehicle::Car
        };
        b.vehicle(
            (across, along),
            true,
            kind,
            paint[(k * 5 + mix) % paint.len()],
        );
    }
}

/// Lights, distance signs, glide-slope lamps and windsocks of the runway.
fn runway_furniture(b: &mut Base<'_>, af: &AirfieldDesc) {
    let half_len = 0.5 * af.length_m;
    let half_w = 0.5 * af.width_m;
    // Edge lights every 60 m.
    let n = (af.length_m / 60.0).floor() as i32;
    for k in 0..=n {
        let along = -half_len + af.length_m * f64::from(k) / f64::from(n);
        for s in [-1.0, 1.0] {
            let at = b.p(s * (half_w + 1.5), along, 0.45);
            b.mesh.lamp(at, Vec3::Y, LAMP_WHITE, Finish::Lamp);
        }
        // Blue taxiway lights, not across the connectors or the apron.
        let conn = 0.48 * af.length_m;
        let clear = along.abs() > 20.0 && (along.abs() - conn).abs() > 18.0;
        if clear {
            let sides: &[f64] = if along.abs() > 325.0 {
                &[-13.5, 13.5]
            } else {
                &[-13.5]
            };
            for off in sides {
                let at = b.p(TAXI_OFFSET_M + off, along, 0.4);
                b.mesh.lamp(at, Vec3::Y, LAMP_BLUE, Finish::Lamp);
            }
        }
    }
    // Per end: `s` is the direction of landing over it.
    for s in [1.0, -1.0] {
        let end = -s * half_len;
        let to_pilot = b.dir(0.0, -s);
        for k in 0..16 {
            let across = -half_w + af.width_m * f64::from(k) / 15.0;
            let at = b.p(across, end - s * 1.5, 0.4);
            b.mesh.lamp(at, to_pilot, LAMP_GREEN, Finish::Beam);
            b.mesh.lamp(at, -to_pilot, LAMP_RED, Finish::Beam);
        }
        // Approach lights: a bar of five every 30 m and a long one at 300 m.
        for k in 3..=18 {
            let out = 30.0 * f64::from(k);
            let along = end - s * out;
            let wide = k == 10;
            let lamps = if wide { 10 } else { 2 };
            let g = b.ground(0.0, along);
            for i in -lamps..=lamps {
                let across = f64::from(i) * 1.5;
                let at = b.p(across, along, g + 1.2);
                b.mesh.lamp(at, to_pilot, LAMP_WHITE, Finish::Beam);
            }
            let w = 3.0 * f64::from(lamps);
            let bar = Plan::about(0.0, along, (w + 0.4, 0.12));
            b.cube(bar, g, (0.95, 1.05), ORANGE);
            b.cube(
                Plan::about(0.0, along, (0.12, 0.12)),
                g,
                (-0.5, 0.95),
                ORANGE,
            );
        }
        // Glide-slope lamps left of the runway, 3 degrees, the highest
        // setting nearest the runway.
        for (k, angle_deg) in [3.5, 3.0 + 1.0 / 6.0, 2.0 + 5.0 / 6.0, 2.5]
            .into_iter()
            .enumerate()
        {
            let across = -s * (half_w + 15.0 + 9.0 * k as f64);
            let along = end + s * 322.0;
            b.cube(
                Plan::about(across, along, (1.6, 1.0)),
                0.0,
                (0.25, 0.8),
                ORANGE,
            );
            let mut c = LAMP_WHITE;
            c[3] = (angle_deg * 50.0_f64).round() as u8;
            let at = b.p(across, along - s * 0.55, 0.55);
            b.mesh.lamp(at, to_pilot, c, Finish::Papi);
        }
        // Distance to go in thousands of feet, on the pilot's right.
        let thousands = ((af.length_m / 304.8) as usize).min(9);
        for r in 1..=thousands {
            let along = s * (half_len - 304.8 * r as f64);
            let across = s * (half_w + 16.0);
            let sign = Plan::about(across, along, (1.5, 0.3));
            b.cube(sign, 0.0, (0.45, 2.1), BLACK);
            b.digit(r, across, along - s * 0.18, 0.62, 1.3, s);
            // The other face counts down for the opposite direction.
            if r < thousands {
                b.digit(thousands - r, across, along + s * 0.18, 0.62, 1.3, -s);
            }
        }
        windsock(b, -s * (half_w + 42.0), end + s * 380.0);
    }
}

/// Orange and white sock on a mast, in the light wind down the valley.
fn windsock(b: &mut Base<'_>, across: f64, along: f64) {
    const SIDES: usize = 8;
    let g = b.ground(across, along);
    b.cube(
        Plan::about(across, along, (0.18, 0.18)),
        g,
        (0.0, 6.4),
        WHITE,
    );
    let ring = |k: usize, s: usize| {
        let t = k as f64 / 5.0;
        let a = TAU * s as f64 / SIDES as f64;
        let r = 0.5 - 0.28 * t;
        let (l, y) = (along + 0.2 + 3.3 * t, g + 6.0 - 1.3 * t * t);
        (across + r * a.cos(), l, y + r * a.sin())
    };
    b.mesh.inside = b.p(across, along + 1.8, g + 5.6);
    for k in 0..5 {
        let color = if k % 2 == 0 { ORANGE } else { WHITE };
        for s in 0..SIDES {
            let q = [
                ring(k, s),
                ring(k, s + 1),
                ring(k + 1, s + 1),
                ring(k + 1, s),
            ];
            let q = q.map(|(a, l, y)| b.p(a, l, y));
            b.mesh.quad(q[0], q[1], q[2], q[3], color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenery::close;

    fn sierra() -> Terrain {
        Terrain::load(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../data/terrain/sierra"
        )))
        .expect("sierra terrain")
    }

    #[test]
    fn airbase_fits_the_potato_budget_and_leaves_the_pavement_clear() {
        let t = sierra();
        let af = t.desc.airfields.first().expect("airfield");
        let base = build_airbase(&t, af, QualityTier::Potato);
        let tris = base.mesh.len() / 28 / 3;
        assert!((3_000..12_000).contains(&tris), "{tris} triangles");
        let frame = Frame::new(af);
        for f in &base.footprints {
            let tall = f.height_m > 3.2;
            for c in f.corners {
                let across = c.dot(frame.right);
                // Nothing on the runway or taxiway, no building on the apron.
                assert!(across > if tall { 215.0 } else { 195.0 }, "{across:.0} m");
            }
        }
    }

    #[test]
    fn close_detail_fits_its_budget_near_any_stand() {
        let t = sierra();
        let af = t.desc.airfields.first().expect("airfield");
        for (tier, most) in [
            (QualityTier::Potato, 5_000),
            (QualityTier::Medium, 60_000),
            (QualityTier::High, 200_000),
        ] {
            let base = build_airbase(&t, af, tier);
            for stand in -3..=3 {
                let (across, along) = stand_m(stand);
                let xz = Frame::new(af).xz(across, along);
                let eye = Vec3::new(xz.x as f32, 2.0, xz.y as f32);
                let near = |p: &&ClosePart| p.at_m.distance(eye) < close::range_m(tier);
                let bytes: usize = base.close.iter().filter(near).map(|p| p.bytes.len()).sum();
                let tris = bytes / 28 / 3;
                assert!(tris > 0 && tris <= most, "{tier:?}, stand {stand}: {tris}");
            }
        }
    }

    #[test]
    fn nothing_solid_stands_on_the_runway() {
        let t = sierra();
        let af = t.desc.airfields.first().expect("airfield");
        let base = build_airbase(&t, af, QualityTier::Potato);
        let frame = Frame::new(af);
        for v in base.mesh.chunks(28) {
            let f = |k: usize| f32::from_ne_bytes([v[k], v[k + 1], v[k + 2], v[k + 3]]);
            let p = DVec2::new(f64::from(f(0)), f64::from(f(8)));
            let (across, along) = (p.dot(frame.right).abs(), p.dot(frame.along).abs());
            let on_runway = across < 0.5 * af.width_m && along < 0.5 * af.length_m;
            assert!(!on_runway, "something at {across:.1}, {along:.1}");
        }
    }

    #[test]
    fn taxi_routes_keep_clear_of_everything_on_the_base() {
        use sortie_sim::airfield::{self, RunwayEnd, WIDEST_JET_M};
        use sortie_sim::gear::Pavement;
        let t = sierra();
        for af in &t.desc.airfields {
            let field = Pavement {
                centre_m: [af.center_x_m, af.center_z_m],
                heading_rad: af.heading_deg.to_radians(),
                half_length_m: 0.5 * af.length_m,
                half_width_m: 0.5 * af.width_m,
            };
            // What is lower than this passes under a wing, as edge lamps do.
            const LOW_M: f32 = 0.6;
            let base = build_airbase(&t, af, QualityTier::High);
            let f = |v: &[u8], k: usize| f32::from_ne_bytes([v[k], v[k + 1], v[k + 2], v[k + 3]]);
            let solid: Vec<DVec2> = (base.mesh.chunks(28))
                .filter(|v| f(v, 4) > LOW_M)
                .map(|v| DVec2::new(f64::from(f(v, 0)), f64::from(f(v, 8))))
                .chain(parked_jets(af).iter().map(|j| {
                    DVec2::new(j.ground_m.x - af.center_x_m, j.ground_m.z - af.center_z_m)
                }))
                .collect();
            let spot = airfield::parking_spot(&field, WIDEST_JET_M).expect("spot");
            for end in [RunwayEnd::Near, RunwayEnd::Far] {
                let route = airfield::taxi_route(&field, &spot, end);
                for p in &route.points {
                    let [x, z] = p.ground_m;
                    let at = DVec2::new(x - af.center_x_m, z - af.center_z_m);
                    let near = solid
                        .iter()
                        .map(|s| s.distance(at))
                        .fold(f64::MAX, f64::min);
                    // The jet's nose and tail reach farther than its wings.
                    assert!(near > 10.0, "{near:.1} m at {:.0} m, {end:?}", p.distance_m);
                }
            }
        }
    }

    #[test]
    fn parked_jets_stand_on_the_apron_clear_of_each_other() {
        let t = sierra();
        let af = t.desc.airfields.first().expect("airfield");
        let frame = Frame::new(af);
        let jets = parked_jets(af);
        for (i, j) in jets.iter().enumerate() {
            let d = DVec2::new(j.ground_m.x - af.center_x_m, j.ground_m.z - af.center_z_m);
            let across = d.dot(frame.right);
            // The F-16 is 15 m long and 10 m wide with its missiles.
            assert!((145.0..207.0).contains(&across), "{across}");
            // Nose towards the runway.
            let nose = DVec2::new(j.heading_rad.sin(), -j.heading_rad.cos());
            assert!(nose.dot(frame.right) < -0.99);
            for k in &jets[i + 1..] {
                assert!(j.ground_m.distance(k.ground_m) > 15.0);
            }
        }
    }
}
