//! 2D and cube-map textures.

use glow::HasContext;

use crate::context::Gl;
use crate::error::{GlError, to_gl_i32};

/// Pixel format of a texture. Only formats valid in both GL 3.1 and GLES 3.0
/// (with identical enums) are offered. All can be filtered in both; all but
/// [`Self::Rgba16f`] can be rendered to, and so have mipmaps generated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureFormat {
    /// One 8-bit unsigned-normalised channel, sampled as `.r`.
    R8,
    /// Two 8-bit unsigned-normalised channels, sampled as `.rg`.
    Rg8,
    /// Four 8-bit unsigned-normalised channels.
    Rgba8,
    /// sRGB-encoded colour with linear alpha: sampling returns linear light,
    /// and filtering and mipmapping happen in linear light.
    Srgba8,
    /// Four half-precision floats, for tables computed on the CPU. GLES 3.0
    /// filters it but cannot render to it or generate its mipmaps.
    Rgba16f,
}

impl TextureFormat {
    /// Bytes per texel.
    pub fn bytes_per_texel(self) -> usize {
        match self {
            Self::R8 => 1,
            Self::Rg8 => 2,
            Self::Rgba8 | Self::Srgba8 => 4,
            Self::Rgba16f => 8,
        }
    }

    pub(crate) fn gl_formats(self) -> (i32, u32) {
        match self {
            Self::R8 => (glow::R8 as i32, glow::RED),
            Self::Rg8 => (glow::RG8 as i32, glow::RG),
            Self::Rgba8 => (glow::RGBA8 as i32, glow::RGBA),
            Self::Srgba8 => (glow::SRGB8_ALPHA8 as i32, glow::RGBA),
            Self::Rgba16f => (glow::RGBA16F as i32, glow::RGBA),
        }
    }

    pub(crate) fn gl_type(self) -> u32 {
        match self {
            Self::R8 | Self::Rg8 | Self::Rgba8 | Self::Srgba8 => glow::UNSIGNED_BYTE,
            Self::Rgba16f => glow::HALF_FLOAT,
        }
    }
}

/// Sampling filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    /// Nearest texel, no mipmaps; crisp pixel art and bitmap fonts.
    Nearest,
    /// Bilinear, no mipmaps.
    Linear,
    /// Trilinear: a full mip chain is generated on upload. Optionally
    /// anisotropic (see [`TextureDesc::anisotropy`]).
    Trilinear,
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
    /// Requested anisotropic filtering ratio for [`Filter::Trilinear`]
    /// (1 = off). Clamped to what the driver offers; ignored without the
    /// extension.
    pub anisotropy: f32,
    /// Tightly packed rows; the first row is `t = 0`. `None` allocates
    /// uninitialised storage (render targets).
    pub data: Option<&'a [u8]>,
}

/// GPU bytes of a `width` x `height` level 0 plus, when `mipmapped`, its
/// full chain (each level a quarter of the previous one, rounded up).
fn storage_bytes(width: u32, height: u32, format: TextureFormat, mipmapped: bool) -> usize {
    let (mut w, mut h) = (width as usize, height as usize);
    let mut total = w * h;
    while mipmapped && (w > 1 || h > 1) {
        w = (w / 2).max(1);
        h = (h / 2).max(1);
        total += w * h;
    }
    total * format.bytes_per_texel()
}

/// A 2D texture.
#[derive(Debug)]
pub struct Texture2d {
    pub(crate) gl: Gl,
    pub(crate) raw: glow::Texture,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) format: TextureFormat,
    pub(crate) mipmapped: bool,
    /// Exact GPU bytes of a block-compressed texture (see `compressed.rs`).
    pub(crate) compressed_bytes: Option<usize>,
}

impl Gl {
    pub(crate) fn check_size(&self, width: u32, height: u32) -> Result<(), GlError> {
        let max = self.caps().max_texture_size;
        if width == 0 || height == 0 || width > max || height > max {
            return Err(GlError::OutOfRange {
                what: "texture dimension",
                value: u64::from(width.max(height)),
            });
        }
        Ok(())
    }

