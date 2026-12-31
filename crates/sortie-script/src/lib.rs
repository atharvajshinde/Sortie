//! `sortie-script`: sandboxed Lua 5.4 mission engine for Sortie.
//!
//! Missions live in `data/missions/<id>/` with a `mission.ron` descriptor and a
//! `mission.lua` script evaluated in a restricted Lua 5.4 VM (base, math,
//! string, table only — no filesystem or OS access).

#![forbid(unsafe_code)]

pub mod campaign;
pub mod desc;
pub mod runtime;
pub mod start;
pub mod training;

pub use campaign::{CampaignDesc, CampaignFlight};
pub use desc::{
    EnemySpawn, GroundSpawn, MissionDesc, MissionKind, PlayerStart, WaypointDef, discover_missions,
};
pub use runtime::{MissionOutcome, MissionRuntime, MissionUpdate, ScriptError};
pub use training::{Lesson, Phase, Programme, TrainingDesc};
