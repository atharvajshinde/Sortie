//! What the ground is made of close up (D-852): eight photographed, tiling
//! materials and the slopes of the invented relief, for `ground.frag`.

use sortie_gl::{Filter, Gl, GlError, Texture2d, TextureArray, TextureDesc, TextureFormat, Wrap};
use sortie_terrain::Terrain;
use sortie_terrain::bake::RgbaRaster;
use sortie_terrain::relief::{TABLE_SIZE, Table};

use crate::atmosphere::QualityTier;

/// Texture units of the terrain pass.
pub(crate) const MATERIAL_UNIT: u32 = 2;
pub(crate) const NORMAL_UNIT: u32 = 10;
pub(crate) const RELIEF_UNIT: u32 = 11;
pub(crate) const WAYS_UNIT: u32 = 12;

/// The layers of `data/terrain/materials.png`, from the top. `ground.frag`
/// and `scripts/fetch_materials.py` list them in the same order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Material {
    Rock,
    Scree,
    Desert,
    Grass,
    Forest,
    Sand,
    Snow,
    Heath,
}

impl Material {
    /// Every material, in layer order.
    pub const ALL: [Self; 8] = [
        Self::Rock,
        Self::Scree,
        Self::Desert,
        Self::Grass,
        Self::Forest,
        Self::Sand,
        Self::Snow,
        Self::Heath,
    ];
}

/// File with the materials, beside the maps.
const FILE: &str = "materials.png";
/// Height change over one tile side that fills a byte of the slope layers;
/// `MATERIAL_SLOPE_SCALE` in `ground.frag`.
const SLOPE_SCALE: f32 = 56.0;

/// Ground textures shared by all maps.
#[derive(Debug)]
pub(crate) struct GroundTextures {
    colours: TextureArray,
    slopes: TextureArray,
    relief: Texture2d,
    ways: Texture2d,
    /// Corner of the ways in the world, one over their side; zero for none.
    pub(crate) ways_rect: [f32; 3],
}

impl GroundTextures {
    pub(crate) fn new(gl: &Gl, terrain: &Terrain, tier: QualityTier) -> Result<Self, GlError> {
        let failed = |message: String| GlError::Create {
            kind: "ground materials",
            message,
        };
        let path = terrain.dir.parent().map(|d| d.join(FILE));
        let mut all = match path.filter(|p| p.is_file()) {
            Some(p) => sortie_terrain::bake::load_raster(&p).map_err(|e| failed(e.to_string()))?,
            None => {
                tracing::warn!("no {FILE} beside the map: the ground stays plain close up");
                plain()
            }
        };
        let layers = Material::ALL.len() as u32;
        if all.height != all.width * layers {
            return Err(failed(format!(
                "{FILE} is {}x{}, not {layers} square layers",
                all.width, all.height
            )));
        }
        if tier == QualityTier::Potato {
            all = all.downsample(false);
        }
        let size = all.width;
        let anisotropy = tier.terrain_anisotropy();
        let colours = gl.create_texture_array(size, layers, anisotropy, all.bytes())?;
        let slopes = if tier == QualityTier::Potato {
            // Potato lights the ground without them; one texel satisfies the
            // sampler.
            gl.create_texture_array(1, 1, 1.0, &[128, 128, 0, 255])?
        } else {
            gl.create_texture_array(size, layers, anisotropy, &slopes_of(&all))?
        };
        let relief = gl.create_texture_2d(&TextureDesc {
            width: TABLE_SIZE as u32,
            height: TABLE_SIZE as u32,
            format: TextureFormat::Rgba8,
            filter: Filter::Trilinear,
            wrap: Wrap::Repeat,
            anisotropy,
            data: Some(&Table::shared().slope_texels()),
        })?;
        let hf = &terrain.heightfield;
        let ways_rect = match terrain.ways {
            Some(_) => {
                let o = hf.origin_m();
                [o.x as f32, o.y as f32, (1.0 / hf.extent_m()) as f32]
            }
            None => [0.0; 3],
        };
        let (side, texels) = terrain
            .ways
            .as_ref()
            .map_or((1, &[255u8, 255, 0, 0][..]), |w| {
                (w.raster.width, w.raster.bytes())
            });
        let ways = gl.create_texture_2d(&TextureDesc {
            width: side,
            height: side,
            format: TextureFormat::Rgba8,
            filter: Filter::Linear,
            wrap: Wrap::Clamp,
            anisotropy: 1.0,
            data: Some(texels),
        })?;
        Ok(Self {
            ways,
            ways_rect,
            colours,
            slopes,
            relief,
        })
    }

    pub(crate) fn bind(&self) -> Result<(), GlError> {
        self.colours.bind(MATERIAL_UNIT)?;
        self.slopes.bind(NORMAL_UNIT)?;
        self.relief.bind(RELIEF_UNIT)?;
        self.ways.bind(WAYS_UNIT)
    }

    pub(crate) fn size_bytes(&self) -> usize {
        self.colours.size_bytes()
            + self.slopes.size_bytes()
            + self.relief.size_bytes()
            + self.ways.size_bytes()
    }
}

/// Materials without any detail.
fn plain() -> RgbaRaster {
    let layers = Material::ALL.len() as u32;
    RgbaRaster {
        width: 4,
        height: 4 * layers,
        texels: vec![[128; 4]; 16 * layers as usize],
    }
}

/// Slopes of the heights in the alpha of every layer: r along u, g along v.
fn slopes_of(all: &RgbaRaster) -> Vec<u8> {
    let n = all.width as usize;
    let k = n as f32 * 0.5 / 255.0 / SLOPE_SCALE;
    let mut out = Vec::with_capacity(all.texels.len() * 4);
    for layer in all.texels.chunks_exact(n * n) {
        let h = |i: usize, j: usize| f32::from(layer[(j % n) * n + i % n][3]);
        for j in 0..n {
            for i in 0..n {
                let du = (h(i + 1, j) - h(i + n - 1, j)) * k;
                let dv = (h(i, j + 1) - h(i, j + n - 1)) * k;
                let byte = |s: f32| (127.5 + 127.5 * s).round().clamp(0.0, 255.0) as u8;
                out.extend_from_slice(&[byte(du), byte(dv), h(i, j) as u8, 255]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slopes_follow_the_heights_and_wrap() {
        let mut r = plain();
        // A ramp along u in the first layer.
        for j in 0..4 {
            for i in 0..4 {
                r.texels[j * 4 + i][3] = (i * 40) as u8;
            }
        }
        let s = slopes_of(&r);
        assert_eq!(s.len(), r.texels.len() * 4);
        assert!(s[4] > 128, "uphill inside");
        assert!(s[0] < 128, "down again across the edge");
        assert_eq!(s[5], 128);
        assert_eq!(&s[16 * 4..16 * 4 + 2], &[128, 128]);
    }

    #[test]
    fn shipped_file_has_every_layer() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../data/terrain/materials.png"
        );
        let r = sortie_terrain::bake::load_raster(std::path::Path::new(path)).expect("reads");
        assert_eq!(r.height, r.width * Material::ALL.len() as u32);
        // Each averages to a neutral tint.
        for layer in r.texels.chunks_exact((r.width * r.width) as usize) {
            let mean = layer.iter().map(|t| f64::from(t[1])).sum::<f64>() / layer.len() as f64;
            assert!((100.0..150.0).contains(&mean), "{mean}");
        }
    }
}
