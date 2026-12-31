//! What the film of a mission adds to the sounds of the flight: its music,
//! which keeps to the time of the picture, and the wind at a camera bolted to
//! the jet.

use std::f32::consts::TAU;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use sortie_core::rng::SplitMix64;

use crate::music::{self, StereoPcm};

/// What is heard while a film runs, loudness 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FilmControls {
    /// Time of the picture, seconds; the music is at this place.
    pub time_s: f64,
    /// The jet's own voice.
    pub roar: f32,
    /// The air at the camera.
    pub wind: f32,
    /// The pilot in the mask.
    pub breath: f32,
}

/// Farther off the picture than this, the music jumps to it; else it only
/// plays a little faster or slower.
const JUMP_S: f64 = 0.07;
/// Most of that, which nobody hears as a change of pitch.
const HASTE: f64 = 0.004;
/// The music fades within this time when the film stops or is skipped, and
/// comes in within the other, seconds.
const FADE_S: f32 = 0.10;
const ENTER_S: f32 = 0.004;

pub(crate) struct FilmVoice {
    rate: f32,
    music: Option<StereoPcm>,
    volume: f32,
    /// Place in the music, seconds, its speed and its loudness.
    at_s: f64,
    speed: f64,
    gain: f32,
    plays: bool,
    wind: [f32; 2],
    time_s: f32,
    rng: SplitMix64,
    /// Filters for each ear.
    air: [[f32; 3]; 2],
}

impl FilmVoice {
    pub fn new(rate: f64) -> Self {
        Self {
            rate: rate as f32,
            music: None,
            volume: 0.0,
            at_s: 0.0,
            speed: 1.0,
            gain: 0.0,
            plays: false,
            wind: [0.0; 2],
            time_s: 0.0,
            rng: SplitMix64::new(0x1973_0630),
            air: [[0.0; 3]; 2],
        }
    }

    /// Swaps in the music and returns the old one, to be freed outside the
    /// audio lock.
    pub fn replace(&mut self, music: Option<StereoPcm>) -> Option<StereoPcm> {
        self.gain = 0.0;
        std::mem::replace(&mut self.music, music)
    }

    /// `volume` is the slider of the music player, 0 to 1.
    pub fn set_volume(&mut self, volume: f32) {
        // Even to the ear like the player's, but a film is mixed to it: full
        // loudness comes at some two thirds.
        self.volume = (2.4 * volume.clamp(0.0, 1.0).powi(2)).min(1.0);
    }

    /// `None` when no film runs, or the game is paused.
    pub fn set(&mut self, film: Option<&FilmControls>) {
        self.wind[0] = film.map_or(0.0, |f| f.wind);
        let was = self.plays;
        self.plays = film.is_some();
        let Some(f) = film else {
            return;
        };
        let off_s = f.time_s - self.at_s;
        if !was || off_s.abs() > JUMP_S {
            self.at_s = f.time_s;
            self.speed = 1.0;
            self.gain = 0.0;
        } else {
            // Frames come a little early or late, so it follows slowly.
            let want = 1.0 + (0.2 * off_s).clamp(-HASTE, HASTE);
            self.speed += (want - self.speed) * 0.1;
        }
    }

    pub fn next_frame(&mut self) -> [f32; 2] {
        let wind = self.next_wind();
        let goal = if self.plays { self.volume } else { 0.0 };
        let within_s = if self.plays { ENTER_S } else { FADE_S };
        self.gain += (goal - self.gain) * (1.0 - (-3.0 / (within_s * self.rate)).exp());
        let Some(music) = &self.music else {
            return wind;
        };
        if !self.plays && self.gain < 1e-4 {
            self.gain = 0.0;
            return wind;
        }
        let heard = music.at(self.at_s).map(|s| s * self.gain);
        self.at_s += self.speed / f64::from(self.rate);
        [wind[0] + heard[0], wind[1] + heard[1]]
    }

    /// Air that tears at a small housing: a broad rush with gusts in it, and
    /// little of what is sharp.
    fn next_wind(&mut self) -> [f32; 2] {
        // A cut is heard as a cut, but does not click.
        self.wind[1] += (self.wind[0] - self.wind[1]) * (1.0 - (-1.0 / (0.012 * self.rate)).exp());
        let loud = self.wind[1];
        if loud < 1e-4 && self.wind[0] <= 0.0 {
            return [0.0; 2];
        }
        self.time_s += 1.0 / self.rate;
        let t = self.time_s;
        let pole = |hz: f32| 1.0 - (-TAU * hz / self.rate).exp();
        let (low, mid, high) = (pole(110.0), pole(620.0), pole(2_600.0));
        let mut out = [0.0; 2];
        for ((ear, [a, b, c]), side) in out.iter_mut().zip(&mut self.air).zip([0.0, 1.7]) {
            let white = self.rng.next_f32() * 2.0 - 1.0;
            *a += (white - *a) * low;
            *b += (white - *b) * mid;
            *c += (white - *c) * high;
            let gust = 0.72
                + 0.16 * (TAU * 3.1 * t + side).sin()
                + 0.12 * (TAU * 7.3 * t + 2.0 * side).sin();
            *ear = loud * gust * (2.6 * *a + 1.15 * (*b - *a) + 0.30 * (*c - *b));
        }
        out
    }
}

