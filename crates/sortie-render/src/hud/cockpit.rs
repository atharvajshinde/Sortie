//! Collimated cockpit combiner-glass HUD and forward FLIR picture projection.

use crate::color::Rgba8;
use crate::font::Face;
use crate::overlay::Overlay;
use crate::sensor::Picture;

use super::flight::draw_hud;
use super::overlays::draw_help_box;
use super::primitives::{
    HUD_AB, HUD_DIM, HUD_GREEN, HUD_WARN, clip_segment, draw_fpm, draw_gun_cross, draw_hit_marker,
    draw_landing, hud_text, hud_text_centre, hud_text_right,
};
use super::simple::draw_marks;
use super::weapons::{draw_mode_symbology, weapon_cue, weapon_text};
use super::{HudState, HudStyle};

/// Brightness of the HUD with its switch at night, as a share of that by day.
const NIGHT_HUD: f32 = 0.45;

/// The picture of the camera that looks ahead, on the glass of the HUD.
/// `fov_rad` is that of the view and that of the picture; `tone` is brightness
/// and contrast.
pub(crate) fn draw_picture(
    overlay: &mut Overlay,
    height: u32,
    ([x0, y0, x1, y1], [cx, cy]): ([f32; 4], [f32; 2]),
    picture: &Picture,
    fov_rad: (f32, f32),
    [brightness, contrast]: [f32; 2],
) {
    /// Patches across the glass.
    const ACROSS: usize = 48;
    let step = (x1 - x0) / ACROSS as f32;
    if step < 1.0 {
        return;
    }
    let half = 0.5 * height as f32 * (0.5 * fov_rad.1).tan() / (0.5 * fov_rad.0).tan().max(0.05);
    for j in 0..((y1 - y0) / step) as usize {
        for i in 0..ACROSS {
            let (x, y) = (x0 + step * i as f32, y0 + step * j as f32);
            let at = [(x - cx) / half, (y - cy) / half].map(|v| 0.5 + 0.5 * v);
            if at.iter().any(|v| !(0.0..1.0).contains(v)) {
                continue;
            }
            let v = f32::from(picture.at(at[0], at[1])) / 255.0;
            let v = ((v - 0.5) * (0.5 + contrast) + 0.5).clamp(0.0, 1.0);
            let alpha = (150.0 * brightness * v) as u8;
            if alpha > 2 {
                overlay.rect(x, y, step, step, Rgba8([40, 255, 90, alpha]));
            }
        }
    }
}

