//! `sortie-gl`: the thin, audited OpenGL layer.
//!
//! This is the **only** crate in Sortie that issues GL calls and the only
//! crate allowed to contain `unsafe` code. Everything above it (renderer,
//! UI, app) uses the safe types exported here.
//!
//! # Target API
//!
//! The default path targets the common subset of **desktop OpenGL 3.3** and
//! **OpenGL ES 3.0**. Shaders are written once in a GLSL ES 3.00 dialect
//! without a `#version` line; [`shader::ShaderDialect`] prepends the right
//! header for the running context. Optional higher-tier features (such as GPU
//! timer queries) are feature-detected in [`Capabilities`] and degrade to
//! "unavailable", never to an error.
//!
//! # Safety model
//!
//! A [`Gl`] value owns a `glow::Context` for one native GL context. It is
//! `!Send`/`!Sync` (it holds an `Rc`), so it and every resource created from
//! it stay on the thread whose context is current. Every resource keeps the
//! context alive through that `Rc` and deletes its GL object on drop, so
//! objects are never used after deletion and never deleted twice. Each
//! `unsafe` block carries a `SAFETY:` comment naming the invariant it relies
//! on; the shared invariants are:
//!
//! * **(current)** the context the `Gl` was created for is current on the
//!   calling thread. Guaranteed by construction ([`Gl::from_sdl`] checks it)
//!   and by `!Send`.
//! * **(owned)** GL object names passed to GL were created by this context
//!   and are still alive, which the RAII wrappers guarantee.
//! * **(sized)** slices passed for upload or readback are at least as large
//!   as the region GL reads or writes; checked before the call.

#![allow(unsafe_code)] // See the crate-level safety model above.
#![deny(unsafe_op_in_unsafe_fn)]

mod buffer;
mod caps;
mod color_target;
mod compressed;
mod context;
mod depth_target;
mod dlss;
pub use dlss::Dlss;
mod error;
mod lap_timer;
mod readback;
mod render_target;
pub mod shader;
mod state;
mod stats;
mod texture;
mod texture3d;
mod texture_array;
mod timer;
mod vertex_array;
mod window;

pub use buffer::{Buffer, BufferKind, BufferUsage};
pub use caps::{Api, Capabilities, TimerQuerySupport};
pub use color_target::ColorTarget;
pub use compressed::{CompressedFormat, CompressedTextureDesc};
pub use context::Gl;
pub use depth_target::DepthTarget;
pub use error::GlError;
pub use lap_timer::GpuLapTimer;
pub use readback::RgbaImage;
pub use render_target::{RenderTarget, TargetBinding};
pub use shader::{Program, ProgramDesc, ShaderDialect, Uniform};
pub use state::{BlendMode, CullMode, DepthMode, MAX_TEXTURE_UNITS, Viewport};
pub use stats::DrawStats;
pub use texture::{CUBE_FACES, CubeTarget, Filter, Texture2d, TextureDesc, TextureFormat, Wrap};
pub use texture_array::{TextureArray, TileArray, TileFormat};
pub use texture3d::Texture3d;
pub use timer::GpuTimer;
pub use vertex_array::{AttribKind, IndexType, VertexArray, VertexAttribute};
pub use window::{ApiRequest, GlWindow, WindowConfig, WindowError};
