//! The game behind the window: menus, the jet preview, the loaded map and
//! the flight in progress.

use std::path::PathBuf;
use std::sync::Arc;

use glam::Vec3;
use sortie_audio::radio::Radio;
use sortie_audio::{AudioEngine, AudioFrameInput, MusicPlayer};
use sortie_core::sky_state::Weather;
use sortie_input::{InputConfig, InputSnapshot};
use sortie_render::hud::HudMode;
use sortie_render::scene::Scene;
use sortie_render::ui_overlay::{Sheet, UiOverlay};
use sortie_render::{QualityTier, Renderer};
use sortie_script::desc::MissionEntry;
use sortie_script::{CampaignDesc, TrainingDesc};
use sortie_sim::aircraft::AircraftSpec;
use sortie_sim::stores::StoresSpec;
use sortie_sim::systems::{Groups, Handling};
use sortie_terrain::Terrain;

use crate::AppError;
use crate::cameras::{CameraMode, FreeCamera};
use crate::campaign::Progress;
use crate::cockpit::Fittings;
use crate::film::Projector;
use crate::films::{FilmMeta, SavedFilm};
use crate::hangar::Hangar;
use crate::installs::{self, Installs};
use crate::logbook::{Logbook, Recorder};
use crate::map_edge::{leaving_area_return_heading_deg, with_leaving_area_banner};
use crate::maps::MapInfo;
use crate::menu::{self, Command, Menu, Page};
use crate::online::Lobby;
use crate::packs::Installed;
use crate::pilot::AutoLook;
use crate::radio;
use crate::session::{FlightSession, page_opacity};
use crate::settings::{AirEffects, Settings};
use crate::start_place::StartPlace;
use crate::touch::{self, TouchState};
use crate::training::Record;
use crate::updater::Updater;
use crate::wardrobe::Wardrobe;

mod demos;
mod flying;
mod menus;
mod online;
mod records;
mod replays;
mod setup;
#[cfg(test)]
mod tests;
use flying::eject_card;
use flying::message;
use flying::objective_card;
use flying::outcome;
use flying::start_card;
use flying::with_own_switches;
use flying::with_subtitle;
use menus::file_url;
use replays::{film_card, skip_hint};

/// A flight to start, once its map is loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launch {
    /// Index into the mission list.
    Mission(usize),
    /// The same, as the next flight of the campaign.
    Campaign(usize),
    /// The same, as a lesson of the chosen jet's training.
    Lesson {
        mission: usize,
        /// Its number in the programme.
        number: usize,
        /// Who works the switches, whatever the settings say.
        handling: Handling,
        /// What a helper leaves to the pilot.
        own: Groups,
    },
    Free {
        map: usize,
        start: StartPlace,
    },
    /// The game the lobby has joined.
    Online,
}

impl Launch {
    /// The mission flown, if it is one.
    fn mission(self) -> Option<usize> {
        match self {
            Self::Mission(i) | Self::Campaign(i) | Self::Lesson { mission: i, .. } => Some(i),
            Self::Free { .. } | Self::Online => None,
        }
    }

    /// Who works the switches: as a lesson says, else as the player has `set`.
    /// A check flight is flown alone from wherever it is started.
    fn handling_or(self, set: Handling, missions: &[MissionEntry]) -> Handling {
        let mission = self.mission().and_then(|i| missions.get(i));
        match self {
            Self::Lesson { handling, .. } => handling,
            _ if mission.is_some_and(|m| m.desc.exam) => Handling::Full,
            _ => set,
        }
    }

    /// What the helper leaves to the pilot.
    fn own(self) -> Groups {
        match self {
            Self::Lesson { own, .. } => own,
            _ => Groups::NONE,
        }
    }
}

/// The flight in progress.
struct Flight {
    session: FlightSession,
    launch: Launch,
    recorder: Recorder,
    /// The helper worked switches at some time in it.
    helped: bool,
    logged: bool,
    film_meta: Option<FilmMeta>,
    film_saved: bool,
}

/// The flight that waits while its film is shown.
struct Aside {
    flight: Option<Flight>,
    /// Index into `Game::films` when watching a film saved on disk.
    saved_film: Option<usize>,
    /// Settings to restore once a saved film ends.
    restore_settings: Option<Settings>,
    /// Page to go back to.
    page: Page,
    /// The film stands still.
    stopped: bool,
    /// Place in [`FILM_SPEEDS`].
    speed: usize,
}

/// What waits for its map.
#[derive(Debug, Clone, Copy)]
enum Next {
    Launch(Launch),
    /// The film of the flight, from its beginning.
    Film,
    /// A saved film from disk, by index in `Game::films`.
    SavedFilm(usize),
    /// Back from the film to what it was called from.
    EndFilm,
}

