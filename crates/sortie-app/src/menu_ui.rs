//! Start menu, pause menu, mission objectives banner and post-sortie debrief UI.

use sdl2::keyboard::Keycode;
use sortie_render::ui_overlay::{PanelKind, UiBanner, UiPanel, UiRow};
use sortie_script::{MissionOutcome, MissionUpdate, desc::MissionEntry};
use sortie_sim::combat::CombatWorld;

/// Description of the Music item.
const MUSIC_HELP: &str = "Play your own WAV and MP3 files while you fly.";

/// The Macarena item, shown on the start menu when the user has the song.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacarenaItem {
    /// No such track in the music folder.
    Hidden,
    /// Ready to play.
    Ready,
    /// Playing now.
    Playing,
}

/// Items of the start menu below the missions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StartItem {
    FreeFlight,
    Controls,
    Music,
    Macarena,
    Quit,
}

/// Top-level screen state of the game binary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuScreen {
    /// Launch menu choosing a mission, free flight, controls, or quit.
    Start,
    /// Actively flying / fighting.
    Playing,
    /// In-flight pause dialog.
    Pause,
    /// Post-sortie mission win/lose debrief screen.
    Debrief,
}

/// Command emitted when the user activates a menu item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuAction {
    /// Start a discovered Lua mission by index into `missions`.
    StartMission(usize),
    /// Start airborne free flight over Sierra Range.
    StartFreeFlight,
    /// Resume current flight.
    Resume,
    /// Restart the active mission (or free flight).
    Restart,
    /// Open the Controls & Calibration overlay.
    OpenControls,
    /// Open the music player.
    OpenMusic,
    /// Play or pause the Macarena.
    ToggleMacarena,
    /// Return to the Start Menu.
    BackToStart,
    /// Exit the application.
    Quit,
}

/// Stateful controller for Start, Pause and Debrief overlays.
#[derive(Debug)]
pub struct MenuUi {
    /// Active screen.
    pub screen: MenuScreen,
    selected: usize,
    macarena: MacarenaItem,
    /// Remember which screen opened the Controls overlay so closing returns there.
    return_after_controls: MenuScreen,
}

impl MenuUi {
    /// Creates a new menu controller starting on `initial`.
    pub fn new(initial: MenuScreen) -> Self {
        Self {
            screen: initial,
            selected: 0,
            macarena: MacarenaItem::Hidden,
            return_after_controls: initial,
        }
    }

    /// Switches to `screen` and resets cursor to row 0.
    pub fn set_screen(&mut self, screen: MenuScreen) {
        self.screen = screen;
        self.selected = 0;
    }

    /// Moves the cursor to item `index` (mouse hover).
    pub fn select(&mut self, index: usize) {
        self.selected = index;
    }

    /// Remembers the current screen before opening Controls.
    pub fn note_opening_controls(&mut self) {
        self.return_after_controls = self.screen;
    }

    /// Restores the screen that was open before Controls.
    pub fn restore_after_controls(&mut self) {
        self.screen = self.return_after_controls;
    }

    /// Shows, updates or hides the Macarena item.
    pub fn set_macarena(&mut self, item: MacarenaItem) {
        self.macarena = item;
    }

    fn start_items(&self) -> Vec<StartItem> {
        let mut items = vec![StartItem::FreeFlight, StartItem::Controls, StartItem::Music];
        if self.macarena != MacarenaItem::Hidden {
            items.push(StartItem::Macarena);
        }
        items.push(StartItem::Quit);
        items
    }

    fn item_count(&self, mission_count: usize) -> usize {
        match self.screen {
            MenuScreen::Start => mission_count + self.start_items().len(),
            MenuScreen::Pause => 6, // Resume + Restart + Controls + Music + Main Menu + Quit
            MenuScreen::Debrief => 3, // Restart + Main Menu + Quit
            MenuScreen::Playing => 0,
        }
    }

