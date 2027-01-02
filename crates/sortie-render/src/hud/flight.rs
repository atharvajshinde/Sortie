//! Full-screen fighter HUD (chase and external views) and heading tape.

use crate::color::Rgba8;
use crate::overlay::Overlay;
use crate::ui::{hud_scale, touch_dpi};

use super::overlays::{draw_crash_notice, draw_help_box};
use super::primitives::{
    HUD_AB, HUD_DIM, HUD_FRIEND, HUD_GREEN, HUD_WARN, draw_fpm, draw_gun_cross, draw_hit_marker,
    draw_landing, hud_text, hud_text_centre, hud_text_right,
};
use super::simple::draw_marks;
use super::weapons::{arm_text, draw_mode_symbology, weapon_cue, weapon_text};
use super::{HudState, HudSteering, HudStyle};

/// Appends the fighter HUD to `overlay` for a `width` x `height` viewport.
/// Green is HUD symbology; the key help at the bottom corner is a printed
/// card, because it is not part of the HUD.
pub fn draw_hud(overlay: &mut Overlay, width: u32, height: u32, h: &HudState) {
    let w = width as f32;
    let ht = height as f32;
    let cx = w * 0.5;
    let cy = ht * 0.5;
    let px_per_rad = (ht * 0.5) / (h.vertical_fov_rad * 0.5).tan().max(0.1);
    // Continuous scale from 720p, so 1080p and 4K keep the same proportions.
    let s = hud_scale(ht, touch_dpi());
    let big = (19.0 * s).round();
    let body = (14.0 * s).round();
    let small = (12.0 * s).round();
    let lw = (2.0 * s).max(1.5);
    let bounds = [16.0, 16.0, w - 16.0, ht - 16.0];

    if !h.show_symbology {
        if h.crashed {
            overlay.set_opacity(1.0);
            draw_crash_notice(overlay, w, ht, h.night_cards);
            overlay.set_opacity(h.brightness);
        }
        overlay.set_opacity(1.0);
        draw_help_box(overlay, width, height, h);
        return;
    }

    overlay.set_opacity(h.brightness);

    // The chase view that follows the aim circle is level and does not look
    // along the nose, so these marks go to where the nose is.
    let (nx, ny, roll, tilt) = match h.steering {
        Some(HudSteering::Circle { nose_uv, .. }) if h.camera_label == "CHASE" => {
            // Far outside the picture when the nose is behind the camera.
            let [u, v] = nose_uv.unwrap_or([-9.0; 2]);
            (u * w, v * ht, 0.0, h.roll_rad)
        }
        _ => (cx, cy, h.roll_rad, 0.0),
    };

    // 1. Gun cross. The camera sits beside the gun line, so it is not at the
    // nose mark.
    let [gx, gy] = h.gun_cross_uv.map_or([nx, ny], |[u, v]| [u * w, v * ht]);
    if h.style == HudStyle::Simple {
        draw_marks(overlay, (w, ht), [nx, ny], [gx, gy], h);
        overlay.set_opacity(1.0);
        if h.crashed {
            draw_crash_notice(overlay, w, ht, h.night_cards);
        }
        draw_help_box(overlay, width, height, h);
        return;
    }
    draw_gun_cross(overlay, gx, gy, 3.0 * s, 10.0 * s);
    if h.style == HudStyle::Tactical && h.hit_marker > 0.0 {
        draw_hit_marker(overlay, gx, gy, s, h.hit_marker);
    }

    // 2. Flight path marker (velocity vector) shifted by +alpha down, +beta right.
    let (sj, cj) = tilt.sin_cos();
    let fpm_x = (nx + (h.beta_rad * cj - h.alpha_rad * sj) * px_per_rad)
        .clamp(nx - w * 0.28, nx + w * 0.28);
    let fpm_y = (ny + (h.beta_rad * sj + h.alpha_rad * cj) * px_per_rad)
        .clamp(ny - ht * 0.30, ny + ht * 0.30);
    draw_fpm(overlay, fpm_x, fpm_y, 6.0 * s, 10.0 * s);
    draw_landing(overlay, [fpm_x, fpm_y], 46.0 * s, lw, h);

    // 3. Horizon and pitch ladder (-30..+30 deg in 10 deg steps).
    let (sr, cr) = (-roll).sin_cos();
    let mut draw_rung = |deg: i32, half_span: f32, gap: f32, color: Rgba8| {
        let dy_local = (h.pitch_rad - (deg as f32).to_radians()) * px_per_rad;
        if dy_local.abs() > ht * 0.34 {
            return;
        }
        // Rungs are solid above the horizon and dashed below it, as on real
        // fighter HUDs, so attitude reads at a glance.
        let to_screen = |lx: f32| (nx + lx * cr - dy_local * sr, ny + lx * sr + dy_local * cr);
        let dashes = if deg < 0 { 3 } else { 1 };
        for side in [-1.0_f32, 1.0_f32] {
            for k in 0..dashes {
                let span = half_span - gap;
                let a = gap + span * k as f32 / dashes as f32;
                let b = a + span / dashes as f32 * if dashes > 1 { 0.6 } else { 1.0 };
                let (x0, y0) = to_screen(side * a);
                let (x1, y1) = to_screen(side * b);
                overlay.line(x0, y0, x1, y1, lw, color);
            }
            if deg != 0 {
                // Short end tick pointing towards the horizon.
                let (x0, y0) = to_screen(side * half_span);
                let tick = if deg > 0 { 7.0 * s } else { -7.0 * s };
                overlay.line(x0, y0, x0 - tick * sr, y0 + tick * cr, lw, color);
            }
        }
        if deg != 0 {
            let label = format!("{}", deg.abs());
            let lx = half_span + 8.0 * s;
            let sx = nx + lx * cr - dy_local * sr;
            let sy = ny + lx * sr + dy_local * cr;
            if (sx - nx).abs() < w * 0.28 && (sy - ny).abs() < ht * 0.34 {
                hud_text(overlay, sx, sy - small * 0.6, small, color, &label);
            }
        }
    };
    draw_rung(0, 145.0 * s, 26.0 * s, HUD_GREEN);
    for deg in [-30, -20, -10, 10, 20, 30] {
        draw_rung(deg, 78.0 * s, 26.0 * s, HUD_DIM);
    }

    // 4. Mode-specific weapons / nav symbology.
    draw_mode_symbology(overlay, w, ht, nx, ny, px_per_rad, small, bounds, h);

    // 5. Heading tape across the top, with the steerpoint caret below it.
    draw_heading_tape(overlay, cx, 22.0 * s, s, h);

    // 6. Airspeed box and the data block under it, left of the ladder.
    let speed_right = cx - 196.0 * s;
    let box_w = 76.0 * s;
    let box_h = big * 1.45;
    let box_y = cy - box_h * 0.5;
    overlay.rect_outline(
        speed_right - box_w,
        box_y,
        box_w,
        box_h,
        lw * 0.75,
        HUD_GREEN,
    );
    hud_text_right(
        overlay,
        speed_right - 6.0 * s,
        box_y + (box_h - big * 1.17) * 0.5,
        big,
        HUD_GREEN,
        &format!("{:.0}", h.cas_kt.max(0.0)),
    );
    hud_text_right(
        overlay,
        speed_right - box_w - 5.0 * s,
        box_y + (box_h - small * 1.17) * 0.5,
        small,
        HUD_DIM,
        "KT",
    );
    let aoa_deg = h.alpha_rad.to_degrees();
    let g_col = if h.nz_g > 7.5 || h.nz_g < -1.5 {
        HUD_WARN
    } else {
        HUD_GREEN
    };
    let aoa_col = if aoa_deg > 20.0 { HUD_AB } else { HUD_GREEN };
    let left_x = speed_right - box_w;
    let line = body * 1.4;
    let mut y = box_y + box_h + 8.0 * s;
    hud_text(
        overlay,
        left_x,
        y,
        body,
        HUD_GREEN,
        &format!("M {:.2}", h.mach),
    );
    y += line;
    hud_text(
        overlay,
        left_x,
        y,
        body,
        g_col,
        &format!("G {:+.1}", h.nz_g),
    );
    y += line;
    hud_text(
        overlay,
        left_x,
        y,
        body,
        aoa_col,
        &format!("AOA {aoa_deg:.1}"),
    );
    y += line * 1.5;
    let wpn = weapon_text(h);
    if h.armed {
        let (col, text) = arm_text(h);
        hud_text(overlay, left_x, y, body, col, text);
        y += line;
    }
    hud_text(overlay, left_x, y, body, HUD_GREEN, &wpn);
    y += line;
    if h.armed {
        hud_text(
            overlay,
            left_x,
            y,
            body,
            HUD_DIM,
            &format!("FLR {:02}", h.flares),
        );
    }

    // 7. Altitude box and the data block under it, right of the ladder.
    let alt_left = cx + 196.0 * s;
    let alt_w = 88.0 * s;
    overlay.rect_outline(alt_left, box_y, alt_w, box_h, lw * 0.75, HUD_GREEN);
    hud_text_right(
        overlay,
        alt_left + alt_w - 6.0 * s,
        box_y + (box_h - big * 1.17) * 0.5,
        big,
        HUD_GREEN,
        &format!("{:.0}", h.units.altitude(h.altitude_m).0),
    );
    hud_text(
        overlay,
        alt_left + alt_w + 5.0 * s,
        box_y + (box_h - small * 1.17) * 0.5,
        small,
        HUD_DIM,
        h.units.altitude(0.0).1,
    );
    let low = h.agl_m < 120.0 && h.gear_deploy < 0.5;
    let mut y = box_y + box_h + 8.0 * s;
    hud_text(
        overlay,
        alt_left,
        y,
        body,
        if low { HUD_WARN } else { HUD_GREEN },
        &format!("R {:.0}", h.units.altitude(h.agl_m).0),
    );
    y += line;
    hud_text(
        overlay,
        alt_left,
        y,
        body,
        HUD_GREEN,
        &format!("VS {:+.0}", h.units.climb(h.climb_mps)),
    );
    y += line * 1.5;
    if let Some(tgt) = &h.target {
        let col = if tgt.friendly { HUD_FRIEND } else { HUD_GREEN };
        hud_text(
            overlay,
            alt_left,
            y,
            body,
            col,
            &tgt.range_text(|m| format!("RNG {:.1}", h.units.distance(m).0)),
        );
        y += line;
        hud_text(
            overlay,
            alt_left,
            y,
            body,
            HUD_GREEN,
            &format!("VC {:+.0}", tgt.closure_mps * 1.943_844),
        );
    } else if let Some(sp) = &h.steerpoint {
        hud_text(overlay, alt_left, y, body, HUD_GREEN, sp.label.as_str());
        y += line;
        hud_text(
            overlay,
            alt_left,
            y,
            body,
            HUD_GREEN,
            &format!(
                "{:.1} {}",
                h.units.distance(sp.distance_m).0,
                h.units.distance(0.0).1
            ),
        );
    }

    // 8. Warnings under the boresight, most urgent first.
    let warn = (22.0 * s).round();
    let wy = cy + 84.0 * s;
    if h.crashed {
        overlay.set_opacity(1.0);
        draw_crash_notice(overlay, w, ht, h.night_cards);
        overlay.set_opacity(h.brightness);
    } else if h.pull_up || (h.agl_m < 140.0 && h.climb_mps < -12.0 && h.gear_deploy < 0.5) {
        hud_text_centre(overlay, cx, wy, warn, HUD_WARN, "PULL UP");
    } else if let Some((cue, col)) = weapon_cue(h) {
        hud_text_centre(overlay, cx, wy, warn, col, cue);
    } else if aoa_deg > 22.5 {
        hud_text_centre(overlay, cx, wy, warn, HUD_AB, "AOA LIMIT");
    }

    if let Some(r) = h.bomb.result {
        hud_text_centre(overlay, cx, ht * 0.16, body, HUD_GREEN, &r.text());
    }

    // 9. Key card, which is not part of the HUD.
    overlay.set_opacity(1.0);
    draw_help_box(overlay, width, height, h);
}

