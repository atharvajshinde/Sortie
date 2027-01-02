//! `sortie-sim`: deterministic, headless 6-DOF modern jet flight simulation.
//!
//! No dependency on OpenGL, SDL or audio — runs identically in the game
//! client, the automated flight-test runner and the dedicated server.
//!
//! Conventions:
//! * SI units everywhere internally (m, kg, s, rad, N).
//! * World frame: local tangent-plane North-East-Down (NED), f64 positions.
//! * Body frame: Forward-Right-Down (FRD) about aircraft CG.
//! * All conversions to Sortie's Y-up render frame and glTF `+Z`-forward model
//!   axes live in [`frames`].
//! * Fixed simulation tick rate: [`SIM_HZ`] (120 Hz), semi-implicit Euler with
//!   exponential-map quaternion integration.

#![forbid(unsafe_code)]

pub mod aero;
pub mod ai;
#[cfg(any(test, feature = "test-pilot"))]
pub mod aim;
pub mod aircraft;
pub mod airfield;
pub mod airframe;
#[cfg(test)]
mod altair_test;
pub mod animation;
pub mod atmosphere;
pub mod bays;
pub mod bombs;
pub mod breakup;
pub mod canard;
pub mod circuit;
pub mod clouds;
pub mod combat;
pub mod contrail;
pub mod damage;
pub mod echo;
pub mod ejection;
pub mod escape;
pub mod fbw;
pub mod flight_test;
pub mod frames;
pub mod gear;
pub mod ground;
pub mod ground_crew;
pub mod gun;
pub mod last_seconds;
pub mod loose;
pub mod missile;
pub mod moisture;
pub mod propulsion;
pub mod radar_missile;
pub mod remote;
mod sea_targets;
pub mod sensors;
pub mod ship_defence;
pub mod solids;
pub mod stores;
pub mod systems;
pub mod table;
pub mod taxi_driver;
#[cfg(test)]
mod taxi_test;
pub mod turn;
pub mod twin;
#[cfg(test)]
mod unchanged_test;
pub mod wind;

use std::path::PathBuf;

/// Fixed simulation step frequency in hertz.
pub const SIM_HZ: u32 = 120;
/// Fixed simulation time step in seconds (`1 / 120`).
pub const SIM_DT_S: f64 = 1.0 / 120.0;
/// Standard gravitational acceleration in m/s^2 (ISO 80000-3).
pub const GRAVITY_MPS2: f64 = 9.806_65;

/// Errors returned while loading or validating simulation data.
#[derive(Debug, thiserror::Error)]
pub enum SimError {
    /// Reading a data file failed.
    #[error("failed to read `{path}`: {source}")]
    Io {
        /// File path.
        path: PathBuf,
        /// Underlying OS error.
        source: std::io::Error,
    },
    /// Parsing a RON specification failed.
    #[error("failed to parse `{path}`: {message}")]
    Parse {
        /// File path.
        path: PathBuf,
        /// Parser error details.
        message: String,
    },
    /// Specification violated a physical or numerical invariant.
    #[error("invalid aircraft specification: {0}")]
    Invalid(String),
}
