//! Deterministic multi-aircraft combat world tying flight dynamics, AI,
//! M61A1 cannon, AIM-9 missiles, flares, sensors and damage together.
//!
//! Zero rendering, SDL or audio dependencies: runs identically in the live game
//! binary and in headless scripted mission tests.

use glam::DVec3;
use sortie_core::rng::SplitMix64;

use crate::ai::{AiPilot, AiSituation};
use crate::aircraft::{AircraftSpec, AircraftState, ControlInputs, step_aircraft};
use crate::damage::{
    DamageState, ExplosionEvent, apply_gun_hit, apply_missile_blast, step_damage, step_over_g,
};
use crate::gear::Pavement;
use crate::gun::{
    BodyPose, GunSpec, GunState, HitTarget, HitVolume, Projectile, ProjectileHit, f16c_hit_volumes,
    step_gun_fire, step_projectiles,
};
use crate::missile::{
    ActiveMissile, Aim9Spec, Flare, IrAircraftSource, MissileDetonation, SeekerStatus,
    evaluate_seeker, step_flares, step_missiles,
};
use crate::remote::{PoseHistory, Remote};
use crate::sensors::{
    DEFAULT_RADAR_RANGE_M, RadarContactSim, SensorTarget, has_terrain_los, scan_radar,
};
use crate::wind::Wind;

/// AIM-9M missiles aboard at the start of a flight.
pub const START_AIM9: u8 = 2;
/// Flares aboard at the start of a flight.
pub const START_FLARES: u16 = 30;

/// Entity id reserved for the player's aircraft.
pub const PLAYER_ID: u32 = 1;

/// One aircraft entity in [`CombatWorld`].
#[derive(Debug, Clone)]
pub struct CombatAircraft {
    /// Stable entity id (`PLAYER_ID` = 1).
    pub id: u32,
    /// Short tactical callsign (e.g. `"VIPER 1"`, `"BANDIT 1"`).
    pub callsign: String,
    /// True if on the player's side.
    pub friendly: bool,
    /// True for the player-controlled aircraft.
    pub is_player: bool,
    /// 6-DOF flight state.
    pub state: AircraftState,
    /// Previous tick pose (for swept projectile collision).
    pub prev_pose: BodyPose,
    /// M61A1 cannon drum & spin state.
    pub gun: GunState,
    /// Remaining AIM-9 missiles.
    pub aim9_count: u8,
    /// AIM-9 missiles at the start of the sortie.
    pub aim9_carried: u8,
    /// Remaining IR flares.
    pub flares_left: u16,
    /// Remaining chaff bundles.
    pub chaff_left: u16,
    /// Battle damage state.
    pub damage: DamageState,
    /// Optional AI pilot (`None` for player).
    pub ai: Option<AiPilot>,
    /// Most recent control inputs applied.
    pub last_inputs: ControlInputs,
    /// Alternates left/right wingtip rail on AIM-9 launch (`-1.0` / `+1.0`).
    next_rail_side: f64,
    /// Time elapsed since destruction (for visual falling wreckage before removal).
    pub destroyed_age_s: f64,
    /// Control from another machine.
    pub remote: Remote,
    /// Recent poses, kept while other machines take part.
    pub history: PoseHistory,
}

impl CombatAircraft {
    /// True while intact and flying.
    #[inline]
    pub fn is_alive(&self) -> bool {
        !self.damage.destroyed
    }

    /// Current pose snapshot for ballistics.
    pub fn pose(&self) -> BodyPose {
        BodyPose {
            id: self.id,
            pos_ned_m: self.state.pos_ned_m,
            vel_ned_mps: self.state.vel_ned_mps,
            att: self.state.att,
            omega_body_rad_s: self.state.omega_body_rad_s,
        }
    }

    /// IR heat source representation for AIM-9 seekers.
    pub fn ir_source(&self) -> IrAircraftSource {
        IrAircraftSource {
            id: self.id,
            pos_ned_m: self.state.pos_ned_m,
            vel_ned_mps: self.state.vel_ned_mps,
            forward_ned: (self.state.att * DVec3::X).normalize(),
            afterburner: self.state.engine.afterburner,
            rpm_frac: self.state.engine.n2,
            alive: self.is_alive(),
        }
    }
}

/// Player weapon & sensor commands for one simulation tick.
#[derive(Debug, Clone, Copy, Default)]
pub struct PlayerCombatCommands {
    /// Master arm switch.
    pub master_arm: bool,
    /// Hold cannon trigger.
    pub fire_gun: bool,
    /// Launch one AIM-9 this tick.
    pub fire_missile: bool,
    /// Dispense one IR flare this tick.
    pub deploy_flare: bool,
    /// Currently radar-designated target id.
    pub locked_target_id: Option<u32>,
}

