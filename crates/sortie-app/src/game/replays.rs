//! Films of flights: saving, loading and watching them.

use std::path::Path;

use sdl2::keyboard::KeyboardState;
use sortie_input::{ActionFrame, BindingSource, ButtonAction, InputConfig};
use sortie_render::Renderer;
use sortie_render::ui_overlay::UiBanner;

use super::{Aside, Game, Launch, Next, Pending, message, outcome};
use crate::AppError;
use crate::cameras::CameraMode;
use crate::film::{Film, Projector};
use crate::films::{self};
use crate::menu::Page;
use crate::reel::Reel;
use crate::tour::Tour;

impl Game {
    /// Some key or button went down: during the film of a mission that skips it.
    pub fn any_key(&mut self) {
        self.key_pressed = true;
    }

    /// Shows the cockpit as the file at `path` says.
    pub fn set_tour(&mut self, path: &Path) {
        let tour = Tour::load(path).map_err(|e| tracing::warn!("no tour: {e}"));
        if let Some(f) = &mut self.flight {
            f.session.tour = tour.ok();
        }
    }

    /// Has the flight filmed as the file at `path` says.
    pub fn set_reel(&mut self, path: &Path) {
        let reel = Reel::load(path).map_err(|e| tracing::warn!("no reel: {e}"));
        if let Some(f) = &mut self.flight {
            f.session.reel = reel.ok();
        }
    }

    /// Flies on unseen to this second of the mission's film.
    pub fn go_to_film(&mut self, time_s: f64) {
        if let (Some(f), Some((_, terrain))) = (&mut self.flight, &self.terrain) {
            f.session.go_to_film(time_s, terrain);
        }
    }

    /// Saves the current flight's film to disk from the debrief screen.
    pub(super) fn save_current_film(&mut self) {
        let Some(f) = &mut self.flight else { return };
        if f.film_saved {
            return;
        }
        let (Some(meta), Some(film)) = (&f.film_meta, f.session.film()) else {
            return;
        };
        let entry = f.recorder.finish(outcome(&f.session), message(&f.session));
        match films::save(
            &self.config_dir,
            &self.data_dir,
            meta,
            entry.outcome,
            entry.kills,
            entry.aircraft_lost,
            film,
        ) {
            Ok(path) => {
                tracing::info!("saved film to {}", path.display());
                f.film_saved = true;
                self.film_message = None;
                if self.persist {
                    self.films = films::list(&self.config_dir, &self.data_dir);
                }
            }
            Err(e) => {
                tracing::warn!("cannot save film: {e}");
                self.film_message = Some(e.to_string());
            }
        }
    }

    /// Starts a saved film, loading its map behind a loading card if needed.
    pub(super) fn request_saved_film(
        &mut self,
        i: usize,
        renderer: &mut Renderer,
    ) -> Result<(), AppError> {
        let Some(entry) = self.films.get(i) else {
            return Ok(());
        };
        let Some(header) = &entry.header else {
            self.film_message = entry.problem.clone();
            return Ok(());
        };
        if let Some(why) = &entry.problem {
            self.film_message = Some(why.clone());
            return Ok(());
        }
        let Some(map) = self.maps.iter().position(|m| m.id == header.map_id) else {
            self.film_message = Some(format!(
                "This film's map (`{}`) is no longer installed.",
                header.map_id
            ));
            return Ok(());
        };
        if self.terrain.as_ref().map(|(m, _)| *m) == Some(map) {
            self.start_saved_film(i, renderer)
        } else {
            self.load_behind_card(Next::SavedFilm(i), map);
            Ok(())
        }
    }

    /// Goes back to the list of films, which says why this one is not shown.
    pub(super) fn refuse_film(&mut self, why: String) {
        // It may be on the screen already, started again after its file went.
        self.end_film();
        self.film_message = Some(why);
        self.menu.show(Page::Main);
        self.menu.open(Page::Films);
    }

