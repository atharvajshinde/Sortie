//! Frame orchestration.

use sortie_gl::{Gl, GlError, Viewport};

use crate::overlay::Overlay;
use crate::profiler::Profiler;
use crate::sky::{SkyPalette, SkyPass, SkyView};

/// Errors from the renderer.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    /// A GL-level failure.
    #[error(transparent)]
    Gl(#[from] GlError),
}

/// The renderer: passes plus profiler, bound to one GL context.
#[derive(Debug)]
pub struct Renderer {
    gl: Gl,
    sky: SkyPass,
    overlay: Overlay,
    /// Frame statistics and the profiler panel.
    pub profiler: Profiler,
}

impl Renderer {
    /// Creates every pass up front (shader compiles and uploads happen here,
    /// never mid-frame).
    pub fn new(gl: Gl) -> Result<Self, RenderError> {
        let sky = SkyPass::new(&gl)?;
        let overlay = Overlay::new(&gl)?;
        let profiler = Profiler::new(&gl)?;
        gl.check_errors("renderer initialisation")?;
        Ok(Self {
            gl,
            sky,
            overlay,
            profiler,
        })
    }

    /// The GL handle.
    pub fn gl(&self) -> &Gl {
        &self.gl
    }

    /// Records timing for a presented frame and closes its statistics.
    pub fn record_frame(&mut self, cpu: std::time::Duration, interval: std::time::Duration) {
        self.profiler.record_frame(cpu, interval, &self.gl);
    }

    /// Renders one frame into the default framebuffer of `width` x `height`
    /// pixels. The caller presents it (swap) afterwards.
    pub fn render(
        &mut self,
        width: u32,
        height: u32,
        view: &SkyView,
        palette: &SkyPalette,
    ) -> Result<(), RenderError> {
        self.profiler.begin_gpu_frame();
        self.gl.set_viewport(Viewport::full(width, height))?;
        self.gl.clear_frame([0.0, 0.0, 0.0, 1.0]);
        self.sky.draw(&self.gl, view, palette)?;

        self.overlay.clear();
        self.profiler.draw(&mut self.overlay, height);
        self.overlay.draw(&self.gl, width, height)?;
        self.profiler.end_gpu_frame();

        if cfg!(debug_assertions) {
            self.gl.check_errors("frame")?;
        }
        Ok(())
    }
}
