//! Ground vehicles. Sizes are typical of their kind and estimated from public
//! photographs; none is a copy of one maker's product.

use super::kit::{Along, Kit};
use super::{BLACK, Base, GLASS, LAMP_RED, STEEL, WHITE, YELLOW, rgb};
use crate::scenery::Finish;

/// Kinds of ground vehicle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Vehicle {
    /// Refuelling truck, three axles.
    Tanker,
    /// Low tractor that tows jets.
    Tug,
    /// Lift truck that carries a bomb to the wing.
    Loader,
    /// Light four-wheeled car.
    Utility,
    /// Lorry with a canvas top.
    Cargo,
    /// Airfield fire engine.
    Fire,
}

impl Vehicle {
    /// Half length, half width and height.
    const fn size(self) -> (f64, f64, f64) {
        match self {
            Self::Tanker => (4.9, 1.25, 2.9),
            Self::Tug => (1.9, 1.0, 1.9),
            Self::Loader => (2.2, 0.95, 1.3),
            Self::Utility => (2.35, 1.08, 1.85),
            Self::Cargo => (3.6, 1.2, 2.9),
            Self::Fire => (4.4, 1.3, 3.2),
        }
    }
}

pub(super) const TAN: [u8; 4] = rgb(172, 154, 116);
pub(super) const GREY: [u8; 4] = rgb(118, 122, 122);
const CANVAS: [u8; 4] = rgb(100, 100, 74);
const DARK: [u8; 4] = rgb(44, 45, 44);
const HOSE: [u8; 4] = rgb(30, 30, 31);
const LENS: [u8; 4] = rgb(226, 224, 208);
const RED_LENS: [u8; 4] = rgb(140, 26, 20);
const AMBER: [u8; 4] = rgb(208, 120, 24);

fn darker(c: [u8; 4], part: f32) -> [u8; 4] {
    [0, 1, 2, 3].map(|k| {
        if k == 3 {
            c[3]
        } else {
            (f32::from(c[k]) * part) as u8
        }
    })
}

impl Base<'_> {
    /// Vehicle at a point that faces `turn_deg` clockwise from the runway's
    /// direction, with its simple far shape and its number.
    pub(super) fn vehicle(
        &mut self,
        at: (f64, f64),
        turn_deg: f64,
        kind: Vehicle,
        color: [u8; 4],
        number: &str,
    ) {
        self.stand_in(|b| far(&mut b.kit(at, turn_deg), kind, color));
        self.close_up(at, |b| {
            let mut k = b.kit(at, turn_deg);
            match kind {
                Vehicle::Tanker => tanker(&mut k, color, number),
                Vehicle::Tug => tug(&mut k, color, number),
                Vehicle::Loader => loader(&mut k, color, number),
                Vehicle::Utility => utility(&mut k, color, number),
                Vehicle::Cargo => cargo(&mut k, color, number),
                Vehicle::Fire => fire(&mut k, color, number),
            }
            let (l, w, _) = kind.size();
            k.soft(0.0, 0.0, (l as f32 - 0.15, w as f32 - 0.1), 150);
        });
        let (l, w, h) = kind.size();
        self.turned_footprint(at, turn_deg, (l, w), 0.85 * h);
    }
}

/// The few boxes seen from afar.
fn far(k: &mut Kit<'_, '_>, kind: Vehicle, color: [u8; 4]) {
    match kind {
        Vehicle::Tanker => {
            k.block((-4.8, 4.7), (0.45, 1.0), (-1.0, 1.0), BLACK);
            k.block((-4.7, 1.3), (1.0, 2.75), (-1.2, 1.2), color);
            k.block((1.7, 3.4), (0.8, 2.6), (-1.15, 1.15), color);
            k.block((3.4, 4.8), (0.7, 1.7), (-1.0, 1.0), color);
        }
        Vehicle::Fire => {
            k.block((-4.3, 4.3), (0.5, 1.0), (-1.1, 1.1), BLACK);
            k.block((-4.3, 4.3), (1.0, 2.9), (-1.25, 1.25), color);
            k.block((3.0, 4.32), (1.8, 2.6), (-1.27, 1.27), GLASS);
        }
        Vehicle::Cargo => {
            k.block((-3.5, 3.4), (0.45, 1.0), (-0.95, 0.95), BLACK);
            k.block((-3.5, 0.6), (1.0, 2.8), (-1.15, 1.15), CANVAS);
            k.block((0.8, 3.5), (0.8, 1.7), (-0.95, 0.95), color);
            k.block((0.8, 2.1), (1.7, 2.5), (-0.95, 0.95), GLASS);
        }
        Vehicle::Utility => {
            k.block((-2.3, 2.3), (0.45, 1.15), (-1.05, 1.05), color);
            k.block((-2.2, 0.6), (1.15, 1.8), (-0.95, 0.95), color);
        }
        Vehicle::Tug => k.block((-1.8, 1.8), (0.3, 1.05), (-0.95, 0.95), color),
        Vehicle::Loader => k.block((-1.8, 1.9), (0.25, 0.8), (-0.8, 0.8), color),
    }
}

/// A cab: rear wall, foot of the windscreen, and heights of floor, sill and
/// roof. The windscreen leans back by `slant`; `hood` is its length and its
/// height at the front, or zero.
struct Cab {
    x0: f32,
    x1: f32,
    floor: f32,
    sill: f32,
    roof: f32,
    half: f32,
    slant: f32,
    hood: (f32, f32),
}

