//! Weapon mode symbology, gunsight funnel, Dynamic Launch Zone, and firing cues.

use sortie_core::stores::MissileMake;

use crate::color::Rgba8;
use crate::font::Face;
use crate::overlay::Overlay;
use crate::ui::{hud_scale, touch_dpi};

use super::overlays::guide_shown;
use super::primitives::{
    HUD_AB, HUD_CONTACT, HUD_DIM, HUD_FAINT, HUD_FRIEND, HUD_FRIEND_DIM, HUD_GREEN, HUD_WARN,
    clip_segment, draw_box_outline, draw_diamond, draw_reticle_ring, draw_seeker_brackets,
    draw_target_arrow, hud_text, hud_text_centre, hud_text_right,
};
use super::{FUNNEL_POINTS, GunSightMode, HudMode, HudState, HudStyle};

/// Launch zone of the selected missile: a bar on the right side of the HUD
/// with the target's range on it, and the time of the last AIM-120 below.
fn draw_launch_zone(
    overlay: &mut Overlay,
    text_px: f32,
    cx: f32,
    cy: f32,
    [bx0, by0, bx1, by1]: [f32; 4],
    h: &HudState,
) {
    // Dynamic Launch Zone (DLZ) vertical bar on the right side of the HUD.
    // In full-screen Chase view, place the bar cleanly to the right of the
    // altitude box; inside the narrow cockpit combiner glass, tuck it left of
    // the right-aligned altitude readout.
    let full_hud = (bx1 - bx0) > 600.0;
    let dlz_x = if full_hud {
        let s = hud_scale(by1 - by0 + 32.0, touch_dpi());
        (cx + 356.0 * s).min(bx1 - 18.0)
    } else {
        (bx1 - 38.0).min(cx + (bx1 - bx0) * 0.21)
    };
    let dlz_h = (by1 - by0).min(180.0) * 0.55;
    let dlz_y0 = cy - dlz_h * 0.5;
    if let Some((seeker_on, seconds)) = h.aim120_clock.filter(|_| h.mode == HudMode::Aim120) {
        let text = match h.style {
            HudStyle::Simple | HudStyle::Tactical => {
                if seeker_on {
                    format!("ACTIVE {seconds:.0}s")
                } else {
                    format!("GUIDE {seconds:.0}s")
                }
            }
            HudStyle::Minimal => {
                // A: until its own seeker is on. T: until it arrives.
                format!("{} {seconds:.0}", if seeker_on { "T" } else { "A" })
            }
        };
        let tw = overlay.text_width(Face::Mono, text_px, &text);
        let tx = dlz_x.clamp(bx0 + tw * 0.5 + 2.0, bx1 - tw * 0.5 - 2.0);
        hud_text_centre(overlay, tx, dlz_y0 + dlz_h + 6.0, text_px, HUD_GREEN, &text);
    }
    if let Some(tgt) = &h.target
        && h.missile.r_max_m > 100.0
    {
        let scale_max = (h.missile.r_max_m * 1.25).max(1000.0);
        let y_of = |r: f32| dlz_y0 + dlz_h * (1.0 - (r / scale_max).clamp(0.0, 1.0));
        let y_rmax = y_of(h.missile.r_max_m);
        let y_rne = y_of(h.missile.r_ne_m);
        let y_rmin = y_of(h.missile.r_min_m);
        let y_tgt = y_of(tgt.range_m);

        // Vertical range rail
        overlay.rect(dlz_x, dlz_y0, 2.0, dlz_h, HUD_DIM);
        // Rmax tick
        overlay.rect(dlz_x - 8.0, y_rmax, 10.0, 2.0, HUD_GREEN);
        // No-escape zone box (Rne..Rmin)
        let ne_h = (y_rmin - y_rne).max(2.0);
        overlay.rect(dlz_x - 8.0, y_rne, 8.0, 2.0, HUD_GREEN);
        overlay.rect(dlz_x - 8.0, y_rmin, 8.0, 2.0, HUD_GREEN);
        overlay.rect(dlz_x - 8.0, y_rne, 2.0, ne_h, HUD_GREEN);
        if h.style == HudStyle::Tactical {
            let label_px = (text_px * 0.72).clamp(8.0, 12.0).round();
            let max_w = overlay.text_width(Face::Mono, label_px, "MAX");
            if y_rmin - y_rmax > label_px * 1.4 && dlz_x - 16.0 - max_w > bx0 + 2.0 {
                hud_text_right(
                    overlay,
                    dlz_x - 16.0,
                    y_rmax - label_px * 0.55,
                    label_px,
                    HUD_DIM,
                    "MAX",
                );
                hud_text_right(
                    overlay,
                    dlz_x - 16.0,
                    y_rmin - label_px * 0.55,
                    label_px,
                    HUD_DIM,
                    "MIN",
                );
            }
        }
        // Live target range caret
        let in_range = h.missile.in_shoot_zone
            || (h.missile.r_min_m..=h.missile.r_max_m).contains(&tgt.range_m);
        let caret_col = if h.missile.in_shoot_zone || (h.style == HudStyle::Tactical && in_range) {
            HUD_AB
        } else {
            HUD_GREEN
        };
        if h.style == HudStyle::Tactical && in_range {
            overlay.rect(dlz_x - 15.0, y_tgt - 2.5, 12.0, 5.0, caret_col);
        } else {
            overlay.rect(dlz_x - 14.0, y_tgt - 2.0, 10.0, 4.0, caret_col);
        }
    }
}

