//! Logical flight, camera, weapons and menu input actions.

use serde::{Deserialize, Serialize};

use crate::calibration::AxisCalibration;

/// Continuous analog/digital-pair axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AxisAction {
    /// Pitch stick (`-1` nose down .. `+1` nose up).
    Pitch,
    /// Roll stick (`-1` roll left .. `+1` roll right).
    Roll,
    /// Rudder / nosewheel steering (`-1` left .. `+1` right).
    Yaw,
    /// Engine throttle (`0` idle .. `1` full afterburner).
    Throttle,
    /// Wheel brakes (`0` released .. `1` full).
    WheelBrake,
    /// Cockpit head-look horizontal (`-1` left .. `+1` right).
    LookYaw,
    /// Cockpit head-look vertical (`-1` down .. `+1` up).
    LookPitch,
    /// Camera FOV zoom (`-1` zoom out .. `+1` zoom in).
    Zoom,
}

impl AxisAction {
    /// Ordered list of every axis action for UI and serialization.
    pub const ALL: [Self; 8] = [
        Self::Pitch,
        Self::Roll,
        Self::Yaw,
        Self::Throttle,
        Self::WheelBrake,
        Self::LookYaw,
        Self::LookPitch,
        Self::Zoom,
    ];

    /// Total number of axis actions.
    pub const COUNT: usize = Self::ALL.len();

    /// Dense index in `0..Self::COUNT`.
    pub fn index(self) -> usize {
        match self {
            Self::Pitch => 0,
            Self::Roll => 1,
            Self::Yaw => 2,
            Self::Throttle => 3,
            Self::WheelBrake => 4,
            Self::LookYaw => 5,
            Self::LookPitch => 6,
            Self::Zoom => 7,
        }
    }

    /// Human-readable label for the controls screen.
    pub fn label(self) -> &'static str {
        match self {
            Self::Pitch => "PITCH",
            Self::Roll => "ROLL",
            Self::Yaw => "YAW / RUDDER",
            Self::Throttle => "THROTTLE",
            Self::WheelBrake => "WHEEL BRAKE",
            Self::LookYaw => "HEAD LOOK YAW",
            Self::LookPitch => "HEAD LOOK PITCH",
            Self::Zoom => "CAMERA ZOOM",
        }
    }

    /// True if this axis operates in `0..=1` rather than `-1..=1`.
    pub fn is_unipolar(self) -> bool {
        matches!(self, Self::Throttle | Self::WheelBrake)
    }

    /// Sensible default calibration for this axis.
    pub fn default_calibration(self) -> AxisCalibration {
        match self {
            Self::Pitch | Self::Roll => AxisCalibration {
                deadzone: 0.06,
                saturation: 1.0,
                curve: 1.4,
                invert: false,
            },
            Self::Yaw => AxisCalibration {
                deadzone: 0.08,
                saturation: 1.0,
                curve: 1.5,
                invert: false,
            },
            Self::Throttle => AxisCalibration {
                deadzone: 0.02,
                saturation: 1.0,
                curve: 1.0,
                invert: true, // Most HOTAS throttles report -1 forward / +1 aft.
            },
            Self::WheelBrake => AxisCalibration {
                deadzone: 0.05,
                saturation: 1.0,
                curve: 1.0,
                invert: false,
            },
            Self::LookYaw | Self::LookPitch | Self::Zoom => AxisCalibration {
                deadzone: 0.10,
                saturation: 1.0,
                curve: 1.2,
                invert: false,
            },
        }
    }
}

