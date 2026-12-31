use super::*;
use crate::pilot::attention::Flying;

fn level_basis() -> ([f32; 3], [f32; 3], [f32; 3]) {
    ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0])
}

#[test]
fn the_chase_view_stays_clear_of_a_wide_jet() {
    let away = |span_m: f64| {
        let rig = CameraRig::new(CameraMode::Chase, DVec3::ZERO, DVec3::NEG_Z);
        let mut rig = rig.sized(span_m);
        rig.snap_to_jet(DVec3::NEG_Z);
        rig.chase_offset_m.length()
    };
    assert_eq!(away(9.45), away(13.56));
    // Half of a B-52H is 24 m long and half of a B-1B 22 m.
    assert!(away(56.4) > 55.0 && away(41.8) > 40.0);
}

#[test]
fn chase_and_flyby_never_drop_under_steep_terrain() {
    let ground = |_: f64, _: f64| 2000.0;
    let jet = DVec3::new(0.0, 2001.5, 0.0);
    let vel = DVec3::new(0.0, 0.0, -220.0);
    let mut rig = CameraRig::new(CameraMode::Chase, jet, DVec3::NEG_Z);
    let chase = rig.evaluate(
        jet,
        vel,
        Quat::IDENTITY,
        level_basis(),
        Vec3::Y,
        &ground,
        0.1,
    );
    assert!(
        chase.pos_m.y >= 2002.5,
        "chase below terrain: {}",
        chase.pos_m.y
    );

    rig.set_mode(CameraMode::Flyby);
    let flyby = rig.evaluate(
        jet,
        vel,
        Quat::IDENTITY,
        level_basis(),
        Vec3::Y,
        &ground,
        0.1,
    );
    assert!(
        flyby.pos_m.y >= 2003.0,
        "flyby below terrain: {}",
        flyby.pos_m.y
    );
    assert!(flyby.pos_m.z < jet.z, "flyby should spawn ahead of jet");
}

#[test]
fn chase_distance_does_not_depend_on_airspeed() {
    let ground = |_: f64, _: f64| 0.0;
    let settled_distance = |speed_mps: f64| {
        let mut jet = DVec3::new(0.0, 3000.0, 0.0);
        let vel = DVec3::NEG_Z * speed_mps;
        let mut rig = CameraRig::new(CameraMode::Chase, jet, DVec3::NEG_Z);
        let dt = 1.0 / 60.0;
        let mut distance = 0.0;
        for _ in 0..180 {
            jet += vel * dt;
            let pose = rig.evaluate(
                jet,
                vel,
                Quat::IDENTITY,
                level_basis(),
                Vec3::Y,
                &ground,
                dt,
            );
            distance = (pose.pos_m - jet).length();
        }
        distance
    };
    let parked = settled_distance(0.0);
    assert!((settled_distance(600.0) - parked).abs() < 0.01);
    assert!((15.0..25.0).contains(&parked), "distance {parked}");
}

#[test]
fn a_boom_shakes_the_view_for_a_moment() {
    let start = DVec3::new(0.0, 3_000.0, 0.0);
    let mut rig = CameraRig::new(CameraMode::Chase, start, DVec3::NEG_Z);
    let calm = rig.evaluate(
        start,
        DVec3::NEG_Z * 340.0,
        Quat::IDENTITY,
        level_basis(),
        Vec3::ZERO,
        &|_, _| 0.0,
        0.0,
    );
    let off = |rig: &mut CameraRig| {
        let mut pose = calm;
        rig.tremble(&mut pose, 1.0 / 60.0);
        Vec3::from(pose.basis.forward).distance(Vec3::from(calm.basis.forward))
    };
    assert_eq!(off(&mut rig), 0.0);
    rig.strike(1.0);
    let first: f32 = (0..6).map(|_| off(&mut rig)).fold(0.0, f32::max);
    assert!((0.004..0.03).contains(&first), "{first}");
    for _ in 0..120 {
        off(&mut rig);
    }
    assert_eq!(off(&mut rig), 0.0);
    rig.reaction = 0.0;
    rig.strike(1.0);
    assert!(off(&mut rig) < 1e-6, "the setting turns it off");
}

