use super::*;
use crate::SIM_DT_S;
use crate::aircraft::{ControlInputs, test_jets};
use crate::airfield::{Exit, RunwayEnd, TaxiRoute, arrival_route, parking_spot, taxi_route};
use crate::circuit::APPROACH_MPS;
use crate::combat::{CombatWorld, PlayerCombatCommands};
use crate::flight_test::land_north;
use crate::taxi_driver::drive;
use sortie_core::airfield::Layout;

fn field() -> Pavement {
    Pavement::new([9840.0, 7680.0], 340.0, 3000.0, 45.0)
}

/// Srinagar's runway.
fn srinagar() -> Pavement {
    Pavement::new([-10_038.3, 5_000.7], 136.05, 3_685.0, 45.0).with_layout(Layout::Srinagar)
}

/// A world with one jet that rolls at `speed` on the apron, its nose turned
/// by `turn` degrees from the runway's heading.
fn rolling(spec: &AircraftSpec, at: (f64, f64), turn: f64, speed: f64) -> CombatWorld {
    let f = field();
    let [x, z] = f.world_xz(at.0, at.1);
    let heading = f.heading_rad + turn.to_radians();
    let mut st = AircraftState::on_runway(spec, x, z, 0.0, heading, 0.5);
    st.vel_ned_mps = st.att * DVec3::X * speed;
    let mut w = CombatWorld::new(spec.clone(), st, 5);
    w.set_airfields(vec![f]);
    w
}

fn tick(w: &mut CombatWorld, inputs: &ControlInputs) -> Vec<(u32, Impact)> {
    let none = PlayerCombatCommands::default();
    w.step_tick(inputs, &none, &|_, _| 0.0, SIM_DT_S).impacts
}

fn idle() -> ControlInputs {
    ControlInputs {
        gear_down: true,
        throttle: 0.0,
        ..ControlInputs::default()
    }
}

/// Runs it for some seconds: the hardest impact.
fn run(w: &mut CombatWorld, inputs: &ControlInputs, seconds: f64) -> Option<Impact> {
    let mut hardest: Option<Impact> = None;
    for _ in 0..(seconds / SIM_DT_S) as usize {
        for (_, i) in tick(w, inputs) {
            if hardest.is_none_or(|h| i.speed_mps > h.speed_mps) {
                hardest = Some(i);
            }
        }
    }
    hardest
}

fn across_along(w: &CombatWorld) -> (f64, f64) {
    let p = w.player().state.pos_ned_m;
    field().runway_space(p.y, -p.x)
}

#[test]
fn a_box_is_met_where_it_stands_however_fast_the_other_moves() {
    let still = WorldBox {
        centre: DVec3::new(10.0, 0.0, 0.0),
        axes: DMat3::from_rotation_z(0.4),
        half: DVec3::new(0.05, 4.0, 1.0),
    };
    let moving = WorldBox {
        centre: DVec3::ZERO,
        axes: DMat3::from_rotation_y(0.2),
        half: DVec3::new(0.5, 0.3, 0.2),
    };
    for way in [11.0, 40.0, 5_000.0] {
        let m = sweep(&moving, DVec3::X * way, &still).expect("meets");
        assert!((8.5..10.0).contains(&(m.at * way)), "{way}: {m:?}");
        assert!(m.normal.x < -0.8 && (m.point.x - 9.5).abs() < 1.2, "{m:?}");
    }
    assert!(sweep(&moving, DVec3::X * 5.0, &still).is_none());
    assert!(sweep(&moving, DVec3::Y * 50.0, &still).is_none());
    assert!(sweep(&moving, DVec3::new(40.0, 0.0, -20.0), &still).is_none());
}

