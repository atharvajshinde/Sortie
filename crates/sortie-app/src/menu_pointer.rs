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

/// A finger on the card, until it is clear what it does.
#[derive(Debug, Clone, Copy)]
struct Press {
    hit: Hit,
    from: (f32, f32),
    y: f32,
    /// It moves the list.
    scrolls: bool,
}

/// How soon a list let go in motion comes to rest, 1/s.
const COAST_PER_S: f32 = 3.5;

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
    /// Movement of a finger that is no tap any more, pixels; `None` for a mouse.
    slop: Option<f32>,
    press: Option<Press>,
    /// Where the list is, its speed, and what the finger moved it since the
    /// last frame, pixels.
    scroll: f32,
    speed: f32,
    dragged: f32,
    focus: usize,
}

impl MenuPointer {
    /// For a screen worked with the fingers, with `dpi` pixels to the inch:
    /// lists scroll, and a row is chosen when the finger leaves it.
    pub fn for_touch(dpi: f32) -> Self {
        Self {
            slop: Some(dpi / 16.0),
            ..Self::default()
        }
    }

    /// Moves the list of `page`, before it is drawn.
    pub fn scroll(&mut self, font: &FontAtlas, page: &mut UiPage, size: (u32, u32), dt_s: f32) {
        if self.slop.is_none() {
            return;
        }
        let same =
            (self.page.as_ref()).is_some_and(|p| p.title == page.title && p.path == page.path);
        if !same {
            (self.scroll, self.speed, self.dragged) = (0.0, 0.0, 0.0);
            self.press = None;
        }
        let dt = dt_s.max(1.0e-3);
        if self.press.is_some_and(|p| p.scrolls) {
            let now = std::mem::take(&mut self.dragged);
            self.scroll += now;
            self.speed += (now / dt - self.speed) * (dt * 20.0).min(1.0);
        } else {
            self.scroll += std::mem::take(&mut self.dragged) + self.speed * dt;
            self.speed *= (-COAST_PER_S * dt).exp();
        }
        page.scroll = Some(self.scroll);
        let l = layout_page(font, size.0, size.1, page);
        if let Some(w) = l.window
            && (!same || page.focus != self.focus)
        {
            // A pad or keys moved the cursor: keep it in sight.
            let [top, bottom] = l.focus_span;
            self.scroll = self.scroll.min(top).max(bottom - w.h);
        }
        self.focus = page.focus;
        let held = self.scroll.clamp(0.0, l.scroll[0]);
        if held != self.scroll {
            (self.scroll, self.speed) = (held, 0.0);
        }
        page.scroll = Some(self.scroll);
    }