/// Where a launch has got to.
struct Pending {
    next: Next,
    /// The loading card has been on screen.
    shown: bool,
}

/// Devices and players that live outside the game state.
pub struct Io<'a> {
    pub config: &'a mut InputConfig,
    pub music: &'a mut MusicPlayer,
    pub audio: &'a mut AudioEngine,
    pub snap: &'a InputSnapshot,
    pub devices: &'a [String],
}

pub struct Game {
    pub settings: Settings,
    pub menu: Menu,
    config_dir: PathBuf,
    data_dir: PathBuf,
    /// Sky from the command line, instead of the flight's own.
    sky: Option<String>,
    /// The same for the low clouds.
    weather: Option<Weather>,
    /// Height at which free flight begins, instead of the map's own, metres.
    altitude_m: Option<f64>,
    sun_rate: f64,
    /// Air effects from the command line, instead of the setting.
    air_effects: Option<AirEffects>,
    /// Cinema mode from the command line, instead of the saved setting.
    cinema: Option<bool>,
    /// Save settings, controls and the logbook. Off for fixed-length runs,
    /// so a screenshot never changes the player's files.
    persist: bool,
    saved: Settings,
    tier: QualityTier,
    spec: AircraftSpec,
    stores: StoresSpec,
    eye_point_local: Vec3,
    /// Switches of the player's cockpit.
    fittings: Arc<Fittings>,
    camera: CameraMode,
    missions: Vec<MissionEntry>,
    maps: Vec<MapInfo>,
    /// Packs that were found; `None` flies without.
    packs: Option<Vec<Installed>>,
    packs_dir: PathBuf,
    installs: Installs,
    updater: Updater,
    /// What the last download or dropped file came to, and seconds left.
    notice: Option<(String, f64)>,
    /// The pack that the loaded map is drawn with.
    map_pack: Option<PathBuf>,
    logbook: Logbook,
    films: Vec<SavedFilm>,
    film_message: Option<String>,
    /// How long the page after a crash is open, seconds.
    debrief_s: f64,
    /// The server was asked for a new jet after this crash.
    asked_again: bool,
    campaign: Option<CampaignDesc>,
    progress: Progress,
    training: TrainingDesc,
    record: Record,
    hangar: Hangar,
    /// The loaded map and its index.
    terrain: Option<(usize, Terrain)>,
    flight: Option<Flight>,
    /// Set while `flight` is a film.
    aside: Option<Aside>,
    pending: Option<Pending>,
    /// A key or button went down since the last frame.
    key_pressed: bool,
    /// The fingers fly: texts name buttons to touch, and the mouse is free.
    pub touched: bool,
    /// The jet that the mission in progress brings, instead of the chosen one.
    lent: Option<String>,
    lobby: Lobby,
    /// Spoken calls; nothing if their lines cannot be read.
    radio: Option<(Radio, radio::Watch)>,
    wardrobe: Wardrobe,
    /// What the jet in the Hangar wears until the next picture is there.
    hangar_livery: String,
    /// Menu page to open once an online game begins, for screenshots.
    pub page_online: Option<String>,
    /// The score board is shown while its key is held.
    show_scores: bool,
    free_cam: FreeCamera,
    /// Seconds since launch, for the jet preview.
    time_s: f64,
    /// What the key for auto look switches on: what it last switched off.
    auto_look: AutoLook,
}

impl Game {
    /// The pointer should be hidden and held, because the mouse turns the view
    /// or steers.
    pub fn holds_pointer(&mut self) -> bool {
        let open = self.menu.is_open();
        self.flight.as_mut().is_some_and(|f| {
            if open {
                f.session.camera.drop_free_look_key();
            }
            let s = &f.session;
            !open && (s.camera.uses_mouse() || s.steering.uses_mouse())
        })
    }

    /// What the controls for the fingers need to know; `None` while no
    /// flight or film takes them.
    pub fn touch_state(&self) -> Option<TouchState> {
        if self.menu.is_open() {
            return None;
        }
        let s = &self.flight.as_ref()?.session;
        if s.is_filmed() {
            // Any touch skips it.
            return None;
        }
        Some(TouchState {
            throttle: self.throttle() as f32,
            on_ground: s.world.player().state.gear.weight_on_wheels,
            online: self.flies_online(),
            film: self.aside.is_some(),
            armed: s.armed(),
            bombs: s.hud_mode == HudMode::Bomb,
            inverted: self.settings.pilot.mouse_steer_inverted,
        })
    }

