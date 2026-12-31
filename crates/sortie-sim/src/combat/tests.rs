use std::path::PathBuf;
use std::sync::Arc;

use glam::{DQuat, DVec3};

use super::*;
use crate::SIM_DT_S;
use crate::aircraft::{AircraftSpec, AircraftState, ControlInputs};
use crate::airframe::Airframe;
use crate::bombs::Bomb;
use crate::clouds::Clouds;
use crate::damage::DamageState;
use crate::frames;
use crate::ground::GroundTarget;
use crate::missile::{ActiveMissile, MissileTrack};
use crate::sensors::{GunTarget, solve_gun_lead};
use crate::stores::StoreKind;
use crate::twin;

fn load_f16c() -> AircraftSpec {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    AircraftSpec::load(&manifest.join("../../data/aircraft/f16c/aircraft.ron"))
        .expect("load f16c spec")
}

/// A client that forgets a part of this is corrected again and again.
#[test]
fn a_leaking_burning_jet_flies_the_same_for_the_server_and_a_follower() {
    let spec = load_f16c();
    let ground = |_: f64, _: f64| 0.0;
    let start = AircraftState::airborne(&spec, DVec3::NEG_Z * 3_500.0, 0.0, 250.0, 0.65, 0.85);
    let world = |follower| {
        let mut w = CombatWorld::new(spec.clone(), start, 42);
        w.follower = follower;
        w.player_mut().damage.fuel_leak_kg_s = 3.0;
        w.player_mut().damage.on_fire = true;
        w
    };
    let (mut server, mut client) = (world(false), world(true));
    let (inputs, cmds) = (
        ControlInputs {
            throttle: 0.8,
            pitch: 0.2,
            ..ControlInputs::default()
        },
        PlayerCombatCommands::default(),
    );
    let mut again = client.player().state;
    for _ in 0..240 {
        let time_s = client.sim_time_s + SIM_DT_S;
        client.fly_alone(&mut again, &inputs, time_s, &ground, SIM_DT_S);
        client.wear(&mut again, &client.player().damage, SIM_DT_S);
        server.step_tick(&inputs, &cmds, &ground, SIM_DT_S);
        client.step_tick(&inputs, &cmds, &ground, SIM_DT_S);
    }
    let truth = server.player().state;
    assert!(truth.engine.health < 0.9 && truth.fuel_kg < start.fuel_kg - 5.0);
    assert_eq!(client.player().state, truth);
    assert_eq!(again, truth);
}

#[test]
fn combat_world_is_deterministic_and_resolves_aim9_kill() {
    let spec = load_f16c();
    let ground = |_: f64, _: f64| 0.0;

    let run_once = || {
        let player =
            AircraftState::airborne(&spec, DVec3::new(0.0, 0.0, -3500.0), 0.0, 250.0, 0.65, 0.85);
        let mut world = CombatWorld::new(spec.clone(), player, 42);
        let bandit = AircraftState::airborne(
            &spec,
            DVec3::new(1800.0, 0.0, -3500.0),
            0.0,
            230.0,
            0.65,
            1.0,
        );
        let bandit_id = world.spawn_ai("BANDIT 1", false, bandit, DVec3::new(1800.0, 0.0, -3500.0));
        // Give bandit 0 flares so this test verifies a deterministic AIM-9 kill end-to-end.
        world.aircraft[1].flares_left = 0;

        let inputs = ControlInputs {
            throttle: 0.85,
            ..ControlInputs::default()
        };
        for step in 0..(10 * 120) {
            let cmds = PlayerCombatCommands {
                master_arm: true,
                fire_gun: step < 40,
                fire_missile: step == 5,
                fire_aim120: None,
                deploy_flare: false,
                drop_bomb: None,
                locked_target_id: Some(bandit_id),
            };
            world.step_tick(&inputs, &cmds, &ground, SIM_DT_S);
        }
        (
            world.player_kills,
            world.aircraft[1].damage.destroyed,
            world.aircraft[0].state.pos_ned_m,
        )
    };

    let (kills_a, dead_a, pos_a) = run_once();
    let (kills_b, dead_b, pos_b) = run_once();
    assert_eq!(kills_a, 1, "expected player AIM-9 kill");
    assert!(dead_a, "expected bandit destroyed");
    assert_eq!(kills_a, kills_b);
    assert_eq!(dead_a, dead_b);
    assert_eq!(pos_a, pos_b, "CombatWorld must be bit-exact deterministic");
}

