//! Built-in profiler: frame timing, GPU time, draw statistics and a
//! frame-time graph, drawn through the [`Overlay`].

use std::fmt::Write as _;
use std::time::Duration;

use sortie_core::FrameTimeHistory;
use sortie_gl::{DrawStats, Gl, GlError, GpuTimer, ShaderDialect};

use crate::color::Rgba8;
use crate::font;
use crate::overlay::Overlay;

/// Frames of history kept for averages, percentiles and the graph.
const HISTORY: usize = 240;
/// Frames shown in the graph.
const GRAPH_FRAMES: usize = 120;
/// Graph full-scale value: two 60 Hz frames.
const GRAPH_FULL_SCALE: Duration = Duration::from_micros(33_333);
/// The 60 fps budget line.
const BUDGET_60: Duration = Duration::from_micros(16_667);

const PANEL: Rgba8 = Rgba8::new(18, 21, 27, 196);
const TITLE: Rgba8 = Rgba8::new(232, 182, 96, 255);
const TEXT: Rgba8 = Rgba8::new(234, 230, 218, 255);
const LABEL: Rgba8 = Rgba8::new(146, 158, 170, 255);
const SHADOW: Rgba8 = Rgba8::new(0, 0, 0, 160);
const BAR_OK: Rgba8 = Rgba8::new(110, 170, 150, 230);
const BAR_SLOW: Rgba8 = Rgba8::new(226, 168, 72, 240);
const BAR_BAD: Rgba8 = Rgba8::new(214, 84, 70, 250);
const BUDGET_LINE: Rgba8 = Rgba8::new(234, 230, 218, 120);
const GRAPH_BG: Rgba8 = Rgba8::new(0, 0, 0, 90);

/// Summary statistics over the retained history, for logs and benchmarks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProfilerSummary {
    /// Frames in the history.
    pub frames: usize,
    /// Mean interval between frame starts.
    pub interval_mean: Duration,
    /// 99th-percentile frame interval.
    pub interval_p99: Duration,
    /// Mean CPU time spent producing a frame (excludes waiting on vsync).
    pub cpu_mean: Duration,
    /// 99th-percentile CPU time.
    pub cpu_p99: Duration,
    /// Mean GPU time, when timer queries are available.
    pub gpu_mean: Option<Duration>,
    /// 99th-percentile GPU time, when timer queries are available.
    pub gpu_p99: Option<Duration>,
    /// Draw statistics of the most recent complete frame.
    pub last_frame: DrawStats,
}

/// Collects per-frame measurements and renders the profiler panel.
#[derive(Debug)]
pub struct Profiler {
    cpu: FrameTimeHistory,
    interval: FrameTimeHistory,
    gpu: FrameTimeHistory,
    gpu_timer: Option<GpuTimer>,
    software_renderer: bool,
    last_stats: DrawStats,
    texture_bytes: usize,
    /// Static description of the context, built once.
    context_line: String,
    /// Reused per-line formatting buffer.
    line: String,
    /// Whether the panel is drawn.
    pub visible: bool,
}

impl Profiler {
    /// Creates a profiler, with GPU timing if the context supports it.
    pub fn new(gl: &Gl) -> Result<Self, GlError> {
        let caps = gl.caps();
        let dialect = match ShaderDialect::for_caps(caps) {
            ShaderDialect::Glsl140 => "GLSL 140",
            ShaderDialect::Essl300 => "ESSL 300",
        };
        let mut renderer = caps.renderer.clone();
        const MAX_RENDERER_CHARS: usize = 44;
        if renderer.chars().count() > MAX_RENDERER_CHARS {
            renderer = renderer.chars().take(MAX_RENDERER_CHARS - 3).collect();
            renderer.push_str("...");
        }
        let context_line = format!("{} {}  {}", caps.api_label(), dialect, renderer);
        Ok(Self {
            cpu: FrameTimeHistory::new(HISTORY),
            interval: FrameTimeHistory::new(HISTORY),
            gpu: FrameTimeHistory::new(HISTORY),
            // On CPU rasterisers "GPU time" is not a separate quantity (the
            // rasteriser threads overlap the frame on the same CPU), and Mesa
            // llvmpipe's timer queries return unusable values, so GPU timing
            // is reported as unavailable there.
            gpu_timer: if caps.software_renderer {
                None
            } else {
                gl.create_gpu_timer()?
            },
            software_renderer: caps.software_renderer,
            last_stats: DrawStats::default(),
            texture_bytes: 0,
            context_line,
            line: String::with_capacity(128),
            visible: true,
        })
    }

