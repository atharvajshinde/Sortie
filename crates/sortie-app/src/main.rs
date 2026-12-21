//! Sortie: a modern jet combat flight simulator.
//!
//! This binary brings up the window and GL context, runs the main loop and
//! shuts down cleanly. All rendering lives in `sortie-render`.

#![forbid(unsafe_code)]

mod cli;

use std::process::ExitCode;
use std::time::{Duration, Instant};

use sdl2::event::{Event, WindowEvent};
use sdl2::keyboard::Keycode;
use sortie_render::Renderer;
use sortie_render::capture;
use sortie_render::profiler::ProfilerSummary;

use sortie_gl::{GlWindow, WindowConfig, WindowError};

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
        // A fixed --time renders the same frame every time (screenshots);
        // otherwise scenes animate in wall-clock time.
        let time_s = opts
            .time_s
            .unwrap_or_else(|| run_started.elapsed().as_secs_f32());
        renderer.render(width, height, &opts.scene.frame(time_s, width, height))?;
        frame += 1;
        let last_frame = opts.frames.is_some_and(|n| frame >= n);

        // In bench mode every frame is completed before timing stops, so the
        // CPU figure is the full serialised CPU+GPU cost of the frame. Without
        // this, drivers that defer work (llvmpipe on an offscreen surface
        // never flushes on swap) report only command-submission time.
        if opts.bench {
            renderer.gl().finish();
        }
        // CPU time ends before presentation and before any capture work, so
        // screenshots do not pollute the statistics.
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
        // The first frame has no predecessor, so it has no interval.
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

    // Release GL objects while the context is still alive, then the context
    // and window, then SDL.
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
        "bench renderer=\"{}\" api=\"{}\" size={}x{} vsync={} frames={} wall_s={:.2} \
         interval_ms={:.3} interval_p99_ms={:.3} fps={:.1} frame_cost_ms={:.3} frame_cost_p99_ms={:.3} \
         gpu_ms={} gpu_p99_ms={} draw_calls={} triangles={} texture_mb={:.3}",
        caps.renderer,
        caps.api_label(),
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