    /// Sets filter, wrap and mip parameters on the texture bound to
    /// `target` on the active unit.
    ///
    /// # Safety
    /// (current) and a live texture is bound to `target` on the active unit.
    pub(crate) unsafe fn set_sampling(
        &self,
        target: u32,
        filter: Filter,
        wrap: Wrap,
        anisotropy: f32,
    ) {
        let gl = self.raw();
        let (min, mag) = match filter {
            Filter::Nearest => (glow::NEAREST, glow::NEAREST),
            Filter::Linear => (glow::LINEAR, glow::LINEAR),
            Filter::Trilinear => (glow::LINEAR_MIPMAP_LINEAR, glow::LINEAR),
        };
        let wrap = match wrap {
            Wrap::Clamp => glow::CLAMP_TO_EDGE,
            Wrap::Repeat => glow::REPEAT,
        } as i32;
        // SAFETY: forwarded from the caller; all enums are valid for 2D and
        // cube-map targets in GL 3.1 and GLES 3.0.
        unsafe {
            gl.tex_parameter_i32(target, glow::TEXTURE_MIN_FILTER, min as i32);
            gl.tex_parameter_i32(target, glow::TEXTURE_MAG_FILTER, mag as i32);
            gl.tex_parameter_i32(target, glow::TEXTURE_WRAP_S, wrap);
            gl.tex_parameter_i32(target, glow::TEXTURE_WRAP_T, wrap);
            if target == glow::TEXTURE_CUBE_MAP {
                gl.tex_parameter_i32(target, glow::TEXTURE_WRAP_R, wrap);
            }
            if filter == Filter::Trilinear {
                let max = self.caps().max_anisotropy;
                if max > 1.0 && anisotropy > 1.0 {
                    gl.tex_parameter_f32(
                        target,
                        glow::TEXTURE_MAX_ANISOTROPY_EXT,
                        anisotropy.min(max),
                    );
                }
            } else {
                // No mip chain: restrict sampling to level 0 so the texture
                // is complete on every driver.
                gl.tex_parameter_i32(target, glow::TEXTURE_MAX_LEVEL, 0);
            }
        }
    }

