//! Shared HUD palette, text helpers, and geometric drawing primitives.

use crate::color::Rgba8;
use crate::font::Face;
use crate::overlay::Overlay;

use super::HudState;

pub(super) const HUD_GREEN: Rgba8 = Rgba8([92, 255, 132, 240]);
/// Mouse steering marks: white, because they are not part of the jet's HUD.
pub(super) const STEER_MARK: Rgba8 = Rgba8([255, 255, 255, 230]);
pub(super) const STEER_SHADE: Rgba8 = Rgba8([16, 22, 30, 110]);
/// The mission's marker: yellow, to stand apart from the HUD and the aim circle.
pub(super) const GUIDE_MARK: Rgba8 = Rgba8([255, 214, 64, 250]);
pub(super) const HUD_DIM: Rgba8 = Rgba8([78, 220, 112, 185]);
/// Dimmed funnel in Lead pipper mode so it does not compete with the lead circle.
pub(super) const HUD_FAINT: Rgba8 = Rgba8([78, 220, 112, 95]);
/// Unlocked hostile radar contact marker in Tactical HUD mode.
pub(super) const HUD_CONTACT: Rgba8 = Rgba8([92, 255, 132, 175]);
pub(super) const HUD_AB: Rgba8 = Rgba8([255, 176, 64, 245]);
pub(super) const HUD_WARN: Rgba8 = Rgba8([255, 84, 64, 250]);
pub(super) const HUD_FRIEND: Rgba8 = Rgba8([110, 200, 255, 240]);
pub(super) const HUD_FRIEND_DIM: Rgba8 = Rgba8([110, 200, 255, 175]);
/// Soft dark halo behind HUD symbols: keeps green legible on bright sky and
/// snow without the boxed look of a panel.
const HUD_HALO: Rgba8 = Rgba8([0, 18, 8, 150]);

/// Backing of the flight data panel: the world shows through it.
pub(super) const PANEL_GLASS: Rgba8 = Rgba8([4, 14, 12, 105]);

/// HUD text: B612 Mono, so figures keep their place as they change.
pub(super) fn hud_text(
    o: &mut Overlay,
    x: f32,
    y: f32,
    size: f32,
    color: Rgba8,
    text: &str,
) -> f32 {
    o.text_halo(x, y, Face::Mono, size, color, HUD_HALO, 1.2, text)
}

/// Right-aligned HUD text ending at `right`.
pub(super) fn hud_text_right(
    o: &mut Overlay,
    right: f32,
    y: f32,
    size: f32,
    color: Rgba8,
    text: &str,
) {
    let w = o.text_width(Face::Mono, size, text);
    hud_text(o, right - w, y, size, color, text);
}

/// Centred HUD text.
pub(super) fn hud_text_centre(
    o: &mut Overlay,
    cx: f32,
    y: f32,
    size: f32,
    color: Rgba8,
    text: &str,
) {
    let w = o.text_width(Face::Mono, size, text);
    hud_text(o, cx - w * 0.5, y, size, color, text);
}

pub(super) fn draw_landing(
    overlay: &mut Overlay,
    [x, y]: [f32; 2],
    full: f32,
    lw: f32,
    h: &HudState,
) {
    let Some([side, up]) = h.landing else {
        return;
    };
    if let Some(d) = side {
        let x = x + d * full;
        overlay.polyline(&[[x, y - full], [x, y + full]], lw, HUD_GREEN);
    }
    if let Some(d) = up {
        let y = y - d * full;
        overlay.polyline(&[[x - full, y], [x + full, y]], lw, HUD_GREEN);
    }
}

pub(super) fn draw_fpm(overlay: &mut Overlay, x: f32, y: f32, r: f32, wing: f32) {
    overlay.circle(x, y, r, 2.0, HUD_GREEN);
    overlay.line(x - r - wing, y, x - r, y, 2.0, HUD_GREEN);
    overlay.line(x + r, y, x + r + wing, y, 2.0, HUD_GREEN);
    overlay.line(x, y - r, x, y - r - wing * 0.7, 2.0, HUD_GREEN);
}

pub(super) fn draw_gun_cross(overlay: &mut Overlay, cx: f32, cy: f32, gap: f32, reach: f32) {
    draw_gun_cross_in(overlay, [cx, cy], (gap, reach), 2.0, HUD_GREEN);
}

