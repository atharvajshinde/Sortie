//! SDL2 window and GL context creation with an API fallback chain.
//!
//! Callers own SDL initialisation and the event pump; this module creates the
//! window and context and wraps the context in a [`Gl`].

use sdl2::VideoSubsystem;
use sdl2::video::{FullscreenType, GLContext, GLProfile, SwapInterval, Window};

use crate::context::Gl;

/// Which GL API family to request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiRequest {
    /// Desktop GL first, then GLES.
    Auto,
    /// Desktop OpenGL only.
    Desktop,
    /// OpenGL ES only.
    Es,
}

/// Window parameters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowConfig {
    /// Window title.
    pub title: String,
    /// Width in screen coordinates.
    pub width: u32,
    /// Height in screen coordinates.
    pub height: u32,
    /// Borderless fullscreen at desktop resolution.
    pub fullscreen: bool,
    /// Wait for vertical sync when presenting.
    pub vsync: bool,
    /// API family to request.
    pub api: ApiRequest,
    /// Create the window hidden (offscreen rendering into render targets,
    /// e.g. the screenshot harness on a desktop session).
    pub hidden: bool,
}

/// Errors while creating the window and context.
#[derive(Debug, thiserror::Error)]
pub enum WindowError {
    /// Every attempt in the fallback chain failed.
    #[error("no usable GL context; attempts:\n{0}")]
    NoContext(String),
}

/// One context configuration to try.
#[derive(Debug, Clone, Copy)]
struct Attempt {
    label: &'static str,
    profile: GLProfile,
    major: u8,
    minor: u8,
    forward_compatible: bool,
}

const DESKTOP: Attempt = Attempt {
    label: "OpenGL 3.3",
    profile: GLProfile::Core,
    major: 3,
    minor: 3,
    forward_compatible: false,
};
/// macOS (and some strict drivers) only have forward-compatible contexts.
const DESKTOP_FORWARD: Attempt = Attempt {
    label: "OpenGL 3.3 core (forward-compatible)",
    profile: GLProfile::Core,
    major: 3,
    minor: 3,
    forward_compatible: true,
};
const ES_30: Attempt = Attempt {
    label: "OpenGL ES 3.0",
    profile: GLProfile::GLES,
    major: 3,
    minor: 0,
    forward_compatible: false,
};

fn attempts(request: ApiRequest) -> &'static [Attempt] {
    match request {
        // Phones have no desktop GL, and some fail badly when asked for it.
        ApiRequest::Auto if cfg!(target_os = "android") => &[ES_30],
        ApiRequest::Auto => &[DESKTOP, DESKTOP_FORWARD, ES_30],
        ApiRequest::Desktop => &[DESKTOP, DESKTOP_FORWARD],
        ApiRequest::Es => &[ES_30],
    }
}

/// A window with a current GL context.
///
/// Field order matters: the GL handle is released before the context, and
/// the context before the window.
pub struct GlWindow {
    gl: Gl,
    _context: GLContext,
    window: Window,
    context_label: &'static str,
}

impl std::fmt::Debug for GlWindow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GlWindow")
            .field("context", &self.context_label)
            .field("gl", &self.gl)
            .finish_non_exhaustive()
    }
}

impl GlWindow {
    /// Creates the window and context, trying each API in the fallback chain
    /// until one works and meets Sortie's minimum (GL 3.3 / GLES 3.0).
    pub fn create(video: &VideoSubsystem, config: &WindowConfig) -> Result<Self, WindowError> {
        let mut failures = String::new();
        for attempt in attempts(config.api) {
            match try_attempt(video, config, *attempt) {
                Ok((window, context, gl)) => {
                    tracing::info!(target: "sortie_gl", "created {} context", attempt.label);
                    apply_vsync(video, config.vsync);
                    return Ok(Self {
                        gl,
                        _context: context,
                        window,
                        context_label: attempt.label,
                    });
                }
                Err(e) => {
                    tracing::warn!(target: "sortie_gl", "{} unavailable: {e}", attempt.label);
                    failures.push_str(&format!("  {}: {e}\n", attempt.label));
                }
            }
        }
        Err(WindowError::NoContext(failures))
    }

    /// The GL handle for this window's context.
    pub fn gl(&self) -> &Gl {
        &self.gl
    }

    /// The SDL window.
    pub fn window(&self) -> &Window {
        &self.window
    }

    /// Which context request succeeded.
    pub fn context_label(&self) -> &'static str {
        self.context_label
    }

    /// Size of the drawable in pixels (differs from the window size on
    /// high-DPI displays).
    pub fn drawable_size(&self) -> (u32, u32) {
        self.window.drawable_size()
    }

    /// Switches between a window and borderless fullscreen.
    pub fn set_fullscreen(&mut self, on: bool) -> Result<(), String> {
        self.window.set_fullscreen(if on {
            FullscreenType::Desktop
        } else {
            FullscreenType::Off
        })
    }

    /// Turns waiting for the display's refresh on or off.
    pub fn set_vsync(&self, vsync: bool) {
        apply_vsync(self.window.subsystem(), vsync);
    }

    /// Presents the back buffer.
    pub fn swap(&self) {
        self.window.gl_swap_window();
    }
}

fn apply_vsync(video: &VideoSubsystem, vsync: bool) {
    let interval = if vsync {
        // Prefer adaptive vsync (late frames tear instead of halving the
        // frame rate); fall back to classic vsync.
        if video
            .gl_set_swap_interval(SwapInterval::LateSwapTearing)
            .is_ok()
        {
            return;
        }
        SwapInterval::VSync
    } else {
        SwapInterval::Immediate
    };
    if let Err(e) = video.gl_set_swap_interval(interval) {
        tracing::info!(target: "sortie_gl", "swap interval {interval:?} not supported: {e}");
    }
}

fn try_attempt(
    video: &VideoSubsystem,
    config: &WindowConfig,
    attempt: Attempt,
) -> Result<(Window, GLContext, Gl), String> {
    {
        let attr = video.gl_attr();
        attr.set_context_profile(attempt.profile);
        attr.set_context_version(attempt.major, attempt.minor);
        let mut flags = attr.set_context_flags();
        if attempt.forward_compatible {
            flags.forward_compatible();
        }
        if cfg!(debug_assertions) {
            flags.debug();
        }
        flags.set();
        attr.set_double_buffer(true);
        attr.set_red_size(8);
        attr.set_green_size(8);
        attr.set_blue_size(8);
        attr.set_alpha_size(0);
        attr.set_depth_size(24);
        attr.set_stencil_size(0);
        attr.set_multisample_buffers(0);
        attr.set_multisample_samples(0);
    }
    let mut builder = video.window(&config.title, config.width, config.height);
    builder.opengl().allow_highdpi().position_centered();
    if config.hidden {
        builder.hidden();
    }
    if config.fullscreen {
        builder.fullscreen_desktop();
    } else {
        builder.resizable();
    }
    let window = builder.build().map_err(|e| e.to_string())?;
    let context = window.gl_create_context()?;
    window.gl_make_current(&context)?;
    let gl = Gl::from_sdl(video, &context).map_err(|e| e.to_string())?;
    Ok((window, context, gl))
}
