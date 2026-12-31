use std::sync::Arc;

use super::*;
use crate::aircraft::{ControlInputs, test_jets};
use crate::combat::{CombatWorld, PLAYER_ID, PlayerCombatCommands};
use crate::frames::quat_from_euler_ned;

/// Water north of here, and one row of trees across the way.
#[derive(Debug)]
struct Map {
    water_from_m: f64,
    trees_at_m: Option<f64>,
}

impl GroundCover for Map {
    fn is_water(&self, _: f64, z_m: f64) -> bool {
        -z_m > self.water_from_m
    }

    fn trees_near(
        &self,
        x_m: f64,
        z_m: f64,
        reach_m: f64,
        ground_m: &dyn Fn(f64, f64) -> f64,
        out: &mut Vec<TreeTrunk>,
    ) {
        let Some(north) = self.trees_at_m.filter(|n| (n + z_m).abs() < reach_m) else {
            return;
        };
        for k in -20..=20 {
            let x = f64::from(k) * 5.0;
            if (x - x_m).abs() < reach_m {
                out.push(TreeTrunk {
                    base_m: DVec3::new(x, ground_m(x, -north), -north),
                    height_m: 20.0,
                });
            }
        }
    }
}

/// A jet that flies north, its belly `low_m` above flat ground.
fn low(spec: &AircraftSpec, speed: f64, sink: f64, low_m: f64) -> CombatWorld {
    let at = DVec3::new(0.0, 0.0, -belly_m(spec) - low_m);
    let mut st = AircraftState::airborne(spec, at, 0.0, speed, 0.4, 0.0);
    // As on approach: the nose carries the jet.
    let nose_up_deg: f64 = 9.0;
    st.att = quat_from_euler_ned(0.0, nose_up_deg.to_radians(), 0.0);
    st.vel_ned_mps.z = sink;
    st.agl_m = belly_m(spec) + low_m;
    CombatWorld::new(spec.clone(), st, 5)
}

/// Depth of the lowest box below the middle.
fn belly_m(spec: &AircraftSpec) -> f64 {
    let boxes = Hull::of(spec).boxes.iter();
    boxes
        .map(|b| b.centre_m[2] + b.half_m[2])
        .fold(0.0, f64::max)
}

/// Lifts or lowers a jet until its lowest point is this high.
fn rest_on_ground(spec: &AircraftSpec, s: &mut AircraftState, low_m: f64) {
    let points = Hull::of(spec).points.iter();
    let deepest = points.map(|p| (s.att * DVec3::from(p.at_m)).z);
    s.pos_ned_m.z = -deepest.fold(0.0, f64::max) - low_m;
}

fn idle() -> ControlInputs {
    ControlInputs {
        throttle: 0.0,
        pitch: 0.05,
        ..ControlInputs::default()
    }
}

fn run(w: &mut CombatWorld, inputs: &ControlInputs, seconds: f64) {
    let none = PlayerCombatCommands::default();
    for _ in 0..(seconds / SIM_DT_S) as usize {
        w.step_tick(inputs, &none, &|_, _| 0.0, SIM_DT_S);
    }
}

#[test]
fn a_gentle_belly_landing_is_survived() {
    for spec in test_jets() {
        let speed = spec.targets.rotate_speed_mps.max(68.0);
        let mut w = low(&spec, speed, 1.5, 0.3);
        run(&mut w, &idle(), 40.0);
        let p = w.player();
        eprintln!(
            "{}: {:.0} m, body {:.2}, wings {:.2} {:.2}, {:.2} m/s",
            spec.id,
            p.state.pos_ned_m.x,
            p.damage.airframe_hp,
            p.state.health.wing_l,
            p.state.health.wing_r,
            p.state.vel_ned_mps.length()
        );
        assert!(p.is_alive(), "{}", spec.id);
        assert!(p.damage.airframe_hp < 0.95, "{}: unhurt", spec.id);
        assert!(p.state.vel_ned_mps.length() < 0.5, "{}", spec.id);
        assert!((200.0..1_500.0).contains(&p.state.pos_ned_m.x));
        // It lies on the ground, not in it.
        let off = (p.state.agl_m - belly_m(&spec)).abs();
        assert!(
            off < 0.03 * Hull::of(&spec).reach_m() + 0.35,
            "{}: {off:.2}",
            spec.id
        );
        // Its pilot feels the ground carry it.
        let mut felt = 0.0;
        for _ in 0..60 {
            run(&mut w, &idle(), SIM_DT_S * 1.5);
            felt += w.player().state.nz_g / 60.0;
        }
        assert!((0.7..1.3).contains(&felt), "{}: {felt:.2} g", spec.id);
    }
}

#[test]
fn falling_at_thirty_metres_a_second_kills() {
    for spec in test_jets() {
        for gear in [0.0, 1.0] {
            let mut w = low(&spec, 80.0, 30.0, 3.0);
            w.player_mut().state.gear.deploy = gear;
            let inputs = ControlInputs {
                gear_down: gear > 0.5,
                ..idle()
            };
            run(&mut w, &inputs, 1.0);
            assert!(!w.player().is_alive(), "{} gear {gear}", spec.id);
            assert!(w.player().state.gear.crashed);
        }
    }
}

