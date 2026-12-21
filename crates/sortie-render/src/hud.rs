//! Modern tactical fighter Head-Up Display (HUD), drawn via [`Overlay`].
//!
//! Renders pitch ladder, artificial horizon, flight-path marker (velocity
//! vector), airspeed/Mach, altitude/AGL, heading compass, AoA, G-load,
//! throttle/afterburner bar and advisory warnings in a single batched draw call.

use crate::color::Rgba8;
use crate::overlay::Overlay;

/// HUD telemetry snapshot provided by the simulation for one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudState {
    /// True heading in degrees `0..360`.
    pub heading_deg: f32,
    /// Pitch angle in radians (`+` nose up).
    pub pitch_rad: f32,
    /// Bank/roll angle in radians (`+` right wing down).
    pub roll_rad: f32,
    /// Angle of attack in radians.
    pub alpha_rad: f32,
    /// Sideslip angle in radians.
    pub beta_rad: f32,
    /// Calibrated airspeed in knots.
    pub cas_kt: f32,
    /// Mach number.
    pub mach: f32,
    /// Altitude MSL in metres.
    pub altitude_m: f32,
    /// Height above terrain in metres.
    pub agl_m: f32,
    /// Vertical climb rate in m/s.
    pub climb_mps: f32,
    /// Normal load factor in G.
    pub nz_g: f32,
    /// Throttle command `0.0..=1.0`.
    pub throttle: f32,
    /// Afterburner stage `0.0..=1.0`.
    pub afterburner: f32,
    /// Remaining fuel in kg.
    pub fuel_kg: f32,
    /// Landing gear deployed fraction `0.0..=1.0`.
    pub gear_deploy: f32,
    /// Airbrake deployed fraction `0.0..=1.0`.
    pub airbrake: f32,
    /// True if FLCS Normal Law is active (`false` = Direct Law).
    pub fbw_normal: bool,
    /// True if aircraft has impacted ground.
    pub crashed: bool,
    /// Vertical field of view of the camera in radians (for pitch-ladder scaling).
    pub vertical_fov_rad: f32,
    /// Active camera mode label (e.g. `"HUD"`, `"CHASE"`, `"FREE"`).
    pub camera_label: &'static str,
    /// Show compact flight-controls legend at bottom right.
    pub show_help: bool,
}

const HUD_GREEN: Rgba8 = Rgba8([56, 255, 108, 238]);
const HUD_DIM: Rgba8 = Rgba8([44, 210, 88, 170]);
const HUD_AB: Rgba8 = Rgba8([255, 162, 48, 245]);
const HUD_WARN: Rgba8 = Rgba8([255, 64, 48, 248]);
const HUD_SHADOW: Rgba8 = Rgba8([0, 14, 6, 190]);
const HUD_BG: Rgba8 = Rgba8([4, 16, 10, 128]);

