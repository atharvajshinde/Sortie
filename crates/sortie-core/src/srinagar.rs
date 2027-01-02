//! The civil side of Srinagar's airport in runway space: places and outlines
//! as the real ones (from OpenStreetMap, © its contributors). Heights and
//! looks are estimated.

use crate::solids::Solid;

/// Outline of the terminal. The first [`FRONT`] points are its round side
/// towards the apron.
pub const TERMINAL_M: [(f64, f64); 18] = [
    (-427.0, -1817.0),
    (-406.0, -1820.0),
    (-370.0, -1834.0),
    (-341.0, -1858.0),
    (-321.0, -1888.0),
    (-313.0, -1911.0),
    (-308.0, -1949.0),
    (-316.0, -1985.0),
    (-334.0, -2017.0),
    (-378.0, -1981.0),
    (-370.0, -1955.0),
    (-384.0, -1965.0),
    (-394.0, -1957.0),
    (-408.0, -1964.0),
    (-435.0, -1908.0),
    (-421.0, -1888.0),
    (-402.0, -1882.0),
    (-429.0, -1873.0),
];
/// Points of its outline on the apron's side.
pub const FRONT: usize = 9;
/// Height of its walls (estimated; it has two storeys).
pub const TERMINAL_HIGH_M: f64 = 13.0;

/// The five jet bridges, from the terminal to the aircraft's door.
pub const BRIDGES_M: [[(f64, f64); 3]; 5] = [
    [(-339.0, -1861.0), (-321.0, -1844.0), (-320.0, -1830.0)],
    [(-319.0, -1891.0), (-297.0, -1881.0), (-292.0, -1867.0)],
    [(-309.0, -1934.0), (-284.0, -1933.0), (-276.0, -1922.0)],
    [(-310.0, -1964.0), (-287.0, -1969.0), (-272.0, -1956.0)],
    [(-320.0, -1993.0), (-297.0, -2002.0), (-282.0, -1995.0)],
];
/// Floor and roof of a bridge (estimated).
pub const BRIDGE_HIGH_M: (f64, f64) = (4.0, 7.0);
/// Half its width (estimated).
pub const BRIDGE_HALF_M: f64 = 1.6;

/// Middle of the control tower, and its height (estimated).
pub const TOWER_M: (f64, f64) = (-197.0, -70.0);
/// Top of the tower's shaft, and of its cab.
pub const TOWER_HIGH_M: (f64, f64) = (22.0, 27.0);

type Hall = ((f64, f64), (f64, f64), f64, f64);
/// Hangars and sheds: middle, half size across and along, turn in degrees
/// and height (estimated).
const HALLS: [Hall; 10] = [
    ((-162.5, -1688.5), (15.0, 24.0), 7.0, 9.0),
    ((-393.0, -2084.5), (15.5, 21.5), -32.0, 10.0),
    ((-360.0, -2064.0), (12.0, 14.5), -32.0, 7.0),
    ((-422.5, -1755.5), (12.5, 10.5), 5.0, 7.0),
    ((-455.0, -1754.5), (16.0, 8.0), 5.0, 6.0),
    ((-481.5, -1754.0), (6.5, 13.5), 0.0, 5.0),
    ((-453.0, -1708.0), (9.5, 7.0), 5.0, 5.0),
    ((-462.0, -1799.0), (16.0, 3.5), 0.0, 5.0),
    ((-110.5, -1552.5), (18.5, 13.0), 42.0, 8.0),
    ((-482.0, -2210.0), (19.0, 17.5), 25.0, 8.0),
];

/// A box from `a` to `b` in the plan, `half_m` wide on both sides.
fn between(a: (f64, f64), b: (f64, f64), half_m: f64, height_m: (f64, f64)) -> Solid {
    let (da, dl) = (b.0 - a.0, b.1 - a.1);
    Solid {
        centre_m: (0.5 * (a.0 + b.0), 0.5 * (a.1 + b.1)),
        half_m: (half_m, 0.5 * f64::hypot(da, dl)),
        turn_rad: da.atan2(dl),
        height_m,
    }
}

