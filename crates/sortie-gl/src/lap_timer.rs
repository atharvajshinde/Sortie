//! GPU time of consecutive parts of a frame.
//!
//! `GL_TIME_ELAPSED` queries may not nest, so each part ends the query of the
//! part before it. Results are read some frames later, once all of a frame's
//! queries are ready, so measuring never waits for the GPU.

use std::time::Duration;

use glow::HasContext;

use crate::caps::TimerQuerySupport;
use crate::context::Gl;
use crate::timer::{GPU_DISJOINT_EXT, MAX_PLAUSIBLE_NS};

/// Frames in flight; a frame that finds none free is not measured.
const RING: usize = 4;
/// Most parts in one frame. Further ones are not measured.
const MAX_LAPS: usize = 48;

#[derive(Debug, Default)]
struct LapFrame {
    /// Created when first needed, then reused.
    queries: Vec<glow::Query>,
    /// What each used query measured.
    tags: Vec<u8>,
    id: u64,
    pending: bool,
}

/// Times consecutive parts of a frame. Must not run at the same time as a
/// [`crate::GpuTimer`]: both use the one query target there is.
#[derive(Debug)]
pub struct GpuLapTimer {
    gl: Gl,
    kind: TimerQuerySupport,
    frames: [LapFrame; RING],
    next: usize,
    /// Between `begin` and `end`.
    open: bool,
    /// A query is running.
    running: bool,
}

impl Gl {
    /// Creates a lap timer, or `None` if the context has no timer queries.
    pub fn create_gpu_lap_timer(&self) -> Option<GpuLapTimer> {
        let kind = self.caps().timer_query;
        (kind != TimerQuerySupport::None).then(|| GpuLapTimer {
            gl: self.clone(),
            kind,
            frames: Default::default(),
            next: 0,
            open: false,
            running: false,
        })
    }
}

impl GpuLapTimer {
    /// Opens frame `id`. Nothing is measured until the first [`Self::lap`].
    pub fn begin(&mut self, id: u64) {
        if self.open || self.frames[self.next].pending {
            return;
        }
        if self.kind == TimerQuerySupport::DisjointExt {
            // Reading the flag clears what happened before this frame.
            // SAFETY: (current) valid enum under EXT_disjoint_timer_query,
            // which `kind` proves is present.
            unsafe { self.gl.raw().get_parameter_i32(GPU_DISJOINT_EXT) };
        }
        let f = &mut self.frames[self.next];
        f.tags.clear();
        f.id = id;
        self.open = true;
    }

    /// Ends the part before and starts one called `tag`.
    pub fn lap(&mut self, tag: u8) {
        if !self.open {
            return;
        }
        self.stop();
        let f = &mut self.frames[self.next];
        let i = f.tags.len();
        if i >= MAX_LAPS {
            return;
        }
        if i == f.queries.len() {
            // SAFETY: (current) creating a query has no other preconditions.
            match unsafe { self.gl.raw().create_query() } {
                Ok(q) => f.queries.push(q),
                Err(message) => {
                    tracing::warn!(target: "sortie_gl", "cannot create a timer query: {message}");
                    return;
                }
            }
        }
        // SAFETY: (current) (owned) query `i` is idle, and no other
        // TIME_ELAPSED query is running: `stop` ended ours, and a `GpuTimer`
        // must not run now (that would only raise GL_INVALID_OPERATION).
        unsafe { self.gl.raw().begin_query(glow::TIME_ELAPSED, f.queries[i]) };
        f.tags.push(tag);
        self.running = true;
    }

    fn stop(&mut self) {
        if std::mem::take(&mut self.running) {
            // SAFETY: (current) a TIME_ELAPSED query of ours is running.
            unsafe { self.gl.raw().end_query(glow::TIME_ELAPSED) };
        }
    }

    /// Ends the last part and closes the frame.
    pub fn end(&mut self) {
        if !std::mem::take(&mut self.open) {
            return;
        }
        self.stop();
        let f = &mut self.frames[self.next];
        f.pending = !f.tags.is_empty();
        self.next = (self.next + 1) % RING;
    }

    /// Hands over every finished frame, oldest first, as its id and the time
    /// of each part. Never waits. A tag used twice comes twice.
    pub fn collect(&mut self, mut done: impl FnMut(u64, &[(u8, Duration)])) {
        let gl = self.gl.raw();
        for k in 0..RING {
            let f = &mut self.frames[(self.next + k) % RING];
            if !f.pending {
                continue;
            }
            let used = &f.queries[..f.tags.len()];
            // SAFETY: (current) (owned) every used query of a pending frame
            // has ended, so asking for its availability is valid.
            let ready = used.iter().all(|q| unsafe {
                gl.get_query_parameter_u32(*q, glow::QUERY_RESULT_AVAILABLE) != 0
            });
            if !ready {
                continue;
            }
            f.pending = false;
            // SAFETY: (current) valid enum under EXT_disjoint_timer_query.
            let disjoint = self.kind == TimerQuerySupport::DisjointExt
                && unsafe { gl.get_parameter_i32(GPU_DISJOINT_EXT) } != 0;
            let laps: Vec<(u8, Duration)> = f
                .tags
                .iter()
                .zip(used)
                .map(|(tag, q)| {
                    // SAFETY: as above; the result is there, so this does
                    // not block.
                    let ns = unsafe { gl.get_query_parameter_u64(*q, glow::QUERY_RESULT) };
                    (*tag, Duration::from_nanos(ns))
                })
                .collect();
            let plausible = laps
                .iter()
                .all(|(_, d)| d.as_nanos() <= u128::from(MAX_PLAUSIBLE_NS));
            if plausible && !disjoint {
                done(f.id, &laps);
            }
        }
    }
}

impl Drop for GpuLapTimer {
    fn drop(&mut self) {
        self.stop();
        for q in self.frames.iter().flat_map(|f| &f.queries) {
            // SAFETY: (current) (owned) each query is live, none is running,
            // and they are deleted exactly once.
            unsafe { self.gl.raw().delete_query(*q) };
        }
    }
}
