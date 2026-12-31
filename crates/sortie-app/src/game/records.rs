//! What a flight leaves behind: the logbook, the settings, the campaign and
//! the files the pilot drops in.

use sortie_audio::MusicPlayer;
use sortie_sim::systems::Handling;

use super::{Game, Launch, NOTICE_S, message, outcome};
use crate::campaign::Standing;
use crate::logbook::MIN_LOGGED_S;
use crate::menu::Page;
use crate::packs::{self};
use crate::settings::LastFlight;

impl Game {
    /// Writes the current flight to the logbook, once.
    pub(super) fn log_flight(&mut self) {
        let Some(f) = &mut self.flight else { return };
        if f.logged {
            return;
        }
        f.logged = true;
        let entry = f.recorder.finish(outcome(&f.session), message(&f.session));
        if matches!(f.launch, Launch::Campaign(_))
            && let Some(c) = &self.campaign
        {
            self.progress.add(c, &entry);
            if self.persist {
                self.progress.save(&self.config_dir);
            }
        }
        let handling = if f.helped {
            Handling::Assisted
        } else {
            Handling::Full
        };
        if let Some(m) = f.launch.mission().and_then(|i| self.missions.get(i))
            && let Some(p) = self.training.of(&self.spec.id)
            && self
                .record
                .add(p, &m.desc.id, handling, &entry, &f.session.examiner.flown)
            && self.persist
        {
            self.record.save(&self.config_dir);
        }
        if entry.time_s < MIN_LOGGED_S || !self.persist {
            return;
        }
        self.logbook.add(entry);
        self.logbook.save(&self.config_dir);
    }

    /// Saves settings that changed since the last call.
    pub(super) fn save_settings(&mut self) {
        // During a saved film they name the film's jet, not the player's.
        if (self.aside.as_ref()).is_some_and(|a| a.restore_settings.is_some()) {
            return;
        }
        if self.persist && self.settings != self.saved {
            self.settings.save(&self.config_dir);
            self.saved = self.settings.clone();
        }
    }

    /// Writes everything unsaved; call before exit.
    pub fn finish(&mut self, music: &mut MusicPlayer) {
        self.end_film();
        self.lobby.leave();
        self.log_flight();
        self.save_settings();
        if self.persist && self.menu.page() == Some(Page::Music) {
            music.save_settings();
        }
    }

    pub(super) fn find_packs(&mut self) {
        if let Some(found) = &mut self.packs {
            *found = packs::list(&self.data_dir, &self.config_dir);
        }
    }

    /// Opens a page or a folder with the system's own program. Runs of a
    /// fixed length open nothing.
    pub(super) fn open_outside(&mut self, url: &str) {
        tracing::info!("opening {url}");
        if !self.persist {
            return;
        }
        match sdl2::url::open_url(url) {
            Ok(()) => self.say("Opened in your browser or file manager.".to_owned()),
            Err(e) => {
                tracing::warn!("cannot open {url}: {e}");
                self.say(format!("It could not be opened: {url}"));
            }
        }
    }

    pub(super) fn say(&mut self, text: String) {
        self.notice = Some((text, NOTICE_S));
    }

    /// A file was dropped on the window.
    pub fn drop_file(&mut self, file: &std::path::Path, music: &MusicPlayer) {
        let said = self.installs.take(file, music.dir());
        self.say(said);
    }

    pub(super) fn poll_installs(&mut self, music: &mut MusicPlayer, dt_s: f64) {
        if let Some((_, left)) = &mut self.notice {
            *left -= dt_s;
            if *left <= 0.0 {
                self.notice = None;
            }
        }
        for news in self.installs.poll() {
            if news.packs_changed {
                self.find_packs();
                // The next flight reads the new file.
                self.map_pack = None;
            } else {
                music.rescan();
            }
            self.say(news.text);
        }
        if let Some(msg) = self.updater.poll() {
            self.say(msg);
        }
        if self.menu.page() == Some(Page::Main) {
            self.updater.confirm_main_menu_reached();
        }
    }

    /// The mission (index) the campaign flies next.
    pub(super) fn next_of_campaign(&self) -> Option<usize> {
        let c = self.campaign.as_ref()?;
        let Standing::Next(n) = self.progress.standing(c) else {
            return None;
        };
        let id = &c.flights.get(n)?.mission;
        self.missions.iter().position(|m| m.desc.id == *id)
    }

    /// A lesson of the chosen jet, by its number in the programme.
    pub(super) fn lesson(&self, number: usize) -> Option<Launch> {
        let l = self.training.of(&self.spec.id)?.lessons().nth(number)?;
        let mission = self.missions.iter().position(|m| m.desc.id == l.mission)?;
        Some(Launch::Lesson {
            mission,
            number,
            handling: l.handling,
            own: l.own,
        })
    }

    pub(super) fn last_launch(&self) -> Option<Launch> {
        match self.settings.last_flight.as_ref()? {
            LastFlight::Mission(id) => self
                .missions
                .iter()
                .position(|m| m.desc.id == *id)
                .map(Launch::Mission),
            LastFlight::Free { map, start } => self
                .maps
                .iter()
                .position(|m| m.id == *map)
                .map(|map| Launch::Free { map, start: *start }),
        }
    }
}
