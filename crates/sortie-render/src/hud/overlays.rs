//! Auxiliary HUD overlays: flight data panel, notes, off-nose gaze, mouse
//! steering marks, mission guide, taxi warning, crash notice, and key help card.

use crate::font::Face;
use crate::overlay::Overlay;
use crate::ui::{Painter, Rect, hud_scale, touch_dpi};

use super::primitives::{
    GUIDE_MARK, HUD_AB, HUD_DIM, HUD_GREEN, HUD_WARN, PANEL_GLASS, STEER_MARK, STEER_SHADE,
    hud_text, hud_text_centre, hud_text_right,
};
use super::simple::{draw_missile_warning, draw_status};
use super::weapons::{arm_text, weapon_text};
use super::{HudGuide, HudState, HudSteering, HudStyle};

pub(super) fn draw_crash_notice(overlay: &mut Overlay, w: f32, ht: f32, night: bool) {
    draw_notice(
        overlay,
        w,
        ht,
        night,
        "Crashed",
        if touch_dpi().is_some() {
            "Menu starts again."
        } else {
            "Press R to restart airborne or T for the runway."
        },
    );
}

/// Flight data at the top right of every view, on see-through dark glass. Its
/// text is drawn at the screen's own resolution, so it stays readable where
/// the cockpit's displays do not. Returns the height at which it ends.
pub fn draw_flight_panel(overlay: &mut Overlay, width: u32, height: u32, h: &HudState) -> f32 {
    if !h.show_panel {
        return 0.0;
    }
    if h.style == HudStyle::Simple {
        draw_status(overlay, height, h);
        // Nothing at the right, where a notice may go.
        return 0.0;
    }
    let (w, ht) = (width as f32, height as f32);
    // By width too, to stay clear of the heading tape on narrow screens.
    let s = hud_scale(ht, touch_dpi()).min((w / 960.0).max(0.75));
    let (big, body, small) = ((25.0 * s).round(), (16.0 * s).round(), (13.0 * s).round());
    let (pad, col, line) = (9.0 * s, 98.0 * s, 20.0 * s);
    let pw = (3.0 * col + pad).round();
    let ph = (pad * 1.6 + small * 1.2 + big * 1.25 + 3.0 * line).round();
    let x0 = (w - 14.0 * s - pw).round();
    let y0 = (14.0 * s).round();
    overlay.set_opacity(1.0);
    overlay.rect(x0, y0, pw, ph, PANEL_GLASS);
    overlay.set_opacity(h.brightness);
    let left = |i: usize| x0 + pad + col * i as f32;

    let low = h.agl_m < 120.0 && h.gear_deploy < 0.5;
    let (altitude, unit) = h.units.altitude(h.altitude_m);
    let mut y = y0 + pad * 0.8;
    let heading = h.heading_deg.round().rem_euclid(360.0);
    for (i, (label, value)) in [
        ("SPD KT".to_owned(), format!("{:.0}", h.cas_kt.max(0.0))),
        (format!("ALT {unit}"), format!("{altitude:.0}")),
        ("HDG".to_owned(), format!("{heading:03.0}")),
    ]
    .iter()
    .enumerate()
    {
        hud_text(overlay, left(i), y, small, HUD_GREEN, label);
        hud_text(overlay, left(i), y + small * 1.2, big, HUD_GREEN, value);
    }
    y += small * 1.2 + big * 1.25;

    let g_col = if h.nz_g > 7.5 || h.nz_g < -1.5 {
        HUD_WARN
    } else {
        HUD_GREEN
    };
    let power = if h.afterburner > 0.05 {
        (format!("AB {:.0}%", h.afterburner * 100.0), HUD_AB)
    } else {
        (format!("THR {:.0}%", h.throttle * 100.0), HUD_GREEN)
    };
    let fuel_col = if h.fuel_low { HUD_WARN } else { HUD_GREEN };
    let gear = if h.gear_deploy > 0.9 {
        ("GEAR DN", HUD_GREEN)
    } else if h.gear_deploy < 0.1 {
        ("GEAR UP", HUD_GREEN)
    } else {
        ("GEAR ..", HUD_AB)
    };
    // Last cell: what is out of the ordinary, or the flares.
    let last = if !h.fbw_normal {
        ("FLCS DIR".to_owned(), HUD_AB)
    } else if !h.autopilot.is_empty() {
        (h.autopilot.to_owned(), HUD_GREEN)
    } else if h.airbrake > 0.02 {
        (format!("BRK {:.0}%", h.airbrake * 100.0), HUD_AB)
    } else if h.armed {
        (format!("FLR {:02}", h.flares), HUD_GREEN)
    } else {
        (String::new(), HUD_GREEN)
    };
    let arm = if h.armed {
        let (col, text) = arm_text(h);
        (text.to_owned(), col)
    } else {
        (String::new(), HUD_GREEN)
    };
    let rows = [
        [
            (format!("M {:.2}", h.mach), HUD_GREEN),
            (
                format!("R {:.0}", h.units.altitude(h.agl_m).0),
                if low { HUD_WARN } else { HUD_GREEN },
            ),
            (format!("G {:+.1}", h.nz_g), g_col),
        ],
        [
            power,
            (h.units.fuel(h.fuel_kg).to_uppercase(), fuel_col),
            (gear.0.to_owned(), gear.1),
        ],
        [(weapon_text(h), HUD_GREEN), arm, last],
    ];
    for row in &rows {
        for (i, (text, color)) in row.iter().enumerate() {
            hud_text(overlay, left(i), y, body, *color, text);
        }
        y += line;
    }
    overlay.set_opacity(1.0);
    y0 + ph
}

