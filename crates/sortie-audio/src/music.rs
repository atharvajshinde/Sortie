//! The player's own music: finding tracks in a folder, decoding them, and the
//! stereo voice that plays them inside the mixer.
//!
//! Sortie ships no music. Tracks are WAV or MP3 files the user puts in their
//! own music folder; they are only ever read, never copied.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use sdl2::audio::{AudioFormat, AudioSpecWAV};
use sdl2::rwops::RWops;

/// Longest track accepted, in seconds. A decoded track is held in memory at
/// about 10 MB per minute, so this bounds it to roughly 200 MB.
pub const MAX_TRACK_S: u64 = 20 * 60;

/// Largest WAV file accepted, in bytes (it is read whole before conversion).
const MAX_WAV_BYTES: u64 = 256 * 1024 * 1024;

/// Why a track could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum MusicError {
    #[error("could not read the file: {0}")]
    Io(#[from] std::io::Error),
    #[error("not a WAV file SDL can read: {0}")]
    Wav(String),
    #[error("damaged MP3: {0}")]
    Mp3(String),
    #[error("no audio in the file")]
    Empty,
    #[error("longer than {} minutes", MAX_TRACK_S / 60)]
    TooLong,
    #[error("only WAV and MP3 files are supported")]
    Unsupported,
    #[error("loading was cancelled")]
    Cancelled,
}

/// One playable file in the music folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    /// File name without its extension, tidied for display.
    pub name: String,
    /// Where the file is.
    pub path: PathBuf,
}

/// A decoded track: interleaved stereo at its own sample rate.
#[derive(Debug, Clone, PartialEq)]
pub struct StereoPcm {
    sample_rate: u32,
    frames: Vec<[i16; 2]>,
    drop_s: Option<f64>,
}

impl StereoPcm {
    /// Wraps decoded frames; fails if there is nothing to play.
    pub fn new(sample_rate: u32, frames: Vec<[i16; 2]>) -> Result<Self, MusicError> {
        if sample_rate == 0 || frames.is_empty() {
            return Err(MusicError::Empty);
        }
        let drop_s = find_drop(sample_rate, &frames);
        Ok(Self {
            sample_rate,
            frames,
            drop_s,
        })
    }

    /// Where the bass comes in for good, in seconds, if there is such a place.
    pub fn drop_s(&self) -> Option<f64> {
        self.drop_s
    }

    /// Length at normal speed in seconds.
    pub fn duration_s(&self) -> f64 {
        self.frames.len() as f64 / f64::from(self.sample_rate)
    }
}

/// The largest lasting jump of the bass in the first three quarters of a
/// track: eight seconds that are much stronger than the four before.
fn find_drop(sample_rate: u32, frames: &[[i16; 2]]) -> Option<f64> {
    const PER_S: usize = 8;
    const BEFORE: usize = 4 * PER_S;
    const AFTER: usize = 8 * PER_S;
    /// Strength against that before, as a power.
    const JUMP: f64 = 2.0;
    let window = sample_rate as usize / PER_S;
    if window == 0 {
        return None;
    }
    // One pole at about 150 Hz leaves the kick and the bass.
    let alpha = 1.0 - (-std::f64::consts::TAU * 150.0 / f64::from(sample_rate)).exp();
    let mut low = 0.0;
    let power: Vec<f64> = frames
        .chunks_exact(window)
        .map(|chunk| {
            let sum: f64 = chunk
                .iter()
                .map(|[l, r]| {
                    low += alpha * ((f64::from(*l) + f64::from(*r)) / 65_536.0 - low);
                    low * low
                })
                .sum();
            sum / window as f64
        })
        .collect();
    let mean = |s: &[f64]| s.iter().sum::<f64>() / s.len() as f64;
    let last = (power.len() * 3 / 4).min(power.len().saturating_sub(AFTER));
    // The gain in strength counts, so that a quiet intro does not win.
    let gains: Vec<(usize, f64, f64)> = (BEFORE..last)
        .map(|i| {
            let (before, after) = (mean(&power[i - BEFORE..i]), mean(&power[i..i + AFTER]));
            let jump = after / (before + 1e-6);
            let gain = if jump > JUMP {
                after * (1.0 - 1.0 / jump)
            } else {
                0.0
            };
            (i, gain, after)
        })
        .collect();
    let most = gains.iter().map(|g| g.1).fold(0.0, f64::max);
    if most <= 0.0 {
        return None;
    }
    // Later drops after a break are as strong: the first one counts.
    let first = gains.iter().position(|g| g.1 >= 0.6 * most)?;
    let near = &gains[first..gains.len().min(first + BEFORE)];
    let &(at, _, after) = near.iter().max_by(|a, b| a.1.total_cmp(&b.1))?;

    // Then the stroke itself, to 5 ms: where the bass first gets that strong.
    let short = (sample_rate as usize / 200).max(1);
    let from = at.saturating_sub(PER_S / 2) * window;
    let to = (from + PER_S * window).min(frames.len());
    let mut low = 0.0;
    let stroke = frames[from..to].chunks_exact(short).position(|chunk| {
        let mut sum = 0.0;
        for [l, r] in chunk {
            low += alpha * ((f64::from(*l) + f64::from(*r)) / 65_536.0 - low);
            sum += low * low;
        }
        sum / short as f64 > 0.7 * after
    });
    let sample = stroke.map_or(at * window, |n| from + n * short);
    Some(sample as f64 / f64::from(sample_rate))
}