fn cab(k: &mut Kit<'_, '_>, c: &Cab, color: [u8; 4]) {
    let w = c.half;
    let body = [
        (c.x0, c.floor),
        (c.x1, c.floor),
        (c.x1, c.sill),
        (c.x1 - c.slant, c.roof - 0.05),
        (c.x1 - c.slant - 0.12, c.roof),
        (c.x0 + 0.08, c.roof),
        (c.x0, c.roof - 0.08),
    ];
    k.prism(Along::Z, &body, (-w, w), color, Finish::Plain);
    // Windscreen in two panes, a finger's width before the metal.
    let lean = |t: f32| {
        let y = c.sill + t * (c.roof - 0.05 - c.sill);
        (c.x1 - c.slant * t + 0.012, y)
    };
    let ((xa, ya), (xb, yb)) = (lean(0.10), lean(0.88));
    for s in [-1.0, 1.0] {
        let (n, f) = (s * 0.04, s * (w - 0.10));
        k.window([(xa, ya, n), (xa, ya, f), (xb, yb, f), (xb, yb, n)]);
        // Side window, its front edge along the windscreen's post.
        let z = s * (w + 0.008);
        let (x0, x1) = (c.x0 + 0.22, c.x1 - 0.14);
        let top = x1 - c.slant * 0.85;
        k.window([(x0, ya, z), (x1, ya, z), (top, yb, z), (x0, yb, z)]);
        mirror(k, c.x1 - 0.05, c.sill + 0.12, z, s);
        if k.rich() {
            door(k, (c.x0 + 0.10, c.x1 - 0.05), (c.floor + 0.04, c.sill), z);
            // Step below the door.
            let z = (s * w, s * (w + 0.10));
            let z = (z.0.min(z.1), z.0.max(z.1));
            k.slab(
                (c.x0 + 0.25, c.x1 - 0.2),
                (c.floor - 0.32, c.floor - 0.27),
                z,
                DARK,
            );
            let hang = s * (w + 0.03);
            for x in [c.x0 + 0.3, c.x1 - 0.25] {
                k.bar(
                    (x, c.floor - 0.28, hang),
                    (x, c.floor + 0.02, hang),
                    0.02,
                    DARK,
                );
            }
            // Wiper.
            let (xm, ym) = lean(0.5);
            k.bar(
                (xa + 0.02, ya - 0.05, s * 0.3),
                (xm + 0.02, ym, s * 0.55),
                0.012,
                BLACK,
            );
        }
    }
    let (len, h) = c.hood;
    if len > 0.0 {
        let front = c.x1 + len;
        let hood = [
            (c.x1 - 0.02, c.floor),
            (front, c.floor),
            (front, h - 0.12),
            (front - 0.14, h),
            (c.x1 - 0.02, c.sill),
        ];
        k.prism(Along::Z, &hood, (-0.86 * w, 0.86 * w), color, Finish::Plain);
        grille(k, front + 0.01, (c.floor + 0.12, h - 0.16), 0.5 * w);
        lamps(k, front, c.floor + 0.30, 0.68 * w, true);
        if k.rich() {
            for s in [-1.0, 1.0] {
                let z = s * (0.86 * w + 0.008);
                let y = (c.floor + 0.35, h - 0.25);
                let x = (c.x1 + 0.25, front - 0.45);
                k.plate(
                    [(x.0, y.0, z), (x.1, y.0, z), (x.1, y.1, z), (x.0, y.1, z)],
                    darker(color, 0.85),
                    Finish::Louvre,
                );
            }
        }
    } else {
        lamps(k, c.x1, c.floor + 0.25, 0.80 * w, true);
    }
    let front = c.x1 + len;
    k.slab(
        (front, front + 0.16),
        (c.floor - 0.28, c.floor),
        (-w, w),
        DARK,
    );
}

/// Seams, handle and hinges of a door in a side wall.
fn door(k: &mut Kit<'_, '_>, x: (f32, f32), y: (f32, f32), z: f32) {
    let seam = |k: &mut Kit<'_, '_>, x: (f32, f32), y: (f32, f32)| {
        let c = [(x.0, y.0, z), (x.1, y.0, z), (x.1, y.1, z), (x.0, y.1, z)];
        k.plate(c, DARK, Finish::Plain);
    };
    seam(k, (x.0, x.0 + 0.018), y);
    seam(k, (x.1 - 0.018, x.1), y);
    seam(k, x, (y.0, y.0 + 0.018));
    let out = 0.035 * z.signum();
    let hy = y.1 - 0.14;
    k.bar(
        (x.0 + 0.09, hy, z + out),
        (x.0 + 0.26, hy, z + out),
        0.016,
        STEEL,
    );
}

fn mirror(k: &mut Kit<'_, '_>, x: f32, y: f32, z: f32, s: f32) {
    let out = z + s * 0.24;
    // Potato has no arms to hold it, so it reaches the door.
    let inner = if k.rich() { out - s * 0.16 } else { z };
    let span = (out.min(inner), out.max(inner));
    k.slab((x - 0.03, x + 0.03), (y, y + 0.36), span, BLACK);
    if k.rich() {
        k.bar((x, y + 0.05, z), (x, y + 0.05, out), 0.013, STEEL);
        k.bar((x, y + 0.32, z), (x, y + 0.32, out), 0.013, STEEL);
    }
}

fn grille(k: &mut Kit<'_, '_>, x: f32, y: (f32, f32), w: f32) {
    let c = [(x, y.0, -w), (x, y.0, w), (x, y.1, w), (x, y.1, -w)];
    k.plate(c, DARK, Finish::Louvre);
}

/// Headlamps and amber lamps at the front.
fn lamps(k: &mut Kit<'_, '_>, x: f32, y: f32, z: f32, amber: bool) {
    for s in [-1.0, 1.0] {
        let lens = [(0.0, 0.11, STEEL), (0.05, 0.11, LENS), (0.07, 0.0, LENS)];
        k.lathe((x, y, s * z), (1.0, 0.0, 0.0), &lens);
        if amber && k.rich() {
            let a = [(0.0, 0.05, AMBER), (0.05, 0.05, AMBER), (0.05, 0.0, AMBER)];
            k.lathe((x, y + 0.2, s * z), (1.0, 0.0, 0.0), &a);
        }
    }
}