fn flying(spec: &AircraftSpec, pos: DVec3, heading_deg: f64, mps: f64) -> AircraftState {
    AircraftState::airborne(spec, pos, heading_deg.to_radians(), mps, 0.65, 0.85)
}

#[test]
fn a_bomb_lands_on_the_predicted_point_and_wrecks_the_truck_there() {
    use crate::bombs::predict_impact;
    use crate::ground::GroundTargetKind;
    let spec = load_f16c();
    let ground = |_: f64, _: f64| 100.0;
    let start = flying(&spec, DVec3::new(0.0, 0.0, -1_600.0), 0.0, 240.0);
    let mut world = CombatWorld::new(spec, start, 5);
    let inputs = ControlInputs {
        throttle: 0.85,
        ..ControlInputs::default()
    };
    let rack = DVec3::new(-0.3, 0.15, 1.257);
    for _ in 0..120 {
        world.step_tick(&inputs, &PlayerCombatCommands::default(), &ground, SIM_DT_S);
    }
    let st = &world.player().state;
    let (pos, vel, att) = (st.pos_ned_m, st.vel_ned_mps, st.att);
    let cross = predict_impact(
        &world.bomb_spec,
        rack,
        pos,
        vel,
        att,
        &|_| DVec3::ZERO,
        &ground,
    )
    .expect("lands");
    let truck = cross.pos_ned_m + DVec3::new(9.0, 0.0, 0.0);
    let far = cross.pos_ned_m + DVec3::new(400.0, 0.0, 0.0);
    for at in [truck, far] {
        let t = GroundTarget::new(GroundTargetKind::Truck, at, 0.4);
        world.ground_targets.push(t);
    }
    let mut result = None;
    for tick in 0..(40 * 120) {
        let cmds = PlayerCombatCommands {
            master_arm: true,
            drop_bomb: (tick == 0).then_some(rack),
            ..PlayerCombatCommands::default()
        };
        let ev = world.step_tick(&inputs, &cmds, &ground, SIM_DT_S);
        assert_eq!(ev.player_bomb_dropped, tick == 0);
        result = result.or(ev.bomb_results.first().copied());
    }
    let r = result.expect("landed");
    let off = r.impact.pos_ned_m.distance(cross.pos_ned_m);
    assert!(off < 5.0, "{off:.1} m from the cross");
    assert!(r.impact.armed);
    assert!((r.miss_m.expect("scored") - 9.0).abs() < 5.0);
    assert_eq!(r.destroyed, 1);
    assert!(world.ground_targets[0].destroyed());
    assert!(!world.ground_targets[1].destroyed());
    assert!(world.player().is_alive(), "dropped from high enough");
}

#[test]
fn a_bomb_needs_master_arm_and_its_blast_does_not_spare_a_low_jet() {
    let spec = load_f16c();
    let mut world = CombatWorld::new(
        spec.clone(),
        flying(&spec, DVec3::new(0.0, 0.0, -900.0), 0.0, 230.0),
        5,
    );
    let ground = |_: f64, _: f64| 0.0;
    let safe = PlayerCombatCommands {
        drop_bomb: Some(DVec3::ZERO),
        ..PlayerCombatCommands::default()
    };
    world.step_tick(&ControlInputs::default(), &safe, &ground, SIM_DT_S);
    assert!(world.bombs.is_empty());
    // One about to land, armed, 25 m under the jet.
    let mut low = CombatWorld::new(
        spec.clone(),
        flying(&spec, DVec3::new(0.0, 0.0, -26.0), 0.0, 230.0),
        5,
    );
    let mut bomb = Bomb::release(
        &low.bomb_spec,
        PLAYER_ID,
        DVec3::new(0.0, 0.0, 25.5),
        low.player().state.pos_ned_m,
        low.player().state.vel_ned_mps + DVec3::new(0.0, 0.0, 80.0),
        DQuat::IDENTITY,
    );
    bomb.age_s = 5.0;
    low.bombs.push(bomb);
    for _ in 0..4 {
        low.step_tick(&ControlInputs::default(), &safe, &ground, SIM_DT_S);
    }
    assert!(low.player().damage.hits_taken > 0);
}

