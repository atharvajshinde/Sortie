//! SDL2 device hub with dynamic joystick/gamepad hot-plug and snapshot capture.

use std::collections::BTreeMap;

use sdl2::controller::{Axis as SdlPadAxis, Button as SdlPadButton, GameController};
use sdl2::event::Event;
use sdl2::joystick::{HatState, Joystick};
use sdl2::keyboard::Scancode;
use sdl2::mouse::MouseButton;
use sdl2::{GameControllerSubsystem, JoystickSubsystem};

use crate::config::{GamepadAxisKind, GamepadButtonKind};
use crate::mapper::{InputSnapshot, JoySnapshot};

/// Manages live SDL2 joysticks, HOTAS devices, game controllers and mouse deltas,
/// supporting hot-plug addition and removal at runtime.
pub struct SdlInputHub {
    joystick_sub: Option<JoystickSubsystem>,
    controller_sub: Option<GameControllerSubsystem>,
    joysticks: BTreeMap<u32, Joystick>,
    controllers: BTreeMap<u32, GameController>,
    last_rumble: Option<std::time::Instant>,
    mouse_dx: f32,
    mouse_dy: f32,
    mouse_wheel: f32,
}

impl std::fmt::Debug for SdlInputHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SdlInputHub")
            .field("joysticks", &self.joysticks.len())
            .field("controllers", &self.controllers.len())
            .finish()
    }
}

impl SdlInputHub {
    /// Initialises SDL joystick and game-controller subsystems and opens any
    /// devices already connected.
    pub fn new(sdl: &sdl2::Sdl) -> Self {
        let joystick_sub = sdl.joystick().ok();
        let controller_sub = sdl.game_controller().ok();
        let mut hub = Self {
            joystick_sub,
            controller_sub,
            joysticks: BTreeMap::new(),
            controllers: BTreeMap::new(),
            last_rumble: None,
            mouse_dx: 0.0,
            mouse_dy: 0.0,
            mouse_wheel: 0.0,
        };
        hub.scan_existing();
        hub
    }

    /// Short, overlapping pulses expire automatically on pause or loss of focus.
    pub fn rumble(&mut self, low: f32, high: f32) {
        if low.max(high) < 0.02
            || self
                .last_rumble
                .is_some_and(|t| t.elapsed().as_millis() < 32)
        {
            return;
        }
        self.last_rumble = Some(std::time::Instant::now());
        let strength = |v: f32| (v.clamp(0., 1.) * 65535.) as u16;
        for pad in self.controllers.values_mut().filter(|pad| pad.has_rumble()) {
            let _ = pad.set_rumble(strength(low), strength(high), 65);
        }
    }

    fn scan_existing(&mut self) {
        let count = self
            .joystick_sub
            .as_ref()
            .and_then(|j| j.num_joysticks().ok())
            .unwrap_or(0);
        for idx in 0..count {
            self.open_device_index(idx);
        }
    }

    fn open_device_index(&mut self, which: u32) {
        let is_pad = self
            .controller_sub
            .as_ref()
            .is_some_and(|c| c.is_game_controller(which));
        if is_pad && let Some(cs) = &self.controller_sub {
            match cs.open(which) {
                Ok(pad) => {
                    let id = pad.instance_id();
                    tracing::info!("hot-plug: opened gamepad `{}` (id {id})", pad.name());
                    self.controllers.insert(id, pad);
                    return;
                }
                Err(e) => tracing::warn!("failed to open gamepad {which}: {e}"),
            }
        }
        if let Some(js_sub) = &self.joystick_sub {
            match js_sub.open(which) {
                Ok(js) => {
                    let id = js.instance_id();
                    tracing::info!("hot-plug: opened joystick `{}` (id {id})", js.name());
                    self.joysticks.insert(id, js);
                }
                Err(e) => tracing::warn!("failed to open joystick {which}: {e}"),
            }
        }
    }

