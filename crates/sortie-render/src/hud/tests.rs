use super::overlays::{guide_shown, place_guide};
use super::simple::{status_lines, warning_way};
use super::weapons::{weapon_cue, weapon_text};
use super::*;

#[test]
fn the_weapon_key_skips_what_a_jet_does_not_have() {
    let run = |aim120s, bombs| {
        let mut mode = HudMode::Nav;
        let mut seen = vec![mode];
        loop {
            mode = mode.next(aim120s, bombs);
            if mode == HudMode::Nav {
                return seen;
            }
            seen.push(mode);
        }
    };
    let always = [HudMode::Nav, HudMode::Gun, HudMode::Aim9];
    assert_eq!(run(false, false), always);
    assert_eq!(run(false, true).last(), Some(&HudMode::Bomb));
    assert_eq!(run(true, false).last(), Some(&HudMode::Aim120));
    assert_eq!(run(true, true).len(), 5);
}

#[test]
fn the_guide_marks_the_place_or_points_to_it() {
    let place = |uv, in_front| {
        let g = HudGuide {
            uv,
            in_front,
            distance_m: 5_000.0,
            label: SteerName::new("GATE"),
        };
        place_guide(&g, 1280.0, 720.0)
    };
    // Far outside the cockpit's HUD glass, but in the picture.
    assert_eq!(place([0.75, 0.5], true), ([960.0, 360.0], None));
    for (uv, in_front, right) in [
        ([3.0, 0.4], true, true),
        ([-2.0, 0.9], true, false),
        ([0.6, 0.5], false, true),
        ([0.4, 0.5], false, false),
        ([0.5, 0.5], false, true),
        ([0.501, 9.0], false, true),
    ] {
        let ([x, y], arrow) = place(uv, in_front);
        let [ax, _] = arrow.expect("an arrow");
        assert_eq!((x > 640.0, ax > 0.0), (right, right), "{uv:?}");
        assert!((100.0..=1180.0).contains(&x), "{uv:?}: {x}");
        assert!((130.0..=590.0).contains(&y), "{uv:?}: {y}");
    }
}

#[test]
fn the_guide_gives_way_to_a_locked_target() {
    let mut h = HudState::default();
    assert!(!guide_shown(&h));
    h.guide = Some(HudGuide {
        uv: [0.5; 2],
        in_front: true,
        distance_m: 1.0,
        label: SteerName::new("GATE"),
    });
    assert!(guide_shown(&h));
    h.target = Some(HudTargetCue {
        screen_u: 0.5,
        screen_v: 0.5,
        in_front: true,
        range_m: 1.0,
        closure_mps: 0.0,
        off_boresight_deg: 0.0,
        gun_pipper_uv: None,
        gun_hits: false,
        friendly: false,
        jammed: false,
    });
    assert!(!guide_shown(&h));
}

#[test]
fn aviation_units_convert() {
    let a = HudUnits::Aviation;
    assert!((a.altitude(304.8).0 - 1000.0).abs() < 0.01);
    assert!((a.distance(18_520.0).0 - 10.0).abs() < 1e-3);
    assert_eq!(a.climb(10.0), 2000.0);
    assert_eq!(a.fuel(1000.0), "2205 lb");
}

#[test]
fn weapon_text_matches_tactical_and_minimal_styles() {
    let mut h = HudState {
        gun_rounds: 511,
        aim9_count: 2,
        aim120_count: 4,
        bomb: HudBomb {
            count: 2,
            ..HudBomb::default()
        },
        ..HudState::default()
    };
    let check = |h: &mut HudState, style, mode, expected| {
        h.style = style;
        h.mode = mode;
        assert_eq!(weapon_text(h), expected);
    };
    check(&mut h, HudStyle::Tactical, HudMode::Nav, "NAV");
    check(&mut h, HudStyle::Tactical, HudMode::Gun, "GUN 511");
    check(&mut h, HudStyle::Tactical, HudMode::Aim9, "AIM-9 ×2");
    check(&mut h, HudStyle::Tactical, HudMode::Aim120, "AIM-120 ×4");
    check(&mut h, HudStyle::Tactical, HudMode::Bomb, "BOMB ×2");
    check(&mut h, HudStyle::Minimal, HudMode::Nav, "NAV");
    check(&mut h, HudStyle::Minimal, HudMode::Gun, "GUN 511");
    check(&mut h, HudStyle::Minimal, HudMode::Aim9, "9M ×2");
    check(&mut h, HudStyle::Minimal, HudMode::Aim120, "120C ×4");
    check(&mut h, HudStyle::Minimal, HudMode::Bomb, "MK82 ×2");
}