#[test]
fn free_camera_faces_the_jet_it_is_placed_near() {
    let mut cam = FreeCamera::default_start();
    let from = DVec3::new(10.0, 1020.0, 40.0);
    let jet = DVec3::new(-30.0, 1000.0, -5.0);
    cam.look_from(from, jet);
    let basis = CameraBasis::from_heading_pitch(cam.heading_rad, cam.pitch_rad);
    let expected = (jet - from).normalize().as_vec3();
    assert!(Vec3::from(basis.forward).dot(expected) > 0.9999);
}

/// A jet flying level with one bandit at `at_m`, if any.
fn sight(eye_m: DVec3, at_m: Option<DVec3>) -> Sight {
    Sight {
        eye_m,
        right: Vec3::X,
        up: Vec3::Y,
        forward: Vec3::NEG_Z,
        bandits: at_m
            .map(|pos_m| Flying {
                id: 1,
                pos_m,
                vel_mps: DVec3::ZERO,
                clear: true,
                attacking: false,
                locked: false,
            })
            .into_iter()
            .collect(),
        missiles: Vec::new(),
        tracked_from_rad: Vec::new(),
        runway_m: None,
        agl_m: 1500.0,
        climb_mps: 0.0,
        speed_mps: 200.0,
        bank_rad: 0.0,
        nz_g: 1.0,
        gear_down: false,
        on_ground: false,
        aiming_gun: false,
    }
}

fn cockpit_pose(rig: &mut CameraRig, jet: DVec3) -> CameraPose {
    rig.evaluate(
        jet,
        DVec3::NEG_Z * 200.0,
        Quat::from_rotation_y(std::f32::consts::PI),
        level_basis(),
        Vec3::new(0.0, 0.8, 3.0),
        &|_, _| 0.0,
        1.0 / 60.0,
    )
}

#[test]
fn padlock_tracks_target_and_handles_missing_target() {
    let jet = DVec3::new(0.0, 1500.0, 0.0);
    let target = DVec3::new(400.0, 1700.0, -400.0);
    let mut rig = CameraRig::new(CameraMode::Padlock, jet, DVec3::NEG_Z);
    let mut pose = cockpit_pose(&mut rig, jet);
    for _ in 0..120 {
        rig.look(
            &sight(pose.pos_m, Some(target)),
            &Motion::default(),
            1.0 / 60.0,
        );
        pose = cockpit_pose(&mut rig, jet);
    }
    assert_eq!(pose.label, "PADLOCK");
    let expected = (target - pose.pos_m).normalize().as_vec3();
    let actual = Vec3::from(pose.basis.forward);
    assert!(actual.dot(expected) > 0.999, "dot={}", actual.dot(expected));

    rig.look(&sight(jet, None), &Motion::default(), 1.0 / 60.0);
    assert_eq!(cockpit_pose(&mut rig, jet).label, "PADLOCK (NO TGT)");
}

fn frame(yaw: f32, zoom: f32) -> ActionFrame {
    let mut frame = ActionFrame {
        axes: [0.0; AxisAction::COUNT],
        mouse_look_px: [0.0; 2],
        stick_moved: false,
        throttle: 0.5,
        held: [false; ButtonAction::COUNT],
        pressed: [false; ButtonAction::COUNT],
    };
    frame.axes[AxisAction::LookYaw.index()] = yaw;
    frame.axes[AxisAction::Zoom.index()] = zoom;
    frame
}

#[test]
fn the_head_goes_part_of_the_way_to_the_aim_circle() {
    let quiet = sight(DVec3::ZERO, None);
    let looks = |deg: f32, mode| {
        let mut rig = CameraRig::new(mode, DVec3::ZERO, DVec3::NEG_Z);
        let a = deg.to_radians();
        rig.steer_to = Some(Vec3::new(a.sin(), 0.0, -a.cos()));
        for _ in 0..180 {
            rig.look(&quiet, &Motion::default(), 1.0 / 60.0);
        }
        rig.head.yaw_rad().to_degrees()
    };
    assert!((looks(20.0, CameraMode::Cockpit) - 7.0).abs() < 0.5);
    assert!((looks(-80.0, CameraMode::Cockpit) + 58.0).abs() < 0.5);
    assert!(looks(40.0, CameraMode::Padlock).abs() < 0.5);
}

