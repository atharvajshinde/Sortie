//! Sortie's UI theme and widgets, drawn into the [`Overlay`] batch.
//!
//! The look is calm and flat: near-black panels with 1 px borders, light
//! Roboto text, spacing in 4 px steps scaled with the viewport, and one blue
//! accent that only marks focus and the main action. Amber and red only ever
//! mean caution and danger. Nothing glows or animates.
//!
//! Layout is a pure function of the viewport, the font metrics and the
//! content ([`layout_panel`]), so the game can hit-test the mouse against the
//! same rectangles the renderer draws.

use std::borrow::Cow;

use crate::color::Rgba8;
use crate::font::{Face, FontAtlas};
use crate::overlay::Overlay;
use crate::ui_overlay::{PanelKind, UiBanner, UiPanel, UiRow};

/// Theme colours, display-encoded sRGB with straight alpha.
pub mod colors {
    use crate::color::Rgba8;

    /// Dims the game behind modal screens.
    pub const SCRIM: Rgba8 = Rgba8([8, 10, 13, 150]);
    /// Panel fill.
    pub const PANEL: Rgba8 = Rgba8([16, 18, 22, 236]);
    /// Raised fill: focused rows, buttons, key caps.
    pub const RAISED: Rgba8 = Rgba8([31, 35, 41, 255]);
    /// 1 px panel and control borders.
    pub const BORDER: Rgba8 = Rgba8([58, 64, 73, 255]);
    /// Dividers inside a panel.
    pub const DIVIDER: Rgba8 = Rgba8([40, 45, 52, 255]);
    /// Main text.
    pub const TEXT: Rgba8 = Rgba8([234, 236, 239, 255]);
    /// Secondary text.
    pub const TEXT_DIM: Rgba8 = Rgba8([152, 159, 168, 255]);
    /// Tertiary text and inactive tabs.
    pub const TEXT_FAINT: Rgba8 = Rgba8([108, 115, 124, 255]);
    /// The one accent: focus, the selected tab, the main action.
    pub const ACCENT: Rgba8 = Rgba8([92, 160, 228, 255]);
    /// Caution: listening for input, unsaved state.
    pub const CAUTION: Rgba8 = Rgba8([234, 172, 72, 255]);
    /// Danger: mission failed, aircraft lost.
    pub const DANGER: Rgba8 = Rgba8([226, 92, 78, 255]);
    /// Success: mission accomplished.
    pub const SUCCESS: Rgba8 = Rgba8([112, 192, 132, 255]);
    /// Halo behind text drawn straight over the 3D scene.
    pub const HALO: Rgba8 = Rgba8([6, 8, 10, 150]);
}

/// Screen rectangle in framebuffer pixels, origin top-left.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

impl Rect {
    /// A rectangle from its top-left corner and size.
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Right edge.
    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    /// Bottom edge.
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    /// True when the point lies inside.
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }

    /// The rectangle shrunk by `d` on every side.
    pub fn inset(&self, d: f32) -> Self {
        Self::new(
            self.x + d,
            self.y + d,
            (self.w - 2.0 * d).max(0.0),
            (self.h - 2.0 * d).max(0.0),
        )
    }

    /// True when `other` lies entirely inside.
    pub fn encloses(&self, other: &Rect) -> bool {
        other.x >= self.x - 0.01
            && other.y >= self.y - 0.01
            && other.right() <= self.right() + 0.01
            && other.bottom() <= self.bottom() + 0.01
    }
}

/// Sizes for one viewport. Everything is a multiple of the 4 px unit at
/// 1280 x 720 and grows with the smaller of the two axis ratios, so the same
/// layout fits 720p, the Steam Deck's 1280 x 800 and 4K.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiMetrics {
    /// Scale relative to 1280 x 720.
    pub scale: f32,
    /// Spacing unit (4 px at scale 1).
    pub unit: f32,
    /// Body text size in pixels per em.
    pub body: f32,
    /// Small text: hints, captions.
    pub small: f32,
    /// Section headings and button labels.
    pub heading: f32,
    /// Screen titles.
    pub title: f32,
    /// Height of a selectable list row.
    pub row: f32,
    /// Height of a table row.
    pub table_row: f32,
}

impl UiMetrics {
    /// Metrics for a `width` x `height` viewport.
    pub fn new(width: u32, height: u32) -> Self {
        let scale = (width as f32 / 1280.0)
            .min(height as f32 / 720.0)
            .clamp(0.75, 4.0);
        let px = |v: f32| (v * scale).round();
        Self {
            scale,
            unit: 4.0 * scale,
            body: px(16.0),
            small: px(13.0),
            heading: px(19.0),
            title: px(30.0),
            row: px(44.0),
            table_row: px(30.0),
        }
    }
}

