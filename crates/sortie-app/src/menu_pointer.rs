//! Mouse and gamepad for the menus. This module turns pointer and pad events
//! into menu steps, using the layout the page was drawn with so the mouse
//! hits exactly what is on screen.

use sdl2::controller::Button;
use sdl2::event::Event;
use sdl2::keyboard::Keycode;
use sdl2::mouse::MouseButton;
use sortie_input::{GamepadAxisKind, GamepadButtonKind, InputSnapshot};
use sortie_render::font::FontAtlas;
use sortie_render::ui::{Hit, layout_page};
use sortie_render::ui_overlay::UiPage;

/// One step for the open menu.
#[derive(Debug, Clone, PartialEq)]
pub enum MenuInput {
    /// Move the cursor to this item.
    Focus(usize),
    /// Move the cursor there and choose it.
    Activate(usize),
    /// Set the slider in this item to a position along its track.
    Slide(usize, f32),
    /// Act as this key press.
    Key(Keycode),
    /// Typed or pasted text.
    Text(String),
    /// Turn and tilt the jet, radians.
    Turn(f32, f32),
    /// Move closer to the jet (above 1) or away.
    Zoom(f32),
}

/// What the held mouse button is moving.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Drag {
    Slider(usize),
    Jet,
}

/// Turn per screen height dragged, radians.
const DRAG_TURN: f32 = 3.0;

/// Remembers the page drawn last frame, so pointer events can be matched to
/// its rows.
#[derive(Debug, Default)]
pub struct MenuPointer {
    page: Option<UiPage>,
    drawable: (u32, u32),
    window: (u32, u32),
    hovered: Option<usize>,
    drag: Option<Drag>,
}

impl MenuPointer {
    /// Records the page shown this frame and the window and drawable sizes
    /// (they differ on high-DPI displays).
    pub fn set_frame(&mut self, page: Option<&UiPage>, drawable: (u32, u32), window: (u32, u32)) {
        if self.page.as_ref() != page {
            let same = match (&self.page, page) {
                (Some(a), Some(b)) => a.title == b.title && a.path == b.path,
                _ => false,
            };
            if !same {
                self.drag = None;
                self.hovered = None;
            }
            self.page = page.cloned();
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
            Event::MouseWheel {
                y,
                mouse_x,
                mouse_y,
                ..
            } if *y != 0 => Some(match self.hit(font, *mouse_x, *mouse_y) {
                None => MenuInput::Zoom(1.1f32.powi(*y)),
                Some(_) if *y > 0 => MenuInput::Key(Keycode::Up),
                Some(_) => MenuInput::Key(Keycode::Down),
            }),
            Event::MouseMotion {
                x, y, xrel, yrel, ..
            } => self.moved(font, (*x, *y), (*xrel, *yrel)),
            Event::MouseButtonDown {
                mouse_btn: MouseButton::Left,
                x,
                y,
                ..
            } => match self.hit(font, *x, *y) {
                Some(Hit::Item(i)) => Some(MenuInput::Activate(i)),
                Some(Hit::Track(i, f)) => {
                    self.drag = Some(Drag::Slider(i));
                    Some(MenuInput::Slide(i, f))
                }
                Some(Hit::Back) => Some(MenuInput::Key(Keycode::Escape)),
                Some(Hit::Pager(first)) => Some(MenuInput::Focus(first)),
                Some(Hit::Card) => None,
                None => {
                    self.drag = Some(Drag::Jet);
                    None
                }
            },
            Event::MouseButtonUp {
                mouse_btn: MouseButton::Left,
                ..
            } => {
                self.drag = None;
                None
            }
            _ => None,
        }
    }

    /// Turning and zooming the jet with the right stick and shoulders.
    pub fn stick(snap: &InputSnapshot, dt_s: f32) -> Vec<MenuInput> {
        let axis = |a| {
            let v: f32 = snap.gamepad_axes.get(&a).copied().unwrap_or(0.0);
            if v.abs() < 0.2 { 0.0 } else { v }
        };
        let (x, y) = (axis(GamepadAxisKind::RightX), axis(GamepadAxisKind::RightY));
        let mut out = Vec::new();
        if x != 0.0 || y != 0.0 {
            out.push(MenuInput::Turn(x * 2.0 * dt_s, y * 1.5 * dt_s));
        }
        let held = |b| snap.gamepad_buttons.contains(&b);
        if held(GamepadButtonKind::RightShoulder) {
            out.push(MenuInput::Zoom((1.2 * dt_s).exp()));
        }
        if held(GamepadButtonKind::LeftShoulder) {
            out.push(MenuInput::Zoom((-1.2 * dt_s).exp()));
        }
        out
    }

