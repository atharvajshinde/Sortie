//! Parking stands and taxi routes of an airfield, as plain numbers.
//!
//! Every airfield has a layout of `sortie_core::airfield`, in runway space (metres):
//! `across` to the right of the runway heading and `along` it, from the
//! runway's midpoint. `terrain.frag` paints the lines that the routes follow
//! and `airbase.rs` in `sortie-render` puts jets, vehicles and buildings
//! beside them; a test there checks that all of them keep clear.

use std::f64::consts::{FRAC_PI_2, PI};

use glam::DVec2;
use sortie_core::airfield::{PARKED_STANDS, PLAYER_STAND, STAND_ACROSS_M, STAND_M};

use crate::gear::Pavement;

/// Stands left for the player, best first.
const FREE_STANDS: [i32; 2] = [PLAYER_STAND, 2];
/// Widest jet the taxiways are made for: the F-22A.
pub const WIDEST_JET_M: f64 = 13.56;
/// Least room between two wingtips on the stands (estimated).
const WINGTIP_ROOM_M: f64 = 4.0;

/// Where a jet waits before the runway: just short of the painted lines.
const HOLD_ACROSS_M: f64 = 80.0;
/// Radius of a turn's middle line. Keeps the widest wing over the pavement.
const TURN_RADIUS_M: f64 = 20.0;
/// Radius of the turn round on the stand after a flight, near the least that
/// every jet can do at walking speed.
const STAND_TURN_M: f64 = 7.5;
/// How far from the stand's line, towards the free middle of the apron, a
/// returning jet drives in.
const COME_IN_BESIDE_M: f64 = 22.0;
/// Where the turn round ends, behind the stand's centre.
const TURNED_BEFORE_M: f64 = 5.0;
/// How far the route goes on along the runway after the last turn.
const LINE_UP_M: f64 = 40.0;
/// Distance between two points of a route.
const STEP_M: f64 = 2.0;

/// Fastest a jet may taxi: 30 knots (AFMAN 11-2F-16V3, 3.3.1, as quoted
/// publicly).
pub const TAXI_LIMIT_MPS: f64 = 15.4;
/// Fastest in a turn: 10 knots (the same source).
pub const TURN_LIMIT_MPS: f64 = 5.1;
/// Speed advised on the straights (estimated, below the limit).
const STRAIGHT_MPS: f64 = 12.0;
/// Speed advised on the stand (estimated).
const STAND_MPS: f64 = 4.0;
/// Speed advised for the turn round on the stand (estimated).
const STAND_TURN_MPS: f64 = 2.0;
/// Gentle braking and speeding up on the way, m/s² (estimated).
const EASY_MPS2: f64 = 0.6;

/// A place on the apron for the player's jet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParkingSpot {
    /// Ground under the centre of gravity, x (east) and z (south) of the
    /// render world, metres.
    pub ground_m: [f64; 2],
    /// Heading of the nose: towards the taxiway.
    pub heading_rad: f64,
    /// Number of the stand, negative before the apron's middle.
    pub stand: i32,
}

/// The end of the runway where the take-off run begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RunwayEnd {
    /// The run follows the airfield's heading, as the start on the runway does.
    #[default]
    Near,
    /// The run goes the other way.
    Far,
}

impl RunwayEnd {
    /// Direction of the run along the airfield's heading: 1 or -1.
    fn sign(self) -> f64 {
        match self {
            Self::Near => 1.0,
            Self::Far => -1.0,
        }
    }

    /// Heading of the take-off run.
    pub fn heading_rad(self, field: &Pavement) -> f64 {
        match self {
            Self::Near => field.heading_rad,
            Self::Far => field.heading_rad + PI,
        }
    }
}

/// The way off the runway after a landing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Exit {
    /// The link opposite the apron's middle.
    Middle,
    /// The link at the end of the landing run.
    Last,
}

/// One point of a taxi route.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoutePoint {
    /// x (east) and z (south) of the render world, metres.
    pub ground_m: [f64; 2],
    /// Direction of the route here (0 = north, clockwise).
    pub heading_rad: f64,
    /// Way from the stand, metres.
    pub distance_m: f64,
    /// Speed that suits this place.
    pub speed_mps: f64,
}

/// The way from a stand to the runway, a point every two metres.
#[derive(Debug, Clone, PartialEq)]
pub struct TaxiRoute {
    /// From the stand to the first metres of the take-off run.
    pub points: Vec<RoutePoint>,
    /// Way from the stand to the place before the runway where one waits.
    pub hold_m: f64,
}