/// Red lamps, reflectors and mud flaps at the back.
fn rear(k: &mut Kit<'_, '_>, x: f32, y: f32, half: f32) {
    for s in [-1.0, 1.0] {
        let z = s * (half - 0.14);
        k.block((x - 0.05, x), (y, y + 0.12), (z - 0.1, z + 0.1), RED_LENS);
    }
    if k.rich() {
        k.slab((x - 0.10, x), (y - 0.30, y - 0.18), (-half, half), DARK);
        k.plate(
            [
                (x - 0.105, y - 0.30, -half),
                (x - 0.105, y - 0.30, half),
                (x - 0.105, y - 0.18, half),
                (x - 0.105, y - 0.18, -half),
            ],
            YELLOW,
            Finish::Hazard,
        );
    }
}

/// Revolving lamp on a roof.
fn beacon(k: &mut Kit<'_, '_>, x: f32, y: f32, z: f32, color: [u8; 4]) {
    let p = [
        (0.0, 0.09, DARK),
        (0.04, 0.09, color),
        (0.13, 0.08, color),
        (0.17, 0.0, color),
    ];
    k.lathe((x, y, z), (0.0, 1.0, 0.0), &p);
}

/// Frame rails, cross members, axles and a drive shaft.
fn chassis(k: &mut Kit<'_, '_>, x: (f32, f32), y: f32, axles: &[f32], r: f32) {
    for s in [-1.0, 1.0] {
        let z = if s < 0.0 {
            (-0.48, -0.38)
        } else {
            (0.38, 0.48)
        };
        k.slab(x, (y - 0.12, y + 0.12), z, DARK);
    }
    if !k.rich() {
        return;
    }
    for a in axles {
        k.bar((*a, r, -0.9), (*a, r, 0.9), 0.07, DARK);
        if k.rich() {
            k.lathe(
                (*a, r - 0.16, 0.0),
                (0.0, 1.0, 0.0),
                &[
                    (0.0, 0.0, DARK),
                    (0.0, 0.14, DARK),
                    (0.32, 0.14, DARK),
                    (0.32, 0.0, DARK),
                ],
            );
            for s in [-1.0, 1.0] {
                k.slab(
                    (a - 0.5, a + 0.5),
                    (r + 0.10, r + 0.16),
                    (s * 0.6 - 0.04, s * 0.6 + 0.04),
                    DARK,
                );
                // Shackles between the leaf spring and the frame.
                for e in [-0.45, 0.45] {
                    k.bar(
                        (a + e, r + 0.13, s * 0.6),
                        (a + e, y, s * 0.46),
                        0.025,
                        DARK,
                    );
                }
            }
        }
    }
    if let (Some(a), Some(b)) = (axles.first(), axles.last()) {
        k.bar((*a, r, 0.0), (*b, r, 0.0), 0.05, DARK);
    }
}

/// Curved mudguard over a wheel, as three plates.
fn mudguard(k: &mut Kit<'_, '_>, x: f32, z: f32, r: f32, width: f32, color: [u8; 4]) {
    if !k.rich() {
        return;
    }
    let z = (z - 0.5 * width, z + 0.5 * width);
    let l = r + 0.12;
    let arc = [
        (-l, r),
        (-0.72 * l, r + 0.72 * l),
        (0.72 * l, r + 0.72 * l),
        (l, r),
    ];
    for w in arc.windows(2) {
        let ((xa, ya), (xb, yb)) = (w[0], w[1]);
        k.b.mesh.inside = k.p(x, r, 0.5 * (z.0 + z.1));
        k.plate(
            [
                (x + xa, ya, z.0),
                (x + xa, ya, z.1),
                (x + xb, yb, z.1),
                (x + xb, yb, z.0),
            ],
            color,
            Finish::Plain,
        );
    }
}

