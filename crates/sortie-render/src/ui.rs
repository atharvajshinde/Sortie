//! The menu theme: "chart and kneeboard".
//!
//! Printed cards on a drawing or chart: flat paper, ink rules, square
//! corners, B612 text. Magenta marks the main action and the player's route,
//! as on aeronautical charts; the focused row is inverted. No glow, shadow,
//! gradient or animation. See `DESIGN.md`.
//!
//! Layout is a pure function ([`layout_page`]) used by both drawing and
//! mouse hit-testing, so the mouse hits exactly what is on screen.

use std::borrow::Cow;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::color::Rgba8;
use crate::font::{Face, FontAtlas};
use crate::overlay::Overlay;
use crate::ui_overlay::{
    ControlTag, Letterbox, Place, Sheet, SheetMark, TouchPanel, UiBanner, UiItem, UiPage,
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

/// What a point on a page belongs to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hit {
    /// A selectable item.
    Item(usize),
    /// A slider's track, with the position along it, 0 to 1.
    Track(usize, f32),
    /// The path line: go back one page.
    Back,
    /// The pager: show the items after the visible ones, from this one.
    Pager(usize),
    /// The card itself.
    Card,
}

/// Where each part of a page goes on screen.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PageLayout {
    pub card: Rect,
    /// Path line above the title; empty on a top page.
    pub path: Rect,
    pub title: Rect,
    /// Visible items: `(item index, rect)`.
    pub rows: Vec<(usize, Rect)>,
    /// "Page 1 of 3", when the items do not fit: `(rect, page, pages)`.
    pub pager: Option<(Rect, usize, usize)>,
    /// First item of the following page (wraps to the first).
    pub next_first: usize,
    /// Help text for the focused item.
    pub help: Rect,
    pub keys: Rect,
    /// The part of the card that a scrolled list shows through.
    pub window: Option<Rect>,
    /// How far the list can scroll and how far it is, pixels.
    pub scroll: [f32; 2],
    /// Top and bottom of the item with the cursor, from the top of the list.
    pub focus_span: [f32; 2],
    tracks: Vec<(usize, Rect)>,
    /// How far beside a track still counts as its end.
    reach: f32,
}

impl PageLayout {
    /// What is under the point, if it is on the card.
    pub fn hit(&self, page: &UiPage, x: f32, y: f32) -> Option<Hit> {
        if !self.card.contains(x, y) {
            return None;
        }
        if !page.path.is_empty() && y < self.title.bottom() {
            return Some(Hit::Back);
        }
        if let Some((r, ..)) = &self.pager
            && r.contains(x, y)
        {
            return Some(Hit::Pager(self.next_first));
        }
        if self.window.is_some_and(|w| !w.contains(x, y)) {
            return Some(Hit::Card);
        }
        for (i, r) in &self.tracks {
            // Half a knob either side, so both ends are easy to reach.
            let reach = self.reach;
            if y >= r.y && y < r.bottom() && x >= r.x - reach && x < r.right() + reach {
                return Some(Hit::Track(*i, ((x - r.x) / r.w).clamp(0.0, 1.0)));
            }
        }
        let row = self.rows.iter().find(|(_, r)| r.contains(x, y));
        Some(match row {
            Some((i, _)) if page.items[*i].selectable() => Hit::Item(*i),
            _ => Hit::Card,
        })
    }

    /// Position along slider `item`'s track at `x`, for dragging.
    pub fn track_fraction(&self, item: usize, x: f32) -> Option<f32> {
        let (_, r) = self.tracks.iter().find(|(i, _)| *i == item)?;
        Some(((x - r.x) / r.w).clamp(0.0, 1.0))
    }
}

/// Colours of the controls for the fingers, over any picture.
const TOUCH_INK: Rgba8 = Rgba8([240, 243, 238, 235]);
const TOUCH_LINE: Rgba8 = Rgba8([240, 243, 238, 130]);
const TOUCH_FILL: Rgba8 = Rgba8([240, 243, 238, 60]);
const TOUCH_GLASS: Rgba8 = Rgba8([8, 14, 18, 105]);

/// Face of read-only values, which are measured before they are drawn.
const FACT_FACE: Face = Face::Ui;

/// Share of a row's width that its label may use when a value follows.
const LABEL_SHARE: f32 = 0.46;

/// Height of a picture over its width, on a page with several and on its own.
const COVER_SHAPE: f32 = 0.24;
const COMPARE_SHAPE: f32 = 0.42;
/// Height over width of the files in `data/pictures/`.
pub const PICTURE_SHAPE: f32 = COMPARE_SHAPE;

fn item_height(font: &FontAtlas, m: &UiMetrics, inner_w: f32, item: &UiItem) -> f32 {
    match item {
        UiItem::Heading(_) => (m.row * 0.95).round(),
        UiItem::Fact { .. } => m.fact,
        UiItem::Text(t) => {
            let lines = wrap_text(font, Face::Ui, m.body, t, inner_w).len().max(1);
            (lines as f32 * line_height(m) + 3.0 * m.unit).round()
        }
        UiItem::Action { primary: true, .. } => m.row + 4.0 * m.unit,
        UiItem::Cover { .. } => (inner_w * COVER_SHAPE).round() + 2.0 * m.unit + m.row,
        UiItem::Compare { .. } => (inner_w * COMPARE_SHAPE).round() + 2.0 * m.unit + m.row,
        _ => m.row,
    }
}

fn line_height(m: &UiMetrics) -> f32 {
    (m.body * 1.45).round()
}

/// Splits items of the given heights into runs that fit `space`. A heading is
/// never left alone at the end of a run.
fn paginate(items: &[UiItem], heights: &[f32], space: f32) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let (mut start, mut used) = (0, 0.0);
    for i in 0..items.len() {
        if used + heights[i] > space + 0.01 && i > start {
            let mut end = i;
            while end > start + 1 && matches!(items[end - 1], UiItem::Heading(_)) {
                end -= 1;
            }
            out.push((start, end));
            start = end;
            used = heights[start..i].iter().sum();
        }
        used += heights[i];
    }
    out.push((start, items.len()));
    out
}

