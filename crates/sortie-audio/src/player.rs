//! The music player: playlist order, settings and background loading. It
//! drives the mixer's music voice through [`AudioEngine`].

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use serde::{Deserialize, Serialize};
use sortie_core::rng::SplitMix64;

use crate::engine::AudioEngine;
use crate::music::{self, MusicError, MusicStatus, StereoPcm, Track};

/// How long a notice such as the track name stays up, in seconds.
const NOTICE_S: f32 = 4.0;
/// How long the music takes to give way to the game, and to come back, seconds.
const HUSH_S: f32 = 2.5;
/// "Previous" restarts the track instead when further in than this.
const RESTART_AFTER_S: f64 = 3.0;

/// What happens when a track ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RepeatMode {
    /// Stop after the last track.
    Off,
    /// Start the list again.
    #[default]
    All,
    /// Play the same track again.
    One,
}

impl RepeatMode {
    /// The next mode in the order the player screen cycles through.
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }
}

/// Player settings, saved between runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MusicSettings {
    /// Volume, 0 to 100.
    pub volume_percent: u8,
    /// Playback speed; below 100 is slower and lower in pitch.
    pub speed_percent: u8,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    /// Start playing when the game launches.
    pub play_at_launch: bool,
}

impl MusicSettings {
    /// Slowest and fastest speeds offered, in percent.
    pub const SPEED_RANGE: (u8, u8) = (50, 150);

    fn clamped(mut self) -> Self {
        self.volume_percent = self.volume_percent.min(100);
        self.speed_percent = self
            .speed_percent
            .clamp(Self::SPEED_RANGE.0, Self::SPEED_RANGE.1);
        self
    }
}

impl Default for MusicSettings {
    fn default() -> Self {
        Self {
            volume_percent: 70,
            speed_percent: 100,
            shuffle: false,
            repeat: RepeatMode::All,
            play_at_launch: false,
        }
    }
}

/// What the player is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayState {
    #[default]
    Stopped,
    /// Decoding the current track in the background.
    Loading,
    Playing,
    Paused,
}

#[derive(Debug)]
struct Loader {
    result: Receiver<Result<StereoPcm, MusicError>>,
    cancel: Arc<AtomicBool>,
}

