use super::*;
use crate::installs::Installs;
use crate::logbook::Outcome;
use crate::marks::Flown;
use crate::updater::{UpdateState, Updater};
use std::path::Path;

/// Everything the pages need, over the shipped data.
struct Fixture {
    settings: Settings,
    config: InputConfig,
    music: MusicPlayer,
    audio: AudioEngine,
    hangar: Hangar,
    missions: Vec<MissionEntry>,
    maps: Vec<MapInfo>,
    logbook: Logbook,
    films: Vec<SavedFilm>,
    packs: Vec<Installed>,
    installs: Installs,
    updater: Updater,
    film_message: Option<String>,
    spec: AircraftSpec,
    stores: StoresSpec,
    liveries: Liveries,
    snap: InputSnapshot,
    campaign: Option<CampaignDesc>,
    progress: Progress,
    training: TrainingDesc,
    record: Record,
    flight: Option<FlightInfo>,
    online: OnlineView,
}

impl Fixture {
    fn new() -> Self {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let bundle = sortie_assets::load_external_bundle(
            &data.join("aircraft/f16c"),
            "f16c",
            sortie_assets::AircraftAssetTier::Potato,
        )
        .expect("jet");
        let empty = std::env::temp_dir().join("sortie-no-such-folder");
        let missions = sortie_script::discover_missions(&data).expect("missions");
        let training = TrainingDesc::load(&data, &missions)
            .expect("training")
            .for_jets(&crate::jets::JETS);
        Self {
            settings: Settings::default(),
            config: InputConfig::default_profile(),
            music: MusicPlayer::new(&empty, 1),
            audio: AudioEngine::silent(),
            hangar: Hangar::new(crate::hangar::ModelSize::measure(&bundle), 9.45),
            campaign: CampaignDesc::load(&data, &missions).expect("campaign"),
            progress: Progress::default(),
            training,
            record: Record::default(),
            missions,
            maps: crate::maps::discover(&data),
            logbook: Logbook::default(),
            films: Vec::new(),
            packs: Vec::new(),
            installs: Installs::default(),
            updater: Updater::default(),
            film_message: None,
            spec: AircraftSpec::load(&data.join("aircraft/f16c/aircraft.ron")).expect("spec"),
            stores: StoresSpec::load(&data.join("aircraft/f16c/stores.ron")).expect("stores"),
            liveries: Liveries::load(&data.join("aircraft/f16c")).expect("liveries"),
            snap: InputSnapshot::default(),
            flight: None,
            online: OnlineView::default(),
        }
    }

    fn data(&mut self) -> MenuData<'_> {
        MenuData {
            settings: &mut self.settings,
            config: &mut self.config,
            music: &mut self.music,
            audio: &mut self.audio,
            hangar: &mut self.hangar,
            missions: &self.missions,
            maps: &self.maps,
            packs: &self.packs,
            installs: &self.installs,
            updater: &self.updater,
            packs_dir: std::path::Path::new("packs"),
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
            liveries: &self.liveries,
            devices: &[],
            snap: &self.snap,
            tier: QualityTier::Medium,
            flight: self.flight.clone(),
            online: self.online.clone(),
            persist: false,
        }
    }
}

fn press(menu: &mut Menu, f: &mut Fixture, key: Keycode) -> Option<Command> {
    menu.key(key, &mut f.data())
}

/// Moves the cursor to the row with this label using only the Down key.
fn go_to(menu: &mut Menu, f: &mut Fixture, label: &str) {
    press(menu, f, Keycode::Home);
    for _ in 0..200 {
        let page = menu.build(&f.data()).expect("page");
        let here = match &page.items[page.focus] {
            UiItem::Link { label, .. }
            | UiItem::Action { label, .. }
            | UiItem::Choice { label, .. }
            | UiItem::Slider { label, .. }
            | UiItem::Cover { label, .. }
            | UiItem::Compare { label, .. }
            | UiItem::Binding { label, .. } => label.clone(),
            _ => String::new(),
        };
        if here == label {
            return;
        }
        press(menu, f, Keycode::Down);
    }
    panic!("no row called {label}");
}

/// Opens every link below the current page and comes back, with the keyboard
/// alone. Returns the pages seen.
fn walk(menu: &mut Menu, f: &mut Fixture, seen: &mut Vec<Page>) {
    let here = menu.page().expect("open");
    if seen.contains(&here) {
        return;
    }
    seen.push(here);
    let links: Vec<String> = menu
        .build(&f.data())
        .expect("page")
        .items
        .iter()
        .filter_map(|i| match i {
            UiItem::Link { label, .. } => Some(label.clone()),
            _ => None,
        })
        .collect();
    for label in links {
        go_to(menu, f, &label);
        assert_eq!(press(menu, f, Keycode::Return), None);
        assert_ne!(menu.page(), Some(here), "{label} opened nothing");
        walk(menu, f, seen);
        let left = press(menu, f, Keycode::Escape);
        assert_eq!((left, menu.page()), (None, Some(here)), "Esc from {label}");
    }
}