    /// Feeds one SDL event into the hub for hot-plug and mouse motion/wheel accumulation.
    pub fn handle_event(&mut self, event: &Event) {
        match *event {
            Event::JoyDeviceAdded { which, .. } => {
                self.open_device_index(which);
            }
            Event::JoyDeviceRemoved { which, .. } => {
                if let Some(js) = self.joysticks.remove(&which) {
                    tracing::info!("hot-plug: removed joystick `{}` (id {which})", js.name());
                }
            }
            Event::ControllerDeviceAdded { which, .. } => {
                self.open_device_index(which);
            }
            Event::ControllerDeviceRemoved { which, .. } => {
                if let Some(pad) = self.controllers.remove(&which) {
                    tracing::info!("hot-plug: removed gamepad `{}` (id {which})", pad.name());
                }
            }
            Event::MouseMotion { xrel, yrel, .. } => {
                self.mouse_dx += xrel as f32;
                self.mouse_dy += yrel as f32;
            }
            Event::MouseWheel { y, .. } => {
                self.mouse_wheel += y as f32;
            }
            _ => {}
        }
    }

    /// Number of currently connected joysticks and gamepads.
    pub fn connected_device_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.joysticks.values().map(Joystick::name).collect();
        names.extend(self.controllers.values().map(GameController::name));
        names
    }

    /// Captures a complete [`InputSnapshot`] and resets per-frame mouse deltas.
    pub fn poll_snapshot(&mut self, pump: &sdl2::EventPump) -> InputSnapshot {
        let mut snap = InputSnapshot {
            mouse_dx: self.mouse_dx,
            mouse_dy: self.mouse_dy,
            mouse_wheel: self.mouse_wheel,
            ..InputSnapshot::default()
        };
        self.mouse_dx = 0.0;
        self.mouse_dy = 0.0;
        self.mouse_wheel = 0.0;

        let keys = pump.keyboard_state();
        for sc in keys.pressed_scancodes() {
            if let Some(name) = scancode_name(sc) {
                snap.keys_down.insert(name.to_owned());
            }
        }

        let mouse = pump.mouse_state();
        if mouse.is_mouse_button_pressed(MouseButton::Left) {
            snap.mouse_buttons.insert(1);
        }
        if mouse.is_mouse_button_pressed(MouseButton::Middle) {
            snap.mouse_buttons.insert(2);
        }
        if mouse.is_mouse_button_pressed(MouseButton::Right) {
            snap.mouse_buttons.insert(3);
        }

        for js in self.joysticks.values() {
            let n_axes = js.num_axes() as usize;
            let mut axes = Vec::with_capacity(n_axes);
            for a in 0..n_axes {
                let raw = js.axis(a as u32).unwrap_or(0);
                axes.push((f32::from(raw) / 32767.0).clamp(-1.0, 1.0));
            }
            let n_btns = js.num_buttons() as usize;
            let mut buttons = Vec::with_capacity(n_btns);
            for b in 0..n_btns {
                buttons.push(js.button(b as u32).unwrap_or(false));
            }
            let n_hats = js.num_hats() as usize;
            let mut hats = Vec::with_capacity(n_hats);
            for h in 0..n_hats {
                let st = js.hat(h as u32).unwrap_or(HatState::Centered);
                hats.push(hat_state_flags(st));
            }
            snap.joysticks.push(JoySnapshot {
                name: js.name(),
                axes,
                buttons,
                hats,
            });
        }

        for pad in self.controllers.values() {
            for (sdl_ax, kind) in [
                (SdlPadAxis::LeftX, GamepadAxisKind::LeftX),
                (SdlPadAxis::LeftY, GamepadAxisKind::LeftY),
                (SdlPadAxis::RightX, GamepadAxisKind::RightX),
                (SdlPadAxis::RightY, GamepadAxisKind::RightY),
                (SdlPadAxis::TriggerLeft, GamepadAxisKind::TriggerLeft),
                (SdlPadAxis::TriggerRight, GamepadAxisKind::TriggerRight),
            ] {
                let val = (f32::from(pad.axis(sdl_ax)) / 32767.0).clamp(-1.0, 1.0);
                let entry = snap.gamepad_axes.entry(kind).or_insert(0.0);
                if val.abs() > entry.abs() {
                    *entry = val;
                }
            }
            for (sdl_btn, kind) in [
                (SdlPadButton::A, GamepadButtonKind::A),
                (SdlPadButton::B, GamepadButtonKind::B),
                (SdlPadButton::X, GamepadButtonKind::X),
                (SdlPadButton::Y, GamepadButtonKind::Y),
                (SdlPadButton::LeftShoulder, GamepadButtonKind::LeftShoulder),
                (
                    SdlPadButton::RightShoulder,
                    GamepadButtonKind::RightShoulder,
                ),
                (SdlPadButton::DPadUp, GamepadButtonKind::DPadUp),
                (SdlPadButton::DPadDown, GamepadButtonKind::DPadDown),
                (SdlPadButton::DPadLeft, GamepadButtonKind::DPadLeft),
                (SdlPadButton::DPadRight, GamepadButtonKind::DPadRight),
                (SdlPadButton::Start, GamepadButtonKind::Start),
                (SdlPadButton::Back, GamepadButtonKind::Back),
                (SdlPadButton::LeftStick, GamepadButtonKind::LeftStick),
                (SdlPadButton::RightStick, GamepadButtonKind::RightStick),
            ] {
                if pad.button(sdl_btn) {
                    snap.gamepad_buttons.insert(kind);
                }
            }
        }

        snap
    }
}

