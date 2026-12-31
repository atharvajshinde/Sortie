//! A flight is made ready: the game itself, its jet, the pilots and their
//! clothes, and the map.

use sortie_assets::liveries::STANDARD;
use sortie_audio::radio::{Radio, RadioBook};
use sortie_core::sky_state::{DEFAULT_SKY, SkyState};
use sortie_net::fleet::{Fleet, ONLINE_JETS};
use sortie_render::{QualityTier, Renderer};
use sortie_script::desc::EnemySpawn;
use sortie_script::{CampaignDesc, TrainingDesc, discover_missions};
use sortie_sim::aircraft::AircraftSpec;
use sortie_sim::stores::StoresSpec;
use sortie_terrain::Terrain;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use super::{Flight, Game, HOME_MAP, Launch, NOTICE_S};
use crate::AppError;
use crate::airflow::Airflow;
use crate::cameras::{CameraMode, FreeCamera};
use crate::campaign::Progress;
use crate::cli::Options;
use crate::cockpit::Cockpit;
use crate::films::{self, FilmMeta};
use crate::hangar::Hangar;
use crate::installs::Installs;
use crate::jets::{LoadedJet, load_company, load_jet};
use crate::logbook::{Logbook, Recorder};
use crate::maps::{self};
use crate::menu::Menu;
use crate::online::Lobby;
use crate::packs::{self};
use crate::pilot::AutoLook;
use crate::radio;
use crate::session::FlightSession;
use crate::settings::{LastFlight, Settings};
use crate::start_place::StartPlace;
use crate::training::Record;
use crate::updater::Updater;
use crate::wardrobe::{Dress, Squad, Wardrobe};