fn tanker(k: &mut Kit<'_, '_>, color: [u8; 4], number: &str) {
    let r = 0.52;
    let axles = [-3.5, -2.35, 3.7];
    chassis(k, (-4.7, 4.3), 0.86, &axles, r);
    for (i, a) in axles.into_iter().enumerate() {
        for s in [-1.0, 1.0] {
            let width = if i < 2 { 0.52 } else { 0.30 };
            k.wheel(a, s * (1.2 - 0.5 * width), r, width, darker(color, 0.8));
            mudguard(k, a, s * (1.2 - 0.5 * width), r, width + 0.04, DARK);
        }
    }
    cab(
        k,
        &Cab {
            x0: 1.75,
            x1: 3.35,
            floor: 0.90,
            sill: 1.78,
            roof: 2.62,
            half: 1.12,
            slant: 0.28,
            hood: (1.35, 1.70),
        },
        color,
    );
    beacon(k, 2.3, 2.62, 0.0, AMBER);
    // Tank of rounded section on a bed.
    k.slab(
        (-4.75, 1.45),
        (0.98, 1.10),
        (-1.18, 1.18),
        darker(color, 0.8),
    );
    let (w, lo, hi) = (1.18, 1.10, 2.70);
    let tank = [
        (-w + 0.10, lo),
        (w - 0.10, lo),
        (w, lo + 0.25),
        (w, hi - 0.45),
        (w - 0.14, hi - 0.16),
        (w - 0.42, hi),
        (-w + 0.42, hi),
        (-w + 0.14, hi - 0.16),
        (-w, hi - 0.45),
        (-w, lo + 0.25),
    ];
    k.prism(Along::X, &tank, (-4.6, 0.55), color, Finish::Plain);
    // Hose cabinet between the tank and the cab.
    k.block(
        (0.62, 1.42),
        (1.10, 2.45),
        (-1.16, 1.16),
        darker(color, 0.92),
    );
    for s in [-1.0, 1.0] {
        let z = s * 1.168;
        k.plate(
            [
                (0.70, 1.2, z),
                (1.34, 1.2, z),
                (1.34, 2.35, z),
                (0.70, 2.35, z),
            ],
            darker(color, 0.72),
            Finish::Louvre,
        );
        // Name and number along the tank.
        let run = (s, 0.0, 0.0);
        let x = if s < 0.0 { -2.7 } else { -3.9 };
        let z = s * 1.19;
        if k.rich() {
            k.text("JP-8", (x, 1.95, z), run, (0.0, 1.0, 0.0), 0.34, DARK);
            let x = if s < 0.0 { -0.55 } else { -2.1 };
            k.text(
                "FLAMMABLE",
                (x, 1.98, z),
                run,
                (0.0, 1.0, 0.0),
                0.20,
                RED_LENS,
            );
            k.text(number, (x, 1.55, z), run, (0.0, 1.0, 0.0), 0.26, DARK);
        }
        // Coaming along the top.
        k.bar((-4.5, 2.80, s * 0.62), (0.5, 2.80, s * 0.62), 0.03, STEEL);
        if k.rich() {
            for i in 0..5 {
                let x = -4.5 + 1.25 * i as f32;
                k.bar((x, 2.68, s * 0.62), (x, 2.80, s * 0.62), 0.02, STEEL);
            }
            // Straps round the tank and boxes below the bed.
            for x in [-3.6, -2.0, -0.4] {
                let (a, b) = (x - 0.03, x + 0.03);
                let z = s * 1.186;
                k.plate(
                    [(a, 1.36, z), (b, 1.36, z), (b, 2.24, z), (a, 2.24, z)],
                    darker(color, 0.75),
                    Finish::Plain,
                );
            }
            let z = if s < 0.0 {
                (-1.14, -0.60)
            } else {
                (0.60, 1.14)
            };
            k.slab((-1.5, 0.2), (0.50, 0.96), z, DARK);
            k.plate(
                [
                    (-1.4, 0.56, s * 1.148),
                    (0.1, 0.56, s * 1.148),
                    (0.1, 0.90, s * 1.148),
                    (-1.4, 0.90, s * 1.148),
                ],
                darker(color, 0.8),
                Finish::Plain,
            );
        }
    }
    // Hatches on the roof.
    for x in [-3.4, -0.9] {
        let lid = [(0.0, 0.30, STEEL), (0.10, 0.30, STEEL), (0.14, 0.0, STEEL)];
        k.lathe((x, 2.68, 0.0), (0.0, 1.0, 0.0), &lid);
    }
    // Hose reel and ladder at the back.
    if k.rich() {
        let reel = [
            (0.0, 0.0, STEEL),
            (0.0, 0.40, STEEL),
            (0.04, 0.40, STEEL),
            (0.04, 0.32, HOSE),
            (0.66, 0.32, HOSE),
            (0.66, 0.40, STEEL),
            (0.70, 0.40, STEEL),
            (0.70, 0.0, STEEL),
        ];
        k.lathe((-4.62, 1.62, 0.10), (0.0, 0.0, 1.0), &reel);
        k.pipe(
            &[(-4.95, 1.62, 0.45), (-5.0, 1.0, 0.50), (-4.86, 0.85, 0.52)],
            0.035,
            HOSE,
        );
        for z in [-0.95, -0.55] {
            k.bar((-4.72, 0.75, z), (-4.72, 2.85, z), 0.022, STEEL);
        }
        for i in 0..7 {
            let y = 0.9 + 0.3 * i as f32;
            k.bar((-4.72, y, -0.95), (-4.72, y, -0.55), 0.016, STEEL);
        }
        // Static line on its clip.
        k.lathe(
            (-0.7, 0.72, -1.15),
            (0.0, 0.0, -1.0),
            &[(0.0, 0.13, YELLOW), (0.08, 0.13, YELLOW), (0.08, 0.0, DARK)],
        );
        k.lathe(
            (1.0, 0.50, -1.0),
            (0.0, 1.0, 0.0),
            &[(0.0, 0.0, STEEL), (0.0, 0.14, STEEL), (0.6, 0.14, STEEL)],
        );
        k.bar((1.6, 1.0, 1.0), (1.6, 2.95, 1.0), 0.05, DARK);
    }
    rear(k, -4.72, 0.98, 1.15);
}

