//! Live playable combat & flight session state, 120 Hz stepping and scene assembly.

use std::collections::HashMap;

use glam::{DVec3, Vec3};
use sortie_audio::{AudioFrameInput, SeekerAudioMode};
use sortie_core::sky_state::{SkyClock, SkyState};
use sortie_input::{ActionFrame, ButtonAction};
use sortie_render::airbase::{ParkedJet, parked_jets};
use sortie_render::aircraft::{AircraftAnim, AircraftInstance, CockpitControls, CockpitInstance};
use sortie_render::avionics::{
    AvionicsState, EngineReadout, MAX_CONTACTS, MAX_THREATS, RadarContact, RwrThreat,
    SelectedWeapon, StoresReadout, ThreatLevel, WarningLamps,
};
use sortie_render::camera::direction;
use sortie_render::hud::{
    HudAim9Cue, HudGaze, HudMode, HudState, HudSteering, HudSteerpoint, HudTargetCue,
};
use sortie_render::scene::Scene;
use sortie_render::sky::{SkyPalette, SkyView};
use sortie_script::{
    MissionOutcome, MissionRuntime, MissionUpdate, ScriptError, desc::MissionEntry,
};
use sortie_sim::SIM_DT_S;
use sortie_sim::ai::{AiPilot, AiSituation};
use sortie_sim::aircraft::{AircraftSpec, AircraftState, ControlInputs, START_FUEL_FRACTION};
use sortie_sim::animation::AircraftAnimationState;
use sortie_sim::combat::{CombatTickEvents, CombatWorld, PlayerCombatCommands};
use sortie_sim::fbw::FbwMode;
use sortie_sim::frames;
use sortie_sim::gear::Pavement;
use sortie_sim::missile::{SeekerStatus, SeekerTone};
use sortie_sim::sensors::compute_gun_lead_ned;
use sortie_sim::stores::{StoreKind, StoresSpec, StoresState};
use sortie_terrain::desc::AirfieldDesc;
use sortie_terrain::{SkyPreset, Terrain};

use crate::cameras::{CameraMode, CameraPose, CameraRig, FreeCamera};
use crate::drawn::Blend;
use crate::effects_sim::CombatEffects;
use crate::input::apply_flight_axes;
use crate::pilot::body::Body;
use crate::pilot::scan::{self, Own};
use crate::steering::Steering;

/// Live playable F-16C flight and combat session.
pub struct FlightSession {
    /// Hard ground of the map's airfields.
    pavements: Vec<Pavement>,
    /// Deterministic multi-aircraft combat simulation world.
    pub world: CombatWorld,
    /// Player stick/throttle/gear/airbrake control inputs.
    pub inputs: ControlInputs,
    /// Active camera rig (cockpit, chase, flyby, padlock, free-fly).
    pub camera: CameraRig,
    /// Mouse steering.
    pub steering: Steering,
    /// Active HUD weapon mode (`NAV`, `EEGS`, `SRM`).
    pub hud_mode: HudMode,
    /// Master Arm switch.
    pub master_arm: bool,
    /// Currently radar/padlock designated target entity id.
    pub locked_target_id: Option<u32>,
    /// Show bottom-right controls legend.
    pub show_help: bool,
    /// Visual smoke/contrail/fire/explosion particle trails.
    pub effects: CombatEffects,
    /// Most recent seeker audio tone (for audio engine).
    pub seeker_tone: SeekerTone,
    /// Accumulated player combat events from the latest render frame.
    pub frame_events: CombatTickEvents,
    /// Active Lua mission runtime (`None` in free flight).
    pub mission: Option<MissionRuntime>,
    /// Index of the active mission in the discovered list (for restart).
    pub active_mission_idx: Option<usize>,
    stores_spec: StoresSpec,
    /// Index of the chosen loadout.
    loadout: usize,
    /// What hangs on the player's jet.
    stores: StoresState,
    /// Jets standing on the airbase apron, for drawing only.
    parked: Vec<ParkedJet>,
    /// Parked jets nearer than this are drawn in detail, metres.
    pub parked_detail_m: f32,
    /// Parked jets farther than this are not drawn, metres.
    pub parked_range_m: f32,
    mission_eval_accum_s: f64,
    accumulator_s: f64,
    eye_point_local: Vec3,
    time_s: f32,
    sky: SkyClock,
    /// Haze against what is usual for the map.
    haze: f32,
    /// Seconds of the day since the flight began.
    sky_elapsed_s: f64,
    /// Seconds of the day per second of flight.
    sun_rate: f64,
    /// Rolling wheels per aircraft id, for drawing only.
    wheels: HashMap<u32, WheelRoll>,
    /// Where the pilots of the other jets look, per aircraft id.
    glances: HashMap<u32, Glance>,
    /// Grey-out, blackout and red-out are drawn.
    pub g_vision: bool,
    /// The pilot's own body is drawn in the cockpit.
    pub show_body: bool,
    body: Body,
    /// Short note beside the view, and the seconds it stays.
    pub note: Option<(&'static str, f64)>,
    /// Climb rate at the last frame in the air, for the bump of a landing.
    last_climb_mps: Option<f64>,
    /// Flies the player's jet in the dogfight demo.
    demo_pilot: Option<AiPilot>,
    pending_fire_gun: bool,
    pending_fire_missile: bool,
    pending_deploy_flare: bool,
}

impl FlightSession {
    /// Creates a new flight session in the air or on the runway.
    pub fn new(
        spec: AircraftSpec,
        stores_spec: StoresSpec,
        loadout: usize,
        terrain: &Terrain,
        eye_point_local: Vec3,
        start_on_runway: bool,
        initial_camera: CameraMode,
    ) -> Self {
        let player_state = if start_on_runway {
            spawn_on_airfield(&spec, terrain)
        } else {
            spawn_airborne(&spec, terrain)
        };
        let inputs = ControlInputs {
            throttle: if start_on_runway { 0.0 } else { 0.78 },
            gear_down: start_on_runway,
            ..ControlInputs::default()
        };
        let render_pos = player_state.render_pos_m();
        let (_, _, fwd) = frames::sim_quat_to_render_basis(player_state.att);
        let fwd_d = DVec3::new(f64::from(fwd[0]), f64::from(fwd[1]), f64::from(fwd[2]));
        let world = CombatWorld::new(spec, player_state, 0x5047_16C0);
        let airfield = terrain.desc.airfields.first();
        let mut session = Self {
            pavements: pavements(terrain),
            parked: airfield.map_or(Vec::new(), |af| parked_jets(af).to_vec()),
            parked_detail_m: 110.0,
            parked_range_m: 4_000.0,
            stores_spec,
            loadout,
            stores: StoresState::default(),
            world,
            inputs,
            camera: CameraRig::new(initial_camera, render_pos, fwd_d),
            steering: Steering::default(),
            hud_mode: HudMode::Nav,
            master_arm: true,
            locked_target_id: None,
            // Hidden at start: a small hint in the corner says H shows it.
            show_help: false,
            effects: CombatEffects::new(),
            seeker_tone: SeekerTone::Silent,
            frame_events: CombatTickEvents::default(),
            mission: None,
            active_mission_idx: None,
            mission_eval_accum_s: 0.0,
            accumulator_s: 0.0,
            eye_point_local,
            time_s: 0.0,
            sky: SkyState::default().at(terrain.desc.location),
            haze: 1.0,
            sky_elapsed_s: 0.0,
            sun_rate: 1.0,
            wheels: HashMap::new(),
            glances: HashMap::new(),
            g_vision: true,
            show_body: true,
            body: Body::new(start_on_runway),
            note: None,
            last_climb_mps: None,
            demo_pilot: None,
            pending_fire_gun: false,
            pending_fire_missile: false,
            pending_deploy_flare: false,
        };
        session.equip();
        session
    }

