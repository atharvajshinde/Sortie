use std::path::Path;

use sortie_core::ships::ShipKind;
use sortie_net::protocol::Start;
use sortie_sim::aircraft::{AircraftSpec, START_FUEL_FRACTION};

use super::*;
use crate::start_place::StartPlace;

#[test]
fn enemy_pilots_turn_smoothly_towards_the_nearest_enemy() {
    let mut g = Glance::default();
    // To the right, above, a little behind.
    let enemy = DVec3::new(-200.0, 900.0, -300.0);
    for _ in 0..180 {
        let was = g.yaw_rad;
        g.step(Some(enemy), 1.0 / 60.0);
        assert!((g.yaw_rad - was).abs() < 0.08);
    }
    assert!((1.6..1.9).contains(&g.yaw_rad) && g.pitch_rad > 0.2);
    for _ in 0..300 {
        g.step(Some(DVec3::X * 9000.0), 1.0 / 60.0);
    }
    assert!(g.yaw_rad.abs() < 0.01);
}

/// Flies `hold` for `s` seconds at 60 fps and gives the pilot's poses.
fn ride(
    s: &mut FlightSession,
    terrain: &Terrain,
    seconds: f64,
    hold: ControlInputs,
) -> Vec<sortie_render::pilot_body::PilotPose> {
    let dt = 1.0 / 60.0;
    (0..(seconds / dt) as u32)
        .map(|_| {
            s.inputs = hold;
            s.step_sim(terrain, dt, None);
            s.build_scene(terrain, &FreeCamera::default_start(), 640, 360, dt);
            s.body.pose(1.0)
        })
        .collect()
}

#[test]
fn the_pilots_body_feels_the_jet_and_sits_still_when_it_does() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let terrain = Terrain::load(&data.join("terrain/sierra")).expect("terrain");
    let jet = data.join("aircraft/f16c");
    let start = |on_runway| {
        FlightSession::new(
            AircraftSpec::load(&jet.join("aircraft.ron")).expect("f16c"),
            StoresSpec::load(&jet.join("stores.ron")).expect("stores"),
            0,
            &terrain,
            Vec3::new(0.0, 0.9, 4.4),
            if on_runway {
                StartPlace::Runway
            } else {
                StartPlace::Air
            },
            CameraMode::Cockpit,
        )
    };
    let widest = |all: &[sortie_render::pilot_body::PilotPose]| {
        all.iter().map(|p| p.tilt_rad.abs()).fold(0.0, f32::max)
    };
    let mut s = start(false);
    let level = s.inputs;
    let calm = ride(&mut s, &terrain, 4.0, level);
    let roll = ControlInputs { roll: 1.0, ..level };
    let rolling = ride(&mut s, &terrain, 0.6, roll);
    let after = ride(&mut s, &terrain, 1.5, level);
    let pull = ControlInputs {
        pitch: 1.0,
        ..level
    };
    let pulling = ride(&mut s, &terrain, 1.5, pull);
    assert!(widest(&calm[120..]) < 0.02, "{}", widest(&calm[120..]));
    assert!(widest(&rolling) > 0.03, "{}", widest(&rolling));
    // Rolling right carries the seat to the right: the body stays left.
    let first = rolling.iter().find(|p| p.tilt_rad.abs() > 0.02);
    assert!(first.is_some_and(|p| p.tilt_rad < 0.0));
    assert!(after.iter().any(|p| p.tilt_rad > 0.02));
    let low = pulling.iter().map(|p| p.push_m.y).fold(0.0, f32::min);
    assert!((-0.05..-0.015).contains(&low), "{low}");
    for w in [calm, rolling, after, pulling].concat().windows(2) {
        assert!((w[1].tilt_rad - w[0].tilt_rad).abs() < 0.025, "{w:?}");
        assert!(w[1].push_m.distance(w[0].push_m) < 0.012, "{w:?}");
    }

    let mut s = start(true);
    let parked = s.inputs;
    let sitting = ride(&mut s, &terrain, 5.0, parked);
    for w in sitting[180..].windows(2) {
        assert!((w[1].tilt_rad - w[0].tilt_rad).abs() < 5e-4, "{w:?}");
        assert!(w[1].push_m.distance(w[0].push_m) < 5e-4, "{w:?}");
    }
}