/// A centred notice card (after a crash).
fn draw_notice(overlay: &mut Overlay, w: f32, ht: f32, night: bool, title: &str, detail: &str) {
    let mut p = Painter::new(overlay, w as u32, ht as u32, night);
    let (m, t, u) = (p.m, p.t, p.m.unit);
    let tw = p
        .overlay
        .text_width(Face::Ui, m.body, detail)
        .max(p.overlay.text_width(Face::UiMedium, m.heading, title))
        .ceil()
        + 1.0;
    let (head, line) = ((m.heading * 1.5).round(), (m.body * 1.5).round());
    let pw = tw + 8.0 * u;
    let r = Rect::new(
        ((w - pw) * 0.5).round(),
        (ht * 0.5 + 24.0 * u).round(),
        pw,
        head + line + 5.0 * u,
    );
    p.card(r);
    let x = r.x + 4.0 * u;
    p.label(
        Rect::new(x, r.y + 2.5 * u, tw, head),
        Face::UiMedium,
        m.heading,
        t.ink,
        title,
    );
    p.label(
        Rect::new(x, r.y + 2.5 * u + head, tw, line),
        Face::Ui,
        m.body,
        t.dim,
        detail,
    );
}

/// Draws temporary status notes (e.g. weapon feedback, lock lost, kill notice)
/// across all views (cockpit, chase, padlock), and the missile warning of the
/// simple style.
pub fn draw_note(overlay: &mut Overlay, width: u32, height: u32, h: &HudState) {
    if h.style == HudStyle::Simple {
        draw_missile_warning(overlay, width, height, h);
    }
    if h.note.is_empty() || h.crashed {
        return;
    }
    let (w, ht) = (width as f32, height as f32);
    let t = (ht * 0.022).clamp(12.0, 40.0).round();
    let y = if h.bomb.result.is_some() {
        ht * 0.21
    } else {
        ht * 0.095
    };
    let col = if h.note_amber { HUD_AB } else { HUD_GREEN };
    overlay.set_opacity(h.brightness);
    hud_text_centre(overlay, w * 0.5, y, t, col, h.note);
    overlay.set_opacity(1.0);
}