impl Loader {
    fn start(path: PathBuf) -> std::io::Result<Self> {
        let (tx, result) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        std::thread::Builder::new()
            .name("music-decode".to_owned())
            .spawn(move || {
                // The receiver is gone if the user already chose another track.
                let _ = tx.send(music::decode_file(&path, &flag));
            })?;
        Ok(Self { result, cancel })
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Plays the tracks in the user's music folder.
#[derive(Debug)]
pub struct MusicPlayer {
    /// Settings; call [`Self::save_settings`] after the user changes them.
    pub settings: MusicSettings,
    dir: PathBuf,
    settings_path: PathBuf,
    tracks: Vec<Track>,
    /// Tracks that failed to load, with the reason; skipped when advancing.
    failed: Vec<Option<String>>,
    /// Play order as indices into `tracks`.
    order: Vec<usize>,
    current: Option<usize>,
    state: PlayState,
    loader: Option<Loader>,
    /// The game needs the quiet, and how far the music has given way, 0 to 1.
    hushed: bool,
    gone: f32,
    status: MusicStatus,
    notice: Option<(String, f32)>,
    rng: SplitMix64,
}

impl MusicPlayer {
    /// Opens the player on `<config_dir>/music`, with its settings in
    /// `<config_dir>/music.ron`. Nothing is created or played yet.
    pub fn new(config_dir: &Path, shuffle_seed: u64) -> Self {
        let settings_path = config_dir.join("music.ron");
        let mut player = Self {
            settings: load_settings(&settings_path),
            dir: config_dir.join("music"),
            settings_path,
            tracks: Vec::new(),
            failed: Vec::new(),
            order: Vec::new(),
            current: None,
            state: PlayState::Stopped,
            loader: None,
            hushed: false,
            gone: 0.0,
            status: MusicStatus::default(),
            notice: None,
            rng: SplitMix64::new(shuffle_seed),
        };
        player.rescan();
        player
    }

    /// The folder tracks are read from.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Creates the music folder if it is missing, so the user can find it.
    pub fn create_dir(&self) {
        if let Err(e) = std::fs::create_dir_all(&self.dir) {
            tracing::warn!("could not create {}: {e}", self.dir.display());
        }
    }

    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    /// Why track `index` would not load, if it failed.
    pub fn failure(&self, index: usize) -> Option<&str> {
        self.failed.get(index)?.as_deref()
    }

    /// Index of the chosen track.
    pub fn current(&self) -> Option<usize> {
        self.current
    }

    /// Name of the chosen track.
    pub fn current_name(&self) -> Option<&str> {
        Some(self.tracks.get(self.current?)?.name.as_str())
    }

    pub fn state(&self) -> PlayState {
        self.state
    }

    /// Position and length of the loaded track.
    pub fn status(&self) -> MusicStatus {
        self.status
    }

    /// Short message to show in flight, for a few seconds after a change.
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_ref().map(|(text, _)| text.as_str())
    }

    fn notify(&mut self, text: String) {
        self.notice = Some((text, NOTICE_S));
    }

    /// Reads the folder again, keeping the current track if it is still there.
    pub fn rescan(&mut self) {
        let playing = self
            .current
            .and_then(|i| self.tracks.get(i))
            .map(|t| t.path.clone());
        self.tracks = match music::scan_dir(&self.dir) {
            Ok(tracks) => tracks,
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    tracing::warn!("could not read {}: {e}", self.dir.display());
                }
                Vec::new()
            }
        };
        self.failed = vec![None; self.tracks.len()];
        self.current = playing.and_then(|p| self.tracks.iter().position(|t| t.path == p));
        self.reorder();
    }

    /// Turns shuffle on or off without interrupting the current track.
    pub fn toggle_shuffle(&mut self) {
        self.settings.shuffle = !self.settings.shuffle;
        self.reorder();
    }

    fn reorder(&mut self) {
        self.order = (0..self.tracks.len()).collect();
        if !self.settings.shuffle {
            return;
        }
        for i in (1..self.order.len()).rev() {
            let j = self.rng.below(i as u32 + 1) as usize;
            self.order.swap(i, j);
        }
        // Start the shuffled list from what is playing, so all others follow.
        if let Some(pos) = self.order.iter().position(|&t| Some(t) == self.current) {
            self.order.swap(0, pos);
        }
    }

    /// Next playable track in play order, `None` at the end unless `wrap`.
    fn neighbour(&self, forward: bool, wrap: bool) -> Option<usize> {
        let n = self.order.len();
        let here = self
            .current
            .and_then(|c| self.order.iter().position(|&t| t == c));
        (0..n)
            .map(|k| match (here, forward) {
                (Some(h), true) => h + 1 + k,
                (Some(h), false) => h + 2 * n - 1 - k,
                (None, true) => k,
                (None, false) => n - 1 - k,
            })
            .take_while(|&p| wrap || p < n)
            .map(|p| self.order[p % n])
            .find(|&t| self.failed[t].is_none())
    }

    /// Fades the music out and holds it, or lets it go on from there.
    pub fn hush(&mut self, hushed: bool) {
        self.hushed = hushed;
    }

    /// Loads and plays track `index` from its start.
    pub fn play(&mut self, index: usize, audio: &mut AudioEngine) {
        let Some(track) = self.tracks.get(index) else {
            return;
        };
        if !audio.is_active() {
            self.notify("No sound device, so music cannot play".to_owned());
            return;
        }
        audio.set_music_track(None);
        self.failed[index] = None;
        self.status = MusicStatus::default();
        self.current = Some(index);
        match Loader::start(track.path.clone()) {
            Ok(loader) => {
                self.loader = Some(loader);
                self.state = PlayState::Loading;
            }
            Err(e) => self.load_failed(index, e.to_string()),
        }
    }

    /// Plays, pauses or resumes.
    pub fn toggle(&mut self, audio: &mut AudioEngine) {
        match self.state {
            PlayState::Playing => {
                self.state = PlayState::Paused;
                self.notify("Music paused".to_owned());
            }
            PlayState::Paused => {
                self.state = PlayState::Playing;
                self.announce();
            }
            PlayState::Loading => self.stop(audio),
            PlayState::Stopped => {
                if self.tracks.is_empty() {
                    self.rescan();
                }
                let failed_before = self.current.is_some_and(|c| self.failed[c].is_some());
                match self.current.filter(|_| !failed_before) {
                    Some(c) => self.play(c, audio),
                    None => self.next(audio),
                }
            }
        }
    }

    /// Skips to the next track.
    pub fn next(&mut self, audio: &mut AudioEngine) {
        match self.neighbour(true, true) {
            Some(i) => self.play(i, audio),
            None => self.nothing_to_play(),
        }
    }

    /// Restarts the track, or goes to the previous one near its start.
    pub fn previous(&mut self, audio: &mut AudioEngine) {
        let has_track = matches!(self.state, PlayState::Playing | PlayState::Paused);
        if has_track && self.status.position_s > RESTART_AFTER_S {
            audio.restart_music();
            self.state = PlayState::Playing;
            self.announce();
            return;
        }
        match self.neighbour(false, true) {
            Some(i) => self.play(i, audio),
            None => self.nothing_to_play(),
        }
    }

    fn nothing_to_play(&mut self) {
        self.notify(if self.tracks.is_empty() {
            "No music yet. Add WAV or MP3 files to the music folder".to_owned()
        } else {
            "None of the music files could be played".to_owned()
        });
    }

    /// Stops and unloads the track.
    pub fn stop(&mut self, audio: &mut AudioEngine) {
        self.loader = None;
        self.state = PlayState::Stopped;
        self.status = MusicStatus::default();
        audio.set_music_track(None);
    }

    fn announce(&mut self) {
        if let Some(name) = self.current_name() {
            let text = format!("Playing: {name}");
            self.notify(text);
        }
    }

    fn load_failed(&mut self, index: usize, reason: String) {
        let name = &self.tracks[index].name;
        tracing::warn!("could not play {name}: {reason}");
        let text = format!("Could not play {name}");
        self.notify(text);
        self.failed[index] = Some(reason);
        self.loader = None;
        self.state = PlayState::Stopped;
    }

    /// Call once per frame: finishes loading, advances at the end of a track
    /// and passes the settings to the mixer.
    pub fn update(&mut self, audio: &mut AudioEngine, dt_s: f32) {
        if let Some((_, left)) = &mut self.notice {
            *left -= dt_s;
            if *left <= 0.0 {
                self.notice = None;
            }
        }
        if let Some(loader) = &self.loader {
            let result = match loader.result.try_recv() {
                Ok(r) => Some(r.map_err(|e| e.to_string())),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err("the decoder failed".to_owned())),
            };
            match (result, self.current) {
                (Some(Ok(pcm)), _) => {
                    self.loader = None;
                    audio.set_music_track(Some(pcm));
                    self.state = PlayState::Playing;
                    self.announce();
                }
                (Some(Err(reason)), Some(index)) => {
                    self.load_failed(index, reason);
                    // Carry on with the rest of the list.
                    if let Some(i) = self.neighbour(true, false) {
                        self.play(i, audio);
                    }
                }
                // The file vanished from the list while it was loading.
                (Some(Err(_)), None) => self.stop(audio),
                (None, _) => {}
            }
        }
        let step = dt_s / HUSH_S;
        self.gone = (self.gone + if self.hushed { step } else { -step }).clamp(0.0, 1.0);
        audio.set_music(
            self.state == PlayState::Playing && self.gone < 1.0,
            f32::from(self.settings.volume_percent) / 100.0 * (1.0 - self.gone),
            f32::from(self.settings.speed_percent) / 100.0,
        );
        if self.state == PlayState::Playing
            && let Some(status) = audio.music_status()
        {
            self.status = status;
            if status.finished {
                self.track_ended(audio);
            }
        }
    }

    fn track_ended(&mut self, audio: &mut AudioEngine) {
        if self.settings.repeat == RepeatMode::One {
            audio.restart_music();
            return;
        }
        let wrap = self.settings.repeat == RepeatMode::All;
        match self.neighbour(true, wrap) {
            // A one-track list repeats without decoding it again.
            Some(i) if Some(i) == self.current => audio.restart_music(),
            Some(i) => self.play(i, audio),
            None => {
                self.stop(audio);
                // The next press of play starts the list from the top.
                self.current = None;
            }
        }
    }

    /// Writes the settings; a failure is logged, not fatal.
    pub fn save_settings(&self) {
        if let Err(e) = self.try_save() {
            tracing::warn!("could not save {}: {e}", self.settings_path.display());
        }
    }

    fn try_save(&self) -> Result<(), String> {
        let text = ron::ser::to_string_pretty(&self.settings, ron::ser::PrettyConfig::default())
            .map_err(|e| e.to_string())?;
        if let Some(parent) = self.settings_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&self.settings_path, text).map_err(|e| e.to_string())
    }
}