/// Timed explosion record kept for 3D fireball/smoke rendering.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActiveExplosion {
    /// World NED position in metres.
    pub pos_ned_m: DVec3,
    /// Base radius in metres.
    pub radius_m: f64,
    /// Elapsed age in seconds.
    pub age_s: f64,
    /// Total visual duration in seconds.
    pub duration_s: f64,
}

/// RWR threat emitted by an enemy aircraft radar or incoming missile.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RwrThreatSim {
    /// Bearing from player's nose in radians (`+` right).
    pub azimuth_rad: f64,
    /// Signal strength `0.0..=1.0`.
    pub strength: f64,
    /// `0` = Search, `1` = Track, `2` = Launch.
    pub level: u8,
}

/// Events emitted during one `CombatWorld::step_tick` (for audio, effects and mission scripts).
#[derive(Debug, Clone, Default)]
pub struct CombatTickEvents {
    /// True if player's cannon fired at least one round this tick.
    pub player_gun_fired: bool,
    /// True if player launched an AIM-9 this tick.
    pub player_missile_launched: bool,
    /// True if player dispensed a flare this tick.
    pub player_flare_deployed: bool,
    /// Confirmed projectile impacts.
    pub gun_hits: Vec<ProjectileHit>,
    /// Missile detonations / expiries.
    pub missile_detonations: Vec<MissileDetonation>,
    /// Aircraft/ordnance explosions spawned this tick.
    pub explosions: Vec<ExplosionEvent>,
}

/// Complete deterministic headless combat simulation world.
#[derive(Debug, Clone)]
pub struct CombatWorld {
    /// Shared aircraft flight specification (F-16C Block 50).
    pub spec: AircraftSpec,
    /// Cannon specification.
    pub gun_spec: GunSpec,
    /// AIM-9 specification.
    pub aim9_spec: Aim9Spec,
    /// Shared per-part hit volumes.
    pub hit_volumes: Vec<HitVolume>,
    /// Every aircraft in the scenario (player is id `PLAYER_ID`).
    pub aircraft: Vec<CombatAircraft>,
    /// Live cannon projectiles.
    pub projectiles: Vec<Projectile>,
    /// Live AIM-9 missiles.
    pub missiles: Vec<ActiveMissile>,
    /// Live burning IR flares.
    pub flares: Vec<Flare>,
    /// Active visual explosions.
    pub explosions: Vec<ActiveExplosion>,
    /// Hard ground; without any, all ground is hard.
    pub pavements: Vec<Pavement>,
    /// The moving air.
    pub wind: Wind,
    /// How far the clock of the wind is ahead of `sim_time_s`, for a client
    /// that joins a game under way.
    pub wind_ahead_s: f64,
    /// Simulation clock in seconds.
    pub sim_time_s: f64,
    /// Another machine decides about damage, missiles and flares; this world
    /// only flies the player's aircraft and shows the rest.
    pub follower: bool,
    /// Total enemy kills scored by the player.
    pub player_kills: u32,
    /// Total hits landed by the player.
    pub player_hits: u32,
    /// Next unique entity / projectile / missile / flare id.
    next_aircraft_id: u32,
    next_proj_id: u64,
    next_missile_id: u64,
    next_flare_id: u64,
    /// Set once another machine takes part.
    keeps_history: bool,
    rng: SplitMix64,
}

impl CombatWorld {
    /// Creates a new combat world containing the player aircraft.
    pub fn new(spec: AircraftSpec, player_state: AircraftState, seed: u64) -> Self {
        let gun_spec = GunSpec::m61a1_f16c();
        let aim9_spec = Aim9Spec::aim9m();
        let player_pose = BodyPose {
            id: PLAYER_ID,
            pos_ned_m: player_state.pos_ned_m,
            vel_ned_mps: player_state.vel_ned_mps,
            att: player_state.att,
            omega_body_rad_s: player_state.omega_body_rad_s,
        };
        let player = CombatAircraft {
            id: PLAYER_ID,
            callsign: "VIPER 1".to_owned(),
            friendly: true,
            is_player: true,
            state: player_state,
            prev_pose: player_pose,
            gun: GunState::new(&gun_spec, seed ^ 0xA11CE),
            aim9_count: START_AIM9,
            aim9_carried: START_AIM9,
            flares_left: START_FLARES,
            chaff_left: 30,
            damage: DamageState::default(),
            ai: None,
            last_inputs: ControlInputs::default(),
            next_rail_side: 1.0,
            destroyed_age_s: 0.0,
            remote: Remote::None,
            history: PoseHistory::default(),
        };
        Self {
            spec,
            gun_spec,
            aim9_spec,
            hit_volumes: f16c_hit_volumes(),
            aircraft: vec![player],
            projectiles: Vec::with_capacity(256),
            missiles: Vec::with_capacity(8),
            flares: Vec::with_capacity(32),
            explosions: Vec::with_capacity(16),
            pavements: Vec::new(),
            wind: Wind::default(),
            wind_ahead_s: 0.0,
            sim_time_s: 0.0,
            follower: false,
            player_kills: 0,
            player_hits: 0,
            next_aircraft_id: 2,
            next_proj_id: 1,
            next_missile_id: 1,
            next_flare_id: 1,
            keeps_history: false,
            rng: SplitMix64::new(seed),
        }
    }