    /// Hangs the chosen loadout on the player's jet, full.
    fn equip(&mut self) {
        self.world.pavements.clone_from(&self.pavements);
        self.world.rail_half_span_m = self.stores_spec.pair_pos_m.0;
        self.stores = StoresState::new(&self.stores_spec, self.loadout);
        let aim9s = self.stores.count(StoreKind::Aim9m);
        let spec = self.world.spec.clone();
        let player = self.world.player_mut();
        player.aim9_count = aim9s;
        player.aim9_carried = aim9s;
        self.stores.apply(&spec, &mut player.state);
    }

    /// Takes fired missiles off their stations, with their weight and drag.
    fn sync_stores(&mut self) {
        let left = self.world.player().aim9_count;
        if self.stores.count(StoreKind::Aim9m) > left {
            self.stores.limit(StoreKind::Aim9m, left);
            let spec = self.world.spec.clone();
            self.stores.apply(&spec, &mut self.world.player_mut().state);
        }
    }

    /// Chooses a loadout; the next start or reset hangs it on the jet.
    pub fn set_loadout(&mut self, index: usize) {
        self.loadout = index;
    }

    /// Puts the flight at the start of the day `sky` describes. `sun_rate` is
    /// how fast the day then passes, 1 being real time.
    pub fn set_sky(&mut self, sky: &SkyState, terrain: &Terrain, sun_rate: f64) {
        self.sky = sky.at(terrain.desc.location);
        self.haze = sky.haze as f32;
        self.sky_elapsed_s = 0.0;
        self.sun_rate = sun_rate;
    }

    /// Unit vector towards the sun, Y up.
    fn sun_dir(&self) -> [f32; 3] {
        let sun = self.sky.sun(self.sky_elapsed_s);
        direction(sun.azimuth_rad as f32, sun.elevation_rad as f32)
    }

    /// Configures a close-range dogfight showcase with a bandit directly ahead for visual verification.
    /// The bandit spawns with 0 flares so the player's real AIM-9 achieves a genuine proximity-fuze kill.
    pub fn setup_combat_demo(&mut self) {
        let p = self.world.player().state;
        let fwd_ned = (p.att * DVec3::X).normalize();
        let right_ned = (p.att * DVec3::Y).normalize();
        let bandit_pos =
            p.pos_ned_m + fwd_ned * 620.0 + right_ned * 20.0 + DVec3::new(0.0, 0.0, -15.0);
        let bandit_state = AircraftState::airborne(
            &self.world.spec,
            bandit_pos,
            302f64.to_radians(),
            215.0,
            START_FUEL_FRACTION,
            1.0,
        );
        let id = self
            .world
            .spawn_ai("BANDIT 1", false, bandit_state, p.pos_ned_m);
        if let Some(b) = self.world.aircraft.get_mut(1) {
            b.flares_left = 0;
        }
        self.locked_target_id = Some(id);
        self.hud_mode = HudMode::Gun;
        self.master_arm = true;
    }

    /// An enemy without missiles crosses ahead and turns in; the computer flies
    /// the player's jet too.
    pub fn setup_dogfight_demo(&mut self) {
        let p = self.world.player().state;
        let (fwd, right) = (p.att * DVec3::X, p.att * DVec3::Y);
        let heading = fwd.y.atan2(fwd.x);
        let bandit = AircraftState::airborne(
            &self.world.spec,
            p.pos_ned_m + fwd * 2200.0 + right * 700.0 + DVec3::new(0.0, 0.0, -150.0),
            heading + 200f64.to_radians(),
            230.0,
            START_FUEL_FRACTION,
            1.0,
        );
        let id = self.world.spawn_ai("BANDIT 1", false, bandit, p.pos_ned_m);
        if let Some(b) = self.world.aircraft.iter_mut().find(|a| a.id == id) {
            b.aim9_count = 0;
        }
        self.locked_target_id = Some(id);
        self.demo_pilot = Some(AiPilot::new(p.pos_ned_m));
    }

    /// Stick, throttle and flares of the demo's pilot for this frame.
    fn fly_demo(&mut self, ground: &impl Fn(f64, f64) -> f64, dt_s: f64) {
        let Some(pilot) = &mut self.demo_pilot else {
            return;
        };
        let me = self.world.player();
        let enemy = self
            .world
            .aircraft
            .iter()
            .find(|a| !a.friendly && a.is_alive());
        let sit = AiSituation {
            target_pos_ned: enemy.map(|a| a.state.pos_ned_m),
            target_vel_ned: enemy.map(|a| a.state.vel_ned_mps),
            incoming_missile_pos_ned: None,
            seeker: SeekerStatus::default(),
            gun_rounds: me.gun.rounds_left,
            aim9_count: 0,
            flares: 0,
        };
        let order = pilot.step(&me.state, &sit, ground, dt_s);
        self.inputs = order.controls;
        self.master_arm = true;
        self.pending_fire_gun = order.weapons.fire_gun;
    }

    /// Drives live weapon inputs during `--combat-demo` (real gun burst, real AIM-9 launch & kill, flares).
    pub fn drive_combat_demo_frame(&mut self, frame: u64) {
        self.inputs.throttle = 0.92;
        self.pending_fire_gun = (2..=55).contains(&frame);
        if frame == 4 {
            self.pending_fire_missile = true;
        }
        if frame == 10 || frame == 18 {
            self.pending_deploy_flare = true;
        }
        if frame == 24 {
            self.hud_mode = HudMode::Aim9;
        }
    }

