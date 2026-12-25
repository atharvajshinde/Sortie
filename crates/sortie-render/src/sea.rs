//! The open sea: its waves, how far the shore is, and which shaders a map
//! needs. The drawing itself is in `data/shaders/sea.frag`.

use sortie_gl::{Filter, Gl, GlError, Texture2d, TextureDesc, TextureFormat, Wrap};
use sortie_terrain::bake::RgbaRaster;
use sortie_terrain::sea::{shore_distance, waves};
use sortie_terrain::{LandUseMap, SkyPreset, Terrain};

use crate::atmosphere::QualityTier;
use crate::shaders;

/// Texture unit of the waves in the terrain and sky passes.
pub(crate) const WAVES_UNIT: u32 = 9;
/// Texels per side of the wave patch (0.35 MB with its mip chain).
const WAVES_SIZE: u32 = 256;

/// Differences between maps that are compiled into the terrain shaders, so
/// that a map without a sea pays nothing for it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GroundLook {
    /// The map has a sea; `cheap` leaves out its smallest waves.
    sea: Option<CheapSea>,
    /// Lasting snow begins between these heights, metres, if not where it
    /// does in the Sierra.
    snow_m: Option<[f32; 2]>,
    /// Northern ground: heath and grey rock instead of desert.
    nordic: bool,
    /// Fewer texture reads for the ground (Potato).
    plain_ground: bool,
}

/// Whether the sea is drawn with fewer waves (Potato).
type CheapSea = bool;

impl GroundLook {
    /// The look of `terrain` on `tier`.
    pub fn of(terrain: &Terrain, tier: QualityTier) -> Self {
        Self {
            sea: terrain
                .desc
                .sea_level_m
                .map(|_| tier == QualityTier::Potato),
            snow_m: match terrain.desc.sky {
                SkyPreset::Nordic => Some([450.0, 700.0]),
                SkyPreset::Temperate | SkyPreset::HighDesert => None,
            },
            nordic: terrain.desc.sky == SkyPreset::Nordic,
            plain_ground: tier == QualityTier::Potato,
        }
    }

    pub(crate) fn has_sea(self) -> bool {
        self.sea.is_some()
    }

    /// Definitions that go in front of the terrain and sky shaders.
    pub(crate) fn defines(self) -> String {
        let mut text = String::new();
        if let Some(cheap) = self.sea {
            text += "#define SEA 1\n";
            if cheap {
                text += "#define SEA_CHEAP 1\n";
            }
        }
        if self.nordic {
            text += "#define NORDIC 1\n";
        }
        if self.plain_ground {
            text += "#define PLAIN_GROUND 1\n";
        }
        if let Some([from, full]) = self.snow_m {
            text += &format!("#define SNOW_FROM_M {from:.1}\n#define SNOW_FULL_M {full:.1}\n");
        }
        text
    }

    pub(crate) fn terrain_shader(self) -> &'static str {
        if self.has_sea() {
            shaders::TERRAIN_SEA_FRAG
        } else {
            shaders::TERRAIN_FRAG
        }
    }
}

/// The waves on the GPU.
#[derive(Debug)]
pub struct Sea {
    waves: Texture2d,
}

impl Sea {
    pub(crate) fn new(gl: &Gl, anisotropy: f32) -> Result<Self, GlError> {
        let r = waves(WAVES_SIZE);
        let waves = gl.create_texture_2d(&TextureDesc {
            width: r.width,
            height: r.height,
            format: TextureFormat::Rgba8,
            filter: Filter::Trilinear,
            wrap: Wrap::Repeat,
            anisotropy,
            data: Some(r.bytes()),
        })?;
        Ok(Self { waves })
    }

    pub(crate) fn bind(&self) -> Result<(), GlError> {
        self.waves.bind(WAVES_UNIT)
    }
}

/// Puts the distance from the shore into the spare alpha of the surface map
/// of a square map `extent_m` wide.
pub(crate) fn note_shore(surface: &mut RgbaRaster, land_use: &LandUseMap, extent_m: f64) {
    let shore = shore_distance(land_use, extent_m, surface.width);
    for (texel, byte) in surface.texels.iter_mut().zip(shore) {
        texel[3] = byte;
    }
}
