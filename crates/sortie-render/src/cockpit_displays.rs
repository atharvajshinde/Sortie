//! Live CPU-rasterised glass-cockpit avionics textures for `mfd_L`, `mfd_R`,
//! `rwr`, and `ded` display quads in `cockpit.glb`.
//!
//! Uses Sortie's built-in 5x8 bitmap font (`font.rs`) and reusable byte
//! buffers updated in-place via `Texture2d::update_sub_image` so rendering
//! incurs zero per-frame texture reallocations.

use sortie_gl::{Filter, Gl, GlError, Texture2d, TextureDesc, TextureFormat, Wrap};

use crate::font::{ADVANCE, FontAtlas, GLYPH_HEIGHT, GLYPH_WIDTH};
use crate::hud::HudState;

const MFD_SIZE: u32 = 128;
const RWR_SIZE: u32 = 96;
const DED_W: u32 = 128;
const DED_H: u32 = 64;

/// GPU textures + reusable scratch buffers for the four 3D cockpit displays.
#[derive(Debug)]
pub struct CockpitDisplays {
    font: FontAtlas,
    /// Left MFD (FCR / tactical radar & HSI scope).
    pub mfd_l: Texture2d,
    /// Right MFD (ENG / FUEL / FLCS / SMS page).
    pub mfd_r: Texture2d,
    /// Radar Warning Receiver scope.
    pub rwr: Texture2d,
    /// Up-front Data Entry Display.
    pub ded: Texture2d,
    buf_mfd_l: Vec<u8>,
    buf_mfd_r: Vec<u8>,
    buf_rwr: Vec<u8>,
    buf_ded: Vec<u8>,
}

impl CockpitDisplays {
    /// Allocates the four small RGBA8 display textures on the GPU.
    pub fn new(gl: &Gl) -> Result<Self, GlError> {
        let make = |w: u32, h: u32| {
            gl.create_texture_2d(&TextureDesc {
                width: w,
                height: h,
                format: TextureFormat::Rgba8,
                filter: Filter::Linear,
                wrap: Wrap::Clamp,
                anisotropy: 1.0,
                data: None,
            })
        };
        Ok(Self {
            font: FontAtlas::build(),
            mfd_l: make(MFD_SIZE, MFD_SIZE)?,
            mfd_r: make(MFD_SIZE, MFD_SIZE)?,
            rwr: make(RWR_SIZE, RWR_SIZE)?,
            ded: make(DED_W, DED_H)?,
            buf_mfd_l: vec![0u8; (MFD_SIZE * MFD_SIZE * 4) as usize],
            buf_mfd_r: vec![0u8; (MFD_SIZE * MFD_SIZE * 4) as usize],
            buf_rwr: vec![0u8; (RWR_SIZE * RWR_SIZE * 4) as usize],
            buf_ded: vec![0u8; (DED_W * DED_H * 4) as usize],
        })
    }

    /// Looks up the live display texture matching a §6.2 cockpit quad node name.
    pub fn texture_for_node(&self, name: &str) -> Option<&Texture2d> {
        match name {
            "mfd_L" => Some(&self.mfd_l),
            "mfd_R" => Some(&self.mfd_r),
            "rwr" => Some(&self.rwr),
            "ded" => Some(&self.ded),
            _ => None,
        }
    }

    /// Redraws all four avionics panels from `hud` telemetry and uploads them.
    pub fn update(&mut self, hud: &HudState) -> Result<(), GlError> {
        self.paint_mfd_left(hud);
        self.paint_mfd_right(hud);
        self.paint_rwr(hud);
        self.paint_ded(hud);

        self.mfd_l
            .update_sub_image(0, 0, MFD_SIZE, MFD_SIZE, &self.buf_mfd_l)?;
        self.mfd_r
            .update_sub_image(0, 0, MFD_SIZE, MFD_SIZE, &self.buf_mfd_r)?;
        self.rwr
            .update_sub_image(0, 0, RWR_SIZE, RWR_SIZE, &self.buf_rwr)?;
        self.ded
            .update_sub_image(0, 0, DED_W, DED_H, &self.buf_ded)?;
        Ok(())
    }

