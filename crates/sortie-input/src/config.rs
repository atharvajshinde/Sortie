//! Serializable input binding configuration and persistence in user config dir.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::actions::{AxisAction, ButtonAction};
use crate::calibration::AxisCalibration;

/// Current on-disk schema version for `controls.ron`.
pub const CONFIG_VERSION: u32 = 1;

/// Errors returned while loading or saving control bindings.
#[derive(Debug, thiserror::Error)]
pub enum InputConfigError {
    /// File read/write error.
    #[error("I/O error on `{path}`: {source}")]
    Io {
        /// File path.
        path: PathBuf,
        /// Underlying OS error.
        source: std::io::Error,
    },
    /// RON serialization or parsing failure.
    #[error("failed to parse or encode `{path}`: {message}")]
    Format {
        /// File path.
        path: PathBuf,
        /// Error text.
        message: String,
    },
}

/// Which physical joystick/HOTAS device a binding targets.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum DeviceMatch {
    /// Any connected joystick (great for single-stick setups).
    #[default]
    Any,
    /// Match a specific device by substring of its SDL name (e.g. `"Thrustmaster"`).
    NameContains(String),
}

impl DeviceMatch {
    /// True if this matcher accepts a joystick named `device_name`.
    pub fn matches(&self, device_name: &str) -> bool {
        match self {
            Self::Any => true,
            Self::NameContains(pat) => device_name
                .to_ascii_lowercase()
                .contains(&pat.to_ascii_lowercase()),
        }
    }
}

/// Mouse movement / scroll axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MouseAxisKind {
    /// Horizontal mouse delta.
    X,
    /// Vertical mouse delta.
    Y,
    /// Mouse scroll wheel.
    Wheel,
}

/// POV hat cardinal direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HatDir {
    Up,
    Down,
    Left,
    Right,
}

/// Standard SDL GameController axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum GamepadAxisKind {
    LeftX,
    LeftY,
    RightX,
    RightY,
    TriggerLeft,
    TriggerRight,
}

/// Standard SDL GameController buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum GamepadButtonKind {
    A,
    B,
    X,
    Y,
    LeftShoulder,
    RightShoulder,
    DPadUp,
    DPadDown,
    DPadLeft,
    DPadRight,
    Start,
    Back,
    LeftStick,
    RightStick,
}

/// A single physical input source that can drive an axis or button action.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum BindingSource {
    /// Keyboard scancode name (e.g. `"W"`, `"LShift"`, `"Space"`, `"F2"`).
    Key(String),
    /// Mouse button index (`1` = Left, `2` = Middle, `3` = Right).
    MouseButton(u8),
    /// Mouse motion or scroll axis with scale.
    MouseAxis {
        axis: MouseAxisKind,
        sensitivity: f32,
    },
    /// Raw SDL joystick / HOTAS axis.
    JoyAxis { device: DeviceMatch, axis: u8 },
    /// Raw SDL joystick / HOTAS button.
    JoyButton { device: DeviceMatch, button: u8 },
    /// Raw SDL joystick POV hat direction.
    JoyHat {
        device: DeviceMatch,
        hat: u8,
        dir: HatDir,
    },
    /// Standard gamepad axis.
    GamepadAxis(GamepadAxisKind),
    /// Standard gamepad button.
    GamepadButton(GamepadButtonKind),
}

