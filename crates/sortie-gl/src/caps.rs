//! Capability detection for the running GL context.

use std::collections::BTreeSet;
use std::fmt;

/// Which OpenGL API family the context belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Api {
    /// Desktop OpenGL (core or compatibility).
    Desktop,
    /// OpenGL ES.
    Es,
}

/// How (and whether) GPU timer queries are available.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TimerQuerySupport {
    /// No timer queries; GPU time is reported as unavailable.
    None,
    /// `GL_TIME_ELAPSED` from desktop GL 3.3 or `ARB_timer_query`.
    Core,
    /// `GL_TIME_ELAPSED_EXT` from `EXT_disjoint_timer_query` on GLES; results
    /// must be discarded whenever `GL_GPU_DISJOINT_EXT` is set.
    DisjointExt,
}

impl TimerQuerySupport {
    /// Decides timer-query support from the API version and extension list.
    pub fn detect(api: Api, major: u32, minor: u32, extensions: &BTreeSet<String>) -> Self {
        match api {
            Api::Desktop => {
                if (major, minor) >= (3, 3) || extensions.contains("GL_ARB_timer_query") {
                    Self::Core
                } else {
                    Self::None
                }
            }
            Api::Es => {
                if extensions.contains("GL_EXT_disjoint_timer_query")
                    || extensions.contains("GL_EXT_disjoint_timer_query_webgl2")
                {
                    Self::DisjointExt
                } else {
                    Self::None
                }
            }
        }
    }
}

/// Facts about the running GL context, gathered once at start-up.
#[derive(Debug, Clone)]
pub struct Capabilities {
    /// API family.
    pub api: Api,
    /// Context major version.
    pub major: u32,
    /// Context minor version.
    pub minor: u32,
    /// Raw `GL_VERSION`.
    pub version_string: String,
    /// Raw `GL_SHADING_LANGUAGE_VERSION`.
    pub glsl_version_string: String,
    /// Raw `GL_VENDOR`.
    pub vendor: String,
    /// Raw `GL_RENDERER`.
    pub renderer: String,
    /// All advertised extensions, sorted.
    pub extensions: BTreeSet<String>,
    /// `GL_MAX_TEXTURE_SIZE` in texels.
    pub max_texture_size: u32,
    /// `GL_MAX_ARRAY_TEXTURE_LAYERS`; at least 256.
    pub max_array_layers: u32,
    /// Largest anisotropic filtering ratio, 1.0 when
    /// `EXT/ARB_texture_filter_anisotropic` is unavailable.
    pub max_anisotropy: f32,
    /// GPU timer-query support.
    pub timer_query: TimerQuerySupport,
    /// True for CPU rasterisers (llvmpipe, softpipe, SwiftShader...).
    pub software_renderer: bool,
}

impl Capabilities {
    /// True when the context meets Sortie's minimum (GL 3.3 / GLES 3.0).
    pub fn meets_minimum(&self) -> bool {
        meets_minimum(self.api, self.major, self.minor)
    }

    /// Whether `glTexStorage3D` exists.
    pub fn has_texture_storage(&self) -> bool {
        self.api == Api::Es
            || (self.major, self.minor) >= (4, 2)
            || self.extensions.contains("GL_ARB_texture_storage")
    }

    /// Short human-readable API label, e.g. `GL 4.6` or `GLES 3.2`.
    pub fn api_label(&self) -> String {
        let family = match self.api {
            Api::Desktop => "GL",
            Api::Es => "GLES",
        };
        format!("{family} {}.{}", self.major, self.minor)
    }
}

impl fmt::Display for Capabilities {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} on {} ({}), GLSL {}, {} extensions, max texture {}, timer queries {:?}{}",
            self.api_label(),
            self.renderer,
            self.vendor,
            self.glsl_version_string,
            self.extensions.len(),
            self.max_texture_size,
            self.timer_query,
            if self.software_renderer {
                ", software renderer"
            } else {
                ""
            }
        )
    }
}

/// Minimum-version rule shared by [`Capabilities::meets_minimum`] and tests.
pub(crate) fn meets_minimum(api: Api, major: u32, minor: u32) -> bool {
    match api {
        Api::Desktop => (major, minor) >= (3, 3),
        Api::Es => (major, minor) >= (3, 0),
    }
}

/// Recognises CPU rasterisers from the `GL_RENDERER` string.
pub(crate) fn is_software_renderer(renderer: &str) -> bool {
    let r = renderer.to_ascii_lowercase();
    [
        "llvmpipe",
        "softpipe",
        "swrast",
        "swiftshader",
        "software rasterizer",
    ]
    .iter()
    .any(|needle| r.contains(needle))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exts(list: &[&str]) -> BTreeSet<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn minimum_versions() {
        assert!(!meets_minimum(Api::Desktop, 3, 2));
        assert!(meets_minimum(Api::Desktop, 3, 3));
        assert!(meets_minimum(Api::Desktop, 4, 6));
        assert!(!meets_minimum(Api::Es, 2, 0));
        assert!(meets_minimum(Api::Es, 3, 0));
        assert!(meets_minimum(Api::Es, 3, 2));
    }

    #[test]
    fn timer_query_detection() {
        let none = exts(&[]);
        assert_eq!(
            TimerQuerySupport::detect(Api::Desktop, 3, 1, &none),
            TimerQuerySupport::None
        );
        assert_eq!(
            TimerQuerySupport::detect(Api::Desktop, 3, 1, &exts(&["GL_ARB_timer_query"])),
            TimerQuerySupport::Core
        );
        assert_eq!(
            TimerQuerySupport::detect(Api::Desktop, 3, 3, &none),
            TimerQuerySupport::Core
        );
        assert_eq!(
            TimerQuerySupport::detect(Api::Es, 3, 2, &none),
            TimerQuerySupport::None
        );
        assert_eq!(
            TimerQuerySupport::detect(Api::Es, 3, 0, &exts(&["GL_EXT_disjoint_timer_query"])),
            TimerQuerySupport::DisjointExt
        );
        // The desktop extension does not count on ES and vice versa.
        assert_eq!(
            TimerQuerySupport::detect(Api::Es, 3, 0, &exts(&["GL_ARB_timer_query"])),
            TimerQuerySupport::None
        );
    }

    #[test]
    fn software_renderer_detection() {
        assert!(is_software_renderer("llvmpipe (LLVM 23.1.5, 256 bits)"));
        assert!(is_software_renderer("softpipe"));
        assert!(is_software_renderer("Google SwiftShader"));
        assert!(!is_software_renderer(
            "Mesa Intel(R) Iris(R) Xe Graphics (ADL GT2)"
        ));
        assert!(!is_software_renderer("V3D 7.1"));
    }
}