/// Speed, height and horizon beside the view while the pilot looks away from
/// the HUD, with an arrow towards the nose and the name of the target.
pub fn draw_gaze(overlay: &mut Overlay, width: u32, height: u32, h: &HudState) {
    let Some(g) = h.gaze else {
        return;
    };
    let (w, ht) = (width as f32, height as f32);
    let t = (ht * 0.021).clamp(11.0, 40.0).round();
    let (cx, cy) = (0.5 * w, ht - t * 4.4);
    if !g.note.is_empty() {
        overlay.set_opacity(h.brightness);
        hud_text_centre(overlay, cx, ht * 0.16, t, HUD_GREEN, g.note);
    }
    let shown = ((g.off_nose_rad.to_degrees() - 32.0) / 14.0).clamp(0.0, 1.0);
    if shown <= 0.0 || h.crashed {
        return;
    }
    overlay.set_opacity(h.brightness * shown);
    let r = t * 1.7;
    overlay.circle(cx, cy, r, 1.5, HUD_DIM);
    // Horizon in the ring: bank turns it, pitch moves it up or down.
    let (s, c) = (-h.roll_rad).sin_cos();
    let down = (h.pitch_rad / 0.6).clamp(-0.85, 0.85) * r;
    let half = (r * r - down * down).max(0.0).sqrt();
    let at = |x: f32| (cx + x * c - down * s, cy + x * s + down * c);
    let (a, b) = (at(-half), at(half));
    overlay.line(a.0, a.1, b.0, b.1, 2.0, HUD_GREEN);
    overlay.line(cx - r * 0.35, cy, cx + r * 0.35, cy, 2.0, HUD_GREEN);

    let gap = r + t * 0.9;
    hud_text_right(
        overlay,
        cx - gap,
        cy - t * 0.6,
        t,
        HUD_GREEN,
        &format!("{:.0} KT", h.cas_kt.clamp(0.0, 999.0)),
    );
    let (alt, unit) = h.units.altitude(h.altitude_m);
    let altitude = format!("{:.0} {unit}", alt.clamp(0.0, 99_999.0));
    hud_text(overlay, cx + gap, cy - t * 0.6, t, HUD_GREEN, &altitude);
    if !g.label.is_empty() {
        hud_text_centre(overlay, cx, cy - r - t * 1.6, t, HUD_GREEN, g.label);
    }
    // The nose is on the other side from where the head has turned.
    let side = -g.yaw_rad.signum();
    let tip = cx + side * (gap + t * 7.0);
    for dy in [-0.45, 0.45] {
        overlay.line(tip, cy, tip - side * t * 0.6, cy + dy * t, 2.0, HUD_GREEN);
    }
}

/// Draws the aim circle and the nose, or the virtual stick, over any view.
pub fn draw_steering(overlay: &mut Overlay, width: u32, height: u32, h: &HudState) {
    let (w, ht) = (width as f32, height as f32);
    let s = hud_scale(ht, touch_dpi());
    let line = (1.8 * s).max(1.5);
    // Dark under light, to be seen on snow and at night.
    let ring = |o: &mut Overlay, x: f32, y: f32, r: f32| {
        o.circle(x, y, r, line + 2.0 * s, STEER_SHADE);
        o.circle(x, y, r, line, STEER_MARK);
    };
    overlay.set_opacity(h.brightness);
    match h.steering {
        None => {}
        Some(HudSteering::Circle {
            uv,
            in_front,
            nose_uv,
        }) => {
            let (mut x, mut y) = (uv[0] * w, uv[1] * ht);
            let edge = 26.0 * s;
            let outside = x < edge || y < edge || x > w - edge || y > ht - edge;
            if outside || !in_front {
                // At the edge, on the side where the circle is.
                let (dx, dy) = (x - 0.5 * w, y - 0.5 * ht);
                let far = (dx.abs() / (0.5 * w - edge)).max(dy.abs() / (0.5 * ht - edge));
                let k = 1.0 / far.max(1.0e-3);
                (x, y) = (0.5 * w + dx * k, 0.5 * ht + dy * k);
                ring(overlay, x, y, 6.0 * s);
            } else {
                ring(overlay, x, y, 15.0 * s);
            }
            if let Some([u, v]) = nose_uv {
                let (nx, ny) = (u * w, v * ht);
                for (color, extra) in [(STEER_SHADE, 2.0 * s), (STEER_MARK, 0.0)] {
                    let t = line + extra;
                    for (ax, ay) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                        let (a, b) = (3.0 * s, 8.0 * s);
                        let (x0, y0) = (nx + ax * a, ny + ay * a);
                        overlay.line(x0, y0, nx + ax * b, ny + ay * b, t, color);
                    }
                }
            }
        }
        Some(HudSteering::Stick { right, pull }) => {
            let r = 44.0 * s;
            let (cx, cy) = (0.5 * w, ht * 0.70);
            overlay.circle(cx, cy, r, line * 0.7, STEER_MARK);
            overlay.line(cx - 4.0 * s, cy, cx + 4.0 * s, cy, line * 0.7, STEER_MARK);
            overlay.line(cx, cy - 4.0 * s, cx, cy + 4.0 * s, line * 0.7, STEER_MARK);
            ring(overlay, cx + right * r, cy + pull * r, 5.0 * s);
        }
    }
    overlay.set_opacity(1.0);
}

