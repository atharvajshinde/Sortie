//! The game behind the window: menus, the jet preview, the loaded map and
//! the flight in progress.

use std::path::PathBuf;

use glam::Vec3;
use sdl2::keyboard::{KeyboardState, Keycode};
use sortie_audio::{AudioEngine, AudioFrameInput, MusicPlayer, PlayState};
use sortie_core::sky_state::{DEFAULT_SKY, SkyState};
use sortie_input::{ActionFrame, ButtonAction, InputConfig, InputSnapshot};
use sortie_render::scene::Scene;
use sortie_render::ui_overlay::{Sheet, UiBanner, UiOverlay};
use sortie_render::{QualityTier, Renderer};
use sortie_script::desc::MissionEntry;
use sortie_script::{MissionOutcome, MissionUpdate, discover_missions};
use sortie_sim::aircraft::AircraftSpec;
use sortie_sim::fbw::FbwMode;
use sortie_sim::stores::StoresSpec;
use sortie_terrain::Terrain;

use crate::AppError;
use crate::cameras::{CameraMode, FreeCamera};
use crate::cli::Options;
use crate::hangar::{Hangar, ModelSize, dance_roll_rad, ease_roll};
use crate::logbook::{Logbook, MIN_LOGGED_S, Outcome, Recorder};
use crate::map_edge::{leaving_area_return_heading_deg, with_leaving_area_banner};
use crate::maps::{self, MapInfo};
use crate::menu::{self, Command, FlightInfo, MACARENA, Menu, MenuData, Page};
use crate::menu_pointer::MenuInput;
use crate::session::FlightSession;
use crate::settings::{LastFlight, Settings};

/// A flight to start, once its map is loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launch {
    /// Index into the mission list.
    Mission(usize),
    Free {
        map: usize,
        runway: bool,
    },
}

/// The flight in progress.
struct Flight {
    session: FlightSession,
    launch: Launch,
    recorder: Recorder,
    logged: bool,
}

/// Where a launch has got to.
struct Pending {
    launch: Launch,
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
    sun_rate: f64,
    /// Save settings, controls and the logbook. Off for fixed-length runs,
    /// so a screenshot never changes the player's files.
    persist: bool,
    saved: Settings,
    tier: QualityTier,
    spec: AircraftSpec,
    stores: StoresSpec,
    eye_point_local: Vec3,
    camera: CameraMode,
    missions: Vec<MissionEntry>,
    maps: Vec<MapInfo>,
    logbook: Logbook,
    hangar: Hangar,
    /// The loaded map and its index.
    terrain: Option<(usize, Terrain)>,
    flight: Option<Flight>,
    pending: Option<Pending>,
    free_cam: FreeCamera,
    dance_roll: f64,
    /// Seconds since launch, for the jet preview.
    time_s: f64,
}

impl Game {
    pub fn new(
        opts: &Options,
        mut settings: Settings,
        config_dir: PathBuf,
        data_dir: &std::path::Path,
        tier: QualityTier,
        size: ModelSize,
        eye_point_local: Vec3,
    ) -> Result<Self, AppError> {
        let spec = AircraftSpec::load(&data_dir.join("aircraft/f16c/aircraft.ron"))?;
        tracing::info!("loaded aircraft `{}`", spec.name);
        let stores = StoresSpec::load(&data_dir.join("aircraft/f16c/stores.ron"))?;
        if let Some(id) = &opts.loadout {
            settings.loadout.clone_from(id);
        }
        if stores.find(&settings.loadout).is_none() {
            tracing::warn!("unknown loadout `{}`; using the default", settings.loadout);
            settings.loadout = Settings::default().loadout;
        }
        let maps = maps::discover(data_dir);
        let logbook = Logbook::load(&config_dir);
        let mut menu = Menu::default();
        menu.select_map(&maps, HOME_MAP);
        Ok(Self {
            menu,
            persist: opts.frames.is_none(),
            saved: settings.clone(),
            settings,
            config_dir,
            data_dir: data_dir.to_owned(),
            sky: opts.sky.clone(),
            sun_rate: opts.sun_rate,
            tier,
            hangar: Hangar::new(size, spec.aero.wingspan_m as f32),
            spec,
            stores,
            eye_point_local,
            camera: opts
                .camera
                .as_deref()
                .and_then(CameraMode::from_name)
                .unwrap_or(if opts.free_fly {
                    CameraMode::FreeFly
                } else {
                    CameraMode::Chase
                }),
            missions: discover_missions(data_dir)?,
            maps,
            logbook,
            terrain: None,
            flight: None,
            pending: None,
            free_cam: FreeCamera::default_start(),
            dance_roll: 0.0,
            time_s: 0.0,
        })
    }