#[test]
fn weapon_cue_covers_tactical_and_minimal_states() {
    let cue = |h: &HudState| weapon_cue(h).map(|(txt, _)| txt);
    let locked_target = |range_m, off_deg, gun_hits| {
        Some(HudTargetCue {
            screen_u: 0.5,
            screen_v: 0.5,
            in_front: true,
            range_m,
            closure_mps: 0.0,
            off_boresight_deg: off_deg,
            gun_pipper_uv: None,
            gun_hits,
            friendly: false,
            jammed: false,
        })
    };

    // Tactical mode
    let mut h = HudState {
        style: HudStyle::Tactical,
        mode: HudMode::Nav,
        radar_hostiles: 1,
        ..HudState::default()
    };
    assert_eq!(cue(&h), Some("TAB TO LOCK"));

    h.mode = HudMode::Gun;
    h.master_arm = false;
    assert_eq!(cue(&h), Some("SAFE — PRESS N"));
    h.master_arm = true;
    h.gun_rounds = 0;
    assert_eq!(cue(&h), Some("GUN EMPTY"));
    h.gun_rounds = 300;
    h.target = locked_target(1_500.0, 5.0, false);
    assert_eq!(cue(&h), Some("GET CLOSER"));
    h.target = locked_target(600.0, 35.0, false);
    assert_eq!(cue(&h), Some("TURN TO TARGET"));
    h.target = locked_target(600.0, 5.0, false);
    h.gun_sight = GunSightMode::Lead;
    assert_eq!(cue(&h), Some("AIM AT RING"));
    h.gun_sight = GunSightMode::Lcos;
    assert_eq!(cue(&h), Some("RING ON TARGET"));
    h.target = locked_target(600.0, 2.0, true);
    assert_eq!(cue(&h), Some("SHOOT"));

    h.mode = HudMode::Aim9;
    h.aim9_count = 0;
    assert_eq!(cue(&h), Some("NO AIM-9"));
    h.aim9_count = 2;
    h.missile = HudMissileCue {
        r_max_m: 6_000.0,
        r_ne_m: 3_000.0,
        r_min_m: 450.0,
        locked: false,
        in_shoot_zone: false,
        ..HudMissileCue::default()
    };
    h.target = locked_target(8_000.0, 5.0, false);
    assert_eq!(cue(&h), Some("TOO FAR"));
    h.target = locked_target(300.0, 5.0, false);
    assert_eq!(cue(&h), Some("TOO CLOSE"));
    h.target = locked_target(2_500.0, 40.0, false);
    assert_eq!(cue(&h), Some("TURN TO TARGET"));
    h.target = locked_target(2_500.0, 10.0, false);
    assert_eq!(cue(&h), Some("TARGET IN CIRCLE"));
    h.missile.locked = true;
    h.missile.in_shoot_zone = true;
    assert_eq!(cue(&h), Some("SHOOT"));

    h.mode = HudMode::Aim120;
    h.aim120_count = 0;
    assert_eq!(cue(&h), Some("NO AIM-120"));
    h.aim120_count = 2;
    h.target = None;
    assert_eq!(cue(&h), Some("TAB TO LOCK"));
    h.target = locked_target(25_000.0, 5.0, false);
    h.missile.r_max_m = 20_000.0;
    h.missile.in_shoot_zone = false;
    assert_eq!(cue(&h), Some("TOO FAR"));
    h.missile.in_shoot_zone = true;
    assert_eq!(cue(&h), Some("SHOOT"));

    h.mode = HudMode::Bomb;
    h.bomb = HudBomb {
        count: 0,
        ..HudBomb::default()
    };
    assert_eq!(cue(&h), Some("NO BOMBS"));
    h.bomb = HudBomb {
        count: 2,
        fall_s: 1.5,
        arms: false,
        ..HudBomb::default()
    };
    assert_eq!(cue(&h), Some("TOO LOW"));

    // Minimal mode preserves classic F-16 cues.
    h.style = HudStyle::Minimal;
    assert_eq!(cue(&h), Some("TOO LOW"));
    h.mode = HudMode::Aim120;
    h.target = None;
    assert_eq!(cue(&h), Some("NO LOCK"));
    h.mode = HudMode::Gun;
    h.target = locked_target(600.0, 5.0, false);
    assert_eq!(cue(&h), None);
    h.target = locked_target(600.0, 5.0, true);
    assert_eq!(cue(&h), Some("SHOOT"));
}

#[test]
fn the_simple_style_says_little_and_more_only_when_something_is_wrong() {
    let lines = |h: &HudState| -> Vec<String> {
        let all = status_lines(h);
        all.into_iter().map(|(text, _)| text).collect()
    };
    let mut h = HudState {
        style: HudStyle::Simple,
        cas_kt: 420.4,
        altitude_m: 1520.0,
        agl_m: 900.0,
        throttle: 0.78,
        ..HudState::default()
    };
    assert_eq!(
        lines(&h),
        ["420 KT", "1520 M", "THR 78%", "GUN 511", "FLARES 30"]
    );
    h.has_gun = false;
    assert_eq!(
        lines(&h)[3..],
        ["FLARES 30"],
        "no line for a gun it has not"
    );
    h.mode = HudMode::Aim9;
    assert_eq!(lines(&h)[3], "AIM-9 ×2");
    h.master_arm = false;
    h.fuel_low = true;
    assert_eq!(lines(&h)[5..], ["SAFE", "LOW FUEL"]);
    h.armed = false;
    h.fuel_low = false;
    assert_eq!(lines(&h).len(), 3);
}

#[test]
fn the_missile_warning_points_to_the_side_it_comes_from() {
    use std::f32::consts::{FRAC_PI_2, PI};
    let way = warning_way;
    assert!(way(0.0)[1] < -0.99, "ahead is up");
    assert!(way(FRAC_PI_2)[0] > 0.99, "right is right");
    assert!(way(-FRAC_PI_2)[0] < -0.99);
    assert!(way(PI)[1] > 0.99, "behind is down");
}