/// Lays out `page` for a `width` x `height` viewport.
pub fn layout_page(font: &FontAtlas, width: u32, height: u32, page: &UiPage) -> PageLayout {
    let m = UiMetrics::new(width, height);
    let u = m.unit;
    let (w, h) = (width as f32, height as f32);
    let margin = (8.0 * u).round();
    let pad = (4.5 * u).round();
    let card_w = match page.place {
        Place::Left => 88.0 * u,
        Place::Wide => 158.0 * u,
        Place::Centre => 116.0 * u,
    }
    .min(w - 2.0 * margin)
    .round();
    let inner_w = card_w - 2.0 * pad;

    let path_h = if page.path.is_empty() {
        0.0
    } else {
        (m.small * 1.7).round()
    };
    let title_h = (m.title * 1.45).round();
    let header_h = (3.0 * u + path_h + title_h + 2.5 * u).round();
    // Room for the longest help on this page would need every item's text;
    // two lines hold every one written so far, and longer text is cut.
    let help_h = if page.help.is_empty() {
        0.0
    } else {
        (2.0 * line_height(&m) + 4.0 * u).round()
    };
    let (hints, hint_h) = hint_rows(font, &m, inner_w, &page.keys);
    let keys_h = hints
        .last()
        .map_or(0.0, |r| ((r.2 + 1) as f32 * hint_h + 3.0 * u).round());
    let pager_h = m.fact;

    let heights: Vec<f32> = page
        .items
        .iter()
        .map(|i| item_height(font, &m, inner_w, i))
        .collect();
    let total: f32 = heights.iter().sum();
    let fixed = header_h + help_h + keys_h;
    let max_h = h - 2.0 * margin;
    let card_h = match page.place {
        Place::Left | Place::Wide => max_h,
        Place::Centre => (fixed + total).min(max_h),
    }
    .round();
    let card = match page.place {
        Place::Centre => Rect::new(
            ((w - card_w) * 0.5).round(),
            ((h - card_h) * 0.5).round(),
            card_w,
            card_h,
        ),
        Place::Left | Place::Wide => Rect::new(margin, margin, card_w, card_h),
    };

    let space = card_h - fixed;
    let overflow = (total - space).max(0.0);
    let scroll = page
        .scroll
        .filter(|_| overflow > 0.01)
        .map(|s| s.clamp(0.0, overflow).round());
    let runs = if total <= space + 0.01 || scroll.is_some() {
        vec![(0, page.items.len())]
    } else {
        paginate(&page.items, &heights, space - pager_h)
    };
    let current = runs
        .iter()
        .position(|&(a, b)| (a..b).contains(&page.focus))
        .unwrap_or(0);
    let (start, end) = runs[current];
    let window = scroll.map(|_| Rect::new(card.x, card.y + header_h, card.w, space));
    let mut y = card.y + header_h - scroll.unwrap_or(0.0);
    let mut rows = Vec::with_capacity(end - start);
    let mut tracks = Vec::new();
    for (i, &height) in heights.iter().enumerate().take(end).skip(start) {
        let r = Rect::new(card.x, y, card.w, height);
        if window.is_some_and(|w| r.bottom() <= w.y || r.y >= w.bottom()) {
            y += height;
            continue;
        }
        match page.items[i] {
            UiItem::Slider { .. } => tracks.push((i, track_rect(&m, r))),
            UiItem::Compare { .. } => tracks.push((i, picture_rect(&m, r))),
            _ => {}
        }
        rows.push((i, r));
        y += height;
    }
    let above: f32 = heights.iter().take(page.focus).sum();
    let focused = heights.get(page.focus).copied().unwrap_or(0.0);
    let keys = Rect::new(card.x + pad, card.bottom() - keys_h, inner_w, keys_h);
    let help = Rect::new(card.x + pad, keys.y - help_h, inner_w, help_h);
    PageLayout {
        card,
        path: Rect::new(card.x + pad, card.y + 3.0 * u, inner_w, path_h),
        title: Rect::new(card.x + pad, card.y + 3.0 * u + path_h, inner_w, title_h),
        rows,
        pager: (runs.len() > 1).then(|| {
            (
                Rect::new(card.x, help.y - pager_h, card.w, pager_h),
                current + 1,
                runs.len(),
            )
        }),
        next_first: runs[(current + 1) % runs.len()].0,
        help,
        keys,
        window,
        scroll: [overflow, scroll.unwrap_or(0.0)],
        focus_span: [above, above + focused],
        tracks,
        reach: m.row * 0.5,
    }
}

/// The picture over the label of a row that has one.
fn picture_rect(m: &UiMetrics, r: Rect) -> Rect {
    let pad = (4.5 * m.unit).round();
    let top = (2.0 * m.unit).round();
    Rect::new(
        r.x + pad,
        r.y + top,
        r.w - 2.0 * pad,
        (r.h - m.row - top).max(0.0),
    )
}

/// The track of a slider in row `r`, between its label and its figure.
fn track_rect(m: &UiMetrics, r: Rect) -> Rect {
    let u = m.unit;
    let pad = 4.5 * u;
    let x = r.x + pad + (r.w - 2.0 * pad) * LABEL_SHARE;
    let right = r.right() - pad - 14.0 * u;
    Rect::new(x.round(), r.y, (right - x).round(), r.h)
}

