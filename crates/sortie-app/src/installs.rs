//! What is being put in place while the game goes on: packs from the net or
//! dropped on the window, and songs dropped there. Each runs on a thread of
//! its own, so no frame waits for the disk or the net (D-881).

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use sortie_fetch::{FetchError, Progress, Request};
use sortie_terrain::pack::{EXTENSION, Pack};

use crate::packs::{self, OFFERS, Offer};

/// Where the packs are published: a release of its own, so that a new version
/// of the game does not move them.
const RELEASE: &str = "https://github.com/atharvajshinde/Sortie/releases/download/packs-1";
/// The page of that release, for those who download by hand.
pub const RELEASE_PAGE: &str = "https://github.com/atharvajshinde/Sortie/releases/tag/packs-1";
/// Space left free on the disk after a download.
const SPARE_BYTES: u64 = 200_000_000;

enum End {
    /// Say this; a pack was installed.
    Pack(String),
    /// Say this.
    Note(String),
    Cancelled,
}

struct Job {
    /// The map of a pack; `None` for a song or an unknown pack.
    map: Option<&'static str>,
    progress: Progress,
    /// Share checked, permille; 0 until the check begins.
    checked: Arc<AtomicU32>,
    done: Receiver<Result<End, String>>,
}

/// How a pack of a map is getting on.
#[derive(Debug, Clone, PartialEq)]
pub enum Stage {
    Downloading {
        done_bytes: u64,
        total_bytes: u64,
        waiting: bool,
    },
    /// Every part is being read and compared; share done.
    Checking(f32),
    /// Part of it is here from before.
    Unfinished {
        done_bytes: u64,
        total_bytes: u64,
    },
    Failed(String),
    Idle,
}

/// Something that happened, for a notice.
#[derive(Debug, Clone, PartialEq)]
pub struct News {
    pub text: String,
    /// The packs on disk are no longer what they were.
    pub packs_changed: bool,
}

#[derive(Default)]
pub struct Installs {
    dir: PathBuf,
    jobs: Vec<Job>,
    failed: Vec<(&'static str, String)>,
    unfinished: Vec<(&'static str, (u64, u64))>,
}

impl std::fmt::Debug for Installs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Installs")
            .field("running", &self.jobs.len())
            .finish_non_exhaustive()
    }
}

fn part_of(dir: &Path, offer: &Offer) -> PathBuf {
    dir.join(offer.file).with_extension("part")
}

impl Installs {
    pub fn new(config_dir: &Path) -> Self {
        let mut all = Self {
            dir: config_dir.to_owned(),
            ..Self::default()
        };
        all.look();
        all
    }

    /// Looks for downloads that stopped part way.
    fn look(&mut self) {
        let dir = packs::folder(&self.dir);
        self.unfinished = OFFERS
            .iter()
            .filter_map(|o| Some((o.map, sortie_fetch::unfinished(&part_of(&dir, o))?)))
            .collect();
    }

    fn job(&self, map: &str) -> Option<&Job> {
        self.jobs.iter().find(|j| j.map == Some(map))
    }

    pub fn stage(&self, map: &str) -> Stage {
        if let Some(j) = self.job(map) {
            let checked = j.checked.load(Ordering::Relaxed);
            if checked > 0 {
                return Stage::Checking(checked as f32 / 1000.0);
            }
            return Stage::Downloading {
                done_bytes: j.progress.done_bytes(),
                total_bytes: j.progress.total_bytes().unwrap_or(0),
                waiting: j.progress.is_waiting(),
            };
        }
        if let Some((_, why)) = self.failed.iter().find(|f| f.0 == map) {
            return Stage::Failed(why.clone());
        }
        match self.unfinished.iter().find(|u| u.0 == map) {
            Some(&(_, (done_bytes, total_bytes))) => Stage::Unfinished {
                done_bytes,
                total_bytes,
            },
            None => Stage::Idle,
        }
    }

    fn spawn(
        &mut self,
        map: Option<&'static str>,
        work: impl FnOnce(Progress, Arc<AtomicU32>) -> Result<End, String> + Send + 'static,
    ) {
        let progress = Progress::default();
        let checked = Arc::new(AtomicU32::new(0));
        let (say, done) = channel();
        let (p, c) = (progress.clone(), checked.clone());
        std::thread::spawn(move || {
            // The game may have quit meanwhile.
            let _ = say.send(work(p, c));
        });
        self.failed.retain(|f| Some(f.0) != map);
        self.jobs.push(Job {
            map,
            progress,
            checked,
            done,
        });
    }