fn extension(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// Straightens curly quotes, which the game font lacks, and collapses spaces.
fn display_name(stem: &str) -> String {
    stem.replace(['‘', '’'], "'")
        .replace(['“', '”'], "\"")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Lists the WAV and MP3 files directly inside `dir`, sorted by name.
pub fn scan_dir(dir: &Path) -> std::io::Result<Vec<Track>> {
    let mut tracks = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if !path.is_file() || !matches!(extension(&path).as_str(), "wav" | "mp3") {
            continue;
        }
        if let Some(stem) = path.file_stem() {
            tracks.push(Track {
                name: display_name(&stem.to_string_lossy()),
                path,
            });
        }
    }
    tracks.sort_by_cached_key(|t| (t.name.to_lowercase(), t.path.clone()));
    Ok(tracks)
}

/// Decodes a WAV or MP3 file. Slow (up to a second or so), so call it off the
/// main thread; setting `cancel` makes it give up early.
pub fn decode_file(path: &Path, cancel: &AtomicBool) -> Result<StereoPcm, MusicError> {
    match extension(path).as_str() {
        "wav" => decode_wav(path),
        "mp3" => decode_mp3(path, cancel),
        _ => Err(MusicError::Unsupported),
    }
}

fn decode_wav(path: &Path) -> Result<StereoPcm, MusicError> {
    if std::fs::metadata(path)?.len() > MAX_WAV_BYTES {
        return Err(MusicError::TooLong);
    }
    // Read through std so any path works, whatever its encoding.
    let bytes = std::fs::read(path)?;
    let mut rw = RWops::from_bytes(&bytes).map_err(MusicError::Wav)?;
    let wav = AudioSpecWAV::load_wav_rw(&mut rw).map_err(MusicError::Wav)?;
    let channels = usize::from(wav.channels);
    let (width, to_i16) = sample_reader(wav.format);
    if wav.freq <= 0 || channels == 0 {
        return Err(MusicError::Empty);
    }
    let bytes_per_frame = channels * width;
    if (wav.buffer().len() / bytes_per_frame) as u64 > MAX_TRACK_S * wav.freq as u64 {
        return Err(MusicError::TooLong);
    }
    // Mono plays on both sides; surround files keep their front pair. This
    // does not use SDL's `AudioCVT`: its Rust binding crashes on Windows.
    let right = if channels > 1 { width } else { 0 };
    let frames = wav
        .buffer()
        .chunks_exact(bytes_per_frame)
        .map(|f| [to_i16(f), to_i16(&f[right..])])
        .collect();
    StereoPcm::new(wav.freq as u32, frames)
}

/// Bytes per sample of `format`, and a function reading the sample at the
/// start of a slice. SDL turns 24-bit and compressed WAVs into these formats.
fn sample_reader(format: AudioFormat) -> (usize, fn(&[u8]) -> i16) {
    fn float(v: f32) -> i16 {
        (v * 32_767.0) as i16 // saturates
    }
    match format {
        AudioFormat::U8 => (1, |b| (i16::from(b[0]) - 128) << 8),
        AudioFormat::S8 => (1, |b| i16::from(b[0] as i8) << 8),
        AudioFormat::U16LSB => (2, |b| (u16::from_le_bytes([b[0], b[1]]) ^ 0x8000) as i16),
        AudioFormat::U16MSB => (2, |b| (u16::from_be_bytes([b[0], b[1]]) ^ 0x8000) as i16),
        AudioFormat::S16LSB => (2, |b| i16::from_le_bytes([b[0], b[1]])),
        AudioFormat::S16MSB => (2, |b| i16::from_be_bytes([b[0], b[1]])),
        AudioFormat::S32LSB => (4, |b| i16::from_le_bytes([b[2], b[3]])),
        AudioFormat::S32MSB => (4, |b| i16::from_be_bytes([b[0], b[1]])),
        AudioFormat::F32LSB => (4, |b| float(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))),
        AudioFormat::F32MSB => (4, |b| float(f32::from_be_bytes([b[0], b[1], b[2], b[3]]))),
    }
}

