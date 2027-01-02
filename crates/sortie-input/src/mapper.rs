//! Pure, hardware-independent input snapshot evaluation and binding capture.

use std::collections::{BTreeMap, BTreeSet};

use crate::actions::{AxisAction, ButtonAction};
use crate::calibration::{apply_bipolar, apply_unipolar};
use crate::config::{
    BindingSource, DeviceMatch, GamepadAxisKind, GamepadButtonKind, HatDir, InputConfig,
    MouseAxisKind,
};

/// Deflection of a stick that counts as the player using it.
const STICK_MOVED: f32 = 0.05;

/// State of one connected raw joystick / HOTAS device for one frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct JoySnapshot {
    /// SDL device name (for [`DeviceMatch::NameContains`]).
    pub name: String,
    /// Normalized axis values in `-1.0..=1.0`.
    pub axes: Vec<f32>,
    /// Pressed button states.
    pub buttons: Vec<bool>,
    /// POV hat states as `(up, down, left, right)`.
    pub hats: Vec<(bool, bool, bool, bool)>,
}

/// Complete hardware-agnostic snapshot of all input devices for one frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InputSnapshot {
    /// Currently pressed keyboard scancode names (uppercase-insensitive match uses canonical names).
    pub keys_down: BTreeSet<String>,
    /// Currently pressed mouse buttons (`1` = left, `2` = middle, `3` = right).
    pub mouse_buttons: BTreeSet<u8>,
    /// Mouse motion in pixels since the previous frame.
    pub mouse_dx: f32,
    /// Mouse vertical motion in pixels since the previous frame.
    pub mouse_dy: f32,
    /// Mouse vertical scroll wheel delta since the previous frame.
    pub mouse_wheel: f32,
    /// Connected joysticks / HOTAS devices.
    pub joysticks: Vec<JoySnapshot>,
    /// Connected standard gamepad axes (merged across active controllers by max magnitude).
    pub gamepad_axes: BTreeMap<GamepadAxisKind, f32>,
    /// Currently pressed standard gamepad buttons.
    pub gamepad_buttons: BTreeSet<GamepadButtonKind>,
}

impl InputSnapshot {
    /// Takes the buttons of the mouse away from the flight, and its wheel if
    /// `wheel`, while the pointer works switches. The buttons that turn the
    /// view stay.
    pub fn give_up_pointer(&mut self, config: &InputConfig, wheel: bool) {
        self.mouse_buttons.retain(|b| config.looks_with_mouse(*b));
        if wheel {
            self.mouse_wheel = 0.0;
        }
    }

    /// Evaluates whether a digital [`BindingSource`] is currently active.
    pub fn is_source_pressed(&self, src: &BindingSource) -> bool {
        match src {
            BindingSource::Key(name) => self.keys_down.contains(name),
            BindingSource::MouseButton(b) => self.mouse_buttons.contains(b),
            BindingSource::JoyButton { device, button } => self.joysticks.iter().any(|js| {
                device.matches(&js.name)
                    && js.buttons.get(*button as usize).copied().unwrap_or(false)
            }),
            BindingSource::JoyHat { device, hat, dir } => self.joysticks.iter().any(|js| {
                if !device.matches(&js.name) {
                    return false;
                }
                let Some(&(u, d, l, r)) = js.hats.get(*hat as usize) else {
                    return false;
                };
                match dir {
                    HatDir::Up => u,
                    HatDir::Down => d,
                    HatDir::Left => l,
                    HatDir::Right => r,
                }
            }),
            BindingSource::GamepadButton(b) => self.gamepad_buttons.contains(b),
            BindingSource::GamepadAxis(
                axis @ (GamepadAxisKind::TriggerLeft | GamepadAxisKind::TriggerRight),
            ) => self.gamepad_axes.get(axis).is_some_and(|v| *v >= 0.5),
            BindingSource::JoyAxis { .. }
            | BindingSource::GamepadAxis(_)
            | BindingSource::MouseAxis { .. } => false,
        }
    }

