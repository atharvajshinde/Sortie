use super::*;
use crate::SIM_DT_S;
use crate::aircraft::test_jets;
use crate::solids::Solids;

fn out(agl_m: f64, mps: f64, wind: DVec3, seconds: f64) -> (Escape, Vec<Escape>) {
    out_over(0.0, agl_m, mps, wind, seconds)
}

/// The same over ground at `ground_m`.
fn out_over(
    ground_m: f64,
    agl_m: f64,
    mps: f64,
    wind: DVec3,
    seconds: f64,
) -> (Escape, Vec<Escape>) {
    let spec = &test_jets()[0];
    let jet = AircraftState::airborne(spec, DVec3::Z * -(ground_m + agl_m), 0.0, mps, 0.5, 0.7);
    let (ground, blows, solids) = (
        |_: f64, _: f64| ground_m,
        |_: DVec3| wind,
        Solids::default(),
    );
    let around = Surroundings {
        ground_m: &ground,
        wind_mps: &blows,
        solids: &solids,
    };
    let mut e = Escape::from_jet(&jet, Breaks::of(&spec.id), Verdict::Lived);
    let mut seen = vec![e];
    for _ in 0..(seconds / SIM_DT_S) as usize {
        e.step(&around, SIM_DT_S);
        seen.push(e);
    }
    (e, seen)
}

#[test]
fn it_follows_the_published_times() {
    for (mps, parts_s, full_s) in [(100.0, 0.45, 1.8), (190.0, 1.42, 2.8)] {
        let (_, seen) = out(500.0, mps, DVec3::ZERO, 4.0);
        let when = |f: &dyn Fn(&Escape) -> bool| {
            seen.iter().find(|e| f(e)).map_or(9.0, |e| e.age_s) - SEAT_FIRES_S
        };
        assert!((when(&|e| e.has_parted()) - parts_s).abs() < 0.02);
        assert!((when(&|e| e.open >= 1.0) - full_s).abs() < 0.05);
        assert_eq!(seen.iter().any(Escape::has_drogue), mps > SLOW_MPS);
    }
}

#[test]
fn a_seat_fired_on_the_ground_rises_high_enough_for_its_parachute() {
    let (end, seen) = out(1.5, 0.5, DVec3::ZERO, 30.0);
    let top = seen.iter().map(|e| -e.pilot_ned_m.z).fold(0.0, f64::max);
    assert!((28.0..90.0).contains(&top), "{top:.0} m");
    let lands = seen.iter().find(|e| e.down_s.is_some()).expect("lands");
    assert!(lands.open >= 1.0 && end.down_s.is_some());
}

#[test]
fn the_pilot_sinks_slowly_and_drifts_with_the_wind() {
    let wind = DVec3::new(0.0, 6.0, 0.0);
    let (end, _) = out(400.0, 190.0, wind, 25.0);
    assert!(
        (5.0..8.0).contains(&end.vel_ned_mps.z),
        "{}",
        end.vel_ned_mps
    );
    assert!((end.vel_ned_mps.y - 6.0).abs() < 0.5 && end.up.z < -0.9);
}

#[test]
fn above_15_000_feet_the_parachute_waits() {
    let (end, seen) = out(5_200.0, 200.0, DVec3::ZERO, 60.0);
    let first = seen.iter().find(|e| e.has_chute()).expect("opens");
    assert!(-first.pilot_ned_m.z < HIGH_M && first.age_s > 4.0);
    assert!(end.open >= 1.0);
}

#[test]
fn over_very_high_ground_the_parachute_still_opens_in_time() {
    for agl_m in [400.0, 900.0, 3_000.0] {
        let (_, seen) = out_over(5_600.0, agl_m, 200.0, DVec3::ZERO, 240.0);
        let lands = seen.iter().find(|e| e.down_s.is_some()).expect("lands");
        assert!(lands.open >= 1.0, "{agl_m}");
        assert!(lands.vel_ned_mps.z < 11.0, "{}", lands.vel_ned_mps);
    }
}

#[test]
fn the_seat_keeps_the_attitude_of_the_jet_on_its_rails_and_then_steers() {
    for mps in [100.0, 190.0] {
        let (_, seen) = out(500.0, mps, DVec3::ZERO, 4.0);
        let start = seen[0].body;
        for e in seen.iter().filter(|e| e.on_rails()) {
            assert!(e.body.angle_between(start) < 0.05, "{}", e.age_s);
        }
        let left = seen.iter().find(|e| !e.on_rails()).expect("leaves");
        assert!((0.12..0.16).contains(&(left.age_s - SEAT_FIRES_S)));
        // It tips, but never turns over.
        let most = (seen.iter().filter(|e| !e.has_parted()))
            .map(|e| (e.body * DVec3::Z).z)
            .fold(1.0, f64::min);
        assert!((0.3..0.999).contains(&most), "{mps}: {most}");
    }
}

#[test]
fn the_body_swings_and_then_hangs_below_the_parachute() {
    let (end, seen) = out(500.0, 190.0, DVec3::ZERO, 25.0);
    let off = |e: &Escape| (e.body * DVec3::NEG_Z).angle_between(e.up);
    let most = (seen.iter().filter(|e| e.has_parted()))
        .map(off)
        .fold(0.0, f64::max);
    assert!((0.3..2.6).contains(&most), "{most}");
    assert!(off(&end) < 0.12, "{}", off(&end));
    assert!(seen.iter().all(|e| e.body.is_normalized()));
}

#[test]
fn the_kit_drops_and_the_rocket_leaves_its_smoke() {
    let (end, seen) = out(500.0, 100.0, DVec3::ZERO, 12.0);
    let kit = seen.iter().find(|e| e.kit_age_s().is_some()).expect("kit");
    let hung_s = kit.parted_ago_s().expect("parted");
    assert!((hung_s - KIT_S).abs() < 0.02);
    assert_eq!(end.trail_len, TRAIL);
    let trail = &end.trail;
    assert!(trail.windows(2).all(|w| w[1].1 > w[0].1));
    assert!(trail[TRAIL - 1].0.z < trail[0].0.z - 4.0, "it rises");
    // Nothing drops from a pilot who is already down.
    let (low, _) = out(1.5, 0.5, DVec3::ZERO, 30.0);
    let flew_s = low.parted_ago_s().expect("parted") - low.down_s.expect("down");
    assert_eq!(low.kit_age_s().is_some(), flew_s > KIT_S);
}