    /// Spawns an AI-controlled aircraft flying the exact same `AircraftSpec`.
    pub fn spawn_ai(
        &mut self,
        callsign: impl Into<String>,
        friendly: bool,
        state: AircraftState,
        patrol_anchor_ned: DVec3,
    ) -> u32 {
        let id = self.next_aircraft_id;
        self.next_aircraft_id += 1;
        let pose = BodyPose {
            id,
            pos_ned_m: state.pos_ned_m,
            vel_ned_mps: state.vel_ned_mps,
            att: state.att,
            omega_body_rad_s: state.omega_body_rad_s,
        };
        let seed = self.rng.next_u64();
        self.aircraft.push(CombatAircraft {
            id,
            callsign: callsign.into(),
            friendly,
            is_player: false,
            state,
            prev_pose: pose,
            gun: GunState::new(&self.gun_spec, seed),
            aim9_count: START_AIM9,
            aim9_carried: START_AIM9,
            flares_left: START_FLARES,
            chaff_left: 30,
            damage: DamageState::default(),
            ai: Some(AiPilot::new(patrol_anchor_ned)),
            last_inputs: ControlInputs::default(),
            next_rail_side: 1.0,
            destroyed_age_s: 0.0,
            remote: Remote::None,
            history: PoseHistory::default(),
        });
        id
    }

    /// A world for a server: it starts empty and has no local player, so
    /// [`CombatWorld::player`] and what builds on it must not be used.
    pub fn without_player(spec: AircraftSpec, seed: u64) -> Self {
        let start = AircraftState::airborne(&spec, DVec3::ZERO, 0.0, 200.0, 0.5, 0.75);
        let mut world = Self::new(spec, start, seed);
        world.aircraft.clear();
        world
    }

    /// Adds an aircraft that follows its [`Remote`], and returns its id.
    pub fn spawn_remote(
        &mut self,
        callsign: impl Into<String>,
        friendly: bool,
        state: AircraftState,
        remote: Remote,
    ) -> u32 {
        let id = self.spawn_ai(callsign, friendly, state, state.pos_ned_m);
        if let Some(ac) = self.aircraft.last_mut() {
            ac.ai = None;
            ac.remote = remote;
        }
        id
    }

    /// Returns a reference to the player aircraft.
    pub fn player(&self) -> &CombatAircraft {
        &self.aircraft[0]
    }

    /// Returns a mutable reference to the player aircraft.
    pub fn player_mut(&mut self) -> &mut CombatAircraft {
        &mut self.aircraft[0]
    }

    /// Looks up any aircraft by entity id.
    pub fn aircraft_by_id(&self, id: u32) -> Option<&CombatAircraft> {
        self.aircraft.iter().find(|a| a.id == id)
    }

    /// Scans real non-player aircraft inside the player's forward radar cone with terrain LOS.
    pub fn player_radar_contacts<F>(
        &self,
        locked_id: Option<u32>,
        ground_height_m: &F,
    ) -> Vec<RadarContactSim>
    where
        F: Fn(f64, f64) -> f64,
    {
        let p = self.player();
        let targets: Vec<SensorTarget> = self
            .aircraft
            .iter()
            .filter(|a| a.id != PLAYER_ID)
            .map(|a| SensorTarget {
                id: a.id,
                pos_ned_m: a.state.pos_ned_m,
                vel_ned_mps: a.state.vel_ned_mps,
                friendly: a.friendly,
                alive: a.is_alive(),
            })
            .collect();
        scan_radar(
            p.state.pos_ned_m,
            p.state.vel_ned_mps,
            p.state.att,
            &targets,
            locked_id,
            DEFAULT_RADAR_RANGE_M,
            ground_height_m,
        )
    }

    /// Evaluates the player's rail-mounted AIM-9 seeker against real aircraft with terrain LOS.
    pub fn player_seeker<F>(
        &self,
        locked_id: Option<u32>,
        master_arm: bool,
        ground_height_m: &F,
    ) -> SeekerStatus
    where
        F: Fn(f64, f64) -> f64,
    {
        let p = self.player();
        let sources: Vec<IrAircraftSource> = self
            .aircraft
            .iter()
            .map(CombatAircraft::ir_source)
            .collect();
        evaluate_seeker(
            &self.aim9_spec,
            PLAYER_ID,
            p.state.pos_ned_m,
            p.state.vel_ned_mps,
            p.state.att,
            locked_id,
            &sources,
            master_arm,
            p.aim9_count,
            ground_height_m,
        )
    }

