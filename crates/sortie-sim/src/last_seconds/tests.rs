//! The scene of the last seconds must never start when the pilot could live.

use glam::DVec3;

use super::*;
use crate::SIM_DT_S;
use crate::aircraft::{AircraftSpec, test_jets};
use crate::combat::PlayerCombatCommands;
use crate::frames::quat_from_euler_ned;

const FLAT: fn(f64, f64) -> f64 = |_, _| 0.0;

/// A jet `high_m` above flat ground that flies where its nose points.
fn jet(spec: &AircraftSpec, high_m: f64, mps: f64, pitch_deg: f64, bank_deg: f64) -> CombatWorld {
    let at = DVec3::new(0.0, 0.0, -high_m);
    let mut st = AircraftState::airborne(spec, at, 0.0, mps, 0.6, 0.0);
    st.att = quat_from_euler_ned(0.0, pitch_deg.to_radians(), bank_deg.to_radians());
    st.vel_ned_mps = st.att * DVec3::X * mps;
    st.agl_m = high_m;
    CombatWorld::new(spec.clone(), st, 5)
}

/// Flies for a while: when the last seconds began, and whether the pilot lives.
fn flight<F, H>(w: &mut CombatWorld, ground: &F, seconds: f64, hands: H) -> (Option<f64>, bool)
where
    F: Fn(f64, f64) -> f64,
    H: Fn(&AircraftState, f64) -> ControlInputs,
{
    let mut watch = LastSeconds::default();
    let mut began = None;
    let none = PlayerCombatCommands::default();
    for k in 0..(seconds / SIM_DT_S) as usize {
        let t = k as f64 * SIM_DT_S;
        let inputs = hands(&w.player().state, t);
        w.step_tick(&inputs, &none, ground, SIM_DT_S);
        if watch.watch(w, ground).is_some() {
            began.get_or_insert(t);
        }
        if !w.player().is_alive() {
            return (began, false);
        }
    }
    (began, true)
}

fn hands(throttle: f64, pitch: f64) -> ControlInputs {
    ControlInputs {
        throttle,
        pitch,
        ..ControlInputs::default()
    }
}

/// Holds this height with small movements of the stick.
fn holds(s: &AircraftState, high_m: f64) -> ControlInputs {
    let climb = ((high_m + s.pos_ned_m.z) * 0.4).clamp(-6.0, 6.0) + s.vel_ned_mps.z;
    hands(0.7, (climb * 0.04).clamp(-0.3, 0.6))
}

#[test]
fn low_flying_never_starts_the_scene() {
    let hills = |_: f64, z: f64| 25.0 * (z / 900.0).sin();
    for spec in test_jets() {
        let mut w = jet(&spec, 25.0, 230.0, 0.0, 0.0);
        let seen = flight(&mut w, &FLAT, 15.0, |s, _| holds(s, 20.0));
        assert_eq!(seen, (None, true), "{} over flat ground", spec.id);
        let mut w = jet(&spec, 60.0, 200.0, 0.0, 0.0);
        let seen = flight(&mut w, &hills, 15.0, |s, _| {
            holds(s, 45.0 + hills(0.0, -s.pos_ned_m.x - 200.0))
        });
        assert_eq!(seen, (None, true), "{} over hills", spec.id);
    }
}

#[test]
fn a_dive_that_was_pulled_out_never_starts_the_scene() {
    let dives = |spec: &AircraftSpec| {
        let seconds = 9.0;
        let mut close = 0;
        for pitch in [-20.0, -40.0, -60.0] {
            for high in (150..1_500).step_by(75) {
                let mut w = jet(spec, f64::from(high), 220.0, pitch, 0.0);
                let (began, lives) = flight(&mut w, &FLAT, seconds, |_, _| hands(0.6, 1.0));
                if lives {
                    assert_eq!(began, None, "{} {pitch} deg from {high} m", spec.id);
                    close += 1;
                }
            }
        }
        close
    };
    let jets = test_jets();
    let close: i32 = std::thread::scope(|s| {
        let runs: Vec<_> = jets.iter().map(|j| s.spawn(|| dives(j))).collect();
        runs.into_iter().map(|r| r.join().expect("flown")).sum()
    });
    assert!(close > 50, "only {close} dives were pulled out");
}

#[test]
fn a_hopeless_dive_starts_the_scene_before_the_impact() {
    for spec in test_jets() {
        let mut w = jet(&spec, 900.0, 240.0, -70.0, 20.0);
        let (began, lives) = flight(&mut w, &FLAT, 12.0, |_, _| hands(0.6, 0.0));
        assert!(!lives, "{}", spec.id);
        let left_s = w.sim_time_s - began.unwrap_or_else(|| panic!("{}: no scene", spec.id));
        eprintln!("{}: {left_s:.2} s of warning", spec.id);
        assert!((0.8..4.5).contains(&left_s), "{}: {left_s:.2} s", spec.id);
    }
}

#[test]
fn landing_without_wheels_never_starts_the_scene() {
    for spec in test_jets() {
        let mps = spec.targets.rotate_speed_mps.max(70.0);
        let mut w = jet(&spec, 4.5, mps, 8.0, 0.0);
        w.player_mut().state.vel_ned_mps = DVec3::new(mps, 0.0, 1.0);
        let seen = flight(&mut w, &FLAT, 25.0, |_, _| hands(0.0, 0.05));
        assert_eq!(seen, (None, true), "{}", spec.id);
    }
}

#[test]
fn landing_and_taking_off_never_start_the_scene() {
    for spec in test_jets() {
        let mps = spec.targets.rotate_speed_mps.max(70.0) * 1.05;
        let mut w = jet(&spec, 40.0, mps, 6.0, 0.0);
        w.player_mut().state.gear.deploy = 1.0;
        w.player_mut().state.vel_ned_mps = DVec3::new(mps, 0.0, 3.5);
        let seen = flight(&mut w, &FLAT, 30.0, |s, t| ControlInputs {
            gear_down: t < 24.0,
            // Down with a steady sink rate, a touch, then up again.
            ..if t < 16.0 {
                hands(0.45, ((s.vel_ned_mps.z - 2.0) * 0.12).clamp(-0.2, 0.5))
            } else {
                hands(1.0, if s.tas_mps > mps { 0.35 } else { 0.0 })
            }
        });
        assert_eq!(seen, (None, true), "{}", spec.id);
    }
}
