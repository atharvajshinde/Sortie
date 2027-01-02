//! `jet-views`: an external aircraft model in named poses and from named
//! sides, for judging a model by eye.

use std::path::Path;

use glam::{DVec3, Vec3};
use sortie_assets::liveries::STANDARD;
use sortie_core::ramp::LandingLight;
use sortie_render::aircraft::AircraftAnim;
use sortie_render::camera::CameraBasis;
use sortie_render::capture;
use sortie_render::flex::AirframeFlex;
use sortie_render::scene::{Scene, TestScene};
use sortie_sim::stores::StoresSpec;

use crate::args::JetViewsArgs;
use crate::harness::{Harness, HarnessError};

/// A camera in the aircraft frame (`+X` port, `+Y` up, `+Z` nose).
pub(crate) struct View {
    pub(crate) name: &'static str,
    eye: Vec3,
    look_at: Vec3,
    fov_deg: f32,
}

const fn view(name: &'static str, eye: [f32; 3], look_at: [f32; 3], fov_deg: f32) -> View {
    View {
        name,
        eye: Vec3::from_array(eye),
        look_at: Vec3::from_array(look_at),
        fov_deg,
    }
}

pub(crate) const VIEWS: [View; 20] = [
    view("pylon", [5.9, -1.3, 3.2], [3.0, -0.4, -0.7], 34.0),
    view("belly", [2.6, -2.2, 3.4], [0.0, -1.15, -0.3], 34.0),
    view("low-quarter", [9.0, -3.0, 13.0], [0.0, -0.2, 0.0], 34.0),
    view("quarter", [11.0, 4.0, 15.0], [0.0, 0.0, 1.0], 34.0),
    view("rear-quarter", [9.0, 4.0, -16.0], [0.0, 0.2, -1.0], 34.0),
    view("front", [0.0, -0.2, 22.0], [0.0, 0.3, 0.0], 30.0),
    view("rear", [0.0, 0.6, -22.0], [0.0, 0.4, 0.0], 30.0),
    view("side", [24.0, 0.8, 0.8], [0.0, 0.5, 0.8], 32.0),
    view("top", [0.0, 25.0, 0.7], [0.0, 0.0, 0.8], 38.0),
    view("below", [0.0, -25.0, 0.7], [0.0, 0.0, 0.8], 38.0),
    view("cockpit", [2.4, 2.2, 6.4], [0.0, 0.7, 4.2], 32.0),
    view("nose-gear", [1.9, -1.5, 5.2], [0.0, -1.15, 3.1], 34.0),
    view("main-gear", [2.3, -2.0, 2.4], [0.7, -0.9, -0.3], 44.0),
    view("nozzle", [1.7, 0.6, -9.0], [0.0, -0.2, -5.4], 28.0),
    view("nozzles", [1.6, 1.1, -10.8], [0.0, 0.0, -6.3], 26.0),
    view("wingtip", [6.8, 0.9, 1.4], [4.4, -0.1, -1.2], 36.0),
    view("wing", [5.6, 2.6, -5.0], [2.6, 0.0, -0.9], 34.0),
    view("canard", [6.2, 2.6, 7.2], [1.6, 0.4, 3.6], 34.0),
    view("name", [2.6, 1.0, 5.9], [0.5, 0.4, 5.9], 16.0),
    view("tail", [5.6, 2.4, -9.6], [0.0, 1.0, -4.6], 40.0),
];

/// Every named pose of the moving parts.
const POSES: [&str; 22] = [
    "clean",
    "gear-down",
    "gear-doors",
    "gear-half",
    "gear-most",
    "deflect-plus",
    "deflect-minus",
    "airbrakes",
    "ground",
    "nozzle-open",
    "afterburner",
    "one-engine",
    "look-left",
    "pull",
    "push",
    "roll-right",
    "bays-open",
    "probe-out",
    "vector-up",
    "vector-right",
    "vector-apart",
    "swept",
];

