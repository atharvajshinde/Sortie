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
    for spec in &test_jets() {
        for speed in [2.0, 5.0, 7.0, 10.0, 15.0] {
            let (st, bank, rate) = full_pedal(spec, speed);
            assert!(!st.gear.crashed, "{} at {speed} m/s", spec.id);
            let most = 6.0;
            assert!(bank < most, "{} at {speed} m/s: {bank:.1}", spec.id);
            let least = 9.0;
            assert!(rate > least, "{} at {speed} m/s: {rate:.1}", spec.id);
        }
    }
}

#[test]
fn it_turns_sharply_at_walking_speed_and_as_before_in_a_run() {
    for spec in &test_jets() {
        let gear = &spec.gear;
        let wheelbase = gear.nose.contact_body_m[0] - gear.main_l.contact_body_m[0];
        let radius = wheelbase / gear.steer_limit_rad(2.0).tan();
        // The line of a taxi route turns in 20 m, and in 7.5 m on a stand.
        let most_m = 6.5;
        assert!(radius < most_m, "{} turns in {radius:.1} m", spec.id);
        assert!(gear.steer_limit_rad(2.0) >= run_steer_rad(spec, 2.0));
        let mut last = gear.steer_limit_rad(0.0);
        for v in 1..=90 {
            let v = f64::from(v);
            let now = gear.steer_limit_rad(v);
            assert!((now - last).abs() < 0.25, "{} jumps at {v} m/s", spec.id);
            last = now;
            if v >= 35.0 {
                assert!((now - run_steer_rad(spec, v)).abs() < 1e-9);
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

/// Rolls with these controls from `speed_mps` for `seconds`: the last state,
/// the way covered, and the greatest dip of the nose in degrees.
fn roll(
    spec: &AircraftSpec,
    speed_mps: f64,
    brake: f64,
    seconds: f64,
) -> (AircraftState, f64, f64) {
    let mut st = AircraftState::on_runway(spec, 0.0, 0.0, 0.0, 0.0, 0.9);
    let inputs = |brake: f64| ControlInputs {
        gear_down: true,
        throttle: 0.0,
        brake_l: brake,
        brake_r: brake,
        ..ControlInputs::default()
    };
    let step = |st: &mut AircraftState, brake: f64| {
        step_aircraft(spec, st, &inputs(brake), DVec3::ZERO, &|_, _| 0.0, SIM_DT_S);
    };
    for _ in 0..240 {
        step(&mut st, 1.0);
    }
    let (from, level) = (st.pos_ned_m, st.euler_rad().1);
    st.vel_ned_mps = st.att * DVec3::X * speed_mps;
    let mut dip = 0.0_f64;
    for _ in 0..(seconds / SIM_DT_S) as usize {
        step(&mut st, brake);
        dip = dip.max(level - st.euler_rad().1);
    }
    (st, st.pos_ned_m.distance(from), dip.to_degrees())
}

#[test]
fn brakes_stop_a_taxiing_jet_within_two_lengths_and_it_stays() {
    for spec in test_jets() {
        let (st, way, dip) = roll(&spec, 10.0, 1.0, 12.0);
        eprintln!(
            "{}: 10 m/s to a stop in {way:.1} m, nose dips {dip:.1} deg",
            spec.id
        );
        // 0.2 to 0.6 G on dry concrete.
        assert!((8.0..26.0).contains(&way), "{}: {way:.1} m", spec.id);
        assert!(st.vel_ned_mps.length() < 0.02, "{} creeps", spec.id);
        assert!((0.2..5.0).contains(&dip), "{}: {dip:.1}", spec.id);
    }
}

#[test]
fn idle_thrust_rolls_a_jet_at_a_taxi_speed() {
    for spec in test_jets() {
        let (after_10, _, _) = roll(&spec, 0.0, 0.0, 10.0);
        let (after_60, _, _) = roll(&spec, 0.0, 0.0, 60.0);
        let [early, late] = [after_10, after_60].map(|s| s.vel_ned_mps.length());
        eprintln!(
            "{}: idle gives {early:.1} m/s after 10 s, {late:.1} after 60 s",
            spec.id
        );
        // It starts by itself or needs a touch of throttle, and does not race.
        assert!(
            early < 4.0 && late < 20.0,
            "{}: {early:.1}, {late:.1}",
            spec.id
        );
    }
}
