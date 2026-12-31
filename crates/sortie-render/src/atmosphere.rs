//! Shared atmosphere lighting, quality-tier knobs and sky environment cube.

use sortie_gl::{Program, Uniform};

use crate::air::SKY_TABLE_UNIT;
use crate::near_lamps::{NearLampUniforms, NearLamps};
use crate::sky::{SkyPalette, SkyView};
use crate::sky_model::RAYLEIGH_PER_M;

/// Rendering quality tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QualityTier {
    /// Reference low-end tier (old Intel iGPU, Raspberry Pi 4/5, llvmpipe).
    /// Budget: <= 150 draw calls, <= 150 k triangles, <= 128 MB textures.
    Potato,
    /// Mid-range integrated GPU (2015-2018 Intel UHD, AMD Vega 3).
    #[default]
    Medium,
    /// Modern iGPU / Steam Deck / discrete GPU.
    High,
}

impl QualityTier {
    /// The tier to start with on the GPU a context reports: Potato for CPU
    /// rasterisers, High for discrete cards known to have power to spare,
    /// Medium for everything else, but Potato on a phone.
    pub fn for_gpu(renderer: &str, software_renderer: bool) -> Self {
        if software_renderer || cfg!(target_os = "android") {
            return Self::Potato;
        }
        let r = renderer.to_ascii_lowercase();
        let fast = [
            "geforce rtx",
            "geforce gtx 16",
            "geforce gtx 10",
            "radeon rx ",
        ]
        .iter()
        .any(|name| r.contains(name));
        if fast { Self::High } else { Self::Medium }
    }

    /// Stable CLI name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Potato => "potato",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    /// Parses a tier name.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "potato" => Some(Self::Potato),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            _ => None,
        }
    }

    /// Maximum terrain macro-texture dimension in texels.
    pub fn max_terrain_macro_size(self) -> u32 {
        match self {
            Self::Potato => 2048,
            Self::Medium | Self::High => 4096,
        }
    }

    /// Maximum terrain surface-normal/AO texture dimension in texels.
    pub fn max_terrain_surface_size(self) -> u32 {
        match self {
            Self::Potato => 1024,
            Self::Medium | Self::High => 2049,
        }
    }

    /// Requested anisotropic filtering ratio for terrain textures.
    pub fn terrain_anisotropy(self) -> f32 {
        match self {
            Self::Potato => 1.0,
            Self::Medium => 4.0,
            Self::High => 8.0,
        }
    }
}

/// Uniform locations for `data/shaders/atmosphere.frag`, shared across
/// sky, terrain and lit-mesh passes so every shader sees identical air
/// and sunlight.
#[derive(Debug)]
pub struct AtmosphereUniforms {
    u_sun_dir: Uniform,
    u_sun_color: Uniform,
    u_sun_flat: Uniform,
    u_sky_ambient: Uniform,
    u_ground_ambient: Uniform,
    u_horizon: Uniform,
    u_rayleigh_per_m: Uniform,
    u_haze_per_m: Uniform,
    u_inv_scale_height: Uniform,
    u_horizon_y: Uniform,
    u_haze_density_per_m: Uniform,
    u_haze_scale_height_m: Uniform,
    u_camera_y_m: Uniform,
    u_sky_table: Uniform,
    u_murk: Uniform,
    u_murk_top: Uniform,
    u_beam_at: Uniform,
    u_beam_dir: Uniform,
    u_beam_right: Uniform,
    u_beam_shape: Uniform,
    u_beam_color: Uniform,
    u_eclipse: Uniform,
    u_shadow: Uniform,
    u_land: Uniform,
    near: NearLampUniforms,
}

impl AtmosphereUniforms {
    /// Looks up all `atmosphere.frag` uniforms on `program`.
    pub fn new(program: &Program) -> Self {
        Self {
            u_sun_dir: program.uniform("u_sun_dir"),
            u_sun_color: program.uniform("u_sun_color"),
            u_sun_flat: program.uniform("u_sun_flat"),
            u_sky_ambient: program.uniform("u_sky_ambient"),
            u_ground_ambient: program.uniform("u_ground_ambient"),
            u_horizon: program.uniform("u_horizon"),
            u_rayleigh_per_m: program.uniform("u_rayleigh_per_m"),
            u_haze_per_m: program.uniform("u_haze_per_m"),
            u_inv_scale_height: program.uniform("u_inv_scale_height"),
            u_horizon_y: program.uniform("u_horizon_y"),
            u_haze_density_per_m: program.uniform("u_haze_density_per_m"),
            u_haze_scale_height_m: program.uniform("u_haze_scale_height_m"),
            u_camera_y_m: program.uniform("u_camera_y_m"),
            u_sky_table: program.uniform("u_sky_table"),
            u_murk: program.uniform("u_murk"),
            u_murk_top: program.uniform("u_murk_top"),
            u_beam_at: program.uniform("u_beam_at"),
            u_beam_dir: program.uniform("u_beam_dir"),
            u_beam_right: program.uniform("u_beam_right"),
            u_beam_shape: program.uniform("u_beam_shape"),
            u_beam_color: program.uniform("u_beam_color"),
            u_eclipse: program.uniform("u_eclipse"),
            u_shadow: program.uniform("u_shadow"),
            u_land: program.uniform("u_land"),
            near: NearLampUniforms::new(program),
        }
    }