/// Where a jet is beside its route.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoutePlace {
    /// Way from the stand to the nearest point of the route, metres.
    pub distance_m: f64,
    /// How far to the right of the route, metres.
    pub right_m: f64,
}

impl Pavement {
    /// Render-world `[x, z]` of a point in runway space.
    pub fn world_xz(&self, across_m: f64, along_m: f64) -> [f64; 2] {
        let (s, c) = self.heading_rad.sin_cos();
        [
            self.centre_m[0] + c * across_m + s * along_m,
            self.centre_m[1] + s * across_m - c * along_m,
        ]
    }

    /// Render-world `[x, z]` of a place on the standard base, which the
    /// layout of this field may have put elsewhere.
    pub fn base_xz(&self, across_m: f64, along_m: f64) -> [f64; 2] {
        let (across, along) = self.layout.placed((across_m, along_m));
        self.world_xz(across, along)
    }

    /// The link at the end of the runway that lies towards `sign`.
    fn end_link_m(&self, sign: f64) -> f64 {
        let (near, _, far) = self.layout.link_ends_m(self.half_length_m);
        if sign < 0.0 { near } else { far }
    }

    /// `(across, along)` of a render-world point.
    pub fn runway_space(&self, x_m: f64, z_m: f64) -> (f64, f64) {
        let (s, c) = self.heading_rad.sin_cos();
        let (dx, dz) = (x_m - self.centre_m[0], z_m - self.centre_m[1]);
        (dx * c + dz * s, dx * s - dz * c)
    }

    /// Whether a point lies on the runway itself, between its side lines.
    pub fn on_runway(&self, x_m: f64, z_m: f64) -> bool {
        let (across, along) = self.runway_space(x_m, z_m);
        across.abs() <= self.half_width_m && along.abs() <= self.half_length_m
    }
}

/// The stand for a jet of this wingspan, or `None` if it is too wide for all.
pub fn parking_spot(field: &Pavement, wingspan_m: f64) -> Option<ParkingSpot> {
    let place = |across_m: f64, stand: i32| ParkingSpot {
        ground_m: field.base_xz(across_m, f64::from(stand) * STAND_M),
        heading_rad: (field.heading_rad - FRAC_PI_2).rem_euclid(2.0 * PI),
        stand,
    };
    if wingspan_m > WIDEST_JET_M {
        return None;
    }
    let room = |stand: i32| {
        let gap = |taken: &i32| f64::from((stand - taken).unsigned_abs()) * STAND_M;
        PARKED_STANDS.iter().map(gap).fold(f64::INFINITY, f64::min)
            - 0.5 * (wingspan_m + WIDEST_JET_M)
    };
    let stand = FREE_STANDS
        .into_iter()
        .find(|s| room(*s) >= WINGTIP_ROOM_M)?;
    Some(place(STAND_ACROSS_M, stand))
}

/// The way from `spot` along the painted lines to the start of the take-off
/// run at `end`, with the last metres on the runway's centreline.
pub fn taxi_route(field: &Pavement, spot: &ParkingSpot, end: RunwayEnd) -> TaxiRoute {
    let (across, along) = field.runway_space(spot.ground_m[0], spot.ground_m[1]);
    let connector = field.end_link_m(-end.sign());
    let taxi = field.layout.taxi_m();
    let line_up = connector + end.sign() * (TURN_RADIUS_M + LINE_UP_M);
    let corners = [
        DVec2::new(across, along),
        DVec2::new(taxi, along),
        DVec2::new(taxi, connector),
        DVec2::new(0.0, connector),
        DVec2::new(0.0, line_up),
    ];
    route_through(field, &corners, &[TURN_RADIUS_M; 3], Some(connector))
}

/// The way from the runway to `spot` after a landing whose run went as a
/// take-off from `run` does. It drives in beside the stand and turns round on
/// it, so that the nose points at the taxiway again.
pub fn arrival_route(
    field: &Pavement,
    spot: &ParkingSpot,
    run: RunwayEnd,
    exit: Exit,
) -> TaxiRoute {
    let (across, along) = field.runway_space(spot.ground_m[0], spot.ground_m[1]);
    let come_in = along + COME_IN_BESIDE_M;
    let round = across + TURNED_BEFORE_M + STAND_TURN_M;
    let off = match exit {
        Exit::Middle => field.layout.link_ends_m(field.half_length_m).1,
        Exit::Last => field.end_link_m(run.sign()),
    };
    let taxi = field.layout.taxi_m();
    let mut corners = vec![
        DVec2::new(0.0, off - run.sign() * (TURN_RADIUS_M + LINE_UP_M)),
        DVec2::new(0.0, off),
    ];
    // The middle link leads straight to the way in.
    if (off - come_in).abs() > 1.0 {
        corners.push(DVec2::new(taxi, off));
        corners.push(DVec2::new(taxi, come_in));
    }
    let wide = corners.len() - 1;
    corners.extend([
        DVec2::new(round, come_in),
        DVec2::new(round, along),
        DVec2::new(across, along),
    ]);
    let mut radii = vec![TURN_RADIUS_M; wide];
    radii.extend([STAND_TURN_M; 2]);
    route_through(field, &corners, &radii, None)
}

