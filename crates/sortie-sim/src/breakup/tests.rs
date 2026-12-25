use super::*;
use crate::SIM_DT_S;
use crate::aircraft::{AircraftSpec, ControlInputs, test_jets};
use crate::combat::{CombatWorld, PlayerCombatCommands};
use crate::frames::quat_from_euler_ned;

/// Puts a jet over flat ground and lets it hit. Height is that of its middle.
fn crash(
    spec: &AircraftSpec,
    (high_m, mps, sinks_mps): (f64, f64, f64),
    (pitch_deg, roll_deg): (f64, f64),
    seconds: f64,
) -> CombatWorld {
    let mut jet = AircraftState::airborne(spec, DVec3::Z * -high_m, 0.0, mps, 0.3, 0.0);
    jet.att = quat_from_euler_ned(0.0, pitch_deg.to_radians(), roll_deg.to_radians());
    jet.vel_ned_mps = DVec3::new(mps, 0.0, sinks_mps);
    let mut w = CombatWorld::new(spec.clone(), jet, 1);
    for _ in 0..(seconds / SIM_DT_S) as usize {
        w.step_tick(
            &ControlInputs::default(),
            &PlayerCombatCommands::default(),
            &|_, _| 0.0,
            SIM_DT_S,
        );
    }
    w
}

#[test]
fn a_gentle_belly_landing_breaks_nothing() {
    for spec in test_jets() {
        let w = crash(&spec, (2.6, 75.0, 1.0), (7.0, 0.0), 15.0);
        assert!(w.player().state.torn.is_empty(), "{}", spec.id);
    }
}

#[test]
fn the_side_that_hits_loses_its_wing_first() {
    for spec in test_jets() {
        for (roll, hit) in [(-50.0, Section::WingL), (50.0, Section::WingR)] {
            // The wingtip is through the ground, the body still far above it.
            let mut w = crash(&spec, (7.0, 120.0, 24.0), (0.0, roll), 0.0);
            for _ in 0..60 {
                w.step_tick(
                    &ControlInputs::default(),
                    &PlayerCombatCommands::default(),
                    &|_, _| 0.0,
                    SIM_DT_S,
                );
                if !w.player().state.torn.is_empty() {
                    break;
                }
            }
            assert!(w.player().state.torn.has(hit), "{} {roll}", spec.id);
        }
    }
}

#[test]
fn pieces_keep_the_speed_and_come_to_rest_on_the_ground() {
    for spec in test_jets() {
        let w = crash(&spec, (30.0, 130.0, 45.0), (-18.0, 35.0), 45.0);
        let me = w.player();
        assert!(!me.state.torn.is_empty(), "{}", spec.id);
        assert_eq!(me.pieces.iter().count(), me.state.torn.iter().count());
        for (s, p) in me.pieces.iter() {
            assert!(p.still, "{} {s:?}", spec.id);
            assert!(p.pos_ned_m.x > 20.0, "it went on forward");
            assert!((-3.0..0.6).contains(&p.pos_ned_m.z), "{}", p.pos_ned_m);
        }
    }
}

#[test]
fn the_same_crash_breaks_the_same_way() {
    let spec = &test_jets()[0];
    let fly = || crash(spec, (30.0, 150.0, 60.0), (-30.0, 20.0), 6.0);
    let (a, b) = (fly(), fly());
    assert_eq!(a.player().state, b.player().state);
    assert_eq!(a.player().pieces, b.player().pieces);
}

#[test]
fn a_new_jet_is_whole() {
    let spec = &test_jets()[0];
    let mut w = crash(spec, (10.0, 150.0, 60.0), (-30.0, 20.0), 3.0);
    let fresh = AircraftState::airborne(spec, DVec3::Z * -900.0, 0.0, 200.0, 0.5, 0.7);
    w.player_mut().state = fresh;
    w.step_tick(
        &ControlInputs::default(),
        &PlayerCombatCommands::default(),
        &|_, _| 0.0,
        SIM_DT_S,
    );
    assert_eq!(w.player().pieces.iter().count(), 0);
}
