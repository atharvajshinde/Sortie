//! Which signal the marshaller gives: from where the jet is and where it has
//! to go next, without any memory but the last signal.

use sortie_render::people::motion::Act;
use sortie_sim::airfield::TaxiRoute;

use super::Jet;

/// Off its line by this much a jet is stopped, and let go again, metres.
const LOST_M: (f64, f64) = (5.0, 3.0);
/// Faster than advised by this much it is slowed down, and let go, m/s.
const FAST_MPS: (f64, f64) = (2.5, 1.0);
/// A turn is signalled from this angle on, and until this one, radians.
const TURN_RAD: (f64, f64) = (0.24, 0.12);
/// The marshaller looks this far ahead of the jet, metres and seconds.
const AHEAD: (f64, f64) = (5.0, 1.2);
/// Braking that a pilot does without trouble, m/s², and the time to begin.
const BRAKE_MPS2: f64 = 1.3;
const REACTS_S: f64 = 0.6;
/// A jet that comes in is waved on from this far away, metres.
const NEAR_M: f64 = 190.0;

/// The jet and its way as the marshaller sees them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    pub speed_mps: f64,
    pub advised_mps: f64,
    /// To the right of the line, metres.
    pub right_m: f64,
    /// To turn right soon, radians; negative is left.
    pub turn_rad: f64,
    /// To the stop bar, for a jet that comes in, metres.
    pub left_m: Option<f64>,
    /// A jet that leaves has turned the corner.
    pub gone_by: bool,
}

fn wrapped(a: f64) -> f64 {
    use std::f64::consts::{PI, TAU};
    (a + PI).rem_euclid(TAU) - PI
}

/// Way along `route` until its first right-angled turn is done.
fn corner_m(route: &TaxiRoute) -> f64 {
    let start = route.points[0].heading_rad;
    let turned = |p: &&sortie_sim::airfield::RoutePoint| wrapped(p.heading_rad - start).abs() > 1.5;
    let p = route.points.iter().find(turned);
    p.map_or_else(|| route.length_m(), |p| p.distance_m)
}

/// 1 if the route first turns right, -1 if left.
pub fn first_turn(route: &TaxiRoute) -> f32 {
    let start = route.points[0].heading_rad;
    let p = route.at(corner_m(route));
    let right = p.is_none_or(|p| wrapped(p.heading_rad - start) >= 0.0);
    if right { 1.0 } else { -1.0 }
}

impl Seen {
    pub fn of(route: &TaxiRoute, jet: &Jet<'_>) -> Option<Self> {
        let here = route.nearest(jet.at_m.x, jet.at_m.y)?;
        let ahead = AHEAD.0 + AHEAD.1 * jet.speed_mps;
        let next = route.at((here.distance_m + ahead).min(route.length_m()))?;
        // Back to the line within about 12 m.
        let back = (here.right_m / 12.0).clamp(-0.6, 0.6);
        Some(Self {
            speed_mps: jet.speed_mps,
            advised_mps: next.speed_mps.max(2.0),
            right_m: here.right_m,
            turn_rad: wrapped(next.heading_rad - jet.heading_rad) - back,
            left_m: jet.comes_in.then(|| route.length_m() - here.distance_m),
            gone_by: !jet.comes_in && here.distance_m > corner_m(route) - 4.0,
        })
    }