#[test]
fn two_bombs_on_the_deck_sink_a_warship() {
    use sortie_core::ships::{Ship, ShipKind, ShipPlan};
    let spec = load_f16c();
    let start = flying(&spec, DVec3::new(-4_000.0, 0.0, -2_000.0), 0.0, 200.0);
    let mut world = CombatWorld::new(spec, start, 1);
    let plan = ShipPlan {
        kind: ShipKind::Warship,
        route: vec![(0.0, 0.0), (0.0, -9_000.0)],
        closed: false,
        speed_mps: 12.0,
        start_m: 0.0,
        guard: Default::default(),
    };
    world.ships = Ship::fleet(&[plan]);
    let mut sunk = 0;
    for k in 0..2_400 {
        if k % 600 == 0 && k < 1_200 {
            // Falls for a second onto the middle of the ship.
            let there = world.ships[0].pose(world.sim_time_s + 1.0).pos_m;
            let at = frames::render_to_ned_pos(there) - DVec3::Z * 115.0;
            let down = DVec3::new(12.0, 0.0, 100.0);
            let mut bomb = Bomb::release(
                &world.bomb_spec,
                PLAYER_ID,
                DVec3::ZERO,
                at,
                down,
                DQuat::IDENTITY,
            );
            bomb.age_s = 5.0;
            world.bombs.push(bomb);
        }
        let idle = ControlInputs::default();
        let cmds = PlayerCombatCommands::default();
        let ev = world.step_tick(&idle, &cmds, &|_, _| 0.0, SIM_DT_S);
        for r in &ev.bomb_results {
            assert!(r.miss_m.is_some_and(|m| m < 0.5), "{:?}", r.miss_m);
            // On the superstructure, not in the water.
            assert!(r.impact.pos_ned_m.z < -5.0, "{}", r.impact.pos_ned_m);
            sunk += r.destroyed;
        }
    }
    assert_eq!(sunk, 1);
    assert!(world.ships[0].is_sinking());
}

#[test]
fn a_jet_just_put_on_the_runway_is_neither_hurt_nor_followed() {
    let spec = load_f16c();
    let start = AircraftState::on_runway(&spec, 0.0, 0.0, 0.0, 0.0, 0.6);
    for safe in [true, false] {
        let mut world = CombatWorld::new(spec.clone(), start, 4);
        world.player_mut().safe = safe;
        // One jet rolls through it, and a bomb lands beside it.
        let mut other = AircraftState::on_runway(&spec, 0.0, 14.0, 0.0, 0.0, 0.6);
        other.vel_ned_mps = DVec3::X * 60.0;
        world.spawn_ai("ROLLER", false, other, DVec3::ZERO);
        let [pos, down] = [DVec3::new(0.0, 25.0, -200.0), DVec3::Z * 60.0];
        let att = DQuat::from_rotation_y(-1.5);
        world.bombs.push(Bomb::release(
            &world.bomb_spec,
            2,
            DVec3::ZERO,
            pos,
            down,
            att,
        ));
        world.bombs[0].age_s = 60.0;
        assert_eq!(world.player().ir_source().alive, !safe);
        for _ in 0..600 {
            world.step_tick(
                &ControlInputs {
                    throttle: 0.0,
                    gear_down: true,
                    ..ControlInputs::default()
                },
                &PlayerCombatCommands::default(),
                &|_, _| 0.0,
                SIM_DT_S,
            );
        }
        let whole = world.player().damage == DamageState::default();
        assert_eq!(whole, safe, "{:?}", world.player().damage);
    }
}

