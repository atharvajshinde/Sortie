//! Start menu, pause menu, mission objectives banner and post-sortie debrief UI.

use sdl2::keyboard::Keycode;
use sortie_render::ui_overlay::{PanelKind, UiBanner, UiPanel, UiRow};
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
                    label: "Free flight".to_owned(),
                    value:
                        "Start airborne over the Owens Valley, below Mount Whitney. No objectives."
                            .to_owned(),
                    selected: self.selected == base,
                    accent: false,
                    ..UiRow::default()
                });
                rows.push(UiRow {
                    label: "Controls".to_owned(),
                    value: "Bind keys, gamepad, stick and throttle; set deadzones and curves."
                        .to_owned(),
                    selected: self.selected == base + 1,
                    accent: false,
                    ..UiRow::default()
                });
                rows.push(UiRow {
                    label: "Quit".to_owned(),
                    value: "Close Sortie.".to_owned(),
                    selected: self.selected == base + 2,
                    accent: false,
                    ..UiRow::default()
                });
                Some(UiPanel {
                    title: "Sortie".to_owned(),
                    subtitle: "F-16C Block 50 · Sierra Range".to_owned(),
                    rows,
                    footer: vec![
                        "Up/Down Select | Enter Start | F2 Controls | Esc Quit".to_owned(),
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

/// Distance inside the outer map edge at which the return-to-area warning shows.
pub const AREA_WARNING_MARGIN_M: f64 = 8_000.0;

/// Returns the true heading (`1..=360` deg, `360` = north / `-Z`, `90` = east / `+X`)
/// back to the map centre `(0, 0)` when `(x, z)` is within [`AREA_WARNING_MARGIN_M`]
/// of (or beyond) the edge of a square map of side `extent_m`.
pub fn leaving_area_return_heading_deg(x: f64, z: f64, extent_m: f64) -> Option<u32> {
    let half = extent_m * 0.5;
    let warn_limit = (half - AREA_WARNING_MARGIN_M).max(0.0);
    if x.abs() < warn_limit && z.abs() < warn_limit {
        return None;
    }
    // Target vector from (x, z) to (0, 0) is (-x east, -z south = +z north).
    let deg = (-x).atan2(z).to_degrees().rem_euclid(360.0).round() as u32 % 360;
    Some(if deg == 0 { 360 } else { deg })
}

/// Attaches the leaving-area warning to an existing mission objective banner
/// without hiding the objective, or creates a warning banner in free flight.
pub fn with_leaving_area_banner(
    objective: Option<UiBanner>,
    return_hdg_deg: Option<u32>,
) -> Option<UiBanner> {
    let Some(hdg) = return_hdg_deg else {
        return objective;
    };
    let warning = format!("LEAVING AREA — TURN TO HDG {hdg:03}");
    match objective {
        Some(mut banner) => {
            banner.lines.push(warning);
            banner.accent = true;
            Some(banner)
        }
        None => Some(UiBanner {
            header: "LEAVING AREA".to_owned(),
            lines: vec![format!("TURN TO HDG {hdg:03} TO RETURN TO THEATRE")],
            accent: true,
        }),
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
    fn leaving_area_triggers_8km_from_edge_and_gives_return_heading() {
        let ext = 163_840.0; // half = 81,920 m; warn >= 73,920 m
        assert_eq!(leaving_area_return_heading_deg(0.0, 0.0, ext), None);
        assert_eq!(
            leaving_area_return_heading_deg(73_900.0, 73_900.0, ext),
            None
        );
        // North edge -> fly south (180)
        assert_eq!(
            leaving_area_return_heading_deg(0.0, -75_000.0, ext),
            Some(180)
        );
        // South edge -> fly north (360)
        assert_eq!(
            leaving_area_return_heading_deg(0.0, 75_000.0, ext),
            Some(360)
        );
        // East edge -> fly west (270)
        assert_eq!(
            leaving_area_return_heading_deg(75_000.0, 0.0, ext),
            Some(270)
        );
        // West edge -> fly east (090)
        assert_eq!(
            leaving_area_return_heading_deg(-75_000.0, 0.0, ext),
            Some(90)
        );
        // NE corner far outside -> fly SW (225)
        assert_eq!(
            leaving_area_return_heading_deg(120_000.0, -120_000.0, ext),
            Some(225)
        );
    }

    #[test]
    fn leaving_area_banner_preserves_mission_objective() {
        let obj = UiBanner {
            header: "Intercept Bandit 1".to_owned(),
            lines: vec!["Bearing 320, 18 km".to_owned()],
            accent: false,
        };
        let combined = with_leaving_area_banner(Some(obj), Some(270)).expect("banner");
        assert_eq!(combined.header, "Intercept Bandit 1");
        assert_eq!(combined.lines.len(), 2);
        assert!(combined.lines[1].contains("270"));
        assert!(combined.accent);

        let free = with_leaving_area_banner(None, Some(90)).expect("banner");
        assert_eq!(free.header, "LEAVING AREA");
        assert!(free.lines[0].contains("090"));
        assert!(free.accent);
    }
}