fn decode_mp3(path: &Path, cancel: &AtomicBool) -> Result<StereoPcm, MusicError> {
    let mp3 = |e: nanomp3::Error| MusicError::Mp3(e.to_string());
    let mut reader =
        nanomp3::Reader::<_, i16>::new(BufReader::new(File::open(path)?)).map_err(mp3)?;
    let channels = reader.channels().ok_or(MusicError::Empty)?;
    let sample_rate = reader.sample_rate();
    let max_frames = MAX_TRACK_S * u64::from(sample_rate);
    let expected = reader.total_samples().unwrap_or(0);
    if expected > max_frames {
        return Err(MusicError::TooLong);
    }
    let mut frames = Vec::with_capacity(expected as usize);
    while let Some(samples) = reader.read_frame().map_err(mp3)? {
        if cancel.load(Ordering::Relaxed) {
            return Err(MusicError::Cancelled);
        }
        match channels {
            nanomp3::Channels::Mono => frames.extend(samples.iter().map(|&s| [s, s])),
            nanomp3::Channels::Stereo => {
                frames.extend(samples.as_chunks::<2>().0);
            }
        }
        if frames.len() as u64 > max_frames {
            return Err(MusicError::TooLong);
        }
    }
    StereoPcm::new(sample_rate, frames)
}

/// Where the music voice is in its track.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MusicStatus {
    /// Position in the track, in track time (not slowed) seconds.
    pub position_s: f64,
    /// Track length at normal speed in seconds.
    pub duration_s: f64,
    /// The track has played to its end.
    pub finished: bool,
    /// Where its bass comes in for good, if anywhere.
    pub drop_s: Option<f64>,
}

/// Music level while a warning, missile tone or lock is sounding.
const DUCKED: f32 = 0.35;

/// Plays one [`StereoPcm`] with smoothed volume, ducking and variable speed.
/// Like a tape, speed changes the pitch as well.
#[derive(Debug)]
pub(crate) struct MusicVoice {
    pcm: Option<StereoPcm>,
    pos: f64,
    playing: bool,
    volume: f32,
    speed: f32,
    gain: f32,
    duck_target: f32,
    duck: f32,
}

impl Default for MusicVoice {
    fn default() -> Self {
        Self {
            pcm: None,
            pos: 0.0,
            playing: false,
            volume: 0.0,
            speed: 1.0,
            gain: 0.0,
            duck_target: 1.0,
            duck: 1.0,
        }
    }
}

impl MusicVoice {
    /// Swaps in a track at its start and returns the old one, so the caller
    /// can free it outside the audio lock.
    pub fn replace(&mut self, pcm: Option<StereoPcm>) -> Option<StereoPcm> {
        self.pos = 0.0;
        self.gain = 0.0;
        std::mem::replace(&mut self.pcm, pcm)
    }

    pub fn restart(&mut self) {
        self.pos = 0.0;
    }

    /// Goes on from `position_s`, with a short fade against a click.
    pub fn seek(&mut self, position_s: f64) {
        if let Some(pcm) = &self.pcm {
            self.pos =
                (position_s.max(0.0) * f64::from(pcm.sample_rate)).min(pcm.frames.len() as f64);
            self.gain = 0.0;
        }
    }

    /// `volume` is a slider position in 0..=1; `speed` 1 is normal.
    pub fn set(&mut self, playing: bool, volume: f32, speed: f32) {
        self.playing = playing;
        // Squared, so the slider feels even to the ear.
        self.volume = volume.clamp(0.0, 1.0).powi(2) * 0.8;
        self.speed = speed.clamp(0.25, 2.0);
    }

    pub fn set_ducked(&mut self, ducked: bool) {
        self.duck_target = if ducked { DUCKED } else { 1.0 };
    }

    pub fn status(&self) -> Option<MusicStatus> {
        let pcm = self.pcm.as_ref()?;
        Some(MusicStatus {
            position_s: (self.pos / f64::from(pcm.sample_rate)).min(pcm.duration_s()),
            duration_s: pcm.duration_s(),
            finished: self.pos >= pcm.frames.len() as f64,
            drop_s: pcm.drop_s(),
        })
    }

