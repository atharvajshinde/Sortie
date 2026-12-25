//! The open sea: its waves, how far the shore is, and which shaders a map
//! needs. The drawing itself is in `data/shaders/sea.frag`.

use glam::DVec2;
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

/// Ground with no shore nearer than this looks the same without the code for
/// the sea; the smooth steps of `off_m` in `terrain.frag` end before it.
const DRY_FROM_M: f32 = 250.0;

/// Which squares of a map have no shore near, from the surface map that
/// [`note_shore`] wrote. Halved again and again, so that a question about
/// ground of any size needs only a few of them.
#[derive(Debug)]
pub(crate) struct DryGround {
    origin_m: DVec2,
    extent_m: f64,
    /// Side in squares, and for each whether water comes near.
    levels: Vec<(usize, Vec<bool>)>,
}

impl DryGround {
    pub(crate) fn new(surface: &RgbaRaster, origin_m: DVec2, extent_m: f64) -> Self {
        // `off_shore_m` in terrain.frag, turned round.
        let far = 128.0 - 80.0 - (DRY_FROM_M - 80.0) / 8.0;
        let n = surface.width as usize;
        let side = (n / 8).next_power_of_two();
        let mut wet = vec![false; side * side];
        for (k, texel) in surface.texels.iter().enumerate() {
            if f32::from(texel[3]) > far {
                let (i, j) = (k % n * side / n, k / n * side / n);
                wet[j * side + i] = true;
            }
        }
        let mut levels = vec![(side, wet)];
        while let Some((side, wet)) = levels.last().filter(|l| l.0 > 1) {
            let half = side / 2;
            let next = (0..half * half)
                .map(|k| {
                    let (i, j) = (k % half * 2, k / half * 2);
                    [(0, 0), (1, 0), (0, 1), (1, 1)]
                        .iter()
                        .any(|(a, b)| wet[(j + b) * side + i + a])
                })
                .collect();
            levels.push((half, next));
        }
        Self {
            origin_m,
            extent_m,
            levels,
        }
    }

    /// Whether a square of ground lies on this map and away from any shore.
    pub(crate) fn is_dry(&self, corner_m: DVec2, side_m: f64) -> bool {
        let at = (corner_m - self.origin_m) / self.extent_m;
        let share = side_m / self.extent_m;
        if at.min_element() < 0.0 || at.max_element() + share > 1.0 + 1.0e-9 {
            return false;
        }
        let Some((side, wet)) = self
            .levels
            .iter()
            .find(|(side, _)| share * *side as f64 <= 2.0)
        else {
            return false;
        };
        let cells = |a: f64| {
            let last = ((a + share) * *side as f64).ceil() as usize;
            (a * *side as f64) as usize..last.min(*side)
        };
        cells(at.y).all(|j| cells(at.x).all(|i| !wet[j * side + i]))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ground_is_dry_away_from_the_shore_only() {
        // One wet texel in a map of 6.4 km.
        let n = 64;
        let mut texels = vec![[0, 0, 0, 0]; n * n];
        texels[10 * n + 20] = [0, 0, 0, 200];
        let map = RgbaRaster {
            width: n as u32,
            height: n as u32,
            texels,
        };
        let dry = DryGround::new(&map, DVec2::splat(-3200.0), 6400.0);
        let at = |x, z, side| dry.is_dry(DVec2::new(x, z), side);
        let wet = DVec2::new(-3200.0 + 2050.0, -3200.0 + 1050.0);
        assert!(!at(wet.x, wet.y, 10.0));
        assert!(!at(-3200.0, -3200.0, 6400.0));
        assert!(!at(-3200.0, -3200.0, 3200.0));
        assert!(at(0.0, 0.0, 3200.0));
        assert!(at(wet.x + 1000.0, wet.y, 100.0));
        // Beyond the map nothing is known.
        assert!(!at(3000.0, 0.0, 400.0));
    }
}