fn pose(name: &str) -> Option<AircraftAnim> {
    let clean = AircraftAnim::default();
    let gear = |deploy: f32| AircraftAnim {
        gear_nose_deploy: deploy,
        gear_main_l_deploy: deploy,
        gear_main_r_deploy: deploy,
        landing_light: LandingLight::Landing,
        ..clean
    };
    // The limits of data/aircraft/f16c/aircraft.ron.
    let deflect = |s: f32| AircraftAnim {
        flaperon_l_rad: s * 0.3752,
        flaperon_r_rad: -s * 0.3752,
        lef_l_rad: 0.4363 * s.max(0.0),
        lef_r_rad: 0.4363 * s.max(0.0),
        stabilator_l_rad: s * 0.4363,
        stabilator_r_rad: -s * 0.4363,
        rudder_rad: s * std::f32::consts::FRAC_PI_6,
        ..clean
    };
    // Tips at the limits of `flexing.rs` for a half span of 5 m.
    let bent = |wing_m, twist_rad, tail_m, fin_m| AircraftAnim {
        flex: AirframeFlex {
            wing_m,
            twist_rad,
            tail_m,
            fin_m,
        },
        ..clean
    };
    Some(match name {
        "clean" => clean,
        "pull" => bent([0.26; 2], [-0.03; 2], [-0.06; 2], [0.0; 2]),
        "push" => bent([-0.12; 2], [0.014; 2], [0.04; 2], [0.0; 2]),
        "roll-right" => bent([0.18, 0.02], [-0.04, 0.02], [0.05, -0.05], [0.06, 0.06]),
        "gear-down" => gear(1.0),
        "gear-doors" => gear(0.2),
        "gear-half" => gear(0.5),
        "gear-most" => gear(0.65),
        "deflect-plus" => deflect(1.0),
        "deflect-minus" => deflect(-1.0),
        "airbrakes" => AircraftAnim {
            airbrake_l_rad: std::f32::consts::FRAC_PI_3,
            airbrake_r_rad: std::f32::consts::FRAC_PI_3,
            missiles_fired: 1,
            ..clean
        },
        "ground" => AircraftAnim {
            canopy_open: 1.0,
            tailhook_deploy: 1.0,
            nozzle_open: 0.6,
            gear_nose_steer_rad: 0.4,
            gear_nose_compress_m: 0.10,
            gear_main_l_compress_m: 0.10,
            gear_main_r_compress_m: 0.10,
            ..gear(1.0)
        },
        "nozzle-open" => AircraftAnim {
            nozzle_open: 1.0,
            ..clean
        },
        "look-left" => AircraftAnim {
            head_yaw_rad: -1.2,
            head_pitch_rad: 0.3,
            ..clean
        },
        "bays-open" => AircraftAnim {
            bay_side_open: 1.0,
            bay_main_open: 1.0,
            ..clean
        },
        "probe-out" => AircraftAnim {
            probe: 1.0,
            ..clean
        },
        "vector-up" => AircraftAnim {
            nozzle_vector_rad: 0.349,
            afterburner_plume: 1.0,
            nozzle_open: 0.9,
            stabilator_l_rad: -0.35,
            stabilator_r_rad: -0.35,
            canard_l_rad: 0.26,
            canard_r_rad: 0.26,
            ..clean
        },
        // Only jets with round nozzles that swing every way show these two.
        "vector-right" => AircraftAnim {
            nozzle_yaw_rad: 0.349,
            // Positive is the trailing edge to port.
            rudder_rad: -std::f32::consts::FRAC_PI_6,
            ..clean
        },
        "vector-apart" => AircraftAnim {
            nozzle_split_rad: 0.349,
            canard_l_rad: 0.26,
            canard_r_rad: -0.26,
            stabilator_l_rad: -0.2,
            stabilator_r_rad: 0.2,
            ..clean
        },
        // Of a twin: the port engine in full burner, the starboard one dead.
        "one-engine" => AircraftAnim {
            nozzle_open: 0.875,
            nozzle_apart: -0.125,
            afterburner_plume: 0.5,
            plume_apart: -0.5,
            ..clean
        },
        "afterburner" => AircraftAnim {
            nozzle_open: 0.9,
            afterburner_plume: 1.0,
            ..clean
        },
        "swept" => AircraftAnim {
            wing_sweep: 1.0,
            ..clean
        },
        _ => return None,
    })
}

/// Renders the chosen poses and views into `<out>/<pose>-<view>.png`.
pub fn run(a: &JetViewsArgs) -> Result<(), HarnessError> {
    let r = &a.render;
    let loadout = match &a.loadout {
        Some(id) => loadout_number(&a.aircraft, id)?,
        None => 0,
    };
    let mut harness = Harness::new(r.api, r.width, r.height)?;
    harness.set_aircraft(&a.aircraft);
    harness.set_liveries(&a.liveries);
    if a.formation {
        return formation(a, &mut harness);
    }
    let scene = TestScene::AircraftChase;
    if !a.liveries.is_empty() {
        harness.load_for(scene, a.tier)?;
    }
    let standard = [STANDARD.to_owned()];
    let liveries = match a.liveries.as_slice() {
        [] => &standard[..],
        some => some,
    };
    for id in liveries {
        let out = if liveries.len() > 1 {
            r.out_dir.join(id)
        } else {
            r.out_dir.clone()
        };
        let livery = harness.livery_number(id);
        shoot(a, &mut harness, loadout, livery, &out)?;
    }
    Ok(())
}

/// Sixteen jets at every distance, in the chosen liveries in turn.
fn formation(a: &JetViewsArgs, harness: &mut Harness) -> Result<(), HarnessError> {
    let r = &a.render;
    let scene = TestScene::AircraftFormation;
    harness.load_for(scene, a.tier)?;
    let mut frame = scene.frame(r.time_s, r.width, r.height);
    for (i, jet) in frame.aircraft.iter_mut().enumerate() {
        if let Some(id) = a.liveries.get(i % a.liveries.len().max(1)) {
            jet.livery = harness.livery_number(id);
        }
    }
    let image = harness.render_frame(scene, a.tier, &frame)?;
    let path = r.out_dir.join("formation.png");
    capture::write_png(&path, &image)?;
    tracing::info!("formation -> {}", path.display());
    Ok(())
}

