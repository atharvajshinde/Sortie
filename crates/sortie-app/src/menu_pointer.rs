//! Mouse and gamepad for the menus. The menus themselves are keyboard state
//! machines (`menu_ui.rs`, `rebind_ui.rs`); this module turns pointer and
//! pad events into the same selections and key presses, using the theme's
//! own layout so the mouse hits exactly what is drawn.

use sdl2::controller::Button;
use sdl2::event::Event;
use sdl2::keyboard::Keycode;
use sdl2::mouse::MouseButton;
use sortie_render::font::FontAtlas;
use sortie_render::ui::layout_panel;
use sortie_render::ui_overlay::{PanelKind, UiPanel};

/// What a pointer or pad event means for the open menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuInput {
    /// Move the focus to this selectable item.
    Focus(usize),
    /// Focus this item and activate it, as Enter would.
    Activate(usize),
    /// Act as this key press.
    Key(Keycode),
}

/// Remembers the panel drawn last frame, so pointer events can be matched
/// to its rows.
#[derive(Debug, Default)]
pub struct MenuPointer {
    panel: Option<UiPanel>,
    drawable: (u32, u32),
    window: (u32, u32),
    hovered: Option<usize>,
}

impl MenuPointer {
    /// Records the panel shown this frame and the window and drawable sizes
    /// (they differ on high-DPI displays).
    pub fn set_frame(&mut self, panel: Option<&UiPanel>, drawable: (u32, u32), window: (u32, u32)) {
        if self.panel.as_ref() != panel {
            self.panel = panel.cloned();
        }
        self.drawable = drawable;
        self.window = window;
    }

    /// Interprets one SDL event while a menu is open.
    pub fn handle(&mut self, font: &FontAtlas, event: &Event) -> Option<MenuInput> {
        match event {
            Event::ControllerButtonDown { button, .. } => {
                controller_key(*button).map(MenuInput::Key)
            }
            Event::MouseWheel { y, .. } if *y != 0 => Some(MenuInput::Key(if *y > 0 {
                Keycode::Up
            } else {
                Keycode::Down
            })),
            Event::MouseMotion { x, y, .. } => {
                let item = self.item_at(font, *x, *y);
                if item.is_some() && item != self.hovered {
                    self.hovered = item;
                    return item.map(MenuInput::Focus);
                }
                self.hovered = item;
                None
            }
            Event::MouseButtonDown {
                mouse_btn: MouseButton::Left,
                x,
                y,
                ..
            } => self.item_at(font, *x, *y).map(MenuInput::Activate),
            _ => None,
        }
    }

    fn item_at(&self, font: &FontAtlas, x: i32, y: i32) -> Option<usize> {
        let panel = self.panel.as_ref()?;
        let (dw, dh) = self.drawable;
        let (ww, wh) = self.window;
        if ww == 0 || wh == 0 {
            return None;
        }
        let px = x as f32 * dw as f32 / ww as f32;
        let py = y as f32 * dh as f32 / wh as f32;
        let row = layout_panel(font, dw, dh, panel).row_at(px, py)?;
        Some(match panel.kind {
            PanelKind::Report { info_rows } => row.checked_sub(info_rows)?,
            PanelKind::Menu | PanelKind::Table => row,
        })
    }
}

/// Gamepad buttons used in menus, as the keys the menus already know.
pub fn controller_key(button: Button) -> Option<Keycode> {
    match button {
        Button::DPadUp => Some(Keycode::Up),
        Button::DPadDown => Some(Keycode::Down),
        Button::DPadLeft => Some(Keycode::Left),
        Button::DPadRight => Some(Keycode::Right),
        Button::A => Some(Keycode::Return),
        Button::B | Button::Back => Some(Keycode::Escape),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sortie_render::ui_overlay::UiRow;

    fn menu(kind: PanelKind) -> UiPanel {
        UiPanel {
            title: "Sortie".to_owned(),
            rows: (0..8)
                .map(|i| UiRow {
                    label: format!("Item {i}"),
                    selected: i == 0,
                    ..UiRow::default()
                })
                .collect(),
            kind,
            ..UiPanel::default()
        }
    }

    #[test]
    fn clicking_a_row_activates_its_item_on_a_scaled_window() {
        let font = FontAtlas::load().expect("font");
        let mut p = MenuPointer::default();
        let panel = menu(PanelKind::Report { info_rows: 5 });
        // Drawable twice the window size, as on a high-DPI screen.
        p.set_frame(Some(&panel), (2560, 1440), (1280, 720));
        let layout = layout_panel(&font, 2560, 1440, &panel);
        let (row, r) = layout.rows[1];
        assert_eq!(row, 6);
        let ev = Event::MouseButtonDown {
            timestamp: 0,
            window_id: 0,
            which: 0,
            mouse_btn: MouseButton::Left,
            clicks: 1,
            x: ((r.x + 10.0) / 2.0) as i32,
            y: ((r.y + r.h / 2.0) / 2.0) as i32,
        };
        assert_eq!(p.handle(&font, &ev), Some(MenuInput::Activate(1)));
    }

    #[test]
    fn pad_maps_to_menu_keys() {
        assert_eq!(controller_key(Button::A), Some(Keycode::Return));
        assert_eq!(controller_key(Button::DPadDown), Some(Keycode::Down));
        assert_eq!(controller_key(Button::X), None);
    }
}