fn tug(k: &mut Kit<'_, '_>, color: [u8; 4], number: &str) {
    let r = 0.36;
    for a in [-1.05, 1.1] {
        for s in [-1.0, 1.0] {
            k.wheel(a, s * 0.80, r, 0.28, WHITE);
        }
        k.bar((a, r, -0.7), (a, r, 0.7), 0.06, DARK);
    }
    // Low body, sloping at both ends, narrower between the wheels.
    let body = [
        (-1.75, 0.34),
        (1.72, 0.34),
        (1.80, 0.80),
        (1.55, 0.98),
        (-1.70, 0.98),
        (-1.80, 0.82),
    ];
    k.prism(Along::Z, &body, (-0.64, 0.64), color, Finish::Plain);
    k.slab((-1.72, 1.72), (0.78, 0.98), (-0.96, 0.96), color);
    k.block(
        (0.35, 1.45),
        (0.98, 1.16),
        (-0.62, 0.62),
        darker(color, 0.9),
    );
    grille(k, 1.79, (0.45, 0.76), 0.5);
    lamps(k, 1.70, 0.88, 0.78, false);
    // Seats, wheel, and a roof on four posts.
    for s in [-1.0, 1.0] {
        let z = (s * 0.42 - 0.22, s * 0.42 + 0.22);
        k.block((-0.55, -0.08), (0.98, 1.20), z, BLACK);
        k.slab((-0.66, -0.55), (1.15, 1.62), z, BLACK);
    }
    k.bar((0.30, 1.10, -0.42), (0.12, 1.36, -0.42), 0.02, DARK);
    if k.rich() {
        k.bar((0.12, 1.36, -0.59), (0.12, 1.36, -0.25), 0.012, DARK);
        k.lathe(
            (0.12, 1.36, -0.42),
            (-0.57, 0.82, 0.0),
            &[
                (0.0, 0.19, BLACK),
                (0.03, 0.19, BLACK),
                (0.03, 0.15, BLACK),
                (0.0, 0.15, BLACK),
            ],
        );
    }
    for (x, z) in [(-0.85, -0.82), (-0.85, 0.82), (0.45, -0.82), (0.45, 0.82)] {
        k.bar((x, 0.98, z), (x, 1.86, z), 0.028, DARK);
    }
    k.slab((-0.98, 0.58), (1.86, 1.91), (-0.90, 0.90), color);
    k.window([
        (0.46, 1.18, -0.80),
        (0.46, 1.18, 0.80),
        (0.46, 1.80, 0.80),
        (0.46, 1.80, -0.80),
    ]);
    beacon(k, -0.7, 1.91, 0.0, AMBER);
    // Hitches and hazard stripes at both ends.
    for (x, s) in [(1.78, 1.0), (-1.78, -1.0)] {
        k.slab(
            (f32::min(x, x + s * 0.16), f32::max(x, x + s * 0.16)),
            (0.42, 0.54),
            (-0.12, 0.12),
            STEEL,
        );
        if k.rich() {
            let x = x + s * 0.035;
            k.plate(
                [
                    (x, 0.80, -0.62),
                    (x, 0.80, 0.62),
                    (x, 0.90, 0.62),
                    (x, 0.90, -0.62),
                ],
                YELLOW,
                Finish::Hazard,
            );
        }
    }
    if k.rich() {
        for s in [-1.0, 1.0] {
            let x = if s < 0.0 { -1.1 } else { -1.5 };
            k.text(
                number,
                (x, 0.82, s * 0.968),
                (s, 0.0, 0.0),
                (0.0, 1.0, 0.0),
                0.13,
                WHITE,
            );
            k.slab(
                (-0.45, 0.25),
                (0.42, 0.47),
                (s * 0.80 - 0.16, s * 0.80 + 0.16),
                DARK,
            );
            // The step hangs from the body.
            k.bar((-0.40, 0.45, s * 0.9), (-0.40, 0.80, s * 0.9), 0.018, DARK);
            k.bar((0.20, 0.45, s * 0.9), (0.20, 0.80, s * 0.9), 0.018, DARK);
        }
        k.block((-1.6, -1.05), (0.98, 1.22), (-0.55, 0.55), DARK);
    }
    rear(k, -1.74, 0.62, 0.72);
}

/// Inert stores carry a blue band.
pub(super) const INERT: [u8; 4] = rgb(44, 84, 150);
const BOMB: [u8; 4] = rgb(78, 84, 66);
const MISSILE: [u8; 4] = rgb(196, 198, 194);

/// Bomb with its nose along `x`, from its tail at `x`, about 2.2 m long.
pub(super) fn bomb(k: &mut Kit<'_, '_>, x: f32, y: f32, z: f32) {
    let r = 0.137;
    let p = [
        (0.0, 0.06, BOMB),
        (0.42, 0.11, BOMB),
        (0.70, r, BOMB),
        (1.45, r, INERT),
        (1.55, r - 0.003, BOMB),
        (1.80, 0.11, BOMB),
        (2.02, 0.05, STEEL),
        (2.10, 0.0, STEEL),
    ];
    if k.rich() {
        k.lathe((x, y, z), (1.0, 0.0, 0.0), &p);
    } else {
        k.lathe((x, y, z), (1.0, 0.0, 0.0), &[p[0], p[2], p[3], p[4], p[7]]);
    }
    fins(k, (x + 0.02, x + 0.42), (y, z), (0.06, 0.20), BOMB);
}

/// Four fins in an X.
fn fins(k: &mut Kit<'_, '_>, x: (f32, f32), at: (f32, f32), r: (f32, f32), color: [u8; 4]) {
    for (s, c) in [
        (0.707, 0.707),
        (0.707, -0.707),
        (-0.707, 0.707),
        (-0.707, -0.707),
    ] {
        let p = |x: f32, r: f32| (x, at.0 + s * r, at.1 + c * r);
        let lead = x.0 + 0.55 * (x.1 - x.0);
        k.plate(
            [p(x.0, r.0), p(x.1, r.0), p(lead, r.1), p(x.0, r.1)],
            color,
            Finish::Plain,
        );
    }
}

/// Air-to-air missile with its nose along `x`, `len` metres from its tail.
pub(super) fn missile(k: &mut Kit<'_, '_>, x: f32, y: f32, z: f32, len: f32) {
    let r = 0.085;
    let p = [
        (0.0, 0.0, DARK),
        (0.0, r, MISSILE),
        (0.42 * len, r, INERT),
        (0.45 * len, r, MISSILE),
        (len - 0.45, r, MISSILE),
        (len - 0.22, 0.055, MISSILE),
        (len, 0.0, MISSILE),
    ];
    if !k.rich() {
        k.lathe((x, y, z), (1.0, 0.0, 0.0), &[p[1], p[4], p[6]]);
        return;
    }
    k.lathe((x, y, z), (1.0, 0.0, 0.0), &p);
    fins(k, (x + 0.04, x + 0.36), (y, z), (r, 0.24), MISSILE);
    fins(
        k,
        (x + 0.52 * len, x + 0.52 * len + 0.42),
        (y, z),
        (r, 0.22),
        MISSILE,
    );
}

