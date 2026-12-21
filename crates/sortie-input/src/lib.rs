//! `sortie-input`: rebindable flight, camera and combat input mapping.
//!
//! Separates pure, deterministic action/axis evaluation (`actions`,
//! `calibration`, `config`, `mapper`) from SDL2 hardware polling and hot-plug
//! management (`sdl_devices`), so every curve, deadzone, binding and config
//! persistence path is unit-tested headlessly.

#![forbid(unsafe_code)]

pub mod actions;
pub mod calibration;
pub mod config;
pub mod mapper;
pub mod sdl_devices;

pub use actions::{AxisAction, ButtonAction};
pub use calibration::{AxisCalibration, apply_bipolar, apply_unipolar};
pub use config::{
    AxisBinding, BindingSource, DeviceMatch, GamepadAxisKind, GamepadButtonKind, HatDir,
    InputConfig, InputConfigError, MouseAxisKind,
};
pub use mapper::{ActionFrame, InputMapper, InputSnapshot, JoySnapshot};
pub use sdl_devices::SdlInputHub;
