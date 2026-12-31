//! The menu theme: "chart and kneeboard".
//!
//! Printed cards on a drawing or chart: flat paper, ink rules, square
//! corners, B612 text. Magenta marks the main action and the player's route,
//! as on aeronautical charts; the focused row is inverted. No glow, shadow,
//! gradient or animation. See `DESIGN.md`.
//!
//! Layout is a pure function ([`layout_page`]) used by both drawing and
//! mouse hit-testing, so the mouse hits exactly what is on screen.

mod layout;
mod page;
#[cfg(test)]
mod tests;
mod widgets;

use std::borrow::Cow;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::color::Rgba8;
use crate::font::{Face, FontAtlas};
use crate::overlay::Overlay;

pub use layout::{Hit, PICTURE_SHAPE, PageLayout, layout_page};
pub use page::draw_page;
pub use widgets::{
    banner_rect, draw_banner, draw_control, draw_fps, draw_letterbox, draw_sheet, draw_toast,
    draw_touch, sheet_edge,
};

/// Colours of one card style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    /// Card surface.
    pub paper: Rgba8,
    /// Text, borders and the focused row.
    pub ink: Rgba8,
    /// Secondary text.
    pub dim: Rgba8,
    /// Hairlines between rows.
    pub rule: Rgba8,
    /// Main action and the player's route.
    pub accent: Rgba8,
    /// Text on `accent`.
    pub on_accent: Rgba8,
    /// Warnings and "waiting for a key".
    pub caution: Rgba8,
    /// Behind a card that covers the flight.
    pub scrim: Rgba8,
}

impl Theme {
    /// Light cards.
    pub const DAY: Self = Self {
        paper: Rgba8([221, 227, 218, 255]),
        ink: Rgba8([27, 36, 32, 255]),
        dim: Rgba8([74, 86, 80, 255]),
        rule: Rgba8([172, 182, 171, 255]),
        accent: Rgba8([163, 38, 94, 255]),
        on_accent: Rgba8([255, 255, 255, 255]),
        caution: Rgba8([146, 62, 0, 255]),
        scrim: Rgba8([14, 20, 18, 120]),
    };

    /// Dark cards for playing in a dark room.
    pub const NIGHT: Self = Self {
        paper: Rgba8([26, 33, 30, 255]),
        ink: Rgba8([213, 220, 210, 255]),
        dim: Rgba8([154, 166, 157, 255]),
        rule: Rgba8([62, 73, 67, 255]),
        accent: Rgba8([226, 118, 164, 255]),
        on_accent: Rgba8([26, 33, 30, 255]),
        caution: Rgba8([230, 160, 84, 255]),
        scrim: Rgba8([4, 6, 5, 150]),
    };

    /// Night or day cards.
    pub fn new(night: bool) -> Self {
        if night { Self::NIGHT } else { Self::DAY }
    }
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

/// Sizes for one viewport: designed at 1280 x 720 and scaled by the smaller
/// axis ratio, so 720p, the Steam Deck's 1280 x 800 and 4K share a layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiMetrics {
    /// Scale relative to 1280 x 720.
    pub scale: f32,
    /// Spacing unit (4 px at scale 1).
    pub unit: f32,
    /// Body text size in pixels per em.
    pub body: f32,
    /// Captions, hints and figures.
    pub small: f32,
    /// Card headings in flight.
    pub heading: f32,
    /// Page titles.
    pub title: f32,
    /// Height of a selectable row.
    pub row: f32,
    /// Height of a read-only row.
    pub fact: f32,
    /// Hairline width.
    pub line: f32,
}

/// Pixels per inch of a screen worked with the fingers, 0 for any other.
static TOUCH_DPI: AtomicU32 = AtomicU32::new(0);

/// Makes everything drawn over the picture large enough for the fingers and
/// for a small screen with `dpi` pixels to the inch.
pub fn set_touch_screen(dpi: f32) {
    TOUCH_DPI.store(dpi.round() as u32, Ordering::Relaxed);
}

/// The dots per inch given to [`set_touch_screen`].
pub(crate) fn touch_dpi() -> Option<f32> {
    let dpi = TOUCH_DPI.load(Ordering::Relaxed);
    (dpi > 0).then_some(dpi as f32)
}

/// Scale of the flight symbology on a screen `height` pixels high.
pub(crate) fn hud_scale(height: f32, touch_dpi: Option<f32>) -> f32 {
    let scale = (height / 720.0).clamp(0.75, 4.0);
    touch_dpi.map_or(scale, |dpi| {
        scale.max((dpi / 160.0 * 0.75).min(height / 560.0))
    })
}