    /// Next output frame, left and right.
    pub fn next_frame(&mut self, out_rate: f64, smooth_alpha: f32) -> [f32; 2] {
        let Some(pcm) = &self.pcm else {
            return [0.0; 2];
        };
        let target = if self.playing { self.volume } else { 0.0 };
        self.gain += (target - self.gain) * smooth_alpha;
        // Ducking moves slower than volume so it is not heard as a jump.
        self.duck += (self.duck_target - self.duck) * smooth_alpha * 0.15;
        // Paused: hold the position once the fade-out is inaudible.
        if self.pos >= pcm.frames.len() as f64 || (!self.playing && self.gain < 1e-4) {
            return [0.0; 2];
        }
        let i = self.pos as usize;
        let t = (self.pos - i as f64) as f32;
        let last = pcm.frames.len() - 1;
        let at = |k: usize| pcm.frames[k.min(last)];
        let (p0, p1, p2, p3) = (at(i.saturating_sub(1)), at(i), at(i + 1), at(i + 2));
        let level = self.gain * self.duck / 32_768.0;
        let out = [0, 1].map(|c| {
            hermite(
                f32::from(p0[c]),
                f32::from(p1[c]),
                f32::from(p2[c]),
                f32::from(p3[c]),
                t,
            ) * level
        });
        self.pos += f64::from(self.speed) * f64::from(pcm.sample_rate) / out_rate;
        out
    }
}