/// Interaction state of one widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WidgetState {
    /// Keyboard, gamepad or mouse focus.
    pub focused: bool,
    /// Caution highlight (e.g. waiting for a key press).
    pub caution: bool,
}

/// Shortens `text` with an ellipsis so it fits `max_w` pixels.
pub fn fit_text<'a>(
    font: &FontAtlas,
    face: Face,
    size: f32,
    text: &'a str,
    max_w: f32,
) -> Cow<'a, str> {
    if font.text_width(face, size, text) <= max_w {
        return Cow::Borrowed(text);
    }
    let ellipsis_w = font.text_width(face, size, "…");
    let mut out = String::with_capacity(text.len());
    let mut w = 0.0;
    for ch in text.chars() {
        let cw = font.glyph(face, ch).advance * size;
        if w + cw + ellipsis_w > max_w {
            break;
        }
        out.push(ch);
        w += cw;
    }
    let trimmed = out.trim_end().len();
    out.truncate(trimmed);
    out.push('…');
    Cow::Owned(out)
}

/// Breaks `text` into lines no wider than `max_w`, at spaces.
pub fn wrap_text(font: &FontAtlas, face: Face, size: f32, text: &str, max_w: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let candidate = if line.is_empty() {
            word.to_owned()
        } else {
            format!("{line} {word}")
        };
        if !line.is_empty() && font.text_width(face, size, &candidate) > max_w {
            lines.push(std::mem::take(&mut line));
            line = word.to_owned();
        } else {
            line = candidate;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Vertical offset that centres a line of `size` text in a box `h` high.
fn text_top(font: &FontAtlas, face: Face, size: f32, box_y: f32, box_h: f32) -> f32 {
    // Centre the cap height (about 0.71 em for Roboto) rather than the full
    // line box, which carries descender space below and looks low.
    let cap = 0.71 * size;
    let baseline = box_y + (box_h + cap) * 0.5;
    baseline - font.ascent(face) * size
}

/// Draws widgets with one theme into an [`Overlay`].
#[derive(Debug)]
pub struct Painter<'a> {
    /// The batch everything goes into.
    pub overlay: &'a mut Overlay,
    /// Sizes for this viewport.
    pub m: UiMetrics,
}

impl<'a> Painter<'a> {
    /// A painter for a `width` x `height` viewport.
    pub fn new(overlay: &'a mut Overlay, width: u32, height: u32) -> Self {
        Self {
            overlay,
            m: UiMetrics::new(width, height),
        }
    }

    /// Single-line text centred vertically in `r`, cut to fit its width.
    pub fn label(&mut self, r: Rect, face: Face, size: f32, color: Rgba8, text: &str) {
        let y = text_top(self.overlay.font(), face, size, r.y, r.h);
        let fitted = fit_text(self.overlay.font(), face, size, text, r.w).into_owned();
        self.overlay.text(r.x, y, face, size, color, &fitted);
    }

    /// Like [`Painter::label`] but right-aligned.
    pub fn label_right(&mut self, r: Rect, face: Face, size: f32, color: Rgba8, text: &str) {
        let y = text_top(self.overlay.font(), face, size, r.y, r.h);
        let fitted = fit_text(self.overlay.font(), face, size, text, r.w).into_owned();
        self.overlay
            .text_right(r.right(), y, face, size, color, &fitted);
    }

    /// Flat panel with a 1 px border.
    pub fn panel(&mut self, r: Rect) {
        self.overlay.rect(r.x, r.y, r.w, r.h, colors::PANEL);
        self.overlay
            .rect_outline(r.x, r.y, r.w, r.h, 1.0, colors::BORDER);
    }

    /// 1 px horizontal divider.
    pub fn divider(&mut self, x: f32, y: f32, w: f32) {
        self.overlay.rect(x, y.round(), w, 1.0, colors::DIVIDER);
    }

    /// 2 px focus outline just inside `r`.
    pub fn focus_ring(&mut self, r: Rect) {
        self.overlay
            .rect_outline(r.x, r.y, r.w, r.h, 2.0, colors::ACCENT);
    }

    /// A selectable list item: label, optional right-hand detail.
    pub fn list_item(&mut self, r: Rect, label: &str, detail: &str, state: WidgetState) {
        let u = self.m.unit;
        if state.focused {
            self.overlay.rect(r.x, r.y, r.w, r.h, colors::RAISED);
            let bar = if state.caution {
                colors::CAUTION
            } else {
                colors::ACCENT
            };
            self.overlay.rect(r.x, r.y, (u * 0.75).max(3.0), r.h, bar);
        }
        let (face, color) = if state.caution {
            (Face::UiMedium, colors::CAUTION)
        } else if state.focused {
            (Face::UiMedium, colors::TEXT)
        } else {
            (Face::Ui, colors::TEXT_DIM)
        };
        let inner = Rect::new(r.x + 4.0 * u, r.y, r.w - 8.0 * u, r.h);
        if detail.is_empty() {
            self.label(inner, face, self.m.body, color, label);
        } else {
            let label_w = (inner.w * 0.45).round();
            self.label(
                Rect::new(inner.x, inner.y, label_w - 2.0 * u, inner.h),
                face,
                self.m.body,
                color,
                label,
            );
            let detail_color = if state.caution {
                colors::CAUTION
            } else if state.focused {
                colors::TEXT
            } else {
                colors::TEXT_FAINT
            };
            self.label_right(
                Rect::new(inner.x + label_w, inner.y, inner.w - label_w, inner.h),
                Face::Ui,
                self.m.small,
                detail_color,
                detail,
            );
        }
    }

    /// A button: raised fill, centred label. The main action uses the accent.
    pub fn button(&mut self, r: Rect, label: &str, primary: bool, state: WidgetState) {
        let fill = if primary && state.focused {
            colors::ACCENT
        } else {
            colors::RAISED
        };
        self.overlay.rect(r.x, r.y, r.w, r.h, fill);
        if state.focused && !primary {
            self.focus_ring(r);
        } else if !state.focused {
            self.overlay
                .rect_outline(r.x, r.y, r.w, r.h, 1.0, colors::BORDER);
        }
        let text_color = if primary && state.focused {
            Rgba8([10, 18, 28, 255])
        } else if state.focused {
            colors::TEXT
        } else {
            colors::TEXT_DIM
        };
        let font = self.overlay.font();
        let tw = font
            .text_width(Face::UiMedium, self.m.body, label)
            .min(r.w - 2.0 * self.m.unit);
        let x = r.x + (r.w - tw) * 0.5;
        self.label(
            Rect::new(x, r.y, tw + 1.0, r.h),
            Face::UiMedium,
            self.m.body,
            text_color,
            label,
        );
    }

    /// A horizontal slider: track, filled part and a square handle, with the
    /// value text to its right. `fraction` is 0..=1.
    pub fn slider(&mut self, r: Rect, fraction: f32, value_text: &str, state: WidgetState) {
        let u = self.m.unit;
        let text_w = 12.0 * u;
        let track = Rect::new(
            r.x,
            r.y + r.h * 0.5 - 1.0,
            (r.w - text_w - 2.0 * u).max(u),
            2.0,
        );
        let f = fraction.clamp(0.0, 1.0);
        let fill = if state.focused {
            colors::ACCENT
        } else {
            colors::TEXT_FAINT
        };
        self.overlay
            .rect(track.x, track.y, track.w, track.h, colors::BORDER);
        self.overlay
            .rect(track.x, track.y, track.w * f, track.h, fill);
        let knob = (2.5 * u).round();
        let kx = (track.x + track.w * f - knob * 0.5).round();
        let ky = (r.y + (r.h - knob) * 0.5).round();
        self.overlay.rect(kx, ky, knob, knob, fill);
        let color = if state.focused {
            colors::TEXT
        } else {
            colors::TEXT_DIM
        };
        self.label_right(
            Rect::new(r.right() - text_w, r.y, text_w, r.h),
            Face::Mono,
            self.m.small,
            color,
            value_text,
        );
    }

    /// A row of tabs. The active one is underlined with the accent.
    pub fn tabs(&mut self, rects: &[Rect], labels: &[&str], active: usize) {
        for (i, (r, label)) in rects.iter().zip(labels).enumerate() {
            let on = i == active;
            let color = if on { colors::TEXT } else { colors::TEXT_FAINT };
            let face = if on { Face::UiMedium } else { Face::Ui };
            self.label(*r, face, self.m.heading * 0.9, color, label);
            if on {
                let w = self
                    .overlay
                    .text_width(face, self.m.heading * 0.9, label)
                    .min(r.w);
                self.overlay
                    .rect(r.x, r.bottom() - 2.0, w, 2.0, colors::ACCENT);
            }
        }
    }

    /// Key hints such as `[Enter] Launch  [Esc] Quit`, wrapped to `max_w`.
    /// Returns the height used.
    pub fn key_hints(&mut self, x: f32, y: f32, max_w: f32, hints: &[(String, String)]) -> f32 {
        let u = self.m.unit;
        let size = self.m.small;
        let cap_h = (size * 1.55).round();
        let line_h = cap_h + 2.0 * u;
        let (mut px, mut py) = (x, y);
        for (key, action) in hints {
            let font = self.overlay.font();
            let kw = font.text_width(Face::UiMedium, size, key) + 3.0 * u;
            let aw = font.text_width(Face::Ui, size, action);
            let total = kw + 2.0 * u + aw;
            if px > x && px + total > x + max_w {
                px = x;
                py += line_h;
            }
            self.overlay.rect(px, py, kw, cap_h, colors::RAISED);
            self.overlay
                .rect_outline(px, py, kw, cap_h, 1.0, colors::BORDER);
            self.label(
                Rect::new(px + 1.5 * u, py, kw - 3.0 * u + 1.0, cap_h),
                Face::UiMedium,
                size,
                colors::TEXT,
                key,
            );
            self.label(
                Rect::new(px + kw + 2.0 * u, py, aw + 1.0, cap_h),
                Face::Ui,
                size,
                colors::TEXT_DIM,
                action,
            );
            px += total + 5.0 * u;
        }
        py + cap_h - y
    }
}

/// Splits footer text such as `"Up/Down select | Enter launch"` into
/// `(key, action)` pairs at `|`, taking the first word as the key.
pub fn parse_hints(line: &str) -> Vec<(String, String)> {
    line.split('|')
        .filter_map(|part| {
            let part = part.trim();
            if part.is_empty() {
                return None;
            }
            let (key, action) = part.split_once(' ').unwrap_or((part, ""));
            Some((key.to_owned(), action.trim().to_owned()))
        })
        .collect()
}

/// True when a footer line is a list of key hints rather than a status
/// message.
fn is_hint_line(line: &str) -> bool {
    line.contains('|')
}

/// Where each part of a panel goes on screen.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PanelLayout {
    /// The panel itself.
    pub frame: Rect,
    /// Title and subtitle.
    pub header: Rect,
    /// Tab rectangles, one per section (tables only).
    pub tabs: Vec<Rect>,
    /// Index of the active tab.
    pub active_tab: usize,
    /// Read-only rows (reports): `(row index, rect)`.
    pub info: Vec<(usize, Rect)>,
    /// Visible selectable rows: `(row index, rect)`.
    pub rows: Vec<(usize, Rect)>,
    /// Description of the focused item (menus).
    pub detail: Rect,
    /// Status line and key hints.
    pub footer: Rect,
}