    /// Computes live RWR threats heard by the player from hostile radar emitters
    /// with unobstructed terrain LOS. Passive IR missiles (AIM-9) emit no radar
    /// and therefore do not trigger RWR launch warnings.
    pub fn player_rwr_threats<F>(&self, ground_height_m: &F) -> Vec<RwrThreatSim>
    where
        F: Fn(f64, f64) -> f64,
    {
        let p = self.player();
        let att_inv = p.state.att.conjugate();
        let mut out = Vec::new();
        for a in &self.aircraft {
            if a.friendly || !a.is_alive() {
                continue;
            }
            let rel_ned = a.state.pos_ned_m - p.state.pos_ned_m;
            let dist = rel_ned.length();
            if !(1.0..=35_000.0).contains(&dist) {
                continue;
            }
            if !has_terrain_los(p.state.pos_ned_m, a.state.pos_ned_m, ground_height_m) {
                continue;
            }
            let rel_body = att_inv * rel_ned;
            let az = rel_body.y.atan2(rel_body.x);
            let strength = (1.0 - dist / 35_000.0).clamp(0.15, 0.95);
            // Enemy radar looking at player within ~35 deg inside 14 km -> Track, else Search.
            let enemy_to_player = (-rel_ned) / dist;
            let enemy_fwd = (a.state.att * DVec3::X).normalize();
            let tracking = enemy_fwd.dot(enemy_to_player) > 0.82 && dist < 14_000.0;
            out.push(RwrThreatSim {
                azimuth_rad: az,
                strength,
                level: if tracking { 1 } else { 0 },
            });
        }
        out
    }

    /// Whether the wheels of an aircraft would meet grass or sand.
    fn is_soft(&self, state: &AircraftState) -> bool {
        let at = state.pos_ned_m;
        !self.pavements.is_empty()
            && state.agl_m < 10.0
            && !self.pavements.iter().any(|p| p.covers(at.y, -at.x))
    }

    /// Flies one aircraft for one tick through the air and over the ground of
    /// this world, `time_s` on the clock of the wind. [`Self::step_tick`]
    /// does the same to the player's; a client uses this to fly again what
    /// the server has corrected.
    pub fn fly_alone<F>(
        &self,
        state: &mut AircraftState,
        inputs: &ControlInputs,
        time_s: f64,
        ground_height_m: &F,
        dt_s: f64,
    ) where
        F: Fn(f64, f64) -> f64,
    {
        let p = state.pos_ned_m;
        let blowing = self.wind.at(p, -p.z - ground_height_m(p.y, -p.x), time_s);
        state.gear.soft_ground = self.is_soft(state);
        step_aircraft(&self.spec, state, inputs, blowing, ground_height_m, dt_s);
    }