    /// Handles discrete menu key presses and returns an optional [`MenuAction`].
    pub fn handle_key(&mut self, key: Keycode, mission_count: usize) -> Option<MenuAction> {
        let count = self.item_count(mission_count);
        if count == 0 {
            return None;
        }
        match key {
            Keycode::Up | Keycode::W => {
                self.selected = self.selected.saturating_sub(1);
                None
            }
            Keycode::Down | Keycode::S => {
                self.selected = (self.selected + 1).min(count - 1);
                None
            }
            Keycode::Escape => match self.screen {
                MenuScreen::Start => Some(MenuAction::Quit),
                MenuScreen::Pause => Some(MenuAction::Resume),
                MenuScreen::Debrief => Some(MenuAction::BackToStart),
                MenuScreen::Playing => None,
            },
            Keycode::Return | Keycode::Space => match self.screen {
                MenuScreen::Start => {
                    if self.selected < mission_count {
                        Some(MenuAction::StartMission(self.selected))
                    } else {
                        self.start_items()
                            .get(self.selected - mission_count)
                            .map(|item| match item {
                                StartItem::FreeFlight => MenuAction::StartFreeFlight,
                                StartItem::Controls => MenuAction::OpenControls,
                                StartItem::Music => MenuAction::OpenMusic,
                                StartItem::Macarena => MenuAction::ToggleMacarena,
                                StartItem::Quit => MenuAction::Quit,
                            })
                    }
                }
                MenuScreen::Pause => match self.selected {
                    0 => Some(MenuAction::Resume),
                    1 => Some(MenuAction::Restart),
                    2 => Some(MenuAction::OpenControls),
                    3 => Some(MenuAction::OpenMusic),
                    4 => Some(MenuAction::BackToStart),
                    _ => Some(MenuAction::Quit),
                },
                MenuScreen::Debrief => match self.selected {
                    0 => Some(MenuAction::Restart),
                    1 => Some(MenuAction::BackToStart),
                    _ => Some(MenuAction::Quit),
                },
                MenuScreen::Playing => None,
            },
            _ => None,
        }
    }

