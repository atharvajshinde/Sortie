//! The "Simple" HUD: a few lines in a corner, and on the picture only what one
//! aims with and what one must not miss.

use crate::color::Rgba8;
use crate::font::Face;
use crate::overlay::Overlay;
use crate::ui::{hud_scale, touch_dpi};

use super::primitives::{
    HUD_AB, HUD_FRIEND, HUD_GREEN, HUD_WARN, draw_box_outline, draw_gun_cross_in, draw_hit_marker,
    draw_target_arrow,
};
use super::weapons::weapon_text;
use super::{HudMode, HudState};

/// Round the letters in the corner.
const DARK_EDGE: Rgba8 = Rgba8([0, 14, 8, 205]);

/// Round the marks on the picture, over ground as bright as sand.
const MARK_EDGE: Rgba8 = Rgba8([0, 14, 8, 165]);

/// Centred text with that dark edge.
fn text_centre(o: &mut Overlay, cx: f32, y: f32, size: f32, color: Rgba8, text: &str) {
    let x = cx - 0.5 * o.text_width(Face::Mono, size, text);
    o.text_halo(x, y, Face::Mono, size, color, DARK_EDGE, 0.15 * size, text);
}

/// The lines in the corner, top to bottom, each with its colour.
pub(super) fn status_lines(h: &HudState) -> Vec<(String, Rgba8)> {
    let (altitude, unit) = h.units.altitude(h.altitude_m);
    let low = h.agl_m < 120.0 && h.gear_deploy < 0.5;
    let mut lines = vec![
        (format!("{:.0} KT", h.cas_kt.max(0.0)), HUD_GREEN),
        (
            format!("{altitude:.0} {unit}"),
            if low { HUD_WARN } else { HUD_GREEN },
        ),
        if h.afterburner > 0.05 {
            (format!("AB {:.0}%", h.afterburner * 100.0), HUD_AB)
        } else {
            (format!("THR {:.0}%", h.throttle * 100.0), HUD_GREEN)
        },
    ];
    if h.pull_up {
        lines.push(("PULL UP".to_owned(), HUD_WARN));
    }
    if h.armed {
        // Without a weapon chosen the trigger still fires the gun.
        let ammo = match h.mode {
            HudMode::Nav | HudMode::Gun if !h.has_gun => None,
            HudMode::Nav => Some(format!("GUN {:03}", h.gun_rounds)),
            _ => Some(weapon_text(h)),
        };
        lines.extend(ammo.map(|text| (text, HUD_GREEN)));
        lines.push((format!("FLARES {}", h.flares), HUD_GREEN));
        if !h.master_arm {
            lines.push(("SAFE".to_owned(), HUD_AB));
        }
    }
    // Only what is out of the ordinary.
    if h.gear_deploy > 0.1 {
        lines.push(("GEAR".to_owned(), HUD_GREEN));
    }
    if h.fuel_low {
        lines.push(("LOW FUEL".to_owned(), HUD_WARN));
    }
    if !h.fbw_normal {
        lines.push(("DIRECT LAW".to_owned(), HUD_AB));
    }
    lines
}

/// Draws the lines at the top left, below the card if one is there.
pub(super) fn draw_status(overlay: &mut Overlay, height: u32, h: &HudState) {
    let s = hud_scale(height as f32, touch_dpi());
    let (size, edge) = ((16.0 * s).round(), (20.0 * s).round());
    let mut y = edge.max(h.card_bottom_px + (8.0 * s).round());
    overlay.set_opacity(h.brightness);
    for (text, color) in status_lines(h) {
        // Clear of a bright cloud, which the thin edge of the other styles is not.
        overlay.text_halo(edge, y, Face::Mono, size, color, DARK_EDGE, 2.4 * s, &text);
        y += (size * 1.35).round();
    }
    overlay.set_opacity(1.0);
}

