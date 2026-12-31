//! Mission descriptor (`mission.ron`) definitions and directory discovery.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sortie_core::eclipse::MoonShadow;
use sortie_core::ships::ShipPlan;
use sortie_core::sky_state::Weather;
use sortie_sim::ai::Skill;
use sortie_sim::aircraft::AircraftSpec;
use sortie_sim::ground::GroundTargetKind;

use crate::runtime::ScriptError;
use crate::training::Programme;

/// Where the player aircraft spawns at mission start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PlayerStart {
    /// Parked on the theatre's primary runway (e.g. Sierra Range AFB RWY 34), gear down.
    Runway,
    /// On a stand of the airfield with everything switched off.
    Parked,
    /// Airborne at render-world `(east_x, alt_msl, south_z)` metres.
    Airborne {
        render_x_m: f64,
        altitude_m: f64,
        render_z_m: f64,
        heading_deg: f64,
        speed_mps: f64,
    },
}

/// What a mission is for; the menu lists each kind under its own heading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub enum MissionKind {
    /// Teaches one thing at a time.
    Training,
    /// A fight.
    #[default]
    Combat,
}

/// One AI aircraft spawned by a mission.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnemySpawn {
    /// Tactical callsign (e.g. `"BANDIT 1"`).
    pub callsign: String,
    /// Folder of its jet under `data/aircraft`; the player's kind if absent.
    #[serde(default)]
    pub aircraft: Option<String>,
    /// Its livery, an id in the jet's `liveries.ron`. If absent, friends wear
    /// that of the player's squadron and enemies `aggressor`.
    #[serde(default)]
    pub livery: Option<String>,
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
    /// Flares carried by this aircraft, and as many bundles of chaff.
    pub flares: u16,
    /// AIM-9 count carried by this aircraft.
    pub aim9_count: u8,
    /// AIM-120 count carried by this aircraft.
    #[serde(default)]
    pub aim120_count: u8,
    /// Group it belongs to. Group 0 is there from the start; the others come
    /// when the script returns `deploy = <group>`.
    #[serde(default)]
    pub group: u32,
    /// How good its pilot is.
    #[serde(default)]
    pub skill: Skill,
    /// A target drone: flies its circle and never fights.
    #[serde(default)]
    pub drone: bool,
    /// Covers itself with noise, so that a radar sees only its direction until
    /// close in.
    #[serde(default)]
    pub jams: bool,
    /// An aircraft to protect or, if not friendly, a raider to stop: flies
    /// straight to `patrol_m` and never fights.
    #[serde(default)]
    pub escorted: bool,
    /// Rounds in its gun; a full drum if absent.
    #[serde(default)]
    pub rounds: Option<u16>,
    /// Middle of the circle it flies while it sees nobody, render-world
    /// `(x, altitude, z)` metres. Without one a friend stays near the player,
    /// and an enemy near the place where it appeared.
    #[serde(default)]
    pub patrol_m: Option<(f64, f64, f64)>,
}

/// A target on the ground, standing at map height.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroundSpawn {
    /// What it is.
    pub kind: GroundTargetKind,
    /// Render-world east X in metres.
    pub render_x_m: f64,
    /// Render-world south Z in metres.
    pub render_z_m: f64,
    /// Heading of its length in degrees (`0` = north).
    pub heading_deg: f64,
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
    /// Place in the mission's `ships` of one that it moves with.
    #[serde(default)]
    pub ship: Option<usize>,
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
    /// What it is for.
    #[serde(default)]
    pub kind: MissionKind,
    /// Map it is flown on: a folder name in `data/terrain/`.
    pub theatre: String,
    /// Day and time: a file name in `data/sky/`, without `.ron`.
    #[serde(default = "default_sky")]
    pub sky: String,
    /// The low clouds. Those of the sky file if absent.
    #[serde(default)]
    pub weather: Option<Weather>,
    /// One-line mission briefing shown in the start menu.
    pub briefing: String,
    /// Lua script filename inside the mission folder (e.g. `"mission.lua"`).
    pub script_file: String,
    /// Deterministic RNG seed for this mission.
    pub seed: u64,
    /// Player starting configuration.
    pub player_start: PlayerStart,
    /// The jet it is flown in, a folder in `data/aircraft`, whatever the player
    /// chose. This also lets a jet for free flight only fly it.
    #[serde(default)]
    pub aircraft: Option<String>,
    /// A check flight: no lists on the screen, and no key that does a step.
    #[serde(default)]
    pub exam: bool,
    /// A total eclipse of the sun that crosses the map.
    #[serde(default)]
    pub eclipse: Option<MoonShadow>,
    /// Loadout the jet flies with: an id in `stores.ron`. The player's own
    /// choice if absent.
    #[serde(default)]
    pub loadout: Option<String>,
    /// Livery of the player's jet, an id in its `liveries.ron`. The player's
    /// own choice if absent.
    #[serde(default)]
    pub livery: Option<String>,
    /// AI aircraft, friendly ones included.
    pub enemies: Vec<EnemySpawn>,
    /// Targets on the ground.
    #[serde(default)]
    pub ground_targets: Vec<GroundSpawn>,
    /// Ships. With any here the map's own traffic stays away.
    #[serde(default)]
    pub ships: Vec<ShipPlan>,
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
    /// Whether a player may fly it in the jet with this specification, whose
    /// training is `lessons`.
    pub fn is_open_to(&self, jet: &AircraftSpec, lessons: Option<&Programme>) -> bool {
        if self.aircraft.is_some() || lessons.is_some_and(|p| p.teaches(&self.id)) {
            return true;
        }
        !jet.flies_alone()
    }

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

/// Discovers and loads all missions under `data_dir/missions/`: training
/// first, then sorted by id.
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
    entries.sort_by(|a, b| (a.desc.kind, &a.desc.id).cmp(&(b.desc.kind, &b.desc.id)));
    Ok(entries)
}
