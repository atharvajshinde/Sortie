//! `people-views`: the people of the airbase on contact sheets, for judging
//! them by eye. They stand on the runway in the light of the game.
//!
//! One sheet has every look at every level of detail from the front, from the
//! side and with the face close up; the other has every look in every pose.
//! A third picture has all six together. The same view is drawn without them
//! first, so the log says what they add in draws, triangles and textures.

use glam::{DVec3, Quat, Vec3};
use sortie_core::paths::find_data_dir;
use sortie_gl::RgbaImage;
use sortie_render::QualityTier;
use sortie_render::camera::{CameraBasis, direction};
use sortie_render::capture;
use sortie_render::people::{Look, PersonInstance, Stance};
use sortie_render::scene::{Scene, TestScene};
use sortie_terrain::Terrain;

use crate::args::PeopleViewsArgs;
use crate::harness::{Harness, HarnessError};

/// From where somebody is seen: name, turn about them (degrees to their
/// left), height of the camera and of what it looks at, distance (m), and
/// field of view (degrees). The last three heights are for 1.75 m.
#[derive(Debug, Clone, Copy)]
struct View {
    name: &'static str,
    turn_deg: f32,
    eye_m: f32,
    target_m: f32,
    distance_m: f32,
    fov_deg: f32,
}

const fn view(
    name: &'static str,
    turn_deg: f32,
    eye_m: f32,
    target_m: f32,
    distance_m: f32,
    fov_deg: f32,
) -> View {
    View {
        name,
        turn_deg,
        eye_m,
        target_m,
        distance_m,
        fov_deg,
    }
}

const VIEWS: [View; 8] = [
    view("front", 12.0, 1.45, 0.98, 4.2, 31.0),
    view("side", 90.0, 1.45, 0.98, 4.2, 31.0),
    view("face", 24.0, 1.66, 1.64, 1.25, 19.0),
    view("back", 195.0, 1.45, 0.98, 4.2, 31.0),
    view("chest", 20.0, 1.45, 1.30, 1.6, 30.0),
    view("hands", 40.0, 1.10, 0.92, 1.3, 32.0),
    view("feet", 35.0, 0.60, 0.12, 1.4, 26.0),
    view("far", 25.0, 1.70, 1.00, 12.0, 11.0),
];

/// Heading of the people, and of the sun about 40 degrees to their left.
const FACING_DEG: f32 = 160.0;
const SUN_AZIMUTH_DEG: f32 = 118.0;
const SUN_ELEVATION_DEG: f32 = 38.0;
/// Place on the runway, away from its painted marks.
const ALONG_M: f64 = 260.0;
const ACROSS_M: f64 = 9.0;
/// Camera and spacing of the picture with everybody.
const GROUP_DISTANCE_M: f32 = 8.0;
const GROUP_STEP_M: f32 = 1.1;
const GROUP_FOV_DEG: f32 = 32.0;
/// Gap between cells, pixels.
const GAP_PX: usize = 3;

fn stature_m(look: Look) -> f32 {
    match look {
        Look::Marshaller => 1.80,
        Look::CrewChief => 1.84,
        Look::Mechanic => 1.63,
        Look::Technician => 1.74,
        Look::Loader => 1.71,
        Look::Guard => 1.88,
    }
}

struct Studio {
    base: Scene,
    ground: DVec3,
}

impl Studio {
    fn new(width: u32, height: u32) -> Result<Self, HarnessError> {
        let data = find_data_dir().ok_or(HarnessError::MissingDataDir)?;
        let map = Terrain::load(&data.join("terrain/sierra"))?;
        let field = map.desc.airfields.first();
        let field = field.ok_or(HarnessError::MissingDataDir)?;
        let h = f64::from(field.heading_deg as f32).to_radians();
        let (x, z) = (
            f64::from(field.center_x_m as f32) + ACROSS_M * h.cos() + ALONG_M * h.sin(),
            f64::from(field.center_z_m as f32) + ACROSS_M * h.sin() - ALONG_M * h.cos(),
        );
        let mut base = TestScene::Terrain.frame(2.0, width, height);
        base.view.sun_dir = direction(SUN_AZIMUTH_DEG.to_radians(), SUN_ELEVATION_DEG.to_radians());
        Ok(Self {
            base,
            ground: DVec3::new(x, field.elevation_m, z),
        })
    }

