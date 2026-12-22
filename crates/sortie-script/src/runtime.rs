//! Sandboxed Lua 5.4 mission runtime and [`CombatWorld`] builder.

use std::path::{Path, PathBuf};

use glam::DVec3;
use mlua::{Function, Lua, StdLib, Table};
use sortie_sim::aircraft::{AircraftSpec, AircraftState, START_FUEL_FRACTION};
use sortie_sim::combat::{CombatWorld, PLAYER_ID};
use sortie_sim::frames;
use sortie_terrain::Terrain;

use crate::desc::{MissionDesc, PlayerStart};

/// Errors returned while loading or stepping a Lua mission.
#[derive(Debug, thiserror::Error)]
pub enum ScriptError {
    /// Reading mission files failed.
    #[error("failed to read `{path}`: {source}")]
    Io {
        /// File path.
        path: PathBuf,
        /// Underlying OS error.
        source: std::io::Error,
    },
    /// Parsing `mission.ron` failed.
    #[error("failed to parse `{path}`: {message}")]
    Parse {
        /// File path.
        path: PathBuf,
        /// Parser error details.
        message: String,
    },
    /// Lua runtime or script execution error.
    #[error("Lua mission error in `{mission}`: {message}")]
    Lua {
        /// Mission id.
        mission: String,
        /// Lua error message.
        message: String,
    },
}

/// High-level mission state returned by the Lua script.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MissionOutcome {
    /// Mission is still in progress.
    #[default]
    Active,
    /// All win conditions satisfied.
    Won,
    /// Player failed (crashed, destroyed, or aborted).
    Lost,
}

/// Latest objective, message, steerpoint and outcome reported by Lua.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissionUpdate {
    /// Active / Won / Lost.
    pub outcome: MissionOutcome,
    /// Current objective shown on the top HUD banner.
    pub objective: String,
    /// Secondary status / radio callout / debrief summary line.
    pub message: String,
    /// Optional 0-based index into `MissionDesc::waypoints` for the HUD steerpoint.
    pub active_waypoint: Option<usize>,
    /// Number of completed mission stages.
    pub completed_stages: u32,
}

impl Default for MissionUpdate {
    fn default() -> Self {
        Self {
            outcome: MissionOutcome::Active,
            objective: String::new(),
            message: String::new(),
            active_waypoint: None,
            completed_stages: 0,
        }
    }
}

/// Live sandboxed Lua 5.4 runtime executing one mission script.
pub struct MissionRuntime {
    /// Mission descriptor.
    pub desc: MissionDesc,
    lua: Lua,
    /// Latest update from Lua `step(ctx)`.
    pub latest: MissionUpdate,
    runway_pos_render: DVec3,
}

impl std::fmt::Debug for MissionRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MissionRuntime")
            .field("id", &self.desc.id)
            .field("latest", &self.latest)
            .finish()
    }
}

impl MissionRuntime {
    /// Loads `mission.lua` from `mission_dir` into a sandboxed Lua 5.4 VM
    /// (allowing only `math`, `string`, `table` and core base functions).
    pub fn load(
        desc: MissionDesc,
        mission_dir: &Path,
        runway_pos_render: DVec3,
    ) -> Result<Self, ScriptError> {
        let script_path = mission_dir.join(&desc.script_file);
        let source = std::fs::read_to_string(&script_path).map_err(|source| ScriptError::Io {
            path: script_path.clone(),
            source,
        })?;

        let libs = StdLib::TABLE | StdLib::STRING | StdLib::MATH | StdLib::UTF8;
        let lua =
            Lua::new_with(libs, mlua::LuaOptions::default()).map_err(|e| ScriptError::Lua {
                mission: desc.id.clone(),
                message: e.to_string(),
            })?;

        lua.load(&source)
            .set_name(script_path.to_string_lossy())
            .exec()
            .map_err(|e| ScriptError::Lua {
                mission: desc.id.clone(),
                message: e.to_string(),
            })?;

        // Call optional `init()` hook.
        if let Ok(init_fn) = lua.globals().get::<Function>("init") {
            init_fn.call::<()>(()).map_err(|e| ScriptError::Lua {
                mission: desc.id.clone(),
                message: e.to_string(),
            })?;
        }

        let initial = MissionUpdate {
            outcome: MissionOutcome::Active,
            objective: desc.title.clone(),
            message: desc.briefing.clone(),
            active_waypoint: if desc.waypoints.is_empty() {
                None
            } else {
                Some(0)
            },
            completed_stages: 0,
        };

        Ok(Self {
            desc,
            lua,
            latest: initial,
            runway_pos_render,
        })
    }

