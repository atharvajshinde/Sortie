//! Live playable combat & flight session state, 120 Hz stepping and scene assembly.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{DQuat, DVec3, Vec3};
use sortie_core::ships::{Ship, ShipPlan};
use sortie_core::sky_state::{SkyClock, SkyState};
use sortie_input::{ActionFrame, ButtonAction};
use sortie_net::client::Client;
use sortie_net::transport::Udp;
use sortie_render::airbase::ParkedJet;
use sortie_render::avionics::TestReadout;
use sortie_render::camera::direction;
use sortie_render::hud::{
    GunSightMode, HudBombResult, HudMode, HudSteerpoint, HudStyle, SteerName,
};
use sortie_script::{MissionOutcome, MissionRuntime, MissionUpdate};
use sortie_sim::SIM_DT_S;
use sortie_sim::ai::AiPilot;
use sortie_sim::aircraft::{AircraftState, ControlInputs};
use sortie_sim::bombs::predict_impact;
use sortie_sim::clouds::Clouds;
use sortie_sim::combat::{CombatTickEvents, CombatWorld, PlayerCombatCommands};
use sortie_sim::frames;
use sortie_sim::gear::Pavement;
use sortie_sim::gun::GunTrace;
use sortie_sim::missile::SeekerTone;
use sortie_sim::solids::GroundCover;
use sortie_sim::stores::{StoreKind, StoresSpec};
use sortie_sim::systems::spec::Device;
use sortie_sim::systems::{Failures, Group, Groups, Handling, Helper, Source, Station, Steerpoint};
use sortie_sim::wind::Wind;
use sortie_terrain::Terrain;
use sortie_terrain::landuse::LandUse;

use crate::airflow::Airflow;
use crate::boom::Ears;
use crate::cameras::{CameraMode, CameraRig, FreeCamera};
use crate::cockpit::{Cockpit, Eye};
use crate::drawn::Blend;
use crate::effects_sim::{CombatEffects, Surface};
use crate::film::{Film, Projector, Tick};
use crate::flexing::Flexing;
use crate::input::apply_flight_axes;
use crate::marks::Examiner;
use crate::night_film::NightFilm;
use crate::others_fire::{Din, OthersFire};
use crate::pilot::body::Body;
use crate::pilot::scan;
use crate::ramp::Ramp;
use crate::range::{Range, at_sea, cover_at};
use crate::reel::Reel;
use crate::steering::Steering;
use crate::tap_hold::TapHold;
use crate::thunder::Thunder;
use crate::tour::Tour;
use crate::tremor::{Heard, Tremor};
use crate::wardrobe::Squad;

mod chute_cam;
mod ending;
mod engine_demo;
#[cfg(test)]
mod every_control;
mod moon;
mod panel;
mod procedures;
mod reels;
mod screens;
mod sensors;
mod test_kit;
mod tours;
#[cfg(test)]
mod training_flights;
mod weapons;

use chute_cam::ChuteCam;
use ending::Ending;
pub use ending::page_opacity;
pub use engine_demo::EngineDemo;
pub use panel::DueTask;
use test_kit::TestKit;

mod demos;
mod firing;
mod scene;
mod sound;
mod start;
#[cfg(test)]
mod tests;
pub use demos::CrashDemo;
pub use scene::project_world_to_uv;

/// Throttle at which the pilot of an online jet lets go of the brakes.
const OFF_THE_BRAKES: f64 = 0.1;

