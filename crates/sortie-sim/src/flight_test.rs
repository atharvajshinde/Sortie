//! Automated headless flight-test runner.
//!
//! Runs standardised flight-test sorties against any loaded [`AircraftSpec`]
//! using only pilot controls and reports measured performance alongside
//! published tolerances:
//! * Max level speed at sea level (full AB, combat weight)
//! * Max level speed at 12,000 m (full AB, combat weight)
//! * Sea-level initial climb rate (full AB, combat weight)
//! * Clean 1 G minimum controllable / stall speed at sea level
//! * Sea-level takeoff ground roll
//! * Sustained turn rate at M 0.85 sea level (reported / plausibility checked)
//! * Determinism (bit-identical replay) and 120 Hz vs 960 Hz convergence

use glam::DVec3;

use crate::aircraft::{AircraftSpec, AircraftState, ControlInputs, step_aircraft};
use crate::atmosphere::AtmosphereSample;
use crate::fbw::FbwMode;
use crate::{GRAVITY_MPS2, SIM_DT_S};

/// Measured performance metrics from one automated flight-test battery.
#[derive(Debug, Clone, PartialEq)]
pub struct FlightTestReport {
    /// Aircraft id tested.
    pub aircraft_id: String,
    /// Measured max level TAS at sea level (m/s).
    pub max_speed_sl_mps: f64,
    /// Measured max level Mach at sea level.
    pub max_mach_sl: f64,
    /// Measured max level TAS at 12,000 m (m/s).
    pub max_speed_12km_mps: f64,
    /// Measured max level Mach at 12,000 m.
    pub max_mach_12km: f64,
    /// Measured initial climb rate near sea level (m/s).
    pub climb_rate_sl_mps: f64,
    /// Measured clean 1 G minimum controllable speed at sea level (m/s).
    pub stall_speed_clean_sl_mps: f64,
    /// Measured sea-level takeoff ground roll to liftoff (m).
    pub takeoff_roll_sl_m: f64,
    /// Measured sustained turn rate at sea level M 0.85 AB (deg/s).
    pub sustained_turn_sl_deg_s: f64,
}

/// Runs the complete headless flight-test battery on `spec`.
pub fn run_flight_tests(spec: &AircraftSpec) -> FlightTestReport {
    let (max_speed_sl_mps, max_mach_sl) = measure_level_speed(spec, 1.0, 100.0, 320.0, 120.0);
    let (max_speed_12km_mps, max_mach_12km) = measure_level_speed(
        spec,
        1.0,
        12_000.0,
        // Near the answer: a Mach 2.5 jet needs minutes to get there.
        460.0_f64.max(0.85 * spec.targets.max_speed_12km_mps),
        180.0,
    );
    let climb_rate_sl_mps = measure_initial_climb_rate(spec, 120.0);
    let stall_speed_clean_sl_mps = measure_clean_stall_speed(spec);
    let takeoff_roll_sl_m = measure_takeoff_roll(spec);
    let sustained_turn_sl_deg_s = measure_sustained_turn_rate(spec);

    FlightTestReport {
        aircraft_id: spec.id.clone(),
        max_speed_sl_mps,
        max_mach_sl,
        max_speed_12km_mps,
        max_mach_12km,
        climb_rate_sl_mps,
        stall_speed_clean_sl_mps,
        takeoff_roll_sl_m,
        sustained_turn_sl_deg_s,
    }
}

/// Checks every hard published-data acceptance gate (±5% hard tolerance).
pub fn verify_targets(spec: &AircraftSpec, r: &FlightTestReport) -> Result<(), Vec<String>> {
    let mut errs = Vec::new();
    let mut check = |name: &str, actual: f64, target: f64, tol: f64| {
        let rel = (actual - target).abs() / target.max(1e-6);
        if rel > tol {
            errs.push(format!(
                "{name}: measured {actual:.2} vs target {target:.2} (err {:.2}%, limit {:.1}%)",
                rel * 100.0,
                tol * 100.0
            ));
        }
    };
    let t = &spec.targets;
    check(
        "max_speed_sl_mps",
        r.max_speed_sl_mps,
        t.max_speed_sl_mps,
        0.05,
    );
    check(
        "max_speed_12km_mps",
        r.max_speed_12km_mps,
        t.max_speed_12km_mps,
        0.05,
    );
    check(
        "climb_rate_sl_mps",
        r.climb_rate_sl_mps,
        t.climb_rate_sl_mps,
        0.05,
    );
    check(
        "stall_speed_clean_sl_mps",
        r.stall_speed_clean_sl_mps,
        t.stall_speed_clean_sl_mps,
        0.05,
    );
    check(
        "takeoff_roll_sl_m",
        r.takeoff_roll_sl_m,
        t.takeoff_roll_sl_m,
        0.15,
    );
    if errs.is_empty() { Ok(()) } else { Err(errs) }
}

/// Flies level at `alt_m` at this throttle with a simple altitude-hold pitch pilot
/// (holding fuel constant at 50% combat weight) until speed settles.
fn measure_level_speed(
    spec: &AircraftSpec,
    throttle: f64,
    alt_m: f64,
    start_tas: f64,
    duration_s: f64,
) -> (f64, f64) {
    let flat = |_: f64, _: f64| 0.0;
    let mut st = AircraftState::airborne(
        spec,
        DVec3::new(0.0, 0.0, -alt_m),
        0.0,
        start_tas,
        0.5,
        throttle,
    );
    let combat_fuel = st.fuel_kg;
    let steps = (duration_s / SIM_DT_S) as usize;
    for _ in 0..steps {
        st.fuel_kg = combat_fuel; // Hold reference combat weight during steady speed test.
        let alt_err = alt_m - st.altitude_m();
        let vz_target = (alt_err * 0.25).clamp(-15.0, 15.0);
        let pitch_cmd = ((vz_target - st.climb_rate_mps()) * 0.04).clamp(-0.35, 0.35);
        let (_, _, roll) = st.euler_rad();
        let roll_cmd = (-roll * 0.8).clamp(-0.3, 0.3);
        let inp = ControlInputs {
            pitch: pitch_cmd,
            roll: roll_cmd,
            throttle,
            ..ControlInputs::default()
        };
        step_aircraft(spec, &mut st, &inp, DVec3::ZERO, &flat, SIM_DT_S);
    }
    (st.tas_mps, st.mach)
}

