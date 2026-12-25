//! Arrays of equal, tiling textures: one binding for many ground materials.

use glow::HasContext;

use crate::context::Gl;
use crate::error::{GlError, to_gl_i32};

/// Square RGBA8 layers with trilinear filtering that repeat on both axes.
#[derive(Debug)]
pub struct TextureArray {
    gl: Gl,
    raw: glow::Texture,
    bytes: usize,
    layers: u32,
}

impl Gl {
    /// Creates `layers` textures of `size`² tightly packed RGBA8 texels, one
    /// after the other in `data`, and builds their mip chains.
    pub fn create_texture_array(
        &self,
        size: u32,
        layers: u32,
        anisotropy: f32,
        data: &[u8],
    ) -> Result<TextureArray, GlError> {
        self.check_size(size, size)?;
        // 256 layers is the least that GL 3.3 and GLES 3.0 promise.
        if layers == 0 || layers > 256 {
            return Err(GlError::OutOfRange {
                what: "texture array layers",
                value: u64::from(layers),
            });
        }
        let expected = (size as usize).pow(2) * layers as usize * 4;
        if data.len() != expected {
            return Err(GlError::SizeMismatch {
                what: "texture array data",
                expected,
                actual: data.len(),
            });
        }
        let s = to_gl_i32("texture array size", size as usize)?;
        let n = to_gl_i32("texture array layers", layers as usize)?;
        let gl = self.raw();
        // SAFETY: (current) creating a texture name has no preconditions.
        let raw = unsafe { gl.create_texture() }.map_err(|message| GlError::Create {
            kind: "texture array",
            message,
        })?;
        let mut bytes = expected;
        let mut side = size as usize;
        while side > 1 {
            side /= 2;
            bytes += side * side * layers as usize * 4;
        }
        self.add_gpu_bytes(bytes);
        let texture = TextureArray {
            gl: self.clone(),
            raw,
            bytes,
            layers,
        };
        self.bind_texture_raw(0, glow::TEXTURE_2D_ARRAY, raw)?;
        let max = self.caps().max_anisotropy;
        // SAFETY: (current) (owned) `raw` is live and bound to unit 0 above.
        // (sized) `data` holds exactly size² * layers * 4 bytes (checked
        // above) and UNPACK_ALIGNMENT is 1. No pixel-unpack buffer is ever
        // bound. The anisotropy enum is only used where the driver has it.
        unsafe {
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.tex_image_3d(
                glow::TEXTURE_2D_ARRAY,
                0,
                glow::RGBA8 as i32,
                s,
                s,
                n,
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
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D_ARRAY, name, value as i32);
            }
            if max > 1.0 && anisotropy > 1.0 {
                gl.tex_parameter_f32(
                    glow::TEXTURE_2D_ARRAY,
                    glow::TEXTURE_MAX_ANISOTROPY_EXT,
                    anisotropy.min(max),
                );
            }
            gl.generate_mipmap(glow::TEXTURE_2D_ARRAY);
        }
        Ok(texture)
    }
}

impl TextureArray {
    /// Binds the array to texture unit `unit`.
    pub fn bind(&self, unit: u32) -> Result<(), GlError> {
        self.gl
            .bind_texture_raw(unit, glow::TEXTURE_2D_ARRAY, self.raw)
    }

    /// Number of layers.
    pub fn layers(&self) -> u32 {
        self.layers
    }

    /// GPU bytes including the mip chains.
    pub fn size_bytes(&self) -> usize {
        self.bytes
    }
}

impl Drop for TextureArray {
    fn drop(&mut self) {
        self.gl.sub_gpu_bytes(self.bytes);
        self.gl.forget_texture(self.raw);
        // SAFETY: (current) (owned) the texture is live and dropped exactly once.
        unsafe { self.gl.raw().delete_texture(self.raw) };
    }
}
