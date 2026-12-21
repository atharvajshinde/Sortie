//! Modern tactical fighter Head-Up Display (HUD), drawn via [`Overlay`].
//!
//! Supports F-16C Block 50 style HUD modes (`NAV`, `EEGS` gunnery, `SRM` AIM-9)
//! with pitch ladder, artificial horizon, flight-path marker, airspeed/Mach,
//! altitude/AGL, heading compass, AoA, G-load, throttle/afterburner bar,
//! target designator box, EEGS funnel + lead pipper, AIM-9 seeker & DLZ,
//! and advisory warnings in a single batched draw call.

use crate::color::Rgba8;
use crate::overlay::Overlay;

/// Active F-16C HUD master/weapon mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HudMode {
    /// Navigation mode (clean flight symbology + steerpoint cue).
    #[default]
    Nav,
    /// Air-to-air M61A1 gunnery mode (EEGS funnel + LCOS lead pipper).
    Gun,
    /// Air-to-air short-range IR missile mode (AIM-9 seeker + DLZ).
    Aim9,
}

impl HudMode {
    /// Cycles `Nav -> Gun -> Aim9 -> Nav`.
    pub fn next(self) -> Self {
        match self {
            Self::Nav => Self::Gun,
            Self::Gun => Self::Aim9,
            Self::Aim9 => Self::Nav,
        }
    }

    /// Standard F-16 HUD mode tag.
    pub fn label(self) -> &'static str {
        match self {
            Self::Nav => "NAV",
            Self::Gun => "EEGS",
            Self::Aim9 => "SRM",
        }
    }
}

/// Projected screen-space cue for a real locked target aircraft.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudTargetCue {
    /// Normalized screen X (`0.0` left .. `1.0` right), may lie outside `0..1` if off-HUD.
    pub screen_u: f32,
    /// Normalized screen Y (`0.0` top .. `1.0` bottom).
    pub screen_v: f32,
    /// True if target is in front of the camera (`clip.w > 0`).
    pub in_front: bool,
    /// Slant range in metres.
    pub range_m: f32,
    /// Closing speed in m/s (`+` = closing).
    pub closure_mps: f32,
    /// Off-boresight angle in degrees.
    pub off_boresight_deg: f32,
    /// Optional ballistic gun lead pipper normalized screen `(u, v)`.
    pub gun_pipper_uv: Option<[f32; 2]>,
    /// True if this target is friendly.
    pub friendly: bool,
}

/// Optional navigation steerpoint cue (NAV mode).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudSteerpoint {
    /// Normalized screen `(u, v)` when in front of camera.
    pub screen_uv: Option<[f32; 2]>,
    /// Bearing to steerpoint in degrees `0..360`.
    pub bearing_deg: f32,
    /// Slant distance in metres.
    pub distance_m: f32,
    /// Short waypoint identifier (e.g. `"RWY34"` or `"CAP 1"`).
    pub label: &'static str,
}

/// AIM-9 Sidewinder seeker and Dynamic Launch Zone telemetry.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HudAim9Cue {
    /// Seeker azimuth offset from boresight in radians (`+` right).
    pub seeker_az_rad: f32,
    /// Seeker elevation offset from boresight in radians (`+` up).
    pub seeker_el_rad: f32,
    /// True when the IR seeker is locked onto a hot target.
    pub locked: bool,
    /// True when target is inside launch envelope and master arm is ON.
    pub in_shoot_zone: bool,
    /// Dynamic Launch Zone maximum range (m).
    pub r_max_m: f32,
    /// Dynamic Launch Zone no-escape range (m).
    pub r_ne_m: f32,
    /// Dynamic Launch Zone minimum range (m).
    pub r_min_m: f32,
}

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
    /// Active camera mode label (e.g. `"COCKPIT"`, `"CHASE"`, `"FLYBY"`).
    pub camera_label: &'static str,
    /// Show compact flight-controls legend at bottom right.
    pub show_help: bool,
    /// Active F-16 HUD mode (`NAV`, `EEGS`, `SRM`).
    pub mode: HudMode,
    /// Master Arm switch (`true` = ARM, `false` = SAFE).
    pub master_arm: bool,
    /// M61A1 cannon rounds remaining.
    pub gun_rounds: u16,
    /// AIM-9 missiles remaining.
    pub aim9_count: u8,
    /// Flares remaining.
    pub flares: u16,
    /// Locked real target cue (`None` if no target locked).
    pub target: Option<HudTargetCue>,
    /// Navigation steerpoint cue (`None` if none active).
    pub steerpoint: Option<HudSteerpoint>,
    /// AIM-9 seeker and DLZ cue.
    pub aim9: HudAim9Cue,
}