/// The hangars and sheds.
pub fn halls() -> impl Iterator<Item = Solid> {
    (HALLS.iter()).map(|&(centre_m, half_m, turn, high)| Solid {
        centre_m,
        half_m,
        turn_rad: turn.to_radians(),
        height_m: (-1.0, high),
    })
}

/// The tunnels of the jet bridges.
pub fn bridges() -> impl Iterator<Item = Solid> {
    BRIDGES_M
        .iter()
        .flat_map(|b| (b.windows(2)).map(|w| between(w[0], w[1], BRIDGE_HALF_M, BRIDGE_HIGH_M)))
}

/// The legs under their far ends.
pub fn legs() -> impl Iterator<Item = Solid> {
    BRIDGES_M.iter().map(|b| Solid {
        centre_m: b[1],
        half_m: (0.6, 0.6),
        turn_rad: 0.0,
        height_m: (-1.0, BRIDGE_HIGH_M.0),
    })
}

/// The terminal as boxes: one behind each piece of its round side, and the
/// rest behind them.
pub fn terminal() -> Vec<Solid> {
    const DEEP_M: f64 = 56.0;
    let high = (-1.0, TERMINAL_HIGH_M);
    let mut out: Vec<Solid> = (TERMINAL_M[..FRONT].windows(2))
        .map(|w| {
            let (da, dl) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
            let long = f64::hypot(da, dl);
            // The building lies to the left of the way along its front.
            let (ia, il) = (dl / long * 0.5 * DEEP_M, -da / long * 0.5 * DEEP_M);
            let to = |p: (f64, f64)| (p.0 + ia, p.1 + il);
            between(to(w[0]), to(w[1]), 0.5 * DEEP_M, high)
        })
        .collect();
    for (a, b) in [
        ((-388.0, -1958.0), (-421.0, -1899.0)),
        ((-352.0, -1950.0), (-390.0, -1880.0)),
    ] {
        out.push(between(a, b, 18.0, high));
    }
    out
}

/// Everything solid on the civil side, in runway space.
pub fn solids() -> Vec<Solid> {
    let mut out = terminal();
    out.extend(bridges().chain(legs()).chain(halls()));
    let (top, cab) = TOWER_HIGH_M;
    for (half, height_m) in [(3.0, (-1.0, top)), (5.0, (top, cab + 0.8))] {
        out.push(Solid {
            centre_m: TOWER_M,
            half_m: (half, half),
            turn_rad: 0.0,
            height_m,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::airfield::{Layout, inside};

    fn covers(s: &Solid, p: (f64, f64), room: f64) -> bool {
        let (a, l) = (p.0 - s.centre_m.0, p.1 - s.centre_m.1);
        let (sin, cos) = s.turn_rad.sin_cos();
        (a * cos - l * sin).abs() < s.half_m.0 + room
            && (a * sin + l * cos).abs() < s.half_m.1 + room
    }

    #[test]
    fn the_terminal_is_solid_where_it_stands_and_nowhere_else() {
        let boxes = terminal();
        let (mut free, mut all, mut over) = (0, 0, Vec::new());
        for a in -450..-290 {
            for l in -2_040..-1_800 {
                let p = (f64::from(a), f64::from(l));
                let solid = boxes.iter().any(|s| covers(s, p, 0.0));
                if inside(&TERMINAL_M, p) {
                    all += 1;
                    free += i32::from(!solid);
                } else if solid && p.0 > -340.0 {
                    over.push(p);
                }
            }
        }
        assert!(f64::from(free) < 0.06 * f64::from(all), "{free} of {all}");
        assert!(over.len() < 40, "on the apron: {over:?}");
    }

    #[test]
    fn nothing_solid_stands_on_the_way_of_a_jet() {
        for s in solids() {
            // Not at the runway, and not on the two taxiways to the apron.
            assert!(s.centre_m.0 + s.half_m.0 + s.half_m.1 < -75.0, "{s:?}");
            for [p, q] in crate::airfield::CIVIL_LINKS_M {
                for k in 0..=40 {
                    let t = f64::from(k) / 40.0;
                    let at = (p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t);
                    assert!(!covers(&s, at, 14.0), "{s:?}");
                }
            }
        }
        assert!(Layout::Srinagar.paved(-250.0, -1_850.0, 1_842.5, 22.5));
    }
}
