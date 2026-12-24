//! What on the airbase stops a jet, as upright boxes in runway space.
//!
//! The simulation must not depend on the renderer, so this is a second list
//! of the things that `airbase.rs` in `sortie-render` builds; a test there
//! compares the two. Things made to break off (edge lights, signs, approach
//! lights, windsocks) and small gear on the apron are not in it.

use std::f64::consts::{FRAC_PI_4, PI};

/// An upright box in runway space, metres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Solid {
    /// Its centre, `(across, along)`.
    pub centre_m: (f64, f64),
    /// Half its size along both axes, before the turn.
    pub half_m: (f64, f64),
    /// Turn from the runway's axes, radians, clockwise.
    pub turn_rad: f64,
    /// Bottom and top above the ground under its centre.
    pub height_m: (f64, f64),
}

/// How far a box goes into the ground, for ground that is not quite level.
const FOOT_M: f64 = -1.0;

impl Solid {
    /// The box `across.0..across.1`, `along.0..along.1`.
    fn block(across: (f64, f64), along: (f64, f64), height_m: (f64, f64)) -> Self {
        Self {
            centre_m: (0.5 * (across.0 + across.1), 0.5 * (along.0 + along.1)),
            half_m: (0.5 * (across.1 - across.0), 0.5 * (along.1 - along.0)),
            turn_rad: 0.0,
            height_m,
        }
    }

    /// The box of this full size about a centre.
    fn about(centre_m: (f64, f64), size_m: (f64, f64), height_m: (f64, f64)) -> Self {
        Self {
            centre_m,
            half_m: (0.5 * size_m.0, 0.5 * size_m.1),
            turn_rad: 0.0,
            height_m,
        }
    }
}

/// Everything solid on the base except the parked jets, whose shape is that
/// of the kind of jet drawn there.
pub fn base() -> Vec<Solid> {
    let mut out = Vec::new();
    flight_line(&mut out);
    tower(&mut out);
    support_area(&mut out);
    fence(&mut out);
    objects(&mut out);
    out
}

/// A shell that is an arch of this `rise` on walls of height `wall`, open to
/// the apron side or not: a jet cannot get in.
fn arch(out: &mut Vec<Solid>, across: (f64, f64), along: f64, half: f64, wall: f64, rise: f64) {
    const TIERS: usize = 5;
    if wall > 0.0 {
        let l = (along - half, along + half);
        out.push(Solid::block(across, l, (FOOT_M, wall)));
    }
    for k in 0..TIERS {
        let part = |k: usize| k as f64 / TIERS as f64;
        // As wide as the arch in the middle of the tier.
        let w = half * (1.0 - (0.5 * (part(k) + part(k + 1))).powi(2)).sqrt();
        let from = if k == 0 && wall <= 0.0 {
            FOOT_M
        } else {
            wall + rise * part(k)
        };
        let to = wall + rise * part(k + 1);
        out.push(Solid::block(across, (along - w, along + w), (from, to)));
    }
}

/// An upright drum as four boxes across each other, which make an octagon.
fn drum(out: &mut Vec<Solid>, centre_m: (f64, f64), radius_m: f64, height_m: (f64, f64)) {
    // Its corners stand out by 2%, its sides fall 6% short.
    let (sin, cos) = (0.5 * FRAC_PI_4).sin_cos();
    let half = (1.02 * radius_m * cos, 1.02 * radius_m * sin);
    out.extend((0..4).map(|k| Solid {
        centre_m,
        half_m: half,
        turn_rad: f64::from(k) * FRAC_PI_4,
        height_m,
    }));
}

fn flight_line(out: &mut Vec<Solid>) {
    for along in [-290.0, -235.0, 235.0, 290.0] {
        arch(out, (232.0, 266.0), along, 12.0, 0.0, 9.0);
        for s in [-1.0, 1.0] {
            let l = along + s * 14.5;
            let wall = Solid::block((222.0, 236.0), (l - 0.5, l + 0.5), (FOOT_M, 3.6));
            out.push(wall);
        }
    }
    for along in [-120.0, 120.0] {
        arch(out, (228.0, 278.0), along, 28.0, 7.0, 7.0);
        let l = along + 32.0 * f64::signum(along);
        out.push(Solid::about((254.0, l), (36.0, 8.0), (FOOT_M, 4.4)));
    }
    for along in [-200.0, -78.0, 78.0, 200.0] {
        out.push(Solid::about((219.0, along), (1.2, 1.2), (FOOT_M, 0.6)));
        out.push(Solid::about((219.0, along), (0.4, 0.4), (0.6, 16.4)));
        out.push(Solid::about((218.7, along), (0.7, 4.6), (16.4, 17.6)));
    }
}

