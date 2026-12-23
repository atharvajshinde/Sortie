//! Timing summaries printed when the game exits.

use std::time::Duration;

use sortie_gl::GlWindow;
use sortie_render::profiler::ProfilerSummary;
use sortie_render::sections::{FrameSections, Section, SectionClock};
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

/// The first frames still load and build things.
const WARM_UP: usize = 30;
/// Slowest frames listed.
const WORST: usize = 8;

fn mean(times: &[Duration]) -> Duration {
    let n = u32::try_from(times.len().max(1)).unwrap_or(u32::MAX);
    times.iter().sum::<Duration>() / n
}

/// Nearest-rank percentile of sorted times.
fn percentile(sorted: &[Duration], p: usize) -> Duration {
    let rank = (sorted.len() * p).div_ceil(100).max(1);
    sorted.get(rank - 1).copied().unwrap_or_default()
}

/// Where the time went, over the whole run after a short warm-up: a line for
/// the frames, one for each section, and one for each of the slowest frames.
#[allow(clippy::print_stdout)] // stdout is this mode's output channel
pub fn print_sections(clock: &SectionClock) {
    let frames: Vec<&FrameSections> = clock.frames().skip(WARM_UP).collect();
    if frames.is_empty() {
        return;
    }
    let stats = |mut t: Vec<Duration>| {
        t.sort_unstable();
        let last = t.last().copied().unwrap_or_default();
        [mean(&t), percentile(&t, 50), percentile(&t, 99), last].map(ms)
    };
    let [m, p50, p99, max] = stats(frames.iter().map(|f| f.total()).collect());
    println!(
        "frames n={} mean_ms={m:.3} p50_ms={p50:.3} p99_ms={p99:.3} max_ms={max:.3} p99_to_mean={:.2}",
        frames.len(),
        p99 / m.max(1e-9),
    );
    for &section in Section::ALL {
        let i = section as usize;
        let [cpu, _, cpu_p99, cpu_max] = stats(frames.iter().map(|f| f.cpu[i]).collect());
        print!(
            "section name={} cpu_ms={cpu:.3} cpu_p99_ms={cpu_p99:.3} cpu_max_ms={cpu_max:.3}",
            section.label()
        );
        let gpu: Vec<Duration> = frames.iter().filter_map(|f| f.gpu.map(|g| g[i])).collect();
        if gpu.is_empty() {
            println!(" gpu_ms=n/a");
        } else {
            let [gpu, _, gpu_p99, gpu_max] = stats(gpu);
            println!(" gpu_ms={gpu:.3} gpu_p99_ms={gpu_p99:.3} gpu_max_ms={gpu_max:.3}");
        }
    }
    let mut worst = frames;
    worst.sort_by_key(|f| std::cmp::Reverse(f.total()));
    for f in worst.iter().take(WORST) {
        print!("worst frame={} ms={:.3}", f.id, ms(f.total()));
        let mut parts: Vec<(&Section, Duration)> = Section::ALL.iter().zip(f.cpu).collect();
        parts.sort_by_key(|(_, d)| std::cmp::Reverse(*d));
        for (section, d) in parts.iter().take(4) {
            print!(" {}={:.3}", section.label(), ms(*d));
        }
        println!();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_use_the_nearest_rank() {
        let t: Vec<Duration> = (1..=200).map(Duration::from_millis).collect();
        assert_eq!(percentile(&t, 50), Duration::from_millis(100));
        assert_eq!(percentile(&t, 99), Duration::from_millis(198));
        assert_eq!(percentile(&t[..1], 99), Duration::from_millis(1));
        assert_eq!(percentile(&[], 99), Duration::ZERO);
        assert_eq!(mean(&t[..3]), Duration::from_millis(2));
    }
}