    fn paint_mfd_left(&mut self, h: &HudState) {
        let mut c = Canvas::new(&mut self.buf_mfd_l, MFD_SIZE, MFD_SIZE, &self.font);
        c.clear([8, 28, 16, 255]);
        c.rect_outline(2, 2, MFD_SIZE - 4, MFD_SIZE - 4, [52, 235, 110, 255]);
        let g = [56, 255, 118, 255];
        let dim = [28, 130, 62, 255];
        let amber = [255, 184, 52, 255];
        c.text(8, 6, 1, g, "HSI  CRM");
        c.text(
            86,
            6,
            1,
            amber,
            &format!("{:03.0}", h.heading_deg.rem_euclid(360.0)),
        );

        // Compass rose circle + heading lubber line + bank ticks.
        let cx = 64i32;
        let cy = 66i32;
        c.circle(cx, cy, 42, dim);
        c.circle(cx, cy, 24, dim);
        c.hline(cx - 42, cx + 42, cy, dim);
        c.vline(cx, cy - 42, cy + 42, dim);

        // Artificial horizon line rotating by roll.
        let (sr, cr) = (-h.roll_rad).sin_cos();
        let pitch_off = (h.pitch_rad.to_degrees() * 0.9).clamp(-20.0, 20.0);
        for d in -22i32..=22 {
            let x = cx + (d as f32 * cr - pitch_off * sr).round() as i32;
            let y = cy + (d as f32 * sr + pitch_off * cr).round() as i32;
            c.px(x, y, g);
        }
        // Center aircraft symbol.
        c.rect_fill(60, 65, 9, 2, amber);
        c.rect_fill(63, 62, 3, 5, amber);

        c.text(
            8,
            112,
            1,
            g,
            &format!("KT{:3.0}", h.cas_kt.clamp(0.0, 999.0)),
        );
        c.text(68, 112, 1, g, &format!("M{:4.2}", h.mach.clamp(0.0, 9.9)));
    }

    fn paint_mfd_right(&mut self, h: &HudState) {
        let mut c = Canvas::new(&mut self.buf_mfd_r, MFD_SIZE, MFD_SIZE, &self.font);
        c.clear([8, 28, 16, 255]);
        let g = [56, 255, 118, 255];
        let amber = [255, 178, 48, 255];
        let red = [255, 76, 56, 255];
        c.rect_outline(2, 2, MFD_SIZE - 4, MFD_SIZE - 4, [52, 235, 110, 255]);
        c.text(8, 6, 1, g, "ENG  FLCS");

        // Throttle / afterburner vertical bar.
        let thr_col = if h.afterburner > 0.05 { amber } else { g };
        c.text(
            10,
            22,
            1,
            thr_col,
            &format!("THR {:3.0}%", h.throttle * 100.0),
        );
        c.rect_outline(10, 34, 108, 10, g);
        let fill_w = (104.0 * h.throttle.clamp(0.0, 1.0)).round() as u32;
        if fill_w > 0 {
            c.rect_fill(12, 36, fill_w, 6, thr_col);
        }
        c.vline(12 + (104.0 * 0.75) as i32, 32, 46, amber);

        c.text(10, 50, 1, g, &format!("FUEL {:4.0}", h.fuel_kg.max(0.0)));
        c.text(
            10,
            62,
            1,
            g,
            &format!("ALT  {:4.0}M", h.altitude_m.clamp(0.0, 9999.0)),
        );
        c.text(
            10,
            74,
            1,
            if h.nz_g > 7.5 { red } else { g },
            &format!("G    {:+4.1}", h.nz_g),
        );
        c.text(
            10,
            86,
            1,
            g,
            &format!("AOA  {:4.1}", h.alpha_rad.to_degrees()),
        );
        let gear = if h.gear_deploy > 0.9 {
            "DN"
        } else if h.gear_deploy < 0.1 {
            "UP"
        } else {
            "TR"
        };
        c.text(
            10,
            102,
            1,
            if h.gear_deploy > 0.9 { amber } else { g },
            &format!("GR:{gear} AB:{:2.0}", h.afterburner * 100.0),
        );
        c.text(
            10,
            114,
            1,
            if h.fbw_normal { g } else { amber },
            if h.fbw_normal {
                "LAW: NORM"
            } else {
                "LAW: DIR"
            },
        );
    }

    fn paint_rwr(&mut self, h: &HudState) {
        let mut c = Canvas::new(&mut self.buf_rwr, RWR_SIZE, RWR_SIZE, &self.font);
        c.clear([6, 22, 12, 255]);
        let g = [56, 255, 118, 255];
        let dim = [28, 128, 60, 255];
        let cx = (RWR_SIZE / 2) as i32;
        let cy = (RWR_SIZE / 2) as i32;
        c.circle(cx, cy, 42, g);
        c.circle(cx, cy, 26, dim);
        c.circle(cx, cy, 10, dim);
        c.hline(cx - 42, cx + 42, cy, dim);
        c.vline(cx, cy - 42, cy + 42, dim);
        // Center aircraft crosshair.
        c.rect_fill(cx as u32 - 1, cy as u32 - 1, 3, 3, g);
        c.text(6, 5, 1, g, "RWR");
        if h.agl_m < 140.0 {
            c.text(58, 82, 1, [255, 76, 56, 255], "LOW");
        } else {
            c.text(60, 82, 1, dim, "CLR");
        }
    }