impl UiMetrics {
    /// Metrics for a `width` x `height` viewport.
    pub fn new(width: u32, height: u32) -> Self {
        Self::sized(width, height, touch_dpi())
    }

    fn sized(width: u32, height: u32, touch_dpi: Option<f32>) -> Self {
        let (w, h) = (width as f32, height as f32);
        let mut scale = (w / 1280.0).min(h / 720.0).clamp(0.75, 4.0);
        let mut row = 37.0;
        if let Some(dpi) = touch_dpi {
            // A phone is small and near: its text goes by the inch, as far as
            // a page still fits.
            scale = scale.max((dpi / 160.0 * 0.85).min(h / 470.0).min(w / 840.0));
            row = 45.0;
        }
        let px = |v: f32| (v * scale).round();
        Self {
            scale,
            unit: 4.0 * scale,
            body: px(15.0),
            small: px(13.0),
            heading: px(17.0),
            title: px(24.0),
            row: px(row),
            fact: px(29.0),
            line: scale.round().max(1.0),
        }
    }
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
    // Centre the cap height (about 0.73 em in B612), not the line box, which
    // carries descender space below and looks low.
    let baseline = box_y + (box_h + 0.73 * size) * 0.5;
    baseline - font.ascent(face) * size
}

/// Draws with one theme into an [`Overlay`].
#[derive(Debug)]
pub struct Painter<'a> {
    /// The batch everything goes into.
    pub overlay: &'a mut Overlay,
    /// Sizes for this viewport.
    pub m: UiMetrics,
    /// Card colours.
    pub t: Theme,
}

impl<'a> Painter<'a> {
    /// A painter for a `width` x `height` viewport.
    pub fn new(overlay: &'a mut Overlay, width: u32, height: u32, night: bool) -> Self {
        Self {
            overlay,
            m: UiMetrics::new(width, height),
            t: Theme::new(night),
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

    /// A card: paper with an ink border.
    pub fn card(&mut self, r: Rect) {
        self.overlay.rect(r.x, r.y, r.w, r.h, self.t.paper);
        self.overlay
            .rect_outline(r.x, r.y, r.w, r.h, self.m.line, self.t.ink);
    }

    /// Horizontal hairline between rows.
    pub fn rule(&mut self, x: f32, y: f32, w: f32) {
        self.overlay.rect(x, y.round(), w, self.m.line, self.t.rule);
    }

    /// Heavier line under a header.
    pub fn ink_rule(&mut self, x: f32, y: f32, w: f32) {
        self.overlay.rect(x, y.round(), w, self.m.line, self.t.ink);
    }

    /// Key hints such as `Enter Open   Esc Back`, wrapped to `max_w`: the key
    /// in bold, what it does beside it. Returns the height used.
    pub fn key_hints(&mut self, x: f32, y: f32, max_w: f32, hints: &[(String, String)]) -> f32 {
        let (rows, line_h) = hint_rows(self.overlay.font(), &self.m, max_w, hints);
        let size = self.m.small;
        for (i, dx, row) in rows.iter().copied() {
            let (key, action) = &hints[i];
            let font = self.overlay.font();
            let kw = font.text_width(Face::UiMedium, size, key);
            let aw = font.text_width(Face::Ui, size, action);
            let ly = y + row as f32 * line_h;
            let (ink, dim) = (self.t.ink, self.t.dim);
            self.label(
                Rect::new(x + dx, ly, kw + 1.0, line_h),
                Face::UiMedium,
                size,
                ink,
                key,
            );
            self.label(
                Rect::new(x + dx + kw + 1.25 * self.m.unit, ly, aw + 1.0, line_h),
                Face::Ui,
                size,
                dim,
                action,
            );
        }
        rows.last().map_or(0.0, |r| (r.2 + 1) as f32 * line_h)
    }
}

/// Places key hints: `(hint index, x offset, line)` and the line height.
fn hint_rows(
    font: &FontAtlas,
    m: &UiMetrics,
    max_w: f32,
    hints: &[(String, String)],
) -> (Vec<(usize, f32, usize)>, f32) {
    let u = m.unit;
    let (mut px, mut line) = (0.0_f32, 0);
    let mut out = Vec::with_capacity(hints.len());
    for (i, (key, action)) in hints.iter().enumerate() {
        let w = font.text_width(Face::UiMedium, m.small, key)
            + 1.25 * u
            + font.text_width(Face::Ui, m.small, action);
        if px > 0.0 && px + w > max_w {
            px = 0.0;
            line += 1;
        }
        out.push((i, px, line));
        px += w + 4.0 * u;
    }
    (out, (m.small * 1.6).round())
}