fn loader(k: &mut Kit<'_, '_>, color: [u8; 4], number: &str) {
    for s in [-1.0, 1.0] {
        k.wheel(-1.05, s * 0.76, 0.34, 0.26, WHITE);
        k.wheel(1.15, s * 0.76, 0.22, 0.18, WHITE);
        // Side frames reach forward on both sides of the load.
        let z = (s * 0.62 - 0.07, s * 0.62 + 0.07);
        k.slab((-1.6, 1.45), (0.30, 0.50), z, color);
        // Lift arms and their rams.
        k.bar(
            (-0.45, 0.72, s * 0.40),
            (1.35, 0.62, s * 0.30),
            0.055,
            color,
        );
        k.bar(
            (-0.30, 0.42, s * 0.50),
            (0.55, 0.66, s * 0.36),
            0.035,
            STEEL,
        );
        k.bar((1.15, 0.22, s * 0.60), (1.15, 0.40, s * 0.60), 0.05, DARK);
    }
    k.bar((-1.05, 0.34, -0.7), (-1.05, 0.34, 0.7), 0.05, DARK);
    // Engine box, seat and controls on the left.
    let hood = [
        (-1.95, 0.42),
        (-0.55, 0.42),
        (-0.55, 0.92),
        (-0.70, 0.98),
        (-1.85, 0.98),
        (-1.95, 0.88),
    ];
    k.prism(Along::Z, &hood, (-0.66, 0.66), color, Finish::Plain);
    grille(k, -1.96, (0.50, 0.84), 0.45);
    k.block((-1.25, -0.80), (0.98, 1.10), (-0.60, -0.16), BLACK);
    k.slab((-1.34, -1.25), (1.02, 1.42), (-0.60, -0.16), BLACK);
    k.bar((-0.62, 0.95, -0.38), (-0.74, 1.22, -0.38), 0.018, DARK);
    if k.rich() {
        k.bar((-0.74, 1.22, -0.53), (-0.74, 1.22, -0.23), 0.012, DARK);
        k.lathe(
            (-0.74, 1.22, -0.38),
            (-0.4, 0.9, 0.0),
            &[
                (0.0, 0.17, BLACK),
                (0.025, 0.17, BLACK),
                (0.025, 0.13, BLACK),
                (0.0, 0.13, BLACK),
            ],
        );
    }
    // Table with a practice bomb on it.
    k.slab((0.75, 1.75), (0.62, 0.70), (-0.34, 0.34), DARK);
    for x in [0.95, 1.5] {
        k.slab((x - 0.05, x + 0.05), (0.70, 0.78), (-0.22, 0.22), STEEL);
    }
    bomb(k, 0.10, 0.90, 0.0);
    lamps(k, 1.43, 0.42, 0.62, false);
    if k.rich() {
        k.text(
            number,
            (-1.0, 0.62, -0.668),
            (-1.0, 0.0, 0.0),
            (0.0, 1.0, 0.0),
            0.16,
            WHITE,
        );
        k.text(
            number,
            (-1.5, 0.62, 0.668),
            (1.0, 0.0, 0.0),
            (0.0, 1.0, 0.0),
            0.16,
            WHITE,
        );
        for i in 0..3 {
            let z = -0.10 + 0.08 * i as f32;
            k.bar((-0.60, 0.95, z), (-0.58, 1.14, z), 0.010, STEEL);
        }
        k.pipe(
            &[(-1.6, 0.98, 0.45), (-1.6, 1.28, 0.45), (-1.75, 1.32, 0.45)],
            0.03,
            DARK,
        );
    }
}

