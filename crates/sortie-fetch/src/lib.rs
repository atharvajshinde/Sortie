//! `sortie-fetch`: downloads one file, or a piece of one, over HTTPS.
//!
//! [`fetch`] blocks until the file is there, so call it on a thread of its
//! own. That thread and the one that draws share a [`Progress`], which tells
//! how far it is and stops it.
//!
//! What has arrived stays in the target file when a download is cancelled or
//! the connection is lost, and the next call goes on from there. A note
//! beside the file says where it came from; if the file on the server has
//! changed since, the download starts again. The caller checks the contents,
//! moves the file to its place and calls [`forget`].
//!
//! Nothing about the player is sent: no name, no version, no system.

#![deny(unsafe_op_in_unsafe_fn)]

mod disk;
mod note;

pub use disk::free_bytes;

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use ureq::Agent;
use ureq::http::{HeaderMap, StatusCode};
use ureq::tls::{TlsConfig, TlsProvider};

use note::Note;

/// Longest wait for a name, a connection or the next bytes. Cancelling also
/// takes this long when nothing arrives at all.
const PATIENCE: Duration = Duration::from_secs(15);
/// How often a lost connection is taken up again without a single new byte.
const RETRIES: u32 = 4;
/// Says no more than that this is a program.
const USER_AGENT: &str = "downloader/1.0";

/// What to download, and where to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// Address. HTTPS, or HTTP to this computer, which is for tests.
    pub url: String,
    /// File that receives the bytes. It holds the unfinished download too.
    pub to: PathBuf,
    /// Only these bytes of the file on the server.
    pub range: Option<Range<u64>>,
    /// Space that must stay free on the disk afterwards, bytes.
    pub spare_bytes: u64,
}

/// Why a download ended early. The texts are shown to the player.
#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    /// No answer from the server.
    #[error("No connection to {host}. Check the internet connection and try again.")]
    Offline {
        /// The server.
        host: String,
    },
    /// The connection ended early, several times in a row.
    #[error("The connection was lost. What has arrived is kept, so you can go on from there.")]
    Lost,
    /// The server does not have the file.
    #[error("The file was not found on the server.")]
    NotFound,
    /// Some other refusal.
    #[error("The server refused with status {0}. Try again later.")]
    Status(u16),
    /// The server gives whole files only.
    #[error("The server cannot send a part of a file.")]
    NoRanges,
    /// It could not be made sure that this is the right server.
    #[error(
        "No safe connection to {host}. Check the clock of this computer, or whether the network wants you to log in first."
    )]
    Insecure {
        /// The server.
        host: String,
    },
    /// Not enough space.
    #[error("Not enough space on the disk: {} MB more are needed, {} MB are free.", mb(*.need_bytes), mb(*.free_bytes))]
    DiskFull {
        /// Bytes still to be written, with those that must stay free.
        need_bytes: u64,
        /// Bytes there are.
        free_bytes: u64,
    },
    /// Another download writes to the same file.
    #[error("Another copy of the program is downloading this file.")]
    Busy,
    /// The file cannot be written.
    #[error("{path} cannot be written: {source}")]
    Io {
        /// File concerned.
        path: PathBuf,
        /// Underlying error.
        source: io::Error,
    },
    /// An answer that makes no sense.
    #[error("The server gave an answer that makes no sense: {0}")]
    Odd(String),
    /// The caller stopped it.
    #[error("Cancelled.")]
    Cancelled,
}

/// Megabytes, rounded up so that a need never reads as nothing.
fn mb(bytes: u64) -> u64 {
    bytes.div_ceil(1_000_000)
}

impl FetchError {
    /// Whether it may work a moment later.
    fn is_passing(&self) -> bool {
        matches!(self, Self::Offline { .. } | Self::Lost)
            || matches!(self, Self::Status(s) if *s >= 500 || *s == 429)
    }
}

/// How far a download is. Clones show the same one.
#[derive(Debug, Clone, Default)]
pub struct Progress(Arc<Shared>);

#[derive(Debug, Default)]
struct Shared {
    done: AtomicU64,
    /// 0 while it is not known.
    total: AtomicU64,
    waiting: AtomicBool,
    cancelled: AtomicBool,
}

impl Progress {
    /// Bytes that are there, with those of earlier attempts.
    pub fn done_bytes(&self) -> u64 {
        self.0.done.load(Ordering::Relaxed)
    }