#[test]
fn a_parked_jet_stops_the_players_and_it_is_told_felt_and_heard() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let terrain = Terrain::load(&data.join("terrain/sierra")).expect("sierra terrain");
    let jet = data.join("aircraft/f16c");
    let mut s = FlightSession::new(
        AircraftSpec::load(&jet.join("aircraft.ron")).expect("f16c"),
        StoresSpec::load(&jet.join("stores.ron")).expect("stores"),
        0,
        &terrain,
        Vec3::new(0.0, 0.9, 4.4),
        StartPlace::Runway,
        CameraMode::Cockpit,
    );
    // On the apron, rolling at the jet on stand 1 from its side.
    let field = s.pavements[0];
    let (across, along) = sortie_core::airfield::stand_m(1);
    let [x, z] = field.world_xz(across, along - 17.0);
    let st = &mut s.world.player_mut().state;
    st.pos_ned_m = DVec3::new(-z, x, st.pos_ned_m.z);
    st.vel_ned_mps = st.att * DVec3::X * 6.0;
    let hold = ControlInputs {
        throttle: 0.0,
        ..s.inputs
    };
    let (mut told, mut heard) = (false, 0.0_f32);
    for _ in 0..300 {
        ride(&mut s, &terrain, 1.0 / 60.0 + 1e-9, hold);
        told |= s.note.is_some_and(|n| n.0.contains("COLLISION"));
        heard = heard.max(s.audio_frame(false).touchdown);
    }
    let own = s.world.player();
    let p = own.state.render_pos_m();
    assert!(field.runway_space(p.x, p.z).1 < along - 5.0, "went through");
    assert!(told && heard > 0.9, "told {told}, heard {heard}");
    assert!(own.is_alive() && own.damage.airframe_hp < 0.99);
}

#[test]
fn runways_are_named_by_their_heading() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/terrain");
    // The last one follows the compass, not the true heading of 136.5 degrees.
    for (map, name) in [
        ("sierra", "RWY34"),
        ("nordland", "RWY07"),
        ("himalayas", "RWY13"),
    ] {
        let t = Terrain::load(&dir.join(map)).expect("map");
        assert_eq!(runway_name(&t.desc.airfields[0]).as_str(), name);
    }
}

#[test]
fn a_jet_floats_on_the_sea_and_then_sinks() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let terrain = Terrain::load(&data.join("terrain/nordland")).expect("nordland");
    let jet = data.join("aircraft/f16c");
    let mut s = FlightSession::new(
        AircraftSpec::load(&jet.join("aircraft.ron")).expect("f16c"),
        StoresSpec::load(&jet.join("stores.ron")).expect("stores"),
        0,
        &terrain,
        Vec3::new(0.0, 0.9, 4.4),
        StartPlace::Runway,
        CameraMode::Cockpit,
    );
    let hold = s.inputs;
    ride(&mut s, &terrain, 1.0, hold);
    assert!(s.world.player().is_alive(), "on the runway");
    // A careful ditching on the open sea, without wheels.
    let hold = ControlInputs {
        gear_down: false,
        throttle: 0.0,
        pitch: 0.05,
        ..hold
    };
    let st = &mut s.world.player_mut().state;
    st.gear.deploy = 0.0;
    st.att = frames::quat_from_euler_ned(0.0, 8.0_f64.to_radians(), 0.0);
    st.omega_body_rad_s = DVec3::ZERO;
    st.vel_ned_mps = DVec3::new(74.0, 0.0, 0.8);
    st.pos_ned_m = DVec3::new(-60_000.0, -60_000.0, -2.6);
    ride(&mut s, &terrain, 5.0, hold);
    assert!(s.world.player().state.gear.over_water, "on the sea");
    assert!(s.world.player().is_alive(), "time to eject");
    ride(&mut s, &terrain, 50.0, hold);
    assert!(!s.world.player().is_alive(), "it stays afloat");
    // The sea goes on where the map ends.
    assert!(s.cover.is_water(-300_000.0, 0.0));
}