fn utility(k: &mut Kit<'_, '_>, color: [u8; 4], number: &str) {
    let r = 0.46;
    for a in [-1.62, 1.62] {
        for s in [-1.0, 1.0] {
            k.wheel(a, s * 0.90, r, 0.32, color);
            mudguard(k, a, s * 0.90, r, 0.38, color);
        }
        k.bar((a, r, -0.8), (a, r, 0.8), 0.06, DARK);
    }
    // Tub between the wheels, wide and low.
    k.slab((-2.28, 2.20), (0.46, 0.78), (-0.72, 0.72), DARK);
    k.slab((-1.02, 1.02), (0.52, 1.14), (-1.06, 1.06), color);
    let tail = [
        (-2.30, 0.72),
        (-1.0, 0.72),
        (-1.0, 1.72),
        (-1.35, 1.72),
        (-2.30, 1.18),
    ];
    k.prism(Along::Z, &tail, (-1.02, 1.02), CANVAS, Finish::Plain);
    k.slab((-2.31, -1.02), (0.72, 1.12), (-1.04, 1.04), color);
    // Cabin with an upright windscreen.
    let cabin = [
        (-1.02, 1.12),
        (0.72, 1.12),
        (0.52, 1.72),
        (0.42, 1.78),
        (-1.02, 1.78),
    ];
    k.prism(Along::Z, &cabin, (-0.98, 0.98), CANVAS, Finish::Plain);
    // Hood falls towards the front.
    let hood = [
        (0.70, 0.76),
        (2.26, 0.76),
        (2.30, 0.98),
        (2.16, 1.08),
        (0.70, 1.20),
    ];
    k.prism(Along::Z, &hood, (-0.78, 0.78), color, Finish::Plain);
    grille(k, 2.31, (0.80, 0.97), 0.44);
    lamps(k, 2.24, 0.90, 0.62, false);
    for s in [-1.0, 1.0] {
        let (n, f) = (s * 0.05, s * 0.88);
        k.window([
            (0.722, 1.18, n),
            (0.722, 1.18, f),
            (0.555, 1.68, f),
            (0.555, 1.68, n),
        ]);
        let z = s * 0.988;
        for x in [(-0.92, -0.18), (-0.06, 0.56)] {
            let back = if x.1 > 0.0 { 0.15 } else { 0.0 };
            k.window([
                (x.0, 1.20, z),
                (x.1, 1.20, z),
                (x.1 - back, 1.66, z),
                (x.0, 1.66, z),
            ]);
            if k.rich() {
                door(k, (x.0 - 0.05, x.1 + 0.05), (0.56, 1.12), s * 1.068);
            }
        }
        mirror(k, 0.66, 1.20, s * 0.99, s);
        if k.rich() {
            let x = if s < 0.0 { -1.6 } else { -2.1 };
            k.text(
                number,
                (x, 0.88, s * 1.048),
                (s, 0.0, 0.0),
                (0.0, 1.0, 0.0),
                0.16,
                BLACK,
            );
        }
    }
    k.slab((2.30, 2.40), (0.50, 0.70), (-0.95, 0.95), DARK);
    if k.rich() {
        for s in [-1.0, 1.0] {
            k.pipe(
                &[
                    (2.40, 0.62, s * 0.45),
                    (2.46, 0.62, s * 0.45),
                    (2.46, 0.95, s * 0.45),
                ],
                0.03,
                DARK,
            );
        }
        k.bar((2.46, 0.95, -0.45), (2.46, 0.95, 0.45), 0.03, DARK);
        // Louvres in the hood, whip aerial, and a can at the back.
        k.b.mesh.inside = k.p(1.5, 0.5, 0.0);
        k.plate(
            [
                (1.0, 1.185, -0.45),
                (1.0, 1.185, 0.45),
                (1.9, 1.122, 0.45),
                (1.9, 1.122, -0.45),
            ],
            darker(color, 0.8),
            Finish::Louvre,
        );
        k.bar((-2.1, 1.1, 0.9), (-2.35, 3.0, 0.9), 0.010, BLACK);
        k.block(
            (-2.46, -2.31),
            (0.80, 1.22),
            (-0.55, -0.20),
            darker(color, 0.9),
        );
    }
    rear(k, -2.31, 0.84, 1.0);
}

fn cargo(k: &mut Kit<'_, '_>, color: [u8; 4], number: &str) {
    let r = 0.50;
    let axles = [-2.75, -1.60, 2.45];
    chassis(k, (-3.5, 3.3), 0.84, &axles, r);
    for (i, a) in axles.into_iter().enumerate() {
        for s in [-1.0, 1.0] {
            let width = if i < 2 { 0.46 } else { 0.28 };
            k.wheel(a, s * (1.12 - 0.5 * width), r, width, color);
            if i == 2 {
                mudguard(k, a, s * 0.98, r, 0.36, color);
            }
        }
    }
    cab(
        k,
        &Cab {
            x0: 0.75,
            x1: 1.95,
            floor: 0.90,
            sill: 1.66,
            roof: 2.36,
            half: 0.98,
            slant: 0.14,
            hood: (1.40, 1.55),
        },
        color,
    );
    // Bed with slatted sides, and canvas over bows.
    k.slab(
        (-3.55, 0.60),
        (1.02, 1.14),
        (-1.17, 1.17),
        darker(color, 0.85),
    );
    for s in [-1.0, 1.0] {
        let z = if s < 0.0 {
            (-1.17, -1.12)
        } else {
            (1.12, 1.17)
        };
        k.clad((-3.55, 0.60), (1.14, 1.70), z, color, Finish::Louvre);
        if k.rich() {
            for i in 0..5 {
                let x = -3.45 + i as f32;
                k.slab(
                    (x - 0.04, x + 0.04),
                    (1.02, 1.72),
                    (z.0 - 0.02, z.1 + 0.02),
                    darker(color, 0.8),
                );
            }
            let x = if s < 0.0 { -1.0 } else { -1.9 };
            k.text(
                number,
                (x, 2.0, s * 1.158),
                (s, 0.0, 0.0),
                (0.0, 1.0, 0.0),
                0.28,
                DARK,
            );
        }
    }
    let top = [
        (-1.15, 1.68),
        (1.15, 1.68),
        (1.15, 2.45),
        (0.98, 2.72),
        (0.55, 2.86),
        (-0.55, 2.86),
        (-0.98, 2.72),
        (-1.15, 2.45),
    ];
    k.prism(Along::X, &top, (-3.52, 0.56), CANVAS, Finish::Canvas);
    // Open at the back above the tailgate.
    k.plate(
        [
            (-3.53, 1.72, -1.0),
            (-3.53, 1.72, 1.0),
            (-3.53, 2.55, 0.85),
            (-3.53, 2.55, -0.85),
        ],
        BLACK,
        Finish::Plain,
    );
    k.slab((-3.60, -3.54), (1.10, 1.68), (-1.12, 1.12), color);
    if k.rich() {
        // Spare wheel, cans, exhaust and tow hooks.
        k.lathe(
            (0.60, 1.55, 0.35),
            (0.0, 0.0, 1.0),
            &[
                (0.0, 0.0, HOSE),
                (0.0, 0.10, HOSE),
                (0.3, 0.10, HOSE),
                (0.3, 0.0, HOSE),
            ],
        );
        for i in 0..2 {
            let x = -0.6 + 0.42 * i as f32;
            k.block(
                (x, x + 0.34),
                (0.60, 1.02),
                (-1.12, -0.95),
                darker(color, 0.92),
            );
        }
        k.bar((0.66, 0.9, 0.95), (0.66, 2.65, 0.95), 0.05, DARK);
        for z in [-0.4, 0.4] {
            k.pipe(
                &[(3.45, 0.74, z), (3.62, 0.74, z), (3.62, 0.62, z)],
                0.025,
                STEEL,
            );
        }
        for i in 0..4 {
            let y = 2.0 + 0.12 * i as f32;
            k.bar((-3.56, y, -1.05), (-3.56, y - 0.08, -0.98), 0.008, WHITE);
        }
    }
    rear(k, -3.60, 0.92, 1.15);
}