/// Reads the music of a film away from the picture.
#[derive(Debug)]
pub(crate) struct FilmMusic {
    path: PathBuf,
    coming: Option<Receiver<Option<StereoPcm>>>,
}

impl FilmMusic {
    pub fn start(path: &Path) -> Self {
        let (tx, coming) = channel();
        let from = path.to_owned();
        let read = move || {
            let pcm = music::decode_file(&from, &AtomicBool::new(false));
            let pcm = pcm.map_err(|e| tracing::warn!("no music from {}: {e}", from.display()));
            // Nobody waits for it if another flight has begun.
            let _ = tx.send(pcm.ok());
        };
        let thread = std::thread::Builder::new().name("film-music".to_owned());
        let started = thread.spawn(read).is_ok();
        Self {
            path: path.to_owned(),
            coming: started.then_some(coming),
        }
    }

    pub fn is_of(&self, path: &Path) -> bool {
        self.path == path
    }

    /// The music, once, as soon as it is there; `now` waits for it.
    pub fn take(&mut self, now: bool) -> Option<StereoPcm> {
        let coming = self.coming.as_ref()?;
        let got = if now {
            coming.recv().map_err(|_| TryRecvError::Disconnected)
        } else {
            coming.try_recv()
        };
        match got {
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.coming = None;
                None
            }
            Ok(pcm) => {
                self.coming = None;
                pcm
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// Music that tells its own time: a ramp of 1/1000 a second.
    fn ramp(seconds: u32) -> StereoPcm {
        let frames = (0..seconds * 1_000).map(|i| [i as i16; 2]).collect();
        StereoPcm::new(1_000, frames).expect("a ramp")
    }

    fn voice() -> FilmVoice {
        let mut v = FilmVoice::new(f64::from(RATE));
        v.replace(Some(ramp(30)));
        v.set_volume(1.0);
        v
    }

    fn at(time_s: f64) -> FilmControls {
        FilmControls {
            time_s,
            ..FilmControls::default()
        }
    }

    #[test]
    fn the_music_keeps_to_the_picture_at_every_frame_rate() {
        for fps in [20.0, 30.0, 60.0, 143.0] {
            let mut v = voice();
            for k in 0..(20.0 * fps) as u32 {
                let t = f64::from(k) / fps;
                // Frames are never quite even.
                let late = 0.004 * (f64::from(k) * 1.7).sin();
                v.set(Some(&at(t)));
                let mut heard = [0.0; 2];
                for _ in 0..((1.0 / fps + late) * f64::from(RATE)) as u32 {
                    heard = v.next_frame();
                }
                if k > 5 {
                    let told = f64::from(heard[0]) * 32.768;
                    let off = told - (t + 1.0 / fps);
                    assert!(off.abs() < 0.016, "{fps} fps, {t:.2} s: {off:.4} s");
                }
            }
        }
    }

    #[test]
    fn it_stops_softly_and_finds_its_place_again() {
        let mut v = voice();
        let mut run = |film: Option<FilmControls>, s: f64| {
            v.set(film.as_ref());
            let n = (s * f64::from(RATE)) as u32;
            (0..n).map(|_| v.next_frame()[0]).collect::<Vec<_>>()
        };
        run(Some(at(10.0)), 0.05);
        let fades = run(None, 0.5);
        let most = |x: &[f32]| {
            x.windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0, f32::max)
        };
        assert!(most(&fades) < 0.001, "a click of {}", most(&fades));
        assert!(fades[4_799] < 0.06 * fades[0] && fades.last() == Some(&0.0));
        let back = run(Some(at(12.0)), 0.05);
        let told = f64::from(back[back.len() - 1]) * 32.768;
        assert!((told - 12.05).abs() < 0.01, "{told}");
    }

    #[test]
    fn a_muted_player_mutes_the_film_and_wind_is_only_wind() {
        let mut v = voice();
        v.set_volume(0.0);
        v.set(Some(&at(10.0)));
        assert!((0..9_600).all(|_| v.next_frame() == [0.0; 2]));
        let windy = FilmControls {
            wind: 1.0,
            ..at(10.2)
        };
        v.set(Some(&windy));
        let n = 48_000;
        let heard: Vec<f32> = (0..n).map(|_| v.next_frame()[0]).collect();
        let loud = (heard.iter().map(|x| x * x).sum::<f32>() / n as f32).sqrt();
        assert!((0.04..0.35).contains(&loud), "{loud}");
        assert!(heard.iter().all(|x| x.abs() < 1.0));
        v.set(None);
        for _ in 0..n {
            v.next_frame();
        }
        assert_eq!(v.next_frame(), [0.0; 2]);
    }
}
