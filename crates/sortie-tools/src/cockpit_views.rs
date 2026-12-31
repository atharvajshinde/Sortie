//! `cockpit-views`: a 3D cockpit seen in seven head directions.

use glam::{Quat, Vec3};
use sortie_render::aircraft::CockpitWorking;
use sortie_render::avionics::{
    AvionicsState, RadarContact, RwrThreat, SelectedWeapon, StoresReadout, TextLine, ThreatLevel,
    WarningLamps,
};
use sortie_render::camera::CameraBasis;
use sortie_render::capture;
use sortie_render::pilot_body::PilotPose;
use sortie_render::scene::{Scene, TestScene};

use crate::args::CockpitViewsArgs;
use crate::harness::{Harness, HarnessError};

/// Name, head yaw (+ right), head pitch (+ up), vertical field of view (deg).
const VIEWS: [(&str, f32, f32, f32); 7] = [
    ("forward", 0.0, -9.0, 68.0),
    ("down", 0.0, -52.0, 68.0),
    ("left", -58.0, -42.0, 68.0),
    ("right", 58.0, -42.0, 68.0),
    ("panel", 0.0, -30.0, 38.0),
    ("back", 150.0, -12.0, 68.0),
    ("up", 125.0, 28.0, 68.0),
];

/// Close views of the controls: name, head yaw and pitch, field of view (deg),
/// and the eyes from the design eye point, metres (`+X` left, `+Z` forward).
const CONTROL_VIEWS: [(&str, f32, f32, f32, [f32; 3]); 12] = [
    ("up_front", 0.0, -26.0, 24.0, [0.0, 0.0, 0.0]),
    ("panel_left", -26.0, -24.0, 26.0, [0.0, 0.0, 0.0]),
    ("panel_right", 26.0, -24.0, 26.0, [0.0, 0.0, 0.0]),
    ("pedestal", 0.0, -46.0, 24.0, [0.0, 0.0, 0.0]),
    ("aux_left", -28.0, -43.0, 24.0, [0.0, 0.0, 0.0]),
    ("aux_right", 28.0, -43.0, 24.0, [0.0, 0.0, 0.0]),
    ("console_left_front", -48.0, -52.0, 36.0, [0.0, 0.0, 0.0]),
    ("console_left_rear", -20.0, -84.0, 50.0, [0.22, 0.0, -0.12]),
    ("console_right_front", 48.0, -52.0, 36.0, [0.0, 0.0, 0.0]),
    ("console_right_rear", 20.0, -84.0, 50.0, [-0.22, 0.0, -0.12]),
    // Between two seats.
    ("panel_middle", 14.0, -26.0, 30.0, [-0.40, 0.0, 0.0]),
    ("console_middle", 10.0, -66.0, 46.0, [-0.45, 0.0, -0.05]),
];

/// Bearing and height of the sun in the jet's axes (deg), so that it reaches the
/// upright panels, and the consoles.
const PANEL_SUN: (f32, f32) = (168.0, 32.0);
const CONSOLE_SUN: (f32, f32) = (-160.0, 78.0);

fn control_views(
    a: &CockpitViewsArgs,
    harness: &mut Harness,
    base: &Scene,
    stop: usize,
) -> Result<(), HarnessError> {
    for (name, yaw, pitch, fov, head_m) in CONTROL_VIEWS {
        let mut frame = base.clone();
        frame.view.vertical_fov_rad = fov.to_radians();
        if let Some(cockpit) = &mut frame.cockpit {
            cockpit.pilot = None;
            cockpit.head_offset_m = Vec3::from_array(head_m);
            cockpit.controls.gear_lever_down = stop == 0;
            frame.view.camera = head_camera(cockpit.rotation, yaw, pitch);
            let flat = name.starts_with("console") || name.starts_with("aux");
            let (sun_yaw, sun_pitch) = if flat { CONSOLE_SUN } else { PANEL_SUN };
            frame.view.sun_dir = head_camera(cockpit.rotation, sun_yaw, sun_pitch).forward;
        }
        let image = harness.render_frame(TestScene::AircraftCockpit, a.tier, &frame)?;
        let path = a.render.out_dir.join(format!("{name}_{stop}.png"));
        capture::write_png(&path, &image)?;
        tracing::info!("{name} -> {}", path.display());
    }
    Ok(())
}

