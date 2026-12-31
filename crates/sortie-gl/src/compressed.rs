//! Block-compressed colour textures: S3TC (BC3) on desktop GL and ETC2 on
//! GLES. Both store a 4x4 texel block in 16 bytes (1 byte per texel, a
//! quarter of RGBA8) and are decoded by the texture unit, so a compressed
//! texture saves memory and bandwidth at no shader cost.
//!
//! Pictures without alpha may also use BC1, which takes half of that.
//!
//! No format is guaranteed by the GL 3.1 / GLES 3.0 common subset:
//! S3TC needs an extension, and ETC2 is core only in GLES 3.0 (desktop GL
//! gains it with 4.3 or `GL_ARB_ES3_compatibility`). Callers ask
//! [`Capabilities::srgba_block_format`] and keep an RGBA8 fallback.

use glow::HasContext;

use crate::caps::{Api, Capabilities};
use crate::context::Gl;
use crate::error::{GlError, to_gl_i32};
use crate::texture::{Filter, Texture2d, TextureFormat, Wrap};

/// `GL_COMPRESSED_SRGB_ALPHA_S3TC_DXT5_EXT`.
const SRGB_ALPHA_S3TC_DXT5: u32 = 0x8C4F;
/// `GL_COMPRESSED_SRGB_S3TC_DXT1_EXT`.
const SRGB_S3TC_DXT1: u32 = 0x8C4C;
/// `GL_COMPRESSED_SRGB8_ALPHA8_ETC2_EAC`.
const SRGB8_ALPHA8_ETC2_EAC: u32 = 0x9279;

/// An sRGB colour format in blocks of 4x4 texels, most with linear alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressedFormat {
    /// BC3 (DXT5): BC1 colour plus an 8-level interpolated alpha block.
    Bc3Srgb,
    /// ETC2 colour plus an EAC alpha block.
    Etc2Srgba8,
    /// BC1 (DXT1) colour, no alpha.
    Bc1Srgb,
}

impl CompressedFormat {
    /// Bytes per 4x4 block.
    pub const fn block_bytes(self) -> usize {
        match self {
            Self::Bc3Srgb | Self::Etc2Srgba8 => 16,
            Self::Bc1Srgb => 8,
        }
    }

    /// Bytes of one `width` x `height` mip level (partial blocks are padded).
    pub fn level_bytes(self, width: u32, height: u32) -> usize {
        width.div_ceil(4) as usize * height.div_ceil(4) as usize * self.block_bytes()
    }

    pub(crate) fn gl_internal_format(self) -> u32 {
        match self {
            Self::Bc3Srgb => SRGB_ALPHA_S3TC_DXT5,
            Self::Etc2Srgba8 => SRGB8_ALPHA8_ETC2_EAC,
            Self::Bc1Srgb => SRGB_S3TC_DXT1,
        }
    }
}

impl Capabilities {
    /// Whether this context samples [`CompressedFormat::Bc1Srgb`].
    pub fn has_bc1_srgb(&self) -> bool {
        let has = |e: &str| self.extensions.contains(e);
        has("GL_EXT_texture_compression_s3tc")
            && (has("GL_EXT_texture_compression_s3tc_srgb")
                || (self.api == Api::Desktop && has("GL_EXT_texture_sRGB")))
    }

    /// The compressed sRGB+alpha format this context samples natively, if
    /// any: ETC2 on GLES (core), S3TC on desktop GL.
    pub fn srgba_block_format(&self) -> Option<CompressedFormat> {
        let has = |e: &str| self.extensions.contains(e);
        match self.api {
            Api::Es => Some(CompressedFormat::Etc2Srgba8),
            Api::Desktop
                if has("GL_EXT_texture_compression_s3tc")
                    && (has("GL_EXT_texture_sRGB")
                        || has("GL_EXT_texture_compression_s3tc_srgb")) =>
            {
                Some(CompressedFormat::Bc3Srgb)
            }
            Api::Desktop
                if (self.major, self.minor) >= (4, 3) || has("GL_ARB_ES3_compatibility") =>
            {
                Some(CompressedFormat::Etc2Srgba8)
            }
            Api::Desktop => None,
        }
    }
}