fn shoot(
    a: &JetViewsArgs,
    harness: &mut Harness,
    loadout: u8,
    livery: u8,
    out: &Path,
) -> Result<(), HarnessError> {
    let r = &a.render;
    let scene = TestScene::AircraftChase;
    let base = scene.frame(r.time_s, r.width, r.height);
    for (pose_name, view_name) in &a.shots {
        let (Some(anim), Some(view)) = (
            pose(pose_name),
            VIEWS.iter().find(|v| v.name == view_name.as_str()),
        ) else {
            let views: Vec<_> = VIEWS.iter().map(|v| v.name).collect();
            tracing::error!(
                "unknown shot {pose_name}:{view_name}; poses {POSES:?}, views {views:?}"
            );
            continue;
        };
        let scaled = View {
            name: view.name,
            eye: view.eye * a.scale,
            look_at: view.look_at * a.scale,
            fov_deg: view.fov_deg,
        };
        let mut frame = base.clone();
        frame.hud = None;
        place_camera(&mut frame, &scaled);
        if let Some(jet) = frame.aircraft.first_mut() {
            jet.anim = anim;
            jet.livery = livery;
            if loadout != 0 {
                jet.anim.loadout = loadout;
                jet.anim.missiles_fired = a.gone.min(2);
                jet.anim.stores_gone = (1 << a.gone) - 1;
            }
            jet.forced_lod = Some(a.lod);
        }
        let image = harness.render_frame(scene, a.tier, &frame)?;
        let path = out.join(format!("{pose_name}-{view_name}.png"));
        capture::write_png(&path, &image)?;
        tracing::info!("{} -> {}", view.name, path.display());
    }
    Ok(())
}

/// The renderer's number for loadout `id`: one more than its index.
fn loadout_number(aircraft: &str, id: &str) -> Result<u8, HarnessError> {
    let data = sortie_core::paths::find_data_dir().ok_or(HarnessError::MissingDataDir)?;
    let spec = StoresSpec::load(&data.join("aircraft").join(aircraft).join("stores.ron"))?;
    spec.find(id)
        .and_then(|i| u8::try_from(i + 1).ok())
        .ok_or_else(|| HarnessError::UnknownLoadout(id.to_owned()))
}

/// Moves the frame's camera to `view` about its first aircraft.
pub(crate) fn place_camera(frame: &mut Scene, view: &View) {
    let Some(jet) = frame.aircraft.first_mut() else {
        return;
    };
    let centre: DVec3 = frame.camera_pos_m + jet.position_rel_m.as_dvec3();
    let eye = jet.rotation * view.eye;
    let forward = (jet.rotation * (view.look_at - view.eye)).normalize();
    let right = forward.cross(jet.rotation * Vec3::Y);
    // Straight up or down the nose points up the picture.
    let right = if right.length() < 0.05 {
        forward.cross(jet.rotation * Vec3::Z)
    } else {
        right
    }
    .normalize();
    frame.camera_pos_m = centre + eye.as_dvec3();
    jet.position_rel_m = -eye;
    frame.view.camera = CameraBasis {
        right: right.to_array(),
        up: right.cross(forward).to_array(),
        forward: forward.to_array(),
    };
    frame.view.camera_altitude_m = frame.camera_pos_m.y as f32;
    frame.view.vertical_fov_rad = view.fov_deg.to_radians();
}

#[cfg(test)]
mod tests {
    use super::*;
    use sortie_assets::{AircraftAssetTier, load_external_bundle};

    #[test]
    fn every_listed_pose_exists() {
        for p in POSES {
            assert!(pose(p).is_some(), "{p}");
        }
        assert!(pose("nope").is_none());
    }

    #[test]
    fn cameras_look_at_the_aircraft() {
        for v in &VIEWS {
            let mut frame = TestScene::AircraftChase.frame(0.0, 640, 360);
            place_camera(&mut frame, v);
            let jet = frame.aircraft[0];
            let target = jet.position_rel_m + jet.rotation * v.look_at;
            let f = Vec3::from(frame.view.camera.forward);
            assert!(target.normalize().dot(f) > 0.999, "{}", v.name);
            assert!(Vec3::from(frame.view.camera.up).is_normalized());
        }
    }

    #[test]
    fn store_stations_are_the_hardpoints_of_the_model() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        for id in ["f16c", "f15c", "fa18c", "f22a", "f35a", "tejas"] {
            let dir = data.join("aircraft").join(id);
            let spec = StoresSpec::load(&dir.join("stores.ron")).expect("stores.ron");
            for tier in [AircraftAssetTier::High, AircraftAssetTier::Potato] {
                let model = load_external_bundle(&dir, id, tier).expect("model");
                for h in &spec.hardpoints {
                    let name = format!("hardpoint_{}", h.id);
                    let points = &model.lods[0].empties.hardpoints;
                    let at = points.iter().find(|(n, _)| *n == name).map(|(_, p)| *p);
                    let at = at.unwrap_or_else(|| panic!("{id} has no {name}"));
                    let off = (at.as_dvec3() - DVec3::from_array(h.pos_m)).length();
                    assert!(off < 0.01, "{id}: {name} is {off:.3} m from the model's");
                }
            }
        }
    }
}