impl BindingSource {
    /// Compact label for menus and HUD help text.
    pub fn display_label(&self) -> String {
        let of = |device: &DeviceMatch, what: String| match device {
            DeviceMatch::Any => format!("Stick {what}"),
            DeviceMatch::NameContains(n) => {
                let name: String = n.trim().chars().take(16).collect();
                format!("{} {what}", name.trim_end())
            }
        };
        match self {
            Self::Key(k) => spaced(k),
            Self::MouseButton(1) => "Left mouse".to_owned(),
            Self::MouseButton(2) => "Middle mouse".to_owned(),
            Self::MouseButton(3) => "Right mouse".to_owned(),
            Self::MouseButton(n) => format!("Mouse {n}"),
            Self::MouseAxis { axis, .. } => match axis {
                MouseAxisKind::X => "Mouse X".to_owned(),
                MouseAxisKind::Y => "Mouse Y".to_owned(),
                MouseAxisKind::Wheel => "Mouse wheel".to_owned(),
            },
            // Players count from one.
            Self::JoyAxis { device, axis } => of(device, format!("axis {}", axis + 1)),
            Self::JoyButton { device, button } => of(device, format!("button {}", button + 1)),
            Self::JoyHat { device, dir, .. } => {
                of(device, format!("hat {}", format!("{dir:?}").to_lowercase()))
            }
            Self::GamepadAxis(a) => format!(
                "Pad {}",
                match a {
                    GamepadAxisKind::LeftX => "left stick across",
                    GamepadAxisKind::LeftY => "left stick up-down",
                    GamepadAxisKind::RightX => "right stick across",
                    GamepadAxisKind::RightY => "right stick up-down",
                    GamepadAxisKind::TriggerLeft => "left trigger",
                    GamepadAxisKind::TriggerRight => "right trigger",
                }
            ),
            Self::GamepadButton(b) => format!(
                "Pad {}",
                match b {
                    GamepadButtonKind::A => "A",
                    GamepadButtonKind::B => "B",
                    GamepadButtonKind::X => "X",
                    GamepadButtonKind::Y => "Y",
                    GamepadButtonKind::LeftShoulder => "LB",
                    GamepadButtonKind::RightShoulder => "RB",
                    GamepadButtonKind::DPadUp => "up",
                    GamepadButtonKind::DPadDown => "down",
                    GamepadButtonKind::DPadLeft => "left",
                    GamepadButtonKind::DPadRight => "right",
                    GamepadButtonKind::Start => "Start",
                    GamepadButtonKind::Back => "Back",
                    GamepadButtonKind::LeftStick => "left stick press",
                    GamepadButtonKind::RightStick => "right stick press",
                }
            ),
        }
    }
}

/// A key name as printed on a keyboard: `LShift` is `L Shift`, `Equals` is
/// `=`, `Kp4` is `Num 4`.
fn spaced(key: &str) -> String {
    let symbol = match key {
        "Equals" => "=",
        "Minus" => "-",
        "Comma" => ",",
        "Period" => ".",
        "Slash" => "/",
        "Backslash" => "\\",
        "Semicolon" => ";",
        "Apostrophe" => "'",
        "Grave" => "`",
        "LeftBracket" => "[",
        "RightBracket" => "]",
        "Return" => "Enter",
        "Escape" => "Esc",
        _ => "",
    };
    if !symbol.is_empty() {
        return symbol.to_owned();
    }
    if let Some(rest) = key.strip_prefix("Kp") {
        return format!("Num {rest}");
    }
    for side in ["L", "R"] {
        if let Some(rest) = key.strip_prefix(side)
            && ["Shift", "Ctrl", "Alt", "Gui"].contains(&rest)
        {
            return format!("{side} {rest}");
        }
    }
    key.to_owned()
}

/// Bindings and calibration for one continuous [`AxisAction`].
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AxisBinding {
    /// Digital inputs that drive the positive direction (`+1`).
    pub digital_pos: Vec<BindingSource>,
    /// Digital inputs that drive the negative direction (`-1`).
    pub digital_neg: Vec<BindingSource>,
    /// Analog axes (joystick, HOTAS throttle, gamepad stick, mouse axis).
    pub analog: Vec<BindingSource>,
    /// Dead zone, saturation, response curve and inversion.
    pub calibration: AxisCalibration,
}

/// Full rebindable input configuration stored in the user's config folder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputConfig {
    /// Schema version.
    pub version: u32,
    /// Per-axis bindings and calibration.
    pub axes: BTreeMap<AxisAction, AxisBinding>,
    /// Per-button bindings (multiple sources per action are OR'd).
    pub buttons: BTreeMap<ButtonAction, Vec<BindingSource>>,
    /// Digital keyboard stick smoothing rate in `1/s`.
    pub keyboard_smoothing_hz: f32,
    /// Gamepad motor strength, zero to disable.
    pub rumble_percent: u8,
}

impl Default for InputConfig {
    fn default() -> Self {
        Self::default_profile()
    }
}

