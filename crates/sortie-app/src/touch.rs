//! Flying with the fingers on a phone or tablet: a stick under the left thumb,
//! the throttle at the right edge, buttons beside it, and dragging anywhere
//! else looks around. It changes the frame of actions that the keys and sticks
//! have made, so what is bound there does not matter.

use sdl2::event::Event;
use sortie_input::{ActionFrame, AxisAction, ButtonAction};
use sortie_render::ui::Rect;
use sortie_render::ui_overlay::{TouchButton, TouchPanel, UiBanner};

/// `which` of the mouse events that SDL makes up from fingers.
pub const FINGER_MOUSE: u32 = u32::MAX;

/// Sizes in dp: 160 to the inch.
const STICK_RADIUS: f32 = 58.0;
const EDGE: f32 = 22.0;
const GAP: f32 = 7.0;
const BIG: f32 = 68.0;
const SMALL: f32 = 48.0;
const THROTTLE: [f32; 2] = [46.0, 170.0];
/// A finger that moved less than this has tapped.
const TAP: f32 = 10.0;
/// Part of the stick's travel round the centre that does nothing.
const DEAD: f32 = 0.06;
/// Movement of a mouse, in pixels, that turns the view as far as 1 dp.
const LOOK_PX_PER_DP: f32 = 2.5;
/// A pad's stick moved this far takes over from the fingers.
const PAD_MOVED: i16 = 12_000;

/// What the flight tells the controls.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TouchState {
    pub throttle: f32,
    pub on_ground: bool,
    pub online: bool,
    /// A film runs; nobody flies.
    pub film: bool,
    /// The jet carries weapons.
    pub armed: bool,
    /// The bombs are chosen.
    pub bombs: bool,
    /// Pushing the stick up raises the nose.
    pub inverted: bool,
}

/// What a button does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Does {
    Press(ButtonAction),
    /// Wheel brakes on the ground, the airbrake in the air.
    Brake,
    /// Shows or hides the row of rarer buttons.
    More,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Holds {
    Stick { from: [f32; 2] },
    Throttle,
    Button(Does),
    View { moved: bool },
}

#[derive(Debug, Clone, Copy)]
struct Finger {
    id: i64,
    at: [f32; 2],
    from: [f32; 2],
    holds: Holds,
}

#[derive(Debug, Clone)]
struct Button {
    rect: Rect,
    label: &'static str,
    does: Does,
}

/// Where everything is on this screen.
#[derive(Debug, Clone, Default)]
struct Layout {
    /// Pixels per dp.
    k: f32,
    size: [f32; 2],
    stick: Option<[f32; 2]>,
    throttle: Option<Rect>,
    buttons: Vec<Button>,
}

/// The fingers on the screen and what they hold.
#[derive(Debug, Default)]
pub struct Touch {
    dpi: f32,
    /// The fingers fly, not a pad or keys.
    active: bool,
    more: bool,
    layout: Layout,
    fingers: Vec<Finger>,
    /// Buttons that went down since the last frame, even if up again.
    pressed: Vec<Does>,
    look: [f32; 2],
    /// Where a control of the cockpit was tapped, as shares of the screen.
    tap: Option<[f32; 2]>,
    /// The pointer is there since the last frame.
    tap_aimed: bool,
    pause: bool,
}

impl Touch {
    /// Controls for a screen with `dpi` pixels to the inch.
    pub fn new(dpi: f32) -> Self {
        Self {
            dpi,
            active: true,
            ..Self::default()
        }
    }

    /// Dots per inch of the screen.
    pub fn dpi(&self) -> f32 {
        self.dpi
    }

    /// The fingers fly now.
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Opens the pause page, for the phone's back key and incoming calls.
    pub fn ask_pause(&mut self) {
        self.pause = true;
    }

    /// Lets go of everything, when a menu opens.
    pub fn release(&mut self) {
        self.fingers.clear();
        self.pressed.clear();
        self.look = [0.0; 2];
        self.tap = None;
        self.pause = false;
        self.more = false;
    }