/// One thing the pilot does, and where the head is meanwhile.
struct Pose {
    name: &'static str,
    yaw_deg: f32,
    pitch_deg: f32,
    pilot: PilotPose,
    /// Eyes from the design eye point, metres.
    head_m: Vec3,
    g_effect: f32,
    working: CockpitWorking,
}

/// The body thrown about, left hand to the gear lever, trigger, looks over each
/// shoulder, G.
fn poses() -> Vec<Pose> {
    let base = Pose {
        name: "screws_rest",
        yaw_deg: -22.0,
        pitch_deg: -40.0,
        pilot: PilotPose::default(),
        head_m: Vec3::ZERO,
        g_effect: 0.0,
        working: CockpitWorking::default(),
    };
    let reach = |name, reach| Pose {
        name,
        pilot: PilotPose {
            reach,
            ..PilotPose::default()
        },
        ..base
    };
    let back = |name, side: f32| Pose {
        name,
        yaw_deg: 140.0 * side,
        pitch_deg: -18.0,
        pilot: PilotPose {
            turn_rad: 0.42 * side,
            ..PilotPose::default()
        },
        head_m: Vec3::new(-0.13 * side, 0.01, 0.0),
        ..base
    };
    let g = |name, g_effect| Pose {
        name,
        yaw_deg: 0.0,
        pitch_deg: -8.0,
        g_effect,
        ..base
    };
    // Springs of the body at their limits, from above.
    let thrown = |name, pilot| Pose {
        name,
        yaw_deg: 0.0,
        pitch_deg: -52.0,
        pilot,
        ..base
    };
    let aside = |side: f32| PilotPose {
        tilt_rad: 0.12 * side,
        elbow_sway_m: Vec3::X * (-0.07 * side),
        knee_sway_m: [Vec3::X * (-0.045 * side); 2],
        ..PilotPose::default()
    };
    vec![
        thrown("rest", PilotPose::default()),
        thrown("thrown_left", aside(-1.0)),
        thrown("thrown_right", aside(1.0)),
        thrown(
            "braking",
            PilotPose {
                lean_rad: 0.12,
                elbow_sway_m: Vec3::Z * 0.05,
                ..PilotPose::default()
            },
        ),
        thrown(
            "heavy",
            PilotPose {
                lean_rad: 0.05,
                push_m: Vec3::Y * -0.032,
                sag_m: 0.034,
                elbow_sway_m: Vec3::Y * -0.08,
                knee_sway_m: [Vec3::X * 0.04, Vec3::X * -0.04],
                ..PilotPose::default()
            },
        ),
        reach("reach_50", 0.5),
        reach("reach_100", 1.0),
        Pose {
            name: "trigger",
            yaw_deg: 45.0,
            pitch_deg: -48.0,
            pilot: PilotPose {
                trigger: 1.0,
                breath: 1.0,
                ..PilotPose::default()
            },
            ..base
        },
        back("back_left", -1.0),
        back("back_right", 1.0),
        g("grey_out", 0.5),
        g("blackout", 0.85),
        g("red_out", -0.6),
        Pose {
            name: "screws_pushed",
            working: CockpitWorking {
                push: Vec3::new(0.3, -0.95, 0.0),
                chatter: 1.0,
                time_s: 1.0,
            },
            ..base
        },
        base,
    ]
}

/// Name, head yaw and pitch, then bearing and height of the sun over the jet's
/// own axes (deg).
const GLASS_VIEWS: [(&str, f32, f32, f32, f32); 7] = [
    ("sun_ahead", 0.0, -8.0, 14.0, 22.0),
    ("sun_side", 62.0, 4.0, 75.0, 16.0),
    ("sun_by_frame", 40.0, 0.0, 24.0, -2.0),
    ("sun_out_of_view", 0.0, -8.0, 70.0, 30.0),
    ("sun_low", -20.0, 0.0, -14.0, 6.0),
    ("horizon_left", -55.0, 0.0, 170.0, 40.0),
    ("overhead", 20.0, 48.0, 170.0, 40.0),
];