    /// Starts a Lua mission from `entry`, rebuilding the combat world and Lua VM.
    pub fn start_mission(
        &mut self,
        idx: usize,
        entry: &MissionEntry,
        terrain: &Terrain,
    ) -> Result<(), ScriptError> {
        let runway_pos = terrain
            .desc
            .airfields
            .first()
            .map_or(DVec3::new(9840.0, 1123.4, 7680.0), |af| {
                DVec3::new(af.center_x_m, af.elevation_m, af.center_z_m)
            });
        let mut rt = MissionRuntime::load(entry.desc.clone(), &entry.dir, runway_pos)?;
        let spec = self.world.spec.clone();
        self.world = rt.build_world(spec, terrain);
        self.equip();
        let on_runway = matches!(entry.desc.player_start, sortie_script::PlayerStart::Runway);
        self.inputs = ControlInputs {
            throttle: if on_runway { 0.0 } else { 0.78 },
            gear_down: on_runway,
            fbw_mode: self.inputs.fbw_mode,
            ..ControlInputs::default()
        };
        self.locked_target_id = None;
        self.hud_mode = HudMode::Nav;
        self.master_arm = true;
        self.effects.clear();
        self.mission_eval_accum_s = 0.0;
        let _ = rt.evaluate(&self.world)?;
        self.mission = Some(rt);
        self.active_mission_idx = Some(idx);
        self.snap_camera();
        Ok(())
    }

    /// Leaves any active Lua mission and returns to airborne free flight.
    pub fn start_free_flight(&mut self, terrain: &Terrain) {
        self.mission = None;
        self.active_mission_idx = None;
        self.reset_airborne(terrain);
    }

    /// Returns the active mission's latest update, if a Lua mission is running.
    pub fn mission_update(&self) -> Option<&MissionUpdate> {
        self.mission.as_ref().map(|m| &m.latest)
    }

    /// Returns the active mission's title, if any.
    pub fn mission_title(&self) -> Option<&str> {
        self.mission.as_ref().map(|m| m.desc.title.as_str())
    }

    /// Returns the active mission's outcome (`Active` in free flight).
    pub fn mission_outcome(&self) -> MissionOutcome {
        self.mission
            .as_ref()
            .map_or(MissionOutcome::Active, |m| m.latest.outcome)
    }

    /// Builds per-frame audio telemetry from the latest simulation state and events.
    pub fn audio_frame(&self, paused: bool) -> AudioFrameInput {
        let player = self.world.player();
        let st = &player.state;
        let in_cockpit = matches!(self.camera.mode, CameraMode::Cockpit | CameraMode::Padlock);
        let warning_active = player.damage.on_fire
            || !st.engine.running
            || st.engine.health < 0.35
            || (st.alpha_rad.to_degrees() > 21.0 && !st.gear.weight_on_wheels)
            || st.fuel_kg < self.world.spec.mass.max_internal_fuel_kg * 0.15;
        let seeker_mode = match self.seeker_tone {
            SeekerTone::Silent => SeekerAudioMode::Silent,
            SeekerTone::Growl => SeekerAudioMode::Growl,
            SeekerTone::Lock => SeekerAudioMode::Lock,
        };
        AudioFrameInput {
            paused,
            in_cockpit,
            rpm_frac: st.engine.n2 as f32,
            engine_running: st.engine.running,
            afterburner: st.engine.afterburner as f32,
            cas_mps: st.cas_mps as f32,
            firing_gun: self.frame_events.player_gun_fired,
            seeker_mode,
            warning_active,
            trigger_missile: self.frame_events.player_missile_launched,
            trigger_flare: self.frame_events.player_flare_deployed,
            trigger_explosion: !self.frame_events.explosions.is_empty(),
        }
    }

    /// Resets the session to the map's airborne start.
    pub fn reset_airborne(&mut self, terrain: &Terrain) {
        let spec = self.world.spec.clone();
        let st = spawn_airborne(&spec, terrain);
        self.world = CombatWorld::new(spec, st, 0x5047_16C0);
        self.equip();
        self.inputs = ControlInputs {
            throttle: 0.78,
            gear_down: false,
            fbw_mode: self.inputs.fbw_mode,
            ..ControlInputs::default()
        };
        self.locked_target_id = None;
        self.effects.clear();
        self.snap_camera();
    }

    /// Resets the session to the map's runway.
    pub fn reset_runway(&mut self, terrain: &Terrain) {
        let spec = self.world.spec.clone();
        let st = spawn_on_airfield(&spec, terrain);
        self.world = CombatWorld::new(spec, st, 0x5047_16C0);
        self.equip();
        self.inputs = ControlInputs {
            throttle: 0.0,
            gear_down: true,
            fbw_mode: self.inputs.fbw_mode,
            ..ControlInputs::default()
        };
        self.locked_target_id = None;
        self.effects.clear();
        self.snap_camera();
    }

    /// Cycles locked target strictly across aircraft currently detected on the player's radar.
    pub fn cycle_target(&mut self, terrain: &Terrain) {
        let ground = |x: f64, z: f64| terrain.height_at(x, z);
        let detected_ids: Vec<u32> = self
            .world
            .player_radar_contacts(self.locked_target_id, &ground)
            .into_iter()
            .map(|c| c.id)
            .collect();
        if detected_ids.is_empty() {
            self.locked_target_id = None;
            return;
        }
        let next_idx = self
            .locked_target_id
            .and_then(|cur| detected_ids.iter().position(|&id| id == cur))
            .map_or(0, |i| (i + 1) % detected_ids.len());
        self.locked_target_id = Some(detected_ids[next_idx]);
    }

    fn snap_camera(&mut self) {
        self.body = Body::new(self.inputs.gear_down);
        self.camera.snap_to_jet(self.player_forward());
        self.steering.reset();
    }

    fn player_forward(&self) -> DVec3 {
        let (_, _, fwd) = frames::sim_quat_to_render_basis(self.world.player().state.att);
        DVec3::from(fwd.map(f64::from))
    }

    /// Starts the free camera just off the jet's rear quarter, looking at it.
    pub fn place_free_camera(&self, free_cam: &mut FreeCamera) {
        let jet = self.world.player().state.render_pos_m();
        let fwd = self.player_forward();
        let right = fwd.cross(DVec3::Y).normalize_or(DVec3::X);
        free_cam.look_from(jet - fwd * 22.0 + right * 16.0 + DVec3::Y * 6.0, jet);
    }

    /// Applies an evaluated [`ActionFrame`] to continuous flight and combat inputs.
    pub fn apply_action_frame(&mut self, frame: &ActionFrame, terrain: &Terrain) {
        apply_flight_axes(frame, &mut self.inputs);
        self.pending_fire_gun = frame.is_held(ButtonAction::FireGun);
        if frame.just_pressed(ButtonAction::FireMissile) {
            self.pending_fire_missile = true;
        }
        if frame.just_pressed(ButtonAction::DeployFlare) {
            self.pending_deploy_flare = true;
        }
        if frame.just_pressed(ButtonAction::CycleTarget) {
            self.cycle_target(terrain);
        }
    }

