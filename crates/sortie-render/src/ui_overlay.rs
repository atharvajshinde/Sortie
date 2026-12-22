//! Generic batched screen-space UI panels (menus, controls rebinding, mission
//! objectives, and debrief screens), rendered into the existing [`Overlay`].

use crate::overlay::Overlay;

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
    /// Optional one-line notice at the top right (e.g. the music track).
    pub toast: Option<String>,
}

/// Draws `ui` into `overlay` in the same batched draw call as HUD/profiler,
/// using the theme and widgets in [`crate::ui`].
pub fn draw(overlay: &mut Overlay, width: u32, height: u32, ui: &UiOverlay) {
    let mut painter = crate::ui::Painter::new(overlay, width, height);
    if let Some(banner) = &ui.banner {
        crate::ui::draw_banner(&mut painter, width, banner);
    }
    if let Some(toast) = &ui.toast {
        crate::ui::draw_toast(&mut painter, width, toast);
    }
    if let Some(panel) = &ui.panel {
        crate::ui::draw_panel(&mut painter, width, height, panel);
    }
}
