//! Depth-only render target sampled as a shadow map.

use glow::HasContext;

use crate::context::Gl;
use crate::error::{GlError, to_gl_i32};

/// Bytes per texel of a 24-bit depth texture, as drivers store it.
const DEPTH_BYTES_PER_TEXEL: usize = 4;

/// A square 24-bit depth texture with its framebuffer. Shaders read it through
/// `sampler2DShadow` with a `LEQUAL` comparison and bilinear filtering.
#[derive(Debug)]
pub struct DepthTarget {
    gl: Gl,
    fbo: glow::Framebuffer,
    texture: glow::Texture,
    size: u32,
}

impl Gl {
    /// Creates a `size` x `size` depth target.
    pub fn create_depth_target(&self, size: u32) -> Result<DepthTarget, GlError> {
        if size == 0 || size > self.caps().max_texture_size {
            return Err(GlError::OutOfRange {
                what: "depth target size",
                value: u64::from(size),
            });
        }
        let s = to_gl_i32("depth target size", size as usize)?;
        let gl = self.raw();
        // SAFETY: (current) creating object names has no preconditions; on
        // failure the already-created name is deleted before returning.
        let (fbo, texture) = unsafe {
            let fbo = gl.create_framebuffer().map_err(|message| GlError::Create {
                kind: "framebuffer",
                message,
            })?;
            match gl.create_texture() {
                Ok(texture) => (fbo, texture),
                Err(message) => {
                    gl.delete_framebuffer(fbo);
                    return Err(GlError::Create {
                        kind: "texture",
                        message,
                    });
                }
            }
        };
        self.add_gpu_bytes(DepthTarget::bytes(size));
        let target = DepthTarget {
            gl: self.clone(),
            fbo,
            texture,
            size,
        };
        self.bind_texture_raw(0, glow::TEXTURE_2D, texture)?;
        let before = self.current_target();
        self.bind_framebuffer_raw(Some(fbo));
        // SAFETY: (current) (owned) both objects are live and bound above.
        // DEPTH_COMPONENT24 with UNSIGNED_INT, depth comparison and an empty
        // draw-buffer list are required in GL 3.1 and GLES 3.0. No host memory
        // is read (`None`).
        let status = unsafe {
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::DEPTH_COMPONENT24 as i32,
                s,
                s,
                0,
                glow::DEPTH_COMPONENT,
                glow::UNSIGNED_INT,
                glow::PixelUnpackData::Slice(None),
            );
            for (name, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_COMPARE_MODE, glow::COMPARE_REF_TO_TEXTURE),
                (glow::TEXTURE_COMPARE_FUNC, glow::LEQUAL),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
            }
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::DEPTH_ATTACHMENT,
                glow::TEXTURE_2D,
                Some(texture),
                0,
            );
            gl.draw_buffers(&[glow::NONE]);
            gl.read_buffer(glow::NONE);
            gl.check_framebuffer_status(glow::FRAMEBUFFER)
        };
        self.restore_target(before);
        if status != glow::FRAMEBUFFER_COMPLETE {
            return Err(GlError::Create {
                kind: "depth target",
                message: format!("framebuffer incomplete (status 0x{status:04X})"),
            });
        }
        Ok(target)
    }

    /// Directs rendering to `target`. Go back to the previous target with
    /// [`Gl::bind_render_target`].
    pub fn bind_depth_target(&self, target: &DepthTarget) {
        self.bind_framebuffer_raw(Some(target.fbo));
    }
}

impl DepthTarget {
    /// Edge length in texels.
    pub fn size(&self) -> u32 {
        self.size
    }

    /// Binds the depth texture to `unit` for a `sampler2DShadow`.
    pub fn bind_texture(&self, unit: u32) -> Result<(), GlError> {
        self.gl
            .bind_texture_raw(unit, glow::TEXTURE_2D, self.texture)
    }

    fn bytes(size: u32) -> usize {
        size as usize * size as usize * DEPTH_BYTES_PER_TEXEL
    }
}

impl Drop for DepthTarget {
    fn drop(&mut self) {
        self.gl.sub_gpu_bytes(Self::bytes(self.size));
        self.gl.forget_texture(self.texture);
        if self.gl.inner.cache.framebuffer.get() == Some(Some(self.fbo)) {
            self.gl.bind_framebuffer_raw(None);
        }
        // SAFETY: (current) (owned) both objects are live, the framebuffer is
        // no longer bound, and each is deleted exactly once.
        unsafe {
            self.gl.raw().delete_framebuffer(self.fbo);
            self.gl.raw().delete_texture(self.texture);
        }
    }
}