#[test]
fn every_page_is_reached_and_left_with_the_keyboard() {
    let mut f = Fixture::new();
    f.logbook.add(Entry {
        title: "Free flight".to_owned(),
        ..Entry::default()
    });
    f.films.push(SavedFilm {
        path: std::path::PathBuf::from("test.film"),
        file_name: "test.film".to_owned(),
        header: Some(crate::films::FilmHeader {
            title: "Free flight".to_owned(),
            map_id: "sierra".to_owned(),
            map_name: "Sierra Range".to_owned(),
            mission_id: None,
            start: StartPlace::Air,
            aircraft_id: "f16c".to_owned(),
            loadout_id: "light".to_owned(),
            livery_id: "standard".to_owned(),
            sky: "noon".to_owned(),
            weather: Weather::Clear,
            date_unix_s: 1_700_000_000,
            duration_s: 12.0,
            outcome: Outcome::Ended,
            kills: 0,
            aircraft_lost: false,
            program_version: env!("CARGO_PKG_VERSION").to_owned(),
            program_fingerprint: 0,
            data_fingerprint: 0,
            tick_count: 1440,
            wind_count: 1,
            move_count: 0,
        }),
        problem: None,
    });
    f.progress.done = 1;
    let mut menu = Menu::default();
    menu.select_map(&f.maps, "sierra");
    menu.open(Page::Main);
    let mut seen = Vec::new();
    walk(&mut menu, &mut f, &mut seen);
    for page in [
        Page::FreeFlight,
        Page::Briefing(0),
        Page::Training,
        Page::Lesson(0),
        Page::CampaignBriefing,
        Page::CampaignReset,
        Page::HangarParts,
        Page::LogEntry(0),
        Page::Films,
        Page::FilmEntry(0),
        Page::Music,
        Page::SkyEffects,
        Page::ControlsOther,
        Page::CalibrationAxis(0),
        Page::Credits,
        Page::Packs,
        Page::Quit,
    ] {
        assert!(seen.contains(&page), "{page:?} not reached");
    }
}

#[test]
fn no_page_is_more_than_three_levels_below_the_main_menu() {
    let mut f = Fixture::new();
    f.logbook.add(Entry::default());
    let mut menu = Menu::default();
    menu.open(Page::Main);
    fn depth(menu: &mut Menu, f: &mut Fixture) -> usize {
        let mut deepest = menu.stack.len() - 1;
        let page = pages::build(menu, menu.page().expect("open"), &f.data());
        for r in page.rows {
            if let Act::Open(p) = r.act {
                menu.open(p);
                deepest = deepest.max(depth(menu, f));
                menu.stack.pop();
            }
        }
        deepest
    }
    // Calibrating one axis is the only page a level further down.
    assert_eq!(depth(&mut menu, &mut f), 4);
    menu.show(Page::Fly);
    assert!(depth(&mut menu, &mut f) <= 2, "flying must stay close");
}

#[test]
fn the_cursor_is_remembered() {
    let mut f = Fixture::new();
    let mut menu = Menu::default();
    menu.open(Page::Main);
    go_to(&mut menu, &mut f, "Settings");
    press(&mut menu, &mut f, Keycode::Return);
    go_to(&mut menu, &mut f, "Controls");
    press(&mut menu, &mut f, Keycode::Escape);
    press(&mut menu, &mut f, Keycode::Return);
    let page = menu.build(&f.data()).expect("page");
    assert_eq!(page.items[page.focus], UiItem::link("Controls"));
    assert_eq!(page.path, ["Sortie"]);
}

#[test]
fn quitting_asks_first() {
    let mut f = Fixture::new();
    let mut menu = Menu::default();
    menu.open(Page::Main);
    assert_eq!(press(&mut menu, &mut f, Keycode::Escape), None);
    assert_eq!(menu.page(), Some(Page::Quit));
    // The cursor starts on staying.
    assert_eq!(press(&mut menu, &mut f, Keycode::Return), None);
    assert_eq!(menu.page(), Some(Page::Main));
    press(&mut menu, &mut f, Keycode::Escape);
    go_to(&mut menu, &mut f, "Quit to desktop");
    assert_eq!(
        press(&mut menu, &mut f, Keycode::Return),
        Some(Command::Quit)
    );
}

#[test]
fn pages_opened_in_flight_lead_back_to_it() {
    let mut f = Fixture::new();
    let mut menu = Menu::default();
    menu.show(Page::Controls);
    let page = menu.build(&f.data()).expect("page");
    assert_eq!(page.path, ["Back to flight"]);
    assert_eq!(
        press(&mut menu, &mut f, Keycode::Escape),
        Some(Command::Resume)
    );
    menu.show(Page::Pause);
    assert_eq!(
        press(&mut menu, &mut f, Keycode::Escape),
        Some(Command::Resume)
    );
}

#[test]
fn a_mission_starts_in_three_choices() {
    let mut f = Fixture::new();
    let mut menu = Menu::default();
    menu.open(Page::Main);
    menu.select_map(&f.maps, "sierra");
    let title = f.missions[0].desc.title.clone();
    for label in ["Fly", title.as_str()] {
        go_to(&mut menu, &mut f, label);
        press(&mut menu, &mut f, Keycode::Return);
    }
    go_to(&mut menu, &mut f, "Fly this mission");
    assert_eq!(
        press(&mut menu, &mut f, Keycode::Return),
        Some(Command::StartMission(0))
    );
}

#[test]
fn the_campaign_leads_from_flight_to_flight() {
    let mut f = Fixture::new();
    let mut menu = Menu::default();
    menu.open(Page::Main);
    go_to(&mut menu, &mut f, "Campaign");
    press(&mut menu, &mut f, Keycode::Return);
    go_to(&mut menu, &mut f, "Fly: Owens Valley intercept");
    assert_eq!(
        press(&mut menu, &mut f, Keycode::Return),
        Some(Command::FlyCampaign)
    );
    f.progress.done = 1;
    go_to(&mut menu, &mut f, "Fly: Pair over the valley");

    f.progress.jets_lost = f.campaign.as_ref().expect("campaign").jets;
    go_to(&mut menu, &mut f, "Start again");
    assert_eq!(
        press(&mut menu, &mut f, Keycode::Return),
        Some(Command::NewCampaign)
    );

    f.flight = Some(FlightInfo {
        title: "Pair over the valley".to_owned(),
        objective: String::new(),
        hint: String::new(),
        record: Entry::default(),
        campaign: true,
        lesson: None,
        flown: Flown::default(),
        film: true,
        film_saved: false,
    });
    menu.show(Page::Debrief);
    go_to(&mut menu, &mut f, "Save film");
    assert_eq!(
        press(&mut menu, &mut f, Keycode::Return),
        Some(Command::SaveFilm)
    );
    f.flight.as_mut().expect("flight").film_saved = true;
    let labels: Vec<String> = menu
        .build(&f.data())
        .expect("debrief")
        .items
        .into_iter()
        .filter_map(|i| match i {
            UiItem::Action { label, .. } => Some(label),
            _ => None,
        })
        .collect();
    assert!(!labels.iter().any(|l| l == "Save film"));
    go_to(&mut menu, &mut f, "Go on with the campaign");
    assert_eq!(
        press(&mut menu, &mut f, Keycode::Return),
        Some(Command::ToCampaign)
    );
}