    /// Takes one event of a flight.
    pub fn handle(&mut self, event: &Event) {
        let [w, h] = self.layout.size;
        match *event {
            Event::FingerDown {
                finger_id, x, y, ..
            } => {
                self.active = true;
                self.down(finger_id, [x * w, y * h]);
            }
            Event::FingerMotion {
                finger_id, x, y, ..
            } => self.moved(finger_id, [x * w, y * h]),
            Event::FingerUp { finger_id, .. } => self.up(finger_id),
            Event::ControllerButtonDown { .. } | Event::JoyButtonDown { .. } => self.yield_to_pad(),
            Event::ControllerAxisMotion { value, .. }
                if value.unsigned_abs() > PAD_MOVED.unsigned_abs() =>
            {
                self.yield_to_pad();
            }
            _ => {}
        }
    }

    fn yield_to_pad(&mut self) {
        if self.fingers.is_empty() {
            self.active = false;
        }
    }

    fn down(&mut self, id: i64, at: [f32; 2]) {
        let l = &self.layout;
        let near = |r: Rect, by: f32| {
            at[0] >= r.x - by
                && at[0] < r.right() + by
                && at[1] >= r.y - by
                && at[1] < r.bottom() + by
        };
        let reach = GAP * 0.5 * l.k;
        let button = l.buttons.iter().find(|b| near(b.rect, reach));
        let holds = if let Some(b) = button {
            Holds::Button(b.does)
        } else if l.throttle.is_some_and(|r| near(r, 2.0 * reach)) {
            Holds::Throttle
        } else if l.stick.is_some() && at[0] < l.size[0] * 0.42 && at[1] > l.size[1] * 0.3 {
            Holds::Stick { from: at }
        } else {
            Holds::View { moved: false }
        };
        // One finger for the stick and one for the throttle.
        let same = |f: &Finger| {
            matches!(
                (f.holds, holds),
                (Holds::Stick { .. }, Holds::Stick { .. }) | (Holds::Throttle, Holds::Throttle)
            )
        };
        self.fingers.retain(|f| f.id != id && !same(f));
        if let Holds::Button(does) = holds {
            self.pressed.push(does);
        }
        self.fingers.push(Finger {
            id,
            at,
            from: at,
            holds,
        });
    }

    fn moved(&mut self, id: i64, at: [f32; 2]) {
        let k = self.layout.k;
        let Some(f) = self.fingers.iter_mut().find(|f| f.id == id) else {
            return;
        };
        let by = [at[0] - f.at[0], at[1] - f.at[1]];
        f.at = at;
        if let Holds::View { moved } = &mut f.holds {
            let far = (at[0] - f.from[0]).hypot(at[1] - f.from[1]);
            *moved |= far > TAP * k;
            if *moved {
                self.look[0] += by[0] / k * LOOK_PX_PER_DP;
                self.look[1] -= by[1] / k * LOOK_PX_PER_DP;
            }
        }
    }

    fn up(&mut self, id: i64) {
        let Some(i) = self.fingers.iter().position(|f| f.id == id) else {
            return;
        };
        let f = self.fingers.remove(i);
        let [w, h] = self.layout.size;
        if f.holds == (Holds::View { moved: false }) {
            self.tap = Some([f.at[0] / w, f.at[1] / h]);
            self.tap_aimed = false;
        }
    }

    /// A tap on the cockpit: where to put the pointer, and whether to work
    /// what is under it. The pointer finds the control one frame earlier.
    pub fn take_tap(&mut self) -> Option<([f32; 2], bool)> {
        let at = self.tap?;
        let push = std::mem::replace(&mut self.tap_aimed, true);
        if push {
            self.tap = None;
        }
        Some((at, push))
    }

