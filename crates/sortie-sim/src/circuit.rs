//! A pilot who takes off, flies once round the airfield and lands, with the
//! controls that a player has. For demonstrations and for tests of a whole
//! trip; it knows nothing of wind beyond what it sees of its track.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use glam::DVec2;

use crate::aircraft::{AircraftSpec, AircraftState, ControlInputs};
use crate::airfield::RunwayEnd;
use crate::gear::Pavement;

/// Height of the circuit above the runway, metres, and its speed, m/s.
const HEIGHT_M: f64 = 450.0;
const CIRCUIT_MPS: f64 = 135.0;
/// Speed on the approach, m/s (estimated: a little above that of the types).
pub(crate) const APPROACH_MPS: f64 = 80.0;
/// Bank in turns, radians, and the height from which on it turns, metres.
const BANK_RAD: f64 = 0.75;
const TURN_ABOVE_M: f64 = 250.0;
/// Way along the runway's line from its middle where it turns downwind and
/// back to the runway, metres.
const CROSSWIND_M: f64 = 3_000.0;
const BASE_M: f64 = 7_500.0;
/// Descent on the approach, and where its line meets the runway: this far
/// behind the threshold.
const GLIDE: f64 = 0.0524;
const AIM_BEHIND_M: f64 = 250.0;

/// Where in the circuit it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leg {
    /// On the runway and up to a safe height.
    TakeOff,
    /// Straight on, then round and along the runway the other way.
    Downwind,
    /// Round again, down and onto the runway.
    Approach,
    /// Brakes on the runway.
    Landed,
}

/// The pilot.
#[derive(Debug, Clone, Copy)]
pub struct Circuit {
    leg: Leg,
    /// 1 for a circuit to the right.
    side: f64,
    end: RunwayEnd,
}

impl Circuit {
    /// Round the field on the side away from its base, which lies to the
    /// right of the runway's heading.
    pub fn new(end: RunwayEnd) -> Self {
        Self {
            leg: Leg::TakeOff,
            side: match end {
                RunwayEnd::Near => -1.0,
                RunwayEnd::Far => 1.0,
            },
            end,
        }
    }

    /// Only the landing, for a jet that comes from anywhere before the runway.
    pub fn landing(end: RunwayEnd) -> Self {
        Self {
            leg: Leg::Approach,
            ..Self::new(end)
        }
    }

    /// Where it is.
    pub fn leg(&self) -> Leg {
        self.leg
    }

    /// The controls for now. `elevation_m` is the runway's.
    pub fn fly(
        &mut self,
        spec: &AircraftSpec,
        field: &Pavement,
        elevation_m: f64,
        st: &AircraftState,
    ) -> ControlInputs {
        let heading = self.end.heading_rad(field);
        let (sin, cos) = heading.sin_cos();
        let at = st.render_pos_m();
        let from = DVec2::new(at.x, at.z) - DVec2::from(field.centre_m);
        // Along the take-off and to its right.
        let along = from.x * sin - from.y * cos;
        let right = from.x * cos + from.y * sin;
        let height = at.y - elevation_m;
        let wheels = st.gear.weight_on_wheels;
        self.leg = match self.leg {
            Leg::TakeOff if height > TURN_ABOVE_M && along > CROSSWIND_M => Leg::Downwind,
            Leg::Downwind if along < -BASE_M => Leg::Approach,
            Leg::Approach if wheels => Leg::Landed,
            leg => leg,
        };
        let (yaw_now, pitch, _) = st.euler_rad();
        match self.leg {
            Leg::TakeOff if height < 40.0 => {
                let rotate = st.tas_mps > spec.targets.rotate_speed_mps;
                let nose = 0.20 - pitch;
                let off = turned(heading - yaw_now);
                ControlInputs {
                    pitch: if rotate || !wheels {
                        (nose * 5.0).clamp(-0.2, 0.6)
                    } else {
                        0.0
                    },
                    roll: if wheels { 0.0 } else { level(st, 0.0) },
                    yaw: if wheels {
                        (off * 5.0 - st.omega_body_rad_s.z * 2.0 - right * 0.01).clamp(-1.0, 1.0)
                    } else {
                        0.0
                    },
                    throttle: 1.0,
                    gear_down: height < 15.0,
                    ..ControlInputs::default()
                }
            }
            Leg::TakeOff => self.cruise(spec, st, heading - right * 0.0006, height, false),
            Leg::Downwind => {
                // Abeam of the runway at two turning circles.
                let want = heading + PI;
                let left = turned(want - yaw_now);
                // Round on the outer side: the long way is never taken.
                let want = if left.abs() > 2.6 {
                    yaw_now + self.side * FRAC_PI_2
                } else {
                    want
                };
                self.cruise(spec, st, want, height, false)
            }
            Leg::Approach => {
                let left = turned(heading - yaw_now);
                if left.abs() > 2.6 {
                    return self.cruise(spec, st, yaw_now + self.side * FRAC_PI_2, height, true);
                }
                let threshold = -field.half_length_m + AIM_BEHIND_M;
                if along > threshold - 2_500.0 && right.abs() < 60.0 {
                    return land(spec, st, right, heading);
                }
                let back = (right * 0.0014).clamp(-0.7, 0.7);
                let glide = (threshold - along) * GLIDE;
                let mut c = self.cruise(spec, st, heading - back, height, true);
                let sink = (glide.min(HEIGHT_M) - height) * 0.10;
                let slope = if glide < HEIGHT_M {
                    -GLIDE * st.tas_mps
                } else {
                    0.0
                };
                let climb = (slope + sink).clamp(-9.0, 5.0);
                c.pitch = ((climb - st.climb_rate_mps()) * 0.05).clamp(-0.3, 0.5);
                c
            }
            Leg::Landed => land(spec, st, right, heading),
        }
    }