#[test]
fn the_chase_view_follows_the_aim_circle_and_goes_back() {
    let mut rig = CameraRig::new(CameraMode::Chase, DVec3::Y * 2000.0, DVec3::NEG_Z);
    let jet = DVec3::Y * 2000.0;
    rig.chase_orbit_yaw = 1.0;
    rig.steer_to = Some(Vec3::X);
    let mut last = Vec3::from(cockpit_pose(&mut rig, jet).basis.forward);
    let mut fly = |rig: &mut CameraRig| {
        for _ in 0..240 {
            let f = Vec3::from(cockpit_pose(rig, jet).basis.forward);
            assert!(f.angle_between(last).to_degrees() < 9.0, "a jump");
            last = f;
        }
        last
    };
    assert!(fly(&mut rig).dot(Vec3::X) > 0.98);
    rig.steer_to = None;
    assert!(fly(&mut rig).dot(Vec3::NEG_Z) > 0.98);
}

#[test]
fn cockpit_head_look_and_zoom_respect_limits_and_center() {
    let mut rig = CameraRig::new(CameraMode::Cockpit, DVec3::ZERO, DVec3::NEG_Z);
    let quiet = sight(DVec3::ZERO, None);
    for _ in 0..120 {
        rig.apply_input(&frame(1.0, 1.0), 0.05);
        rig.look(&quiet, &Motion::default(), 0.05);
    }
    let yaw = rig.head.yaw_rad().to_degrees();
    assert!((154.0..155.1).contains(&yaw), "{yaw}");
    assert!((rig.cockpit_fov_deg - MIN_FOV_DEG).abs() < 1e-4);

    // The look stays where the player left it while nothing happens.
    for _ in 0..600 {
        rig.look(&quiet, &Motion::default(), 1.0 / 60.0);
    }
    assert!((rig.head.yaw_rad().to_degrees() - yaw).abs() < 2.0);

    rig.center_view();
    for _ in 0..120 {
        rig.look(&quiet, &Motion::default(), 1.0 / 60.0);
    }
    assert!(rig.head.yaw_rad().abs() < 0.01);
    assert!((rig.cockpit_fov_deg - COCKPIT_DEFAULT_FOV_DEG).abs() < 1e-4);
}

/// Head yaw in degrees after moving the mouse 500 px in `frames` frames.
fn mouse_turn(key: bool, frames: u32) -> f32 {
    let mut rig = CameraRig::new(CameraMode::Cockpit, DVec3::ZERO, DVec3::NEG_Z);
    let quiet = sight(DVec3::ZERO, None);
    let dt = 0.5 / f64::from(frames);
    for k in 0..frames * 3 {
        let mut f = frame(0.0, 0.0);
        f.held[ButtonAction::FreeLook.index()] = key;
        f.pressed[ButtonAction::FreeLook.index()] = key && k == 0;
        if k < frames {
            f.mouse_look_px[0] = 500.0 / frames as f32;
        }
        rig.apply_input(&f, dt);
        rig.look(&quiet, &Motion::default(), dt);
    }
    rig.head.yaw_rad().to_degrees()
}

#[test]
fn mouse_turns_the_head_by_the_same_angle_at_any_frame_rate() {
    for frames in [10, 30, 120, 400] {
        let deg = mouse_turn(true, frames);
        assert!((deg - 60.0).abs() < 1.0, "{frames} frames: {deg}");
    }
    assert!(mouse_turn(false, 60).abs() < 0.01, "only in free look");
}