/// What the HUD tells the pilot about firing now, and its colour.
pub(super) fn weapon_cue(h: &HudState) -> Option<(&'static str, Rgba8)> {
    if !h.armed {
        return None;
    }
    if h.style == HudStyle::Minimal {
        let shoot = match h.mode {
            HudMode::Nav => false,
            HudMode::Gun => {
                h.master_arm && h.gun_rounds > 0 && h.target.is_some_and(|t| t.gun_hits)
            }
            HudMode::Aim9 => h.missile.in_shoot_zone && h.aim9_count > 0,
            HudMode::Aim120 if h.aim120_count > 0 && h.target.is_none() => {
                return Some(("NO LOCK", HUD_AB));
            }
            HudMode::Aim120 => h.missile.in_shoot_zone && h.aim120_count > 0,
            HudMode::Bomb => {
                let low = h.bomb.count > 0 && h.bomb.fall_s > 0.0 && !h.bomb.arms;
                return low.then_some(("TOO LOW", HUD_AB));
            }
        };
        return shoot.then_some(("SHOOT", HUD_AB));
    }

    if h.mode == HudMode::Nav {
        return (h.target.is_none() && h.radar_hostiles > 0).then_some((
            if touch_dpi().is_some() {
                "TARGET TO LOCK"
            } else {
                "TAB TO LOCK"
            },
            HUD_DIM,
        ));
    }
    if !h.master_arm {
        let how = if touch_dpi().is_some() {
            "SAFE — MORE, ARM"
        } else {
            "SAFE — PRESS N"
        };
        return Some((how, HUD_AB));
    }
    match h.mode {
        HudMode::Nav => None,
        HudMode::Gun => {
            if h.gun_rounds == 0 {
                return Some(("GUN EMPTY", HUD_WARN));
            }
            if let Some(tgt) = h.target {
                if tgt.gun_hits {
                    Some(("SHOOT", HUD_AB))
                } else if tgt.range_m > 1_000.0 {
                    Some(("GET CLOSER", HUD_GREEN))
                } else if tgt.off_boresight_deg > 25.0 || !tgt.in_front {
                    Some(("TURN TO TARGET", HUD_GREEN))
                } else {
                    Some(match h.gun_sight {
                        GunSightMode::Lead => ("AIM AT RING", HUD_GREEN),
                        GunSightMode::Lcos => ("RING ON TARGET", HUD_GREEN),
                    })
                }
            } else if h.radar_hostiles > 0 {
                Some(("TAB TO LOCK", HUD_GREEN))
            } else {
                None
            }
        }
        HudMode::Aim9 => {
            if h.aim9_count == 0 {
                return Some((no_missile(h), HUD_WARN));
            }
            if h.missile.in_shoot_zone {
                return Some(("SHOOT", HUD_AB));
            }
            if h.missile.locked {
                if h.target.is_some_and(|t| t.range_m < h.missile.r_min_m) {
                    return Some(("TOO CLOSE", HUD_WARN));
                }
                return Some(("TOO FAR", HUD_GREEN));
            }
            if let Some(tgt) = h.target {
                if tgt.off_boresight_deg > 30.0 || !tgt.in_front {
                    Some(("TURN TO TARGET", HUD_GREEN))
                } else if (h.missile.ir_max_range_m > 100.0
                    && tgt.range_m > h.missile.ir_max_range_m)
                    || (h.missile.r_max_m > 100.0 && tgt.range_m > h.missile.r_max_m)
                    || tgt.range_m > 9_500.0
                {
                    Some(("TOO FAR", HUD_GREEN))
                } else if h.missile.r_min_m > 0.0 && tgt.range_m < h.missile.r_min_m {
                    Some(("TOO CLOSE", HUD_WARN))
                } else {
                    Some(("TARGET IN CIRCLE", HUD_GREEN))
                }
            } else if h.radar_hostiles > 0 {
                Some(("TAB TO LOCK", HUD_GREEN))
            } else {
                Some(("TARGET IN CIRCLE", HUD_DIM))
            }
        }
        HudMode::Aim120 => {
            if h.aim120_count == 0 {
                return Some((no_missile(h), HUD_WARN));
            }
            let Some(tgt) = h.target else {
                return Some(("TAB TO LOCK", HUD_AB));
            };
            if tgt.jammed {
                Some(("GET CLOSER", HUD_GREEN))
            } else if h.missile.in_shoot_zone {
                Some(("SHOOT", HUD_AB))
            } else if tgt.range_m < h.missile.r_min_m {
                Some(("TOO CLOSE", HUD_WARN))
            } else if tgt.range_m > h.missile.r_max_m {
                Some(("TOO FAR", HUD_GREEN))
            } else {
                Some(("TURN TO TARGET", HUD_GREEN))
            }
        }
        HudMode::Bomb => {
            if h.bomb.count == 0 {
                Some(("NO BOMBS", HUD_WARN))
            } else if h.bomb.fall_s > 0.0 && !h.bomb.arms {
                Some(("TOO LOW", HUD_WARN))
            } else {
                None
            }
        }
    }
}

