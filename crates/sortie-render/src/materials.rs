//! Close-up ground materials: eight photographed, tiling
//! textures and the slopes of the procedural relief, for `ground.frag`.

use sortie_gl::{Filter, Gl, GlError, Texture2d, TextureArray, TextureDesc, TextureFormat, Wrap};
use sortie_terrain::Terrain;
use sortie_terrain::bake::RgbaRaster;
use sortie_terrain::relief::{TABLE_SIZE, Table};

use crate::atmosphere::QualityTier;

/// Texture units of the terrain pass.
pub(crate) const MATERIAL_UNIT: u32 = 2;
pub(crate) const NOISE_UNIT: u32 = 10;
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
/// Side of the ground that one tile covers, metres; `TILE_M` in `ground.frag`.
/// The same for all: a size of its own for each would keep the shader from
/// running 16 pixels wide on Intel chips.
const TILE_M: f32 = 6.0;
/// Height of the black to white range of each material, metres (judged by
/// eye), in the order of [`Material`].
const RANGE_M: [f32; 8] = [0.63, 0.34, 0.080, 0.10, 0.17, 0.060, 0.050, 0.24];
/// Slope that fills a byte; `MATERIAL_SLOPE_MAX` in `ground.frag`.
const SLOPE_MAX: f32 = 6.0;

/// Ground textures shared by all maps.
#[derive(Debug)]
pub(crate) struct GroundTextures {
    materials: TextureArray,
    noise: Texture2d,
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
        // More than the maps get would cost milliseconds: this is read up to
        // four times a pixel.
        let anisotropy = tier.terrain_anisotropy().min(2.0);
        let materials = gl.create_texture_array(size, layers, anisotropy, &packed(&all))?;
        let noise = gl.create_texture_2d(&TextureDesc {
            width: NOISE_SIDE as u32,
            height: NOISE_SIDE as u32,
            format: TextureFormat::Rg8,
            filter: Filter::Trilinear,
            wrap: Wrap::Repeat,
            anisotropy: 1.0,
            data: Some(&noise_texels()),
        })?;
        let relief = gl.create_texture_2d(&TextureDesc {
            width: TABLE_SIZE as u32,
            height: TABLE_SIZE as u32,
            format: TextureFormat::Rgba8,
            filter: Filter::Trilinear,
            wrap: Wrap::Repeat,
            // Soft shapes, tens of metres wide.
            anisotropy: 1.0,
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
            materials,
            noise,
            relief,
        })
    }

    pub(crate) fn bind(&self) -> Result<(), GlError> {
        self.materials.bind(MATERIAL_UNIT)?;
        self.noise.bind(NOISE_UNIT)?;
        self.relief.bind(RELIEF_UNIT)?;
        self.ways.bind(WAYS_UNIT)
    }

    /// Patches of light and dark that repeat.
    pub(crate) fn noise(&self) -> &Texture2d {
        &self.noise
    }

    pub(crate) fn size_bytes(&self) -> usize {
        self.materials.size_bytes()
            + self.noise.size_bytes()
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

/// What `ground.frag` reads: brightness, height, and the slope of the heights
/// along u and v, as signed square roots so that gentle ones stay fine.
fn packed(all: &RgbaRaster) -> Vec<u8> {
    let n = all.width as usize;
    let mut out = Vec::with_capacity(all.texels.len() * 4);
    for (layer, range_m) in all.texels.chunks_exact(n * n).zip(RANGE_M) {
        let k = n as f32 * 0.5 / 255.0 * range_m / TILE_M / SLOPE_MAX;
        let h = |i: usize, j: usize| f32::from(layer[(j % n) * n + i % n][3]);
        for j in 0..n {
            for i in 0..n {
                let [r, g, b, height] = layer[j * n + i];
                let light = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
                let du = (h(i + 1, j) - h(i + n - 1, j)) * k;
                let dv = (h(i, j + 1) - h(i, j + n - 1)) * k;
                let byte = |s: f32| {
                    let root = s.abs().min(1.0).sqrt().copysign(s);
                    (127.5 + 127.5 * root).round() as u8
                };
                out.extend_from_slice(&[light.round() as u8, height, byte(du), byte(dv)]);
            }
        }
    }
    out
}

/// Side of the noise in texels; it repeats every 1,024 m.
const NOISE_SIDE: usize = 256;

/// Smooth patches, 0 to 1 around one half: 14 across the side in red, 80 in
/// green.
fn noise_texels() -> Vec<u8> {
    let noise = |x: f32, y: f32, across: u32, seed: u32| {
        let at = |i: u32, j: u32| {
            let mut h = (i % across) ^ (j % across) << 12 ^ seed << 24;
            h = (h ^ h >> 15).wrapping_mul(0x2c1b_3c6d);
            h = (h ^ h >> 12).wrapping_mul(0x297a_2d39);
            ((h ^ h >> 15) & 0xffff) as f32 / 65535.0
        };
        let (gx, gy) = (x * across as f32, y * across as f32);
        let (i, j) = (gx as u32, gy as u32);
        let ease = |t: f32| t * t * (3.0 - 2.0 * t);
        let (u, v) = (ease(gx.fract()), ease(gy.fract()));
        let top = at(i, j) + (at(i + 1, j) - at(i, j)) * u;
        let low = at(i, j + 1) + (at(i + 1, j + 1) - at(i, j + 1)) * u;
        top + (low - top) * v
    };
    (0..NOISE_SIDE * NOISE_SIDE)
        .flat_map(|k| {
            let x = (k % NOISE_SIDE) as f32 / NOISE_SIDE as f32;
            let y = (k / NOISE_SIDE) as f32 / NOISE_SIDE as f32;
            let broad = 0.75 * noise(x, y, 14, 1) + 0.25 * noise(x, y, 37, 2);
            [broad, noise(x, y, 80, 3)].map(|v| (v * 255.0).round() as u8)
        })
        .collect()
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
        let s = packed(&r);
        assert_eq!(s.len(), r.texels.len() * 4);
        assert!(s[6] > 128, "uphill inside");
        assert!(s[2] < 128, "down again across the edge");
        assert_eq!((s[4], s[5], s[7]), (128, 40, 128));
        assert_eq!(&s[16 * 4 + 2..16 * 4 + 4], &[128, 128]);
    }

    #[test]
    fn noise_is_even_and_fills_its_range() {
        let t = noise_texels();
        for c in 0..2 {
            let of = || t.iter().skip(c).step_by(2);
            let mean = of().map(|v| f64::from(*v)).sum::<f64>() / (NOISE_SIDE * NOISE_SIDE) as f64;
            assert!((110.0..145.0).contains(&mean), "{mean}");
            assert!(of().any(|v| *v < 60) && of().any(|v| *v > 195));
        }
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