/// The route along `corners` with these radii, and the place to wait before
/// the runway on the link at `hold_on`.
fn route_through(
    field: &Pavement,
    corners: &[DVec2],
    radii: &[f64],
    hold_on: Option<f64>,
) -> TaxiRoute {
    let mut points: Vec<RoutePoint> = Vec::new();
    let mut hold_m = 0.0;
    let mut last = corners[0];
    let mut distance_m = 0.0;
    for (at, dir, radius) in rounded(corners, radii) {
        distance_m += last.distance(at);
        last = at;
        let on_connector =
            radius.is_none() && hold_on.is_some_and(|along| (at.y - along).abs() < 1e-6);
        if on_connector && at.x >= HOLD_ACROSS_M {
            hold_m = distance_m;
        }
        points.push(RoutePoint {
            ground_m: field.world_xz(at.x, at.y),
            heading_rad: (field.heading_rad + dir.x.atan2(dir.y)).rem_euclid(2.0 * PI),
            distance_m,
            speed_mps: match radius {
                Some(r) if r < TURN_RADIUS_M => STAND_TURN_MPS,
                Some(_) => TURN_LIMIT_MPS,
                None => STRAIGHT_MPS,
            },
        });
    }
    ease_speeds(&mut points);
    TaxiRoute { points, hold_m }
}

/// The line through `corners` with round turns: point, direction, and the
/// radius of the turn that it lies in.
fn rounded(corners: &[DVec2], radii: &[f64]) -> Vec<(DVec2, DVec2, Option<f64>)> {
    let mut out = Vec::new();
    let mut from = corners[0];
    for (k, w) in corners.windows(2).enumerate() {
        let radius = radii.get(k).copied().unwrap_or(TURN_RADIUS_M);
        let dir = (w[1] - w[0]).normalize();
        let next = corners.get(k + 2).map(|c| (*c - w[1]).normalize());
        let to = if next.is_some() {
            w[1] - dir * radius
        } else {
            w[1]
        };
        let steps = (from.distance(to) / STEP_M).ceil().max(1.0) as usize;
        let last = steps + usize::from(next.is_none());
        out.extend((0..last).map(|i| (from.lerp(to, i as f64 / steps as f64), dir, None)));
        // Every turn is a right angle, so its centre lies one radius on.
        if let Some(next) = next {
            let centre = to + next * radius;
            let steps = (FRAC_PI_2 * radius / STEP_M).ceil() as usize;
            out.extend((0..steps).map(|i| {
                let (s, c) = (FRAC_PI_2 * i as f64 / steps as f64).sin_cos();
                let at = centre + (dir * s - next * c) * radius;
                (at, dir * c + next * s, Some(radius))
            }));
            from = w[1] + next * radius;
        }
    }
    out
}

/// Lets the speed rise and fall gently between the slow places.
fn ease_speeds(points: &mut [RoutePoint]) {
    let reach = |v: f64, way_m: f64| (v * v + 2.0 * EASY_MPS2 * way_m).sqrt();
    if let Some(first) = points.first_mut() {
        first.speed_mps = STAND_MPS;
    }
    if let Some(last) = points.last_mut() {
        last.speed_mps = STAND_MPS;
    }
    for i in 1..points.len() {
        let way = points[i].distance_m - points[i - 1].distance_m;
        points[i].speed_mps = points[i].speed_mps.min(reach(points[i - 1].speed_mps, way));
    }
    for i in (1..points.len()).rev() {
        let way = points[i].distance_m - points[i - 1].distance_m;
        points[i - 1].speed_mps = points[i - 1].speed_mps.min(reach(points[i].speed_mps, way));
    }
}

impl TaxiRoute {
    /// Its length in metres.
    pub fn length_m(&self) -> f64 {
        self.points.last().map_or(0.0, |p| p.distance_m)
    }