    /// Gives the mouse to steering, unless free look or the view has it.
    pub fn take_mouse(&mut self, frame: &ActionFrame, dt_s: f64) {
        let own = self.world.player();
        let flies = matches!(
            self.camera.mode,
            CameraMode::Cockpit | CameraMode::Chase | CameraMode::Padlock
        );
        let may_steer = flies
            && !self.camera.free_look_on()
            && self.demo_pilot.is_none()
            && own.is_alive()
            && !own.state.gear.crashed;
        let nose = own.state.att * DVec3::X;
        self.steering
            .take(frame, may_steer, nose, self.camera.rad_per_px(), dt_s);
    }

    /// Advances the fixed-timestep 120 Hz combat simulation and particle effects.
    pub fn step_sim(&mut self, terrain: &Terrain, frame_dt_s: f64) {
        let clamped_dt = frame_dt_s.min(0.1);
        self.time_s += clamped_dt as f32;
        self.sky_elapsed_s += clamped_dt * self.sun_rate;
        self.accumulator_s = (self.accumulator_s + clamped_dt).min(0.1);
        let ground = |x: f64, z: f64| terrain.height_at(x, z);
        self.fly_demo(&ground, clamped_dt);

        // Clear dead locked target automatically.
        if let Some(tid) = self.locked_target_id
            && !self.world.aircraft_by_id(tid).is_some_and(|a| a.is_alive())
        {
            self.locked_target_id = None;
        }

        let mut merged = CombatTickEvents::default();
        let mut steps = 0;
        while self.accumulator_s >= SIM_DT_S && steps < 12 {
            let cmds = PlayerCombatCommands {
                master_arm: self.master_arm,
                fire_gun: self.pending_fire_gun,
                fire_missile: std::mem::take(&mut self.pending_fire_missile),
                deploy_flare: std::mem::take(&mut self.pending_deploy_flare),
                locked_target_id: self.locked_target_id,
            };
            self.steering.fly(
                &self.world.spec,
                &self.world.player().state,
                &mut self.inputs,
            );
            let ev = self.world.step_tick(&self.inputs, &cmds, &ground, SIM_DT_S);
            merged.player_gun_fired |= ev.player_gun_fired;
            merged.player_missile_launched |= ev.player_missile_launched;
            merged.player_flare_deployed |= ev.player_flare_deployed;
            merged.gun_hits.extend(ev.gun_hits);
            merged.missile_detonations.extend(ev.missile_detonations);
            merged.explosions.extend(ev.explosions);

            self.accumulator_s -= SIM_DT_S;
            steps += 1;
        }
        self.frame_events = merged;
        self.sync_stores();
        self.effects
            .update(&self.world, self.blend(), clamped_dt as f32);
        for ac in &self.world.aircraft {
            let st = &ac.state;
            self.wheels.entry(ac.id).or_default().step(
                st.gear.weight_on_wheels,
                st.vel_ned_mps.dot(st.att * DVec3::X),
                clamped_dt,
            );
        }

        for ac in self.world.aircraft.iter().filter(|a| !a.is_player) {
            let enemy = self
                .world
                .aircraft
                .iter()
                .filter(|a| a.friendly != ac.friendly && a.is_alive())
                .map(|a| ac.state.att.conjugate() * (a.state.pos_ned_m - ac.state.pos_ned_m))
                .min_by(|a, b| a.length().total_cmp(&b.length()));
            self.glances
                .entry(ac.id)
                .or_default()
                .step(enemy, clamped_dt as f32);
        }

        if let Some(rt) = &mut self.mission {
            self.mission_eval_accum_s += clamped_dt;
            if self.mission_eval_accum_s >= 0.1 {
                self.mission_eval_accum_s = 0.0;
                if let Err(e) = rt.evaluate(&self.world) {
                    tracing::error!("Lua mission evaluation failed: {e}");
                }
            }
        }
    }

    /// Marks of mouse steering on the screen; `circle` and `nose` are
    /// directions in the world.
    fn hud_steering(
        &self,
        pose: &CameraPose,
        aspect: f32,
        circle: Option<DVec3>,
        nose: DVec3,
    ) -> Option<HudSteering> {
        let uv = |dir: DVec3| {
            project_world_to_uv(
                &pose.basis,
                pose.pos_m,
                pose.vertical_fov_rad,
                aspect,
                pose.pos_m + dir * 1000.0,
            )
        };
        if let Some([right, pull]) = self.steering.stick() {
            return Some(HudSteering::Stick { right, pull });
        }
        let (u, v, in_front) = uv(circle?)?;
        Some(HudSteering::Circle {
            uv: [u, v],
            in_front,
            nose_uv: uv(nose).filter(|n| n.2).map(|n| [n.0, n.1]),
        })
    }

    /// The jets on the apron, on their wheels, near enough to matter.
    fn parked_instances(&self, cam_pos: DVec3) -> Vec<AircraftInstance> {
        let spec = &self.world.spec;
        // Struts pressed a little; the shadow comes with the scenery.
        const SQUAT_M: f64 = 0.06;
        let height_m = spec.gear.main_l.contact_body_m[2] - SQUAT_M;
        let mut out = Vec::new();
        for (k, jet) in self.parked.iter().enumerate() {
            let rel = (jet.ground_m + DVec3::Y * height_m - cam_pos).as_vec3();
            let distance_m = rel.length();
            if distance_m > self.parked_range_m {
                continue;
            }
            let lod = if distance_m < self.parked_detail_m {
                1
            } else if distance_m < 900.0 {
                2
            } else {
                3
            };
            let att = frames::quat_from_euler_ned(jet.heading_rad, 0.0, 0.0);
            out.push(AircraftInstance {
                position_rel_m: rel,
                rotation: frames::sim_quat_to_render_gltf(att),
                anim: AircraftAnim {
                    gear_nose_deploy: 1.0,
                    gear_main_l_deploy: 1.0,
                    gear_main_r_deploy: 1.0,
                    gear_nose_compress_m: SQUAT_M as f32,
                    gear_main_l_compress_m: SQUAT_M as f32,
                    gear_main_r_compress_m: SQUAT_M as f32,
                    nozzle_open: 0.7,
                    canopy_open: if k % 3 == 1 { 1.0 } else { 0.0 },
                    lights_off: true,
                    // Each carries a different loadout.
                    loadout: (k % self.stores_spec.loadouts.len().max(1)) as u8 + 1,
                    ..AircraftAnim::default()
                },
                forced_lod: Some(lod),
                agl_m: None,
            });
        }
        out
    }

    /// Where between the last two ticks this frame falls.
    fn blend(&self) -> Blend {
        Blend::from_remainder(self.accumulator_s)
    }