    /// Builds a fresh [`CombatWorld`] populated from this mission's descriptor.
    pub fn build_world(&self, spec: AircraftSpec, terrain: &Terrain) -> CombatWorld {
        let runway_af = terrain.desc.airfields.first();
        let player_state = match self.desc.player_start {
            PlayerStart::Runway => {
                if let Some(af) = runway_af {
                    let hdg = af.heading_deg.to_radians();
                    let fx = hdg.sin();
                    let fz = -hdg.cos();
                    let sx = af.center_x_m - fx * (af.length_m * 0.42);
                    let sz = af.center_z_m - fz * (af.length_m * 0.42);
                    AircraftState::on_runway(
                        &spec,
                        sx,
                        sz,
                        af.elevation_m,
                        hdg,
                        START_FUEL_FRACTION,
                    )
                } else {
                    let start = terrain.desc.free_flight;
                    let pos = frames::render_to_ned_pos(DVec3::new(
                        start.x_m,
                        start.altitude_m,
                        start.z_m,
                    ));
                    AircraftState::airborne(
                        &spec,
                        pos,
                        start.heading_deg.to_radians(),
                        start.speed_mps,
                        START_FUEL_FRACTION,
                        0.78,
                    )
                }
            }
            PlayerStart::Airborne {
                render_x_m,
                altitude_m,
                render_z_m,
                heading_deg,
                speed_mps,
            } => {
                let pos = frames::render_to_ned_pos(DVec3::new(render_x_m, altitude_m, render_z_m));
                AircraftState::airborne(
                    &spec,
                    pos,
                    heading_deg.to_radians(),
                    speed_mps,
                    START_FUEL_FRACTION,
                    0.78,
                )
            }
        };

        let mut world = CombatWorld::new(spec.clone(), player_state, self.desc.seed);
        for enemy in &self.desc.enemies {
            let pos_ned = frames::render_to_ned_pos(DVec3::new(
                enemy.render_x_m,
                enemy.altitude_m,
                enemy.render_z_m,
            ));
            let st = AircraftState::airborne(
                &spec,
                pos_ned,
                enemy.heading_deg.to_radians(),
                enemy.speed_mps,
                START_FUEL_FRACTION,
                0.80,
            );
            let id = world.spawn_ai(&enemy.callsign, enemy.friendly, st, pos_ned);
            if let Some(ac) = world.aircraft.iter_mut().find(|a| a.id == id) {
                ac.flares_left = enemy.flares;
                ac.aim9_count = enemy.aim9_count;
                ac.aim9_carried = enemy.aim9_count;
            }
        }
        world
    }

    /// Evaluates the Lua `step(ctx)` function against the current [`CombatWorld`].
    pub fn evaluate(&mut self, world: &CombatWorld) -> Result<&MissionUpdate, ScriptError> {
        let step_fn: Function = self
            .lua
            .globals()
            .get("step")
            .map_err(|e| ScriptError::Lua {
                mission: self.desc.id.clone(),
                message: format!("missing global `step(ctx)` function: {e}"),
            })?;

        let ctx = self
            .build_context_table(world)
            .map_err(|e| ScriptError::Lua {
                mission: self.desc.id.clone(),
                message: e.to_string(),
            })?;

        let res: Table = step_fn.call(ctx).map_err(|e| ScriptError::Lua {
            mission: self.desc.id.clone(),
            message: e.to_string(),
        })?;

        let status_str: String = res.get("status").unwrap_or_else(|_| "active".to_owned());
        let outcome = match status_str.as_str() {
            "won" => MissionOutcome::Won,
            "lost" => MissionOutcome::Lost,
            _ => MissionOutcome::Active,
        };
        let objective: String = res.get("objective").unwrap_or_default();
        let message: String = res.get("message").unwrap_or_default();
        let waypoint_1based: Option<usize> = res.get("waypoint_idx").ok();
        let active_waypoint = waypoint_1based
            .and_then(|i| i.checked_sub(1))
            .filter(|&i| i < self.desc.waypoints.len());
        let completed_stages: u32 = res.get("completed_stages").unwrap_or(0);

        self.latest = MissionUpdate {
            outcome,
            objective,
            message,
            active_waypoint,
            completed_stages,
        };
        Ok(&self.latest)
    }