    /// Adds what the fingers do to this frame.
    pub fn apply(&mut self, frame: &mut ActionFrame, s: &TouchState) {
        let pressed = std::mem::take(&mut self.pressed);
        let look = std::mem::take(&mut self.look);
        if std::mem::take(&mut self.pause) {
            frame.pressed[ButtonAction::Pause.index()] = true;
        }
        if !self.active {
            return;
        }
        for does in &pressed {
            match *does {
                Does::Press(b) => {
                    frame.pressed[b.index()] = true;
                    frame.held[b.index()] = true;
                    if b != ButtonAction::Eject && self.is_rare(*does) {
                        self.more = false;
                    }
                }
                Does::Brake if !s.on_ground => {
                    frame.pressed[ButtonAction::ToggleAirbrake.index()] = true;
                }
                Does::Brake => {}
                Does::More => self.more = !self.more,
            }
        }
        for f in &self.fingers {
            match f.holds {
                Holds::Stick { from } => {
                    let [right, down] = self.stick(from, f.at).map(response);
                    let pull = if s.inverted { -down } else { down };
                    frame.axes[AxisAction::Roll.index()] = right;
                    frame.axes[AxisAction::Pitch.index()] = pull;
                    if s.on_ground {
                        // On its wheels the jet turns with the nosewheel.
                        frame.axes[AxisAction::Yaw.index()] = right;
                    }
                    frame.stick_moved = true;
                }
                Holds::Throttle => {
                    if let Some(r) = self.layout.throttle {
                        let t = ((r.bottom() - f.at[1]) / r.h.max(1.0)).clamp(0.0, 1.0);
                        frame.throttle = f64::from(t);
                        frame.axes[AxisAction::Throttle.index()] = t;
                    }
                }
                Holds::Button(Does::Press(b)) => frame.held[b.index()] = true,
                Holds::Button(Does::Brake) if s.on_ground => {
                    frame.axes[AxisAction::WheelBrake.index()] = 1.0;
                }
                Holds::Button(_) => {}
                Holds::View { moved } => {
                    // Held without a press, so that a flick does not keep it on.
                    frame.held[ButtonAction::FreeLook.index()] |= moved;
                }
            }
        }
        frame.mouse_look_px = look;
    }

    fn is_rare(&self, does: Does) -> bool {
        matches!(does, Does::Press(b) if RARE.iter().any(|r| r.0 == b))
    }

    /// Right and down, together at most 1.
    fn stick(&self, from: [f32; 2], at: [f32; 2]) -> [f32; 2] {
        let r = STICK_RADIUS * self.layout.k.max(0.1);
        let v = [(at[0] - from[0]) / r, (at[1] - from[1]) / r];
        let far = v[0].hypot(v[1]).max(1.0);
        v.map(|c| c / far)
    }

    /// Lays the controls out and says what to draw.
    pub fn panel(&mut self, size: (u32, u32), s: &TouchState) -> Option<TouchPanel> {
        self.layout = layout(self.dpi, size, s, self.more);
        if !self.active {
            return None;
        }
        let l = &self.layout;
        let held = |does| self.fingers.iter().any(|f| f.holds == Holds::Button(does));
        let stick = l.stick.map(|rest| {
            let finger = self.fingers.iter().find_map(|f| match f.holds {
                Holds::Stick { from } => Some((from, self.stick(from, f.at))),
                _ => None,
            });
            finger.unwrap_or((rest, [0.0; 2]))
        });
        Some(TouchPanel {
            dp: l.k,
            stick,
            stick_radius: STICK_RADIUS * l.k,
            throttle: l.throttle.map(|r| (r, s.throttle)),
            buttons: l
                .buttons
                .iter()
                .map(|b| TouchButton {
                    rect: b.rect,
                    label: b.label.to_owned(),
                    held: held(b.does) || (b.does == Does::More && self.more),
                })
                .collect(),
        })
    }
}

/// Gentle near the centre, full at the stop.
fn response(v: f32) -> f32 {
    let past = ((v.abs() - DEAD) / (1.0 - DEAD)).max(0.0);
    v.signum() * past * (0.4 + 0.6 * past)
}

