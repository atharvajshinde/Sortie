//! Generic batched screen-space UI panels (menus, controls rebinding, mission
//! objectives, and debrief screens), rendered into the existing [`Overlay`].

use crate::color::Rgba8;
use crate::overlay::Overlay;

/// Palette for in-game tactical UI panels.
const BG_DIM: Rgba8 = Rgba8([6, 12, 16, 195]);
const PANEL_BG: Rgba8 = Rgba8([10, 20, 26, 232]);
const BORDER: Rgba8 = Rgba8([56, 235, 118, 220]);
const TITLE_COL: Rgba8 = Rgba8([110, 255, 152, 255]);
const TEXT_COL: Rgba8 = Rgba8([210, 240, 220, 245]);
const DIM_COL: Rgba8 = Rgba8([130, 175, 148, 220]);
const SEL_BG: Rgba8 = Rgba8([36, 98, 62, 220]);
const SEL_TEXT: Rgba8 = Rgba8([255, 255, 255, 255]);
const ACCENT_COL: Rgba8 = Rgba8([255, 196, 68, 255]);
const SHADOW: Rgba8 = Rgba8([0, 8, 4, 210]);

/// How a panel is laid out by the theme in `ui.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PanelKind {
    /// A list of choices in a column at the left, with the focused row's
    /// `value` shown as its description (start and pause menus).
    #[default]
    Menu,
    /// A centred two-column table of settings (controls).
    Table,
    /// A centred report: the first `info_rows` rows are read-only
    /// `label: value` lines, the rest are action buttons (debrief).
    Report {
        /// Number of read-only rows before the actions.
        info_rows: usize,
    },
}

/// A value shown as a slider next to a table row.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UiSlider {
    /// Text after the slider, e.g. `"6%"`.
    pub text: String,
    /// Position along the track in thousandths (0..=1000).
    pub permille: u16,
}

impl UiSlider {
    /// Position along the track, 0..=1.
    pub fn fraction(&self) -> f32 {
        (f32::from(self.permille) / 1000.0).clamp(0.0, 1.0)
    }
}

/// One selectable or informational row inside a centered modal panel.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UiRow {
    /// Left column label (e.g. action name or menu item).
    pub label: String,
    /// Right column value (e.g. bound key or calibration summary).
    pub value: String,
    /// Highlighted as currently selected.
    pub selected: bool,
    /// Highlighted in amber (e.g. listening for a key press or warning).
    pub accent: bool,
    /// Optional slider drawn after the value (tables only).
    pub slider: Option<UiSlider>,
}

/// Centered modal panel (start menu, pause menu, controls rebinding, debrief).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UiPanel {
    /// Panel title.
    pub title: String,
    /// Optional subtitle / device status line.
    pub subtitle: String,
    /// Rows to render in the main list.
    pub rows: Vec<UiRow>,
    /// Footer help line(s).
    pub footer: Vec<String>,
    /// Whether to dim the background scene behind the panel.
    pub dim_background: bool,
    /// Layout used by the theme.
    pub kind: PanelKind,
    /// Tabbed sections for tables: `(first row index, name)`, in order.
    pub sections: Vec<(usize, String)>,
}

/// Top-left / top-center transient status banner (mission objectives, radio callouts).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiBanner {
    /// Header text (e.g. mission name).
    pub header: String,
    /// Objective / status lines.
    pub lines: Vec<String>,
    /// Accent color for urgent callout.
    pub accent: bool,
}

/// Complete screen-space UI overlay snapshot for one frame.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UiOverlay {
    /// Optional centered modal menu/dialog.
    pub panel: Option<UiPanel>,
    /// Optional non-blocking objective / message banner.
    pub banner: Option<UiBanner>,
}

/// Draws `ui` into `overlay` in the same batched draw call as HUD/profiler.
pub fn draw(overlay: &mut Overlay, width: u32, height: u32, ui: &UiOverlay) {
    let w = width as f32;
    let h = height as f32;
    let scale = (h / 720.0).clamp(1.0, 2.0).round() as u32;

    if let Some(banner) = &ui.banner {
        draw_banner(overlay, w, scale, banner);
    }
    if let Some(panel) = &ui.panel {
        draw_panel(overlay, w, h, scale, panel);
    }
}