    /// Uploads the atmosphere parameters for one frame. `palette` must have
    /// been resolved by [`crate::air::AirState`], which also accounts for
    /// the ground's colour. `program` must be bound or will be bound before
    /// drawing; GL uniform setters on `Program` bind it automatically.
    pub fn apply(
        &self,
        program: &Program,
        view: &SkyView,
        palette: &SkyPalette,
        _ground_linear: [f32; 3],
    ) {
        let l = &palette.light;
        program.set_vec3(&self.u_sun_dir, view.sun_dir);
        program.set_vec3(&self.u_sun_color, l.sun);
        program.set_vec2(&self.u_sun_flat, l.sun_flat);
        program.set_vec3(&self.u_sky_ambient, l.sky_ambient);
        program.set_vec3(&self.u_ground_ambient, l.ground_ambient);
        program.set_vec3(&self.u_rayleigh_per_m, l.rayleigh_per_m);
        program.set_f32(&self.u_haze_per_m, l.haze_per_m);
        program.set_vec2(&self.u_inv_scale_height, l.inv_scale_height);
        program.set_f32(&self.u_horizon_y, l.horizon_y);
        program.set_f32(&self.u_camera_y_m, view.camera_altitude_m);
        program.set_i32(&self.u_sky_table, SKY_TABLE_UNIT as i32);
        // aircraft_potato.vert hazes per vertex with one density and colour.
        let [r, g, b, murk_per_m] = l.murk;
        let murky = murk_per_m > 0.0 && view.camera_altitude_m < l.murk_top_m;
        let horizon = if murky { [r, g, b] } else { l.horizon };
        program.set_vec3(&self.u_horizon, horizon);
        let murk = if murky { murk_per_m } else { 0.0 };
        program.set_f32(
            &self.u_haze_density_per_m,
            palette.haze_density_per_m + RAYLEIGH_PER_M[1] + murk,
        );
        program.set_vec4(&self.u_murk, l.murk);
        program.set_vec2(&self.u_murk_top, [l.murk_top_m, l.under_murk]);
        program.set_f32(&self.u_haze_scale_height_m, palette.haze_scale_height_m);
        program.set_vec4(&self.u_eclipse, l.eclipse);
        program.set_vec4(&self.u_shadow, l.shadow);
        program.set_f32(&self.u_land, 0.0);
        program.set_vec4(&self.u_beam_shape, l.lamp.shape);
        if l.lamp.shape[0] > 0.0 {
            program.set_vec3(&self.u_beam_at, l.lamp.at_rel_m);
            program.set_vec3(&self.u_beam_dir, l.lamp.dir);
            program.set_vec3(&self.u_beam_right, l.lamp.right);
            program.set_vec3(&self.u_beam_color, l.lamp.color);
        }
        self.near.set(program, &l.near);
    }

    /// The same for land and what stands on it. In an eclipse it is lit by the
    /// open day, and the shader darkens each place by where the shadow lies.
    pub fn apply_to_land(
        &self,
        program: &Program,
        view: &SkyView,
        palette: &SkyPalette,
        ground_linear: [f32; 3],
    ) {
        self.apply(program, view, palette, ground_linear);
        if palette.light.eclipse[2] > 0.0 {
            let [sun, sky, ground] = palette.light.open_day;
            program.set_vec3(&self.u_sun_color, sun);
            program.set_vec3(&self.u_sky_ambient, sky);
            program.set_vec3(&self.u_ground_ambient, ground);
            program.set_f32(&self.u_land, 1.0);
        }
    }

    /// Lights what follows with `near`, and with the player's landing light
    /// unless `beam` is false. The program must be bound.
    pub fn light_object(
        &self,
        program: &Program,
        palette: &SkyPalette,
        near: &NearLamps,
        beam: bool,
    ) {
        self.near.set(program, near);
        let shape = palette.light.lamp.shape;
        if shape[0] > 0.0 {
            program.set_vec4(&self.u_beam_shape, if beam { shape } else { [0.0; 4] });
        }
    }

    /// Lights what follows as where only `share` of the sunlight gets past
    /// the clouds. The program must be bound.
    pub fn shade(&self, program: &Program, palette: &SkyPalette, share: f32) {
        let l = palette.light.under_cloud(share);
        program.set_vec3(&self.u_sun_color, l.sun);
        program.set_vec3(&self.u_sky_ambient, l.sky_ambient);
        program.set_vec3(&self.u_ground_ambient, l.ground_ambient);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starting_tier_follows_the_gpu() {
        let t = QualityTier::for_gpu;
        assert_eq!(t("llvmpipe (LLVM 20)", true), QualityTier::Potato);
        assert_eq!(
            t("NVIDIA GeForce RTX 4050 Laptop GPU/PCIe/SSE2", false),
            QualityTier::High
        );
        for slow in ["Mesa Intel(R) HD Graphics 520", "V3D 7.1", "GeForce GT 710"] {
            assert_eq!(t(slow, false), QualityTier::Medium, "{slow}");
        }
    }

    #[test]
    fn quality_tier_names_round_trip() {
        for tier in [QualityTier::Potato, QualityTier::Medium, QualityTier::High] {
            assert_eq!(QualityTier::from_name(tier.name()), Some(tier));
        }
        assert_eq!(QualityTier::from_name("ultra"), None);
    }
}