    /// The flight asked for on the command line, or free flight.
    pub fn launch_for(&self, opts: &Options) -> Launch {
        if let Some(id) = &opts.mission {
            match self.missions.iter().position(|m| m.desc.id == *id) {
                Some(i) => return Launch::Mission(i),
                None => tracing::warn!("unknown mission id `{id}`; starting free flight"),
            }
        }
        Launch::Free {
            map: self.maps.iter().position(|m| m.id == HOME_MAP).unwrap_or(0),
            runway: opts.runway,
        }
    }

    /// Loads the map if needed and starts flying.
    pub fn start(&mut self, launch: Launch, renderer: &mut Renderer) -> Result<(), AppError> {
        self.log_flight();
        let map = self.map_of(launch).ok_or(AppError::MissingDataDir)?;
        if self.terrain.as_ref().map(|(i, _)| *i) != Some(map) {
            self.terrain = None;
            self.flight = None;
            let t = Terrain::load(&self.maps[map].dir)?;
            renderer.load_terrain(&t, self.tier)?;
            self.terrain = Some((map, t));
        }
        let Some((_, terrain)) = &self.terrain else {
            return Err(AppError::MissingDataDir);
        };
        let map_id = &self.maps[map].id;
        let map_name = &self.maps[map].name;
        let runway = matches!(launch, Launch::Free { runway: true, .. });
        let loadout = self.stores.find(&self.settings.loadout).unwrap_or(0);
        let mut session = match self.flight.take() {
            Some(f) => f.session,
            None => FlightSession::new(
                self.spec.clone(),
                self.stores.clone(),
                loadout,
                terrain,
                self.eye_point_local,
                runway,
                self.camera,
            ),
        };
        session.set_loadout(loadout);
        if self.tier == QualityTier::Potato {
            session.parked_detail_m = 28.0;
            session.parked_range_m = 1_500.0;
        }
        let sky = match (&self.sky, launch) {
            (Some(name), _) => name,
            (None, Launch::Mission(i)) => self.missions.get(i).map_or(DEFAULT_SKY, |m| &m.desc.sky),
            (None, Launch::Free { .. }) => DEFAULT_SKY,
        };
        let sky = SkyState::load(&self.data_dir, sky)?;
        session.set_sky(&sky, terrain, self.sun_rate);
        let recorder = match launch {
            Launch::Mission(i) => {
                let entry = self.missions.get(i).ok_or(AppError::MissingDataDir)?;
                session.start_mission(i, entry, terrain)?;
                self.settings.last_flight = Some(LastFlight::Mission(entry.desc.id.clone()));
                Recorder::new(&entry.desc.title, false, map_name)
            }
            Launch::Free { .. } => {
                session.start_free_flight(terrain);
                if runway {
                    session.reset_runway(terrain);
                }
                self.settings.last_flight = Some(LastFlight::Free {
                    map: map_id.clone(),
                    runway,
                });
                Recorder::new("Free flight", true, map_name)
            }
        };
        self.flight = Some(Flight {
            session,
            launch,
            recorder,
            logged: false,
        });
        self.menu.close();
        Ok(())
    }

    /// Scripted dogfight for screenshots.
    pub fn setup_combat_demo(&mut self) {
        if let Some(f) = &mut self.flight {
            f.session.setup_combat_demo();
        }
    }

    /// Puts the free camera at `cam`, or beside the jet.
    pub fn place_free_camera(&mut self, cam: Option<FreeCamera>) {
        match (cam, &self.flight) {
            (Some(c), _) => self.free_cam = c,
            (None, Some(f)) => f.session.place_free_camera(&mut self.free_cam),
            (None, None) => {}
        }
    }