    /// Loads a saved film from disk and replays it with its original aircraft,
    /// loadout, livery, sky and weather.
    pub(super) fn start_saved_film(
        &mut self,
        i: usize,
        renderer: &mut Renderer,
    ) -> Result<(), AppError> {
        let Some(entry) = self.films.get(i).cloned() else {
            return Ok(());
        };
        let (header, film) = match films::load(&entry.path, &self.data_dir) {
            Ok(loaded) => loaded,
            Err(e) => {
                self.refuse_film(e.to_string());
                return Ok(());
            }
        };
        if !crate::jets::JETS.contains(&header.aircraft_id.as_str()) {
            self.refuse_film(format!(
                "This film's aircraft (`{}`) is not available.",
                header.aircraft_id
            ));
            return Ok(());
        }
        let launch = if let Some(mid) = &header.mission_id {
            match self.missions.iter().position(|m| m.desc.id == *mid) {
                Some(idx) => Launch::Mission(idx),
                None => {
                    self.refuse_film(format!(
                        "This film's mission (`{mid}`) is no longer installed."
                    ));
                    return Ok(());
                }
            }
        } else {
            match self.maps.iter().position(|m| m.id == header.map_id) {
                Some(map) => Launch::Free {
                    map,
                    start: header.start,
                },
                None => {
                    self.refuse_film(format!(
                        "This film's map (`{}`) is no longer installed.",
                        header.map_id
                    ));
                    return Ok(());
                }
            }
        };
        let view = self.film_view();
        let prev_settings = self
            .aside
            .take()
            .and_then(|a| a.restore_settings)
            .unwrap_or_else(|| self.settings.clone());
        self.flight = None;
        self.settings.aircraft = header.aircraft_id.clone();
        self.settings.loadout = header.loadout_id.clone();
        self.settings
            .liveries
            .insert(header.aircraft_id.clone(), header.livery_id.clone());
        self.settings.free_sky = header.sky.clone();
        self.settings.free_weather = header.weather;
        // Whoever has flown it may watch it, so nothing is barred here.
        let begun = self
            .change_jet(renderer)
            .and_then(|()| self.begin_flight(launch, false, renderer));
        self.settings.last_flight = prev_settings.last_flight.clone();
        if let Err(e) = begun {
            tracing::warn!("cannot show the film {}: {e}", entry.path.display());
            self.flight = None;
            self.settings = prev_settings;
            self.film_message = Some(format!("The film cannot be shown: {e}"));
            self.menu.show(Page::Main);
            self.menu.open(Page::Films);
            return self.change_jet(renderer);
        }
        self.run_film(film, view);
        self.aside = Some(Aside {
            flight: None,
            saved_film: Some(i),
            restore_settings: Some(prev_settings),
            page: Page::Films,
            stopped: false,
            speed: FILM_NORMAL,
        });
        Ok(())
    }

    /// Deletes a saved film from disk and refreshes the list.
    pub(super) fn delete_saved_film(&mut self, i: usize) {
        let Some(entry) = self.films.get(i).cloned() else {
            return;
        };
        match films::delete(&self.config_dir, &entry.path) {
            Ok(()) => {
                self.film_message = None;
                self.films = films::list(&self.config_dir, &self.data_dir);
                self.menu.show(Page::Main);
                self.menu.open(Page::Films);
            }
            Err(e) => {
                tracing::warn!("cannot delete film {}: {e}", entry.path.display());
                self.film_message = Some(e.to_string());
            }
        }
    }

    /// Shows the film of the current flight, which waits meanwhile, or the
    /// film on screen again from its beginning.
    pub(super) fn start_film(&mut self, renderer: &mut Renderer) -> Result<(), AppError> {
        if let Some(i) = self.aside.as_ref().and_then(|a| a.saved_film) {
            return self.start_saved_film(i, renderer);
        }
        self.roll_film(|g, launch| g.begin_flight(launch, true, renderer));
        Ok(())
    }

    /// The view of the film on the screen, which starting it again keeps.
    fn film_view(&self) -> CameraMode {
        (self.aside.as_ref().and(self.flight.as_ref()))
            .map_or(CameraMode::Chase, |f| f.session.camera.mode)
    }