#[test]
fn a_refit_gives_back_all_that_was_used() {
    let spec = load_f16c();
    let start = AircraftState::on_runway(&spec, 0.0, 0.0, 0.0, 0.0, 0.6);
    let mut world = CombatWorld::new(spec, start, 4);
    let gun = world.gun_spec.clone();
    assert!(!world.player().wants_service(0.6));
    let ac = world.player_mut();
    ac.state.fuel_kg *= 0.2;
    ac.state.health.wing_l = 0.5;
    ac.state.engine.health = 0.0;
    ac.state.engine.running = false;
    ac.damage.airframe_hp = 0.4;
    ac.damage.on_fire = true;
    ac.gun.rounds_left = 3;
    ac.flares_left = 0;
    ac.stores.release(StoreKind::Aim9m);
    ac.aim9_count = 1;
    assert!(ac.wants_service(0.6));
    ac.refit(0, 0.6);
    assert!(!ac.wants_service(0.6));
    assert_eq!(ac.aim9_count, START_AIM9);
    assert_eq!(ac.gun.rounds_left, gun.capacity_rounds);
    assert!(ac.state.engine.running && ac.state.engine.health == 1.0);
    assert!((ac.state.fuel_kg - start.fuel_kg).abs() < 1e-9);
    // Nobody puts a wing back on.
    ac.flares_left = 0;
    ac.state.torn.add(sortie_core::breakup::Section::WingL);
    assert!(!ac.wants_service(0.6));
}

#[test]
fn a_refit_mends_the_dead_engine_of_a_twin() {
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../data/aircraft/f15c/aircraft.ron"
    );
    let spec = AircraftSpec::load(std::path::Path::new(dir)).expect("F-15C");
    let start = AircraftState::on_runway(&spec, 0.0, 0.0, 0.0, 0.0, 0.6);
    let mut world = CombatWorld::new(spec, start, 4);
    let ac = world.player_mut();
    assert!(!ac.wants_service(0.6));
    ac.state.hurt_engine(Some(twin::LEFT), 1.0);
    ac.state.twin.as_mut().expect("a twin")[twin::LEFT].running = false;
    assert!(ac.wants_service(0.6));
    ac.refit(0, 0.6);
    assert!(ac.state.all_engines_run() && ac.state.worst_engine_health() == 1.0);
    assert!(!ac.wants_service(0.6));
}

#[test]
fn strafing_wrecks_a_truck() {
    use crate::ground::GroundTargetKind;
    let spec = load_f16c();
    let ground = |_: f64, _: f64| 0.0;
    let mut st = flying(&spec, DVec3::new(0.0, 0.0, -300.0), 0.0, 200.0);
    // Pointing down at a truck 900 m ahead.
    st.att = frames::quat_from_euler_ned(0.0, -(298.0f64 / 900.0).atan(), 0.0);
    st.vel_ned_mps = st.att * DVec3::X * 200.0;
    let mut world = CombatWorld::new(spec, st, 8);
    let at = DVec3::new(900.0, 0.0, 0.0);
    let truck = GroundTarget::new(GroundTargetKind::Truck, at, 1.2);
    world.ground_targets.push(truck);
    let cmds = PlayerCombatCommands {
        master_arm: true,
        fire_gun: true,
        ..PlayerCombatCommands::default()
    };
    let (mut dust, mut hits) = (0, 0);
    for _ in 0..240 {
        // The bore is held on the truck; flying has its own tests.
        let still = GunTarget {
            pos_ned_m: at,
            vel_ned_mps: DVec3::ZERO,
            acc_ned_mps2: DVec3::ZERO,
        };
        let pose = world.player().pose();
        if let Some((aim, _)) = solve_gun_lead(&world.gun_spec, &pose, &still, DVec3::ZERO) {
            let to = aim - pose.pos_ned_m;
            world.player_mut().state.att =
                frames::quat_from_euler_ned(0.0, (-to.z / to.x).atan(), 0.0);
        }
        let ev = world.step_tick(&ControlInputs::default(), &cmds, &ground, SIM_DT_S);
        dust += ev.ground_impacts.len();
        hits += ev.target_hits.len();
    }
    assert!(dust > 5, "misses throw up dust");
    assert!(hits >= 6, "{hits} hits");
    assert!(world.ground_targets[0].destroyed());
}