    /// Advances the entire combat world by one fixed simulation tick (`dt_s`).
    pub fn step_tick<F>(
        &mut self,
        player_inputs: &ControlInputs,
        player_cmds: &PlayerCombatCommands,
        ground_height_m: &F,
        dt_s: f64,
    ) -> CombatTickEvents
    where
        F: Fn(f64, f64) -> f64,
    {
        self.sim_time_s += dt_s;
        let mut events = CombatTickEvents::default();
        let (wind, time_s) = (self.wind, self.sim_time_s + self.wind_ahead_s);
        let air = |p: DVec3| wind.at(p, -p.z - ground_height_m(p.y, -p.x), time_s);

        // Snapshot IR sources before stepping so AI seekers see consistent frame state.
        let ir_pre: Vec<IrAircraftSource> = self
            .aircraft
            .iter()
            .map(CombatAircraft::ir_source)
            .collect();

        // Record pre-step poses for swept projectile collision.
        for ac in &mut self.aircraft {
            ac.prev_pose = ac.pose();
        }

        // Collect decisions & step every aircraft through the real 6-DOF flight model.
        let mut fire_orders: Vec<(usize, bool, bool, bool, Option<u32>)> =
            Vec::with_capacity(self.aircraft.len());

        for idx in 0..self.aircraft.len() {
            let ac_id = self.aircraft[idx].id;
            let is_player = self.aircraft[idx].is_player;
            let alive = self.aircraft[idx].is_alive();
            let blowing = air(self.aircraft[idx].state.pos_ned_m);
            self.aircraft[idx].state.gear.soft_ground = self.is_soft(&self.aircraft[idx].state);

            if let Remote::Puppet(p) = self.aircraft[idx].remote {
                self.aircraft[idx].state = p.next;
                if alive {
                    fire_orders.push((idx, p.firing, false, false, None));
                } else {
                    self.aircraft[idx].destroyed_age_s += dt_s;
                }
                continue;
            }

            if !alive {
                self.aircraft[idx].destroyed_age_s += dt_s;
                // Wreckage continues tumbling ballistically until ground impact.
                let dead_inputs = ControlInputs {
                    throttle: 0.0,
                    ..ControlInputs::default()
                };
                if !self.aircraft[idx].state.gear.crashed {
                    step_aircraft(
                        &self.spec,
                        &mut self.aircraft[idx].state,
                        &dead_inputs,
                        blowing,
                        ground_height_m,
                        dt_s,
                    );
                }
                continue;
            }

            let human = match self.aircraft[idx].remote {
                Remote::Pilot(p) => Some((p.inputs, p.cmds)),
                _ => is_player.then_some((*player_inputs, *player_cmds)),
            };
            if let Some((inputs, cmds)) = human {
                self.aircraft[idx].last_inputs = inputs;
                step_aircraft(
                    &self.spec,
                    &mut self.aircraft[idx].state,
                    &inputs,
                    blowing,
                    ground_height_m,
                    dt_s,
                );
                let seeker = evaluate_seeker(
                    &self.aim9_spec,
                    ac_id,
                    self.aircraft[idx].state.pos_ned_m,
                    self.aircraft[idx].state.vel_ned_mps,
                    self.aircraft[idx].state.att,
                    cmds.locked_target_id,
                    &ir_pre,
                    cmds.master_arm,
                    self.aircraft[idx].aim9_count,
                    ground_height_m,
                );
                // Honest IR guidance: AIM-9 only tracks a target actually locked by its IR seeker.
                fire_orders.push((
                    idx,
                    cmds.master_arm && cmds.fire_gun,
                    cmds.master_arm && cmds.fire_missile,
                    cmds.deploy_flare,
                    seeker.locked_target_id,
                ));
            } else {
                // Honest AI sensing: forward radar scan + 6 km visual sphere, both terrain-LOS masked.
                let own_friendly = self.aircraft[idx].friendly;
                let own_pos = self.aircraft[idx].state.pos_ned_m;
                let own_vel = self.aircraft[idx].state.vel_ned_mps;
                let own_att = self.aircraft[idx].state.att;
                let hostile_targets: Vec<SensorTarget> = self
                    .aircraft
                    .iter()
                    .filter(|other| {
                        other.friendly != own_friendly
                            && other.is_alive()
                            && other.state.agl_m >= 80.0
                    })
                    .map(|other| SensorTarget {
                        id: other.id,
                        pos_ned_m: other.state.pos_ned_m,
                        vel_ned_mps: other.state.vel_ned_mps,
                        friendly: other.friendly,
                        alive: true,
                    })
                    .collect();
                let radar_seen = scan_radar(
                    own_pos,
                    own_vel,
                    own_att,
                    &hostile_targets,
                    None,
                    DEFAULT_RADAR_RANGE_M,
                    ground_height_m,
                );
                let nearest_enemy = hostile_targets
                    .iter()
                    .filter(|t| {
                        let on_radar = radar_seen.iter().any(|c| c.id == t.id);
                        let visual = (t.pos_ned_m - own_pos).length() <= 6_000.0
                            && has_terrain_los(own_pos, t.pos_ned_m, ground_height_m);
                        on_radar || visual
                    })
                    .min_by(|a, b| {
                        (a.pos_ned_m - own_pos)
                            .length_squared()
                            .total_cmp(&(b.pos_ned_m - own_pos).length_squared())
                    })
                    .map(|e| (e.id, e.pos_ned_m, e.vel_ned_mps));

                // Visual missile-plume spotting only within 4.5 km with unobstructed terrain LOS.
                let incoming_missile = self
                    .missiles
                    .iter()
                    .filter(|m| {
                        m.shooter_id != ac_id
                            && (m.pos_ned_m - own_pos).length() <= 4_500.0
                            && has_terrain_los(own_pos, m.pos_ned_m, ground_height_m)
                    })
                    .min_by(|a, b| {
                        (a.pos_ned_m - own_pos)
                            .length_squared()
                            .total_cmp(&(b.pos_ned_m - own_pos).length_squared())
                    })
                    .map(|m| m.pos_ned_m);

                let seeker = evaluate_seeker(
                    &self.aim9_spec,
                    ac_id,
                    own_pos,
                    own_vel,
                    own_att,
                    nearest_enemy.map(|(id, _, _)| id),
                    &ir_pre,
                    true,
                    self.aircraft[idx].aim9_count,
                    ground_height_m,
                );

                let sit = AiSituation {
                    target_pos_ned: nearest_enemy.map(|(_, p, _)| p),
                    target_vel_ned: nearest_enemy.map(|(_, _, v)| v),
                    incoming_missile_pos_ned: incoming_missile,
                    seeker,
                    gun_rounds: self.aircraft[idx].gun.rounds_left,
                    aim9_count: self.aircraft[idx].aim9_count,
                    flares: self.aircraft[idx].flares_left,
                };

                let dec = {
                    let state_copy = self.aircraft[idx].state;
                    let pilot = self.aircraft[idx].ai.as_mut();
                    pilot.map(|p| p.step(&state_copy, &sit, ground_height_m, dt_s))
                };
                if let Some(mut d) = dec {
                    // AI pilots tire as the player does, and ease off as they grey out.
                    let strain = self.aircraft[idx].state.pilot_g_effect.max(0.0);
                    if d.controls.pitch > 0.0 {
                        d.controls.pitch *= 1.0 - 0.6 * strain;
                    }
                    self.aircraft[idx].last_inputs = d.controls;
                    step_aircraft(
                        &self.spec,
                        &mut self.aircraft[idx].state,
                        &d.controls,
                        blowing,
                        ground_height_m,
                        dt_s,
                    );
                    fire_orders.push((
                        idx,
                        d.weapons.fire_gun,
                        d.weapons.fire_missile,
                        d.weapons.deploy_flare,
                        seeker.locked_target_id,
                    ));
                }
            }
        }

        // Execute gun fire, AIM-9 launches and flare dispensing.
        for (idx, fire_gun, fire_missile, deploy_flare, target_id) in fire_orders {
            let ac = &mut self.aircraft[idx];
            let pose_start = ac.prev_pose;
            let pose_end = ac.pose();
            let (emitted, recoil_n) = step_gun_fire(
                &self.gun_spec,
                &mut ac.gun,
                fire_gun,
                pose_start,
                pose_end,
                &mut self.next_proj_id,
                &mut self.projectiles,
                dt_s,
            );
            if emitted > 0 && recoil_n.abs() > 0.0 {
                let mass_kg = (self.spec.mass.empty_mass_kg + ac.state.fuel_kg).max(1_000.0);
                let dv_body_x = (recoil_n / mass_kg) * dt_s;
                ac.state.vel_ned_mps += ac.state.att * DVec3::new(dv_body_x, 0.0, 0.0);
            }
            if ac.is_player && emitted > 0 {
                events.player_gun_fired = true;
            }
            if fire_missile && !self.follower && ac.aim9_count > 0 {
                ac.aim9_count -= 1;
                let rail_side = ac.next_rail_side;
                ac.next_rail_side = -ac.next_rail_side;
                let seed = self.rng.next_u64();
                self.missiles.push(ActiveMissile::launch(
                    self.next_missile_id,
                    ac.id,
                    target_id,
                    ac.state.pos_ned_m,
                    ac.state.vel_ned_mps,
                    ac.state.att,
                    rail_side,
                    seed,
                ));
                self.next_missile_id += 1;
                if ac.is_player {
                    events.player_missile_launched = true;
                }
            }
            if deploy_flare && !self.follower && ac.flares_left > 0 {
                ac.flares_left -= 1;
                self.flares.push(Flare::dispense(
                    self.next_flare_id,
                    ac.id,
                    ac.state.pos_ned_m,
                    ac.state.vel_ned_mps,
                    ac.state.att,
                    &mut self.rng,
                ));
                self.next_flare_id += 1;
                if ac.is_player {
                    events.player_flare_deployed = true;
                }
            }
        }

        // Step projectiles and resolve swept hits against all live aircraft.
        self.keeps_history |= self
            .aircraft
            .iter()
            .any(|a| !matches!(a.remote, Remote::None));
        if self.keeps_history {
            for ac in &mut self.aircraft {
                let pose = ac.pose();
                ac.history.push(pose);
            }
        }
        let gun_hits = self.step_shells(&air, ground_height_m, dt_s);
        if self.follower {
            events.gun_hits = gun_hits;
            step_flares(&mut self.flares, &air, ground_height_m, dt_s);
            self.age_explosions(dt_s);
            return events;
        }
        for hit in &gun_hits {
            if hit.shooter_id == PLAYER_ID {
                self.player_hits += 1;
            }
            if let Some(ac) = self.aircraft.iter_mut().find(|a| a.id == hit.target_id) {
                let was_alive = ac.is_alive();
                if let Some(exp) = apply_gun_hit(hit, &mut ac.state, &mut ac.damage, &mut self.rng)
                {
                    if was_alive && hit.shooter_id == PLAYER_ID && !ac.friendly {
                        self.player_kills += 1;
                    }
                    self.record_explosion(exp, &mut events);
                }
            }
        }
        events.gun_hits = gun_hits;

        // Step flares & AIM-9 missiles.
        step_flares(&mut self.flares, &air, ground_height_m, dt_s);
        let ir_post: Vec<IrAircraftSource> = self
            .aircraft
            .iter()
            .map(CombatAircraft::ir_source)
            .collect();
        let dets = step_missiles(
            &self.aim9_spec,
            &mut self.missiles,
            &ir_post,
            &self.flares,
            &air,
            ground_height_m,
            dt_s,
        );
        for det in &dets {
            if let Some((tid, dist)) = det.hit_target {
                if det.shooter_id == PLAYER_ID {
                    self.player_hits += 1;
                }
                self.record_explosion(
                    ExplosionEvent {
                        pos_ned_m: det.pos_ned_m,
                        radius_m: 14.0,
                        is_aircraft_kill: false,
                    },
                    &mut events,
                );
                if let Some(ac) = self.aircraft.iter_mut().find(|a| a.id == tid) {
                    let was_alive = ac.is_alive();
                    if let Some(exp) = apply_missile_blast(
                        dist,
                        self.aim9_spec.blast_radius_m,
                        &mut ac.state,
                        &mut ac.damage,
                        &mut self.rng,
                    ) {
                        if was_alive && det.shooter_id == PLAYER_ID && !ac.friendly {
                            self.player_kills += 1;
                        }
                        self.record_explosion(exp, &mut events);
                    }
                }
            } else {
                self.record_explosion(
                    ExplosionEvent {
                        pos_ned_m: det.pos_ned_m,
                        radius_m: 8.0,
                        is_aircraft_kill: false,
                    },
                    &mut events,
                );
            }
        }
        events.missile_detonations = dets;

        // Advance ongoing fires / fuel leaks / ground crashes.
        for idx in 0..self.aircraft.len() {
            let exp = {
                let ac = &mut self.aircraft[idx];
                step_over_g(&self.spec.limits, &mut ac.state, dt_s);
                step_damage(&mut ac.state, &mut ac.damage, dt_s)
            };
            if let Some(e) = exp {
                self.record_explosion(e, &mut events);
            }
        }

        self.age_explosions(dt_s);
        events
    }

