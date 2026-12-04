//! SDL2 window and GL context creation with an API fallback chain.

use sdl2::video::{GLContext, GLProfile, SwapInterval, Window};
use sdl2::{EventPump, Sdl, VideoSubsystem};
use sortie_gl::{Gl, GlError};

use crate::cli::{GlRequest, Options};

/// Errors while bringing up the window and context.
#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    #[error("SDL initialisation failed: {0}")]
    Sdl(String),
    #[error("no usable GL context; attempts:\n{0}")]
    NoContext(String),
    #[error(transparent)]
    Gl(#[from] GlError),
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

const DESKTOP_31: Attempt = Attempt {
    label: "OpenGL 3.1",
    profile: GLProfile::Core,
    major: 3,
    minor: 1,
    forward_compatible: false,
};
/// macOS (and some strict drivers) only expose 3.2+ core, forward-compatible.
const DESKTOP_32_CORE: Attempt = Attempt {
    label: "OpenGL 3.2 core (forward-compatible)",
    profile: GLProfile::Core,
    major: 3,
    minor: 2,
    forward_compatible: true,
};
const ES_30: Attempt = Attempt {
    label: "OpenGL ES 3.0",
    profile: GLProfile::GLES,
    major: 3,
    minor: 0,
    forward_compatible: false,
};

fn attempts(request: GlRequest) -> &'static [Attempt] {
    match request {
        GlRequest::Auto => &[DESKTOP_31, DESKTOP_32_CORE, ES_30],
        GlRequest::Desktop => &[DESKTOP_31, DESKTOP_32_CORE],
        GlRequest::Es => &[ES_30],
    }
}

/// The live window, its GL context and the event pump.
///
/// Field order matters: the context must be dropped before the window, and
/// both before the SDL handles.
pub struct Platform {
    /// Held so the context outlives every GL call; never read directly.
    _gl_context: GLContext,
    pub window: Window,
    pub event_pump: EventPump,
    pub video: VideoSubsystem,
    /// Held so SDL is shut down last; never read directly.
    _sdl: Sdl,
    /// Which attempt succeeded.
    pub context_label: &'static str,
}

impl std::fmt::Debug for Platform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Platform")
            .field("video_driver", &self.video.current_video_driver())
            .field("context", &self.context_label)
            .finish_non_exhaustive()
    }
}

impl Platform {
    /// Initialises SDL, then creates a window and GL context, trying each
    /// API in the fallback chain until one works and meets Sortie's minimum.
    pub fn create(opts: &Options) -> Result<(Self, Gl), PlatformError> {
        let sdl = sdl2::init().map_err(PlatformError::Sdl)?;
        let video = sdl.video().map_err(PlatformError::Sdl)?;
        let event_pump = sdl.event_pump().map_err(PlatformError::Sdl)?;
        tracing::info!(
            "SDL {} video driver `{}`",
            sdl2::version::version(),
            video.current_video_driver()
        );

        let mut failures = String::new();
        for attempt in attempts(opts.gl) {
            match try_attempt(&video, opts, *attempt) {
                Ok((window, gl_context, gl)) => {
                    tracing::info!("created {} context", attempt.label);
                    let platform = Self {
                        _gl_context: gl_context,
                        window,
                        event_pump,
                        video,
                        _sdl: sdl,
                        context_label: attempt.label,
                    };
                    platform.apply_vsync(opts.vsync);
                    return Ok((platform, gl));
                }
                Err(e) => {
                    tracing::warn!("{} unavailable: {e}", attempt.label);
                    failures.push_str(&format!("  {}: {e}\n", attempt.label));
                }
            }
        }
        Err(PlatformError::NoContext(failures))
    }

    fn apply_vsync(&self, vsync: bool) {
        let interval = if vsync {
            // Prefer adaptive vsync (late frames tear instead of halving the
            // frame rate); fall back to classic vsync.
            if self
                .video
                .gl_set_swap_interval(SwapInterval::LateSwapTearing)
                .is_ok()
            {
                return;
            }
            SwapInterval::VSync
        } else {
            SwapInterval::Immediate
        };
        if let Err(e) = self.video.gl_set_swap_interval(interval) {
            tracing::warn!("could not set swap interval {interval:?}: {e}");
        }
    }

    /// Size of the drawable in pixels (differs from the window size on
    /// high-DPI displays).
    pub fn drawable_size(&self) -> (u32, u32) {
        self.window.drawable_size()
    }
}

fn try_attempt(
    video: &VideoSubsystem,
    opts: &Options,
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
    let mut builder = video.window("Sortie", opts.width, opts.height);
    builder.opengl().allow_highdpi().position_centered();
    if opts.fullscreen {
        builder.fullscreen_desktop();
    } else {
        builder.resizable();
    }
    let window = builder.build().map_err(|e| e.to_string())?;
    let gl_context = window.gl_create_context()?;
    window.gl_make_current(&gl_context)?;
    let gl = Gl::from_sdl(video, &gl_context).map_err(|e| e.to_string())?;
    Ok((window, gl_context, gl))
}
