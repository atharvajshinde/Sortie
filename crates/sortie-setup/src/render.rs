//! Software RGBA renderer for the Sortie setup window using the embedded B612
//! cockpit font (`ab_glyph`). Needs no OpenGL, so it renders identically on
//! every system, including minimal Windows VMs and offscreen screenshot runs.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};

pub const WIDTH: u32 = 680;
pub const HEIGHT: u32 = 440;

const FONT_REGULAR: &[u8] = include_bytes!("../../../data/fonts/src/B612-Regular.ttf");
const FONT_BOLD: &[u8] = include_bytes!("../../../data/fonts/src/B612-Bold.ttf");

// Sortie cockpit-inspired palette (deep slate + amber instrumentation).
const BG_TOP: [u8; 3] = [13, 20, 28];
const BG_BOT: [u8; 3] = [9, 14, 21];
const CARD_BG: [u8; 3] = [20, 29, 41];
const CARD_BORDER: [u8; 3] = [44, 62, 82];
const FIELD_BG: [u8; 3] = [12, 18, 26];
const AMBER: [u8; 3] = [232, 168, 56];
const AMBER_HOVER: [u8; 3] = [245, 188, 78];
const TEXT_HI: [u8; 3] = [236, 241, 246];
const TEXT_MID: [u8; 3] = [164, 179, 196];
const TEXT_DIM: [u8; 3] = [110, 128, 148];
const GREEN: [u8; 3] = [92, 198, 132];
const RED: [u8; 3] = [226, 98, 92];
const BTN_SEC: [u8; 3] = [32, 45, 62];
const BTN_SEC_HOVER: [u8; 3] = [44, 61, 84];

/// Interactive rectangle in window pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

/// Interactive hitboxes computed for the current frame.
#[derive(Debug, Clone, Copy)]
pub struct Layout {
    pub dir_box: Rect,
    pub reset_btn: Rect,
    pub desktop_chk: Rect,
    pub primary_btn: Rect,
    pub secondary_btn: Rect,
}

pub const LAYOUT: Layout = Layout {
    dir_box: Rect::new(40, 152, 504, 38),
    reset_btn: Rect::new(554, 152, 86, 38),
    desktop_chk: Rect::new(40, 210, 260, 28),
    primary_btn: Rect::new(436, 366, 204, 42),
    secondary_btn: Rect::new(304, 366, 120, 42),
};

/// Visual state drawn by the setup window.
#[derive(Debug, Clone)]
pub enum ScreenState {
    Ready {
        version: Option<String>,
        size_label: Option<String>,
    },
    Installing {
        version: String,
        done_bytes: u64,
        total_bytes: u64,
        files_done: u64,
        files_total: u64,
        waiting: bool,
    },
    Done {
        version: String,
    },
    ConfirmUninstall {
        dir: String,
    },
    Uninstalled,
    Error(String),
}

/// Complete view model for one frame of the setup window.
#[derive(Debug, Clone)]
pub struct ViewModel {
    pub install_dir: String,
    pub editing_dir: bool,
    pub desktop_icon: bool,
    pub state: ScreenState,
    pub hover: (i32, i32),
}

/// Software RGBA canvas + embedded B612 fonts.
pub struct Canvas {
    pub rgba: Vec<u8>,
    regular: FontRef<'static>,
    bold: FontRef<'static>,
}

impl std::fmt::Debug for Canvas {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Canvas")
            .field("width", &WIDTH)
            .field("height", &HEIGHT)
            .finish_non_exhaustive()
    }
}

impl Canvas {
    pub fn new() -> Result<Self, String> {
        let regular = FontRef::try_from_slice(FONT_REGULAR)
            .map_err(|e| format!("embedded regular font: {e}"))?;
        let bold =
            FontRef::try_from_slice(FONT_BOLD).map_err(|e| format!("embedded bold font: {e}"))?;
        Ok(Self {
            rgba: vec![0u8; (WIDTH * HEIGHT * 4) as usize],
            regular,
            bold,
        })
    }