/// Gun rounds and hits of an enemy behind the player over 25 s.
fn chased(pull: f64) -> (u32, u32) {
    let spec = load_f16c();
    let ground = |_: f64, _: f64| 0.0;
    let (mut fired, mut hits) = (0, 0);
    for seed in 0..6 {
        let side = f64::from(seed as u32) * 60.0 - 150.0;
        let start = flying(&spec, DVec3::new(0.0, 0.0, -4_000.0), 0.0, 230.0);
        let mut world = CombatWorld::new(spec.clone(), start, seed);
        let from = DVec3::new(-900.0, side, -4_050.0);
        world.spawn_ai("BANDIT 1", false, flying(&spec, from, 0.0, 250.0), from);
        world.aircraft[1].aim9_count = 0;
        let inputs = ControlInputs {
            throttle: 0.9,
            pitch: pull,
            ..ControlInputs::default()
        };
        if pull > 0.0 {
            let p = &mut world.player_mut().state;
            p.att = frames::quat_from_euler_ned(0.0, 0.0, (1.0 + 8.0 * pull).recip().acos());
        }
        for _ in 0..(25 * 120) {
            let ev = world.step_tick(&inputs, &PlayerCombatCommands::default(), &ground, SIM_DT_S);
            hits += ev.gun_hits.len() as u32;
            // Only the shooting is measured.
            let p = world.player_mut();
            p.damage = DamageState::default();
            p.state.health = Default::default();
            p.state.engine.health = 1.0;
        }
        fired += world.aircraft[1].gun.rounds_fired;
    }
    (fired, hits)
}

#[test]
fn enemies_hit_a_straight_flyer_but_turning_is_a_defence() {
    let (fired_straight, straight) = chased(0.0);
    let (fired_gentle, gentle) = chased(0.12);
    let (fired_turning, turning) = chased(0.55);
    eprintln!(
        "straight {straight} of {fired_straight}, gentle {gentle} of {fired_gentle}, \
         turning {turning} of {fired_turning}"
    );
    assert!(straight > 0, "{straight} of {fired_straight}");
    assert!(
        gentle > 0,
        "{gentle} of {fired_gentle}: gives up too easily"
    );
    let rate = |hits: u32, fired: u32| f64::from(hits) / f64::from(fired.max(1));
    assert!(rate(turning, fired_turning) < 0.5 * rate(straight, fired_straight));
}

#[test]
fn passive_aim9_does_not_trigger_rwr_launch_and_unguarded_shot_does_not_track_beyond_ir() {
    let spec = load_f16c();
    let flat = |_: f64, _: f64| 0.0;
    let player =
        AircraftState::airborne(&spec, DVec3::new(0.0, 0.0, -3500.0), 0.0, 250.0, 0.65, 0.85);
    let mut world = CombatWorld::new(spec.clone(), player, 99);
    // Bandit 20 km ahead (well beyond AIM-9 IR lock range, inside radar range).
    let bandit = AircraftState::airborne(
        &spec,
        DVec3::new(20_000.0, 0.0, -3500.0),
        std::f64::consts::PI,
        240.0,
        0.65,
        0.9,
    );
    let bandit_id = world.spawn_ai(
        "BANDIT 1",
        false,
        bandit,
        DVec3::new(20_000.0, 0.0, -3500.0),
    );

    // Player fires AIM-9 at 20 km with radar lock only -> missile must launch Lost (no IR track).
    let inputs = ControlInputs {
        throttle: 0.85,
        ..ControlInputs::default()
    };
    let cmds = PlayerCombatCommands {
        master_arm: true,
        fire_gun: false,
        fire_missile: true,
        fire_aim120: None,
        deploy_flare: false,
        drop_bomb: None,
        locked_target_id: Some(bandit_id),
    };
    world.step_tick(&inputs, &cmds, &flat, SIM_DT_S);
    assert_eq!(world.missiles.len(), 1);
    assert_eq!(
        world.missiles[0].track,
        MissileTrack::Lost,
        "AIM-9 fired beyond IR seeker range must not cheat-track radar id"
    );

    // Enemy fires a passive IR AIM-9 at player -> RWR must NOT report level-2 Launch.
    world.missiles.push(ActiveMissile::launch(
        99,
        bandit_id,
        Some(PLAYER_ID),
        DVec3::new(2_000.0, 0.0, -3500.0),
        DVec3::new(-400.0, 0.0, 0.0),
        DQuat::IDENTITY,
        1.0,
        7,
    ));
    let threats = world.player_rwr_threats(&flat);
    assert!(
        // The sensor for flames may see it.
        threats.iter().all(|t| t.level < 2 || t.symbol == *b"F "),
        "passive IR AIM-9 must not trigger RWR Launch warning"
    );
}