fn tower(out: &mut Vec<Solid>) {
    building(out, (240.0, 262.0), (-20.0, 4.0), 7.0);
    out.push(Solid::block((245.5, 252.5), (7.0, 14.0), (FOOT_M, 21.0)));
    out.push(Solid::block((243.7, 254.3), (5.2, 15.8), (21.0, 22.7)));
    drum(out, (249.0, 10.5), 5.4, (22.7, 28.2));
}

/// A flat roof with its plant on it, and the canopy over the door.
fn building(out: &mut Vec<Solid>, across: (f64, f64), along: (f64, f64), height: f64) {
    out.push(Solid::block(across, along, (FOOT_M, height + 2.0)));
    let middle = 0.5 * (along.0 + along.1);
    let canopy = (across.0 - 1.2, middle);
    out.push(Solid::about(canopy, (2.6, 4.2), (2.7, 2.95)));
}

fn support_area(out: &mut Vec<Solid>) {
    building(out, (300.0, 336.0), (-60.0, -20.0), 7.2);
    building(out, (300.0, 340.0), (170.0, 200.0), 8.0);
    building(out, (300.0, 322.0), (-200.0, -168.0), 5.0);
    building(out, (352.0, 380.0), (-40.0, 30.0), 7.2);
    building(out, (296.0, 312.0), (360.0, 400.0), 4.5);
    building(out, (306.0, 332.0), (20.0, 60.0), 6.5);
    for along in [-150.0, -118.0, 180.0, 212.0] {
        building(out, (402.0, 430.0), (along - 7.0, along + 7.0), 7.2);
    }
    // Fuel farm: tanks inside a low wall.
    for (k, along) in [430.0, 462.0, 494.0].into_iter().enumerate() {
        drum(out, (337.0, along), 11.0, (FOOT_M, 9.9));
        out.push(Solid::about((323.0, along), (6.0, 0.4), (0.0, 0.8)));
        let stair = (325.6, along + k as f64);
        out.push(Solid::about(stair, (0.8, 6.0), (4.0, 4.3)));
    }
    for (across, along) in [
        ((316.0, 358.0), (412.0, 412.5)),
        ((316.0, 358.0), (511.5, 512.0)),
        ((316.0, 316.5), (412.0, 512.0)),
        ((357.5, 358.0), (412.0, 512.0)),
    ] {
        out.push(Solid::block(across, along, (FOOT_M, 1.4)));
    }
    for along in [-330.0, -362.0, -394.0] {
        arch(out, (334.0, 356.0), along, 9.0, 0.0, 5.0);
    }
    // Radar dome on its drum.
    drum(out, (416.0, -40.0), 5.4, (FOOT_M, 5.0));
    drum(out, (416.0, -40.0), 7.2, (5.0, 13.5));
    drum(out, (416.0, -40.0), 4.8, (13.5, 17.1));
    // Radio mast, and the water tower on its legs.
    out.push(Solid::about((414.0, 40.0), (1.4, 1.4), (FOOT_M, 18.0)));
    out.push(Solid::about((414.0, 40.0), (0.8, 0.8), (18.0, 36.0)));
    for (da, dl) in [(-3.0, -3.0), (3.0, -3.0), (3.0, 3.0), (-3.0, 3.0)] {
        let leg = (414.0 + da, 90.0 + dl);
        out.push(Solid::about(leg, (0.5, 0.5), (FOOT_M, 20.0)));
    }
    drum(out, (414.0, 90.0), 5.5, (20.0, 26.4));
}

/// The fence round the landward side; the gate is a gap in it.
fn fence(out: &mut Vec<Solid>) {
    const THICK_M: f64 = 0.2;
    let corners = [
        (300.0, -440.0),
        (446.0, -440.0),
        (446.0, 548.0),
        (300.0, 548.0),
    ];
    for w in corners.windows(2) {
        let ((a0, l0), (a1, l1)) = (w[0], w[1]);
        let n = (f64::hypot(a1 - a0, l1 - l0) / 13.0).round() as usize;
        for k in 0..n {
            let t = (k as f64 + 0.5) / n as f64;
            let (across, along) = (a0 + (a1 - a0) * t, l0 + (l1 - l0) * t);
            if across > 445.0 && (62.0..82.0).contains(&along) {
                continue;
            }
            let step = |d: f64| f64::abs(d) / n as f64 + THICK_M;
            let size = (step(a1 - a0), step(l1 - l0));
            out.push(Solid::about((across, along), size, (FOOT_M, 2.6)));
        }
    }
}

/// The radar's aerial above its trailer.
const AERIAL: Solid = Solid {
    centre_m: (429.6, 142.3),
    half_m: (3.2, 0.7),
    turn_rad: 35.0 * PI / 180.0,
    height_m: (2.5, 5.4),
};

