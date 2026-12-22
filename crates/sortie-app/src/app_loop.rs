//! SDL2 window, resource loading, main event/render loop, menus and benchmark output.

use std::time::{Duration, Instant};

use glam::{DVec3, Vec3};
use sdl2::event::{Event, WindowEvent};
use sdl2::keyboard::{Keycode, Scancode};
use sortie_assets::{AircraftAssetTier, load_cockpit, load_external_bundle};
use sortie_audio::AudioEngine;
use sortie_gl::{GlWindow, WindowConfig};
use sortie_input::{ButtonAction, InputConfig, InputMapper, SdlInputHub};
use sortie_render::QualityTier;
use sortie_render::Renderer;
use sortie_render::capture;
use sortie_render::profiler::ProfilerSummary;
use sortie_render::ui_overlay::UiOverlay;
use sortie_script::{MissionOutcome, discover_missions};
use sortie_sim::aircraft::AircraftSpec;
use sortie_sim::fbw::FbwMode;
use sortie_terrain::Terrain;

use crate::AppError;
use crate::cameras::{CameraMode, FreeCamera};
use crate::cli::Options;
use crate::menu_pointer::{MenuInput, MenuPointer};
use crate::menu_ui::{
    MenuAction, MenuScreen, MenuUi, build_objective_banner, leaving_area_return_heading_deg,
    with_leaving_area_banner,
};
use crate::rebind_ui::RebindUi;
use crate::session::FlightSession;

fn aircraft_asset_tier(tier: QualityTier) -> AircraftAssetTier {
    match tier {
        QualityTier::Potato => AircraftAssetTier::Potato,
        QualityTier::Medium | QualityTier::High => AircraftAssetTier::High,
    }
}

