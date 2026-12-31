//! Reading the framebuffer back to host memory (screenshots, golden images).

use glow::HasContext;

use crate::context::Gl;
use crate::error::{GlError, to_gl_i32};

/// An 8-bit RGBA image with rows stored top to bottom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes, top row first.
    pub pixels: Vec<u8>,
}

impl Gl {
    /// Reads the colour buffer of the currently bound framebuffer.
    ///
    /// GL returns rows bottom-up; they are flipped so row 0 is the top of the
    /// image, as image files expect. Alpha is forced to opaque because the
    /// window framebuffer's alpha channel is meaningless for screenshots.
    pub fn read_pixels_rgba(&self, width: u32, height: u32) -> Result<RgbaImage, GlError> {
        let w = to_gl_i32("readback width", width as usize)?;
        let h = to_gl_i32("readback height", height as usize)?;
        let row = width as usize * 4;
        let mut raw = vec![0u8; row * height as usize];
        // SAFETY: (current) (sized) `raw` holds exactly width*height*4 bytes and
        // PACK_ALIGNMENT is 4, which RGBA8 rows always satisfy, so GL writes
        // exactly `raw.len()` bytes. No pixel-pack buffer is ever bound.
        unsafe {
            self.raw().pixel_store_i32(glow::PACK_ALIGNMENT, 4);
            self.raw().read_pixels(
                0,
                0,
                w,
                h,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut raw)),
            );
        }
        self.check_errors("glReadPixels")?;
        let mut pixels = Vec::with_capacity(raw.len());
        for y in (0..height as usize).rev() {
            pixels.extend_from_slice(&raw[y * row..(y + 1) * row]);
        }
        for px in pixels.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
        Ok(RgbaImage {
            width,
            height,
            pixels,
        })
    }
}