/// Description of a compressed texture with a full, pre-built mip chain.
#[derive(Debug, Clone, Copy)]
pub struct CompressedTextureDesc<'a> {
    /// Width of level 0 in texels.
    pub width: u32,
    /// Height of level 0 in texels.
    pub height: u32,
    /// Block format of every level.
    pub format: CompressedFormat,
    /// Level 0 first, each level half the previous (rounded down, at least
    /// 1), down to 1x1. Each holds exactly
    /// [`CompressedFormat::level_bytes`] bytes.
    pub levels: &'a [Vec<u8>],
    /// Wrap mode.
    pub wrap: Wrap,
    /// Requested anisotropic filtering ratio (1 = off).
    pub anisotropy: f32,
}

/// Number of levels in a full mip chain of `width` x `height`.
pub(crate) fn full_chain_len(width: u32, height: u32) -> usize {
    (32 - width.max(height).leading_zeros()) as usize
}

impl Gl {
    /// Creates a trilinear-filtered texture from pre-compressed levels. The
    /// format must come from [`Capabilities::srgba_block_format`], or be BC1 where
    /// [`Capabilities::has_bc1_srgb`] says so.
    pub fn create_compressed_texture_2d(
        &self,
        desc: &CompressedTextureDesc<'_>,
    ) -> Result<Texture2d, GlError> {
        self.check_size(desc.width, desc.height)?;
        let chain = full_chain_len(desc.width, desc.height);
        if desc.levels.len() != chain {
            return Err(GlError::SizeMismatch {
                what: "compressed mip level count",
                expected: chain,
                actual: desc.levels.len(),
            });
        }
        let (mut w, mut h) = (desc.width, desc.height);
        let mut total = 0;
        for level in desc.levels {
            let expected = desc.format.level_bytes(w, h);
            if level.len() != expected {
                return Err(GlError::SizeMismatch {
                    what: "compressed level data",
                    expected,
                    actual: level.len(),
                });
            }
            total += expected;
            w = (w / 2).max(1);
            h = (h / 2).max(1);
        }
        let gl = self.raw();
        // SAFETY: (current) creating a texture name has no preconditions.
        let raw = unsafe { gl.create_texture() }.map_err(|message| GlError::Create {
            kind: "texture",
            message,
        })?;
        let texture = Texture2d {
            gl: self.clone(),
            raw,
            width: desc.width,
            height: desc.height,
            format: TextureFormat::Srgba8,
            mipmapped: true,
            compressed_bytes: Some(total),
        };
        self.bind_texture_raw(0, glow::TEXTURE_2D, raw)?;
        let internal = desc.format.gl_internal_format() as i32;
        let (mut w, mut h) = (desc.width, desc.height);
        for (i, level) in desc.levels.iter().enumerate() {
            let level_gl = to_gl_i32("mip level", i)?;
            let w_gl = to_gl_i32("texture width", w as usize)?;
            let h_gl = to_gl_i32("texture height", h as usize)?;
            let size = to_gl_i32("compressed level size", level.len())?;
            // SAFETY: (current) (owned) `raw` is live and bound to unit 0.
            // (sized) `level` holds exactly the block bytes of a w x h level
            // in this format (checked above) and GL reads `size` bytes; no
            // pixel-unpack buffer is ever bound.
            unsafe {
                gl.compressed_tex_image_2d(
                    glow::TEXTURE_2D,
                    level_gl,
                    internal,
                    w_gl,
                    h_gl,
                    0,
                    size,
                    level,
                );
            }
            w = (w / 2).max(1);
            h = (h / 2).max(1);
        }
        // SAFETY: (current) `raw` is bound to unit 0 on TEXTURE_2D.
        unsafe {
            self.set_sampling(
                glow::TEXTURE_2D,
                Filter::Trilinear,
                desc.wrap,
                desc.anisotropy,
            )
        };
        self.add_gpu_bytes(total);
        Ok(texture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chain_length_and_level_sizes() {
        assert_eq!(full_chain_len(1, 1), 1);
        assert_eq!(full_chain_len(4096, 4096), 13);
        assert_eq!(full_chain_len(2048, 1024), 12);
        let bc3 = CompressedFormat::Bc3Srgb;
        assert_eq!(bc3.level_bytes(4096, 4096), 4096 * 4096);
        // Partial blocks still take a whole block.
        assert_eq!(bc3.level_bytes(2, 1), 16);
        assert_eq!(CompressedFormat::Bc1Srgb.level_bytes(2, 1), 8);
        assert_eq!(bc3.level_bytes(6, 5), 4 * 16);
    }
}
