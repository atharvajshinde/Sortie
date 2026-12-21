//! Start menu, pause menu, mission objectives banner and post-sortie debrief UI.

use sdl2::keyboard::Keycode;
use sortie_render::ui_overlay::{UiBanner, UiPanel, UiRow};
use sortie_script::{MissionOutcome, MissionUpdate, desc::MissionEntry};
use sortie_sim::combat::CombatWorld;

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
    /// Remember which screen opened the Controls overlay so closing returns there.
    return_after_controls: MenuScreen,
}

impl MenuUi {
    /// Creates a new menu controller starting on `initial`.
    pub fn new(initial: MenuScreen) -> Self {
        Self {
            screen: initial,
            selected: 0,
            return_after_controls: initial,
        }
    }

    /// Switches to `screen` and resets cursor to row 0.
    pub fn set_screen(&mut self, screen: MenuScreen) {
        self.screen = screen;
        self.selected = 0;
    }

    /// Remembers the current screen before opening Controls.
    pub fn note_opening_controls(&mut self) {
        self.return_after_controls = self.screen;
    }

    /// Restores the screen that was open before Controls.
    pub fn restore_after_controls(&mut self) {
        self.screen = self.return_after_controls;
    }

    fn item_count(&self, mission_count: usize) -> usize {
        match self.screen {
            MenuScreen::Start => mission_count + 3, // missions + Free Flight + Controls + Quit
            MenuScreen::Pause => 5, // Resume + Restart + Controls + Main Menu + Quit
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
                        match self.selected - mission_count {
                            0 => Some(MenuAction::StartFreeFlight),
                            1 => Some(MenuAction::OpenControls),
                            _ => Some(MenuAction::Quit),
                        }
                    }
                }
                MenuScreen::Pause => match self.selected {
                    0 => Some(MenuAction::Resume),
                    1 => Some(MenuAction::Restart),
                    2 => Some(MenuAction::OpenControls),
                    3 => Some(MenuAction::BackToStart),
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
                let base = missions.len();
                rows.push(UiRow {
                    label: "FREE FLIGHT: SIERRA RANGE".to_owned(),
                    value: "AIRBORNE F-16C OVER OWENS VALLEY & MT. WHITNEY".to_owned(),
                    selected: self.selected == base,
                    accent: false,
                    ..UiRow::default()
                });
                rows.push(UiRow {
                    label: "CONTROLS & CALIBRATION".to_owned(),
                    value: "REBIND KEYBOARD, MOUSE, GAMEPAD & HOTAS [F2]".to_owned(),
                    selected: self.selected == base + 1,
                    accent: false,
                    ..UiRow::default()
                });
                rows.push(UiRow {
                    label: "QUIT SORTIE".to_owned(),
                    value: "EXIT TO DESKTOP".to_owned(),
                    selected: self.selected == base + 2,
                    accent: false,
                    ..UiRow::default()
                });
                Some(UiPanel {
                    title: "SORTIE - MODERN JET COMBAT SIMULATOR".to_owned(),
                    subtitle: "F-16C BLOCK 50 | SIERRA RANGE THEATRE (OWENS VALLEY)".to_owned(),
                    rows,
                    footer: vec![
                        "UP/DOWN SELECT | ENTER LAUNCH | F2 CONTROLS | ESC QUIT".to_owned(),
                    ],
                    dim_background: true,
                    ..UiPanel::default()
                })
            }
            MenuScreen::Pause => {
                let items = [
                    ("RESUME SORTIE", "RETURN TO COCKPIT / FLIGHT"),
                    ("RESTART SORTIE", "RELOAD ACTIVE MISSION FROM START"),
                    (
                        "CONTROLS & CALIBRATION",
                        "REBIND AXES, BUTTONS, CURVES & INVERT",
                    ),
                    ("MAIN MENU", "SELECT ANOTHER MISSION OR FREE FLIGHT"),
                    ("QUIT SORTIE", "EXIT TO DESKTOP"),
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
                    title: "SORTIE PAUSED".to_owned(),
                    subtitle: mission_title.unwrap_or("FREE FLIGHT").to_owned(),
                    rows,
                    footer: vec!["UP/DOWN SELECT | ENTER CONFIRM | ESC RESUME".to_owned()],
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
                    "AIRCRAFT LOST"
                } else if p.state.gear.weight_on_wheels {
                    "LANDED SAFELY"
                } else {
                    "AIRBORNE"
                };

                let mut rows = vec![
                    UiRow {
                        label: "RESULT".to_owned(),
                        value: mission_update
                            .map(|u| u.message.clone())
                            .unwrap_or_else(|| "SORTIE ENDED".to_owned()),
                        selected: false,
                        accent: !won,
                        ..UiRow::default()
                    },
                    UiRow {
                        label: "FLIGHT TIME".to_owned(),
                        value: format!("{:.1} S", world.sim_time_s),
                        selected: false,
                        accent: false,
                        ..UiRow::default()
                    },
                    UiRow {
                        label: "AIR-TO-AIR KILLS / HITS".to_owned(),
                        value: format!(
                            "{} KILLS  /  {} HITS",
                            world.player_kills, world.player_hits
                        ),
                        selected: false,
                        accent: false,
                        ..UiRow::default()
                    },
                    UiRow {
                        label: "ORDNANCE EXPENDED".to_owned(),
                        value: format!("{}x 20MM  |  {}x AIM-9M", rounds_used, aim9_used),
                        selected: false,
                        accent: false,
                        ..UiRow::default()
                    },
                    UiRow {
                        label: "FUEL / AIRFRAME".to_owned(),
                        value: format!("{:.0} KG  |  {}", p.state.fuel_kg, status_str),
                        selected: false,
                        accent: false,
                        ..UiRow::default()
                    },
                ];

                let actions = [
                    ("RESTART MISSION", "FLY THIS SORTIE AGAIN"),
                    ("MAIN MENU", "RETURN TO MISSION SELECT"),
                    ("QUIT SORTIE", "EXIT TO DESKTOP"),
                ];
                for (i, &(lbl, val)) in actions.iter().enumerate() {
                    rows.push(UiRow {
                        label: format!("> {lbl}"),
                        value: val.to_owned(),
                        selected: self.selected == i,
                        accent: false,
                        ..UiRow::default()
                    });
                }

                Some(UiPanel {
                    title: if won {
                        "DEBRIEF: MISSION ACCOMPLISHED".to_owned()
                    } else {
                        "DEBRIEF: MISSION FAILED".to_owned()
                    },
                    subtitle: mission_title.unwrap_or("SORTIE").to_owned(),
                    rows,
                    footer: vec!["UP/DOWN SELECT | ENTER CONFIRM | ESC MAIN MENU".to_owned()],
                    dim_background: true,
                    ..UiPanel::default()
                })
            }
        }
    }
}

/// Builds the top-center non-blocking mission objective banner during live flight.
pub fn build_objective_banner(mission_title: &str, update: &MissionUpdate) -> UiBanner {
    UiBanner {
        header: format!("{mission_title}  |  {}", update.objective),
        lines: if update.message.is_empty() {
            Vec::new()
        } else {
            vec![update.message.clone()]
        },
        accent: update.outcome != MissionOutcome::Active,
    }
}