    /// Size of the whole, once the server has said it.
    pub fn total_bytes(&self) -> Option<u64> {
        Some(self.0.total.load(Ordering::Relaxed)).filter(|t| *t > 0)
    }

    /// The connection was lost and is about to be taken up again.
    pub fn is_waiting(&self) -> bool {
        self.0.waiting.load(Ordering::Relaxed)
    }

    /// Asks the download to stop. What has arrived is kept.
    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::Relaxed);
    }

    /// Whether it was asked to stop.
    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Relaxed)
    }

    fn check(&self) -> Result<(), FetchError> {
        if self.is_cancelled() {
            Err(FetchError::Cancelled)
        } else {
            Ok(())
        }
    }

    fn sleep(&self, time: Duration) -> Result<(), FetchError> {
        const STEP: Duration = Duration::from_millis(50);
        for _ in 0..time.as_millis() / STEP.as_millis() {
            self.check()?;
            std::thread::sleep(STEP);
        }
        self.check()
    }
}

/// What an unfinished download has so far: bytes there and bytes in all.
/// `None` if there is nothing to go on with.
pub fn unfinished(to: &Path) -> Option<(u64, u64)> {
    let total = Note::load(to)?.total?;
    let have = std::fs::metadata(to).ok()?.len();
    (have > 0 && have <= total).then_some((have, total))
}

/// Deletes the file of an unfinished download, if it is still there, and the
/// note beside it.
pub fn forget(to: &Path) -> io::Result<()> {
    Note::remove(to);
    match std::fs::remove_file(to) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Downloads a file and returns its size. Blocks; see the crate's text.
pub fn fetch(request: &Request, progress: &Progress) -> Result<u64, FetchError> {
    let mut job = Job::open(request, progress)?;
    let mut failures = 0;
    // Whether the server has sent anything. If not, waiting only hides that
    // there is no connection.
    let mut answered = false;
    loop {
        let before = job.have;
        let failure = match job.attempt(&mut answered) {
            Ok(Step::Complete) => {
                let synced = job.file.sync_all();
                synced.map_err(|e| job.write_error(e))?;
                return Ok(job.have);
            }
            Ok(Step::Again) => FetchError::Lost,
            Err(e) => e,
        };
        if !answered || !failure.is_passing() {
            return Err(failure);
        }
        if job.have > before {
            failures = 0;
        }
        failures += 1;
        if failures > RETRIES {
            return Err(FetchError::Lost);
        }
        tracing::info!("the download goes on after a pause: {failure}");
        progress.0.waiting.store(true, Ordering::Relaxed);
        progress.sleep(Duration::from_millis(500 << failures))?;
        progress.0.waiting.store(false, Ordering::Relaxed);
    }
}

enum Step {
    Complete,
    /// What was there did not fit the file on the server and is gone.
    Again,
}

struct Job<'a> {
    request: &'a Request,
    progress: &'a Progress,
    agent: Agent,
    host: String,
    file: File,
    note: Option<Note>,
    /// Bytes in the file.
    have: u64,
}