#[test]
fn the_training_leads_from_lesson_to_lesson() {
    let mut f = Fixture::new();
    let mut menu = Menu::default();
    menu.open(Page::Main);
    let p = f.training.of("f16c").expect("training").clone();
    let lessons: Vec<_> = p.lessons().cloned().collect();
    let won = Entry {
        outcome: Outcome::Completed,
        ..Entry::default()
    };
    go_to(&mut menu, &mut f, "Training");
    press(&mut menu, &mut f, Keycode::Return);
    for label in ["Next: First flight", "Fly this lesson"] {
        go_to(&mut menu, &mut f, label);
        let command = press(&mut menu, &mut f, Keycode::Return);
        let fly = (label == "Fly this lesson").then_some(Command::FlyLesson(0));
        assert_eq!(command, fly);
    }

    // Won: the debrief leads on, and says what the pilot is called now.
    f.flight = Some(FlightInfo {
        title: "First flight".to_owned(),
        objective: String::new(),
        hint: String::new(),
        record: won.clone(),
        campaign: false,
        lesson: Some(0),
        flown: Flown::default(),
        film: false,
        film_saved: false,
    });
    f.record.add(
        &p,
        &lessons[0].mission,
        lessons[0].handling,
        &won,
        &Flown::default(),
    );
    menu.show(Page::Debrief);
    let shown = |menu: &Menu, f: &mut Fixture| format!("{:?}", menu.build(&f.data()));
    assert!(shown(&menu, &mut f).contains("New to this jet"));
    // The marks, and what cost the most.
    f.flight.as_mut().expect("flight").flown = Flown {
        time_s: 60.0,
        touchdown_mps: Some(3.5),
        fuel: 0.6,
        ..Flown::default()
    };
    let page = shown(&menu, &mut f);
    assert!(page.contains("84 of 100"), "{page}");
    assert!(page.contains("touched down at 3.5 m/s"), "{page}");
    go_to(&mut menu, &mut f, "Next lesson: Training sortie");
    assert_eq!(
        press(&mut menu, &mut f, Keycode::Return),
        Some(Command::ToTraining(Some(1)))
    );
    f.record.add(
        &p,
        &lessons[1].mission,
        lessons[1].handling,
        &won,
        &Flown::default(),
    );
    assert!(shown(&menu, &mut f).contains("Student pilot"));

    // Lost: again, or back to the list.
    f.flight.as_mut().expect("flight").record.outcome = Outcome::Failed;
    let page = shown(&menu, &mut f);
    assert!(!page.contains("Next lesson"), "{page}");
    go_to(&mut menu, &mut f, "Fly again");
    assert_eq!(
        press(&mut menu, &mut f, Keycode::Return),
        Some(Command::Restart)
    );
    go_to(&mut menu, &mut f, "Back to training");
    assert_eq!(
        press(&mut menu, &mut f, Keycode::Return),
        Some(Command::ToTraining(None))
    );

    // Everything passed: the offer to go on without help, until it is taken.
    f.flight = None;
    for l in &lessons {
        f.record
            .add(&p, &l.mission, l.handling, &won, &Flown::default());
    }
    menu.open_path("training");
    assert!(shown(&menu, &mut f).contains("Qualified"));
    assert_eq!(f.settings.cockpit_systems, Handling::Assisted);
    go_to(&mut menu, &mut f, "Fly without the helper from now on");
    assert_eq!(press(&mut menu, &mut f, Keycode::Return), None);
    assert_eq!(f.settings.cockpit_systems, Handling::Full);
    assert!(!shown(&menu, &mut f).contains("Fly without the helper"));
}

#[test]
fn the_logbook_and_the_hangar_show_a_career_in_each_jet() {
    let mut f = Fixture::new();
    let mut menu = Menu::default();
    menu.open_path("logbook");
    let shown = |menu: &Menu, f: &mut Fixture| format!("{:?}", menu.build(&f.data()));
    let page = shown(&menu, &mut f);
    for words in ["Cadet", "Next: Wingman", "XF-15", "New to this jet"] {
        assert!(page.contains(words), "{words}: {page}");
    }
    f.logbook.add(Entry {
        jet: "f22a".to_owned(),
        landings: 7,
        time_s: 3_700.0,
        ..Entry::default()
    });
    go_to(&mut menu, &mut f, "F-22A");
    press(&mut menu, &mut f, Keycode::Return);
    let page = shown(&menu, &mut f);
    for words in ["F-22A", "1 h 01 min", "\"7\""] {
        assert!(page.contains(words), "{words}: {page}");
    }
    menu.open_path("hangar");
    go_to(&mut menu, &mut f, "Career");
    press(&mut menu, &mut f, Keycode::Return);
    assert_eq!(menu.page(), Some(Page::Career(0)), "of the chosen jet");
}