    /// Lets the film fly the flight that has just begun for it.
    fn run_film(&mut self, film: Film, view: CameraMode) {
        if let Some(f) = &mut self.flight {
            // It is in the logbook already.
            f.logged = true;
            f.session.show_film(film);
            f.session.camera.set_mode(view);
        }
    }

    /// Puts the flight aside and shows its film in one that `begin` starts.
    /// Whatever goes wrong there, the player's flight comes back.
    pub(super) fn roll_film(
        &mut self,
        begin: impl FnOnce(&mut Self, Launch) -> Result<(), AppError>,
    ) {
        let view = self.film_view();
        let mut aside = match self.aside.take() {
            Some(a) => a,
            None => Aside {
                flight: self.flight.take(),
                saved_film: None,
                restore_settings: None,
                page: self.menu.page().unwrap_or(Page::Pause),
                stopped: false,
                speed: FILM_NORMAL,
            },
        };
        // From the projector if it is shown again, else from the flight.
        let film = (self.flight.take().or_else(|| aside.flight.take())).and_then(|mut f| {
            let film = f.session.take_film();
            if aside.flight.is_none() {
                aside.flight = Some(f);
            }
            film
        });
        let launch = aside.flight.as_ref().map(|f| f.launch);
        let (Some(film), Some(launch)) = (film, launch) else {
            self.flight = aside.flight;
            self.menu.show(aside.page);
            return;
        };
        // The same launch: a lesson keeps its helper and the campaign its jet.
        let launch = match launch {
            Launch::Free { map, .. } => Launch::Free {
                map,
                start: film.start,
            },
            other => other,
        };
        // Watching is not flying: "Fly again" keeps its place.
        let last_flight = self.settings.last_flight.clone();
        let begun = begin(self, launch);
        self.settings.last_flight = last_flight;
        let problem = match begun {
            Ok(()) if self.flight.is_some() => {
                self.run_film(film, view);
                aside.stopped = false;
                self.aside = Some(aside);
                return;
            }
            Ok(()) => "it did not begin".to_owned(),
            Err(e) => e.to_string(),
        };
        tracing::warn!("cannot show the film: {problem}");
        if let Some(f) = &mut aside.flight {
            f.session.put_film(film);
        }
        self.flight = aside.flight;
        self.menu.show(aside.page);
        self.say(format!("The film cannot be shown: {problem}"));
    }

    /// Goes back from the film to the flight, if one is shown.
    pub(super) fn end_film(&mut self) {
        let Some(a) = self.aside.take() else {
            return;
        };
        if let Some(mut flight) = a.flight {
            if let Some(film) = self.flight.take().and_then(|mut f| f.session.take_film()) {
                flight.session.put_film(film);
            }
            self.flight = Some(flight);
            self.menu.show(a.page);
        } else {
            self.flight = None;
            if let Some(prev) = a.restore_settings {
                self.settings = prev;
            }
            self.menu.show(Page::Main);
            self.menu.open(a.page);
        }
    }

    /// Shows one frame of the film.
    pub(super) fn watch(&mut self, actions: &ActionFrame, dt_s: f64) {
        let pressed = |b| actions.just_pressed(b);
        if pressed(ButtonAction::Pause) || self.flight.is_none() {
            // Not at once: the player's jet is loaded back before anything is
            // drawn without the film.
            self.pending = Some(Pending {
                next: Next::EndFilm,
                shown: true,
            });
            return;
        }
        if pressed(ButtonAction::ResetAirborne) || pressed(ButtonAction::ResetRunway) {
            self.pending = Some(Pending {
                next: Next::Film,
                shown: true,
            });
            return;
        }
        let (Some(a), Some(f)) = (&mut self.aside, &mut self.flight) else {
            return;
        };
        if pressed(ButtonAction::FireGun) {
            a.stopped = !a.stopped;
        }
        if pressed(ButtonAction::FireMissile) {
            a.speed = (a.speed + 1) % FILM_SPEEDS.len();
        }
        let fl = &mut f.session;
        // The last picture stays until the player has seen enough of it.
        let over = fl.projector.as_ref().is_none_or(Projector::is_over);
        let camera_before = fl.camera.mode;
        fl.camera.apply_input(actions, dt_s);
        if fl.camera.mode == CameraMode::FreeFly && camera_before != CameraMode::FreeFly {
            fl.place_free_camera(&mut self.free_cam);
        }
        let speed = if a.stopped || over {
            0.0
        } else {
            FILM_SPEEDS[a.speed].0
        };
        self.advance(dt_s * speed);
    }

