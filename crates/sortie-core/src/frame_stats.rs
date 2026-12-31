//! Rolling frame-time history used by the profiler overlay and benchmarks.

use std::time::Duration;

/// A fixed-capacity ring buffer of frame durations with summary statistics.
///
/// Pushing never allocates once constructed, so it is safe to use on the
/// per-frame hot path. Percentile queries reuse an internal scratch buffer.
#[derive(Debug, Clone)]
pub struct FrameTimeHistory {
    samples: Vec<Duration>,
    /// Index the next sample will be written to.
    head: usize,
    /// Number of valid samples (saturates at capacity).
    len: usize,
    scratch: Vec<Duration>,
}

impl FrameTimeHistory {
    /// Creates an empty history holding at most `capacity` samples.
    ///
    /// A zero capacity is rounded up to one so the history is always usable.
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            samples: vec![Duration::ZERO; capacity],
            head: 0,
            len: 0,
            scratch: Vec::with_capacity(capacity),
        }
    }

    /// Maximum number of samples retained.
    pub fn capacity(&self) -> usize {
        self.samples.len()
    }

    /// Number of samples currently stored.
    pub fn len(&self) -> usize {
        self.len
    }

    /// True when no samples have been pushed yet.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Records one sample, overwriting the oldest once full.
    pub fn push(&mut self, sample: Duration) {
        self.samples[self.head] = sample;
        self.head = (self.head + 1) % self.samples.len();
        self.len = (self.len + 1).min(self.samples.len());
    }

    /// Removes every sample.
    pub fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    /// The most recently pushed sample.
    pub fn latest(&self) -> Option<Duration> {
        if self.len == 0 {
            return None;
        }
        let cap = self.samples.len();
        Some(self.samples[(self.head + cap - 1) % cap])
    }

    /// Samples in chronological order, oldest first.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = Duration> + '_ {
        let cap = self.samples.len();
        let start = (self.head + cap - self.len) % cap;
        (0..self.len).map(move |i| self.samples[(start + i) % cap])
    }

    /// Arithmetic mean of the stored samples.
    pub fn mean(&self) -> Option<Duration> {
        if self.len == 0 {
            return None;
        }
        let total: Duration = self.iter().sum();
        // `len` is bounded by the capacity, which is a small vector length,
        // so it always fits in a u32.
        let count = u32::try_from(self.len).unwrap_or(u32::MAX);
        Some(total / count)
    }

    /// Largest stored sample.
    pub fn max(&self) -> Option<Duration> {
        self.iter().max()
    }

    /// Smallest stored sample.
    pub fn min(&self) -> Option<Duration> {
        self.iter().min()
    }

    /// Nearest-rank percentile, `p` in `0.0..=100.0` (clamped).
    ///
    /// Uses the nearest-rank definition: the smallest sample such that at
    /// least `p` percent of samples are less than or equal to it.
    pub fn percentile(&mut self, p: f64) -> Option<Duration> {
        if self.len == 0 {
            return None;
        }
        let p = p.clamp(0.0, 100.0);
        self.scratch.clear();
        let cap = self.samples.len();
        let start = (self.head + cap - self.len) % cap;
        self.scratch
            .extend((0..self.len).map(|i| self.samples[(start + i) % cap]));
        self.scratch.sort_unstable();
        // Nearest rank: ceil(p/100 * n), 1-based, at least 1.
        let n = self.len as f64;
        let rank = ((p / 100.0) * n).ceil().max(1.0) as usize;
        Some(self.scratch[rank.min(self.len) - 1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    #[test]
    fn empty_history_reports_nothing() {
        let mut h = FrameTimeHistory::new(4);
        assert!(h.is_empty());
        assert_eq!(h.latest(), None);
        assert_eq!(h.mean(), None);
        assert_eq!(h.max(), None);
        assert_eq!(h.percentile(99.0), None);
        assert_eq!(h.iter().count(), 0);
    }

    #[test]
    fn zero_capacity_is_rounded_up() {
        let mut h = FrameTimeHistory::new(0);
        assert_eq!(h.capacity(), 1);
        h.push(ms(3));
        h.push(ms(5));
        assert_eq!(h.len(), 1);
        assert_eq!(h.latest(), Some(ms(5)));
    }

    #[test]
    fn wraps_and_keeps_chronological_order() {
        let mut h = FrameTimeHistory::new(3);
        for v in 1..=5 {
            h.push(ms(v));
        }
        assert_eq!(h.len(), 3);
        assert_eq!(h.iter().collect::<Vec<_>>(), vec![ms(3), ms(4), ms(5)]);
        assert_eq!(h.latest(), Some(ms(5)));
        assert_eq!(h.min(), Some(ms(3)));
        assert_eq!(h.max(), Some(ms(5)));
        assert_eq!(h.mean(), Some(ms(4)));
    }

    #[test]
    fn nearest_rank_percentiles() {
        let mut h = FrameTimeHistory::new(100);
        for v in 1..=100 {
            h.push(ms(v));
        }
        assert_eq!(h.percentile(0.0), Some(ms(1)));
        assert_eq!(h.percentile(50.0), Some(ms(50)));
        assert_eq!(h.percentile(99.0), Some(ms(99)));
        assert_eq!(h.percentile(100.0), Some(ms(100)));
        assert_eq!(h.percentile(250.0), Some(ms(100)));
    }

    #[test]
    fn percentile_ignores_overwritten_samples() {
        let mut h = FrameTimeHistory::new(2);
        h.push(ms(1000));
        h.push(ms(2));
        h.push(ms(4));
        assert_eq!(h.percentile(100.0), Some(ms(4)));
        assert_eq!(h.percentile(1.0), Some(ms(2)));
    }

    #[test]
    fn clear_resets() {
        let mut h = FrameTimeHistory::new(2);
        h.push(ms(1));
        h.clear();
        assert!(h.is_empty());
        assert_eq!(h.latest(), None);
    }
}
