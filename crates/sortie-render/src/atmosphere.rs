//! Shared atmosphere lighting, quality-tier knobs and sky environment cube.

use sortie_gl::{Program, Uniform};

use crate::color::Srgb8;
use crate::sky::{SkyPalette, SkyView};

/// Strength of the hemisphere ambient relative to the palette's sky
/// colours. Chosen so the sun-to-shade contrast of a lit matte surface is
/// about 3:1, typical of a clear day with some haze.
const SKY_AMBIENT_SCALE: f32 = 1.3;
/// Fraction of the ground colour bounced back up into shadowed undersides.
const GROUND_BOUNCE: f32 = 0.55;

/// Rendering quality tier (PLAN.md §5.2).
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
    /// Medium for everything else.
    pub fn for_gpu(renderer: &str, software_renderer: bool) -> Self {
        if software_renderer {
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

    /// Detail-layer modulation strength on terrain.
    pub fn terrain_detail_strength(self) -> f32 {
        match self {
            Self::Potato => 0.18,
            Self::Medium => 0.24,
            Self::High => 0.28,
        }
    }
}

/// Hemisphere ambient derived from a sky palette: the average sky colour
/// from above, warm ground bounce from below.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HemisphereLight {
    /// Linear RGB ambient from the upper hemisphere.
    pub sky: [f32; 3],
    /// Linear RGB light bounced from sun-lit ground.
    pub ground: [f32; 3],
}

impl HemisphereLight {
    /// Computes hemisphere ambient from a palette and optional ground albedo override.
    pub fn from_palette(palette: &SkyPalette, ground_linear: [f32; 3]) -> Self {
        let avg = |a: Srgb8, b: Srgb8| {
            let (a, b) = (a.to_linear(), b.to_linear());
            std::array::from_fn(|i| 0.5 * (a[i] + b[i]) * SKY_AMBIENT_SCALE)
        };
        let sun = palette.sun.to_linear();
        Self {
            sky: avg(palette.zenith, palette.horizon),
            ground: std::array::from_fn(|i| ground_linear[i] * sun[i] * GROUND_BOUNCE),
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
    u_zenith: Uniform,
    u_horizon: Uniform,
    u_sky_ambient: Uniform,
    u_ground_ambient: Uniform,
    u_haze_density_per_m: Uniform,
    u_haze_scale_height_m: Uniform,
    u_camera_y_m: Uniform,
    u_horizon_blend: Uniform,
}

impl AtmosphereUniforms {
    /// Looks up all `atmosphere.frag` uniforms on `program`.
    pub fn new(program: &Program) -> Self {
        Self {
            u_sun_dir: program.uniform("u_sun_dir"),
            u_sun_color: program.uniform("u_sun_color"),
            u_zenith: program.uniform("u_zenith"),
            u_horizon: program.uniform("u_horizon"),
            u_sky_ambient: program.uniform("u_sky_ambient"),
            u_ground_ambient: program.uniform("u_ground_ambient"),
            u_haze_density_per_m: program.uniform("u_haze_density_per_m"),
            u_haze_scale_height_m: program.uniform("u_haze_scale_height_m"),
            u_camera_y_m: program.uniform("u_camera_y_m"),
            u_horizon_blend: program.uniform("u_horizon_blend"),
        }
    }

    /// Uploads the atmosphere parameters for one frame. `program` must be bound
    /// or will be bound before drawing; GL uniform setters on `Program` bind it
    /// automatically.
    pub fn apply(
        &self,
        program: &Program,
        view: &SkyView,
        palette: &SkyPalette,
        ground_linear: [f32; 3],
    ) {
        let light = HemisphereLight::from_palette(palette, ground_linear);
        program.set_vec3(&self.u_sun_dir, view.sun_dir);
        program.set_vec3(&self.u_sun_color, palette.sun.to_linear());
        program.set_vec3(&self.u_zenith, palette.zenith.to_linear());
        program.set_vec3(&self.u_horizon, palette.horizon.to_linear());
        program.set_vec3(&self.u_sky_ambient, light.sky);
        program.set_vec3(&self.u_ground_ambient, light.ground);
        program.set_f32(&self.u_haze_density_per_m, palette.haze_density_per_m);
        program.set_f32(&self.u_haze_scale_height_m, palette.haze_scale_height_m);
        program.set_f32(&self.u_camera_y_m, view.camera_altitude_m);
        program.set_f32(&self.u_horizon_blend, palette.horizon_blend);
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
    fn hemisphere_ambient_is_cool_above_and_warm_below() {
        let p = SkyPalette::TEMPERATE_MORNING;
        let l = HemisphereLight::from_palette(&p, p.ground.to_linear());
        assert!(l.sky[2] > l.sky[0], "sky ambient should be bluish");
        assert!(
            l.ground[1] > l.ground[2],
            "ground bounce should be warm/green"
        );
        assert!(l.ground.iter().sum::<f32>() < l.sky.iter().sum::<f32>());
    }

    #[test]
    fn quality_tier_names_round_trip() {
        for tier in [QualityTier::Potato, QualityTier::Medium, QualityTier::High] {
            assert_eq!(QualityTier::from_name(tier.name()), Some(tier));
        }
        assert_eq!(QualityTier::from_name("ultra"), None);
    }
}
