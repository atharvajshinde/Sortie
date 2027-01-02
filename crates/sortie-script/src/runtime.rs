//! Sandboxed Lua 5.4 mission runtime and [`CombatWorld`] builder.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::DVec3;
use mlua::{Function, Lua, StdLib, Table};
use sortie_core::eclipse::{MoonShadow, ShadowPlace};
use sortie_core::ships::Ship;
use sortie_sim::SimError;
use sortie_sim::aircraft::{AircraftState, START_FUEL_FRACTION};
use sortie_sim::airframe::Airframe;
use sortie_sim::combat::{CombatAircraft, CombatWorld, PLAYER_ID};
use sortie_sim::damage::break_part;
use sortie_sim::frames;
use sortie_sim::ground::GroundTarget;
use sortie_sim::missile::MissileTrack;
use sortie_sim::stores::StoreKind;
use sortie_sim::systems::spec::PowerSource;
use sortie_sim::systems::{
    DispenserMode, Failures, JammerState, Part, Power, RadarMode, Source, Switch,
};
use sortie_terrain::Terrain;

use crate::desc::{MissionDesc, PlayerStart};
use crate::start;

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
    /// The mission names a jet that cannot be loaded.
    #[error(transparent)]
    Aircraft(#[from] SimError),
    /// The mission gives AI pilots a jet that is for free flight only.
    #[error("mission `{mission}` uses `{jet}`, which is for free flight only")]
    FreeFlightOnly {
        /// Mission id.
        mission: String,
        /// Folder of the jet.
        jet: String,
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

/// How fast the moon's shadow gathers speed once a script sends it away, so
/// that the sun comes back after some ten seconds and full daylight after 20.
const SHADOW_LEAVES_MPS2: f64 = 120.0;

/// Live sandboxed Lua 5.4 runtime executing one mission script.
pub struct MissionRuntime {
    /// Mission descriptor.
    pub desc: MissionDesc,
    lua: Lua,
    /// Jets of other kinds than the player\'s, by folder.
    airframes: BTreeMap<String, Arc<Airframe>>,
    /// Enemies of the groups that have appeared.
    members: BTreeMap<u32, Vec<u32>>,
    /// Friends that stay near the player.
    wingmen: Vec<u32>,
    /// Liveries that the mission names, by aircraft.
    liveries: BTreeMap<u32, String>,
    /// Aircraft to protect and enemy raiders, and where each is going.
    escorted: Vec<(u32, DVec3)>,
    /// Latest update from Lua `step(ctx)`.
    pub latest: MissionUpdate,
    /// Switches that the script has moved, for the session to put.
    orders: Vec<(Switch, u8)>,
    /// How often parts break by themselves, if the mission says so.
    pub failures: Option<Failures>,
    /// When the script sent the moon's shadow away, mission time.
    eclipse_left_s: Option<f64>,
    runway_pos_render: Option<DVec3>,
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
        runway_pos_render: Option<DVec3>,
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

        let hangar = mission_dir.join("../../aircraft");
        let mut airframes = BTreeMap::new();
        for id in desc.enemies.iter().filter_map(|e| e.aircraft.as_ref()) {
            if !airframes.contains_key(id) {
                let airframe = Airframe::load(&hangar.join(id))?;
                if airframe.spec.free_flight_only {
                    return Err(ScriptError::FreeFlightOnly {
                        mission: desc.id.clone(),
                        jet: id.clone(),
                    });
                }
                airframes.insert(id.clone(), Arc::new(airframe));
            }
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
            airframes,
            members: BTreeMap::new(),
            wingmen: Vec::new(),
            liveries: BTreeMap::new(),
            escorted: Vec::new(),
            latest: initial,
            orders: Vec::new(),
            failures: None,
            eclipse_left_s: None,
            runway_pos_render,
        })
    }

    /// Builds a fresh [`CombatWorld`] populated from this mission's descriptor.
    pub fn build_world(
        &mut self,
        airframe: impl Into<Arc<Airframe>>,
        terrain: &Terrain,
    ) -> CombatWorld {
        let airframe = airframe.into();
        let spec = &airframe.spec;
        let player_state = match self.desc.player_start {
            PlayerStart::Runway => {
                start::on_runway(spec, terrain).unwrap_or_else(|| start::in_the_air(spec, terrain))
            }
            PlayerStart::Parked => {
                start::parked(spec, terrain).unwrap_or_else(|| start::in_the_air(spec, terrain))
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
                    spec,
                    pos,
                    heading_deg.to_radians(),
                    speed_mps,
                    START_FUEL_FRACTION,
                    0.78,
                )
            }
        };

        let mut world = CombatWorld::new(airframe, player_state, self.desc.seed);
        world.ground_targets = self
            .desc
            .ground_targets
            .iter()
            .map(|t| {
                let y = terrain.height_at(t.render_x_m, t.render_z_m);
                let at = frames::render_to_ned_pos(DVec3::new(t.render_x_m, y, t.render_z_m));
                GroundTarget::new(t.kind, at, t.heading_deg.to_radians())
            })
            .collect();
        world.ships = Ship::fleet(&self.desc.ships);
        self.follow_ships(&world);
        self.members.clear();
        self.wingmen.clear();
        self.liveries.clear();
        self.escorted.clear();
        self.deploy(&mut world, 0);
        world
    }

    /// Moves the waypoints that belong to a ship.
    fn follow_ships(&mut self, world: &CombatWorld) {
        let time_s = world.sim_time_s + world.wind_ahead_s;
        for w in &mut self.desc.waypoints {
            if let Some(ship) = w.ship.and_then(|i| world.ships.get(i)) {
                let at = ship.pose(time_s).pos_m;
                (w.render_x_m, w.render_z_m) = (at.x, at.z);
            }
        }
    }

    /// What the script learns about the mission's ships.
    fn ships_table(&self, world: &CombatWorld, player: DVec3) -> mlua::Result<Table> {
        let time_s = world.sim_time_s + world.wind_ahead_s;
        let list = self.lua.create_table()?;
        let mine = self.desc.ships.len();
        for (i, ship) in (1..).zip(world.ships.iter().take(mine)) {
            let at = ship.pose(time_s).pos_m;
            let st = self.lua.create_table()?;
            st.set("name", ship.kind.name())?;
            st.set("sunk", ship.is_sinking())?;
            st.set("health", ship.harm.health)?;
            st.set("dist_m", (player.x - at.x).hypot(player.z - at.z))?;
            // Absent for a ship that sails round and round.
            st.set("to_go_m", ship.to_go_m(time_s))?;
            list.set(i, st)?;
        }
        Ok(list)
    }

    /// The moon's shadow, and where `render_pos_m` stands in it now.
    pub fn eclipse_at(
        &self,
        time_s: f64,
        render_pos_m: DVec3,
    ) -> Option<(MoonShadow, ShadowPlace)> {
        let mut shadow = self.desc.eclipse?;
        if let Some(from_s) = self.eclipse_left_s {
            let gone_m = 0.5 * SHADOW_LEAVES_MPS2 * (time_s - from_s).max(0.0).powi(2);
            let [x, z] = shadow.direction();
            shadow.start_x_m += x * gone_m;
            shadow.start_z_m += z * gone_m;
        }
        Some((shadow, shadow.at(time_s, render_pos_m.x, render_pos_m.z)))
    }

    /// The livery that the mission names for this aircraft.
    pub fn livery_of(&self, id: u32) -> Option<&str> {
        self.liveries.get(&id).map(String::as_str)
    }

    /// Lets the aircraft of a group appear, once.
    fn deploy(&mut self, world: &mut CombatWorld, group: u32) {
        if self.members.contains_key(&group) {
            return;
        }
        let mut ids = Vec::new();
        for e in self.desc.enemies.iter().filter(|e| e.group == group) {
            let pos_ned =
                frames::render_to_ned_pos(DVec3::new(e.render_x_m, e.altitude_m, e.render_z_m));
            let own = e.aircraft.as_ref().and_then(|id| self.airframes.get(id));
            let airframe = Arc::clone(own.unwrap_or(&world.airframe));
            let st = AircraftState::airborne(
                &airframe.spec,
                pos_ned,
                e.heading_deg.to_radians(),
                e.speed_mps,
                START_FUEL_FRACTION,
                0.80,
            );
            let anchor = e.patrol_m.map_or(pos_ned, |(x, y, z)| {
                frames::render_to_ned_pos(DVec3::new(x, y, z))
            });
            let id = world.spawn_ai_in(airframe, &e.callsign, e.friendly, st, anchor);
            if let Some(ac) = world.aircraft.iter_mut().find(|a| a.id == id) {
                ac.flares_left = e.flares;
                ac.aim9_count = e.aim9_count;
                ac.aim9_carried = e.aim9_count;
                ac.aim120_count = e.aim120_count;
                ac.aim120_carried = e.aim120_count;
                if let Some(n) = e.rounds {
                    ac.gun.rounds_left = n;
                }
                ac.jams = e.jams;
                if let Some(ai) = &mut ac.ai {
                    ai.skill = e.skill;
                    ai.drone = e.drone || e.escorted;
                    ai.bound_for_ned = e.escorted.then_some(anchor);
                }
            }
            if let Some(livery) = &e.livery {
                self.liveries.insert(id, livery.clone());
            }
            if e.escorted {
                self.escorted.push((id, anchor));
            } else if !e.friendly {
                ids.push(id);
            } else if e.patrol_m.is_none() {
                self.wingmen.push(id);
            }
        }
        self.members.insert(group, ids);
    }

    /// Evaluates the Lua `step(ctx)` function against the current
    /// [`CombatWorld`], and lets the groups it asks for appear in it.
    pub fn evaluate(&mut self, world: &mut CombatWorld) -> Result<&MissionUpdate, ScriptError> {
        let step_fn: Function = self
            .lua
            .globals()
            .get("step")
            .map_err(|e| ScriptError::Lua {
                mission: self.desc.id.clone(),
                message: format!("missing global `step(ctx)` function: {e}"),
            })?;

        self.follow_ships(world);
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

        let near = world.player().state.pos_ned_m;
        for ac in &mut world.aircraft {
            if let Some(ai) = &mut ac.ai
                && self.wingmen.contains(&ac.id)
            {
                ai.patrol_anchor_ned = near;
            }
        }
        if res.get::<bool>("eclipse_leaves").unwrap_or(false) {
            self.eclipse_left_s.get_or_insert(world.sim_time_s);
        }
        if let Ok(group) = res.get::<u32>("deploy") {
            self.deploy(world, group);
        }
        self.work_systems(&res, world)
            .map_err(|message| ScriptError::Lua {
                mission: self.desc.id.clone(),
                message,
            })?;

        self.latest = MissionUpdate {
            outcome,
            objective,
            message,
            active_waypoint,
            completed_stages,
        };
        Ok(&self.latest)
    }

    /// The switches that the script has moved since this was asked last.
    pub fn take_orders(&mut self) -> Vec<(Switch, u8)> {
        std::mem::take(&mut self.orders)
    }

    /// Breaks and mends parts of the player's jet and moves its switches, as
    /// the table that `step` returns says:
    ///
    /// - `breaks = { "Oil(0)", "Device(Radar)" }`: names of [`Part`]s; what
    ///   this jet does not have is passed over
    /// - `repairs = true`: everything is whole again
    /// - `failures = "Off" | "Rare" | "Often"`: from now on
    /// - `controls = { anti_ice = 1 }`: switches by their id
    fn work_systems(&mut self, res: &Table, world: &mut CombatWorld) -> Result<(), String> {
        let me = world.aircraft.iter_mut().find(|a| a.id == PLAYER_ID);
        let Some(me) = me else { return Ok(()) };
        if res.get::<bool>("repairs").unwrap_or(false) {
            me.state.systems.faults.repair();
        }
        let has = Part::all(&me.airframe.spec.systems);
        for name in res.get::<Vec<String>>("breaks").unwrap_or_default() {
            let part = Part::by_name(&name).ok_or_else(|| format!("no part `{name}`"))?;
            if has.contains(&part) && !me.state.systems.faults.has(part) {
                break_part(part, &mut me.state, &mut me.damage);
            }
        }
        if let Ok(often) = res.get::<String>("failures") {
            self.failures = Some(match often.as_str() {
                "Off" => Failures::Off,
                "Rare" => Failures::Rare,
                "Often" => Failures::Often,
                _ => return Err(format!("failures cannot be `{often}`")),
            });
        }
        if let Ok(controls) = res.get::<Table>("controls") {
            for pair in controls.pairs::<String, u8>() {
                let (id, to) = pair.map_err(|e| e.to_string())?;
                let switch = Switch::by_id(&id).ok_or_else(|| format!("no switch `{id}`"))?;
                self.orders.push((switch, to));
            }
            self.orders.sort_unstable_by_key(|o| o.0 as usize);
        }
        Ok(())
    }

    /// How the systems of the player's jet do.
    fn systems_into(
        &self,
        pt: &Table,
        me: &CombatAircraft,
        world: &CombatWorld,
    ) -> mlua::Result<()> {
        let s = &me.state.systems;
        let flow: f64 = me.state.engines().iter().map(|e| e.fuel_flow_kg_s).sum();
        pt.set("fuel_flow_kg_s", flow)?;
        let lit = me.state.engines().iter().map(|e| e.afterburner);
        pt.set("burner", lit.fold(0.0, f64::max))?;
        let on = me.state.engines().iter().filter(|e| e.running).count();
        pt.set("engines_on", on)?;
        pt.set("refuel_door", s.fuel.door)?;
        pt.set("aoa_deg", me.state.alpha_rad.to_degrees())?;
        pt.set("fuel_leak_kg_s", me.damage.fuel_leak_kg_s)?;
        pt.set("hydraulics", s.pressure)?;
        pt.set("cabin_alt_m", s.air.cabin_altitude_m())?;
        pt.set("hypoxia", s.air.hypoxia)?;
        pt.set("autopilot", s.flight.holds.is_some())?;
        let source = match s.electrics.source {
            Some(PowerSource::Main(_)) => "main",
            Some(PowerSource::Standby) => "standby",
            Some(PowerSource::Emergency) => "emergency",
            Some(PowerSource::Battery) => "battery",
            Some(PowerSource::External) => "external",
            None => "none",
        };
        pt.set("power_source", source)?;
        let jammer = match me.defence.jammer {
            _ if me.airframe.spec.systems.defence.jammer_warm_s.is_none() => "none",
            JammerState::Off => "off",
            JammerState::Warming => "warming",
            JammerState::Standby => "standby",
            JammerState::Listening | JammerState::Sending => "ready",
        };
        pt.set("jammer", jammer)?;
        pt.set(
            "dispenser_automatic",
            me.defence.dispenser == DispenserMode::Auto,
        )?;
        // Any wide search, one target alone, or a mode that locks by itself.
        let radar = match me.radar.mode {
            RadarMode::Search => "search",
            RadarMode::Single => "single",
            m if m.grabs() => "combat",
            _ => "ground",
        };
        pt.set("radar_mode", radar)?;
        pt.set("radar_locked", me.radar.follows.is_some())?;
        // The landing system while the pilot looks at it, and TACAN.
        let nav = &world.nav;
        if let Some(l) = nav.heard_landing.filter(|_| nav.source == Source::Landing) {
            let lt = self.lua.create_table()?;
            lt.set("localizer", l.localizer)?;
            lt.set("glide", l.glide)?;
            lt.set("dist_m", l.distance_m)?;
            pt.set("landing", lt)?;
        }
        pt.set("tacan_m", nav.heard_tacan.map(|t| t.distance_m))
    }

    /// Where the switches stand, by id, and which parts are broken, by name.
    fn cockpit_tables(&self, me: &CombatAircraft) -> mlua::Result<(Table, Table)> {
        let controls = self.lua.create_table()?;
        for s in Switch::ALL {
            controls.set(s.id(), me.last_inputs.panel.at(*s))?;
        }
        let broken = self.lua.create_table()?;
        for part in me.state.systems.faults.broken(&me.airframe.spec.systems) {
            broken.set(format!("{part:?}"), true)?;
        }
        Ok((controls, broken))
    }

    fn build_context_table(&self, world: &CombatWorld) -> mlua::Result<Table> {
        let p = world.player();
        let p_render = p.state.render_pos_m();

        let ctx = self.lua.create_table()?;
        ctx.set("time_s", world.sim_time_s)?;
        if let Some((shadow, at)) = self.eclipse_at(world.sim_time_s, p_render) {
            let et = self.lua.create_table()?;
            et.set("ahead_m", at.ahead_m)?;
            et.set("right_m", at.right_m)?;
            et.set("covered", at.eclipse.covered)?;
            et.set("total", at.eclipse.is_total())?;
            et.set("speed_mps", shadow.speed_mps)?;
            et.set("heading_deg", shadow.heading_deg)?;
            et.set("radius_m", shadow.umbra_radius_m)?;
            let [x, z] = shadow.centre(world.sim_time_s);
            et.set("x", x)?;
            et.set("z", z)?;
            ctx.set("eclipse", et)?;
        }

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
        pt.set("destroyed", !p.is_manned())?;
        let (heading, pitch, roll) = p.state.euler_rad();
        pt.set("heading_deg", heading.to_degrees().rem_euclid(360.0))?;
        pt.set("pitch_deg", pitch.to_degrees())?;
        pt.set("bank_deg", roll.to_degrees())?;
        pt.set("climb_mps", p.state.climb_rate_mps())?;
        pt.set("g", p.state.nz_g)?;
        pt.set("mach", p.state.mach)?;
        pt.set("gear_down", p.state.gear.deploy > 0.5)?;
        let systems = &p.state.systems;
        pt.set("powered", systems.power() != Power::None)?;
        pt.set("starter_turning", systems.cranking())?;
        pt.set("start_hung", p.state.engine.hung)?;
        // A twin is ready once both of them run.
        pt.set("engine_running", p.state.all_engines_run())?;
        pt.set("engine_rpm_percent", p.state.engine.n2 * 100.0)?;
        pt.set("generator_power", systems.power() == Power::Full)?;
        pt.set("canopy_open", p.state.canopy_open > 0.01)?;
        pt.set("wheels_held", systems.wheels_held)?;
        pt.set("flares", p.flares_left)?;
        pt.set("bombs", p.stores.count(StoreKind::Mk82))?;
        pt.set("bombs_falling", world.bombs.len())?;
        // Missiles in the air that follow this jet, not a flare.
        let inbound = world
            .missiles
            .iter()
            .filter(|m| m.track == MissileTrack::Aircraft(PLAYER_ID));
        pt.set("missiles_inbound", inbound.count())?;
        let heard = world.missiles.iter().filter(|m| m.is_heard_by(PLAYER_ID));
        pt.set("radar_missiles_inbound", heard.count())?;
        pt.set("fuel_kg", p.state.fuel_kg)?;
        pt.set("gun_rounds", p.gun.rounds_left)?;
        pt.set("aim9_count", p.aim9_count)?;
        pt.set("aim120_count", p.aim120_count)?;
        pt.set("kills", world.player_kills)?;
        pt.set("hits", world.player_hits)?;
        let mine = (world.missiles.iter())
            .filter(|m| m.shooter_id == PLAYER_ID && m.track != MissileTrack::Lost);
        ctx.set("missiles_flying", mine.count())?;
        let (controls, broken) = self.cockpit_tables(p)?;
        pt.set("controls", controls)?;
        pt.set("broken", broken)?;
        self.systems_into(&pt, p, world)?;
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
        // What the enemies can still hurt with: on their rails and in the air.
        let foes = || world.aircraft.iter().filter(|a| !a.friendly);
        let carried: u32 = foes()
            .filter(|a| a.is_alive())
            .map(|a| u32::from(a.aim9_count) + u32::from(a.aim120_count))
            .sum();
        let flying = (world.missiles.iter())
            .filter(|m| m.track != MissileTrack::Lost && foes().any(|a| a.id == m.shooter_id));
        ctx.set("enemy_missiles", carried as usize + flying.count())?;
        ctx.set("enemies_alive", enemies_alive)?;
        ctx.set("enemies_total", enemies_total)?;
        ctx.set("bandit_dist_m", nearest_enemy_m)?;

        let groups = self.lua.create_table()?;
        for (group, ids) in &self.members {
            let gt = self.lua.create_table()?;
            let alive = |id: &&u32| world.aircraft.iter().any(|a| a.id == **id && a.is_alive());
            gt.set("total", ids.len())?;
            gt.set("alive", ids.iter().filter(alive).count())?;
            groups.set(*group, gt)?;
        }
        ctx.set("groups", groups)?;

        // Aircraft to protect, or raiders to stop: how many are left, and how
        // far the last and the first of them have to go over the ground.
        let left: Vec<f64> = self
            .escorted
            .iter()
            .filter_map(|(id, goal)| {
                let ac = world.aircraft.iter().find(|a| a.id == *id)?;
                let to = *goal - ac.state.pos_ned_m;
                ac.is_alive().then_some(to.x.hypot(to.y))
            })
            .collect();
        let escorted = self.lua.create_table()?;
        escorted.set("total", self.escorted.len())?;
        escorted.set("alive", left.len())?;
        escorted.set("dist_m", left.iter().copied().fold(0.0, f64::max))?;
        // Absent when none is left.
        escorted.set("first_m", left.iter().copied().min_by(f64::total_cmp))?;
        // How near a fighter of the other side is to one of them; absent when
        // there is none.
        let guarded = |id: u32| self.escorted.iter().any(|(e, _)| *e == id);
        let alive = || world.aircraft.iter().filter(|a| a.is_alive());
        let threat_m = alive().filter(|a| guarded(a.id)).flat_map(|a| {
            (alive().filter(move |b| b.friendly != a.friendly && !guarded(b.id)))
                .map(move |b| a.state.pos_ned_m.distance(b.state.pos_ned_m))
        });
        escorted.set("threat_m", threat_m.min_by(f64::total_cmp))?;
        let bombing = alive().any(|a| {
            guarded(a.id) && a.state.bays.open[sortie_sim::bays::Bay::Main as usize] > 0.0
        });
        escorted.set("bay_open", bombing)?;
        ctx.set("escorted", escorted)?;

        // The mission's own targets come first in the world's list.
        let mine = &world.ground_targets[..self
            .desc
            .ground_targets
            .len()
            .min(world.ground_targets.len())];
        let ground = self.lua.create_table()?;
        ground.set("total", mine.len())?;
        ground.set("alive", mine.iter().filter(|t| !t.destroyed()).count())?;
        ctx.set("ground", ground)?;
        ctx.set("ships", self.ships_table(world, p_render)?)?;

        if let Some(at) = self.runway_pos_render {
            ctx.set("runway", self.runway_table(p_render, at)?)?;
        }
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
            // How near an enemy has come to it, over the ground; absent
            // when none is left.
            let enemy_m = world
                .aircraft
                .iter()
                .filter(|a| a.id != PLAYER_ID && !a.friendly && a.is_alive())
                .map(|a| {
                    let e = a.state.render_pos_m();
                    (e.x - wp.render_x_m).hypot(e.z - wp.render_z_m)
                })
                .min_by(f64::total_cmp);
            wt.set("enemy_dist_m", enemy_m)?;
            wps.set(idx + 1, wt)?;
        }
        ctx.set("waypoints", wps)?;
        Ok(ctx)
    }

    fn runway_table(&self, player: DVec3, at: DVec3) -> mlua::Result<Table> {
        let rwy = self.lua.create_table()?;
        rwy.set("x", at.x)?;
        rwy.set("y", at.y)?;
        rwy.set("z", at.z)?;
        rwy.set("dist_m", (player.x - at.x).hypot(player.z - at.z))?;
        Ok(rwy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desc::MissionKind;
    use sortie_sim::aircraft::AircraftSpec;

    /// A world with an F-16C in the air and a mission with this script.
    fn mission(name: &str, script: &str) -> (MissionRuntime, CombatWorld) {
        let dir = std::env::temp_dir().join(format!("sortie-lua-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("folder");
        std::fs::write(dir.join("m.lua"), script).expect("write");
        let desc = MissionDesc {
            id: name.to_owned(),
            title: name.to_owned(),
            theatre: "sierra".to_owned(),
            sky: "morning".to_owned(),
            weather: None,
            briefing: String::new(),
            script_file: "m.lua".to_owned(),
            seed: 1,
            player_start: PlayerStart::Runway,
            kind: MissionKind::Training,
            aircraft: None,
            exam: false,
            eclipse: None,
            loadout: None,
            livery: None,
            enemies: Vec::new(),
            ground_targets: Vec::new(),
            ships: Vec::new(),
            waypoints: Vec::new(),
        };
        let rt = MissionRuntime::load(desc, &dir, None).expect("load");
        let _ = std::fs::remove_dir_all(&dir);
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let spec = AircraftSpec::load(&manifest.join("../../data/aircraft/f16c/aircraft.ron"))
            .expect("spec");
        let state =
            AircraftState::airborne(&spec, DVec3::new(0.0, 0.0, -1000.0), 0.0, 200.0, 0.5, 0.7);
        (rt, CombatWorld::new(spec, state, 1))
    }

    #[test]
    fn sandbox_blocks_os_and_io_libraries() {
        let (mut rt, mut world) = mission(
            "sandbox",
            r#"
function step(ctx)
    local safe = (os == nil) and (io == nil) and (package == nil)
    return { status = safe and "won" or "lost" }
end
"#,
        );
        let upd = rt.evaluate(&mut world).expect("eval");
        assert_eq!(upd.outcome, MissionOutcome::Won);
    }

    #[test]
    fn a_script_breaks_waits_moves_switches_and_mends() {
        let (mut rt, mut world) = mission(
            "faults",
            r#"
local stage = 0
function step(ctx)
    local p = ctx.player
    if stage == 0 then
        stage = 1
        return { breaks = { "Oil(0)", "Pump(9)" }, failures = "Rare",
                 controls = { anti_ice_engine = 2, probe_heat = 1 } }
    end
    if p.broken["Oil(0)"] and p.controls.probe_heat == 0 then
        return { repairs = true, status = "won" }
    end
    return {}
end
"#,
        );
        rt.evaluate(&mut world).expect("eval");
        assert!(world.player().state.systems.faults.has(Part::Oil(0)));
        assert_eq!(rt.failures, Some(Failures::Rare));
        let orders = rt.take_orders();
        assert_eq!(orders.len(), 2);
        assert!(orders.contains(&(Switch::AntiIce, 2)));
        assert!(rt.take_orders().is_empty());
        let upd = rt.evaluate(&mut world).expect("eval");
        assert_eq!(upd.outcome, MissionOutcome::Won);
        assert!(!world.player().state.systems.faults.any());

        for wrong in [
            "breaks = { 'Oil' }",
            "failures = 'Always'",
            "controls = { nothing = 1 }",
        ] {
            let script = format!("function step(ctx) return {{ {wrong} }} end");
            let (mut rt, mut world) = mission("wrong", &script);
            assert!(rt.evaluate(&mut world).is_err(), "{wrong}");
        }
    }
}