fn draw_banner(overlay: &mut Overlay, w: f32, scale: u32, banner: &UiBanner) {
    let line_h = 14.0 * scale as f32;
    let box_w = (w * 0.42).clamp(320.0, 560.0);
    let bx = (w - box_w) * 0.5;
    let by = 52.0;
    let box_h = 14.0 + line_h * (1 + banner.lines.len()) as f32;
    overlay.rect(bx - 6.0, by - 6.0, box_w, box_h, PANEL_BG);
    overlay.rect(bx - 6.0, by - 6.0, 3.0, box_h, BORDER);
    let head_col = if banner.accent { ACCENT_COL } else { TITLE_COL };
    overlay.shadowed_text(bx + 4.0, by, scale, head_col, SHADOW, &banner.header);
    for (i, line) in banner.lines.iter().enumerate() {
        overlay.shadowed_text(
            bx + 4.0,
            by + line_h * (i + 1) as f32,
            scale,
            TEXT_COL,
            SHADOW,
            line,
        );
    }
}

fn draw_panel(overlay: &mut Overlay, w: f32, h: f32, scale: u32, panel: &UiPanel) {
    if panel.dim_background {
        overlay.rect(0.0, 0.0, w, h, BG_DIM);
    }
    let s = scale as f32;
    let pw = (w * 0.78).clamp(520.0, 960.0).min(w - 24.0);
    let row_h = (16.0 * s).max(16.0);
    let header_h = 46.0 * s;
    let footer_h = (14.0 * panel.footer.len().max(1) as f32 + 16.0) * s;
    let top_reserve = 128.0_f32.min(h * 0.22);
    let max_body_h = (h - top_reserve - 28.0 - header_h - footer_h).max(row_h * 4.0);
    let max_visible = (max_body_h / row_h).floor().max(1.0) as usize;

    // Auto-scroll window around the selected row if there are more rows than fit.
    let sel_idx = panel.rows.iter().position(|r| r.selected).unwrap_or(0);
    let start_idx = if panel.rows.len() <= max_visible {
        0
    } else {
        sel_idx
            .saturating_sub(max_visible / 2)
            .min(panel.rows.len() - max_visible)
    };
    let end_idx = (start_idx + max_visible).min(panel.rows.len());
    let visible_count = end_idx - start_idx;

    let ph = header_h + visible_count as f32 * row_h + footer_h;
    let px = (w - pw) * 0.5;
    let py = ((h - ph) * 0.5).max(top_reserve);

    overlay.rect(px, py, pw, ph, PANEL_BG);
    // Crisp 2px border.
    overlay.rect(px, py, pw, 2.0, BORDER);
    overlay.rect(px, py + ph - 2.0, pw, 2.0, BORDER);
    overlay.rect(px, py, 2.0, ph, BORDER);
    overlay.rect(px + pw - 2.0, py, 2.0, ph, BORDER);

    let pad = 16.0;
    overlay.shadowed_text(
        px + pad,
        py + 10.0 * s,
        (scale + 1).min(2),
        TITLE_COL,
        SHADOW,
        &panel.title,
    );
    if !panel.subtitle.is_empty() {
        overlay.shadowed_text(
            px + pad,
            py + 28.0 * s,
            scale,
            DIM_COL,
            SHADOW,
            &panel.subtitle,
        );
    }
    overlay.rect(px + pad, py + header_h - 4.0, pw - pad * 2.0, 1.0, BORDER);

    let val_x = px + pw * 0.42;
    for (vis_i, row) in panel.rows[start_idx..end_idx].iter().enumerate() {
        let ry = py + header_h + vis_i as f32 * row_h;
        if row.selected {
            overlay.rect(
                px + pad - 4.0,
                ry - 1.0,
                pw - pad * 2.0 + 8.0,
                row_h,
                SEL_BG,
            );
        }
        let lbl_col = if row.accent {
            ACCENT_COL
        } else if row.selected {
            SEL_TEXT
        } else {
            TEXT_COL
        };
        let val_col = if row.accent {
            ACCENT_COL
        } else if row.selected {
            TITLE_COL
        } else {
            DIM_COL
        };
        overlay.shadowed_text(px + pad, ry + 2.0, scale, lbl_col, SHADOW, &row.label);
        if !row.value.is_empty() {
            overlay.shadowed_text(val_x, ry + 2.0, scale, val_col, SHADOW, &row.value);
        }
    }

    let fy_base = py + header_h + visible_count as f32 * row_h + 8.0 * s;
    overlay.rect(px + pad, fy_base - 4.0, pw - pad * 2.0, 1.0, BORDER);
    for (i, line) in panel.footer.iter().enumerate() {
        overlay.shadowed_text(
            px + pad,
            fy_base + i as f32 * 13.0 * s,
            scale,
            DIM_COL,
            SHADOW,
            line,
        );
    }
}