#[test]
fn the_view_stays_after_free_look_and_a_tap_brings_it_back() {
    let quiet = sight(DVec3::ZERO, None);
    let bandit = sight(DVec3::ZERO, Some(DVec3::new(-2000.0, 300.0, -600.0)));
    let modes = [AutoLook::Off, AutoLook::Fights, AutoLook::Always];
    for (mode, sight) in modes.into_iter().zip([&bandit, &bandit, &quiet]) {
        let mut rig = CameraRig::new(CameraMode::Cockpit, DVec3::ZERO, DVec3::NEG_Z);
        rig.attention.settings.mode = mode;
        // The aim circle and fear do not take the view either.
        rig.steer_to = Some(Vec3::new(0.3, 0.0, -1.0).normalize());
        play(&mut rig, &quiet, &[ButtonAction::FreeLook], true, 0.0);
        for k in 0..60 {
            play(&mut rig, sight, &[], true, if k < 40 { 10.0 } else { 0.0 });
        }
        let left = rig.head.yaw_rad();
        assert!(left > 0.8 && rig.free_look_on());
        for _ in 0..900 {
            // The mouse moves the pointer now, not the view.
            play(&mut rig, sight, &[], false, 7.0);
        }
        assert!((rig.head.yaw_rad() - left).abs() < 0.01, "{mode:?}");
        assert!(rig.looks_round() && !rig.free_look_on() && !rig.uses_mouse());

        rig.steer_to = None;
        rig.cockpit_fov_deg = 40.0;
        play(&mut rig, &quiet, &[ButtonAction::FreeLook], true, 0.0);
        let mut last = rig.head.yaw_rad();
        for _ in 0..180 {
            play(&mut rig, &quiet, &[], false, 0.0);
            let yaw = rig.head.yaw_rad();
            assert!((yaw - last).abs() < 0.1, "a jump");
            last = yaw;
        }
        assert!(last.abs() < 0.02 && !rig.looks_round(), "{mode:?}: {last}");
        assert_eq!(rig.cockpit_fov_deg, 40.0, "the zoom stays");
    }
}

#[test]
fn the_view_goes_back_when_the_finger_is_lifted() {
    let quiet = sight(DVec3::ZERO, None);
    let mut rig = CameraRig::new(CameraMode::Cockpit, DVec3::ZERO, DVec3::NEG_Z);
    for _ in 0..60 {
        play(&mut rig, &quiet, &[], true, 10.0);
    }
    assert!(rig.head.yaw_rad() > 0.8);
    for _ in 0..180 {
        play(&mut rig, &quiet, &[], false, 0.0);
    }
    assert!(rig.head.yaw_rad().abs() < 0.02 && !rig.looks_round());
}

#[test]
fn a_quick_flick_is_no_tap_and_center_view_looks_ahead_too() {
    let quiet = sight(DVec3::ZERO, None);
    let mut rig = CameraRig::new(CameraMode::Cockpit, DVec3::ZERO, DVec3::NEG_Z);
    play(&mut rig, &quiet, &[ButtonAction::FreeLook], true, 100.0);
    for k in 0..120 {
        play(&mut rig, &quiet, &[], k < 5, if k < 5 { 60.0 } else { 0.0 });
    }
    assert!(rig.head.yaw_rad() > 0.5 && rig.looks_round());
    play(&mut rig, &quiet, &[ButtonAction::CenterView], false, 0.0);
    for _ in 0..120 {
        play(&mut rig, &quiet, &[], false, 0.0);
    }
    assert!(rig.head.yaw_rad().abs() < 0.02 && !rig.looks_round());
}

#[test]
fn the_chase_view_keeps_its_place_beside_the_aim_circle() {
    let quiet = sight(DVec3::ZERO, None);
    let jet = DVec3::Y * 2000.0;
    let mut rig = CameraRig::new(CameraMode::Chase, jet, DVec3::NEG_Z);
    play(&mut rig, &quiet, &[ButtonAction::FreeLook], true, 0.0);
    for _ in 0..40 {
        play(&mut rig, &quiet, &[], true, 10.0);
    }
    play(&mut rig, &quiet, &[], false, 0.0);
    let left = rig.chase_orbit_yaw;
    rig.steer_to = Some(Vec3::X);
    for _ in 0..240 {
        cockpit_pose(&mut rig, jet);
    }
    assert!(left > 0.5 && rig.chase_orbit_yaw == left);
    play(&mut rig, &quiet, &[ButtonAction::FreeLook], true, 0.0);
    play(&mut rig, &quiet, &[], false, 0.0);
    assert_eq!(rig.chase_orbit_yaw, 0.0);
}