    /// Starts GPU timing for this frame. Call before the first draw.
    pub fn begin_gpu_frame(&mut self) {
        if let Some(t) = &mut self.gpu_timer {
            t.begin();
        }
    }

    /// Ends GPU timing for this frame. Call after the last draw, before
    /// presenting.
    pub fn end_gpu_frame(&mut self) {
        if let Some(t) = &mut self.gpu_timer {
            t.end();
            t.collect();
            if let Some(d) = t.latest() {
                self.gpu.push(d);
            }
        }
    }

    /// Records a finished frame.
    ///
    /// `cpu` is the time spent producing the frame (excluding the wait for
    /// presentation); `interval` is the time since the previous frame began.
    pub fn record_frame(&mut self, cpu: Duration, interval: Duration, gl: &Gl) {
        self.cpu.push(cpu);
        self.interval.push(interval);
        self.last_stats = gl.take_stats();
        self.texture_bytes = gl.texture_bytes();
    }

    /// True when GPU timer queries are available.
    pub fn has_gpu_timing(&self) -> bool {
        self.gpu_timer.is_some()
    }

    /// Statistics over the retained history, or `None` before any frame.
    pub fn summary(&mut self) -> Option<ProfilerSummary> {
        Some(ProfilerSummary {
            frames: self.interval.len(),
            interval_mean: self.interval.mean()?,
            interval_p99: self.interval.percentile(99.0)?,
            cpu_mean: self.cpu.mean()?,
            cpu_p99: self.cpu.percentile(99.0)?,
            gpu_mean: self.gpu.mean(),
            gpu_p99: self.gpu.percentile(99.0),
            last_frame: self.last_stats,
        })
    }

