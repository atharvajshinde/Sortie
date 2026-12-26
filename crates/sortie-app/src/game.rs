//! The game behind the window: menus, the jet preview, the loaded map and
//! the flight in progress.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use glam::{DVec3, Vec3};
use sdl2::keyboard::{KeyboardState, Keycode};
use sortie_assets::liveries::{DISPLAY, STANDARD};
use sortie_audio::radio::{Cue, Radio, RadioBook};
use sortie_audio::{AudioEngine, AudioFrameInput, MusicPlayer, PlayState};
use sortie_core::night::NightSky;
use sortie_core::ships::ShipKind;
use sortie_core::sky_state::{DEFAULT_SKY, SkyState, Weather};
use sortie_input::{ActionFrame, ButtonAction, InputConfig, InputSnapshot};
use sortie_net::fleet::{Fleet, ONLINE_JETS};
use sortie_render::clouds::CloudWeather;
use sortie_render::hud::HudMode;
use sortie_render::scene::Scene;
use sortie_render::ui_overlay::{Sheet, UiBanner, UiOverlay};
use sortie_render::{QualityTier, Renderer};
use sortie_script::desc::{EnemySpawn, MissionEntry, MissionKind};
use sortie_script::{CampaignDesc, MissionOutcome, MissionUpdate, discover_missions};
use sortie_sim::aim::push_aim;
use sortie_sim::aircraft::AircraftSpec;
use sortie_sim::stores::StoresSpec;
use sortie_sim::systems::Switch;
use sortie_sim::wind::Wind;
use sortie_terrain::Terrain;

use crate::AppError;
use crate::airflow::Airflow;
use crate::cameras::{CameraMode, FreeCamera};
use crate::campaign::{Progress, Standing};
use crate::cli::Options;
use crate::cockpit::{Cockpit, Fittings, Task};
use crate::film::Projector;
use crate::films::{self, FilmMeta, SavedFilm};
use crate::hangar::Hangar;
use crate::installs::{self, Installs};
use crate::jets::{LoadedJet, load_company, load_jet};
use crate::logbook::{Logbook, MIN_LOGGED_S, Outcome, Recorder};
use crate::map_edge::{leaving_area_return_heading_deg, with_leaving_area_banner};
use crate::maps::{self, MapInfo};
use crate::menu::{
    self, BindTarget, Command, DANCE_TRACK, ECLIPSE_TRACKS, FlightInfo, Menu, MenuData, Page,
};
use crate::menu_pointer::MenuInput;
use crate::online::{Event, Lobby};
use crate::packs::{self, Installed};
use crate::pilot::AutoLook;
use crate::radio;
use crate::session::{CrashDemo, DueTask, EngineDemo, FlightSession, page_opacity, sky_palette};
use crate::settings::{AirEffects, LastFlight, Settings};
use crate::show::{Show, Song, Stage};
use crate::start_place::StartPlace;
use crate::steering::MouseSteering;
use crate::touch::{self, TouchState};
use crate::updater::Updater;
use crate::wardrobe::{Dress, Squad, Wardrobe};

/// A flight to start, once its map is loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launch {
    /// Index into the mission list.
    Mission(usize),
    /// The same, as the next flight of the campaign.
    Campaign(usize),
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
            Self::Mission(i) | Self::Campaign(i) => Some(i),
            Self::Free { .. } | Self::Online => None,
        }
    }
}

/// The flight in progress.
struct Flight {
    session: FlightSession,
    launch: Launch,
    recorder: Recorder,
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

/// The airshow in progress.
struct Airshow {
    show: Show,
    /// Number of the jets' livery in the renderer.
    livery: u8,
    /// Page to show when it ends.
    back_to: Page,
    /// Track it is flown to, and whether that has been started.
    track: Option<usize>,
    started: bool,
    sun_dir: [f32; 3],
    haze: f32,
    clouds: CloudWeather,
    night: NightSky,
}

/// The song of the race with the moon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum SongCue {
    /// Not looked for yet.
    #[default]
    Unset,
    /// Loaded and held, so that its drop can meet the shadow.
    Held,
    /// Under way, with the shadow still to come.
    Running,
    /// Nothing more to do.
    Done,
}

