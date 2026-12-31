//! The menu over the game and what is pressed in it.

use std::path::Path;

use sdl2::keyboard::Keycode;
use sortie_render::Renderer;

use super::{Game, Io, Launch, message, outcome};
use crate::AppError;
use crate::films::{self};
use crate::menu::{FlightInfo, Menu, MenuData, Page};
use crate::menu_pointer::MenuInput;

impl Game {
    pub(super) fn with_menu<R>(
        &mut self,
        io: &mut Io<'_>,
        f: impl FnOnce(&mut Menu, &mut MenuData<'_>) -> R,
    ) -> R {
        let flight = self.flight.as_ref().map(|f| {
            let s = &f.session;
            let update = s.mission_update();
            FlightInfo {
                title: match f.launch {
                    Launch::Online => "Online".to_owned(),
                    _ => s.mission_title().unwrap_or("Free flight").to_owned(),
                },
                objective: update.map_or_else(String::new, |u| u.objective.clone()),
                hint: update.map_or_else(String::new, |u| u.message.clone()),
                record: f.recorder.finish(outcome(s), message(s)),
                campaign: matches!(f.launch, Launch::Campaign(_)),
                lesson: match f.launch {
                    Launch::Lesson { number, .. } => Some(number),
                    _ => None,
                },
                flown: s.examiner.flown,
                film: s.has_film(),
                film_saved: f.film_saved,
            }
        });
        let mut data = MenuData {
            settings: &mut self.settings,
            config: io.config,
            music: io.music,
            audio: io.audio,
            hangar: &mut self.hangar,
            missions: &self.missions,
            maps: &self.maps,
            packs: self.packs.as_deref().unwrap_or_default(),
            packs_dir: &self.packs_dir,
            installs: &self.installs,
            updater: &self.updater,
            logbook: &self.logbook,
            films: &self.films,
            film_message: self.film_message.as_deref(),
            campaign: self.campaign.as_ref(),
            progress: &self.progress,
            training: self.training.of(&self.spec.id),
            all_training: &self.training,
            record: &self.record,
            spec: &self.spec,
            stores: &self.stores,
            liveries: self.wardrobe.of(&self.spec.id),
            devices: io.devices,
            snap: io.snap,
            tier: self.tier,
            flight,
            online: self.lobby.view(),
            persist: self.persist,
        };
        f(&mut self.menu, &mut data)
    }

    /// Applies menu input. Returns true when the player quits.
    pub fn menu_input(
        &mut self,
        inputs: &[MenuInput],
        io: &mut Io<'_>,
        renderer: &mut Renderer,
    ) -> Result<bool, AppError> {
        for input in inputs.iter().cloned() {
            if !self.menu.is_open() || self.pending.is_some() {
                break;
            }
            let before = self.menu.page();
            let command = self.with_menu(io, |menu, d| match input {
                MenuInput::Focus(i) => {
                    menu.focus(i);
                    None
                }
                MenuInput::Activate(i) => {
                    menu.focus(i);
                    menu.key(Keycode::Return, d)
                }
                MenuInput::Slide(i, f) => {
                    menu.slide(i, f, d);
                    None
                }
                MenuInput::Turn(yaw, pitch) => {
                    d.hangar.turn(yaw, pitch);
                    None
                }
                MenuInput::Zoom(f) => {
                    d.hangar.zoom_by(f);
                    None
                }
                MenuInput::Text(t) => {
                    menu.text(&t, d);
                    None
                }
                MenuInput::Key(Keycode::F2) if !menu.is_capturing() && !menu.is_typing() => {
                    if !menu.contains(Page::Controls) {
                        menu.open(Page::Controls);
                    }
                    None
                }
                MenuInput::Key(Keycode::F4) if !menu.is_capturing() && !menu.is_typing() => {
                    if !menu.contains(Page::Music) {
                        d.music.rescan();
                        menu.open(Page::Music);
                    }
                    None
                }
                MenuInput::Key(k) => menu.key(k, d),
            });
            if let Some(c) = command
                && self.run(c, renderer)?
            {
                return Ok(true);
            }
            self.change_jet(renderer)?;
            if self.menu.page() != before {
                if self.menu.page() == Some(Page::Films) && self.persist {
                    self.films = films::list(&self.config_dir, &self.data_dir);
                }
                if !matches!(
                    self.menu.page(),
                    Some(Page::Films | Page::FilmEntry(_) | Page::Debrief)
                ) {
                    self.film_message = None;
                }
                self.save_settings();
            }
        }
        if self.menu.is_capturing() {
            self.with_menu(io, |menu, d| menu.poll_capture(d));
        }
        Ok(false)
    }
}

/// A folder as an address.
pub(super) fn file_url(path: &Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    let path = path
        .replace('%', "%25")
        .replace(' ', "%20")
        .replace('#', "%23")
        .replace('?', "%3F");
    format!("file:///{}", path.trim_start_matches('/'))
}