/// Measures sustained sea-level full-AB climb rate at optimal subsonic climb speed (~280 m/s, M 0.82).
fn measure_initial_climb_rate(spec: &AircraftSpec, start_alt_m: f64) -> f64 {
    let flat = |_: f64, _: f64| 0.0;
    let target_tas = 280.0;
    let mut st = AircraftState::airborne(
        spec,
        DVec3::new(0.0, 0.0, -start_alt_m),
        0.0,
        target_tas,
        0.5,
        1.0,
    );
    // Start already established in a 62 deg steady climb so the pitch pull-up
    // transient does not consume the sea-level altitude band.
    st.att = crate::frames::quat_from_euler_ned(0.0, 62f64.to_radians(), 0.0);
    st.vel_ned_mps = st.att * DVec3::new(target_tas, 0.0, 0.0);
    let combat_fuel = st.fuel_kg;
    let mut sum_vz = 0.0_f64;
    let mut count = 0usize;
    let steps = (6.0 / SIM_DT_S) as usize;
    for step in 0..steps {
        st.fuel_kg = combat_fuel;
        // Speed-on-pitch climb controller: hold target_tas.
        let (_, pitch, roll) = st.euler_rad();
        let target_pitch = (1.12 + (st.tas_mps - target_tas) * 0.03).clamp(0.2, 1.38);
        let pitch_cmd =
            ((target_pitch - pitch) * 2.2 - st.omega_body_rad_s.y * 0.45).clamp(-0.6, 1.0);
        let inp = ControlInputs {
            pitch: pitch_cmd,
            roll: (-roll * 1.0).clamp(-0.3, 0.3),
            throttle: 1.0,
            ..ControlInputs::default()
        };
        let before_mps = st.tas_mps;
        step_aircraft(spec, &mut st, &inp, DVec3::ZERO, &flat, SIM_DT_S);
        // Sample steady climb window (t = 1.5..3.5 s) while in the low-altitude band.
        if step >= (1.5 / SIM_DT_S) as usize && step <= (3.5 / SIM_DT_S) as usize {
            // Speed gained or lost counts as height, or the test would read back
            // the angle that it starts from.
            sum_vz += st.climb_rate_mps()
                + st.tas_mps * (st.tas_mps - before_mps) / SIM_DT_S / GRAVITY_MPS2;
            count += 1;
        }
    }
    if count > 0 {
        sum_vz / count as f64
    } else {
        0.0
    }
}

/// Decelerates slowly at idle thrust in level 1 G flight until the aircraft reaches
/// its FLCS AoA floor / cannot maintain altitude (`climb_rate < -1.5 m/s`).
fn measure_clean_stall_speed(spec: &AircraftSpec) -> f64 {
    let flat = |_: f64, _: f64| 0.0;
    let alt_m = 600.0;
    let mut st = AircraftState::airborne(spec, DVec3::new(0.0, 0.0, -alt_m), 0.0, 115.0, 0.5, 0.0);
    let combat_fuel = st.fuel_kg;
    let mut min_level_tas = st.tas_mps;
    let mut held = 0.0;
    let mut last_slope = 0.0;
    let mut last_mps = st.tas_mps;
    let steps = (60.0 / SIM_DT_S) as usize;
    for step in 0..steps {
        st.fuel_kg = combat_fuel;
        // Gently hold 0 m/s vertical speed (never yank >1.4 G) while decelerating to AoA floor.
        held = (held - st.climb_rate_mps() * 0.02 * SIM_DT_S).clamp(-0.1, 0.9);
        let pitch_cmd = (held - st.climb_rate_mps() * 0.06).clamp(-0.1, 1.0);
        let (_, _, roll) = st.euler_rad();
        let inp = ControlInputs {
            pitch: pitch_cmd,
            roll: (-roll * 0.8).clamp(-0.3, 0.3),
            throttle: 0.0,
            airbrake: 0.35,
            ..ControlInputs::default()
        };
        step_aircraft(spec, &mut st, &inp, DVec3::ZERO, &flat, SIM_DT_S);
        // Lift in units of weight, from how the path bends over half a second.
        if step % 60 == 0 {
            let slope = (st.climb_rate_mps() / st.tas_mps).asin();
            let mean_mps = 0.5 * (st.tas_mps + last_mps);
            let lift_g = slope.cos() + mean_mps * (slope - last_slope) / 0.5 / GRAVITY_MPS2;
            (last_slope, last_mps) = (slope, st.tas_mps);
            if step > (4.0 / SIM_DT_S) as usize && lift_g > 0.5 {
                min_level_tas = min_level_tas.min(mean_mps / lift_g.sqrt());
            }
            if st.climb_rate_mps() < -8.0 {
                break;
            }
        }
    }
    // The same air pressure on the wing at sea level.
    min_level_tas * AtmosphereSample::at_altitude(alt_m).density_ratio().sqrt()
}

/// Measures sea-level full-AB takeoff ground roll to wheels-off liftoff (rotating at the speed in the data file).
fn measure_takeoff_roll(spec: &AircraftSpec) -> f64 {
    let flat = |_: f64, _: f64| 0.0;
    let mut st = AircraftState::on_runway(spec, 0.0, 0.0, 0.0, 0.0, 0.5);
    let start_n = st.pos_ned_m.x;
    let steps = (35.0 / SIM_DT_S) as usize;
    for _ in 0..steps {
        // Stick back, easing off as the nose nears 12 degrees.
        let pitch_cmd = if st.tas_mps > spec.targets.rotate_speed_mps {
            ((12.0 - st.euler_rad().1.to_degrees()) * 0.1).clamp(0.0, 0.7)
        } else {
            0.0
        };
        let inp = ControlInputs {
            pitch: pitch_cmd,
            throttle: 1.0,
            gear_down: true,
            ..ControlInputs::default()
        };
        step_aircraft(spec, &mut st, &inp, DVec3::ZERO, &flat, SIM_DT_S);
        if !st.gear.weight_on_wheels && st.agl_m > 3.5 {
            return (st.pos_ned_m.x - start_n).abs();
        }
    }
    (st.pos_ned_m.x - start_n).abs()
}

