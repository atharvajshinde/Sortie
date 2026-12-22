//! Fixed-function render state with a redundant-call cache.
//!
//! Every binding and state setter goes through [`StateCache`], which skips
//! GL calls that would not change anything and counts the ones that do
//! ([`crate::DrawStats::state_changes`]). Entries hold `None` while the
//! driver state is unknown (start-up, or after an operation that touched it
//! behind the cache's back), which forces the next set to reach GL.

use std::cell::Cell;

use glow::HasContext;

use crate::context::Gl;
use crate::error::{GlError, to_gl_i32};

/// Texture units tracked by the cache. GL 3.1 and GLES 3.0 both guarantee at
/// least 16 fragment texture units.
pub const MAX_TEXTURE_UNITS: u32 = 16;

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
    /// Additive glow (afterburner plumes, muzzle flashes): `src*a + dst`.
    Additive,
}

/// Depth test and write configuration (`GL_LEQUAL` when testing).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DepthMode {
    /// No depth test, no depth writes.
    Disabled,
    /// Test with `LEQUAL` and write depth (opaque geometry).
    TestAndWrite,
    /// Test with `LEQUAL` without writing (transparent geometry, sky).
    TestOnly,
}

/// Face culling. Front faces are counter-clockwise (GL default).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CullMode {
    /// Draw both faces.
    None,
    /// Cull back faces.
    Back,
    /// Cull front faces: volumes seen from inside.
    Front,
}

/// Cached texture binding for one unit: `(GL target, texture handle)`, or
/// `None` if unbound. Wrapped in an outer `Option` when the cache is unknown.
pub(crate) type TextureSlot = Cell<Option<Option<(u32, glow::Texture)>>>;

/// Cached driver state; `None` means unknown.
#[derive(Debug, Default)]
pub(crate) struct StateCache {
    pub(crate) blend: Cell<Option<BlendMode>>,
    pub(crate) depth: Cell<Option<DepthMode>>,
    pub(crate) cull: Cell<Option<CullMode>>,
    pub(crate) viewport: Cell<Option<Viewport>>,
    pub(crate) program: Cell<Option<Option<glow::Program>>>,
    pub(crate) vertex_array: Cell<Option<Option<glow::VertexArray>>>,
    pub(crate) framebuffer: Cell<Option<Option<glow::Framebuffer>>>,
    pub(crate) active_unit: Cell<Option<u32>>,
    /// Per unit: the bound texture and its target (`TEXTURE_2D` or
    /// `TEXTURE_CUBE_MAP`). Sortie binds at most one texture per unit.
    pub(crate) textures: [TextureSlot; MAX_TEXTURE_UNITS as usize],
}

/// Records `value` in `cell`; returns true when it differs from the cached
/// value (or the cache was unknown), i.e. when the GL call is needed.
pub(crate) fn update<T: PartialEq + Copy>(cell: &Cell<Option<T>>, value: T) -> bool {
    if cell.get() == Some(value) {
        false
    } else {
        cell.set(Some(value));
        true
    }
}

/// Forgets a cached binding if it names `object` (called when the object is
/// deleted, because GL may hand the same name to a new object).
pub(crate) fn forget<T: PartialEq + Copy>(cell: &Cell<Option<Option<T>>>, object: T) {
    if cell.get() == Some(Some(object)) {
        cell.set(None);
    }
}

impl Gl {
    fn count_state_change(&self) {
        let mut s = self.inner.stats.get();
        s.state_changes += 1;
        self.inner.stats.set(s);
    }

    /// Sets the viewport.
    pub fn set_viewport(&self, vp: Viewport) -> Result<(), GlError> {
        let x = to_gl_i32("viewport x", vp.x as usize)?;
        let y = to_gl_i32("viewport y", vp.y as usize)?;
        let w = to_gl_i32("viewport width", vp.width as usize)?;
        let h = to_gl_i32("viewport height", vp.height as usize)?;
        if update(&self.inner.cache.viewport, vp) {
            // SAFETY: (current) non-negative extents, validated above.
            unsafe { self.raw().viewport(x, y, w, h) };
            self.count_state_change();
        }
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
        // The depth-write flag was changed behind the cache.
        self.inner.cache.depth.set(None);
    }