#[test]
fn saved_films_can_be_watched_or_deleted_and_damaged_ones_are_refused() {
    let mut f = Fixture::new();
    f.films = vec![
        SavedFilm {
            path: std::path::PathBuf::from("good.film"),
            file_name: "good.film".to_owned(),
            header: Some(crate::films::FilmHeader {
                title: "Intercept".to_owned(),
                map_id: "sierra".to_owned(),
                map_name: "Sierra Range".to_owned(),
                mission_id: Some("02_intercept".to_owned()),
                start: StartPlace::Air,
                aircraft_id: "f16c".to_owned(),
                loadout_id: "light".to_owned(),
                livery_id: "standard".to_owned(),
                sky: "noon".to_owned(),
                weather: Weather::Clear,
                date_unix_s: 1_700_000_000,
                duration_s: 45.0,
                outcome: Outcome::Completed,
                kills: 1,
                aircraft_lost: false,
                program_version: env!("CARGO_PKG_VERSION").to_owned(),
                program_fingerprint: 0,
                data_fingerprint: 0,
                tick_count: 5400,
                wind_count: 1,
                move_count: 0,
            }),
            problem: None,
        },
        SavedFilm {
            path: std::path::PathBuf::from("bad.film"),
            file_name: "bad.film".to_owned(),
            header: None,
            problem: Some(
                "This film file is damaged or cut off (checksum does not match).".to_owned(),
            ),
        },
    ];
    let mut menu = Menu::default();
    menu.open_path("films");
    go_to(&mut menu, &mut f, "Intercept");
    assert_eq!(press(&mut menu, &mut f, Keycode::Return), None);
    assert_eq!(menu.page(), Some(Page::FilmEntry(0)));
    go_to(&mut menu, &mut f, "Watch film");
    assert_eq!(
        press(&mut menu, &mut f, Keycode::Return),
        Some(Command::WatchSavedFilm(0))
    );
    go_to(&mut menu, &mut f, "Delete film");
    assert_eq!(
        press(&mut menu, &mut f, Keycode::Return),
        Some(Command::DeleteFilm(0))
    );
    press(&mut menu, &mut f, Keycode::Escape);
    go_to(&mut menu, &mut f, "bad.film");
    press(&mut menu, &mut f, Keycode::Return);
    assert_eq!(menu.page(), Some(Page::FilmEntry(1)));
    let items = menu.build(&f.data()).expect("bad entry").items;
    assert!(
        !items
            .iter()
            .any(|i| matches!(i, UiItem::Action { label, .. } if label == "Watch film")),
        "damaged film must not offer Watch"
    );
    go_to(&mut menu, &mut f, "Delete film");
    assert_eq!(
        press(&mut menu, &mut f, Keycode::Return),
        Some(Command::DeleteFilm(1))
    );
}

#[test]
fn a_map_without_an_airfield_starts_in_the_air_only() {
    let mut f = Fixture::new();
    let mut menu = Menu::default();
    menu.open(Page::FreeFlight);
    let labels = |menu: &Menu, f: &mut Fixture| {
        menu.build(&f.data())
            .expect("page")
            .items
            .iter()
            .filter(|i| matches!(i, UiItem::Action { .. }))
            .count()
    };
    menu.select_map(&f.maps, "sierra");
    assert_eq!(labels(&menu, &mut f), 3);
    for map in &mut f.maps {
        map.airfield = None;
    }
    assert_eq!(labels(&menu, &mut f), 1);
}