impl PanelLayout {
    /// Index of the selectable row under the point, if any.
    pub fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        self.rows
            .iter()
            .find(|(_, r)| r.contains(x, y))
            .map(|(i, _)| *i)
    }
}

/// Number of lines [`Painter::key_hints`] needs for `hints` in `max_w`.
fn hint_lines(font: &FontAtlas, m: &UiMetrics, max_w: f32, hints: &[(String, String)]) -> usize {
    let u = m.unit;
    let size = m.small;
    let mut lines = 1;
    let mut px = 0.0;
    for (key, action) in hints {
        let kw = font.text_width(Face::UiMedium, size, key) + 3.0 * u;
        let total = kw + 2.0 * u + font.text_width(Face::Ui, size, action);
        if px > 0.0 && px + total > max_w {
            lines += 1;
            px = 0.0;
        }
        px += total + 5.0 * u;
    }
    lines
}

fn footer_height(font: &FontAtlas, m: &UiMetrics, panel: &UiPanel, max_w: f32) -> f32 {
    let u = m.unit;
    let cap_h = (m.small * 1.55).round();
    let lines: usize = panel
        .footer
        .iter()
        .map(|l| {
            if is_hint_line(l) {
                hint_lines(font, m, max_w, &parse_hints(l))
            } else {
                1
            }
        })
        .sum::<usize>()
        .max(1);
    lines as f32 * (cap_h + 2.0 * u) + 2.0 * u
}

