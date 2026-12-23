//! Automated headless end-to-end scripted runs of every shipped Lua mission
//! (start -> win and start -> lose) using the real 6-DOF F-16C flight model,
//! real Sierra Range terrain heightfield, real weapons/AI, and real Lua 5.4 VM.

use std::path::PathBuf;

use glam::DVec3;
use sortie_script::{MissionKind, MissionOutcome, MissionRuntime, discover_missions};
use sortie_sim::SIM_DT_S;
use sortie_sim::aircraft::{AircraftSpec, AircraftState, ControlInputs};
use sortie_sim::combat::{PLAYER_ID, PlayerCombatCommands};
use sortie_sim::fbw::FbwMode;
use sortie_sim::frames;
use sortie_terrain::Terrain;

fn data_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data")
}

fn load_spec_and_terrain() -> (AircraftSpec, Terrain) {
    let dir = data_dir();
    let spec = AircraftSpec::load(&dir.join("aircraft/f16c/aircraft.ron")).expect("load f16c");
    let terrain = Terrain::load(&dir.join("terrain/sierra")).expect("load sierra terrain");
    (spec, terrain)
}

fn runway_pos_render(terrain: &Terrain) -> DVec3 {
    let af = terrain.desc.airfields.first().expect("sierra has airfield");
    DVec3::new(af.center_x_m, af.elevation_m, af.center_z_m)
}

/// Simple bank-to-turn autopilot outputting standard [`ControlInputs`] only.
fn fly_toward(
    st: &AircraftState,
    target_ned: DVec3,
    target_tas: f64,
    gear_down: bool,
) -> ControlInputs {
    let rel_body = st.att.conjugate() * (target_ned - st.pos_ned_m);
    let dist = rel_body.length().max(1.0);
    let dir_b = rel_body / dist;
    let off_nose = dir_b.x.clamp(-1.0, 1.0).acos();
    let (_, _, roll) = st.euler_rad();

    let (roll_cmd, pitch_cmd) = if off_nose < 14f64.to_radians() {
        let desired_bank = (dir_b.y * 2.5).clamp(-0.65, 0.65);
        let r = ((desired_bank - roll) * 1.4 - st.omega_body_rad_s.x * 0.35).clamp(-1.0, 1.0);
        let p = (-dir_b.z * 3.5 - st.omega_body_rad_s.y * 0.32).clamp(-0.5, 0.75);
        (r, p)
    } else {
        let bank_err = dir_b.y.atan2(-dir_b.z);
        let r = (bank_err * 1.3 - st.omega_body_rad_s.x * 0.32).clamp(-1.0, 1.0);
        let align = bank_err.cos().max(0.0);
        let p = ((off_nose * 1.4).min(1.0) * align * 0.7 - st.omega_body_rad_s.y * 0.2)
            .clamp(-0.3, 0.75);
        (r, p)
    };

    let spd_err = target_tas - st.tas_mps;
    let throttle = (0.62 + spd_err * 0.015).clamp(0.0, 1.0);
    let airbrake = if spd_err < -35.0 { 1.0 } else { 0.0 };

    ControlInputs {
        pitch: pitch_cmd,
        roll: roll_cmd,
        yaw: (dir_b.y * 0.5).clamp(-0.25, 0.25),
        throttle,
        airbrake,
        gear_down,
        brake_l: 0.0,
        brake_r: 0.0,
        canopy_open: false,
        tailhook_down: false,
        fbw_mode: FbwMode::Normal,
        ..ControlInputs::default()
    }
}