fn fire(k: &mut Kit<'_, '_>, color: [u8; 4], number: &str) {
    let r = 0.62;
    let axles = [-2.45, 2.45];
    chassis(k, (-4.2, 4.1), 1.0, &axles, r);
    for a in axles {
        for s in [-1.0, 1.0] {
            k.wheel(a, s * 1.03, r, 0.42, STEEL);
            mudguard(k, a, s * 1.05, r, 0.46, BLACK);
        }
    }
    // Forward cab with a large sloping windscreen.
    cab(
        k,
        &Cab {
            x0: 2.55,
            x1: 4.25,
            floor: 1.28,
            sill: 1.80,
            roof: 2.95,
            half: 1.24,
            slant: 0.30,
            hood: (0.0, 0.0),
        },
        color,
    );
    k.slab((3.25, 4.25), (0.70, 1.30), (-1.20, 1.20), color);
    // Body with lockers behind roller shutters.
    k.block((-4.3, 2.45), (1.28, 2.85), (-1.24, 1.24), color);
    k.slab((-1.65, 1.65), (0.72, 1.30), (-1.22, 1.22), color);
    k.slab((-4.3, -3.25), (0.78, 1.30), (-1.22, 1.22), color);
    let trim = rgb(188, 192, 188);
    for s in [-1.0, 1.0] {
        let z = s * 1.248;
        for x in [(-4.15, -2.75), (-2.55, -1.15), (-0.95, 0.45), (0.65, 2.05)] {
            let c = [
                (x.0, 1.42, z),
                (x.1, 1.42, z),
                (x.1, 2.62, z),
                (x.0, 2.62, z),
            ];
            k.plate(c, trim, Finish::Louvre);
            if k.rich() {
                k.bar(
                    (x.0 + 0.5, 1.48, z + s * 0.02),
                    (x.0 + 0.9, 1.48, z + s * 0.02),
                    0.015,
                    DARK,
                );
            }
        }
        // Pale band, name and number.
        let z = s * 1.252;
        k.plate(
            [
                (-4.3, 1.30, z),
                (2.45, 1.30, z),
                (2.45, 1.38, z),
                (-4.3, 1.38, z),
            ],
            WHITE,
            Finish::Plain,
        );
        if k.rich() {
            let run = (s, 0.0, 0.0);
            let x = if s < 0.0 { 0.47 } else { -0.47 };
            k.text(
                "FIRE",
                (x, 0.88, s * 1.228),
                run,
                (0.0, 1.0, 0.0),
                0.28,
                RED_LENS,
            );
            let x = if s < 0.0 { 3.4 } else { 2.75 };
            k.text(
                number,
                (x, 1.42, s * 1.248),
                run,
                (0.0, 1.0, 0.0),
                0.20,
                DARK,
            );
            k.pipe(&[(-1.0, 1.0, s * 1.22), (-1.0, 1.0, s * 1.32)], 0.07, STEEL);
            k.pipe(&[(1.2, 1.0, s * 1.22), (1.2, 1.0, s * 1.32)], 0.07, STEEL);
        }
    }
    // Water cannon on the cab, lamps, ladder and hose bed on the roof.
    k.lathe(
        (3.1, 2.95, 0.0),
        (0.0, 1.0, 0.0),
        &[(0.0, 0.20, STEEL), (0.22, 0.16, STEEL), (0.22, 0.0, STEEL)],
    );
    k.bar((2.85, 3.22, 0.0), (4.10, 3.36, 0.0), 0.075, STEEL);
    let nozzle = [(0.0, 0.09, BLACK), (0.22, 0.12, BLACK), (0.22, 0.0, BLACK)];
    k.lathe((4.10, 3.36, 0.0), (1.0, 0.11, 0.0), &nozzle);
    for s in [-1.0, 1.0] {
        beacon(k, 2.75, 2.95, s * 0.95, LAMP_RED);
    }
    if k.rich() {
        for z in [0.45, 0.85] {
            k.bar((-4.0, 3.02, z), (1.6, 3.02, z), 0.03, STEEL);
        }
        for i in 0..15 {
            let x = -3.8 + 0.38 * i as f32;
            k.bar((x, 3.02, 0.45), (x, 3.02, 0.85), 0.018, STEEL);
        }
        for x in [-3.6, -1.2, 1.2] {
            k.slab((x - 0.04, x + 0.04), (2.85, 3.0), (0.40, 0.90), DARK);
        }
        k.block(
            (-3.6, 0.6),
            (2.85, 3.02),
            (-0.95, -0.15),
            darker(color, 0.6),
        );
        for z in [-1.0, -0.5] {
            k.bar((-4.36, 0.9, z), (-4.36, 3.0, z), 0.022, STEEL);
        }
        for i in 0..7 {
            let y = 1.0 + 0.3 * i as f32;
            k.bar((-4.36, y, -1.0), (-4.36, y, -0.5), 0.016, STEEL);
        }
        k.plate(
            [
                (-4.31, 1.4, 0.0),
                (-4.31, 1.4, 1.1),
                (-4.31, 2.5, 1.1),
                (-4.31, 2.5, 0.0),
            ],
            trim,
            Finish::Louvre,
        );
        k.plate(
            [
                (-4.31, 1.0, -1.2),
                (-4.31, 1.0, 1.2),
                (-4.31, 1.26, 1.2),
                (-4.31, 1.26, -1.2),
            ],
            YELLOW,
            Finish::Hazard,
        );
    }
    rear(k, -4.32, 1.02, 1.2);
}
