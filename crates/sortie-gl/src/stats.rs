//! Per-frame draw statistics gathered by the GL layer.

/// Counters accumulated by every draw call issued through [`crate::Gl`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DrawStats {
    /// Number of `glDraw*` calls.
    pub draw_calls: u32,
    /// Number of triangles submitted.
    pub triangles: u64,
    /// GL state changes and bindings that reached the driver (redundant ones
    /// are filtered out by the state cache).
    pub state_changes: u32,
}
