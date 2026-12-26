//! Offscreen render targets (framebuffer objects).

use glow::HasContext;

use crate::context::Gl;
use crate::error::{GlError, to_gl_i32};
use crate::texture::{Filter, Texture2d, TextureDesc, TextureFormat, Wrap};

/// Bytes per texel of the 24-bit depth texture, as drivers store it
/// (usually padded to 32 bits).
const DEPTH_BYTES_PER_TEXEL: usize = 4;

/// An offscreen colour (RGBA8) + depth (24-bit) target; both are textures.
///
/// Used for dynamic resolution scaling, captures at a fixed size independent
/// of the window, and golden-image tests.
#[derive(Debug)]
pub struct RenderTarget {
    gl: Gl,
    fbo: glow::Framebuffer,
    depth: glow::Texture,
    color: Texture2d,
}

impl Gl {
    /// Creates a `width` x `height` render target. Rendering goes on to where
    /// it went before.
    pub fn create_render_target(&self, width: u32, height: u32) -> Result<RenderTarget, GlError> {
        let color = self.create_texture_2d(&TextureDesc {
            width,
            height,
            format: TextureFormat::Rgba8,
            filter: Filter::Linear,
            wrap: Wrap::Clamp,
            anisotropy: 1.0,
            data: None,
        })?;
        let w = to_gl_i32("render target width", width as usize)?;
        let h = to_gl_i32("render target height", height as usize)?;
        let gl = self.raw();
        // SAFETY: (current) creating object names has no preconditions; on
        // failure the already-created names are deleted before returning.
        let (fbo, depth) = unsafe {
            let fbo = gl.create_framebuffer().map_err(|message| GlError::Create {
                kind: "framebuffer",
                message,
            })?;
            match gl.create_texture() {
                Ok(depth) => (fbo, depth),
                Err(message) => {
                    gl.delete_framebuffer(fbo);
                    return Err(GlError::Create {
                        kind: "texture",
                        message,
                    });
                }
            }
        };
        let target = RenderTarget {
            gl: self.clone(),
            fbo,
            depth,
            color,
        };
        self.bind_texture_raw(0, glow::TEXTURE_2D, depth)?;
        let before = self.current_target();
        self.bind_framebuffer_raw(Some(fbo));
        // SAFETY: (current) (owned) `fbo`, `depth` and the colour texture are
        // live; the FBO and depth texture are bound above; DEPTH_COMPONENT24
        // textures (nearest filter) and RGBA8 colour attachments are required
        // formats in GL 3.1 and GLES 3.0. No host memory is read (`None`).
        let status = unsafe {
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::DEPTH_COMPONENT24 as i32,
                w,
                h,
                0,
                glow::DEPTH_COMPONENT,
                glow::UNSIGNED_INT,
                glow::PixelUnpackData::Slice(None),
            );
            for (name, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::NEAREST),
                (glow::TEXTURE_MAG_FILTER, glow::NEAREST),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
            }
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(target.color.raw()),
                0,
            );
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::DEPTH_ATTACHMENT,
                glow::TEXTURE_2D,
                Some(depth),
                0,
            );
            gl.check_framebuffer_status(glow::FRAMEBUFFER)
        };
        self.restore_target(before);
        if status != glow::FRAMEBUFFER_COMPLETE {
            return Err(GlError::Create {
                kind: "render target",
                message: format!("framebuffer incomplete (status 0x{status:04X})"),
            });
        }
        self.add_gpu_bytes(target.depth_bytes());
        Ok(target)
    }

    /// Directs rendering to `target`, or to the window when `None`.
    pub fn bind_render_target(&self, target: Option<&RenderTarget>) {
        self.bind_framebuffer_raw(target.map(|t| t.fbo));
    }

    /// The framebuffer rendering currently goes to, so an offscreen pass
    /// can hand back to whatever its caller had bound.
    pub fn current_target(&self) -> TargetBinding {
        TargetBinding(self.inner.cache.framebuffer.get().flatten())
    }

    /// Directs rendering back to a binding saved by [`Gl::current_target`].
    pub fn restore_target(&self, binding: TargetBinding) {
        self.bind_framebuffer_raw(binding.0);
    }
}

/// A saved framebuffer binding (the window or a render target).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetBinding(Option<glow::Framebuffer>);

impl RenderTarget {
    /// Width in pixels.
    pub fn width(&self) -> u32 {
        self.color.width()
    }

    /// Height in pixels.
    pub fn height(&self) -> u32 {
        self.color.height()
    }

    /// The colour attachment, for sampling in a later pass.
    pub fn color(&self) -> &Texture2d {
        &self.color
    }

    /// Binds the depth attachment to `unit` for a `sampler2D`.
    pub fn bind_depth(&self, unit: u32) -> Result<(), GlError> {
        self.gl.bind_texture_raw(unit, glow::TEXTURE_2D, self.depth)
    }

    fn depth_bytes(&self) -> usize {
        self.width() as usize * self.height() as usize * DEPTH_BYTES_PER_TEXEL
    }
}

impl Drop for RenderTarget {
    fn drop(&mut self) {
        self.gl.sub_gpu_bytes(self.depth_bytes());
        self.gl.forget_texture(self.depth);
        if self.gl.inner.cache.framebuffer.get() == Some(Some(self.fbo)) {
            self.gl.bind_framebuffer_raw(None);
        }
        // SAFETY: (current) (owned) both objects are live, no longer bound,
        // and deleted exactly once. The colour texture is dropped afterwards
        // by its own Drop.
        unsafe {
            self.gl.raw().delete_framebuffer(self.fbo);
            self.gl.raw().delete_texture(self.depth);
        }
    }
}
