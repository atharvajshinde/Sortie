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
            Self::Pitch => "Pitch",
            Self::Roll => "Roll",
            Self::Yaw => "Yaw / rudder",
            Self::Throttle => "Throttle",
            Self::WheelBrake => "Wheel brake",
            Self::LookYaw => "Head look yaw",
            Self::LookPitch => "Head look pitch",
            Self::Zoom => "Camera zoom",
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
    /// Play or pause the user's music.
    MusicPlayPause,
    /// Skip to the next music track.
    MusicNext,
    /// Restart the music track or go to the previous one.
    MusicPrevious,
    /// Open the music player screen.
    OpenMusic,
    /// Open or close the canopy (parked or taxiing slowly).
    ToggleCanopy,
    /// Lower or raise the tailhook.
    ToggleHook,
    /// Turn the pilot's own looking round on or off.
    ToggleAutoLook,
    /// Hold to see the score board of an online game.
    ShowScores,
    /// Write to the other players of an online game.
    Chat,
    /// Hold (or tap) to free the pointer for the switches of the cockpit.
    Pointer,
    /// Let the game start a cold jet.
    AutoStart,
    /// Set or release the parking brake.
    ParkingBrake,
    /// Lamp on the nose gear: off, taxi, landing.
    LandingLight,
    /// Autopilot on and off: holds height and heading.
    Autopilot,
    /// Leave the jet with the ejection seat, while held.
    Eject,
    /// Next place of the lever that sweeps the wings.
    WingSweep,
}

impl ButtonAction {
    /// Ordered list of every discrete action for UI and serialization.
    pub const ALL: [Self; 37] = [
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
        Self::MusicPlayPause,
        Self::MusicNext,
        Self::MusicPrevious,
        Self::OpenMusic,
        Self::ToggleCanopy,
        Self::ToggleHook,
        Self::ToggleAutoLook,
        Self::ShowScores,
        Self::Chat,
        Self::Pointer,
        Self::AutoStart,
        Self::ParkingBrake,
        Self::LandingLight,
        Self::Autopilot,
        Self::Eject,
        Self::WingSweep,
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
            Self::MusicPlayPause => 21,
            Self::MusicNext => 22,
            Self::MusicPrevious => 23,
            Self::OpenMusic => 24,
            Self::ToggleCanopy => 25,
            Self::ToggleHook => 26,
            Self::ToggleAutoLook => 27,
            Self::ShowScores => 28,
            Self::Chat => 29,
            Self::Pointer => 30,
            Self::AutoStart => 31,
            Self::ParkingBrake => 32,
            Self::Autopilot => 35,
            Self::LandingLight => 33,
            Self::Eject => 34,
            Self::WingSweep => 36,
        }
    }

    /// Human-readable label for the controls screen.
    pub fn label(self) -> &'static str {
        match self {
            Self::FireGun => "Fire cannon",
            Self::FireMissile => "Launch missile / drop bomb",
            Self::CycleWeapon => "Weapon / HUD mode",
            Self::DeployFlare => "Flare and chaff",
            Self::ToggleMasterArm => "Master arm",
            Self::ToggleGear => "Landing gear",
            Self::ToggleAirbrake => "Airbrake",
            Self::ToggleFbw => "FLCS / direct law",
            Self::CycleCamera => "Cycle camera",
            Self::CameraCockpit => "View: cockpit",
            Self::CameraChase => "View: chase",
            Self::CameraFlyby => "View: flyby",
            Self::CameraPadlock => "View: padlock",
            Self::FreeLook => "Cockpit free look",
            Self::CenterView => "Centre view / zoom",
            Self::CycleTarget => "Cycle target",
            Self::ToggleHelp => "Toggle help",
            Self::OpenControls => "Controls menu",
            Self::ResetAirborne => "Reset airborne",
            Self::ResetRunway => "Reset runway",
            Self::Pause => "Pause / menu",
            Self::MusicPlayPause => "Music: play / pause",
            Self::MusicNext => "Music: next track",
            Self::MusicPrevious => "Music: previous track",
            Self::OpenMusic => "Music player",
            Self::ToggleCanopy => "Canopy",
            Self::ToggleHook => "Tailhook",
            Self::ToggleAutoLook => "Auto look",
            Self::ShowScores => "Scores (hold)",
            Self::Chat => "Chat",
            Self::Pointer => "Cockpit pointer",
            Self::AutoStart => "Automatic start",
            Self::ParkingBrake => "Parking brake",
            Self::Autopilot => "Autopilot",
            Self::LandingLight => "Taxi / landing light",
            Self::Eject => "Eject (hold)",
            Self::WingSweep => "Wing sweep",
        }
    }
}
