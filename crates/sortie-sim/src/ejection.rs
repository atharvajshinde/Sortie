//! The ejection seat: who lives, and what the empty jet does.
//!
//! The figures are those published for the ACES II, the seat of the F-15, F-16
//! and F-22: it works from a standstill on the ground up to 600 knots, and
//! needs more height the steeper the jet dives and the farther it is rolled.
//! The F/A-18C and F-35A have Martin-Baker seats of the same class; that these
//! need the same height is an estimate.

use glam::DVec3;

use crate::aircraft::{AircraftState, ControlInputs};
use crate::fbw::FbwMode;

/// Fastest the seat is made for, m/s of equivalent airspeed (600 knots).
pub const FASTEST_MPS: f64 = 308.7;
/// The canopy goes first, and the seat fires this long after it, seconds.
pub const SEAT_FIRES_S: f64 = 0.16;
/// Push of the seat, m/s2 (12 G, as published for the ACES II).
pub const SEAT_MPS2: f64 = 118.0;
/// Height lost upside down, metres (150 ft at 150 knots).
const INVERTED_M: f64 = 45.7;
/// Seconds of sinking to make up for: at rest, for each m/s, and for the nose
/// straight down. Fitted to the published table; [`needed_height_m`] is within
/// 10% of it.
const SINK_S: f64 = 0.54;
const SINK_S_PER_MPS: f64 = 0.002_5;
const SINK_S_DIVING: f64 = 0.40;

/// How an ejection ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The parachute opened in time.
    Lived,
    /// The ground came first.
    TooLow,
    /// The air was too fast for the seat.
    TooFast,
}

/// An ejection that has happened.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ejection {
    /// Whether the pilot lives.
    pub verdict: Verdict,
    /// Where the throttle was left.
    pub throttle: f64,
    /// Where the gear lever was left.
    pub gear_down: bool,
    /// The control law that was on.
    pub fbw_mode: FbwMode,
}

/// Height above the ground that the seat needs, metres.
pub fn needed_height_m(state: &AircraftState) -> f64 {
    let up = (state.att * DVec3::NEG_Z).z;
    // Rolled up to 60 degrees costs nothing: the seat steers itself upright.
    let rolled = ((0.5 + up) / 1.5).max(0.0);
    let nose_down = (state.att * DVec3::X).z.max(0.0);
    let sink_mps = state.vel_ned_mps.z.max(0.0);
    let lost_s = SINK_S + SINK_S_PER_MPS * state.tas_mps + SINK_S_DIVING * nose_down;
    INVERTED_M * rolled + sink_mps * lost_s
}

/// Equivalent airspeed, m/s: what the air does to a body.
pub(crate) fn equivalent_mps(state: &AircraftState) -> f64 {
    let air = crate::atmosphere::AtmosphereSample::at_altitude(state.altitude_m());
    state.tas_mps * (air.density_kg_m3 / 1.225).sqrt()
}

impl Ejection {
    /// Fires the seat now.
    pub fn from_jet(state: &AircraftState, inputs: &ControlInputs) -> Self {
        let verdict = if equivalent_mps(state) > FASTEST_MPS {
            Verdict::TooFast
        } else if state.agl_m < needed_height_m(state) {
            Verdict::TooLow
        } else {
            Verdict::Lived
        };
        Self {
            verdict,
            throttle: inputs.throttle,
            gear_down: inputs.gear_down,
            fbw_mode: inputs.fbw_mode,
        }
    }