#[test]
fn wings_bend_and_metal_clinks_in_a_hard_turn_only() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let terrain = Terrain::load(&data.join("terrain/sierra")).expect("terrain");
    let jet = data.join("aircraft/f16c");
    let mut s = FlightSession::new(
        AircraftSpec::load(&jet.join("aircraft.ron")).expect("f16c"),
        StoresSpec::load(&jet.join("stores.ron")).expect("stores"),
        0,
        &terrain,
        Vec3::new(0.0, 0.9, 4.4),
        StartPlace::Air,
        CameraMode::Cockpit,
    );
    let level = s.inputs;
    let mut fly = |hold: ControlInputs, seconds: f64| {
        let (mut work, mut groan, mut rise) = (0.0_f32, 0.0_f32, 0.0_f32);
        for _ in 0..(seconds * 60.0) as u32 {
            ride(&mut s, &terrain, 1.0 / 60.0 + 1e-9, hold);
            let heard = s.audio_frame(false).frame;
            work = work.max(heard.work[0]);
            groan = groan.max(heard.groan[0]);
            rise = rise.max(s.flex_of(s.world.player().id, Flexing::shape).wing_m[0]);
        }
        eprintln!("work {work:.2}, groan {groan:.2}, tip {rise:.3} m");
        (work, groan, rise)
    };
    fly(level, 2.0);
    let calm = fly(level, 3.0);
    let turn = fly(
        ControlInputs {
            pitch: 1.0,
            throttle: 1.0,
            ..level
        },
        2.0,
    );
    let roll = fly(ControlInputs { roll: 1.0, ..level }, 0.6);
    assert!(calm.0 < 0.05 && calm.1 == 0.0 && calm.2 < 0.03, "{calm:?}");
    assert!(turn.0 > 0.2 && turn.1 > 0.2 && turn.2 > 0.10, "{turn:?}");
    assert!(roll.0 > 0.1, "{roll:?}");
}

/// Largest difference between how far the jet moves in a frame and
/// speed x time, as a fraction: (latest tick, as drawn).
fn worst_step_error(refresh_hz: f64) -> (f64, f64) {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let terrain = Terrain::load(&data.join("terrain/sierra")).expect("terrain");
    let spec = AircraftSpec::load(&data.join("aircraft/f16c/aircraft.ron")).expect("f16c");
    let stores = StoresSpec::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft/f16c/stores.ron"),
    )
    .expect("stores");
    let mut s = FlightSession::new(
        spec,
        stores,
        0,
        &terrain,
        Vec3::ZERO,
        StartPlace::Air,
        CameraMode::Chase,
    );
    let positions = |s: &FlightSession| {
        let p = s.world.player();
        [p.state.render_pos_m(), s.blend().aircraft(p).render_pos_m()]
    };
    s.step_sim(&terrain, 0.05, None);
    let mut last = positions(&s);
    let mut worst = [0.0_f64; 2];
    for k in 0..600 {
        // Frame times wander by 5%, as under a real vertical sync.
        let dt = (1.0 + 0.05 * (f64::from(k) * 2.399).sin()) / refresh_hz;
        s.step_sim(&terrain, dt, None);
        let now = positions(&s);
        let expected = s.world.player().state.vel_ned_mps.length() * dt;
        for i in 0..2 {
            let error = (now[i].distance(last[i]) / expected - 1.0).abs();
            worst[i] = worst[i].max(error);
        }
        last = now;
    }
    (worst[0], worst[1])
}

#[test]
fn the_jet_moves_evenly_at_any_refresh_rate() {
    for hz in [60.0, 120.0, 144.0] {
        let (tick, drawn) = worst_step_error(hz);
        eprintln!(
            "{hz} fps: worst step error {:.1}% on ticks, {:.3}% as drawn",
            tick * 100.0,
            drawn * 100.0
        );
        assert!(drawn < 0.01, "{hz} fps: {drawn}");
    }
}

fn mission_session(id: &str) -> (Terrain, FlightSession) {
    mission_in("f16c", id)
}

