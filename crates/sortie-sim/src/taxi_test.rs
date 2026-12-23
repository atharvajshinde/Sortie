//! Steering on the ground, for every jet.

use glam::DVec3;

use crate::SIM_DT_S;
use crate::aircraft::{AircraftSpec, AircraftState, ControlInputs, step_aircraft, test_jets};

/// A jet that rolls at `speed_mps` with full right pedal for six seconds:
/// its last state, its greatest bank and its rate of turn, in degrees.
fn full_pedal(spec: &AircraftSpec, speed_mps: f64) -> (AircraftState, f64, f64) {
    let mut st = AircraftState::on_runway(spec, 0.0, 0.0, 0.0, 0.0, 0.5);
    let step = |st: &mut AircraftState, yaw: f64| {
        let now = st.vel_ned_mps.length();
        let inputs = ControlInputs {
            yaw,
            gear_down: true,
            throttle: ((speed_mps - now) * 0.3).clamp(0.0, 1.0),
            ..ControlInputs::default()
        };
        step_aircraft(spec, st, &inputs, DVec3::ZERO, &|_, _| 0.0, SIM_DT_S);
    };
    for _ in 0..120 {
        step(&mut st, 0.0);
    }
    st.vel_ned_mps = st.att * DVec3::X * speed_mps;
    let (mut bank, mut rate) = (0.0_f64, 0.0_f64);
    for _ in 0..720 {
        step(&mut st, 1.0);
        bank = bank.max(st.euler_rad().2.abs());
        rate = rate.max(st.omega_body_rad_s.z);
    }
    (st, bank.to_degrees(), rate.to_degrees())
}

/// The steering before there was any for taxiing.
fn run_steer_rad(spec: &AircraftSpec, speed_mps: f64) -> f64 {
    spec.gear.max_steer_rad / (1.0 + (speed_mps / 28.0).powi(2)).min(1.0 / 0.12)
}

#[test]
fn full_pedal_does_not_tip_a_taxiing_jet_over() {
    for spec in test_jets() {
        for speed in [2.0, 5.0, 7.0, 10.0, 15.0] {
            let (st, bank, rate) = full_pedal(&spec, speed);
            println!("{} {speed}: bank {bank:.1}, {rate:.0} deg/s", spec.id);
            assert!(!st.gear.crashed, "{} at {speed} m/s", spec.id);
            assert!(bank < 6.0, "{} at {speed} m/s: {bank:.1}", spec.id);
            assert!(rate > 9.0, "{} at {speed} m/s: {rate:.1}", spec.id);
        }
    }
}

#[test]
fn it_turns_sharply_at_walking_speed_and_as_before_in_a_run() {
    for spec in test_jets() {
        let gear = &spec.gear;
        let wheelbase = gear.nose.contact_body_m[0] - gear.main_l.contact_body_m[0];
        let radius = wheelbase / gear.steer_limit_rad(2.0).tan();
        assert!(radius < 6.5, "{} turns in {radius:.1} m", spec.id);
        assert!(gear.steer_limit_rad(2.0) >= run_steer_rad(&spec, 2.0));
        let mut last = gear.steer_limit_rad(0.0);
        for v in 1..=90 {
            let v = f64::from(v);
            let now = gear.steer_limit_rad(v);
            assert!((now - last).abs() < 0.25, "{} jumps at {v} m/s", spec.id);
            last = now;
            if v >= 35.0 {
                assert!((now - run_steer_rad(&spec, v)).abs() < 1e-9);
            }
        }
    }
}

#[test]
fn the_wheel_turns_slowly_at_a_walk_and_at_once_in_a_run() {
    for spec in test_jets() {
        let after_one_step = |speed: f64| {
            let mut st = AircraftState::on_runway(&spec, 0.0, 0.0, 0.0, 0.0, 0.5);
            st.vel_ned_mps = DVec3::X * speed;
            let inputs = ControlInputs {
                yaw: 1.0,
                gear_down: true,
                ..ControlInputs::default()
            };
            step_aircraft(&spec, &mut st, &inputs, DVec3::ZERO, &|_, _| 0.0, SIM_DT_S);
            st.gear.steer_rad / spec.gear.steer_limit_rad(speed)
        };
        assert!(after_one_step(2.0) < 0.02);
        assert!(after_one_step(70.0) > 0.999);
    }
}