    /// Downloads and installs the pack of `map`.
    pub fn download(&mut self, map: &str) {
        let Some(offer) = OFFERS.iter().find(|o| o.map == map) else {
            return;
        };
        if self.job(offer.map).is_some() {
            return;
        }
        // Tests and trials point this at a server on their own computer.
        let base = std::env::var("SORTIE_PACKS_URL").unwrap_or_else(|_| RELEASE.to_owned());
        let url = format!("{base}/{}", offer.file);
        let config = self.dir.clone();
        self.spawn(Some(offer.map), move |progress, checked| {
            download(offer, url, &config, &progress, &checked)
        });
    }

    /// Stops the download of `map`; what has arrived is kept.
    pub fn cancel(&mut self, map: &str) {
        if let Some(j) = self.job(map) {
            j.progress.cancel();
        }
    }

    /// Deletes what has arrived of an unfinished download.
    pub fn discard(&mut self, map: &str) {
        let dir = packs::folder(&self.dir);
        if let Some(offer) = OFFERS.iter().find(|o| o.map == map)
            && self.job(map).is_none()
            && let Err(e) = sortie_fetch::forget(&part_of(&dir, offer))
        {
            tracing::warn!("cannot delete the unfinished download: {e}");
        }
        self.failed.retain(|f| f.0 != map);
        self.look();
    }

    /// A file that was dropped on the window. Returns what to say at once.
    pub fn take(&mut self, file: &Path, music_dir: &Path) -> String {
        let ending = file
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let file = file.to_owned();
        match ending.as_str() {
            EXTENSION => {
                // Unreadable ones fail again on the thread, with the reason.
                let map = Pack::open(&file).ok().and_then(|p| {
                    let map = &p.info().map;
                    OFFERS.iter().find(|o| o.map == map).map(|o| o.map)
                });
                if map.is_some_and(|m| self.job(m).is_some()) {
                    return "That map's pack is already being installed.".to_owned();
                }
                let config = self.dir.clone();
                self.spawn(map, move |_, checked| {
                    let done = packs::install(&file, &config, |share| {
                        checked.store((share * 1000.0) as u32 + 1, Ordering::Relaxed);
                    })
                    .map_err(|e| e.to_string())?;
                    let title = done.pack.map_or_else(|e| e, |p| p.info().title.clone());
                    Ok(End::Pack(format!("Installed {title}.")))
                });
                "Installing the pack.".to_owned()
            }
            "mp3" | "wav" => {
                let dir = music_dir.to_owned();
                self.spawn(None, move |_, _| {
                    add_song(&file, &dir)
                        .map(End::Note)
                        .map_err(|e| format!("The song could not be copied: {e}"))
                });
                "Copying the song.".to_owned()
            }
            _ => format!("Sortie takes .sortiepack, .mp3 and .wav files, not {name}."),
        }
    }

    /// The share of a dropped pack that is checked, for a notice.
    pub fn checking(&self) -> Option<f32> {
        self.jobs
            .iter()
            .map(|j| j.checked.load(Ordering::Relaxed))
            .find(|c| *c > 0)
            .map(|c| c as f32 / 1000.0)
    }

    /// Collects what has ended. Call every frame.
    pub fn poll(&mut self) -> Vec<News> {
        let mut news = Vec::new();
        let mut failed = Vec::new();
        self.jobs.retain(|j| {
            let end = match j.done.try_recv() {
                Ok(end) => end,
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => Err("The installation stopped.".to_owned()),
            };
            let (text, packs_changed) = match end {
                Ok(End::Pack(text)) => (text, true),
                Ok(End::Note(text)) => (text, false),
                Ok(End::Cancelled) => ("Download cancelled.".to_owned(), false),
                Err(why) => {
                    tracing::warn!("{why}");
                    if let Some(map) = j.map {
                        failed.push((map, why.clone()));
                    }
                    (why, false)
                }
            };
            news.push(News {
                text,
                packs_changed,
            });
            false
        });
        if !news.is_empty() {
            self.failed.extend(failed);
            self.look();
        }
        news
    }
}