    /// The keys move the free camera of a film.
    pub(super) fn move_free_camera(&mut self, keys: &KeyboardState<'_>, dt_s: f64) {
        let free =
            (self.flight.as_ref()).is_some_and(|f| f.session.camera.mode == CameraMode::FreeFly);
        if let Some((_, terrain)) = self.terrain.as_ref().filter(|_| free) {
            let p = self.free_cam.pos_m;
            self.free_cam
                .update(keys, dt_s, terrain.height_at(p.x, p.z));
        }
    }
}

/// Speeds of a film, and their names.
pub(super) const FILM_SPEEDS: [(f64, &str); 5] = [
    (1.0, "normal speed"),
    (2.0, "2x speed"),
    (4.0, "4x speed"),
    (0.25, "1/4 speed"),
    (0.5, "1/2 speed"),
];

pub(super) const FILM_NORMAL: usize = 0;

/// Where the film is, and the keys that work in it.
pub(super) fn film_card(a: &Aside, p: &Projector, config: &InputConfig, touched: bool) -> UiBanner {
    let clock = |s: f64| format!("{}:{:02}", s as u64 / 60, s as u64 % 60);
    let state = if p.is_over() {
        "at its end"
    } else if a.stopped {
        "stopped"
    } else {
        FILM_SPEEDS[a.speed].1
    };
    let key = |b| film_key(b, config).unwrap_or_else(|| "(no key)".to_owned());
    let lines = if touched {
        vec!["Drag to look around. Menu ends the film.".to_owned()]
    } else {
        let [stop, speed, again, view, end] = [
            ButtonAction::FireGun,
            ButtonAction::FireMissile,
            ButtonAction::ResetAirborne,
            ButtonAction::CycleCamera,
            ButtonAction::Pause,
        ]
        .map(key);
        let first = if p.is_over() {
            format!("{again} shows it again, {end} goes back.")
        } else {
            format!("{stop} stops, {speed} changes the speed, {again} starts again.")
        };
        let mut lines = vec![first, format!("{view} or 1 to 4 change the view.")];
        if !p.is_over() {
            lines[1] = format!("{view} or 1 to 4 change the view, {end} ends the film.");
        }
        lines
    };
    UiBanner {
        header: format!(
            "Film, {} of {}, {state}",
            clock(p.time_s()),
            clock(p.film.duration_s())
        ),
        lines,
        accent: false,
    }
}

/// How the film of the race with the moon is paused and skipped.
pub(super) fn skip_hint(config: &InputConfig, touched: bool) -> String {
    match film_key(ButtonAction::Pause, config) {
        _ if touched => "Touch to skip".to_owned(),
        Some(key) => format!("{key} pauses, any other key skips"),
        None => "Any key skips".to_owned(),
    }
}

/// The key that does `b` in a film, where the mouse only turns the view.
fn film_key(b: ButtonAction, config: &InputConfig) -> Option<String> {
    let bound = config.buttons.get(&b)?;
    let name = |s: &BindingSource| match s.display_label().as_str() {
        "Return" => "Enter".to_owned(),
        "Escape" => "Esc".to_owned(),
        other => other.to_owned(),
    };
    let works = |s: &&BindingSource| !matches!(s, BindingSource::MouseButton(_));
    bound.iter().find(works).map(name)
}