    /// Pixels the mouse moved along `src` if it is a mouse direction bound to a
    /// look axis. The binding's sensitivity scales them from its default.
    fn look_px(&self, action: AxisAction, src: &BindingSource) -> Option<f32> {
        const DEFAULT_SENSITIVITY: f32 = 0.004;
        if !matches!(action, AxisAction::LookYaw | AxisAction::LookPitch) {
            return None;
        }
        let BindingSource::MouseAxis { axis, sensitivity } = src else {
            return None;
        };
        let px = match axis {
            MouseAxisKind::X => self.mouse_dx,
            MouseAxisKind::Y => self.mouse_dy,
            MouseAxisKind::Wheel => return None,
        };
        Some(px * sensitivity / DEFAULT_SENSITIVITY)
    }

    /// Reads an analog [`BindingSource`] value (`None` if disconnected or not an analog source).
    pub fn read_analog_raw(&self, src: &BindingSource) -> Option<f32> {
        match src {
            BindingSource::JoyAxis { device, axis } => {
                let mut best: Option<f32> = None;
                for js in &self.joysticks {
                    if !device.matches(&js.name) {
                        continue;
                    }
                    if let Some(&val) = js.axes.get(*axis as usize) {
                        let replace = best.is_none_or(|b| val.abs() > b.abs());
                        if replace {
                            best = Some(val);
                        }
                    }
                }
                best
            }
            BindingSource::GamepadAxis(axis) => self.gamepad_axes.get(axis).copied(),
            BindingSource::MouseAxis { axis, sensitivity } => {
                let raw = match axis {
                    MouseAxisKind::X => self.mouse_dx,
                    MouseAxisKind::Y => self.mouse_dy,
                    MouseAxisKind::Wheel => self.mouse_wheel,
                };
                if raw == 0.0 {
                    None
                } else {
                    Some((raw * *sensitivity).clamp(-1.0, 1.0))
                }
            }
            _ => None,
        }
    }
}

/// Evaluated action states for one rendered frame.
#[derive(Debug, Clone, PartialEq)]
pub struct ActionFrame {
    /// Continuous axis values (bipolar `-1..=1` or unipolar `0..=1`).
    pub axes: [f32; AxisAction::COUNT],
    /// Mouse movement bound to the look axes, right and up, in pixels. Kept out
    /// of `axes`: the hand gives a distance, not a speed.
    pub mouse_look_px: [f32; 2],
    /// Pitch or roll comes from a stick or gamepad now, not from keys.
    pub stick_moved: bool,
    /// Updated throttle command (`0.0..=1.0`), combining HOTAS absolute slider + digital keys.
    pub throttle: f64,
    /// Whether each discrete button is currently held down.
    pub held: [bool; ButtonAction::COUNT],
    /// Whether each discrete button transitioned from up -> down this frame.
    pub pressed: [bool; ButtonAction::COUNT],
}

impl ActionFrame {
    /// Returns the calibrated value of `axis`.
    #[inline]
    pub fn axis(&self, axis: AxisAction) -> f32 {
        self.axes[axis.index()]
    }

    /// True while `action` is held.
    #[inline]
    pub fn is_held(&self, action: ButtonAction) -> bool {
        self.held[action.index()]
    }

    /// True only on the frame `action` was pressed.
    #[inline]
    pub fn just_pressed(&self, action: ButtonAction) -> bool {
        self.pressed[action.index()]
    }
}

/// Stateful input evaluator turning [`InputSnapshot`]s into [`ActionFrame`]s.
#[derive(Debug, Clone)]
pub struct InputMapper {
    /// Active bindings and calibrations.
    pub config: InputConfig,
    prev_held: [bool; ButtonAction::COUNT],
    smooth_digital: [f32; AxisAction::COUNT],
    last_analog_throttle: Option<f32>,
}

impl InputMapper {
    /// Builds a mapper from `config`.
    pub fn new(config: InputConfig) -> Self {
        Self {
            config,
            prev_held: [false; ButtonAction::COUNT],
            smooth_digital: [0.0; AxisAction::COUNT],
            last_analog_throttle: None,
        }
    }

