//! Built-in profiler: frame timing, GPU time, draw statistics and a
//! frame-time graph, drawn through the [`Overlay`].

use std::fmt::Write as _;
use std::time::Duration;

use sortie_core::FrameTimeHistory;
use sortie_gl::{DrawStats, Gl, GlError, GpuTimer, ShaderDialect};

use crate::color::Rgba8;
use crate::font::Face;
use crate::overlay::Overlay;
use crate::sections::{Section, SectionClock};

/// The first frames also count what loading draws, so they set no peak.
const START_FRAMES: u32 = 10;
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
    /// The most of each in any frame so far, without the start.
    pub peak: DrawStats,
}

/// Collects per-frame measurements and renders the profiler panel.
#[derive(Debug)]
pub struct Profiler {
    cpu: FrameTimeHistory,
    interval: FrameTimeHistory,
    gpu: FrameTimeHistory,
    last_gpu: Option<Duration>,
    gpu_timer: Option<GpuTimer>,
    software_renderer: bool,
    last_stats: DrawStats,
    peak: DrawStats,
    frames_seen: u32,
    texture_bytes: usize,
    /// Static description of the context, built once.
    context_line: String,
    /// Reused per-line formatting buffer.
    line: String,
    /// Times of the parts of the frame.
    pub sections: SectionClock,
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
            last_gpu: None,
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
            peak: DrawStats::default(),
            frames_seen: 0,
            texture_bytes: 0,
            context_line,
            line: String::with_capacity(128),
            sections: SectionClock::new(gl, HISTORY),
            visible: true,
        })
    }

    /// Starts GPU timing for this frame. Call before the first draw; further
    /// calls in the same frame do nothing.
    pub fn begin_gpu_frame(&mut self) {
        if self.sections.splits_gpu() {
            self.sections.begin_gpu();
        } else if let Some(t) = &mut self.gpu_timer {
            t.begin();
        }
    }

    /// Ends GPU timing for this frame. Call after the last draw, before
    /// presenting.
    pub fn end_gpu_frame(&mut self) {
        self.sections.end_gpu();
        if self.sections.splits_gpu() {
            return;
        }
        if let Some(t) = &mut self.gpu_timer {
            t.end();
            t.collect();
            if let Some(d) = t.latest() {
                self.gpu.push(d);
                self.last_gpu = Some(d);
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
        self.frames_seen = self.frames_seen.saturating_add(1);
        if self.frames_seen <= START_FRAMES {
            return;
        }
        let (now, peak) = (self.last_stats, &mut self.peak);
        peak.draw_calls = peak.draw_calls.max(now.draw_calls);
        peak.triangles = peak.triangles.max(now.triangles);
        peak.state_changes = peak.state_changes.max(now.state_changes);
    }

    /// GPU time of the most recent frame whose timer result has arrived.
    pub fn last_gpu(&self) -> Option<Duration> {
        self.last_gpu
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
            peak: self.peak,
        })
    }

    /// Queues the profiler panel into `overlay`, sized for a viewport of
    /// `viewport_height` pixels.
    pub fn draw(&mut self, overlay: &mut Overlay, viewport_height: u32) {
        if !self.visible {
            return;
        }
        // 12 px B612 Mono at 720p, growing with the viewport.
        let size = (12.0 * viewport_height as f32 / 720.0).clamp(12.0, 28.0);
        let s = size / 12.0;
        let line_h = (size * 1.4).round();
        let margin = 8.0 * s;
        let pad = 8.0 * s;
        let col = overlay.font().glyph(Face::Mono, '0').advance * size;
        let x = margin + pad;
        let label_w = 6.0 * col;

        // Wide enough for the context line (API + dialect + 44-char renderer).
        let text_columns = self.context_line.chars().count().max(40) as f32;
        let panel_w = text_columns * col + 2.0 * pad;
        let graph_w = panel_w - 2.0 * pad;
        let graph_h = 32.0 * s;
        let text_lines = 7.0;
        let panel_h = pad * 2.0 + text_lines * line_h + 4.0 * s + graph_h;
        overlay.rect(margin, margin, panel_w, panel_h, PANEL);

        let mut y = margin + pad;
        overlay.text(
            x,
            y,
            Face::Mono,
            size,
            TITLE,
            concat!("SORTIE ", env!("CARGO_PKG_VERSION"), "  profiler [F3]"),
        );
        y += line_h;
        let context_line = std::mem::take(&mut self.context_line);
        overlay.text(x, y, Face::Mono, size, LABEL, &context_line);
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
        self.row(overlay, x, y, label_w, size, "FPS");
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
        self.row(overlay, x, y, label_w, size, "CPU");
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
        self.row(overlay, x, y, label_w, size, "GPU");
        y += line_h;

        self.line.clear();
        let _ = write!(
            self.line,
            "{:6} calls   {} tris",
            self.last_stats.draw_calls, self.last_stats.triangles
        );
        self.row(overlay, x, y, label_w, size, "DRAW");
        y += line_h;

        self.line.clear();
        let kib = self.texture_bytes as f64 / 1024.0;
        if kib < 1024.0 {
            let _ = write!(self.line, "{kib:6.1} KB");
        } else {
            let _ = write!(self.line, "{:6.2} MB", kib / 1024.0);
        }
        self.row(overlay, x, y, label_w, size, "TEX");
        y += line_h + 4.0 * s;

        self.draw_graph(overlay, x, y, graph_w, graph_h, s);
        self.draw_sections(overlay, [margin, 2.0 * margin + panel_h], pad, size, col);
    }

    /// Mean processor and graphics time of each part of the frame.
    fn draw_sections(
        &mut self,
        overlay: &mut Overlay,
        [left, top]: [f32; 2],
        pad: f32,
        size: f32,
        col: f32,
    ) {
        let line_h = (size * 1.2).round();
        let rows = Section::ALL.len() as f32 + 1.0;
        let width = 32.0 * col + 2.0 * pad;
        overlay.rect(left, top, width, rows * line_h + 2.0 * pad, PANEL);
        let (x, mut y) = (left + pad, top + pad);
        overlay.text(
            x,
            y,
            Face::Mono,
            size,
            TITLE,
            "mean ms          CPU      GPU",
        );
        for &section in Section::ALL {
            y += line_h;
            let (cpu, gpu) = self.sections.mean(section);
            self.line.clear();
            let _ = write!(self.line, "{:7.2}", ms(cpu));
            match gpu {
                Some(d) => {
                    let _ = write!(self.line, "  {:7.2}", ms(d));
                }
                None => self.line.push_str("        -"),
            }
            self.row(overlay, x, y, 14.0 * col, size, section.label());
        }
    }

    fn row(&mut self, overlay: &mut Overlay, x: f32, y: f32, label_w: f32, size: f32, label: &str) {
        overlay.text(x, y, Face::Mono, size, LABEL, label);
        let line = std::mem::take(&mut self.line);
        overlay.text(x + label_w, y, Face::Mono, size, TEXT, &line);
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