fn header_height(m: &UiMetrics, panel: &UiPanel) -> f32 {
    let sub = if panel.subtitle.is_empty() {
        0.0
    } else {
        m.body * 1.5
    };
    (m.title * 1.3 + sub).round()
}

/// First visible row so that `selected` stays in a window of `fit` rows.
fn scroll_window(count: usize, selected: usize, fit: usize) -> (usize, usize) {
    if count <= fit {
        return (0, count);
    }
    let start = selected.saturating_sub(fit / 2).min(count - fit);
    (start, start + fit)
}

fn section_of(panel: &UiPanel, row: usize) -> usize {
    panel
        .sections
        .iter()
        .rposition(|(first, _)| *first <= row)
        .unwrap_or(0)
}

fn section_range(panel: &UiPanel, section: usize) -> (usize, usize) {
    if panel.sections.is_empty() {
        return (0, panel.rows.len());
    }
    let start = panel.sections[section].0.min(panel.rows.len());
    let end = panel
        .sections
        .get(section + 1)
        .map_or(panel.rows.len(), |(first, _)| {
            (*first).min(panel.rows.len())
        });
    (start, end)
}

/// Lays out `panel` for a `width` x `height` viewport.
pub fn layout_panel(font: &FontAtlas, width: u32, height: u32, panel: &UiPanel) -> PanelLayout {
    let m = UiMetrics::new(width, height);
    let (w, h) = (width as f32, height as f32);
    let u = m.unit;
    let margin = (12.0 * u).min(w * 0.05).round();
    let pad = 6.0 * u;
    let selected = panel.rows.iter().position(|r| r.selected).unwrap_or(0);
    let header_h = header_height(&m, panel);

    match panel.kind {
        PanelKind::Menu => {
            // A column on the left, sized to its content and centred
            // vertically; the game shows on the right.
            let fw = (110.0 * u).min(w - 2.0 * margin).round();
            let inner_w = fw - 2.0 * pad;
            let footer_h = footer_height(font, &m, panel, inner_w);
            let detail_h = (m.body * 1.45 * 3.0 + 6.0 * u).round();
            let fixed = 2.0 * pad + header_h + 4.0 * u + detail_h + 4.0 * u + footer_h;
            let fit = (((h - 2.0 * margin - fixed) / m.row).floor() as usize).max(1);
            let (start, end) = scroll_window(panel.rows.len(), selected, fit);
            let fh = fixed + (end - start) as f32 * m.row;
            let frame = Rect::new(margin, ((h - fh) * 0.5).round().max(margin), fw, fh);
            let inner = frame.inset(pad);
            let header = Rect::new(inner.x, inner.y, inner.w, header_h);
            let rows_top = header.bottom() + 4.0 * u;
            let rows: Vec<(usize, Rect)> = (start..end)
                .enumerate()
                .map(|(k, i)| {
                    let y = rows_top + k as f32 * m.row;
                    (i, Rect::new(frame.x, y, frame.w, m.row))
                })
                .collect();
            let rows_bottom = rows_top + (end - start) as f32 * m.row;
            let detail = Rect::new(inner.x, rows_bottom + 4.0 * u, inner.w, detail_h);
            let footer = Rect::new(inner.x, inner.bottom() - footer_h, inner.w, footer_h);
            PanelLayout {
                frame,
                header,
                rows,
                detail,
                footer,
                ..PanelLayout::default()
            }
        }
        PanelKind::Table => {
            let fw = (260.0 * u).min(w - 2.0 * margin).round();
            let frame = Rect::new(((w - fw) * 0.5).round(), margin, fw, h - 2.0 * margin);
            let inner = frame.inset(pad);
            let footer_h = footer_height(font, &m, panel, inner.w);
            let header = Rect::new(inner.x, inner.y, inner.w, header_h);
            let mut y = header.bottom() + 2.0 * u;
            let active_tab = section_of(panel, selected);
            let mut tabs = Vec::new();
            if !panel.sections.is_empty() {
                let tab_h = (m.heading * 1.8).round();
                let mut x = inner.x;
                for (_, name) in &panel.sections {
                    let tw = font.text_width(Face::UiMedium, m.heading * 0.9, name);
                    tabs.push(Rect::new(x, y, tw + 1.0, tab_h));
                    x += tw + 8.0 * u;
                }
                y += tab_h + 3.0 * u;
            }
            let (s0, s1) = section_range(panel, active_tab);
            let rows_space = (inner.bottom() - footer_h - 3.0 * u - y).max(m.table_row);
            let fit = ((rows_space / m.table_row).floor() as usize).max(1);
            let (a, b) = scroll_window(s1 - s0, selected.saturating_sub(s0), fit);
            let rows = (a..b)
                .enumerate()
                .map(|(k, i)| {
                    let ry = y + k as f32 * m.table_row;
                    (
                        s0 + i,
                        Rect::new(inner.x - 2.0 * u, ry, inner.w + 4.0 * u, m.table_row),
                    )
                })
                .collect();
            let footer = Rect::new(inner.x, inner.bottom() - footer_h, inner.w, footer_h);
            PanelLayout {
                frame,
                header,
                tabs,
                active_tab,
                rows,
                footer,
                ..PanelLayout::default()
            }
        }
        PanelKind::Report { info_rows } => {
            let info_rows = info_rows.min(panel.rows.len());
            let fw = (170.0 * u).min(w - 2.0 * margin).round();
            let actions = panel.rows.len() - info_rows;
            let button_h = (11.0 * u).round();
            let footer_h = footer_height(font, &m, panel, fw - 2.0 * pad);
            let content_h = header_h
                + 4.0 * u
                + info_rows as f32 * m.table_row
                + 6.0 * u
                + actions as f32 * (button_h + 2.0 * u)
                + 2.0 * u
                + footer_h;
            let fh = (content_h + 2.0 * pad).min(h - 2.0 * margin);
            let frame = Rect::new(((w - fw) * 0.5).round(), ((h - fh) * 0.5).round(), fw, fh);
            let inner = frame.inset(pad);
            let header = Rect::new(inner.x, inner.y, inner.w, header_h);
            let mut y = header.bottom() + 4.0 * u;
            let info = (0..info_rows)
                .map(|i| {
                    let r = Rect::new(inner.x, y, inner.w, m.table_row);
                    y += m.table_row;
                    (i, r)
                })
                .collect();
            y += 6.0 * u;
            let rows = (info_rows..panel.rows.len())
                .map(|i| {
                    let r = Rect::new(inner.x, y, inner.w, button_h);
                    y += button_h + 2.0 * u;
                    (i, r)
                })
                .collect();
            let footer = Rect::new(inner.x, inner.bottom() - footer_h, inner.w, footer_h);
            PanelLayout {
                frame,
                header,
                info,
                rows,
                footer,
                ..PanelLayout::default()
            }
        }
    }
}

