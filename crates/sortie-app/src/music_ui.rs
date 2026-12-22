//! The music player screen: transport, settings and the track list.

use sdl2::keyboard::Keycode;
use sortie_audio::{AudioEngine, MusicPlayer, MusicSettings, PlayState, RepeatMode};
use sortie_render::ui_overlay::{PanelKind, UiPanel, UiRow, UiSlider};

/// Rows above the track list, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Setting {
    NowPlaying,
    Volume,
    Speed,
    Shuffle,
    Repeat,
    PlayAtLaunch,
    Rescan,
}

impl Setting {
    const ALL: [Self; 7] = [
        Self::NowPlaying,
        Self::Volume,
        Self::Speed,
        Self::Shuffle,
        Self::Repeat,
        Self::PlayAtLaunch,
        Self::Rescan,
    ];
}

/// Step of the volume and speed sliders, in percent.
const STEP: i16 = 5;

/// Cursor state of the music player screen.
#[derive(Debug, Default)]
pub struct MusicUi {
    /// Whether the screen is showing.
    pub open: bool,
    selected: usize,
}

impl MusicUi {
    /// Opens the screen and picks up files added since the last scan.
    pub fn open(&mut self, player: &mut MusicPlayer) {
        player.create_dir();
        player.rescan();
        self.open = true;
        self.selected = 0;
    }

    /// Moves the cursor to row `index` (mouse hover).
    pub fn select(&mut self, index: usize) {
        self.selected = index;
    }

    /// Handles one key press.
    pub fn handle_key(&mut self, key: Keycode, player: &mut MusicPlayer, audio: &mut AudioEngine) {
        let settings = Setting::ALL.len();
        let rows = settings + player.tracks().len();
        match key {
            Keycode::Escape | Keycode::F4 => {
                player.save_settings();
                self.open = false;
            }
            Keycode::Up => self.selected = self.selected.saturating_sub(1),
            Keycode::Down => self.selected = (self.selected + 1).min(rows - 1),
            Keycode::Tab if self.selected >= settings => self.selected = 0,
            Keycode::Tab if rows > settings => {
                self.selected = settings + player.current().unwrap_or(0);
            }
            Keycode::P => player.toggle(audio),
            Keycode::Period => player.next(audio),
            Keycode::Comma => player.previous(audio),
            Keycode::Left => self.adjust(player, -STEP),
            Keycode::Right => self.adjust(player, STEP),
            Keycode::Return | Keycode::Space => self.activate(player, audio),
            _ => {}
        }
        // A rescan can shorten the list.
        self.selected = self
            .selected
            .min(settings + player.tracks().len().max(1) - 1);
        if player.tracks().is_empty() {
            self.selected = self.selected.min(settings - 1);
        }
    }

    fn adjust(&self, player: &mut MusicPlayer, step: i16) {
        let s = &mut player.settings;
        let (lo, hi) = MusicSettings::SPEED_RANGE;
        match Setting::ALL.get(self.selected) {
            Some(Setting::Volume) => s.volume_percent = stepped(s.volume_percent, step, 0, 100),
            Some(Setting::Speed) => s.speed_percent = stepped(s.speed_percent, step, lo, hi),
            _ => {}
        }
    }

    fn activate(&self, player: &mut MusicPlayer, audio: &mut AudioEngine) {
        let Some(setting) = Setting::ALL.get(self.selected) else {
            player.play(self.selected - Setting::ALL.len(), audio);
            return;
        };
        let s = &mut player.settings;
        let (lo, hi) = MusicSettings::SPEED_RANGE;
        match setting {
            Setting::NowPlaying => player.toggle(audio),
            // Mouse and pad users step upwards, wrapping at the top.
            Setting::Volume if s.volume_percent >= 100 => s.volume_percent = 0,
            Setting::Speed if s.speed_percent >= hi => s.speed_percent = lo,
            Setting::Volume | Setting::Speed => self.adjust(player, STEP),
            Setting::Shuffle => player.toggle_shuffle(),
            Setting::Repeat => s.repeat = s.repeat.next(),
            Setting::PlayAtLaunch => s.play_at_launch = !s.play_at_launch,
            Setting::Rescan => player.rescan(),
        }
    }

    /// Builds the panel for the overlay pass.
    pub fn build_panel(&self, player: &MusicPlayer) -> UiPanel {
        let tracks = player.tracks();
        let mut rows: Vec<UiRow> = Setting::ALL
            .iter()
            .enumerate()
            .map(|(i, &setting)| UiRow {
                selected: self.selected == i,
                ..setting_row(setting, player)
            })
            .collect();
        for (i, track) in tracks.iter().enumerate() {
            let failure = player.failure(i);
            let value = match failure {
                Some(reason) => format!("Cannot play: {reason}"),
                None if player.current() == Some(i) => state_label(player.state()).to_owned(),
                None => String::new(),
            };
            rows.push(UiRow {
                label: track.name.clone(),
                value,
                selected: self.selected == rows.len(),
                ..UiRow::default()
            });
        }
        let mut sections = vec![(0, "Player".to_owned())];
        if !tracks.is_empty() {
            sections.push((Setting::ALL.len(), format!("Tracks ({})", tracks.len())));
        }
        UiPanel {
            title: "Music".to_owned(),
            subtitle: format!("Folder: {}", player.dir().display()),
            rows,
            footer: vec![
                if tracks.is_empty() {
                    "Put WAV or MP3 files in the folder above, then choose Rescan folder.".to_owned()
                } else {
                    "Speed changes the pitch too, like a tape.".to_owned()
                },
                "Up/Down Select | Left/Right Adjust | Enter Choose | Tab Player/tracks | P Play/pause | , Previous | . Next | Esc Close"
                    .to_owned(),
            ],
            dim_background: true,
            kind: PanelKind::Table,
            sections,
        }
    }
}

