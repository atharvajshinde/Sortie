//! `escape-views`: moments of an ejection on contact sheets, for judging the
//! pilot, the seat and the parachute by eye. Everything is above the runway,
//! in the light of the game, and placed by hand instead of by the simulation.

use glam::{DVec3, Quat, Vec2, Vec3};
use sortie_render::QualityTier;
use sortie_render::camera::CameraBasis;
use sortie_render::capture;
use sortie_render::jumper::{Jumper, JumperPose, Parachute};
use sortie_render::scene::{Scene, TestScene};

use crate::args::EscapeViewsArgs;
use crate::harness::{Harness, HarnessError};
use crate::people_views::{Studio, sheet};

/// Columns of a sheet.
const COLUMNS: usize = 4;
/// Hips above the runway in the air and on it, metres.
const HIGH_M: f32 = 60.0;
const DOWN_M: f32 = 1.0;

/// One picture: its name, what the pilot does and for how long, seconds since
/// the parachute was fired, and the camera: degrees round the pilot to their
/// left, how much higher it is, its distance and the height it looks at,
/// metres, and its field of view, degrees.
type Shot = (
    &'static str,
    JumperPose,
    f32,
    Option<f32>,
    (f32, f32, f32, f32, f32),
);

use JumperPose::{Floating, Hanging, Landed, Limp, Lying, Seated};

const SHOTS: [Shot; 28] = [
    ("seat", Seated, 0.2, None, (40.0, 0.6, 4.4, 0.1, 30.0)),
    ("seat-side", Seated, 0.9, None, (90.0, 0.3, 4.4, 0.1, 30.0)),
    ("seat-back", Seated, 0.6, None, (150.0, 0.9, 4.4, 0.1, 30.0)),
    ("seat-face", Seated, 0.0, None, (22.0, 0.7, 1.7, 0.5, 34.0)),
    ("drogue", Seated, 0.8, None, (115.0, 1.0, 13.0, 0.3, 40.0)),
    (
        "fired",
        Seated,
        1.3,
        Some(0.24),
        (75.0, 1.0, 17.0, 5.0, 48.0),
    ),
    (
        "streams",
        Hanging,
        0.25,
        Some(0.5),
        (75.0, 1.0, 17.0, 5.0, 48.0),
    ),
    (
        "fills",
        Hanging,
        0.6,
        Some(0.85),
        (75.0, 1.0, 17.0, 5.0, 48.0),
    ),
    (
        "half",
        Hanging,
        0.9,
        Some(1.15),
        (75.0, 1.0, 17.0, 5.0, 48.0),
    ),
    (
        "full",
        Hanging,
        1.55,
        Some(1.8),
        (75.0, 1.0, 17.0, 5.0, 48.0),
    ),
    (
        "hangs",
        Hanging,
        9.0,
        Some(9.3),
        (35.0, 2.0, 17.0, 4.4, 48.0),
    ),
    (
        "inside",
        Hanging,
        9.0,
        Some(9.3),
        (20.0, -7.0, 13.0, 5.0, 60.0),
    ),
    (
        "above",
        Hanging,
        9.0,
        Some(9.3),
        (200.0, 17.0, 14.0, 7.0, 42.0),
    ),
    (
        "risers",
        Hanging,
        9.0,
        Some(9.3),
        (30.0, 0.2, 3.6, 0.35, 34.0),
    ),
    (
        "risers-back",
        Hanging,
        9.0,
        Some(9.3),
        (165.0, 0.4, 3.6, 0.35, 34.0),
    ),
    (
        "face",
        Hanging,
        9.0,
        Some(9.3),
        (20.0, 0.5, 1.5, 0.62, 30.0),
    ),
    (
        "looks-up",
        Hanging,
        3.6,
        Some(3.9),
        (60.0, 0.4, 3.6, 0.35, 34.0),
    ),
    (
        "kit",
        Hanging,
        9.0,
        Some(9.3),
        (60.0, -1.0, 9.0, -1.6, 44.0),
    ),
    ("limp", Limp, 6.0, Some(6.3), (30.0, 0.2, 3.6, 0.1, 34.0)),
    (
        "touch",
        Landed,
        0.12,
        Some(20.0),
        (60.0, 0.8, 4.6, -0.3, 34.0),
    ),
    (
        "rolls",
        Landed,
        0.40,
        Some(20.0),
        (60.0, 0.8, 4.6, -0.5, 34.0),
    ),
    (
        "lies",
        Landed,
        1.6,
        Some(21.0),
        (60.0, 1.2, 4.6, -0.6, 34.0),
    ),
    (
        "kneels",
        Landed,
        3.05,
        Some(23.0),
        (40.0, 0.8, 4.6, -0.3, 34.0),
    ),
    (
        "stands",
        Landed,
        5.0,
        Some(25.0),
        (30.0, 0.8, 4.6, 0.0, 34.0),
    ),
    (
        "falls",
        Landed,
        1.8,
        Some(21.0),
        (200.0, 3.0, 19.0, 2.0, 48.0),
    ),
    (
        "fallen",
        Landed,
        7.0,
        Some(27.0),
        (200.0, 3.0, 15.0, 0.0, 48.0),
    ),
    ("lying", Lying, 4.0, Some(9.0), (60.0, 1.6, 4.6, -0.6, 34.0)),
    (
        "floats",
        Floating,
        6.0,
        Some(20.0),
        (40.0, 1.3, 5.2, 0.3, 34.0),
    ),
];