/// Two pictures of one place: the first up to `cut`, the second beyond it.
fn draw_pair(p: &mut Painter<'_>, r: Rect, pair: &[String; 2], cut: f32) {
    let (line, ink) = (p.m.line, p.t.ink);
    p.overlay.rect(r.x, r.y, r.w, r.h, p.t.rule);
    let inner = r.inset(line);
    let edge = (inner.w * cut).round();
    // On a lower row the files lose sky and foreground, never their sides.
    let shown = (inner.h / inner.w.max(1.0) / PICTURE_SHAPE).min(1.0);
    let top = (1.0 - shown) * 0.6;
    let bottom = top + shown;
    let left = Rect::new(inner.x, inner.y, edge, inner.h);
    let right = Rect::new(inner.x + edge, inner.y, inner.w - edge, inner.h);
    p.overlay.picture(&pair[0], left, [0.0, top, cut, bottom]);
    p.overlay.picture(&pair[1], right, [cut, top, 1.0, bottom]);
    let x = (inner.x + edge - line).clamp(inner.x, inner.right() - 2.0 * line);
    p.overlay.rect(x - line, inner.y, 4.0 * line, inner.h, ink);
    p.overlay.rect(x, inner.y, 2.0 * line, inner.h, p.t.paper);
    p.overlay.rect_outline(r.x, r.y, r.w, r.h, line, ink);
}

/// Names the two pictures in the lower corners.
fn draw_tags(p: &mut Painter<'_>, r: Rect, tags: &[String; 2]) {
    let (m, u) = (p.m, p.m.unit);
    let (ink, h) = (p.t.ink, (m.small * 1.6).round());
    for (i, tag) in tags.iter().enumerate() {
        let w = (p.overlay.text_width(Face::Ui, m.small, tag) + 4.0 * u).ceil();
        let x = if i == 0 { r.x } else { r.right() - w };
        let at = Rect::new(x, r.bottom() - h, w, h);
        p.card(at);
        let text = Rect::new(at.x + 2.0 * u, at.y, w - 3.0 * u, h);
        p.label(text, Face::Ui, m.small, ink, tag);
    }
}

/// Draws one menu page.
pub fn draw_page(p: &mut Painter<'_>, width: u32, height: u32, page: &UiPage) {
    let l = layout_page(p.overlay.font(), width, height, page);
    let (m, t, u) = (p.m, p.t, p.m.unit);
    if page.dim {
        p.overlay
            .rect(0.0, 0.0, width as f32, height as f32, t.scrim);
    }
    p.card(l.card);

    if !page.path.is_empty() {
        // The arrow and path together are the way back.
        let cy = (l.path.y + l.path.h * 0.5).round();
        let s = 1.1 * u;
        p.overlay.triangle(
            [
                [l.path.x, cy],
                [l.path.x + s * 1.3, cy - s],
                [l.path.x + s * 1.3, cy + s],
            ],
            t.dim,
        );
        let r = Rect::new(l.path.x + 3.0 * u, l.path.y, l.path.w - 3.0 * u, l.path.h);
        p.label(r, Face::Ui, m.small, t.dim, &page.path.join(" / "));
    }
    let tag_w = p.overlay.text_width(Face::Ui, m.small, &page.tag);
    let title = Rect::new(
        l.title.x,
        l.title.y,
        (l.title.w - tag_w - 3.0 * u).max(l.title.w * 0.4),
        l.title.h,
    );
    p.label(title, Face::UiMedium, m.title, t.ink, &page.title);
    if !page.tag.is_empty() {
        let r = Rect::new(
            l.title.x + l.title.w * 0.4,
            l.title.y,
            l.title.w * 0.6,
            l.title.h,
        );
        p.label_right(r, Face::Ui, m.small, t.dim, &page.tag);
    }
    let first_y = match (l.window, l.rows.first()) {
        (Some(w), _) => w.y,
        (None, Some(r)) => r.1.y,
        (None, None) => l.title.bottom() + 2.5 * u,
    };
    p.ink_rule(l.card.x, first_y - m.line, l.card.w);

    let any_selectable = page.items.iter().any(UiItem::selectable);
    p.overlay.set_clip(l.window.map(|w| [w.y, w.bottom()]));
    for (i, r) in &l.rows {
        let focused = any_selectable && *i == page.focus;
        draw_item(p, *r, &page.items[*i], focused);
    }
    p.overlay.set_clip(None);
    if let Some(w) = l.window {
        // How much of the list is in sight, and which part.
        let [most, at] = l.scroll;
        let bar = (w.h * w.h / (w.h + most)).max(6.0 * u).round();
        let y = w.y + (w.h - bar) * at / most.max(1.0);
        let wide = (0.9 * u).round();
        let x = w.right() - wide - 0.7 * u;
        p.overlay.rect(x.round(), y.round(), wide, bar, t.dim);
        if page.help.is_empty() {
            p.ink_rule(w.x, w.bottom(), w.w);
        }
    }

    if let Some((r, current, count)) = l.pager {
        p.ink_rule(r.x, r.y, r.w);
        let inner = Rect::new(l.help.x, r.y, l.help.w, r.h);
        p.label(inner, Face::Ui, m.small, t.dim, "More on the next page");
        p.label_right(
            inner,
            Face::Ui,
            m.small,
            t.dim,
            &format!("{current} of {count}"),
        );
    }
    if !page.help.is_empty() {
        p.ink_rule(l.card.x, l.help.y, l.card.w);
        let lh = line_height(&m);
        let lines = wrap_text(p.overlay.font(), Face::Ui, m.body, &page.help, l.help.w);
        for (k, line) in lines.iter().take(2).enumerate() {
            let r = Rect::new(l.help.x, l.help.y + 2.0 * u + k as f32 * lh, l.help.w, lh);
            p.label(r, Face::Ui, m.body, t.ink, line);
        }
    }
    if !page.keys.is_empty() {
        p.rule(l.card.x + m.line, l.keys.y, l.card.w - 2.0 * m.line);
        p.key_hints(l.keys.x, l.keys.y + 1.5 * u, l.keys.w, &page.keys);
    }
}