impl InputConfig {
    /// Returns the default keyboard + mouse + gamepad + joystick/HOTAS profile.
    pub fn default_profile() -> Self {
        let mut axes = BTreeMap::new();
        axes.insert(
            AxisAction::Pitch,
            AxisBinding {
                digital_pos: vec![
                    BindingSource::Key("S".to_owned()),
                    BindingSource::Key("Down".to_owned()),
                ],
                digital_neg: vec![
                    BindingSource::Key("W".to_owned()),
                    BindingSource::Key("Up".to_owned()),
                ],
                analog: vec![
                    BindingSource::JoyAxis {
                        device: DeviceMatch::Any,
                        axis: 1,
                    },
                    BindingSource::GamepadAxis(GamepadAxisKind::LeftY),
                ],
                calibration: AxisAction::Pitch.default_calibration(),
            },
        );
        axes.insert(
            AxisAction::Roll,
            AxisBinding {
                digital_pos: vec![
                    BindingSource::Key("D".to_owned()),
                    BindingSource::Key("Right".to_owned()),
                ],
                digital_neg: vec![
                    BindingSource::Key("A".to_owned()),
                    BindingSource::Key("Left".to_owned()),
                ],
                analog: vec![
                    BindingSource::JoyAxis {
                        device: DeviceMatch::Any,
                        axis: 0,
                    },
                    BindingSource::GamepadAxis(GamepadAxisKind::LeftX),
                ],
                calibration: AxisAction::Roll.default_calibration(),
            },
        );
        axes.insert(
            AxisAction::Yaw,
            AxisBinding {
                digital_pos: vec![BindingSource::Key("E".to_owned())],
                digital_neg: vec![BindingSource::Key("Q".to_owned())],
                analog: vec![
                    BindingSource::JoyAxis {
                        device: DeviceMatch::Any,
                        axis: 2,
                    },
                    BindingSource::GamepadAxis(GamepadAxisKind::RightX),
                ],
                calibration: AxisAction::Yaw.default_calibration(),
            },
        );
        axes.insert(
            AxisAction::Throttle,
            AxisBinding {
                digital_pos: vec![
                    BindingSource::Key("LShift".to_owned()),
                    BindingSource::Key("RShift".to_owned()),
                    BindingSource::Key("Equals".to_owned()),
                    BindingSource::GamepadButton(GamepadButtonKind::RightShoulder),
                ],
                digital_neg: vec![
                    BindingSource::Key("LCtrl".to_owned()),
                    BindingSource::Key("RCtrl".to_owned()),
                    BindingSource::Key("Minus".to_owned()),
                    BindingSource::GamepadButton(GamepadButtonKind::LeftShoulder),
                ],
                analog: vec![BindingSource::JoyAxis {
                    device: DeviceMatch::Any,
                    axis: 3,
                }],
                calibration: AxisAction::Throttle.default_calibration(),
            },
        );
        axes.insert(
            AxisAction::WheelBrake,
            AxisBinding {
                digital_pos: vec![BindingSource::Key("K".to_owned())],
                digital_neg: Vec::new(),
                analog: vec![BindingSource::GamepadAxis(GamepadAxisKind::TriggerLeft)],
                calibration: AxisAction::WheelBrake.default_calibration(),
            },
        );
        axes.insert(
            AxisAction::LookYaw,
            AxisBinding {
                digital_pos: vec![
                    BindingSource::Key("Kp6".to_owned()),
                    BindingSource::JoyHat {
                        device: DeviceMatch::Any,
                        hat: 0,
                        dir: HatDir::Right,
                    },
                ],
                digital_neg: vec![
                    BindingSource::Key("Kp4".to_owned()),
                    BindingSource::JoyHat {
                        device: DeviceMatch::Any,
                        hat: 0,
                        dir: HatDir::Left,
                    },
                ],
                analog: vec![
                    BindingSource::MouseAxis {
                        axis: MouseAxisKind::X,
                        sensitivity: 0.004,
                    },
                    BindingSource::GamepadAxis(GamepadAxisKind::RightX),
                ],
                calibration: AxisAction::LookYaw.default_calibration(),
            },
        );
        axes.insert(
            AxisAction::LookPitch,
            AxisBinding {
                digital_pos: vec![
                    BindingSource::Key("Kp8".to_owned()),
                    BindingSource::JoyHat {
                        device: DeviceMatch::Any,
                        hat: 0,
                        dir: HatDir::Up,
                    },
                ],
                digital_neg: vec![
                    BindingSource::Key("Kp2".to_owned()),
                    BindingSource::JoyHat {
                        device: DeviceMatch::Any,
                        hat: 0,
                        dir: HatDir::Down,
                    },
                ],
                analog: vec![
                    BindingSource::MouseAxis {
                        axis: MouseAxisKind::Y,
                        sensitivity: -0.004,
                    },
                    BindingSource::GamepadAxis(GamepadAxisKind::RightY),
                ],
                calibration: AxisAction::LookPitch.default_calibration(),
            },
        );
        axes.insert(
            AxisAction::Zoom,
            AxisBinding {
                digital_pos: vec![BindingSource::Key("RightBracket".to_owned())],
                digital_neg: vec![BindingSource::Key("LeftBracket".to_owned())],
                analog: vec![BindingSource::MouseAxis {
                    axis: MouseAxisKind::Wheel,
                    sensitivity: 0.25,
                }],
                calibration: AxisAction::Zoom.default_calibration(),
            },
        );

        let mut buttons = BTreeMap::new();
        let mut bind = |act: ButtonAction, srcs: Vec<BindingSource>| {
            buttons.insert(act, srcs);
        };
        bind(
            ButtonAction::FireGun,
            vec![
                BindingSource::Key("Space".to_owned()),
                BindingSource::MouseButton(1),
                BindingSource::JoyButton {
                    device: DeviceMatch::Any,
                    button: 0,
                },
                BindingSource::GamepadButton(GamepadButtonKind::A),
                BindingSource::GamepadAxis(GamepadAxisKind::TriggerRight),
            ],
        );
        bind(
            ButtonAction::FireMissile,
            vec![
                BindingSource::Key("Return".to_owned()),
                BindingSource::MouseButton(3),
                BindingSource::JoyButton {
                    device: DeviceMatch::Any,
                    button: 1,
                },
                BindingSource::GamepadButton(GamepadButtonKind::B),
            ],
        );
        bind(
            ButtonAction::CycleWeapon,
            vec![
                BindingSource::Key("M".to_owned()),
                BindingSource::JoyButton {
                    device: DeviceMatch::Any,
                    button: 2,
                },
                BindingSource::GamepadButton(GamepadButtonKind::Y),
            ],
        );
        bind(
            ButtonAction::DeployFlare,
            vec![
                BindingSource::Key("X".to_owned()),
                BindingSource::JoyButton {
                    device: DeviceMatch::Any,
                    button: 3,
                },
                BindingSource::GamepadButton(GamepadButtonKind::X),
            ],
        );
        bind(
            ButtonAction::ToggleMasterArm,
            vec![
                BindingSource::Key("N".to_owned()),
                BindingSource::GamepadButton(GamepadButtonKind::DPadRight),
            ],
        );
        bind(
            ButtonAction::ToggleGear,
            vec![
                BindingSource::Key("G".to_owned()),
                BindingSource::GamepadButton(GamepadButtonKind::DPadDown),
            ],
        );
        bind(
            ButtonAction::ToggleAirbrake,
            vec![
                BindingSource::Key("B".to_owned()),
                BindingSource::GamepadButton(GamepadButtonKind::DPadLeft),
            ],
        );
        bind(
            ButtonAction::ToggleCanopy,
            vec![BindingSource::Key("O".to_owned())],
        );
        bind(
            ButtonAction::ToggleHook,
            vec![BindingSource::Key("J".to_owned())],
        );
        bind(
            ButtonAction::ToggleAutoLook,
            vec![BindingSource::Key("L".to_owned())],
        );
        bind(
            ButtonAction::ShowScores,
            vec![BindingSource::Key("U".to_owned())],
        );
        bind(ButtonAction::Chat, vec![BindingSource::Key("Y".to_owned())]);
        for (action, key) in [
            (ButtonAction::Pointer, "LAlt"),
            (ButtonAction::AutoStart, "I"),
            (ButtonAction::ParkingBrake, "Z"),
            (ButtonAction::LandingLight, "0"),
            (ButtonAction::Autopilot, "9"),
            (ButtonAction::Eject, "Backspace"),
            (ButtonAction::WingSweep, "8"),
        ] {
            bind(action, vec![BindingSource::Key(key.to_owned())]);
        }
        bind(
            ButtonAction::ToggleFbw,
            vec![BindingSource::Key("F".to_owned())],
        );
        bind(
            ButtonAction::CycleCamera,
            vec![
                BindingSource::Key("V".to_owned()),
                BindingSource::GamepadButton(GamepadButtonKind::Back),
            ],
        );
        bind(
            ButtonAction::CameraCockpit,
            vec![BindingSource::Key("1".to_owned())],
        );
        bind(
            ButtonAction::CameraChase,
            vec![BindingSource::Key("2".to_owned())],
        );
        bind(
            ButtonAction::CameraFlyby,
            vec![BindingSource::Key("3".to_owned())],
        );
        bind(
            ButtonAction::CameraPadlock,
            vec![BindingSource::Key("4".to_owned())],
        );
        bind(
            ButtonAction::FreeLook,
            vec![
                BindingSource::Key("C".to_owned()),
                BindingSource::MouseButton(2),
                BindingSource::GamepadButton(GamepadButtonKind::LeftStick),
            ],
        );
        bind(
            ButtonAction::CenterView,
            vec![
                BindingSource::Key("Kp5".to_owned()),
                BindingSource::GamepadButton(GamepadButtonKind::RightStick),
            ],
        );
        bind(
            ButtonAction::CycleTarget,
            vec![
                BindingSource::Key("Tab".to_owned()),
                BindingSource::GamepadButton(GamepadButtonKind::DPadUp),
            ],
        );
        bind(
            ButtonAction::ToggleHelp,
            vec![BindingSource::Key("H".to_owned())],
        );
        bind(
            ButtonAction::OpenControls,
            vec![BindingSource::Key("F2".to_owned())],
        );
        bind(
            ButtonAction::ResetAirborne,
            vec![BindingSource::Key("R".to_owned())],
        );
        bind(
            ButtonAction::ResetRunway,
            vec![BindingSource::Key("T".to_owned())],
        );
        bind(
            ButtonAction::Pause,
            vec![
                BindingSource::Key("Escape".to_owned()),
                BindingSource::GamepadButton(GamepadButtonKind::Start),
            ],
        );
        bind(
            ButtonAction::MusicPlayPause,
            vec![BindingSource::Key("P".to_owned())],
        );
        bind(
            ButtonAction::MusicNext,
            vec![BindingSource::Key("Period".to_owned())],
        );
        bind(
            ButtonAction::MusicPrevious,
            vec![BindingSource::Key("Comma".to_owned())],
        );
        bind(
            ButtonAction::OpenMusic,
            vec![BindingSource::Key("F4".to_owned())],
        );

        Self {
            version: CONFIG_VERSION,
            axes,
            buttons,
            keyboard_smoothing_hz: 12.0,
            rumble_percent: 100,
        }
    }