    /// Records the page shown this frame and the window and drawable sizes
    /// (they differ on high-DPI displays).
    pub fn set_frame(&mut self, page: Option<&UiPage>, drawable: (u32, u32), window: (u32, u32)) {
        if self.page.as_ref() != page {
            let same = match (&self.page, page) {
                (Some(a), Some(b)) => a.title == b.title && a.path == b.path,
                _ => false,
            };
            if !same {
                self.press = None;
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
            } if *y != 0 && self.slop.is_some() && self.hit(font, *mouse_x, *mouse_y).is_some() => {
                self.dragged -= *y as f32 * self.drawable.1 as f32 * 0.08;
                None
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
            } if self.slop.is_some() => {
                self.speed = 0.0;
                self.press = None;
                self.drag = None;
                match (self.hit(font, *x, *y), self.to_drawable(*x, *y)) {
                    (Some(hit), Some(at)) => {
                        self.press = Some(Press {
                            hit,
                            from: at,
                            y: at.1,
                            scrolls: false,
                        });
                    }
                    _ => self.drag = Some(Drag::Jet),
                }
                None
            }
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
                let tapped = self.press.take().filter(|p| !p.scrolls)?;
                match tapped.hit {
                    Hit::Item(i) => Some(MenuInput::Activate(i)),
                    Hit::Track(i, f) => Some(MenuInput::Slide(i, f)),
                    Hit::Back => Some(MenuInput::Key(Keycode::Escape)),
                    Hit::Pager(first) => Some(MenuInput::Focus(first)),
                    Hit::Card => None,
                }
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
        let at = self.to_drawable(x, y);
        if let (Some(slop), Some(at)) = (self.slop, at)
            && let Some(p) = &mut self.press
        {
            let far = (at.0 - p.from.0, at.1 - p.from.1);
            if !p.scrolls && far.0.hypot(far.1) > slop {
                if let Hit::Track(i, _) = p.hit
                    && far.0.abs() > far.1.abs()
                {
                    self.drag = Some(Drag::Slider(i));
                    self.press = None;
                } else {
                    p.scrolls = true;
                    p.y = at.1;
                }
            }
        }
        if let (Some(p), Some(at)) = (&mut self.press, at) {
            if p.scrolls {
                self.dragged += p.y - at.1;
                p.y = at.1;
            }
            return None;
        }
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
            None if self.slop.is_some() => None,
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

    fn long() -> UiPage {
        let mut p = page();
        p.items
            .extend((0..40).map(|i| UiItem::link(format!("Song {i}"))));
        p
    }

    fn up() -> Event {
        Event::MouseButtonUp {
            timestamp: 0,
            window_id: 0,
            which: 0,
            mouse_btn: MouseButton::Left,
            clicks: 1,
            x: 0,
            y: 0,
        }
    }

    #[test]
    fn a_finger_scrolls_the_list_and_a_tap_chooses() {
        let font = FontAtlas::load().expect("font");
        let mut p = MenuPointer::for_touch(160.0);
        let size = (1280, 720);
        let draw = |p: &mut MenuPointer| {
            let mut page = long();
            p.scroll(&font, &mut page, size, 0.016);
            p.set_frame(Some(&page), size, size);
            page
        };
        let shown = draw(&mut p);
        let r = layout_page(&font, 1280, 720, &shown).rows[6];
        let (x, y) = (r.1.x + 10.0, r.1.y + r.1.h / 2.0);
        // Touching a row does nothing until the finger leaves it.
        assert_eq!(p.handle(&font, &down(x, y)), None);
        assert_eq!(p.handle(&font, &moved(x as i32, y as i32 - 3, 0)), None);
        assert_eq!(p.handle(&font, &up()), Some(MenuInput::Activate(r.0)));
        // A drag moves the list as far as the finger and chooses nothing.
        p.handle(&font, &down(x, y));
        for k in 1..=12 {
            p.handle(&font, &moved(x as i32, y as i32 - 10 * k, 0));
            draw(&mut p);
        }
        assert!((100.0..=120.0).contains(&p.scroll), "{}", p.scroll);
        assert_eq!(p.handle(&font, &up()), None);
        // It coasts, and comes to rest.
        let let_go = p.scroll;
        for _ in 0..300 {
            draw(&mut p);
        }
        assert!(p.scroll > let_go + 50.0);
        let rest = p.scroll;
        draw(&mut p);
        assert!((p.scroll - rest).abs() < 0.1);
        // It ends at the last item.
        p.speed = 1.0e6;
        let end = layout_page(&font, 1280, 720, &draw(&mut p));
        assert_eq!(p.scroll, end.scroll[0]);
        assert_eq!(end.rows.last().map(|r| r.0), Some(long().items.len() - 1));
    }

    #[test]
    fn a_slider_still_slides_under_a_finger() {
        let font = FontAtlas::load().expect("font");
        let mut p = MenuPointer::for_touch(160.0);
        p.set_frame(Some(&page()), (1280, 720), (1280, 720));
        let layout = layout_page(&font, 1280, 720, &page());
        let r = layout.rows[1].1;
        let y = r.y + r.h / 2.0;
        let x = (r.x as i32..r.right() as i32)
            .find(|x| matches!(layout.hit(&page(), *x as f32, y), Some(Hit::Track(1, _))))
            .expect("track");
        assert_eq!(p.handle(&font, &down(x as f32 + 5.0, y)), None);
        assert!(matches!(
            p.handle(&font, &moved(x + 60, y as i32, 60)),
            Some(MenuInput::Slide(1, f)) if f > 0.0
        ));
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
