//! `cockpit-views`: a 3D cockpit seen in seven head directions.

use glam::{Quat, Vec3};
use sortie_render::avionics::{
    AvionicsState, RadarContact, RwrThreat, SelectedWeapon, StoresReadout, ThreatLevel,
    WarningLamps,
};
use sortie_render::camera::CameraBasis;
use sortie_render::capture;
use sortie_render::scene::TestScene;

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

/// Renders every view into `<out>/<name>.png`.
pub fn run(a: &CockpitViewsArgs) -> Result<(), HarnessError> {
    let r = &a.render;
    let mut harness = Harness::new(r.api, r.width, r.height)?;
    harness.set_aircraft(&a.aircraft);
    let scene = TestScene::AircraftCockpit;
    let base = scene.frame(r.time_s, r.width, r.height);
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
    });
    a.threats[1] = Some(RwrThreat {
        azimuth_rad: -2.2,
        strength: 0.3,
        level: ThreatLevel::Search,
    });
    a.stores = StoresReadout {
        master_arm: true,
        selected: SelectedWeapon::Aim9,
        gun_rounds: 511,
        aim9_count: 2,
        aim9_carried: 2,
        seeker_lock: true,
        flares: 30,
        chaff: 60,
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