#[test]
fn every_jet_has_a_hull_of_its_own_as_wide_as_its_wings() {
    for jet in test_jets() {
        let hull = Hull::of(&jet);
        assert_eq!(hull.id, jet.id);
        let wide = hull.boxes.iter().map(|b| b.centre_m[1] + b.half_m[1]);
        let half_span = wide.fold(0.0, f64::max);
        let published = 0.5 * jet.aero.wingspan_m;
        // Rails and missiles on the tips may stand out.
        assert!(
            (published - 0.1..published + 0.5).contains(&half_span),
            "{}: {half_span}",
            jet.id
        );
    }
}

/// Drives a jet along a route beside the base and checks that it touches
/// nothing and stops at the end.
fn taxi(jet: &AircraftSpec, f: Pavement, route: &TaxiRoute, name: &str) {
    let start = route.points[0];
    let [x, z] = start.ground_m;
    let st = AircraftState::on_runway(jet, x, z, 0.0, start.heading_rad, 0.9);
    let mut w = CombatWorld::new(jet.clone(), st, 5);
    w.set_airfields(vec![f]);
    let mut seconds = 0.0;
    loop {
        let inputs = drive(jet, &w.player().state, route);
        let hits = tick(&mut w, &inputs);
        assert!(hits.is_empty(), "{} {name}: {hits:?}", jet.id);
        seconds += SIM_DT_S;
        let p = w.player().state.pos_ned_m;
        let place = route.nearest(p.y, -p.x).expect("place");
        assert!(place.right_m.abs() < 4.0, "{} {name}: {place:?}", jet.id);
        let still = w.player().state.vel_ned_mps.length() < 0.05;
        if inputs.brake_l >= 1.0 && still && seconds > 30.0 {
            break;
        }
        let most_s = 420.0;
        assert!(seconds < most_s, "{} {name}: {place:?}", jet.id);
    }
    let end = route.points[route.points.len() - 1];
    let st = w.player().state;
    let gap = DVec2::new(st.pos_ned_m.y, -st.pos_ned_m.x).distance(DVec2::from(end.ground_m));
    let turned = (st.euler_rad().0 - end.heading_rad).cos().clamp(-1.0, 1.0);
    let turned = turned.acos().to_degrees();
    assert!(
        gap < 4.5 && turned < 12.0,
        "{} {name}: {gap:.1} m, {turned:.0} deg",
        jet.id
    );
}

fn both_ways_are_free(f: Pavement) {
    for jet in test_jets() {
        let Some(spot) = parking_spot(&f, jet.aero.wingspan_m) else {
            continue;
        };
        for end in [RunwayEnd::Near, RunwayEnd::Far] {
            taxi(&jet, f, &taxi_route(&f, &spot, end), &format!("to {end:?}"));
        }
    }
}

#[test]
fn both_ways_to_the_runway_are_free_for_every_jet() {
    both_ways_are_free(field());
}

#[test]
fn both_ways_to_the_runway_of_srinagar_are_free_for_every_jet() {
    both_ways_are_free(srinagar());
}

fn every_way_back_is_free(f: Pavement) {
    for jet in test_jets() {
        let Some(spot) = parking_spot(&f, jet.aero.wingspan_m) else {
            continue;
        };
        for run in [RunwayEnd::Near, RunwayEnd::Far] {
            for exit in [Exit::Middle, Exit::Last] {
                let route = arrival_route(&f, &spot, run, exit);
                taxi(&jet, f, &route, &format!("back, {run:?} {exit:?}"));
            }
        }
    }
}

#[test]
fn every_way_back_to_the_stand_is_free_for_every_jet() {
    every_way_back_is_free(field());
}

#[test]
fn every_way_back_to_the_stand_of_srinagar_is_free_for_every_jet() {
    every_way_back_is_free(srinagar());
}