    /// Extracts a render-ready [`Scene`] snapshot for the active camera mode.
    pub fn build_scene(
        &mut self,
        terrain: &Terrain,
        free_cam: &FreeCamera,
        width: u32,
        height: u32,
        dt_s: f64,
    ) -> Scene {
        let aspect = width as f32 / height.max(1) as f32;
        let sun_dir = self.sun_dir();
        let palette = sky_palette(terrain, self.haze);

        let blend = self.blend();
        let player = self.world.player();
        let p_state = blend.aircraft(player);
        let (hdg_rad, pitch_rad, roll_rad) = p_state.euler_rad();

        let jet_pos = p_state.render_pos_m();
        let jet_vel_render = frames::ned_to_render_vec(p_state.vel_ned_mps);
        let jet_rot = frames::sim_quat_to_render_gltf(p_state.att);
        let jet_basis = frames::sim_quat_to_render_basis(p_state.att);
        let anim = to_render_anim(&p_state.animation_state(&self.world.spec), 0.0, 0);

        let ground = |x: f64, z: f64| terrain.height_at(x, z);
        self.note = self.note.map(|(n, s)| (n, s - dt_s)).filter(|n| n.1 > 0.0);
        self.camera.react(p_state.tas_mps, dt_s);
        let firing = self.pending_fire_gun && self.master_arm;
        self.body.step(
            p_state.nz_g as f32,
            firing,
            self.inputs.gear_down,
            dt_s as f32,
        );
        // Outside views too: they show the pilot's head turning.
        let own = Own {
            state: &p_state,
            eye_m: jet_pos + (jet_rot * self.eye_point_local).as_dvec3(),
            axes: jet_basis,
        };
        let sight = scan::sight(
            &self.world,
            blend,
            &own,
            self.locked_target_id,
            self.hud_mode,
            terrain,
        );
        let touchdown_mps = if p_state.gear.weight_on_wheels {
            self.last_climb_mps.take().map_or(0.0, |c| (-c).max(0.0))
        } else {
            self.last_climb_mps = Some(p_state.climb_rate_mps());
            0.0
        };
        let circle = self.steering.circle().map(frames::ned_to_render_vec);
        self.camera.steer_to = self
            .steering
            .view_to()
            .map(|v| frames::ned_to_render_vec(v).as_vec3());
        self.camera
            .look(&sight, &scan::motion(&p_state, touchdown_mps), dt_s);
        let pose = self.camera.evaluate(
            jet_pos,
            jet_vel_render,
            jet_rot,
            jet_basis,
            self.eye_point_local,
            &ground,
            dt_s,
        );

        let mission_wp = self.mission.as_ref().and_then(|rt| {
            let idx = rt.latest.active_waypoint?;
            let wp = rt.desc.waypoints.get(idx)?;
            let pos = DVec3::new(wp.render_x_m, wp.altitude_m, wp.render_z_m);
            let rel = pos - pose.pos_m;
            let dist = rel.length() as f32;
            let bearing = (rel.x.atan2(-rel.z))
                .rem_euclid(std::f64::consts::TAU)
                .to_degrees() as f32;
            let label: &'static str = match wp.label.as_str() {
                "GATE 1" => "GATE1",
                "CAP 1" => "CAP 1",
                "RWY34" => "RWY34",
                _ => "STPT",
            };
            Some(HudSteerpoint {
                screen_uv: project_world_to_uv(
                    &pose.basis,
                    pose.pos_m,
                    pose.vertical_fov_rad,
                    aspect,
                    pos,
                )
                .filter(|&(_, _, in_front)| in_front)
                .map(|(u, v, _)| [u, v]),
                bearing_deg: bearing,
                distance_m: dist,
                label,
            })
        });

        let steerpoint = mission_wp.or_else(|| {
            terrain.desc.airfields.first().map(|af| {
                let af_pos = DVec3::new(af.center_x_m, af.elevation_m + 5.0, af.center_z_m);
                let rel = af_pos - pose.pos_m;
                let dist = rel.length() as f32;
                let bearing = (rel.x.atan2(-rel.z))
                    .rem_euclid(std::f64::consts::TAU)
                    .to_degrees() as f32;
                HudSteerpoint {
                    screen_uv: project_world_to_uv(
                        &pose.basis,
                        pose.pos_m,
                        pose.vertical_fov_rad,
                        aspect,
                        af_pos,
                    )
                    .filter(|&(_, _, in_front)| in_front)
                    .map(|(u, v, _)| [u, v]),
                    bearing_deg: bearing,
                    distance_m: dist,
                    label: "RWY34",
                }
            })
        });

        // Live radar contacts (real aircraft in forward cone with terrain LOS), RWR and AIM-9 seeker.
        let radar_sim = self
            .world
            .player_radar_contacts(self.locked_target_id, &ground);
        // Drop radar lock honestly when the target leaves the radar picture or drops behind terrain.
        if let Some(tid) = self.locked_target_id
            && !radar_sim.iter().any(|c| c.id == tid)
        {
            self.locked_target_id = None;
        }
        let mut contacts = [None; MAX_CONTACTS];
        for (slot, c) in contacts.iter_mut().zip(radar_sim.iter()) {
            *slot = Some(RadarContact {
                azimuth_rad: c.azimuth_rad as f32,
                elevation_rad: c.elevation_rad as f32,
                range_m: c.range_m as f32,
                closure_mps: c.closure_mps as f32,
                locked: c.locked,
                friendly: c.friendly,
            });
        }

        let rwr_sim = self.world.player_rwr_threats(&ground);
        let mut threats = [None; MAX_THREATS];
        for (slot, th) in threats.iter_mut().zip(rwr_sim.iter()) {
            *slot = Some(RwrThreat {
                azimuth_rad: th.azimuth_rad as f32,
                strength: th.strength as f32,
                level: match th.level {
                    0 => ThreatLevel::Search,
                    1 => ThreatLevel::Track,
                    _ => ThreatLevel::Launch,
                },
            });
        }

        let seeker = self
            .world
            .player_seeker(self.locked_target_id, self.master_arm, &ground);
        self.seeker_tone = if self.hud_mode == HudMode::Aim9 {
            seeker.tone
        } else {
            SeekerTone::Silent
        };