    /// The controls of the empty jet: as the pilot let go of them.
    pub fn left_controls(&self) -> ControlInputs {
        ControlInputs {
            throttle: self.throttle,
            gear_down: self.gear_down,
            fbw_mode: self.fbw_mode,
            ..ControlInputs::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aircraft::{step_aircraft, test_jets};
    use crate::frames::quat_from_euler_ned;

    const KNOT: f64 = 0.514_444;
    const FOOT: f64 = 0.304_8;

    fn jet(pitch_deg: f64, roll_deg: f64, knots: f64, fpm: f64) -> AircraftState {
        let spec = &test_jets()[0];
        let at = DVec3::new(0.0, 0.0, -2_000.0);
        let mut s = AircraftState::airborne(spec, at, 0.0, knots * KNOT, 0.5, 0.7);
        s.att = quat_from_euler_ned(0.0, pitch_deg.to_radians(), roll_deg.to_radians());
        let along = quat_from_euler_ned(0.0, pitch_deg.to_radians(), 0.0) * DVec3::X;
        s.vel_ned_mps = along * knots * KNOT + DVec3::Z * fpm * FOOT / 60.0;
        s
    }

    #[test]
    fn the_seat_needs_the_published_heights() {
        // Pitch and roll in degrees, knots, sink in ft/min and the height in ft
        // published for the ACES II.
        for (pitch, roll, knots, fpm, feet) in [
            (0.0, 60.0, 120.0, 0.0, 0.0),
            (0.0, 180.0, 150.0, 0.0, 150.0),
            (0.0, 0.0, 150.0, 10_000.0, 116.0),
            (-60.0, 0.0, 200.0, 0.0, 335.0),
            (-30.0, 0.0, 450.0, 0.0, 497.0),
            (-60.0, 60.0, 200.0, 0.0, 361.0),
            (-45.0, 180.0, 250.0, 0.0, 467.0),
        ] {
            let needs = needed_height_m(&jet(pitch, roll, knots, fpm)) / FOOT;
            let off = needs - feet;
            assert!(
                off.abs() <= 0.10 * feet + 1.0,
                "{pitch}/{roll}: {needs:.0} ft, published {feet}"
            );
        }
    }

    #[test]
    fn who_lives() {
        let hands = ControlInputs::default();
        let at = |mut s: AircraftState, agl_m: f64| {
            s.agl_m = agl_m;
            Ejection::from_jet(&s, &hands).verdict
        };
        // Standing on the runway.
        assert_eq!(at(jet(0.0, 0.0, 0.0, 0.0), 2.0), Verdict::Lived);
        assert_eq!(at(jet(0.0, 0.0, 300.0, 0.0), 30.0), Verdict::Lived);
        assert_eq!(at(jet(-45.0, 0.0, 400.0, 0.0), 60.0), Verdict::TooLow);
        assert_eq!(at(jet(0.0, 180.0, 300.0, 0.0), 30.0), Verdict::TooLow);
        assert_eq!(at(jet(0.0, 0.0, 720.0, 0.0), 2_000.0), Verdict::TooFast);
    }

    #[test]
    fn the_empty_jet_flies_on_and_nobody_leaves_twice() {
        for spec in test_jets() {
            let at = DVec3::new(0.0, 0.0, -1_500.0);
            let mut s = AircraftState::airborne(&spec, at, 0.0, 200.0, 0.5, 0.7);
            let mut pull = ControlInputs {
                eject: true,
                pitch: 1.0,
                throttle: 0.7,
                ..ControlInputs::default()
            };
            step_aircraft(
                &spec,
                &mut s,
                &pull,
                DVec3::ZERO,
                &|_, _| 0.0,
                crate::SIM_DT_S,
            );
            let first = s.ejection.expect("out");
            assert_eq!(first.verdict, Verdict::Lived);
            pull.throttle = 0.0;
            for _ in 0..240 {
                step_aircraft(
                    &spec,
                    &mut s,
                    &pull,
                    DVec3::ZERO,
                    &|_, _| 0.0,
                    crate::SIM_DT_S,
                );
            }
            // Nobody holds the stick that was pulled.
            assert!((s.nz_g - 1.0).abs() < 0.4, "{}: {:.1} G", spec.id, s.nz_g);
            assert_eq!(s.ejection, Some(first));
            assert!(s.engine.n2 > 0.75, "{}: {:.2}", spec.id, s.engine.n2);
        }
    }
}