#[test]
fn with_auto_look_off_nothing_turns_the_view() {
    let mut busy = sight(DVec3::ZERO, Some(DVec3::new(2000.0, 300.0, -600.0)));
    busy.missiles = busy.bandits.clone();
    busy.tracked_from_rad = vec![1.4];
    (busy.bank_rad, busy.nz_g) = (1.2, 6.0);
    let turns = |mode| {
        let mut rig = CameraRig::new(CameraMode::Cockpit, DVec3::ZERO, DVec3::NEG_Z);
        rig.attention.settings.mode = mode;
        rig.head.feel.still = mode == AutoLook::Off;
        rig.gripped = Some(Aim {
            yaw_rad: 0.5,
            pitch_rad: 0.2,
            steered: false,
        });
        rig.steer_to = Some(Vec3::new(0.3, 0.0, -1.0).normalize());
        let still = cockpit_pose(&mut rig, DVec3::Y * 1500.0).basis;
        let mut farthest = 0.0_f32;
        for k in 0..600 {
            let motion = Motion {
                felt_g: Vec3::new(0.4, if k > 60 { 7.0 } else { 1.0 }, 0.3),
                bank_rad: 1.2,
                roll_rate_rad_s: 2.0,
                ..Motion::default()
            };
            rig.look(&busy, &motion, 1.0 / 60.0);
            let now = cockpit_pose(&mut rig, DVec3::Y * 1500.0).basis;
            for (a, b) in [(now.forward, still.forward), (now.up, still.up)] {
                farthest = farthest.max(Vec3::from(a).angle_between(Vec3::from(b)));
            }
        }
        farthest.to_degrees()
    };
    let off = turns(AutoLook::Off);
    assert!(off < 0.1, "{off} degrees");
    assert!(turns(AutoLook::Fights) > 10.0);
}

#[test]
fn only_its_own_key_reaches_the_padlock() {
    let mut mode = CameraMode::Cockpit;
    for _ in 0..8 {
        mode = mode.next();
        assert_ne!(mode, CameraMode::Padlock);
    }
}

/// One frame with the given buttons and mouse movement to the right.
fn play(rig: &mut CameraRig, sight: &Sight, press: &[ButtonAction], look: bool, px: f32) {
    let mut f = frame(0.0, 0.0);
    for b in press {
        f.held[b.index()] = true;
        f.pressed[b.index()] = true;
    }
    f.held[ButtonAction::FreeLook.index()] |= look;
    f.mouse_look_px[0] = px;
    rig.apply_input(&f, 1.0 / 60.0);
    rig.look(sight, &Motion::default(), 1.0 / 60.0);
}

#[test]
fn free_look_works_in_every_seat_view_after_changing_views() {
    let quiet = sight(DVec3::ZERO, None);
    let bandit = sight(DVec3::ZERO, Some(DVec3::new(-2000.0, 300.0, -600.0)));
    for sight in [&quiet, &bandit] {
        let mut rig = CameraRig::new(CameraMode::Cockpit, DVec3::ZERO, DVec3::NEG_Z);
        for _ in 0..10 {
            play(&mut rig, sight, &[ButtonAction::CycleCamera], false, 0.0);
            for _ in 0..90 {
                play(&mut rig, sight, &[], false, 0.0);
            }
            if !rig.mode.is_cockpit() {
                continue;
            }
            let before = rig.head.yaw_rad();
            play(&mut rig, sight, &[ButtonAction::FreeLook], true, 0.0);
            for k in 0..60 {
                play(&mut rig, sight, &[], true, if k < 40 { 10.0 } else { 0.0 });
            }
            let turned = (rig.head.yaw_rad() - before).to_degrees();
            assert!((turned - 48.0).abs() < 2.0, "{:?}: {turned}", rig.mode);
            play(&mut rig, sight, &[], false, 0.0);
            play(&mut rig, sight, &[ButtonAction::FreeLook], true, 0.0);
            for _ in 0..180 {
                play(&mut rig, sight, &[], false, 0.0);
            }
            let back = (rig.head.yaw_rad() - before).abs();
            assert!(back < 0.05, "{:?}: {back}", rig.mode);
        }
    }
}