/// What to say when the selected missiles are used up.
fn no_missile(h: &HudState) -> &'static str {
    match (h.missiles, h.mode) {
        (MissileMake::American, HudMode::Aim120) => "NO AIM-120",
        (MissileMake::American, _) => "NO AIM-9",
        (MissileMake::Indian, HudMode::Aim120) => "NO DERBY",
        (MissileMake::Indian, _) => "NO R-73",
    }
}

/// The master arm switch.
pub(super) fn arm_text(h: &HudState) -> (Rgba8, &'static str) {
    if h.master_arm {
        (HUD_GREEN, "ARM")
    } else {
        (HUD_AB, "SAFE")
    }
}

/// The selected weapon and how much of it is left.
pub(super) fn weapon_text(h: &HudState) -> String {
    match (h.style, h.mode) {
        (_, HudMode::Nav) => "NAV".to_owned(),
        (_, HudMode::Gun) => format!("GUN {:03}", h.gun_rounds),
        (HudStyle::Simple | HudStyle::Tactical, HudMode::Aim9) => {
            format!("{} ×{}", h.missiles.infrared(), h.aim9_count)
        }
        (HudStyle::Simple | HudStyle::Tactical, HudMode::Aim120) => {
            format!("{} ×{}", h.missiles.radar(), h.aim120_count)
        }
        (HudStyle::Simple | HudStyle::Tactical, HudMode::Bomb) => format!("BOMB ×{}", h.bomb.count),
        (HudStyle::Minimal, HudMode::Aim9) => {
            format!("{} ×{}", h.missiles.brief()[0], h.aim9_count)
        }
        (HudStyle::Minimal, HudMode::Aim120) => {
            format!("{} ×{}", h.missiles.brief()[1], h.aim120_count)
        }
        (HudStyle::Minimal, HudMode::Bomb) => format!("MK82 ×{}", h.bomb.count),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_mode_symbology(
    overlay: &mut Overlay,
    w: f32,
    ht: f32,
    cx: f32,
    cy: f32,
    px_per_rad: f32,
    text_px: f32,
    bounds: [f32; 4],
    h: &HudState,
) {
    let [bx0, by0, bx1, by1] = bounds;
    let inside = |x: f32, y: f32| x >= bx0 && x <= bx1 && y >= by0 && y <= by1;

    // 0. Unlocked radar contacts in Tactical mode (drawn beneath the locked TD box).
    if h.style == HudStyle::Tactical {
        let small_c = (text_px * 0.85).max(9.0).round();
        for c in h.contacts.iter().flatten() {
            let cx_c = c.screen_u * w;
            let cy_c = c.screen_v * ht;
            if !inside(cx_c, cy_c) {
                continue;
            }
            if c.friendly {
                overlay.circle(cx_c, cy_c, 6.0, 1.5, HUD_FRIEND_DIM);
            } else {
                draw_box_outline(overlay, cx_c, cy_c, 8.0, 1.5, HUD_CONTACT);
                let (d, unit) = h.units.distance(c.range_m);
                let rng_txt = format!("{d:.1}{}", &unit[..1]);
                let tw = overlay.text_width(Face::Mono, small_c, &rng_txt);
                if inside(cx_c + 11.0 + tw, cy_c + small_c * 0.5) {
                    hud_text(
                        overlay,
                        cx_c + 11.0,
                        cy_c - small_c * 0.55,
                        small_c,
                        HUD_CONTACT,
                        &rng_txt,
                    );
                }
            }
        }
    }

    // 1. Target Designator (TD) box for any locked real aircraft.
    if let Some(tgt) = &h.target {
        let tx = tgt.screen_u * w;
        let ty = tgt.screen_v * ht;
        let col = if tgt.friendly { HUD_FRIEND } else { HUD_GREEN };
        if tgt.in_front && inside(tx, ty) {
            draw_box_outline(overlay, tx, ty, 14.0, 2.0, col);
            let rng_txt = tgt.range_text(|m| {
                let (d, unit) = h.units.distance(m);
                format!("{d:.1}{}", &unit[..1])
            });
            if inside(tx + 16.0, ty - 4.0) {
                hud_text(
                    overlay,
                    tx + 16.0,
                    ty - text_px * 0.6,
                    text_px,
                    col,
                    &rng_txt,
                );
            }
        } else {
            // Directional edge-clamped target arrow + off-boresight degrees.
            let dir_x = if tgt.in_front { tx - cx } else { cx - tx };
            let dir_y = if tgt.in_front { ty - cy } else { cy - ty };
            let len = dir_x.hypot(dir_y).max(1e-3);
            let ux = dir_x / len;
            let uy = dir_y / len;
            let r_x = (bx1 - bx0) * 0.42;
            let r_y = (by1 - by0) * 0.42;
            let margin = 18.0;
            let px = (cx + ux * r_x).clamp(bx0 + margin, bx1 - margin);
            let py = (cy + uy * r_y).clamp(by0 + margin, by1 - margin);
            draw_target_arrow(overlay, px, py, ux, uy, 9.0, col);
            let deg_txt = format!("{:.0}°", tgt.off_boresight_deg.clamp(0.0, 180.0));
            let tw = overlay.text_width(Face::Mono, text_px, &deg_txt);
            let lx = (px - ux * 18.0).clamp(bx0 + tw * 0.5 + 2.0, bx1 - tw * 0.5 - 2.0);
            let ly = (py - uy * 18.0 - text_px * 0.55).clamp(by0 + 2.0, by1 - text_px * 1.2);
            hud_text_centre(overlay, lx, ly, text_px, col, &deg_txt);
        }
    }

    match h.mode {
        HudMode::Nav => {
            // The mission's own marker is already there.
            if !guide_shown(h)
                && let Some(sp) = &h.steerpoint
                && let Some([u, v]) = sp.screen_uv
            {
                let sx = u * w;
                let sy = v * ht;
                if inside(sx, sy) {
                    draw_diamond(overlay, sx, sy, 8.0, HUD_GREEN);
                }
            }
        }
        HudMode::Gun => {
            draw_funnel(overlay, w, ht, px_per_rad, bounds, h);
            // Lead aim circle or real LCOS pipper on locked target.
            if let Some(tgt) = &h.target
                && let Some([pu, pv]) = tgt.gun_pipper_uv
            {
                let px = pu * w;
                let py = pv * ht;
                let col = if tgt.gun_hits { HUD_AB } else { HUD_GREEN };
                if h.gun_sight == GunSightMode::Lead && tgt.in_front {
                    let tx = tgt.screen_u * w;
                    let ty = tgt.screen_v * ht;
                    let dx = px - tx;
                    let dy = py - ty;
                    let dist = dx.hypot(dy);
                    if dist > 26.0 {
                        let ux = dx / dist;
                        let uy = dy / dist;
                        let start = [tx + ux * 15.0, ty + uy * 15.0];
                        let end = [px - ux * 12.0, py - uy * 12.0];
                        if let Some((a, b)) = clip_segment(start, end, bounds) {
                            overlay.line(a[0], a[1], b[0], b[1], 1.25, HUD_DIM);
                        }
                    }
                }
                if inside(px, py) {
                    let ring_r = 11.0;
                    draw_reticle_ring(overlay, px, py, ring_r, col);
                    overlay.rect(px - 1.5, py - 1.5, 3.0, 3.0, col);
                    if h.gun_sight == GunSightMode::Lead {
                        let tick = 4.0;
                        for (ax, ay) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                            overlay.line(
                                px + ax * ring_r,
                                py + ay * ring_r,
                                px + ax * (ring_r + tick),
                                py + ay * (ring_r + tick),
                                2.0,
                                col,
                            );
                        }
                    }
                }
            }
        }
        HudMode::Aim9 => {
            // Caged/uncaged AIM-9 IR seeker diamond + outer FOV circle (2.5 deg cone).
            let sx = cx + h.missile.seeker_az_rad * px_per_rad;
            let sy = cy - h.missile.seeker_el_rad * px_per_rad;
            let cone_r = (2.5f32.to_radians() * px_per_rad).clamp(14.0, 44.0);
            if inside(cx, cy) {
                draw_reticle_ring(overlay, cx, cy, cone_r, HUD_DIM);
            }
            if inside(sx, sy) {
                let col = if h.missile.locked { HUD_AB } else { HUD_GREEN };
                draw_diamond(
                    overlay,
                    sx,
                    sy,
                    if h.missile.locked { 10.0 } else { 6.0 },
                    col,
                );
                if h.missile.locked {
                    draw_seeker_brackets(overlay, sx, sy, 13.5, 4.5, col);
                }
                overlay.rect(sx - 1.5, sy - 1.5, 3.0, 3.0, col);
            }
            draw_launch_zone(overlay, text_px, cx, cy, bounds, h);
        }
        HudMode::Aim120 => {
            draw_launch_zone(overlay, text_px, cx, cy, bounds, h);
        }
        HudMode::Bomb => {
            let Some([u, v]) = h.bomb.impact_uv.filter(|_| h.bomb.count > 0) else {
                return;
            };
            // Bomb fall line from the flight path marker down to the mark.
            let from = [cx + h.beta_rad * px_per_rad, cy + h.alpha_rad * px_per_rad];
            let to = [u * w, v * ht];
            let col = if h.bomb.arms { HUD_GREEN } else { HUD_AB };
            let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
            let len = dx.hypot(dy).max(1.0);
            let ring = 11.0;
            if len > 16.0 + ring {
                let at = |d: f32| [from[0] + dx / len * d, from[1] + dy / len * d];
                if let Some((a, b)) = clip_segment(at(16.0), at(len - ring), bounds) {
                    overlay.line(a[0], a[1], b[0], b[1], 2.0, col);
                    if !inside(to[0], to[1]) {
                        // The mark is below the glass: a bar across the end.
                        let (px, py) = (-dy / len * 8.0, dx / len * 8.0);
                        overlay.line(b[0] - px, b[1] - py, b[0] + px, b[1] + py, 2.0, col);
                    }
                }
            }
            if inside(to[0], to[1]) {
                draw_reticle_ring(overlay, to[0], to[1], ring, col);
                overlay.rect(to[0] - 1.5, to[1] - 1.5, 3.0, 3.0, col);
                if inside(to[0] + 60.0, to[1] + text_px) {
                    let fall = format!("{:.0} S", h.bomb.fall_s);
                    hud_text(
                        overlay,
                        to[0] + 18.0,
                        to[1] - text_px * 0.6,
                        text_px,
                        col,
                        &fall,
                    );
                }
            }
        }
    }
}

/// The gunsight funnel: two rails a fighter's wingspan apart, along the rounds
/// that a steady burst would have in the air. Wings that fill it are at the
/// distance where those rounds are.
fn draw_funnel(
    overlay: &mut Overlay,
    w: f32,
    ht: f32,
    px_per_rad: f32,
    bounds: [f32; 4],
    h: &HudState,
) {
    let mut points = [([0.0_f32; 2], 0.0_f32); FUNNEL_POINTS];
    let mut n = 0;
    for p in h.funnel.iter().flatten() {
        points[n] = ([p.uv[0] * w, p.uv[1] * ht], p.half_span_rad * px_per_rad);
        n += 1;
    }
    if n < 2 {
        return;
    }
    // One direction for the whole funnel, across the line from its near to its
    // far end, so the rails never cross when a turn reverses. In straight
    // flight, where the rounds bunch up, it hangs down.
    const HANG_PX: f32 = 20.0;
    let (near, far) = (points[0].0, points[n - 1].0);
    let (dx, dy) = (far[0] - near[0], far[1] - near[1]);
    // Just after a turn reverses the line folds back on itself and shows
    // nothing a pilot could use.
    let step = |w: &[([f32; 2], f32)]| (w[1].0[0] - w[0].0[0]).hypot(w[1].0[1] - w[0].0[1]);
    let path: f32 = points[..n].windows(2).map(step).sum();
    if path > 1.4 * dx.hypot(dy) + 12.0 {
        return;
    }
    let dy = dy + if dy < 0.0 { -HANG_PX } else { HANG_PX };
    let len = dx.hypot(dy);
    let side = [dy / len, -dx / len];
    let (rail_w, rail_col) = if h.gun_sight == GunSightMode::Lead {
        (1.4, HUD_FAINT)
    } else {
        (2.0, HUD_GREEN)
    };
    let mut last: Option<[[f32; 2]; 2]> = None;
    for &(at, half) in &points[..n] {
        let rails = [-half, half].map(|d| [at[0] + side[0] * d, at[1] + side[1] * d]);
        if let Some(prev) = last {
            for (from, to) in prev.into_iter().zip(rails) {
                if let Some((a, b)) = clip_segment(from, to, bounds) {
                    overlay.line(a[0], a[1], b[0], b[1], rail_w, rail_col);
                }
            }
        }
        last = Some(rails);
    }
}