/// Appends the fighter HUD quads to `overlay` for a `width` x `height` viewport.
pub fn draw_hud(overlay: &mut Overlay, width: u32, height: u32, h: &HudState) {
    let w = width as f32;
    let ht = height as f32;
    let cx = w * 0.5;
    let cy = ht * 0.5;
    let px_per_rad = (ht * 0.5) / (h.vertical_fov_rad * 0.5).tan().max(0.1);
    let scale = (ht / 720.0).clamp(1.0, 2.0).round() as u32;

    // 1. Boresight gun-cross at screen center.
    overlay.rect(cx - 10.0, cy - 1.0, 7.0, 2.0, HUD_GREEN);
    overlay.rect(cx + 3.0, cy - 1.0, 7.0, 2.0, HUD_GREEN);
    overlay.rect(cx - 1.0, cy - 10.0, 2.0, 7.0, HUD_GREEN);
    overlay.rect(cx - 1.0, cy + 3.0, 2.0, 7.0, HUD_GREEN);

    // 2. Flight Path Marker (velocity vector) shifted by +alpha down, +beta right.
    let fpm_x = (cx + h.beta_rad * px_per_rad).clamp(cx - w * 0.28, cx + w * 0.28);
    let fpm_y = (cy + h.alpha_rad * px_per_rad).clamp(cy - ht * 0.30, cy + ht * 0.30);
    overlay.rect(fpm_x - 6.0, fpm_y - 6.0, 12.0, 2.0, HUD_GREEN);
    overlay.rect(fpm_x - 6.0, fpm_y + 4.0, 12.0, 2.0, HUD_GREEN);
    overlay.rect(fpm_x - 6.0, fpm_y - 6.0, 2.0, 12.0, HUD_GREEN);
    overlay.rect(fpm_x + 4.0, fpm_y - 6.0, 2.0, 12.0, HUD_GREEN);
    overlay.rect(fpm_x - 16.0, fpm_y - 1.0, 10.0, 2.0, HUD_GREEN);
    overlay.rect(fpm_x + 6.0, fpm_y - 1.0, 10.0, 2.0, HUD_GREEN);
    overlay.rect(fpm_x - 1.0, fpm_y - 13.0, 2.0, 7.0, HUD_GREEN);

    // 3. Artificial horizon + pitch ladder rungs (-30..+30 deg in 10 deg steps).
    let (sr, cr) = (-h.roll_rad).sin_cos();
    let mut draw_rung = |deg: i32, half_span: f32, gap: f32, color: Rgba8| {
        let dy_local = (h.pitch_rad - (deg as f32).to_radians()) * px_per_rad;
        if dy_local.abs() > ht * 0.34 {
            return;
        }
        let steps = if deg == 0 { 26 } else { 12 };
        for side in [-1.0_f32, 1.0_f32] {
            for s in 0..steps {
                let frac = s as f32 / (steps - 1).max(1) as f32;
                let lx = side * (gap + frac * (half_span - gap));
                let sx = cx + lx * cr - dy_local * sr;
                let sy = cy + lx * sr + dy_local * cr;
                if (sx - cx).abs() < w * 0.25 && (sy - cy).abs() < ht * 0.34 {
                    overlay.rect(sx - 1.5, sy - 1.5, 3.0, 3.0, color);
                }
            }
        }
        if deg != 0 {
            let label = format!("{deg:+}");
            let lx = half_span + 8.0;
            let sx = cx + lx * cr - dy_local * sr;
            let sy = cy + lx * sr + dy_local * cr;
            if (sx - cx).abs() < w * 0.28 && (sy - cy).abs() < ht * 0.34 {
                overlay.shadowed_text(sx, sy - 4.0, scale, color, HUD_SHADOW, &label);
            }
        }
    };
    draw_rung(0, 145.0, 26.0, HUD_GREEN);
    for deg in [-30, -20, -10, 10, 20, 30] {
        draw_rung(deg, 78.0, 26.0, HUD_DIM);
    }

    // 4. Top Heading Tape Box.
    let hdg_box_w = 112.0;
    overlay.rect(cx - hdg_box_w * 0.5, 14.0, hdg_box_w, 28.0, HUD_BG);
    overlay.rect(cx - hdg_box_w * 0.5, 42.0, hdg_box_w, 2.0, HUD_GREEN);
    let hdg_str = format!("HDG {:03.0}", h.heading_deg.rem_euclid(360.0));
    overlay.shadowed_text(
        cx - 42.0,
        20.0,
        scale.max(2),
        HUD_GREEN,
        HUD_SHADOW,
        &hdg_str,
    );

    // 5. Left Airspeed / Mach / G / AoA Box.
    let left_x = w * 0.14;
    overlay.rect(left_x - 8.0, cy - 36.0, 124.0, 32.0, HUD_BG);
    overlay.rect(left_x + 114.0, cy - 36.0, 2.0, 32.0, HUD_GREEN);
    overlay.shadowed_text(
        left_x,
        cy - 28.0,
        scale.max(2),
        HUD_GREEN,
        HUD_SHADOW,
        &format!("{:4.0} KT", h.cas_kt),
    );
    overlay.shadowed_text(
        left_x,
        cy + 8.0,
        scale,
        HUD_GREEN,
        HUD_SHADOW,
        &format!("M {:4.2}", h.mach),
    );
    let g_col = if h.nz_g > 7.5 || h.nz_g < -1.5 {
        HUD_WARN
    } else {
        HUD_GREEN
    };
    overlay.shadowed_text(
        left_x,
        cy + 24.0,
        scale,
        g_col,
        HUD_SHADOW,
        &format!("G {:+4.1}", h.nz_g),
    );
    let aoa_deg = h.alpha_rad.to_degrees();
    let aoa_col = if aoa_deg > 20.0 { HUD_AB } else { HUD_GREEN };
    overlay.shadowed_text(
        left_x,
        cy + 40.0,
        scale,
        aoa_col,
        HUD_SHADOW,
        &format!("AOA {:4.1}", aoa_deg),
    );

    // 6. Right Altitude / AGL / Climb Rate Box.
    let right_x = w * 0.86 - 124.0;
    overlay.rect(right_x - 8.0, cy - 36.0, 134.0, 32.0, HUD_BG);
    overlay.rect(right_x - 8.0, cy - 36.0, 2.0, 32.0, HUD_GREEN);
    overlay.shadowed_text(
        right_x,
        cy - 28.0,
        scale.max(2),
        HUD_GREEN,
        HUD_SHADOW,
        &format!("{:5.0} M", h.altitude_m),
    );
    overlay.shadowed_text(
        right_x,
        cy + 8.0,
        scale,
        if h.agl_m < 120.0 && h.gear_deploy < 0.5 {
            HUD_WARN
        } else {
            HUD_GREEN
        },
        HUD_SHADOW,
        &format!("AGL {:4.0} M", h.agl_m),
    );
    overlay.shadowed_text(
        right_x,
        cy + 24.0,
        scale,
        HUD_GREEN,
        HUD_SHADOW,
        &format!("VSI {:+4.0} M/S", h.climb_mps),
    );

    // 7. Bottom-Left Aircraft Systems & Throttle / Afterburner Bar.
    let bx = 18.0;
    let by = ht - 92.0;
    overlay.rect(bx - 6.0, by - 6.0, 276.0, 82.0, HUD_BG);
    overlay.shadowed_text(
        bx,
        by,
        scale,
        HUD_GREEN,
        HUD_SHADOW,
        &format!(
            "F-16C BLOCK 50  [{} | {}]",
            h.camera_label,
            if h.fbw_normal { "FLCS" } else { "DIRECT" }
        ),
    );
    let thr_col = if h.afterburner > 0.05 {
        HUD_AB
    } else {
        HUD_GREEN
    };
    let thr_txt = if h.afterburner > 0.05 {
        format!(
            "THR {:3.0}% [AB {:2.0}%]",
            h.throttle * 100.0,
            h.afterburner * 100.0
        )
    } else {
        format!("THR {:3.0}% [MIL]", h.throttle * 100.0)
    };
    overlay.shadowed_text(bx, by + 16.0, scale, thr_col, HUD_SHADOW, &thr_txt);
    overlay.rect(bx, by + 32.0, 180.0, 6.0, HUD_DIM);
    overlay.rect(
        bx,
        by + 32.0,
        180.0 * h.throttle.clamp(0.0, 1.0),
        6.0,
        thr_col,
    );
    overlay.rect(bx + 180.0 * 0.75, by + 30.0, 2.0, 10.0, HUD_GREEN);
    overlay.shadowed_text(
        bx,
        by + 46.0,
        scale,
        HUD_GREEN,
        HUD_SHADOW,
        &format!(
            "FUEL {:4.0} KG  GEAR:{}  BRK:{:2.0}%",
            h.fuel_kg,
            if h.gear_deploy > 0.9 {
                "DN"
            } else if h.gear_deploy < 0.1 {
                "UP"
            } else {
                ".."
            },
            h.airbrake * 100.0
        ),
    );

    // 8. Center Warnings (PULL UP / AOA LIM / CRASHED).
    if h.crashed {
        overlay.rect(cx - 170.0, cy + 72.0, 340.0, 34.0, HUD_BG);
        overlay.shadowed_text(
            cx - 154.0,
            cy + 80.0,
            2,
            HUD_WARN,
            HUD_SHADOW,
            "CRASHED - PRESS R OR T",
        );
    } else if h.agl_m < 140.0 && h.climb_mps < -12.0 && h.gear_deploy < 0.5 {
        overlay.shadowed_text(cx - 50.0, cy + 76.0, 2, HUD_WARN, HUD_SHADOW, "PULL UP");
    } else if aoa_deg > 22.5 {
        overlay.shadowed_text(cx - 50.0, cy + 76.0, 2, HUD_AB, HUD_SHADOW, "AOA LIM");
    }

    // 9. Bottom-Right Controls Legend (toggle with H).
    if h.show_help {
        let hx = w - 332.0;
        let hy = ht - 92.0;
        overlay.rect(hx - 6.0, hy - 6.0, 322.0, 82.0, HUD_BG);
        overlay.shadowed_text(
            hx,
            hy,
            scale,
            HUD_DIM,
            HUD_SHADOW,
            "W/S PITCH  A/D ROLL  Q/E YAW",
        );
        overlay.shadowed_text(
            hx,
            hy + 16.0,
            scale,
            HUD_DIM,
            HUD_SHADOW,
            "SHIFT/CTRL THROTTLE (+AB>75%)",
        );
        overlay.shadowed_text(
            hx,
            hy + 32.0,
            scale,
            HUD_DIM,
            HUD_SHADOW,
            "G GEAR  B AIRBRAKE  SPC BRAKE",
        );
        overlay.shadowed_text(
            hx,
            hy + 48.0,
            scale,
            HUD_DIM,
            HUD_SHADOW,
            "V VIEW F FLCS R AIR T RWY H HELP",
        );
    }
}