#[test]
fn a_missile_leaves_a_bay_only_through_open_doors() {
    use crate::bays::{Bay, BaySpec};
    let spec = load_f16c();
    let at = DVec3::new(0.0, 0.0, -3500.0);
    let player = AircraftState::airborne(&spec, at, 0.0, 250.0, 0.65, 0.85);
    let mut airframe = Airframe::from(spec.clone());
    airframe.bays = Some(BaySpec::quick(Bay::Main));
    let mut world = CombatWorld::new(airframe, player, 99);
    let idle = ControlInputs {
        throttle: 0.85,
        ..ControlInputs::default()
    };
    for tick in 0..60 {
        let cmds = PlayerCombatCommands {
            master_arm: true,
            fire_missile: tick == 0,
            ..PlayerCombatCommands::default()
        };
        world.step_tick(&idle, &cmds, &|_, _| 0.0, SIM_DT_S);
        let doors = world.player().state.bays;
        if doors.open[1] < 1.0 {
            assert!(world.missiles.is_empty() && world.player().aim9_count == START_AIM9);
        }
        assert_eq!(doors.open[0], 0.0);
    }
    assert_eq!(world.missiles.len(), 1);
    assert_eq!(world.player().aim9_count, START_AIM9 - 1);
}

#[test]
fn jets_with_bays_shoot_down_a_target_and_shut_their_doors() {
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft");
    let ground = |_: f64, _: f64| 0.0;
    for id in ["f22a", "f35a"] {
        let airframe = Airframe::load(&data.join(id)).expect("airframe");
        let at = |north: f64| DVec3::new(north, 0.0, -4_000.0);
        let me = AircraftState::airborne(&airframe.spec, at(0.0), 0.0, 230.0, 0.5, 0.8);
        let target = AircraftState::airborne(&airframe.spec, at(2_000.0), 0.0, 230.0, 0.5, 0.8);
        let mut world = CombatWorld::new(airframe, me, 5);
        world.spawn_ai("BANDIT 1", false, target, at(2_000.0));
        // Nobody flies the target, so it does not drop flares.
        world.aircraft[1].ai = None;
        let idle = ControlInputs {
            throttle: 0.8,
            ..ControlInputs::default()
        };
        let mut opened = false;
        for tick in 0..(15.0 / SIM_DT_S) as usize {
            let cmds = PlayerCombatCommands {
                master_arm: true,
                fire_missile: tick == 0,
                locked_target_id: Some(2),
                ..PlayerCombatCommands::default()
            };
            world.step_tick(&idle, &cmds, &ground, SIM_DT_S);
            opened |= world.player().state.bays.open.contains(&1.0);
        }
        assert!(opened, "{id}: no door opened");
        assert_eq!(world.player().aim9_count, START_AIM9 - 1, "{id}");
        assert!(!world.aircraft[1].is_alive(), "{id}: the missile missed");
        assert_eq!(world.player().state.bays.open, [0.0; 2], "{id}");
    }
}

/// Two jets nose to nose, 3 km apart in a closed layer or in clear air.
/// The bandit has no radar picture: it faces away and must look.
fn meet(clouds: Clouds) -> CombatWorld {
    let spec = load_f16c();
    let at = |north: f64| DVec3::new(north, 0.0, -4_000.0);
    let me = AircraftState::airborne(&spec, at(0.0), 0.0, 230.0, 0.5, 0.8);
    let mut world = CombatWorld::new(spec.clone(), me, 5);
    world.clouds = clouds;
    let from = at(3_000.0);
    let bandit = AircraftState::airborne(&spec, from, 0.0, 230.0, 0.5, 0.8);
    world.spawn_ai("BANDIT 1", false, bandit, from);
    world
}