/// Gun cross, lead mark and target box. `nose` is where the nose points on the
/// screen, `cross` where the gun does.
pub(super) fn draw_marks(
    overlay: &mut Overlay,
    (w, ht): (f32, f32),
    nose: [f32; 2],
    cross: [f32; 2],
    h: &HudState,
) {
    let s = hud_scale(ht, touch_dpi());
    let line = (2.0 * s).max(1.5);
    // Dark under light: green alone is lost on a bright sky.
    let coats = |color| [(line + 2.5 * s, MARK_EDGE), (line, color)];

    for (t, color) in coats(HUD_GREEN) {
        draw_gun_cross_in(overlay, cross, (4.0 * s, 11.0 * s), t, color);
    }
    if h.hit_marker > 0.0 {
        draw_hit_marker(overlay, cross[0], cross[1], s, h.hit_marker);
    }

    if let Some(tgt) = &h.target {
        let at = [tgt.screen_u * w, tgt.screen_v * ht];
        let ready = match h.mode {
            HudMode::Gun | HudMode::Nav => tgt.gun_hits,
            HudMode::Aim9 | HudMode::Aim120 => h.missile.in_shoot_zone,
            HudMode::Bomb => false,
        };
        let color = if tgt.friendly {
            HUD_FRIEND
        } else if ready {
            HUD_AB
        } else {
            HUD_GREEN
        };
        let size = (14.0 * s).round();
        let edge = 30.0 * s;
        let shown = tgt.in_front
            && (edge..=w - edge).contains(&at[0])
            && (edge..=ht - edge).contains(&at[1]);
        let distance = tgt.range_text(|m| {
            let (d, unit) = h.units.distance(m);
            format!("{d:.1} {unit}")
        });
        if shown {
            let half = 15.0 * s;
            for (t, color) in coats(color) {
                draw_box_outline(overlay, at[0], at[1], half + 0.5 * t, t, color);
            }
            // Above the box: the steering ring and the jet itself are mostly below.
            let y = at[1] - half - 5.0 * s - size;
            text_centre(overlay, at[0], y, size, color, &distance);
        } else {
            // On a ring round the nose, on the side to turn to.
            let back = if tgt.in_front { 1.0 } else { -1.0 };
            let (dx, dy) = ((at[0] - nose[0]) * back, (at[1] - nose[1]) * back);
            let len = dx.hypot(dy).max(1e-3);
            let (ux, uy) = (dx / len, dy / len);
            let (x, y) = (w * (0.5 + 0.36 * ux), ht * (0.5 + 0.36 * uy));
            draw_target_arrow(overlay, x, y, ux, uy, 13.0 * s, MARK_EDGE);
            draw_target_arrow(overlay, x, y, ux, uy, 11.0 * s, color);
            text_centre(overlay, x, y + 14.0 * s, size, color, &distance);
        }
    }

    // Where to aim: ahead of the target with the gun, and where a bomb lands.
    let lead = match h.mode {
        HudMode::Gun | HudMode::Nav => h
            .target
            .filter(|t| t.in_front)
            .and_then(|t| Some((t.gun_pipper_uv?, t.gun_hits))),
        HudMode::Bomb => (h.bomb.impact_uv.filter(|_| h.bomb.count > 0)).map(|uv| (uv, false)),
        HudMode::Aim9 | HudMode::Aim120 => None,
    };
    if let Some(([u, v], hits)) = lead {
        let (x, y) = (u * w, v * ht);
        for (t, color) in coats(if hits { HUD_AB } else { HUD_GREEN }) {
            overlay.circle(x, y, 10.0 * s, t, color);
            overlay.circle(x, y, 1.2 * s, t, color);
        }
    }
}

/// Where the arrow of the missile warning points on the screen, for a missile
/// at `bearing_rad` from the nose: up is ahead, right is right.
pub(super) fn warning_way(bearing_rad: f32) -> [f32; 2] {
    let (s, c) = bearing_rad.sin_cos();
    [s, -c]
}

/// The missile warning, over any view: the word, and an arrow on the side from
/// which it comes.
pub(super) fn draw_missile_warning(overlay: &mut Overlay, width: u32, height: u32, h: &HudState) {
    let Some(bearing) = h.missile_from_rad.filter(|_| !h.crashed) else {
        return;
    };
    let (cx, cy) = (0.5 * width as f32, 0.5 * height as f32);
    let s = hud_scale(height as f32, touch_dpi());
    let [ux, uy] = warning_way(bearing);
    // Outside the jet as the chase view shows it.
    let r = 150.0 * s;
    // Not dimmed with the rest of the HUD.
    overlay.set_opacity(1.0);
    let head = |r: f32, long: f32| {
        let (x, y) = (cx + ux * r, cy + uy * r);
        [
            [x + ux * long * 1.3, y + uy * long * 1.3],
            [x - uy * long * 0.6, y + ux * long * 0.6],
            [x + uy * long * 0.6, y - ux * long * 0.6],
        ]
    };
    overlay.triangle(head(r - 2.5 * s, 31.0 * s), MARK_EDGE);
    overlay.triangle(head(r, 25.0 * s), HUD_WARN);
    // Above the ring: below it is the flame of the own engine.
    let size = (24.0 * s).round();
    text_centre(overlay, cx, cy - 222.0 * s, size, HUD_WARN, "MISSILE");
}