    /// Evaluates one frame of inputs against the active bindings and calibrations.
    pub fn evaluate(
        &mut self,
        snap: &InputSnapshot,
        dt_s: f64,
        current_throttle: f64,
    ) -> ActionFrame {
        let mut axes = [0.0_f32; AxisAction::COUNT];
        let mut mouse_look_px = [0.0_f32; 2];
        let mut stick_moved = false;
        let mut held = [false; ButtonAction::COUNT];
        let mut pressed = [false; ButtonAction::COUNT];

        for action in ButtonAction::ALL {
            let idx = action.index();
            let is_down = self
                .config
                .buttons
                .get(&action)
                .is_some_and(|list| list.iter().any(|s| snap.is_source_pressed(s)));
            held[idx] = is_down;
            pressed[idx] = is_down && !self.prev_held[idx];
            self.prev_held[idx] = is_down;
        }

        // Only multiplex when the player has the same axis on rudder and camera.
        let right = BindingSource::GamepadAxis(GamepadAxisKind::RightX);
        let shared = [AxisAction::Yaw, AxisAction::LookYaw].iter().all(|a| {
            self.config
                .axes
                .get(a)
                .is_some_and(|b| b.analog.contains(&right))
        });
        let looking = held[ButtonAction::FreeLook.index()];
        let alpha = (1.0 - (-dt_s * f64::from(self.config.keyboard_smoothing_hz)).exp()) as f32;
        let mut throttle = current_throttle.clamp(0.0, 1.0);

        for action in AxisAction::ALL {
            let idx = action.index();
            let Some(binding) = self.config.axes.get(&action) else {
                continue;
            };
            let pos = binding
                .digital_pos
                .iter()
                .any(|s| snap.is_source_pressed(s));
            let neg = binding
                .digital_neg
                .iter()
                .any(|s| snap.is_source_pressed(s));
            let digital_raw = f32::from(pos) - f32::from(neg);

            if action == AxisAction::Throttle {
                // Digital throttle adjusts incrementally; an analog HOTAS throttle overrides when moved.
                let delta = f64::from(digital_raw) * 0.45 * dt_s;
                throttle = (throttle + delta).clamp(0.0, 1.0);
                for src in &binding.analog {
                    if let Some(raw) = snap.read_analog_raw(src) {
                        let mapped = apply_unipolar(raw, &binding.calibration);
                        let moved = self
                            .last_analog_throttle
                            .is_some_and(|prev| (prev - raw).abs() > 0.005);
                        if moved {
                            throttle = f64::from(mapped);
                        }
                        self.last_analog_throttle = Some(raw);
                        break;
                    }
                }
                axes[idx] = throttle as f32;
                continue;
            }

            if action == AxisAction::WheelBrake {
                let mut val = if pos { 1.0_f32 } else { 0.0_f32 };
                for src in &binding.analog {
                    if let Some(raw) = snap.read_analog_raw(src) {
                        let mapped = match src {
                            BindingSource::GamepadAxis(
                                GamepadAxisKind::TriggerLeft | GamepadAxisKind::TriggerRight,
                            ) => {
                                // SDL triggers already run 0..1; remap to -1..1 for apply_unipolar.
                                apply_unipolar(raw * 2.0 - 1.0, &binding.calibration)
                            }
                            _ => apply_unipolar(raw, &binding.calibration),
                        };
                        if mapped > val {
                            val = mapped;
                        }
                    }
                }
                axes[idx] = val.clamp(0.0, 1.0);
                continue;
            }

            // Smooth digital flight controls; look/zoom stay responsive without lag.
            let digital_val = if matches!(
                action,
                AxisAction::Pitch | AxisAction::Roll | AxisAction::Yaw
            ) {
                self.smooth_digital[idx] += (digital_raw - self.smooth_digital[idx]) * alpha;
                if binding.calibration.invert {
                    -self.smooth_digital[idx]
                } else {
                    self.smooth_digital[idx]
                }
            } else if binding.calibration.invert {
                -digital_raw
            } else {
                digital_raw
            };

            let mut best_analog = 0.0_f32;
            let mut has_mouse = false;
            for src in &binding.analog {
                if shared
                    && matches!(
                        src,
                        BindingSource::GamepadAxis(
                            GamepadAxisKind::RightX | GamepadAxisKind::RightY
                        )
                    )
                    && ((action == AxisAction::Yaw && looking)
                        || (matches!(action, AxisAction::LookYaw | AxisAction::LookPitch)
                            && !looking))
                {
                    continue;
                }
                if let Some(px) = snap.look_px(action, src) {
                    let px = if binding.calibration.invert { -px } else { px };
                    mouse_look_px[usize::from(action == AxisAction::LookPitch)] += px;
                    continue;
                }
                if let Some(raw) = snap.read_analog_raw(src) {
                    let mapped = if matches!(src, BindingSource::MouseAxis { .. }) {
                        has_mouse = true;
                        if binding.calibration.invert {
                            -raw
                        } else {
                            raw
                        }
                    } else if let BindingSource::GamepadAxis(
                        axis @ (GamepadAxisKind::LeftX | GamepadAxisKind::LeftY),
                    ) = src
                        && matches!(action, AxisAction::Roll | AxisAction::Pitch)
                    {
                        // Shape the radius once so shallow banks survive a hard pull.
                        let other = if *axis == GamepadAxisKind::LeftX {
                            GamepadAxisKind::LeftY
                        } else {
                            GamepadAxisKind::LeftX
                        };
                        let radius =
                            raw.hypot(snap.gamepad_axes.get(&other).copied().unwrap_or_default());
                        apply_bipolar(radius, &binding.calibration) * raw / radius.max(f32::EPSILON)
                    } else {
                        apply_bipolar(raw, &binding.calibration)
                    };
                    if mapped.abs() > best_analog.abs() {
                        best_analog = mapped;
                    }
                }
            }
            if matches!(action, AxisAction::Pitch | AxisAction::Roll) {
                stick_moved |= best_analog.abs() > STICK_MOVED;
            }
            axes[idx] = if best_analog.abs() > 1e-4 || has_mouse {
                best_analog.clamp(-1.0, 1.0)
            } else {
                digital_val.clamp(-1.0, 1.0)
            };
        }

        ActionFrame {
            axes,
            mouse_look_px,
            stick_moved,
            throttle,
            held,
            pressed,
        }
    }
}