#[test]
fn a_hard_landing_folds_the_leg_that_takes_it() {
    for spec in test_jets() {
        let land = |sink: f64, bank_deg: f64| {
            let mut w = low(&spec, 75.0, sink, 2.2);
            let s = &mut w.player_mut().state;
            s.gear.deploy = 1.0;
            s.att = quat_from_euler_ned(0.0, 5f64.to_radians(), bank_deg.to_radians());
            let inputs = ControlInputs {
                gear_down: true,
                ..idle()
            };
            run(&mut w, &inputs, 25.0);
            w
        };
        // The limit that land jets are designed for, and the one of deck jets.
        let firm = land(if spec.id == "fa18c" { 6.0 } else { 3.0 }, 0.0);
        assert_eq!(firm.player().state.gear.broken, [false; 3], "{}", spec.id);
        let limit = spec.gear.leg_breaks_mps;
        let first = limit;
        let one = (0..12)
            .map(|k| land(first + 0.3 * f64::from(k), 10.0))
            .find(|w| {
                let [_, left, right] = w.player().state.gear.broken;
                right && !left
            });
        let one = one.unwrap_or_else(|| panic!("{}: no landing folds one leg", spec.id));
        assert!(one.player().is_alive(), "{}", spec.id);
        let all = land(limit + 6.0, 0.0);
        assert_eq!(
            all.player().state.gear.broken[1..],
            [true; 2],
            "{}",
            spec.id
        );
    }
}

#[test]
fn a_scraped_wingtip_hurts_only_the_wing() {
    for spec in test_jets() {
        let mut w = low(&spec, 90.0, 0.0, 0.0);
        let s = &mut w.player_mut().state;
        s.att = quat_from_euler_ned(0.0, 4f64.to_radians(), 25f64.to_radians());
        rest_on_ground(&spec, s, 0.05);
        s.vel_ned_mps.z = 2.0;
        let up = ControlInputs {
            roll: -0.6,
            pitch: 0.3,
            throttle: 1.0,
            ..ControlInputs::default()
        };
        run(&mut w, &up, 0.5);
        let p = w.player();
        let h = p.state.health;
        eprintln!("{}: {h:?} body {:.2}", spec.id, p.damage.airframe_hp);
        assert!(h.wing_r < 1.0 && h.wing_l == 1.0, "{}: {h:?}", spec.id);
        assert!(h.wing_r > 0.5 && p.damage.airframe_hp > 0.9 && p.is_alive());
    }
}

#[test]
fn wrecks_tumble_on_come_to_rest_and_stay() {
    let banks = [0.6, -0.3, 1.5, 3.0];
    let ways = test_jets()
        .into_iter()
        .flat_map(|s| banks.map(|b| (s.clone(), b)));
    for (spec, bank) in ways {
        let mut w = low(&spec, 220.0, 45.0, 30.0);
        w.player_mut().state.att = quat_from_euler_ned(0.0, -0.2, bank);
        run(&mut w, &idle(), 1.0);
        assert!(!w.player().is_alive(), "{}", spec.id);
        let hit_at = w.player().state.pos_ned_m;
        assert!(
            w.player().state.vel_ned_mps.length() > 60.0,
            "{} stuck",
            spec.id
        );
        run(&mut w, &idle(), 40.0);
        let p = w.player().state;
        eprintln!(
            "{} {bank}: slid {:.0} m, {:.1} m up",
            spec.id,
            p.pos_ned_m.x - hit_at.x,
            p.agl_m
        );
        assert!(p.pos_ned_m.x - hit_at.x > 80.0, "{}", spec.id);
        assert_eq!(p.vel_ned_mps, DVec3::ZERO, "{} moves", spec.id);
        assert!(lies_firmly(&spec, &p, &|_, _| 0.0), "{} balances", spec.id);
        assert!(
            (0.1..Hull::of(&spec).reach_m()).contains(&p.agl_m),
            "{}",
            p.agl_m
        );
        run(&mut w, &idle(), 60.0);
        assert_eq!(w.player().state.pos_ned_m, p.pos_ned_m);
        assert!(w.player().damage.on_fire);
    }
}

#[test]
fn trees_stop_or_break_a_jet() {
    let map = Map {
        water_from_m: f64::MAX,
        trees_at_m: Some(60.0),
    };
    let map: Arc<dyn GroundCover> = Arc::new(map);
    for spec in test_jets() {
        let through = |speed: f64, up_m: f64| {
            let mut w = low(&spec, speed, 0.0, up_m);
            w.set_cover(Some(Arc::clone(&map)));
            run(&mut w, &idle(), 80.0 / speed);
            w
        };
        let fast = through(200.0, 8.0);
        assert!(!fast.player().is_alive(), "{} flew through", spec.id);
        let above = through(200.0, 30.0);
        assert!(above.player().is_alive() && above.player().damage.hits_taken == 0);
        // Rolling off the taxiway into them.
        let mut slow = low(&spec, 6.0, 0.0, 0.0);
        slow.set_cover(Some(Arc::clone(&map)));
        let st = AircraftState::on_runway(&spec, 0.0, -30.0, 0.0, 0.0, 0.4);
        slow.player_mut().state = st;
        slow.player_mut().state.vel_ned_mps.x = 6.0;
        let inputs = ControlInputs {
            gear_down: true,
            ..idle()
        };
        run(&mut slow, &inputs, 10.0);
        let p = slow.player();
        assert!(
            p.is_alive() && p.state.pos_ned_m.x < 60.0,
            "{}: {}",
            spec.id,
            p.state.pos_ned_m.x
        );
    }
}