    pub fn draw(&mut self, vm: &ViewModel) {
        // Subtle vertical gradient background.
        for y in 0..HEIGHT {
            let t = y as f32 / HEIGHT as f32;
            let c = [
                lerp_u8(BG_TOP[0], BG_BOT[0], t),
                lerp_u8(BG_TOP[1], BG_BOT[1], t),
                lerp_u8(BG_TOP[2], BG_BOT[2], t),
            ];
            let row = (y * WIDTH * 4) as usize;
            for x in 0..WIDTH as usize {
                let i = row + x * 4;
                self.rgba[i] = c[0];
                self.rgba[i + 1] = c[1];
                self.rgba[i + 2] = c[2];
                self.rgba[i + 3] = 255;
            }
        }

        // Top aviation accent bar.
        self.fill_rect(Rect::new(0, 0, WIDTH as i32, 4), AMBER);

        // Header.
        self.draw_text("SORTIE", 40.0, 28.0, 30.0, true, TEXT_HI);
        let subtitle = match &vm.state {
            ScreenState::ConfirmUninstall { .. } | ScreenState::Uninstalled => "Uninstall Sortie",
            _ => "Modern jet combat simulator  |  Setup",
        };
        self.draw_text(subtitle, 40.0, 68.0, 14.0, false, TEXT_MID);

        if let Some(ver) = match &vm.state {
            ScreenState::Ready { version, .. } => version.as_deref(),
            ScreenState::Installing { version, .. } | ScreenState::Done { version } => {
                Some(version.as_str())
            }
            _ => None,
        } {
            let badge = format!("v{ver}");
            let bw = (self.measure_text(&badge, 14.0, true).ceil() as i32 + 24).max(76);
            let bx = 640 - bw;
            let badge_rect = Rect::new(bx, 32, bw, 26);
            self.fill_rect(badge_rect, CARD_BG);
            self.stroke_rect(badge_rect, AMBER);
            let tw = self.measure_text(&badge, 14.0, true);
            self.draw_text(
                &badge,
                bx as f32 + (bw as f32 - tw) * 0.5,
                38.0,
                14.0,
                true,
                AMBER,
            );
        }

        // Divider line.
        self.fill_rect(Rect::new(40, 102, 600, 1), CARD_BORDER);

        match &vm.state {
            ScreenState::ConfirmUninstall { dir } => {
                self.draw_uninstall_confirm(vm, dir);
            }
            ScreenState::Uninstalled => {
                self.draw_card(Rect::new(40, 130, 600, 190));
                self.draw_text("Sortie has been removed.", 60.0, 162.0, 20.0, true, GREEN);
                self.draw_text(
                    "Your settings, logbook, flight films and terrain packs were kept.",
                    60.0,
                    202.0,
                    14.0,
                    false,
                    TEXT_MID,
                );
                self.draw_button(LAYOUT.primary_btn, "Close", true, vm.hover);
            }
            _ => {
                self.draw_installer_body(vm);
            }
        }
    }

    fn draw_uninstall_confirm(&mut self, vm: &ViewModel, dir: &str) {
        self.draw_card(Rect::new(40, 130, 600, 190));
        self.draw_text(
            "Remove Sortie from this folder?",
            60.0,
            156.0,
            18.0,
            true,
            TEXT_HI,
        );
        self.draw_text(&truncate_path(dir, 56), 60.0, 192.0, 14.0, false, AMBER);
        self.draw_text(
            "Your settings, logbook, saved films and terrain packs will NOT be deleted.",
            60.0,
            236.0,
            13.0,
            false,
            TEXT_MID,
        );
        self.draw_button(LAYOUT.secondary_btn, "Cancel", false, vm.hover);
        self.draw_button(LAYOUT.primary_btn, "Uninstall", true, vm.hover);
    }

