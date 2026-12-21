//! Sortie: a modern jet combat flight simulator.
//!
//! This binary brings up the window and GL context, runs the main loop and
//! shuts down cleanly. All rendering lives in `sortie-render`.

#![forbid(unsafe_code)]

mod cli;

use std::process::ExitCode;
use std::time::{Duration, Instant};

use glam::DVec3;
use sdl2::event::{Event, WindowEvent};
use sdl2::keyboard::{Keycode, Scancode};
use sortie_gl::{GlWindow, WindowConfig, WindowError};
use sortie_render::Renderer;
use sortie_render::camera::{CameraBasis, direction};
use sortie_render::capture;
use sortie_render::profiler::ProfilerSummary;
use sortie_render::scene::Scene;
use sortie_render::sky::{SkyPalette, SkyView};
use sortie_terrain::Terrain;

use crate::cli::{Command, Options};

#[derive(Debug, thiserror::Error)]
enum AppError {
    #[error("SDL initialisation failed: {0}")]
    Sdl(String),
    #[error(transparent)]
    Window(#[from] WindowError),
    #[error(transparent)]
    Render(#[from] sortie_render::RenderError),
    #[error(transparent)]
    Gl(#[from] sortie_gl::GlError),
    #[error(transparent)]
    Capture(#[from] capture::CaptureError),
    #[error(transparent)]
    Terrain(#[from] sortie_terrain::TerrainError),
    #[error("data directory not found (set SORTIE_DATA or run from repo root)")]
    MissingDataDir,
}

/// Interactive free-fly camera for exploring a terrain map.
#[derive(Debug, Clone)]
struct FreeCamera {
    pos_m: DVec3,
    heading_rad: f32,
    pitch_rad: f32,
    active: bool,
}

impl FreeCamera {
    fn default_start(active: bool) -> Self {
        Self {
            pos_m: DVec3::new(12400.0, 2050.0, 11200.0),
            heading_rad: 302f32.to_radians(),
            pitch_rad: -5.5f32.to_radians(),
            active,
        }
    }

    fn update(&mut self, keys: &sdl2::keyboard::KeyboardState<'_>, dt_s: f64, ground_y: f64) {
        let forward_in = f64::from(keys.is_scancode_pressed(Scancode::W))
            - f64::from(keys.is_scancode_pressed(Scancode::S));
        let strafe_in = f64::from(keys.is_scancode_pressed(Scancode::D))
            - f64::from(keys.is_scancode_pressed(Scancode::A));
        let climb_in = f64::from(keys.is_scancode_pressed(Scancode::Space))
            - f64::from(keys.is_scancode_pressed(Scancode::C));
        let yaw_in = f64::from(keys.is_scancode_pressed(Scancode::Right))
            - f64::from(keys.is_scancode_pressed(Scancode::Left));
        let pitch_in = f64::from(keys.is_scancode_pressed(Scancode::Up))
            - f64::from(keys.is_scancode_pressed(Scancode::Down));

        if forward_in != 0.0
            || strafe_in != 0.0
            || climb_in != 0.0
            || yaw_in != 0.0
            || pitch_in != 0.0
        {
            self.active = true;
        }
        if !self.active {
            return;
        }

        let turn_rate = 1.2_f32;
        self.heading_rad = (self.heading_rad + yaw_in as f32 * turn_rate * dt_s as f32)
            .rem_euclid(std::f32::consts::TAU);
        self.pitch_rad = (self.pitch_rad + pitch_in as f32 * turn_rate * dt_s as f32)
            .clamp(-82f32.to_radians(), 82f32.to_radians());

        let speed_mps = if keys.is_scancode_pressed(Scancode::LShift)
            || keys.is_scancode_pressed(Scancode::RShift)
        {
            650.0
        } else {
            220.0
        };
        let basis = CameraBasis::from_heading_pitch(self.heading_rad, self.pitch_rad);
        let fwd = DVec3::new(
            f64::from(basis.forward[0]),
            f64::from(basis.forward[1]),
            f64::from(basis.forward[2]),
        );
        let right = DVec3::new(
            f64::from(basis.right[0]),
            f64::from(basis.right[1]),
            f64::from(basis.right[2]),
        );
        self.pos_m +=
            (fwd * forward_in + right * strafe_in + DVec3::Y * climb_in) * (speed_mps * dt_s);
        let min_y = ground_y + 15.0;
        if self.pos_m.y < min_y {
            self.pos_m.y = min_y;
        }
    }

    fn scene(&self, width: u32, height: u32) -> Scene {
        let aspect = width as f32 / height.max(1) as f32;
        Scene {
            view: SkyView {
                camera: CameraBasis::from_heading_pitch(self.heading_rad, self.pitch_rad),
                vertical_fov_rad: 55f32.to_radians(),
                aspect,
                camera_altitude_m: self.pos_m.y as f32,
                sun_dir: direction(118f32.to_radians(), 28f32.to_radians()),
            },
            camera_pos_m: self.pos_m,
            palette: SkyPalette::SIERRA_MORNING,
            show_terrain: true,
            test_mesh: None,
        }
    }
}

fn main() -> ExitCode {
    let command = match cli::parse(std::env::args().skip(1)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("sortie: {e}\n\n{}", cli::USAGE);
            return ExitCode::from(2);
        }
    };
    let opts = match command {
        Command::Help => {
            eprintln!("{}", cli::USAGE);
            return ExitCode::SUCCESS;
        }
        Command::Version => {
            eprintln!("sortie {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Command::Run(opts) => opts,
    };
    if let Err(e) = sortie_core::logging::init() {
        eprintln!("sortie: {e}");
    }
    match run(&opts) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn run(opts: &Options) -> Result<(), AppError> {
    let sdl = sdl2::init().map_err(AppError::Sdl)?;
    let video = sdl.video().map_err(AppError::Sdl)?;
    let mut event_pump = sdl.event_pump().map_err(AppError::Sdl)?;
    tracing::info!(
        "SDL {} video driver `{}`",
        sdl2::version::version(),
        video.current_video_driver()
    );
    let window = GlWindow::create(
        &video,
        &WindowConfig {
            title: "Sortie".to_owned(),
            width: opts.width,
            height: opts.height,
            fullscreen: opts.fullscreen,
            vsync: opts.vsync,
            api: opts.gl,
            hidden: false,
        },
    )?;
    let mut renderer = Renderer::new(window.gl().clone())?;
    renderer.profiler.visible = !opts.no_profiler;

    let terrain = if opts.scene.needs_terrain() {
        let data_dir = sortie_core::paths::find_data_dir().ok_or(AppError::MissingDataDir)?;
        let sierra = data_dir.join("terrain/sierra");
        let terrain_dir = if sierra.join("terrain.ron").is_file() {
            sierra
        } else {
            data_dir.join("terrain/vale")
        };
        let t = Terrain::load(&terrain_dir)?;
        renderer.load_terrain(&t, opts.tier)?;
        Some(t)
    } else {
        None
    };

    let mut free_cam = FreeCamera::default_start(opts.free_fly);
    let mut frame: u64 = 0;
    let mut previous_start: Option<Instant> = None;
    let run_started = Instant::now();
    'main: loop {
        let start = Instant::now();
        let interval = previous_start.map(|p| start - p);
        previous_start = Some(start);

        for event in event_pump.poll_iter() {
            match event {
                Event::Quit { .. }
                | Event::KeyDown {
                    keycode: Some(Keycode::Escape),
                    ..
                } => break 'main,
                Event::KeyDown {
                    keycode: Some(Keycode::F3),
                    repeat: false,
                    ..
                } => renderer.profiler.visible = !renderer.profiler.visible,
                Event::KeyDown {
                    keycode: Some(Keycode::R),
                    repeat: false,
                    ..
                } => free_cam = FreeCamera::default_start(opts.free_fly),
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

        let (width, height) = window.drawable_size();
        let dt_s = interval
            .map(|d| d.as_secs_f64().min(0.1))
            .unwrap_or(1.0 / 60.0);

        if opts.scene.needs_terrain() && opts.time_s.is_none() && !opts.bench {
            let ground_y = terrain.as_ref().map_or(40.0, |t| {
                t.heightfield.height_at(free_cam.pos_m.x, free_cam.pos_m.z)
            });
            free_cam.update(&event_pump.keyboard_state(), dt_s, ground_y);
        }

        let scene = if opts.scene.needs_terrain() && free_cam.active {
            free_cam.scene(width, height)
        } else {
            let time_s = opts
                .time_s
                .unwrap_or_else(|| run_started.elapsed().as_secs_f32());
            opts.scene.frame(time_s, width, height)
        };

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

    drop(renderer);
    drop(window);
    drop(event_pump);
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