/// Buttons behind "More".
const RARE: [(ButtonAction, &str); 12] = [
    (ButtonAction::AutoStart, "Start"),
    (ButtonAction::ParkingBrake, "Park"),
    (ButtonAction::ToggleCanopy, "Canopy"),
    (ButtonAction::ToggleHook, "Hook"),
    (ButtonAction::LandingLight, "Light"),
    (ButtonAction::ToggleMasterArm, "Arm"),
    (ButtonAction::Pointer, "Switch"),
    (ButtonAction::ToggleFbw, "Law"),
    (ButtonAction::Autopilot, "Autopilot"),
    (ButtonAction::ShowScores, "Scores"),
    (ButtonAction::Chat, "Chat"),
    (ButtonAction::Eject, "Eject"),
];

fn layout(dpi: f32, size: (u32, u32), s: &TouchState, more: bool) -> Layout {
    let (w, h) = (size.0 as f32, size.1 as f32);
    // Tablets get somewhat larger controls, tiny screens smaller ones.
    let k = (dpi / 160.0).max(h / 620.0).min(h / 360.0).min(w / 740.0);
    let (edge, gap, big, small) = (EDGE * k, GAP * k, BIG * k, SMALL * k);
    let mut buttons = Vec::new();
    let mut put = |x: f32, y: f32, w: f32, h: f32, label, does| {
        buttons.push(Button {
            rect: Rect::new(x.round(), y.round(), w.round(), h.round()),
            label,
            does,
        });
    };
    let press = Does::Press;
    let bottom = h - 0.7 * edge;

    // The middle of the lower edge, which the thumbs do not cover.
    let low = 34.0 * k;
    let middle = [
        ("Menu", press(ButtonAction::Pause)),
        ("View", press(ButtonAction::CycleCamera)),
        ("More", Does::More),
    ];
    let shown = if s.film { 2 } else { 3 };
    let row = shown as f32 * (small + gap) - gap;
    let x0 = (w - row) * 0.5 - 0.02 * w;
    for (i, (label, does)) in middle.into_iter().take(shown).enumerate() {
        let x = x0 + i as f32 * (small + gap);
        put(x, bottom - low, small, low, label, does);
    }
    if more && !s.film {
        let there = |b: ButtonAction| match b {
            ButtonAction::ShowScores | ButtonAction::Chat => s.online,
            ButtonAction::ToggleMasterArm => s.armed,
            _ => true,
        };
        let rare = RARE.iter().filter(|(b, _)| there(*b));
        let wide = 5.0 * (small + gap) - gap;
        let x0 = x0 + (row - wide) * 0.5;
        for (i, (b, label)) in rare.enumerate() {
            let x = x0 + (i % 5) as f32 * (small + gap);
            let y = bottom - low - (i / 5 + 1) as f32 * (low + gap);
            put(x, y, small, low, label, press(*b));
        }
    }

    if s.film {
        let film = [
            ("Stop", ButtonAction::FireGun),
            ("Speed", ButtonAction::FireMissile),
            ("Again", ButtonAction::ResetAirborne),
        ];
        for (i, (label, b)) in film.into_iter().enumerate() {
            let x = w - edge - (3 - i) as f32 * (small + gap) + gap;
            put(x, bottom - small, small, small, label, press(b));
        }
        return Layout {
            k,
            size: [w, h],
            stick: None,
            throttle: None,
            buttons,
        };
    }

    let [tw, th] = THROTTLE.map(|v| v * k);
    let throttle = Rect::new(
        (w - edge - tw).round(),
        (bottom - th).round(),
        tw.round(),
        th.round(),
    );
    // Everything to shoot with, in reach of the right thumb.
    let right = throttle.x - 2.0 * gap;
    let mut y = bottom;
    if s.armed {
        y -= big;
        put(
            right - big,
            y,
            big,
            big,
            "Gun",
            press(ButtonAction::FireGun),
        );
        let label = if s.bombs { "Bomb" } else { "Missile" };
        let x = right - 2.0 * big - gap;
        put(x, y, big, big, label, press(ButtonAction::FireMissile));
        y -= gap;
        y -= small;
        for (i, (label, b)) in [
            ("Flare", ButtonAction::DeployFlare),
            ("Target", ButtonAction::CycleTarget),
            ("Weapon", ButtonAction::CycleWeapon),
        ]
        .into_iter()
        .enumerate()
        {
            let x = right - small - i as f32 * (small + gap);
            put(x, y, small, small, label, press(b));
        }
        y -= gap;
    }
    y -= small;
    put(right - small, y, small, small, "Brake", Does::Brake);
    let x = right - 2.0 * small - gap;
    put(x, y, small, small, "Gear", press(ButtonAction::ToggleGear));
    Layout {
        k,
        size: [w, h],
        stick: Some([
            edge + (STICK_RADIUS + 16.0) * k,
            h - edge - (STICK_RADIUS + 8.0) * k,
        ]),
        throttle: Some(throttle),
        buttons,
    }
}

