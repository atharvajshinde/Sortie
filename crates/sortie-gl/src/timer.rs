//! GPU frame timing with `GL_TIME_ELAPSED` queries.
//!
//! Results arrive a few frames late. A small ring of query objects is used and
//! results are only read once `GL_QUERY_RESULT_AVAILABLE` says so, so timing
//! never stalls the pipeline.

use std::time::Duration;

use glow::HasContext;

use crate::caps::TimerQuerySupport;
use crate::context::Gl;
use crate::error::GlError;

/// `GL_GPU_DISJOINT_EXT` from `EXT_disjoint_timer_query` (not in glow's list).
pub(crate) const GPU_DISJOINT_EXT: u32 = 0x8FBB;

/// Number of queries in flight; enough to cover typical driver latency.
const RING: usize = 4;

/// Results longer than this are driver garbage (Mesa llvmpipe, for one,
/// returns a raw timestamp for a query begun before its first scene) and are
/// discarded. A real frame never takes a second of GPU time.
pub(crate) const MAX_PLAUSIBLE_NS: u64 = 1_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Idle,
    Running,
    Pending,
}

/// Measures GPU time between [`GpuTimer::begin`] and [`GpuTimer::end`].
///
/// Only one timer may be running at a time (a GL rule for each query target).
#[derive(Debug)]
pub struct GpuTimer {
    gl: Gl,
    kind: TimerQuerySupport,
    queries: [glow::Query; RING],
    slots: [Slot; RING],
    /// Ring index of the next query to start.
    next: usize,
    /// Ring index of the query currently running, if any.
    running: Option<usize>,
    latest: Option<Duration>,
}

impl Gl {
    /// Creates a GPU timer, or `Ok(None)` if the context has no timer queries.
    pub fn create_gpu_timer(&self) -> Result<Option<GpuTimer>, GlError> {
        let kind = self.caps().timer_query;
        if kind == TimerQuerySupport::None {
            return Ok(None);
        }
        let mut queries = Vec::with_capacity(RING);
        for _ in 0..RING {
            // SAFETY: (current) creating a query name has no other preconditions.
            match unsafe { self.raw().create_query() } {
                Ok(q) => queries.push(q),
                Err(message) => {
                    for q in queries {
                        // SAFETY: (current) (owned) `q` was created just above.
                        unsafe { self.raw().delete_query(q) };
                    }
                    return Err(GlError::Create {
                        kind: "timer query",
                        message,
                    });
                }
            }
        }
        let queries: [glow::Query; RING] = match queries.try_into() {
            Ok(q) => q,
            Err(_) => {
                return Err(GlError::Create {
                    kind: "timer query",
                    message: "ring size mismatch".to_owned(),
                });
            }
        };
        Ok(Some(GpuTimer {
            gl: self.clone(),
            kind,
            queries,
            slots: [Slot::Idle; RING],
            next: 0,
            running: None,
            latest: None,
        }))
    }
}

impl GpuTimer {
    /// Starts timing. If the next query in the ring is still waiting for its
    /// result, this frame is skipped rather than stalling.
    pub fn begin(&mut self) {
        if self.running.is_some() {
            return;
        }
        self.collect();
        let i = self.next;
        if self.slots[i] != Slot::Idle {
            return;
        }
        if self.kind == TimerQuerySupport::DisjointExt {
            // Reading GPU_DISJOINT clears it, so a disjoint event that happened
            // before this query starts does not invalidate it.
            // SAFETY: (current) valid enum under EXT_disjoint_timer_query,
            // which `kind` proves is present.
            unsafe { self.gl.raw().get_parameter_i32(GPU_DISJOINT_EXT) };
        }
        // SAFETY: (current) (owned) query `i` is idle (not running or pending)
        // and no other TIME_ELAPSED query is running (`self.running` is None,
        // and only one GpuTimer is used per context by convention; a second
        // running timer would only raise GL_INVALID_OPERATION).
        unsafe {
            self.gl
                .raw()
                .begin_query(glow::TIME_ELAPSED, self.queries[i])
        };
        self.slots[i] = Slot::Running;
        self.running = Some(i);
    }

    /// Stops timing the current interval.
    pub fn end(&mut self) {
        let Some(i) = self.running.take() else {
            return;
        };
        // SAFETY: (current) a TIME_ELAPSED query is running (slot `i`).
        unsafe { self.gl.raw().end_query(glow::TIME_ELAPSED) };
        self.slots[i] = Slot::Pending;
        self.next = (i + 1) % RING;
    }

    /// Reads every finished query without blocking.
    pub fn collect(&mut self) {
        let gl = self.gl.raw();
        let mut disjoint_checked = false;
        let mut disjoint = false;
        // Oldest first: starting at `next` walks the ring in issue order.
        for k in 0..RING {
            let i = (self.next + k) % RING;
            if self.slots[i] != Slot::Pending {
                continue;
            }
            let q = self.queries[i];
            // SAFETY: (current) (owned) query `i` has ended (Pending), so
            // querying availability and result is valid.
            let available =
                unsafe { gl.get_query_parameter_u32(q, glow::QUERY_RESULT_AVAILABLE) } != 0;
            if !available {
                continue;
            }
            if self.kind == TimerQuerySupport::DisjointExt && !disjoint_checked {
                // SAFETY: (current) valid enum under EXT_disjoint_timer_query.
                disjoint = unsafe { gl.get_parameter_i32(GPU_DISJOINT_EXT) } != 0;
                disjoint_checked = true;
            }
            // SAFETY: as above; the result is available so this cannot block.
            let ns = unsafe { gl.get_query_parameter_u64(q, glow::QUERY_RESULT) };
            if ns > MAX_PLAUSIBLE_NS {
                tracing::debug!(target: "sortie_gl", "discarding implausible GPU timer result of {ns} ns");
            } else if !disjoint {
                self.latest = Some(Duration::from_nanos(ns));
            }
            self.slots[i] = Slot::Idle;
        }
    }

    /// The most recent completed measurement.
    pub fn latest(&self) -> Option<Duration> {
        self.latest
    }
}

impl Drop for GpuTimer {
    fn drop(&mut self) {
        if self.running.is_some() {
            self.end();
        }
        for q in self.queries {
            // SAFETY: (current) (owned) each query is live, none is running,
            // and they are deleted exactly once.
            unsafe { self.gl.raw().delete_query(q) };
        }
    }
}