    /// Level at the circuit's height towards a heading; `slow` with the gear
    /// down.
    fn cruise(
        &self,
        spec: &AircraftSpec,
        st: &AircraftState,
        heading: f64,
        height: f64,
        slow: bool,
    ) -> ControlInputs {
        let off = turned(heading - st.euler_rad().0);
        let bank = (off * 1.4).clamp(-BANK_RAD, BANK_RAD);
        let climb = ((HEIGHT_M - height) * 0.12).clamp(-8.0, 18.0);
        let speed = if slow {
            APPROACH_MPS + 6.0
        } else {
            CIRCUIT_MPS
        };
        let fast = st.tas_mps - speed;
        ControlInputs {
            // A banked wing has to pull more to hold its height.
            pitch: ((climb - st.climb_rate_mps()) * 0.05 + 0.12 * (1.0 / bank.cos() - 1.0))
                .clamp(-0.3, 0.6),
            roll: level(st, bank),
            throttle: lever(spec, (0.42 - fast * 0.03).min(0.9)),
            gear_down: slow && st.tas_mps < 130.0,
            airbrake: if fast > 15.0 { 1.0 } else { 0.0 },
            ..ControlInputs::default()
        }
    }
}

/// Lever for a thrust that was tuned with full dry thrust at 0.95 for engines
/// without afterburner, which now have it at the end of the lever's way.
fn lever(spec: &AircraftSpec, tuned: f64) -> f64 {
    let way = if spec.engine.has_afterburner() {
        1.0
    } else {
        spec.engine.mil_detent / 0.95
    };
    (tuned * way).clamp(0.0, 1.0)
}

/// An angle as the shorter way round, `-PI..PI`.
fn turned(a: f64) -> f64 {
    (a + PI).rem_euclid(TAU) - PI
}

/// Rolls to a bank.
fn level(st: &AircraftState, bank_rad: f64) -> f64 {
    ((bank_rad - st.euler_rad().2) * 1.2).clamp(-0.5, 0.5)
}