#[test]
fn clouds_hide_jets_from_eyes_and_heat_seekers_but_not_from_radar() {
    let ground = |_: f64, _: f64| 0.0;
    for cloudy in [false, true] {
        let clouds = if cloudy {
            Clouds::blanket(3_000.0, 6_000.0)
        } else {
            Clouds::default()
        };
        let mut world = meet(clouds);
        let still = ControlInputs::default();
        world.step_tick(&still, &PlayerCombatCommands::default(), &ground, SIM_DT_S);
        // The bandit flies away from the player, so only its eyes help.
        let tactic = world.aircraft[1].ai.as_ref().expect("pilot").tactic;
        assert_eq!(tactic == crate::ai::AiTactic::Patrol, cloudy, "{tactic:?}");
        let seeker = world.player_seeker(Some(2), true, &ground);
        assert_eq!(seeker.locked_target_id, (!cloudy).then_some(2));
        // Radar and the warning receiver see it either way.
        assert_eq!(world.player_radar_contacts(None, &ground).len(), 1);
        assert_eq!(world.player_rwr_threats(&ground).len(), 1);
    }
}

/// The player in an F-22A, nose to nose with an F-15C at this distance.
fn stealth_meets_eagle(range_m: f64) -> CombatWorld {
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft");
    let load = |id: &str| Airframe::load(&data.join(id)).expect("airframe");
    let (raptor, eagle) = (load("f22a"), load("f15c"));
    let at = |north: f64| DVec3::new(north, 0.0, -6_000.0);
    let me = AircraftState::airborne(&raptor.spec, at(0.0), 0.0, 250.0, 0.5, 0.8);
    let south = std::f64::consts::PI;
    let other = AircraftState::airborne(&eagle.spec, at(range_m), south, 250.0, 0.5, 0.8);
    let mut world = CombatWorld::new(raptor, me, 5);
    world.spawn_ai_in(Arc::new(eagle), "BANDIT 1", false, other, at(range_m));
    world
}

#[test]
fn a_stealthy_jet_sees_first_until_it_opens_its_doors() {
    let ground = |_: f64, _: f64| 0.0;
    let mut world = stealth_meets_eagle(12_000.0);
    let sees = |w: &CombatWorld| CombatWorld::radar_sees(&w.aircraft[1], &w.aircraft[0], &ground);
    assert_eq!(world.player_radar_contacts(None, &ground).len(), 1);
    assert!(!sees(&world));
    // Its radar is heard, but it searches and tracks nothing.
    assert_eq!(world.player_rwr_threats(&ground)[0].level, 0);
    world.aircraft[0].state.bays.open = [1.0, 1.0];
    assert!(sees(&world));
    assert_eq!(world.player_rwr_threats(&ground)[0].level, 1);
    assert!(
        sees(&stealth_meets_eagle(3_000.0)),
        "close in nothing helps"
    );
}

#[test]
fn one_press_releases_one_flare_and_one_bundle_of_chaff() {
    let mut world = meet(Clouds::default());
    let press = PlayerCombatCommands {
        deploy_flare: true,
        ..PlayerCombatCommands::default()
    };
    world.step_tick(&ControlInputs::default(), &press, &|_, _| 0.0, SIM_DT_S);
    assert_eq!((world.flares.len(), world.chaff.len()), (1, 1));
    assert_eq!(world.player().flares_left, START_FLARES - 1);
}

#[test]
fn a_jet_that_slips_into_cloud_shakes_off_an_aim9() {
    let ground = |_: f64, _: f64| 0.0;
    let mut world = meet(Clouds::default());
    let shoot = PlayerCombatCommands {
        master_arm: true,
        fire_missile: true,
        locked_target_id: Some(2),
        ..PlayerCombatCommands::default()
    };
    let still = ControlInputs::default();
    world.step_tick(&still, &shoot, &ground, SIM_DT_S);
    let idle = PlayerCombatCommands::default();
    for _ in 0..60 {
        world.step_tick(&still, &idle, &ground, SIM_DT_S);
    }
    assert_eq!(world.missiles.len(), 1);
    assert_ne!(world.missiles[0].track, MissileTrack::Lost);
    world.clouds = Clouds::blanket(3_000.0, 6_000.0);
    world.step_tick(&still, &idle, &ground, SIM_DT_S);
    assert_eq!(world.missiles[0].track, MissileTrack::Lost);
}