/// Runs the application until exit or `--frames` limit.
pub fn run(opts: &Options) -> Result<(), AppError> {
    let sdl = sdl2::init().map_err(AppError::Sdl)?;
    let video = sdl.video().map_err(AppError::Sdl)?;
    let mut input_hub = SdlInputHub::new(&sdl);
    let mut mapper = InputMapper::new(InputConfig::load_user_or_default());
    let mut rebind_ui = RebindUi::default();
    let mut event_pump = sdl.event_pump().map_err(AppError::Sdl)?;
    tracing::info!(
        "SDL {} video driver `{}`",
        sdl2::version::version(),
        video.current_video_driver()
    );
    let window = GlWindow::create(
        &video,
        &WindowConfig {
            title: "Sortie — Modern Jet Flight Simulator".to_owned(),
            width: opts.width,
            height: opts.height,
            fullscreen: opts.fullscreen,
            vsync: opts.vsync,
            api: opts.gl,
            hidden: false,
        },
    )?;
    let mut renderer = Renderer::new(window.gl().clone())?;
    // The profiler is a developer tool: hidden unless asked for.
    renderer.profiler.visible = opts.profiler && !opts.no_profiler;
    // Fixed-length runs are benchmarks and screenshots: keep them repeatable.
    renderer.set_render_scale(opts.render_scale.unwrap_or(opts.frames.map(|_| 1.0)));

    let flight_mode = opts.scene.is_none();
    let needs_terrain = flight_mode || opts.scene.is_some_and(|s| s.needs_terrain());
    let needs_aircraft = flight_mode || opts.scene.is_some_and(|s| s.needs_aircraft());
    let needs_cockpit = flight_mode || opts.scene.is_some_and(|s| s.needs_cockpit());

    let data_dir = if needs_terrain || needs_aircraft || needs_cockpit {
        Some(sortie_core::paths::find_data_dir().ok_or(AppError::MissingDataDir)?)
    } else {
        None
    };

    let missions = if flight_mode && let Some(dir) = &data_dir {
        discover_missions(dir)?
    } else {
        Vec::new()
    };

    let terrain = if needs_terrain && let Some(dir) = &data_dir {
        let sierra = dir.join("terrain/sierra");
        let terrain_dir = if sierra.join("terrain.ron").is_file() {
            sierra
        } else {
            dir.join("terrain/vale")
        };
        let t = Terrain::load(&terrain_dir)?;
        renderer.load_terrain(&t, opts.tier)?;
        Some(t)
    } else {
        None
    };

    let eye_point_local = if (needs_aircraft || needs_cockpit)
        && let Some(dir) = &data_dir
    {
        let ac_dir = dir.join("aircraft/f16c");
        let asset_tier = aircraft_asset_tier(opts.tier);
        let bundle = load_external_bundle(&ac_dir, "f16c", asset_tier)?;
        let eye = bundle.lods[0].empties.eye_point_cockpit;
        let cockpit = if needs_cockpit {
            Some(load_cockpit(&ac_dir, "f16c", asset_tier)?)
        } else {
            None
        };
        renderer.load_aircraft(&bundle, cockpit.as_ref(), opts.tier)?;
        eye
    } else {
        Vec3::new(0.0, 0.814, 3.313)
    };

    let mut flight = if flight_mode {
        let dir = data_dir.as_ref().ok_or(AppError::MissingDataDir)?;
        let t = terrain.as_ref().ok_or(AppError::MissingDataDir)?;
        let spec = AircraftSpec::load(&dir.join("aircraft/f16c/aircraft.ron"))?;
        tracing::info!("loaded aircraft `{}`", spec.name);
        let initial_camera = opts
            .camera
            .as_deref()
            .and_then(CameraMode::from_name)
            .unwrap_or(if opts.free_fly {
                CameraMode::FreeFly
            } else {
                CameraMode::Chase
            });
        let mut session = FlightSession::new(spec, t, eye_point_local, opts.runway, initial_camera);
        if opts.combat_demo {
            session.setup_combat_demo();
        } else if let Some(mid) = &opts.mission {
            if let Some((idx, entry)) = missions.iter().enumerate().find(|(_, m)| m.desc.id == *mid)
            {
                session.start_mission(idx, entry, t)?;
            } else {
                tracing::warn!("unknown mission id `{mid}`; starting free flight");
            }
        }
        Some(session)
    } else {
        None
    };

    // Show the Start Menu on normal interactive launch (or when `--open-menu` is given),
    // while keeping headless/CLI direct-launch flags (`--mission`, `--runway`, `--combat-demo`,
    // `--open-controls`, `--frames`, `--bench`, `--screenshot`) non-blocking.
    let direct_launch = opts.runway
        || opts.free_fly
        || opts.combat_demo
        || opts.open_controls
        || opts.mission.is_some()
        || opts.frames.is_some()
        || opts.bench
        || opts.screenshot.is_some()
        || opts.camera.is_some();
    let initial_screen = if flight.is_some() && opts.open_screen.as_deref() == Some("pause") {
        MenuScreen::Pause
    } else if flight.is_some() && opts.open_screen.as_deref() == Some("debrief") {
        MenuScreen::Debrief
    } else if flight.is_some() && (opts.open_menu || !direct_launch) {
        MenuScreen::Start
    } else {
        MenuScreen::Playing
    };
    let mut menu_ui = MenuUi::new(initial_screen);

    if opts.open_controls {
        let snap = input_hub.poll_snapshot(&event_pump);
        rebind_ui.open(&snap);
    }

    let mut audio = if opts.bench || opts.screenshot.is_some() || opts.frames.is_some() {
        AudioEngine::silent()
    } else {
        AudioEngine::new_or_silent(&sdl)
    };

    let mut menu_pointer = MenuPointer::default();
    let start_cam = || match opts.view {
        Some([x, y, z, hdg, pitch]) => FreeCamera {
            pos_m: DVec3::new(x, y, z),
            heading_rad: (hdg as f32).to_radians(),
            pitch_rad: (pitch as f32).to_radians(),
        },
        None => FreeCamera::default_start(),
    };
    let mut free_cam = start_cam();
    let mut free_cam_override = opts.free_fly;
    let mut frame: u64 = 0;
    let mut previous_start: Option<Instant> = None;
    let run_started = Instant::now();
    'main: loop {
        let start = Instant::now();
        let interval = previous_start.map(|p| start - p);
        previous_start = Some(start);

        let mut pending_keys: Vec<Keycode> = Vec::new();
        let menu_open =
            rebind_ui.open || (flight.is_some() && menu_ui.screen != MenuScreen::Playing);
        for event in event_pump.poll_iter() {
            input_hub.handle_event(&event);
            if menu_open {
                match menu_pointer.handle(renderer.ui_font(), &event) {
                    Some(MenuInput::Focus(i)) if rebind_ui.open => rebind_ui.select(i),
                    Some(MenuInput::Focus(i)) => menu_ui.select(i),
                    Some(MenuInput::Activate(i)) => {
                        if rebind_ui.open {
                            rebind_ui.select(i);
                        } else {
                            menu_ui.select(i);
                        }
                        pending_keys.push(Keycode::Return);
                    }
                    Some(MenuInput::Key(k)) => pending_keys.push(k),
                    None => {}
                }
            }
            match event {
                Event::Quit { .. } => break 'main,
                Event::KeyDown {
                    keycode: Some(Keycode::F3),
                    repeat: false,
                    ..
                } => renderer.profiler.visible = !renderer.profiler.visible,
                Event::KeyDown {
                    keycode: Some(key),
                    repeat: false,
                    ..
                } => pending_keys.push(key),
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

        let snap = input_hub.poll_snapshot(&event_pump);
        if rebind_ui.open {
            for key in pending_keys {
                rebind_ui.handle_key(key, &mut mapper.config, &snap);
            }
            rebind_ui.poll_capture(&mut mapper.config, &snap);
            if !rebind_ui.open {
                menu_ui.restore_after_controls();
            }
        } else if flight.is_some() && menu_ui.screen != MenuScreen::Playing {
            for key in pending_keys {
                if key == Keycode::F2 {
                    menu_ui.note_opening_controls();
                    rebind_ui.open(&snap);
                    break;
                }
                if let Some(act) = menu_ui.handle_key(key, missions.len()) {
                    match act {
                        MenuAction::StartMission(idx) => {
                            if let (Some(fl), Some(t), Some(entry)) =
                                (&mut flight, &terrain, missions.get(idx))
                            {
                                fl.start_mission(idx, entry, t)?;
                                menu_ui.set_screen(MenuScreen::Playing);
                            }
                        }
                        MenuAction::StartFreeFlight => {
                            if let Some(fl) = &mut flight {
                                fl.start_free_flight();
                                menu_ui.set_screen(MenuScreen::Playing);
                            }
                        }
                        MenuAction::Resume => menu_ui.set_screen(MenuScreen::Playing),
                        MenuAction::Restart => {
                            if let (Some(fl), Some(t)) = (&mut flight, &terrain) {
                                if let Some(idx) = fl.active_mission_idx
                                    && let Some(entry) = missions.get(idx)
                                {
                                    fl.start_mission(idx, entry, t)?;
                                } else {
                                    fl.reset_airborne();
                                }
                                menu_ui.set_screen(MenuScreen::Playing);
                            }
                        }
                        MenuAction::OpenControls => {
                            menu_ui.note_opening_controls();
                            rebind_ui.open(&snap);
                        }
                        MenuAction::BackToStart => menu_ui.set_screen(MenuScreen::Start),
                        MenuAction::Quit => break 'main,
                    }
                }
            }
        } else {
            for key in pending_keys {
                if key == Keycode::Escape && flight.is_none() {
                    break 'main;
                }
                if key == Keycode::R && flight.is_none() {
                    free_cam = start_cam();
                    free_cam_override = opts.free_fly;
                }
            }
        }

        let (width, height) = window.drawable_size();
        let dt_s = interval
            .map(|d| d.as_secs_f64().min(0.1))
            .unwrap_or(1.0 / 60.0);

        let mut scene = if let (Some(fl), Some(t)) = (&mut flight, &terrain) {
            if !rebind_ui.open && menu_ui.screen == MenuScreen::Playing {
                let actions = mapper.evaluate(&snap, dt_s, fl.inputs.throttle);
                if actions.just_pressed(ButtonAction::Pause) {
                    menu_ui.set_screen(MenuScreen::Pause);
                } else if actions.just_pressed(ButtonAction::OpenControls) {
                    menu_ui.note_opening_controls();
                    rebind_ui.open(&snap);
                } else {
                    if actions.just_pressed(ButtonAction::ToggleGear) {
                        fl.inputs.gear_down = !fl.inputs.gear_down;
                    }
                    if actions.just_pressed(ButtonAction::ToggleAirbrake) {
                        fl.inputs.airbrake = if fl.inputs.airbrake > 0.5 { 0.0 } else { 1.0 };
                    }
                    if actions.just_pressed(ButtonAction::CycleWeapon) {
                        fl.hud_mode = fl.hud_mode.next();
                    }
                    if actions.just_pressed(ButtonAction::ToggleMasterArm) {
                        fl.master_arm = !fl.master_arm;
                    }
                    let prev_cam_mode = fl.camera.mode;
                    fl.camera.apply_input(&actions, dt_s);
                    if fl.camera.mode == CameraMode::FreeFly && prev_cam_mode != CameraMode::FreeFly
                    {
                        free_cam.pos_m =
                            fl.world.player().state.render_pos_m() + DVec3::new(0.0, 25.0, 60.0);
                    }
                    if actions.just_pressed(ButtonAction::ToggleFbw) {
                        fl.inputs.fbw_mode = match fl.inputs.fbw_mode {
                            FbwMode::Normal => FbwMode::Direct,
                            FbwMode::Direct => FbwMode::Normal,
                        };
                    }
                    if actions.just_pressed(ButtonAction::ToggleHelp) {
                        fl.show_help = !fl.show_help;
                    }
                    if actions.just_pressed(ButtonAction::ResetAirborne) {
                        fl.reset_airborne();
                    }
                    if actions.just_pressed(ButtonAction::ResetRunway) {
                        fl.reset_runway(t);
                    }

                    if fl.camera.mode == CameraMode::FreeFly {
                        let keys = event_pump.keyboard_state();
                        let ground_y = t.height_at(free_cam.pos_m.x, free_cam.pos_m.z);
                        free_cam.update(&keys, dt_s, ground_y);
                    } else {
                        fl.apply_action_frame(&actions, t);
                    }
                }
                if opts.combat_demo {
                    fl.drive_combat_demo_frame(frame);
                }
                fl.step_sim(t, dt_s);

                if fl.mission_outcome() != MissionOutcome::Active {
                    menu_ui.set_screen(MenuScreen::Debrief);
                }
            }
            let paused = rebind_ui.open || menu_ui.screen != MenuScreen::Playing;
            fl.menu_orbit_s = (menu_ui.screen == MenuScreen::Start).then(|| {
                opts.time_s
                    .map_or_else(|| run_started.elapsed().as_secs_f64(), f64::from)
            });
            let mut scene = fl.build_scene(t, &free_cam, width, height, dt_s);
            if paused {
                // Menus own the screen; the flight HUD would only add noise.
                scene.hud = None;
            }
            let audio_in = fl.audio_frame(paused);
            audio.update(&audio_in, dt_s as f32);
            scene
        } else {
            let test_scene = opts
                .scene
                .unwrap_or(sortie_render::scene::TestScene::Terrain);
            if test_scene.needs_terrain() && opts.time_s.is_none() && !opts.bench {
                let keys = event_pump.keyboard_state();
                if keys.is_scancode_pressed(Scancode::W)
                    || keys.is_scancode_pressed(Scancode::S)
                    || keys.is_scancode_pressed(Scancode::A)
                    || keys.is_scancode_pressed(Scancode::D)
                {
                    free_cam_override = true;
                }
                if free_cam_override {
                    let ground_y = terrain
                        .as_ref()
                        .map_or(1160.0, |t| t.height_at(free_cam.pos_m.x, free_cam.pos_m.z));
                    free_cam.update(&keys, dt_s, ground_y);
                }
            }
            if test_scene.needs_terrain() && free_cam_override {
                free_cam.scene(width, height)
            } else {
                let time_s = opts
                    .time_s
                    .unwrap_or_else(|| run_started.elapsed().as_secs_f32());
                test_scene.frame(time_s, width, height)
            }
        };

        if rebind_ui.open {
            let devices = input_hub.connected_device_names();
            scene.ui_overlay = Some(UiOverlay {
                panel: Some(rebind_ui.build_panel(&mapper.config, &devices)),
                banner: None,
            });
        } else if let Some(fl) = &flight {
            let panel = menu_ui.build_panel(
                &missions,
                fl.mission_title(),
                fl.mission_update(),
                &fl.world,
            );
            let objective_banner = if menu_ui.screen == MenuScreen::Playing
                && let (Some(title), Some(upd)) = (fl.mission_title(), fl.mission_update())
            {
                Some(build_objective_banner(title, upd))
            } else {
                None
            };
            let area_hdg = if menu_ui.screen == MenuScreen::Playing
                && let Some(t) = terrain.as_ref()
            {
                let p = fl.world.player().state.render_pos_m();
                leaving_area_return_heading_deg(p.x, p.z, t.extent_m())
            } else {
                None
            };
            let banner = with_leaving_area_banner(objective_banner, area_hdg);
            if panel.is_some() || banner.is_some() {
                scene.ui_overlay = Some(UiOverlay { panel, banner });
            }
        }

        menu_pointer.set_frame(
            scene.ui_overlay.as_ref().and_then(|u| u.panel.as_ref()),
            (width, height),
            window.window().size(),
        );
        renderer.prepare_sky_cube(&scene)?;
        renderer.render(width, height, &scene)?;
        frame += 1;
        let last_frame = opts.frames.is_some_and(|n| frame >= n);

        if opts.bench {
            renderer.gl().finish();
        }
        let cpu = start.elapsed();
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
        window.swap();
        if let Some(interval) = interval {
            renderer.record_frame(cpu, interval);
        }
        if last_frame {
            break;
        }
    }

    renderer.gl().finish();
    let elapsed = run_started.elapsed();
    if let Some(summary) = renderer.profiler.summary() {
        log_summary(&summary, frame, elapsed);
        if opts.bench {
            print_bench(&summary, &renderer, &window, opts, frame, elapsed);
        }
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

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn log_summary(s: &ProfilerSummary, frames: u64, elapsed: Duration) {
    tracing::info!(
        "{frames} frames in {:.2} s; last {} frames: interval {:.2} ms (p99 {:.2}), cpu {:.2} ms (p99 {:.2}), gpu {}",
        elapsed.as_secs_f64(),
        s.frames,
        ms(s.interval_mean),
        ms(s.interval_p99),
        ms(s.cpu_mean),
        ms(s.cpu_p99),
        match (s.gpu_mean, s.gpu_p99) {
            (Some(m), Some(p)) => format!("{:.2} ms (p99 {:.2})", ms(m), ms(p)),
            _ => "n/a".to_owned(),
        }
    );
}

/// One machine-readable line per run, for `just bench` and the perf log.
#[allow(clippy::print_stdout)] // stdout is this mode's output channel
fn print_bench(
    s: &ProfilerSummary,
    renderer: &Renderer,
    window: &GlWindow,
    opts: &Options,
    frames: u64,
    elapsed: Duration,
) {
    let caps = renderer.gl().caps();
    let (w, h) = window.drawable_size();
    let gpu = |d: Option<Duration>| d.map_or_else(|| "n/a".to_owned(), |d| format!("{:.3}", ms(d)));
    println!(
        "bench renderer=\"{}\" api=\"{}\" tier={} size={}x{} vsync={} frames={} wall_s={:.2} \
         interval_ms={:.3} interval_p99_ms={:.3} fps={:.1} frame_cost_ms={:.3} frame_cost_p99_ms={:.3} \
         gpu_ms={} gpu_p99_ms={} draw_calls={} triangles={} texture_mb={:.3}",
        caps.renderer,
        caps.api_label(),
        opts.tier.name(),
        w,
        h,
        opts.vsync,
        frames,
        elapsed.as_secs_f64(),
        ms(s.interval_mean),
        ms(s.interval_p99),
        1.0 / s.interval_mean.as_secs_f64().max(1e-9),
        ms(s.cpu_mean),
        ms(s.cpu_p99),
        gpu(s.gpu_mean),
        gpu(s.gpu_p99),
        s.last_frame.draw_calls,
        s.last_frame.triangles,
        renderer.gl().texture_bytes() as f64 / (1024.0 * 1024.0),
    );
}