/// Vehicles, carts, walls of concrete and baskets, posts and boards: middle
/// across and along, half the size, turn in degrees and height. They are the
/// footprints of the drawn base; runway and taxiway signs break off and are
/// left out.
#[rustfmt::skip]
const OBJECTS: &[(f64, f64, f64, f64, f64, f64)] = &[
    (206.0, 33.0, 1.25, 4.9, 0.0, 2.46),
    (224.0, -170.0, 4.9, 1.25, 0.0, 2.46),
    (204.0, -29.0, 1.0, 1.9, 0.0, 1.61),
    (222.0, -100.0, 1.9, 1.0, 0.0, 1.61),
    (204.0, -4.0, 0.95, 2.2, 155.0, 1.1),
    (209.5, -52.0, 1.08, 2.35, 0.0, 1.57),
    (224.5, 20.0, 1.08, 2.35, 0.0, 1.57),
    (299.0, 27.0, 4.4, 1.3, 0.0, 2.72),
    (299.0, 53.0, 4.4, 1.3, 0.0, 2.72),
    (286.0, -230.0, 1.2, 3.6, 0.0, 2.46),
    (290.0, 330.0, 1.25, 4.9, 0.0, 2.46),
    (178.5, -59.5, 0.3, 0.3, 0.0, 1.2),
    (185.0, -75.4, 1.1, 0.65, 0.0, 1.3),
    (189.0, -75.4, 0.55, 0.32, 0.0, 1.0),
    (180.8, -75.4, 1.1, 0.45, 0.0, 2.4),
    (178.5, -37.5, 0.3, 0.3, 0.0, 1.2),
    (185.0, -34.6, 1.1, 0.65, 0.0, 1.3),
    (189.0, -34.6, 0.55, 0.32, 0.0, 1.0),
    (180.8, -34.6, 1.1, 0.45, 0.0, 2.4),
    (178.5, 28.5, 0.3, 0.3, 0.0, 1.2),
    (185.0, 12.6, 1.1, 0.65, 0.0, 1.3),
    (189.0, 12.6, 0.55, 0.32, 0.0, 1.0),
    (180.8, 12.6, 1.1, 0.45, 0.0, 2.4),
    (178.5, 72.5, 0.3, 0.3, 0.0, 1.2),
    (185.0, 75.4, 1.1, 0.65, 0.0, 1.3),
    (189.0, 75.4, 0.55, 0.32, 0.0, 1.0),
    (180.8, 75.4, 1.1, 0.45, 0.0, 2.4),
    (204.0, -58.0, 0.95, 2.0, 0.0, 0.9),
    (203.0, 66.0, 0.7, 1.3, 0.0, 1.4),
    (207.5, 72.0, 0.7, 1.3, 15.0, 1.4),
    (205.0, -70.0, 0.95, 1.7, 0.0, 0.9),
    (203.5, 12.0, 0.95, 1.7, 0.0, 0.9),
    (444.0, 64.4, 1.6, 1.4, 0.0, 2.7),
    (444.0, 67.0, 0.3, 0.5, 0.0, 1.1),
    (444.0, 71.5, 0.1, 4.7, 0.0, 1.0),
    (418.0, 74.2, 0.3, 1.6, 0.0, 0.8),
    (426.0, 69.8, 0.3, 1.6, 0.0, 0.8),
    (434.0, 74.2, 0.3, 1.6, 0.0, 0.8),
    (441.0, 80.5, 2.0, 2.0, 0.0, 2.3),
    (437.0, 63.0, 4.0, 0.55, 0.0, 2.0),
    (442.0, 60.0, 0.15, 0.15, 45.0, 5.0),
    (354.0, 86.5, 3.6, 1.2, 0.0, 2.46),
    (354.0, 91.5, 3.6, 1.2, 0.0, 2.46),
    (354.0, 101.5, 3.6, 1.2, 0.0, 2.46),
    (354.0, 111.5, 4.9, 1.25, 0.0, 2.46),
    (354.0, 116.5, 4.9, 1.25, 0.0, 2.46),
    (354.0, 131.5, 3.6, 1.2, 0.0, 2.46),
    (354.0, 136.5, 3.6, 1.2, 0.0, 2.46),
    (385.0, 86.5, 2.35, 1.08, 0.0, 1.57),
    (385.0, 91.5, 2.35, 1.08, 0.0, 1.57),
    (385.0, 96.5, 2.35, 1.08, 0.0, 1.57),
    (385.0, 106.5, 2.35, 1.08, 0.0, 1.57),
    (385.0, 116.5, 1.9, 1.0, 0.0, 1.61),
    (385.0, 121.5, 2.2, 0.95, 0.0, 1.1),
    (383.0, 138.0, 3.6, 1.2, 0.0, 2.46),
    (383.0, 144.5, 3.6, 1.2, 0.0, 2.46),
    (369.0, 149.0, 0.15, 0.15, 0.0, 8.5),
    (377.0, 81.0, 0.15, 0.15, 0.0, 8.5),
    (377.5, 77.2, 1.65, 0.1, 0.0, 2.0),
    (349.0, 146.0, 0.3, 0.3, 0.0, 0.9),
    (349.9, 146.2, 0.3, 0.3, 0.0, 0.9),
    (349.3, 147.0, 0.3, 0.3, 0.0, 0.9),
    (350.6, 146.9, 0.3, 0.3, 0.0, 0.9),
    (428.0, 140.0, 1.25, 3.3, 35.0, 3.0),
    (428.0, 131.0, 6.0, 0.55, 0.0, 2.0),
    (428.0, 149.0, 6.0, 0.55, 0.0, 2.0),
    (437.0, 140.0, 0.55, 6.0, 0.0, 2.0),
    (438.0, -431.0, 1.8, 1.8, 45.0, 8.0),
    (438.0, 539.0, 1.8, 1.8, 135.0, 8.0),
    (439.0, 250.0, 1.8, 1.8, 0.0, 8.0),
    (219.0, 47.0, 0.55, 10.5, 0.0, 3.0),
    (219.0, -48.0, 0.55, 10.5, 0.0, 3.0),
    (221.0, -64.0, 2.0, 2.0, 0.0, 2.3),
    (221.0, 66.0, 2.0, 2.0, 0.0, 2.3),
    (229.0, 48.0, 3.3, 2.9, 0.0, 2.3),
    (229.0, -48.0, 3.3, 2.9, 0.0, 2.3),
    (281.0, -60.0, 0.55, 8.0, 0.0, 2.0),
    (295.5, -60.0, 0.55, 5.0, 0.0, 1.0),
    (316.0, -346.0, 0.55, 12.0, 0.0, 2.0),
    (321.0, -312.0, 2.0, 2.0, 0.0, 2.3),
    (290.0, -262.0, 1.2, 3.6, 0.0, 2.46),
    (445.5, 20.0, 0.1, 2.4, 0.0, 2.1),
    (445.5, 150.0, 0.1, 2.4, 0.0, 2.1),
    (445.5, -200.0, 0.1, 2.4, 0.0, 2.1),
    (214.0, -66.0, 0.1, 0.45, 0.0, 2.9),
    (214.0, -44.0, 0.1, 0.45, 0.0, 2.9),
    (214.0, -22.0, 0.1, 0.45, 0.0, 2.9),
    (214.0, 22.0, 0.1, 0.45, 0.0, 2.9),
    (214.0, 44.0, 0.1, 0.45, 0.0, 2.9),
    (214.0, 66.0, 0.1, 0.45, 0.0, 2.9),
    // Boards outside the gate.
    (452.0, 78.5, 0.1, 0.75, 0.0, 2.1),
    (460.0, 78.5, 0.1, 1.35, 0.0, 2.1),
    // Camouflage nets over trucks.
    (383.5, 141.2, 7.6, 7.0, 0.0, 4.4),
    (290.0, -262.0, 6.0, 5.0, 0.0, 4.0),
    // Fence of the vehicle park, with its way in.
    (355.0, 78.0, 9.0, 0.1, 0.0, 2.6),
    (383.0, 78.0, 9.0, 0.1, 0.0, 2.6),
    (369.0, 152.0, 23.0, 0.1, 0.0, 2.6),
    (346.0, 115.0, 0.1, 37.0, 0.0, 2.6),
    (392.0, 115.0, 0.1, 37.0, 0.0, 2.6),
];

