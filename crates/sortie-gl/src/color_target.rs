//! Colour-only render target, for passes that turn one picture into another.

use glow::HasContext;

use crate::context::Gl;
use crate::error::GlError;
use crate::texture::{Filter, Texture2d, TextureDesc, TextureFormat, Wrap};

/// An offscreen RGBA8 picture without depth.
#[derive(Debug)]
pub struct ColorTarget {
    gl: Gl,
    fbo: glow::Framebuffer,
    color: Texture2d,
}

impl Gl {
    /// Creates a `width` x `height` colour target. Rendering goes on to where
    /// it went before.
    pub fn create_color_target(&self, width: u32, height: u32) -> Result<ColorTarget, GlError> {
        let color = self.create_texture_2d(&TextureDesc {
            width,
            height,
            format: TextureFormat::Rgba8,
            filter: Filter::Linear,
            wrap: Wrap::Clamp,
            anisotropy: 1.0,
            data: None,
        })?;
        let gl = self.raw();
        // SAFETY: (current) creating an object name has no preconditions.
        let fbo = unsafe { gl.create_framebuffer() }.map_err(|message| GlError::Create {
            kind: "framebuffer",
            message,
        })?;
        let target = ColorTarget {
            gl: self.clone(),
            fbo,
            color,
        };
        let before = self.current_target();
        self.bind_framebuffer_raw(Some(fbo));
        // SAFETY: (current) (owned) `fbo` and the colour texture are live and
        // `fbo` is bound above; RGBA8 is a required colour attachment format
        // in GL 3.1 and GLES 3.0.
        let status = unsafe {
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(target.color.raw()),
                0,
            );
            gl.check_framebuffer_status(glow::FRAMEBUFFER)
        };
        self.restore_target(before);
        if status != glow::FRAMEBUFFER_COMPLETE {
            return Err(GlError::Create {
                kind: "colour target",
                message: format!("framebuffer incomplete (status 0x{status:04X})"),
            });
        }
        Ok(target)
    }

    /// Directs rendering to `target`.
    pub fn bind_color_target(&self, target: &ColorTarget) {
        self.bind_framebuffer_raw(Some(target.fbo));
    }
}

impl ColorTarget {
    /// Width in pixels.
    pub fn width(&self) -> u32 {
        self.color.width()
    }

    /// Height in pixels.
    pub fn height(&self) -> u32 {
        self.color.height()
    }

    /// The picture, for sampling in a later pass.
    pub fn color(&self) -> &Texture2d {
        &self.color
    }
}

impl Drop for ColorTarget {
    fn drop(&mut self) {
        if self.gl.inner.cache.framebuffer.get() == Some(Some(self.fbo)) {
            self.gl.bind_framebuffer_raw(None);
        }
        // SAFETY: (current) (owned) the framebuffer is live, no longer bound
        // and deleted exactly once; the texture is dropped by its own Drop.
        unsafe { self.gl.raw().delete_framebuffer(self.fbo) }
    }
}