fn draw_item(p: &mut Painter<'_>, r: Rect, item: &UiItem, focused: bool) {
    let (m, t, u) = (p.m, p.t, p.m.unit);
    let pad = 4.5 * u;
    // Under a picture only the label is a row like the others.
    let r = match item {
        UiItem::Cover { pair, tags, .. } => {
            let at = picture_rect(&m, r);
            draw_pair(p, at, pair, 0.5);
            draw_tags(p, at, tags);
            Rect::new(r.x, r.bottom() - m.row, r.w, m.row)
        }
        UiItem::Compare {
            pair,
            tags,
            permille,
            ..
        } => {
            let at = picture_rect(&m, r);
            draw_pair(p, at, pair, f32::from((*permille).min(1000)) / 1000.0);
            draw_tags(p, at, tags);
            Rect::new(r.x, r.bottom() - m.row, r.w, m.row)
        }
        _ => r,
    };
    let inner = Rect::new(r.x + pad, r.y, r.w - 2.0 * pad, r.h);
    let (fg, sub) = if focused {
        (t.paper, t.paper)
    } else {
        (t.ink, t.dim)
    };
    let face = if focused { Face::UiMedium } else { Face::Ui };
    if focused && !matches!(item, UiItem::Action { primary: true, .. }) {
        p.overlay.rect(r.x, r.y, r.w, r.h, t.ink);
    }
    let left = Rect::new(inner.x, r.y, inner.w * LABEL_SHARE - 2.0 * u, r.h);
    let right = Rect::new(
        inner.x + inner.w * LABEL_SHARE,
        r.y,
        inner.w * (1.0 - LABEL_SHARE),
        r.h,
    );
    match item {
        UiItem::Heading(text) => {
            let low = Rect::new(inner.x, r.y + r.h * 0.3, inner.w, r.h * 0.7);
            p.label(low, Face::UiMedium, m.small, t.dim, text);
            p.ink_rule(r.x, r.bottom() - m.line, r.w);
            return;
        }
        UiItem::Text(text) => {
            let lh = line_height(&m);
            for (k, line) in wrap_text(p.overlay.font(), Face::Ui, m.body, text, inner.w)
                .iter()
                .enumerate()
            {
                let lr = Rect::new(inner.x, r.y + 1.5 * u + k as f32 * lh, inner.w, lh);
                p.label(lr, Face::Ui, m.body, t.ink, line);
            }
            return;
        }
        UiItem::Fact {
            label,
            value,
            caution,
        } => {
            // The value takes the room it needs; the label gets the rest.
            let vw = p
                .overlay
                .text_width(FACT_FACE, m.small, value)
                .min(inner.w * 0.72)
                .ceil()
                + 1.0;
            let lw = inner.w - vw - 2.0 * u;
            p.label(
                Rect::new(inner.x, r.y, lw, r.h),
                Face::Ui,
                m.small,
                t.dim,
                label,
            );
            let color = if *caution { t.caution } else { t.ink };
            p.label_right(
                Rect::new(inner.right() - vw, r.y, vw, r.h),
                FACT_FACE,
                m.small,
                color,
                value,
            );
        }
        UiItem::Link { label, detail } | UiItem::Cover { label, detail, .. } => {
            let s = 1.1 * u;
            let (x, cy) = (inner.right(), (r.y + r.h * 0.5).round());
            p.overlay
                .triangle([[x, cy], [x - s * 1.3, cy - s], [x - s * 1.3, cy + s]], sub);
            let text_w = inner.w - 4.0 * u;
            if detail.is_empty() {
                p.label(
                    Rect::new(inner.x, r.y, text_w, r.h),
                    face,
                    m.body,
                    fg,
                    label,
                );
            } else {
                let lw = p
                    .overlay
                    .text_width(face, m.body, label)
                    .min(text_w * 0.75)
                    .ceil()
                    + 1.0;
                p.label(Rect::new(inner.x, r.y, lw, r.h), face, m.body, fg, label);
                p.label_right(
                    Rect::new(inner.x + lw + 2.0 * u, r.y, text_w - lw - 2.0 * u, r.h),
                    Face::Ui,
                    m.small,
                    sub,
                    detail,
                );
            }
        }
        UiItem::Choice { label, value } => {
            p.label(left, face, m.body, fg, label);
            if focused {
                // Arrows either side of the value show it can be stepped.
                let s = 1.1 * u;
                let cy = (r.y + r.h * 0.5).round();
                let x1 = inner.right();
                p.overlay.triangle(
                    [[x1, cy], [x1 - s * 1.3, cy - s], [x1 - s * 1.3, cy + s]],
                    fg,
                );
                let vr = Rect::new(right.x, r.y, right.w - 3.5 * u, r.h);
                let vw = p
                    .overlay
                    .text_width(Face::Ui, m.body, value)
                    .min(vr.w - 3.5 * u);
                p.label_right(
                    Rect::new(vr.right() - vw - 1.0, r.y, vw + 1.0, r.h),
                    Face::Ui,
                    m.body,
                    fg,
                    value,
                );
                let x0 = vr.right() - vw - 3.5 * u;
                p.overlay.triangle(
                    [[x0, cy], [x0 + s * 1.3, cy - s], [x0 + s * 1.3, cy + s]],
                    fg,
                );
            } else {
                p.label_right(right, Face::Ui, m.body, fg, value);
            }
        }
        UiItem::Slider {
            label,
            value,
            permille,
        } => {
            p.label(left, face, m.body, fg, label);
            // Drawn like a chart's scale bar: an outline, filled to the value.
            let tr = track_rect(&m, r);
            let bar_h = (2.0 * u).round();
            let y = (r.y + (r.h - bar_h) * 0.5).round();
            let f = f32::from((*permille).min(1000)) / 1000.0;
            p.overlay.rect_outline(tr.x, y, tr.w, bar_h, m.line, fg);
            p.overlay.rect(tr.x, y, (tr.w * f).round(), bar_h, fg);
            p.label_right(right, Face::Ui, m.small, fg, value);
        }
        UiItem::Binding {
            label,
            value,
            waiting,
        } => {
            p.label(left, face, m.body, fg, label);
            if *waiting {
                p.overlay.rect(
                    right.x - 2.0 * u,
                    r.y,
                    r.right() - right.x + 2.0 * u,
                    r.h,
                    t.accent,
                );
                p.label_right(right, Face::UiMedium, m.small, t.on_accent, value);
            } else {
                p.label_right(right, Face::Ui, m.small, fg, value);
            }
        }
        UiItem::Compare {
            label, permille, ..
        } => {
            p.label(inner, face, m.body, fg, label);
            // Arrows show which ways the edge can still go.
            let s = 1.1 * u;
            let (x, cy) = (inner.right(), (r.y + r.h * 0.5).round());
            if *permille < 1000 {
                p.overlay
                    .triangle([[x, cy], [x - s * 1.3, cy - s], [x - s * 1.3, cy + s]], sub);
            }
            if *permille > 0 {
                let x = x - 4.0 * u;
                p.overlay
                    .triangle([[x - s * 1.3, cy], [x, cy - s], [x, cy + s]], sub);
            }
        }
        UiItem::Progress {
            label,
            value,
            permille,
        } => {
            p.label(left, Face::Ui, m.small, t.dim, label);
            let bar_h = (2.0 * u).round();
            let vw = p.overlay.text_width(Face::Ui, m.small, value).ceil() + 1.0;
            p.label_right(right, Face::Ui, m.small, t.ink, value);
            let w = (right.w - vw - 3.0 * u).max(0.0).round();
            let y = (r.y + (r.h - bar_h) * 0.5).round();
            let f = f32::from((*permille).min(1000)) / 1000.0;
            p.overlay.rect_outline(right.x, y, w, bar_h, m.line, t.ink);
            p.overlay.rect(right.x, y, (w * f).round(), bar_h, t.ink);
        }
        UiItem::Action {
            label,
            primary: true,
        } => {
            let b = Rect::new(inner.x, r.y + 2.0 * u, inner.w, r.h - 4.0 * u);
            if focused {
                p.overlay.rect(b.x, b.y, b.w, b.h, t.accent);
            } else {
                p.overlay
                    .rect_outline(b.x, b.y, b.w, b.h, 2.0 * m.line, t.accent);
            }
            let color = if focused { t.on_accent } else { t.accent };
            let br = Rect::new(b.x + 3.5 * u, b.y, b.w - 7.0 * u, b.h);
            p.label(br, Face::UiMedium, m.body, color, label);
            return;
        }
        UiItem::Action {
            label,
            primary: false,
        } => p.label(inner, face, m.body, fg, label),
    }
    if !focused {
        p.rule(r.x + m.line, r.bottom() - m.line, r.w - 2.0 * m.line);
    }
}