    /// Free look is on this button of the mouse.
    pub fn looks_with_mouse(&self, button: u8) -> bool {
        (self.buttons.get(&ButtonAction::FreeLook))
            .is_some_and(|b| b.contains(&BindingSource::MouseButton(button)))
    }

    /// Whether anything is bound to `source`.
    fn uses(&self, source: &BindingSource) -> bool {
        let axes = self.axes.values();
        let keys = axes.flat_map(|a| a.digital_pos.iter().chain(&a.digital_neg));
        (self.buttons.values().flatten().chain(keys)).any(|s| s == source)
    }

    /// Fills any actions missing from an older or hand-edited config file.
    pub fn fill_missing_defaults(&mut self) {
        let def = Self::default_profile();
        for (k, v) in def.axes {
            self.axes.entry(k).or_insert(v);
        }
        for (k, mut v) in def.buttons {
            if !self.buttons.contains_key(&k) {
                // What the player has put on a key matters more than a new action.
                v.retain(|source| !self.uses(source));
                self.buttons.insert(k, v);
            }
        }
        if !self.keyboard_smoothing_hz.is_finite() || self.keyboard_smoothing_hz < 1.0 {
            self.keyboard_smoothing_hz = def.keyboard_smoothing_hz;
        }
    }

    /// Replaces the primary binding for `action` (preserving secondary bindings of other device classes).
    pub fn set_primary_button(&mut self, action: ButtonAction, source: BindingSource) {
        let list = self.buttons.entry(action).or_default();
        if let Some(pos) = list.iter().position(|s| s == &source) {
            list.remove(pos);
        }
        list.insert(0, source);
    }