    /// Creates and fills a 2D texture; [`Filter::Trilinear`] also builds the
    /// mip chain from level 0.
    pub fn create_texture_2d(&self, desc: &TextureDesc<'_>) -> Result<Texture2d, GlError> {
        self.check_size(desc.width, desc.height)?;
        if desc.format == TextureFormat::Rgba16f && desc.filter == Filter::Trilinear {
            return Err(GlError::Create {
                kind: "texture",
                message: "RGBA16F textures cannot have mipmaps".to_owned(),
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
        let gl = self.raw();
        // SAFETY: (current) creating a texture name has no preconditions.
        let raw = unsafe { gl.create_texture() }.map_err(|message| GlError::Create {
            kind: "texture",
            message,
        })?;
        let mipmapped = desc.filter == Filter::Trilinear;
        // Wrap immediately so the name is deleted on every error path below.
        let texture = Texture2d {
            gl: self.clone(),
            raw,
            width: desc.width,
            height: desc.height,
            format: desc.format,
            mipmapped,
            compressed_bytes: None,
        };
        self.bind_texture_raw(0, glow::TEXTURE_2D, raw)?;
        // SAFETY: (current) (owned) `raw` is live and bound to unit 0 above.
        // (sized) `desc.data`, when present, holds exactly width*height*bpp
        // bytes (checked above) and UNPACK_ALIGNMENT is 1 so GL reads tightly
        // packed rows, i.e. exactly that many bytes; `None` makes GL allocate
        // storage without reading host memory. No pixel-unpack buffer is ever
        // bound. Mipmap generation reads only GPU storage.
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
                desc.format.gl_type(),
                glow::PixelUnpackData::Slice(desc.data),
            );
            self.set_sampling(glow::TEXTURE_2D, desc.filter, desc.wrap, desc.anisotropy);
            if mipmapped {
                gl.generate_mipmap(glow::TEXTURE_2D);
            }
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

    /// GPU memory used, including the mip chain, in bytes.
    pub fn size_bytes(&self) -> usize {
        if let Some(bytes) = self.compressed_bytes {
            return bytes;
        }
        storage_bytes(self.width, self.height, self.format, self.mipmapped)
    }

    /// Replaces a rectangular subregion of level 0 without reallocating GPU
    /// storage (used for live cockpit avionics panels).
    pub fn update_sub_image(
        &self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        data: &[u8],
    ) -> Result<(), GlError> {
        if self.compressed_bytes.is_some() {
            return Err(GlError::OutOfRange {
                what: "sub-image update of a compressed texture",
                value: 0,
            });
        }
        let right = x.checked_add(width).filter(|&r| r <= self.width);
        let bottom = y.checked_add(height).filter(|&b| b <= self.height);
        if right.is_none() || bottom.is_none() {
            return Err(GlError::OutOfRange {
                what: "texture sub-image bounds",
                value: u64::from(x.saturating_add(width).max(y.saturating_add(height))),
            });
        }
        let expected = width as usize * height as usize * self.format.bytes_per_texel();
        if data.len() != expected {
            return Err(GlError::SizeMismatch {
                what: "texture sub-image data",
                expected,
                actual: data.len(),
            });
        }
        let x_gl = to_gl_i32("sub-image x", x as usize)?;
        let y_gl = to_gl_i32("sub-image y", y as usize)?;
        let w_gl = to_gl_i32("sub-image width", width as usize)?;
        let h_gl = to_gl_i32("sub-image height", height as usize)?;
        let (_, format) = self.format.gl_formats();
        self.bind(0)?;
        let gl = self.gl.raw();
        // SAFETY: (current) (owned) `self.raw` is live and bound to unit 0;
        // bounds and exact byte length are validated above; UNPACK_ALIGNMENT=1
        // guarantees tightly packed rows with no unpack buffer bound.
        unsafe {
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                x_gl,
                y_gl,
                w_gl,
                h_gl,
                format,
                self.format.gl_type(),
                glow::PixelUnpackData::Slice(Some(data)),
            );
            if self.mipmapped {
                gl.generate_mipmap(glow::TEXTURE_2D);
            }
        }
        Ok(())
    }

    /// Binds the texture to texture unit `unit` (0-based, below
    /// [`crate::MAX_TEXTURE_UNITS`]).
    pub fn bind(&self, unit: u32) -> Result<(), GlError> {
        self.gl.bind_texture_raw(unit, glow::TEXTURE_2D, self.raw)
    }

    pub(crate) fn raw(&self) -> glow::Texture {
        self.raw
    }
}

impl Drop for Texture2d {
    fn drop(&mut self) {
        self.gl.sub_gpu_bytes(self.size_bytes());
        self.gl.forget_texture(self.raw);
        // SAFETY: (current) (owned) the texture is live and dropped exactly once.
        unsafe { self.gl.raw().delete_texture(self.raw) };
    }
}

/// A cube-map face, in GL order (+X, −X, +Y, −Y, +Z, −Z).
pub const CUBE_FACES: usize = 6;

/// A square cube-map texture that is rendered into, face by face, through
/// its own framebuffer. Used for the baked sky environment.
#[derive(Debug)]
pub struct CubeTarget {
    gl: Gl,
    texture: glow::Texture,
    fbo: glow::Framebuffer,
    size: u32,
    format: TextureFormat,
}

impl Gl {
    /// Creates a `size`² cube map of `format` (RGBA8 or sRGB, both
    /// colour-renderable in GL 3.1 and GLES 3.0) with a framebuffer for
    /// rendering into its faces. Sampling is trilinear once
    /// [`CubeTarget::finish`] has built the mips.
    pub fn create_cube_target(
        &self,
        size: u32,
        format: TextureFormat,
    ) -> Result<CubeTarget, GlError> {
        self.check_size(size, size)?;
        if matches!(
            format,
            TextureFormat::R8 | TextureFormat::Rg8 | TextureFormat::Rgba16f
        ) {
            return Err(GlError::Create {
                kind: "cube target",
                message: format!("{format:?} cube targets are not supported"),
            });
        }
        let s = to_gl_i32("cube size", size as usize)?;
        let (internal, pixel_format) = format.gl_formats();
        let gl = self.raw();
        // SAFETY: (current) creating names has no preconditions; on failure
        // the texture is deleted before returning.
        let (texture, fbo) = unsafe {
            let texture = gl.create_texture().map_err(|message| GlError::Create {
                kind: "cube texture",
                message,
            })?;
            match gl.create_framebuffer() {
                Ok(fbo) => (texture, fbo),
                Err(message) => {
                    gl.delete_texture(texture);
                    return Err(GlError::Create {
                        kind: "framebuffer",
                        message,
                    });
                }
            }
        };
        let target = CubeTarget {
            gl: self.clone(),
            texture,
            fbo,
            size,
            format,
        };
        self.bind_texture_raw(0, glow::TEXTURE_CUBE_MAP, texture)?;
        // SAFETY: (current) (owned) the cube texture is live and bound to
        // unit 0; storage is allocated without reading host memory.
        unsafe {
            for face in 0..CUBE_FACES as u32 {
                gl.tex_image_2d(
                    glow::TEXTURE_CUBE_MAP_POSITIVE_X + face,
                    0,
                    internal,
                    s,
                    s,
                    0,
                    pixel_format,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(None),
                );
            }
            self.set_sampling(glow::TEXTURE_CUBE_MAP, Filter::Trilinear, Wrap::Clamp, 1.0);
            gl.generate_mipmap(glow::TEXTURE_CUBE_MAP);
        }
        self.add_gpu_bytes(target.size_bytes());
        Ok(target)
    }
}

impl CubeTarget {
    /// Face size in texels.
    pub fn size(&self) -> u32 {
        self.size
    }

    /// GPU bytes including mips.
    pub fn size_bytes(&self) -> usize {
        storage_bytes(self.size, self.size, self.format, true) * CUBE_FACES
    }

    /// Directs rendering into `face` (0..6, GL order). The caller sets the
    /// viewport to the face size and rebinds its own target afterwards.
    pub fn bind_face(&self, face: usize) -> Result<(), GlError> {
        if face >= CUBE_FACES {
            return Err(GlError::OutOfRange {
                what: "cube face",
                value: face as u64,
            });
        }
        // The texture must not be sampled while it is an attachment; it is
        // not bound for sampling here, and `finish` rebinds it.
        self.gl.forget_texture(self.texture);
        self.gl.bind_framebuffer_raw(Some(self.fbo));
        let gl = self.gl.raw();
        // SAFETY: (current) (owned) FBO and texture are live; the face enum
        // and level 0 are valid, and the format is colour-renderable.
        let status = unsafe {
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_CUBE_MAP_POSITIVE_X + face as u32,
                Some(self.texture),
                0,
            );
            gl.check_framebuffer_status(glow::FRAMEBUFFER)
        };
        if status != glow::FRAMEBUFFER_COMPLETE {
            return Err(GlError::Create {
                kind: "cube target",
                message: format!("face {face} incomplete (status 0x{status:04X})"),
            });
        }
        Ok(())
    }

    /// Rebuilds the mip chain after the faces were rendered and returns
    /// rendering to the window framebuffer.
    pub fn finish(&self) -> Result<(), GlError> {
        self.gl.bind_framebuffer_raw(None);
        self.gl
            .bind_texture_raw(0, glow::TEXTURE_CUBE_MAP, self.texture)?;
        // SAFETY: (current) (owned) the cube texture is live, complete at
        // level 0, no longer attached to a bound framebuffer, and bound.
        unsafe { self.gl.raw().generate_mipmap(glow::TEXTURE_CUBE_MAP) };
        Ok(())
    }

    /// Binds the cube map for sampling on `unit`.
    pub fn bind(&self, unit: u32) -> Result<(), GlError> {
        self.gl
            .bind_texture_raw(unit, glow::TEXTURE_CUBE_MAP, self.texture)
    }
}

impl Drop for CubeTarget {
    fn drop(&mut self) {
        self.gl.sub_gpu_bytes(self.size_bytes());
        self.gl.forget_texture(self.texture);
        if self.gl.inner.cache.framebuffer.get() == Some(Some(self.fbo)) {
            self.gl.bind_framebuffer_raw(None);
        }
        // SAFETY: (current) (owned) both objects are live, unbound, and
        // deleted exactly once.
        unsafe {
            self.gl.raw().delete_framebuffer(self.fbo);
            self.gl.raw().delete_texture(self.texture);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_counts_the_mip_chain() {
        assert_eq!(storage_bytes(4, 4, TextureFormat::Rgba8, false), 64);
        // 16 + 4 + 1 texels.
        assert_eq!(storage_bytes(4, 4, TextureFormat::Rgba8, true), 84);
        // Non-square, non-power-of-two: 5x3, 2x1, 1x1.
        assert_eq!(storage_bytes(5, 3, TextureFormat::R8, true), 15 + 2 + 1);
    }
}