/// Draws collimated cockpit HUD symbology aligned strictly inside the projected
/// 3D `hud_combiner` pixel rect `[min_x, min_y, max_x, max_y]`.
pub fn draw_cockpit_hud(
    overlay: &mut Overlay,
    width: u32,
    height: u32,
    h: &HudState,
    rect: [f32; 4],
    boresight_screen_xy: [f32; 2],
) {
    let [x0, y0, x1, y1] = rect;
    let pad = 6.0;
    let lx0 = x0 + pad;
    let ly0 = y0 + pad;
    let lx1 = x1 - pad;
    let ly1 = y1 - pad;
    if lx1 - lx0 < 40.0 || ly1 - ly0 < 40.0 {
        draw_hud(overlay, width, height, h);
        return;
    }

    let cx = boresight_screen_xy[0];
    let cy = boresight_screen_xy[1];
    let px_per_rad = (height as f32 * 0.5) / (h.vertical_fov_rad * 0.5).tan().max(0.1);
    let inside = |x: f32, y: f32| x >= lx0 && x <= lx1 && y >= ly0 && y <= ly1;

    let look = &h.look;
    if look.off {
        draw_help_box(overlay, width, height, h);
        return;
    }
    let bright = h.brightness * if look.night { NIGHT_HUD } else { 1.0 };
    overlay.set_opacity(bright);
    if h.style == HudStyle::Simple {
        let size = (width as f32, height as f32);
        draw_marks(overlay, size, [cx, cy], [cx, cy], h);
        overlay.set_opacity(1.0);
        draw_help_box(overlay, width, height, h);
        return;
    }
    if look.test {
        // Lines from corner to corner show whether the picture is square.
        for (a, b) in [([lx0, ly0], [lx1, ly1]), ([lx0, ly1], [lx1, ly0])] {
            overlay.line(a[0], a[1], b[0], b[1], 1.5, HUD_GREEN);
        }
        overlay.rect_outline(lx0, ly0, lx1 - lx0, ly1 - ly0, 1.5, HUD_GREEN);
    }

    // 1. Boresight gun cross.
    if inside(cx, cy) {
        draw_gun_cross(overlay, cx, cy, 2.0, 7.0);
        if h.style == HudStyle::Tactical && h.hit_marker > 0.0 {
            let hm_s = ((ly1 - ly0) / 280.0).clamp(0.65, 1.6);
            draw_hit_marker(overlay, cx, cy, hm_s, h.hit_marker);
        }
    }

    // 2. Flight path marker (velocity vector).
    let fpm_x = (cx + h.beta_rad * px_per_rad).clamp(lx0 + 12.0, lx1 - 12.0);
    let fpm_y = (cy + h.alpha_rad * px_per_rad).clamp(ly0 + 12.0, ly1 - 12.0);
    if look.marker {
        draw_fpm(overlay, fpm_x, fpm_y, 5.0, 7.0);
    }
    if let Some(down) = look.reticle_rad {
        let y = cy + down * px_per_rad;
        if inside(cx, y) {
            overlay.circle(cx, y, 0.025 * px_per_rad, 1.5, HUD_GREEN);
            overlay.circle(cx, y, 1.0, 1.5, HUD_GREEN);
        }
    }
    draw_landing(overlay, [fpm_x, fpm_y], (lx1 - lx0) * 0.16, 1.4, h);

    // 3. Horizon line & pitch ladder inside the combiner glass.
    let (sr, cr) = (-h.roll_rad).sin_cos();
    let max_half = (lx1 - lx0) * 0.34;
    let rungs: &[i32] = if look.ladder {
        &[-20, -10, 0, 10, 20]
    } else {
        &[]
    };
    for &deg in rungs {
        let dy_local = (h.pitch_rad - (deg as f32).to_radians()) * px_per_rad;
        let span = if deg == 0 { max_half } else { max_half * 0.62 };
        let color = if deg == 0 { HUD_GREEN } else { HUD_DIM };
        let to_screen = |lx: f32| (cx + lx * cr - dy_local * sr, cy + lx * sr + dy_local * cr);
        for side in [-1.0_f32, 1.0_f32] {
            let (x0, y0) = to_screen(side * 16.0);
            let (x1, y1) = to_screen(side * span.max(16.0));
            if let Some((a, b)) = clip_segment([x0, y0], [x1, y1], [lx0, ly0, lx1, ly1]) {
                overlay.line(a[0], a[1], b[0], b[1], 1.5, color);
            }
        }
    }

    // Text scales with the combiner's size on screen, not the viewport.
    let t = ((ly1 - ly0) * 0.075).clamp(9.0, 40.0).round();

    // 4. Mode-specific weapon/target symbols clipped to the combiner glass.
    draw_mode_symbology(
        overlay,
        width as f32,
        height as f32,
        cx,
        cy,
        px_per_rad,
        t,
        [lx0, ly0, lx1, ly1],
        h,
    );

    // 5. Compact combiner readouts: heading top, airspeed left, altitude
    //    right, mode, Mach and G along the bottom.
    let mid_x = 0.5 * (lx0 + lx1);
    let mid_y = 0.5 * (ly0 + ly1);
    let lh = t * 1.25;
    if look.scales {
        let heading = format!("{:03.0}", h.heading_deg.rem_euclid(360.0));
        hud_text_centre(overlay, mid_x, ly0 + 2.0, t, HUD_GREEN, &heading);
        let speed = if look.ground_speed {
            format!("G{:.0}", (h.ground_mps * 1.943_844).clamp(0.0, 999.0))
        } else {
            format!("{:.0}", h.cas_kt.clamp(0.0, 999.0))
        };
        hud_text(overlay, lx0 + 2.0, mid_y - t * 0.6, t, HUD_GREEN, &speed);
        let height = if look.radar_height {
            format!("R{:.0}", h.units.altitude(h.agl_m).0.clamp(0.0, 99_999.0))
        } else {
            let above_sea = h.units.altitude(h.altitude_m).0;
            format!("{:.0}", above_sea.clamp(0.0, 99_999.0))
        };
        hud_text_right(overlay, lx1 - 2.0, mid_y - t * 0.6, t, HUD_GREEN, &height);
    }
    if let Some(page) = &look.data {
        let small = (0.7 * t).round();
        for (i, line) in page.lines().enumerate() {
            let y = mid_y + lh * 1.2 + small * 1.2 * i as f32;
            hud_text_centre(overlay, mid_x, y, small, HUD_GREEN, line);
        }
    }
    let mode_tag = weapon_text(h);
    let bottom = (ly1 - lh).max(ly0 + 2.0);
    hud_text(
        overlay,
        lx0 + 2.0,
        bottom - lh,
        t,
        if h.master_arm || !h.armed {
            HUD_GREEN
        } else {
            HUD_AB
        },
        &mode_tag,
    );
    hud_text(
        overlay,
        lx0 + 2.0,
        bottom,
        t,
        HUD_GREEN,
        &format!("M {:.2}", h.mach),
    );
    hud_text_right(
        overlay,
        lx1 - 2.0,
        bottom,
        t,
        if h.nz_g > 7.5 { HUD_WARN } else { HUD_GREEN },
        &format!("{:+.1}G", h.nz_g),
    );
    let cue = if h.pull_up {
        Some(("PULL UP", HUD_WARN))
    } else {
        weapon_cue(h)
    };
    if let Some((cue, col)) = cue {
        let max_w = (lx1 - lx0 - 8.0).max(20.0);
        let raw_w = overlay.text_width(Face::Mono, t, cue);
        let cue_t = if raw_w > max_w {
            (t * (max_w / raw_w)).max(8.0)
        } else {
            t
        };
        let cue_y = (bottom - 2.1 * lh).max(ly0 + 2.0 + lh);
        hud_text_centre(overlay, mid_x, cue_y, cue_t, col, cue);
    }
    if let Some(r) = h.bomb.result {
        hud_text_centre(overlay, mid_x, ly0 + 2.0 + lh, t, HUD_GREEN, &r.text());
    }

    draw_help_box(overlay, width, height, h);
}