/// The mission `id` in this kind of jet.
pub(super) fn mission_in(jet: &str, id: &str) -> (Terrain, FlightSession) {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let missions = sortie_script::discover_missions(&data).expect("missions");
    let at = missions.iter().position(|m| m.desc.id == id).expect(id);
    let map = data.join("terrain").join(&missions[at].desc.theatre);
    let terrain = Terrain::load(&map).expect("map");
    let jet = data.join("aircraft").join(jet);
    let mut s = FlightSession::new(
        AircraftSpec::load(&jet.join("aircraft.ron")).expect("jet"),
        StoresSpec::load(&jet.join("stores.ron")).expect("stores"),
        0,
        &terrain,
        Vec3::ZERO,
        StartPlace::Air,
        CameraMode::Chase,
    );
    s.start_mission(at, &missions[at], &terrain).expect("start");
    (terrain, s)
}

#[test]
fn a_film_shows_the_same_flight_at_any_speed() {
    let (terrain, mut s) = mission_session("13_coast_depot");
    for k in 0..1500_i32 {
        let t = f64::from(k);
        // Frames of 3 to 40 ms: some hold no tick, some hold four.
        let dt = 0.0215 + 0.0185 * (t * 2.399).sin();
        s.inputs.pitch = 0.12 + 0.25 * (t * 0.013).sin();
        s.inputs.roll = 0.3 * (t * 0.05).sin();
        s.inputs.throttle = 0.9;
        s.pending_fire_gun = k % 50 < 10;
        s.pending_fire_missile = k % 400 == 100;
        s.pending_deploy_flare = k % 90 == 0;
        s.pending_drop_bomb = k == 300 || k == 700;
        if k == 600 {
            s.world.wind = Wind::new(sortie_sim::wind::WindLevel::Strong, 9);
        }
        s.step_sim(&terrain, dt, None);
    }
    let film = s.take_film().expect("film");
    assert!((film.duration_s() - s.world.sim_time_s).abs() < 1e-6);

    let (_, mut again) = mission_session("13_coast_depot");
    again.show_film(film);
    for k in 0.. {
        if again.projector.as_ref().is_none_or(Projector::is_over) {
            break;
        }
        let speed = [1.0, 4.0, 0.25][k % 3];
        again.step_sim(&terrain, speed / 60.0, None);
    }
    let end = |s: &FlightSession| {
        let w = &s.world;
        let jets: Vec<_> = w
            .aircraft
            .iter()
            .map(|a| {
                (
                    a.id,
                    a.state,
                    a.gun.rounds_left,
                    a.aim9_count,
                    a.flares_left,
                )
            })
            .collect();
        let hits = (w.player_hits, w.player_kills, w.projectiles.len());
        (jets, hits, w.sim_time_s, s.stores().count(StoreKind::Mk82))
    };
    assert!(s.world.player().is_alive(), "the test pilot crashed");
    assert!(s.world.player().aim9_count < s.world.player().aim9_carried);
    assert_eq!(s.stores().used(StoreKind::Mk82), 2);
    assert_eq!(format!("{:?}", end(&again)), format!("{:?}", end(&s)));
}

/// A film starts with ships that are whole and ends with the same harm.
#[test]
fn a_film_burns_the_same_ship() {
    let fly = |plan: Option<ShipPlan>| {
        let (terrain, mut s) = mission_session("13_coast_depot");
        s.set_traffic(plan.into_iter().collect());
        let ground = |x: f64, z: f64| terrain.height_at(x, z);
        let mut mark = None;
        for k in 0..1500 {
            s.inputs.throttle = 0.7;
            if k == 60 {
                s.pending_drop_bomb = true;
                mark = s.bomb_impact(&s.world.player().state, &ground);
            }
            s.step_sim(&terrain, 1.0 / 60.0, None);
        }
        (terrain, s, frames::ned_to_render_pos(mark.expect("a mark")))
    };
    let (.., at) = fly(None);
    let plan = ShipPlan {
        kind: ShipKind::Warship,
        route: vec![(at.x - 500.0, at.z), (at.x + 500.0, at.z)],
        closed: false,
        speed_mps: 0.2,
        start_m: 500.0,
        guard: Default::default(),
    };
    let (terrain, mut s, _) = fly(Some(plan.clone()));
    let harm = s.world.ships[0].harm;
    assert!(harm.fire_m.is_some(), "missed: {harm:?}");

    let film = s.take_film().expect("film");
    let (_, mut again) = mission_session("13_coast_depot");
    again.set_traffic(vec![plan]);
    again.show_film(film);
    while !again.projector.as_ref().is_none_or(Projector::is_over) {
        again.step_sim(&terrain, 1.0 / 40.0, None);
    }
    assert_eq!(again.world.ships[0].harm, harm);
}

