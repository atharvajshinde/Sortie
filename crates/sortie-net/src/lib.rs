//! `sortie-net`: multiplayer for Sortie over UDP.
//!
//! The server owns the world. Clients send only their controls; the server
//! flies every aircraft, decides every hit and sends back what happened. A
//! client flies its own aircraft ahead of the server with the same model, so
//! the stick answers at once, and corrects itself when the server disagrees.
//! The design is in `docs/reference-notes/network.md`.
//!
//! Nothing here reads a clock: callers pass the time, so tests run a server
//! and many clients over a simulated bad network faster than real time.

#![forbid(unsafe_code)]

pub mod airfield;
pub mod browse;
pub mod channel;
pub mod client;
pub mod cockpit;
pub mod command;
pub mod fleet;
pub mod host;
pub mod interp;
pub mod packet;
pub mod protocol;
pub mod server;
pub mod snapshot;
pub mod transport;
pub mod wire;

/// Ticks between two snapshots (30 per second).
pub const SNAPSHOT_TICKS: u32 = 4;
/// Without a valid packet for this long, a connection is over, seconds.
pub const TIMEOUT_S: f64 = 6.0;

/// A random number that others cannot guess. The standard library seeds its
/// hash keys from the operating system.
pub fn random_u64() -> u64 {
    use std::hash::{BuildHasher, RandomState};
    RandomState::new().hash_one(0x5EED_u64)
}