    fn draw_installer_body(&mut self, vm: &ViewModel) {
        let locked = matches!(
            vm.state,
            ScreenState::Installing { .. } | ScreenState::Done { .. }
        );

        // Install folder field.
        self.draw_text("Install folder", 40.0, 126.0, 14.0, true, TEXT_HI);
        let dir_rect = if locked {
            Rect::new(40, 152, 600, 38)
        } else {
            LAYOUT.dir_box
        };
        self.fill_rect(dir_rect, FIELD_BG);
        let border = if vm.editing_dir { AMBER } else { CARD_BORDER };
        self.stroke_rect(dir_rect, border);
        let mut shown = truncate_path(&vm.install_dir, if locked { 62 } else { 52 });
        if vm.editing_dir {
            shown.push('_');
        }
        self.draw_text(
            &shown,
            (dir_rect.x + 12) as f32,
            (dir_rect.y + 11) as f32,
            14.0,
            false,
            if locked { TEXT_DIM } else { TEXT_HI },
        );
        if !locked {
            self.draw_button(LAYOUT.reset_btn, "Default", false, vm.hover);
        }

        // Desktop icon checkbox.
        let box_rect = Rect::new(LAYOUT.desktop_chk.x, LAYOUT.desktop_chk.y + 4, 20, 20);
        self.fill_rect(box_rect, FIELD_BG);
        self.stroke_rect(
            box_rect,
            if vm.desktop_icon && !locked {
                AMBER
            } else {
                CARD_BORDER
            },
        );
        if vm.desktop_icon {
            self.fill_rect(
                Rect::new(box_rect.x + 4, box_rect.y + 4, 12, 12),
                if locked { TEXT_DIM } else { AMBER },
            );
        }
        self.draw_text(
            "Create desktop shortcut",
            (box_rect.x + 30) as f32,
            (box_rect.y + 2) as f32,
            14.0,
            false,
            if locked { TEXT_DIM } else { TEXT_HI },
        );

        // Status / progress panel.
        let panel = Rect::new(40, 256, 600, 88);
        self.draw_card(panel);
        match &vm.state {
            ScreenState::Ready {
                version,
                size_label,
            } => {
                let headline = match (version, size_label) {
                    (Some(v), Some(s)) => format!("Ready to install Sortie {v} ({s} download)"),
                    (Some(v), None) => format!("Ready to install Sortie {v}"),
                    _ => "Ready to install Sortie".to_owned(),
                };
                self.draw_text(&headline, 58.0, 274.0, 15.0, true, TEXT_HI);
                self.draw_text(
                    "Installs for your user account only. Future updates download only changed files.",
                    58.0,
                    304.0,
                    12.5,
                    false,
                    TEXT_MID,
                );
                self.draw_button(LAYOUT.secondary_btn, "Cancel", false, vm.hover);
                self.draw_button(LAYOUT.primary_btn, "Install", true, vm.hover);
            }
            ScreenState::Installing {
                version,
                done_bytes,
                total_bytes,
                files_done,
                files_total,
                waiting,
            } => {
                let pct = done_bytes
                    .saturating_mul(100)
                    .checked_div(*total_bytes)
                    .unwrap_or(0)
                    .min(100);
                let title = if *waiting {
                    format!("Reconnecting to download Sortie {version}...")
                } else if *total_bytes == 0 {
                    format!("Preparing Sortie {version}...")
                } else {
                    format!(
                        "Installing Sortie {version}  —  {pct}%  ({} of {}, {files_done}/{files_total} files)",
                        size_mb(*done_bytes),
                        size_mb(*total_bytes)
                    )
                };
                self.draw_text(&title, 58.0, 272.0, 14.0, true, TEXT_HI);
                let bar = Rect::new(58, 304, 564, 18);
                self.fill_rect(bar, FIELD_BG);
                self.stroke_rect(bar, CARD_BORDER);
                let fill_w = ((bar.w - 4) as u64 * pct / 100) as i32;
                if fill_w > 0 {
                    self.fill_rect(Rect::new(bar.x + 2, bar.y + 2, fill_w, bar.h - 4), AMBER);
                }
                self.draw_button(LAYOUT.primary_btn, "Cancel", false, vm.hover);
            }
            ScreenState::Done { version } => {
                self.draw_text(
                    &format!("Sortie {version} is installed."),
                    58.0,
                    274.0,
                    16.0,
                    true,
                    GREEN,
                );
                self.draw_text(
                    "Your settings and packs live in your user profile and stay safe across updates.",
                    58.0,
                    304.0,
                    12.5,
                    false,
                    TEXT_MID,
                );
                self.draw_button(LAYOUT.secondary_btn, "Close", false, vm.hover);
                self.draw_button(LAYOUT.primary_btn, "Launch Sortie", true, vm.hover);
            }
            ScreenState::Error(msg) => {
                self.draw_text("Installation did not finish", 58.0, 272.0, 15.0, true, RED);
                self.draw_text(&truncate_path(msg, 72), 58.0, 302.0, 12.5, false, TEXT_MID);
                self.draw_button(LAYOUT.secondary_btn, "Close", false, vm.hover);
                self.draw_button(LAYOUT.primary_btn, "Try again", true, vm.hover);
            }
            ScreenState::ConfirmUninstall { .. } | ScreenState::Uninstalled => {}
        }

        // Footer note.
        self.draw_text(
            "Free & open source  |  MIT / Apache-2.0",
            40.0,
            380.0,
            12.0,
            false,
            TEXT_DIM,
        );
    }

    fn draw_card(&mut self, r: Rect) {
        self.fill_rect(r, CARD_BG);
        self.stroke_rect(r, CARD_BORDER);
    }

