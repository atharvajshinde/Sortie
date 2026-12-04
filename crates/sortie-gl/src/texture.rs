//! 2D textures.

use glow::HasContext;

use crate::context::Gl;
use crate::error::{GlError, to_gl_i32};

/// Pixel format of a texture. Only formats valid in both GL 3.1 and GLES 3.0
/// (with identical enums) are offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureFormat {
    /// One 8-bit unsigned-normalised channel, sampled as `.r`.
    R8,
    /// Four 8-bit unsigned-normalised channels.
    Rgba8,
}

impl TextureFormat {
    /// Bytes per texel.
    pub fn bytes_per_texel(self) -> usize {
        match self {
            Self::R8 => 1,
            Self::Rgba8 => 4,
        }
    }

    fn gl_formats(self) -> (i32, u32) {
        match self {
            Self::R8 => (glow::R8 as i32, glow::RED),
            Self::Rgba8 => (glow::RGBA8 as i32, glow::RGBA),
        }
    }
}

/// Minification/magnification filter (no mipmaps).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    /// Nearest texel; crisp pixel art and bitmap fonts.
    Nearest,
    /// Bilinear.
    Linear,
}

/// Wrap mode on both axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrap {
    /// Clamp to the edge texel.
    Clamp,
    /// Tile.
    Repeat,
}

/// Description of a texture to create.
#[derive(Debug, Clone, Copy)]
pub struct TextureDesc<'a> {
    /// Width in texels.
    pub width: u32,
    /// Height in texels.
    pub height: u32,
    /// Pixel format.
    pub format: TextureFormat,
    /// Sampling filter.
    pub filter: Filter,
    /// Wrap mode.
    pub wrap: Wrap,
    /// Tightly packed rows, bottom row first (GL convention), or `None` to
    /// allocate uninitialised storage (render targets).
    pub data: Option<&'a [u8]>,
}

/// A 2D texture.
#[derive(Debug)]
pub struct Texture2d {
    gl: Gl,
    raw: glow::Texture,
    width: u32,
    height: u32,
    format: TextureFormat,
}

impl Gl {
    /// Creates and fills a 2D texture.
    pub fn create_texture_2d(&self, desc: &TextureDesc<'_>) -> Result<Texture2d, GlError> {
        let max = self.caps().max_texture_size;
        if desc.width == 0 || desc.height == 0 || desc.width > max || desc.height > max {
            return Err(GlError::OutOfRange {
                what: "texture dimension",
                value: u64::from(desc.width.max(desc.height)),
            });
        }
        let expected = desc.width as usize * desc.height as usize * desc.format.bytes_per_texel();
        if let Some(data) = desc.data
            && data.len() != expected
        {
            return Err(GlError::SizeMismatch {
                what: "texture data",
                expected,
                actual: data.len(),
            });
        }
        let w = to_gl_i32("texture width", desc.width as usize)?;
        let h = to_gl_i32("texture height", desc.height as usize)?;
        let (internal, format) = desc.format.gl_formats();
        let filter = match desc.filter {
            Filter::Nearest => glow::NEAREST,
            Filter::Linear => glow::LINEAR,
        } as i32;
        let wrap = match desc.wrap {
            Wrap::Clamp => glow::CLAMP_TO_EDGE,
            Wrap::Repeat => glow::REPEAT,
        } as i32;
        let gl = self.raw();
        // SAFETY: (current) creating a texture name has no preconditions.
        let raw = unsafe { gl.create_texture() }.map_err(|message| GlError::Create {
            kind: "texture",
            message,
        })?;
        // Wrap immediately so the name is deleted on every error path below.
        let texture = Texture2d {
            gl: self.clone(),
            raw,
            width: desc.width,
            height: desc.height,
            format: desc.format,
        };
        self.bind_texture_raw(0, Some(raw))?;
        // SAFETY: (current) (owned) `raw` is live and bound to unit 0 above.
        // (sized) `desc.data`, when present, holds exactly width*height*bpp
        // bytes (checked above) and UNPACK_ALIGNMENT is 1 so GL reads tightly
        // packed rows, i.e. exactly that many bytes; `None` makes GL allocate
        // storage without reading host memory. No pixel-unpack buffer is ever
        // bound.
        unsafe {
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                internal,
                w,
                h,
                0,
                format,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(desc.data),
            );
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, filter);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, filter);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, wrap);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, wrap);
            // No mip chain is uploaded, so restrict sampling to level 0 to keep
            // the texture complete on every driver.
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAX_LEVEL, 0);
        }
        self.add_gpu_bytes(texture.size_bytes());
        Ok(texture)
    }
}

impl Texture2d {
    /// Width in texels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height in texels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// GPU memory used by level 0, in bytes.
    pub fn size_bytes(&self) -> usize {
        self.width as usize * self.height as usize * self.format.bytes_per_texel()
    }

    /// Binds the texture to texture unit `unit` (0-based, below
    /// [`crate::MAX_TEXTURE_UNITS`]).
    pub fn bind(&self, unit: u32) -> Result<(), GlError> {
        self.gl.bind_texture_raw(unit, Some(self.raw))
    }

    pub(crate) fn raw(&self) -> glow::Texture {
        self.raw
    }
}

impl Drop for Texture2d {
    fn drop(&mut self) {
        self.gl.sub_gpu_bytes(self.size_bytes());
        for slot in &self.gl.inner.cache.textures {
            crate::state::forget(slot, self.raw);
        }
        // SAFETY: (current) (owned) the texture is live and dropped exactly once.
        unsafe { self.gl.raw().delete_texture(self.raw) };
    }
}
