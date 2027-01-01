//! What the menus and in-flight cards show, as plain data. The app fills
//! these in; [`crate::ui`] lays them out and draws them into the shared
//! [`Overlay`] batch.

use crate::overlay::Overlay;
use crate::ui::Rect;

/// One line of a menu page.
#[derive(Debug, Clone, PartialEq)]
pub enum UiItem {
    /// Small label over a group of rows. Not selectable.
    Heading(String),
    /// A read-only `label  value` line.
    Fact {
        label: String,
        value: String,
        caution: bool,
    },
    /// A read-only paragraph, wrapped to the card.
    Text(String),
    /// Opens another page.
    Link { label: String, detail: String },
    /// A value changed with left and right.
    Choice { label: String, value: String },
    /// A number on a track. `permille` is the position, 0 to 1000.
    Slider {
        label: String,
        value: String,
        permille: u16,
    },
    /// An input binding; `waiting` while listening for a new one.
    Binding {
        label: String,
        value: String,
        waiting: bool,
    },
    /// Opens a page, under two pictures of the same place cut in the middle.
    Cover {
        pair: [String; 2],
        /// What the pictures show, on tags in their corners.
        tags: [String; 2],
        label: String,
        detail: String,
    },
    /// Two pictures of the same place with an edge between them that is moved
    /// like a slider. `permille` of the width shows the first.
    Compare {
        pair: [String; 2],
        /// What the pictures show, on tags in their corners.
        tags: [String; 2],
        label: String,
        permille: u16,
    },
    /// Something under way; not selectable.
    Progress {
        label: String,
        value: String,
        permille: u16,
    },
    /// Does something at once. The page's main action is `primary`.
    Action { label: String, primary: bool },
}

impl UiItem {
    /// Whether the cursor can rest on this item.
    pub fn selectable(&self) -> bool {
        !matches!(
            self,
            Self::Heading(_) | Self::Fact { .. } | Self::Text(_) | Self::Progress { .. }
        )
    }

    /// A link with no detail text.
    pub fn link(label: impl Into<String>) -> Self {
        Self::Link {
            label: label.into(),
            detail: String::new(),
        }
    }

    /// A read-only line.
    pub fn fact(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self::Fact {
            label: label.into(),
            value: value.into(),
            caution: false,
        }
    }
}

/// Where a page's card sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Place {
    /// Narrow card down the left edge; the scene shows beside it.
    #[default]
    Left,
    /// Wide card at the left, for forms.
    Wide,
    /// Card in the middle of the screen, sized to its content.
    Centre,
}

/// One menu page.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UiPage {
    /// Names of the pages above this one, outermost first.
    pub path: Vec<String>,
    pub title: String,
    /// Short text at the right of the title.
    pub tag: String,
    pub items: Vec<UiItem>,
    /// Index into `items` that the cursor is on. On a page with nothing to
    /// select it is the line kept in view.
    pub focus: usize,
    /// Explains the focused item.
    pub help: String,
    /// Keep the room for a help text also while the focused item has none.
    /// Otherwise a card sized to its content moves when the focus does, and
    /// its rows slip away from under the pointer.
    pub help_room: bool,
    /// `(key, action)` pairs along the bottom.
    pub keys: Vec<(String, String)>,
    pub place: Place,
    /// Pixels the list is scrolled by, on a touch screen. `None` splits a long
    /// list into pages instead.
    pub scroll: Option<f32>,
    /// Darken the scene behind the card.
    pub dim: bool,
}

/// A label or line pinned to a drawing, in fractions of the screen.
#[derive(Debug, Clone, PartialEq)]
pub enum SheetMark {
    /// Thin line, for dimension and extension lines.
    Line([f32; 2], [f32; 2]),
    /// Dimension text centred on a point, on a patch of paper.
    Label([f32; 2], String),
}

/// The drawing sheet around the jet preview.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sheet {
    pub marks: Vec<SheetMark>,
    /// Title block at the bottom right: `(label, value)` cells.
    pub title_block: Vec<(String, String)>,
}