/// A crash demo of free flight, until the dark is over or time is up.
/// Returns the seconds in the cockpit, in the dark and with sound in it.
fn end_of(demo: CrashDemo, on: bool) -> (FlightSession, [f64; 3]) {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let terrain = Terrain::load(&data.join("terrain/sierra")).expect("sierra terrain");
    let jet = data.join("aircraft/f16c");
    let mut s = FlightSession::new(
        AircraftSpec::load(&jet.join("aircraft.ron")).expect("f16c"),
        StoresSpec::load(&jet.join("stores.ron")).expect("stores"),
        0,
        &terrain,
        Vec3::new(0.0, 0.9, 4.4),
        StartPlace::Air,
        CameraMode::Chase,
    );
    s.setup_crash_demo(demo, &terrain);
    s.ending.on = on;
    let (mut scene, mut dark, mut loud) = (0.0, 0.0, 0.0);
    let dt = 1.0 / 60.0 + 1e-9;
    for _ in 0..1_500 {
        let hold = s.inputs;
        ride(&mut s, &terrain, dt, hold);
        if s.ending.is_falling() {
            scene += dt;
            assert_eq!(s.camera.mode, CameraMode::Cockpit);
        }
        if s.ending.is_dark() {
            dark += dt;
            loud += if s.audio_frame(false).silent { 0.0 } else { dt };
        }
        if s.ending.is_over() {
            break;
        }
    }
    (s, [scene, dark, loud])
}

#[test]
fn a_hopeless_dive_ends_in_the_cockpit_and_then_in_the_dark() {
    let (mut s, [scene, dark, loud]) = end_of(CrashDemo::Dive, true);
    assert!(!s.world.player().is_alive());
    assert!((1.0..5.0).contains(&scene), "{scene:.1} s of scene");
    assert!(
        (2.9..3.2).contains(&dark) && loud == 0.0,
        "{dark:.1} s dark"
    );
    s.take_new_jet(Start::Runway);
    assert!(s.feet_on_brakes, "it must not roll into the one in front");
    s.take_new_jet(Start::Air);
    assert!(!s.feet_on_brakes);
    assert_eq!(s.camera.mode, CameraMode::Chase, "the view is not back");
    assert!(!s.ending.is_running());

    let (s, [scene, dark, _]) = end_of(CrashDemo::Dive, false);
    assert!(!s.world.player().is_alive());
    assert_eq!((scene, dark), (0.0, 0.0), "it was turned off");
    assert_eq!(s.camera.mode, CameraMode::Chase);
}

#[test]
fn leaving_the_jet_ends_in_the_dark_with_the_scene_on_or_off() {
    for on in [true, false] {
        let (s, [scene, dark, loud]) = end_of(CrashDemo::Eject, on);
        // One second in the jet, then the parachute if it is wanted.
        let took_s = s.time_s;
        let expected = if on { 18.0..20.5 } else { 4.0..6.0 };
        assert!(expected.contains(&took_s), "{took_s:.1} s, scene {on}");
        assert_eq!(scene, 0.0);
        assert!(
            (2.9..3.2).contains(&dark) && loud == 0.0,
            "{dark:.1} s dark"
        );
        let me = s.world.player();
        assert!(me.is_alive() && !me.is_manned(), "the jet flies on");
    }
}

#[test]
fn a_landing_without_wheels_shows_no_scene() {
    let (s, [scene, dark, _]) = end_of(CrashDemo::Belly, true);
    assert!(s.world.player().is_alive());
    assert_eq!((scene, dark), (0.0, 0.0));
    assert_eq!(s.camera.mode, CameraMode::Chase);
}

