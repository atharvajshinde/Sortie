//! Timing summaries printed when the game exits.

use std::time::Duration;

use sortie_gl::GlWindow;
use sortie_render::profiler::ProfilerSummary;
use sortie_render::{QualityTier, Renderer};

use crate::cli::Options;

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

pub fn log_summary(s: &ProfilerSummary, frames: u64, elapsed: Duration) {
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
#[allow(clippy::too_many_arguments)]
pub fn print_bench(
    s: &ProfilerSummary,
    renderer: &Renderer,
    window: &GlWindow,
    opts: &Options,
    tier: QualityTier,
    frames: u64,
    elapsed: Duration,
) {
    let caps = renderer.gl().caps();
    let (w, h) = window.drawable_size();
    let gpu = |d: Option<Duration>| d.map_or_else(|| "n/a".to_owned(), |d| format!("{:.3}", ms(d)));
    println!(
        "bench renderer=\"{}\" api=\"{}\" tier={} size={}x{} vsync={} frames={} wall_s={:.2} \
         interval_ms={:.3} interval_p99_ms={:.3} fps={:.1} frame_cost_ms={:.3} frame_cost_p99_ms={:.3} \
         gpu_ms={} gpu_p99_ms={} draw_calls={} triangles={} peak_draw_calls={} peak_triangles={} texture_mb={:.3}",
        caps.renderer,
        caps.api_label(),
        tier.name(),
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
        s.peak.draw_calls,
        s.peak.triangles,
        renderer.gl().texture_bytes() as f64 / (1024.0 * 1024.0),
    );
}
