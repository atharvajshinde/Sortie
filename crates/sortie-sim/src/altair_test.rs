//! What the fictional XF-15 can do, measured beside the F-15C and the F-22A.
//! `cargo test -p sortie-sim altair -- --nocapture` prints the table.

use glam::DVec3;

use crate::aircraft::{AircraftSpec, AircraftState, ControlInputs, step_aircraft, test_jets};
use crate::flight_test::{FlightTestReport, run_flight_tests};
use crate::{GRAVITY_MPS2, SIM_DT_S, frames};

fn step(spec: &AircraftSpec, st: &mut AircraftState, inputs: &ControlInputs) {
    let fuel_kg = st.fuel_kg;
    step_aircraft(spec, st, inputs, DVec3::ZERO, &|_, _| -9000.0, SIM_DT_S);
    st.fuel_kg = fuel_kg;
}

fn level(st: &AircraftState, alt_m: f64) -> ControlInputs {
    let sink = ((alt_m - st.altitude_m()) * 0.25).clamp(-15.0, 15.0) - st.climb_rate_mps();
    ControlInputs {
        pitch: (sink * 0.04).clamp(-0.35, 0.35),
        roll: (-st.euler_rad().2 * 0.8).clamp(-0.3, 0.3),
        throttle: 1.0,
        ..ControlInputs::default()
    }
}

/// Mach number held level at this height with half the fuel.
fn top_mach(spec: &AircraftSpec, alt_m: f64) -> f64 {
    let start = DVec3::new(0.0, 0.0, -alt_m);
    let mps = 0.8 * spec.targets.max_speed_12km_mps;
    let mut st = AircraftState::airborne(spec, start, 0.0, mps, 0.5, 1.0);
    for _ in 0..(200.0 / SIM_DT_S) as usize {
        let inputs = level(&st, alt_m);
        step(spec, &mut st, &inputs);
    }
    if (st.altitude_m() - alt_m).abs() < 100.0 {
        st.mach
    } else {
        0.0
    }
}

/// Seconds from 150 m/s to Mach 1.1, level at 6 km.
fn dash_s(spec: &AircraftSpec) -> f64 {
    let start = DVec3::new(0.0, 0.0, -6000.0);
    let mut st = AircraftState::airborne(spec, start, 0.0, 150.0, 0.5, 1.0);
    let mut t = 0.0;
    while st.mach < 1.1 {
        let inputs = level(&st, 6000.0);
        step(spec, &mut st, &inputs);
        t += SIM_DT_S;
        assert!(t < 200.0);
    }
    t
}

/// The best rate of roll in deg/s in two seconds of full stick.
fn roll_deg_s(spec: &AircraftSpec, mps: f64) -> f64 {
    let start = DVec3::new(0.0, 0.0, -3000.0);
    let mut st = AircraftState::airborne(spec, start, 0.0, mps, 0.5, 1.0);
    let mut most = 0.0_f64;
    for i in 0..360 {
        let inputs = ControlInputs {
            roll: if i > 120 { 1.0 } else { 0.0 },
            throttle: 1.0,
            ..ControlInputs::default()
        };
        step(spec, &mut st, &inputs);
        most = most.max(st.omega_body_rad_s.x);
    }
    most.to_degrees()
}

/// How far the nose has moved, in degrees, a second and a half after full
/// stick or pedal at `mps`, and how far the wings have rolled.
fn moved_deg(spec: &AircraftSpec, mps: f64, stick: [f64; 3]) -> f64 {
    let start = DVec3::new(0.0, 0.0, -2000.0);
    let mut st = AircraftState::airborne(spec, start, 0.0, mps, 0.5, 1.0);
    for _ in 0..120 {
        let inputs = level(&st, 2000.0);
        step(spec, &mut st, &inputs);
    }
    let from = st.att;
    for _ in 0..180 {
        let inputs = ControlInputs {
            pitch: stick[0],
            roll: stick[1],
            yaw: stick[2],
            throttle: 1.0,
            ..ControlInputs::default()
        };
        step(spec, &mut st, &inputs);
    }
    if stick[1] > 0.0 {
        return (st.euler_rad().2 - frames::euler_from_quat_ned(from).2)
            .to_degrees()
            .rem_euclid(360.0);
    }
    (from * DVec3::X)
        .angle_between(st.att * DVec3::X)
        .to_degrees()
}