fn glass_views(
    a: &CockpitViewsArgs,
    harness: &mut Harness,
    base: &Scene,
) -> Result<(), HarnessError> {
    for (name, yaw, pitch, sun_yaw, sun_pitch) in GLASS_VIEWS {
        let mut frame = base.clone();
        if let Some(cockpit) = &frame.cockpit {
            frame.view.camera = head_camera(cockpit.rotation, yaw, pitch);
            frame.view.sun_dir = head_camera(cockpit.rotation, sun_yaw, sun_pitch).forward;
        }
        let image = harness.render_frame(TestScene::AircraftCockpit, a.tier, &frame)?;
        let path = a.render.out_dir.join(format!("{name}.png"));
        capture::write_png(&path, &image)?;
        tracing::info!("{name} -> {}", path.display());
    }
    Ok(())
}

/// Light: name, then bearing and height of the sun over the jet's axes (deg).
const PANE_LIGHTS: [(&str, f32, f32); 4] = [
    ("noon", 150.0, 62.0),
    ("low_ahead", 14.0, 9.0),
    ("low_behind", 176.0, 17.0),
    ("night", 150.0, -24.0),
];
/// Head: name, yaw and pitch (deg), eyes from the design eye point (m), field
/// of view (deg).
const PANE_HEADS: [(&str, f32, f32, [f32; 3], f32); 4] = [
    ("wide", 0.0, -9.0, [0.0; 3], 68.0),
    ("centred", 0.0, -4.0, [0.0; 3], 30.0),
    ("aside", 9.0, -4.0, [0.09, 0.02, 0.0], 30.0),
    ("turned", 24.0, -6.0, [-0.06, 0.0, 0.04], 45.0),
];

fn pane_views(
    a: &CockpitViewsArgs,
    harness: &mut Harness,
    base: &Scene,
) -> Result<(), HarnessError> {
    for (light, sun_yaw, sun_pitch) in PANE_LIGHTS {
        for (head, yaw, pitch, head_m, fov) in PANE_HEADS {
            let mut frame = base.clone();
            frame.view.vertical_fov_rad = fov.to_radians();
            if let Some(cockpit) = &mut frame.cockpit {
                cockpit.hud.vertical_fov_rad = fov.to_radians();
                cockpit.head_offset_m = Vec3::from_array(head_m);
                frame.view.camera = head_camera(cockpit.rotation, yaw, pitch);
                frame.view.sun_dir = head_camera(cockpit.rotation, sun_yaw, sun_pitch).forward;
            }
            let image = harness.render_frame(TestScene::AircraftCockpit, a.tier, &frame)?;
            let path = a.render.out_dir.join(format!("{light}_{head}.png"));
            capture::write_png(&path, &image)?;
            tracing::info!("{light} {head} -> {}", path.display());
        }
    }
    Ok(())
}

