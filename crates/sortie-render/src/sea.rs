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
    /// The edges of the snow are drawn finer than the photograph has them.
    fine_snow: bool,
    /// Northern ground: heath and grey rock instead of desert.
    nordic: bool,
    /// Fewer texture reads for the ground (Potato and Medium).
    light_ground: bool,
    /// Smaller materials without bumps (Potato).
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
                // As low as the satellite saw it lie in shade.
                SkyPreset::HighMountain => Some([3_300.0, 3_650.0]),
                SkyPreset::Temperate | SkyPreset::HighDesert => None,
            },
            fine_snow: terrain.desc.sky == SkyPreset::HighMountain,
            nordic: terrain.desc.sky == SkyPreset::Nordic,
            light_ground: tier != QualityTier::High,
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
        if self.fine_snow {
            text += "#define FINE_SNOW 1\n";
        }
        if self.light_ground {
            text += "#define LIGHT_GROUND 1\n";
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
/// the sea, and water without the code for land; the smooth steps of `off_m`
/// in `terrain.frag` end before it.
const SHORE_REACH_M: f32 = 250.0;

/// What lies within a square of a map or within `SHORE_REACH_M` of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reach {
    /// Land only.
    Land,
    /// Water only.
    Water,
    /// A shore, or nothing is known.
    Shore,
}

/// Where the shore is, from the surface map that [`note_shore`] wrote.
/// Halved again and again, so that a question about ground of any size needs
/// only a few squares.
#[derive(Debug)]
pub(crate) struct ShoreMap {
    origin_m: DVec2,
    extent_m: f64,
    /// Side in squares, and for each whether there may be water and land.
    levels: Vec<(usize, Vec<[bool; 2]>)>,
}

impl ShoreMap {
    pub(crate) fn new(surface: &RgbaRaster, origin_m: DVec2, extent_m: f64) -> Self {
        // `off_shore_m` in terrain.frag, turned round.
        let away = 80.0 + (SHORE_REACH_M - 80.0) / 8.0;
        let n = surface.width as usize;
        let side = (n / 8).next_power_of_two();
        let mut squares = vec![[false; 2]; side * side];
        for (k, texel) in surface.texels.iter().enumerate() {
            let level = f32::from(texel[3]) - 128.0;
            let (i, j) = (k % n * side / n, k / n * side / n);
            let [water, land] = &mut squares[j * side + i];
            *water |= level > -away;
            *land |= level < away;
        }
        let mut levels = vec![(side, squares)];
        while let Some((side, squares)) = levels.last().filter(|l| l.0 > 1) {
            let half = side / 2;
            let next = (0..half * half)
                .map(|k| {
                    let (i, j) = (k % half * 2, k / half * 2);
                    [(0, 0), (1, 0), (0, 1), (1, 1)]
                        .iter()
                        .map(|(a, b)| squares[(j + b) * side + i + a])
                        .fold([false; 2], |s, q| [s[0] | q[0], s[1] | q[1]])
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

    /// What a square of ground needs. Off this map it says `Shore`.
    pub(crate) fn around(&self, corner_m: DVec2, side_m: f64) -> Reach {
        let at = (corner_m - self.origin_m) / self.extent_m;
        let share = side_m / self.extent_m;
        if at.min_element() < 0.0 || at.max_element() + share > 1.0 + 1.0e-9 {
            return Reach::Shore;
        }
        let Some((side, squares)) = self
            .levels
            .iter()
            .find(|(side, _)| share * *side as f64 <= 2.0)
        else {
            return Reach::Shore;
        };
        let cells = |a: f64| {
            let last = ((a + share) * *side as f64).ceil() as usize;
            (a * *side as f64) as usize..last.min(*side)
        };
        let mut all = [false; 2];
        for j in cells(at.y) {
            for i in cells(at.x) {
                let [water, land] = squares[j * side + i];
                all = [all[0] | water, all[1] | land];
            }
        }
        match all {
            [false, true] => Reach::Land,
            [true, false] => Reach::Water,
            _ => Reach::Shore,
        }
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
    fn only_ground_near_a_shore_is_shore() {
        // Land in the west, water in the east of a map of 6.4 km, and between
        // them one column of texels where the shore is.
        let n = 64;
        let texels = (0..n * n)
            .map(|k| match k % n {
                0..=31 => [0, 0, 0, 0],
                32 => [0, 0, 0, 128],
                _ => [0, 0, 0, 255],
            })
            .collect();
        let map = RgbaRaster {
            width: n as u32,
            height: n as u32,
            texels,
        };
        let shore = ShoreMap::new(&map, DVec2::splat(-3200.0), 6400.0);
        let at = |x, z, side| shore.around(DVec2::new(x, z), side);
        assert_eq!(at(-3200.0, 0.0, 3200.0), Reach::Land);
        assert_eq!(at(50.0, 0.0, 10.0), Reach::Shore);
        assert_eq!(at(1600.0, -1600.0, 1600.0), Reach::Water);
        assert_eq!(at(-3200.0, -3200.0, 6400.0), Reach::Shore);
        // Beyond the map nothing is known.
        assert_eq!(at(3000.0, 0.0, 400.0), Reach::Shore);
    }
}