    /// Ages visual explosion records.
    fn age_explosions(&mut self, dt_s: f64) {
        for e in &mut self.explosions {
            e.age_s += dt_s;
        }
        self.explosions.retain(|e| e.age_s < e.duration_s);
    }

    /// Moves every shell and finds what it hits. Shells of a pilot on another
    /// machine meet the other aircraft where that pilot sees them.
    fn step_shells<F, W>(&mut self, air: &W, ground_height_m: &F, dt_s: f64) -> Vec<ProjectileHit>
    where
        F: Fn(f64, f64) -> f64,
        W: Fn(DVec3) -> DVec3,
    {
        let lags: Vec<(u32, f64)> = self
            .aircraft
            .iter()
            .filter_map(|a| match a.remote {
                Remote::Pilot(p) if p.view_lag_ticks > 0.0 => Some((a.id, p.view_lag_ticks)),
                _ => None,
            })
            .collect();
        let mut rest = std::mem::take(&mut self.projectiles);
        let mut hits = Vec::new();
        for (shooter, lag) in lags {
            if !rest.iter().any(|p| p.shooter_id == shooter) {
                continue;
            }
            let (mut own, others): (Vec<_>, Vec<_>) =
                rest.into_iter().partition(|p| p.shooter_id == shooter);
            rest = others;
            let targets = self.hit_targets(lag);
            hits.extend(step_projectiles(
                &self.gun_spec,
                &mut own,
                &targets,
                air,
                ground_height_m,
                dt_s,
            ));
            self.projectiles.append(&mut own);
        }
        let targets = self.hit_targets(0.0);
        hits.extend(step_projectiles(
            &self.gun_spec,
            &mut rest,
            &targets,
            air,
            ground_height_m,
            dt_s,
        ));
        self.projectiles.append(&mut rest);
        hits
    }