        // Locked target HUD TD box + ballistic gun lead pipper.
        let hud_target = self
            .locked_target_id
            .and_then(|id| self.world.aircraft_by_id(id))
            .filter(|a| a.is_alive())
            .map(|tgt| {
                let tgt_state = blend.aircraft(tgt);
                let tgt_render = tgt_state.render_pos_m();
                let (u, v, in_front) = project_world_to_uv(
                    &pose.basis,
                    pose.pos_m,
                    pose.vertical_fov_rad,
                    aspect,
                    tgt_render,
                )
                .unwrap_or((0.5, 0.5, false));
                let rel_ned = tgt_state.pos_ned_m - p_state.pos_ned_m;
                let range_m = rel_ned.length().max(1.0);
                let closure_mps =
                    -(tgt_state.vel_ned_mps - p_state.vel_ned_mps).dot(rel_ned / range_m);
                let nose_ned = (p_state.att * DVec3::X).normalize();
                let off_bore_deg = nose_ned
                    .dot(rel_ned / range_m)
                    .clamp(-1.0, 1.0)
                    .acos()
                    .to_degrees();
                let gun_pipper_uv = compute_gun_lead_ned(
                    p_state.pos_ned_m,
                    p_state.vel_ned_mps,
                    tgt_state.pos_ned_m,
                    tgt_state.vel_ned_mps,
                    self.world.gun_spec.muzzle_velocity_mps,
                )
                .and_then(|(aim_ned, _)| {
                    project_world_to_uv(
                        &pose.basis,
                        pose.pos_m,
                        pose.vertical_fov_rad,
                        aspect,
                        frames::ned_to_render_pos(aim_ned),
                    )
                })
                .filter(|&(_, _, front)| front)
                .map(|(pu, pv, _)| [pu, pv]);

                HudTargetCue {
                    screen_u: u,
                    screen_v: v,
                    in_front,
                    range_m: range_m as f32,
                    closure_mps: closure_mps as f32,
                    off_boresight_deg: off_bore_deg as f32,
                    gun_pipper_uv,
                    friendly: tgt.friendly,
                }
            });

        let nose = DVec3::from(jet_basis.2.map(f64::from));
        let aim9_cue = HudAim9Cue {
            seeker_az_rad: seeker.seeker_az_rad as f32,
            seeker_el_rad: seeker.seeker_el_rad as f32,
            locked: seeker.locked_target_id.is_some(),
            in_shoot_zone: seeker.in_shoot_zone,
            r_max_m: seeker.dlz.r_max_m as f32,
            r_ne_m: seeker.dlz.r_ne_m as f32,
            r_min_m: seeker.dlz.r_min_m as f32,
        };

        let hud = HudState {
            heading_deg: hdg_rad.to_degrees() as f32,
            pitch_rad: pitch_rad as f32,
            roll_rad: roll_rad as f32,
            // Standing still, only the wind has a direction.
            alpha_rad: if p_state.gear.weight_on_wheels && p_state.tas_mps < 20.0 {
                0.0
            } else {
                p_state.alpha_rad as f32
            },
            beta_rad: p_state.beta_rad as f32,
            cas_kt: (p_state.cas_mps * 1.943844) as f32,
            mach: p_state.mach as f32,
            altitude_m: p_state.altitude_m() as f32,
            agl_m: p_state.agl_m as f32,
            climb_mps: p_state.climb_rate_mps() as f32,
            nz_g: p_state.nz_g as f32,
            throttle: self.inputs.throttle as f32,
            afterburner: p_state.engine.afterburner as f32,
            fuel_kg: p_state.fuel_kg as f32,
            gear_deploy: p_state.gear.deploy as f32,
            airbrake: p_state.fbw.surfaces.airbrake_frac as f32,
            fbw_normal: self.inputs.fbw_mode == FbwMode::Normal,
            crashed: p_state.gear.crashed || player.damage.destroyed,
            vertical_fov_rad: pose.vertical_fov_rad,
            camera_label: pose.label,
            show_symbology: !matches!(self.camera.mode, CameraMode::Flyby | CameraMode::FreeFly),
            show_help: self.show_help,
            mode: self.hud_mode,
            master_arm: self.master_arm,
            gun_rounds: player.gun.rounds_left,
            aim9_count: player.aim9_count,
            flares: player.flares_left,
            target: hud_target,
            steerpoint,
            aim9: aim9_cue,
            gaze: self.camera.mode.is_cockpit().then(|| HudGaze {
                off_nose_rad: self.camera.head.off_nose_rad(),
                yaw_rad: self.camera.head.yaw_rad(),
                label: self.camera.focus.map_or("", |f| f.kind.label()),
                note: self.note.map_or("", |n| n.0),
            }),
            steering: self.hud_steering(&pose, aspect, circle, nose),
            ..HudState::default()
        };

        // Build complete WarningLamps & AvionicsState from real simulation state.
        let engine_fire = player.damage.on_fire;
        let engine_fail = !p_state.engine.running || p_state.engine.health < 0.35;
        let fuel_low = p_state.fuel_kg < self.world.spec.mass.max_internal_fuel_kg * 0.15;
        let flcs_fault = self.inputs.fbw_mode == FbwMode::Direct || player.damage.flcs_degraded;
        let stall = p_state.alpha_rad.to_degrees() > 21.0 && !p_state.gear.weight_on_wheels;
        let master_caution = engine_fire
            || engine_fail
            || fuel_low
            || flcs_fault
            || stall
            || rwr_sim.iter().any(|t| t.level >= 2);
        let avionics = AvionicsState {
            engine: EngineReadout {
                rpm_frac: p_state.engine.n2 as f32,
                egt_c: p_state.engine.egt_c as f32,
                nozzle_open: p_state.engine.nozzle_open as f32,
                fuel_flow_kg_s: p_state.engine.fuel_flow_kg_s as f32,
                running: p_state.engine.running,
            },
            contacts,
            threats,
            stores: StoresReadout {
                master_arm: self.master_arm,
                selected: match self.hud_mode {
                    HudMode::Nav => SelectedWeapon::None,
                    HudMode::Gun => SelectedWeapon::Gun,
                    HudMode::Aim9 => SelectedWeapon::Aim9,
                },
                gun_rounds: player.gun.rounds_left,
                aim9_count: player.aim9_count,
                aim9_carried: player.aim9_carried,
                seeker_lock: seeker.locked_target_id.is_some(),
                flares: player.flares_left,
                chaff: player.chaff_left,
            },
            lamps: WarningLamps {
                master_caution,
                engine_fire,
                engine_fail,
                fuel_low,
                flcs_fault,
                stall,
            },
            elapsed_s: self.world.sim_time_s as f32,
        };