fn objects(out: &mut Vec<Solid>) {
    out.push(AERIAL);
    out.extend(
        OBJECTS
            .iter()
            .map(|&(across, along, a, l, turn, high)| Solid {
                centre_m: (across, along),
                half_m: (a, l),
                turn_rad: turn.to_radians(),
                height_m: (0.0, high),
            }),
    );
}

/// Heading of the nose of a parked jet, from the runway's: to the taxiway.
pub const PARKED_TURN_RAD: f64 = -0.5 * PI;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::airfield::{PLAYER_STAND, STAND_M, stand_m};

    #[test]
    fn boxes_are_real_and_leave_the_runway_and_the_stand_free() {
        let (a, l) = stand_m(PLAYER_STAND);
        for s in base() {
            assert!(s.half_m.0 > 0.0 && s.half_m.1 > 0.0, "{s:?}");
            assert!(s.height_m.1 > s.height_m.0, "{s:?}");
            let reach = s.half_m.0.hypot(s.half_m.1);
            // The carts beside the parked jets stand nearest to it.
            assert!(s.centre_m.0 - reach > 176.0, "{s:?}");
            let away = (s.centre_m.0 - a).hypot(s.centre_m.1 - l);
            assert!(away - reach > 0.5 * STAND_M, "{s:?}");
        }
    }
}