impl Game {
    pub fn new(
        opts: &Options,
        mut settings: Settings,
        config_dir: PathBuf,
        data_dir: &std::path::Path,
        tier: QualityTier,
        loaded: LoadedJet,
    ) -> Result<Self, AppError> {
        if !crate::jets::JETS.contains(&settings.aircraft.as_str()) {
            tracing::warn!(
                "unknown aircraft `{}`; using the default",
                settings.aircraft
            );
            settings.aircraft = crate::jets::DEFAULT_JET.to_owned();
        }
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
        let training = TrainingDesc::load(data_dir, &missions)?.for_jets(&crate::jets::JETS);
        let campaign = CampaignDesc::load(data_dir, &missions)?;
        let progress = Progress::load(&config_dir);
        let record = Record::load(&config_dir);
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
            cinema: opts.cinema,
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
            training,
            record,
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
            key_pressed: false,
            touched: false,
            lent: None,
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
            free_cam: FreeCamera::default_start(),
            time_s: 0.0,
            auto_look: AutoLook::Fights,
        })
    }

    /// Loads the jet chosen in the Hangar, if it is another one. The Hangar
    /// offers the choice only between flights.
    pub(super) fn change_jet(&mut self, renderer: &mut Renderer) -> Result<(), AppError> {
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
    pub(super) fn dress(&mut self, renderer: &mut Renderer) {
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
            && asked.map_or(self.spec.flies_alone(), |i| {
                self.is_barred(Launch::Mission(i))
            })
        {
            tracing::warn!(
                "`{}` does not fly this; not starting mission `{id}`",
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
    pub(super) fn load_company(
        &self,
        launch: Launch,
        renderer: &mut Renderer,
    ) -> Result<(), AppError> {
        let mission = launch.mission().and_then(|i| self.missions.get(i));
        let enemies = mission.map_or(&[][..], |m| &m.desc.enemies);
        let mut wanted: Vec<&str> = match launch {
            Launch::Online => ONLINE_JETS.to_vec(),
            _ => (enemies.iter())
                .filter_map(|e| e.aircraft.as_deref())
                .collect(),
        };
        wanted.sort_unstable();
        wanted.dedup();
        wanted.retain(|id| *id != self.spec.id);
        load_company(&self.data_dir, &wanted, renderer)
    }

    /// Whether the chosen jet may not fly this.
    pub(super) fn is_barred(&self, launch: Launch) -> bool {
        if matches!(launch, Launch::Free { .. }) {
            return false;
        }
        let mission = launch.mission().and_then(|i| self.missions.get(i));
        let lessons = self.training.of(&self.spec.id);
        match mission {
            Some(m) if !matches!(launch, Launch::Campaign(_)) => {
                !m.desc.is_open_to(&self.spec, lessons)
            }
            _ => self.spec.flies_alone() && self.jet_of(launch).is_none(),
        }
    }

    /// The jet that a mission brings for its player.
    pub(super) fn jet_of(&self, launch: Launch) -> Option<&String> {
        self.missions.get(launch.mission()?)?.desc.aircraft.as_ref()
    }

    /// Whether a scripted fight can be shown with this jet.
    pub(super) fn can_fight(&self) -> bool {
        if self.spec.flies_alone() {
            tracing::warn!("`{}` does not fight", self.spec.id);
        }
        !self.spec.flies_alone()
    }

    /// Loads the map if needed and starts flying.
    pub fn start(&mut self, launch: Launch, renderer: &mut Renderer) -> Result<(), AppError> {
        // The menus do not offer it; nothing else may get past them.
        if self.is_barred(launch) {
            tracing::warn!("`{}` does not fly this", self.spec.id);
            self.lobby.leave();
            self.leave_flight();
            return Ok(());
        }
        self.begin_flight(launch, false, renderer)
    }

    /// The same without asking whether the jet may. With `keep_map` the loaded
    /// map stays as it is: the flight that waits for its film was flown on it.
    pub(super) fn begin_flight(
        &mut self,
        launch: Launch,
        keep_map: bool,
        renderer: &mut Renderer,
    ) -> Result<(), AppError> {
        self.log_flight();
        let map = self.map_of(launch).ok_or(AppError::MissingDataDir)?;
        let lent = self.jet_of(launch).cloned();
        if lent != self.lent {
            // The session belongs to the other jet.
            self.flight = None;
            self.lent = lent;
            self.load_wanted_jet(renderer)?;
        }
        if !keep_map || self.terrain.as_ref().map(|(i, _)| *i) != Some(map) {
            self.load_map(map, renderer)?;
        }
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
        session.handling = launch.handling_or(self.settings.cockpit_systems, &self.missions);
        session.own = launch.own();
        session.squad = squad;
        session.squad.numbers = renderer.livery_numbers();
        session.set_loadout(loadout);
        if self.tier == QualityTier::Potato {
            session.parked_detail_m = 20.0;
            session.parked_range_m = 1_500.0;
            session.air = Airflow::simple().over(session.air.climate);
        }
        let mission = launch.mission().and_then(|i| self.missions.get(i));
        let sky = match (&self.sky, launch) {
            (Some(name), _) => name,
            (None, Launch::Online) => self.lobby.map().map_or(DEFAULT_SKY, |m| &m.sky),
            (None, Launch::Free { .. }) => &self.settings.free_sky,
            (None, _) => mission.map_or(DEFAULT_SKY, |m| &m.desc.sky),
        };
        let weather = match launch {
            // Everybody has to be hidden by the same clouds.
            Launch::Online => self.lobby.map().map(|m| m.weather),
            _ if self.weather.is_some() => self.weather,
            Launch::Free { .. } => Some(self.settings.free_weather),
            _ => mission.and_then(|m| m.desc.weather),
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
            Launch::Mission(i) | Launch::Campaign(i) | Launch::Lesson { mission: i, .. } => {
                let entry = self.missions.get(i).ok_or(AppError::MissingDataDir)?;
                session.start_mission(i, entry, terrain)?;
                // "Fly again" on the first page must not fly past the campaign
                // or the training.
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
                    Recorder::new(&entry.desc.title, false, map_name, &self.spec.id),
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
                (Recorder::new("Online", true, map_name, &self.spec.id), None)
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
                (
                    Recorder::new("Free flight", true, map_name, &self.spec.id),
                    Some(meta),
                )
            }
        };
        self.film_message = None;
        self.flight = Some(Flight {
            session,
            launch,
            recorder,
            helped: false,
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

    pub(super) fn load_map(&mut self, map: usize, renderer: &mut Renderer) -> Result<(), AppError> {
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
    pub(super) fn first_map(&self, asked: Option<&str>) -> usize {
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
}