/// Draws a modal panel: menus, controls, debrief.
pub fn draw_panel(p: &mut Painter<'_>, width: u32, height: u32, panel: &UiPanel) {
    let (w, h) = (width as f32, height as f32);
    let layout = layout_panel(p.overlay.font(), width, height, panel);
    let m = p.m;
    let u = m.unit;
    if panel.dim_background {
        p.overlay.rect(0.0, 0.0, w, h, colors::SCRIM);
    }
    p.panel(layout.frame);

    // Header: title, optional status bar for reports, subtitle.
    let hdr = layout.header;
    let mut title_x = hdr.x;
    if let PanelKind::Report { .. } = panel.kind {
        let failed = panel.rows.first().is_some_and(|r| r.accent);
        let bar = if failed {
            colors::DANGER
        } else {
            colors::SUCCESS
        };
        p.overlay
            .rect(hdr.x, hdr.y + 1.5 * u, u, m.title * 0.95, bar);
        title_x += 4.0 * u;
    }
    p.label(
        Rect::new(title_x, hdr.y, hdr.right() - title_x, m.title * 1.25),
        Face::UiMedium,
        m.title,
        colors::TEXT,
        &panel.title,
    );
    if !panel.subtitle.is_empty() {
        p.label(
            Rect::new(hdr.x, hdr.y + m.title * 1.25, hdr.w, m.body * 1.4),
            Face::Ui,
            m.body,
            colors::TEXT_DIM,
            &panel.subtitle,
        );
    }
    p.divider(layout.frame.x, hdr.bottom() + 2.0 * u, layout.frame.w);

    if !layout.tabs.is_empty() {
        let labels: Vec<&str> = panel.sections.iter().map(|(_, n)| n.as_str()).collect();
        p.tabs(&layout.tabs, &labels, layout.active_tab);
    }

    for (i, r) in &layout.info {
        let row = &panel.rows[*i];
        let color = if row.accent {
            colors::DANGER
        } else {
            colors::TEXT
        };
        let half = (r.w * 0.42).round();
        p.label(
            Rect::new(r.x, r.y, half - 2.0 * u, r.h),
            Face::Ui,
            m.body,
            colors::TEXT_DIM,
            &row.label,
        );
        p.label_right(
            Rect::new(r.x + half, r.y, r.w - half, r.h),
            Face::Ui,
            m.body,
            color,
            &row.value,
        );
        if *i + 1 < layout.info.len() {
            p.divider(r.x, r.bottom() - 1.0, r.w);
        }
    }

    for (i, r) in &layout.rows {
        let row = &panel.rows[*i];
        let state = WidgetState {
            focused: row.selected,
            caution: row.accent,
        };
        match panel.kind {
            PanelKind::Menu => p.list_item(*r, &row.label, "", state),
            PanelKind::Report { .. } => p.button(*r, &row.label, *i == layout.rows[0].0, state),
            PanelKind::Table => draw_table_row(p, *r, row, state),
        }
    }

    // Menus describe the focused item below the list.
    if panel.kind == PanelKind::Menu
        && let Some(row) = panel.rows.iter().find(|r| r.selected)
        && !row.value.is_empty()
    {
        let d = layout.detail;
        p.divider(layout.frame.x, d.y, layout.frame.w);
        let lines = wrap_text(p.overlay.font(), Face::Ui, m.body, &row.value, d.w);
        let line_h = (m.body * 1.45).round();
        for (k, line) in lines.iter().take(3).enumerate() {
            p.label(
                Rect::new(d.x, d.y + 3.0 * u + k as f32 * line_h, d.w, line_h),
                Face::Ui,
                m.body,
                colors::TEXT_DIM,
                line,
            );
        }
    }

    // Footer: status messages and key hints.
    let f = layout.footer;
    p.divider(layout.frame.x, f.y, layout.frame.w);
    let mut y = f.y + 3.0 * u;
    for line in &panel.footer {
        if is_hint_line(line) {
            let used = p.key_hints(f.x, y, f.w, &parse_hints(line));
            y += used + 2.0 * u;
        } else {
            let caution = panel.rows.iter().any(|r| r.accent);
            let color = if caution {
                colors::CAUTION
            } else {
                colors::TEXT_DIM
            };
            let lh = (m.small * 1.55).round();
            p.label(Rect::new(f.x, y, f.w, lh), Face::Ui, m.small, color, line);
            y += lh + 2.0 * u;
        }
    }
}

