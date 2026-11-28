//! Fixed-function render state: viewport, clears, blending, depth.

use glow::HasContext;

use crate::context::Gl;
use crate::error::{GlError, to_gl_i32};

/// A viewport rectangle in framebuffer pixels (origin bottom-left).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Viewport {
    /// Left edge.
    pub x: u32,
    /// Bottom edge.
    pub y: u32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

impl Viewport {
    /// A viewport covering a whole `width` x `height` framebuffer.
    pub fn full(width: u32, height: u32) -> Self {
        Self {
            x: 0,
            y: 0,
            width,
            height,
        }
    }
}

/// Colour blending mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlendMode {
    /// No blending; the fragment replaces the destination.
    Opaque,
    /// Straight (non-premultiplied) alpha: `src*a + dst*(1-a)`.
    Alpha,
}

impl Gl {
    /// Sets the viewport.
    pub fn set_viewport(&self, vp: Viewport) -> Result<(), GlError> {
        let x = to_gl_i32("viewport x", vp.x as usize)?;
        let y = to_gl_i32("viewport y", vp.y as usize)?;
        let w = to_gl_i32("viewport width", vp.width as usize)?;
        let h = to_gl_i32("viewport height", vp.height as usize)?;
        // SAFETY: (current) non-negative extents, validated above.
        unsafe { self.raw().viewport(x, y, w, h) };
        Ok(())
    }

    /// Clears colour to `rgba` (each channel `0.0..=1.0`) and depth to the
    /// far plane.
    ///
    /// Call at the start of every frame even when every pixel is redrawn: on
    /// tile-based GPUs (Raspberry Pi V3D, Mali, Adreno) a full clear lets the
    /// driver skip reloading the previous frame's tiles from memory.
    pub fn clear_frame(&self, rgba: [f32; 4]) {
        // SAFETY: (current) plain state calls without pointer arguments.
        unsafe {
            // Depth writes must be enabled or the depth clear is ignored.
            self.raw().depth_mask(true);
            self.raw().clear_color(rgba[0], rgba[1], rgba[2], rgba[3]);
            self.raw().clear_depth_f32(1.0);
            self.raw()
                .clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
        }
    }

    /// Sets the blend mode.
    pub fn set_blend(&self, mode: BlendMode) {
        // SAFETY: (current) plain state calls with valid enums.
        unsafe {
            match mode {
                BlendMode::Opaque => self.raw().disable(glow::BLEND),
                BlendMode::Alpha => {
                    self.raw().enable(glow::BLEND);
                    self.raw().blend_func_separate(
                        glow::SRC_ALPHA,
                        glow::ONE_MINUS_SRC_ALPHA,
                        glow::ONE,
                        glow::ONE_MINUS_SRC_ALPHA,
                    );
                }
            }
        }
    }

    /// Enables or disables depth testing and depth writes together.
    pub fn set_depth_test(&self, enabled: bool) {
        // SAFETY: (current) plain state calls with valid enums.
        unsafe {
            if enabled {
                self.raw().enable(glow::DEPTH_TEST);
                self.raw().depth_mask(true);
            } else {
                self.raw().disable(glow::DEPTH_TEST);
                self.raw().depth_mask(false);
            }
        }
    }
}