#[test]
fn settings_change_both_ways_and_restore() {
    let mut f = Fixture::new();
    let mut menu = Menu::default();
    menu.open(Page::Sound);
    go_to(&mut menu, &mut f, "Weapons");
    for _ in 0..3 {
        press(&mut menu, &mut f, Keycode::Left);
    }
    assert_eq!(f.settings.weapons_percent, 85);
    press(&mut menu, &mut f, Keycode::Right);
    assert_eq!(f.settings.weapons_percent, 90);
    let page = menu.build(&f.data()).expect("page");
    menu.slide(page.focus, 0.404, &mut f.data());
    assert_eq!(f.settings.weapons_percent, 40);
    go_to(&mut menu, &mut f, "Restore defaults");
    // Arrow keys must not trip a one-shot row.
    press(&mut menu, &mut f, Keycode::Right);
    assert_eq!(f.settings.weapons_percent, 40);
    press(&mut menu, &mut f, Keycode::Return);
    assert_eq!(f.settings.weapons_percent, 100);

    menu.show(Page::Graphics);
    go_to(&mut menu, &mut f, "3D resolution");
    let mut steps = Vec::new();
    for _ in 0..8 {
        press(&mut menu, &mut f, Keycode::Return);
        steps.push(f.settings.resolution_percent);
    }
    assert_eq!(
        steps,
        [
            Some(40),
            Some(50),
            Some(60),
            Some(70),
            Some(80),
            Some(90),
            Some(100),
            None
        ]
    );

    go_to(&mut menu, &mut f, "Motion blur");
    press(&mut menu, &mut f, Keycode::Right);
    assert_eq!(f.settings.motion_blur, crate::settings::MotionBlur::Full);
    go_to(&mut menu, &mut f, "Cinema mode");
    assert!(!f.settings.cinema, "off until asked for");
    press(&mut menu, &mut f, Keycode::Return);
    assert!(f.settings.cinema);
    use crate::settings::AirEffects;
    assert_eq!(f.settings.air_effects, AirEffects::Vivid);
    go_to(&mut menu, &mut f, "Air effects");
    for expected in [AirEffects::Realistic, AirEffects::Vivid] {
        press(&mut menu, &mut f, Keycode::Right);
        assert_eq!(f.settings.air_effects, expected);
    }
    go_to(&mut menu, &mut f, "Canopy glass");
    press(&mut menu, &mut f, Keycode::Right);
    assert_eq!(
        f.settings.canopy_glass,
        crate::settings::CanopyGlass::Strong
    );
    use crate::settings::HudPane;
    go_to(&mut menu, &mut f, "HUD glass");
    for expected in [HudPane::Clear, HudPane::Off, HudPane::Real] {
        press(&mut menu, &mut f, Keycode::Right);
        assert_eq!(f.settings.hud_glass, expected);
    }
    menu.show(Page::SkyEffects);
    go_to(&mut menu, &mut f, "Lightning and thunder");
    press(&mut menu, &mut f, Keycode::Return);
    let off = f.settings.sky_effects;
    assert!(!off.lightning && off.rain && off.contrails);
    go_to(&mut menu, &mut f, "Restore defaults");
    press(&mut menu, &mut f, Keycode::Return);
    assert!(f.settings.sky_effects.lightning);
    menu.show(Page::Graphics);
    go_to(&mut menu, &mut f, "Frame rate limit");
    press(&mut menu, &mut f, Keycode::Left);
    assert_eq!(f.settings.fps_limit, Some(240));
    press(&mut menu, &mut f, Keycode::Right);
    assert_eq!(f.settings.fps_limit, None);
    f.settings.fps_limit = Some(70);
    press(&mut menu, &mut f, Keycode::Right);
    assert_eq!(f.settings.fps_limit, Some(90));

    menu.show(Page::Interface);
    use crate::settings::{GunSight, HudStyle};
    assert_eq!(f.settings.gun_sight, GunSight::Lead);
    assert_eq!(f.settings.hud_style, HudStyle::Simple);
    assert!(f.settings.require_missile_lock);
    go_to(&mut menu, &mut f, "Gun sight");
    press(&mut menu, &mut f, Keycode::Right);
    assert_eq!(f.settings.gun_sight, GunSight::Lcos);
    go_to(&mut menu, &mut f, "HUD style");
    press(&mut menu, &mut f, Keycode::Right);
    assert_eq!(f.settings.hud_style, HudStyle::Tactical);
    press(&mut menu, &mut f, Keycode::Right);
    assert_eq!(f.settings.hud_style, HudStyle::Minimal);
    go_to(&mut menu, &mut f, "Require missile lock");
    press(&mut menu, &mut f, Keycode::Return);
    assert!(!f.settings.require_missile_lock);
    go_to(&mut menu, &mut f, "Restore defaults");
    press(&mut menu, &mut f, Keycode::Return);
    assert_eq!(f.settings.gun_sight, GunSight::Lead);
    assert_eq!(f.settings.hud_style, HudStyle::Simple);
    assert!(f.settings.require_missile_lock);
}

#[test]
fn a_key_is_bound_cleared_and_escape_cancels() {
    let mut f = Fixture::new();
    let gear = BindTarget::Button(sortie_input::ButtonAction::ToggleGear);
    let mut menu = Menu::default();
    menu.open(Page::ControlsFlight);
    let label = sortie_input::ButtonAction::ToggleGear.label();
    go_to(&mut menu, &mut f, label);
    f.snap.keys_down.insert("Return".to_owned());
    press(&mut menu, &mut f, Keycode::Return);
    assert!(menu.is_capturing());
    // The Enter that opened it is still held and must not be taken.
    menu.poll_capture(&mut f.data());
    assert!(menu.is_capturing());
    f.snap.keys_down.clear();
    menu.poll_capture(&mut f.data());
    f.snap.keys_down.insert("L".to_owned());
    menu.poll_capture(&mut f.data());
    assert!(!menu.is_capturing());
    // The new key comes first; the others keep working.
    let bound = gear.current(&f.config).expect("bound");
    assert!(bound.starts_with("L, "), "{bound}");

    press(&mut menu, &mut f, Keycode::Delete);
    assert_eq!(gear.current(&f.config), None);
    press(&mut menu, &mut f, Keycode::Return);
    press(&mut menu, &mut f, Keycode::Escape);
    assert!(!menu.is_capturing());
    assert_eq!(menu.page(), Some(Page::ControlsFlight));
}

#[test]
fn an_axis_takes_a_stick_and_not_a_key() {
    let mut f = Fixture::new();
    let mut menu = Menu::default();
    menu.open(Page::ControlsFlight);
    go_to(&mut menu, &mut f, "Roll axis");
    press(&mut menu, &mut f, Keycode::Return);
    f.snap.keys_down.insert("L".to_owned());
    menu.poll_capture(&mut f.data());
    assert!(menu.is_capturing(), "a key is not an axis");
    // A slow push of the stick with the key still held.
    for v in [0.1, 0.3, 0.6] {
        f.snap
            .gamepad_axes
            .insert(sortie_input::GamepadAxisKind::RightY, v);
        menu.poll_capture(&mut f.data());
    }
    assert!(!menu.is_capturing());
}

#[test]
fn long_lists_of_maps_and_missions_stay_reachable() {
    let mut f = Fixture::new();
    let (mission, map) = (f.missions[0].clone(), f.maps[0].clone());
    f.maps = (0..12)
        .map(|i| MapInfo {
            id: format!("map{i}"),
            name: format!("Map {i}"),
            ..map.clone()
        })
        .collect();
    f.missions = (0..40)
        .map(|i| {
            let mut m = mission.clone();
            m.desc.theatre = "map3".to_owned();
            m.desc.title = format!("Mission {i}");
            m
        })
        .collect();
    let mut menu = Menu::default();
    menu.open(Page::Fly);
    for _ in 0..3 {
        press(&mut menu, &mut f, Keycode::Right);
    }
    go_to(&mut menu, &mut f, "Mission 39");
    let page = menu.build(&f.data()).expect("page");
    let font = sortie_render::font::FontAtlas::load().expect("font");
    let layout = sortie_render::ui::layout_page(&font, 1280, 720, &page);
    assert!(layout.rows.iter().any(|(i, _)| *i == page.focus));
    assert!(layout.pager.is_some());
}

