//! One piece of work on its own thread, polled by the frame loop.

use std::sync::mpsc::{Receiver, TryRecvError, channel};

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
}
