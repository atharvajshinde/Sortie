//! Drawing-sheet frame, in-flight cards, touch controls, cinema letterbox, and FPS counter.

use crate::color::Rgba8;
use crate::font::{Face, FontAtlas};
use crate::ui_overlay::{ControlTag, Letterbox, Sheet, SheetMark, TouchPanel, UiBanner};

use super::layout::line_height;
use super::{Painter, Rect, UiMetrics, touch_dpi, wrap_text};

/// Colours of the controls for the fingers, over any picture.
const TOUCH_INK: Rgba8 = Rgba8([240, 243, 238, 235]);
const TOUCH_LINE: Rgba8 = Rgba8([240, 243, 238, 130]);
const TOUCH_FILL: Rgba8 = Rgba8([240, 243, 238, 60]);
const TOUCH_GLASS: Rgba8 = Rgba8([8, 14, 18, 105]);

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

/// Where the in-flight objective card goes, and its lines, wrapped.
fn banner_parts(
    font: &FontAtlas,
    m: &UiMetrics,
    banner: &UiBanner,
) -> (Rect, Vec<String>, Vec<String>) {
    let u = m.unit;
    let inner_w = 86.0 * u;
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
    let bh = head.len() as f32 * line_height(m) + body.len() as f32 * small_h + 3.5 * u;
    let r = Rect::new(
        (5.0 * u).round(),
        (5.0 * u).round(),
        (text_w + 6.0 * u).ceil(),
        bh.round(),
    );
    (r, head, body)
}

/// Where the objective card goes on a screen of this size.
pub fn banner_rect(font: &FontAtlas, width: u32, height: u32, banner: &UiBanner) -> Rect {
    banner_parts(font, &UiMetrics::new(width, height), banner).0
}

/// Draws the in-flight objective card at the top left: the HUD owns the top
/// centre and both sides of the middle.
pub fn draw_banner(p: &mut Painter<'_>, banner: &UiBanner) {
    let (m, t, u) = (p.m, p.t, p.m.unit);
    let line_h = line_height(&m);
    let small_h = (m.small * 1.45).round();
    let (r, head, body) = banner_parts(p.overlay.font(), &m, banner);
    let text_w = r.w - 6.0 * u;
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