    /// Builds the active modal [`UiPanel`] for Start, Pause or Debrief screens.
    pub fn build_panel(
        &self,
        missions: &[MissionEntry],
        mission_title: Option<&str>,
        mission_update: Option<&MissionUpdate>,
        world: &CombatWorld,
    ) -> Option<UiPanel> {
        match self.screen {
            MenuScreen::Playing => None,
            MenuScreen::Start => {
                let mut rows = Vec::new();
                for (i, m) in missions.iter().enumerate() {
                    rows.push(UiRow {
                        label: m.desc.title.clone(),
                        value: m.desc.briefing.clone(),
                        selected: self.selected == i,
                        accent: false,
                        ..UiRow::default()
                    });
                }
                for (i, item) in self.start_items().into_iter().enumerate() {
                    let (label, value) = match item {
                        StartItem::FreeFlight => (
                            "Free flight",
                            "Start airborne over the Owens Valley, below Mount Whitney. No objectives.",
                        ),
                        StartItem::Controls => (
                            "Controls",
                            "Bind keys, gamepad, stick and throttle; set deadzones and curves.",
                        ),
                        StartItem::Music => ("Music", MUSIC_HELP),
                        StartItem::Macarena if self.macarena == MacarenaItem::Playing => {
                            ("Macarena", "Playing. Press Enter to pause.")
                        }
                        StartItem::Macarena => {
                            ("Macarena", "Play the song and watch the jet dance.")
                        }
                        StartItem::Quit => ("Quit", "Close Sortie."),
                    };
                    rows.push(UiRow {
                        label: label.to_owned(),
                        value: value.to_owned(),
                        selected: self.selected == missions.len() + i,
                        ..UiRow::default()
                    });
                }
                Some(UiPanel {
                    title: "Sortie".to_owned(),
                    subtitle: "F-16C Block 50 · Sierra Range".to_owned(),
                    rows,
                    footer: vec![
                        "Up/Down Select | Enter Start | F2 Controls | F4 Music | Esc Quit"
                            .to_owned(),
                    ],
                    dim_background: false,
                    ..UiPanel::default()
                })
            }
            MenuScreen::Pause => {
                let items = [
                    ("Resume", "Return to the flight."),
                    ("Restart", "Start this mission again from the beginning."),
                    (
                        "Controls",
                        "Bind keys, gamepad, stick and throttle; set deadzones and curves.",
                    ),
                    ("Music", MUSIC_HELP),
                    ("Main menu", "Leave this flight and choose another."),
                    ("Quit", "Close Sortie."),
                ];
                let rows = items
                    .iter()
                    .enumerate()
                    .map(|(i, &(lbl, val))| UiRow {
                        label: lbl.to_owned(),
                        value: val.to_owned(),
                        selected: self.selected == i,
                        accent: false,
                        ..UiRow::default()
                    })
                    .collect();
                Some(UiPanel {
                    title: "Paused".to_owned(),
                    subtitle: mission_title.unwrap_or("Free flight").to_owned(),
                    rows,
                    footer: vec!["Up/Down Select | Enter Confirm | Esc Resume".to_owned()],
                    dim_background: true,
                    ..UiPanel::default()
                })
            }
            MenuScreen::Debrief => {
                let outcome = mission_update.map_or(MissionOutcome::Lost, |u| u.outcome);
                let won = outcome == MissionOutcome::Won;
                let p = world.player();
                let rounds_used = world
                    .gun_spec
                    .capacity_rounds
                    .saturating_sub(p.gun.rounds_left);
                let aim9_used = 2u8.saturating_sub(p.aim9_count);
                let status_str = if p.damage.destroyed || p.state.gear.crashed {
                    "Aircraft lost"
                } else if p.state.gear.weight_on_wheels {
                    "Landed safely"
                } else {
                    "Airborne"
                };

                let mut rows = vec![
                    UiRow {
                        label: "Result".to_owned(),
                        value: mission_update
                            .map(|u| u.message.clone())
                            .unwrap_or_else(|| "Sortie ended".to_owned()),
                        selected: false,
                        accent: !won,
                        ..UiRow::default()
                    },
                    UiRow {
                        label: "Flight time".to_owned(),
                        value: format_duration(world.sim_time_s),
                        selected: false,
                        accent: false,
                        ..UiRow::default()
                    },
                    UiRow {
                        label: "Kills and hits".to_owned(),
                        value: format!("{} kills, {} hits", world.player_kills, world.player_hits),
                        selected: false,
                        accent: false,
                        ..UiRow::default()
                    },
                    UiRow {
                        label: "Rounds and missiles fired".to_owned(),
                        value: format!("{rounds_used} × 20 mm, {aim9_used} × AIM-9M"),
                        selected: false,
                        accent: false,
                        ..UiRow::default()
                    },
                    UiRow {
                        label: "Fuel and airframe".to_owned(),
                        value: format!("{:.0} kg, {}", p.state.fuel_kg, status_str.to_lowercase()),
                        selected: false,
                        accent: false,
                        ..UiRow::default()
                    },
                ];

                let info_rows = rows.len();
                let actions = [
                    ("Fly again", "Fly this sortie again"),
                    ("Main menu", "Return to mission select"),
                    ("Quit", "Close Sortie"),
                ];
                for (i, &(lbl, val)) in actions.iter().enumerate() {
                    rows.push(UiRow {
                        label: lbl.to_owned(),
                        value: val.to_owned(),
                        selected: self.selected == i,
                        accent: false,
                        ..UiRow::default()
                    });
                }

                Some(UiPanel {
                    title: if won {
                        "Mission accomplished".to_owned()
                    } else {
                        "Mission failed".to_owned()
                    },
                    subtitle: mission_title.unwrap_or("Sortie").to_owned(),
                    rows,
                    footer: vec!["Up/Down Select | Enter Confirm | Esc Main menu".to_owned()],
                    dim_background: true,
                    kind: PanelKind::Report { info_rows },
                    sections: Vec::new(),
                })
            }
        }
    }
}

/// Builds the top-center non-blocking mission objective banner during live flight.
/// The mission title is on the pause screen; the banner keeps to the objective.
pub fn build_objective_banner(_mission_title: &str, update: &MissionUpdate) -> UiBanner {
    UiBanner {
        header: update.objective.clone(),
        lines: if update.message.is_empty() {
            Vec::new()
        } else {
            vec![update.message.clone()]
        },
        accent: update.outcome != MissionOutcome::Active,
    }
}

/// Flight time as minutes and seconds, e.g. `4 min 07 s`.
fn format_duration(seconds: f64) -> String {
    let total = seconds.max(0.0).round() as u64;
    if total < 60 {
        format!("{total} s")
    } else {
        format!("{} min {:02} s", total / 60, total % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macarena_item_appears_only_with_the_song() {
        let mut menu = MenuUi::new(MenuScreen::Start);
        menu.select(3);
        assert_eq!(menu.handle_key(Keycode::Return, 0), Some(MenuAction::Quit));
        menu.set_macarena(MacarenaItem::Ready);
        assert_eq!(
            menu.handle_key(Keycode::Return, 0),
            Some(MenuAction::ToggleMacarena)
        );
        menu.handle_key(Keycode::Down, 0);
        assert_eq!(menu.handle_key(Keycode::Return, 0), Some(MenuAction::Quit));
    }
}