/// Live playable F-16C flight and combat session.
pub struct FlightSession {
    /// Hard ground of the map's airfields.
    pavements: Vec<Pavement>,
    /// Its trees and water.
    cover: Arc<dyn GroundCover>,
    /// Ships that sail on its sea.
    traffic: Vec<ShipPlan>,
    /// Deterministic multi-aircraft combat simulation world.
    pub world: CombatWorld,
    /// Player stick/throttle/gear/airbrake control inputs.
    pub inputs: ControlInputs,
    /// Active camera rig (cockpit, chase, flyby, padlock, free-fly).
    pub camera: CameraRig,
    /// Mouse steering.
    pub steering: Steering,
    /// Active HUD weapon mode (`NAV`, `EEGS`, `SRM`, `CCIP`).
    pub hud_mode: HudMode,
    /// Air-to-air gunsight mode (`Lead` or `Lcos`).
    pub gun_sight: GunSightMode,
    /// HUD presentation style (`Tactical` or `Minimal`).
    pub hud_style: HudStyle,
    /// Require an IR seeker lock before launching an AIM-9.
    pub require_missile_lock: bool,
    /// Master Arm switch.
    pub master_arm: bool,
    /// Currently radar/padlock designated target entity id.
    pub locked_target_id: Option<u32>,
    /// Show bottom-right controls legend.
    pub show_help: bool,
    /// Visual smoke/dust/fire/explosion particle trails.
    pub effects: CombatEffects,
    thunder: Thunder,
    /// Nearness of the thunder that arrived in the latest render frame.
    thunder_now: Option<f32>,
    /// Vapour, contrails and dust in the air.
    pub air: Airflow,
    ears: Ears,
    /// Shots and launches of others, on their way to the ears.
    others_fire: OthersFire,
    din: Din,
    /// Shaking of the view with the jet, and what of it is heard.
    tremor: Tremor,
    shaking: Heard,
    /// The camera flies along with the player's jet.
    rides: bool,
    /// Loudness of a sonic boom in this frame, `0..=1`.
    boom: f32,
    /// The player's jet flies ahead of its own sound towards the camera.
    outruns_sound: bool,
    /// How much the air tears at the jet, `0..=1`, for the sound of it.
    rush: f32,
    /// Loss of the engine's loudness on the way to the camera, and change of
    /// its pitch.
    engine_way: (f32, f32),
    /// Most recent seeker audio tone (for audio engine).
    pub seeker_tone: SeekerTone,
    /// Accumulated player combat events from the latest render frame.
    pub frame_events: CombatTickEvents,
    /// Active Lua mission runtime (`None` in free flight).
    pub mission: Option<MissionRuntime>,
    /// The film of this mission, if it has one.
    night_film: Option<NightFilm>,
    /// A flight for the camera (`--reel`).
    pub reel: Option<Reel>,
    /// A tour of the cockpit (`--tour`).
    pub tour: Option<Tour>,
    /// The player wants to see it.
    pub wants_film: bool,
    /// Index of the active mission in the discovered list (for restart).
    pub active_mission_idx: Option<usize>,
    stores_spec: StoresSpec,
    /// Index of the chosen loadout.
    loadout: usize,
    /// What hangs on the player's jet.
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
    /// The day, for its wind and clouds.
    day: SkyState,
    /// Its low clouds at the start of a flight.
    clouds: Clouds,
    /// Haze against what is usual for the map.
    haze: f32,
    /// Seconds of the day since the flight began.
    sky_elapsed_s: f64,
    /// Seconds of the day per second of flight.
    sun_rate: f64,
    /// Rolling wheels per aircraft id, for drawing only.
    wheels: HashMap<u32, WheelRoll>,
    /// Bending of the jets, per aircraft id, for drawing and sound only.
    flexing: HashMap<u32, Flexing>,
    /// Where the pilots of the other jets look, per aircraft id.
    glances: HashMap<u32, Glance>,
    /// Grey-out, blackout and red-out are drawn.
    pub g_vision: bool,
    /// The pilot's own body is drawn in the cockpit.
    pub show_body: bool,
    body: Body,
    /// The last seconds before a crash, and the dark after it.
    pub ending: Ending,
    /// The view of the parachute.
    chute_cam: ChuteCam,
    /// The ejection seat fired in this frame.
    seat_fired: bool,
    /// The parachute after it was.
    chute_fired: bool,
    /// Heading of the outside view since the jet was lost.
    level_since: Option<f64>,
    /// What the crash demo does: its place, and seconds flown.
    crash_demo: Option<(CrashDemo, f64)>,
    engine_demo: Option<engine_demo::Running>,
    /// Short note beside the view, and the seconds it stays.
    pub note: Option<(&'static str, f64)>,
    /// True to render the current status note in amber (warnings / kills).
    pub note_amber: bool,
    /// Remaining duration of the tactical hit-marker flash around the gun cross.
    hit_marker_s: f64,
    /// Climb rate at the last frame in the air, for the bump of a landing.
    last_climb_mps: Option<f64>,
    /// Flies the player's jet in the dogfight demo.
    demo_pilot: Option<AiPilot>,
    /// Bombs that the bombing demo has dropped, while it flies.
    bomb_demo: Option<u8>,
    /// The ship at which they are aimed, if not at the range.
    ship_demo: Option<usize>,
    /// Taxi line, lamp, ground crew and switches.
    pub ramp: Ramp,
    pending_fire_gun: bool,
    pending_fire_missile: bool,
    pending_fire_aim120: bool,
    pending_deploy_flare: bool,
    /// The worst that the warning receiver heard before, and whether it hears
    /// worse now.
    threat_before: u8,
    threat_rose: bool,
    pending_drop_bomb: bool,
    /// Where the computer is to drop the next, NED metres.
    bomb_target: Option<DVec3>,
    /// Recorder, link and seat.
    kit: TestKit,
    /// The second release button was down in the last frame.
    second_was_down: bool,
    /// Rounds the gunsight imagines, for its funnel.
    gun_trace: GunTrace,
    range: Range,
    /// Result of the last bomb and the seconds it stays on the HUD.
    bomb_result: Option<(HudBombResult, f64)>,
    /// The ground on the map of the cockpit.
    ground: screens::Ground,
    /// A server decides what happens; this world follows it.
    online: bool,
    /// Where the player's jet is drawn beside its true place, so that
    /// corrections from the server are not seen as jumps.
    drawn_offset: (DVec3, DQuat),
    /// The player got another jet from the server in this frame.
    pub new_jet: bool,
    /// The brakes hold a jet that the server put on the runway until its
    /// pilot opens the throttle: at idle it would roll into the one in front.
    feet_on_brakes: bool,
    /// Rounds of the player's struck, as the server reports.
    pub server_hit: bool,
    /// The flight so far. Demos and online games are not filmed: more than
    /// the pilot's inputs decides what happens in them.
    film: Option<Film>,
    /// Kinds of jet the renderer has, in its order; the player's is first.
    pub models: Vec<String>,
    /// What the jets wear.
    pub squad: Squad,
    /// A film flies this session instead of the player.
    pub projector: Option<Projector>,
    /// The panel of the player's jet.
    pub cockpit: Cockpit,
    /// The renderer shows cinema mode, so the mouse has to look through its lens.
    pub cinema: bool,
    /// The pilot's eye in the last frame drawn from the cockpit.
    eye: Option<Eye>,
    /// The pointer in the window, as shares of its size.
    pointer_at: Option<[f32; 2]>,
    /// The key that frees the pointer, or takes it back.
    pointer_key: TapHold,
    /// Seconds since the note about a view left turned, and how far the mouse
    /// has moved in vain since then, pixels.
    view_note: (f64, f32),
    /// The pointer was free by itself in the last frame.
    wanted_pointer: bool,
    /// A cold jet is being started, so the checklist is shown.
    checklist: bool,
    /// Seconds to the next step of the automatic start, while it runs.
    auto_start_s: Option<f64>,
    /// Who works the switches of the systems.
    pub handling: Handling,
    /// Groups that a helper at work leaves to the pilot all the same.
    pub own: Groups,
    /// The list that matters now, and for how many seconds.
    trouble: Option<(procedures::Procedure, f64)>,
    /// The jet has been in the air.
    has_flown: bool,
    /// How often parts break by themselves.
    pub failures: Failures,
    helper: Helper,
    /// What the marks of this flight rest on, until its mission is over.
    pub examiner: Examiner,
    /// The game has done a step of a list since the last tick.
    hint: bool,
    /// The pilot has silenced the horn for the wheels, until the next time.
    horn_silent: bool,
}

impl FlightSession {
    /// Whether the player's jet can carry weapons at all.
    pub fn armed(&self) -> bool {
        self.world.airframe.armed()
    }