    fn moved(
        &mut self,
        font: &FontAtlas,
        (x, y): (i32, i32),
        (dx, dy): (i32, i32),
    ) -> Option<MenuInput> {
        match self.drag {
            Some(Drag::Slider(i)) => {
                let page = self.page.as_ref()?;
                let (dw, dh) = self.drawable;
                let (px, _) = self.to_drawable(x, y)?;
                let f = layout_page(font, dw, dh, page).track_fraction(i, px)?;
                Some(MenuInput::Slide(i, f))
            }
            Some(Drag::Jet) => {
                let per_px = DRAG_TURN / self.window.1.max(1) as f32;
                Some(MenuInput::Turn(dx as f32 * per_px, dy as f32 * per_px))
            }
            None => {
                let item = match self.hit(font, x, y) {
                    Some(Hit::Item(i) | Hit::Track(i, _)) => Some(i),
                    _ => None,
                };
                let changed = item != self.hovered;
                self.hovered = item;
                item.filter(|_| changed).map(MenuInput::Focus)
            }
        }
    }

    fn to_drawable(&self, x: i32, y: i32) -> Option<(f32, f32)> {
        let (dw, dh) = self.drawable;
        let (ww, wh) = self.window;
        if ww == 0 || wh == 0 {
            return None;
        }
        Some((
            x as f32 * dw as f32 / ww as f32,
            y as f32 * dh as f32 / wh as f32,
        ))
    }

    fn hit(&self, font: &FontAtlas, x: i32, y: i32) -> Option<Hit> {
        let page = self.page.as_ref()?;
        let (px, py) = self.to_drawable(x, y)?;
        layout_page(font, self.drawable.0, self.drawable.1, page).hit(page, px, py)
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
        Button::X => Some(Keycode::Delete),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sortie_render::ui_overlay::{Place, UiItem};

    fn page() -> UiPage {
        UiPage {
            path: vec!["Settings".to_owned()],
            title: "Sound".to_owned(),
            items: vec![
                UiItem::Heading("Volume".to_owned()),
                UiItem::Slider {
                    label: "Engine".to_owned(),
                    value: "50%".to_owned(),
                    permille: 500,
                },
                UiItem::link("Music"),
            ],
            focus: 1,
            place: Place::Wide,
            ..UiPage::default()
        }
    }

    fn down(x: f32, y: f32) -> Event {
        Event::MouseButtonDown {
            timestamp: 0,
            window_id: 0,
            which: 0,
            mouse_btn: MouseButton::Left,
            clicks: 1,
            x: x as i32,
            y: y as i32,
        }
    }

    fn moved(x: i32, y: i32, xrel: i32) -> Event {
        Event::MouseMotion {
            timestamp: 0,
            window_id: 0,
            which: 0,
            mousestate: sdl2::mouse::MouseState::from_sdl_state(0),
            x,
            y,
            xrel,
            yrel: 0,
        }
    }

    #[test]
    fn clicks_land_on_rows_of_a_scaled_window() {
        let font = FontAtlas::load().expect("font");
        let mut p = MenuPointer::default();
        // Drawable twice the window size, as on a high-DPI screen.
        p.set_frame(Some(&page()), (2560, 1440), (1280, 720));
        let layout = layout_page(&font, 2560, 1440, &page());
        let r = layout.rows[2].1;
        let click = down((r.x + 10.0) / 2.0, (r.y + r.h / 2.0) / 2.0);
        assert_eq!(p.handle(&font, &click), Some(MenuInput::Activate(2)));
        let t = layout.title;
        let click = down((t.x + 10.0) / 2.0, (t.y + 4.0) / 2.0);
        assert_eq!(
            p.handle(&font, &click),
            Some(MenuInput::Key(Keycode::Escape))
        );
    }

    #[test]
    fn dragging_outside_the_card_turns_the_jet() {
        let font = FontAtlas::load().expect("font");
        let mut p = MenuPointer::default();
        p.set_frame(Some(&page()), (1280, 720), (1280, 720));
        assert_eq!(p.handle(&font, &down(1200.0, 300.0)), None);
        assert!(matches!(
            p.handle(&font, &moved(1180, 300, -20)),
            Some(MenuInput::Turn(yaw, _)) if yaw < 0.0
        ));
    }

    #[test]
    fn a_dragged_slider_follows_past_its_ends() {
        let font = FontAtlas::load().expect("font");
        let mut p = MenuPointer::default();
        p.set_frame(Some(&page()), (1280, 720), (1280, 720));
        let layout = layout_page(&font, 1280, 720, &page());
        let r = layout.rows[1].1;
        let y = r.y + r.h / 2.0;
        // Find the track by walking along the row.
        let x = (r.x as i32..r.right() as i32)
            .find(|x| matches!(layout.hit(&page(), *x as f32, y), Some(Hit::Track(1, _))))
            .expect("track");
        assert!(matches!(
            p.handle(&font, &down(x as f32 + 5.0, y)),
            Some(MenuInput::Slide(1, _))
        ));
        assert_eq!(
            p.handle(&font, &moved(1279, y as i32, 40)),
            Some(MenuInput::Slide(1, 1.0))
        );
    }

    #[test]
    fn pad_maps_to_menu_keys() {
        assert_eq!(controller_key(Button::A), Some(Keycode::Return));
        assert_eq!(controller_key(Button::DPadDown), Some(Keycode::Down));
        assert_eq!(controller_key(Button::Y), None);
    }
}