/// In-flight objective card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiBanner {
    /// The objective.
    pub header: String,
    /// Hints below it.
    pub lines: Vec<String>,
    /// The mission has ended or needs attention.
    pub accent: bool,
}

/// Label at a control of the cockpit.
#[derive(Debug, Clone, PartialEq)]
pub struct ControlTag {
    /// The control on the screen, as shares of its width and height.
    pub at: [f32; 2],
    /// Size of the ring around it, as a share of the screen's height.
    pub radius: f32,
    /// Its name.
    pub title: String,
    /// Where it stands, or what it lacks.
    pub state: String,
    /// The checklist asks for this one.
    pub wanted: bool,
}

/// Cinema bars and fade over a cutscene.
#[derive(Debug, Clone, PartialEq)]
pub struct Letterbox {
    /// Height of each bar as a part of the screen.
    pub bar: f32,
    /// Blackness of the whole picture, 0 to 1.
    pub fade: f32,
    /// Small line in the lower bar.
    pub hint: Option<String>,
}

/// Controls for the fingers, in pixels.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TouchPanel {
    /// Pixels per dp, 160 of which make an inch.
    pub dp: f32,
    /// Middle of the stick, and where it is pushed: right and down, up to 1.
    pub stick: Option<([f32; 2], [f32; 2])>,
    pub stick_radius: f32,
    /// The throttle's slot, and how far it is open, 0 to 1.
    pub throttle: Option<(Rect, f32)>,
    pub buttons: Vec<TouchButton>,
}

/// One button for a finger.
#[derive(Debug, Clone, PartialEq)]
pub struct TouchButton {
    pub rect: Rect,
    pub label: String,
    pub held: bool,
}

/// Everything drawn over the scene for one frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UiOverlay {
    /// Dark cards instead of light ones.
    pub night: bool,
    pub sheet: Option<Sheet>,
    pub page: Option<UiPage>,
    /// Current mission objective.
    pub banner: Option<UiBanner>,
    /// Controls of the cockpit that are pointed at or wanted.
    pub controls: Vec<ControlTag>,
    /// Twice the size for them, for videos that are watched on a phone.
    pub large_names: bool,
    /// One-line notice at the top right (e.g. the music track).
    pub toast: Option<String>,
    /// Frame rate, when the player asked to see it.
    pub fps: Option<u32>,
    pub letterbox: Option<Letterbox>,
    /// Controls on a touch screen.
    pub touch: Option<TouchPanel>,
}

/// Queues `ui` into the shared overlay batch. The top right corner is taken
/// down to `corner_end`, in pixels.
pub fn draw(overlay: &mut Overlay, width: u32, height: u32, corner_end: f32, ui: &UiOverlay) {
    let mut p = crate::ui::Painter::new(overlay, width, height, ui.night);
    if let Some(l) = &ui.letterbox {
        crate::ui::draw_letterbox(&mut p, width, height, l);
    }
    if let Some(sheet) = &ui.sheet {
        crate::ui::draw_sheet(&mut p, width, height, sheet);
    }
    if let Some(touch) = &ui.touch {
        crate::ui::draw_touch(&mut p, touch);
    }
    let usual = p.m;
    if ui.large_names {
        p.m = crate::ui::UiMetrics::new(2 * width, 2 * height);
    }
    for tag in &ui.controls {
        crate::ui::draw_control(&mut p, width, height, tag);
    }
    p.m = usual;
    if let Some(banner) = &ui.banner {
        crate::ui::draw_banner(&mut p, banner);
    }
    if let Some(toast) = &ui.toast {
        crate::ui::draw_toast(&mut p, width, corner_end, toast);
    }
    if let Some(page) = &ui.page {
        crate::ui::draw_page(&mut p, width, height, page);
    }
    if let Some(fps) = ui.fps {
        crate::ui::draw_fps(&mut p, width, height, fps);
    }
}
