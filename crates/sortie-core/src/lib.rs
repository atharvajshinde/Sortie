//! Foundations shared by every Sortie crate: logging setup, timing
//! statistics, deterministic random numbers, data-directory lookup, clouds, and
//! the day and sun position of a flight. This crate has no dependency on
//! SDL, GL or the simulation.

#![forbid(unsafe_code)]

pub mod airfield;
pub mod breakup;
pub mod clouds;
pub mod eclipse;
pub mod frame_stats;
pub mod logging;
pub mod night;
pub mod paths;
pub mod ramp;
pub mod rng;
pub mod ships;
pub mod sky_effects;
pub mod sky_state;
pub mod solids;
pub mod srinagar;
pub mod stores;
pub mod storms;
pub mod sun;

pub use frame_stats::FrameTimeHistory;