    fn draw_button(&mut self, r: Rect, label: &str, primary: bool, hover: (i32, i32)) {
        let hovered = r.contains(hover.0, hover.1);
        let bg = match (primary, hovered) {
            (true, true) => AMBER_HOVER,
            (true, false) => AMBER,
            (false, true) => BTN_SEC_HOVER,
            (false, false) => BTN_SEC,
        };
        let fg = if primary { [12, 16, 22] } else { TEXT_HI };
        self.fill_rect(r, bg);
        if !primary {
            self.stroke_rect(r, CARD_BORDER);
        }
        let scale = 15.0;
        let tw = self.measure_text(label, scale, primary);
        let tx = r.x as f32 + (r.w as f32 - tw) * 0.5;
        let ty = r.y as f32 + (r.h as f32 - scale) * 0.5 - 1.0;
        self.draw_text(label, tx, ty, scale, primary, fg);
    }

    fn fill_rect(&mut self, r: Rect, color: [u8; 3]) {
        let x0 = r.x.max(0) as u32;
        let y0 = r.y.max(0) as u32;
        let x1 = (r.x + r.w).clamp(0, WIDTH as i32) as u32;
        let y1 = (r.y + r.h).clamp(0, HEIGHT as i32) as u32;
        for y in y0..y1 {
            let row = (y * WIDTH * 4) as usize;
            for x in x0..x1 {
                let i = row + (x * 4) as usize;
                self.rgba[i] = color[0];
                self.rgba[i + 1] = color[1];
                self.rgba[i + 2] = color[2];
                self.rgba[i + 3] = 255;
            }
        }
    }

    fn stroke_rect(&mut self, r: Rect, color: [u8; 3]) {
        self.fill_rect(Rect::new(r.x, r.y, r.w, 1), color);
        self.fill_rect(Rect::new(r.x, r.y + r.h - 1, r.w, 1), color);
        self.fill_rect(Rect::new(r.x, r.y, 1, r.h), color);
        self.fill_rect(Rect::new(r.x + r.w - 1, r.y, 1, r.h), color);
    }

    fn measure_text(&self, text: &str, px: f32, bold: bool) -> f32 {
        let font = if bold { &self.bold } else { &self.regular };
        let scaled = font.as_scaled(PxScale::from(px));
        let mut x = 0.0f32;
        let mut prev = None;
        for ch in text.chars() {
            let id = scaled.glyph_id(ch);
            if let Some(p) = prev {
                x += scaled.kern(p, id);
            }
            x += scaled.h_advance(id);
            prev = Some(id);
        }
        x
    }

    fn draw_text(&mut self, text: &str, x: f32, y: f32, px: f32, bold: bool, color: [u8; 3]) {
        let font = if bold { &self.bold } else { &self.regular };
        let scaled = font.as_scaled(PxScale::from(px));
        let baseline = y + scaled.ascent();
        let mut pen_x = x;
        let mut prev = None;
        for ch in text.chars() {
            let id = scaled.glyph_id(ch);
            if let Some(p) = prev {
                pen_x += scaled.kern(p, id);
            }
            let glyph = id.with_scale_and_position(PxScale::from(px), point(pen_x, baseline));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                let ox = bounds.min.x as i32;
                let oy = bounds.min.y as i32;
                outlined.draw(|gx, gy, cov| {
                    let px_x = ox + gx as i32;
                    let px_y = oy + gy as i32;
                    if px_x < 0 || px_y < 0 || px_x >= WIDTH as i32 || px_y >= HEIGHT as i32 {
                        return;
                    }
                    let a = cov.clamp(0.0, 1.0);
                    let i = ((px_y as u32 * WIDTH + px_x as u32) * 4) as usize;
                    for c in 0..3 {
                        let bg = self.rgba[i + c] as f32;
                        let fg = color[c] as f32;
                        self.rgba[i + c] = (bg + (fg - bg) * a).round() as u8;
                    }
                });
            }
            pen_x += scaled.h_advance(id);
            prev = Some(id);
        }
    }

    /// Writes the current RGBA frame as a PNG file (for visual verification).
    pub fn save_png(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        let file = File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut encoder = png::Encoder::new(BufWriter::new(file), WIDTH, HEIGHT);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer
            .write_image_data(&self.rgba)
            .map_err(|e| e.to_string())
    }
}

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * t).round() as u8
}

pub fn size_mb(bytes: u64) -> String {
    if bytes < 1_000_000 {
        format!("{} KB", bytes.div_ceil(1_000).max(1))
    } else {
        format!("{} MB", bytes.div_ceil(1_000_000))
    }
}

fn truncate_path(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_owned();
    }
    let keep = max_chars.saturating_sub(3);
    let tail: String = s.chars().skip(count - keep).collect();
    format!("...{tail}")
}