impl<'a> Job<'a> {
    fn open(request: &'a Request, progress: &'a Progress) -> Result<Self, FetchError> {
        let (host, local) = host_of(&request.url)
            .ok_or_else(|| FetchError::Odd(format!("{} is not a safe address", request.url)))?;
        let to = &request.to;
        let io = |source| FetchError::Io {
            path: to.clone(),
            source,
        };
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(to)
            .map_err(io)?;
        match file.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Err(FetchError::Busy),
            // Some network disks have no locks.
            Err(std::fs::TryLockError::Error(e)) => tracing::debug!("no lock: {e}"),
        }
        let mut job = Self {
            request,
            progress,
            agent: agent(local),
            host,
            have: file.metadata().map_err(io)?.len(),
            file,
            note: Note::load(to).filter(|n| n.url == request.url && n.range == request.range),
        };
        if job.note.is_none() {
            job.start_over()?;
        }
        job.show();
        Ok(job)
    }

    fn show(&self) {
        let p = &self.progress.0;
        p.done.store(self.have, Ordering::Relaxed);
        let total = self.note.as_ref().and_then(|n| n.total).unwrap_or(0);
        p.total.store(total, Ordering::Relaxed);
    }

    fn write_error(&self, source: io::Error) -> FetchError {
        if source.kind() == io::ErrorKind::StorageFull {
            let total = self.note.as_ref().and_then(|n| n.total).unwrap_or(0);
            return FetchError::DiskFull {
                need_bytes: total.saturating_sub(self.have) + self.request.spare_bytes,
                free_bytes: self.free().unwrap_or(0),
            };
        }
        FetchError::Io {
            path: self.request.to.clone(),
            source,
        }
    }

    fn free(&self) -> Option<u64> {
        let dir = self.request.to.parent()?;
        free_bytes(dir)
            .inspect_err(|e| tracing::debug!("free space unknown: {e}"))
            .ok()
    }

    /// Throws away what is there.
    fn start_over(&mut self) -> Result<(), FetchError> {
        self.note = None;
        Note::remove(&self.request.to);
        self.file.set_len(0).map_err(|e| self.write_error(e))?;
        self.have = 0;
        Ok(())
    }

    /// Asks once and writes what comes.
    fn attempt(&mut self, answered: &mut bool) -> Result<Step, FetchError> {
        self.progress.check()?;
        if let Some(total) = self.note.as_ref().and_then(|n| n.total) {
            if self.have == total {
                return Ok(Step::Complete);
            }
            if self.have > total {
                self.start_over()?;
            }
        }
        let wanted = self.request.range.clone();
        let from = wanted.as_ref().map_or(0, |r| r.start) + self.have;
        let mut call = self.agent.get(&self.request.url);
        if let Some(r) = &wanted {
            if r.is_empty() {
                return Ok(Step::Complete);
            }
            call = call.header("Range", format!("bytes={from}-{}", r.end - 1));
        } else if from > 0 {
            call = call.header("Range", format!("bytes={from}-"));
        }
        let answer = call.call().map_err(|e| self.call_error(e))?;
        let headers = answer.headers();
        let total = match answer.status() {
            StatusCode::OK if wanted.is_some() => return Err(FetchError::NoRanges),
            StatusCode::OK => {
                if self.have > 0 {
                    self.start_over()?;
                }
                number(headers, "content-length")
            }
            StatusCode::PARTIAL_CONTENT => {
                let (start, whole) = header(headers, "content-range")
                    .and_then(content_range)
                    .ok_or_else(|| FetchError::Odd("no place in the file".to_owned()))?;
                let fits = self
                    .note
                    .as_ref()
                    .is_none_or(|n| n.whole == Some(whole) && n.tag == tag(headers));
                if !fits {
                    tracing::info!("the file on the server has changed");
                    self.start_over()?;
                    *answered = true;
                    return Ok(Step::Again);
                }
                if start != from {
                    return Err(FetchError::Odd("another part of the file".to_owned()));
                }
                match &wanted {
                    Some(r) if r.end > whole => {
                        return Err(FetchError::Odd("the file is too short".to_owned()));
                    }
                    Some(r) => Some(r.end - r.start),
                    None => Some(whole),
                }
            }
            StatusCode::RANGE_NOT_SATISFIABLE if self.have > 0 => {
                self.start_over()?;
                *answered = true;
                return Ok(Step::Again);
            }
            StatusCode::NOT_FOUND | StatusCode::GONE => return Err(FetchError::NotFound),
            s => return Err(FetchError::Status(s.as_u16())),
        };
        *answered = true;
        if let (Some(total), Some(free)) = (total, self.free()) {
            let need = total.saturating_sub(self.have) + self.request.spare_bytes;
            if need > free {
                return Err(FetchError::DiskFull {
                    need_bytes: need,
                    free_bytes: free,
                });
            }
        }
        let note = Note {
            url: self.request.url.clone(),
            range: wanted.clone(),
            tag: tag(headers),
            whole: if wanted.is_some() || self.have > 0 {
                header(headers, "content-range")
                    .and_then(content_range)
                    .map(|r| r.1)
            } else {
                total
            },
            total,
        };
        note.save(&self.request.to)
            .map_err(|e| self.write_error(e))?;
        self.note = Some(note);
        self.show();
        self.receive(answer.into_body().into_reader(), total)
    }

    fn receive(&mut self, mut body: impl Read, total: Option<u64>) -> Result<Step, FetchError> {
        self.file
            .seek(SeekFrom::Start(self.have))
            .map_err(|e| self.write_error(e))?;
        let mut buffer = vec![0u8; 1 << 16];
        loop {
            self.progress.check()?;
            let n = match body.read(&mut buffer) {
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    tracing::info!("the connection ended: {e}");
                    return Err(FetchError::Lost);
                }
            };
            if n == 0 {
                break;
            }
            if total.is_some_and(|t| self.have + n as u64 > t) {
                return Err(FetchError::Odd("more than the file holds".to_owned()));
            }
            if let Err(e) = self.file.write_all(&buffer[..n]) {
                // Part of it may be written: only whole blocks count.
                let _ = self.file.set_len(self.have);
                return Err(self.write_error(e));
            }
            self.have += n as u64;
            self.progress.0.done.store(self.have, Ordering::Relaxed);
        }
        if total.is_some_and(|t| self.have < t) {
            return Err(FetchError::Lost);
        }
        Ok(Step::Complete)
    }

    fn call_error(&self, e: ureq::Error) -> FetchError {
        use ureq::Error as E;
        tracing::info!("no answer from {}: {e}", self.host);
        let host = self.host.clone();
        match e {
            E::Tls(_) | E::Rustls(_) | E::TlsRequired | E::RequireHttpsOnly(_) => {
                FetchError::Insecure { host }
            }
            // A certificate that is refused comes wrapped in this.
            E::Io(e) if e.kind() == io::ErrorKind::InvalidData => FetchError::Insecure { host },
            E::Io(_)
            | E::HostNotFound
            | E::ConnectionFailed
            | E::Timeout(_)
            | E::ConnectProxyFailed(_) => FetchError::Offline { host },
            e => FetchError::Odd(e.to_string()),
        }
    }
}