    /// Canards and nozzles, for the screens of a jet that has them in the
    /// place of radar and weapons.
    fn test_readout(&self, st: &AircraftState) -> Option<TestReadout> {
        if self.armed() {
            return None;
        }
        let deg = |rad: f64| rad.to_degrees() as f32;
        let (e, s) = (&st.engine, &st.fbw.surfaces);
        let vectoring = self.world.airframe.spec.engine.vectoring.as_ref();
        let nozzle = |split: f64| [deg(e.vector_rad + split), deg(e.vector_yaw_rad)];
        Some(TestReadout {
            canards_deg: s.canard_rad.map(deg),
            nozzles_deg: [nozzle(-e.vector_split_rad), nozzle(e.vector_split_rad)],
            nozzle_most_deg: vectoring.map_or(0.0, |v| v.max_deg as f32),
        })
    }

    /// Whether the jet took off with this store.
    fn carries(&self, kind: StoreKind) -> bool {
        self.stores().count(kind) + self.stores().used(kind) > 0
    }

    /// Chooses a loadout; the next start or reset hangs it on the jet.
    pub fn set_loadout(&mut self, index: usize) {
        self.loadout = index;
    }

    /// Puts the flight at the start of the day `sky` describes. `sun_rate` is
    /// how fast the day then passes, 1 being real time.
    pub fn set_sky(&mut self, sky: &SkyState, terrain: &Terrain, sun_rate: f64) {
        self.sky = sky.at(terrain.desc.location);
        self.day = *sky;
        self.clouds = sortie_net::host::clouds(terrain, sky.weather, sky.wind);
        self.world.clouds.clone_from(&self.clouds);
        self.haze = sky.haze as f32;
        self.sky_elapsed_s = 0.0;
        self.sun_rate = sun_rate;
    }