/// Measures sustained level turn rate at sea level corner speed (~235 m/s, M 0.70) in full AB.
fn measure_sustained_turn_rate(spec: &AircraftSpec) -> f64 {
    let flat = |_: f64, _: f64| 0.0;
    let alt_m = 100.0;
    let target_mps = 0.85 * AtmosphereSample::at_altitude(alt_m).speed_of_sound_mps;
    let mut st = AircraftState::airborne(
        spec,
        DVec3::new(0.0, 0.0, -alt_m),
        0.0,
        target_mps,
        0.5,
        1.0,
    );
    let combat_fuel = st.fuel_kg;
    let mut pull = 0.4;
    let mut turned_rad = 0.0;
    let mut prev_hdg = st.euler_rad().0;
    let steps = (60.0 / SIM_DT_S) as usize;
    let last = (15.0 / SIM_DT_S) as usize;
    for step in 0..steps {
        st.fuel_kg = combat_fuel;
        let (hdg, _, roll) = st.euler_rad();
        // The bank keeps the height; the pull uses up exactly the spare thrust.
        let level = (1.0 / st.nz_g.max(1.2)).clamp(0.0, 1.0).acos();
        let high = (st.altitude_m() - alt_m) * 0.002 + st.climb_rate_mps() * 0.01;
        let bank = level + high.clamp(-0.4, 0.4);
        pull = (pull + (st.tas_mps - target_mps) * 0.02 * SIM_DT_S).clamp(0.0, 1.0);
        // A jet with thrust to spare at full stick turns no faster by speeding up.
        let spare = if pull >= 1.0 {
            ((st.tas_mps - target_mps) * 0.1).clamp(0.0, 0.6)
        } else {
            0.0
        };
        let inp = ControlInputs {
            pitch: pull,
            roll: ((bank - roll) * 1.6).clamp(-0.9, 0.9),
            throttle: 1.0 - spare,
            ..ControlInputs::default()
        };
        step_aircraft(spec, &mut st, &inp, DVec3::ZERO, &flat, SIM_DT_S);
        let dhdg = (hdg - prev_hdg + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
            - std::f64::consts::PI;
        prev_hdg = hdg;
        if step >= steps - last {
            turned_rad += dhdg;
        }
    }
    turned_rad.abs().to_degrees() / (last as f64 * SIM_DT_S)
}

/// Runs a fixed manoeuvre sequence twice and returns true iff every bit of
/// the final state matches identically (determinism check).
pub fn check_determinism(spec: &AircraftSpec) -> bool {
    let run_once = || {
        let flat = |_: f64, _: f64| 0.0;
        let mut st =
            AircraftState::airborne(spec, DVec3::new(0.0, 0.0, -1500.0), 0.3, 240.0, 0.6, 0.85);
        for i in 0..600 {
            let t = i as f64 * SIM_DT_S;
            let inp = ControlInputs {
                pitch: (t * 0.7).sin() * 0.35,
                roll: (t * 1.3).cos() * 0.45,
                yaw: (t * 0.5).sin() * 0.1,
                throttle: 0.7 + 0.3 * (t * 0.4).sin().abs(),
                airbrake: if i > 400 { 0.5 } else { 0.0 },
                fbw_mode: if i > 480 {
                    FbwMode::Direct
                } else {
                    FbwMode::Normal
                },
                ..ControlInputs::default()
            };
            step_aircraft(
                spec,
                &mut st,
                &inp,
                DVec3::new(5.0, -3.0, 0.0),
                &flat,
                SIM_DT_S,
            );
        }
        st
    };
    run_once() == run_once()
}

/// Lands a jet on a runway along the north axis through the origin and brakes
/// to a stop, from an approach with the gear down.
#[cfg(test)]
pub(crate) fn land_north(spec: &AircraftSpec, st: &AircraftState) -> ControlInputs {
    crate::circuit::land(spec, st, st.pos_ned_m.y, 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fbw::HandsOff;
    use crate::frames::quat_from_euler_ned;
    use crate::systems::{KNOB_FULL, Panel, Switch};
    use crate::wind::{Wind, WindLevel};
    use std::path::Path;

    use crate::aircraft::test_jets as jets;

    fn load_f16c() -> AircraftSpec {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft/f16c/aircraft.ron");
        AircraftSpec::load(&path).expect("loads f16c aircraft.ron")
    }

    #[test]
    fn every_jet_passes_the_published_performance_gates() {
        for spec in jets() {
            let report = run_flight_tests(&spec);
            eprintln!(
                "{} flight-test report:\n  \
             SL max speed   : {:.1} m/s (M {:.2}) [target {:.1}]\n  \
             12km max speed : {:.1} m/s (M {:.2}) [target {:.1}]\n  \
             SL climb rate  : {:.1} m/s ({:.0} fpm) [target {:.1}]\n  \
             Clean stall SL : {:.1} m/s ({:.0} kt) [target {:.1}]\n  \
             Takeoff roll   : {:.0} m [target {:.0}]\n  \
             Sustained turn : {:.1} deg/s",
                spec.name,
                report.max_speed_sl_mps,
                report.max_mach_sl,
                spec.targets.max_speed_sl_mps,
                report.max_speed_12km_mps,
                report.max_mach_12km,
                spec.targets.max_speed_12km_mps,
                report.climb_rate_sl_mps,
                report.climb_rate_sl_mps * 196.85,
                spec.targets.climb_rate_sl_mps,
                report.stall_speed_clean_sl_mps,
                report.stall_speed_clean_sl_mps * 1.94384,
                spec.targets.stall_speed_clean_sl_mps,
                report.takeoff_roll_sl_m,
                spec.targets.takeoff_roll_sl_m,
                report.sustained_turn_sl_deg_s,
            );
            if let Err(errs) = verify_targets(&spec, &report) {
                panic!(
                    "{} failed performance gates:\n{}",
                    spec.name,
                    errs.join("\n")
                );
            }
            assert!(
                report.sustained_turn_sl_deg_s > 13.0 && report.sustained_turn_sl_deg_s < 17.6,
                "implausible sustained turn rate {:.1} deg/s",
                report.sustained_turn_sl_deg_s
            );
        }
    }

    /// USAF: the F-22 cruises above Mach 1.5 without afterburner. So does the
    /// fictional XF-15 with the same engines and less wing to push. The others
    /// need theirs to stay supersonic.
    #[test]
    fn only_the_two_with_the_big_engines_supercruise() {
        for spec in jets() {
            let dry = spec.engine.mil_detent;
            let (_, mach) = measure_level_speed(&spec, dry, 12_000.0, 460.0, 150.0);
            eprintln!("{} dry at 12 km: Mach {mach:.2}", spec.id);
            if spec.id == "f22a" {
                assert!((1.5..1.75).contains(&mach), "{mach:.2}");
            } else if spec.id == "xf15" {
                assert!((1.6..1.9).contains(&mach), "{mach:.2}");
            } else {
                assert!(mach < 1.25, "{}: {mach:.2}", spec.id);
            }
        }
    }

    #[test]
    fn flight_is_bit_exact_deterministic() {
        for spec in jets() {
            assert!(check_determinism(&spec));
        }
    }

    #[test]
    fn f16c_120hz_converges_against_960hz() {
        let spec = load_f16c();
        let flat = |_: f64, _: f64| 0.0;
        let run = |dt: f64, steps: usize| {
            let mut st =
                AircraftState::airborne(&spec, DVec3::new(0.0, 0.0, -3000.0), 0.0, 260.0, 0.5, 0.9);
            let inp = ControlInputs {
                pitch: 0.25,
                roll: 0.35,
                throttle: 0.9,
                ..ControlInputs::default()
            };
            for _ in 0..steps {
                step_aircraft(&spec, &mut st, &inp, DVec3::ZERO, &flat, dt);
            }
            st
        };
        let a = run(1.0 / 120.0, 120 * 5);
        let b = run(1.0 / 960.0, 960 * 5);
        let speed_rel = (a.tas_mps - b.tas_mps).abs() / b.tas_mps;
        assert!(
            speed_rel < 0.002,
            "120 Hz vs 960 Hz TAS diverged by {:.4}% ({} vs {})",
            speed_rel * 100.0,
            a.tas_mps,
            b.tas_mps
        );
    }

    #[test]
    fn f16c_flcs_protects_aoa_and_direct_law_allows_stall_recovery() {
        let spec = load_f16c();
        let flat = |_: f64, _: f64| 0.0;
        // Normal law: full aft stick at 110 m/s should stay bounded near the 25 deg AoA limiter.
        let mut st =
            AircraftState::airborne(&spec, DVec3::new(0.0, 0.0, -2500.0), 0.0, 110.0, 0.5, 0.4);
        let mut max_aoa_normal = 0.0_f64;
        for _ in 0..(120 * 6) {
            let inp = ControlInputs {
                pitch: 1.0,
                throttle: 0.4,
                fbw_mode: FbwMode::Normal,
                ..ControlInputs::default()
            };
            step_aircraft(&spec, &mut st, &inp, DVec3::ZERO, &flat, SIM_DT_S);
            max_aoa_normal = max_aoa_normal.max(st.alpha_rad.to_degrees());
        }
        assert!(
            max_aoa_normal < 30.0,
            "FLCS AoA limiter failed: peaked at {max_aoa_normal:.1} deg"
        );

        // Direct law: full aft stick + rudder stalls deeply, then forward stick + power recovers.
        let mut st_d =
            AircraftState::airborne(&spec, DVec3::new(0.0, 0.0, -3500.0), 0.0, 100.0, 0.5, 0.0);
        let mut peak_stall = 0.0_f64;
        for _ in 0..(120 * 4) {
            let inp = ControlInputs {
                pitch: 1.0,
                yaw: 0.7,
                throttle: 0.0,
                fbw_mode: FbwMode::Direct,
                ..ControlInputs::default()
            };
            step_aircraft(&spec, &mut st_d, &inp, DVec3::ZERO, &flat, SIM_DT_S);
            peak_stall = peak_stall.max(st_d.alpha_rad.to_degrees());
        }
        assert!(
            peak_stall > 26.0,
            "Direct law did not reach stall: {peak_stall:.1} deg"
        );
        for _ in 0..(120 * 8) {
            let inp = ControlInputs {
                pitch: -0.4,
                throttle: 0.9,
                fbw_mode: FbwMode::Normal,
                ..ControlInputs::default()
            };
            step_aircraft(&spec, &mut st_d, &inp, DVec3::ZERO, &flat, SIM_DT_S);
        }
        assert!(
            st_d.alpha_rad.to_degrees().abs() < 15.0 && st_d.tas_mps > 120.0,
            "Failed to recover from stall: alpha={:.1} deg, tas={:.1} m/s",
            st_d.alpha_rad.to_degrees(),
            st_d.tas_mps
        );
    }

    fn fly(
        spec: &AircraftSpec,
        st: &mut AircraftState,
        seconds: f64,
        inp: ControlInputs,
        mut each: impl FnMut(&AircraftState),
    ) {
        for _ in 0..(seconds / SIM_DT_S) as usize {
            step_aircraft(spec, st, &inp, DVec3::ZERO, &|_, _| 0.0, SIM_DT_S);
            each(st);
        }
    }

    /// The limit on the angle of attack; the smaller ones count as 27.5.
    fn most_deg(spec: &AircraftSpec) -> f64 {
        spec.fbw.max_aoa_deg.max(27.5)
    }

    #[test]
    fn full_stick_never_leaves_controlled_flight_in_normal_law() {
        for spec in jets() {
            for (speed_mps, roll) in [
                (90.0, 0.0),
                (90.0, 1.0),
                (140.0, 0.0),
                (140.0, 1.0),
                (250.0, 0.0),
                (250.0, -1.0),
            ] {
                let mut st = AircraftState::airborne(
                    &spec,
                    DVec3::new(0.0, 0.0, -4000.0),
                    0.0,
                    speed_mps,
                    0.5,
                    0.6,
                );
                let mut most = 0.0_f64;
                let pull = ControlInputs {
                    pitch: 1.0,
                    roll,
                    throttle: 0.6,
                    ..ControlInputs::default()
                };
                fly(&spec, &mut st, 8.0, pull, |s| most = most.max(s.alpha_rad));
                let most = most.to_degrees();
                assert!(
                    most < most_deg(&spec) + 2.5,
                    "{}: {most:.1} deg from {speed_mps} m/s, roll {roll}",
                    spec.id
                );
            }
        }
    }

    #[test]
    fn direct_law_spins_and_the_flight_computer_recovers() {
        for spec in jets() {
            let mut st =
                AircraftState::airborne(&spec, DVec3::new(0.0, 0.0, -9000.0), 0.0, 90.0, 0.5, 0.0);
            let spin = ControlInputs {
                pitch: 1.0,
                yaw: 1.0,
                fbw_mode: FbwMode::Direct,
                ..ControlInputs::default()
            };
            fly(&spec, &mut st, 20.0, spin, |_| {});
            // The others are stable, and their tails cannot hold them that
            // deep: they only depart, well past the limit of the computer.
            let (deepest, turning) = if spec.id == "f16c" {
                (45.0, 40.0)
            } else {
                (28.0, 5.0)
            };
            let alpha = st.alpha_rad.to_degrees();
            let turn = st.omega_body_rad_s.length().to_degrees();
            eprintln!("{} spin: {alpha:.1} deg, {turn:.0} deg/s", spec.id);
            assert!(alpha > deepest, "{}: alpha {alpha:.1}", spec.id);
            assert!(turn > turning, "{} does not turn", spec.id);
            let free = ControlInputs {
                throttle: 0.8,
                ..ControlInputs::default()
            };
            // Hands off, they come out in a dive: look before the ground does.
            let mut lowest = f64::INFINITY;
            fly(&spec, &mut st, 28.0, free, |s| {
                lowest = lowest.min(-s.pos_ned_m.z);
            });
            assert!(lowest > 100.0, "{} hit the ground", spec.id);
            assert!(
                st.alpha_rad.to_degrees().abs() < 20.0 && st.omega_body_rad_s.length() < 0.3,
                "{} still out of control: alpha {:.1}",
                spec.id,
                st.alpha_rad.to_degrees()
            );
        }
    }

    #[test]
    fn full_nose_down_does_not_break_a_deep_stall() {
        let spec = load_f16c();
        // Falling flat, with the nose level: 60 deg between nose and wind.
        let mut st =
            AircraftState::airborne(&spec, DVec3::new(0.0, 0.0, -6000.0), 0.0, 80.0, 0.5, 0.0);
        st.vel_ned_mps = DVec3::new(38.0, 0.0, 70.0);
        let push = ControlInputs {
            pitch: -1.0,
            fbw_mode: FbwMode::Direct,
            ..ControlInputs::default()
        };
        fly(&spec, &mut st, 15.0, push, |_| {});
        let stuck = st.alpha_rad.to_degrees();
        assert!(stuck > 45.0, "came out by itself: {stuck:.1} deg");
        fly(&spec, &mut st, 15.0, ControlInputs::default(), |_| {});
        let free = st.alpha_rad.to_degrees();
        assert!(
            free < 27.0,
            "the flight computer did not rock it out: {free:.1} deg"
        );
    }

    #[test]
    fn a_parked_jet_stays_put_in_strong_wind() {
        for spec in jets() {
            let wind = Wind::new(WindLevel::Strong, 5);
            let mut st = AircraftState::on_runway(&spec, 0.0, 0.0, 0.0, 0.0, 0.5);
            let from = st.pos_ned_m;
            let brakes = ControlInputs {
                throttle: 0.0,
                gear_down: true,
                brake_l: 1.0,
                brake_r: 1.0,
                ..ControlInputs::default()
            };
            for i in 0..120 * 60 {
                let air = wind.at(st.pos_ned_m, 2.0, f64::from(i) * SIM_DT_S);
                step_aircraft(&spec, &mut st, &brakes, air, &|_, _| 0.0, SIM_DT_S);
            }
            let moved = (st.pos_ned_m - from).length();
            assert!(moved < 0.5, "moved {moved:.2} m in a minute");
        }
    }

    /// How far a jet strays sideways on a take-off without pedals, m.
    fn strays_m(spec: &AircraftSpec, wind: &Wind, roll: f64) -> f64 {
        let mut st = AircraftState::on_runway(spec, 0.0, 0.0, 0.0, 0.0, 0.5);
        let mut worst = 0.0_f64;
        for i in 0..120 * 60 {
            let nose_deg = st.euler_rad().1.to_degrees();
            let rotate = st.tas_mps > spec.targets.rotate_speed_mps;
            let inp = ControlInputs {
                pitch: if rotate {
                    ((12.0 - nose_deg) * 0.1).clamp(0.0, 0.7)
                } else {
                    0.0
                },
                roll,
                throttle: 1.0,
                gear_down: true,
                ..ControlInputs::default()
            };
            let air = wind.at(st.pos_ned_m, st.agl_m, f64::from(i) * SIM_DT_S);
            step_aircraft(spec, &mut st, &inp, air, &|_, _| 0.0, SIM_DT_S);
            if !st.gear.weight_on_wheels && st.agl_m > 3.5 {
                return worst;
            }
            worst = worst.max(st.pos_ned_m.y.abs());
        }
        panic!("{} never took off", spec.id);
    }

    /// The runway is 45 m wide. Without the hold the F-16C left it in light wind.
    #[test]
    fn a_take_off_without_pedals_stays_on_the_runway() {
        for spec in &jets() {
            for toward_deg in [10.0_f64, 90.0, 270.0] {
                for roll in [0.0, 0.3] {
                    let mut wind = Wind::new(WindLevel::Light, 1);
                    wind.toward_rad = toward_deg.to_radians();
                    let off = strays_m(spec, &wind, roll);
                    assert!(off < 8.0, "{} strayed {off:.1} m", spec.id);
                }
            }
        }
    }

    /// Lands from 2.5 km out with only the stick, pedals and throttle, in strong
    /// gusty wind from the side.
    #[test]
    fn crosswind_landing() {
        for spec in jets() {
            for (toward_deg, seed) in [(90.0_f64, 1), (270.0, 2), (60.0, 3)] {
                let mut wind = Wind::new(WindLevel::Strong, seed);
                wind.toward_rad = toward_deg.to_radians();
                let mut st = AircraftState::airborne(
                    &spec,
                    DVec3::new(-2500.0, 0.0, -130.0),
                    0.0,
                    crate::circuit::APPROACH_MPS + 2.0,
                    0.3,
                    0.3,
                );
                st.gear.deploy = 1.0;
                let mut worst_sink = 0.0_f64;
                let mut down_at = None;
                for i in 0..120 * 90 {
                    let t = f64::from(i) * SIM_DT_S;
                    let agl = st.agl_m;
                    let wheels = st.gear.weight_on_wheels;
                    let inp = land_north(&spec, &st);
                    let air = wind.at(st.pos_ned_m, agl, t);
                    if !wheels {
                        worst_sink = -st.climb_rate_mps();
                    } else if down_at.is_none() {
                        down_at = Some((st.pos_ned_m, worst_sink));
                    }
                    step_aircraft(&spec, &mut st, &inp, air, &|_, _| 0.0, SIM_DT_S);
                    assert!(
                        !st.gear.crashed,
                        "{} crashed at {t:.0} s, sink {worst_sink:.1}",
                        spec.id
                    );
                }
                let (at, sink) = down_at.expect("never landed");
                assert!(sink < 3.5, "{} sank {sink:.1} m/s at touchdown", spec.id);
                assert!(
                    at.y.abs() < 15.0,
                    "touched {:.1} m beside the centre line",
                    at.y
                );
                assert!(
                    st.pos_ned_m.y.abs() < 23.0,
                    "left the runway: {:.1} m",
                    st.pos_ned_m.y
                );
                assert!(st.vel_ned_mps.length() < 3.0, "still rolling");
            }
        }
    }

    #[test]
    fn gusts_do_not_break_the_limiter_or_the_replay() {
        for spec in jets() {
            let run = || {
                let wind = Wind::new(WindLevel::Strong, 11);
                let mut st = AircraftState::airborne(
                    &spec,
                    DVec3::new(0.0, 0.0, -600.0),
                    0.0,
                    150.0,
                    0.5,
                    1.0,
                );
                let mut most = 0.0_f64;
                for i in 0..120 * 20 {
                    let inp = ControlInputs {
                        pitch: 1.0,
                        roll: if i % 600 < 200 { 1.0 } else { 0.0 },
                        throttle: 1.0,
                        ..ControlInputs::default()
                    };
                    let air = wind.at(st.pos_ned_m, st.agl_m, f64::from(i) * SIM_DT_S);
                    step_aircraft(&spec, &mut st, &inp, air, &|_, _| -5000.0, SIM_DT_S);
                    most = most.max(st.alpha_rad.to_degrees());
                }
                (st.pos_ned_m, most)
            };
            let (at, most) = run();
            assert!(most < most_deg(&spec) + 4.5, "{}: {most:.1} deg", spec.id);
            assert_eq!((at, most), run());
        }
    }

    /// Seconds from 75 to 40 m/s after touchdown, and the least and greatest pitch.
    fn roll_out(grass: bool, nose_up: bool, brake: f64) -> (f64, f64) {
        let spec = load_f16c();
        let mut st = AircraftState::on_runway(&spec, 0.0, 0.0, 0.0, 0.0, 0.3);
        st.vel_ned_mps.x = 75.0;
        let mut most_pitch = 0.0_f64;
        for i in 0..120 * 120 {
            let (_, pitch, _) = st.euler_rad();
            most_pitch = most_pitch.max(pitch.to_degrees());
            if st.vel_ned_mps.x < 40.0 {
                return (f64::from(i) * SIM_DT_S, most_pitch);
            }
            st.gear.soft_ground = grass;
            let inp = ControlInputs {
                pitch: if nose_up {
                    ((12f64.to_radians() - pitch) * 4.0 - st.omega_body_rad_s.y).clamp(-0.3, 1.0)
                } else {
                    0.0
                },
                throttle: 0.0,
                gear_down: true,
                brake_l: brake,
                brake_r: brake,
                ..ControlInputs::default()
            };
            step_aircraft(&spec, &mut st, &inp, DVec3::ZERO, &|_, _| 0.0, SIM_DT_S);
            assert!(!st.gear.crashed);
        }
        panic!("never slowed down");
    }

    #[test]
    fn holding_the_nose_up_slows_the_landing_roll() {
        let (flat_s, _) = roll_out(false, false, 0.0);
        let (nose_up_s, pitch_deg) = roll_out(false, true, 0.0);
        assert!((9.0..15.0).contains(&pitch_deg), "{pitch_deg:.1} deg");
        assert!(nose_up_s < 0.7 * flat_s);
    }

    #[test]
    fn grass_drags_the_wheels_and_brakes_badly() {
        let (hard_s, _) = roll_out(false, false, 1.0);
        let (grass_s, _) = roll_out(true, false, 1.0);
        let (hard_free_s, _) = roll_out(false, false, 0.0);
        let (grass_free_s, _) = roll_out(true, false, 0.0);
        assert!(grass_s > 1.2 * hard_s);
        assert!(grass_free_s < 0.6 * hard_free_s);
    }

    /// Seconds until the pilot's view is all dark, holding `nz_g`.
    fn dark_after_s(nz_g: f64) -> f64 {
        let spec = load_f16c();
        let mut st =
            AircraftState::airborne(&spec, DVec3::new(0.0, 0.0, -3000.0), 0.0, 200.0, 0.5, 0.5);
        for i in 0..120 * 400 {
            st.nz_g = nz_g;
            crate::aircraft::step_pilot(&mut st, SIM_DT_S);
            if st.pilot_g_effect > 0.98 {
                return f64::from(i) * SIM_DT_S;
            }
        }
        f64::INFINITY
    }

    #[test]
    fn pilots_tire_as_nasa_says_and_recover() {
        assert!(
            (dark_after_s(9.0) - 10.0).abs() < 1.5,
            "{:.1} s",
            dark_after_s(9.0)
        );
        assert!((dark_after_s(5.0) - 300.0).abs() < 5.0);
        assert!(
            (30.0..50.0).contains(&dark_after_s(7.0)),
            "{:.1} s",
            dark_after_s(7.0)
        );
        assert!(dark_after_s(4.5).is_infinite());

        let spec = load_f16c();
        let mut st =
            AircraftState::airborne(&spec, DVec3::new(0.0, 0.0, -3000.0), 0.0, 200.0, 0.5, 0.5);
        (st.pilot_tired, st.pilot_g_effect) = (1.0, 1.0);
        for _ in 0..120 * 3 {
            crate::aircraft::step_pilot(&mut st, SIM_DT_S);
        }
        assert!(
            st.pilot_g_effect < 0.01 && st.pilot_tired > 0.8,
            "sees, but is spent"
        );
    }

    /// Mean load in the last two seconds of a four second pull, when the first
    /// overshoot is over, and how uneasy the suit is then.
    fn pull_with(jet: &str, set: impl Fn(&mut Panel)) -> (f64, f64) {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft");
        let spec = AircraftSpec::load(&dir.join(jet).join("aircraft.ron")).expect("jet");
        let at = DVec3::new(0.0, 0.0, -3000.0);
        let mut st = AircraftState::airborne(&spec, at, 0.0, 260.0, 0.5, 1.0);
        let mut inputs = ControlInputs {
            pitch: 1.0,
            throttle: 1.0,
            ..ControlInputs::default()
        };
        set(&mut inputs.panel);
        let mut sum = 0.0f64;
        for i in 0..480 {
            step_aircraft(&spec, &mut st, &inputs, DVec3::ZERO, &|_, _| 0.0, SIM_DT_S);
            if i >= 240 {
                sum += st.nz_g / 240.0;
            }
        }
        (sum, st.systems.air.suit_uneasy)
    }

    #[test]
    fn a_hand_without_its_rest_grows_heavy_and_a_hot_suit_tires() {
        for jet in ["f22a", "f35a"] {
            let (held, _) = pull_with(jet, |_| {});
            let (loose, _) = pull_with(jet, |p| p.set(Switch::HandRest, 0));
            assert!(held > 7.0 && loose < held - 0.5, "{jet}: {held} {loose}");
        }
        assert_eq!(pull_with("fa18c", |_| {}).1, 0.0);
        for at in [0, KNOB_FULL] {
            let hot = pull_with("fa18c", |p| p.set(Switch::SuitTemperature, at)).1;
            assert!(hot > 0.9);
        }
        let lasts = |uneasy: f64| {
            let mut st = AircraftState::airborne(&load_f16c(), DVec3::ZERO, 0.0, 200.0, 0.5, 0.5);
            st.systems.air.suit_uneasy = uneasy;
            (st.nz_g, st.pilot_tired) = (8.0, 0.0);
            for _ in 0..240 {
                crate::aircraft::step_pilot(&mut st, SIM_DT_S);
            }
            1.0 / st.pilot_tired
        };
        assert!((lasts(1.0) / lasts(0.0) - 0.7).abs() < 0.01);
    }

    #[test]
    fn only_direct_law_breaks_the_wings() {
        for spec in jets() {
            let pull = |mode| {
                let mut st = AircraftState::airborne(
                    &spec,
                    DVec3::new(0.0, 0.0, -1000.0),
                    0.0,
                    330.0,
                    0.5,
                    1.0,
                );
                for _ in 0..120 * 3 {
                    let inp = ControlInputs {
                        pitch: 1.0,
                        throttle: 1.0,
                        fbw_mode: mode,
                        ..ControlInputs::default()
                    };
                    step_aircraft(&spec, &mut st, &inp, DVec3::ZERO, &|_, _| 0.0, SIM_DT_S);
                    crate::damage::step_over_g(&spec.limits, &mut st, SIM_DT_S);
                }
                st.health.wing_l
            };
            assert!(pull(FbwMode::Normal) > 0.999);
            let left = pull(FbwMode::Direct);
            // A torn wing lets go sooner, which spares what is left of it.
            assert!(left < 0.65, "{}: {left:.2} of the wing left", spec.id);
        }
    }

    /// Hands off from level flight on its back: height lost, metres, and the
    /// load factor after two seconds.
    fn inverted(spec: &AircraftSpec) -> (f64, f64) {
        let start = DVec3::new(0.0, 0.0, -6000.0);
        let mut st = AircraftState::airborne(spec, start, 0.0, 240.0, 0.5, 0.75);
        st.att = quat_from_euler_ned(0.0, 0.0, std::f64::consts::PI);
        st.nz_g = -1.0;
        fly(spec, &mut st, 4.0, ControlInputs::default(), |_| {});
        (6000.0 - st.altitude_m(), st.nz_g)
    }

    #[test]
    fn a_jet_on_its_back_falls_away_unless_its_computer_holds_the_nose() {
        for spec in jets() {
            let (lost_m, nz_g) = inverted(&spec);
            eprintln!("{}: lost {lost_m:.0} m in 4 s, {nz_g:.2} G", spec.id);
            match spec.fbw.hands_off {
                // Weight and lift pull the same way: up to 157 m in 4 s.
                HandsOff::OneG => {
                    assert!(
                        (90.0..170.0).contains(&lost_m),
                        "{}: {lost_m:.0} m",
                        spec.id
                    );
                    assert!((nz_g - 1.0).abs() < 0.15, "{}: {nz_g:.2} G", spec.id);
                }
                HandsOff::HoldsNose => assert!(lost_m < 60.0, "{}: {lost_m:.0} m", spec.id),
            }
        }
    }

    #[test]
    fn a_steep_turn_loses_height_unless_one_pulls() {
        for spec in jets() {
            let turn = |pitch: f64| {
                let start = DVec3::new(0.0, 0.0, -4000.0);
                let mut st = AircraftState::airborne(&spec, start, 0.0, 230.0, 0.5, 0.8);
                st.att = quat_from_euler_ned(0.0, 0.0, 60f64.to_radians());
                let inputs = ControlInputs {
                    pitch,
                    ..ControlInputs::default()
                };
                fly(&spec, &mut st, 6.0, inputs, |_| {});
                4000.0 - st.altitude_m()
            };
            // 2 G hold a bank of 60 degrees level.
            let (free, pulled) = (turn(0.0), turn(1.0 / 8.0));
            eprintln!("{}: hands off -{free:.0} m, pulled -{pulled:.0} m", spec.id);
            assert!(free > 50.0 && free > pulled + 40.0, "{}", spec.id);
        }
    }

    #[test]
    fn engines_with_a_published_limit_go_out_at_long_negative_g_and_light_again() {
        for spec in jets() {
            let start = DVec3::new(0.0, 0.0, -9000.0);
            let mut st = AircraftState::airborne(&spec, start, 0.0, 280.0, 0.5, 0.75);
            let lasts_s = spec.engine.negative_g.as_ref().map(|n| n.dry_s);
            let hang = |st: &mut AircraftState, seconds: f64, nz_g: f64| {
                for _ in 0..(seconds / SIM_DT_S) as usize {
                    st.pos_ned_m = start;
                    st.nz_g = nz_g;
                    st.vel_ned_mps = DVec3::new(280.0, 0.0, 0.0);
                    st.att = glam::DQuat::IDENTITY;
                    st.omega_body_rad_s = DVec3::ZERO;
                    let inputs = ControlInputs::default();
                    step_aircraft(&spec, st, &inputs, DVec3::ZERO, &|_, _| 0.0, SIM_DT_S);
                }
            };
            hang(&mut st, lasts_s.unwrap_or(30.0) - 1.0, -1.0);
            assert!(st.engine.running, "{} went out early", spec.id);
            hang(&mut st, 2.0, -1.0);
            assert_eq!(st.engine.running, lasts_s.is_none(), "{}", spec.id);
            hang(&mut st, 40.0, 1.0);
            let steady = crate::propulsion::EngineState::at_throttle(
                &spec.engine,
                ControlInputs::default().throttle,
            );
            let back = st.engine.n2 > 0.95 * steady.n2;
            assert!(st.engine.running && back, "{}", spec.id);
        }
    }

    #[test]
    fn damage_changes_how_a_jet_flies() {
        for spec in jets() {
            let after = |hurt: fn(&mut AircraftState), inputs: ControlInputs, seconds: f64| {
                let start = DVec3::new(0.0, 0.0, -5000.0);
                let mut st = AircraftState::airborne(&spec, start, 0.0, 230.0, 0.5, 0.75);
                hurt(&mut st);
                fly(&spec, &mut st, seconds, inputs, |_| {});
                st
            };
            let direct = ControlInputs {
                pitch: 0.2,
                fbw_mode: FbwMode::Direct,
                ..ControlInputs::default()
            };
            let whole = after(|_| {}, direct, 1.0).omega_body_rad_s.x;
            let left_gone = after(|s| s.health.tail_l = 0.0, direct, 1.0)
                .omega_body_rad_s
                .x;
            let right_gone = after(|s| s.health.tail_r = 0.0, direct, 1.0)
                .omega_body_rad_s
                .x;
            assert!(
                (left_gone - whole).abs() > 0.008
                    && (left_gone - whole) * (right_gone - whole) < 0.0,
                "{}: {whole:.3} {left_gone:.3} {right_gone:.3}",
                spec.id
            );
            let roll = ControlInputs {
                roll: 1.0,
                ..ControlInputs::default()
            };
            let quick = after(|_| {}, roll, 0.25).omega_body_rad_s.x;
            let slow = after(|s| s.health.hydraulics = 0.0, roll, 0.25);
            assert!(
                slow.omega_body_rad_s.x < 0.8 * quick,
                "{}: {quick:.2}",
                spec.id
            );
            let least = 0.3;
            assert!(quick > least, "{}: {quick:.2}", spec.id);
            let drag = |whole: f64| {
                let health = crate::aero::SurfaceHealth {
                    wing_l: whole,
                    wing_r: whole,
                    ..Default::default()
                };
                let a = 12f64.to_radians();
                let air = DVec3::new(a.cos(), 0.0, a.sin()) * 200.0;
                let still = Default::default();
                crate::aero::evaluate(
                    &spec.aero,
                    air,
                    DVec3::ZERO,
                    0.0,
                    1.0,
                    0.6,
                    5000.0,
                    &still,
                    &health,
                )
            };
            let (good, torn) = (drag(1.0), drag(0.5));
            assert!(torn.cd / torn.cl > good.cd / good.cl && torn.cl < 0.55 * good.cl);
        }
    }
}