    fn frame(&self, look: Look, stance: Stance, v: View) -> Scene {
        let heading_rad = FACING_DEG.to_radians();
        let k = stature_m(look) / 1.75;
        let facing = Quat::from_rotation_y(std::f32::consts::PI - heading_rad);
        let side = facing * Quat::from_rotation_y(v.turn_deg.to_radians()) * Vec3::Z;
        let kneels = !stance.standing() && v.name != "feet";
        let lower = if kneels { 0.30 } else { 0.0 };
        let raise = if stance == Stance::ArmsRaised {
            0.22
        } else {
            0.0
        };
        let eye = side * v.distance_m + Vec3::Y * (v.eye_m * k + raise - lower);
        let target = Vec3::Y * (v.target_m * k + raise - lower);
        let at = self.ground + eye.as_dvec3();
        let mut scene = self.base.clone();
        scene.view.camera = CameraBasis::look_at(at, self.ground + target.as_dvec3(), DVec3::Y);
        scene.view.vertical_fov_rad = (v.fov_deg + raise * 22.0).to_radians();
        scene.view.camera_altitude_m = at.y as f32;
        scene.camera_pos_m = at;
        scene.people = vec![PersonInstance {
            look,
            position_rel_m: -eye,
            heading_rad,
            pose: stance.pose(),
        }];
        scene
    }

    /// Everybody side by side as somebody on the ground sees them, or the
    /// same view of the empty runway.
    fn group(&self, looks: &[Look], there: bool) -> Scene {
        let heading_rad = FACING_DEG.to_radians();
        let facing = Quat::from_rotation_y(std::f32::consts::PI - heading_rad);
        let eye = facing * Vec3::new(0.0, 1.7, GROUP_DISTANCE_M);
        let at = self.ground + eye.as_dvec3();
        let mut scene = self.base.clone();
        scene.view.camera =
            CameraBasis::look_at(at, self.ground + DVec3::new(0.0, 1.0, 0.0), DVec3::Y);
        scene.view.vertical_fov_rad = GROUP_FOV_DEG.to_radians();
        scene.view.camera_altitude_m = at.y as f32;
        scene.camera_pos_m = at;
        let middle = (looks.len() as f32 - 1.0) / 2.0;
        let stances = Stance::ALL.into_iter().cycle();
        if there {
            scene.people = looks
                .iter()
                .zip(stances)
                .enumerate()
                .map(|(i, (&look, stance))| PersonInstance {
                    look,
                    position_rel_m: facing * Vec3::X * ((i as f32 - middle) * GROUP_STEP_M) - eye,
                    heading_rad,
                    pose: stance.pose(),
                })
                .collect();
        }
        scene
    }
}

/// Puts equal pictures into rows of `columns`.
fn sheet(cells: &[RgbaImage], columns: usize) -> Option<RgbaImage> {
    let (w, h) = (
        cells.first()?.width as usize,
        cells.first()?.height as usize,
    );
    let (width, height) = (
        columns * (w + GAP_PX) - GAP_PX,
        cells.len().div_ceil(columns) * (h + GAP_PX) - GAP_PX,
    );
    let mut pixels = [0, 0, 0, 255].repeat(width * height);
    for (i, cell) in cells.iter().enumerate() {
        let (left, top) = ((i % columns) * (w + GAP_PX), (i / columns) * (h + GAP_PX));
        for (y, row) in cell.pixels.chunks_exact(w * 4).enumerate() {
            let at = ((top + y) * width + left) * 4;
            pixels[at..at + w * 4].copy_from_slice(row);
        }
    }
    Some(RgbaImage {
        width: width as u32,
        height: height as u32,
        pixels,
    })
}