/// Metres from touchdown at 72 m/s to a stop, brakes and airbrake out.
fn landing_roll_m(spec: &AircraftSpec) -> f64 {
    let mut st = AircraftState::on_runway(spec, 0.0, 0.0, 0.0, 0.0, 0.2);
    st.vel_ned_mps = DVec3::X * 72.0;
    for _ in 0..120 * 60 {
        let inputs = ControlInputs {
            throttle: 0.0,
            airbrake: 1.0,
            gear_down: true,
            brake_l: 1.0,
            brake_r: 1.0,
            ..ControlInputs::default()
        };
        step_aircraft(spec, &mut st, &inputs, DVec3::ZERO, &|_, _| 0.0, SIM_DT_S);
        assert!(!st.gear.crashed);
        if st.vel_ned_mps.length() < 0.5 {
            return st.pos_ned_m.x;
        }
    }
    panic!("never stopped");
}

struct Card {
    report: FlightTestReport,
    /// Height in km and Mach number, the best of several heights.
    best: (f64, f64),
    dash_s: f64,
    roll: f64,
    /// Pitch, roll and yaw in degrees at 90 m/s.
    slow: [f64; 3],
    landing_m: f64,
    thrust_to_weight: f64,
}

fn card(spec: &AircraftSpec) -> Card {
    let best = [11.0, 13.0, 15.0, 17.0, 19.0]
        .map(|km| (km, top_mach(spec, km * 1000.0)))
        .into_iter()
        .fold((0.0, 0.0), |a, b| if b.1 > a.1 { b } else { a });
    Card {
        report: run_flight_tests(spec),
        best,
        dash_s: dash_s(spec),
        roll: roll_deg_s(spec, 250.0),
        slow: [
            moved_deg(spec, 90.0, [1.0, 0.0, 0.0]),
            moved_deg(spec, 90.0, [0.0, 1.0, 0.0]),
            moved_deg(spec, 90.0, [0.0, 0.0, 1.0]),
        ],
        landing_m: landing_roll_m(spec),
        thrust_to_weight: spec.engine.ab_thrust_sl_n / (spec.combat_mass_kg() * GRAVITY_MPS2),
    }
}

#[test]
fn the_altair_is_the_quickest_fastest_and_most_agile_jet() {
    let jets = test_jets();
    let cards: Vec<Card> = std::thread::scope(|s| {
        let runs: Vec<_> = jets.iter().map(|j| s.spawn(|| card(j))).collect();
        let join = |r: std::thread::ScopedJoinHandle<'_, Card>| r.join().expect("flown");
        runs.into_iter().map(join).collect()
    });
    for (j, c) in jets.iter().zip(&cards) {
        let r = &c.report;
        eprintln!(
            "{}: T/W {:.2}; sea level {:.0} m/s M {:.2}; 12 km {:.0} m/s M {:.2}; best M {:.2} at {} km; \
             climb {:.0} m/s; 150 m/s to M 1.1 {:.1} s; stall {:.1} m/s; take-off {:.0} m; landing {:.0} m; \
             turn {:.1} deg/s; roll {:.0} deg/s; 1.5 s at 90 m/s: pitch {:.0}, roll {:.0}, yaw {:.0} deg",
            j.id,
            c.thrust_to_weight,
            r.max_speed_sl_mps,
            r.max_mach_sl,
            r.max_speed_12km_mps,
            r.max_mach_12km,
            c.best.1,
            c.best.0,
            r.climb_rate_sl_mps,
            c.dash_s,
            r.stall_speed_clean_sl_mps,
            r.takeoff_roll_sl_m,
            c.landing_m,
            r.sustained_turn_sl_deg_s,
            c.roll,
            c.slow[0],
            c.slow[1],
            c.slow[2],
        );
    }
    let (altair, others) = cards.split_last().expect("jets");
    for (jet, o) in jets.iter().zip(others) {
        assert!(altair.report.max_speed_sl_mps > o.report.max_speed_sl_mps);
        assert!(altair.best.1 > o.best.1);
        assert!(altair.report.climb_rate_sl_mps > o.report.climb_rate_sl_mps);
        assert!(altair.dash_s < o.dash_s);
        // At this speed 9 g is the limit of all the strong ones, 17.5 deg/s.
        let turns = [altair, o].map(|c| c.report.sustained_turn_sl_deg_s);
        assert!(turns[0] > turns[1] - 0.3, "{turns:?} deg/s");
        assert!(altair.roll > o.roll);
        for (mine, theirs) in altair.slow.iter().zip(o.slow) {
            // Clearly better than the two it is measured against. The F-16C
            // rolls almost as well when slow.
            let clear = matches!(jet.id.as_str(), "f15c" | "f22a");
            let least = if clear { 1.1 } else { 1.0 };
            assert!(
                *mine > least * theirs,
                "{}: {mine:.0} against {theirs:.0} deg",
                jet.id
            );
        }
    }
}