/// Distance of a drawing sheet's border from the screen edge, in pixels.
pub fn sheet_edge(m: &UiMetrics) -> f32 {
    (3.0 * m.unit).round()
}

/// Draws the drawing-sheet border, dimensions and title block around the jet.
pub fn draw_sheet(p: &mut Painter<'_>, width: u32, height: u32, sheet: &Sheet) {
    let (m, t, u) = (p.m, p.t, p.m.unit);
    let (w, h) = (width as f32, height as f32);
    let edge = (3.0 * u).round();
    p.overlay
        .rect_outline(edge, edge, w - 2.0 * edge, h - 2.0 * edge, m.line, t.dim);
    for mark in &sheet.marks {
        match mark {
            SheetMark::Line(a, b) => {
                p.overlay.line(
                    a[0] * w,
                    a[1] * h,
                    b[0] * w,
                    b[1] * h,
                    1.25 * m.scale,
                    t.ink,
                );
            }
            SheetMark::Label(at, text) => {
                let tw = p.overlay.text_width(Face::Ui, m.small, text);
                let lh = (m.small * 1.5).round();
                let r = Rect::new(
                    (at[0] * w - tw * 0.5).round(),
                    (at[1] * h - lh * 0.5).round(),
                    tw + 1.0,
                    lh,
                );
                p.overlay.rect(r.x - u, r.y, r.w + 2.0 * u, r.h, t.paper);
                p.label(r, Face::Ui, m.small, t.ink, text);
            }
        }
    }
    if sheet.title_block.is_empty() {
        return;
    }
    // Cells side by side along the bottom right, as on an engineering sheet.
    let cap = (m.small * 0.85).round();
    let widths: Vec<f32> = sheet
        .title_block
        .iter()
        .map(|(k, v)| {
            let a = p.overlay.text_width(Face::Ui, cap, k);
            let b = p.overlay.text_width(Face::UiMedium, m.small, v);
            (a.max(b) + 5.0 * u).ceil()
        })
        .collect();
    let bh = (11.0 * u).round();
    let bw: f32 = widths.iter().sum();
    let block = Rect::new(w - edge - bw, h - edge - bh, bw, bh);
    p.card(block);
    let mut x = block.x;
    for ((k, v), cw) in sheet.title_block.iter().zip(widths) {
        if x > block.x {
            p.overlay.rect(x, block.y, m.line, bh, t.ink);
        }
        let ix = x + 2.5 * u;
        p.label(
            Rect::new(ix, block.y + 1.0 * u, cw - 3.0 * u, bh * 0.4),
            Face::Ui,
            cap,
            t.dim,
            k,
        );
        p.label(
            Rect::new(ix, block.y + bh * 0.45, cw - 3.0 * u, bh * 0.45),
            Face::UiMedium,
            m.small,
            t.ink,
            v,
        );
        x += cw;
    }
}