fn draw_table_row(p: &mut Painter<'_>, r: Rect, row: &UiRow, state: WidgetState) {
    let m = p.m;
    let u = m.unit;
    if state.focused {
        p.overlay.rect(r.x, r.y, r.w, r.h, colors::RAISED);
        let bar = if state.caution {
            colors::CAUTION
        } else {
            colors::ACCENT
        };
        p.overlay.rect(r.x, r.y, (u * 0.75).max(3.0), r.h, bar);
    }
    let label_w = (r.w * 0.28).round();
    let (face, color) = if state.caution {
        (Face::UiMedium, colors::CAUTION)
    } else if state.focused {
        (Face::UiMedium, colors::TEXT)
    } else {
        (Face::Ui, colors::TEXT_DIM)
    };
    p.label(
        Rect::new(r.x + 3.0 * u, r.y, label_w - 4.0 * u, r.h),
        face,
        m.body,
        color,
        &row.label,
    );
    let slider_w = if row.slider.is_some() {
        (r.w * 0.24).round()
    } else {
        0.0
    };
    let value_rect = Rect::new(r.x + label_w, r.y, r.w - label_w - slider_w - 3.0 * u, r.h);
    let value_color = if state.caution {
        colors::CAUTION
    } else if state.focused {
        colors::TEXT
    } else {
        colors::TEXT_DIM
    };
    p.label(value_rect, Face::Ui, m.small, value_color, &row.value);
    if let Some(s) = &row.slider {
        let sr = Rect::new(r.right() - slider_w - 2.0 * u, r.y, slider_w, r.h);
        p.slider(sr, s.fraction(), &s.text, state);
    }
}

