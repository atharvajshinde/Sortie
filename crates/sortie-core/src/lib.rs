//! Foundations shared by every Sortie crate: logging setup and timing
//! statistics. This crate has no dependency on SDL, GL or the simulation.

#![forbid(unsafe_code)]

pub mod frame_stats;
pub mod logging;

pub use frame_stats::FrameTimeHistory;
