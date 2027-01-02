//! SDL2 window, resource loading and the main event and render loop.

use std::path::{Path, PathBuf};
use std::time::Instant;

use glam::DVec3;
use sdl2::event::{Event, WindowEvent};
use sdl2::keyboard::{KeyboardState, Keycode, Scancode};
use sdl2::mouse::MouseButton;
use sortie_audio::{AudioEngine, MusicPlayer};
use sortie_gl::{GlWindow, WindowConfig};
use sortie_input::sdl_devices::scancode_name;
use sortie_input::{InputConfig, InputMapper, SdlInputHub};
use sortie_render::QualityTier;
use sortie_render::Renderer;
use sortie_render::capture::{self, CaptureError};
use sortie_render::scene::{Scene, TestScene};
use sortie_render::sections::Section;
use sortie_render::ui_overlay::{Letterbox, UiOverlay};
use sortie_terrain::Terrain;

use crate::AppError;
use crate::bench::{log_summary, print_bench, print_sections};
use crate::cameras::FreeCamera;
use crate::cli::Options;
use crate::cockpit::Push;
use crate::game::{Game, Io};
use crate::jets::{DEFAULT_JET, JETS, load_jet};
use crate::menu_pointer::{MenuInput, MenuPointer};
use crate::opening_card::{self, Ending, OpeningCard};
use crate::pacer::Pacer;
use crate::recorder::Recorder;
use crate::safe_start::SafeStart;
use crate::session::FlightSession;
use crate::settings::{MotionBlur, Settings};
use crate::touch::{FINGER_MOUSE, Touch};

/// A renderer check without the game around it.
struct TestRun {
    scene: TestScene,
    terrain: Option<Terrain>,
    free_cam: FreeCamera,
    flying: bool,
}

impl TestRun {
    fn load(
        scene: TestScene,
        opts: &Options,
        renderer: &mut Renderer,
        tier: QualityTier,
    ) -> Result<Self, AppError> {
        let data_dir = || sortie_core::paths::find_data_dir().ok_or(AppError::MissingDataDir);
        let terrain = if scene.needs_terrain() {
            let t = Terrain::load(
                &data_dir()?
                    .join("terrain")
                    .join(opts.map.as_deref().unwrap_or("sierra")),
            )?;
            renderer.load_terrain(&t, tier)?;
            Some(t)
        } else {
            None
        };
        if scene.needs_aircraft() || scene.needs_cockpit() {
            load_jet(
                &data_dir()?,
                DEFAULT_JET,
                renderer,
                tier,
                scene.needs_cockpit(),
            )?;
        }
        Ok(Self {
            scene,
            terrain,
            free_cam: start_camera(opts),
            flying: opts.free_fly,
        })
    }

    fn frame(
        &mut self,
        opts: &Options,
        keys: &KeyboardState<'_>,
        time_s: f32,
        dt_s: f64,
        (width, height): (u32, u32),
    ) -> Scene {
        if let Some(t) = &self.terrain
            && opts.time_s.is_none()
            && !opts.bench
        {
            let moving = [Scancode::W, Scancode::A, Scancode::S, Scancode::D];
            self.flying |= moving.iter().any(|k| keys.is_scancode_pressed(*k));
            if self.flying {
                let p = self.free_cam.pos_m;
                let ground = t.height_at(p.x, p.z);
                self.free_cam.update(keys, dt_s, ground);
            }
        }
        if self.terrain.is_some() && self.flying {
            self.free_cam.scene(width, height)
        } else {
            self.scene
                .frame(opts.time_s.unwrap_or(time_s), width, height)
        }
    }
}

/// What the window shows.
// One of these exists for the whole run, so its size does not matter.
#[allow(clippy::large_enum_variant)]
enum Mode {
    Test(TestRun),
    Game(Game),
}

fn start_camera(opts: &Options) -> FreeCamera {
    match opts.view {
        Some([x, y, z, hdg, pitch]) => FreeCamera {
            pos_m: DVec3::new(x, y, z),
            heading_rad: (hdg as f32).to_radians(),
            pitch_rad: (pitch as f32).to_radians(),
        },
        None => FreeCamera::default_start(),
    }
}