    /// The signal for now; `last` is the one being given.
    pub fn signal(&self, last: Act) -> Act {
        let still = self.speed_mps < 0.4;
        if self.gone_by {
            return Act::Salute;
        }
        if let Some(left) = self.left_m {
            if left > NEAR_M {
                return Act::ThisBay;
            }
            let v = self.speed_mps;
            let stop = 0.4 + v * REACTS_S + v * v / (2.0 * BRAKE_MPS2);
            if left < stop.min(9.0) || (last == Act::Stop && left < 2.5) {
                return Act::Stop;
            }
        }
        let limit = |(from, until): (f64, f64), on: bool| if on { until } else { from };
        let turns = matches!(last, Act::TurnLeft | Act::TurnRight);
        let lost = self.right_m.abs() > limit(LOST_M, last == Act::Stop || turns);
        if lost && !still && self.right_m.abs() > LOST_M.0.min(limit(LOST_M, last == Act::Stop)) {
            return Act::Stop;
        }
        if self.speed_mps > self.advised_mps + limit(FAST_MPS, last == Act::SlowDown) {
            return Act::SlowDown;
        }
        if self.turn_rad.abs() > limit(TURN_RAD, turns) {
            return if self.turn_rad > 0.0 {
                Act::TurnRight
            } else {
                Act::TurnLeft
            };
        }
        Act::ComeAhead
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: Seen = Seen {
        speed_mps: 4.0,
        advised_mps: 4.0,
        right_m: 0.3,
        turn_rad: 0.0,
        left_m: None,
        gone_by: false,
    };

    #[test]
    fn each_place_has_its_signal() {
        let s = |seen: Seen| seen.signal(Act::ComeAhead);
        assert_eq!(s(GOOD), Act::ComeAhead);
        assert_eq!(
            s(Seen {
                turn_rad: 0.5,
                ..GOOD
            }),
            Act::TurnRight
        );
        assert_eq!(
            s(Seen {
                turn_rad: -0.5,
                ..GOOD
            }),
            Act::TurnLeft
        );
        assert_eq!(
            s(Seen {
                speed_mps: 7.0,
                ..GOOD
            }),
            Act::SlowDown
        );
        assert_eq!(
            s(Seen {
                right_m: -6.0,
                ..GOOD
            }),
            Act::Stop
        );
        assert_eq!(
            s(Seen {
                gone_by: true,
                ..GOOD
            }),
            Act::Salute
        );
    }

    #[test]
    fn a_jet_off_its_line_is_stopped_and_then_shown_the_way_back() {
        let off = Seen {
            right_m: 6.0,
            turn_rad: -0.5,
            ..GOOD
        };
        assert_eq!(off.signal(Act::ComeAhead), Act::Stop);
        let stands = Seen {
            speed_mps: 0.0,
            ..off
        };
        assert_eq!(stands.signal(Act::Stop), Act::TurnLeft);
        // It may roll back to the line without being stopped at once.
        let back = Seen {
            right_m: 4.5,
            ..off
        };
        assert_eq!(back.signal(Act::TurnLeft), Act::TurnLeft);
        assert_eq!(back.signal(Act::Stop), Act::Stop, "still rolls away");
    }

    #[test]
    fn a_jet_that_comes_in_is_called_waved_on_and_stopped_on_the_bar() {
        let at = |left: f64, speed: f64| Seen {
            left_m: Some(left),
            speed_mps: speed,
            advised_mps: 2.0,
            ..GOOD
        };
        assert_eq!(at(400.0, 8.0).signal(Act::Idle), Act::ThisBay);
        assert_eq!(at(60.0, 3.0).signal(Act::ThisBay), Act::ComeAhead);
        assert_eq!(at(20.0, 6.0).signal(Act::ComeAhead), Act::SlowDown);
        assert_eq!(at(3.0, 2.0).signal(Act::ComeAhead), Act::Stop);
        assert_eq!(at(6.0, 1.5).signal(Act::ComeAhead), Act::ComeAhead);
        assert_eq!(at(0.8, 0.0).signal(Act::Stop), Act::Stop);
        // Too short: on again.
        assert_eq!(at(3.0, 0.0).signal(Act::Stop), Act::ComeAhead);
    }

    #[test]
    fn signals_do_not_flicker() {
        let fast = Seen {
            speed_mps: 5.5,
            ..GOOD
        };
        assert_eq!(fast.signal(Act::ComeAhead), Act::ComeAhead);
        assert_eq!(fast.signal(Act::SlowDown), Act::SlowDown);
        let bend = Seen {
            turn_rad: 0.18,
            ..GOOD
        };
        assert_eq!(bend.signal(Act::ComeAhead), Act::ComeAhead);
        assert_eq!(bend.signal(Act::TurnRight), Act::TurnRight);
    }
}