/// Writes `group_<tier>.png`, `looks_<tier>.png` and `poses_<tier>.png` for
/// each tier.
pub fn run(a: &PeopleViewsArgs) -> Result<(), HarnessError> {
    let r = &a.render;
    let studio = Studio::new(r.width, r.height)?;
    let mut harness = Harness::new(r.api, r.width, r.height)?;
    let looks: Vec<Look> = Look::ALL
        .into_iter()
        .filter(|l| a.looks.is_empty() || a.looks.iter().any(|n| n.eq_ignore_ascii_case(l.name())))
        .collect();
    let views: Vec<View> = if a.views.is_empty() {
        VIEWS[..3].to_vec()
    } else {
        let named = |v: &View| a.views.iter().any(|n| n == v.name);
        VIEWS.into_iter().filter(named).collect()
    };
    let levels: Vec<usize> = a.level.map_or_else(|| (0..3).collect(), |k| vec![k]);
    let write = |name: String, image: Option<RgbaImage>| -> Result<(), HarnessError> {
        let Some(image) = image else {
            tracing::error!("nobody and nothing is called that");
            return Ok(());
        };
        let path = r.out_dir.join(name);
        capture::write_png(&path, &image)?;
        tracing::info!("{}x{} -> {}", image.width, image.height, path.display());
        Ok(())
    };
    let tiers = a
        .tier
        .map_or_else(|| vec![QualityTier::Potato, QualityTier::High], |t| vec![t]);
    for tier in tiers {
        let mut draw =
            |frame: &Scene, level: Option<usize>| harness.render_people(tier, frame, level);
        if !a.poses_only && !a.looks_only {
            // Before anybody else is drawn: people load with the first of them.
            draw(&studio.group(&looks, false), a.level)?;
            let all = draw(&studio.group(&looks, true), a.level)?;
            write(format!("group_{}.png", tier.name()), Some(all))?;
        }
        if !a.poses_only {
            let mut cells = Vec::new();
            for &look in &looks {
                for &level in &levels {
                    for &v in &views {
                        cells.push(draw(&studio.frame(look, a.stance, v), Some(level))?);
                    }
                }
            }
            let columns = levels.len() * views.len();
            write(format!("looks_{}.png", tier.name()), sheet(&cells, columns))?;
        }
        if !a.looks_only {
            let mut cells = Vec::new();
            for stance in Stance::ALL {
                for &look in &looks {
                    // The level that the game shows at this distance.
                    cells.push(draw(&studio.frame(look, stance, a.pose_view()), None)?);
                }
            }
            let columns = looks.len();
            write(format!("poses_{}.png", tier.name()), sheet(&cells, columns))?;
        }
    }
    Ok(())
}

impl PeopleViewsArgs {
    /// Poses are seen from the first view asked for, or half from the side.
    fn pose_view(&self) -> View {
        let first = self.views.first();
        let named = first.and_then(|n| VIEWS.into_iter().find(|v| v.name == *n));
        named.unwrap_or(View {
            turn_deg: 38.0,
            ..VIEWS[0]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sheet_puts_cells_side_by_side() {
        let cell = |c: u8| RgbaImage {
            width: 2,
            height: 1,
            pixels: vec![c; 8],
        };
        let s = sheet(&[cell(1), cell(2), cell(3)], 2).expect("cells");
        assert_eq!((s.width, s.height), (7, 5));
        assert_eq!(s.pixels[0], 1);
        assert_eq!(s.pixels[5 * 4], 2);
        assert_eq!(s.pixels[4 * 7 * 4], 3);
        assert!(sheet(&[], 2).is_none());
    }
}