fn download(
    offer: &Offer,
    url: String,
    config: &Path,
    progress: &Progress,
    checked: &AtomicU32,
) -> Result<End, String> {
    let dir = packs::folder(config);
    let part = part_of(&dir, offer);
    let request = Request {
        url,
        to: part.clone(),
        range: None,
        spare_bytes: SPARE_BYTES,
    };
    match sortie_fetch::fetch(&request, progress) {
        Ok(_) => {}
        Err(FetchError::Cancelled) => return Ok(End::Cancelled),
        Err(e) => return Err(e.to_string()),
    }
    checked.store(1, Ordering::Relaxed);
    let sound = Pack::open(&part)
        .and_then(|p| {
            p.verify(|share| checked.store((share * 1000.0) as u32 + 1, Ordering::Relaxed))?;
            Ok(p.info().map == offer.map)
        })
        .map_err(|e| e.to_string())
        .and_then(|right| {
            right
                .then_some(())
                .ok_or_else(|| "it is for another map".to_owned())
        });
    if let Err(e) = sound {
        tracing::warn!("{}: {e}", part.display());
        if let Err(e) = sortie_fetch::forget(&part) {
            tracing::warn!("cannot delete the damaged download: {e}");
        }
        return Err(
            "The downloaded file is damaged and was deleted. Download it again.".to_owned(),
        );
    }
    let to = dir.join(offer.file);
    std::fs::rename(&part, &to).map_err(|e| format!("{} cannot be written: {e}", to.display()))?;
    // Only the note is left.
    let _ = sortie_fetch::forget(&part);
    Ok(End::Pack(format!("Installed {}.", offer.title)))
}

/// Copies a song into the music folder, never over a different one.
fn add_song(file: &Path, dir: &Path) -> io::Result<String> {
    std::fs::create_dir_all(dir)?;
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let ending = file.extension().unwrap_or_default().to_string_lossy();
    let mut from = std::fs::File::open(file)?;
    for n in 1..100 {
        let name = match n {
            1 => format!("{stem}.{ending}"),
            n => format!("{stem} ({n}).{ending}"),
        };
        let to = dir.join(&name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&to)
        {
            Ok(mut out) => {
                if let Err(e) = io::copy(&mut from, &mut out) {
                    let _ = std::fs::remove_file(&to);
                    return Err(e);
                }
                return Ok(format!("Added {name} to your music."));
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if same(file, &to)? {
                    return Ok(format!("{name} is already in your music."));
                }
            }
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("too many songs of that name"))
}

/// Whether two files hold the same bytes.
fn same(a: &Path, b: &Path) -> io::Result<bool> {
    if std::fs::metadata(a)?.len() != std::fs::metadata(b)?.len() {
        return Ok(false);
    }
    let mut a = io::BufReader::new(std::fs::File::open(a)?);
    let mut b = io::BufReader::new(std::fs::File::open(b)?);
    let (mut x, mut y) = ([0u8; 4096], [0u8; 4096]);
    loop {
        let n = a.read(&mut x)?;
        if n == 0 {
            return Ok(true);
        }
        b.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sortie-drop-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("makes a folder");
        dir
    }

    fn finish(all: &mut Installs) -> News {
        loop {
            if let Some(n) = all.poll().pop() {
                return n;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    #[test]
    fn a_song_never_replaces_a_different_one() {
        let dir = scratch("song");
        let (music, from) = (dir.join("music"), dir.join("a.mp3"));
        std::fs::write(&from, b"one").expect("writes");
        assert!(
            add_song(&from, &music)
                .expect("copies")
                .starts_with("Added a.mp3")
        );
        assert!(add_song(&from, &music).expect("sees").contains("already"));
        std::fs::write(&from, b"two").expect("writes");
        assert!(
            add_song(&from, &music)
                .expect("copies")
                .contains("a (2).mp3")
        );
        assert_eq!(std::fs::read(music.join("a.mp3")).expect("reads"), b"one");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_dropped_pack_is_installed_and_other_files_are_refused() {
        let dir = scratch("pack");
        let mut all = Installs::new(&dir);
        let sample = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../sortie-terrain/tests/data/sample.sortiepack");
        all.take(&sample, &dir.join("music"));
        let news = finish(&mut all);
        assert!(news.packs_changed, "{}", news.text);
        assert!(all.take(Path::new("x/y.zip"), &dir).contains("not y.zip"));
        assert!(all.poll().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