    fn map_of(&self, launch: Launch) -> Option<usize> {
        match launch {
            Launch::Mission(i) => {
                let id = &self.missions.get(i)?.desc.theatre;
                let found = self.maps.iter().position(|m| m.id == *id);
                if found.is_none() {
                    tracing::error!("the mission's map `{id}` is not installed");
                }
                found
            }
            Launch::Free { map, .. } => (map < self.maps.len()).then_some(map),
        }
    }

    /// Starts a flight chosen in the menus: at once if its map is in memory,
    /// otherwise behind a loading card.
    fn request(&mut self, launch: Launch, renderer: &mut Renderer) -> Result<(), AppError> {
        let Some(map) = self.map_of(launch) else {
            return Ok(());
        };
        if self.terrain.as_ref().map(|(i, _)| *i) == Some(map) {
            return self.start(launch, renderer);
        }
        let id = self.maps[map].id.clone();
        self.menu.select_map(&self.maps, &id);
        self.menu.open(Page::Loading);
        self.pending = Some(Pending {
            launch,
            shown: false,
        });
        Ok(())
    }

    /// Loads a requested map once the player has seen the loading card.
    pub fn start_pending(&mut self, renderer: &mut Renderer) -> Result<(), AppError> {
        match self.pending.take() {
            Some(p) if p.shown => self.start(p.launch, renderer),
            Some(p) => {
                self.pending = Some(Pending { shown: true, ..p });
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// Writes the current flight to the logbook, once.
    fn log_flight(&mut self) {
        let Some(f) = &mut self.flight else { return };
        if f.logged {
            return;
        }
        f.logged = true;
        let entry = f.recorder.finish(outcome(&f.session), message(&f.session));
        if entry.time_s < MIN_LOGGED_S || !self.persist {
            return;
        }
        self.logbook.add(entry);
        self.logbook.save(&self.config_dir);
    }

    /// Saves settings that changed since the last call.
    fn save_settings(&mut self) {
        if self.persist && self.settings != self.saved {
            self.settings.save(&self.config_dir);
            self.saved = self.settings.clone();
        }
    }

    /// Writes everything unsaved; call before exit.
    pub fn finish(&mut self, music: &mut MusicPlayer) {
        self.log_flight();
        self.save_settings();
        if self.persist && self.menu.page() == Some(Page::Music) {
            music.save_settings();
        }
    }

    fn with_menu<R>(
        &mut self,
        io: &mut Io<'_>,
        f: impl FnOnce(&mut Menu, &mut MenuData<'_>) -> R,
    ) -> R {
        let flight = self.flight.as_ref().map(|f| {
            let s = &f.session;
            let update = s.mission_update();
            FlightInfo {
                title: s.mission_title().unwrap_or("Free flight").to_owned(),
                objective: update.map_or_else(String::new, |u| u.objective.clone()),
                hint: update.map_or_else(String::new, |u| u.message.clone()),
                record: f.recorder.finish(outcome(s), message(s)),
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
            logbook: &self.logbook,
            spec: &self.spec,
            stores: &self.stores,
            devices: io.devices,
            snap: io.snap,
            tier: self.tier,
            flight,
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
        for &input in inputs {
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
                MenuInput::Key(Keycode::F2) if !menu.is_capturing() => {
                    if !menu.contains(Page::Controls) {
                        menu.open(Page::Controls);
                    }
                    None
                }
                MenuInput::Key(Keycode::F4) if !menu.is_capturing() => {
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
            if self.menu.page() != before {
                self.save_settings();
            }
        }
        if self.menu.is_capturing() {
            self.with_menu(io, |menu, d| menu.poll_capture(d));
        }
        Ok(false)
    }

    fn run(&mut self, command: Command, renderer: &mut Renderer) -> Result<bool, AppError> {
        match command {
            Command::StartMission(i) => self.request(Launch::Mission(i), renderer)?,
            Command::StartFree { map, runway } => {
                self.request(Launch::Free { map, runway }, renderer)?;
            }
            Command::FlyAgain => {
                if let Some(l) = self.last_launch() {
                    self.request(l, renderer)?;
                }
            }
            Command::Resume => self.menu.close(),
            Command::Restart => {
                if let Some(l) = self.flight.as_ref().map(|f| f.launch) {
                    self.start(l, renderer)?;
                }
            }
            Command::LeaveFlight => {
                self.log_flight();
                self.flight = None;
                self.menu.show(Page::Main);
            }
            Command::Quit => return Ok(true),
        }
        Ok(false)
    }

    fn last_launch(&self) -> Option<Launch> {
        match self.settings.last_flight.as_ref()? {
            LastFlight::Mission(id) => self
                .missions
                .iter()
                .position(|m| m.desc.id == *id)
                .map(Launch::Mission),
            LastFlight::Free { map, runway } => {
                self.maps
                    .iter()
                    .position(|m| m.id == *map)
                    .map(|map| Launch::Free {
                        map,
                        runway: *runway,
                    })
            }
        }
    }

    /// Throttle set now, which the input mapper needs for its keys.
    pub fn throttle(&self) -> f64 {
        self.flight
            .as_ref()
            .map_or(0.0, |f| f.session.inputs.throttle)
    }

    /// Flies one frame. Call only while no menu is open.
    pub fn fly(
        &mut self,
        actions: &ActionFrame,
        keys: &KeyboardState<'_>,
        io: &mut Io<'_>,
        dt_s: f64,
        demo_frame: Option<u64>,
    ) {
        let pressed = |b| actions.just_pressed(b);
        if pressed(ButtonAction::Pause) {
            self.menu.show(Page::Pause);
            return;
        }
        if pressed(ButtonAction::OpenControls) {
            self.menu.show(Page::Controls);
            return;
        }
        if pressed(ButtonAction::OpenMusic) {
            io.music.rescan();
            self.menu.show(Page::Music);
            return;
        }
        if pressed(ButtonAction::MusicPlayPause) {
            io.music.toggle(io.audio);
        }
        if pressed(ButtonAction::MusicNext) {
            io.music.next(io.audio);
        }
        if pressed(ButtonAction::MusicPrevious) {
            io.music.previous(io.audio);
        }
        let to_runway = pressed(ButtonAction::ResetRunway);
        let reset = to_runway || pressed(ButtonAction::ResetAirborne);
        if reset {
            self.log_flight();
        }
        let (Some(flight), Some((_, terrain))) = (&mut self.flight, &self.terrain) else {
            return;
        };
        if reset {
            // A new jet is a new flight in the logbook.
            flight.recorder = flight.recorder.restarted();
            flight.logged = false;
            if to_runway {
                flight.session.reset_runway(terrain);
            } else {
                flight.session.reset_airborne(terrain);
            }
        }
        let fl = &mut flight.session;
        apply_switches(fl, actions);
        let camera_before = fl.camera.mode;
        fl.camera.apply_input(actions, dt_s);
        if fl.camera.mode == CameraMode::FreeFly {
            if camera_before != CameraMode::FreeFly {
                fl.place_free_camera(&mut self.free_cam);
            }
            let p = self.free_cam.pos_m;
            let ground = terrain.height_at(p.x, p.z);
            self.free_cam.update(keys, dt_s, ground);
        } else {
            fl.apply_action_frame(actions, terrain);
        }
        if let Some(frame) = demo_frame {
            fl.drive_combat_demo_frame(frame);
        }
        fl.step_sim(terrain, dt_s);
        flight.recorder.observe(&fl.world);
        if fl.mission_outcome() != MissionOutcome::Active {
            self.menu.show(Page::Debrief);
            self.log_flight();
        }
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
        let night = self.settings.night_cards;
        let menu_open = self.menu.is_open();
        io.audio.set_levels(self.settings.audio_levels());
        let dance = io
            .music
            .find(MACARENA)
            .filter(|m| io.music.current() == Some(*m) && io.music.state() == PlayState::Playing);
        let roll = dance.map_or(0.0, |_| dance_roll_rad(io.music.status().position_s));
        self.dance_roll = ease_roll(self.dance_roll, roll, dt_s);

        let mut ui = UiOverlay {
            night,
            fps: fps.filter(|_| self.settings.show_fps),
            ..UiOverlay::default()
        };
        let mut scene = if let (Some(f), Some((_, t))) = (&mut self.flight, &self.terrain) {
            f.session.camera.reaction = f32::from(self.settings.camera_shake_percent) / 100.0;
            let mut scene = f
                .session
                .build_scene(t, &self.free_cam, width, height, dt_s);
            if menu_open {
                // Menus own the screen; the flight HUD would only add noise.
                scene.hud = None;
            } else {
                if let Some(hud) = &mut scene.hud {
                    hud.units = self.settings.units.hud();
                    hud.brightness = f32::from(self.settings.hud_brightness_percent) / 100.0;
                    hud.night_cards = night;
                    hud.show_hints = self.settings.flight_hints;
                }
                let objective = f
                    .session
                    .mission_update()
                    .map(|u| objective_card(u, self.settings.flight_hints));
                let p = f.session.world.player().state.render_pos_m();
                let home = leaving_area_return_heading_deg(p.x, p.z, t.extent_m());
                ui.banner = with_leaving_area_banner(objective, home);
                // The music page shows the player itself; in flight a
                // notice is enough.
                ui.toast = io.music.notice().map(str::to_owned);
            }
            io.audio
                .update(&f.session.audio_frame(menu_open), dt_s as f32);
            scene
        } else {
            let page = self.menu.page().unwrap_or(Page::Main);
            let dimensions = menu::shows_dimensions(page);
            self.hangar
                .set_loadout(self.stores.find(&self.settings.loadout));
            self.hangar.beside_card(menu::card_share(page), dimensions);
            self.hangar
                .update(dt_s as f32, self.persist, self.dance_roll as f32);
            if !self.persist {
                self.hangar.settle();
            }
            let (scene, marks) =
                self.hangar
                    .scene(width, height, dimensions, night, self.time_s as f32);
            ui.sheet = Some(Sheet {
                marks,
                title_block: vec![
                    ("Aircraft".to_owned(), "F-16C Fighting Falcon".to_owned()),
                    ("Version".to_owned(), "Block 50".to_owned()),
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
        ui.page = self.with_menu(io, |menu, d| menu.build(d));
        scene.ui_overlay = Some(ui);
        scene
    }
}

/// Map used for the first free flight and by the command line.
const HOME_MAP: &str = "sierra";

/// Cockpit switches that act when pressed.
fn apply_switches(fl: &mut FlightSession, actions: &ActionFrame) {
    let pressed = |b| actions.just_pressed(b);
    let inputs = &mut fl.inputs;
    if pressed(ButtonAction::ToggleGear) {
        inputs.gear_down = !inputs.gear_down;
    }
    if pressed(ButtonAction::ToggleAirbrake) {
        inputs.airbrake = if inputs.airbrake > 0.5 { 0.0 } else { 1.0 };
    }
    if pressed(ButtonAction::ToggleCanopy) {
        inputs.canopy_open = !inputs.canopy_open;
    }
    if pressed(ButtonAction::ToggleHook) {
        inputs.tailhook_down = !inputs.tailhook_down;
    }
    if pressed(ButtonAction::ToggleFbw) {
        inputs.fbw_mode = match inputs.fbw_mode {
            FbwMode::Normal => FbwMode::Direct,
            FbwMode::Direct => FbwMode::Normal,
        };
    }
    if pressed(ButtonAction::CycleWeapon) {
        fl.hud_mode = fl.hud_mode.next();
    }
    if pressed(ButtonAction::ToggleMasterArm) {
        fl.master_arm = !fl.master_arm;
    }
    if pressed(ButtonAction::ToggleHelp) {
        fl.show_help = !fl.show_help;
    }
}

fn outcome(s: &FlightSession) -> Outcome {
    match s.mission_outcome() {
        MissionOutcome::Active => Outcome::Ended,
        MissionOutcome::Won => Outcome::Completed,
        MissionOutcome::Lost => Outcome::Failed,
    }
}

/// The mission's closing words; nothing while it is still running.
fn message(s: &FlightSession) -> &str {
    s.mission_update()
        .filter(|u| u.outcome != MissionOutcome::Active)
        .map_or("", |u| u.message.as_str())
}

fn objective_card(update: &MissionUpdate, hints: bool) -> UiBanner {
    UiBanner {
        header: update.objective.clone(),
        lines: if hints && !update.message.is_empty() {
            vec![update.message.clone()]
        } else {
            Vec::new()
        },
        accent: update.outcome != MissionOutcome::Active,
    }
}
