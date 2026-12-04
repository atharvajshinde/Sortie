//! What one frame shows, and the built-in verification scenes.
//!
//! The verification scenes are pure functions of time and viewport size, so
//! the screenshot harness can reproduce any frame exactly (golden images)
//! and the game binary can show the same scenes live.

use std::f32::consts::PI;

use glam::{Quat, Vec3};

use crate::camera::{CameraBasis, direction};
use crate::lit::MeshInstance;
use crate::sky::{SkyPalette, SkyView};

/// Everything the renderer needs for one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scene {
    /// Camera, projection and sun.
    pub view: SkyView,
    /// Sky and lighting preset.
    pub palette: SkyPalette,
    /// The lit test object, when shown.
    pub test_mesh: Option<MeshInstance>,
}

/// Built-in scenes used to verify the renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestScene {
    /// The M0 establishing view: sky, sun and distant haze only.
    Sky,
    /// A lit, rotating two-tone torus in front of the sky (M1 acceptance).
    LitMesh,
}

impl TestScene {
    /// Every scene, in harness order.
    pub const ALL: [Self; 2] = [Self::Sky, Self::LitMesh];

    /// Stable name used on the command line and in golden-image file names.
    pub fn name(self) -> &'static str {
        match self {
            Self::Sky => "sky",
            Self::LitMesh => "lit-mesh",
        }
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
                palette: SkyPalette::TEMPERATE_MORNING,
                test_mesh: None,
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
                    palette: SkyPalette::TEMPERATE_MORNING,
                    test_mesh: Some(MeshInstance {
                        position_rel_m: forward * 6.0,
                        rotation: tilt * spin,
                    }),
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
        let a = TestScene::LitMesh.frame(1.25, 640, 360);
        assert_eq!(a, TestScene::LitMesh.frame(1.25, 640, 360));
        assert_ne!(a, TestScene::LitMesh.frame(2.5, 640, 360));
    }
}