    /// Unit vector towards the sun, Y up.
    fn sun_dir(&self) -> [f32; 3] {
        let sun = self.sky.sun(self.sky_elapsed_s);
        direction(sun.azimuth_rad as f32, sun.elevation_rad as f32)
    }

    /// Gives the sea of this map its ships.
    pub fn set_traffic(&mut self, plans: Vec<ShipPlan>) {
        self.world.ships = Ship::fleet(&plans);
        self.traffic = plans;
    }

    /// The clock by which ships sail and gusts blow, seconds. Online it is
    /// the server's.
    fn clock_s(&self) -> f64 {
        self.world.sim_time_s + self.world.wind_ahead_s
    }

    /// Where the next bomb would land if `st` dropped it now, NED metres.
    fn bomb_impact(&self, st: &AircraftState, ground: &impl Fn(f64, f64) -> f64) -> Option<DVec3> {
        self.predict_bomb(st, ground).map(|p| p.pos_ned_m)
    }

    fn predict_bomb(
        &self,
        st: &AircraftState,
        ground: &impl Fn(f64, f64) -> f64,
    ) -> Option<sortie_sim::bombs::ImpactPoint> {
        let hung = |s: &&sortie_sim::stores::Slot| s.loaded && s.kind == StoreKind::Mk82;
        let slot = self.stores().slots().iter().find(hung)?;
        predict_impact(
            &self.world.bomb_spec,
            slot.pos_body_m,
            st.pos_ned_m,
            st.vel_ned_mps,
            st.att,
            &|p| self.world.known_wind(p, ground),
            ground,
        )
    }

    /// Shows a short HUD status note across all camera views.
    pub fn set_note(&mut self, text: &'static str, seconds: f64, amber: bool) {
        self.note = Some((text, seconds));
        self.note_amber = amber;
    }

    /// Takes the hands off the stick, for when a menu has the keyboard.
    pub fn hands_off(&mut self) {
        self.inputs.eject = false;
        self.ending.hold_eject(false, 0.0);
        self.inputs.pitch = 0.0;
        self.inputs.roll = 0.0;
        self.inputs.yaw = 0.0;
        self.pending_fire_gun = false;
        self.pending_fire_missile = false;
        self.pending_fire_aim120 = false;
        self.pending_deploy_flare = false;
        self.pending_drop_bomb = false;
        self.bomb_target = None;
    }

    /// Whether the player wants the last seconds before a crash.
    pub fn show_ending(&mut self, on: bool) {
        if self.crash_demo.is_none() {
            self.ending.on = on;
        }
    }

    /// The parachute of the player's seat has been fired.
    fn chute_is_out(&self) -> bool {
        (self.world.player().escape).is_some_and(|e| e.chute_age_s().is_some())
    }

    /// The eject key, which has to be held.
    pub fn hold_eject(&mut self, held: bool, dt_s: f64) {
        if self.projector.is_some() {
            return;
        }
        self.inputs.eject = self.ending.hold_eject(held, dt_s);
    }

    /// The jet lies in the water and fills up.
    pub fn is_sinking(&self) -> bool {
        let me = self.world.player();
        let floods = me.state.gear.over_water && me.state.engine.health <= 0.05;
        me.is_manned() && floods && me.state.agl_m < 3.0
    }