    /// The route `distance_m` from the stand, kept between its ends.
    pub fn at(&self, distance_m: f64) -> Option<RoutePoint> {
        let i = self.points.partition_point(|p| p.distance_m <= distance_m);
        let (Some(b), Some(a)) = (self.points.get(i), self.points.get(i.wrapping_sub(1))) else {
            return if i == 0 {
                self.points.first().copied()
            } else {
                self.points.last().copied()
            };
        };
        let t = (distance_m - a.distance_m) / (b.distance_m - a.distance_m).max(1e-9);
        let mix = |a: f64, b: f64| a + (b - a) * t;
        let turn = (b.heading_rad - a.heading_rad + PI).rem_euclid(2.0 * PI) - PI;
        Some(RoutePoint {
            ground_m: [
                mix(a.ground_m[0], b.ground_m[0]),
                mix(a.ground_m[1], b.ground_m[1]),
            ],
            heading_rad: a.heading_rad + turn * t,
            distance_m,
            speed_mps: mix(a.speed_mps, b.speed_mps),
        })
    }

    /// The place on the route nearest to a point of the render world.
    pub fn nearest(&self, x_m: f64, z_m: f64) -> Option<RoutePlace> {
        let here = DVec2::new(x_m, z_m);
        let place = |w: &[RoutePoint]| {
            let (a, b) = (DVec2::from(w[0].ground_m), DVec2::from(w[1].ground_m));
            let way = b - a;
            let t = ((here - a).dot(way) / way.length_squared().max(1e-9)).clamp(0.0, 1.0);
            let off = here - (a + way * t);
            // Right of a direction (x, z) seen from above is (-z, x).
            let right = off.dot(DVec2::new(-way.y, way.x).normalize_or_zero());
            let distance_m = w[0].distance_m + t * (w[1].distance_m - w[0].distance_m);
            (off.length_squared(), distance_m, right)
        };
        let (_, distance_m, right_m) = self
            .points
            .windows(2)
            .map(place)
            .min_by(|a, b| a.0.total_cmp(&b.0))?;
        Some(RoutePlace {
            distance_m,
            right_m,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aircraft::test_jets;
    use sortie_core::airfield::Layout;

    /// Airfields of several headings, sizes and layouts; the first is the
    /// Sierra's, the last Srinagar's.
    fn fields() -> [Pavement; 4] {
        [
            (340.0, 3000.0, 45.0, Layout::Standard),
            (75.0, 2400.0, 45.0, Layout::Standard),
            (200.0, 3600.0, 60.0, Layout::Standard),
            (136.05, 3685.0, 45.0, Layout::Srinagar),
        ]
        .map(
            |(heading, length, width, layout): (f64, f64, f64, _)| Pavement {
                centre_m: [9840.0, 7680.0],
                heading_rad: heading.to_radians(),
                half_length_m: 0.5 * length,
                half_width_m: 0.5 * width,
                layout,
            },
        )
    }

    fn routes() -> impl Iterator<Item = (Pavement, ParkingSpot, RunwayEnd, TaxiRoute)> {
        fields().into_iter().flat_map(|f| {
            [RunwayEnd::Near, RunwayEnd::Far].map(|end| {
                let spot = parking_spot(&f, WIDEST_JET_M).expect("spot");
                (f, spot, end, taxi_route(&f, &spot, end))
            })
        })
    }

    #[test]
    fn runway_space_and_back() {
        for f in fields() {
            let [x, z] = f.world_xz(120.0, -900.0);
            let (across, along) = f.runway_space(x, z);
            assert!((across - 120.0).abs() < 1e-9 && (along + 900.0).abs() < 1e-9);
        }
    }

    #[test]
    fn every_jet_has_a_stand_clear_of_the_parked_ones() {
        for f in fields() {
            for jet in test_jets() {
                let span = jet.aero.wingspan_m;
                let spot = parking_spot(&f, span).expect("a stand");
                assert!(!PARKED_STANDS.contains(&spot.stand));
                let (_, along) = f.runway_space(spot.ground_m[0], spot.ground_m[1]);
                for taken in PARKED_STANDS {
                    let taken = f
                        .layout
                        .placed((STAND_ACROSS_M, f64::from(taken) * STAND_M));
                    let between = (along - taken.1).abs();
                    assert!(between - 0.5 * (span + WIDEST_JET_M) >= WINGTIP_ROOM_M);
                }
            }
            assert_eq!(parking_spot(&f, 60.0), None);
        }
    }

    #[test]
    fn routes_stay_on_pavement_with_room_for_the_widest_jet() {
        for (f, _, end, route) in routes() {
            for p in &route.points {
                let (s, c) = p.heading_rad.sin_cos();
                // Wingtips, with a metre to spare, and nose and tail.
                let half = 0.5 * WIDEST_JET_M + 1.0;
                for (ahead, right) in [(0.0, 0.0), (0.0, half), (0.0, -half), (6.0, 0.0)] {
                    let x = p.ground_m[0] + s * ahead + c * right;
                    let z = p.ground_m[1] - c * ahead + s * right;
                    assert!(
                        f.covers(x, z),
                        "{end:?} at {:.0} m: {:?}",
                        p.distance_m,
                        f.runway_space(x, z)
                    );
                }
            }
        }
    }

    #[test]
    fn routes_run_smoothly_from_the_stand_to_the_centreline() {
        for (f, spot, end, route) in routes() {
            let (first, last) = (route.points[0], route.points[route.points.len() - 1]);
            assert_eq!(first.ground_m, spot.ground_m);
            let apart = |a: f64, b: f64| ((a - b + PI).rem_euclid(2.0 * PI) - PI).abs();
            assert!(apart(first.heading_rad, spot.heading_rad) < 1e-9);
            assert!(apart(last.heading_rad, end.heading_rad(&f)) < 1e-9);
            assert!(f.on_runway(last.ground_m[0], last.ground_m[1]));
            assert!(f.runway_space(last.ground_m[0], last.ground_m[1]).0.abs() < 1e-6);
            for w in route.points.windows(2) {
                let step = DVec2::from(w[0].ground_m).distance(DVec2::from(w[1].ground_m));
                assert!((0.5..=STEP_M + 0.01).contains(&step), "{step}");
                assert!((w[1].distance_m - w[0].distance_m - step).abs() < 1e-6);
                assert!(apart(w[0].heading_rad, w[1].heading_rad) <= STEP_M / TURN_RADIUS_M);
                assert!(w[1].speed_mps <= TAXI_LIMIT_MPS);
            }
            let hold = route.at(route.hold_m).expect("hold").ground_m;
            let (across, _) = f.runway_space(hold[0], hold[1]);
            assert!((HOLD_ACROSS_M..HOLD_ACROSS_M + STEP_M).contains(&across));
        }
    }

    #[test]
    fn ways_back_end_on_the_stand_with_the_nose_to_the_taxiway() {
        for f in fields() {
            let spot = parking_spot(&f, WIDEST_JET_M).expect("spot");
            for run in [RunwayEnd::Near, RunwayEnd::Far] {
                for exit in [Exit::Middle, Exit::Last] {
                    let route = arrival_route(&f, &spot, run, exit);
                    let (first, last) = (route.points[0], route.points[route.points.len() - 1]);
                    let off = (first.heading_rad - run.heading_rad(&f)).cos();
                    assert!(off > 0.999 && f.on_runway(first.ground_m[0], first.ground_m[1]));
                    let gap = DVec2::from(last.ground_m).distance(DVec2::from(spot.ground_m));
                    assert!(gap < 1e-6, "{run:?} {exit:?}: {gap}");
                    assert!((last.heading_rad - spot.heading_rad).cos() > 0.999);
                    for w in route.points.windows(2) {
                        let step = DVec2::from(w[0].ground_m).distance(DVec2::from(w[1].ground_m));
                        assert!((0.3..=STEP_M + 0.01).contains(&step), "{step}");
                    }
                    for p in &route.points {
                        let (s, c) = p.heading_rad.sin_cos();
                        let half = 0.5 * WIDEST_JET_M + 1.0;
                        for right in [0.0, half, -half] {
                            let [x, z] = p.ground_m;
                            assert!(f.covers(x + c * right, z + s * right), "{run:?} {exit:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_jet_finds_its_place_on_the_route() {
        for (_, _, _, route) in routes() {
            for d in [0.0, 31.0, 77.7, 600.0, route.length_m() - 25.0] {
                let p = route.at(d).expect("point");
                let (s, c) = p.heading_rad.sin_cos();
                let place = route
                    .nearest(p.ground_m[0] + 3.0 * c, p.ground_m[1] + 3.0 * s)
                    .expect("place");
                assert!((place.distance_m - d).abs() < 0.6, "{d} {place:?}");
                assert!((place.right_m - 3.0).abs() < 0.05, "{d} {place:?}");
            }
        }
    }
}
