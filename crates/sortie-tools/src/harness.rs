//! Headless rendering of verification scenes into an offscreen target.

use sortie_gl::{ApiRequest, GlWindow, RenderTarget, RgbaImage, WindowConfig, WindowError};
use sortie_render::capture::CaptureError;
use sortie_render::scene::TestScene;
use sortie_render::{QualityTier, RenderError, Renderer};
use sortie_terrain::Terrain;

/// Errors from the harness.
#[derive(Debug, thiserror::Error)]
pub enum HarnessError {
    /// SDL could not start.
    #[error("SDL initialisation failed: {0}")]
    Sdl(String),
    /// No usable GL context.
    #[error(transparent)]
    Window(#[from] WindowError),
    /// Renderer failure.
    #[error(transparent)]
    Render(#[from] RenderError),
    /// GL failure outside the renderer.
    #[error(transparent)]
    Gl(#[from] sortie_gl::GlError),
    /// Image file failure.
    #[error(transparent)]
    Capture(#[from] CaptureError),
    /// Terrain generation or loading failure.
    #[error(transparent)]
    Terrain(#[from] sortie_terrain::TerrainError),
    /// Data directory could not be located.
    #[error("data directory not found (set SORTIE_DATA or run from repo root)")]
    MissingDataDir,
}

/// A hidden window whose context renders scenes into a fixed-size target,
/// so captures do not depend on the window size or the desktop.
pub struct Harness {
    // Field order is drop order: GL objects, then the context, then SDL.
    target: RenderTarget,
    renderer: Renderer,
    window: GlWindow,
    _video: sdl2::VideoSubsystem,
    _sdl: sdl2::Sdl,
    width: u32,
    height: u32,
}

impl std::fmt::Debug for Harness {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Harness")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

impl Harness {
    /// Creates the context and the `width` x `height` capture target.
    pub fn new(api: ApiRequest, width: u32, height: u32) -> Result<Self, HarnessError> {
        let sdl = sdl2::init().map_err(HarnessError::Sdl)?;
        let video = sdl.video().map_err(HarnessError::Sdl)?;
        let window = GlWindow::create(
            &video,
            &WindowConfig {
                title: "sortie-tools".to_owned(),
                width: 64,
                height: 64,
                fullscreen: false,
                vsync: false,
                api,
                hidden: true,
            },
        )?;
        let gl = window.gl().clone();
        let mut renderer = Renderer::new(gl.clone())?;
        // The panel shows live timings, which differ on every run.
        renderer.profiler.visible = false;
        let target = gl.create_render_target(width, height)?;
        tracing::info!(
            "harness on {} ({}), capture {width}x{height}",
            gl.caps().renderer,
            window.context_label()
        );
        Ok(Self {
            target,
            renderer,
            window,
            _video: video,
            _sdl: sdl,
            width,
            height,
        })
    }

    /// Renderer and API, for logs.
    pub fn label(&self) -> String {
        let caps = self.renderer.gl().caps();
        format!("{} [{}]", caps.renderer, caps.api_label())
    }

    /// Renders `scene` at `time_s` and reads the image back.
    pub fn render(&mut self, scene: TestScene, time_s: f32) -> Result<RgbaImage, HarnessError> {
        if scene.needs_terrain() && !self.renderer.has_terrain() {
            let data_dir =
                sortie_core::paths::find_data_dir().ok_or(HarnessError::MissingDataDir)?;
            let sierra = data_dir.join("terrain/sierra");
            let terrain_dir = if sierra.join("terrain.ron").is_file() {
                sierra
            } else {
                data_dir.join("terrain/vale")
            };
            let terrain = Terrain::load(&terrain_dir)?;
            self.renderer.load_terrain(&terrain, QualityTier::Medium)?;
        }
        let frame = scene.frame(time_s, self.width, self.height);
        // Bake sky environment cube before binding the capture target.
        self.renderer.prepare_sky_cube(&frame)?;
        let gl = self.renderer.gl().clone();
        gl.bind_render_target(Some(&self.target));
        self.renderer.render(self.width, self.height, &frame)?;
        let image = gl.read_pixels_rgba(self.width, self.height)?;
        gl.bind_render_target(None);
        // Keep the window's swap chain alive on drivers that expect it.
        self.window.swap();
        Ok(image)
    }
}