    /// Sets an analog source on `action` (replacing existing analog binding if any).
    pub fn set_analog_axis(&mut self, action: AxisAction, source: BindingSource) {
        let entry = self
            .axes
            .entry(action)
            .or_insert_with(|| Self::default_profile().axes[&action].clone());
        if let Some(pos) = entry.analog.iter().position(|s| s == &source) {
            entry.analog.remove(pos);
        }
        entry.analog.insert(0, source);
    }

    /// Sets the primary digital positive key/button on `action`.
    pub fn set_digital_pos(&mut self, action: AxisAction, source: BindingSource) {
        let entry = self
            .axes
            .entry(action)
            .or_insert_with(|| Self::default_profile().axes[&action].clone());
        entry.digital_pos.clear();
        entry.digital_pos.push(source);
    }

    /// Sets the primary digital negative key/button on `action`.
    pub fn set_digital_neg(&mut self, action: AxisAction, source: BindingSource) {
        let entry = self
            .axes
            .entry(action)
            .or_insert_with(|| Self::default_profile().axes[&action].clone());
        entry.digital_neg.clear();
        entry.digital_neg.push(source);
    }

    /// Clears all bindings for a button action.
    pub fn clear_button(&mut self, action: ButtonAction) {
        if let Some(list) = self.buttons.get_mut(&action) {
            list.clear();
        }
    }

