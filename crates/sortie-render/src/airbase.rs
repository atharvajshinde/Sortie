//! The airbase beside the first airfield's apron, and the runway's lights,
//! signs and windsock.
//!
//! Everything is laid out in runway space (metres): `across` to the right of
//! the runway heading, `along` it, from the runway's midpoint. Shared positions
//! are in `sortie_core::airfield`. The pavement, roads and markings underneath
//! are painted by `terrain.frag`, so other positions must agree with it.

mod buildings;
mod civil;
mod defence;
mod gear;
mod kit;
mod signs;
mod vehicles;

use std::f64::consts::{PI, TAU};

use glam::{DVec2, DVec3, Vec2, Vec3};
use sortie_terrain::Terrain;
use sortie_terrain::desc::AirfieldDesc;

use sortie_core::airfield::{APRON_HALF_LEN_M, Layout, PARKED_STANDS, stand_m};

use crate::atmosphere::QualityTier;
use crate::scenery::close::ClosePart;
use crate::scenery::{Finish, Mesh, STAND_IN};
use buildings::{Hall, dress, window_shift};
use vehicles::{GREY, TAN, Vehicle};

/// A building footprint in runway space and its height, for its shadow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Footprint {
    /// Corners in world x/z metres relative to the airfield centre.
    pub corners: [DVec2; 4],
    /// Effective shadow-casting height in metres.
    pub height_m: f64,
    /// Ground height relative to the airfield elevation.
    pub ground_m: f64,
    /// Share of the sun it keeps off the ground: 1 for a building, less for
    /// ladders and boards on legs.
    pub shade: f32,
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
    /// Where the places of the standard base lie.
    pub(crate) layout: Layout,
}

impl Frame {
    pub(crate) fn new(af: &AirfieldDesc) -> Self {
        let h = af.heading_deg.to_radians();
        Self {
            right: DVec2::new(h.cos(), h.sin()),
            along: DVec2::new(h.sin(), -h.cos()),
            layout: af.layout,
        }
    }

    /// World x/z offset of a place on the standard base.
    fn xz(&self, across: f64, along: f64) -> DVec2 {
        let (across, along) = self.layout.placed((across, along));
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
    /// Blended marks on the ground and clear panes, only in close detail.
    marks: Mesh,
    panes: Mesh,
    frame: Frame,
    terrain: &'a Terrain,
    center: DVec3,
    footprints: Vec<Footprint>,
    silhouettes: Vec<[DVec2; 3]>,
    close: Vec<ClosePart>,
    tier: QualityTier,
}

impl Base<'_> {
    /// Builds something that stands on the ground about `(across, along)` and
    /// is only drawn close up. Its triangles do not count against the base
    /// seen from the air.
    fn close_up(&mut self, at: (f64, f64), build: impl FnOnce(&mut Self)) {
        self.close_part(at, true, build);
    }

    /// The same for a part of a building.
    fn close_on(&mut self, at: (f64, f64), build: impl FnOnce(&mut Self)) {
        self.close_part(at, false, build);
    }

    fn close_part(&mut self, at: (f64, f64), stands: bool, build: impl FnOnce(&mut Self)) {
        let far = std::mem::replace(&mut self.mesh, Mesh::new());
        build(self);
        let near = std::mem::replace(&mut self.mesh, far);
        self.close.push(ClosePart {
            at_m: self.p(at.0, at.1, self.ground(at.0, at.1)),
            bytes: near.bytes,
            marks: std::mem::take(&mut self.marks.bytes),
            panes: std::mem::take(&mut self.panes.bytes),
            stands,
        });
    }

    /// Builds a simple shape that makes way for close detail.
    fn stand_in(&mut self, build: impl FnOnce(&mut Self)) {
        self.mesh.flag = STAND_IN;
        build(self);
        self.mesh.flag = 0;
    }

    /// Close detail on the ground that a jet could hit: half its length and
    /// width.
    fn standing(
        &mut self,
        at: (f64, f64),
        turn_deg: f64,
        height_m: f64,
        half: (f64, f64),
        build: impl FnOnce(&mut kit::Kit<'_, '_>),
    ) {
        self.close_up(at, |b| build(&mut b.kit(at, turn_deg)));
        self.turned_footprint(at, turn_deg, half, height_m);
    }