/// Discrete button/key/trigger actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ButtonAction {
    /// Hold to fire the M61A1 cannon.
    FireGun,
    /// Press to launch the selected air-to-air missile.
    FireMissile,
    /// Cycle HUD/weapon mode (NAV -> GUN -> AIM-9).
    CycleWeapon,
    /// Dispense IR flare countermeasures.
    DeployFlare,
    /// Toggle Master Arm switch.
    ToggleMasterArm,
    /// Toggle landing gear.
    ToggleGear,
    /// Toggle speedbrake.
    ToggleAirbrake,
    /// Toggle FLCS Normal Law / Direct Law.
    ToggleFbw,
    /// Cycle camera view.
    CycleCamera,
    /// Switch directly to cockpit camera.
    CameraCockpit,
    /// Switch directly to chase camera.
    CameraChase,
    /// Switch directly to flyby camera.
    CameraFlyby,
    /// Switch directly to target padlock camera.
    CameraPadlock,
    /// Hold (or toggle) cockpit mouse free-look.
    FreeLook,
    /// Center cockpit head-look and reset zoom.
    CenterView,
    /// Cycle locked radar/padlock target.
    CycleTarget,
    /// Toggle on-screen flight help box.
    ToggleHelp,
    /// Open/close the controls rebinding screen.
    OpenControls,
    /// Reset aircraft airborne.
    ResetAirborne,
    /// Reset aircraft on Runway 34.
    ResetRunway,
    /// Pause / menu / cancel.
    Pause,
}

impl ButtonAction {
    /// Ordered list of every discrete action for UI and serialization.
    pub const ALL: [Self; 21] = [
        Self::FireGun,
        Self::FireMissile,
        Self::CycleWeapon,
        Self::DeployFlare,
        Self::ToggleMasterArm,
        Self::ToggleGear,
        Self::ToggleAirbrake,
        Self::ToggleFbw,
        Self::CycleCamera,
        Self::CameraCockpit,
        Self::CameraChase,
        Self::CameraFlyby,
        Self::CameraPadlock,
        Self::FreeLook,
        Self::CenterView,
        Self::CycleTarget,
        Self::ToggleHelp,
        Self::OpenControls,
        Self::ResetAirborne,
        Self::ResetRunway,
        Self::Pause,
    ];

    /// Total number of discrete actions.
    pub const COUNT: usize = Self::ALL.len();

    /// Dense index in `0..Self::COUNT`.
    pub fn index(self) -> usize {
        match self {
            Self::FireGun => 0,
            Self::FireMissile => 1,
            Self::CycleWeapon => 2,
            Self::DeployFlare => 3,
            Self::ToggleMasterArm => 4,
            Self::ToggleGear => 5,
            Self::ToggleAirbrake => 6,
            Self::ToggleFbw => 7,
            Self::CycleCamera => 8,
            Self::CameraCockpit => 9,
            Self::CameraChase => 10,
            Self::CameraFlyby => 11,
            Self::CameraPadlock => 12,
            Self::FreeLook => 13,
            Self::CenterView => 14,
            Self::CycleTarget => 15,
            Self::ToggleHelp => 16,
            Self::OpenControls => 17,
            Self::ResetAirborne => 18,
            Self::ResetRunway => 19,
            Self::Pause => 20,
        }
    }

    /// Human-readable label for the controls screen.
    pub fn label(self) -> &'static str {
        match self {
            Self::FireGun => "FIRE CANNON",
            Self::FireMissile => "LAUNCH MISSILE",
            Self::CycleWeapon => "WEAPON / HUD MODE",
            Self::DeployFlare => "DEPLOY FLARE",
            Self::ToggleMasterArm => "MASTER ARM",
            Self::ToggleGear => "LANDING GEAR",
            Self::ToggleAirbrake => "AIRBRAKE",
            Self::ToggleFbw => "FLCS / DIRECT LAW",
            Self::CycleCamera => "CYCLE CAMERA",
            Self::CameraCockpit => "VIEW: COCKPIT",
            Self::CameraChase => "VIEW: CHASE",
            Self::CameraFlyby => "VIEW: FLYBY",
            Self::CameraPadlock => "VIEW: PADLOCK",
            Self::FreeLook => "COCKPIT FREE LOOK",
            Self::CenterView => "CENTER VIEW / ZOOM",
            Self::CycleTarget => "CYCLE TARGET",
            Self::ToggleHelp => "TOGGLE HELP",
            Self::OpenControls => "CONTROLS MENU",
            Self::ResetAirborne => "RESET AIRBORNE",
            Self::ResetRunway => "RESET RUNWAY",
            Self::Pause => "PAUSE / MENU",
        }
    }
}