        // Helper collecting all visible external aircraft instances (skipping player in cockpit views).
        let collect_aircraft = |cam_pos: DVec3, include_player: bool| -> Vec<AircraftInstance> {
            let mut list = Vec::with_capacity(self.world.aircraft.len());
            for ac in &self.world.aircraft {
                if ac.is_player && !include_player {
                    continue;
                }
                if ac.damage.destroyed && ac.destroyed_age_s > 6.0 {
                    continue;
                }
                let drawn = blend.aircraft(ac);
                let pos = drawn.render_pos_m();
                let rel = (pos - cam_pos).as_vec3();
                if rel.length() > 35_000.0 {
                    continue;
                }
                let tips_empty = if ac.is_player {
                    self.stores.wingtips_empty()
                } else {
                    AIM9_PER_JET.saturating_sub(ac.aim9_count)
                };
                let mut anim = to_render_anim(
                    &ac.state.animation_state(&self.world.spec),
                    self.wheels.get(&ac.id).map_or(0.0, |w| w.travel_m) as f32,
                    tips_empty,
                );
                let glance = self.glances.get(&ac.id).copied().unwrap_or_default();
                (anim.head_yaw_rad, anim.head_pitch_rad) = (glance.yaw_rad, glance.pitch_rad);
                if ac.is_player {
                    let head = &self.camera.head;
                    (anim.head_yaw_rad, anim.head_pitch_rad) = (head.yaw_rad(), head.pitch_rad());
                    anim.loadout = self.loadout as u8 + 1;
                    anim.stores_gone = self.stores.gone_mask();
                } else if !self.stores_spec.pair_in_model {
                    // The first loadout is the bare pair of AIM-9Ms.
                    anim.loadout = 1;
                    anim.stores_gone = (1 << tips_empty) - 1;
                }
                list.push(AircraftInstance {
                    position_rel_m: rel,
                    rotation: frames::sim_quat_to_render_gltf(drawn.att),
                    anim,
                    forced_lod: None,
                    agl_m: Some(ac.state.agl_m as f32),
                });
            }
            list.extend(self.parked_instances(cam_pos));
            list
        };

        if self.camera.mode == CameraMode::FreeFly {
            let mut sc = free_cam.scene(width, height);
            sc.view.sun_dir = sun_dir;
            sc.palette = palette;
            sc.aircraft = collect_aircraft(sc.camera_pos_m, true);
            sc.effects = self
                .effects
                .build_effect_scene(&self.world, blend, sc.camera_pos_m);
            sc.hud = Some(hud);
            sc.time_s = self.time_s;
            return sc;
        }

        let effects = self
            .effects
            .build_effect_scene(&self.world, blend, pose.pos_m);
        if pose.draw_cockpit {
            Scene {
                view: SkyView {
                    camera: pose.basis,
                    vertical_fov_rad: pose.vertical_fov_rad,
                    aspect,
                    camera_altitude_m: pose.pos_m.y as f32,
                    sun_dir,
                },
                camera_pos_m: pose.pos_m,
                palette,
                show_terrain: true,
                test_mesh: None,
                aircraft: collect_aircraft(pose.pos_m, false),
                cockpit: Some(CockpitInstance {
                    rotation: jet_rot,
                    head_offset_m: pose.head_offset_m,
                    g_effect: if self.g_vision {
                        p_state.pilot_g_effect as f32
                    } else {
                        0.0
                    },
                    controls: CockpitControls {
                        stick_pitch: self.inputs.pitch as f32,
                        stick_roll: self.inputs.roll as f32,
                        yaw: self.inputs.yaw as f32,
                        throttle: self.inputs.throttle as f32,
                        canopy_open: anim.canopy_open,
                        gear_lever_down: self.body.lever_down(),
                    },
                    hud,
                    avionics,
                    pilot: self.show_body.then(|| {
                        let head = &self.camera.head;
                        self.body.pose(head.torso_yaw_rad(), head.body_push_m())
                    }),
                }),
                hud: None,
                effects,
                ui_overlay: None,
                studio: None,
                time_s: self.time_s,
            }
        } else {
            Scene {
                view: SkyView {
                    camera: pose.basis,
                    vertical_fov_rad: pose.vertical_fov_rad,
                    aspect,
                    camera_altitude_m: pose.pos_m.y as f32,
                    sun_dir,
                },
                camera_pos_m: pose.pos_m,
                palette,
                show_terrain: true,
                test_mesh: None,
                aircraft: collect_aircraft(pose.pos_m, true),
                cockpit: None,
                hud: Some(hud),
                effects,
                ui_overlay: None,
                studio: None,
                time_s: self.time_s,
            }
        }
    }
}

/// AIM-9 missiles a jet starts with, one per wingtip rail.
const AIM9_PER_JET: u8 = 2;

/// Where the pilot of another jet looks, for drawing only.
#[derive(Debug, Clone, Copy, Default)]
struct Glance {
    yaw_rad: f32,
    pitch_rad: f32,
}

impl Glance {
    /// Farther enemies are not watched, metres.
    const RANGE_M: f64 = 6000.0;
    /// ESTIMATED: quickness of the turn, 1/s, and its top speed, rad/s.
    const PER_S: f32 = 5.0;
    const TOP_RAD_S: f32 = 4.0;

    /// Turns towards `enemy`, in body axes (forward, right, down), or ahead.
    fn step(&mut self, enemy: Option<DVec3>, dt_s: f32) {
        let (yaw, pitch) = enemy
            .filter(|e| e.length() < Self::RANGE_M)
            .map_or((0.0, 0.0), |e| {
                (e.y.atan2(e.x) as f32, (-e.z).atan2(e.x.hypot(e.y)) as f32)
            });
        let most = Self::TOP_RAD_S * dt_s;
        let ease = 1.0 - (-dt_s * Self::PER_S).exp();
        self.yaw_rad += ((yaw - self.yaw_rad) * ease).clamp(-most, most);
        self.pitch_rad += ((pitch - self.pitch_rad) * ease).clamp(-most, most);
    }
}

/// How far an aircraft's wheels have rolled. The simulation has no wheel
/// inertia, so the spin after take-off is a drawing effect.
#[derive(Debug, Clone, Copy, Default)]
struct WheelRoll {
    travel_m: f64,
    speed_mps: f64,
}

impl WheelRoll {
    /// Time constant of the spin-down in the air, seconds.
    const SPIN_DOWN_S: f64 = 2.5;
    /// Travel wraps here so it stays exact as `f32`.
    const WRAP_M: f64 = 10_000.0;

    fn step(&mut self, on_ground: bool, forward_mps: f64, dt_s: f64) {
        if on_ground {
            self.speed_mps = forward_mps;
        } else {
            self.speed_mps *= (-dt_s / Self::SPIN_DOWN_S).exp();
        }
        self.travel_m = (self.travel_m + self.speed_mps * dt_s) % Self::WRAP_M;
    }
}

/// Colours of the air over a map; `haze` is against what is usual there.
pub fn sky_palette(terrain: &Terrain, haze: f32) -> SkyPalette {
    let mut palette = match terrain.desc.sky {
        SkyPreset::Temperate => SkyPalette::temperate(),
        SkyPreset::HighDesert => SkyPalette::sierra(),
    };
    palette.haze_density_per_m *= haze;
    palette
}

