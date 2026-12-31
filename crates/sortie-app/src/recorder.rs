//! Writes the pictures of `--record` beside the drawing, which packing them
//! would hold up.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use sortie_gl::RgbaImage;
use sortie_render::capture::{self, CaptureError};

/// Pictures that wait at most, so that memory stays small: 8 MB each at
/// 1920x1080.
const WAITING: usize = 6;
const WORKERS: usize = 4;

type Job = (PathBuf, RgbaImage);

pub struct Recorder {
    dir: PathBuf,
    jobs: Option<SyncSender<Job>>,
    workers: Vec<JoinHandle<Result<(), CaptureError>>>,
}

fn work(jobs: &Mutex<Receiver<Job>>) -> Result<(), CaptureError> {
    let mut result = Ok(());
    loop {
        let job = jobs.lock().unwrap_or_else(PoisonError::into_inner).recv();
        let Ok((path, image)) = job else {
            return result;
        };
        // After a failure it still empties the queue, else drawing would hang.
        if result.is_ok() {
            result = capture::write_png_fast(&path, &image);
        }
    }
}

impl Recorder {
    pub fn new(dir: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let (jobs, rx) = sync_channel(WAITING);
        let rx = Arc::new(Mutex::new(rx));
        let workers = (0..WORKERS)
            .map(|_| {
                let rx = Arc::clone(&rx);
                std::thread::Builder::new()
                    .name("record".to_owned())
                    .spawn(move || work(&rx))
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            dir: dir.to_owned(),
            jobs: Some(jobs),
            workers,
        })
    }

    /// Hands over picture `number`; waits when too many are on their way.
    pub fn picture(&self, number: u64, image: RgbaImage) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send((self.dir.join(format!("{number:05}.png")), image));
        }
    }

    /// Waits until everything is on the disk.
    pub fn finish(mut self) -> Result<(), CaptureError> {
        self.jobs = None;
        for w in self.workers.drain(..) {
            if let Ok(result) = w.join() {
                result?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_picture_arrives_with_the_same_pixels() {
        let dir = std::env::temp_dir().join(format!("sortie-recorder-{}", std::process::id()));
        let picture = |n: u64| RgbaImage {
            width: 64,
            height: 36,
            pixels: (0..64 * 36)
                .flat_map(|i: u64| [(i * n) as u8, (i / 7) as u8, n as u8, 255])
                .collect(),
        };
        let recorder = Recorder::new(&dir).expect("a folder");
        for n in 1..=40 {
            recorder.picture(n, picture(n));
        }
        recorder.finish().expect("written");
        for n in 1..=40 {
            let back = capture::read_png(&dir.join(format!("{n:05}.png"))).expect("a picture");
            assert_eq!(back.pixels, picture(n).pixels, "{n}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