    fn build_context_table(&self, world: &CombatWorld) -> mlua::Result<Table> {
        let p = world.player();
        let p_render = p.state.render_pos_m();

        let ctx = self.lua.create_table()?;
        ctx.set("time_s", world.sim_time_s)?;

        let pt = self.lua.create_table()?;
        pt.set("x", p_render.x)?;
        pt.set("y", p_render.y)?;
        pt.set("z", p_render.z)?;
        pt.set("alt_m", p.state.altitude_m())?;
        pt.set("agl_m", p.state.agl_m)?;
        pt.set("speed_mps", p.state.tas_mps)?;
        pt.set(
            "ground_speed_mps",
            p.state.vel_ned_mps.x.hypot(p.state.vel_ned_mps.y),
        )?;
        pt.set("on_ground", p.state.gear.weight_on_wheels)?;
        pt.set("crashed", p.state.gear.crashed)?;
        pt.set("destroyed", p.damage.destroyed)?;
        pt.set("fuel_kg", p.state.fuel_kg)?;
        pt.set("gun_rounds", p.gun.rounds_left)?;
        pt.set("aim9_count", p.aim9_count)?;
        pt.set("kills", world.player_kills)?;
        pt.set("hits", world.player_hits)?;
        ctx.set("player", pt)?;

        let mut enemies_alive = 0u32;
        let mut enemies_total = 0u32;
        let mut nearest_enemy_m = -1.0_f64;
        for ac in &world.aircraft {
            if ac.id == PLAYER_ID || ac.friendly {
                continue;
            }
            enemies_total += 1;
            if ac.is_alive() {
                enemies_alive += 1;
                let d = (ac.state.pos_ned_m - p.state.pos_ned_m).length();
                if nearest_enemy_m < 0.0 || d < nearest_enemy_m {
                    nearest_enemy_m = d;
                }
            }
        }
        ctx.set("enemies_alive", enemies_alive)?;
        ctx.set("enemies_total", enemies_total)?;
        ctx.set("bandit_dist_m", nearest_enemy_m)?;

        let rwy = self.lua.create_table()?;
        let rwy_horiz = ((p_render.x - self.runway_pos_render.x).powi(2)
            + (p_render.z - self.runway_pos_render.z).powi(2))
        .sqrt();
        rwy.set("x", self.runway_pos_render.x)?;
        rwy.set("y", self.runway_pos_render.y)?;
        rwy.set("z", self.runway_pos_render.z)?;
        rwy.set("dist_m", rwy_horiz)?;
        ctx.set("runway", rwy)?;

        let wps = self.lua.create_table()?;
        for (idx, wp) in self.desc.waypoints.iter().enumerate() {
            let wt = self.lua.create_table()?;
            let d = ((p_render.x - wp.render_x_m).powi(2)
                + (p_render.y - wp.altitude_m).powi(2)
                + (p_render.z - wp.render_z_m).powi(2))
            .sqrt();
            let d_horiz = ((p_render.x - wp.render_x_m).powi(2)
                + (p_render.z - wp.render_z_m).powi(2))
            .sqrt();
            wt.set("label", wp.label.as_str())?;
            wt.set("dist_m", d)?;
            wt.set("horiz_dist_m", d_horiz)?;
            wps.set(idx + 1, wt)?;
        }
        ctx.set("waypoints", wps)?;
        Ok(ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_blocks_os_and_io_libraries() {
        let dir = std::env::temp_dir().join(format!("sortie-lua-sandbox-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let script = dir.join("sandbox.lua");
        std::fs::write(
            &script,
            r#"
function step(ctx)
    local safe = (os == nil) and (io == nil) and (package == nil)
    return {
        status = safe and "won" or "lost",
        objective = safe and "SAFE" or "UNSAFE",
        message = "",
        completed_stages = 1,
    }
end
"#,
        )
        .expect("write");
        let desc = MissionDesc {
            id: "sandbox".to_owned(),
            title: "Sandbox".to_owned(),
            theatre: "sierra".to_owned(),
            sky: "morning".to_owned(),
            briefing: String::new(),
            script_file: "sandbox.lua".to_owned(),
            seed: 1,
            player_start: PlayerStart::Runway,
            enemies: Vec::new(),
            waypoints: Vec::new(),
        };
        let mut rt = MissionRuntime::load(desc, &dir, DVec3::ZERO).expect("load");
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let spec = AircraftSpec::load(&manifest.join("../../data/aircraft/f16c/aircraft.ron"))
            .expect("spec");
        let world = CombatWorld::new(
            spec.clone(),
            AircraftState::airborne(&spec, DVec3::new(0.0, 0.0, -1000.0), 0.0, 200.0, 0.5, 0.7),
            1,
        );
        let upd = rt.evaluate(&world).expect("eval");
        assert_eq!(upd.outcome, MissionOutcome::Won);
        let _ = std::fs::remove_file(&script);
        let _ = std::fs::remove_dir(&dir);
    }
}