#[test]
fn a_menu_keeps_only_a_view_that_was_turned() {
    let quiet = sight(DVec3::ZERO, None);
    let mut rig = CameraRig::new(CameraMode::Cockpit, DVec3::ZERO, DVec3::NEG_Z);
    let hold = |rig: &mut CameraRig, px: f32| {
        play(rig, &quiet, &[ButtonAction::FreeLook], true, 0.0);
        (0..60).for_each(|_| play(rig, &quiet, &[], true, px));
        rig.drop_free_look_key();
    };
    hold(&mut rig, 0.0);
    assert!(!rig.looks_round(), "the view never turned");
    hold(&mut rig, 5.0);
    assert!(rig.looks_round(), "a turned view stays");
    // Holding the key once more does not turn it back.
    hold(&mut rig, 0.0);
    assert!(rig.looks_round(), "a turned view stays");
}

#[test]
fn a_menu_ends_the_look_of_a_finger() {
    let quiet = sight(DVec3::ZERO, None);
    let mut rig = CameraRig::new(CameraMode::Cockpit, DVec3::ZERO, DVec3::NEG_Z);
    (0..60).for_each(|_| play(&mut rig, &quiet, &[], true, 5.0));
    assert!(rig.head.yaw_rad().abs() > 0.2);
    rig.drop_free_look_key();
    assert!(!rig.looks_round(), "no key on a phone looks ahead");
    (0..180).for_each(|_| play(&mut rig, &quiet, &[], false, 0.0));
    assert!(rig.head.yaw_rad().abs() < 0.02);
}

#[test]
fn the_padlock_key_ends_a_view_left_turned() {
    let bandit = sight(DVec3::ZERO, Some(DVec3::new(2000.0, 300.0, -600.0)));
    let mut rig = CameraRig::new(CameraMode::Cockpit, DVec3::ZERO, DVec3::NEG_Z);
    play(&mut rig, &bandit, &[ButtonAction::FreeLook], true, 0.0);
    (0..60).for_each(|_| play(&mut rig, &bandit, &[], true, -10.0));
    play(&mut rig, &bandit, &[], false, 0.0);
    assert!(rig.looks_round() && rig.head.yaw_rad() < -0.3);
    play(
        &mut rig,
        &bandit,
        &[ButtonAction::CameraPadlock],
        false,
        0.0,
    );
    (0..180).for_each(|_| play(&mut rig, &bandit, &[], false, 0.0));
    assert!(!rig.looks_round());
    assert!(rig.head.yaw_rad() > 0.5, "{}", rig.head.yaw_rad());
}

#[test]
fn a_tap_in_another_view_looks_ahead_in_all() {
    let quiet = sight(DVec3::ZERO, None);
    let mut rig = CameraRig::new(CameraMode::Cockpit, DVec3::ZERO, DVec3::NEG_Z);
    play(&mut rig, &quiet, &[ButtonAction::FreeLook], true, 0.0);
    for _ in 0..60 {
        play(&mut rig, &quiet, &[], true, 10.0);
    }
    play(&mut rig, &quiet, &[ButtonAction::CameraChase], true, 0.0);
    play(&mut rig, &quiet, &[], false, 0.0);
    assert!(rig.looks_round());
    play(&mut rig, &quiet, &[ButtonAction::FreeLook], true, 0.0);
    play(&mut rig, &quiet, &[], false, 0.0);
    play(&mut rig, &quiet, &[ButtonAction::CameraCockpit], false, 0.0);
    for _ in 0..180 {
        play(&mut rig, &quiet, &[], false, 0.0);
    }
    assert!(rig.head.yaw_rad().abs() < 0.02);
}

#[test]
fn the_players_look_interrupts_auto_look_without_a_jump() {
    let mut rig = CameraRig::new(CameraMode::Cockpit, DVec3::ZERO, DVec3::NEG_Z);
    let bandit = sight(DVec3::ZERO, Some(DVec3::new(2000.0, 300.0, -600.0)));
    for _ in 0..180 {
        rig.look(&bandit, &Motion::default(), 1.0 / 60.0);
    }
    let before = rig.head.yaw_rad();
    assert!(before > 1.0 && rig.focus.is_some());
    rig.apply_input(&frame(-1.0, 0.0), 1.0 / 60.0);
    rig.look(&bandit, &Motion::default(), 1.0 / 60.0);
    assert!(rig.focus.is_none());
    assert!((rig.head.yaw_rad() - before).abs() < 0.05);
}