/// The marker gives way to a locked target, which matters more.
pub(super) fn guide_shown(h: &HudState) -> bool {
    h.guide.is_some() && h.show_symbology && h.target.is_none() && !h.crashed
}

/// Where the marker goes, and the way its arrow points when the place itself
/// is outside the part of the picture that is free of cards.
pub(super) fn place_guide(g: &HudGuide, w: f32, ht: f32) -> ([f32; 2], Option<[f32; 2]>) {
    let (cx, cy) = (0.5 * w, 0.5 * ht);
    let (half_w, half_h) = (0.42 * w, 0.31 * ht);
    let (dx, dy) = (g.uv[0] * w - cx, g.uv[1] * ht - cy);
    let far = (dx.abs() / half_w).max(dy.abs() / half_h);
    if g.in_front && far <= 1.0 {
        return ([cx + dx, cy + dy], None);
    }
    let (x, y) = if g.in_front {
        (dx / far, dy / far)
    } else {
        // Behind, only the side to turn to matters.
        let slope = dy / dx.abs().max(1.0);
        (half_w.copysign(dx), (slope * half_w).clamp(-half_h, half_h))
    };
    let len = x.hypot(y).max(1.0);
    ([cx + x, cy + y], Some([x / len, y / len]))
}

/// Tells the pilot to taxi more slowly, in any view.
pub fn draw_taxi_hint(overlay: &mut Overlay, width: u32, height: u32, h: &HudState) {
    if !h.taxi_too_fast || h.crashed || !h.show_symbology {
        return;
    }
    let ht = height as f32;
    let size = (ht * 0.021).clamp(11.0, 40.0).round();
    let text = format!("SLOW DOWN  {:.0} KT", h.ground_mps * 1.943_844);
    overlay.set_opacity(h.brightness);
    hud_text_centre(
        overlay,
        0.5 * width as f32,
        ht * 0.20,
        size,
        HUD_GREEN,
        &text,
    );
    overlay.set_opacity(1.0);
}

/// Draws the mission's marker over any view: a diamond on the place, or an
/// arrow at the side to turn to, with its name and distance.
pub fn draw_guide(overlay: &mut Overlay, width: u32, height: u32, h: &HudState) {
    let Some(g) = h.guide.filter(|_| guide_shown(h)) else {
        return;
    };
    let (w, ht) = (width as f32, height as f32);
    let s = hud_scale(ht, touch_dpi());
    let ([x, y], arrow) = place_guide(&g, w, ht);
    let line = (2.2 * s).max(1.5);
    overlay.set_opacity(h.brightness);
    if let Some([ax, ay]) = arrow {
        let head = |r: f32| {
            let (bx, by) = (x - ax * r * 0.7, y - ay * r * 0.7);
            [
                [x + ax * r, y + ay * r],
                [bx - ay * r * 0.8, by + ax * r * 0.8],
                [bx + ay * r * 0.8, by - ax * r * 0.8],
            ]
        };
        overlay.triangle(head(17.0 * s), STEER_SHADE);
        overlay.triangle(head(13.0 * s), GUIDE_MARK);
    } else {
        let r = 12.0 * s;
        let points = [[x, y - r], [x + r, y], [x, y + r], [x - r, y], [x, y - r]];
        overlay.polyline(&points, line + 2.0 * s, STEER_SHADE);
        overlay.polyline(&points, line, GUIDE_MARK);
    }
    let (distance, unit) = h.units.distance(g.distance_m);
    let text = format!("{} {distance:.1} {unit}", g.label.as_str());
    let size = (14.0 * s).round();
    hud_text_centre(overlay, x, y + 19.0 * s, size, GUIDE_MARK, &text);
    overlay.set_opacity(1.0);
}