    /// Returns the default user config path (`$XDG_CONFIG_HOME/sortie/controls.ron`,
    /// `%APPDATA%/sortie/controls.ron` on Windows,
    /// or `$HOME/.config/sortie/controls.ron`).
    pub fn user_config_path() -> PathBuf {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME")
            && !xdg.is_empty()
        {
            return PathBuf::from(xdg).join("sortie/controls.ron");
        }
        if cfg!(windows)
            && let Some(app_data) = std::env::var_os("APPDATA")
            && !app_data.is_empty()
        {
            return PathBuf::from(app_data).join("sortie/controls.ron");
        }
        if let Some(home) = std::env::var_os("HOME")
            && !home.is_empty()
        {
            return PathBuf::from(home).join(".config/sortie/controls.ron");
        }
        PathBuf::from("controls.ron")
    }

    /// Loads an [`InputConfig`] from `path`.
    pub fn load_from_path(path: &Path) -> Result<Self, InputConfigError> {
        let text = std::fs::read_to_string(path).map_err(|source| InputConfigError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let mut cfg: Self = ron::from_str(&text).map_err(|e| InputConfigError::Format {
            path: path.to_path_buf(),
            message: e.to_string(),
        })?;
        cfg.fill_missing_defaults();
        Ok(cfg)
    }

    /// Writes this [`InputConfig`] to `path`, creating parent directories as needed.
    pub fn save_to_path(&self, path: &Path) -> Result<(), InputConfigError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|source| InputConfigError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let pretty = ron::ser::PrettyConfig::default();
        let text =
            ron::ser::to_string_pretty(self, pretty).map_err(|e| InputConfigError::Format {
                path: path.to_path_buf(),
                message: e.to_string(),
            })?;
        std::fs::write(path, text).map_err(|source| InputConfigError::Io {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Loads the user config file, falling back to defaults if absent or invalid.
    pub fn load_user_or_default() -> Self {
        let path = Self::user_config_path();
        if !path.is_file() {
            return Self::default_profile();
        }
        match Self::load_from_path(&path) {
            Ok(cfg) => {
                tracing::info!("loaded input config from {}", path.display());
                cfg
            }
            Err(e) => {
                tracing::warn!("ignoring invalid input config ({e}); using defaults");
                Self::default_profile()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn windows_config_lives_in_app_data() {
        if std::env::var_os("XDG_CONFIG_HOME").is_none() {
            let app_data = std::env::var_os("APPDATA").expect("set on Windows");
            assert!(InputConfig::user_config_path().starts_with(app_data));
        }
    }

    #[test]
    fn a_new_action_takes_no_key_the_player_uses() {
        let key = |k: &str| BindingSource::Key(k.to_owned());
        let old = || {
            let mut cfg = InputConfig::default_profile();
            cfg.buttons.remove(&ButtonAction::WingSweep);
            cfg
        };
        let mut cfg = old();
        cfg.fill_missing_defaults();
        assert_eq!(cfg.buttons[&ButtonAction::WingSweep], [key("8")]);

        let mut cfg = old();
        cfg.set_primary_button(ButtonAction::DeployFlare, key("8"));
        cfg.fill_missing_defaults();
        assert_eq!(cfg.buttons[&ButtonAction::WingSweep], []);
        assert_eq!(cfg.buttons[&ButtonAction::DeployFlare][0], key("8"));

        let mut cfg = old();
        cfg.set_digital_pos(AxisAction::Throttle, key("8"));
        cfg.fill_missing_defaults();
        assert_eq!(cfg.buttons[&ButtonAction::WingSweep], []);
    }

    #[test]
    fn default_profile_covers_every_action_and_round_trips_ron() {
        let cfg = InputConfig::default_profile();
        for a in AxisAction::ALL {
            assert!(cfg.axes.contains_key(&a), "missing axis {a:?}");
        }
        for b in ButtonAction::ALL {
            assert!(cfg.buttons.contains_key(&b), "missing button {b:?}");
        }

        let dir = std::env::temp_dir().join(format!("sortie-input-test-{}", std::process::id()));
        let file = dir.join("controls.ron");
        cfg.save_to_path(&file).expect("save");
        let loaded = InputConfig::load_from_path(&file).expect("load");
        assert_eq!(cfg, loaded);
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn device_match_is_case_insensitive() {
        let m = DeviceMatch::NameContains("warthog".to_owned());
        assert!(m.matches("Thrustmaster HOTAS Warthog Joystick"));
        assert!(!m.matches("Logitech Extreme 3D Pro"));
        assert!(DeviceMatch::Any.matches("anything"));
    }

    #[test]
    fn rebind_and_clear_mutate_expected_slots() {
        let mut cfg = InputConfig::default_profile();
        cfg.set_primary_button(ButtonAction::FireGun, BindingSource::Key("J".to_owned()));
        assert_eq!(
            cfg.buttons[&ButtonAction::FireGun][0],
            BindingSource::Key("J".to_owned())
        );
        cfg.clear_button(ButtonAction::FireGun);
        assert!(cfg.buttons[&ButtonAction::FireGun].is_empty());
    }

    #[test]
    fn legacy_and_partial_controls_config_loads_with_defaults() {
        let dir = std::env::temp_dir().join(format!("sortie-input-compat-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let file = dir.join("controls.ron");

        // Pre-0.9 / minimal controls file: omits newer actions (e.g. Autopilot),
        // keyboard_smoothing_hz, and full axis calibration fields, plus carries an unknown field.
        let legacy = r#"(
            version: 1,
            axes: {
                Pitch: (
                    digital_pos: [Key("S")],
                    digital_neg: [Key("W")],
                    calibration: (deadzone: 0.12),
                ),
            },
            buttons: {
                FireGun: [Key("J")],
            },
            legacy_future_flag: true,
        )"#;
        std::fs::write(&file, legacy).expect("write");

        let loaded = InputConfig::load_from_path(&file).expect("legacy config loads");
        assert_eq!(
            loaded.buttons[&ButtonAction::FireGun],
            vec![BindingSource::Key("J".to_owned())]
        );
        assert!(loaded.buttons.contains_key(&ButtonAction::Autopilot));
        assert!(loaded.axes.contains_key(&AxisAction::Roll));
        assert_eq!(loaded.axes[&AxisAction::Pitch].calibration.deadzone, 0.12);
        assert_eq!(loaded.axes[&AxisAction::Pitch].calibration.saturation, 1.0);
        assert_eq!(loaded.keyboard_smoothing_hz, 12.0);
        for a in AxisAction::ALL {
            assert!(loaded.axes.contains_key(&a), "missing axis {a:?}");
        }
        for b in ButtonAction::ALL {
            assert!(loaded.buttons.contains_key(&b), "missing button {b:?}");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
