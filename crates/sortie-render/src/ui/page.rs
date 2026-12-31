//! Menu page and row drawing.

use crate::font::Face;
use crate::ui_overlay::{UiItem, UiPage};

use super::layout::{
    LABEL_SHARE, PICTURE_SHAPE, layout_page, line_height, picture_rect, track_rect,
};
use super::{Painter, Rect, wrap_text};

/// Face of read-only values, which are measured before they are drawn.
const FACT_FACE: Face = Face::Ui;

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
        if l.help.h == 0.0 {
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
    if l.help.h > 0.0 {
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
