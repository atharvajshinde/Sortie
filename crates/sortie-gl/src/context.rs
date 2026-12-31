//! The [`Gl`] handle: owns the `glow` context and the capability record.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use glow::HasContext;

use crate::caps::{self, Api, Capabilities, TimerQuerySupport};
use crate::error::{GlError, error_name};
use crate::state::StateCache;
use crate::stats::DrawStats;

/// Shared state behind every [`Gl`] clone and every resource.
pub(crate) struct Inner {
    pub(crate) raw: glow::Context,
    pub(crate) caps: Capabilities,
    pub(crate) stats: Cell<DrawStats>,
    /// Cached driver state, to skip redundant GL calls.
    pub(crate) cache: StateCache,
    /// Bytes of texture and render-target storage currently allocated.
    pub(crate) texture_bytes: Cell<usize>,
}

/// Handle to one GL context. Cheap to clone; not `Send`.
#[derive(Clone)]
pub struct Gl {
    pub(crate) inner: Rc<Inner>,
}

impl fmt::Debug for Gl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Gl")
            .field("caps", &self.inner.caps.api_label())
            .field("renderer", &self.inner.caps.renderer)
            .finish_non_exhaustive()
    }
}

impl Gl {
    /// Wraps the SDL2 GL context that is current on this thread.
    ///
    /// Fails with [`GlError::ContextNotCurrent`] if `context` is not current,
    /// and with [`GlError::UnsupportedVersion`] if it is older than GL 3.3 /
    /// GLES 3.0.
    pub fn from_sdl(
        video: &sdl2::VideoSubsystem,
        context: &sdl2::video::GLContext,
    ) -> Result<Self, GlError> {
        if !context.is_current() {
            return Err(GlError::ContextNotCurrent);
        }
        // SAFETY: (current) `context` was just checked to be current on this
        // thread, and SDL_GL_GetProcAddress returns entry points valid for the
        // current context (or null, which glow treats as "not loaded").
        let raw = unsafe {
            glow::Context::from_loader_function(|name| video.gl_get_proc_address(name).cast())
        };
        Self::from_glow(raw)
    }

    fn from_glow(raw: glow::Context) -> Result<Self, GlError> {
        let caps = query_capabilities(&raw);
        if !caps.meets_minimum() {
            return Err(GlError::UnsupportedVersion {
                found: caps.version_string,
            });
        }
        tracing::info!(target: "sortie_gl", "context: {caps}");
        Ok(Self {
            inner: Rc::new(Inner {
                raw,
                caps,
                stats: Cell::new(DrawStats::default()),
                cache: StateCache::default(),
                texture_bytes: Cell::new(0),
            }),
        })
    }

    /// Capabilities of the running context.
    pub fn caps(&self) -> &Capabilities {
        &self.inner.caps
    }

    /// Returns the draw statistics accumulated since the last call and resets
    /// the counters. Call once per frame.
    pub fn take_stats(&self) -> DrawStats {
        self.inner.stats.replace(DrawStats::default())
    }

    /// Bytes of texture and render-target storage currently allocated
    /// (level 0 of live textures plus depth renderbuffers).
    pub fn texture_bytes(&self) -> usize {
        self.inner.texture_bytes.get()
    }

    /// Drains the GL error queue, returning the first error observed.
    ///
    /// GL errors are sticky flags, so this loops until `GL_NO_ERROR` (bounded,
    /// in case a broken driver never clears them).
    pub fn check_errors(&self, label: &str) -> Result<(), GlError> {
        let mut first = None;
        for _ in 0..16 {
            // SAFETY: (current) glGetError has no other preconditions.
            let code = unsafe { self.inner.raw.get_error() };
            if code == glow::NO_ERROR {
                break;
            }
            first.get_or_insert(code);
        }
        match first {
            None => Ok(()),
            Some(code) => Err(GlError::Driver {
                code,
                name: error_name(code),
                label: label.to_owned(),
            }),
        }
    }

    /// Blocks until all submitted GL commands have completed.
    ///
    /// Only for benchmarks and captures; never call on the frame hot path.
    pub fn finish(&self) {
        // SAFETY: (current) glFinish has no other preconditions.
        unsafe { self.inner.raw.finish() };
    }

    pub(crate) fn raw(&self) -> &glow::Context {
        &self.inner.raw
    }

    pub(crate) fn add_gpu_bytes(&self, bytes: usize) {
        let total = self.inner.texture_bytes.get() + bytes;
        self.inner.texture_bytes.set(total);
    }

    pub(crate) fn sub_gpu_bytes(&self, bytes: usize) {
        let total = self.inner.texture_bytes.get();
        self.inner.texture_bytes.set(total.saturating_sub(bytes));
    }

    pub(crate) fn add_stats(&self, draw_calls: u32, triangles: u64) {
        let mut s = self.inner.stats.get();
        s.draw_calls += draw_calls;
        s.triangles += triangles;
        self.inner.stats.set(s);
    }
}

fn query_capabilities(raw: &glow::Context) -> Capabilities {
    let version = raw.version();
    let api = if version.is_embedded {
        Api::Es
    } else {
        Api::Desktop
    };
    let extensions: std::collections::BTreeSet<String> =
        raw.supported_extensions().iter().cloned().collect();
    // SAFETY: (current) glGetString / glGetIntegerv with valid enums that
    // exist in both GL 3.1 and GLES 3.0.
    let (version_string, glsl_version_string, vendor, renderer, [max_texture_size, max_layers]) = unsafe {
        (
            raw.get_parameter_string(glow::VERSION),
            raw.get_parameter_string(glow::SHADING_LANGUAGE_VERSION),
            raw.get_parameter_string(glow::VENDOR),
            raw.get_parameter_string(glow::RENDERER),
            [glow::MAX_TEXTURE_SIZE, glow::MAX_ARRAY_TEXTURE_LAYERS]
                .map(|name| raw.get_parameter_i32(name)),
        )
    };
    let timer_query = TimerQuerySupport::detect(api, version.major, version.minor, &extensions);
    let anisotropic = extensions.contains("GL_EXT_texture_filter_anisotropic")
        || extensions.contains("GL_ARB_texture_filter_anisotropic");
    let max_anisotropy = if anisotropic {
        // SAFETY: (current) the enum is valid because the extension is
        // advertised.
        unsafe { raw.get_parameter_f32(glow::MAX_TEXTURE_MAX_ANISOTROPY_EXT) }.max(1.0)
    } else {
        1.0
    };
    Capabilities {
        api,
        major: version.major,
        minor: version.minor,
        software_renderer: caps::is_software_renderer(&renderer),
        version_string,
        glsl_version_string,
        vendor,
        renderer,
        extensions,
        max_texture_size: u32::try_from(max_texture_size).unwrap_or(0),
        max_array_layers: u32::try_from(max_layers).unwrap_or(0).max(256),
        max_anisotropy,
        timer_query,
    }
}