    /// A film is on the screen, and nobody flies.
    pub fn shows_film(&self) -> bool {
        self.aside.is_some()
    }

    /// The flight whose switches the pointer works now.
    pub fn panel(&mut self) -> Option<&mut FlightSession> {
        let open = self.menu.is_open() || self.aside.is_some();
        self.flight
            .as_mut()
            .map(|f| &mut f.session)
            .filter(|s| !open && s.pointer_free())
    }

    pub fn vibration(&self) -> (f32, f32) {
        let Some(flight) = &self.flight else {
            return (0., 0.);
        };
        let s = &flight.session;
        let st = &s.world.player().state;
        if self.menu.is_open() || self.aside.is_some() || s.is_filmed() || st.gear.crashed {
            return (0., 0.);
        }
        let load = ((st.nz_g.abs() as f32 - 3.) / 6.).clamp(0., 1.);
        let wheels = if st.gear.weight_on_wheels {
            (st.vel_ned_mps.truncate().length() as f32 / 90.).min(1.) * 0.28
        } else {
            0.
        };
        (wheels.max(0.65 * load), crate::pilot::scan::buffet(st))
    }

    fn run(&mut self, command: Command, renderer: &mut Renderer) -> Result<bool, AppError> {
        match command {
            Command::StartMission(i) => self.request(Launch::Mission(i), renderer)?,
            Command::StartFree { map, start } => {
                self.request(Launch::Free { map, start }, renderer)?;
            }
            Command::FlyCampaign => {
                if let Some(i) = self.next_of_campaign() {
                    self.request(Launch::Campaign(i), renderer)?;
                }
            }
            Command::NewCampaign => {
                self.progress = Progress::default();
                if self.persist {
                    self.progress.save(&self.config_dir);
                }
                self.menu.show(Page::Main);
                self.menu.open(Page::Campaign);
            }
            Command::ToCampaign => {
                self.leave_flight();
                self.menu.open(Page::Campaign);
            }
            Command::FlyLesson(number) => {
                if let Some(l) = self.lesson(number) {
                    self.request(l, renderer)?;
                }
            }
            Command::ToTraining(number) => {
                self.leave_flight();
                self.menu.open(Page::Training);
                if let Some(n) = number {
                    self.menu.open(Page::Lesson(n));
                }
            }
            Command::FlyAgain => {
                if let Some(l) = self.last_launch() {
                    self.request(l, renderer)?;
                }
            }
            c @ (Command::HostGame | Command::Join { .. } | Command::JoinAddress) => {
                self.enter_lobby(c);
            }
            Command::Say(text) => {
                self.lobby.say(&text);
                self.menu.close();
            }
            Command::Watch => self.start_film(renderer)?,
            Command::SaveFilm => self.save_current_film(),
            Command::WatchSavedFilm(i) => self.request_saved_film(i, renderer)?,
            Command::DeleteFilm(i) => self.delete_saved_film(i),
            Command::FindPacks => self.find_packs(),
            Command::Download(map) => self.installs.download(map),
            Command::CancelDownload(map) => self.installs.cancel(map),
            Command::DiscardDownload(map) => self.installs.discard(map),
            Command::OpenPacksFolder => {
                if let Err(e) = std::fs::create_dir_all(&self.packs_dir) {
                    tracing::warn!("cannot make {}: {e}", self.packs_dir.display());
                }
                self.open_outside(&file_url(&self.packs_dir));
            }
            Command::OpenDownloadPage => self.open_outside(installs::RELEASE_PAGE),
            Command::OpenReleasePage => self.open_outside(sortie_update::RELEASES_PAGE),
            Command::CheckUpdate => self.updater.check_now(false),
            Command::DownloadUpdate => self.updater.start_download(),
            Command::CancelUpdate => self.updater.cancel_download(),
            Command::ApplyUpdate => match self.updater.apply_and_restart() {
                Ok(()) => return Ok(true),
                Err(why) => self.say(format!("Could not start the update: {why}")),
            },
            Command::Resume => self.menu.close(),
            Command::Restart if self.flies_online() => {
                if let Some(c) = self.lobby.client() {
                    c.respawn();
                }
                self.menu.close();
            }
            Command::Restart => {
                if let Some(l) = self.flight.as_ref().map(|f| f.launch) {
                    self.start(l, renderer)?;
                }
            }
            Command::LeaveFlight => {
                let online = self.lobby.active();
                self.leave_flight();
                self.lobby.leave();
                if online {
                    self.menu.open(Page::Online);
                }
            }
            Command::Quit => return Ok(true),
        }
        Ok(false)
    }