/// Dots per inch of a screen that is worked with the fingers.
fn touch_dpi(opts: &Options, video: &sdl2::VideoSubsystem, window: &GlWindow) -> Option<f32> {
    if !cfg!(target_os = "android") {
        return opts.touch;
    }
    let screen = window.window().display_index().unwrap_or(0);
    let known = video.display_dpi(screen).ok().map(|d| d.0);
    let known = known.filter(|d| (100.0..=900.0).contains(d));
    Some(opts.touch.or(known).unwrap_or(320.0))
}

/// The back key of a phone is Escape.
fn from_phone(event: Event) -> Event {
    match event {
        Event::KeyDown {
            timestamp,
            window_id,
            keycode: Some(Keycode::AcBack),
            keymod,
            repeat,
            ..
        } => Event::KeyDown {
            timestamp,
            window_id,
            keycode: Some(Keycode::Escape),
            scancode: Some(Scancode::Escape),
            keymod,
            repeat,
        },
        other => other,
    }
}

/// SDL made this mouse event up from a finger.
fn is_finger_mouse(event: &Event) -> bool {
    matches!(
        event,
        Event::MouseMotion {
            which: FINGER_MOUSE,
            ..
        } | Event::MouseButtonDown {
            which: FINGER_MOUSE,
            ..
        } | Event::MouseButtonUp {
            which: FINGER_MOUSE,
            ..
        }
    )
}

/// The player leaves the flight: another app comes up, or the back key.
fn leaves(event: &Event) -> bool {
    matches!(
        event,
        Event::AppWillEnterBackground { .. }
            | Event::KeyDown {
                keycode: Some(Keycode::Escape),
                repeat: false,
                ..
            }
    )
}

fn work_panel(flight: &mut FlightSession, event: &Event, window: (u32, u32)) {
    let share = |x: i32, y: i32| {
        [
            x as f32 / window.0.max(1) as f32,
            y as f32 / window.1.max(1) as f32,
        ]
    };
    match event {
        Event::MouseMotion { x, y, .. } => flight.move_pointer(share(*x, *y)),
        Event::MouseButtonDown { mouse_btn, .. } => match mouse_btn {
            MouseButton::Left => flight.push_control(Push::Next),
            MouseButton::Right => flight.push_control(Push::Back),
            _ => {}
        },
        Event::MouseButtonUp {
            mouse_btn: MouseButton::Left,
            ..
        } => flight.cockpit.let_go(),
        Event::MouseWheel { y, .. } if *y > 0 => flight.push_control(Push::Up),
        Event::MouseWheel { y, .. } if *y < 0 => flight.push_control(Push::Down),
        _ => {}
    }
}