/// What the texts of the game call the keys, and what to touch instead. Longer
/// ones come first.
const WORDS: [(&str, &str); 26] = [
    (
        "Move the mouse right to bank, and back to level out. Or roll with D and pull with S.",
        "Push the stick on the left to the right to roll, then pull it down.",
    ),
    (
        "Move the mouse forward, or pull gently with S. Hold Shift for more throttle,",
        "Pull the stick down gently. Open the throttle on the right,",
    ),
    (
        "Hold Shift until the burner lights,",
        "Push the throttle to the top until the burner lights,",
    ),
    (
        "Tab locks target, M switches weapon. LMB or Space fires gun, RMB or Enter launches AIM-9, X drops flares.",
        "Target locks, Weapon switches, Gun and Missile fire, Flare drops flares.",
    ),
    ("LMB or Space", "Gun"),
    ("RMB or Enter drops", "Bomb drops"),
    ("RMB or Enter", "Missile"),
    ("Tab locks", "Target locks"),
    ("Tab to lock", "Tap Target to lock"),
    ("Lock with Tab", "Lock with Target"),
    ("M selects", "Weapon selects"),
    ("M switches", "Weapon switches"),
    ("with M,", "with Weapon,"),
    ("X drops", "Flare drops"),
    (" (Shift)", ""),
    (" (Ctrl)", ""),
    (" (G)", ""),
    ("master arm on (N)", "master arm on (More, Arm)"),
    ("hold the brake (K)", "hold Brake"),
    ("Click the control", "Tap the control"),
    ("Enter sends, Esc cancels.", "Enter on the keyboard sends."),
    ("MASTER ARM SAFE — PRESS N", "MASTER ARM SAFE — MORE, ARM"),
    ("NO RADAR LOCK — PRESS TAB", "NO RADAR LOCK — TAP TARGET"),
    (
        "Move the white circle right with the mouse, or roll with D.",
        "Push the stick right.",
    ),
    (
        "In BOMB mode (M) press Enter or the right mouse button:",
        "In BOMB mode (Weapon) tap Bomb:",
    ),
    (" (E and Q)", ""),
];

/// `text` with buttons to touch in place of keys.
pub fn reword(text: &str) -> String {
    WORDS
        .iter()
        .fold(text.to_owned(), |t, (key, touch)| t.replace(key, touch))
}