/// Renders every view into `<out>/<name>.png`.
pub fn run(a: &CockpitViewsArgs) -> Result<(), HarnessError> {
    let r = &a.render;
    let mut harness = Harness::new(r.api, r.width, r.height)?;
    harness.set_aircraft(&a.aircraft);
    harness.show_switches();
    let scene = TestScene::AircraftCockpit;
    let base = scene.frame(r.time_s, r.width, r.height);
    if let Some(strength) = a.glass {
        harness.renderer().set_canopy_glass(strength)?;
        return glass_views(a, &mut harness, &base);
    }
    if let Some(look) = a.hud_glass {
        harness.renderer().set_hud_glass(look);
        return pane_views(a, &mut harness, &base);
    }
    if let Some(stop) = a.controls {
        harness.set_control_stop(stop);
        return control_views(a, &mut harness, &base, stop);
    }
    if a.poses {
        for p in poses() {
            let mut frame = base.clone();
            if let Some(cockpit) = &mut frame.cockpit {
                cockpit.pilot = Some(p.pilot);
                cockpit.head_offset_m = p.head_m;
                cockpit.g_effect = p.g_effect;
                cockpit.working = p.working;
                frame.view.camera = head_camera(cockpit.rotation, p.yaw_deg, p.pitch_deg);
            }
            let image = harness.render_frame(scene, a.tier, &frame)?;
            let path = r.out_dir.join(format!("{}.png", p.name));
            capture::write_png(&path, &image)?;
            tracing::info!("{} -> {}", p.name, path.display());
        }
        return Ok(());
    }
    for (name, yaw, pitch, fov) in VIEWS {
        let mut frame = base.clone();
        frame.view.vertical_fov_rad = fov.to_radians();
        if let Some(cockpit) = &mut frame.cockpit {
            cockpit.hud.vertical_fov_rad = fov.to_radians();
            frame.view.camera = head_camera(cockpit.rotation, yaw, pitch);
            if a.test_picture {
                cockpit.avionics = test_picture(cockpit.avionics);
            }
        }
        let image = harness.render_frame(scene, a.tier, &frame)?;
        let path = r.out_dir.join(format!("{name}.png"));
        capture::write_png(&path, &image)?;
        tracing::info!("{name} -> {}", path.display());
    }
    Ok(())
}

/// Camera of a head turned in the aircraft frame (`+Z` nose, `+X` left).
fn head_camera(aircraft: Quat, yaw_deg: f32, pitch_deg: f32) -> CameraBasis {
    let head = aircraft
        * Quat::from_rotation_y(-yaw_deg.to_radians())
        * Quat::from_rotation_x(-pitch_deg.to_radians());
    CameraBasis {
        right: (head * Vec3::NEG_X).to_array(),
        up: (head * Vec3::Y).to_array(),
        forward: (head * Vec3::Z).to_array(),
    }
}

/// A made-up situation that exercises every display page and lamp colour.
fn test_picture(real: AvionicsState) -> AvionicsState {
    let mut a = real;
    let contact = |az: f32, km: f32, locked, friendly| {
        Some(RadarContact {
            azimuth_rad: az.to_radians(),
            range_m: km * 1000.0,
            closure_mps: 310.0,
            locked,
            friendly,
            ..RadarContact::default()
        })
    };
    a.contacts[0] = contact(12.0, 21.0, true, false);
    a.contacts[1] = contact(-24.0, 33.0, false, false);
    a.contacts[2] = contact(38.0, 15.0, false, true);
    a.threats[0] = Some(RwrThreat {
        azimuth_rad: 0.3,
        strength: 0.7,
        level: ThreatLevel::Track,
        symbol: TextLine::new("29"),
    });
    a.threats[1] = Some(RwrThreat {
        azimuth_rad: -2.2,
        strength: 0.3,
        level: ThreatLevel::Search,
        symbol: TextLine::new("S"),
    });
    a.stores = StoresReadout {
        master_arm: true,
        selected: SelectedWeapon::Aim9,
        gun_rounds: 511,
        aim9_count: 2,
        aim9_carried: 2,
        aim120_count: 1,
        aim120_carried: 2,
        bombs: 0,
        seeker_lock: true,
        flares: 30,
        chaff: 60,
        ..StoresReadout::default()
    };
    a.lamps = WarningLamps {
        master_caution: true,
        fuel_low: true,
        ..WarningLamps::default()
    };
    a.elapsed_s = 754.0;
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_turns_and_nods_the_right_way() {
        // Identity attitude: nose +Z, up +Y, so the pilot's right is -X.
        let right = head_camera(Quat::IDENTITY, 90.0, 0.0);
        assert!(Vec3::from(right.forward).abs_diff_eq(Vec3::NEG_X, 1e-5));
        let down = head_camera(Quat::IDENTITY, 0.0, -90.0);
        assert!(Vec3::from(down.forward).abs_diff_eq(Vec3::NEG_Y, 1e-5));
        assert!(Vec3::from(down.right).abs_diff_eq(Vec3::NEG_X, 1e-5));
    }
}