/// Draws the in-flight objective card at the top left: the HUD owns the top
/// centre and both sides of the middle.
pub fn draw_banner(p: &mut Painter<'_>, banner: &UiBanner) {
    let (m, t, u) = (p.m, p.t, p.m.unit);
    let line_h = line_height(&m);
    let inner_w = 86.0 * u;
    let font = p.overlay.font();
    let head = wrap_text(font, Face::UiMedium, m.body, &banner.header, inner_w);
    let body: Vec<String> = banner
        .lines
        .iter()
        .flat_map(|l| wrap_text(font, Face::Ui, m.small, l, inner_w))
        .collect();
    let text_w = head
        .iter()
        .map(|l| font.text_width(Face::UiMedium, m.body, l))
        .chain(body.iter().map(|l| font.text_width(Face::Ui, m.small, l)))
        .fold(0.0, f32::max);
    let small_h = (m.small * 1.45).round();
    let bh = head.len() as f32 * line_h + body.len() as f32 * small_h + 3.5 * u;
    let r = Rect::new(
        (5.0 * u).round(),
        (5.0 * u).round(),
        (text_w + 6.0 * u).ceil(),
        bh.round(),
    );
    p.card(r);
    if banner.accent {
        p.overlay.rect(r.x, r.y, u, r.h, t.accent);
    }
    let (x, mut y) = (r.x + 3.0 * u, r.y + 1.75 * u);
    for line in &head {
        p.label(
            Rect::new(x, y, text_w + 1.0, line_h),
            Face::UiMedium,
            m.body,
            t.ink,
            line,
        );
        y += line_h;
    }
    for line in &body {
        p.label(
            Rect::new(x, y, text_w + 1.0, small_h),
            Face::Ui,
            m.small,
            t.dim,
            line,
        );
        y += small_h;
    }
}

/// Draws a one-line notice at the top right, sized to its text.
pub fn draw_toast(p: &mut Painter<'_>, width: u32, below: f32, text: &str) {
    let (m, u) = (p.m, p.m.unit);
    let pad = 3.0 * u;
    let text_w = p.overlay.text_width(Face::Ui, m.small, text).min(90.0 * u);
    let w = (text_w + 2.0 * pad).ceil();
    let h = (m.small * 1.45 + 2.5 * u).round();
    let r = Rect::new(
        (width as f32 - 5.0 * u - w).round(),
        (below + 5.0 * u).round(),
        w,
        h,
    );
    p.card(r);
    let ink = p.t.ink;
    p.label(
        Rect::new(r.x + pad, r.y, text_w + 1.0, h),
        Face::Ui,
        m.small,
        ink,
        text,
    );
}

/// Draws a ring round a control and its name on a card beside it.
pub fn draw_control(p: &mut Painter<'_>, width: u32, height: u32, tag: &ControlTag) {
    let (w, h, m, u) = (width as f32, height as f32, p.m, p.m.unit);
    let (x, y) = (tag.at[0] * w, tag.at[1] * h);
    // The ring to look for is larger and heavier than the one of the pointer.
    let (ring, least, line) = if tag.wanted {
        (p.t.caution, 3.0 * u, 3.2 * m.line)
    } else {
        (p.t.paper, 1.8 * u, 1.6 * m.line)
    };
    let r = (tag.radius * h).max(least);
    // Dark under light, so it shows on any panel.
    p.overlay
        .circle(x, y, r, line + 1.6 * m.line, Rgba8([0, 0, 0, 170]));
    p.overlay.circle(x, y, r, line, ring);
    if tag.title.is_empty() {
        return;
    }
    let pad = 2.0 * u;
    let line = (m.small * 1.45).round();
    let wide = |p: &Painter<'_>, face, text: &str| p.overlay.text_width(face, m.small, text);
    let text_w = wide(p, Face::UiMedium, &tag.title).max(wide(p, Face::Ui, &tag.state));
    let card = ((text_w + 2.0 * pad).ceil(), (2.0 * line + 1.5 * u).round());
    let gap = r + 1.5 * u;
    let right = x + gap + card.0 < w;
    let left_x = if right { x + gap } else { x - gap - card.0 };
    let top = (y - 0.5 * card.1).clamp(u, (h - card.1 - u).max(u));
    let area = Rect::new(left_x.round(), top.round(), card.0, card.1);
    p.card(area);
    let (ink, dim) = (p.t.ink, p.t.dim);
    let row = |i: f32| {
        Rect::new(
            area.x + pad,
            area.y + 0.75 * u + i * line,
            text_w + 1.0,
            line,
        )
    };
    p.label(row(0.0), Face::UiMedium, m.small, ink, &tag.title);
    p.label(row(1.0), Face::Ui, m.small, dim, &tag.state);
}

/// Draws the controls for the fingers: see-through, so the sky stays in sight.
pub fn draw_touch(p: &mut Painter<'_>, t: &TouchPanel) {
    let line = (1.4 * t.dp).max(1.5);
    let ring = |p: &mut Painter<'_>, [x, y]: [f32; 2], r: f32, color| {
        p.overlay.circle(x, y, r, line + 1.6 * t.dp, TOUCH_GLASS);
        p.overlay.circle(x, y, r, line, color);
    };
    if let Some((at, [right, down])) = t.stick {
        let r = t.stick_radius;
        ring(p, at, r, TOUCH_LINE);
        let knob = [at[0] + right * r, at[1] + down * r];
        ring(p, knob, r * 0.36, TOUCH_INK);
    }
    if let Some((r, open)) = t.throttle {
        p.overlay.rect(r.x, r.y, r.w, r.h, TOUCH_GLASS);
        let full = (r.h * open.clamp(0.0, 1.0)).round();
        p.overlay
            .rect(r.x, r.bottom() - full, r.w, full, TOUCH_FILL);
        p.overlay.rect_outline(r.x, r.y, r.w, r.h, line, TOUCH_LINE);
        let grip = (3.0 * t.dp).round();
        let y = (r.bottom() - full - grip * 0.5).clamp(r.y, r.bottom() - grip);
        p.overlay.rect(r.x, y, r.w, grip, TOUCH_INK);
    }
    let size = (12.0 * t.dp).round();
    for b in &t.buttons {
        let r = b.rect;
        let (glass, ink) = if b.held {
            (TOUCH_INK, p.t.ink)
        } else {
            (TOUCH_GLASS, TOUCH_INK)
        };
        p.overlay.rect(r.x, r.y, r.w, r.h, glass);
        p.overlay.rect_outline(r.x, r.y, r.w, r.h, line, TOUCH_LINE);
        let w = p.overlay.text_width(Face::UiMedium, size, &b.label);
        // The longest names get smaller letters instead of an ellipsis.
        let fits = size * ((r.w - 4.0 * t.dp) / w.max(1.0)).min(1.0);
        let w = w * fits / size;
        let text = Rect::new((r.x + (r.w - w) * 0.5).round(), r.y, w + 2.0, r.h);
        p.label(text, Face::UiMedium, fits, ink, &b.label);
    }
}

