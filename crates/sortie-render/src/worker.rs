//! Work on other threads, polled by the frame loop: one piece ([`Job`]) or a
//! stream of small ones ([`Pool`]).

use std::collections::HashSet;
use std::hash::Hash;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};

/// Work in progress. Dropping it lets the thread finish unheard.
#[derive(Debug)]
pub struct Job<T>(Receiver<T>);

/// What [`Job::poll`] found.
#[derive(Debug, PartialEq, Eq)]
pub enum Progress<T> {
    Running,
    Done(T),
    /// The thread could not start or gave up.
    Failed,
}

impl<T: Send + 'static> Job<T> {
    /// Starts `work`. One thread, so a small machine keeps its other cores
    /// for the frame.
    pub fn start(work: impl FnOnce() -> T + Send + 'static) -> Self {
        let (send, receive) = channel();
        let spawned = std::thread::Builder::new()
            .name("sky-worker".to_owned())
            .spawn(move || {
                // Nobody listens once the job is dropped, which is fine.
                let _ = send.send(work());
            });
        if let Err(e) = spawned {
            tracing::warn!("cannot start a sky worker: {e}");
        }
        Self(receive)
    }

    /// Looks for the result; with `wait`, until there is one.
    pub fn poll(&self, wait: bool) -> Progress<T> {
        if wait {
            return self.0.recv().map_or(Progress::Failed, Progress::Done);
        }
        match self.0.try_recv() {
            Ok(v) => Progress::Done(v),
            Err(TryRecvError::Empty) => Progress::Running,
            Err(TryRecvError::Disconnected) => Progress::Failed,
        }
    }
}

/// A few threads that make things to order: tiles of ground, trees, plants.
/// They stop when the pool is dropped.
#[derive(Debug)]
pub struct Pool<K, V> {
    ask: Sender<(u64, K)>,
    done: Receiver<(u64, K, V)>,
    waiting: HashSet<K>,
    /// Counts [`Self::forget`]; orders of an earlier round are void.
    round: Arc<AtomicU64>,
}

impl<K: Copy + Eq + Hash + Send + 'static, V: Send + 'static> Pool<K, V> {
    /// Starts `threads` that answer orders with `make`.
    pub fn new(name: &str, threads: usize, make: impl Fn(K) -> V + Clone + Send + 'static) -> Self {
        let (ask, asked) = channel::<(u64, K)>();
        let (finished, done) = channel();
        let asked = Arc::new(Mutex::new(asked));
        let round = Arc::new(AtomicU64::new(0));
        for _ in 0..threads {
            let (asked, finished, make) = (asked.clone(), finished.clone(), make.clone());
            let round = round.clone();
            let spawned = std::thread::Builder::new()
                .name(name.to_owned())
                .spawn(move || {
                    loop {
                        // Only the wait for an order holds the lock.
                        let Ok(Ok((of, key))) = asked.lock().map(|a| a.recv()) else {
                            return;
                        };
                        if of != round.load(Ordering::Relaxed) {
                            continue;
                        }
                        if finished.send((of, key, make(key))).is_err() {
                            return;
                        }
                    }
                });
            if let Err(e) = spawned {
                tracing::warn!("cannot start {name}: {e}");
            }
        }
        Self {
            ask,
            done,
            waiting: HashSet::new(),
            round,
        }
    }

    /// Orders `key` unless that is on its way already.
    pub fn order(&mut self, key: K) {
        let round = self.round.load(Ordering::Relaxed);
        if self.waiting.insert(key) && self.ask.send((round, key)).is_err() {
            self.waiting.clear();
        }
    }

    /// Drops every order that is on its way, for a camera that has gone
    /// elsewhere: what it needs there comes first.
    pub fn forget(&mut self) {
        self.waiting.clear();
        self.round.fetch_add(1, Ordering::Relaxed);
    }

    /// Orders on their way.
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    /// Whether `key` is on its way.
    pub fn is_waiting(&self, key: &K) -> bool {
        self.waiting.contains(key)
    }

    /// The next finished piece; with `wait`, stops for it if any is due.
    pub fn take(&mut self, wait: bool) -> Option<(K, V)> {
        let round = self.round.load(Ordering::Relaxed);
        while !self.waiting.is_empty() {
            let next = if wait {
                self.done.recv().ok()
            } else {
                self.done.try_recv().ok()
            };
            match next {
                Some((of, key, made)) if of == round => {
                    self.waiting.remove(&key);
                    return Some((key, made));
                }
                // Of an order that was forgotten.
                Some(_) => {}
                None => {
                    if wait {
                        // Every thread has gone.
                        self.waiting.clear();
                    }
                    return None;
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delivers_once_and_reports_failure() {
        let job = Job::start(|| 7);
        assert_eq!(job.poll(true), Progress::Done(7));
        assert_eq!(job.poll(true), Progress::Failed);
        let (send, receive) = channel();
        let job = Job(receive);
        assert_eq!(job.poll(false), Progress::Running);
        send.send(1).expect("listening");
        assert_eq!(job.poll(false), Progress::Done(1));
    }

    #[test]
    fn forgotten_orders_never_arrive() {
        let mut pool = Pool::new("test-pool", 2, |k: u32| k + 1);
        for k in 0..50 {
            pool.order(k);
        }
        assert!(pool.take(true).is_some());
        pool.forget();
        assert_eq!(pool.waiting(), 0);
        // The same order again counts as a new one.
        pool.order(7);
        pool.order(100);
        let mut got = Vec::new();
        while let Some((k, _)) = pool.take(true) {
            got.push(k);
        }
        got.sort_unstable();
        assert_eq!(got, [7, 100]);
    }

    #[test]
    fn a_pool_makes_everything_once() {
        let mut pool = Pool::new("test-pool", 2, |k: u32| k * k);
        for k in 0..50 {
            pool.order(k);
            pool.order(k);
        }
        assert_eq!(pool.waiting(), 50);
        let mut got = Vec::new();
        while let Some((k, v)) = pool.take(true) {
            assert_eq!(v, k * k);
            got.push(k);
        }
        got.sort_unstable();
        assert_eq!(got, (0..50).collect::<Vec<_>>());
        assert!(pool.take(false).is_none());
    }
}
