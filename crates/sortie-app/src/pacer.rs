//! Holds the frame rate at a limit.

use std::time::{Duration, Instant};

/// Sleeping can overshoot by about this much, so the end of a wait spins.
const SPIN: Duration = Duration::from_micros(if cfg!(windows) { 1500 } else { 300 });

/// Spaces frames evenly. Call [`Pacer::wait`] just before reading the
/// controls, so the wait adds no delay between them and the picture.
#[derive(Debug, Default)]
pub struct Pacer {
    next: Option<Instant>,
}

impl Pacer {
    /// Waits until the next frame is due under `limit` frames per second and
    /// returns how long that took.
    pub fn wait(&mut self, limit: Option<u16>) -> Duration {
        let Some(limit) = limit.filter(|l| *l > 0) else {
            self.next = None;
            return Duration::ZERO;
        };
        let start = Instant::now();
        let due = self.due(start, Duration::from_secs(1) / u32::from(limit));
        loop {
            let left = due.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            } else if left > SPIN {
                std::thread::sleep(left - SPIN);
            } else {
                std::hint::spin_loop();
            }
        }
        start.elapsed()
    }

    /// When the frame that is ready at `now` should start. Frames follow a
    /// fixed grid, so a slightly late one does not delay the rest; after a
    /// long one the grid starts afresh instead of rushing to catch up.
    fn due(&mut self, now: Instant, period: Duration) -> Instant {
        let due = match self.next {
            Some(next) if now < next + period => next.min(now + period),
            _ => now,
        };
        self.next = Some(due + period);
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PERIOD: Duration = Duration::from_millis(20);

    #[test]
    fn frames_keep_to_an_even_grid() {
        let t0 = Instant::now();
        let mut p = Pacer::default();
        assert_eq!(p.due(t0, PERIOD), t0);
        // Ready early: wait. Ready 3 ms late: start at once, then rejoin.
        assert_eq!(p.due(t0 + PERIOD / 4, PERIOD), t0 + PERIOD);
        let late = t0 + PERIOD * 2 + Duration::from_millis(3);
        assert!(p.due(late, PERIOD) <= late);
        assert_eq!(p.due(late + PERIOD / 4, PERIOD), t0 + PERIOD * 3);
    }

    #[test]
    fn a_long_frame_is_not_made_up_for() {
        let t0 = Instant::now();
        let mut p = Pacer::default();
        p.due(t0, PERIOD);
        let after = t0 + PERIOD * 50;
        assert_eq!(p.due(after, PERIOD), after);
        assert_eq!(p.due(after, PERIOD), after + PERIOD);
    }

    #[test]
    fn a_raised_limit_takes_effect_at_once() {
        let t0 = Instant::now();
        let mut p = Pacer::default();
        p.due(t0, PERIOD * 10);
        assert_eq!(p.due(t0, PERIOD), t0 + PERIOD);
    }

    #[test]
    fn no_limit_does_not_wait() {
        assert_eq!(Pacer::default().wait(None), Duration::ZERO);
    }

    #[test]
    fn waiting_holds_the_rate() {
        let mut p = Pacer::default();
        let start = Instant::now();
        for _ in 0..11 {
            p.wait(Some(200));
        }
        // Ten 5 ms periods. Only the lower bound: a busy PC may run late.
        assert!(start.elapsed() >= Duration::from_micros(49_900));
    }
}