/// What waits for its map.
#[derive(Debug, Clone, Copy)]
enum Next {
    Launch(Launch),
    /// The airshow to this track, and the page to show after it.
    Show(usize, Page),
    /// The film of the flight, from its beginning.
    Film,
    /// A saved film from disk, by index in `Game::films`.
    SavedFilm(usize),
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
    hangar: Hangar,
    /// The loaded map and its index.
    terrain: Option<(usize, Terrain)>,
    flight: Option<Flight>,
    /// Set while `flight` is a film.
    aside: Option<Aside>,
    pending: Option<Pending>,
    airshow: Option<Airshow>,
    /// The fingers fly: texts name buttons to touch, and the mouse is free.
    pub touched: bool,
    /// The jet that the mission in progress brings, instead of the chosen one.
    lent: Option<String>,
    song_cue: SongCue,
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
    /// Seconds until the music folder is read again, while the song the game
    /// needs is missing.
    song_wait_s: Option<f64>,
    free_cam: FreeCamera,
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
        loaded: LoadedJet,
    ) -> Result<Self, AppError> {
        let jet = data_dir.join("aircraft").join(&settings.aircraft);
        let spec = AircraftSpec::load(&jet.join("aircraft.ron"))?;
        tracing::info!("loaded aircraft `{}`", spec.name);
        let stores = StoresSpec::load(&jet.join("stores.ron"))?;
        if let Some(id) = &opts.loadout {
            settings.loadout.clone_from(id);
        }
        if stores.find(&settings.loadout).is_none() {
            tracing::warn!("unknown loadout `{}`; using the default", settings.loadout);
            settings.loadout = Settings::default().loadout;
        }
        let wardrobe = Wardrobe::load(data_dir)?;
        let livery = settings.livery(&spec.id);
        if wardrobe.known(&spec.id, livery) != livery {
            tracing::warn!("unknown livery `{livery}`; using the standard paint");
            settings.liveries.remove(&spec.id);
        }
        let maps = maps::discover(data_dir);
        let logbook = Logbook::load(&config_dir);
        let persist = opts.frames.is_none();
        let films = if persist {
            films::list(&config_dir, data_dir)
        } else {
            Vec::new()
        };
        let missions = discover_missions(data_dir)?;
        let campaign = CampaignDesc::load(data_dir, &missions)?;
        let progress = Progress::load(&config_dir);
        let packs = (!opts.no_packs).then(|| packs::list(data_dir, &config_dir));
        let packs_dir = packs::folder(&config_dir);
        let installs = Installs::new(&config_dir);
        let auto_check = settings.check_updates
            && (persist || std::env::var_os(sortie_update::manifest::UPDATE_URL_ENV).is_some())
            && (!opts.starts_in_flight() || opts.open_screen.is_some());
        let mut updater = Updater::start(&config_dir, auto_check);
        let startup_notice = updater
            .take_startup_notice()
            .map(|msg| (msg, NOTICE_S * 1.5));
        let mut menu = Menu::default();
        menu.select_map(&maps, HOME_MAP);
        Ok(Self {
            menu,
            persist,
            saved: settings.clone(),
            settings,
            config_dir,
            data_dir: data_dir.to_owned(),
            sky: opts.sky.clone(),
            weather: opts.weather,
            altitude_m: opts.altitude_m,
            sun_rate: opts.sun_rate,
            air_effects: opts.air_effects,
            tier,
            hangar: Hangar::new(loaded.size, spec.aero.wingspan_m as f32),
            spec,
            stores,
            eye_point_local: loaded.eye,
            fittings: loaded.fittings,
            camera: opts
                .camera
                .as_deref()
                .and_then(CameraMode::from_name)
                .unwrap_or(if opts.free_fly {
                    CameraMode::FreeFly
                } else {
                    CameraMode::Cockpit
                }),
            missions,
            campaign,
            progress,
            maps,
            packs,
            packs_dir,
            installs,
            updater,
            notice: startup_notice,
            map_pack: None,
            logbook,
            films,
            film_message: None,
            debrief_s: 0.0,
            asked_again: false,
            terrain: None,
            flight: None,
            aside: None,
            pending: None,
            airshow: None,
            touched: false,
            lent: None,
            song_cue: SongCue::Unset,
            lobby: Lobby::default(),
            radio: match RadioBook::load(&data_dir.join("radio")) {
                Ok(book) => Some((Radio::new(Arc::new(book)), radio::Watch::default())),
                Err(e) => {
                    tracing::warn!("no radio calls: {e}");
                    None
                }
            },
            wardrobe,
            hangar_livery: STANDARD.to_owned(),
            page_online: None,
            show_scores: false,
            song_wait_s: None,
            free_cam: FreeCamera::default_start(),
            time_s: 0.0,
        })
    }

    /// Loads the jet chosen in the Hangar, if it is another one. The Hangar
    /// offers the choice only between flights.
    fn change_jet(&mut self, renderer: &mut Renderer) -> Result<(), AppError> {
        if self.flight.is_none() {
            self.lent = None;
        }
        self.load_wanted_jet(renderer)
    }

    /// The same, but keeps to a jet that a mission has just brought.
    fn load_wanted_jet(&mut self, renderer: &mut Renderer) -> Result<(), AppError> {
        let wanted = self.lent.as_ref().unwrap_or(&self.settings.aircraft);
        if *wanted == self.spec.id || self.flight.is_some() {
            return Ok(());
        }
        let jet = self.data_dir.join("aircraft").join(wanted);
        self.spec = AircraftSpec::load(&jet.join("aircraft.ron"))?;
        self.stores = StoresSpec::load(&jet.join("stores.ron"))?;
        let loaded = load_jet(&self.data_dir, &self.spec.id, renderer, self.tier, true)?;
        self.eye_point_local = loaded.eye;
        self.fittings = loaded.fittings;
        STANDARD.clone_into(&mut self.hangar_livery);
        self.hangar = Hangar::new(loaded.size, self.spec.aero.wingspan_m as f32);
        tracing::info!("changed to `{}`", self.spec.name);
        Ok(())
    }

    /// The liveries of a flight that is about to begin.
    fn squad_for(&self, launch: Launch) -> Squad {
        let desc = launch.mission().and_then(|i| self.missions.get(i));
        let own = self.settings.livery(&self.spec.id);
        let livery = desc.and_then(|m| m.desc.livery.as_deref()).unwrap_or(own);
        self.wardrobe.squad(&self.spec.id, livery)
    }

    /// Everything a mission can bring into the air, later groups included.
    fn mission_dresses(&self, launch: Launch, squad: &Squad) -> Vec<Dress> {
        let mission = launch.mission().and_then(|i| self.missions.get(i));
        let enemies = mission.map_or(&[][..], |m| &m.desc.enemies);
        let of = |e: &EnemySpawn| {
            let jet = e.aircraft.as_ref().unwrap_or(&self.spec.id);
            (
                jet.clone(),
                squad.other(0, e.friendly, e.livery.as_deref()).to_owned(),
            )
        };
        enemies.iter().map(of).collect()
    }

    /// Keeps the liveries in use on the GPU. Pictures that turn up while
    /// something is on the screen are decoded beside the game.
    fn dress(&mut self, renderer: &mut Renderer) {
        if self.airshow.is_some() {
            return;
        }
        let Some(launch) = self.flight.as_ref().map(|f| f.launch) else {
            return self.dress_hangar(renderer);
        };
        if launch == Launch::Online {
            let mut worn = BTreeMap::new();
            let mut wanted = Vec::new();
            if let Some(c) = self.lobby.client() {
                for (id, jet, livery) in c.liveries() {
                    worn.insert(id, livery.to_owned());
                    if let Some(jet) = ONLINE_JETS.get(usize::from(jet)) {
                        wanted.push(((*jet).to_owned(), livery.to_owned()));
                    }
                }
            }
            if let Some(f) = &mut self.flight {
                f.session.squad.online = Some(worn);
                wanted.extend(f.session.dresses());
            }
            self.wardrobe.want(wanted, renderer);
        } else if let Some(f) = &self.flight {
            let mut wanted = self.mission_dresses(launch, &f.session.squad);
            wanted.extend(f.session.dresses());
            self.wardrobe.want(wanted, renderer);
        }
        if self.persist {
            self.wardrobe.poll(renderer);
        } else {
            self.wardrobe.settle(renderer);
        }
        if let Some(f) = &mut self.flight {
            f.session.squad.numbers = renderer.livery_numbers();
        }
    }

    /// The jet in the Hangar keeps its paint until the next one is there.
    fn dress_hangar(&mut self, renderer: &mut Renderer) {
        let jet = &self.spec.id;
        let chosen = self
            .wardrobe
            .known(jet, self.settings.livery(jet))
            .to_owned();
        let old = (jet.clone(), self.hangar_livery.clone());
        self.wardrobe
            .want([(jet.clone(), chosen.clone()), old], renderer);
        if self.persist {
            self.wardrobe.poll(renderer);
        } else {
            self.wardrobe.settle(renderer);
        }
        if self.wardrobe.is_settled() {
            self.hangar_livery = chosen;
        }
        self.hangar.livery = renderer.livery_numbers().of(jet, &self.hangar_livery);
    }

    /// The flight asked for on the command line, or free flight.
    pub fn launch_for(&self, opts: &Options) -> Launch {
        let asked = opts.mission.as_ref();
        let asked = asked.and_then(|id| self.missions.iter().position(|m| m.desc.id == *id));
        if let Some(id) = &opts.mission
            && asked.map_or(self.spec.free_flight_only, |i| {
                self.is_barred(Launch::Mission(i))
            })
        {
            tracing::warn!(
                "`{}` is for free flight only; not starting mission `{id}`",
                self.spec.id
            );
        } else if let Some(id) = &opts.mission {
            match self.missions.iter().position(|m| m.desc.id == *id) {
                Some(i) => return Launch::Mission(i),
                None => tracing::warn!("unknown mission id `{id}`; starting free flight"),
            }
        }
        Launch::Free {
            map: self.first_map(opts.map.as_deref()),
            start: opts.start,
        }
    }

    /// Loads the other kinds of jet that this flight can meet.
    fn load_company(&self, launch: Launch, renderer: &mut Renderer) -> Result<(), AppError> {
        let mut wanted: Vec<&str> = match launch {
            Launch::Mission(i) | Launch::Campaign(i) => {
                let enemies = self.missions.get(i).map_or(&[][..], |m| &m.desc.enemies);
                enemies
                    .iter()
                    .filter_map(|e| e.aircraft.as_deref())
                    .collect()
            }
            Launch::Online => ONLINE_JETS.to_vec(),
            Launch::Free { .. } => Vec::new(),
        };
        wanted.sort_unstable();
        wanted.dedup();
        wanted.retain(|id| *id != self.spec.id);
        load_company(&self.data_dir, &wanted, renderer)
    }

    /// Whether the chosen jet may not fly this.
    fn is_barred(&self, launch: Launch) -> bool {
        self.spec.free_flight_only
            && !matches!(launch, Launch::Free { .. })
            && self.jet_of(launch).is_none()
    }

    /// The jet that a mission brings for its player.
    fn jet_of(&self, launch: Launch) -> Option<&String> {
        self.missions.get(launch.mission()?)?.desc.aircraft.as_ref()
    }

    /// Whether a scripted fight can be shown with this jet.
    fn can_fight(&self) -> bool {
        if self.spec.free_flight_only {
            tracing::warn!("`{}` is unarmed and does not fight", self.spec.id);
        }
        !self.spec.free_flight_only
    }

    /// Loads the map if needed and starts flying.
    pub fn start(&mut self, launch: Launch, renderer: &mut Renderer) -> Result<(), AppError> {
        // The menus do not offer it; nothing else may get past them.
        if self.is_barred(launch) {
            tracing::warn!("`{}` is for free flight only", self.spec.id);
            self.lobby.leave();
            self.leave_flight();
            return Ok(());
        }
        self.log_flight();
        self.song_cue = SongCue::Unset;
        let map = self.map_of(launch).ok_or(AppError::MissingDataDir)?;
        let lent = self.jet_of(launch).cloned();
        if lent != self.lent {
            // The session belongs to the other jet.
            self.flight = None;
            self.lent = lent;
            self.load_wanted_jet(renderer)?;
        }
        self.load_map(map, renderer)?;
        self.load_company(launch, renderer)?;
        let squad = self.squad_for(launch);
        let mut wanted = self.mission_dresses(launch, &squad);
        for livery in [&squad.player, &squad.wingmen] {
            wanted.push((self.spec.id.clone(), livery.clone()));
        }
        self.wardrobe.want(wanted, renderer);
        self.wardrobe.settle(renderer);
        let Some((_, terrain)) = &self.terrain else {
            return Err(AppError::MissingDataDir);
        };
        let map_id = &self.maps[map].id;
        let map_name = &self.maps[map].name;
        let start = match launch {
            Launch::Free { start, .. } => start,
            _ => StartPlace::Air,
        };
        let loadout = self.stores.find(&self.settings.loadout).unwrap_or(0);
        let mut session = match self.flight.take() {
            Some(f) => f.session,
            None => FlightSession::new(
                self.spec.clone(),
                self.stores.clone(),
                loadout,
                terrain,
                self.eye_point_local,
                start,
                self.camera,
            ),
        };
        session.set_traffic(sortie_net::host::traffic(&self.maps[map].dir));
        session.cockpit = Cockpit::new(Arc::clone(&self.fittings), &session.places());
        session.models = renderer.aircraft_ids().map(str::to_owned).collect();
        session.squad = squad;
        session.squad.numbers = renderer.livery_numbers();
        session.set_loadout(loadout);
        if self.tier == QualityTier::Potato {
            session.parked_detail_m = 20.0;
            session.parked_range_m = 1_500.0;
            session.air = Airflow::simple().over(session.air.climate);
        }
        let sky = match (&self.sky, launch) {
            (Some(name), _) => name,
            (None, Launch::Mission(i) | Launch::Campaign(i)) => {
                self.missions.get(i).map_or(DEFAULT_SKY, |m| &m.desc.sky)
            }
            (None, Launch::Online) => self.lobby.map().map_or(DEFAULT_SKY, |m| &m.sky),
            (None, Launch::Free { .. }) => &self.settings.free_sky,
        };
        let weather = match launch {
            // Everybody has to be hidden by the same clouds.
            Launch::Online => self.lobby.map().map(|m| m.weather),
            _ if self.weather.is_some() => self.weather,
            Launch::Mission(i) | Launch::Campaign(i) => {
                self.missions.get(i).and_then(|m| m.desc.weather)
            }
            Launch::Free { .. } => Some(self.settings.free_weather),
        };
        let sky_id = sky.to_owned();
        let sky = SkyState::load(&self.data_dir, sky).or_else(|e| {
            // Another player's server may use a sky this copy lacks.
            tracing::warn!("sky `{sky}`: {e}");
            SkyState::load(&self.data_dir, DEFAULT_SKY)
        })?;
        let sky = weather.map_or(sky, |w| sky.in_weather(w));
        let flight_weather = sky.weather;
        session.set_sky(&sky, terrain, self.sun_rate);
        let loadout_id = self
            .stores
            .loadouts
            .get(loadout)
            .map_or_else(|| self.settings.loadout.clone(), |l| l.id.clone());
        let livery_id = session.squad.player.clone();
        let (recorder, film_meta) = match launch {
            Launch::Mission(i) | Launch::Campaign(i) => {
                let entry = self.missions.get(i).ok_or(AppError::MissingDataDir)?;
                session.start_mission(i, entry, terrain)?;
                // "Fly again" on the first page must not fly past the campaign.
                if matches!(launch, Launch::Mission(_)) {
                    self.settings.last_flight = Some(LastFlight::Mission(entry.desc.id.clone()));
                }
                let meta = FilmMeta {
                    title: entry.desc.title.clone(),
                    map_id: map_id.clone(),
                    map_name: map_name.clone(),
                    mission_id: Some(entry.desc.id.clone()),
                    start: StartPlace::Air,
                    aircraft_id: self.spec.id.clone(),
                    loadout_id: entry
                        .desc
                        .loadout
                        .clone()
                        .unwrap_or_else(|| loadout_id.clone()),
                    livery_id,
                    sky: sky_id,
                    weather: flight_weather,
                };
                (
                    Recorder::new(&entry.desc.title, false, map_name),
                    Some(meta),
                )
            }
            Launch::Online => {
                session.start_online(terrain);
                let fleet = Fleet::load(&self.data_dir)?;
                self.lobby.loaded(
                    &mut session.world,
                    fleet,
                    loadout as u8,
                    &session.squad.player,
                );
                (Recorder::new("Online", true, map_name), None)
            }
            Launch::Free { .. } => {
                session.start_free_flight(start, terrain);
                self.settings.last_flight = Some(LastFlight::Free {
                    map: map_id.clone(),
                    start,
                });
                let meta = FilmMeta {
                    title: "Free flight".to_owned(),
                    map_id: map_id.clone(),
                    map_name: map_name.clone(),
                    mission_id: None,
                    start,
                    aircraft_id: self.spec.id.clone(),
                    loadout_id,
                    livery_id,
                    sky: sky_id,
                    weather: flight_weather,
                };
                (Recorder::new("Free flight", true, map_name), Some(meta))
            }
        };
        self.film_message = None;
        self.flight = Some(Flight {
            session,
            launch,
            recorder,
            logged: false,
            film_meta,
            film_saved: false,
        });
        self.menu.close();
        if launch == Launch::Online
            && let Some(page) = self.page_online.take()
        {
            self.menu.open_path(&page);
        }
        Ok(())
    }

    fn load_map(&mut self, map: usize, renderer: &mut Renderer) -> Result<(), AppError> {
        let id = &self.maps[map].id;
        let pack = self
            .packs
            .as_ref()
            .filter(|_| !self.settings.packs_off.contains(id))
            .and_then(|p| packs::find(p, id));
        let used = pack.as_ref().map(|p| p.path().to_path_buf());
        if self.terrain.as_ref().map(|(i, _)| *i) != Some(map) || self.map_pack != used {
            self.terrain = None;
            self.flight = None;
            let mut t = Terrain::load(&self.maps[map].dir)?;
            if let Some(m) = self.altitude_m {
                t.desc.free_flight.altitude_m = m;
            }
            renderer.set_pack(pack);
            renderer.load_terrain(&t, self.tier)?;
            self.map_pack = used;
            self.terrain = Some((map, t));
        }
        Ok(())
    }

    /// The map asked for on the command line, or the one at home.
    fn first_map(&self, asked: Option<&str>) -> usize {
        let of = |id: &str| self.maps.iter().position(|m| m.id == id);
        asked
            .and_then(|id| {
                let found = of(id);
                if found.is_none() {
                    tracing::warn!("unknown map `{id}`; flying at home");
                }
                found
            })
            .or_else(|| of(HOME_MAP))
            .unwrap_or(0)
    }

    fn home_map(&self) -> Option<usize> {
        self.maps.iter().position(|m| m.id == HOME_MAP)
    }

    /// Starts the airshow over the home airfield. `track` starts with it;
    /// `frozen` stays on one beat instead.
    pub fn start_show(
        &mut self,
        track: Option<usize>,
        frozen: Option<f64>,
        renderer: &mut Renderer,
    ) -> Result<(), AppError> {
        let map = self.home_map().ok_or(AppError::MissingDataDir)?;
        self.load_map(map, renderer)?;
        let Some((_, terrain)) = &self.terrain else {
            return Err(AppError::MissingDataDir);
        };
        let centre = terrain.desc.airfields.first().map_or(DVec3::ZERO, |a| {
            DVec3::new(a.center_x_m, a.elevation_m, a.center_z_m)
        });
        let sky = SkyState::load(&self.data_dir, self.sky.as_deref().unwrap_or(SHOW_SKY))?;
        let sky = self.weather.map_or(sky, |w| sky.in_weather(w));
        let clock = sky.at(terrain.desc.location);
        let sun = clock.sun(0.0);
        let jet = &self.spec.id;
        self.wardrobe
            .want([(jet.clone(), DISPLAY.to_owned())], renderer);
        self.wardrobe.settle(renderer);
        let livery = renderer.livery_numbers().of(jet, DISPLAY);
        self.airshow = Some(Airshow {
            show: Show::new(centre, frozen),
            livery,
            back_to: Page::Hangar,
            track,
            started: false,
            sun_dir: sortie_render::camera::direction(
                sun.azimuth_rad as f32,
                sun.elevation_rad as f32,
            ),
            haze: sky.haze as f32,
            clouds: CloudWeather::new(&sky, 0.0),
            night: clock.night(0.0),
        });
        tracing::info!("airshow started");
        self.menu.close();
        Ok(())
    }

    /// Ends the airshow, if there is one, and goes back to the menu.
    pub fn skip_show(&mut self) -> bool {
        let Some(a) = self.airshow.take() else {
            return false;
        };
        tracing::info!("airshow ended");
        self.menu.show(Page::Main);
        if a.back_to != Page::Main {
            self.menu.open(a.back_to);
        }
        true
    }

    /// Asks for the song of the opening if it is missing, until the player
    /// chooses to go without it.
    /// Otherwise starts the opening, if `opening` and no flight is on.
    /// Returns true if the opening will play now or once the song is there.
    pub fn require_song(&mut self, music: &mut MusicPlayer, opening: bool) -> bool {
        let opening = opening && self.flight.is_none();
        match music.find(DANCE_TRACK) {
            Some(track) if opening => self.open_with_show(track),
            Some(_) => {}
            None if self.settings.skip_song => return false,
            None => {
                tracing::info!("the opening song is missing");
                music.create_dir();
                self.menu.show(Page::NeedSong);
                self.song_wait_s = Some(SONG_LOOK_S);
            }
        }
        opening
    }

    fn open_with_show(&mut self, track: usize) {
        if let Some(map) = self.home_map() {
            self.menu.show(Page::Main);
            self.load_behind_card(Next::Show(track, Page::Main), map);
        }
    }

    /// Looks for the missing song now and then, and goes on once it is there.
    fn look_for_song(&mut self, music: &mut MusicPlayer, dt_s: f64) {
        let Some(left) = &mut self.song_wait_s else {
            return;
        };
        *left -= dt_s;
        if *left <= 0.0 {
            *left = SONG_LOOK_S;
            music.rescan();
        }
        let Some(track) = music.find(DANCE_TRACK) else {
            return;
        };
        self.song_wait_s = None;
        if self.flight.is_some() {
            self.menu.close();
        } else {
            self.open_with_show(track);
        }
    }

    fn skip_song(&mut self) {
        self.settings.skip_song = true;
        self.song_wait_s = None;
        if self.flight.is_some() {
            self.menu.close();
        } else {
            self.menu.show(Page::Main);
        }
    }

    /// Plays the song of the race with the moon from the player's own folder:
    /// its drop comes as the sun goes out.
    fn cue_song(&mut self, io: &mut Io<'_>) {
        if self.song_cue == SongCue::Done || self.aside.is_some() || !self.persist {
            return;
        }
        let Some(f) = &self.flight else { return };
        if f.session.eclipse().is_none() {
            return;
        }
        if self.song_cue == SongCue::Unset {
            io.music.rescan();
            let song = ECLIPSE_TRACKS.iter().find_map(|name| io.music.find(name));
            self.song_cue = match song {
                Some(track) if io.audio.is_active() => {
                    io.music.cue(track, io.audio);
                    SongCue::Held
                }
                _ => {
                    tracing::info!("no song for the eclipse in the music folder");
                    SongCue::Done
                }
            };
            return;
        }
        match io.music.state() {
            PlayState::Loading => return,
            PlayState::Stopped => {
                self.song_cue = SongCue::Done;
                return;
            }
            PlayState::Playing | PlayState::Paused => {}
        }
        let status = io.music.status();
        let speed = f64::from(io.music.settings.speed_percent.max(1)) / 100.0;
        let drop_s = status.drop_s.unwrap_or(0.0);
        let Some(f) = &mut self.flight else { return };
        let left_s = f.session.totality_in_s();
        if left_s == Some(0.0) || f.session.eclipse_film.is_some() {
            // A small error is less to hear than a jump.
            if self.song_cue == SongCue::Held || (status.position_s - drop_s).abs() > 0.4 {
                io.music.go(drop_s, io.audio);
            }
            self.song_cue = SongCue::Done;
        } else if self.song_cue == SongCue::Running {
            f.session.song_dropped = status.position_s >= drop_s;
        } else if let Some(left_s) = left_s.filter(|s| *s <= drop_s / speed) {
            // Late, it begins as far in as the shadow is near.
            io.music.go((drop_s - left_s * speed).max(0.0), io.audio);
            self.song_cue = SongCue::Running;
        }
    }

    /// Moves the airshow on and draws it; `None` when there is none.
    fn show_frame(&mut self, io: &mut Io<'_>, width: u32, height: u32, dt_s: f64) -> Option<Scene> {
        let a = self.airshow.as_mut()?;
        if let Some(track) = a.track
            && !a.started
            && io.audio.is_active()
        {
            a.started = true;
            io.music.play(track, io.audio);
        }
        let song = if !io.audio.is_active() {
            Song::Silent
        } else if io.music.current() != a.track {
            Song::Gone
        } else {
            match io.music.state() {
                PlayState::Loading => Song::Loading,
                PlayState::Playing => Song::Playing {
                    position_s: io.music.status().position_s,
                    speed: f64::from(io.music.settings.speed_percent) / 100.0,
                },
                PlayState::Paused => Song::Paused,
                PlayState::Stopped => Song::Gone,
            }
        };
        if !a.show.advance(song, dt_s) {
            self.skip_show();
            return None;
        }
        let (a, (_, terrain)) = (self.airshow.as_ref()?, self.terrain.as_ref()?);
        let stage = Stage {
            palette: sky_palette(terrain, a.haze),
            sun_dir: a.sun_dir,
            clouds: a.clouds,
            night: a.night,
            tier: self.tier,
            livery: a.livery,
            ground_m: &|x, z| terrain.height_at(x, z),
        };
        let mut scene = a.show.scene(&stage, width, height);
        scene.ui_overlay = Some(UiOverlay {
            letterbox: Some(a.show.letterbox()),
            ..UiOverlay::default()
        });
        io.audio.update(
            &AudioFrameInput {
                paused: true,
                ..AudioFrameInput::default()
            },
            dt_s as f32,
        );
        Some(scene)
    }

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
        if self.menu.is_open() || self.airshow.is_some() {
            return None;
        }
        let s = &self.flight.as_ref()?.session;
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

    /// The flight whose switches the pointer works now.
    pub fn panel(&mut self) -> Option<&mut FlightSession> {
        let open = self.menu.is_open() || self.aside.is_some();
        self.flight
            .as_mut()
            .map(|f| &mut f.session)
            .filter(|s| !open && s.pointer_free())
    }

    /// Scripted dogfight for screenshots.
    pub fn setup_combat_demo(&mut self) {
        if self.can_fight()
            && let Some(f) = &mut self.flight
        {
            f.session.setup_combat_demo();
        }
    }

    /// Puts the jet at this Mach number and height above the ground, for
    /// screenshots.
    pub fn start_at(&mut self, mach: f64, agl_m: f64) {
        if let (Some(f), Some((_, terrain))) = (&mut self.flight, &self.terrain) {
            f.session.start_at(mach, agl_m, terrain);
        }
    }

    /// Puts the aim circle off the nose, for screenshots.
    pub fn point_aim(&mut self, right_rad: f64, up_rad: f64) {
        if let Some(f) = &mut self.flight {
            let nose = f.session.world.player().state.att * DVec3::X;
            let aim = push_aim(nose, right_rad, up_rad, nose, std::f64::consts::PI);
            f.session.steering.point(aim);
        }
    }

    /// Ends the flight in this way, for pictures.
    pub fn setup_crash_demo(&mut self, demo: CrashDemo) {
        if let (Some(f), Some((_, t))) = (&mut self.flight, &self.terrain) {
            f.session.setup_crash_demo(demo, t);
        }
    }

    /// Shows the engines of a twin one by one, with numbers.
    pub fn setup_engine_demo(&mut self, demo: EngineDemo) {
        if let Some(f) = &mut self.flight {
            f.session.setup_engine_demo(demo);
        }
    }

    /// Dive at the bombing range, for screenshots.
    pub fn setup_bomb_demo(&mut self) {
        if self.can_fight()
            && let Some(f) = &mut self.flight
        {
            f.session.setup_bomb_demo();
        }
    }

    /// Dive at a ship, for screenshots.
    pub fn setup_ship_demo(&mut self, kind: ShipKind) {
        if self.can_fight()
            && let Some(f) = &mut self.flight
        {
            f.session.setup_ship_demo(kind);
        }
    }

    /// The computer taxis the jet, for screenshots.
    pub fn setup_taxi_demo(&mut self, start_m: f64, flies: bool) {
        if let (Some(f), Some((_, t))) = (&mut self.flight, &self.terrain) {
            f.session.setup_taxi_demo(t, start_m, flies);
        }
    }

    /// Fight flown by the computer on both sides, for recordings.
    pub fn setup_dogfight_demo(&mut self) {
        if self.can_fight()
            && let Some(f) = &mut self.flight
        {
            f.session.setup_dogfight_demo();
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
            Launch::Mission(i) | Launch::Campaign(i) => {
                let id = &self.missions.get(i)?.desc.theatre;
                let found = self.maps.iter().position(|m| m.id == *id);
                if found.is_none() {
                    tracing::error!("the mission's map `{id}` is not installed");
                }
                found
            }
            Launch::Online => {
                let id = &self.lobby.map()?.theatre;
                self.maps.iter().position(|m| m.id == *id)
            }
            Launch::Free { map, .. } => (map < self.maps.len()).then_some(map),
        }
    }

    /// Starts a flight chosen in the menus: at once if its map is in memory,
    /// otherwise behind a loading card.
    fn request(&mut self, launch: Launch, renderer: &mut Renderer) -> Result<(), AppError> {
        if self.is_barred(launch) {
            return Ok(());
        }
        let Some(map) = self.map_of(launch) else {
            return Ok(());
        };
        if self.terrain.as_ref().map(|(i, _)| *i) == Some(map) {
            return self.start(launch, renderer);
        }
        self.load_behind_card(Next::Launch(launch), map);
        Ok(())
    }

    fn load_behind_card(&mut self, next: Next, map: usize) {
        let id = self.maps[map].id.clone();
        self.menu.select_map(&self.maps, &id);
        self.menu.open(Page::Loading);
        self.pending = Some(Pending { next, shown: false });
    }

    /// Loads a requested map at once, for when something else covers the wait.
    pub fn load_pending(&mut self, renderer: &mut Renderer) -> Result<(), AppError> {
        if let Some(p) = &mut self.pending {
            p.shown = true;
        }
        self.start_pending(renderer)
    }

    /// Hosts a game, or joins the one at `address`, as the command line asks.
    pub fn go_online(&mut self, address: Option<&str>) {
        let command = match address {
            None => Command::HostGame,
            Some(a) => {
                a.clone_into(&mut self.settings.online.address);
                Command::JoinAddress
            }
        };
        self.enter_lobby(command);
    }

    fn enter_lobby(&mut self, command: Command) {
        if self.spec.free_flight_only {
            // That page says why.
            self.menu.show(Page::Main);
            self.menu.open(Page::Online);
            return;
        }
        let online = &self.settings.online;
        match command {
            Command::HostGame => {
                let mut rules = online.clone();
                let map = self.maps.iter().find(|m| m.id == rules.map);
                if map.is_some_and(|m| m.airfield.is_none()) {
                    // The menu says so where the start is chosen.
                    rules.start = sortie_net::protocol::Start::Air;
                }
                self.lobby
                    .host(&self.data_dir, &rules, self.settings.pilot.wind);
            }
            Command::Join { address, theatre } => {
                self.lobby
                    .join(&self.data_dir, address, &theatre, &online.name);
            }
            Command::JoinAddress => self.lobby.join_address(&online.address),
            _ => return,
        }
        self.menu.show(Page::Main);
        self.menu.open(Page::Online);
        if self.lobby.active() {
            self.menu.open(Page::Joining);
        }
    }

    /// Keeps the connection and the list of servers going. Call every frame.
    pub fn poll_online(&mut self, renderer: &mut Renderer, dt_s: f64) -> Result<(), AppError> {
        let looking = self.menu.page() == Some(Page::Online);
        self.lobby.browse(looking);
        let event = self
            .lobby
            .poll(&self.data_dir, &self.settings.online.name, dt_s);
        match event {
            None => {}
            Some(Event::Load(id)) => match self.map_of(Launch::Online) {
                Some(map) => self.load_behind_card(Next::Launch(Launch::Online), map),
                None => tracing::error!("the server's map `{id}` is not installed"),
            },
            Some(Event::Over) => {
                self.pending = None;
                self.leave_flight();
                self.menu.open(Page::Online);
            }
        }
        self.change_jet(renderer)?;
        self.dress(renderer);
        Ok(())
    }

    fn leave_flight(&mut self) {
        self.log_flight();
        self.flight = None;
        self.menu.show(Page::Main);
    }

    /// Whether the flight in progress is an online game.
    fn flies_online(&self) -> bool {
        self.flight
            .as_ref()
            .is_some_and(|f| f.launch == Launch::Online)
    }

    /// Loads a requested map once the player has seen the loading card.
    pub fn start_pending(&mut self, renderer: &mut Renderer) -> Result<(), AppError> {
        match self.pending.take() {
            Some(p) if p.shown => match p.next {
                Next::Launch(l) => self.start(l, renderer),
                Next::Film => self.start_film(renderer),
                Next::SavedFilm(i) => self.start_saved_film(i, renderer),
                Next::Show(track, back_to) => {
                    self.start_show(Some(track), None, renderer)?;
                    if let Some(a) = &mut self.airshow {
                        a.back_to = back_to;
                    }
                    Ok(())
                }
            },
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
        if matches!(f.launch, Launch::Campaign(_))
            && let Some(c) = &self.campaign
        {
            self.progress.add(c, &entry);
            if self.persist {
                self.progress.save(&self.config_dir);
            }
        }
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
        self.end_film();
        self.lobby.leave();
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
                title: match f.launch {
                    Launch::Online => "Online".to_owned(),
                    _ => s.mission_title().unwrap_or("Free flight").to_owned(),
                },
                objective: update.map_or_else(String::new, |u| u.objective.clone()),
                hint: update.map_or_else(String::new, |u| u.message.clone()),
                record: f.recorder.finish(outcome(s), message(s)),
                campaign: matches!(f.launch, Launch::Campaign(_)),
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
            Command::Show(track) => {
                if let Some(map) = self.home_map() {
                    if self.terrain.as_ref().map(|(i, _)| *i) == Some(map) {
                        self.start_show(Some(track), None, renderer)?;
                    } else {
                        self.load_behind_card(Next::Show(track, Page::Hangar), map);
                    }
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
            Command::SkipSong => self.skip_song(),
            Command::OpenLink(url) => self.open_outside(url),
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

    fn find_packs(&mut self) {
        if let Some(found) = &mut self.packs {
            *found = packs::list(&self.data_dir, &self.config_dir);
        }
    }

    /// Opens a page or a folder with the system's own program. Runs of a
    /// fixed length open nothing.
    fn open_outside(&mut self, url: &str) {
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

    fn say(&mut self, text: String) {
        self.notice = Some((text, NOTICE_S));
    }

    /// A file was dropped on the window.
    pub fn drop_file(&mut self, file: &std::path::Path, music: &MusicPlayer) {
        let said = self.installs.take(file, music.dir());
        self.say(said);
    }

    fn poll_installs(&mut self, music: &mut MusicPlayer, dt_s: f64) {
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
    fn next_of_campaign(&self) -> Option<usize> {
        let c = self.campaign.as_ref()?;
        let Standing::Next(n) = self.progress.standing(c) else {
            return None;
        };
        let id = &c.flights.get(n)?.mission;
        self.missions.iter().position(|m| m.desc.id == *id)
    }

    fn last_launch(&self) -> Option<Launch> {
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
        if self.airshow.is_some() {
            return;
        }
        if self.aside.is_some() {
            self.watch(actions, keys, dt_s);
            return;
        }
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
        let mut reset = to_runway || pressed(ButtonAction::ResetAirborne);
        let online = self.flies_online();
        self.show_scores = online && actions.is_held(ButtonAction::ShowScores);
        if online && pressed(ButtonAction::Chat) {
            self.menu.show(Page::Chat);
            return;
        }
        if online
            && std::mem::take(&mut reset)
            && let Some(c) = self.lobby.client()
        {
            c.respawn();
        }
        if reset {
            self.log_flight();
            let launch = self.flight.as_ref().map(|f| f.launch);
            if let Some(l) = launch.filter(|l| l.mission().is_some()) {
                // The enemies and the script start again with the jet.
                self.pending = Some(Pending {
                    next: Next::Launch(l),
                    shown: true,
                });
                return;
            }
        }
        let (Some(flight), Some((_, terrain))) = (&mut self.flight, &self.terrain) else {
            return;
        };
        if reset {
            // A new jet is a new flight in the logbook.
            flight.recorder = flight.recorder.restarted();
            flight.logged = false;
            let start = if to_runway {
                StartPlace::Runway
            } else {
                StartPlace::Air
            };
            flight.session.reset(start, terrain);
            flight.film_saved = false;
            if let Some(m) = &mut flight.film_meta {
                m.start = start;
            }
        }
        let fl = &mut flight.session;
        if fl.eclipse_film.is_some() {
            if pressed(ButtonAction::FireGun) || pressed(ButtonAction::CycleCamera) {
                fl.end_eclipse_film();
            } else {
                self.advance(dt_s);
                return;
            }
        }
        fl.gun_sight = self.settings.gun_sight.hud();
        fl.hud_style = self.settings.hud_style.hud();
        fl.require_missile_lock = self.settings.require_missile_lock;
        fl.apply_switches(actions);
        fl.step_pointer(actions, dt_s);
        fl.hold_eject(actions.is_held(ButtonAction::Eject), dt_s);
        let camera_before = fl.camera.mode;
        let kept = fl.camera.free_look_kept();
        fl.camera.apply_input(actions, dt_s);
        if fl.camera.free_look_kept() != kept {
            let text = if kept {
                "FREE LOOK OFF"
            } else {
                "FREE LOOK ON"
            };
            fl.set_note(text, NOTE_S, false);
        }
        if actions.just_pressed(ButtonAction::ToggleAutoLook) {
            let mode = &mut self.settings.pilot.auto_look;
            if *mode == AutoLook::Off {
                *mode = AutoLook::default();
                fl.set_note("AUTO LOOK ON", NOTE_S, false);
            } else {
                *mode = AutoLook::Off;
                fl.set_note("AUTO LOOK OFF", NOTE_S, false);
            }
        }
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
        fl.steering.mode = if self.touched {
            MouseSteering::Off
        } else {
            self.settings.pilot.mouse_steering
        };
        fl.steering.speed = self.settings.pilot.steer_speed();
        if !online {
            // Online the server says how the air moves.
            fl.world.wind = Wind::new(self.settings.pilot.wind, WIND_SEED);
        }
        fl.steering.self_centre = self.settings.pilot.mouse_self_centre;
        fl.take_mouse(actions, dt_s);
        if let Some(frame) = demo_frame {
            fl.drive_combat_demo_frame(frame);
        }
        self.advance(dt_s);
        let over = |f: &Flight| {
            let ending = &f.session.ending;
            if ending.is_running() {
                // The page waits for the end of the dark.
                ending.is_over()
            } else {
                f.session.mission_outcome() != MissionOutcome::Active
            }
        };
        if online {
            let over = (self.flight.as_ref()).is_some_and(|f| f.session.ending.is_over());
            if over
                && !std::mem::replace(&mut self.asked_again, true)
                && let Some(c) = self.lobby.client()
            {
                c.respawn();
            }
            self.asked_again &= over;
        } else if self.flight.as_ref().is_some_and(over) {
            self.debrief_s = 0.0;
            self.menu.show(Page::Debrief);
            self.log_flight();
        }
    }

    /// Saves the current flight's film to disk from the debrief screen.
    fn save_current_film(&mut self) {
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
    fn request_saved_film(&mut self, i: usize, renderer: &mut Renderer) -> Result<(), AppError> {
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

    /// Loads a saved film from disk and replays it with its original aircraft,
    /// loadout, livery, sky and weather.
    fn start_saved_film(&mut self, i: usize, renderer: &mut Renderer) -> Result<(), AppError> {
        let Some(entry) = self.films.get(i).cloned() else {
            return Ok(());
        };
        let (header, film) = match films::load(&entry.path, &self.data_dir) {
            Ok(loaded) => loaded,
            Err(e) => {
                self.film_message = Some(e.to_string());
                self.menu.show(Page::Main);
                self.menu.open(Page::Films);
                return Ok(());
            }
        };
        let launch = if let Some(mid) = &header.mission_id {
            match self.missions.iter().position(|m| m.desc.id == *mid) {
                Some(idx) => Launch::Mission(idx),
                None => {
                    self.film_message = Some(format!(
                        "This film's mission (`{mid}`) is no longer installed."
                    ));
                    self.menu.show(Page::Main);
                    self.menu.open(Page::Films);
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
                    self.film_message = Some(format!(
                        "This film's map (`{}`) is no longer installed.",
                        header.map_id
                    ));
                    self.menu.show(Page::Main);
                    self.menu.open(Page::Films);
                    return Ok(());
                }
            }
        };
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
        self.change_jet(renderer)?;
        let last_flight = prev_settings.last_flight.clone();
        let started = self.start(launch, renderer);
        self.settings.last_flight = last_flight;
        if let Err(e) = started {
            self.settings = prev_settings;
            return Err(e);
        }
        if let Some(f) = &mut self.flight {
            f.logged = true;
            f.session.show_film(film);
            f.session.camera.mode = CameraMode::Chase;
        }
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
    fn delete_saved_film(&mut self, i: usize) {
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
    fn start_film(&mut self, renderer: &mut Renderer) -> Result<(), AppError> {
        if let Some(i) = self.aside.as_ref().and_then(|a| a.saved_film) {
            return self.start_saved_film(i, renderer);
        }
        let (mut aside, film) = if let Some(a) = self.aside.take() {
            let film = self.flight.take().and_then(|mut f| f.session.take_film());
            (a, film)
        } else {
            let Some(mut flight) = self.flight.take() else {
                return Ok(());
            };
            let film = flight.session.take_film();
            let aside = Aside {
                flight: Some(flight),
                saved_film: None,
                restore_settings: None,
                page: self.menu.page().unwrap_or(Page::Pause),
                stopped: false,
                speed: FILM_NORMAL,
            };
            (aside, film)
        };
        let Some(film) = film else {
            self.flight = aside.flight;
            return Ok(());
        };
        let launch = match aside.flight.as_ref().map(|f| f.launch) {
            Some(Launch::Mission(i) | Launch::Campaign(i)) => Launch::Mission(i),
            Some(Launch::Free { map, .. }) => Launch::Free {
                map,
                start: film.start,
            },
            Some(Launch::Online) | None => Launch::Online,
        };
        // Watching is not flying: "Fly again" keeps its meaning.
        let last_flight = self.settings.last_flight.clone();
        let started = self.start(launch, renderer);
        self.settings.last_flight = last_flight;
        started?;
        if let Some(f) = &mut self.flight {
            f.logged = true;
            f.session.show_film(film);
            f.session.camera.mode = CameraMode::Chase;
        }
        aside.stopped = false;
        self.aside = Some(aside);
        Ok(())
    }

    /// Goes back from the film to the flight, if one is shown.
    fn end_film(&mut self) {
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
    fn watch(&mut self, actions: &ActionFrame, keys: &KeyboardState<'_>, dt_s: f64) {
        let pressed = |b| actions.just_pressed(b);
        let over = |f: &Flight| f.session.projector.as_ref().is_none_or(Projector::is_over);
        if pressed(ButtonAction::Pause) || self.flight.as_ref().is_none_or(over) {
            self.end_film();
            return;
        }
        if pressed(ButtonAction::ResetAirborne) || pressed(ButtonAction::ResetRunway) {
            self.pending = Some(Pending {
                next: Next::Film,
                shown: true,
            });
            return;
        }
        let (Some(a), Some(f), Some((_, terrain))) =
            (&mut self.aside, &mut self.flight, &self.terrain)
        else {
            return;
        };
        if pressed(ButtonAction::FireGun) {
            a.stopped = !a.stopped;
        }
        if pressed(ButtonAction::FireMissile) {
            a.speed = (a.speed + 1) % FILM_SPEEDS.len();
        }
        let fl = &mut f.session;
        let camera_before = fl.camera.mode;
        fl.camera.apply_input(actions, dt_s);
        if fl.camera.mode == CameraMode::FreeFly {
            if camera_before != CameraMode::FreeFly {
                fl.place_free_camera(&mut self.free_cam);
            }
            let p = self.free_cam.pos_m;
            self.free_cam
                .update(keys, dt_s, terrain.height_at(p.x, p.z));
        }
        let speed = if a.stopped {
            0.0
        } else {
            FILM_SPEEDS[a.speed].0
        };
        self.advance(dt_s * speed);
    }

    /// Moves the flight on by one frame.
    fn advance(&mut self, dt_s: f64) {
        let (Some(flight), Some((_, terrain))) = (&mut self.flight, &self.terrain) else {
            return;
        };
        let online = flight.launch == Launch::Online;
        let fl = &mut flight.session;
        let server = if online { self.lobby.client() } else { None };
        fl.step_sim(terrain, dt_s, server);
        if online {
            if fl.new_jet {
                flight.recorder.next_aircraft();
            }
            self.lobby.read_news();
            fl.server_hit = self.lobby.take_hits();
            fl.world.player_kills += self.lobby.take_kills();
        }
        flight.recorder.observe(&fl.world);
    }

    /// Says what there is to say about the flight, and gives the subtitle.
    fn talk(&mut self, audio: &mut AudioEngine, dt_s: f64) -> Option<String> {
        let (radio, watch) = self.radio.as_mut()?;
        let mut held = false;
        let mut training = false;
        match &self.flight {
            Some(f) if self.settings.radio_calls && self.aside.is_none() => {
                let s = &f.session;
                let online = f.launch == Launch::Online;
                let paused = self.menu.is_open() && !online;
                training = s
                    .mission
                    .as_ref()
                    .is_some_and(|m| m.desc.kind == MissionKind::Training);
                held = s.ending.is_dark() && !paused;
                // The scene of the eclipse belongs to the song.
                if !paused && s.eclipse_film.is_none() {
                    let hints = self.settings.flight_hints;
                    watch.look(
                        &s.world,
                        s.mission.as_ref(),
                        online,
                        s.new_jet,
                        hints,
                        radio,
                    );
                }
            }
            _ => {
                watch.restart();
                radio.restart();
            }
        }
        match radio.step(dt_s, held) {
            Some(Cue::Say(words)) => {
                let voice = radio.on_air().map(|a| a.voice);
                watch.loud = (self.flight.as_ref().zip(voice))
                    .map_or(1.0, |(f, voice)| f.session.radio_loudness(voice));
                // The jet grows quieter only behind a voice that is heard.
                let words = (watch.loud >= radio::HEARD).then_some(words);
                audio.speak(words, watch.loud);
            }
            Some(Cue::Stop) => audio.speak(None, 1.0),
            None => {}
        }
        if watch.loud < radio::HEARD {
            return None;
        }
        radio::subtitle(radio, training)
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
        self.look_for_song(io.music, dt_s);
        self.poll_installs(io.music, dt_s);
        let night = self.settings.night_cards;
        io.audio.set_levels(self.settings.audio_levels());
        if let Some(scene) = self.show_frame(io, width, height, dt_s) {
            return scene;
        }

        // After the show, which opens the menu when it ends.
        let menu_open = self.menu.is_open();
        if !menu_open {
            self.cue_song(io);
        }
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
            f.session.g_vision = self.settings.pilot.g_vision;
            f.session.show_ending(self.settings.pilot.last_seconds);
            let dark = f.session.ending.is_dark().then_some(self.debrief_s);
            let ends = f.session.ending.is_running();
            f.session.show_body = self.settings.pilot.show_body;
            f.session.gun_sight = self.settings.gun_sight.hud();
            f.session.hud_style = self.settings.hud_style.hud();
            f.session.require_missile_lock = self.settings.require_missile_lock;
            f.session.handling = self.settings.cockpit_systems;
            f.session.ramp.show_line = self.settings.taxi_line;
            f.session.ramp.tier = self.tier;
            let air = self.air_effects.unwrap_or(self.settings.air_effects);
            f.session.air.realistic = air == AirEffects::Realistic;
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
                || f.session.eclipse_film.is_some();
            let film = self.aside.is_some();
            let hush = f.session.film_hush();
            let song = io.music.state() == PlayState::Playing;
            let stopped = self.aside.as_ref().is_some_and(|a| a.stopped);
            // From the cockpit the HUD is part of the jet, so it has its own.
            let from_cockpit = scene.cockpit.is_some();
            let hud_knob = f.session.inputs.panel.knob(Switch::HudBrightness);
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
            let cinema = f.session.eclipse_film.filter(|_| !menu_open);
            ui.letterbox = cinema.map(|c| c.letterbox());
            if cinema.is_some() || (hush > 0.3 && !menu_open) {
                // The song and the picture have this moment to themselves.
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
                    Some(film_card(a, p))
                } else {
                    ui.controls = f.session.control_tags();
                    let start = f
                        .session
                        .due_task()
                        .map(|d| start_card(&d, io.config, self.touched));
                    start.or_else(|| {
                        let update = f.session.mission_update()?;
                        Some(objective_card(update, self.settings.flight_hints))
                    })
                };
                let p = f.session.world.player().state.render_pos_m();
                let home = leaving_area_return_heading_deg(p.x, p.z, t.extent_m());
                ui.banner = with_subtitle(with_leaving_area_banner(objective, home), subtitle);
                // The music page shows the player itself; in flight a
                // notice is enough.
                ui.toast = io.music.notice().map(str::to_owned);
            }
            let mut heard = f
                .session
                .audio_frame((menu_open && !online) || stopped || (cinema.is_some() && song));
            if !self.settings.sky_effects.lightning {
                heard.thunder = None;
            }
            heard.switch = f.session.cockpit.take_moved();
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

/// Speeds of a film, and their names.
const FILM_SPEEDS: [(f64, &str); 5] = [
    (1.0, "normal speed"),
    (2.0, "2x speed"),
    (4.0, "4x speed"),
    (0.25, "1/4 speed"),
    (0.5, "1/2 speed"),
];
const FILM_NORMAL: usize = 0;
/// Seconds a short note stays beside the view.
const NOTE_S: f64 = 2.0;
/// The gusts are the same in every flight, so that films and replays repeat.
const WIND_SEED: u64 = 0x57_1D;
/// Map used for the first free flight and by the command line.
const HOME_MAP: &str = "sierra";
/// Sky of the airshow.
const SHOW_SKY: &str = "dusk";
/// Seconds between looks into the music folder for the missing song.
const SONG_LOOK_S: f64 = 1.0;

/// Seconds a notice about a download or a dropped file stays.
const NOTICE_S: f64 = 6.0;

/// A folder as an address.
fn file_url(path: &std::path::Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    let path = path
        .replace('%', "%25")
        .replace(' ', "%20")
        .replace('#', "%23")
        .replace('?', "%3F");
    format!("file:///{}", path.trim_start_matches('/'))
}

/// Cockpit switches that act when pressed.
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

/// Where the film is, and the keys that work in it.
fn film_card(a: &Aside, p: &Projector) -> UiBanner {
    let clock = |s: f64| format!("{}:{:02}", s as u64 / 60, s as u64 % 60);
    let state = if a.stopped {
        "stopped"
    } else {
        FILM_SPEEDS[a.speed].1
    };
    UiBanner {
        header: format!(
            "Film, {} of {}, {state}",
            clock(p.time_s()),
            clock(p.film.duration_s())
        ),
        lines: vec![
            "Space stops, Enter changes the speed, R starts again.".to_owned(),
            "V or 1 to 4 change the view, Esc ends the film.".to_owned(),
        ],
        accent: false,
    }
}

/// What the player presses for `b`.
fn key_name(b: ButtonAction, config: &InputConfig, touched: bool) -> Option<String> {
    let bound = || BindTarget::Button(b).current(config);
    touched.then(|| touch::name_of(b)).flatten().or_else(bound)
}

/// The line of the checklist that is due, and how to do it.
fn start_card(due: &DueTask, config: &InputConfig, touched: bool) -> UiBanner {
    let key = |b| key_name(b, config, touched);
    let mut lines = vec![due.hint.clone()];
    if let Some(way) = due.look {
        let look = key(ButtonAction::FreeLook).unwrap_or_default();
        let look = look.replace(", ", " or ");
        lines.push(format!("Look {way} with {look}."));
    } else if due.in_reach {
        lines.push("Click the control with the ring.".to_owned());
    } else if due.task == Task::ParkingBrake
        && let Some(k) = key(ButtonAction::ParkingBrake)
    {
        lines.push(format!("{k} releases it."));
    }
    if due.task != Task::ParkingBrake
        && let Some(k) = key(ButtonAction::AutoStart)
    {
        lines.push(format!("{k}: automatic start."));
    }
    UiBanner {
        header: format!("{}/{}  {}", due.number.0, due.number.1, due.task.title()),
        lines,
        accent: due.task == Task::Flat,
    }
}

/// How to get out: while the key is held too shortly, or the jet sinks.
fn eject_card(s: &FlightSession, config: &InputConfig, touched: bool) -> Option<UiBanner> {
    let holds = s.ending.is_holding() && s.world.player().is_manned();
    if s.projector.is_some() || !(holds || s.is_sinking()) {
        return None;
    }
    let key = key_name(ButtonAction::Eject, config, touched);
    let key = key.unwrap_or_else(|| "the eject key".to_owned());
    Some(UiBanner {
        header: if holds { "Ejecting" } else { "Sinking" }.to_owned(),
        lines: vec![format!("Hold {key} to eject.")],
        accent: true,
    })
}

/// The card with what is being said on the radio below it.
fn with_subtitle(card: Option<UiBanner>, said: Option<String>) -> Option<UiBanner> {
    let Some(said) = said else { return card };
    Some(match card {
        Some(mut b) => {
            b.lines.push(said);
            b
        }
        None => UiBanner {
            header: said,
            lines: Vec::new(),
            accent: false,
        },
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    fn game() -> Game {
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let bundle = sortie_assets::load_external_bundle(
            &data.join("aircraft/f16c"),
            "f16c",
            sortie_assets::AircraftAssetTier::Potato,
        )
        .expect("jet");
        let opts = Options {
            frames: Some(1),
            ..Options::default()
        };
        Game::new(
            &opts,
            Settings::default(),
            std::env::temp_dir().join("sortie-no-such-folder"),
            &data,
            QualityTier::Potato,
            LoadedJet {
                size: crate::hangar::ModelSize::measure(&bundle),
                eye: Vec3::ZERO,
                fittings: Arc::default(),
            },
        )
        .expect("game")
    }

    #[test]
    fn a_jet_for_free_flight_starts_nothing_else() {
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut g = game();
        let opts = Options {
            mission: Some(g.missions[0].desc.id.clone()),
            ..Options::default()
        };
        assert_eq!(g.launch_for(&opts), Launch::Mission(0));
        g.spec = AircraftSpec::load(&data.join("aircraft/xf15/aircraft.ron")).expect("spec");
        assert!(matches!(g.launch_for(&opts), Launch::Free { .. }));
        for launch in [Launch::Mission(0), Launch::Campaign(0), Launch::Online] {
            assert!(g.is_barred(launch), "{launch:?}");
        }
        assert!(!g.is_barred(g.launch_for(&opts)));
        // The one mission that brings this jet itself.
        let own = g.missions.iter().position(|m| m.desc.aircraft.is_some());
        let own = Launch::Mission(own.expect("race with the moon"));
        assert!(!g.is_barred(own));
        assert_eq!(g.jet_of(own).map(String::as_str), Some("xf15"));
        assert!(!g.can_fight());
        for address in [None, Some("127.0.0.1")] {
            g.go_online(address);
            assert!(!g.lobby.active());
            assert_eq!(g.menu.page(), Some(Page::Online));
        }
    }

    #[test]
    fn it_waits_for_the_song_and_then_opens_with_it() {
        let dir = std::env::temp_dir().join(format!("sortie-song-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut music = MusicPlayer::new(&dir, 1);
        let mut g = game();
        assert!(g.require_song(&mut music, true));
        assert_eq!(g.menu.page(), Some(Page::NeedSong));
        g.look_for_song(&mut music, 5.0);
        assert_eq!(g.menu.page(), Some(Page::NeedSong), "still missing");

        std::fs::write(dir.join("music").join("My Macarena.mp3"), b"").expect("file");
        g.look_for_song(&mut music, 5.0);
        assert_eq!(g.menu.page(), Some(Page::Loading));
        assert!(matches!(
            g.pending,
            Some(Pending {
                next: Next::Show(0, Page::Main),
                ..
            })
        ));

        // Once skipped it is not asked for again, but still opens the game
        // when it is there.
        let _ = std::fs::remove_file(dir.join("music").join("My Macarena.mp3"));
        music.rescan();
        let mut g = game();
        assert!(g.require_song(&mut music, true));
        g.skip_song();
        assert_eq!(g.menu.page(), Some(Page::Main));
        g.look_for_song(&mut music, 5.0);
        assert_eq!(g.menu.page(), Some(Page::Main));
        assert!(!g.require_song(&mut music, true));
        std::fs::write(dir.join("music").join("My Macarena.mp3"), b"").expect("file");
        music.rescan();
        assert!(g.require_song(&mut music, true));
        assert_eq!(g.menu.page(), Some(Page::Loading));

        let mut g = game();
        assert!(!g.require_song(&mut music, false), "asked for another page");
        assert!(!g.menu.is_open() && g.pending.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_airshow_can_be_skipped_at_any_beat() {
        let mut game = game();
        assert!(!game.skip_show(), "nothing to skip");
        for beat in 0..64 {
            game.menu.close();
            game.airshow = Some(Airshow {
                show: Show::new(DVec3::ZERO, Some(f64::from(beat))),
                livery: 0,
                back_to: if beat % 2 == 0 {
                    Page::Hangar
                } else {
                    Page::Main
                },
                track: None,
                started: false,
                sun_dir: [0.0, 1.0, 0.0],
                haze: 1.0,
                clouds: CloudWeather::default(),
                night: NightSky::default(),
            });
            assert!(game.skip_show());
            assert!(game.airshow.is_none());
            let page = if beat % 2 == 0 {
                Page::Hangar
            } else {
                Page::Main
            };
            assert_eq!(game.menu.page(), Some(page), "beat {beat}");
        }
    }
}