fn stepped(value: u8, step: i16, lo: u8, hi: u8) -> u8 {
    (i16::from(value) + step).clamp(i16::from(lo), i16::from(hi)) as u8
}

fn state_label(state: PlayState) -> &'static str {
    match state {
        PlayState::Stopped => "Stopped",
        PlayState::Loading => "Loading",
        PlayState::Playing => "Playing",
        PlayState::Paused => "Paused",
    }
}

fn on_off(on: bool) -> String {
    if on { "On" } else { "Off" }.to_owned()
}

fn setting_row(setting: Setting, player: &MusicPlayer) -> UiRow {
    let s = &player.settings;
    let (label, value, slider) = match setting {
        Setting::NowPlaying => {
            let status = player.status();
            let slider = (status.duration_s > 0.0).then(|| UiSlider {
                text: clock(status.position_s),
                permille: (status.position_s / status.duration_s * 1000.0) as u16,
            });
            let label = state_label(player.state());
            let name = player
                .current_name()
                .unwrap_or(if player.tracks().is_empty() {
                    "No tracks yet"
                } else {
                    "Press Enter to play"
                });
            (label, name.to_owned(), slider)
        }
        Setting::Volume => (
            "Volume",
            String::new(),
            Some(UiSlider {
                text: format!("{}%", s.volume_percent),
                permille: u16::from(s.volume_percent) * 10,
            }),
        ),
        Setting::Speed => {
            let (lo, hi) = MusicSettings::SPEED_RANGE;
            let value = match s.speed_percent {
                100 => "Normal",
                p if p < 100 => "Slowed",
                _ => "Sped up",
            };
            let slider = UiSlider {
                text: format!("{}%", s.speed_percent),
                permille: u16::from(s.speed_percent - lo) * 1000 / u16::from(hi - lo),
            };
            ("Speed", value.to_owned(), Some(slider))
        }
        Setting::Shuffle => ("Shuffle", on_off(s.shuffle), None),
        Setting::Repeat => {
            let value = match s.repeat {
                RepeatMode::Off => "Off",
                RepeatMode::All => "All tracks",
                RepeatMode::One => "This track",
            };
            ("Repeat", value.to_owned(), None)
        }
        Setting::PlayAtLaunch => ("Play at launch", on_off(s.play_at_launch), None),
        Setting::Rescan => {
            let value = match player.tracks().len() {
                0 => "No tracks found".to_owned(),
                1 => "1 track".to_owned(),
                n => format!("{n} tracks"),
            };
            ("Rescan folder", value, None)
        }
    };
    UiRow {
        label: label.to_owned(),
        value,
        slider,
        ..UiRow::default()
    }
}

/// Minutes and seconds, e.g. `3:07`.
fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!("{}:{:02}", total / 60, total % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Player over a folder holding `names` (empty files; nothing is decoded).
    fn player(test: &str, names: &[&str]) -> (std::path::PathBuf, MusicPlayer) {
        let dir =
            std::env::temp_dir().join(format!("sortie-music-ui-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("music")).expect("temp dir");
        for n in names {
            std::fs::write(dir.join("music").join(n), b"").expect("write");
        }
        let player = MusicPlayer::new(&dir, 1);
        (dir, player)
    }

    #[test]
    fn keys_adjust_settings_and_closing_saves_them() {
        let (dir, mut p) = player("keys", &["a.mp3"]);
        let mut audio = AudioEngine::silent();
        let mut ui = MusicUi::default();
        ui.open(&mut p);
        for key in [
            Keycode::Down,
            Keycode::Left, // volume 65
            Keycode::Down,
            Keycode::Left,
            Keycode::Left, // speed 90
            Keycode::Down,
            Keycode::Return, // shuffle on
            Keycode::Escape,
        ] {
            ui.handle_key(key, &mut p, &mut audio);
        }
        assert!(!ui.open);
        let saved = MusicPlayer::new(&dir, 1).settings;
        assert_eq!((saved.volume_percent, saved.speed_percent), (65, 90));
        assert!(saved.shuffle);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cursor_stays_on_a_row_when_tracks_disappear() {
        let (dir, mut p) = player("shrink", &["a.mp3", "b.mp3"]);
        let mut audio = AudioEngine::silent();
        let mut ui = MusicUi::default();
        ui.open(&mut p);
        ui.handle_key(Keycode::Tab, &mut p, &mut audio);
        assert_eq!(ui.selected, Setting::ALL.len());
        ui.handle_key(Keycode::Down, &mut p, &mut audio);
        let panel = ui.build_panel(&p);
        assert_eq!(panel.rows.iter().filter(|r| r.selected).count(), 1);
        assert_eq!(panel.rows.last().map(|r| r.label.as_str()), Some("b"));

        std::fs::remove_dir_all(dir.join("music")).expect("remove");
        p.rescan();
        ui.handle_key(Keycode::Down, &mut p, &mut audio);
        assert_eq!(ui.selected, Setting::ALL.len() - 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