/// The same in any colour and thickness.
pub(super) fn draw_gun_cross_in(
    overlay: &mut Overlay,
    [cx, cy]: [f32; 2],
    (gap, reach): (f32, f32),
    t: f32,
    color: Rgba8,
) {
    overlay.line(cx - reach, cy, cx - gap, cy, t, color);
    overlay.line(cx + gap, cy, cx + reach, cy, t, color);
    overlay.line(cx, cy - reach, cx, cy - gap, t, color);
    overlay.line(cx, cy + gap, cx, cy + reach, t, color);
}

/// Crisp X flash around the gun cross when the player lands a gun hit.
pub(super) fn draw_hit_marker(overlay: &mut Overlay, cx: f32, cy: f32, scale: f32, intensity: f32) {
    let inner = 5.0 * scale;
    let outer = 13.0 * scale;
    let alpha = (245.0 * intensity).round().clamp(0.0, 255.0) as u8;
    let col = Rgba8([255, 205, 80, alpha]);
    let w = (2.2 * scale).max(1.6);
    for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        overlay.line(
            cx + dx * inner,
            cy + dy * inner,
            cx + dx * outer,
            cy + dy * outer,
            w,
            col,
        );
    }
}

/// Directional chevron + stem pointing toward an off-HUD locked target.
pub(super) fn draw_target_arrow(
    overlay: &mut Overlay,
    cx: f32,
    cy: f32,
    ux: f32,
    uy: f32,
    r: f32,
    color: Rgba8,
) {
    let tip = [cx + ux * r, cy + uy * r];
    let left = [
        cx - ux * r * 0.65 - uy * r * 0.72,
        cy - uy * r * 0.65 + ux * r * 0.72,
    ];
    let right = [
        cx - ux * r * 0.65 + uy * r * 0.72,
        cy - uy * r * 0.65 - ux * r * 0.72,
    ];
    let tail = [cx - ux * r * 0.9, cy - uy * r * 0.9];
    overlay.polyline(&[left, tip, right], 2.2, color);
    overlay.line(tail[0], tail[1], tip[0], tip[1], 2.0, color);
}

/// Four corner brackets around a locked AIM-9 seeker diamond.
pub(super) fn draw_seeker_brackets(
    overlay: &mut Overlay,
    cx: f32,
    cy: f32,
    half: f32,
    arm: f32,
    color: Rgba8,
) {
    for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let x = cx + sx * half;
        let y = cy + sy * half;
        overlay.line(x, y, x - sx * arm, y, 2.0, color);
        overlay.line(x, y, x, y - sy * arm, 2.0, color);
    }
}

/// Clips segment `a`-`b` to the rectangle `[x0, y0, x1, y1]` (Liang-Barsky).
pub(super) fn clip_segment(a: [f32; 2], b: [f32; 2], r: [f32; 4]) -> Option<([f32; 2], [f32; 2])> {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let (mut t0, mut t1) = (0.0_f32, 1.0_f32);
    for (p, q) in [
        (-dx, a[0] - r[0]),
        (dx, r[2] - a[0]),
        (-dy, a[1] - r[1]),
        (dy, r[3] - a[1]),
    ] {
        if p.abs() < 1.0e-6 {
            if q < 0.0 {
                return None;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
        }
    }
    (t0 < t1).then(|| {
        (
            [a[0] + dx * t0, a[1] + dy * t0],
            [a[0] + dx * t1, a[1] + dy * t1],
        )
    })
}

pub(super) fn draw_box_outline(
    overlay: &mut Overlay,
    cx: f32,
    cy: f32,
    half: f32,
    t: f32,
    color: Rgba8,
) {
    let full = half * 2.0;
    overlay.rect(cx - half, cy - half, full, t, color);
    overlay.rect(cx - half, cy + half - t, full, t, color);
    overlay.rect(cx - half, cy - half, t, full, color);
    overlay.rect(cx + half - t, cy - half, t, full, color);
}

pub(super) fn draw_diamond(overlay: &mut Overlay, cx: f32, cy: f32, r: f32, color: Rgba8) {
    let pts = [
        [cx, cy - r],
        [cx + r, cy],
        [cx, cy + r],
        [cx - r, cy],
        [cx, cy - r],
    ];
    overlay.polyline(&pts, 2.0, color);
}

pub(super) fn draw_reticle_ring(overlay: &mut Overlay, cx: f32, cy: f32, r: f32, color: Rgba8) {
    overlay.circle(cx, cy, r, 2.0, color);
}