    /// Builds the frame: the flight if there is one, else the jet preview,
    /// with the menus and cards over it.
    pub fn frame(
        &mut self,
        io: &mut Io<'_>,
        width: u32,
        height: u32,
        dt_s: f64,
        fps: Option<u32>,
    ) -> Scene {
        self.time_s += dt_s;
        io.music.hush(false);
        self.poll_installs(io.music, dt_s);
        let night = self.settings.night_cards;
        io.audio.set_levels(self.settings.audio_levels());
        let menu_open = self.menu.is_open();
        if menu_open {
            self.debrief_s += dt_s;
        }
        let online = self.flies_online();
        if online && menu_open {
            // The others do not wait.
            if let Some(f) = &mut self.flight {
                f.session.hands_off();
            }
            self.advance(dt_s);
        }
        let subtitle = self.talk(io.audio, dt_s);
        let writing = self.menu.page() == Some(Page::Chat);
        let mut ui = UiOverlay {
            night,
            fps: fps.filter(|_| self.settings.show_fps),
            ..UiOverlay::default()
        };
        let mut scene = if let (Some(f), Some((_, t))) = (&mut self.flight, &self.terrain) {
            let shake = f32::from(self.settings.camera_shake_percent) / 100.0;
            f.session.wants_film = self.settings.mission_film;
            f.session.g_vision = self.settings.pilot.g_vision;
            f.session.show_ending(self.settings.pilot.last_seconds);
            let dark = f.session.ending.is_dark().then_some(self.debrief_s);
            let ends = f.session.ending.is_running();
            f.session.show_body = self.settings.pilot.show_body;
            f.session.gun_sight = self.settings.gun_sight.hud();
            f.session.hud_style = self.settings.hud_style.hud();
            f.session.require_missile_lock = self.settings.require_missile_lock;
            f.session.handling = f
                .launch
                .handling_or(self.settings.cockpit_systems, &self.missions);
            f.session.own = f.launch.own();
            f.session.failures = self.settings.random_failures;
            f.session.ramp.show_line = self.settings.taxi_line;
            f.session.ramp.tier = self.tier;
            let air = self.air_effects.unwrap_or(self.settings.air_effects);
            f.session.air.realistic = air == AirEffects::Realistic;
            f.session.cinema = self.cinema.unwrap_or(self.settings.cinema);
            let rig = &mut f.session.camera;
            rig.reaction = shake;
            rig.head.feel = self.settings.pilot.feel(shake);
            rig.attention.settings = self.settings.pilot.look();
            rig.mouse_look = self.settings.pilot.mouse();
            let mut scene = f
                .session
                .build_scene(t, &self.free_cam, width, height, dt_s);
            f.session.aim_pointer();
            let alive = f.session.world.player().is_alive();
            // Menus own the screen; the flight HUD would only add noise.
            let quiet = (menu_open && !writing)
                || (online && !alive)
                || ends
                || f.session.shows_crash()
                || f.session.is_filmed();
            let film = self.aside.is_some();
            let hush = f.session.film_hush();
            io.music.hush(hush > 0.0);
            let ran_out = f.session.projector.as_ref().is_some_and(Projector::is_over);
            let stopped = ran_out || self.aside.as_ref().is_some_and(|a| a.stopped);
            // From the cockpit the HUD is part of the jet, so it has its own.
            let from_cockpit = scene.cockpit.is_some();
            let hud_knob = f.session.hud_knob();
            let glass = scene.cockpit.as_mut().map(|c| &mut c.hud);
            for hud in glass.into_iter().chain(&mut scene.hud) {
                hud.units = self.settings.units.hud();
                hud.brightness = f32::from(self.settings.hud_brightness_percent) / 100.0;
                hud.brightness *= 1.0 - hush;
                if from_cockpit {
                    hud.brightness *= hud_knob;
                }
                hud.night_cards = night;
                hud.show_panel = !quiet;
                hud.show_hints = self.settings.flight_hints && !quiet && !self.touched;
                hud.gamepad = !io.devices.is_empty();
                if self.touched {
                    hud.note = touch::reword_note(hud.note);
                }
                if film {
                    // The keys on the hint do other things here.
                    (hud.show_hints, hud.steering) = (false, None);
                }
                if hush > 0.0 {
                    (hud.show_hints, hud.show_panel) = (false, hud.show_panel && hush < 0.5);
                }
                if quiet {
                    (hud.show_help, hud.crashed) = (false, false);
                    (hud.gaze, hud.steering) = (None, None);
                    hud.note = "";
                    hud.hit_marker = 0.0;
                }
            }
            if quiet {
                scene.hud = None;
            }
            scene.dark = dark.map(|s| if menu_open { page_opacity(s) } else { 1.0 });
            if !menu_open {
                ui.letterbox = f.session.film_letterbox();
                if let Some(hint) = ui.letterbox.as_mut().and_then(|l| l.hint.as_mut()) {
                    *hint = skip_hint(io.config, self.touched);
                }
            }
            if hush > 0.3 && !menu_open {
                // The film has this moment to itself.
            } else if (!menu_open || writing) && !(ends && !f.session.ending.is_over()) {
                let objective = if let Some(b) = eject_card(&f.session, io.config, self.touched) {
                    Some(b)
                } else if online {
                    let mut b = self.lobby.banner(alive, f.session.world.player().safe);
                    if writing {
                        // No card: whoever writes still flies.
                        b.lines.push(format!("Say: {}_", self.menu.chat_line()));
                        b.lines.push("Enter sends, Esc cancels.".to_owned());
                    }
                    Some(b)
                } else if let (Some(a), Some(p)) = (&self.aside, &f.session.projector) {
                    Some(film_card(a, p, io.config, self.touched))
                } else {
                    ui.controls = f.session.control_tags();
                    let start = f
                        .session
                        .due_task()
                        .map(|d| start_card(&d, io.config, self.touched));
                    let card = start.or_else(|| {
                        let update = f.session.mission_update()?;
                        Some(objective_card(update, self.settings.flight_hints))
                    });
                    with_own_switches(card, &f.session)
                };
                let p = f.session.world.player().state.render_pos_m();
                let home = leaving_area_return_heading_deg(p.x, p.z, t.extent_m());
                ui.banner = with_subtitle(with_leaving_area_banner(objective, home), subtitle);
                // The music page shows the player itself; in flight a
                // notice is enough.
                ui.toast = io.music.notice().map(str::to_owned);
            }
            let mut heard = f.session.audio_frame((menu_open && !online) || stopped);
            if !self.settings.sky_effects.lightning {
                heard.thunder = None;
            }
            heard.switch = f.session.cockpit.take_moved();
            let volume = f32::from(io.music.settings.volume_percent) / 100.0;
            io.audio.prepare_film(f.session.film_music(), volume);
            io.audio.update(&heard, dt_s as f32);
            scene
        } else {
            let page = self.menu.page().unwrap_or(Page::Main);
            let dimensions = menu::shows_dimensions(page);
            self.hangar
                .set_loadout(self.stores.find(&self.settings.loadout));
            self.hangar.beside_card(menu::card_share(page), dimensions);
            self.hangar.update(dt_s as f32, self.persist);
            if !self.persist {
                self.hangar.settle();
            }
            let (scene, marks) =
                self.hangar
                    .scene(width, height, dimensions, night, self.time_s as f32);
            ui.sheet = Some(Sheet {
                marks,
                title_block: vec![
                    ("Aircraft".to_owned(), self.spec.name.clone()),
                    (
                        "Wing span".to_owned(),
                        format!("{:.2} m", self.spec.aero.wingspan_m),
                    ),
                    ("Grid".to_owned(), "2 m".to_owned()),
                ],
            });
            io.audio.update(
                &AudioFrameInput {
                    paused: true,
                    ..AudioFrameInput::default()
                },
                dt_s as f32,
            );
            scene
        };
        let board = online && (self.show_scores || self.lobby.between_rounds());
        if let Some(share) = self.installs.checking().filter(|_| menu_open) {
            ui.toast = Some(format!("Checking the pack: {:.0}%", share * 100.0));
        } else if let Some((text, _)) = &self.notice {
            ui.toast = Some(text.clone());
        }
        if let Some(card) = ui.banner.as_mut().filter(|_| self.touched) {
            touch::reword_card(card);
        }
        ui.page = self.with_menu(io, |menu, d| {
            let page = if writing { None } else { menu.build(d) };
            page.or_else(|| board.then(|| menu.score_board(d)))
        });
        if let Some(page) = ui.page.as_mut().filter(|_| self.touched) {
            // Rows and the way back are touched; keys would only take room.
            page.keys.clear();
        }
        scene.ui_overlay = Some(ui);
        scene
    }
}

/// Seconds a short note stays beside the view.
const NOTE_S: f64 = 2.0;
/// The gusts are the same in every flight, so that films and replays repeat.
const WIND_SEED: u64 = 0x57_1D;
/// Map used for the first free flight and by the command line.
const HOME_MAP: &str = "sierra";

/// Seconds a notice about a download or a dropped file stays.
const NOTICE_S: f64 = 6.0;