/// Draws cinema bars, and the fade over everything.
pub fn draw_letterbox(p: &mut Painter<'_>, width: u32, height: u32, l: &Letterbox) {
    let (w, h) = (width as f32, height as f32);
    let bar = (h * l.bar).round();
    let black = Rgba8([0, 0, 0, 255]);
    p.overlay.rect(0.0, 0.0, w, bar, black);
    p.overlay.rect(0.0, h - bar, w, bar, black);
    if let Some(hint) = &l.hint {
        let r = Rect::new(0.0, h - bar, w - 6.0 * p.m.unit, bar);
        let size = p.m.small;
        p.label_right(r, Face::Ui, size, Rgba8([150, 150, 150, 255]), hint);
    }
    let alpha = (l.logo.clamp(0.0, 1.0) * 255.0).round() as u8;
    if alpha > 0 {
        let size = (h * 0.2).min(w * 0.18).round() as u32;
        let white = Rgba8([255, 255, 255, alpha]);
        p.overlay.logo(w * 0.5, h * 0.19, size, white);
    }
    let fade = (l.fade.clamp(0.0, 1.0) * 255.0).round() as u8;
    if fade > 0 {
        p.overlay.rect(0.0, 0.0, w, h, Rgba8([0, 0, 0, fade]));
    }
}