/// Lands a jet on a runway with this heading and brakes to a stop, from an
/// approach with the gear down. `right_m` is how far it is to the right of
/// the centre line.
pub(crate) fn land(
    spec: &AircraftSpec,
    st: &AircraftState,
    right_m: f64,
    heading_rad: f64,
) -> ControlInputs {
    let agl = st.agl_m;
    let (sin, cos) = heading_rad.sin_cos();
    let wheels = st.gear.weight_on_wheels;
    let drifts = st.vel_ned_mps.y * cos - st.vel_ned_mps.x * sin;
    let bank = (-(right_m * 0.012 + drifts * 0.06) * 0.9).clamp(-0.35, 0.35);
    let sink = if agl < 14.0 { 1.2 } else { 4.2 };
    let vs_err = -sink - st.climb_rate_mps();
    let base = ControlInputs {
        gear_down: true,
        ..ControlInputs::default()
    };
    if wheels {
        let off = (st.euler_rad().0 - heading_rad).sin();
        return ControlInputs {
            yaw: (-off * 5.0 - st.omega_body_rad_s.z * 2.0 - right_m * 0.01).clamp(-1.0, 1.0),
            throttle: 0.0,
            airbrake: 1.0,
            brake_l: 0.7,
            brake_r: 0.7,
            ..base
        };
    }
    ControlInputs {
        pitch: (vs_err * 0.12).clamp(-0.4, 0.6),
        roll: level(st, bank),
        throttle: if agl < 5.0 {
            0.0
        } else {
            lever(spec, 0.45 + (APPROACH_MPS - st.tas_mps) * 0.04)
        },
        ..base
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SIM_DT_S;
    use crate::aircraft::test_jets;
    use crate::airfield::{Exit, arrival_route, parking_spot, taxi_route};
    use crate::combat::{CombatWorld, PlayerCombatCommands};
    use crate::taxi_driver::drive;

    /// Stand, runway, once round, runway, stand.
    fn trip(jet: &AircraftSpec, end: RunwayEnd) {
        let field = Pavement {
            centre_m: [9840.0, 7680.0],
            heading_rad: 340f64.to_radians(),
            half_length_m: 1500.0,
            half_width_m: 22.5,
            layout: Default::default(),
        };
        let Some(spot) = parking_spot(&field, jet.aero.wingspan_m) else {
            return;
        };
        let out = taxi_route(&field, &spot, end);
        let [x, z] = spot.ground_m;
        let st = AircraftState::on_runway(jet, x, z, 0.0, spot.heading_rad, 0.6);
        let mut w = CombatWorld::new(jet.clone(), st, 5);
        w.set_airfields(vec![field]);
        let none = PlayerCombatCommands::default();
        let mut pilot = Circuit::new(end);
        let (mut back, mut lined_up, mut legs) = (None, false, Vec::new());
        let mut sank = 0.0;
        let most_s = 900.0;
        for i in 0..(most_s / SIM_DT_S) as usize {
            let st = w.player().state;
            let speed = st.vel_ned_mps.length();
            let inputs = if let Some(route) = &back {
                drive(jet, &st, route)
            } else if lined_up {
                let c = pilot.fly(jet, &field, 0.0, &st);
                if legs.last() != Some(&pilot.leg()) {
                    legs.push(pilot.leg());
                }
                if pilot.leg() == Leg::Landed && speed < 14.0 {
                    let at = st.render_pos_m();
                    let (_, along) = field.runway_space(at.x, at.z);
                    let sign = if end == RunwayEnd::Near { 1.0 } else { -1.0 };
                    let exit = if along * sign < -70.0 {
                        Exit::Middle
                    } else {
                        Exit::Last
                    };
                    back = Some(arrival_route(&field, &spot, end, exit));
                }
                c
            } else {
                let c = drive(jet, &st, &out);
                lined_up = c.brake_l >= 1.0 && speed < 0.05 && i > 2_400;
                c
            };
            if !st.gear.weight_on_wheels {
                sank = -st.climb_rate_mps();
            }
            let hits = w.step_tick(&inputs, &none, &|_, _| 0.0, SIM_DT_S).impacts;
            assert!(hits.is_empty(), "{} hits {hits:?}", jet.id);
            let now = &w.player().state;
            assert!(!now.gear.crashed, "{} {end:?} crashed: {legs:?}", jet.id);
            assert!(
                !now.gear.weight_on_wheels || sank < 3.5,
                "{}: {sank}",
                jet.id
            );
            if back.is_some() && inputs.brake_l >= 1.0 && speed < 0.05 {
                let at = now.render_pos_m();
                let gap = DVec2::new(at.x, at.z).distance(DVec2::from(spot.ground_m));
                assert!(
                    gap < 4.5,
                    "{} stands {gap:.1} m from its place, {:?} {:?}",
                    jet.id,
                    field.runway_space(at.x, at.z),
                    back.as_ref().and_then(|r| r.nearest(at.x, at.z))
                );
                assert_eq!(
                    legs,
                    [Leg::TakeOff, Leg::Downwind, Leg::Approach, Leg::Landed]
                );
                return;
            }
        }
        let at = w.player().state.render_pos_m();
        panic!("{} {end:?} never came back: {legs:?} at {at}", jet.id);
    }

    #[test]
    fn every_jet_makes_a_whole_trip() {
        let jets = test_jets();
        std::thread::scope(|s| {
            for jet in &jets {
                for end in [RunwayEnd::Near, RunwayEnd::Far] {
                    s.spawn(move || trip(jet, end));
                }
            }
        });
    }
}
