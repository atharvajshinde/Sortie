//! What one frame shows, and the built-in verification scenes.
//!
//! The verification scenes are pure functions of time and viewport size, so
//! the screenshot harness can reproduce any frame exactly (golden images)
//! and the game binary can show the same scenes live.

use std::f32::consts::PI;

use glam::{DVec3, Quat, Vec3};

use crate::camera::{CameraBasis, direction};
use crate::hud::HudState;
use crate::lit::MeshInstance;
use crate::sky::{SkyPalette, SkyView};

/// Everything the renderer needs for one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scene {
    /// Camera, projection and sun.
    pub view: SkyView,
    /// Camera world position in metres (Y up). Used for camera-relative
    /// terrain and world rendering; `camera_pos_m.y` normally equals
    /// `view.camera_altitude_m`.
    pub camera_pos_m: DVec3,
    /// Sky and lighting preset.
    pub palette: SkyPalette,
    /// Whether to draw the loaded terrain map.
    pub show_terrain: bool,
    /// The lit test object, when shown.
    pub test_mesh: Option<MeshInstance>,
    /// Temporary modern fighter proxy mesh instance (Chase View).
    pub fighter_proxy: Option<MeshInstance>,
    /// Optional fighter Head-Up Display telemetry.
    pub hud: Option<HudState>,
}

/// Built-in scenes used to verify the renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestScene {
    /// The M0 establishing view: sky, sun and distant haze only.
    Sky,
    /// A lit, rotating two-tone torus in front of the sky (M1 acceptance).
    LitMesh,
    /// Flythrough over The Vale: 40 km terrain, river valley, uplands, water
    /// reflection and aerial perspective (M2 acceptance).
    Terrain,
}

impl TestScene {
    /// Every scene, in harness order.
    pub const ALL: [Self; 3] = [Self::Sky, Self::LitMesh, Self::Terrain];

    /// Stable name used on the command line and in golden-image file names.
    pub fn name(self) -> &'static str {
        match self {
            Self::Sky => "sky",
            Self::LitMesh => "lit-mesh",
            Self::Terrain => "terrain",
        }
    }

    /// True if this scene requires a loaded terrain map.
    pub fn needs_terrain(self) -> bool {
        matches!(self, Self::Terrain)
    }

    /// Looks a scene up by [`TestScene::name`].
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }

    /// The frame at `time_s` seconds for a `width` x `height` viewport.
    pub fn frame(self, time_s: f32, width: u32, height: u32) -> Scene {
        let aspect = width as f32 / height.max(1) as f32;
        // Late-morning sun off the right shoulder.
        let sun_dir = direction(32f32.to_radians(), 24f32.to_radians());
        match self {
            Self::Sky => Scene {
                view: SkyView {
                    camera: CameraBasis::from_heading_pitch(0.0, 10f32.to_radians()),
                    vertical_fov_rad: 55f32.to_radians(),
                    aspect,
                    camera_altitude_m: 1500.0,
                    sun_dir,
                },
                camera_pos_m: DVec3::new(0.0, 1500.0, 0.0),
                palette: SkyPalette::TEMPERATE_MORNING,
                show_terrain: false,
                test_mesh: None,
                fighter_proxy: None,
                hud: None,
            },
            Self::LitMesh => {
                // Looking away from the sun, which stands over the camera's
                // right shoulder: the classic three-quarter key for reading
                // form, with the cooler anti-sun sky as the backdrop.
                let camera = CameraBasis::from_heading_pitch(
                    (32f32 + 180.0 - 50.0).to_radians(),
                    -6f32.to_radians(),
                );
                let forward = Vec3::from(camera.forward);
                // Tilted so the top, the hole and the pale underside band
                // all show, spinning at about one turn every ten seconds.
                let spin = Quat::from_rotation_y(time_s * 2.0 * PI / 10.0);
                // Positive rotation about the camera's right axis leans the top
                // towards the viewer (right x up points back at the camera).
                let tilt = Quat::from_axis_angle(Vec3::from(camera.right), 22f32.to_radians());
                Scene {
                    view: SkyView {
                        camera,
                        vertical_fov_rad: 40f32.to_radians(),
                        aspect,
                        camera_altitude_m: 1500.0,
                        sun_dir,
                    },
                    camera_pos_m: DVec3::new(0.0, 1500.0, 0.0),
                    palette: SkyPalette::TEMPERATE_MORNING,
                    show_terrain: false,
                    test_mesh: Some(MeshInstance {
                        position_rel_m: forward * 6.0,
                        rotation: tilt * spin,
                    }),
                    fighter_proxy: None,
                    hud: None,
                }
            }
            Self::Terrain => {
                // Dramatic Owens Valley -> Eastern Sierra Nevada (Mt. Whitney 4,418 m)
                // jet corridor vista: flying WNW at 210 m/s (~410 kt) from above
                // Sierra Range AFB (RWY 16/34) straight towards the sunlit 4,400 m
                // granite peaks and snow-dusted glacial cirques.
                let heading_rad = 302f32.to_radians();
                let pitch_rad = -5.5f32.to_radians();
                let camera = CameraBasis::from_heading_pitch(heading_rad, pitch_rad);
                let speed_mps = 210.0_f64;
                let t = f64::from(time_s).rem_euclid(75.0);
                let dir_xz =
                    glam::DVec2::new(f64::from(heading_rad.sin()), f64::from(-heading_rad.cos()));
                let start_xz = glam::DVec2::new(12400.0, 11200.0);
                let pos_xz = start_xz + dir_xz * (speed_mps * t);
                let alt_m = 2050.0 + 90.0 * (t * 0.06).sin();
                // Crisp morning sun from the ESE illuminating the sheer eastern Sierra wall.
                let sierra_sun = direction(118f32.to_radians(), 28f32.to_radians());
                Scene {
                    view: SkyView {
                        camera,
                        vertical_fov_rad: 55f32.to_radians(),
                        aspect,
                        camera_altitude_m: alt_m as f32,
                        sun_dir: sierra_sun,
                    },
                    camera_pos_m: DVec3::new(pos_xz.x, alt_m, pos_xz.y),
                    palette: SkyPalette::SIERRA_MORNING,
                    show_terrain: true,
                    test_mesh: None,
                    fighter_proxy: None,
                    hud: None,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for s in TestScene::ALL {
            assert_eq!(TestScene::from_name(s.name()), Some(s));
        }
        assert_eq!(TestScene::from_name("nope"), None);
    }

    #[test]
    fn frames_are_deterministic_and_animate() {
        for s in [TestScene::LitMesh, TestScene::Terrain] {
            let a = s.frame(1.25, 640, 360);
            assert_eq!(a, s.frame(1.25, 640, 360));
            assert_ne!(a, s.frame(2.5, 640, 360));
        }
    }
}