/// Draws the frame rate at the bottom centre, clear of cards and the HUD.
pub fn draw_fps(p: &mut Painter<'_>, width: u32, height: u32, fps: u32) {
    let (m, u) = (p.m, p.m.unit);
    let text = format!("{fps} fps");
    let tw = p.overlay.text_width(Face::Mono, m.small, &text).ceil();
    let h = (m.small * 1.6).round();
    // On a touch screen the middle holds buttons.
    let x = if touch_dpi().is_some() {
        5.0 * u
    } else {
        ((width as f32 - tw) * 0.5 - 2.0 * u).round()
    };
    let r = Rect::new(x, (height as f32 - h - 5.0 * u).round(), tw + 4.0 * u, h);
    p.card(r);
    let ink = p.t.ink;
    p.label(
        Rect::new(r.x + 2.0 * u, r.y, tw + 1.0, h),
        Face::Mono,
        m.small,
        ink,
        &text,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font() -> FontAtlas {
        FontAtlas::load().expect("embedded atlas decodes")
    }

    fn page(place: Place, n: usize, focus: usize) -> UiPage {
        UiPage {
            path: vec!["Settings".to_owned()],
            title: "Controls".to_owned(),
            items: (0..n).map(|i| UiItem::link(format!("Item {i}"))).collect(),
            focus,
            help: "What this item does, in one plain sentence that may wrap.".to_owned(),
            keys: vec![
                ("Enter".to_owned(), "Open".to_owned()),
                ("Esc".to_owned(), "Back".to_owned()),
            ],
            place,
            ..UiPage::default()
        }
    }

    const VIEWPORTS: [(u32, u32); 5] = [
        (960, 540),
        (1280, 720),
        (1280, 800),
        (1920, 1080),
        (3840, 2160),
    ];

    #[test]
    fn every_page_fits_and_shows_its_focus() {
        let f = font();
        for place in [Place::Left, Place::Wide, Place::Centre] {
            for n in [1, 3, 8, 29, 60] {
                for (w, h) in VIEWPORTS {
                    for focus in [0, n / 2, n - 1] {
                        let p = page(place, n, focus);
                        let l = layout_page(&f, w, h, &p);
                        let what = format!("{place:?} {w}x{h} n={n} focus={focus}");
                        let screen = Rect::new(0.0, 0.0, w as f32, h as f32);
                        assert!(screen.encloses(&l.card), "{what}");
                        let floor = l.pager.map_or(l.help.y, |(r, ..)| r.y);
                        for (_, r) in &l.rows {
                            assert!(l.card.encloses(r), "{what}");
                            assert!(r.bottom() <= floor + 0.5, "{what}");
                        }
                        for pair in l.rows.windows(2) {
                            assert!(pair[0].1.bottom() <= pair[1].1.y + 0.01, "{what}");
                        }
                        assert!(l.rows.iter().any(|(i, _)| *i == focus), "{what}");
                    }
                }
            }
        }
    }

    #[test]
    fn turning_pages_reaches_every_item() {
        let f = font();
        let mut p = page(Place::Left, 40, 0);
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..10 {
            let l = layout_page(&f, 1280, 720, &p);
            seen.extend(l.rows.iter().map(|(i, _)| *i));
            p.focus = l.next_first;
        }
        assert_eq!(seen.len(), 40);
    }

    #[test]
    fn the_edge_between_two_pictures_is_dragged_on_the_picture() {
        let f = font();
        let mut p = page(Place::Wide, 2, 0);
        p.items[0] = UiItem::Compare {
            pair: Default::default(),
            tags: Default::default(),
            label: "Edge".to_owned(),
            permille: 500,
        };
        let l = layout_page(&f, 1280, 720, &p);
        let at = picture_rect(&UiMetrics::new(1280, 720), l.rows[0].1);
        assert!(l.rows[0].1.encloses(&at));
        let y = at.y + at.h * 0.5;
        assert_eq!(l.hit(&p, at.x + at.w * 0.25, y), Some(Hit::Track(0, 0.25)));
        assert_eq!(l.track_fraction(0, at.right() + 50.0), Some(1.0));
        // Its label is a row like any other.
        assert_eq!(l.hit(&p, at.x, at.bottom() + 9.0), Some(Hit::Item(0)));
    }

    #[test]
    fn a_heading_stays_with_its_first_row() {
        let items: Vec<UiItem> = (0..15)
            .map(|i| {
                if i % 4 == 3 {
                    UiItem::Heading("Group".to_owned())
                } else {
                    UiItem::link("Row")
                }
            })
            .collect();
        for (_, end) in paginate(&items, &[10.0; 15], 40.0) {
            assert!(!matches!(items[end - 1], UiItem::Heading(_)));
        }
    }

    #[test]
    fn the_mouse_hits_rows_tracks_and_the_way_back() {
        let f = font();
        let mut p = page(Place::Wide, 3, 0);
        p.items[1] = UiItem::Slider {
            label: "Volume".to_owned(),
            value: "50%".to_owned(),
            permille: 500,
        };
        p.items[2] = UiItem::fact("Read", "only");
        let l = layout_page(&f, 1280, 720, &p);
        let mid = |r: Rect| (r.x + r.w * 0.5, r.y + r.h * 0.5);
        let (x, y) = mid(l.rows[0].1);
        assert_eq!(l.hit(&p, x, y), Some(Hit::Item(0)));
        let track = l.tracks[0].1;
        let (x, y) = mid(track);
        assert_eq!(l.hit(&p, x, y), Some(Hit::Track(1, 0.5)));
        assert_eq!(l.hit(&p, track.x - 1.0, y), Some(Hit::Track(1, 0.0)));
        let (x, y) = mid(l.rows[2].1);
        assert_eq!(l.hit(&p, x, y), Some(Hit::Card));
        assert_eq!(l.hit(&p, l.path.x + 2.0, l.path.y + 2.0), Some(Hit::Back));
        assert_eq!(l.hit(&p, 1270.0, 360.0), None);
    }

    /// WCAG relative luminance contrast.
    fn contrast(a: Rgba8, b: Rgba8) -> f64 {
        let lum = |c: Rgba8| {
            let ch = |v: u8| {
                let s = f64::from(v) / 255.0;
                if s <= 0.04045 {
                    s / 12.92
                } else {
                    ((s + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * ch(c.0[0]) + 0.7152 * ch(c.0[1]) + 0.0722 * ch(c.0[2])
        };
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn text_contrast_is_at_least_4_5_in_both_themes() {
        for t in [Theme::DAY, Theme::NIGHT] {
            for (what, fg, bg) in [
                ("ink", t.ink, t.paper),
                ("dim", t.dim, t.paper),
                ("accent", t.accent, t.paper),
                ("on accent", t.on_accent, t.accent),
                ("caution", t.caution, t.paper),
            ] {
                let c = contrast(fg, bg);
                assert!(c >= 4.5, "{what} is {c:.2}");
            }
        }
    }

    #[test]
    fn scaled_sizes_grow_with_the_viewport() {
        assert_eq!(UiMetrics::new(1280, 720).body, 15.0);
        assert_eq!(UiMetrics::new(1280, 800).body, 15.0);
        assert_eq!(UiMetrics::new(3840, 2160).body, 45.0);
    }

    #[test]
    fn a_scrolled_list_reaches_every_item_and_stays_in_its_window() {
        let f = font();
        let mut p = page(Place::Left, 30, 0);
        let mut seen = std::collections::BTreeSet::new();
        for at in (0..2000).step_by(40) {
            p.scroll = Some(at as f32);
            let l = layout_page(&f, 1280, 720, &p);
            let w = l.window.expect("too long to fit");
            assert!(l.pager.is_none() && l.card.encloses(&w));
            assert_eq!(l.scroll[1], (at as f32).min(l.scroll[0]).round());
            for (i, r) in &l.rows {
                if w.encloses(r) {
                    seen.insert(*i);
                    let hit = l.hit(&p, r.x + 9.0, r.y + r.h * 0.5);
                    assert_eq!(hit, Some(Hit::Item(*i)));
                }
            }
            // A row under the help cannot be hit through it.
            assert_eq!(l.hit(&p, w.x + 9.0, w.bottom() + 1.0), Some(Hit::Card));
        }
        assert_eq!(seen.len(), 30);
        // A short list has nothing to scroll.
        let mut short = page(Place::Left, 3, 0);
        short.scroll = Some(500.0);
        assert!(layout_page(&f, 1280, 720, &short).window.is_none());
    }

    #[test]
    fn touch_screens_get_text_by_the_inch() {
        // In dp, 160 to the inch: about the size phones use themselves.
        for (w, h, dpi) in [(2400, 1080, 420.0), (1600, 720, 320.0), (2560, 1600, 320.0)] {
            let m = UiMetrics::sized(w, h, Some(dpi));
            let dp = dpi / 160.0;
            assert!(m.body / dp >= 11.0, "{w}x{h}: {}", m.body / dp);
            assert!(m.row / dp >= 33.0, "{w}x{h}: {}", m.row / dp);
            let plain = UiMetrics::sized(w, h, None);
            assert!(m.scale >= plain.scale);
        }
        assert_eq!(hud_scale(1080.0, None), 1.5);
        assert!(hud_scale(1080.0, Some(420.0)) > 1.8);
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
}