    /// Queues the profiler panel into `overlay`, sized for a viewport of
    /// `viewport_height` pixels.
    pub fn draw(&mut self, overlay: &mut Overlay, viewport_height: u32) {
        if !self.visible {
            return;
        }
        let scale: u32 = if viewport_height >= 1000 { 2 } else { 1 };
        let s = scale as f32;
        let line_h = font::LINE_HEIGHT as f32 * s;
        let margin = 10.0 * s;
        let pad = 7.0 * s;
        let col = font::ADVANCE as f32 * s;
        let x = margin + pad;
        let label_w = 6.0 * col;

        // Wide enough for the context line (API + dialect + 44-char renderer).
        let text_columns = self.context_line.chars().count().max(40) as f32;
        let panel_w = text_columns * col - s + 2.0 * pad;
        let graph_w = panel_w - 2.0 * pad;
        let graph_h = 32.0 * s;
        let text_lines = 7.0;
        let panel_h = pad * 2.0 + text_lines * line_h + 4.0 * s + graph_h;
        overlay.rect(margin, margin, panel_w, panel_h, PANEL);

        let mut y = margin + pad;
        overlay.shadowed_text(
            x,
            y,
            scale,
            TITLE,
            SHADOW,
            concat!("SORTIE ", env!("CARGO_PKG_VERSION"), "  profiler [F3]"),
        );
        y += line_h;
        let context_line = std::mem::take(&mut self.context_line);
        overlay.shadowed_text(x, y, scale, LABEL, SHADOW, &context_line);
        self.context_line = context_line;
        y += line_h;

        let interval = self.interval.mean();
        let fps = interval
            .filter(|d| !d.is_zero())
            .map(|d| 1.0 / d.as_secs_f64());
        self.line.clear();
        match (fps, interval) {
            (Some(fps), Some(d)) => {
                let _ = write!(self.line, "{fps:6.1}   frame {:6.2} ms", ms(d));
            }
            _ => self.line.push_str("     -"),
        }
        self.row(overlay, x, y, label_w, scale, "FPS");
        y += line_h;

        let (latest, mean, p99) = (
            self.cpu.latest(),
            self.cpu.mean(),
            self.cpu.percentile(99.0),
        );
        self.line.clear();
        if let (Some(l), Some(m), Some(p)) = (latest, mean, p99) {
            let _ = write!(
                self.line,
                "{:6.2} ms  avg {:5.2}  p99 {:5.2}",
                ms(l),
                ms(m),
                ms(p)
            );
        }
        self.row(overlay, x, y, label_w, scale, "CPU");
        y += line_h;

        self.line.clear();
        if self.gpu_timer.is_none() {
            self.line.push_str(if self.software_renderer {
                "   n/a  (software renderer)"
            } else {
                "   n/a  (no timer queries)"
            });
        } else {
            let (latest, mean, p99) = (
                self.gpu.latest(),
                self.gpu.mean(),
                self.gpu.percentile(99.0),
            );
            match (latest, mean, p99) {
                (Some(l), Some(m), Some(p)) => {
                    let _ = write!(
                        self.line,
                        "{:6.2} ms  avg {:5.2}  p99 {:5.2}",
                        ms(l),
                        ms(m),
                        ms(p)
                    );
                }
                _ => self.line.push_str("   waiting for first result"),
            }
        }
        self.row(overlay, x, y, label_w, scale, "GPU");
        y += line_h;

        self.line.clear();
        let _ = write!(
            self.line,
            "{:6} calls   {} tris",
            self.last_stats.draw_calls, self.last_stats.triangles
        );
        self.row(overlay, x, y, label_w, scale, "DRAW");
        y += line_h;

        self.line.clear();
        let kib = self.texture_bytes as f64 / 1024.0;
        if kib < 1024.0 {
            let _ = write!(self.line, "{kib:6.1} KB");
        } else {
            let _ = write!(self.line, "{:6.2} MB", kib / 1024.0);
        }
        self.row(overlay, x, y, label_w, scale, "TEX");
        y += line_h + 4.0 * s;

        self.draw_graph(overlay, x, y, graph_w, graph_h, s);
    }

    fn row(
        &mut self,
        overlay: &mut Overlay,
        x: f32,
        y: f32,
        label_w: f32,
        scale: u32,
        label: &str,
    ) {
        overlay.shadowed_text(x, y, scale, LABEL, SHADOW, label);
        let line = std::mem::take(&mut self.line);
        overlay.shadowed_text(x + label_w, y, scale, TEXT, SHADOW, &line);
        self.line = line;
    }

    fn draw_graph(&self, overlay: &mut Overlay, x: f32, y: f32, w: f32, h: f32, s: f32) {
        overlay.rect(x, y, w, h, GRAPH_BG);
        let full = GRAPH_FULL_SCALE.as_secs_f32();
        let n = self.interval.len();
        let skip = n.saturating_sub(GRAPH_FRAMES);
        // Whole-pixel bars filling the width; newest frame at the right edge.
        let bar_w = (w / GRAPH_FRAMES as f32).floor().max(1.0);
        let shown = n - skip;
        let x0 = x + w - shown as f32 * bar_w;
        for (i, d) in self.interval.iter().skip(skip).enumerate() {
            let frac = (d.as_secs_f32() / full).min(1.0);
            let bar_h = (frac * h).max(s);
            let color = if d <= BUDGET_60 + Duration::from_micros(500) {
                BAR_OK
            } else if d <= GRAPH_FULL_SCALE {
                BAR_SLOW
            } else {
                BAR_BAD
            };
            overlay.rect(x0 + i as f32 * bar_w, y + h - bar_h, bar_w, bar_h, color);
        }
        let budget_y = y + h - (BUDGET_60.as_secs_f32() / full) * h;
        overlay.rect(x, budget_y.round(), w, s, BUDGET_LINE);
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}