/// Draws the in-flight objective banner, top left.
pub fn draw_banner(p: &mut Painter<'_>, width: u32, banner: &UiBanner) {
    let m = p.m;
    let u = m.unit;
    let w = width as f32;
    let bw = (150.0 * u).min(w - 8.0 * u).round();
    let line_h = (m.body * 1.45).round();
    let bh = (m.heading * 1.5 + banner.lines.len() as f32 * line_h + 4.0 * u).round();
    // Top left: the HUD owns the top centre (heading) and both sides of
    // the middle.
    let bw = bw.min(110.0 * u);
    let r = Rect::new((6.0 * u).round(), (6.0 * u).round(), bw, bh);
    p.panel(r);
    let bar = if banner.accent {
        colors::CAUTION
    } else {
        colors::ACCENT
    };
    p.overlay.rect(r.x, r.y, (u * 0.75).max(3.0), r.h, bar);
    let inner = Rect::new(r.x + 5.0 * u, r.y + 2.0 * u, r.w - 8.0 * u, r.h - 4.0 * u);
    p.label(
        Rect::new(inner.x, inner.y, inner.w, m.heading * 1.5),
        Face::UiMedium,
        m.heading,
        colors::TEXT,
        &banner.header,
    );
    for (k, line) in banner.lines.iter().enumerate() {
        p.label(
            Rect::new(
                inner.x,
                inner.y + m.heading * 1.5 + k as f32 * line_h,
                inner.w,
                line_h,
            ),
            Face::Ui,
            m.body,
            colors::TEXT_DIM,
            line,
        );
    }
}