/// Opens the game where the command line asks: in a flight or at a menu page.
fn open_game(
    opts: &Options,
    settings: Settings,
    renderer: &mut Renderer,
    tier: QualityTier,
) -> Result<Game, AppError> {
    let data_dir = sortie_core::paths::find_data_dir().ok_or(AppError::MissingDataDir)?;
    let loaded = load_jet(&data_dir, &settings.aircraft, renderer, tier, true)?;
    let mut game = Game::new(opts, settings, user_config_dir(), &data_dir, tier, loaded)?;
    if opts.host || opts.join.is_some() {
        game.page_online.clone_from(&opts.open_screen);
        game.go_online(opts.join.as_deref());
        if opts.view.is_some() {
            game.place_free_camera(Some(start_camera(opts)));
        }
        return Ok(game);
    }
    let page = opts.open_screen.as_deref();
    let over_flight = page.is_some_and(|p| p.starts_with("pause") || p.starts_with("debrief"));
    let direct = opts.starts_in_flight();
    if over_flight || (page.is_none() && direct) {
        let launch = game.launch_for(opts);
        game.start(launch, renderer)?;
        if opts.combat_demo {
            game.setup_combat_demo();
        }
        if let Some([mach, agl_m]) = opts.start_at {
            game.start_at(mach, agl_m);
        }
        if let Some([right, up]) = opts.aim {
            game.point_aim(right.to_radians(), up.to_radians());
        }
        if let Some(path) = &opts.reel {
            game.set_reel(path);
        }
        if let Some(path) = &opts.tour {
            game.set_tour(path);
        }
        if let Some(at_s) = opts.film_at {
            game.go_to_film(at_s);
        }
        if opts.dogfight_demo {
            game.setup_dogfight_demo();
        }
        if let Some(demo) = opts.crash_demo {
            game.setup_crash_demo(demo);
        }
        if let Some(demo) = opts.engine_demo {
            game.setup_engine_demo(demo);
        }
        if opts.bomb_demo {
            game.setup_bomb_demo();
        }
        if let Some(kind) = opts.ship_demo {
            game.setup_ship_demo(kind);
        }
        if let Some(m) = opts.taxi_demo {
            game.setup_taxi_demo(m, false);
        }
        if opts.trip_demo {
            game.setup_taxi_demo(0.0, true);
        }
        game.place_free_camera(opts.view.is_some().then(|| start_camera(opts)));
    }
    if let Some(p) = page {
        game.menu.open_path(p);
    } else if !direct {
        game.menu.open_path("main");
    }
    Ok(game)
}

/// Game time between two frames of `--fixed-step`.
const FIXED_STEP_S: f64 = 1.0 / 60.0;

