//! Tiling 3D textures, used as noise volumes.

use glow::HasContext;

use crate::context::Gl;
use crate::error::{GlError, to_gl_i32};

/// A cubic RGBA8 volume with trilinear filtering that repeats on all axes.
#[derive(Debug)]
pub struct Texture3d {
    gl: Gl,
    raw: glow::Texture,
    size: u32,
}

impl Gl {
    /// Creates a `size`³ volume from tightly packed RGBA8 texels, x fastest,
    /// then y, then z, and builds its mip chain.
    pub fn create_texture_3d(&self, size: u32, data: &[u8]) -> Result<Texture3d, GlError> {
        // 256 is the smallest GL_MAX_3D_TEXTURE_SIZE GL 3.1 and GLES 3.0 allow.
        if size == 0 || size > 256 {
            return Err(GlError::OutOfRange {
                what: "3D texture size",
                value: u64::from(size),
            });
        }
        let expected = (size as usize).pow(3) * 4;
        if data.len() != expected {
            return Err(GlError::SizeMismatch {
                what: "3D texture data",
                expected,
                actual: data.len(),
            });
        }
        let s = to_gl_i32("3D texture size", size as usize)?;
        let gl = self.raw();
        // SAFETY: (current) creating a texture name has no preconditions.
        let raw = unsafe { gl.create_texture() }.map_err(|message| GlError::Create {
            kind: "3D texture",
            message,
        })?;
        self.add_gpu_bytes(Texture3d::bytes(size));
        let texture = Texture3d {
            gl: self.clone(),
            raw,
            size,
        };
        self.bind_texture_raw(0, glow::TEXTURE_3D, raw)?;
        // SAFETY: (current) (owned) `raw` is live and bound to unit 0 above.
        // (sized) `data` holds exactly size³ * 4 bytes (checked above) and
        // UNPACK_ALIGNMENT is 1. No pixel-unpack buffer is ever bound.
        unsafe {
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.tex_image_3d(
                glow::TEXTURE_3D,
                0,
                glow::RGBA8 as i32,
                s,
                s,
                s,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(data)),
            );
            for (name, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::REPEAT),
                (glow::TEXTURE_WRAP_T, glow::REPEAT),
                (glow::TEXTURE_WRAP_R, glow::REPEAT),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_3D, name, value as i32);
            }
            gl.generate_mipmap(glow::TEXTURE_3D);
        }
        Ok(texture)
    }
}

impl Texture3d {
    /// Edge length in texels.
    pub fn size(&self) -> u32 {
        self.size
    }

    /// Binds the volume to texture unit `unit`.
    pub fn bind(&self, unit: u32) -> Result<(), GlError> {
        self.gl.bind_texture_raw(unit, glow::TEXTURE_3D, self.raw)
    }

    /// GPU bytes including the mip chain.
    fn bytes(size: u32) -> usize {
        let mut s = size as usize;
        let mut total = s.pow(3);
        while s > 1 {
            s /= 2;
            total += s.pow(3);
        }
        total * 4
    }
}

impl Drop for Texture3d {
    fn drop(&mut self) {
        self.gl.sub_gpu_bytes(Self::bytes(self.size));
        self.gl.forget_texture(self.raw);
        // SAFETY: (current) (owned) the texture is live and dropped exactly once.
        unsafe { self.gl.raw().delete_texture(self.raw) };
    }
}