/// Heading tape: ticks every 5 degrees across +-25 degrees, labels every 10
/// in tens of degrees (`30` = 300), the current heading boxed in the middle.
fn draw_heading_tape(overlay: &mut Overlay, cx: f32, y: f32, s: f32, h: &HudState) {
    let span_deg = 25.0;
    let half_w = 150.0 * s;
    let px_per_deg = half_w / span_deg;
    let hdg = h.heading_deg.rem_euclid(360.0);
    let lw = (1.5 * s).max(1.0);
    let small = (12.0 * s).round();
    let base = y + 22.0 * s;
    let first = ((hdg - span_deg) / 5.0).ceil() as i32;
    let last = ((hdg + span_deg) / 5.0).floor() as i32;
    for k in first..=last {
        let deg = k as f32 * 5.0;
        let x = cx + (deg - hdg) * px_per_deg;
        let major = k.rem_euclid(2) == 0;
        let len = if major { 8.0 * s } else { 4.0 * s };
        overlay.line(x, base, x, base - len, lw, HUD_GREEN);
        if major && (x - cx).abs() > 26.0 * s {
            let label = format!("{:02}", (deg.rem_euclid(360.0) / 10.0).round() as i32 % 36);
            hud_text_centre(
                overlay,
                x,
                base - 10.0 * s - small * 1.2,
                small,
                HUD_DIM,
                &label,
            );
        }
    }
    overlay.line(cx - half_w, base, cx + half_w, base, lw, HUD_DIM);
    let big = (16.0 * s).round();
    let bw = 46.0 * s;
    let bh = big * 1.4;
    let by = base - 10.0 * s - bh;
    overlay.rect_outline(cx - bw * 0.5, by, bw, bh, lw, HUD_GREEN);
    hud_text_centre(
        overlay,
        cx,
        by + (bh - big * 1.17) * 0.5,
        big,
        HUD_GREEN,
        &format!("{:03.0}", hdg.round() % 360.0),
    );
    if let Some(set) = h.heading_set_deg {
        // Two bars that stay at the end of the tape when it is further round.
        let rel = ((set - hdg + 540.0).rem_euclid(360.0) - 180.0).clamp(-span_deg, span_deg);
        let x = cx + rel * px_per_deg;
        for dx in [-3.0 * s, 3.0 * s] {
            overlay.polyline(&[[x + dx, base], [x + dx, base + 8.0 * s]], lw, HUD_GREEN);
        }
    }
    if let Some(sp) = &h.steerpoint {
        let rel =
            ((sp.bearing_deg - hdg + 540.0).rem_euclid(360.0) - 180.0).clamp(-span_deg, span_deg);
        let x = cx + rel * px_per_deg;
        let c = 5.0 * s;
        overlay.polyline(
            &[
                [x - c, base + 2.0 * c],
                [x, base + c * 0.4],
                [x + c, base + 2.0 * c],
            ],
            lw,
            HUD_GREEN,
        );
    }
}