/// Runs the application until exit or `--frames` limit.
pub fn run(opts: &Options) -> Result<(), AppError> {
    if cfg!(target_os = "android") {
        // The back key comes to the game instead of closing it.
        sdl2::hint::set("SDL_ANDROID_TRAP_BACK_BUTTON", "1");
        // The phone's motion sensor is no stick.
        sdl2::hint::set("SDL_ACCELEROMETER_AS_JOYSTICK", "0");
    }
    let sdl = sdl2::init().map_err(AppError::Sdl)?;
    let video = sdl.video().map_err(AppError::Sdl)?;
    let mut input_hub = SdlInputHub::new(&sdl);
    let mut mapper = InputMapper::new(InputConfig::load_user_or_default());
    let mut event_pump = sdl.event_pump().map_err(AppError::Sdl)?;
    tracing::info!(
        "SDL {} video driver `{}`",
        sdl2::version::version(),
        video.current_video_driver()
    );
    // Fixed-length runs are benchmarks and screenshots: the player's own
    // graphics settings must not change them.
    let interactive = opts.frames.is_none();
    let mut settings = Settings::load(&user_config_dir());
    let mut safe_start = (cfg!(target_os = "android") && opts.tier.is_none())
        .then(|| SafeStart::begin(&user_config_dir(), &mut settings));
    if !interactive {
        settings.reset_graphics();
        settings.loadout = Settings::default().loadout;
        settings.liveries.clear();
        settings.aircraft = Settings::default().aircraft;
    }
    if let Some(id) = &opts.aircraft {
        settings.aircraft.clone_from(id);
    }
    if !JETS.contains(&settings.aircraft.as_str()) {
        tracing::warn!(
            "unknown aircraft `{}`; using the default",
            settings.aircraft
        );
        settings.aircraft = DEFAULT_JET.to_owned();
    }
    if let Some(id) = &opts.livery {
        let jet = settings.aircraft.clone();
        settings.liveries.insert(jet, id.clone());
    }
    let mut window = GlWindow::create(
        &video,
        &WindowConfig {
            title: "Sortie".to_owned(),
            width: opts.width,
            height: opts.height,
            fullscreen: opts.fullscreen || settings.fullscreen,
            vsync: opts.vsync && settings.vsync,
            api: opts.gl,
            hidden: false,
        },
    )?;
    let mut touch = touch_dpi(opts, &video, &window).map(|dpi| {
        sortie_render::ui::set_touch_screen(dpi);
        tracing::info!("touch screen with {dpi:.0} dots per inch");
        Touch::new(dpi)
    });
    let caps = window.gl().caps();
    let tier = opts
        .tier
        .or(settings.quality.tier())
        .unwrap_or_else(|| QualityTier::for_gpu(&caps.renderer, caps.software_renderer));
    tracing::info!("quality tier {} on {}", tier.name(), caps.renderer);
    let mut renderer = Renderer::new(window.gl().clone())?;
    // The profiler is a developer tool: hidden unless asked for.
    renderer.profiler.visible = opts.profiler && !opts.no_profiler;
    if opts.bench {
        renderer.profiler.sections.keep_all();
    }
    // Recorded pictures must not depend on how soon background work ends.
    renderer.set_wait_for_sky(opts.record.is_some());
    let render_scale = |s: &Settings| {
        opts.render_scale.unwrap_or(if interactive {
            s.resolution_percent.map(|p| f32::from(p) / 100.0)
        } else {
            Some(1.0)
        })
    };
    renderer.set_render_scale(render_scale(&settings));
    // Off in fixed-length runs, so a screenshot does not depend on the
    // speed of the PC that took it.
    let shutter = |s: &Settings| {
        let blur = opts.motion_blur.unwrap_or(if interactive {
            s.motion_blur
        } else {
            MotionBlur::Off
        });
        blur.shutter()
    };
    renderer.set_motion_blur(shutter(&settings))?;
    let cinema = |s: &Settings| opts.cinema.unwrap_or(interactive && s.cinema);
    renderer.set_cinema(cinema(&settings))?;
    let glass = |s: &Settings| opts.canopy_glass.unwrap_or(s.canopy_glass).strength();
    renderer.set_canopy_glass(glass(&settings))?;
    let hud_glass = |s: &Settings| opts.hud_glass.unwrap_or(s.hud_glass).look();
    renderer.set_hud_glass(hud_glass(&settings));
    let sky_effects = |s: &Settings| opts.sky_effects.unwrap_or(s.sky_effects);
    renderer.set_sky_effects(sky_effects(&settings))?;
    let fps_limit = |s: &Settings| opts.fps_limit.or(s.fps_limit);
    renderer.set_frame_limit(fps_limit(&settings));
    let mut pacer = Pacer::default();
    let mut applied = settings.clone();

    let mut card = None;
    if opening_card::wanted(opts) {
        card = OpeningCard::open(&mut opening_card::Stage {
            window: &window,
            renderer: &mut renderer,
            events: &mut event_pump,
            input: &mut input_hub,
        })?;
        if card.is_none() {
            return Ok(());
        }
    }

    let mut mode = match opts.scene {
        Some(scene) => Mode::Test(TestRun::load(scene, opts, &mut renderer, tier)?),
        None => Mode::Game(open_game(opts, settings, &mut renderer, tier)?),
    };

    let mut audio = if opts.record.is_some() {
        AudioEngine::recording()
    } else if interactive && !opts.bench {
        AudioEngine::new_or_silent(&sdl)
    } else {
        AudioEngine::silent()
    };
    let mut music = MusicPlayer::new(&user_config_dir(), shuffle_seed());
    // Fixed-length runs are for tests and screenshots, which have no music.
    if music.settings.play_at_launch && audio.is_active() && !music.tracks().is_empty() {
        music.toggle(&mut audio);
    }

    if let Some(card) = card {
        if let Mode::Game(g) = &mut mode {
            // The opening card hides this load, so no loading card is shown.
            // The first picture is drawn unseen: it works out the sky, which
            // would hold up the menu just after it opens.
            g.load_pending(&mut renderer)?;
            let (width, height) = window.drawable_size();
            let mut io = Io {
                config: &mut mapper.config,
                music: &mut music,
                audio: &mut audio,
                snap: &input_hub.poll_snapshot(&event_pump),
                devices: &input_hub.connected_device_names(),
            };
            let scene = g.frame(&mut io, width, height, 0.0, None);
            renderer.prepare_sky_cube(&scene)?;
            renderer.render(width, height, &scene)?;
        }
        let ending = card.close(&mut opening_card::Stage {
            window: &window,
            renderer: &mut renderer,
            events: &mut event_pump,
            input: &mut input_hub,
        })?;
        if ending == Ending::Quit {
            return Ok(());
        }
    }

    let mut pointer = touch
        .as_ref()
        .map_or_else(MenuPointer::default, |t| MenuPointer::for_touch(t.dpi()));
    let mut scripted_keys = opts.keys.iter().copied();
    // `--drop`: handled as a file dropped on the window would be.
    let mut scripted_drops = opts.drops.iter();
    let mut fps = FpsCounter::default();
    let mut frame: u64 = 0;
    let mut flown_s = 0.0;
    let recorder = match &opts.record {
        Some(dir) => Some(Recorder::new(dir).map_err(|source| CaptureError::Io {
            path: dir.display().to_string(),
            source,
        })?),
        None => None,
    };
    let mut previous_start: Option<Instant> = None;
    let run_started = Instant::now();
    let mut keyboard_out = false;
    'main: loop {
        let waited = pacer.wait(fps_limit(&applied));
        let start = Instant::now();
        let measured = opts.bench || renderer.profiler.visible;
        renderer.profiler.sections.start_frame(measured);
        renderer.profiler.sections.enter(Section::Events);
        let interval = previous_start.map(|p| start - p);
        previous_start = Some(start);
        // A server does not wait for the pictures of a slow machine.
        let online = opts.host || opts.join.is_some();
        let dt_s = if opts.record.is_some() && !online {
            1.0 / f64::from(opts.record_fps)
        } else if opts.fixed_step {
            FIXED_STEP_S
        } else {
            interval.map_or(1.0 / 60.0, |d| d.as_secs_f64().min(0.1))
        };
        fps.add(interval);

        let mut inputs: Vec<MenuInput> = Vec::new();
        let (menu_open, capturing, typing) = match &mode {
            Mode::Game(g) => (g.menu.is_open(), g.menu.is_capturing(), g.menu.is_typing()),
            Mode::Test(_) => (false, false, false),
        };
        let dropped = scripted_drops.next().map(|file| Event::DropFile {
            timestamp: 0,
            window_id: 0,
            filename: file.to_string_lossy().into_owned(),
        });
        if touch.is_some() && typing != keyboard_out {
            // The phone's own keyboard comes up for the line being written.
            keyboard_out = typing;
            if typing {
                video.text_input().start();
            } else {
                video.text_input().stop();
            }
        }
        for event in event_pump.poll_iter().chain(dropped) {
            let event = if touch.is_some() {
                from_phone(event)
            } else {
                event
            };
            let made_up = touch.is_some() && is_finger_mouse(&event);
            if !made_up {
                input_hub.handle_event(&event);
            }
            let skips = match &event {
                Event::KeyDown {
                    keycode, repeat, ..
                } => !repeat && *keycode != Some(Keycode::F3),
                Event::MouseButtonDown { .. }
                | Event::JoyButtonDown { .. }
                | Event::ControllerButtonDown { .. } => true,
                _ => false,
            };
            if let Mode::Game(g) = &mut mode
                && !menu_open
                && (skips || matches!(event, Event::FingerDown { .. }))
            {
                g.any_key();
            }
            if let Some(t) = touch.as_mut().filter(|_| !menu_open) {
                t.handle(&event);
                if leaves(&event) {
                    t.ask_pause();
                }
                if made_up {
                    continue;
                }
            }
            // A button that turns the view works no switch.
            let looks = matches!(&event, Event::MouseButtonDown { mouse_btn, .. }
                if mapper.config.looks_with_mouse(*mouse_btn as u8));
            if let Mode::Game(g) = &mut mode
                && let Some(flight) = g.panel().filter(|_| !looks)
            {
                work_panel(flight, &event, window.window().size());
            }
            if menu_open && !capturing {
                inputs.extend(pointer.handle(renderer.ui_font(), &event));
            }
            match event {
                Event::Quit { .. } => {
                    if let Mode::Game(g) = &mut mode {
                        g.finish(&mut music);
                    }
                    break 'main;
                }
                Event::KeyDown {
                    keycode: Some(Keycode::F3),
                    repeat: false,
                    ..
                } => renderer.profiler.visible = !renderer.profiler.visible,
                Event::KeyDown {
                    keycode: Some(key),
                    repeat,
                    ..
                } => {
                    if matches!(mode, Mode::Test(_)) && key == Keycode::Escape {
                        break 'main;
                    }
                    // A held key moves the cursor on, but must not choose.
                    let chooses = matches!(
                        key,
                        Keycode::Return | Keycode::KpEnter | Keycode::Space | Keycode::Escape
                    );
                    let pastes = key == Keycode::V
                        && sdl.keyboard().mod_state().intersects(
                            sdl2::keyboard::Mod::LCTRLMOD | sdl2::keyboard::Mod::RCTRLMOD,
                        );
                    if menu_open && pastes && typing {
                        if let Ok(text) = video.clipboard().clipboard_text() {
                            inputs.push(MenuInput::Text(text));
                        }
                    } else if menu_open && !(repeat && (chooses || capturing)) {
                        inputs.push(MenuInput::Key(key));
                    }
                }
                Event::DropFile { filename, .. } => {
                    if let Mode::Game(g) = &mut mode {
                        g.drop_file(Path::new(&filename), &music);
                    }
                }
                Event::TextInput { text, .. } if typing => inputs.push(MenuInput::Text(text)),
                Event::Window {
                    win_event: WindowEvent::SizeChanged(..),
                    ..
                } => {
                    let (w, h) = window.drawable_size();
                    tracing::debug!("drawable resized to {w}x{h}");
                }
                _ => {}
            }
        }
        let mut snap = input_hub.poll_snapshot(&event_pump);
        if touch.is_some() {
            // SDL counts a finger as the left button too.
            snap.mouse_buttons.clear();
        }
        if let Some(key) = scripted_keys.next().flatten() {
            if menu_open {
                inputs.push(MenuInput::Key(key));
            }
            if let Some(code) = Scancode::from_keycode(key) {
                let name = scancode_name(code).unwrap_or_else(|| code.name());
                snap.keys_down.insert(name.to_owned());
            }
        }
        let (width, height) = window.drawable_size();
        renderer.profiler.sections.enter(Section::Simulation);
        let mut scene = match &mut mode {
            Mode::Test(t) => t.frame(
                opts,
                &event_pump.keyboard_state(),
                run_started.elapsed().as_secs_f32(),
                dt_s,
                (width, height),
            ),
            Mode::Game(g) => {
                g.start_pending(&mut renderer)?;
                g.poll_online(&mut renderer, dt_s)?;
                if menu_open {
                    if !capturing {
                        inputs.extend(MenuPointer::stick(&snap, dt_s as f32));
                    }
                    // Keep track of held keys, so the one that closes the
                    // menu is not also taken as a flight command.
                    mapper.evaluate(&snap, 0.0, g.throttle());
                }
                if let Some(flight) = g.panel() {
                    snap.give_up_pointer(&mapper.config, flight.cockpit.is_hovered());
                }
                if g.shows_film() {
                    // A click is no way to stop a film while looking round.
                    snap.give_up_pointer(&mapper.config, false);
                }
                let devices = input_hub.connected_device_names();
                let mut actions =
                    (!g.menu.is_open()).then(|| mapper.evaluate(&snap, dt_s, g.throttle()));
                if let Some(t) = &mut touch {
                    g.touched = t.is_active();
                    match (&mut actions, g.touch_state()) {
                        (Some(actions), Some(state)) => t.apply(actions, &state),
                        _ => t.release(),
                    }
                    if let Some((at, push)) = t.take_tap()
                        && let Some(flight) = g.panel()
                    {
                        flight.move_pointer(at);
                        if push {
                            flight.push_control(Push::Next);
                            flight.cockpit.let_go();
                        }
                    }
                }
                let mut io = Io {
                    config: &mut mapper.config,
                    music: &mut music,
                    audio: &mut audio,
                    snap: &snap,
                    devices: &devices,
                };
                if let Some(actions) = &actions {
                    let keys = event_pump.keyboard_state();
                    g.fly(
                        actions,
                        &keys,
                        &mut io,
                        dt_s,
                        opts.combat_demo.then_some(frame),
                    );
                } else if g.menu_input(&inputs, &mut io, &mut renderer)? {
                    g.finish(&mut music);
                    break 'main;
                }
                if !snap.gamepad_axes.is_empty() && window.window().has_input_focus() {
                    let (low, high) = g.vibration();
                    let strength = f32::from(mapper.config.rumble_percent.min(100)) / 100.;
                    input_hub.rumble(low * strength, high * strength);
                }
                let s = &g.settings;
                if s.fullscreen != applied.fullscreen
                    && let Err(e) = window.set_fullscreen(s.fullscreen)
                {
                    tracing::warn!("cannot change fullscreen: {e}");
                }
                if s.vsync != applied.vsync {
                    window.set_vsync(s.vsync);
                }
                if s.resolution_percent != applied.resolution_percent {
                    renderer.set_render_scale(render_scale(s));
                }
                if s.motion_blur != applied.motion_blur {
                    renderer.set_motion_blur(shutter(s))?;
                }
                if s.cinema != applied.cinema {
                    renderer.set_cinema(cinema(s))?;
                }
                if s.canopy_glass != applied.canopy_glass {
                    renderer.set_canopy_glass(glass(s))?;
                }
                renderer.set_hud_glass(hud_glass(s));
                if s.sky_effects != applied.sky_effects {
                    renderer.set_sky_effects(sky_effects(s))?;
                }
                if s.fps_limit != applied.fps_limit {
                    renderer.set_frame_limit(fps_limit(s));
                }
                applied.clone_from(s);
                renderer.profiler.sections.enter(Section::Scene);
                let mut io = Io {
                    config: &mut mapper.config,
                    music: &mut music,
                    audio: &mut audio,
                    snap: &snap,
                    devices: &devices,
                };
                let mut scene = g.frame(&mut io, width, height, dt_s, fps.shown);
                if let Some(t) = &mut touch
                    && let Some(state) = g.touch_state()
                    && let Some(ui) = &mut scene.ui_overlay
                {
                    ui.touch = t.panel((width, height), &state);
                }
                if let Some(page) = scene.ui_overlay.as_mut().and_then(|u| u.page.as_mut()) {
                    pointer.scroll(renderer.ui_font(), page, (width, height), dt_s as f32);
                }
                scene
            }
        };
        if let Some(t) = opts.time_s {
            scene.time_s = t;
        }

        if let Some([azimuth, elevation]) = opts.sun {
            scene.view.sun_dir =
                sortie_render::camera::direction(azimuth.to_radians(), elevation.to_radians());
        }

        let hold_pointer = match &mut mode {
            Mode::Game(g) => touch.is_none() && g.holds_pointer(),
            Mode::Test(_) => false,
        };
        if sdl.mouse().relative_mouse_mode() != hold_pointer {
            sdl.mouse().set_relative_mouse_mode(hold_pointer);
        }

        music.update(&mut audio, dt_s as f32);

        let card = scene.ui_overlay.as_ref().and_then(|u| u.banner.as_ref());
        let card_bottom_px = card.map_or(0.0, |c| {
            sortie_render::ui::banner_rect(renderer.ui_font(), width, height, c).bottom()
        });
        let glass = scene.cockpit.as_mut().map(|c| &mut c.hud);
        for hud in glass.into_iter().chain(&mut scene.hud) {
            hud.card_bottom_px = card_bottom_px;
        }

        pointer.set_frame(
            scene.ui_overlay.as_ref().and_then(|u| u.page.as_ref()),
            (width, height),
            window.window().size(),
        );
        if opts.plain {
            scene.hud = None;
            if let Some(c) = &mut scene.cockpit {
                c.hud.show_panel = false;
            }
            if let Some(ui) = &mut scene.ui_overlay {
                *ui = UiOverlay {
                    night: ui.night,
                    large_names: true,
                    // Empty, unless a tour names what its hand is at.
                    controls: if opts.tour.is_some() {
                        std::mem::take(&mut ui.controls)
                    } else {
                        Vec::new()
                    },
                    // A film still fades at both ends.
                    letterbox: ui.letterbox.take().map(|l| Letterbox {
                        bar: 0.0,
                        hint: None,
                        ..l
                    }),
                    ..UiOverlay::default()
                };
            }
        }
        // The last second before the first picture is drawn, for all that
        // needs some frames to settle.
        flown_s += dt_s;
        let before_s = opts.record_from_s - flown_s;
        if recorder.is_some() && before_s > 1e-6 {
            audio.forget_tape();
        }
        if recorder.is_some() && before_s > 1.0 {
            continue;
        }
        renderer.prepare_sky_cube(&scene)?;
        renderer.render(width, height, &scene)?;
        if recorder.is_some() && before_s > 1e-6 {
            continue;
        }
        renderer.profiler.sections.enter(Section::Finish);
        frame += 1;
        let last_frame = opts.frames.is_some_and(|n| frame >= n);

        if opts.bench {
            renderer.gl().finish();
        }
        let cpu = start.elapsed();
        if let Some(r) = &recorder {
            r.picture(frame, renderer.gl().read_pixels_rgba(width, height)?);
        }
        if last_frame && let Some(path) = &opts.screenshot {
            let image = renderer.gl().read_pixels_rgba(width, height)?;
            capture::write_png(path, &image)?;
            tracing::info!(
                "wrote {}x{} screenshot to {}",
                width,
                height,
                path.display()
            );
        }
        renderer.profiler.sections.enter(Section::Swap);
        window.swap();
        if let Some(s) = &mut safe_start {
            s.drawn(frame);
        }
        renderer.profiler.sections.end_frame();
        if let Some(interval) = interval {
            renderer.record_frame(cpu, interval, waited);
        }
        if last_frame {
            break;
        }
    }

    if let Some(s) = &mut safe_start {
        s.end();
    }
    renderer.gl().finish();
    let elapsed = run_started.elapsed();
    if let Some(summary) = renderer.profiler.summary() {
        log_summary(&summary, frame, elapsed);
        if opts.bench {
            print_bench(&summary, &renderer, &window, opts, tier, frame, elapsed);
            print_sections(&renderer.profiler.sections);
        }
    }

    if let Some(r) = recorder {
        r.finish()?;
    }
    if let (Some(dir), Some(wav)) = (&opts.record, audio.take_wav())
        && let Err(e) = std::fs::write(dir.join("sound.wav"), wav)
    {
        tracing::warn!("the sound was not saved: {e}");
    }
    drop(audio);
    drop(renderer);
    drop(window);
    drop(event_pump);
    drop(input_hub);
    drop(video);
    drop(sdl);
    tracing::info!("clean shutdown after {frame} frames");
    Ok(())
}

/// Frames counted over half-second windows, so the number can be read.
#[derive(Debug, Default)]
struct FpsCounter {
    frames: u32,
    elapsed_s: f64,
    shown: Option<u32>,
}

impl FpsCounter {
    fn add(&mut self, interval: Option<std::time::Duration>) {
        let Some(d) = interval else { return };
        self.frames += 1;
        self.elapsed_s += d.as_secs_f64();
        if self.elapsed_s >= 0.5 {
            self.shown = Some((f64::from(self.frames) / self.elapsed_s).round() as u32);
            self.frames = 0;
            self.elapsed_s = 0.0;
        }
    }
}

/// Folder holding the user's settings and music.
pub(crate) fn user_config_dir() -> PathBuf {
    InputConfig::user_config_path()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

/// A different shuffle order each launch.
fn shuffle_seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64)
}