/// Draws a one-line notice at the top right, sized to its text.
pub fn draw_toast(p: &mut Painter<'_>, width: u32, text: &str) {
    let m = p.m;
    let u = m.unit;
    let pad = 4.0 * u;
    let text_w = p.overlay.text_width(Face::Ui, m.body, text).min(90.0 * u);
    let w = (text_w + 2.0 * pad).ceil();
    let h = (m.body * 1.45 + 3.0 * u).round();
    let x = (width as f32 - 6.0 * u - w).round();
    let r = Rect::new(x, (6.0 * u).round(), w, h);
    p.panel(r);
    p.label(
        Rect::new(r.x + pad, r.y, text_w + 1.0, h),
        Face::Ui,
        m.body,
        colors::TEXT,
        text,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_overlay::{UiPanel, UiRow, UiSlider};

    fn font() -> FontAtlas {
        FontAtlas::load().expect("embedded atlas decodes")
    }

    fn rows(n: usize, selected: usize) -> Vec<UiRow> {
        (0..n)
            .map(|i| UiRow {
                label: format!("Item {i}"),
                value: "A longer description of what this item does".to_owned(),
                selected: i == selected,
                ..UiRow::default()
            })
            .collect()
    }

    fn panel(kind: PanelKind, n: usize, selected: usize) -> UiPanel {
        UiPanel {
            title: "Sortie".to_owned(),
            subtitle: "F-16C Block 50".to_owned(),
            rows: rows(n, selected),
            footer: vec!["Up/Down Select | Enter Launch | Esc Quit".to_owned()],
            dim_background: false,
            kind,
            sections: Vec::new(),
        }
    }

    const VIEWPORTS: [(u32, u32); 4] = [(1280, 720), (1280, 800), (1920, 1080), (3840, 2160)];

    #[test]
    fn every_layout_fits_its_viewport_and_rows_do_not_overlap() {
        let f = font();
        // Reports are short by design (debrief: 5 facts, 3 actions); menus
        // and tables scroll.
        let cases = [
            (PanelKind::Menu, 3),
            (PanelKind::Menu, 8),
            (PanelKind::Menu, 29),
            (PanelKind::Table, 3),
            (PanelKind::Table, 29),
            (PanelKind::Report { info_rows: 0 }, 3),
            (PanelKind::Report { info_rows: 5 }, 8),
        ];
        for (kind, n) in cases {
            for (w, h) in VIEWPORTS {
                {
                    let p = panel(kind, n, n - 1);
                    let l = layout_panel(&f, w, h, &p);
                    let screen = Rect::new(0.0, 0.0, w as f32, h as f32);
                    assert!(screen.encloses(&l.frame), "{kind:?} {w}x{h} n={n}");
                    for (_, r) in l.rows.iter().chain(&l.info) {
                        assert!(l.frame.encloses(r), "{kind:?} {w}x{h} n={n} row {r:?}");
                        assert!(r.bottom() <= l.footer.y + 0.5, "{kind:?} {w}x{h} n={n}");
                    }
                    for pair in l.rows.windows(2) {
                        assert!(pair[0].1.bottom() <= pair[1].1.y + 0.01);
                    }
                    // The selected row is always visible.
                    assert!(
                        l.rows.iter().any(|(i, _)| *i == n - 1),
                        "{kind:?} {w}x{h} n={n}"
                    );
                }
            }
        }
    }

    #[test]
    fn row_at_finds_the_row_under_the_mouse() {
        let f = font();
        let p = panel(PanelKind::Menu, 5, 0);
        let l = layout_panel(&f, 1280, 720, &p);
        let (i, r) = l.rows[3];
        assert_eq!(l.row_at(r.x + 5.0, r.y + r.h * 0.5), Some(i));
        assert_eq!(l.row_at(1270.0, 700.0), None);
    }

    #[test]
    fn table_sections_show_only_the_focused_tab() {
        let f = font();
        let mut p = panel(PanelKind::Table, 12, 9);
        p.sections = vec![(0, "Axes".to_owned()), (8, "Actions".to_owned())];
        let l = layout_panel(&f, 1280, 720, &p);
        assert_eq!(l.tabs.len(), 2);
        assert_eq!(l.active_tab, 1);
        assert!(l.rows.iter().all(|(i, _)| (8..12).contains(i)));
    }

    #[test]
    fn scaled_sizes_grow_with_the_viewport() {
        let a = UiMetrics::new(1280, 720);
        let b = UiMetrics::new(3840, 2160);
        assert_eq!(a.body, 16.0);
        assert_eq!(b.body, 48.0);
        assert_eq!(UiMetrics::new(1280, 800).body, 16.0);
    }

    #[test]
    fn fit_text_adds_an_ellipsis_only_when_needed() {
        let f = font();
        assert_eq!(fit_text(&f, Face::Ui, 16.0, "Short", 200.0), "Short");
        let cut = fit_text(&f, Face::Ui, 16.0, "A very long line of menu text", 80.0);
        assert!(cut.ends_with('…'));
        assert!(f.text_width(Face::Ui, 16.0, &cut) <= 80.0);
    }

    #[test]
    fn wrap_text_respects_width_and_keeps_every_word() {
        let f = font();
        let text = "Take off from runway 34, fly through the north gate, return and land";
        let lines = wrap_text(&f, Face::Ui, 16.0, text, 200.0);
        assert!(lines.len() > 1);
        for l in &lines {
            assert!(f.text_width(Face::Ui, 16.0, l) <= 200.0, "{l}");
        }
        assert_eq!(lines.join(" "), text);
    }

    #[test]
    fn hints_split_into_key_and_action() {
        let h = parse_hints("Up/Down Select | Enter Launch | F2 Controls");
        assert_eq!(h[0], ("Up/Down".to_owned(), "Select".to_owned()));
        assert_eq!(h[2], ("F2".to_owned(), "Controls".to_owned()));
    }

    #[test]
    fn slider_fraction_is_clamped() {
        let s = UiSlider {
            text: "6%".to_owned(),
            permille: 1200,
        };
        assert_eq!(s.fraction(), 1.0);
    }
}