fn hat_state_flags(st: HatState) -> (bool, bool, bool, bool) {
    match st {
        HatState::Centered => (false, false, false, false),
        HatState::Up => (true, false, false, false),
        HatState::Down => (false, true, false, false),
        HatState::Left => (false, false, true, false),
        HatState::Right => (false, false, false, true),
        HatState::RightUp => (true, false, false, true),
        HatState::RightDown => (false, true, false, true),
        HatState::LeftUp => (true, false, true, false),
        HatState::LeftDown => (false, true, true, false),
    }
}

/// Maps an SDL [`Scancode`] to its portable string identifier stored in `controls.ron`.
pub fn scancode_name(sc: Scancode) -> Option<&'static str> {
    Some(match sc {
        Scancode::A => "A",
        Scancode::B => "B",
        Scancode::C => "C",
        Scancode::D => "D",
        Scancode::E => "E",
        Scancode::F => "F",
        Scancode::G => "G",
        Scancode::H => "H",
        Scancode::I => "I",
        Scancode::J => "J",
        Scancode::K => "K",
        Scancode::L => "L",
        Scancode::M => "M",
        Scancode::N => "N",
        Scancode::O => "O",
        Scancode::P => "P",
        Scancode::Q => "Q",
        Scancode::R => "R",
        Scancode::S => "S",
        Scancode::T => "T",
        Scancode::U => "U",
        Scancode::V => "V",
        Scancode::W => "W",
        Scancode::X => "X",
        Scancode::Y => "Y",
        Scancode::Z => "Z",
        Scancode::Num0 => "0",
        Scancode::Num1 => "1",
        Scancode::Num2 => "2",
        Scancode::Num3 => "3",
        Scancode::Num4 => "4",
        Scancode::Num5 => "5",
        Scancode::Num6 => "6",
        Scancode::Num7 => "7",
        Scancode::Num8 => "8",
        Scancode::Num9 => "9",
        Scancode::Up => "Up",
        Scancode::Down => "Down",
        Scancode::Left => "Left",
        Scancode::Right => "Right",
        Scancode::Space => "Space",
        Scancode::Return => "Return",
        Scancode::Escape => "Escape",
        Scancode::Tab => "Tab",
        Scancode::Backspace => "Backspace",
        Scancode::Delete => "Delete",
        Scancode::LShift => "LShift",
        Scancode::RShift => "RShift",
        Scancode::LCtrl => "LCtrl",
        Scancode::RCtrl => "RCtrl",
        Scancode::LAlt => "LAlt",
        Scancode::RAlt => "RAlt",
        Scancode::Minus => "Minus",
        Scancode::Equals => "Equals",
        Scancode::LeftBracket => "LeftBracket",
        Scancode::RightBracket => "RightBracket",
        Scancode::Semicolon => "Semicolon",
        Scancode::Comma => "Comma",
        Scancode::Period => "Period",
        Scancode::Slash => "Slash",
        Scancode::F1 => "F1",
        Scancode::F2 => "F2",
        Scancode::F3 => "F3",
        Scancode::F4 => "F4",
        Scancode::F5 => "F5",
        Scancode::F6 => "F6",
        Scancode::F7 => "F7",
        Scancode::F8 => "F8",
        Scancode::F9 => "F9",
        Scancode::F10 => "F10",
        Scancode::F11 => "F11",
        Scancode::F12 => "F12",
        Scancode::Kp2 => "Kp2",
        Scancode::Kp4 => "Kp4",
        Scancode::Kp5 => "Kp5",
        Scancode::Kp6 => "Kp6",
        Scancode::Kp8 => "Kp8",
        Scancode::KpPlus => "KpPlus",
        Scancode::KpMinus => "KpMinus",
        _ => return None,
    })
}