/// Four-point cubic between `b` and `c`; keeps slowed music free of the
/// dullness and noise of linear interpolation.
fn hermite(a: f32, b: f32, c: f32, d: f32, t: f32) -> f32 {
    let c1 = 0.5 * (c - a);
    let c2 = a - 2.5 * b + 2.0 * c - 0.5 * d;
    let c3 = 0.5 * (d - a) + 1.5 * (b - c);
    ((c3 * t + c2) * t + c1) * t + b
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn the_drop_is_where_the_bass_comes_in() {
        const RATE: u32 = 8_000;
        let tone = |from_s: u32, to_s: u32, level: f64| {
            (from_s * RATE..to_s * RATE).map(move |i| {
                let t = f64::from(i) / f64::from(RATE);
                let v = (level * (std::f64::consts::TAU * 60.0 * t).sin()) as i16;
                [v, v]
            })
        };
        let song: Vec<_> = tone(0, 10, 1_500.0)
            .chain(tone(10, 20, 3_000.0))
            .chain(tone(20, 60, 20_000.0))
            .collect();
        let at = find_drop(RATE, &song).expect("a drop");
        assert!((at - 20.0).abs() <= 0.25, "{at}");
        let even: Vec<_> = tone(0, 60, 9_000.0).collect();
        assert_eq!(find_drop(RATE, &even), None);
        assert_eq!(find_drop(RATE, &even[..100]), None);
    }

    /// A fresh directory for one test.
    pub(crate) fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sortie-music-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    /// Writes a 16-bit PCM WAV file.
    pub(crate) fn write_wav(path: &Path, rate: u32, channels: u16, samples: &[i16]) {
        let data_len = (samples.len() * 2) as u32;
        let mut b = Vec::new();
        b.extend(b"RIFF");
        b.extend((36 + data_len).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(channels.to_le_bytes());
        b.extend(rate.to_le_bytes());
        b.extend((rate * u32::from(channels) * 2).to_le_bytes());
        b.extend((channels * 2).to_le_bytes());
        b.extend(16u16.to_le_bytes());
        b.extend(b"data");
        b.extend(data_len.to_le_bytes());
        for s in samples {
            b.extend(s.to_le_bytes());
        }
        std::fs::write(path, b).expect("write wav");
    }

    fn decode(path: &Path) -> Result<StereoPcm, MusicError> {
        decode_file(path, &AtomicBool::new(false))
    }

    #[test]
    fn scan_finds_only_music_sorted_by_name() {
        let dir = temp_dir("scan");
        for f in ["b.MP3", "a.wav", "cover.jpg", "C.mp3"] {
            std::fs::write(dir.join(f), b"").expect("write");
        }
        std::fs::create_dir(dir.join("folder.mp3")).expect("dir");
        let names: Vec<_> = scan_dir(&dir)
            .expect("scan")
            .into_iter()
            .map(|t| t.name)
            .collect();
        assert_eq!(names, ["a", "b", "C"]);
        assert!(scan_dir(&dir.join("missing")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn names_use_characters_the_font_has() {
        assert_eq!(display_name("Song  ‘90 “live”"), "Song '90 \"live\"");
    }

    #[test]
    fn wav_decodes_stereo_and_widens_mono() {
        let dir = temp_dir("wav");
        let stereo = dir.join("stéréo.wav");
        write_wav(&stereo, 48_000, 2, &[100, -200, 300, -400]);
        let pcm = decode(&stereo).expect("stereo");
        assert_eq!(pcm.sample_rate, 48_000);
        assert_eq!(pcm.frames, [[100, -200], [300, -400]]);

        let mono = dir.join("mono.wav");
        write_wav(&mono, 22_050, 1, &[1000, -1000]);
        assert_eq!(
            decode(&mono).expect("mono").frames,
            [[1000, 1000], [-1000, -1000]]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_sample_format_reads_full_scale() {
        let read = |format, bytes: &[u8]| {
            let (width, to_i16) = sample_reader(format);
            assert_eq!(width, bytes.len());
            to_i16(bytes)
        };
        assert_eq!(read(AudioFormat::U8, &[0]), i16::MIN);
        assert_eq!(read(AudioFormat::U8, &[128]), 0);
        assert_eq!(read(AudioFormat::S8, &[0x80]), i16::MIN);
        assert_eq!(read(AudioFormat::U16LSB, &[0, 0]), i16::MIN);
        assert_eq!(read(AudioFormat::U16MSB, &[0x80, 0]), 0);
        assert_eq!(read(AudioFormat::S16LSB, &[1, 0]), 1);
        assert_eq!(read(AudioFormat::S16MSB, &[0, 1]), 1);
        assert_eq!(read(AudioFormat::S32LSB, &i32::MAX.to_le_bytes()), i16::MAX);
        assert_eq!(read(AudioFormat::S32MSB, &i32::MIN.to_be_bytes()), i16::MIN);
        assert_eq!(read(AudioFormat::F32LSB, &1.0f32.to_le_bytes()), i16::MAX);
        assert_eq!(
            read(AudioFormat::F32MSB, &(-9.0f32).to_be_bytes()),
            i16::MIN
        );
    }

    #[test]
    fn mp3_decodes_to_its_length() {
        let dir = temp_dir("mp3");
        let path = dir.join("silence.mp3");
        // MPEG-1 Layer III, 128 kbit/s, 44.1 kHz stereo; an all-zero body is
        // a valid silent frame of 1152 samples.
        let mut frame = vec![0u8; 417];
        frame[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        std::fs::write(&path, frame.repeat(20)).expect("write");
        let pcm = decode(&path).expect("mp3");
        assert_eq!(pcm.sample_rate, 44_100);
        assert_eq!(pcm.frames.len(), 20 * 1152);
        assert!(matches!(
            decode_file(&path, &AtomicBool::new(true)),
            Err(MusicError::Cancelled)
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_files_are_errors_not_panics() {
        let dir = temp_dir("bad");
        for name in ["junk.wav", "junk.mp3", "empty.wav", "empty.mp3", "a.ogg"] {
            let path = dir.join(name);
            let body: &[u8] = if name.starts_with("empty") {
                b""
            } else {
                b"this is not audio"
            };
            std::fs::write(&path, body).expect("write");
            assert!(decode(&path).is_err(), "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn voice(frames: Vec<[i16; 2]>, speed: f32) -> MusicVoice {
        let mut v = MusicVoice::default();
        v.replace(StereoPcm::new(1000, frames).ok());
        v.set(true, 1.0, speed);
        v
    }

    #[test]
    fn half_speed_takes_twice_as_long() {
        let count = |speed: f32| {
            let mut v = voice(vec![[1000, 1000]; 500], speed);
            let mut n = 0;
            while !v.status().expect("track").finished {
                v.next_frame(1000.0, 1.0);
                n += 1;
            }
            n
        };
        assert_eq!(count(1.0), 500);
        assert_eq!(count(0.5), 1000);
    }

    #[test]
    fn channels_stay_separate_and_pause_holds_the_position() {
        let mut v = voice(vec![[16_000, 0]; 1000], 1.0);
        let [l, r] = v.next_frame(1000.0, 1.0);
        assert!(l > 0.1 && r == 0.0, "{l} {r}");
        v.set(false, 1.0, 1.0);
        let before = v.status();
        for _ in 0..50 {
            assert_eq!(v.next_frame(1000.0, 1.0), [0.0, 0.0]);
        }
        assert_eq!(v.status(), before);
    }

    #[test]
    fn warnings_duck_the_music() {
        let mut v = voice(vec![[16_000; 2]; 4000], 1.0);
        let normal = v.next_frame(1000.0, 1.0)[0];
        v.set_ducked(true);
        let mut ducked = normal;
        for _ in 0..200 {
            ducked = v.next_frame(1000.0, 1.0)[0];
        }
        assert!((ducked / normal - DUCKED).abs() < 0.01);
    }
}