#[test]
fn a_parked_jet_stops_every_jet_and_hurts_it_by_speed() {
    let (across, along) = stand_m(1);
    for jet in test_jets() {
        let mut last = 0.0;
        for speed in [1.5, 5.0, 9.0] {
            // From the side, a few metres from the wing of the jet on stand 1.
            let start = along - Hull::of(&jet).reach_m() - 0.5 * jet.aero.wingspan_m - 1.0;
            let mut w = rolling(&jet, (across, start), 0.0, speed);
            let hit = run(&mut w, &idle(), 12.0).expect("a hit");
            let (_, now) = across_along(&w);
            assert!(
                now < along,
                "{} at {speed}: went through to {now:.1}",
                jet.id
            );
            let p = w.player();
            assert!(
                p.is_alive() && !p.state.gear.crashed,
                "{} at {speed}: {hit:?}",
                jet.id
            );
            let h = &p.state.health;
            let lost = (5.0 - h.wing_l - h.wing_r - h.tail_l - h.tail_r - h.fin)
                + (1.0 - p.damage.airframe_hp)
                + (1.0 - p.state.engine.health);
            assert!(lost > last, "{} at {speed}: {lost}", jet.id);
            assert!(speed > 2.0 || lost < 0.05, "{} at {speed}: {lost}", jet.id);
            last = lost;
        }
    }
}

#[test]
fn a_fast_jet_does_not_get_through_a_wall_and_does_not_survive_it() {
    for jet in test_jets() {
        for speed in [30.0, 90.0, 300.0] {
            // The blast wall at 220.5 along is one metre thick.
            let mut w = rolling(&jet, (229.0, 180.0), 0.0, speed);
            w.player_mut().state.pos_ned_m.z -= 0.3;
            run(&mut w, &idle(), 2.0).expect("a hit");
            let (_, now) = across_along(&w);
            assert!(now < 221.0, "{} at {speed}: {now:.1}", jet.id);
            assert!(!w.player().is_alive());
        }
    }
}

#[test]
fn idle_thrust_against_a_building_holds_still_and_harms_nothing() {
    for jet in test_jets() {
        // The lean-to beside the hangar; its side is at 148 along.
        let reach = Hull::of(&jet).reach_m();
        let mut w = rolling(&jet, (254.0, 156.0 + reach + 1.0), 180.0, 0.0);
        let push = ControlInputs {
            throttle: 0.25,
            ..idle()
        };
        let seconds = 25.0;
        run(&mut w, &push, seconds).unwrap_or_else(|| panic!("{}: no touch", jet.id));
        let there = w.player().state;
        run(&mut w, &push, 5.0);
        let p = w.player();
        assert!(
            p.state.vel_ned_mps.length() < 0.3,
            "{}: {:?}",
            jet.id,
            p.state.vel_ned_mps
        );
        assert!(
            p.state.pos_ned_m.distance(there.pos_ned_m) < 1.0,
            "{}",
            jet.id
        );
        assert!(p.damage.airframe_hp > 0.9 && p.is_alive(), "{}", jet.id);
    }
}

#[test]
fn a_wingtip_that_catches_a_pole_turns_the_jet() {
    for jet in test_jets() {
        // The floodlight at 219 across, 200 along, near the right wingtip.
        let out = 0.5 * jet.aero.wingspan_m - 0.6;
        let mut w = rolling(&jet, (219.0 - out, 172.0), 0.0, 6.0);
        let mut turned = 0.0_f64;
        let mut hit = None;
        for _ in 0..960 {
            hit = hit.or(tick(&mut w, &idle()).first().map(|h| h.1));
            turned = turned.max(w.player().state.omega_body_rad_s.z);
        }
        let hit = hit.expect("a hit");
        assert_eq!(hit.part, HitPart::WingRight, "{}", jet.id);
        assert!(turned > 0.1, "{}: {turned}", jet.id);
        let h = w.player().state.health;
        assert!(h.wing_r < 1.0 && h.wing_l == 1.0, "{}: {h:?}", jet.id);
    }
}