/// Detects the first newly triggered input between `prev` and `curr` for
/// interactive rebinding. `want_analog` listens for joystick/gamepad axes too.
pub fn capture_binding(
    prev: &InputSnapshot,
    curr: &InputSnapshot,
    want_analog: bool,
) -> Option<BindingSource> {
    // 1. Newly pressed key (ignore Escape, which cancels rebinding).
    for k in &curr.keys_down {
        if k != "Escape" && !prev.keys_down.contains(k) {
            return Some(BindingSource::Key(k.clone()));
        }
    }
    // 2. Newly pressed mouse button.
    for &mb in &curr.mouse_buttons {
        if !prev.mouse_buttons.contains(&mb) {
            return Some(BindingSource::MouseButton(mb));
        }
    }
    // 3. Newly pressed gamepad button.
    for &gb in &curr.gamepad_buttons {
        if !prev.gamepad_buttons.contains(&gb) {
            return Some(BindingSource::GamepadButton(gb));
        }
    }
    if !want_analog {
        for axis in [GamepadAxisKind::TriggerLeft, GamepadAxisKind::TriggerRight] {
            let src = BindingSource::GamepadAxis(axis);
            if curr.is_source_pressed(&src) && !prev.is_source_pressed(&src) {
                return Some(src);
            }
        }
    }
    // 4. Newly pressed joystick button or hat.
    for (ji, js) in curr.joysticks.iter().enumerate() {
        let prev_js = prev.joysticks.get(ji);
        for (bi, &down) in js.buttons.iter().enumerate() {
            let was = prev_js
                .and_then(|p| p.buttons.get(bi).copied())
                .unwrap_or(false);
            if down && !was {
                return Some(BindingSource::JoyButton {
                    device: DeviceMatch::NameContains(js.name.clone()),
                    button: bi as u8,
                });
            }
        }
        for (hi, &(u, d, l, r)) in js.hats.iter().enumerate() {
            let (pu, pd, pl, pr) = prev_js
                .and_then(|p| p.hats.get(hi).copied())
                .unwrap_or((false, false, false, false));
            for (now, was, dir) in [
                (u, pu, HatDir::Up),
                (d, pd, HatDir::Down),
                (l, pl, HatDir::Left),
                (r, pr, HatDir::Right),
            ] {
                if now && !was {
                    return Some(BindingSource::JoyHat {
                        device: DeviceMatch::Any,
                        hat: hi as u8,
                        dir,
                    });
                }
            }
        }
    }
    // 5. Significant analog axis deflection when binding an axis.
    if want_analog {
        for (ji, js) in curr.joysticks.iter().enumerate() {
            let prev_js = prev.joysticks.get(ji);
            for (ai, &val) in js.axes.iter().enumerate() {
                let pval = prev_js.and_then(|p| p.axes.get(ai).copied()).unwrap_or(0.0);
                if (val - pval).abs() > 0.35 && val.abs() > 0.5 {
                    return Some(BindingSource::JoyAxis {
                        device: DeviceMatch::NameContains(js.name.clone()),
                        axis: ai as u8,
                    });
                }
            }
        }
        for (&axis, &val) in &curr.gamepad_axes {
            let pval = prev.gamepad_axes.get(&axis).copied().unwrap_or(0.0);
            if (val - pval).abs() > 0.35 && val.abs() > 0.5 {
                return Some(BindingSource::GamepadAxis(axis));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_pitch_smooths_and_buttons_edge_trigger() {
        let mut mapper = InputMapper::new(InputConfig::default_profile());
        let mut snap = InputSnapshot::default();
        snap.keys_down.insert("S".to_owned());
        snap.keys_down.insert("G".to_owned());

        let f1 = mapper.evaluate(&snap, 1.0 / 60.0, 0.5);
        assert!(f1.axis(AxisAction::Pitch) > 0.1 && f1.axis(AxisAction::Pitch) < 0.5);
        assert!(f1.is_held(ButtonAction::ToggleGear));
        assert!(f1.just_pressed(ButtonAction::ToggleGear));

        // Second frame with same key held: still held, no longer just_pressed.
        let f2 = mapper.evaluate(&snap, 1.0 / 60.0, 0.5);
        assert!(f2.axis(AxisAction::Pitch) > f1.axis(AxisAction::Pitch));
        assert!(f2.is_held(ButtonAction::ToggleGear));
        assert!(!f2.just_pressed(ButtonAction::ToggleGear));
    }

    #[test]
    fn looking_never_steers_the_rudder_and_trigger_crosses_once() {
        let mut mapper = InputMapper::new(InputConfig::default());
        let mut snap = InputSnapshot::default();
        snap.gamepad_axes.insert(GamepadAxisKind::RightX, 0.8);
        snap.gamepad_axes
            .insert(GamepadAxisKind::TriggerRight, 0.49);
        let fly = mapper.evaluate(&snap, 1. / 144., 0.);
        assert!(fly.axis(AxisAction::Yaw) > 0.5);
        assert_eq!(fly.axis(AxisAction::LookYaw), 0.);
        assert!(!fly.is_held(ButtonAction::FireGun));
        let before = snap.clone();
        snap.gamepad_axes
            .insert(GamepadAxisKind::TriggerRight, 0.51);
        assert_eq!(
            capture_binding(&before, &snap, false),
            Some(BindingSource::GamepadAxis(GamepadAxisKind::TriggerRight))
        );
        snap.gamepad_buttons.insert(GamepadButtonKind::LeftStick);
        let look = mapper.evaluate(&snap, 1. / 144., 0.);
        assert_eq!(look.axis(AxisAction::Yaw), 0.);
        assert!(look.axis(AxisAction::LookYaw) > 0.5);
        assert!(look.just_pressed(ButtonAction::FireGun));
        assert!(
            !mapper
                .evaluate(&snap, 1. / 144., 0.)
                .just_pressed(ButtonAction::FireGun)
        );
    }

    #[test]
    fn flight_stick_preserves_angle_and_has_a_round_dead_zone() {
        let mut mapper = InputMapper::new(InputConfig::default_profile());
        let mut fly = |x, y| {
            let mut snap = InputSnapshot::default();
            snap.gamepad_axes.insert(GamepadAxisKind::LeftX, x);
            snap.gamepad_axes.insert(GamepadAxisKind::LeftY, y);
            let frame = mapper.evaluate(&snap, 1. / 144., 0.);
            (frame.axis(AxisAction::Roll), frame.axis(AxisAction::Pitch))
        };
        assert_eq!(fly(0.04, 0.04), (0., 0.));
        let (x, y) = fly(0.05, -0.8);
        assert!((y / x + 16.).abs() < 0.001);
        let (x, y) = fly(0.6, 0.8);
        assert!((x.hypot(y) - 1.).abs() < 0.001);
    }

    #[test]
    fn hotas_axis_overrides_keyboard_with_curve_and_deadzone() {
        let mut cfg = InputConfig::default_profile();
        cfg.axes
            .get_mut(&AxisAction::Roll)
            .expect("roll")
            .calibration = crate::calibration::AxisCalibration {
            deadzone: 0.1,
            saturation: 1.0,
            curve: 2.0,
            invert: false,
        };
        let mut mapper = InputMapper::new(cfg);

        let mut snap = InputSnapshot::default();
        snap.joysticks.push(JoySnapshot {
            name: "VKB Gladiator NXT".to_owned(),
            axes: vec![0.55, 0.0, 0.0, -1.0],
            buttons: vec![true, false],
            hats: vec![],
        });
        let f = mapper.evaluate(&snap, 1.0 / 60.0, 0.5);
        // (0.55 - 0.1) / 0.9 = 0.5; 0.5^2 = 0.25
        assert!((f.axis(AxisAction::Roll) - 0.25).abs() < 1e-4);
        assert!(f.just_pressed(ButtonAction::FireGun));
    }

    #[test]
    fn hotas_throttle_overrides_only_when_moved() {
        let mut mapper = InputMapper::new(InputConfig::default_profile());
        let mut snap = InputSnapshot::default();
        snap.joysticks.push(JoySnapshot {
            name: "TWCS Throttle".to_owned(),
            axes: vec![0.0, 0.0, 0.0, 0.0],
            buttons: vec![],
            hats: vec![],
        });
        // Initial frame: throttle unchanged at 0.78 because slider hasn't moved yet.
        let f1 = mapper.evaluate(&snap, 1.0 / 60.0, 0.78);
        assert!((f1.throttle - 0.78).abs() < 1e-6);

        // Push throttle slider full forward (-1.0 raw -> 1.0 throttle with invert=true).
        snap.joysticks[0].axes[3] = -1.0;
        let f2 = mapper.evaluate(&snap, 1.0 / 60.0, f1.throttle);
        assert!((f2.throttle - 1.0).abs() < 1e-4);
    }

    #[test]
    fn capture_binding_detects_key_and_joy_axis() {
        let prev = InputSnapshot::default();
        let mut curr = InputSnapshot::default();
        curr.keys_down.insert("P".to_owned());
        assert_eq!(
            capture_binding(&prev, &curr, false),
            Some(BindingSource::Key("P".to_owned()))
        );

        let mut prev_js = InputSnapshot::default();
        prev_js.joysticks.push(JoySnapshot {
            name: "Stick".to_owned(),
            axes: vec![0.0, 0.0],
            buttons: vec![],
            hats: vec![],
        });
        let mut curr_js = prev_js.clone();
        curr_js.joysticks[0].axes[1] = 0.85;
        assert_eq!(
            capture_binding(&prev_js, &curr_js, true),
            Some(BindingSource::JoyAxis {
                device: DeviceMatch::NameContains("Stick".to_owned()),
                axis: 1,
            })
        );
    }

    #[test]
    fn the_smallest_mouse_movement_counts_and_is_not_an_axis() {
        let mut mapper = InputMapper::new(InputConfig::default());
        let snap = InputSnapshot {
            mouse_dx: 1.0,
            mouse_dy: -900.0,
            ..InputSnapshot::default()
        };
        let f = mapper.evaluate(&snap, 1.0 / 60.0, 0.5);
        // Right is right, and away from the player is up.
        assert!((f.mouse_look_px[0] - 1.0).abs() < 1e-3);
        assert!((f.mouse_look_px[1] - 900.0).abs() < 1e-1);
        assert_eq!(f.axis(AxisAction::LookYaw), 0.0);
        assert_eq!(f.axis(AxisAction::LookPitch), 0.0);
    }
}