    fn paint_ded(&mut self, h: &HudState) {
        let mut c = Canvas::new(&mut self.buf_ded, DED_W, DED_H, &self.font);
        c.clear([6, 20, 10, 255]);
        let g = [88, 255, 128, 255];
        let amber = [255, 190, 64, 255];
        c.rect_outline(1, 1, DED_W - 2, DED_H - 2, [40, 180, 84, 255]);
        c.text(6, 6, 1, g, "UHF 251.00  STPT 1");
        c.text(
            6,
            20,
            1,
            amber,
            &format!(
                "HDG {:03.0}  M {:4.2}",
                h.heading_deg.rem_euclid(360.0),
                h.mach
            ),
        );
        c.text(
            6,
            34,
            1,
            g,
            &format!("ALT {:5.0}M  AGL {:4.0}", h.altitude_m, h.agl_m),
        );
        c.text(
            6,
            48,
            1,
            if h.fbw_normal { g } else { amber },
            &format!(
                "VSI {:+4.0}  {}",
                h.climb_mps,
                if h.fbw_normal { "FLCS" } else { "DRCT" }
            ),
        );
    }
}

struct Canvas<'a> {
    buf: &'a mut [u8],
    w: u32,
    h: u32,
    font: &'a FontAtlas,
}

impl<'a> Canvas<'a> {
    fn new(buf: &'a mut [u8], w: u32, h: u32, font: &'a FontAtlas) -> Self {
        Self { buf, w, h, font }
    }

    fn clear(&mut self, rgba: [u8; 4]) {
        for p in self.buf.as_chunks_mut::<4>().0 {
            *p = rgba;
        }
    }

    fn px(&mut self, x: i32, y: i32, rgba: [u8; 4]) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let i = ((y as u32 * self.w + x as u32) * 4) as usize;
        self.buf[i..i + 4].copy_from_slice(&rgba);
    }

    fn rect_fill(&mut self, x: u32, y: u32, rw: u32, rh: u32, rgba: [u8; 4]) {
        for py in y..y.saturating_add(rh).min(self.h) {
            for px in x..x.saturating_add(rw).min(self.w) {
                self.px(px as i32, py as i32, rgba);
            }
        }
    }

    fn rect_outline(&mut self, x: u32, y: u32, rw: u32, rh: u32, rgba: [u8; 4]) {
        if rw == 0 || rh == 0 {
            return;
        }
        self.hline(x as i32, (x + rw - 1) as i32, y as i32, rgba);
        self.hline(x as i32, (x + rw - 1) as i32, (y + rh - 1) as i32, rgba);
        self.vline(x as i32, y as i32, (y + rh - 1) as i32, rgba);
        self.vline((x + rw - 1) as i32, y as i32, (y + rh - 1) as i32, rgba);
    }

    fn hline(&mut self, x0: i32, x1: i32, y: i32, rgba: [u8; 4]) {
        for x in x0.min(x1)..=x0.max(x1) {
            self.px(x, y, rgba);
        }
    }

    fn vline(&mut self, x: i32, y0: i32, y1: i32, rgba: [u8; 4]) {
        for y in y0.min(y1)..=y0.max(y1) {
            self.px(x, y, rgba);
        }
    }

    fn circle(&mut self, cx: i32, cy: i32, r: i32, rgba: [u8; 4]) {
        let mut x = r;
        let mut y = 0;
        let mut err = 1 - r;
        while x >= y {
            for (dx, dy) in [
                (x, y),
                (y, x),
                (-y, x),
                (-x, y),
                (-x, -y),
                (-y, -x),
                (y, -x),
                (x, -y),
            ] {
                self.px(cx + dx, cy + dy, rgba);
            }
            y += 1;
            if err < 0 {
                err += 2 * y + 1;
            } else {
                x -= 1;
                err += 2 * (y - x + 1);
            }
        }
    }

    fn text(&mut self, x: u32, y: u32, scale: u32, rgba: [u8; 4], s: &str) {
        let mut cursor = x;
        for ch in s.chars() {
            for gy in 0..GLYPH_HEIGHT {
                for gx in 0..GLYPH_WIDTH {
                    if self.font.glyph_inked(ch, gx, gy) {
                        self.rect_fill(cursor + gx * scale, y + gy * scale, scale, scale, rgba);
                    }
                }
            }
            cursor += ADVANCE * scale;
        }
    }
}