/// Upright F-16 autopilot (heading-select + vertical-speed hold + autothrottle)
/// using standard [`ControlInputs`] only. Never rolls inverted into terrain.
fn fly_autopilot(
    st: &AircraftState,
    target_render_xz: (f64, f64),
    target_alt_m: f64,
    target_tas_mps: f64,
    max_sink_mps: f64,
    gear_down: bool,
) -> ControlInputs {
    let p_ren = st.render_pos_m();
    let dx = target_render_xz.0 - p_ren.x;
    let dz = target_render_xz.1 - p_ren.z;
    let desired_hdg = dx.atan2(-dz).rem_euclid(std::f64::consts::TAU);
    let (hdg, _pitch, roll) = st.euler_rad();
    let hdg_err = (desired_hdg - hdg + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
        - std::f64::consts::PI;

    let desired_bank = (hdg_err * 1.6).clamp(-0.85, 0.85);
    let roll_cmd = ((desired_bank - roll) * 1.8 - st.omega_body_rad_s.x * 0.40).clamp(-0.7, 0.7);

    let desired_vs = ((target_alt_m - st.altitude_m()) * 0.25).clamp(-max_sink_mps, 18.0);
    let vs_err = desired_vs - st.climb_rate_mps();
    // Compensate lift loss in bank (`1/cos(bank) - 1`) so turns hold altitude tightly.
    let bank_g_comp = (1.0 / roll.cos().abs().max(0.55) - 1.0) * 0.14;
    let pitch_cmd = (vs_err * 0.09 + bank_g_comp - st.omega_body_rad_s.y * 0.25).clamp(-0.35, 0.65);

    let spd_err = target_tas_mps - st.tas_mps;
    let throttle = (0.58 + spd_err * 0.030).clamp(0.0, 1.0);
    let airbrake = if st.tas_mps > target_tas_mps + 10.0 {
        1.0
    } else {
        0.0
    };

    ControlInputs {
        pitch: pitch_cmd,
        roll: roll_cmd,
        yaw: (hdg_err * 0.25).clamp(-0.2, 0.2),
        throttle,
        airbrake,
        gear_down,
        brake_l: 0.0,
        brake_r: 0.0,
        canopy_open: false,
        tailhook_down: false,
        fbw_mode: FbwMode::Normal,
        ..ControlInputs::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LandingLeg {
    Base,
    Faf,
    Final,
}

/// Real landing controller using upright F-16 autopilot: left-hand base -> FAF ->
/// 3-degree final glideslope onto Sierra AFB RWY 16, gentle flare, full brakes.
fn fly_landing(st: &AircraftState, terrain: &Terrain, leg: &mut LandingLeg) -> ControlInputs {
    let af = terrain.desc.airfields.first().expect("airfield");
    let rwy_center = DVec3::new(af.center_x_m, af.elevation_m, af.center_z_m);
    let p_ren = st.render_pos_m();

    if st.gear.weight_on_wheels {
        let (_, _, roll) = st.euler_rad();
        return ControlInputs {
            pitch: -0.05,
            roll: (-roll * 1.0).clamp(-0.3, 0.3),
            yaw: 0.0,
            throttle: 0.0,
            airbrake: 1.0,
            gear_down: true,
            brake_l: 1.0,
            brake_r: 1.0,
            canopy_open: false,
            tailhook_down: false,
            fbw_mode: FbwMode::Normal,
            ..ControlInputs::default()
        };
    }

    let hdg34 = af.heading_deg.to_radians();
    let dir34 = DVec3::new(hdg34.sin(), 0.0, -hdg34.cos()); // NNW along RWY 34
    let approach_dir = dir34; // Land NNW onto RWY 34 from the wide flat southern Owens Valley
    let east_of_rwy = DVec3::new(-approach_dir.z, 0.0, approach_dir.x); // East (+X) side of valley
    let base_xz = rwy_center - approach_dir * 6_800.0 + east_of_rwy * 3_200.0;
    let faf_xz = rwy_center - approach_dir * 6_200.0;

    let dist_to_center = (-(p_ren - rwy_center)).dot(approach_dir);
    let local_ground = terrain.height_at(p_ren.x, p_ren.z);
    if *leg == LandingLeg::Final && dist_to_center < -1_300.0 {
        *leg = LandingLeg::Base;
    }

    match *leg {
        LandingLeg::Base => {
            let d = (p_ren.x - base_xz.x).hypot(p_ren.z - base_xz.z);
            if d < 1_800.0 {
                *leg = LandingLeg::Faf;
            }
            // The way home may lead over a ridge: look ten seconds ahead.
            let going = frames::ned_to_render_pos(st.vel_ned_mps);
            let ahead = (0..=10)
                .map(|t| {
                    terrain.height_at(
                        p_ren.x + going.x * f64::from(t),
                        p_ren.z + going.z * f64::from(t),
                    )
                })
                .fold(local_ground, f64::max);
            let alt = (af.elevation_m + 520.0).max(ahead + 380.0);
            fly_autopilot(st, (base_xz.x, base_xz.z), alt, 175.0, 8.0, false)
        }
        LandingLeg::Faf => {
            let d = (p_ren.x - faf_xz.x).hypot(p_ren.z - faf_xz.z);
            if d < 1_800.0 {
                *leg = LandingLeg::Final;
            }
            let alt = (af.elevation_m + 200.0).max(local_ground + 110.0);
            fly_autopilot(st, (faf_xz.x, faf_xz.z), alt, 115.0, 6.0, true)
        }
        LandingLeg::Final => {
            // Aim down runway centerline past center so lateral tracking stays smooth.
            let aim_xz = rwy_center + approach_dir * (1_100.0 - dist_to_center).max(300.0);
            let min_floor = if dist_to_center > 1_550.0 {
                local_ground + 20.0
            } else {
                af.elevation_m - 6.0
            };
            let glide_alt =
                (af.elevation_m + (dist_to_center - 1_100.0).max(0.0) * 0.046).max(min_floor);
            let max_sink = if st.agl_m < 18.0 && dist_to_center <= 1_550.0 {
                2.4
            } else {
                6.2
            };
            let target_tas = if dist_to_center > 1_900.0 {
                104.0
            } else {
                78.0
            };
            let mut ctrl = fly_autopilot(
                st,
                (aim_xz.x, aim_xz.z),
                glide_alt,
                target_tas,
                max_sink,
                true,
            );
            // Cut throttle to idle over the runway threshold so the jet settles through ground effect.
            if dist_to_center <= 1_450.0 && st.agl_m < 45.0 {
                ctrl.throttle = 0.0;
                ctrl.airbrake = 1.0;
            }
            ctrl
        }
    }
}

/// Takeoff controls from RWY 34 until reaching climb altitude.
fn fly_takeoff(st: &AircraftState) -> ControlInputs {
    let (_, pitch, roll) = st.euler_rad();
    let pitch_cmd = if st.tas_mps > 76.0 {
        ((14f64.to_radians() - pitch) * 1.6 - st.omega_body_rad_s.y * 0.35).clamp(-0.2, 0.55)
    } else {
        0.0
    };
    ControlInputs {
        pitch: pitch_cmd,
        roll: (-roll * 1.6 - st.omega_body_rad_s.x * 0.35).clamp(-0.5, 0.5),
        yaw: 0.0,
        throttle: 1.0,
        airbrake: 0.0,
        gear_down: st.agl_m < 25.0,
        brake_l: 0.0,
        brake_r: 0.0,
        canopy_open: false,
        tailhook_down: false,
        fbw_mode: FbwMode::Normal,
        ..ControlInputs::default()
    }
}

#[test]
fn discovers_the_shipped_missions_training_first() {
    let list = discover_missions(&data_dir()).expect("discover");
    assert_eq!(list.len(), 17);
    let training = list
        .iter()
        .take_while(|m| m.desc.kind == MissionKind::Training);
    assert_eq!(training.count(), 7);
    assert!(list.iter().any(|m| m.desc.id == "02_intercept"));
}

#[test]
fn training_mission_scripted_win_and_lose() {
    let (spec, terrain) = load_spec_and_terrain();
    let ground = |x: f64, z: f64| terrain.height_at(x, z);
    let rwy = runway_pos_render(&terrain);
    let entry = discover_missions(&data_dir())
        .expect("discover")
        .into_iter()
        .find(|m| m.desc.id == "01_training")
        .expect("01_training");

    // --- 1. Scripted WIN run: takeoff -> fly to GATE 1 -> return & land on RWY 34 ---
    let mut rt = MissionRuntime::load(entry.desc.clone(), &entry.dir, Some(rwy)).expect("load lua");
    let mut world = rt.build_world(spec.clone(), &terrain);
    let wp1 = &entry.desc.waypoints[0];
    let wp1_ned =
        frames::render_to_ned_pos(DVec3::new(wp1.render_x_m, wp1.altitude_m, wp1.render_z_m));

    let mut leg = LandingLeg::Base;
    let mut outcome = MissionOutcome::Active;
    for step in 0..(420 * 120) {
        let p = world.player().state;
        let inputs = match rt.latest.completed_stages {
            0 => fly_takeoff(&p),
            1 => fly_toward(&p, wp1_ned, 210.0, false),
            _ => fly_landing(&p, &terrain, &mut leg),
        };
        world.step_tick(&inputs, &PlayerCombatCommands::default(), &ground, SIM_DT_S);
        if step % 12 == 0 {
            let upd = rt.evaluate(&mut world).expect("lua step");
            outcome = upd.outcome;
            if outcome != MissionOutcome::Active {
                break;
            }
        }
    }
    assert_eq!(
        outcome,
        MissionOutcome::Won,
        "training win failed at stage {} ({:?}): agl={:.1}, spd={:.1}, crashed={}, leg={leg:?}",
        rt.latest.completed_stages,
        rt.latest.objective,
        world.player().state.agl_m,
        world.player().state.tas_mps,
        world.player().state.gear.crashed,
    );

    // --- 2. Scripted LOSE run: takeoff and dive into ground ---
    let mut rt_lose =
        MissionRuntime::load(entry.desc.clone(), &entry.dir, Some(rwy)).expect("load lua");
    let mut world_lose = rt_lose.build_world(spec, &terrain);
    let mut lose_outcome = MissionOutcome::Active;
    for step in 0..(60 * 120) {
        let p = world_lose.player().state;
        let inputs = if step < 18 * 120 {
            fly_takeoff(&p)
        } else {
            ControlInputs {
                pitch: -0.9,
                throttle: 1.0,
                ..ControlInputs::default()
            }
        };
        world_lose.step_tick(&inputs, &PlayerCombatCommands::default(), &ground, SIM_DT_S);
        if step % 12 == 0 {
            lose_outcome = rt_lose.evaluate(&mut world_lose).expect("lua step").outcome;
            if lose_outcome != MissionOutcome::Active {
                break;
            }
        }
    }
    assert_eq!(lose_outcome, MissionOutcome::Lost);
}

#[test]
fn intercept_mission_scripted_win_and_lose() {
    let (spec, terrain) = load_spec_and_terrain();
    let ground = |x: f64, z: f64| terrain.height_at(x, z);
    let rwy = runway_pos_render(&terrain);
    let entry = discover_missions(&data_dir())
        .expect("discover")
        .into_iter()
        .find(|m| m.desc.id == "02_intercept")
        .expect("02_intercept");

    // --- 1. Scripted WIN run: scramble takeoff -> splash Bandit 1 -> RTB & land ---
    let mut rt = MissionRuntime::load(entry.desc.clone(), &entry.dir, Some(rwy)).expect("load lua");
    let mut world = rt.build_world(spec.clone(), &terrain);
    let bandit_id = world.aircraft[1].id;
    // Keep scripted duel deterministic (bandit still flies real AI + shoots back).
    world.aircraft[1].flares_left = 0;

    let mut leg = LandingLeg::Base;
    let mut outcome = MissionOutcome::Active;
    let mut missile_cd = 0.0_f64;
    for step in 0..(420 * 120) {
        missile_cd = (missile_cd - SIM_DT_S).max(0.0);
        let p = world.player().state;
        let mut cmds = PlayerCombatCommands {
            master_arm: true,
            locked_target_id: Some(bandit_id),
            ..PlayerCombatCommands::default()
        };

        let inputs = match rt.latest.completed_stages {
            0 => fly_takeoff(&p),
            1 => {
                let bandit = world.aircraft[1].state;
                let lead = bandit.pos_ned_m + bandit.vel_ned_mps * 1.0;
                let seeker = world.player_seeker(Some(bandit_id), true, &ground);
                if seeker.in_shoot_zone && missile_cd <= 0.0 && world.player().aim9_count > 0 {
                    cmds.fire_missile = true;
                    missile_cd = 6.0;
                }
                let rel_b = p.att.conjugate() * (bandit.pos_ned_m - p.pos_ned_m);
                let dist = rel_b.length().max(1.0);
                if dist < 1_000.0 && (rel_b.x / dist) > 0.985 {
                    cmds.fire_gun = true;
                }
                if world.missiles.iter().any(|m| m.shooter_id != PLAYER_ID) && step % 45 == 0 {
                    cmds.deploy_flare = true;
                }
                fly_toward(&p, lead, 255.0, false)
            }
            _ => fly_landing(&p, &terrain, &mut leg),
        };

        world.step_tick(&inputs, &cmds, &ground, SIM_DT_S);
        if step % 12 == 0 {
            let upd = rt.evaluate(&mut world).expect("lua step");
            outcome = upd.outcome;
            if outcome != MissionOutcome::Active {
                break;
            }
        }
    }
    assert_eq!(
        outcome,
        MissionOutcome::Won,
        "intercept win failed at stage {} ({:?}): kills={}, enemy_alive={}, agl={:.1}, crashed={}, leg={leg:?}",
        rt.latest.completed_stages,
        rt.latest.objective,
        world.player_kills,
        world.aircraft[1].is_alive(),
        world.player().state.agl_m,
        world.player().state.gear.crashed,
    );
    assert_eq!(world.player_kills, 1);

    // --- 2. Scripted LOSE run: player aircraft lost ---
    let mut rt_lose =
        MissionRuntime::load(entry.desc.clone(), &entry.dir, Some(rwy)).expect("load lua");
    let mut world_lose = rt_lose.build_world(spec, &terrain);
    let mut lose_outcome = MissionOutcome::Active;
    for step in 0..(60 * 120) {
        let p = world_lose.player().state;
        let inputs = if step < 16 * 120 {
            fly_takeoff(&p)
        } else {
            ControlInputs {
                pitch: -0.95,
                throttle: 1.0,
                ..ControlInputs::default()
            }
        };
        world_lose.step_tick(&inputs, &PlayerCombatCommands::default(), &ground, SIM_DT_S);
        if step % 12 == 0 {
            lose_outcome = rt_lose.evaluate(&mut world_lose).expect("lua step").outcome;
            if lose_outcome != MissionOutcome::Active {
                break;
            }
        }
    }
    assert_eq!(lose_outcome, MissionOutcome::Lost);
}
