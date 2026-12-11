//! Foundations shared by every Sortie crate: logging setup, timing
//! statistics, deterministic random numbers and data-directory lookup. This
//! crate has no dependency on SDL, GL or the simulation.

#![forbid(unsafe_code)]

pub mod frame_stats;
pub mod logging;
pub mod paths;
pub mod rng;

pub use frame_stats::FrameTimeHistory;