#[test]
fn screenshot_paths_open_their_page() {
    let mut f = Fixture::new();
    f.logbook.add(Entry::default());
    for path in [
        "main",
        "fly",
        "fly/free",
        "fly/briefing",
        "hangar/overview",
        "logbook/entry",
        "settings/controls/weapons",
        "settings/controls/calibration/pitch",
        "settings/packs",
        "settings/packs/nordland",
        "settings/packs/sierra",
        "settings/packs/by-hand",
        "settings/updates",
        "settings/credits",
    ] {
        let mut menu = Menu::default();
        assert!(menu.open_path(path), "{path}");
        let page = menu.build(&f.data()).expect("page");
        assert!(!page.items.is_empty(), "{path}");
    }
    assert!(!Menu::default().open_path("shop"));
}

#[test]
fn every_loadout_can_be_chosen_in_the_hangar() {
    let mut f = Fixture::new();
    let mut menu = Menu::default();
    menu.open_path("hangar/loadout");
    go_to(&mut menu, &mut f, "Stores");
    let first = f.settings.loadout.clone();
    let mut seen = vec![first.clone()];
    loop {
        press(&mut menu, &mut f, Keycode::Right);
        if f.settings.loadout == first {
            break;
        }
        assert!(!seen.contains(&f.settings.loadout));
        seen.push(f.settings.loadout.clone());
    }
    assert_eq!(seen.len(), f.stores.loadouts.len());
    press(&mut menu, &mut f, Keycode::Left);
    assert_eq!(Some(&f.settings.loadout), seen.last());
}

#[test]
fn every_livery_can_be_chosen_and_is_kept_for_its_jet() {
    let mut f = Fixture::new();
    let mut menu = Menu::default();
    menu.open_path("hangar");
    go_to(&mut menu, &mut f, "Livery");
    let mut seen = vec![f.settings.livery("f16c").to_owned()];
    assert_eq!(seen, ["standard"]);
    loop {
        press(&mut menu, &mut f, Keycode::Right);
        let now = f.settings.livery("f16c").to_owned();
        if now == "standard" {
            break;
        }
        assert!(!seen.contains(&now));
        seen.push(now);
    }
    assert_eq!(
        seen,
        ["standard", "aggressor", "display", "leader", "black"]
    );
    press(&mut menu, &mut f, Keycode::Left);
    assert_eq!(f.settings.livery("f16c"), "black");
    assert_eq!(f.settings.livery("f15c"), "standard");
}

#[test]
fn a_name_and_an_address_can_be_typed() {
    let mut f = Fixture::new();
    f.settings.online.name.clear();
    let mut menu = Menu::default();
    menu.open_path("online");
    menu.text("lost", &mut f.data());
    assert!(f.settings.online.name.is_empty(), "nothing is being typed");
    go_to(&mut menu, &mut f, "Your name");
    press(&mut menu, &mut f, Keycode::Return);
    menu.text("Ann of the long name\n", &mut f.data());
    assert_eq!(f.settings.online.name, "Ann of the");
    // Letters and the space bar are text now, not commands.
    assert_eq!(press(&mut menu, &mut f, Keycode::Space), None);
    press(&mut menu, &mut f, Keycode::Backspace);
    assert_eq!(f.settings.online.name, "Ann of th");
    press(&mut menu, &mut f, Keycode::Escape);
    assert_eq!(menu.page(), Some(Page::Online), "Esc ends only the typing");
    go_to(&mut menu, &mut f, "Address");
    press(&mut menu, &mut f, Keycode::Return);
    menu.text("10.0.0.7", &mut f.data());
    press(&mut menu, &mut f, Keycode::Down);
    assert!(!menu.is_typing());
    assert_eq!(f.settings.online.address, "10.0.0.7");
    assert_eq!(
        press(&mut menu, &mut f, Keycode::Return),
        Some(Command::JoinAddress)
    );
}

#[test]
fn a_game_is_hosted_with_the_chosen_rules() {
    use sortie_net::protocol::{Mode, Start};
    let mut f = Fixture::new();
    let mut menu = Menu::default();
    menu.open_path("online/host");
    go_to(&mut menu, &mut f, "Rules");
    press(&mut menu, &mut f, Keycode::Right);
    assert_eq!(f.settings.online.mode, Mode::Teams);
    go_to(&mut menu, &mut f, "Players begin");
    press(&mut menu, &mut f, Keycode::Right);
    assert_eq!(f.settings.online.start, Start::Runway);
    go_to(&mut menu, &mut f, "AI pilots");
    for _ in 0..5 {
        press(&mut menu, &mut f, Keycode::Left);
    }
    assert_eq!(f.settings.online.bots, OnlineSettings::MAX_BOTS);
    go_to(&mut menu, &mut f, "Map");
    let first = f.settings.online.map.clone();
    press(&mut menu, &mut f, Keycode::Right);
    assert_ne!(f.settings.online.map, first);
    go_to(&mut menu, &mut f, "Start");
    let start = press(&mut menu, &mut f, Keycode::Return);
    assert_eq!(start, Some(Command::HostGame));
}

#[test]
fn chat_is_sent_with_enter_and_dropped_with_escape() {
    let mut f = Fixture::new();
    f.online.active = true;
    let mut menu = Menu::default();
    menu.show(Page::Chat);
    menu.text("hello there", &mut f.data());
    assert_eq!(
        press(&mut menu, &mut f, Keycode::Return),
        Some(Command::Say("hello there".to_owned()))
    );
    menu.show(Page::Chat);
    menu.text("oops", &mut f.data());
    let left = press(&mut menu, &mut f, Keycode::Escape);
    assert_eq!(left, Some(Command::Resume));
    menu.show(Page::Chat);
    let page = menu.build(&f.data()).expect("page");
    assert!(matches!(&page.items[0], UiItem::Binding { value, .. } if value == "_"));
}