    /// Live aircraft as shells meet them, `lag_ticks` in the past.
    fn hit_targets(&self, lag_ticks: f64) -> Vec<HitTarget<'_>> {
        self.aircraft
            .iter()
            .filter(|a| a.is_alive())
            .filter_map(|a| {
                let (pose_start, pose_end) = if lag_ticks > 0.0 {
                    (
                        a.history.before(lag_ticks + 1.0)?,
                        a.history.before(lag_ticks)?,
                    )
                } else {
                    (a.prev_pose, a.pose())
                };
                Some(HitTarget {
                    id: a.id,
                    pose_start,
                    pose_end,
                    bounding_radius_m: 11.0,
                    volumes: &self.hit_volumes,
                })
            })
            .collect()
    }

    fn record_explosion(&mut self, exp: ExplosionEvent, events: &mut CombatTickEvents) {
        self.explosions.push(ActiveExplosion {
            pos_ned_m: exp.pos_ned_m,
            radius_m: exp.radius_m,
            age_s: 0.0,
            duration_s: if exp.is_aircraft_kill { 3.2 } else { 1.4 },
        });
        events.explosions.push(exp);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::SIM_DT_S;
    use crate::missile::MissileTrack;
    use glam::DQuat;

    fn load_f16c() -> AircraftSpec {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        AircraftSpec::load(&manifest.join("../../data/aircraft/f16c/aircraft.ron"))
            .expect("load f16c spec")
    }

    #[test]
    fn combat_world_is_deterministic_and_resolves_aim9_kill() {
        let spec = load_f16c();
        let ground = |_: f64, _: f64| 0.0;

        let run_once = || {
            let player = AircraftState::airborne(
                &spec,
                DVec3::new(0.0, 0.0, -3500.0),
                0.0,
                250.0,
                0.65,
                0.85,
            );
            let mut world = CombatWorld::new(spec.clone(), player, 42);
            let bandit = AircraftState::airborne(
                &spec,
                DVec3::new(1800.0, 0.0, -3500.0),
                0.0,
                230.0,
                0.65,
                1.0,
            );
            let bandit_id =
                world.spawn_ai("BANDIT 1", false, bandit, DVec3::new(1800.0, 0.0, -3500.0));
            // Give bandit 0 flares so this test verifies a deterministic AIM-9 kill end-to-end.
            world.aircraft[1].flares_left = 0;

            let inputs = ControlInputs {
                throttle: 0.85,
                ..ControlInputs::default()
            };
            for step in 0..(10 * 120) {
                let cmds = PlayerCombatCommands {
                    master_arm: true,
                    fire_gun: step < 40,
                    fire_missile: step == 5,
                    deploy_flare: false,
                    locked_target_id: Some(bandit_id),
                };
                world.step_tick(&inputs, &cmds, &ground, SIM_DT_S);
            }
            (
                world.player_kills,
                world.aircraft[1].damage.destroyed,
                world.aircraft[0].state.pos_ned_m,
            )
        };

        let (kills_a, dead_a, pos_a) = run_once();
        let (kills_b, dead_b, pos_b) = run_once();
        assert_eq!(kills_a, 1, "expected player AIM-9 kill");
        assert!(dead_a, "expected bandit destroyed");
        assert_eq!(kills_a, kills_b);
        assert_eq!(dead_a, dead_b);
        assert_eq!(pos_a, pos_b, "CombatWorld must be bit-exact deterministic");
    }

    #[test]
    fn passive_aim9_does_not_trigger_rwr_launch_and_unguarded_shot_does_not_track_beyond_ir() {
        let spec = load_f16c();
        let flat = |_: f64, _: f64| 0.0;
        let player =
            AircraftState::airborne(&spec, DVec3::new(0.0, 0.0, -3500.0), 0.0, 250.0, 0.65, 0.85);
        let mut world = CombatWorld::new(spec.clone(), player, 99);
        // Bandit 20 km ahead (well beyond AIM-9 IR lock range, inside radar range).
        let bandit = AircraftState::airborne(
            &spec,
            DVec3::new(20_000.0, 0.0, -3500.0),
            std::f64::consts::PI,
            240.0,
            0.65,
            0.9,
        );
        let bandit_id = world.spawn_ai(
            "BANDIT 1",
            false,
            bandit,
            DVec3::new(20_000.0, 0.0, -3500.0),
        );

        // Player fires AIM-9 at 20 km with radar lock only -> missile must launch Lost (no IR track).
        let inputs = ControlInputs {
            throttle: 0.85,
            ..ControlInputs::default()
        };
        let cmds = PlayerCombatCommands {
            master_arm: true,
            fire_gun: false,
            fire_missile: true,
            deploy_flare: false,
            locked_target_id: Some(bandit_id),
        };
        world.step_tick(&inputs, &cmds, &flat, SIM_DT_S);
        assert_eq!(world.missiles.len(), 1);
        assert_eq!(
            world.missiles[0].track,
            MissileTrack::Lost,
            "AIM-9 fired beyond IR seeker range must not cheat-track radar id"
        );

        // Enemy fires a passive IR AIM-9 at player -> RWR must NOT report level-2 Launch.
        world.missiles.push(ActiveMissile::launch(
            99,
            bandit_id,
            Some(PLAYER_ID),
            DVec3::new(2_000.0, 0.0, -3500.0),
            DVec3::new(-400.0, 0.0, 0.0),
            DQuat::IDENTITY,
            1.0,
            7,
        ));
        let threats = world.player_rwr_threats(&flat);
        assert!(
            threats.iter().all(|t| t.level < 2),
            "passive IR AIM-9 must not trigger RWR Launch warning"
        );
    }
}