fn frame(studio: &Studio, shot: &Shot) -> Scene {
    let (_, pose, t, chute_s, (round_deg, up_m, away_m, target_m, fov_deg)) = *shot;
    let down = matches!(pose, Landed | Lying | Floating);
    let hips = studio.ground + DVec3::Y * f64::from(if down { DOWN_M } else { HIGH_M });
    let turn = Quat::from_rotation_y(0.35);
    let side = turn * Quat::from_rotation_y(round_deg.to_radians()) * Vec3::Z;
    let eye = side * away_m + Vec3::Y * (target_m + up_m);
    let at = hips + eye.as_dvec3();
    let mut scene = studio.base.clone();
    let target = hips + DVec3::Y * f64::from(target_m);
    scene.view.camera = CameraBasis::look_at(at, target, DVec3::Y);
    scene.view.vertical_fov_rad = fov_deg.to_radians();
    scene.view.camera_altitude_m = at.y as f32;
    scene.camera_pos_m = at;
    let hips = -eye;
    let away = Vec3::new(0.0, -200.0, 0.0);
    // The wind of the fall comes from ahead while the seat still flies.
    let trails = (turn * Vec3::new(0.0, 0.35, -1.0)).normalize();
    let up = match chute_s {
        Some(s) => trails.lerp(Vec3::Y, (s / 2.6).min(1.0)).normalize(),
        None => Vec3::Y,
    };
    let body = match pose {
        Hanging | Limp => Quat::from_rotation_arc(Vec3::Y, up) * turn,
        Seated | Landed | Floating | Lying => turn,
    };
    scene.ordnance.jumpers = vec![Jumper {
        canopy: None,
        seat: match pose {
            Seated => (hips, turn),
            Hanging | Limp | Landed | Floating | Lying => (hips + away, turn),
        },
        drogue: (pose == Seated).then_some((trails, t)),
        pilot: (hips, body),
        pose: (pose, t),
        chute: chute_s.map(|age_s| Parachute {
            age_s,
            fails: pose == Lying,
            up,
            lee: turn * Vec3::new(0.7, 0.0, -0.7),
            down_s: down.then_some(t),
            slope: Vec2::ZERO,
        }),
        kit_s: matches!(pose, Hanging | Landed)
            .then_some(chute_s.unwrap_or(0.0) - 4.3)
            .filter(|s| *s > 0.0),
    }];
    scene
}

/// Writes `escape_<tier>.png` for each tier.
pub fn run(a: &EscapeViewsArgs) -> Result<(), HarnessError> {
    let r = &a.render;
    let studio = Studio::new(r.width, r.height)?;
    let mut harness = Harness::new(r.api, r.width, r.height)?;
    let tiers = a
        .tier
        .map_or_else(|| vec![QualityTier::Potato, QualityTier::High], |t| vec![t]);
    let wanted = |s: &&Shot| a.shots.is_empty() || a.shots.iter().any(|n| n == s.0);
    for tier in tiers {
        let mut cells = Vec::new();
        for shot in SHOTS.iter().filter(wanted) {
            let scene = frame(&studio, shot);
            cells.push(harness.render_frame(TestScene::Terrain, tier, &scene)?);
        }
        let Some(image) = sheet(&cells, COLUMNS.min(cells.len())) else {
            tracing::error!("no shot is called that");
            return Ok(());
        };
        let path = r.out_dir.join(format!("escape_{}.png", tier.name()));
        capture::write_png(&path, &image)?;
        tracing::info!("{}x{} -> {}", image.width, image.height, path.display());
    }
    Ok(())
}
