//! Camera modes and interactive free-fly camera.

use glam::DVec3;
use sdl2::keyboard::Scancode;
use sortie_render::camera::{CameraBasis, direction};
use sortie_render::scene::Scene;
use sortie_render::sky::{SkyPalette, SkyView};

/// Active camera view during flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraMode {
    Chase,
    CockpitHud,
    FreeFly,
}

impl CameraMode {
    /// Advances to the next view mode.
    pub fn next(self) -> Self {
        match self {
            Self::Chase => Self::CockpitHud,
            Self::CockpitHud => Self::FreeFly,
            Self::FreeFly => Self::Chase,
        }
    }

    /// Short HUD label for this view mode.
    pub fn label(self) -> &'static str {
        match self {
            Self::Chase => "CHASE",
            Self::CockpitHud => "HUD",
            Self::FreeFly => "FREE",
        }
    }
}

/// Interactive free-fly camera for inspecting terrain.
#[derive(Debug, Clone)]
pub struct FreeCamera {
    pub pos_m: DVec3,
    pub heading_rad: f32,
    pub pitch_rad: f32,
}

impl FreeCamera {
    /// Default viewpoint over Sierra Range.
    pub fn default_start() -> Self {
        Self {
            pos_m: DVec3::new(12400.0, 2050.0, 11200.0),
            heading_rad: 302f32.to_radians(),
            pitch_rad: -5.5f32.to_radians(),
        }
    }

    /// Moves and turns the camera using WASD/Arrows/Space/C.
    pub fn update(&mut self, keys: &sdl2::keyboard::KeyboardState<'_>, dt_s: f64, ground_y: f64) {
        let forward_in = f64::from(keys.is_scancode_pressed(Scancode::W))
            - f64::from(keys.is_scancode_pressed(Scancode::S));
        let strafe_in = f64::from(keys.is_scancode_pressed(Scancode::D))
            - f64::from(keys.is_scancode_pressed(Scancode::A));
        let climb_in = f64::from(keys.is_scancode_pressed(Scancode::Space))
            - f64::from(keys.is_scancode_pressed(Scancode::C));
        let yaw_in = f64::from(keys.is_scancode_pressed(Scancode::Right))
            - f64::from(keys.is_scancode_pressed(Scancode::Left));
        let pitch_in = f64::from(keys.is_scancode_pressed(Scancode::Up))
            - f64::from(keys.is_scancode_pressed(Scancode::Down));

        let turn_rate = 1.2_f32;
        self.heading_rad = (self.heading_rad + yaw_in as f32 * turn_rate * dt_s as f32)
            .rem_euclid(std::f32::consts::TAU);
        self.pitch_rad = (self.pitch_rad + pitch_in as f32 * turn_rate * dt_s as f32)
            .clamp(-82f32.to_radians(), 82f32.to_radians());

        let speed_mps = if keys.is_scancode_pressed(Scancode::LShift)
            || keys.is_scancode_pressed(Scancode::RShift)
        {
            650.0
        } else {
            220.0
        };
        let basis = CameraBasis::from_heading_pitch(self.heading_rad, self.pitch_rad);
        let fwd = DVec3::new(
            f64::from(basis.forward[0]),
            f64::from(basis.forward[1]),
            f64::from(basis.forward[2]),
        );
        let right = DVec3::new(
            f64::from(basis.right[0]),
            f64::from(basis.right[1]),
            f64::from(basis.right[2]),
        );
        self.pos_m +=
            (fwd * forward_in + right * strafe_in + DVec3::Y * climb_in) * (speed_mps * dt_s);
        let min_y = ground_y + 15.0;
        if self.pos_m.y < min_y {
            self.pos_m.y = min_y;
        }
    }

    /// Builds a terrain scene from this free-fly camera.
    pub fn scene(&self, width: u32, height: u32) -> Scene {
        let aspect = width as f32 / height.max(1) as f32;
        Scene {
            view: SkyView {
                camera: CameraBasis::from_heading_pitch(self.heading_rad, self.pitch_rad),
                vertical_fov_rad: 55f32.to_radians(),
                aspect,
                camera_altitude_m: self.pos_m.y as f32,
                sun_dir: direction(118f32.to_radians(), 28f32.to_radians()),
            },
            camera_pos_m: self.pos_m,
            palette: SkyPalette::SIERRA_MORNING,
            show_terrain: true,
            test_mesh: None,
            aircraft: Vec::new(),
            cockpit: None,
            hud: None,
            ui_overlay: None,
            time_s: 0.0,
        }
    }
}