/// Bottom-right flight key card (toggle with H). When hidden, a small card
/// says how to show it, unless the player turned hints off.
pub(super) fn draw_help_box(overlay: &mut Overlay, width: u32, height: u32, h: &HudState) {
    // The card lies on the screen, not in the cockpit. It is always drawn last.
    overlay.set_lens(None, [width as f32, height as f32]);
    let mut p = Painter::new(overlay, width, height, h.night_cards);
    let u = p.m.unit;
    let line_h = (p.m.small * 1.6).round();
    let place = |pw: f32, ph: f32| {
        Rect::new(
            (width as f32 - 5.0 * u - pw).round(),
            (height as f32 - 5.0 * u - ph).round(),
            pw.round(),
            ph.round(),
        )
    };
    if !h.show_help {
        if h.show_hints {
            let label = if h.gamepad {
                "Gamepad controls"
            } else {
                "Flight keys"
            };
            let hint = [("H".to_owned(), label.to_owned())];
            let tw = p.overlay.text_width(Face::UiMedium, p.m.small, "H")
                + p.overlay.text_width(Face::Ui, p.m.small, label)
                + 1.5 * u;
            let r = place(tw + 5.0 * u, line_h + 2.0 * u);
            p.card(r);
            p.key_hints(r.x + 2.5 * u, r.y + u, tw + 2.0, &hint);
        }
        return;
    }
    let flight: [(&str, &str); 10] = if h.gamepad {
        [
            ("LS", "Pitch / roll"),
            ("RS", "Rudder"),
            ("L3 + RS", "Look around"),
            ("R3", "Center view"),
            ("LB / RB", "Throttle - / +"),
            ("LT", "Wheel brake"),
            ("D-pad Down", "Gear"),
            ("D-pad Left", "Airbrake"),
            ("Back", "Switch camera"),
            ("Start", "Pause"),
        ]
    } else {
        [
            ("Mouse", "Steer"),
            ("C + mouse", "Look"),
            ("W/S", "Pitch"),
            ("A/D", "Roll"),
            ("Q/E", "Yaw"),
            ("Shift/Ctrl", "Throttle"),
            ("G", "Gear"),
            ("B", "Airbrake"),
            ("O/J", "Canopy / tailhook"),
            ("F", "FLCS"),
        ]
    };
    let combat: [(&str, &str); 10] = if h.gamepad {
        [
            ("RT / A", "Fire gun"),
            ("B", "Missile / bomb"),
            ("Y", "Switch weapon"),
            ("D-pad Up", "Lock target"),
            ("D-pad Right", "Master arm"),
            ("X", "Flares & chaff"),
            ("I", "Auto-start"),
            ("R / T", "Restart"),
            ("F2 / F4", "Controls / music"),
            ("H", "Hide"),
        ]
    } else {
        [
            ("LMB / Space", "Fire gun"),
            ("RMB / Enter", "Missile / bomb"),
            ("M", "Switch weapon"),
            ("Tab", "Lock target"),
            ("N", "Master arm"),
            ("X", "Flares & chaff"),
            ("1-4 / V", "View"),
            ("R / T", "Restart"),
            ("F2 / F4", "Controls / music"),
            ("H", "Hide"),
        ]
    };
    let col_width = |items: &[(&str, &str)]| -> f32 {
        let mut widest = 0.0_f32;
        for &(k, a) in items {
            let w = p.overlay.text_width(Face::UiMedium, p.m.small, k)
                + 1.25 * u
                + p.overlay.text_width(Face::Ui, p.m.small, a);
            widest = widest.max(w);
        }
        ((widest + 4.0 * u) / u).ceil() * u
    };
    let col_l = col_width(&flight).max(40.0 * u);
    let col_r = col_width(&combat).max(44.0 * u);
    let gap = 4.0 * u;
    let rows = flight.len().max(combat.len());
    let head_h = line_h + u;
    let r = place(
        col_l + gap + col_r + 6.0 * u,
        head_h + rows as f32 * line_h + 4.0 * u,
    );
    p.card(r);
    let left_x = r.x + 3.0 * u;
    let right_x = left_x + col_l + gap;
    let head_y = r.y + 2.0 * u;
    let ink = p.t.ink;
    p.label(
        Rect::new(left_x, head_y, col_l, line_h),
        Face::UiMedium,
        p.m.small,
        ink,
        "Flight",
    );
    p.label(
        Rect::new(right_x, head_y, col_r, line_h),
        Face::UiMedium,
        p.m.small,
        ink,
        "Combat",
    );
    p.rule(left_x, head_y + line_h, col_l);
    p.rule(right_x, head_y + line_h, col_r);
    let body_y = head_y + head_h;
    for (col_x, col_w, items) in [(left_x, col_l, &flight[..]), (right_x, col_r, &combat[..])] {
        for (i, &(k, a)) in items.iter().enumerate() {
            let y = body_y + i as f32 * line_h;
            let pair = [(k.to_owned(), a.to_owned())];
            p.key_hints(col_x, y, col_w + u, &pair);
        }
    }
}