    /// The player's jet as it is drawn.
    fn drawn_player(&self, blend: Blend) -> AircraftState {
        let mut s = blend.aircraft(self.world.player());
        s.pos_ned_m += self.drawn_offset.0;
        s.att = (self.drawn_offset.1 * s.att).normalize();
        s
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

    /// True if a round of the player's struck a jet or a target this frame.
    fn player_hit_something(&self) -> bool {
        let me = self.world.player().id;
        let ev = &self.frame_events;
        self.server_hit
            || !ev.target_hits.is_empty()
            || ev.gun_hits.iter().any(|h| h.shooter_id == me)
            || self.ran_into().is_some()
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

        let gun_held = frame.is_held(ButtonAction::FireGun);
        let gun_pressed = frame.just_pressed(ButtonAction::FireGun);
        if !self.armed() {
            self.pending_fire_gun = false;
        } else if gun_held {
            if !self.powers(Device::Stores) {
                self.pending_fire_gun = false;
                if gun_pressed {
                    self.set_note("NO WEAPON POWER", panel::NOTE_S, true);
                }
            } else if !self.master_arm {
                self.pending_fire_gun = false;
                if gun_pressed {
                    self.set_note("MASTER ARM SAFE — PRESS N", panel::NOTE_S, true);
                }
            } else if self.world.player().gun.rounds_left == 0 {
                self.pending_fire_gun = false;
                if gun_pressed {
                    self.set_note("GUN EMPTY", panel::NOTE_S, true);
                }
            } else {
                if self.hud_mode == HudMode::Nav {
                    self.hud_mode = HudMode::Gun;
                }
                self.pending_fire_gun = true;
            }
        } else {
            self.pending_fire_gun = false;
        }

        if frame.just_pressed(ButtonAction::FireMissile) {
            self.fire_selected(terrain);
        }
        if frame.just_pressed(ButtonAction::DeployFlare) {
            self.ask_flares();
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
            && !self.pointer_free()
            && self.demo_pilot.is_none()
            && self.engine_demo.is_none()
            && !self.ramp.drives()
            && own.is_alive()
            && !own.state.gear.crashed;
        let state = own.state;
        self.watch_idle_mouse(frame.mouse_look_px, dt_s);
        let fbw = &self.world.airframe.spec.fbw;
        self.steering.take(frame, may_steer, &state, fbw, dt_s);
    }

    /// Advances the fixed-timestep 120 Hz combat simulation and particle effects.
    /// With `server`, that server decides what happens to everybody else.
    pub fn step_sim(
        &mut self,
        terrain: &Terrain,
        frame_dt_s: f64,
        mut server: Option<&mut Client<Udp>>,
    ) {
        (self.new_jet, self.server_hit) = (false, false);
        self.seat_fired = false;
        self.chute_fired = false;
        // A film runs up to four times as fast as a flight, also on a slow PC,
        // with some room so that rounding never costs a step.
        let longest_s = if self.projector.is_some() { 0.5 } else { 0.1 };
        let most_steps = (longest_s / SIM_DT_S).round() as u32;
        let clamped_dt = frame_dt_s.min(longest_s);
        let pace = server.as_ref().map_or(1.0, |c| c.time_scale());
        self.time_s += clamped_dt as f32;
        self.sky_elapsed_s += clamped_dt * self.sun_rate;
        self.accumulator_s = (self.accumulator_s + clamped_dt * pace).min(longest_s);
        self.step_ground(terrain);
        let ground = |x: f64, z: f64| terrain.height_at(x, z);
        self.fly_demo(&ground, clamped_dt);
        self.fly_bomb_demo(&ground);
        self.fly_crash_demo(clamped_dt);
        self.fly_engine_demo(clamped_dt);
        let airframe = Arc::clone(&self.world.airframe);
        let jet = &self.world.player().state;
        if let Some(inputs) = self.ramp.demo_inputs(&airframe.spec, jet, clamped_dt) {
            self.inputs = inputs;
        }
        if let Some((_, left_s)) = &mut self.bomb_result {
            *left_s -= clamped_dt;
        }
        self.bomb_result = self.bomb_result.filter(|r| r.1 > 0.0);
        self.hit_marker_s = (self.hit_marker_s - clamped_dt).max(0.0);
        self.step_panel(clamped_dt);
        self.step_kit(terrain, clamped_dt);
        self.step_second_button(terrain);
        self.step_night_film(clamped_dt);
        self.step_reel(&ground, clamped_dt);
        self.step_tour(clamped_dt);

        // The lock goes with its target, or with the radar's power.
        if let Some(tid) = self.locked_target_id
            && !(self.powers(Device::Radar)
                && self.world.aircraft_by_id(tid).is_some_and(|a| a.is_alive()))
        {
            self.locked_target_id = None;
        }

        let kills_before = self.world.player_kills;
        let mut merged = CombatTickEvents::default();
        let mut steps = 0;
        while self.accumulator_s >= SIM_DT_S && steps < most_steps {
            let shown = match &mut self.projector {
                Some(p) => match p.advance() {
                    Some(t) => Some(t),
                    None => break,
                },
                None => None,
            };
            let cmds = match shown {
                Some((tick, wind)) => self.repeat(&tick, wind),
                None => self.fly_tick(&ground),
            };
            // The film has no need of it: its mission runs again.
            self.lead_navigation(terrain);
            let chute_was = self.chute_is_out();
            let ev = if let Some(c) = &mut server {
                let mut inputs = self.inputs;
                self.feet_on_brakes &= inputs.throttle < OFF_THE_BRAKES;
                if self.feet_on_brakes {
                    (inputs.brake_l, inputs.brake_r) = (1.0, 1.0);
                }
                let ev = c.step(&mut self.world, &inputs, &cmds, &ground);
                self.drawn_offset = c.drawn_offset();
                if let Some(start) = c.take_new_jet() {
                    self.take_new_jet(start);
                }
                ev
            } else {
                self.world.step_tick(&self.inputs, &cmds, &ground, SIM_DT_S)
            };
            let hint = match &shown {
                Some((tick, _)) => tick.hint,
                None => std::mem::take(&mut self.hint),
            };
            if self.mission_outcome() == MissionOutcome::Active {
                let spec = &self.world.airframe.spec;
                self.examiner.watch(&self.world, spec, hint, SIM_DT_S);
            }
            if let Some((tick, _)) = shown {
                if tick.script {
                    self.run_script();
                }
            } else if let Some(f) = &mut self.film {
                let tick = Tick {
                    inputs: self.inputs,
                    cmds,
                    hud_mode: self.hud_mode,
                    frame_end: false,
                    script: false,
                    hint,
                };
                f.record(tick, self.world.wind);
            }
            if self.projector.is_none() {
                let was = self.ending.is_leaving();
                self.chute_fired |= self.chute_is_out() && !chute_was;
                self.ending.tick(&self.world, &ground);
                self.seat_fired |= self.ending.is_leaving() && !was;
            }
            self.release_starter();
            self.tell_stores(&ev);
            merged.player_gun_fired |= ev.player_gun_fired;
            merged.player_missile_launched |= ev.player_missile_launched;
            merged.player_flare_deployed |= ev.player_flare_deployed;
            merged.player_bomb_dropped |= ev.player_bomb_dropped;
            merged.gun_hits.extend(ev.gun_hits);
            merged.ground_impacts.extend(ev.ground_impacts);
            merged.target_hits.extend(ev.target_hits);
            merged.bomb_results.extend(ev.bomb_results);
            let pose = self.world.player().pose();
            let wind = self.world.known_wind(pose.pos_ned_m, &ground);
            self.gun_trace
                .step(&self.world.gun_spec, &pose, wind, SIM_DT_S);
            merged.missile_detonations.extend(ev.missile_detonations);
            merged.explosions.extend(ev.explosions);
            merged.impacts.extend(ev.impacts);

            self.accumulator_s -= SIM_DT_S;
            steps += 1;
        }
        self.frame_events = merged;
        self.step_sensors();
        let me = self.world.player().id;
        let gun_hit = self.server_hit
            || !self.frame_events.target_hits.is_empty()
            || self
                .frame_events
                .gun_hits
                .iter()
                .any(|h| h.shooter_id == me);
        if gun_hit && self.hud_style != HudStyle::Minimal {
            self.hit_marker_s = HIT_MARKER_S;
        }
        if self.world.player_kills > kills_before && self.hud_style != HudStyle::Minimal {
            self.set_note("SPLASH — TARGET DESTROYED", KILL_NOTE_S, true);
        }
        if self.ran_into().is_some() {
            self.set_note("COLLISION: JET DAMAGED", panel::NOTE_S, true);
        }
        if let Some(r) = self.frame_events.bomb_results.last() {
            let shown = HudBombResult {
                miss_m: r.miss_m.map(|m| m as f32),
                destroyed: r.destroyed.min(99) as u8,
                exploded: r.impact.armed,
            };
            self.bomb_result = Some((shown, BOMB_RESULT_S));
        }
        let surface = |p: DVec3| {
            if self.pavements.iter().any(|a| a.covers(p.x, p.z)) {
                return Surface::Firm;
            }
            if at_sea(terrain, p.x, p.z) {
                return Surface::Water;
            }
            match cover_at(terrain, p.x, p.z) {
                Some(LandUse::Water) => Surface::Water,
                Some(
                    LandUse::Pasture
                    | LandUse::Meadow
                    | LandUse::RootCrop
                    | LandUse::Hedgerow
                    | LandUse::Deciduous
                    | LandUse::Conifer
                    | LandUse::Orchard
                    | LandUse::Village,
                ) => Surface::Firm,
                _ => Surface::Loose,
            }
        };
        self.effects.update(
            &self.world,
            &self.frame_events,
            &ground,
            &surface,
            Blend::from_remainder(self.accumulator_s),
            clamped_dt as f32,
        );
        for ac in &self.world.aircraft {
            let flex = self
                .flexing
                .entry(ac.id)
                .or_insert_with(|| Flexing::new(ac.id));
            let buffet = scan::buffet(&ac.state);
            flex.step(&ac.state, &ac.airframe.spec, buffet, clamped_dt as f32);
            self.air.tip_rise_m.insert(ac.id, flex.shape().wing_m);
        }
        let own_at = self.world.player().state.pos_ned_m;
        let wind = frames::ned_to_render_vec(self.world.known_wind(own_at, &ground));
        self.air.update(
            &self.world,
            Blend::from_remainder(self.accumulator_s),
            wind,
            clamped_dt as f32,
        );
        self.effects.update_contrails(
            &self.world,
            &ground,
            self.day.cirrus,
            self.blend(),
            clamped_dt as f32,
        );
        let sky = &self.world.clouds;
        let drift = DVec3::new(sky.drift_m().x, 0.0, sky.drift_m().y);
        let ears = self.world.player().state.render_pos_m() - drift;
        self.thunder_now = sky
            .storms()
            .and_then(|s| self.thunder.listen(s, sky.time_s(), ears));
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

        if self.projector.is_some() {
            return;
        }
        self.mission_eval_accum_s += clamped_dt;
        let script = self.mission.is_some() && self.mission_eval_accum_s >= 0.1;
        if script {
            self.mission_eval_accum_s = 0.0;
            self.run_script();
        }
        if let Some(f) = &mut self.film {
            f.end_frame(script);
        }
    }

    fn run_script(&mut self) {
        let Some(rt) = &mut self.mission else { return };
        if let Err(e) = rt.evaluate(&mut self.world) {
            tracing::error!("Lua mission evaluation failed: {e}");
        }
        let orders = rt.take_orders();
        // A film has recorded what came of them.
        if self.projector.is_none() {
            for (s, to) in orders {
                self.inputs.panel.set(s, to);
                self.helper.touch(s);
            }
        }
    }

    /// What the player asks for in this tick.
    fn fly_tick(&mut self, ground: &impl Fn(f64, f64) -> f64) -> PlayerCombatCommands {
        let mut cmds = PlayerCombatCommands {
            master_arm: self.master_arm,
            fire_gun: self.pending_fire_gun,
            fire_missile: std::mem::take(&mut self.pending_fire_missile),
            fire_aim120: self.next_aim120(),
            deploy_flare: std::mem::take(&mut self.pending_deploy_flare),
            drop_bomb: self.next_bomb(ground),
            locked_target_id: self.locked_target_id,
        };
        cmds.deploy_flare &= self.powers(Device::Defence);
        if !self.powers(Device::Stores) {
            cmds = PlayerCombatCommands {
                master_arm: self.master_arm,
                deploy_flare: cmds.deploy_flare,
                ..PlayerCombatCommands::default()
            };
        }
        if let Some(cmds) = self.film_flies() {
            return cmds;
        }
        if self.reel_flies(&mut cmds) {
            return cmds;
        }
        self.steering.fly(
            &self.world.airframe.spec,
            &self.world.player().state,
            &mut self.inputs,
        );
        cmds
    }

    /// Does what the pilot did in this tick of a film.
    /// Tells the navigation the way of the mission, the airfields and where the
    /// jet is sent to now.
    fn lead_navigation(&mut self, terrain: &Terrain) {
        let fields = &terrain.desc.airfields;
        let mission = self.mission.as_ref();
        let ways = mission.map_or(&[][..], |rt| &rt.desc.waypoints);
        let point = |label: &str, x_m: f64, z_m: f64, altitude_m: f64| Steerpoint {
            label: label.to_owned(),
            at_m: [-z_m, x_m],
            altitude_m,
            due_s: None,
        };
        let mut points: Vec<_> = (ways.iter())
            .map(|w| point(&w.label, w.render_x_m, w.render_z_m, w.altitude_m))
            .collect();
        let range = (self.hud_mode == HudMode::Bomb)
            .then_some(self.range.center_m)
            .flatten()
            .map(|at| point("RANGE", at.x, at.z, at.y));
        let way = mission.and_then(|rt| points.get(rt.latest.active_waypoint?).cloned());
        points.extend(fields.iter().map(|f| {
            let name = runway_name(f.heading_deg);
            point(name.as_str(), f.center_x_m, f.center_z_m, f.elevation_m)
        }));
        let home = points.get(ways.len()).cloned();
        let nav = &mut self.world.nav;
        nav.lead(&points, range.or(way).or(home));
        nav.radios.assisted =
            self.handling == Handling::Assisted && !self.own.has(Group::Navigation);
        if nav.stations.is_empty() {
            nav.stations = (fields.iter())
                .filter_map(|f| {
                    let b = f.beacons.as_ref()?;
                    Some(Station {
                        ident: b.ident.clone(),
                        at_m: [-f.center_z_m, f.center_x_m],
                        elevation_m: f.elevation_m,
                        heading_rad: f.heading_deg.to_radians(),
                        half_length_m: 0.5 * f.length_m,
                        tacan: b.tacan,
                        ils: b.ils,
                    })
                })
                .collect();
        }
    }

    /// The steerpoint on the HUD: `led`, where the mission sends the jet,
    /// unless the pilot has chosen another, follows a beacon or has a platform
    /// that is wrong about the place of the jet.
    fn steer_cue(
        &self,
        led: Option<HudSteerpoint>,
        eye_m: DVec3,
        project: impl Fn(DVec3) -> Option<[f32; 2]>,
    ) -> Option<HudSteerpoint> {
        let nav = &self.world.nav;
        if nav.source == Source::Tacan {
            let t = nav.heard_tacan?;
            return Some(HudSteerpoint {
                screen_uv: None,
                bearing_deg: t.bearing_rad.to_degrees() as f32,
                distance_m: t.distance_m as f32,
                label: SteerName::new(nav.ident(Source::Tacan).unwrap_or("TCN")),
            });
        }
        if nav.number().is_none() && nav.error_m == [0.0; 2] && nav.works {
            return led;
        }
        let [north, east] = nav.shown_m()?;
        let p = nav.steerpoint()?;
        let at = DVec3::new(east, p.altitude_m, -north);
        let rel = at - eye_m;
        Some(HudSteerpoint {
            screen_uv: project(at),
            bearing_deg: rel.x.atan2(-rel.z).to_degrees().rem_euclid(360.0) as f32,
            distance_m: rel.length() as f32,
            label: SteerName::new(&p.label),
        })
    }

    fn repeat(&mut self, tick: &Tick, wind: Wind) -> PlayerCombatCommands {
        self.inputs = tick.inputs;
        self.world.wind = wind;
        self.master_arm = tick.cmds.master_arm;
        self.locked_target_id = tick.cmds.locked_target_id;
        self.hud_mode = tick.hud_mode;
        tick.cmds
    }

    /// Whether there is a film of this flight to watch.
    pub fn has_film(&self) -> bool {
        self.film.as_ref().is_some_and(|f| !f.is_empty())
    }

    /// Borrows the recorded film of this flight, if any.
    pub fn film(&self) -> Option<&Film> {
        self.film.as_ref().filter(|f| !f.is_empty())
    }

    /// Takes the film out, from the camera or the projector.
    pub fn take_film(&mut self) -> Option<Film> {
        self.film
            .take()
            .or_else(|| self.projector.take().map(|p| p.film))
    }

    /// Puts the film of this flight back.
    pub fn put_film(&mut self, film: Film) {
        self.film = Some(film);
    }

    /// Lets a film fly this session, which has just begun the same flight.
    pub fn show_film(&mut self, film: Film) {
        self.film = None;
        self.projector = Some(Projector::new(film));
    }

    /// Where between the last two ticks this frame falls.
    fn blend(&self) -> Blend {
        Blend::from_remainder(self.accumulator_s)
    }
}

/// The name painted on a runway of this heading, `RWY34` for 340 degrees.
fn runway_name(heading_deg: f64) -> SteerName {
    let tens = (heading_deg / 10.0).round().rem_euclid(36.0) as u32;
    SteerName::new(&format!("RWY{:02}", if tens == 0 { 36 } else { tens }))
}

/// Seconds the result of a bomb stays on the HUD.
const BOMB_RESULT_S: f64 = 7.0;
/// Seconds the hit-marker X stays around the gun cross after a gun hit.
const HIT_MARKER_S: f64 = 0.25;
/// Seconds the tactical kill notice stays on screen.
const KILL_NOTE_S: f64 = 2.5;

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