#[test]
fn a_jet_for_free_flight_is_offered_nothing_else() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let mut f = Fixture::new();
    let fight = |m: &MissionEntry| m.desc.id == "02_intercept";
    let fight = f.missions.iter().position(fight).expect("a fight");
    let last = |f: &mut Fixture, i: usize| {
        let id = f.missions[i].desc.id.clone();
        f.settings.last_flight = Some(crate::settings::LastFlight::Mission(id));
    };
    last(&mut f, fight);
    let commands = |f: &mut Fixture, page: Page| -> Vec<Command> {
        let mut menu = Menu::default();
        menu.show(Page::Main);
        menu.open(page);
        let content = pages::build(&menu, page, &f.data());
        content
            .rows
            .iter()
            .filter_map(|r| match &r.act {
                Act::Do(c) => Some(c.clone()),
                _ => None,
            })
            .collect()
    };
    let fights = [
        Page::Main,
        Page::Briefing(fight),
        Page::Campaign,
        Page::CampaignBriefing,
        Page::Online,
    ];
    for page in fights {
        assert!(!commands(&mut f, page).is_empty(), "{page:?}");
    }
    let dir = data.join("aircraft/xf15");
    f.spec = AircraftSpec::load(&dir.join("aircraft.ron")).expect("spec");
    f.stores = StoresSpec::load(&dir.join("stores.ron")).expect("stores");
    for page in fights {
        assert_eq!(commands(&mut f, page), Vec::<Command>::new(), "{page:?}");
    }
    // Its own lessons are the exception.
    assert_eq!(f.missions[0].desc.id, "00_handling");
    last(&mut f, 0);
    assert_eq!(commands(&mut f, Page::Main), [Command::FlyAgain]);
    let brief = commands(&mut f, Page::Briefing(0));
    assert_eq!(brief, [Command::StartMission(0)]);
    let lessons = f.training.of("xf15").expect("training").lessons().count();
    for i in 0..lessons {
        let found = commands(&mut f, Page::Lesson(i));
        assert!(found.contains(&Command::FlyLesson(i)), "{i}: {found:?}");
    }
    let free = commands(&mut f, Page::FreeFlight);
    assert!(free.iter().any(|c| matches!(c, Command::StartFree { .. })));
    // Its empty loadout does not replace the choice for the other jets.
    let before = f.settings.loadout.clone();
    Menu::default().step(&Act::Loadout, 1, true, &mut f.data());
    assert_eq!(f.settings.loadout, before);
}

#[test]
fn the_line_about_packs_goes_for_good_with_delete() {
    let mut f = Fixture::new();
    let mut menu = Menu::default();
    menu.select_map(&f.maps, "sierra");
    menu.open(Page::Main);
    go_to(&mut menu, &mut f, "Finer ground for Sierra Range");
    press(&mut menu, &mut f, Keycode::Delete);
    assert!(!f.settings.pack_hint);
    let page = menu.build(&f.data()).expect("page");
    assert!(
        !page
            .items
            .iter()
            .any(|i| matches!(i, UiItem::Link { label, .. } if label.starts_with("Finer ground")))
    );
}

#[test]
fn a_missing_pack_can_be_downloaded_from_its_page() {
    let mut f = Fixture::new();
    let mut menu = Menu::default();
    menu.open_path("settings/packs");
    go_to(&mut menu, &mut f, "HD Terrain: Sierra");
    press(&mut menu, &mut f, Keycode::Return);
    go_to(&mut menu, &mut f, "Download, 883 MB");
    assert_eq!(
        press(&mut menu, &mut f, Keycode::Return),
        Some(Command::Download("sierra"))
    );
}

#[test]
fn the_pictures_of_a_pack_are_compared_and_changed() {
    let mut f = Fixture::new();
    let mut menu = Menu::default();
    menu.open_path("settings/packs/nordland");
    let shown = |menu: &Menu, f: &mut Fixture| {
        let page = menu.build(&f.data()).expect("page");
        page.items.iter().find_map(|i| match i {
            UiItem::Compare { pair, permille, .. } => Some((pair[1].clone(), *permille)),
            _ => None,
        })
    };
    let (first, half) = shown(&menu, &mut f).expect("pictures");
    assert_eq!(half, 500);
    go_to(&mut menu, &mut f, "Move the edge");
    for _ in 0..30 {
        press(&mut menu, &mut f, Keycode::Left);
    }
    assert_eq!(shown(&menu, &mut f), Some((first.clone(), 0)));
    press(&mut menu, &mut f, Keycode::Return);
    assert_eq!(shown(&menu, &mut f), Some((first.clone(), 1000)));
    menu.slide(0, 0.3, &mut f.data());
    assert_eq!(shown(&menu, &mut f), Some((first.clone(), 300)));
    // Every step shows another place, and the last leads back to the first.
    go_to(&mut menu, &mut f, "Place");
    let places = crate::packs::OFFERS[0].views.len();
    for step in 1..=places {
        press(&mut menu, &mut f, Keycode::Right);
        let (now, _) = shown(&menu, &mut f).expect("pictures");
        assert_eq!(now == first, step == places);
    }
}