/// A note of the HUD, reworded.
pub fn reword_note(note: &'static str) -> &'static str {
    WORDS
        .iter()
        .find(|(key, _)| *key == note)
        .map_or(note, |(_, touch)| touch)
}

/// A card in flight, reworded.
pub fn reword_card(card: &mut UiBanner) {
    card.header = reword(&card.header);
    for line in &mut card.lines {
        *line = reword(line);
    }
}

/// The button to touch for `action`, for texts that name its key.
pub fn name_of(action: ButtonAction) -> Option<String> {
    if action == ButtonAction::FreeLook {
        return Some("a drag of the finger".to_owned());
    }
    RARE.iter()
        .find(|r| r.0 == action)
        .map(|(_, label)| format!("More, {label}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHONE: (u32, u32) = (2400, 1080);
    const FLYING: TouchState = TouchState {
        throttle: 0.7,
        on_ground: false,
        online: false,
        film: false,
        armed: true,
        bombs: false,
        inverted: false,
    };

    fn phone() -> Touch {
        let mut t = Touch::new(420.0);
        t.panel(PHONE, &FLYING);
        t
    }

    fn frame() -> ActionFrame {
        ActionFrame {
            axes: [0.0; AxisAction::COUNT],
            mouse_look_px: [0.0; 2],
            stick_moved: false,
            throttle: 0.7,
            held: [false; ButtonAction::COUNT],
            pressed: [false; ButtonAction::COUNT],
        }
    }

    fn after(t: &mut Touch, s: &TouchState) -> ActionFrame {
        let mut f = frame();
        t.apply(&mut f, s);
        f
    }

    fn middle(t: &Touch, label: &str) -> [f32; 2] {
        let b = t.layout.buttons.iter().find(|b| b.label == label);
        let r = b.expect("button").rect;
        [r.x + r.w * 0.5, r.y + r.h * 0.5]
    }

    #[test]
    fn the_stick_starts_where_the_thumb_lands() {
        let mut t = phone();
        t.down(1, [400.0, 700.0]);
        let f = after(&mut t, &FLYING);
        assert_eq!(f.axis(AxisAction::Roll), 0.0);
        t.moved(1, [2000.0, 700.0]);
        assert_eq!(after(&mut t, &FLYING).axis(AxisAction::Roll), 1.0);
        t.moved(1, [400.0, 5000.0]);
        let f = after(&mut t, &FLYING);
        assert_eq!(f.axis(AxisAction::Pitch), 1.0, "down is pull");
        assert_eq!(f.axis(AxisAction::Yaw), 0.0);
        let inverted = TouchState {
            inverted: true,
            ..FLYING
        };
        assert_eq!(after(&mut t, &inverted).axis(AxisAction::Pitch), -1.0);
        t.up(1);
        assert_eq!(after(&mut t, &FLYING).axis(AxisAction::Pitch), 0.0);
    }

    #[test]
    fn fingers_fly_and_shoot_at_once() {
        let mut t = phone();
        t.down(1, [400.0, 700.0]);
        t.moved(1, [420.0, 900.0]);
        t.down(2, middle(&t, "Gun"));
        let r = t.layout.throttle.expect("throttle");
        t.down(3, [r.x + 5.0, r.y]);
        let f = after(&mut t, &FLYING);
        assert!(f.axis(AxisAction::Pitch) > 0.9);
        assert!(f.just_pressed(ButtonAction::FireGun) && f.is_held(ButtonAction::FireGun));
        assert_eq!(f.throttle, 1.0);
        let f = after(&mut t, &FLYING);
        assert!(!f.just_pressed(ButtonAction::FireGun) && f.is_held(ButtonAction::FireGun));
    }

    #[test]
    fn a_tap_within_one_frame_still_counts() {
        let mut t = phone();
        t.down(1, middle(&t, "Flare"));
        t.up(1);
        assert!(after(&mut t, &FLYING).just_pressed(ButtonAction::DeployFlare));
        assert!(!after(&mut t, &FLYING).is_held(ButtonAction::DeployFlare));
    }

    #[test]
    fn the_brake_is_the_right_one() {
        let mut t = phone();
        t.down(1, middle(&t, "Brake"));
        let f = after(&mut t, &FLYING);
        assert!(f.just_pressed(ButtonAction::ToggleAirbrake));
        assert_eq!(f.axis(AxisAction::WheelBrake), 0.0);
        let rolling = TouchState {
            on_ground: true,
            ..FLYING
        };
        assert_eq!(after(&mut t, &rolling).axis(AxisAction::WheelBrake), 1.0);
    }

    #[test]
    fn a_drag_looks_and_a_tap_works_the_cockpit() {
        let mut t = phone();
        t.down(1, [1200.0, 300.0]);
        assert!(!after(&mut t, &FLYING).is_held(ButtonAction::FreeLook));
        t.moved(1, [1400.0, 300.0]);
        let f = after(&mut t, &FLYING);
        assert!(f.is_held(ButtonAction::FreeLook) && f.mouse_look_px[0] > 100.0);
        assert!(!f.just_pressed(ButtonAction::FreeLook));
        t.up(1);
        assert_eq!(t.take_tap(), None);
        t.down(2, [1200.0, 540.0]);
        t.up(2);
        assert_eq!(t.take_tap(), Some(([0.5, 0.5], false)));
        assert_eq!(t.take_tap(), Some(([0.5, 0.5], true)));
        assert_eq!(t.take_tap(), None);
    }

    #[test]
    fn more_shows_the_rare_buttons_until_one_is_used() {
        let mut t = phone();
        assert!(!t.layout.buttons.iter().any(|b| b.label == "Hook"));
        t.down(1, middle(&t, "More"));
        t.up(1);
        after(&mut t, &FLYING);
        t.panel(PHONE, &FLYING);
        t.down(1, middle(&t, "Hook"));
        t.up(1);
        assert!(after(&mut t, &FLYING).just_pressed(ButtonAction::ToggleHook));
        t.panel(PHONE, &FLYING);
        assert!(!t.layout.buttons.iter().any(|b| b.label == "Hook"));
    }

    #[test]
    fn nothing_overlaps_or_leaves_any_screen() {
        // Phones, small and large, and tablets.
        for (size, dpi) in [
            ((2400, 1080), 420.0),
            ((1600, 720), 320.0),
            ((1280, 720), 320.0),
            ((3200, 1440), 560.0),
            ((2560, 1600), 320.0),
            ((2048, 1536), 320.0),
            ((1280, 800), 160.0),
        ] {
            for film in [false, true] {
                let s = TouchState {
                    film,
                    online: true,
                    ..FLYING
                };
                let l = layout(dpi, size, &s, true);
                let screen = Rect::new(0.0, 0.0, size.0 as f32, size.1 as f32);
                let mut all: Vec<_> = l.buttons.iter().map(|b| (b.label, b.rect)).collect();
                all.extend(l.throttle.map(|r| ("throttle", r)));
                for (i, (a, r)) in all.iter().enumerate() {
                    assert!(screen.encloses(r), "{a} {size:?}");
                    for (b, q) in &all[i + 1..] {
                        let apart = r.right() <= q.x
                            || q.right() <= r.x
                            || r.bottom() <= q.y
                            || q.bottom() <= r.y;
                        assert!(apart, "{a} and {b} on {size:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_pad_takes_over_until_the_next_touch() {
        let mut t = phone();
        t.yield_to_pad();
        assert!(t.panel(PHONE, &FLYING).is_none());
        t.active = true;
        t.down(1, [400.0, 700.0]);
        t.yield_to_pad();
        assert!(t.is_active(), "a finger is down");
    }

    #[test]
    fn missions_name_no_keys_on_a_touch_screen() {
        let missions = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/missions");
        for dir in std::fs::read_dir(missions).expect("missions") {
            let dir = dir.expect("mission").path();
            for file in ["mission.lua", "mission.ron"] {
                let Ok(text) = std::fs::read_to_string(dir.join(file)) else {
                    continue;
                };
                let text = reword(&text);
                for key in [
                    "Shift", "Ctrl", "mouse", "LMB", "RMB", "Enter", "Space", "Tab", "(G)", "(K)",
                    "(N)", "with S", "M s", "X drops",
                ] {
                    let said = text
                        .lines()
                        .filter(|l| {
                            !l.trim_start().starts_with("--") && !l.trim_start().starts_with("//")
                        })
                        .find(|l| l.contains(key));
                    assert_eq!(said, None, "{key} in {}", dir.display());
                }
            }
        }
    }
}