fn load_settings(path: &Path) -> MusicSettings {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!("could not read {}: {e}", path.display());
            }
            return MusicSettings::default();
        }
    };
    match ron::from_str::<MusicSettings>(&text) {
        Ok(s) => s.clamped(),
        Err(e) => {
            tracing::warn!("ignoring invalid {}: {e}", path.display());
            MusicSettings::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::music::tests::{temp_dir, write_wav};
    use std::time::{Duration, Instant};

    /// A config directory whose music folder holds `names`.
    fn library(test: &str, names: &[&str]) -> PathBuf {
        let dir = temp_dir(test);
        std::fs::create_dir_all(dir.join("music")).expect("music dir");
        for n in names {
            write_wav(&dir.join("music").join(n), 8_000, 1, &[8_000; 800]);
        }
        dir
    }

    #[test]
    fn settings_survive_a_restart_and_bad_values_are_clamped() {
        let dir = library("settings", &[]);
        let mut p = MusicPlayer::new(&dir, 1);
        assert_eq!(p.settings, MusicSettings::default());
        assert!(!p.settings.play_at_launch, "music must be opt-in");
        p.settings.speed_percent = 80;
        p.settings.repeat = RepeatMode::One;
        p.save_settings();
        assert_eq!(MusicPlayer::new(&dir, 1).settings, p.settings);

        std::fs::write(
            dir.join("music.ron"),
            "(volume_percent: 250, speed_percent: 1)",
        )
        .expect("write");
        let s = MusicPlayer::new(&dir, 1).settings;
        assert_eq!((s.volume_percent, s.speed_percent), (100, 50));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn order_wraps_skips_failures_and_shuffle_visits_everything() {
        let dir = library("order", &["a.wav", "b.wav", "c.wav", "d.wav"]);
        let mut p = MusicPlayer::new(&dir, 7);
        assert_eq!(p.neighbour(true, false), Some(0));
        p.current = Some(3);
        assert_eq!(p.neighbour(true, false), None);
        assert_eq!(p.neighbour(true, true), Some(0));
        assert_eq!(p.neighbour(false, true), Some(2));
        p.failed[0] = Some("bad".to_owned());
        assert_eq!(p.neighbour(true, true), Some(1));
        p.failed[0] = None;

        p.toggle_shuffle();
        let mut seen = vec![3];
        while let Some(i) = p.neighbour(true, false) {
            seen.push(i);
            p.current = Some(i);
        }
        seen.sort_unstable();
        assert_eq!(seen, [0, 1, 2, 3]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_hush_fades_the_music_out_and_lets_it_come_back() {
        let dir = library("hush", &["a.wav"]);
        let mut p = MusicPlayer::new(&dir, 1);
        let mut audio = AudioEngine::silent();
        p.state = PlayState::Playing;
        let mut heard = |p: &mut MusicPlayer, hushed: bool, steps: u32| {
            p.hush(hushed);
            (0..steps).for_each(|_| p.update(&mut audio, 0.1));
            1.0 - p.gone
        };
        assert_eq!(heard(&mut p, false, 5), 1.0);
        let half = heard(&mut p, true, 12);
        assert!((0.4..0.6).contains(&half), "not at once: {half}");
        assert_eq!(heard(&mut p, true, 20), 0.0);
        assert_eq!(p.state, PlayState::Playing, "it only waits");
        assert_eq!(heard(&mut p, false, 30), 1.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rescan_keeps_the_current_track() {
        let dir = library("rescan", &["b.wav"]);
        let mut p = MusicPlayer::new(&dir, 1);
        p.current = Some(0);
        write_wav(&dir.join("music/a.wav"), 8_000, 1, &[0; 8]);
        p.rescan();
        assert_eq!(p.current_name(), Some("b"));
        std::fs::remove_file(dir.join("music/b.wav")).expect("remove");
        p.rescan();
        assert_eq!(p.current(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn without_a_sound_device_it_says_so() {
        let dir = library("silent", &["a.wav"]);
        let mut p = MusicPlayer::new(&dir, 1);
        let mut audio = AudioEngine::silent();
        p.toggle(&mut audio);
        assert_eq!(p.state(), PlayState::Stopped);
        assert!(p.notice().is_some_and(|n| n.contains("No sound device")));
        p.update(&mut audio, NOTICE_S + 1.0);
        assert_eq!(p.notice(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Whole path on SDL's dummy device, which consumes audio in real time.
    #[test]
    fn plays_skips_a_bad_file_and_advances() {
        sdl2::hint::set("SDL_AUDIODRIVER", "dummy");
        let sdl = sdl2::init().expect("sdl");
        let mut audio = AudioEngine::new_or_silent(&sdl);
        assert!(audio.is_active());
        let dir = library("e2e", &["a.wav", "c.wav"]);
        std::fs::write(dir.join("music/b.mp3"), b"not music").expect("write");
        let mut p = MusicPlayer::new(&dir, 1);
        p.settings.repeat = RepeatMode::Off;
        p.toggle(&mut audio);

        let started = Instant::now();
        let mut played = Vec::new();
        while p.state() != PlayState::Stopped || played.is_empty() {
            assert!(started.elapsed() < Duration::from_secs(20), "{p:?}");
            p.update(&mut audio, 0.005);
            if p.state() == PlayState::Playing && played.last() != p.current().as_ref() {
                played.extend(p.current());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(played, [0, 2]);
        assert!(p.failure(1).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn minimal_and_extra_field_music_settings_load_cleanly() {
        let dir = library("compat", &[]);
        std::fs::write(dir.join("music.ron"), "(shuffle: true, unknown_legacy: 1)").expect("write");
        let s = MusicPlayer::new(&dir, 1).settings;
        assert!(s.shuffle);
        assert_eq!(s.volume_percent, MusicSettings::default().volume_percent);
        assert_eq!(s.speed_percent, MusicSettings::default().speed_percent);
        assert_eq!(s.repeat, RepeatMode::All);
        assert!(!s.play_at_launch);

        std::fs::write(dir.join("music.ron"), "()").expect("write empty");
        assert_eq!(MusicPlayer::new(&dir, 1).settings, MusicSettings::default());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