#[test]
fn smart_mission_start_picks_weapon_mode_and_auto_locks() {
    let (_, gunnery) = mission_session("03_gunnery");
    assert_eq!(gunnery.hud_mode, HudMode::Gun);
    assert!(gunnery.locked_target_id.is_some());

    let (_, missiles) = mission_session("04_missiles");
    assert_eq!(missiles.hud_mode, HudMode::Aim9);
    assert!(missiles.locked_target_id.is_some());

    let (_, bombing) = mission_session("06_bombing");
    assert_eq!(bombing.hud_mode, HudMode::Bomb);
    assert_eq!(bombing.locked_target_id, None);

    let (_, radar) = mission_session("15_radar_missiles");
    assert_eq!(radar.hud_mode, HudMode::Aim120);
    assert!(radar.locked_target_id.is_some());

    let (_, handling) = mission_session("00_handling");
    assert_eq!(handling.hud_mode, HudMode::Nav);
    assert_eq!(handling.locked_target_id, None);

    let (_, cold) = mission_session("02_cold_start");
    assert_eq!(cold.hud_mode, HudMode::Nav);
    assert_eq!(cold.locked_target_id, None);
    assert!(!cold.master_arm);

    let (_, intercept) = mission_session("02_intercept");
    assert_eq!(intercept.hud_mode, HudMode::Nav);
    assert_eq!(intercept.locked_target_id, None);

    let (_, eclipse) = mission_in("xf15", "21_moon_shadow");
    assert_eq!(eclipse.hud_mode, HudMode::Nav);
    assert_eq!(eclipse.locked_target_id, None);
    assert!(!eclipse.armed());
}

#[test]
fn lead_and_lcos_gun_sights_project_on_opposite_sides_of_a_crossing_target() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let terrain = Terrain::load(&data.join("terrain/sierra")).expect("terrain");
    let jet = data.join("aircraft/f16c");
    let mut s = FlightSession::new(
        AircraftSpec::load(&jet.join("aircraft.ron")).expect("f16c"),
        StoresSpec::load(&jet.join("stores.ron")).expect("stores"),
        0,
        &terrain,
        Vec3::new(0.0, 0.9, 4.4),
        StartPlace::Air,
        CameraMode::Cockpit,
    );
    let p = s.world.player().state;
    let fwd = (p.att * DVec3::X).normalize();
    let right = (p.att * DVec3::Y).normalize();
    let heading = right.y.atan2(right.x);
    // Target 600 m dead ahead, crossing hard to the right at 200 m/s.
    let tgt_state = AircraftState::airborne(
        &s.world.airframe.spec,
        p.pos_ned_m + fwd * 600.0,
        heading,
        200.0,
        START_FUEL_FRACTION,
        1.0,
    );
    let tid = s.world.spawn_ai("DRONE", false, tgt_state, p.pos_ned_m);
    s.locked_target_id = Some(tid);
    s.hud_mode = HudMode::Gun;

    s.gun_sight = GunSightMode::Lead;
    let sc_lead = s.build_scene(&terrain, &FreeCamera::default_start(), 1280, 720, 0.0);
    let cue_lead = sc_lead
        .cockpit
        .expect("cockpit")
        .hud
        .target
        .expect("target");
    let lead_u = cue_lead.gun_pipper_uv.expect("lead pipper")[0];

    s.gun_sight = GunSightMode::Lcos;
    let sc_lcos = s.build_scene(&terrain, &FreeCamera::default_start(), 1280, 720, 0.0);
    let cue_lcos = sc_lcos
        .cockpit
        .expect("cockpit")
        .hud
        .target
        .expect("target");
    let lcos_u = cue_lcos.gun_pipper_uv.expect("lcos pipper")[0];

    assert!(
        lead_u > cue_lead.screen_u + 0.02,
        "lead circle must project ahead (right) of rightward-crossing target: {lead_u} vs {}",
        cue_lead.screen_u
    );
    assert!(
        lcos_u < cue_lcos.screen_u - 0.02,
        "LCOS pipper must project behind (left) of rightward-crossing target: {lcos_u} vs {}",
        cue_lcos.screen_u
    );
}