#[test]
fn a_client_that_flies_the_crash_again_gets_what_the_server_got() {
    let jet = &test_jets()[0];
    let (across, along) = stand_m(1);
    let mut server = rolling(jet, (across, along - 24.0), 0.0, 6.0);
    let mut client = server.clone();
    client.follower = true;
    let mut again = client.player().state;
    let ground = |_: f64, _: f64| 0.0;
    for k in 1..=720 {
        client.fly_alone(
            &mut again,
            &idle(),
            f64::from(k) * SIM_DT_S,
            &ground,
            SIM_DT_S,
        );
        client.wear(&mut again, &client.player().damage, SIM_DT_S);
        tick(&mut server, &idle());
        tick(&mut client, &idle());
        assert_eq!(client.player().damage.airframe_hp, 1.0);
        assert_eq!(again.pos_ned_m, client.player().state.pos_ned_m);
        assert_eq!(again.health, server.player().state.health);
        // The server's leak lightens the jet a little sooner.
        let gap = again.pos_ned_m.distance(server.player().state.pos_ned_m);
        assert!(gap < 0.01, "{gap}");
    }
    assert!(server.player().damage.airframe_hp < 1.0);
}

#[test]
fn the_air_above_and_the_runway_are_free() {
    for f in [field(), srinagar()] {
        let s = Solids::of(&f);
        for b in &s.boxes {
            let (across, _) = f.runway_space(b.at.y, -b.at.x);
            // The carts beside the parked jets come nearest; on the other side
            // nothing stands near the runway.
            let clear = across - b.reach_m > 51.0 + f.layout.taxi_m();
            assert!(clear || across + b.reach_m < -75.0, "{across}");
            assert!(b.middle_m + b.half.z < HIGHEST_M - 10.0);
        }
        assert!(s.parked.len() == PARKED_STANDS.len());
    }
}

#[test]
fn take_off_and_landing_beside_the_base_touch_nothing() {
    let f = Pavement::new([0.0, 0.0], 0.0, 3_000.0, 45.0);
    let world = |jet: &AircraftSpec, st: AircraftState| {
        let mut w = CombatWorld::new(jet.clone(), st, 5);
        w.set_airfields(vec![f]);
        w
    };
    for jet in test_jets() {
        let fuel = 0.9;
        let st = AircraftState::on_runway(&jet, 0.0, 1_260.0, 0.0, 0.0, fuel);
        let mut w = world(&jet, st);
        let (seconds, highest) = (30.0, 12.0);
        for _ in 0..(seconds / SIM_DT_S) as usize {
            let st = &w.player().state;
            let nose_up = st.euler_rad().1.to_degrees();
            let rotate = st.tas_mps > jet.targets.rotate_speed_mps;
            let inputs = ControlInputs {
                pitch: f64::from(u8::from(rotate)) * ((highest - nose_up) * 0.1).clamp(0.0, 0.7),
                throttle: 1.0,
                ..idle()
            };
            let hits = tick(&mut w, &inputs);
            assert!(hits.is_empty(), "{}: {hits:?}", jet.id);
        }
        assert!(
            w.player().is_alive() && w.player().state.agl_m > 100.0,
            "{}",
            jet.id
        );

        let start = DVec3::new(-3_400.0, 0.0, -130.0);
        let mut st = AircraftState::airborne(&jet, start, 0.0, APPROACH_MPS + 2.0, 0.3, 0.3);
        st.gear.deploy = 1.0;
        let mut w = world(&jet, st);
        let seconds = 90.0;
        for _ in 0..(seconds / SIM_DT_S) as usize {
            let inputs = land_north(&jet, &w.player().state);
            assert!(tick(&mut w, &inputs).is_empty(), "{}", jet.id);
        }
        let p = w.player();
        assert!(
            p.is_alive() && p.state.vel_ned_mps.length() < 3.0,
            "{}",
            jet.id
        );
        assert!(
            f.on_runway(p.state.pos_ned_m.y, -p.state.pos_ned_m.x),
            "{}",
            jet.id
        );
    }
}