impl Default for HudState {
    fn default() -> Self {
        Self {
            heading_deg: 0.0,
            pitch_rad: 0.0,
            roll_rad: 0.0,
            alpha_rad: 0.0,
            beta_rad: 0.0,
            cas_kt: 0.0,
            mach: 0.0,
            altitude_m: 0.0,
            agl_m: 0.0,
            climb_mps: 0.0,
            nz_g: 1.0,
            throttle: 0.0,
            afterburner: 0.0,
            fuel_kg: 0.0,
            gear_deploy: 0.0,
            airbrake: 0.0,
            fbw_normal: true,
            crashed: false,
            vertical_fov_rad: 60f32.to_radians(),
            camera_label: "CHASE",
            show_help: false,
            mode: HudMode::Nav,
            master_arm: true,
            gun_rounds: 511,
            aim9_count: 2,
            flares: 30,
            target: None,
            steerpoint: None,
            aim9: HudAim9Cue::default(),
        }
    }
}

const HUD_GREEN: Rgba8 = Rgba8([56, 255, 108, 238]);
const HUD_DIM: Rgba8 = Rgba8([44, 210, 88, 170]);
const HUD_AB: Rgba8 = Rgba8([255, 162, 48, 245]);
const HUD_WARN: Rgba8 = Rgba8([255, 64, 48, 248]);
const HUD_FRIEND: Rgba8 = Rgba8([88, 210, 255, 240]);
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
    let bounds = [16.0, 16.0, w - 16.0, ht - 16.0];

    // 1. Boresight gun-cross at screen center.
    draw_gun_cross(overlay, cx, cy, 3.0, 10.0);

    // 2. Flight Path Marker (velocity vector) shifted by +alpha down, +beta right.
    let fpm_x = (cx + h.beta_rad * px_per_rad).clamp(cx - w * 0.28, cx + w * 0.28);
    let fpm_y = (cy + h.alpha_rad * px_per_rad).clamp(cy - ht * 0.30, cy + ht * 0.30);
    draw_fpm(overlay, fpm_x, fpm_y, 6.0, 10.0);

    // 3. Artificial horizon + pitch ladder rungs (-30..+30 deg in 10 deg steps).
    let (sr, cr) = (-h.roll_rad).sin_cos();
    let mut draw_rung = |deg: i32, half_span: f32, gap: f32, color: Rgba8| {
        let dy_local = (h.pitch_rad - (deg as f32).to_radians()) * px_per_rad;
        if dy_local.abs() > ht * 0.34 {
            return;
        }
        // Rungs are solid above the horizon and dashed below it, as on real
        // fighter HUDs, so attitude reads at a glance.
        let to_screen = |lx: f32| (cx + lx * cr - dy_local * sr, cy + lx * sr + dy_local * cr);
        let dashes = if deg < 0 { 3 } else { 1 };
        for side in [-1.0_f32, 1.0_f32] {
            for k in 0..dashes {
                let span = half_span - gap;
                let a = gap + span * k as f32 / dashes as f32;
                let b = a + span / dashes as f32 * if dashes > 1 { 0.6 } else { 1.0 };
                let (x0, y0) = to_screen(side * a);
                let (x1, y1) = to_screen(side * b);
                overlay.line(x0, y0, x1, y1, 2.0, color);
            }
            if deg != 0 {
                // Short end tick pointing towards the horizon.
                let (x0, y0) = to_screen(side * half_span);
                let tick = if deg > 0 { 7.0 } else { -7.0 };
                overlay.line(x0, y0, x0 - tick * sr, y0 + tick * cr, 2.0, color);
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

    // 4. Mode-specific F-16C weapons / nav symbology.
    draw_mode_symbology(overlay, w, ht, cx, cy, px_per_rad, scale, bounds, h);

    // 5. Top Heading Tape Box (+ steerpoint caret in NAV mode).
    let hdg_box_w = 132.0;
    overlay.rect(cx - hdg_box_w * 0.5, 14.0, hdg_box_w, 28.0, HUD_BG);
    overlay.rect(cx - hdg_box_w * 0.5, 42.0, hdg_box_w, 2.0, HUD_GREEN);
    let hdg_str = format!("HDG {:03.0}", h.heading_deg.rem_euclid(360.0));
    overlay.shadowed_text(
        cx - 46.0,
        20.0,
        scale.max(2),
        HUD_GREEN,
        HUD_SHADOW,
        &hdg_str,
    );
    if let Some(sp) = &h.steerpoint {
        let mut rel_deg = (sp.bearing_deg - h.heading_deg + 540.0).rem_euclid(360.0) - 180.0;
        rel_deg = rel_deg.clamp(-30.0, 30.0);
        let caret_x = cx + (rel_deg / 30.0) * (hdg_box_w * 0.45);
        overlay.rect(caret_x - 3.0, 44.0, 6.0, 4.0, HUD_GREEN);
    }

    // 6. Left Airspeed / Mach / G / AoA / Mode & Arm Box.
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
    // Master Arm + Mode + Stores block (F-16 lower-left HUD data block).
    let arm_col = if h.master_arm { HUD_GREEN } else { HUD_AB };
    let wpn_str = match h.mode {
        HudMode::Nav => "NAV".to_owned(),
        HudMode::Gun => format!("EEGS {:03}", h.gun_rounds),
        HudMode::Aim9 => format!("SRM {}x9M", h.aim9_count),
    };
    overlay.shadowed_text(
        left_x,
        cy + 62.0,
        scale,
        arm_col,
        HUD_SHADOW,
        &format!("{}  {}", if h.master_arm { "ARM" } else { "SAFE" }, wpn_str),
    );
    overlay.shadowed_text(
        left_x,
        cy + 78.0,
        scale,
        HUD_DIM,
        HUD_SHADOW,
        &format!("FLR {:02}", h.flares),
    );

    // 7. Right Altitude / AGL / Climb Rate / Target Range Box.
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
    if let Some(tgt) = &h.target {
        let km = tgt.range_m / 1000.0;
        let vc_kt = tgt.closure_mps * 1.943844;
        overlay.shadowed_text(
            right_x,
            cy + 46.0,
            scale,
            if tgt.friendly { HUD_FRIEND } else { HUD_GREEN },
            HUD_SHADOW,
            &format!("RNG {:4.1} KM", km),
        );
        overlay.shadowed_text(
            right_x,
            cy + 62.0,
            scale,
            HUD_GREEN,
            HUD_SHADOW,
            &format!("VC  {:+4.0} KT", vc_kt),
        );
    } else if let Some(sp) = &h.steerpoint {
        overlay.shadowed_text(
            right_x,
            cy + 46.0,
            scale,
            HUD_GREEN,
            HUD_SHADOW,
            &format!("{} {:4.1} KM", sp.label, sp.distance_m / 1000.0),
        );
    }

    // 8. Bottom-Left Aircraft Systems & Throttle / Afterburner Bar.
    let bx = 18.0;
    let by = ht - 92.0;
    overlay.rect(bx - 6.0, by - 6.0, 290.0, 82.0, HUD_BG);
    overlay.shadowed_text(
        bx,
        by,
        scale,
        HUD_GREEN,
        HUD_SHADOW,
        &format!(
            "F-16C [{} | {} | {}]",
            h.camera_label,
            h.mode.label(),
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

    // 9. Center Warnings (PULL UP / AOA LIM / SHOOT / CRASHED).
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
    } else if h.mode == HudMode::Aim9 && h.aim9.in_shoot_zone && h.aim9_count > 0 {
        overlay.shadowed_text(cx - 34.0, cy + 76.0, 2, HUD_AB, HUD_SHADOW, "SHOOT");
    } else if aoa_deg > 22.5 {
        overlay.shadowed_text(cx - 50.0, cy + 76.0, 2, HUD_AB, HUD_SHADOW, "AOA LIM");
    }

    // 10. Bottom-Right Controls Legend (toggle with H).
    if h.show_help {
        draw_help_box(overlay, w, ht, scale);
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

    // 1. Boresight gun cross.
    if inside(cx, cy) {
        draw_gun_cross(overlay, cx, cy, 2.0, 7.0);
    }

    // 2. Flight path marker (velocity vector).
    let fpm_x = (cx + h.beta_rad * px_per_rad).clamp(lx0 + 12.0, lx1 - 12.0);
    let fpm_y = (cy + h.alpha_rad * px_per_rad).clamp(ly0 + 12.0, ly1 - 12.0);
    draw_fpm(overlay, fpm_x, fpm_y, 5.0, 7.0);

    // 3. Horizon line & pitch ladder inside the combiner glass.
    let (sr, cr) = (-h.roll_rad).sin_cos();
    let max_half = (lx1 - lx0) * 0.34;
    for deg in [-20, -10, 0, 10, 20] {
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

    // 4. Mode-specific weapon/target symbols clipped to the combiner glass.
    draw_mode_symbology(
        overlay,
        width as f32,
        height as f32,
        cx,
        cy,
        px_per_rad,
        1,
        [lx0, ly0, lx1, ly1],
        h,
    );

    // 5. Compact combiner readouts: heading top, airspeed left, altitude right, mode/Mach/G bottom.
    let mid_x = 0.5 * (lx0 + lx1);
    let mid_y = 0.5 * (ly0 + ly1);
    overlay.shadowed_text(
        mid_x - 14.0,
        ly0 + 2.0,
        1,
        HUD_GREEN,
        HUD_SHADOW,
        &format!("{:03.0}", h.heading_deg.rem_euclid(360.0)),
    );
    overlay.shadowed_text(
        lx0 + 2.0,
        mid_y - 4.0,
        1,
        HUD_GREEN,
        HUD_SHADOW,
        &format!("{:3.0}", h.cas_kt.clamp(0.0, 999.0)),
    );
    overlay.shadowed_text(
        (lx1 - 32.0).max(lx0 + 2.0),
        mid_y - 4.0,
        1,
        HUD_GREEN,
        HUD_SHADOW,
        &format!("{:4.0}", h.altitude_m.clamp(0.0, 9999.0)),
    );
    let mode_tag = match h.mode {
        HudMode::Nav => "NAV".to_owned(),
        HudMode::Gun => format!("GUN{:03}", h.gun_rounds),
        HudMode::Aim9 => format!("9M x{}", h.aim9_count),
    };
    overlay.shadowed_text(
        lx0 + 2.0,
        (ly1 - 22.0).max(ly0 + 2.0),
        1,
        if h.master_arm { HUD_GREEN } else { HUD_AB },
        HUD_SHADOW,
        &mode_tag,
    );
    overlay.shadowed_text(
        lx0 + 2.0,
        (ly1 - 12.0).max(ly0 + 2.0),
        1,
        HUD_GREEN,
        HUD_SHADOW,
        &format!("M{:4.2}", h.mach),
    );
    overlay.shadowed_text(
        (lx1 - 36.0).max(lx0 + 2.0),
        (ly1 - 12.0).max(ly0 + 2.0),
        1,
        if h.nz_g > 7.5 { HUD_WARN } else { HUD_GREEN },
        HUD_SHADOW,
        &format!("{:+3.1}G", h.nz_g),
    );
    if h.mode == HudMode::Aim9 && h.aim9.in_shoot_zone && h.aim9_count > 0 {
        overlay.shadowed_text(mid_x - 16.0, ly1 - 22.0, 1, HUD_AB, HUD_SHADOW, "SHOOT");
    }

    if h.show_help {
        let scale = (height as f32 / 720.0).clamp(1.0, 2.0).round() as u32;
        draw_help_box(overlay, width as f32, height as f32, scale);
    }
}

fn draw_fpm(overlay: &mut Overlay, x: f32, y: f32, r: f32, wing: f32) {
    overlay.circle(x, y, r, 2.0, HUD_GREEN);
    overlay.line(x - r - wing, y, x - r, y, 2.0, HUD_GREEN);
    overlay.line(x + r, y, x + r + wing, y, 2.0, HUD_GREEN);
    overlay.line(x, y - r, x, y - r - wing * 0.7, 2.0, HUD_GREEN);
}

fn draw_gun_cross(overlay: &mut Overlay, cx: f32, cy: f32, gap: f32, reach: f32) {
    overlay.line(cx - reach, cy, cx - gap, cy, 2.0, HUD_GREEN);
    overlay.line(cx + gap, cy, cx + reach, cy, 2.0, HUD_GREEN);
    overlay.line(cx, cy - reach, cx, cy - gap, 2.0, HUD_GREEN);
    overlay.line(cx, cy + gap, cx, cy + reach, 2.0, HUD_GREEN);
}

/// Clips segment `a`-`b` to the rectangle `[x0, y0, x1, y1]` (Liang-Barsky).
fn clip_segment(a: [f32; 2], b: [f32; 2], r: [f32; 4]) -> Option<([f32; 2], [f32; 2])> {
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

#[allow(clippy::too_many_arguments)]
fn draw_mode_symbology(
    overlay: &mut Overlay,
    w: f32,
    ht: f32,
    cx: f32,
    cy: f32,
    px_per_rad: f32,
    scale: u32,
    bounds: [f32; 4],
    h: &HudState,
) {
    let [bx0, by0, bx1, by1] = bounds;
    let inside = |x: f32, y: f32| x >= bx0 && x <= bx1 && y >= by0 && y <= by1;

    // 1. Target Designator (TD) box for any locked real aircraft.
    if let Some(tgt) = &h.target {
        let tx = tgt.screen_u * w;
        let ty = tgt.screen_v * ht;
        let col = if tgt.friendly { HUD_FRIEND } else { HUD_GREEN };
        if tgt.in_front && inside(tx, ty) {
            draw_box_outline(overlay, tx, ty, 14.0, 2.0, col);
            let rng_txt = format!("{:.1}K", tgt.range_m / 1000.0);
            if inside(tx + 16.0, ty - 4.0) {
                overlay.shadowed_text(tx + 16.0, ty - 4.0, scale, col, HUD_SHADOW, &rng_txt);
            }
        } else {
            // Edge-clamped target locator cue showing direction to off-HUD target.
            let dir_x = if tgt.in_front { tx - cx } else { cx - tx };
            let dir_y = if tgt.in_front { ty - cy } else { cy - ty };
            let len = dir_x.hypot(dir_y).max(1e-3);
            let ux = dir_x / len;
            let uy = dir_y / len;
            let r_x = (bx1 - bx0) * 0.42;
            let r_y = (by1 - by0) * 0.42;
            let px = (cx + ux * r_x).clamp(bx0 + 14.0, bx1 - 14.0);
            let py = (cy + uy * r_y).clamp(by0 + 14.0, by1 - 14.0);
            draw_diamond(overlay, px, py, 7.0, col);
            overlay.shadowed_text(
                px - 10.0,
                py + 10.0,
                scale,
                col,
                HUD_SHADOW,
                &format!("{:02.0}", tgt.off_boresight_deg.clamp(0.0, 180.0)),
            );
        }
    }

    match h.mode {
        HudMode::Nav => {
            if let Some(sp) = &h.steerpoint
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
            // F-16 EEGS funnel: two rails tracing a 9.45 m fighter wingspan from 300 m to 1,200 m.
            let wingspan_m = 9.45_f32;
            let samples = 14;
            let mut prev: [Option<[f32; 2]>; 2] = [None, None];
            for i in 0..samples {
                let frac = i as f32 / (samples - 1) as f32;
                let range_m = 300.0 + frac * 900.0;
                let tof = range_m / 980.0;
                let drop_rad = (0.5 * 9.81 * tof * tof) / range_m;
                let half_ang = (wingspan_m * 0.5) / range_m;
                let dy = (drop_rad + 0.012) * px_per_rad;
                let dx = half_ang * px_per_rad;
                for (k, side) in [-1.0_f32, 1.0_f32].into_iter().enumerate() {
                    let p = [cx + side * dx, cy + dy];
                    if let Some(q) = prev[k]
                        && let Some((a, b)) = clip_segment(q, p, bounds)
                    {
                        overlay.line(a[0], a[1], b[0], b[1], 2.0, HUD_DIM);
                    }
                    prev[k] = Some(p);
                }
            }
            // LCOS / EEGS ballistic lead pipper on locked target.
            if let Some(tgt) = &h.target
                && let Some([pu, pv]) = tgt.gun_pipper_uv
            {
                let px = pu * w;
                let py = pv * ht;
                if inside(px, py) {
                    let col = if tgt.range_m < 1400.0 {
                        HUD_AB
                    } else {
                        HUD_GREEN
                    };
                    draw_reticle_ring(overlay, px, py, 11.0, col);
                    overlay.rect(px - 1.5, py - 1.5, 3.0, 3.0, col);
                }
            }
        }
        HudMode::Aim9 => {
            // Caged/uncaged AIM-9 IR seeker diamond + outer FOV circle (2.5 deg cone).
            let sx = cx + h.aim9.seeker_az_rad * px_per_rad;
            let sy = cy - h.aim9.seeker_el_rad * px_per_rad;
            let cone_r = (2.5f32.to_radians() * px_per_rad).clamp(14.0, 44.0);
            if inside(cx, cy) {
                draw_reticle_ring(overlay, cx, cy, cone_r, HUD_DIM);
            }
            if inside(sx, sy) {
                let col = if h.aim9.locked { HUD_AB } else { HUD_GREEN };
                draw_diamond(overlay, sx, sy, if h.aim9.locked { 9.0 } else { 6.0 }, col);
                overlay.rect(sx - 1.5, sy - 1.5, 3.0, 3.0, col);
            }
            // Dynamic Launch Zone (DLZ) vertical bar on the right side of the HUD.
            if let Some(tgt) = &h.target
                && h.aim9.r_max_m > 100.0
            {
                let dlz_x = (bx1 - 24.0).min(cx + (bx1 - bx0) * 0.21);
                let dlz_h = (by1 - by0).min(180.0) * 0.55;
                let dlz_y0 = cy - dlz_h * 0.5;
                let scale_max = (h.aim9.r_max_m * 1.25).max(1000.0);
                let y_of = |r: f32| dlz_y0 + dlz_h * (1.0 - (r / scale_max).clamp(0.0, 1.0));
                let y_rmax = y_of(h.aim9.r_max_m);
                let y_rne = y_of(h.aim9.r_ne_m);
                let y_rmin = y_of(h.aim9.r_min_m);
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
                // Live target range caret
                let caret_col = if h.aim9.in_shoot_zone {
                    HUD_AB
                } else {
                    HUD_GREEN
                };
                overlay.rect(dlz_x - 14.0, y_tgt - 2.0, 10.0, 4.0, caret_col);
            }
        }
    }
}

fn draw_box_outline(overlay: &mut Overlay, cx: f32, cy: f32, half: f32, t: f32, color: Rgba8) {
    let full = half * 2.0;
    overlay.rect(cx - half, cy - half, full, t, color);
    overlay.rect(cx - half, cy + half - t, full, t, color);
    overlay.rect(cx - half, cy - half, t, full, color);
    overlay.rect(cx + half - t, cy - half, t, full, color);
}

fn draw_diamond(overlay: &mut Overlay, cx: f32, cy: f32, r: f32, color: Rgba8) {
    let pts = [
        [cx, cy - r],
        [cx + r, cy],
        [cx, cy + r],
        [cx - r, cy],
        [cx, cy - r],
    ];
    overlay.polyline(&pts, 2.0, color);
}

fn draw_reticle_ring(overlay: &mut Overlay, cx: f32, cy: f32, r: f32, color: Rgba8) {
    overlay.circle(cx, cy, r, 2.0, color);
}

fn draw_help_box(overlay: &mut Overlay, w: f32, ht: f32, scale: u32) {
    let hx = w - 344.0;
    let hy = ht - 104.0;
    overlay.rect(hx - 6.0, hy - 6.0, 336.0, 96.0, HUD_BG);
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
        hy + 15.0,
        scale,
        HUD_DIM,
        HUD_SHADOW,
        "SHIFT/CTRL THR  G GEAR  B BRK",
    );
    overlay.shadowed_text(
        hx,
        hy + 30.0,
        scale,
        HUD_DIM,
        HUD_SHADOW,
        "SPC GUN  ENT AIM-9  M MODE  X FLR",
    );
    overlay.shadowed_text(
        hx,
        hy + 45.0,
        scale,
        HUD_DIM,
        HUD_SHADOW,
        "1-4/V CAM  TAB TGT  F2 CONTROLS",
    );
    overlay.shadowed_text(
        hx,
        hy + 60.0,
        scale,
        HUD_DIM,
        HUD_SHADOW,
        "F FLCS  R AIR  T RWY  H HELP",
    );
}