    /// Sets the blend mode.
    pub fn set_blend(&self, mode: BlendMode) {
        if !update(&self.inner.cache.blend, mode) {
            return;
        }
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
                BlendMode::Additive => {
                    self.raw().enable(glow::BLEND);
                    self.raw().blend_func_separate(
                        glow::SRC_ALPHA,
                        glow::ONE,
                        glow::ZERO,
                        glow::ONE,
                    );
                }
            }
        }
        self.count_state_change();
    }

    /// Sets depth testing and writing.
    pub fn set_depth(&self, mode: DepthMode) {
        if !update(&self.inner.cache.depth, mode) {
            return;
        }
        // SAFETY: (current) plain state calls with valid enums.
        unsafe {
            match mode {
                DepthMode::Disabled => {
                    self.raw().disable(glow::DEPTH_TEST);
                    self.raw().depth_mask(false);
                }
                DepthMode::TestAndWrite | DepthMode::TestOnly => {
                    self.raw().enable(glow::DEPTH_TEST);
                    self.raw().depth_func(glow::LEQUAL);
                    self.raw().depth_mask(mode == DepthMode::TestAndWrite);
                }
            }
        }
        self.count_state_change();
    }

    /// Sets face culling.
    pub fn set_cull(&self, mode: CullMode) {
        if !update(&self.inner.cache.cull, mode) {
            return;
        }
        // SAFETY: (current) plain state calls with valid enums.
        unsafe {
            match mode {
                CullMode::None => self.raw().disable(glow::CULL_FACE),
                CullMode::Back => {
                    self.raw().enable(glow::CULL_FACE);
                    self.raw().cull_face(glow::BACK);
                    self.raw().front_face(glow::CCW);
                }
                CullMode::Front => {
                    self.raw().enable(glow::CULL_FACE);
                    self.raw().cull_face(glow::FRONT);
                    self.raw().front_face(glow::CCW);
                }
            }
        }
        self.count_state_change();
    }

    pub(crate) fn bind_program_raw(&self, program: Option<glow::Program>) {
        if update(&self.inner.cache.program, program) {
            // SAFETY: (current) (owned) callers pass live programs or None.
            unsafe { self.raw().use_program(program) };
            self.count_state_change();
        }
    }

    pub(crate) fn bind_vertex_array_raw(&self, vao: Option<glow::VertexArray>) {
        if update(&self.inner.cache.vertex_array, vao) {
            // SAFETY: (current) (owned) callers pass live VAOs or None.
            unsafe { self.raw().bind_vertex_array(vao) };
            self.count_state_change();
        }
    }

    pub(crate) fn bind_framebuffer_raw(&self, fbo: Option<glow::Framebuffer>) {
        if update(&self.inner.cache.framebuffer, fbo) {
            // SAFETY: (current) (owned) callers pass live framebuffers or None.
            unsafe { self.raw().bind_framebuffer(glow::FRAMEBUFFER, fbo) };
            self.count_state_change();
        }
    }

    /// Binds `texture` (a `target` texture, `TEXTURE_2D` or
    /// `TEXTURE_CUBE_MAP`) to `unit`; units beyond [`MAX_TEXTURE_UNITS`]
    /// are rejected. A different-target texture already on the unit is
    /// unbound first, so every unit has at most one texture bound.
    pub(crate) fn bind_texture_raw(
        &self,
        unit: u32,
        target: u32,
        texture: glow::Texture,
    ) -> Result<(), GlError> {
        let slot = self
            .inner
            .cache
            .textures
            .get(unit as usize)
            .ok_or(GlError::OutOfRange {
                what: "texture unit",
                value: u64::from(unit),
            })?;
        let current = slot.get();
        if current == Some(Some((target, texture))) {
            return Ok(());
        }
        if update(&self.inner.cache.active_unit, unit) {
            // SAFETY: (current) unit < MAX_TEXTURE_UNITS, which GL guarantees.
            unsafe { self.raw().active_texture(glow::TEXTURE0 + unit) };
        }
        match current {
            Some(Some((old_target, _))) if old_target != target => {
                // SAFETY: (current) unbinding has no preconditions.
                unsafe { self.raw().bind_texture(old_target, None) };
            }
            // Unknown: clear the other targets so no stale binding lingers.
            None => {
                for other in [glow::TEXTURE_2D, glow::TEXTURE_CUBE_MAP, glow::TEXTURE_3D] {
                    if other != target {
                        // SAFETY: (current) unbinding has no preconditions.
                        unsafe { self.raw().bind_texture(other, None) };
                    }
                }
            }
            _ => {}
        }
        // SAFETY: (current) (owned) callers pass live textures of `target`.
        unsafe { self.raw().bind_texture(target, Some(texture)) };
        slot.set(Some(Some((target, texture))));
        self.count_state_change();
        Ok(())
    }

    /// Forgets every cached unit binding of `texture` (it is being deleted).
    pub(crate) fn forget_texture(&self, texture: glow::Texture) {
        for slot in &self.inner.cache.textures {
            if let Some(Some((_, t))) = slot.get()
                && t == texture
            {
                slot.set(None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_reports_changes_only() {
        let cell = Cell::new(None);
        assert!(update(&cell, BlendMode::Opaque), "unknown -> known");
        assert!(!update(&cell, BlendMode::Opaque), "same value");
        assert!(update(&cell, BlendMode::Alpha), "new value");
        assert_eq!(cell.get(), Some(BlendMode::Alpha));
    }

    #[test]
    fn forget_clears_only_matching_binding() {
        let cell: Cell<Option<Option<u32>>> = Cell::new(Some(Some(7)));
        forget(&cell, 3);
        assert_eq!(cell.get(), Some(Some(7)));
        forget(&cell, 7);
        assert_eq!(cell.get(), None);
        // An explicitly unbound slot stays known.
        let unbound: Cell<Option<Option<u32>>> = Cell::new(Some(None));
        forget(&unbound, 7);
        assert_eq!(unbound.get(), Some(None));
    }
}
