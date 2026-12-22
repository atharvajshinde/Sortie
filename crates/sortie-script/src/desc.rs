//! Mission descriptor (`mission.ron`) definitions and directory discovery.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::runtime::ScriptError;

/// Where the player aircraft spawns at mission start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PlayerStart {
    /// Parked on the theatre's primary runway (e.g. Sierra Range AFB RWY 34), gear down.
    Runway,
    /// Airborne at render-world `(east_x, alt_msl, south_z)` metres.
    Airborne {
        render_x_m: f64,
        altitude_m: f64,
        render_z_m: f64,
        heading_deg: f64,
        speed_mps: f64,
    },
}

/// One AI aircraft spawned by a mission.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnemySpawn {
    /// Tactical callsign (e.g. `"BANDIT 1"`).
    pub callsign: String,
    /// True if friendly.
    pub friendly: bool,
    /// Spawn render-world east X in metres.
    pub render_x_m: f64,
    /// Spawn altitude MSL in metres.
    pub altitude_m: f64,
    /// Spawn render-world south Z in metres.
    pub render_z_m: f64,
    /// Initial heading in degrees (`0` = north).
    pub heading_deg: f64,
    /// Initial airspeed in m/s.
    pub speed_mps: f64,
    /// Flare count carried by this aircraft.
    pub flares: u16,
    /// AIM-9 count carried by this aircraft.
    pub aim9_count: u8,
}

/// Navigation or objective waypoint in render-world metres.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WaypointDef {
    /// Short HUD label (e.g. `"GATE 1"`, `"CAP 1"`, `"RWY34"`).
    pub label: String,
    /// Render-world east X in metres.
    pub render_x_m: f64,
    /// Altitude MSL in metres.
    pub altitude_m: f64,
    /// Render-world south Z in metres.
    pub render_z_m: f64,
}

fn default_sky() -> String {
    sortie_core::sky_state::DEFAULT_SKY.to_owned()
}

/// Complete mission descriptor loaded from `data/missions/<id>/mission.ron`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MissionDesc {
    /// Short folder identifier (e.g. `"01_training"`).
    pub id: String,
    /// Human-readable mission title.
    pub title: String,
    /// Map it is flown on: a folder name in `data/terrain/`.
    pub theatre: String,
    /// Day and time: a file name in `data/sky/`, without `.ron`.
    #[serde(default = "default_sky")]
    pub sky: String,
    /// One-line mission briefing shown in the start menu.
    pub briefing: String,
    /// Lua script filename inside the mission folder (e.g. `"mission.lua"`).
    pub script_file: String,
    /// Deterministic RNG seed for this mission.
    pub seed: u64,
    /// Player starting configuration.
    pub player_start: PlayerStart,
    /// Initial AI aircraft spawns.
    pub enemies: Vec<EnemySpawn>,
    /// Mission waypoints accessible to Lua and the HUD steerpoint.
    pub waypoints: Vec<WaypointDef>,
}

/// Loaded mission descriptor paired with its directory path.
#[derive(Debug, Clone)]
pub struct MissionEntry {
    /// Parsed descriptor.
    pub desc: MissionDesc,
    /// Mission directory containing `mission.ron` and `mission.lua`.
    pub dir: PathBuf,
}

impl MissionDesc {
    /// Loads a `mission.ron` file from `path`.
    pub fn load(path: &Path) -> Result<Self, ScriptError> {
        let text = std::fs::read_to_string(path).map_err(|source| ScriptError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        ron::from_str(&text).map_err(|e| ScriptError::Parse {
            path: path.to_path_buf(),
            message: e.to_string(),
        })
    }
}

/// Discovers and loads all missions under `data_dir/missions/`, sorted by id.
pub fn discover_missions(data_dir: &Path) -> Result<Vec<MissionEntry>, ScriptError> {
    let missions_dir = data_dir.join("missions");
    if !missions_dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut entries = Vec::new();
    let rd = std::fs::read_dir(&missions_dir).map_err(|source| ScriptError::Io {
        path: missions_dir.clone(),
        source,
    })?;
    for entry in rd {
        let entry = entry.map_err(|source| ScriptError::Io {
            path: missions_dir.clone(),
            source,
        })?;
        let dir = entry.path();
        let ron_path = dir.join("mission.ron");
        if dir.is_dir() && ron_path.is_file() {
            let desc = MissionDesc::load(&ron_path)?;
            entries.push(MissionEntry { desc, dir });
        }
    }
    entries.sort_by(|a, b| a.desc.id.cmp(&b.desc.id));
    Ok(entries)
}