#[test]
fn firing_safety_and_missile_lock_gating_give_clear_feedback() {
    let (terrain, mut s) = mission_session("00_handling");
    let blank_frame = || {
        sortie_input::InputMapper::new(sortie_input::InputConfig::default_profile()).evaluate(
            &sortie_input::InputSnapshot::default(),
            0.0,
            0.0,
        )
    };
    let press_action = |s: &mut FlightSession, action: ButtonAction| {
        let mut f = blank_frame();
        f.pressed[action.index()] = true;
        f.held[action.index()] = true;
        s.apply_action_frame(&f, &terrain);
    };

    // 1. Master arm safe blocks gun and missile with explicit note.
    s.master_arm = false;
    press_action(&mut s, ButtonAction::FireGun);
    assert!(!s.pending_fire_gun);
    assert_eq!(s.note.map(|n| n.0), Some("MASTER ARM SAFE — PRESS N"));

    // 2. Pulling gun trigger in NAV while armed switches to Gun and fires.
    s.master_arm = true;
    s.hud_mode = HudMode::Nav;
    press_action(&mut s, ButtonAction::FireGun);
    assert_eq!(s.hud_mode, HudMode::Gun);
    assert!(s.pending_fire_gun);

    // 3. Require missile lock ON blocks blind AIM-9 launch in Gun/Aim9 and switches to Aim9.
    s.require_missile_lock = true;
    s.pending_fire_missile = false;
    press_action(&mut s, ButtonAction::FireMissile);
    assert_eq!(s.hud_mode, HudMode::Aim9);
    assert!(!s.pending_fire_missile);
    assert_eq!(s.note.map(|n| n.0), Some("NO IR LOCK — TARGET IN CIRCLE"));

    // 4. Target too far -> explicit TOO FAR FOR AIM-9 note.
    let p = s.world.player().state;
    let fwd = (p.att * DVec3::X).normalize();
    let far_tgt = AircraftState::airborne(
        &s.world.airframe.spec,
        p.pos_ned_m + fwd * 14_000.0,
        0.0,
        220.0,
        START_FUEL_FRACTION,
        0.7,
    );
    let far_id = s.world.spawn_ai("FAR BANDIT", false, far_tgt, p.pos_ned_m);
    s.locked_target_id = Some(far_id);
    press_action(&mut s, ButtonAction::FireMissile);
    assert!(!s.pending_fire_missile);
    assert_eq!(s.note.map(|n| n.0), Some("TOO FAR FOR AIM-9"));

    // 5. Require missile lock OFF allows dumbfire launch.
    s.require_missile_lock = false;
    press_action(&mut s, ButtonAction::FireMissile);
    assert!(s.pending_fire_missile);
    assert_eq!(s.note.map(|n| n.0), Some("AIM-9 LAUNCHED"));

    // 6. Tab targeting prioritizes hostiles ahead of friendlies.
    let friend_state = AircraftState::airborne(
        &s.world.airframe.spec,
        p.pos_ned_m + fwd * 3_000.0,
        0.0,
        220.0,
        START_FUEL_FRACTION,
        0.7,
    );
    let _friend_id = s.world.spawn_ai("VIPER 2", true, friend_state, p.pos_ned_m);
    s.locked_target_id = None;
    s.cycle_target(&terrain);
    assert_eq!(
        s.locked_target_id,
        Some(far_id),
        "hostile must lock before nearer friendly"
    );

    // 7. No power blocks firing with NO WEAPON POWER.
    let (cold_terrain, mut cold) = mission_session("02_cold_start");
    cold.master_arm = true;
    let mut f = blank_frame();
    f.pressed[ButtonAction::FireGun.index()] = true;
    f.held[ButtonAction::FireGun.index()] = true;
    cold.apply_action_frame(&f, &cold_terrain);
    assert!(!cold.pending_fire_gun);
    assert_eq!(cold.note.map(|n| n.0), Some("NO WEAPON POWER"));
}

#[test]
fn the_hud_warns_of_low_fuel_as_early_as_the_lamp_of_each_jet() {
    for (jet, id) in [("f16c", "00_handling"), ("f35a", "00_handling")] {
        let (terrain, mut s) = mission_in(jet, id);
        let full_kg = s.world.airframe.spec.mass.max_internal_fuel_kg;
        for (share, low) in [(0.2, false), (0.1, true)] {
            s.world.player_mut().state.fuel_kg = share * full_kg;
            // The fuel spreads over the tanks.
            s.step_sim(&terrain, 0.1, None);
            let free = FreeCamera::default_start();
            let scene = s.build_scene(&terrain, &free, 640, 360, 1.0 / 60.0);
            assert_eq!(scene.hud.expect("a HUD").fuel_low, low, "{jet} at {share}");
        }
    }
}