#[test]
fn water_stops_a_jet_hard_and_it_sinks() {
    let map: Arc<dyn GroundCover> = Arc::new(Map {
        water_from_m: 0.0,
        trees_at_m: None,
    });
    for spec in test_jets() {
        let mut w = low(&spec, 72.0, 1.0, 0.5);
        w.player_mut().state.pos_ned_m.x = 20.0;
        w.set_cover(Some(Arc::clone(&map)));
        run(&mut w, &idle(), 3.0);
        let p = w.player();
        eprintln!(
            "{}: {:.0} m/s after 3 s, body {:.2}, alive {}",
            spec.id,
            p.state.vel_ned_mps.length(),
            p.damage.airframe_hp,
            p.is_alive()
        );
        assert!(p.is_alive(), "{}: a careful ditching kills", spec.id);
        assert!(p.state.vel_ned_mps.length() < 50.0, "fast, {}", spec.id);
        // There is time to get out, but not for long.
        let mut afloat_s = 3.0;
        while w.player().is_alive() && afloat_s < 60.0 {
            run(&mut w, &idle(), 0.5);
            afloat_s += 0.5;
        }
        eprintln!("{}: afloat for {afloat_s:.0} s", spec.id);
        let least_s = 7.0;
        assert!((least_s..50.0).contains(&afloat_s), "{}", spec.id);
        run(&mut w, &idle(), 60.0);
        let p = w.player();
        assert_eq!(p.state.engine.health, 0.0);
        assert!(!p.is_alive() && !p.damage.on_fire, "{}", spec.id);
        assert!(
            p.state.pos_ned_m.z > SUNK_M,
            "{}: {}",
            spec.id,
            p.state.pos_ned_m.z
        );
        assert_eq!(p.state.vel_ned_mps, DVec3::ZERO);

        // Flying into it is as bad as into the ground.
        let mut w = low(&spec, 200.0, 40.0, 5.0);
        w.player_mut().state.pos_ned_m.x = 20.0;
        w.set_cover(Some(Arc::clone(&map)));
        run(&mut w, &idle(), 1.5);
        assert!(!w.player().is_alive(), "{} dived in and lived", spec.id);
    }
}

#[test]
fn jets_that_meet_in_the_air_both_suffer() {
    for spec in test_jets() {
        let at = |x: f64, y: f64| DVec3::new(x, y, -3_000.0);
        let me = AircraftState::airborne(&spec, at(0.0, 0.0), 0.0, 200.0, 0.4, 0.5);
        let mut w = CombatWorld::new(spec.clone(), me, 5);
        let head_on = std::f64::consts::PI;
        let other = AircraftState::airborne(&spec, at(300.0, 0.0), head_on, 200.0, 0.4, 0.5);
        let id = w.spawn_ai("OTHER", true, other, at(300.0, 0.0));
        // Nobody steers clear.
        w.aircraft[1].ai.as_mut().expect("pilot").drone = true;
        run(&mut w, &idle(), 1.2);
        assert!(!w.player().is_alive(), "{}", spec.id);
        assert!(w.aircraft_by_id(id).is_some_and(|a| !a.is_alive()));

        // A light touch side by side bends wings and no more.
        let gap = spec.aero.wingspan_m;
        let mut w = CombatWorld::new(spec.clone(), me, 5);
        let mut beside = AircraftState::airborne(&spec, at(0.0, gap + 1.0), 0.0, 200.0, 0.4, 0.5);
        beside.vel_ned_mps.y = -8.0;
        w.spawn_ai("OTHER", true, beside, at(0.0, 0.0));
        w.aircraft[1].ai.as_mut().expect("pilot").drone = true;
        run(&mut w, &idle(), 0.35);
        let wings = w.player().state.health;
        assert!(
            w.player().is_alive() && wings.wing_r < 1.0,
            "{}: {wings:?}",
            spec.id
        );
        assert_eq!(wings.wing_l, 1.0);
        assert!(w.aircraft_by_id(PLAYER_ID).is_some());
    }
}

#[test]
fn a_jet_that_slides_on_its_back_kills_its_pilot() {
    for spec in test_jets() {
        for (roll, lives) in [(0.0, true), (180.0, false)] {
            let mut w = low(&spec, 45.0, 0.5, 0.1);
            let s = &mut w.player_mut().state;
            s.att = quat_from_euler_ned(0.0, 0.0, f64::to_radians(roll));
            rest_on_ground(&spec, s, 0.1);
            run(&mut w, &idle(), 2.0);
            assert_eq!(w.player().is_alive(), lives, "{} at {roll}", spec.id);
        }
    }
}