#[test]
fn update_line_appears_in_main_menu_and_online_mismatch() {
    use sortie_update::InstallKind;

    let mut f = Fixture::new();
    f.updater.set_test_state(
        InstallKind::SelfUpdating(std::path::PathBuf::from("/tmp/sortie")),
        UpdateState::Available {
            version: "0.5.0".to_owned(),
            download_bytes: 12_000_000,
            changed_files: 3,
            full_bytes: 360_000_000,
        },
    );
    let mut menu = Menu::default();
    menu.open(Page::Main);
    go_to(&mut menu, &mut f, "Update to Sortie 0.5.0");
    assert_eq!(press(&mut menu, &mut f, Keycode::Return), None);
    assert_eq!(menu.page(), Some(Page::Updates));
    go_to(&mut menu, &mut f, "Download update, 12 MB");
    assert_eq!(
        press(&mut menu, &mut f, Keycode::Return),
        Some(Command::DownloadUpdate)
    );

    // Online version mismatch also offers the update.
    f.online.message = "The server runs a different version of Sortie.".to_owned();
    let mut online_menu = Menu::default();
    online_menu.open_path("online");
    go_to(&mut online_menu, &mut f, "Update to Sortie 0.5.0");
}

#[test]
fn external_package_update_opens_release_page() {
    use sortie_update::InstallKind;

    let mut f = Fixture::new();
    f.updater.set_test_state(
        InstallKind::External("Flatpak"),
        UpdateState::Available {
            version: "0.5.0".to_owned(),
            download_bytes: 360_000_000,
            changed_files: 100,
            full_bytes: 360_000_000,
        },
    );
    let mut menu = Menu::default();
    menu.open_path("settings/updates");
    go_to(&mut menu, &mut f, "Open the release page");
    assert_eq!(
        press(&mut menu, &mut f, Keycode::Return),
        Some(Command::OpenReleasePage)
    );
}

/// The flight behind the pause and debrief pages, with or without a film.
fn flown(film: bool, film_saved: bool) -> FlightInfo {
    FlightInfo {
        title: "Free flight".to_owned(),
        objective: "Fly to the gate".to_owned(),
        hint: String::new(),
        record: Entry::default(),
        campaign: false,
        lesson: None,
        flown: Flown::default(),
        film,
        film_saved,
    }
}

#[test]
fn a_card_stands_still_whichever_row_has_the_cursor() {
    let font = sortie_render::font::FontAtlas::load().expect("font");
    let mut f = Fixture::new();
    for online in [false, true] {
        f.online.active = online;
        for (film, saved) in [(false, false), (true, false), (true, true)] {
            f.flight = Some(flown(film, saved));
            for page in [Page::Pause, Page::Debrief] {
                let mut menu = Menu::default();
                menu.show(page);
                for (w, h) in [(960, 540), (1280, 720), (1920, 1080), (3840, 2160)] {
                    let count = menu.build(&f.data()).expect("page").items.len();
                    let mut first = None;
                    for focus in 0..count {
                        menu.focus(focus);
                        let p = menu.build(&f.data()).expect("page");
                        let l = sortie_render::ui::layout_page(&font, w, h, &p);
                        let now = (l.card, l.rows.clone(), l.help.y, l.keys.y);
                        let was = first.get_or_insert_with(|| now.clone());
                        assert_eq!(*was, now, "{page:?} {w}x{h} online {online}, row {focus}");
                    }
                }
            }
        }
    }
}

/// Moves the pointer by a pixel to and fro on one button for many frames, and
/// says how often the cursor changed its row.
fn changes_under_a_resting_pointer(page: Page, label: &str, room: bool) -> usize {
    use crate::menu_pointer::{MenuInput, MenuPointer};
    let font = sortie_render::font::FontAtlas::load().expect("font");
    let size = (1280, 720);
    let mut f = Fixture::new();
    f.flight = Some(flown(true, false));
    let mut menu = Menu::default();
    menu.show(page);
    let build = |menu: &Menu, f: &mut Fixture| {
        let mut p = menu.build(&f.data()).expect("page");
        p.help_room &= room;
        p
    };
    let is_it = |i: &UiItem| matches!(i, UiItem::Action { label: l, .. } if l == label);
    let shown = build(&menu, &mut f);
    let row = shown.items.iter().position(is_it).expect("the button");
    let l = sortie_render::ui::layout_page(&font, size.0, size.1, &shown);
    let at = l.rows.iter().find(|r| r.0 == row).expect("in sight").1;
    let (x, y) = (at.x + 60.0, at.y + at.h * 0.8);
    let mut pointer = MenuPointer::default();
    let (mut last, mut changes) = (None, 0);
    for k in 0..120 {
        pointer.set_frame(Some(&build(&menu, &mut f)), size, size);
        let event = sdl2::event::Event::MouseMotion {
            timestamp: 0,
            window_id: 0,
            which: 0,
            mousestate: sdl2::mouse::MouseState::from_sdl_state(0),
            x: x as i32 + k % 2,
            y: y as i32,
            xrel: 1,
            yrel: 0,
        };
        if let Some(MenuInput::Focus(i)) = pointer.handle(&font, &event) {
            menu.focus(i);
        }
        let focus = build(&menu, &mut f).focus;
        changes += usize::from(last.is_some_and(|l| l != focus));
        last = Some(focus);
    }
    changes
}

#[test]
fn a_button_under_a_resting_pointer_does_not_flicker() {
    let buttons = [
        (Page::Pause, "Resume"),
        (Page::Pause, "Restart"),
        (Page::Pause, "Watch the flight so far"),
        (Page::Pause, "Leave flight"),
        (Page::Debrief, "Fly again"),
        (Page::Debrief, "Watch the flight"),
        (Page::Debrief, "Save film"),
        (Page::Debrief, "Main menu"),
    ];
    for (page, label) in buttons {
        let changes = changes_under_a_resting_pointer(page, label, true);
        assert_eq!(changes, 0, "{label}");
    }
    // Without the room for the help text the button does run away.
    let before = changes_under_a_resting_pointer(Page::Pause, "Watch the flight so far", false);
    eprintln!("without the room: {before} changes in 120 frames");
    assert!(before > 50, "{before}");
}
