use sortie_input::{ActionFrame, BindingSource, ButtonAction};
use sortie_script::MissionOutcome;

use super::replays::{FILM_NORMAL, FILM_SPEEDS};
use super::*;
use crate::cli::Options;
use crate::jets::LoadedJet;
use crate::settings::LastFlight;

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
fn a_check_flight_from_the_list_of_missions_has_no_helper() {
    let g = game();
    for (id, handling) in [
        ("36_check_f16c", Handling::Full),
        ("02_cold_start", Handling::Assisted),
    ] {
        let launch = Launch::Mission(g.missions.iter().position(|m| m.desc.id == id).expect(id));
        assert_eq!(
            launch.handling_or(Handling::Assisted, &g.missions),
            handling
        );
    }
}

#[test]
fn a_jet_for_free_flight_starts_nothing_else() {
    let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let mut g = game();
    let place = |g: &Game, id: &str| g.missions.iter().position(|m| m.desc.id == id);
    let fight = place(&g, "02_intercept").expect("a fight");
    let opts = Options {
        mission: Some("02_intercept".to_owned()),
        ..Options::default()
    };
    assert_eq!(g.launch_for(&opts), Launch::Mission(fight));
    g.spec = AircraftSpec::load(&data.join("aircraft/xf15/aircraft.ron")).expect("spec");
    assert!(matches!(g.launch_for(&opts), Launch::Free { .. }));
    for launch in [
        Launch::Mission(fight),
        Launch::Campaign(fight),
        Launch::Campaign(0),
        Launch::Online,
    ] {
        assert!(g.is_barred(launch), "{launch:?}");
    }
    assert!(!g.is_barred(g.launch_for(&opts)));
    // The lessons of its own training.
    let handling = place(&g, "00_handling").expect("a lesson");
    assert!(!g.is_barred(Launch::Mission(handling)));
    let lessons = g.training.of("xf15").expect("training").lessons().count();
    for n in 0..lessons {
        assert!(!g.is_barred(g.lesson(n).expect("a lesson")), "{n}");
    }
    // The one mission that brings this jet itself.
    let own = place(&g, "21_moon_shadow");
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

/// A flight that has just been won, as the game holds it.
fn won(g: &Game, launch: Launch) -> Flight {
    let i = launch.mission().expect("a mission");
    let entry = &g.missions[i];
    let map = g.data_dir.join("terrain").join(&entry.desc.theatre);
    let terrain = Terrain::load(&map).expect("map");
    let mut session = FlightSession::new(
        g.spec.clone(),
        g.stores.clone(),
        0,
        &terrain,
        Vec3::ZERO,
        StartPlace::Air,
        CameraMode::Chase,
    );
    session.start_mission(i, entry, &terrain).expect("start");
    session.handling = launch.handling_or(g.settings.cockpit_systems, &g.missions);
    let rt = session.mission.as_mut().expect("runs");
    rt.latest.outcome = MissionOutcome::Won;
    Flight {
        helped: session.handling == Handling::Assisted,
        session,
        launch,
        recorder: Recorder::new("", false, "", &g.spec.id),
        logged: false,
        film_meta: None,
        film_saved: false,
    }
}

#[test]
fn a_lesson_carries_its_mode_and_only_a_won_flight_counts() {
    let mut g = game();
    let p = g.training.of("f16c").expect("training").clone();
    let lessons: Vec<_> = p.lessons().cloned().collect();
    let full = lessons.iter().position(|l| l.handling == Handling::Full);
    let full = full.expect("a lesson without help");
    let passed = |g: &Game, n: usize| g.record.pass("f16c", &lessons[n]).is_some();
    // The settings do not matter to a lesson, and stay as they are.
    for set in [Handling::Full, Handling::Assisted] {
        g.settings.cockpit_systems = set;
        for n in [0, full] {
            let launch = g.lesson(n).expect("a lesson");
            assert_eq!(launch.handling_or(set, &g.missions), lessons[n].handling);
        }
    }
    // A film is a flight that is logged already.
    let first = g.lesson(0).expect("a lesson");
    let mut film = won(&g, first);
    film.logged = true;
    g.flight = Some(film);
    g.log_flight();
    assert!(!passed(&g, 0), "a film");
    for outcome in [MissionOutcome::Lost, MissionOutcome::Active] {
        let mut f = won(&g, first);
        f.session.mission.as_mut().expect("runs").latest.outcome = outcome;
        g.flight = Some(f);
        g.log_flight();
        assert!(!passed(&g, 0), "{outcome:?}");
    }
    g.flight = Some(won(&g, first));
    g.log_flight();
    assert!(passed(&g, 0));

    // Help at any time in a flight makes it a helped one, and the same
    // mission from the list counts too.
    let Launch::Lesson { mission, .. } = g.lesson(full).expect("a lesson") else {
        panic!("no lesson")
    };
    let mut f = won(&g, Launch::Mission(mission));
    f.helped = true;
    g.flight = Some(f);
    g.log_flight();
    assert!(!passed(&g, full));
    g.settings.cockpit_systems = Handling::Full;
    g.flight = Some(won(&g, Launch::Mission(mission)));
    g.log_flight();
    assert!(passed(&g, full));
}

/// Begins `launch` as the game does, without a renderer to load it into.
fn begin(g: &mut Game, launch: Launch) -> Result<(), AppError> {
    let map = g.map_of(launch).expect("map");
    if g.terrain.as_ref().map(|t| t.0) != Some(map) {
        g.terrain = Some((map, Terrain::load(&g.maps[map].dir)?));
    }
    let (_, terrain) = g.terrain.as_ref().expect("map");
    let mut session = FlightSession::new(
        g.spec.clone(),
        g.stores.clone(),
        0,
        terrain,
        Vec3::ZERO,
        StartPlace::Air,
        CameraMode::Cockpit,
    );
    match launch {
        Launch::Free { start, .. } => session.start_free_flight(start, terrain),
        _ => {
            let i = launch.mission().expect("a mission");
            session.start_mission(i, &g.missions[i], terrain)?;
        }
    }
    g.settings.last_flight = None;
    g.flight = Some(Flight {
        session,
        launch,
        recorder: Recorder::new("", false, "", &g.spec.id),
        helped: false,
        logged: false,
        film_meta: None,
        film_saved: false,
    });
    g.menu.close();
    Ok(())
}

fn sim_time_s(g: &Game) -> f64 {
    g.flight.as_ref().expect("flight").session.world.sim_time_s
}

fn pressing(buttons: &[ButtonAction]) -> ActionFrame {
    let mut mapper = sortie_input::InputMapper::new(InputConfig::default_profile());
    let mut frame = mapper.evaluate(&InputSnapshot::default(), 0.0, 0.5);
    for b in buttons {
        frame.held[b.index()] = true;
        frame.pressed[b.index()] = true;
    }
    frame
}

/// One flight of each kind that has a film. The campaign flies a fight that
/// the jet could not choose from the list.
fn filmed_launches(g: &Game) -> Vec<Launch> {
    let of = |id: &str| g.missions.iter().position(|m| m.desc.id == id);
    let fight = of("02_intercept").expect("a fight");
    vec![
        Launch::Free {
            map: g.first_map(None),
            start: StartPlace::Runway,
        },
        Launch::Mission(fight),
        Launch::Campaign(fight),
        g.lesson(0).expect("a lesson"),
    ]
}

#[test]
fn a_film_leaves_the_flight_as_it_was() {
    let mut g = game();
    for launch in filmed_launches(&g) {
        for page in [Page::Pause, Page::Debrief] {
            begin(&mut g, launch).expect("begins");
            for _ in 0..30 {
                g.advance(1.0 / 60.0);
            }
            let flown_s = sim_time_s(&g);
            let last = Some(LastFlight::Mission("kept".to_owned()));
            g.settings.last_flight.clone_from(&last);
            g.menu.show(page);
            g.roll_film(begin);
            let what = format!("{launch:?} from {page:?}");
            assert!(g.shows_film() && !g.menu.is_open(), "{what}");
            let f = g.flight.as_ref().expect("the film");
            assert_eq!(f.launch, launch, "it is the same flight");
            assert!(f.logged && f.session.projector.is_some(), "{what}");
            assert_eq!(g.settings.last_flight, last, "{what}");
            for _ in 0..10 {
                g.watch(&pressing(&[]), 1.0 / 60.0);
            }
            // From its beginning, in the view that was chosen.
            g.watch(&pressing(&[ButtonAction::CameraFlyby]), 1.0 / 60.0);
            g.watch(&pressing(&[ButtonAction::ResetAirborne]), 1.0 / 60.0);
            assert!(matches!(g.pending.take(), Some(p) if matches!(p.next, Next::Film)));
            g.roll_film(begin);
            assert!(sim_time_s(&g) < 0.05, "{what}");
            let view = g.flight.as_ref().map(|f| f.session.camera.mode);
            assert_eq!(view, Some(CameraMode::Flyby));

            g.watch(&pressing(&[ButtonAction::Pause]), 1.0 / 60.0);
            assert!(matches!(g.pending.take(), Some(p) if matches!(p.next, Next::EndFilm)));
            g.end_film();
            assert!(!g.shows_film(), "{what}");
            assert_eq!(g.menu.page(), Some(page));
            assert_eq!(sim_time_s(&g), flown_s, "{what}");
            let f = g.flight.as_ref().expect("the flight");
            assert!(!f.logged && f.session.has_film() && f.session.projector.is_none());
        }
    }
}

#[test]
fn a_film_that_fails_to_start_gives_the_flight_back() {
    fn broken(g: &mut Game, _: Launch) -> Result<(), AppError> {
        g.flight = None;
        g.menu.close();
        Err(AppError::MissingDataDir)
    }
    fn nothing(g: &mut Game, _: Launch) -> Result<(), AppError> {
        g.flight = None;
        g.menu.show(Page::Main);
        Ok(())
    }
    type Begin = fn(&mut Game, Launch) -> Result<(), AppError>;
    let mut g = game();
    for launch in filmed_launches(&g) {
        for fails in [broken as Begin, nothing] {
            // The first showing, and one that was started again.
            for again in [false, true] {
                begin(&mut g, launch).expect("begins");
                for _ in 0..12 {
                    g.advance(1.0 / 60.0);
                }
                let flown_s = sim_time_s(&g);
                g.menu.show(Page::Pause);
                if again {
                    g.roll_film(begin);
                }
                g.notice = None;
                g.roll_film(fails);
                assert!(!g.shows_film(), "{launch:?}");
                assert_eq!(g.menu.page(), Some(Page::Pause));
                assert_eq!(sim_time_s(&g), flown_s, "{launch:?}");
                let s = &g.flight.as_ref().expect("the flight").session;
                assert!(s.has_film() && s.projector.is_none(), "{launch:?}");
                assert!(g.notice.is_some(), "it says why");
                // It flies on, and its film grows.
                let film_s = |g: &Game| {
                    let f = g.flight.as_ref().and_then(|f| f.session.film());
                    f.expect("a film").duration_s()
                };
                let before_s = film_s(&g);
                g.advance(1.0 / 60.0);
                assert!(film_s(&g) > before_s && sim_time_s(&g) > flown_s);
            }
        }
    }
}

#[test]
fn the_last_picture_of_a_film_stays() {
    let mut g = game();
    let launch = filmed_launches(&g)[0];
    begin(&mut g, launch).expect("begins");
    // The shortest there is.
    g.advance(sortie_sim::SIM_DT_S);
    g.menu.show(Page::Pause);
    g.roll_film(begin);
    for _ in 0..120 {
        g.watch(&pressing(&[]), 1.0 / 60.0);
        assert!(g.shows_film() && g.pending.is_none());
    }
    let config = InputConfig::default_profile();
    let card = |g: &Game| {
        let p = g.flight.as_ref().and_then(|f| f.session.projector.as_ref());
        film_card(
            g.aside.as_ref().expect("film"),
            p.expect("runs"),
            &config,
            false,
        )
    };
    let c = card(&g);
    assert!(c.header.ends_with("at its end"), "{}", c.header);
    assert_eq!(c.lines[0], "R shows it again, Esc goes back.");
    g.roll_film(begin);
    let c = card(&g);
    assert_eq!(
        c.lines[0],
        "Space stops, Enter changes the speed, R starts again."
    );
    assert_eq!(g.menu.page(), None);
}

#[test]
fn a_film_keeps_its_speed_on_a_slow_pc() {
    let mut g = game();
    let launch = filmed_launches(&g)[0];
    begin(&mut g, launch).expect("begins");
    for _ in 0..240 {
        g.advance(1.0 / 60.0);
    }
    g.menu.show(Page::Pause);
    g.roll_film(begin);
    let speed = FILM_SPEEDS.iter().position(|s| s.0 == 4.0);
    g.aside.as_mut().expect("film").speed = speed.expect("four times");
    for _ in 0..5 {
        g.watch(&pressing(&[]), 0.1);
    }
    assert!((sim_time_s(&g) - 2.0).abs() < 0.02, "{}", sim_time_s(&g));
}

#[test]
fn a_saved_film_borrows_the_settings_only() {
    let mut g = game();
    let launch = filmed_launches(&g)[0];
    begin(&mut g, launch).expect("begins");
    let own = Settings {
        aircraft: "f15c".to_owned(),
        ..Settings::default()
    };
    g.aside = Some(Aside {
        flight: None,
        saved_film: Some(0),
        restore_settings: Some(own),
        page: Page::Films,
        stopped: false,
        speed: FILM_NORMAL,
    });
    // The film's jet must not reach the player's file.
    g.persist = true;
    g.settings.aircraft = "f22a".to_owned();
    g.save_settings();
    assert_ne!(g.saved.aircraft, "f22a");
    g.persist = false;
    g.end_film();
    assert_eq!(g.settings.aircraft, "f15c");
    assert!(g.flight.is_none() && !g.shows_film());
    assert_eq!(g.menu.page(), Some(Page::Films));
}

#[test]
fn a_film_whose_file_is_gone_gives_the_settings_back() {
    let mut g = game();
    let launch = filmed_launches(&g)[0];
    begin(&mut g, launch).expect("begins");
    g.aside = Some(Aside {
        flight: None,
        saved_film: Some(0),
        restore_settings: Some(Settings {
            aircraft: "f15c".to_owned(),
            ..Settings::default()
        }),
        page: Page::Films,
        stopped: false,
        speed: FILM_NORMAL,
    });
    g.refuse_film("it is gone".to_owned());
    // Else the next flight would be watched, not flown.
    assert!(!g.shows_film() && g.flight.is_none());
    assert_eq!(g.settings.aircraft, "f15c");
    assert_eq!(g.menu.page(), Some(Page::Films));
}

#[test]
fn the_hint_of_a_film_names_the_key_that_pauses() {
    let mut keys = InputConfig::default_profile();
    assert_eq!(skip_hint(&keys, false), "Esc pauses, any other key skips");
    assert_eq!(skip_hint(&keys, true), "Touch to skip");
    keys.set_primary_button(ButtonAction::Pause, BindingSource::Key("Pause".to_owned()));
    assert_eq!(skip_hint(&keys, false), "Pause pauses, any other key skips");
    keys.clear_button(ButtonAction::Pause);
    assert_eq!(skip_hint(&keys, false), "Any key skips");
}

#[test]
fn the_film_of_a_mission_stands_still_in_the_pause_menu() {
    let dir = std::env::temp_dir().join(format!("sortie-pause-{}", std::process::id()));
    let mut music = MusicPlayer::new(&dir, 1);
    let mut g = game();
    let race = g
        .missions
        .iter()
        .position(|m| m.desc.id == "21_moon_shadow");
    begin(&mut g, Launch::Mission(race.expect("the race"))).expect("begins");
    g.go_to_film(9.0);
    let shown = |g: &Game| {
        let s = &g.flight.as_ref().expect("flight").session;
        assert!(s.is_filmed());
        s.film_time_s()
    };
    let mut frame = |g: &mut Game| {
        let mut io = Io {
            config: &mut InputConfig::default_profile(),
            music: &mut music,
            audio: &mut AudioEngine::silent(),
            snap: &InputSnapshot::default(),
            devices: &[],
        };
        g.frame(&mut io, 1280, 720, 0.1, None);
    };
    let at = shown(&g);
    g.menu.show(Page::Pause);
    (0..30).for_each(|_| frame(&mut g));
    assert_eq!(shown(&g), at, "it ran on in the menu");
    g.menu.close();
    g.advance(0.1);
    frame(&mut g);
    assert!(shown(&g) > at, "it did not go on");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn keys_pressed_in_a_watched_flight_do_not_skip_the_film_of_the_race() {
    let dir = std::env::temp_dir().join(format!("sortie-keys-{}", std::process::id()));
    let mut music = MusicPlayer::new(&dir, 1);
    let mut g = game();
    let race = (g.missions.iter()).position(|m| m.desc.id == "21_moon_shadow");
    begin(&mut g, Launch::Mission(race.expect("the race"))).expect("begins");
    g.go_to_film(9.0);
    g.menu.show(Page::Pause);
    g.roll_film(begin);
    assert!(g.shows_film());
    let sdl = sdl2::init().expect("SDL");
    let events = sdl.event_pump().expect("events");
    let mut fly = |g: &mut Game| {
        let mut io = Io {
            config: &mut InputConfig::default_profile(),
            music: &mut music,
            audio: &mut AudioEngine::silent(),
            snap: &InputSnapshot::default(),
            devices: &[],
        };
        g.fly(
            &pressing(&[]),
            &events.keyboard_state(),
            &mut io,
            0.05,
            None,
        );
    };
    g.any_key();
    fly(&mut g);
    g.end_film();
    g.menu.close();
    fly(&mut g);
    let s = &g.flight.as_ref().expect("flight").session;
    assert!(s.is_filmed(), "skipped by a key of the watched flight");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saved_choices_that_are_gone_fall_back() {
    let mut g = game();
    let training_jets: Vec<&str> = g
        .training
        .programmes
        .iter()
        .map(|p| p.jet.as_str())
        .collect();
    assert_eq!(training_jets, crate::jets::JETS);
    for hidden in [
        "30_two_heavies",
        "31_before_the_base",
        "32_low_and_fast",
        "33_quiet_night",
        "42_big_wings",
        "43_bomb_run",
        "44_engine_out",
        "45_check_b52h",
        "46_check_b1b",
        "47_check_b2a",
    ] {
        assert!(!g.missions.iter().any(|m| m.desc.id == hidden), "{hidden}");
        let opts = Options {
            mission: Some(hidden.to_owned()),
            ..Options::default()
        };
        assert!(
            matches!(g.launch_for(&opts), Launch::Free { .. }),
            "{hidden}"
        );
        g.settings.last_flight = Some(LastFlight::Mission(hidden.to_owned()));
        assert_eq!(g.last_launch(), None, "{hidden}");
    }
    // Saved bomber aircraft falls back cleanly to f16c in Game::new.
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
    let settings = Settings {
        aircraft: "b52h".to_owned(),
        ..Settings::default()
    };
    let g = Game::new(
        &opts,
        settings,
        std::env::temp_dir().join("sortie-no-such-folder"),
        &data,
        QualityTier::Potato,
        LoadedJet {
            size: crate::hangar::ModelSize::measure(&bundle),
            eye: Vec3::ZERO,
            fittings: Arc::default(),
        },
    )
    .expect("game");
    assert_eq!(g.settings.aircraft, crate::jets::DEFAULT_JET);
    assert_eq!(g.spec.id, crate::jets::DEFAULT_JET);
}