/// The server of an address, and whether it is this computer. `None` if the
/// address is not safe to use.
fn host_of(url: &str) -> Option<(String, bool)> {
    let uri: ureq::http::Uri = url.parse().ok()?;
    let host = uri.host()?.to_owned();
    match uri.scheme_str()? {
        "https" => Some((host, false)),
        "http" if matches!(host.as_str(), "127.0.0.1" | "localhost" | "[::1]") => {
            Some((host, true))
        }
        _ => None,
    }
}

// rustls calls `ring` deprecated because it has no post-quantum key exchange.
// Its successor needs CMake and NASM on Windows, and these files are public.
#[allow(deprecated)]
fn agent(local: bool) -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    let mut config = Agent::config_builder()
        .tls_config(tls)
        .user_agent(USER_AGENT)
        // A packed answer would not fit the ranges.
        .accept_encoding("identity")
        .https_only(!local)
        .http_status_as_error(false)
        .timeout_resolve(Some(PATIENCE))
        .timeout_connect(Some(PATIENCE))
        .timeout_per_read(Some(PATIENCE))
        .timeout_per_write(Some(PATIENCE));
    if local {
        config = config.proxy(None);
    }
    config.build().new_agent()
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}

fn number(headers: &HeaderMap, name: &str) -> Option<u64> {
    header(headers, name)?.trim().parse().ok()
}

/// What changes when the file does.
fn tag(headers: &HeaderMap) -> String {
    header(headers, "etag")
        .or_else(|| header(headers, "last-modified"))
        .unwrap_or_default()
        .to_owned()
}

/// First byte and size of the whole file in `bytes 5-9/100`.
fn content_range(value: &str) -> Option<(u64, u64)> {
    let (range, whole) = value.trim().strip_prefix("bytes ")?.split_once('/')?;
    let (start, _) = range.split_once('-')?;
    Some((start.trim().parse().ok()?, whole.trim().parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_safe_addresses_are_used() {
        let host = |u| host_of(u).map(|h| h.1);
        assert_eq!(host("https://example.com/a"), Some(false));
        assert_eq!(host("http://127.0.0.1:8000/a"), Some(true));
        assert_eq!(host("http://example.com/a"), None);
        assert_eq!(host("http://127.0.0.1.example.com/a"), None);
        assert_eq!(host("file:///etc/passwd"), None);
        assert_eq!(host("nonsense"), None);
    }

    #[test]
    fn places_in_a_file_are_read() {
        assert_eq!(content_range("bytes 5-9/100"), Some((5, 100)));
        assert_eq!(content_range("bytes */100"), None);
        assert_eq!(content_range("5-9/100"), None);
    }
}
