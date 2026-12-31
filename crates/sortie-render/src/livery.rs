//! Other paints for a loaded jet: one colour picture each, in place of the
//! model's own. Mesh, other pictures and draw calls stay the same.

use sortie_assets::DecodedImage;
use sortie_gl::{
    CompressedFormat, CompressedTextureDesc, Filter, Gl, GlError, Texture2d, TextureDesc,
    TextureFormat, Wrap,
};

use crate::atmosphere::QualityTier;
use crate::texcomp::compress_srgba_mips;

/// Most added paints on Potato where the GPU has no block compression: 21 MB.
pub(crate) const MAX_PLAIN_ON_POTATO: usize = 4;

/// How `tier` stores added paints. High keeps every texel exact; the others
/// need the quarter of the memory that blocks take.
pub(crate) fn block_format(gl: &Gl, tier: QualityTier) -> Option<CompressedFormat> {
    match tier {
        QualityTier::High => None,
        QualityTier::Potato | QualityTier::Medium => gl.caps().srgba_block_format(),
    }
}

/// A picture ready to go to the GPU. Making one is slow and needs no GL, so
/// it can be done on another thread.
#[derive(Debug, Clone)]
pub struct LiveryPicture {
    width: u32,
    height: u32,
    texels: Texels,
}

#[derive(Debug, Clone)]
enum Texels {
    Plain(Vec<u8>),
    Blocks(CompressedFormat, Vec<Vec<u8>>),
}

impl LiveryPicture {
    /// `format` is what `Renderer::livery_format` gave.
    pub fn new(image: DecodedImage, format: Option<CompressedFormat>) -> Self {
        let (width, height) = (image.width, image.height);
        let texels = match format {
            Some(f) => Texels::Blocks(f, compress_srgba_mips(&image.rgba, width, height, f)),
            None => Texels::Plain(image.rgba),
        };
        Self {
            width,
            height,
            texels,
        }
    }

    fn upload(&self, gl: &Gl, anisotropy: f32) -> Result<Texture2d, GlError> {
        let (width, height) = (self.width, self.height);
        match &self.texels {
            Texels::Plain(rgba) => gl.create_texture_2d(&TextureDesc {
                width,
                height,
                format: TextureFormat::Srgba8,
                filter: Filter::Trilinear,
                wrap: Wrap::Repeat,
                anisotropy,
                data: Some(rgba),
            }),
            Texels::Blocks(format, levels) => {
                gl.create_compressed_texture_2d(&CompressedTextureDesc {
                    width,
                    height,
                    format: *format,
                    levels,
                    wrap: Wrap::Repeat,
                    anisotropy,
                })
            }
        }
    }
}

/// One more paint of a jet on the GPU.
#[derive(Debug)]
pub(crate) struct LiveryGpu {
    pub(crate) id: String,
    pub(crate) picture: Texture2d,
    /// Multiplies the roughness of the paint.
    pub(crate) roughness: f32,
}

impl LiveryGpu {
    pub(crate) fn upload(
        gl: &Gl,
        id: &str,
        picture: &LiveryPicture,
        roughness: f32,
        tier: QualityTier,
    ) -> Result<Self, GlError> {
        Ok(Self {
            id: id.to_owned(),
            picture: picture.upload(gl, tier.terrain_anisotropy())?,
            roughness,
        })
    }
}

/// The numbers of the loaded paints, as `AircraftInstance::livery` wants them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LiveryNumbers(pub(crate) Vec<(String, Vec<String>)>);

impl LiveryNumbers {
    /// The number for jet `jet` in livery `id`: 0, the model's own paint, if
    /// that one is not loaded.
    pub fn of(&self, jet: &str, id: &str) -> u8 {
        let ids = self.0.iter().find(|(j, _)| j == jet).map(|(_, ids)| ids);
        let at = ids.and_then(|ids| ids.iter().position(|i| i == id));
        at.and_then(|i| u8::try_from(i + 1).ok()).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_livery_that_is_not_loaded_is_the_standard_paint() {
        let ids = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect();
        let n = LiveryNumbers(vec![
            ("f16c".to_owned(), ids(&["black", "display"])),
            ("f15c".to_owned(), ids(&["aggressor"])),
        ]);
        assert_eq!(n.of("f16c", "black"), 1);
        assert_eq!(n.of("f16c", "display"), 2);
        assert_eq!(n.of("f15c", "aggressor"), 1);
        assert_eq!(n.of("f15c", "black"), 0);
        assert_eq!(n.of("f16c", "standard"), 0);
        assert_eq!(n.of("mig", "black"), 0);
    }

    #[test]
    fn blocks_take_a_quarter_of_the_memory() {
        let image = DecodedImage {
            name: "t".to_owned(),
            width: 64,
            height: 64,
            rgba: vec![90; 64 * 64 * 4],
        };
        let p = LiveryPicture::new(image, Some(CompressedFormat::Bc3Srgb));
        let Texels::Blocks(_, levels) = &p.texels else {
            panic!("not compressed");
        };
        assert_eq!(levels[0].len(), 64 * 64);
        assert_eq!(levels.len(), 7);
    }
}