#[test]
fn a_head_tilted_clockwise_sees_the_horizon_tilt_the_other_way() {
    let b = cockpit_head_basis(Vec3::X, Vec3::Y, Vec3::NEG_Z, 0.0, 0.0, 0.2);
    assert!(b.right[1] < 0.0 && b.up[0] > 0.0);
}

#[test]
fn view_reacts_to_speed_and_g_and_not_at_zero_strength() {
    let settle = |reaction: f32, speed0: f64, accel: f64, nz: f64, mode: CameraMode| {
        let mut rig = CameraRig::new(mode, DVec3::new(0.0, 3000.0, 0.0), DVec3::NEG_Z);
        rig.reaction = reaction;
        rig.head.feel.shake = reaction;
        let dt = 1.0 / 60.0;
        for k in 0..240 {
            rig.react(speed0 + accel * dt * f64::from(k), dt);
            let motion = Motion {
                felt_g: Vec3::Y * nz as f32,
                ..Motion::default()
            };
            rig.look(&sight(DVec3::new(0.0, 3000.0, 0.0), None), &motion, dt);
            rig.evaluate(
                DVec3::new(0.0, 3000.0, 0.0),
                DVec3::NEG_Z * speed0,
                Quat::IDENTITY,
                level_basis(),
                Vec3::Y,
                &|_, _| 0.0,
                dt,
            );
        }
        rig.evaluate(
            DVec3::new(0.0, 3000.0, 0.0),
            DVec3::NEG_Z * speed0,
            Quat::IDENTITY,
            level_basis(),
            Vec3::Y,
            &|_, _| 0.0,
            dt,
        )
    };
    let distance = |p: CameraPose| (p.pos_m - DVec3::new(0.0, 3000.0, 0.0)).length();
    let slow = settle(1.0, 60.0, 0.0, 1.0, CameraMode::Chase);
    let fast = settle(1.0, 450.0, 0.0, 1.0, CameraMode::Chase);
    let widened = (fast.vertical_fov_rad - slow.vertical_fov_rad).to_degrees();
    assert!((widened - 8.0).abs() < 0.01, "{widened}");
    let pushed = settle(1.0, 200.0, 10.0, 1.0, CameraMode::Chase);
    let back = distance(pushed) - distance(slow);
    assert!((3.5..=4.1).contains(&back), "{back}");

    let pulling = settle(1.0, 200.0, 0.0, 7.0, CameraMode::Cockpit);
    assert!((-0.046..-0.03).contains(&pulling.head_offset_m.y));
    let rigid = settle(0.0, 450.0, 10.0, 7.0, CameraMode::Cockpit);
    assert_eq!(rigid.head_offset_m, Vec3::ZERO);
    assert_eq!(rigid.vertical_fov_rad, COCKPIT_DEFAULT_FOV_DEG.to_radians());

    let wide = |speed, nz| {
        let p = settle(1.0, speed, 0.0, nz, CameraMode::Cockpit);
        p.vertical_fov_rad.to_degrees() - COCKPIT_DEFAULT_FOV_DEG
    };
    assert_eq!(wide(160.0, 1.0), 0.0);
    assert!((wide(160.0, 9.0) + TUNNEL_DEG).abs() < 0.1);
    assert!(wide(450.0, 1.0) > 4.0 && wide(450.0, 9.0) < wide(450.0, 1.0));
}

#[test]
fn speed_is_felt_most_near_the_ground() {
    assert_eq!(cockpit_widening_deg(150.0, 50.0), 0.0);
    let (low, high) = (
        cockpit_widening_deg(400.0, 50.0),
        cockpit_widening_deg(400.0, 8_000.0),
    );
    assert!((low - 8.0).abs() < 1e-4 && high < 0.6 * low, "{low} {high}");
}