    /// Local ground height (relative to the airfield) under a runway point.
    fn ground(&self, across: f64, along: f64) -> f64 {
        let p = self.frame.xz(across, along);
        let (x, z) = (self.center.x + p.x, self.center.z + p.y);
        if self.terrain.contains(x, z) {
            // As drawn near the camera, so that nothing floats or sinks.
            let cell_m =
                crate::near_ground::drawn_cell_m(self.tier, self.terrain.heightfield.spacing_m());
            self.terrain.drawn_height_at(x, z, cell_m) - self.center.y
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
        let d = self.frame.right * across + self.frame.along * along;
        Vec3::new(d.x as f32, 0.0, d.y as f32).normalize_or_zero()
    }

    fn footprint(&mut self, at: Plan, height_m: f64, ground_m: f64) {
        let corners = at.corners().map(|(a, l)| self.frame.xz(a, l));
        self.footprints.push(Footprint {
            corners,
            height_m,
            ground_m,
            shade: 1.0,
        });
    }

    /// Says that sunlight passes the last footprint, all but `shade` of it.
    fn airy(&mut self, shade: f32) {
        if let Some(f) = self.footprints.last_mut() {
            f.shade = shade;
        }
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
        // Whole windows only.
        let from = if skin.1 == Finish::Windows {
            -window_shift(f64::from(len)) as f32
        } else {
            0.0
        };
        let to = from + len;
        let uv = [(from, v0), (from, v1), (to, v1), (to, v0)].map(|(u, v)| Vec2::new(u, v));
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
    fn building(&mut self, at: Plan, height: f64, wall: Skin, sign: &str) {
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
        dress(self, at, height, wall.1 == Finish::Windows, Some(sign));
    }

    /// Arched shell over `at` whose open end faces the apron, with the door
    /// set back behind a frame.
    fn arch(&mut self, at: Plan, rise: f64, wall_h: f64, shell: Skin, door: Door) {
        // Twice as fine where the shell is seen from close by.
        let seg = if self.rich() { 28 } else { 14 };
        let (ma, ml) = at.mid();
        let g = self.ground(ma, ml);
        let half = 0.5 * (at.l1 - at.l0);
        let ring = |scale: f64| -> Vec<(f64, f64)> {
            let mut v = vec![(ml - half * scale, -1.0)];
            v.extend((0..=seg).map(|s| {
                let t = PI * s as f64 / seg as f64;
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
            // The room behind an open door takes the place of the dark.
            self.mesh.flag = if open { STAND_IN } else { 0 };
            self.mesh.face(d, uv, skin.0, skin.1);
            self.mesh.flag = 0;
        }
        self.footprint(at, (wall_h + rise) * 0.8, g);
    }

    /// Vertical cylinder `y.0..y.1` above `ground` with a low cone on top.
    fn cylinder(&mut self, at: (f64, f64), radius: f64, ground: f64, y: (f64, f64), skin: Skin) {
        let sides = match self.tier {
            QualityTier::Potato => 14,
            QualityTier::Medium => 28,
            QualityTier::High => 48,
        };
        self.mesh.inside = self.p(at.0, at.1, ground + 0.5 * (y.0 + y.1));
        let top = self.p(at.0, at.1, ground + y.1 + 0.08 * radius);
        let ring = |s: usize| {
            let t = TAU * s as f64 / sides as f64;
            (at.0 + radius * t.cos(), at.1 + radius * t.sin())
        };
        for s in 0..sides {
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
        let pole = Plan::about(across, along, (0.4, 0.4));
        self.cube(pole, g, (0.0, 17.0), STEEL);
        signs::flood_head(self, across, along);
        self.footprint(pole.grown(0.4), 17.0, g);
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
        marks: Mesh::new(),
        panes: Mesh::new(),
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
    gear::flight_line(&mut b);
    defence::build(&mut b);
    defence::plant(&mut b);
    // These stand in runway space, whatever the layout does with the base.
    b.frame.layout = Layout::Standard;
    runway_furniture(&mut b, af);
    if af.layout == Layout::Srinagar {
        civil::build(&mut b);
    }
    b.frame.layout = af.layout;
    signs::stand_numbers(&mut b);
    Airbase {
        mesh: b.mesh.bytes,
        footprints: b.footprints,
        silhouettes: b.silhouettes,
        close: b.close,
    }
}

/// Row of the flood lights; `base_lights.frag` has it too.
const FLOOD_ACROSS_M: f64 = 219.0;
/// The shelter whose door stands open.
const OPEN_SHELTER_ALONG_M: f64 = -235.0;

/// Shelters, hangars, floodlights and parked jets' shadows by the apron.
fn flight_line(b: &mut Base<'_>) {
    let shut = Door {
        color: DOOR,
        open_half_m: 0.0,
    };
    for along in [-290.0, -235.0, 235.0, 290.0] {
        let at = plan(232.0, 266.0, along - 12.0, along + 12.0);
        // One shelter stands open.
        let door = if along == OPEN_SHELTER_ALONG_M {
            Door {
                open_half_m: 8.0,
                ..shut
            }
        } else {
            shut
        };
        b.arch(at, 9.0, 0.0, (CONCRETE, Finish::Panels), door);
        if door.open_half_m > 0.0 {
            let hall = Hall {
                at,
                rise: 9.0,
                wall_h: 0.0,
                open_half_m: door.open_half_m,
            };
            buildings::shelter_inside(b, hall);
        }
        // Blast walls beside the door.
        for s in [-1.0, 1.0] {
            let l = along + s * 14.5;
            let g = b.ground(228.0, l);
            let wall = (CONCRETE, Finish::Panels);
            let side = plan(222.0, 236.0, l - 0.5, l + 0.5);
            b.solid(side, g, (-1.0, 3.6), wall, wall);
            b.footprint(side, 3.6, g);
        }
    }
    for (along, open) in [(-120.0, 15.0), (120.0, 0.0)] {
        let at = plan(228.0, 278.0, along - 28.0, along + 28.0);
        let door = Door {
            color: DOOR,
            open_half_m: open,
        };
        b.arch(at, 7.0, 7.0, (METAL, Finish::Ribbed), door);
        if open > 0.0 {
            let hall = Hall {
                at,
                rise: 7.0,
                wall_h: 7.0,
                open_half_m: open,
            };
            buildings::hangar_inside(b, hall);
        }
        // Lean-to workshop along the side away from the middle of the base.
        let l = along + 32.0 * f64::signum(along);
        let side = Plan::about(254.0, l, (36.0, 8.0));
        let g = b.ground(254.0, l);
        let wall = (METAL_TAN, Finish::Windows);
        b.solid(side, g, (-1.0, 4.4), wall, (ROOF, Finish::Ribbed));
        b.footprint(side, 4.4, g);
        dress(b, side, 4.4, true, None);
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
        b.floodlight(FLOOD_ACROSS_M, along);
    }
    for stand in PARKED_STANDS {
        let (across, along) = stand_m(stand);
        b.jet_silhouette(across, along);
    }
}

/// Control tower: base building, shaft, glazed cab, gallery and aerials.
fn tower(b: &mut Base<'_>) {
    let g = b.ground(250.0, 0.0);
    b.building(
        plan(240.0, 262.0, -20.0, 4.0),
        7.0,
        (WALL, Finish::Windows),
        "AIR OPS",
    );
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
        // Clear panes and a room behind them take their place close by.
        b.mesh.flag = if b.rich() { STAND_IN } else { 0 };
        b.mesh.face(pts, uv, GLASS, Finish::Glass);
        b.mesh.flag = 0;
    }
    if b.rich() {
        buildings::tower_cab(b, (ma, ml), g, &ring);
    }
    buildings::tower_shaft(b, shaft, g);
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
    let windows = |c| (c, Finish::Windows);
    let ribbed = |c| (c, Finish::Ribbed);
    for (at, h, wall, sign) in [
        (
            plan(300.0, 336.0, -60.0, -20.0),
            7.2,
            windows(WALL),
            "SQUADRON OPS",
        ),
        (
            plan(300.0, 340.0, 170.0, 200.0),
            8.0,
            ribbed(METAL_TAN),
            "ENGINE SHOP",
        ),
        (
            plan(300.0, 322.0, -200.0, -168.0),
            5.0,
            ribbed(METAL),
            "STORES",
        ),
        (
            plan(352.0, 380.0, -40.0, 30.0),
            7.2,
            windows(WALL_PALE),
            "BASE HQ",
        ),
        (
            plan(296.0, 312.0, 360.0, 400.0),
            4.5,
            windows(WALL),
            "FUELS",
        ),
    ] {
        b.building(at, h, wall, sign);
    }
    // Fire station: a hall with four grey doors to the road.
    let hall = plan(306.0, 332.0, 20.0, 60.0);
    let g = b.ground(319.0, 40.0);
    b.building(hall, 6.5, (WALL_PALE, Finish::Panels), "FIRE STATION");
    for l in [27.0, 34.0, 46.0, 53.0] {
        let d = Plan::about(305.9, l, (0.3, 5.0));
        b.solid(
            d,
            g,
            (0.0, 4.6),
            (GREY, Finish::Door),
            (GREY, Finish::Plain),
        );
    }
    // Two-storey quarters.
    for along in [-150.0, -118.0, 180.0, 212.0] {
        let at = plan(402.0, 430.0, along - 7.0, along + 7.0);
        b.building(at, 7.2, (WALL, Finish::Windows), "QUARTERS");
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
}

/// Vehicles at work about the apron and the roads.
fn vehicles(b: &mut Base<'_>) {
    b.vehicle((206.0, 33.0), 0.0, Vehicle::Tanker, OLIVE, "302");
    b.vehicle((224.0, -170.0), 90.0, Vehicle::Tanker, TAN, "305");
    b.vehicle((204.0, -29.0), 0.0, Vehicle::Tug, OLIVE, "411");
    if b.rich() {
        b.vehicle((222.0, -100.0), 90.0, Vehicle::Tug, GREY, "414");
    }
    b.vehicle((204.0, -4.0), -25.0, Vehicle::Loader, OLIVE, "520");
    b.vehicle((209.5, -52.0), 180.0, Vehicle::Utility, TAN, "107");
    b.vehicle((224.5, 20.0), 0.0, Vehicle::Utility, OLIVE, "112");
    b.vehicle((299.0, 27.0), -90.0, Vehicle::Fire, TAN, "601");
    b.vehicle((299.0, 53.0), -90.0, Vehicle::Fire, TAN, "602");
    b.vehicle((286.0, -230.0), 180.0, Vehicle::Cargo, OLIVE, "215");
    b.vehicle((290.0, 330.0), 0.0, Vehicle::Tanker, OLIVE, "308");
}

/// Lights, distance signs, glide-slope lamps and windsocks of the runway.
fn runway_furniture(b: &mut Base<'_>, af: &AirfieldDesc) {
    let half_len = 0.5 * af.length_m;
    let half_w = 0.5 * af.width_m;
    let links = af.layout.links(af.length_m * 0.5);
    let at_link =
        |along: f64, room: f64| (links.iter()).any(|k| (along - k.along_m).abs() < k.half_m + room);
    let taxi = af.layout.taxi_m();
    let base_l = af.layout.base_m().1;
    // Edge lights every 60 m.
    let n = (af.length_m / 60.0).floor() as i32;
    for k in 0..=n {
        let along = -half_len + af.length_m * f64::from(k) / f64::from(n);
        for s in [-1.0, 1.0] {
            // Sunk into the pavement where a link joins the runway.
            let sunk = s > 0.0 && at_link(along, 6.0);
            let at = b.p(s * (half_w + 1.5), along, if sunk { 0.03 } else { 0.45 });
            b.mesh.lamp(at, Vec3::Y, LAMP_WHITE, Finish::Lamp);
            if !sunk {
                signs::edge_lamp(b, s * (half_w + 1.5), along, false);
            }
        }
        // Blue taxiway lights, not across the connectors or the apron.
        let clear = !at_link(along, 4.0);
        if clear {
            let sides: &[f64] = if (along - base_l).abs() > APRON_HALF_LEN_M + 5.0 {
                &[-13.5, 13.5]
            } else {
                &[-13.5]
            };
            for off in sides {
                let at = b.p(taxi + off, along, 0.4);
                b.mesh.lamp(at, Vec3::Y, LAMP_BLUE, Finish::Lamp);
                signs::edge_lamp(b, taxi + off, along, true);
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
    // Named like the painted numbers.
    let [a, c] = af.numbers();
    let runway = format!("{}-{}", a.min(c), a.max(c));
    signs::taxi_signs(b, af, &runway);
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
    use sortie_core::airfield::TAXI_OFFSET_M;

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
            for c in f.corners {
                let (across, along) = (c.dot(frame.right), c.dot(frame.along));
                // Nothing on the runway or taxiway, no building on the apron.
                let paved = af
                    .layout
                    .paved(across, along, 0.5 * af.length_m, 0.5 * af.width_m);
                assert!(!paved || across > 170.0, "{across:.0}, {along:.0} m");
                assert!(
                    f.height_m < 3.2 || across > 215.0,
                    "{across:.0}, {along:.0} m"
                );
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
                let size = |p: &ClosePart| p.bytes.len() + p.marks.len() + p.panes.len();
                let near = |p: &&ClosePart| p.at_m.distance(eye) < close::range_m(tier);
                let bytes: usize = base.close.iter().filter(near).map(size).sum();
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
                layout: af.layout,
            };
            // What is lower than this passes under a wing, as edge lamps do,
            // but not under a wheel.
            const LOW_M: f32 = 0.6;
            const FLAT_M: f32 = 0.05;
            let local = |x: f64, z: f64| DVec2::new(x - af.center_x_m, z - af.center_z_m);
            for tier in [QualityTier::Potato, QualityTier::High] {
                let base = build_airbase(&t, af, tier);
                let mut places: Vec<Vec3> = (base.close.iter().flat_map(|p| places(&p.bytes)))
                    .chain(places(&base.mesh))
                    .collect();
                // One of those that share 10 cm of ground is enough, the highest.
                let cell = |p: &Vec3| ((p.x * 10.0) as i32, (p.z * 10.0) as i32);
                places.sort_by(|a, b| cell(a).cmp(&cell(b)).then(b.y.total_cmp(&a.y)));
                places.dedup_by_key(|p| cell(p));
                let flat = |p: &Vec3| DVec2::new(f64::from(p.x), f64::from(p.z));
                let above = |y: f32| places.iter().filter(move |p| p.y > y).map(flat);
                let jets = parked_jets(af);
                let solid: Vec<DVec2> = above(LOW_M)
                    .chain(jets.iter().map(|j| local(j.ground_m.x, j.ground_m.z)))
                    .chain(base.footprints.iter().flat_map(|f| f.corners))
                    .collect();
                let lying: Vec<DVec2> = above(FLAT_M).collect();
                let least = |of: &[DVec2], at: DVec2| {
                    of.iter().map(|s| s.distance(at)).fold(f64::MAX, f64::min)
                };
                for span_m in [WIDEST_JET_M, 9.96] {
                    let spot = airfield::parking_spot(&field, span_m).expect("spot");
                    for end in [RunwayEnd::Near, RunwayEnd::Far] {
                        let route = airfield::taxi_route(&field, &spot, end);
                        for p in &route.points {
                            let at = local(p.ground_m[0], p.ground_m[1]);
                            let near = least(&solid, at);
                            // The jet's nose and tail reach farther than its wings.
                            assert!(near > 10.0, "{near:.1} m at {:.0} m, {end:?}", p.distance_m);
                            let near = least(&lying, at);
                            assert!(near > 4.0, "{near:.1} m at {:.0} m, {end:?}", p.distance_m);
                        }
                    }
                }
                // Both free stands, from the taxiway to behind the tail.
                let frame = Frame::new(af);
                for stand in [-1, 2] {
                    let (across, along) = stand_m(stand);
                    let half = 0.5 * WIDEST_JET_M + 3.0;
                    for s in &lying {
                        let (a, l) = (s.dot(frame.right), s.dot(frame.along));
                        let on =
                            (TAXI_OFFSET_M..across + 12.0).contains(&a) && (l - along).abs() < half;
                        assert!(!on, "something on stand {stand}: {a:.1}, {l:.1}");
                    }
                }
            }
        }
    }

    /// Where the corners of a mesh are.
    fn places(bytes: &[u8]) -> impl Iterator<Item = Vec3> + '_ {
        bytes.chunks(28).map(|v| {
            let f = |k: usize| f32::from_ne_bytes([v[k], v[k + 1], v[k + 2], v[k + 3]]);
            Vec3::new(f(0), f(4), f(8))
        })
    }

    #[test]
    fn close_detail_rests_on_the_ground() {
        let t = sierra();
        let af = t.desc.airfields.first().expect("airfield");
        let mut faults = Vec::new();
        for tier in [QualityTier::Potato, QualityTier::Medium, QualityTier::High] {
            let base = build_airbase(&t, af, tier);
            for part in &base.close {
                // Triangles that touch, by the boxes round them, hold each
                // other up. The search starts from what stands on the ground.
                const ROOM: Vec3 = Vec3::splat(0.03);
                let of = |bytes: &[u8]| -> Vec<(Vec3, Vec3)> {
                    let p: Vec<Vec3> = places(bytes).collect();
                    let round = |t: &[Vec3]| (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
                    p.chunks(3).map(round).collect()
                };
                let boxes = of(&part.bytes);
                let ground = part.at_m.y;
                let place = {
                    let frame = Frame::new(af);
                    let p = DVec2::new(f64::from(part.at_m.x), f64::from(part.at_m.z));
                    (p.dot(frame.right).round(), p.dot(frame.along).round())
                };
                for m in of(&part.marks) {
                    let off = (m.0.y - ground).abs();
                    assert!(
                        off < 0.05 || !part.stands,
                        "{tier:?} {place:?}: mark {off:.2} m off"
                    );
                }
                if !part.stands || boxes.is_empty() {
                    continue;
                }
                let lowest = boxes
                    .iter()
                    .map(|b| b.0.y - ground)
                    .fold(f32::MAX, f32::min);
                assert!(
                    lowest.abs() < 0.05,
                    "{tier:?} {place:?}: lowest at {lowest:.2} m"
                );
                let mut held: Vec<bool> = boxes.iter().map(|b| b.0.y - ground < 0.05).collect();
                let mut open: Vec<usize> = (0..boxes.len()).filter(|i| held[*i]).collect();
                while let Some(i) = open.pop() {
                    let (lo, hi) = (boxes[i].0 - ROOM, boxes[i].1 + ROOM);
                    for (j, b) in boxes.iter().enumerate() {
                        if !held[j] && b.0.cmple(hi).all() && b.1.cmpge(lo).all() {
                            held[j] = true;
                            open.push(j);
                        }
                    }
                }
                if let Some(i) = held.iter().position(|h| !h) {
                    let at = (boxes[i].0 + boxes[i].1) * 0.5 - part.at_m;
                    faults.push(format!("{tier:?} {place:?}: floating at {at:.2}"));
                }
            }
        }
        assert!(faults.is_empty(), "{faults:#?}");
    }

    #[test]
    fn shaders_light_the_ground_where_the_lamps_stand() {
        let text = include_str!("../../../data/shaders/base_lights.frag");
        for along in [-200.0, -78.0, 78.0, 200.0_f64] {
            assert!(text.contains(&format!("{:.1}", along.abs())), "{along}");
        }
        let across = format!("FLOOD_ACROSS_M = {FLOOD_ACROSS_M:.1};");
        assert!(text.contains(&across));
        assert!(text.contains(&format!("{OPEN_SHELTER_ALONG_M:.1}")));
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