/// Converts simulation animation angles into renderer animation values, with
/// the wheels' rolled distance and the number of missiles fired.
pub fn to_render_anim(
    a: &AircraftAnimationState,
    wheel_travel_m: f32,
    missiles_fired: u8,
) -> AircraftAnim {
    AircraftAnim {
        wheel_travel_m,
        missiles_fired,
        flaperon_l_rad: a.flaperon_l_rad,
        flaperon_r_rad: a.flaperon_r_rad,
        lef_l_rad: a.lef_l_rad,
        lef_r_rad: a.lef_r_rad,
        stabilator_l_rad: a.stabilator_l_rad,
        stabilator_r_rad: a.stabilator_r_rad,
        rudder_rad: a.rudder_rad,
        airbrake_l_rad: a.airbrake_l_rad,
        airbrake_r_rad: a.airbrake_r_rad,
        gear_nose_deploy: a.gear_nose_deploy,
        gear_nose_steer_rad: a.gear_nose_steer_rad,
        gear_nose_compress_m: a.gear_nose_compress_m,
        gear_main_l_deploy: a.gear_main_l_deploy,
        gear_main_l_compress_m: a.gear_main_l_compress_m,
        gear_main_r_deploy: a.gear_main_r_deploy,
        gear_main_r_compress_m: a.gear_main_r_compress_m,
        canopy_open: a.canopy_open,
        nozzle_open: a.nozzle_open,
        afterburner_plume: a.afterburner_plume,
        tailhook_deploy: a.tailhook_deploy,
        ..AircraftAnim::default()
    }
}

/// Projects a render-world point into normalized screen `(u, v, in_front)`.
pub fn project_world_to_uv(
    basis: &sortie_render::camera::CameraBasis,
    cam_pos: DVec3,
    vertical_fov_rad: f32,
    aspect: f32,
    world_pos: DVec3,
) -> Option<(f32, f32, bool)> {
    let rel = (world_pos - cam_pos).as_vec3();
    let x_cam = rel.dot(Vec3::from(basis.right));
    let y_cam = rel.dot(Vec3::from(basis.up));
    let z_cam = rel.dot(Vec3::from(basis.forward));
    if z_cam.abs() < 1e-4 {
        return None;
    }
    let tan_half_y = (vertical_fov_rad * 0.5).tan().max(1e-4);
    let tan_half_x = tan_half_y * aspect.max(0.1);
    let ndc_x = x_cam / (z_cam.abs() * tan_half_x);
    let ndc_y = y_cam / (z_cam.abs() * tan_half_y);
    let u = ndc_x * 0.5 + 0.5;
    let v = 0.5 - ndc_y * 0.5;
    Some((u, v, z_cam > 0.0))
}

/// Spawns an aircraft in the air at the map's free-flight start.
pub fn spawn_airborne(spec: &AircraftSpec, terrain: &Terrain) -> AircraftState {
    let start = terrain.desc.free_flight;
    let pos_ned = frames::render_to_ned_pos(DVec3::new(start.x_m, start.altitude_m, start.z_m));
    AircraftState::airborne(
        spec,
        pos_ned,
        start.heading_deg.to_radians(),
        start.speed_mps,
        START_FUEL_FRACTION,
        0.78,
    )
}

/// Spawns an F-16C parked near the southern threshold of Sierra Range AFB RWY 34.
pub fn pavements(terrain: &Terrain) -> Vec<Pavement> {
    let hard = |af: &AirfieldDesc| Pavement {
        centre_m: [af.center_x_m, af.center_z_m],
        heading_rad: af.heading_deg.to_radians(),
        half_length_m: 0.5 * af.length_m,
        half_width_m: 0.5 * af.width_m,
    };
    terrain.desc.airfields.iter().map(hard).collect()
}

fn spawn_on_airfield(spec: &AircraftSpec, terrain: &Terrain) -> AircraftState {
    if let Some(af) = terrain.desc.airfields.first() {
        let hdg = af.heading_deg.to_radians();
        let fx = hdg.sin();
        let fz = -hdg.cos();
        let start_x = af.center_x_m - fx * (af.length_m * 0.42);
        let start_z = af.center_z_m - fz * (af.length_m * 0.42);
        AircraftState::on_runway(
            spec,
            start_x,
            start_z,
            af.elevation_m,
            hdg,
            START_FUEL_FRACTION,
        )
    } else {
        spawn_airborne(spec, terrain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn enemy_pilots_turn_smoothly_towards_the_nearest_enemy() {
        let mut g = Glance::default();
        // To the right, above, a little behind.
        let enemy = DVec3::new(-200.0, 900.0, -300.0);
        for _ in 0..180 {
            let was = g.yaw_rad;
            g.step(Some(enemy), 1.0 / 60.0);
            assert!((g.yaw_rad - was).abs() < 0.08);
        }
        assert!((1.6..1.9).contains(&g.yaw_rad) && g.pitch_rad > 0.2);
        for _ in 0..300 {
            g.step(Some(DVec3::X * 9000.0), 1.0 / 60.0);
        }
        assert!(g.yaw_rad.abs() < 0.01);
    }

    /// Largest difference between how far the jet moves in a frame and
    /// speed x time, as a fraction: (latest tick, as drawn).
    fn worst_step_error(refresh_hz: f64) -> (f64, f64) {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let terrain = Terrain::load(&data.join("terrain/vale")).expect("vale terrain");
        let spec = AircraftSpec::load(&data.join("aircraft/f16c/aircraft.ron")).expect("f16c");
        let stores = StoresSpec::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft/f16c/stores.ron"),
        )
        .expect("stores");
        let mut s = FlightSession::new(
            spec,
            stores,
            0,
            &terrain,
            Vec3::ZERO,
            false,
            CameraMode::Chase,
        );
        let positions = |s: &FlightSession| {
            let p = s.world.player();
            [p.state.render_pos_m(), s.blend().aircraft(p).render_pos_m()]
        };
        s.step_sim(&terrain, 0.05);
        let mut last = positions(&s);
        let mut worst = [0.0_f64; 2];
        for k in 0..600 {
            // Frame times wander by 5%, as under a real vertical sync.
            let dt = (1.0 + 0.05 * (f64::from(k) * 2.399).sin()) / refresh_hz;
            s.step_sim(&terrain, dt);
            let now = positions(&s);
            let expected = s.world.player().state.vel_ned_mps.length() * dt;
            for i in 0..2 {
                let error = (now[i].distance(last[i]) / expected - 1.0).abs();
                worst[i] = worst[i].max(error);
            }
            last = now;
        }
        (worst[0], worst[1])
    }

    #[test]
    fn the_jet_moves_evenly_at_any_refresh_rate() {
        for hz in [60.0, 120.0, 144.0] {
            let (tick, drawn) = worst_step_error(hz);
            eprintln!(
                "{hz} fps: worst step error {:.1}% on ticks, {:.3}% as drawn",
                tick * 100.0,
                drawn * 100.0
            );
            assert!(drawn < 0.01, "{hz} fps: {drawn}");
        }
    }
}
