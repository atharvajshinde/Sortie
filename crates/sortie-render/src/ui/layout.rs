//! Pure page layout and hit-testing for menu cards.

use crate::font::{Face, FontAtlas};
use crate::ui_overlay::{Place, UiItem, UiPage};

use super::{Rect, UiMetrics, hint_rows, wrap_text};

/// Share of a row's width that its label may use when a value follows.
pub(super) const LABEL_SHARE: f32 = 0.46;

/// Height of a picture over its width, on a page with several and on its own.
const COVER_SHAPE: f32 = 0.24;
const COMPARE_SHAPE: f32 = 0.42;
/// Height over width of the files in `data/pictures/`.
pub const PICTURE_SHAPE: f32 = COMPARE_SHAPE;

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
    pub(super) tracks: Vec<(usize, Rect)>,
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

pub(super) fn line_height(m: &UiMetrics) -> f32 {
    (m.body * 1.45).round()
}

/// Splits items of the given heights into runs that fit `space`. A heading is
/// never left alone at the end of a run.
pub(super) fn paginate(items: &[UiItem], heights: &[f32], space: f32) -> Vec<(usize, usize)> {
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
    let help_h = if page.help.is_empty() && !page.help_room {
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
pub(super) fn picture_rect(m: &UiMetrics, r: Rect) -> Rect {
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
pub(super) fn track_rect(m: &UiMetrics, r: Rect) -> Rect {
    let u = m.unit;
    let pad = 4.5 * u;
    let x = r.x + pad + (r.w - 2.0 * pad) * LABEL_SHARE;
    let right = r.right() - pad - 14.0 * u;
    Rect::new(x.round(), r.y, (right - x).round(), r.h)
}
