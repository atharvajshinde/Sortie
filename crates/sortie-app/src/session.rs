//! Live playable combat & flight session state, 120 Hz stepping and scene assembly.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{DQuat, DVec3, Vec3};
use sortie_audio::{
    AudioFrameInput, EngineSound, FrameControls, PilotControls, SeekerAudioMode, StartControls,
};
use sortie_core::eclipse::{MoonShadow, ShadowPlace};
use sortie_core::ramp::LandingLight;
use sortie_core::ships::{Ship, ShipKind, ShipPlan};
use sortie_core::sky_state::{SkyClock, SkyState};
use sortie_input::{ActionFrame, ButtonAction};
use sortie_net::client::Client;
use sortie_net::protocol::Start;
use sortie_net::transport::Udp;
use sortie_render::airbase::{ParkedJet, parked_jets};
use sortie_render::aircraft::{AircraftAnim, AircraftInstance, CockpitControls, CockpitInstance};
use sortie_render::avionics::{
    AvionicsState, MAX_THREATS, RwrThreat, SelectedWeapon, StoresReadout, TestReadout, TextLine,
    ThreatLevel, WarningLamps,
};
use sortie_render::camera::direction;
use sortie_render::clouds::CloudWeather;
use sortie_render::hud::{
    FUNNEL_POINTS, GunSightMode, HudBomb, HudBombResult, HudFunnelPoint, HudGaze, HudGuide,
    HudMissileCue, HudMode, HudRadarContact, HudState, HudSteering, HudSteerpoint, HudStyle,
    HudTargetCue, MAX_HUD_CONTACTS, SteerName,
};
use sortie_render::scene::{FallingStore, Ordnance, Scene};
use sortie_render::ships::ShipScene;
use sortie_render::sky::{SkyPalette, SkyView};
use sortie_script::{
    MissionOutcome, MissionRuntime, MissionUpdate, PlayerStart, ScriptError, desc::MissionEntry,
};
use sortie_sim::SIM_DT_S;
use sortie_sim::ai::{AiPilot, AiSituation};
use sortie_sim::aircraft::{AircraftSpec, AircraftState, ControlInputs, START_FUEL_FRACTION};
use sortie_sim::airframe::Airframe;
use sortie_sim::animation::AircraftAnimationState;
use sortie_sim::atmosphere::AtmosphereSample;
use sortie_sim::bombs::predict_impact;
use sortie_sim::clouds::Clouds;
use sortie_sim::combat::{CombatAircraft, CombatTickEvents, CombatWorld, PlayerCombatCommands};
use sortie_sim::fbw::FbwMode;
use sortie_sim::frames;
use sortie_sim::gear::Pavement;
use sortie_sim::gun::{BodyPose, GunTrace};
use sortie_sim::missile::{SeekerStatus, SeekerTone};
use sortie_sim::moisture::Climate;
use sortie_sim::remote::Remote;
use sortie_sim::sensors::{GunTarget, gun_sight, solve_gun_lead};
use sortie_sim::solids::GroundCover;
use sortie_sim::stores::{StoreKind, StoresSpec};
use sortie_sim::systems::spec::Device;
use sortie_sim::systems::{Failures, Handling, Helper, Source, Station, Steerpoint, Switch};
use sortie_sim::twin::{LEFT, RIGHT};
use sortie_sim::wind::Wind;
use sortie_terrain::landuse::LandUse;
use sortie_terrain::{SkyPreset, Terrain};

use crate::aftermath::{jumpers, loose_parts, pilot_at, rocket_fire, slots_torn};
use crate::airflow::{Airflow, Viewer};
use crate::boom::{Ears, Noisy, arrival};
use crate::cameras::{CameraMode, CameraPose, CameraRig, FreeCamera};
use crate::cockpit::{Cockpit, Eye};
use crate::drawn::Blend;
use crate::eclipse_film::{EclipseFilm, Subject, basis_along, hold_in_shadow, time_to_totality_s};
use crate::effects_sim::{CombatEffects, Surface, burnt};
use crate::film::{Film, Projector, Tick};
use crate::flexing::Flexing;
use crate::input::apply_flight_axes;
use crate::others_fire::{Din, OthersFire};
use crate::pilot::Motion;
use crate::pilot::body::{Body, Held, Push};
use crate::pilot::scan::{self, Own};
use crate::ramp::Ramp;
use crate::range::{Range, at_sea, cover_at};
use crate::start_place::StartPlace;
use crate::steering::Steering;
use crate::tap_hold::TapHold;
use crate::thunder::Thunder;
use crate::tremor::{Forces, Heard, Tremor};
use crate::wardrobe::{Dress, Squad};

mod chute_cam;
mod ending;
mod engine_demo;
#[cfg(test)]
mod every_control;
mod panel;
mod procedures;
mod screens;
mod sensors;
mod test_kit;
mod weapons;

use chute_cam::ChuteCam;
pub use ending::page_opacity;
use ending::{Ending, seen_from_seat};
pub use engine_demo::EngineDemo;
pub use panel::DueTask;
use test_kit::TestKit;

/// Throttle at which the pilot of an online jet lets go of the brakes.
const OFF_THE_BRAKES: f64 = 0.1;
/// The film of the eclipse may begin with the song when the sun goes out
/// within this time, seconds.
pub const EARLY_FILM_S: f64 = 4.0;
/// Slower contacts are sliding, not a bump, m/s.
const BUMP_MPS: f64 = 2.5;

/// A way to end a flight that can be watched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrashDemo {
    /// Lands on the runway without wheels.
    Belly,
    /// Hits the ground, seen from outside.
    Wreck,
    /// Comes down in the nearest lake.
    Water,
    /// Dives too low to pull out.
    Dive,
    /// Leaves a jet that flies well.
    Eject,
    /// The same, watched from outside from the first moment.
    Chute,
    /// The same over the nearest lake.
    Splash,
    /// Hits the ground among four others, and a fifth pilot gets out.
    Wrecks,
}

impl CrashDemo {
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "belly" => Self::Belly,
            "wreck" => Self::Wreck,
            "water" => Self::Water,
            "dive" => Self::Dive,
            "eject" => Self::Eject,
            "chute" => Self::Chute,
            "splash" => Self::Splash,
            "wrecks" => Self::Wrecks,
            _ => return None,
        })
    }

    /// It comes down gently.
    fn lands(self) -> bool {
        matches!(self, Self::Belly | Self::Water)
    }
}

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
    /// The film of the eclipse while it runs, and whether this flight had it.
    pub eclipse_film: Option<EclipseFilm>,
    eclipse_filmed: bool,
    /// The song has reached its drop, so the film may begin a little early.
    pub song_dropped: bool,
    /// When the film ended, frame time.
    film_ended_s: Option<f32>,
    /// Active Lua mission runtime (`None` in free flight).
    pub mission: Option<MissionRuntime>,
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
    /// The pilot's eye in the last frame drawn from the cockpit.
    eye: Option<Eye>,
    /// The pointer in the window, as shares of its size.
    pointer_at: Option<[f32; 2]>,
    /// The key that frees the pointer, or takes it back.
    pointer_key: TapHold,
    /// The pointer was free by itself in the last frame.
    wanted_pointer: bool,
    /// A cold jet is being started, so the checklist is shown.
    checklist: bool,
    /// Seconds to the next step of the automatic start, while it runs.
    auto_start_s: Option<f64>,
    /// Who works the switches of the systems.
    pub handling: Handling,
    /// The list that matters now, and for how many seconds.
    trouble: Option<(procedures::Procedure, f64)>,
    /// The jet has been in the air.
    has_flown: bool,
    /// How often parts break by themselves.
    pub failures: Failures,
    helper: Helper,
    /// The pilot has silenced the horn for the wheels, until the next time.
    horn_silent: bool,
}

impl FlightSession {
    /// Creates a new flight session.
    pub fn new(
        spec: AircraftSpec,
        stores_spec: StoresSpec,
        loadout: usize,
        terrain: &Terrain,
        eye_point_local: Vec3,
        start: StartPlace,
        initial_camera: CameraMode,
    ) -> Self {
        let (player_state, start) = start.spawn(&spec, terrain);
        let inputs = start.inputs();
        let render_pos = player_state.render_pos_m();
        let (_, _, fwd) = frames::sim_quat_to_render_basis(player_state.att);
        let fwd_d = DVec3::new(f64::from(fwd[0]), f64::from(fwd[1]), f64::from(fwd[2]));
        let world = CombatWorld::new(Airframe::new(spec, &stores_spec), player_state, 0x5047_16C0);
        let airfield = terrain.desc.airfields.first();
        let mut session = Self {
            pavements: sortie_net::host::pavements(terrain),
            cover: sortie_net::host::cover(terrain),
            parked: airfield.map_or(Vec::new(), |af| parked_jets(af).to_vec()),
            parked_detail_m: 110.0,
            parked_range_m: 4_000.0,
            stores_spec,
            loadout,
            world,
            inputs,
            camera: CameraRig::new(initial_camera, render_pos, fwd_d),
            steering: Steering::default(),
            hud_mode: HudMode::Nav,
            gun_sight: GunSightMode::Lead,
            hud_style: HudStyle::Tactical,
            require_missile_lock: true,
            master_arm: true,
            locked_target_id: None,
            // Hidden at start: a small hint in the corner says H shows it.
            show_help: false,
            effects: CombatEffects::new(),
            thunder: Thunder::default(),
            thunder_now: None,
            air: Airflow::default().over(climate(terrain)),
            ears: Ears::default(),
            others_fire: OthersFire::default(),
            din: Din::default(),
            tremor: Tremor::default(),
            shaking: Heard::default(),
            rides: true,
            boom: 0.0,
            outruns_sound: false,
            rush: 0.0,
            engine_way: (0.0, 0.0),
            seeker_tone: SeekerTone::Silent,
            frame_events: CombatTickEvents::default(),
            mission: None,
            active_mission_idx: None,
            eclipse_film: None,
            eclipse_filmed: false,
            song_dropped: false,
            film_ended_s: None,
            mission_eval_accum_s: 0.0,
            accumulator_s: 0.0,
            eye_point_local,
            time_s: 0.0,
            sky: SkyState::default().at(terrain.desc.location),
            day: SkyState::default(),
            clouds: Clouds::default(),
            haze: 1.0,
            sky_elapsed_s: 0.0,
            sun_rate: 1.0,
            wheels: HashMap::new(),
            flexing: HashMap::new(),
            glances: HashMap::new(),
            g_vision: true,
            show_body: true,
            body: Body::new(inputs.gear_down),
            note: None,
            note_amber: false,
            hit_marker_s: 0.0,
            last_climb_mps: None,
            demo_pilot: None,
            bomb_demo: None,
            ship_demo: None,
            traffic: Vec::new(),
            ending: Ending::new(),
            chute_cam: ChuteCam::default(),
            seat_fired: false,
            level_since: None,
            crash_demo: None,
            engine_demo: None,
            ramp: Ramp::new(&sortie_net::host::pavements(terrain)),
            pending_fire_gun: false,
            pending_fire_missile: false,
            pending_fire_aim120: false,
            pending_deploy_flare: false,
            threat_before: 0,
            threat_rose: false,
            pending_drop_bomb: false,
            bomb_target: None,
            kit: TestKit::default(),
            second_was_down: false,
            gun_trace: GunTrace::default(),
            range: Range::new(terrain),
            bomb_result: None,
            ground: screens::Ground::default(),
            online: false,
            drawn_offset: (DVec3::ZERO, DQuat::IDENTITY),
            new_jet: false,
            feet_on_brakes: false,
            server_hit: false,
            film: None,
            models: Vec::new(),
            squad: Squad::default(),
            projector: None,
            cockpit: Cockpit::default(),
            eye: None,
            pointer_at: None,
            pointer_key: TapHold::default(),
            wanted_pointer: false,
            checklist: start == StartPlace::Parked,
            auto_start_s: None,
            handling: Handling::default(),
            trouble: None,
            has_flown: false,
            failures: Failures::default(),
            helper: Helper::default(),
            horn_silent: false,
        };
        session.equip();
        session
    }

    /// Hangs the chosen loadout on the player's jet, full.
    fn equip(&mut self) {
        self.world.set_airfields(self.pavements.clone());
        self.world.set_cover(Some(Arc::clone(&self.cover)));
        self.world.clouds.clone_from(&self.clouds);
        // A mission may have ships of its own.
        if self.world.ships.is_empty() {
            self.world.ships = Ship::fleet(&self.traffic);
        }
        if self.online {
            self.equip_online();
            return;
        }
        let spec = self.world.airframe.spec.clone();
        let player = self.world.player_mut();
        player.equip_loadout(self.loadout);
        player.state.fill_external(&spec);
        // A mission's own targets stay first in the list.
        self.world.ground_targets.extend(self.range.targets());
        self.gun_trace.clear();
        self.bomb_result = None;
        self.pending_drop_bomb = false;
        self.bomb_target = None;
        self.bomb_demo = None;
        self.ramp.reset();
        self.drop_missing_mode();
    }

    /// Equips the chosen Hangar loadout; the server validates it and owns
    /// ammo, bay doors and store release from here on.
    fn equip_online(&mut self) {
        self.world.player_mut().equip_loadout(self.loadout);
        self.gun_trace.clear();
        self.bomb_result = None;
        self.pending_drop_bomb = false;
        self.bomb_target = None;
        self.bomb_demo = None;
        self.demo_pilot = None;
        self.ramp.reset();
        self.drop_missing_mode();
    }

    /// Leaves the mode of a weapon that this jet does not carry.
    fn drop_missing_mode(&mut self) {
        if !self.armed() {
            self.hud_mode = HudMode::Nav;
            self.master_arm = false;
        }
        let missing = match self.hud_mode {
            HudMode::Aim120 => !self.carries(StoreKind::Aim120c),
            HudMode::Bomb => !self.carries(StoreKind::Mk82),
            HudMode::Nav | HudMode::Gun | HudMode::Aim9 => false,
        };
        if missing {
            self.hud_mode = HudMode::Nav;
        }
    }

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

    /// Where the next AIM-120 hangs, if one was asked for. It stays there if
    /// the world does not let it go.
    fn next_aim120(&mut self) -> Option<DVec3> {
        if !std::mem::take(&mut self.pending_fire_aim120) {
            return None;
        }
        let hung = |s: &&sortie_sim::stores::Slot| s.loaded && s.kind == StoreKind::Aim120c;
        self.stores()
            .slots()
            .iter()
            .find(hung)
            .map(|s| s.pos_body_m)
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

    /// Starts the film once the sun is gone, and moves it on.
    fn step_eclipse_film(&mut self, dt_s: f64) {
        if let Some(film) = &mut self.eclipse_film {
            if !film.advance(dt_s) || !self.world.player().is_alive() {
                self.end_eclipse_film();
            }
        } else if !self.eclipse_filmed
            && self.projector.is_none()
            && self.world.player().is_alive()
            && self
                .totality_in_s()
                .is_some_and(|s| s <= if self.song_dropped { EARLY_FILM_S } else { 0.0 })
        {
            self.eclipse_filmed = true;
            self.eclipse_film = Some(EclipseFilm::default());
        }
    }

    /// Gives the jet back to the player as it flies.
    pub fn end_eclipse_film(&mut self) {
        if self.eclipse_film.take().is_some() {
            // The aim circle still points where it was before.
            self.steering.reset();
            self.film_ended_s = Some(self.time_s);
        }
    }

    /// Seconds until the sun goes out, if the shadow comes nearer.
    pub fn totality_in_s(&self) -> Option<f64> {
        let (shadow, place) = self.eclipse()?;
        let [x, z] = shadow.direction();
        let v = frames::ned_to_render_vec(self.world.player().state.vel_ned_mps);
        time_to_totality_s(&shadow, &place, v.x * x + v.z * z)
    }

    /// How far instruments, cards and engine have gone for the film, 0 to 1:
    /// they fade in the last seconds before it and come back after it.
    pub fn film_hush(&self) -> f32 {
        if self.eclipse_film.is_some() {
            return 1.0;
        }
        if let Some(end) = self.film_ended_s {
            return (1.0 - (self.time_s - end) / 1.2).clamp(0.0, 1.0);
        }
        if self.eclipse_filmed || self.projector.is_some() {
            return 0.0;
        }
        let left_s = self.totality_in_s().unwrap_or(f64::MAX);
        ((6.0 - left_s) / 4.0).clamp(0.0, 1.0) as f32
    }

    /// The moon's shadow over this mission, and the player's place in it.
    pub fn eclipse(&self) -> Option<(MoonShadow, ShadowPlace)> {
        let at = self.world.player().state.render_pos_m();
        self.mission.as_ref()?.eclipse_at(self.world.sim_time_s, at)
    }

    /// Unit vector towards the sun, Y up.
    fn sun_dir(&self) -> [f32; 3] {
        let sun = self.sky.sun(self.sky_elapsed_s);
        direction(sun.azimuth_rad as f32, sun.elevation_rad as f32)
    }

    /// Configures a close-range dogfight showcase with a bandit directly ahead for visual verification.
    /// The bandit spawns with 0 flares so the player's real AIM-9 achieves a genuine proximity-fuze kill.
    pub fn setup_combat_demo(&mut self) {
        self.film = None;
        let p = self.world.player().state;
        let fwd_ned = (p.att * DVec3::X).normalize();
        let right_ned = (p.att * DVec3::Y).normalize();
        let bandit_pos =
            p.pos_ned_m + fwd_ned * 620.0 + right_ned * 20.0 + DVec3::new(0.0, 0.0, -15.0);
        let bandit_state = AircraftState::airborne(
            &self.world.airframe.spec,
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
        self.film = None;
        let p = self.world.player().state;
        let (fwd, right) = (p.att * DVec3::X, p.att * DVec3::Y);
        let heading = fwd.y.atan2(fwd.x);
        let bandit = AircraftState::airborne(
            &self.world.airframe.spec,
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
        self.hud_mode = HudMode::Gun;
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

    /// What the bomb demo aims at: the range, or a ship as it will be when
    /// the bombs come down.
    fn demo_mark(&self) -> Option<DVec3> {
        let Some(i) = self.ship_demo else {
            return self.range.center_m;
        };
        let ship = self.world.ships.get(i)?;
        let own = &self.world.player().state;
        let at = ship.pose(self.clock_s()).pos_m;
        // Before the dive is set up, the jet may be anywhere: the dive takes 15 s.
        let fall_s = (own.render_pos_m().distance(at) / own.tas_mps.max(150.0)).min(15.0);
        Some(ship.pose(self.clock_s() + fall_s).pos_m)
    }

    /// Puts the jet in a dive at the nearest ship of this kind, for
    /// `--ship-demo`.
    pub fn setup_ship_demo(&mut self, kind: ShipKind) {
        let here = self.world.player().state.render_pos_m();
        let away = |s: &Ship| s.pose(self.clock_s()).pos_m.distance(here);
        let ships = self.world.ships.iter().enumerate();
        self.ship_demo = ships
            .filter(|(_, s)| s.kind == kind)
            .min_by(|a, b| away(a.1).total_cmp(&away(b.1)))
            .map(|(i, _)| i);
        if self.ship_demo.is_some() {
            self.setup_bomb_demo();
        }
    }

    /// Puts the jet in a dive at the bombing range, for `--bomb-demo`.
    pub fn setup_bomb_demo(&mut self) {
        self.film = None;
        let Some(center) = self.demo_mark() else {
            return;
        };
        let target = frames::render_to_ned_pos(center);
        let p = &mut self.world.player_mut().state;
        let speed = 230.0;
        let dive = 25f64.to_radians();
        let heading = 340f64.to_radians();
        let away = DVec3::new(heading.cos(), heading.sin(), 0.0) * -2_900.0;
        p.pos_ned_m = target + away - DVec3::Z * 1_700.0;
        p.att = frames::quat_from_euler_ned(heading, -dive, 0.0);
        p.vel_ned_mps = p.att * DVec3::X * speed;
        self.hud_mode = HudMode::Bomb;
        self.bomb_demo = Some(0);
        self.snap_camera();
    }

    /// Has the computer taxi the jet to the runway from `start_m` along the
    /// route, for `--taxi-demo`, or `flies` on round the field and back.
    pub fn setup_taxi_demo(&mut self, terrain: &Terrain, start_m: f64, flies: bool) {
        self.film = None;
        let Some(af) = terrain.desc.airfields.first() else {
            return;
        };
        let spec = &self.world.airframe.spec;
        let jet = self
            .ramp
            .start_demo(spec, af.elevation_m, start_m, START_FUEL_FRACTION);
        if let Some(jet) = jet {
            self.world.player_mut().state = jet;
            if flies {
                self.ramp.fly_round();
            }
            self.snap_camera();
        }
    }

    /// Drops both bombs of the demo as the aiming mark reaches the centre.
    fn fly_bomb_demo(&mut self, ground: &impl Fn(f64, f64) -> f64) {
        let (Some(dropped), Some(center)) = (self.bomb_demo, self.demo_mark()) else {
            return;
        };
        self.inputs.throttle = 0.6;
        // Hold the dive until the last bomb is gone, then climb away.
        self.inputs.pitch = if dropped < 2 { -0.02 } else { 0.55 };
        let target = frames::render_to_ned_pos(center);
        let st = &self.world.player().state;
        if let Some(hit) = self.bomb_impact(st, ground) {
            let ahead = (target - hit)
                .dot(st.vel_ned_mps.normalize_or(DVec3::X) * DVec3::new(1.0, 1.0, 0.0));
            // The second falls a little farther on.
            if dropped < 2 && ahead < -35.0 * f64::from(dropped) {
                self.pending_drop_bomb = true;
                self.bomb_demo = Some(dropped + 1);
            }
        }
    }

    /// Shows one way to end a flight, for pictures and films.
    pub fn setup_crash_demo(&mut self, demo: CrashDemo, terrain: &Terrain) {
        self.crash_demo = Some((demo, 0.0));
        let runway = terrain.desc.airfields.first();
        let center = runway.map_or(DVec3::ZERO, |a| {
            DVec3::new(a.center_x_m, a.elevation_m, a.center_z_m)
        });
        let along = runway.map_or(0.0, |a| a.heading_deg.to_radians());
        let way = |heading: f64| DVec3::new(heading.sin(), 0.0, -heading.cos());
        let ground = |p: DVec3| terrain.height_at(p.x, p.z);
        // The water nearest to the runway with room to come down and to slide.
        let lake = || {
            let water = |p: DVec3| cover_at(terrain, p.x, p.z) == Some(LandUse::Water);
            let grid = (-220..=220).flat_map(|x| (-220..=220).map(move |z| (x, z)));
            grid.map(|(x, z)| center + DVec3::new(f64::from(x), 0.0, f64::from(z)) * 100.0)
                .filter(|p| (0..8).all(|k| water(*p + way(0.0) * f64::from(k) * 50.0)))
                .min_by(|a, b| a.distance(center).total_cmp(&b.distance(center)))
        };
        // Place, heading, height above the ground, speed, pitch and bank in
        // degrees.
        let (at, heading, high_m, mps, pitch, bank): (DVec3, f64, f64, f64, f64, f64) = match demo {
            CrashDemo::Belly => (center - way(along) * 1_100.0, along, 2.4, 78.0, 8.0, 0.0),
            CrashDemo::Wreck | CrashDemo::Wrecks => {
                (center + DVec3::X * 500.0, 0.0, 60.0, 130.0, -18.0, 35.0)
            }
            CrashDemo::Water => (lake().unwrap_or(center), 0.0, 2.6, 74.0, 8.0, 0.0),
            CrashDemo::Dive => (
                center + DVec3::new(2_600.0, 0.0, 900.0),
                0.0,
                1_150.0,
                215.0,
                -62.0,
                24.0,
            ),
            CrashDemo::Eject => (center + DVec3::X * 1_500.0, 0.0, 420.0, 190.0, 0.0, 0.0),
            // Low enough to see the landing too.
            CrashDemo::Chute => (center + DVec3::X * 1_500.0, 0.0, 70.0, 190.0, 0.0, 0.0),
            CrashDemo::Splash => (
                lake().unwrap_or(center) - way(0.0) * 350.0,
                0.0,
                70.0,
                190.0,
                0.0,
                0.0,
            ),
        };
        let st = &mut self.world.player_mut().state;
        let height_m = ground(at) + high_m;
        st.att = frames::quat_from_euler_ned(heading, pitch.to_radians(), bank.to_radians());
        let slope = if demo.lands() {
            -0.8 / mps
        } else {
            pitch.to_radians().sin()
        };
        let level = (1.0 - slope * slope).sqrt();
        st.vel_ned_mps = DVec3::new(level * heading.cos(), level * heading.sin(), -slope) * mps;
        st.pos_ned_m = frames::render_to_ned_pos(DVec3::new(at.x, height_m, at.z));
        st.omega_body_rad_s = DVec3::ZERO;
        self.inputs.gear_down = false;
        st.gear.deploy = 0.0;
        self.inputs.throttle = if demo.lands() { 0.0 } else { 0.6 };
        self.ending.on = !matches!(demo, CrashDemo::Wreck | CrashDemo::Wrecks);
        if demo == CrashDemo::Wrecks {
            self.drop_others();
        }
        self.film = None;
        self.snap_camera();
    }

    /// Lets four more jets, already lost, come down around the player's, and
    /// one high enough for its pilot to leave it.
    fn drop_others(&mut self) {
        let mine = self.world.player().state;
        // North, east and below the player, pitch and bank in degrees, speed.
        let others = [
            (40.0, -34.0, 20.0, -9.0, 80.0, 95.0),
            (-30.0, 36.0, 20.0, -26.0, -30.0, 120.0),
            (75.0, 26.0, 20.0, -6.0, 4.0, 100.0),
            (-65.0, -30.0, 20.0, -14.0, 170.0, 110.0),
            (120.0, 60.0, -110.0, 3.0, 5.0, 90.0),
        ];
        for (north, east, down, pitch, bank, mps) in others {
            let mut st = mine;
            st.pos_ned_m += DVec3::new(north, east, down);
            st.att =
                frames::quat_from_euler_ned(0.0, f64::to_radians(pitch), f64::to_radians(bank));
            st.vel_ned_mps =
                frames::quat_from_euler_ned(0.0, f64::to_radians(pitch), 0.0) * DVec3::X * mps;
            let id = self.world.spawn_ai("BANDIT", false, st, st.pos_ned_m);
            if let Some(ac) = self.world.aircraft.iter_mut().find(|a| a.id == id) {
                ac.damage.destroyed = true;
            }
        }
    }

    /// The crash demo runs, for pictures without writing on them.
    pub fn shows_crash(&self) -> bool {
        self.crash_demo.is_some()
    }

    /// Hands of the crash demo's pilot.
    fn fly_crash_demo(&mut self, dt_s: f64) {
        let Some((demo, flown_s)) = &mut self.crash_demo else {
            return;
        };
        *flown_s += dt_s;
        self.inputs.pitch = match demo {
            CrashDemo::Belly | CrashDemo::Water => 0.05,
            CrashDemo::Dive if self.ending.is_falling() => 1.0,
            _ => 0.0,
        };
        if matches!(
            demo,
            CrashDemo::Eject | CrashDemo::Chute | CrashDemo::Splash
        ) && *flown_s > 1.0
        {
            self.inputs.eject = true;
        }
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
            radar_missile_pos_ned: None,
            aim120_ready: false,
            seeker: SeekerStatus::default(),
            gun_aim_ned: enemy.and_then(|a| {
                let target = GunTarget {
                    acc_ned_mps2: DVec3::ZERO,
                    ..a.gun_target()
                };
                solve_gun_lead(
                    &self.world.gun_spec,
                    &me.pose(),
                    &target,
                    self.world.known_wind(me.state.pos_ned_m, ground),
                )
                .map(|(aim, _)| aim)
            }),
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
            .map(|af| DVec3::new(af.center_x_m, af.elevation_m, af.center_z_m));
        self.online = false;
        self.film = Some(Film::new(StartPlace::Air));
        let mut rt = MissionRuntime::load(entry.desc.clone(), &entry.dir, runway_pos)?;
        self.world = rt.build_world(Arc::clone(&self.world.airframe), terrain);
        if let Some(id) = &entry.desc.loadout {
            match self.stores_spec.find(id) {
                Some(i) => self.loadout = i,
                None => tracing::warn!("mission {}: unknown loadout `{id}`", entry.desc.id),
            }
        }
        self.equip();
        self.hud_mode = HudMode::Nav;
        self.master_arm = true;
        self.begin(match entry.desc.player_start {
            PlayerStart::Runway => StartPlace::Runway,
            PlayerStart::Parked => StartPlace::Parked,
            PlayerStart::Airborne { .. } => StartPlace::Air,
        });
        self.mission_eval_accum_s = 0.0;
        let _ = rt.evaluate(&mut self.world)?;
        self.select_mission_start_state(&entry.desc, terrain);
        self.mission = Some(rt);
        self.active_mission_idx = Some(idx);
        Ok(())
    }

    /// Picks the initial weapon mode and radar lock for an airborne mission.
    fn select_mission_start_state(
        &mut self,
        desc: &sortie_script::desc::MissionDesc,
        terrain: &Terrain,
    ) {
        if !self.armed() || !matches!(desc.player_start, PlayerStart::Airborne { .. }) {
            self.hud_mode = HudMode::Nav;
            return;
        }
        let own_pos = self.world.player().state.pos_ned_m;
        let nearest_hostile_m = self
            .world
            .aircraft
            .iter()
            .filter(|a| !a.is_player && !a.friendly && a.is_alive())
            .map(|a| (a.state.pos_ned_m - own_pos).length())
            .min_by(f64::total_cmp);
        let has_hostile_air = nearest_hostile_m.is_some();
        let has_ground_targets = !desc.ground_targets.is_empty();
        let player = self.world.player();
        let aim9s = player.aim9_count;
        let aim120s = player.aim120_count;
        let bombs = self.stores().count(StoreKind::Mk82);

        self.hud_mode = if !has_hostile_air && has_ground_targets && bombs > 0 {
            HudMode::Bomb
        } else if has_hostile_air {
            if desc.id == "03_gunnery" || (aim9s == 0 && aim120s == 0) {
                HudMode::Gun
            } else if aim120s > 0 && nearest_hostile_m.is_some_and(|d| d > 10_000.0) {
                HudMode::Aim120
            } else if aim9s > 0 {
                HudMode::Aim9
            } else if aim120s > 0 {
                HudMode::Aim120
            } else {
                HudMode::Gun
            }
        } else {
            HudMode::Nav
        };
        self.drop_missing_mode();
        self.helper = Helper::default();
        self.horn_silent = false;
        self.cockpit.restart(&self.places());

        if has_hostile_air {
            let ground = |x: f64, z: f64| terrain.height_at(x, z);
            let contacts = self.world.player_radar_contacts(None, &ground);
            self.locked_target_id = contacts.into_iter().find(|c| !c.friendly).map(|c| c.id);
        }
    }

    /// Shows a short HUD status note across all camera views.
    pub fn set_note(&mut self, text: &'static str, seconds: f64, amber: bool) {
        self.note = Some((text, seconds));
        self.note_amber = amber;
    }

    /// Leaves any active Lua mission for free flight from this place.
    pub fn start_free_flight(&mut self, start: StartPlace, terrain: &Terrain) {
        self.mission = None;
        self.active_mission_idx = None;
        self.online = false;
        self.reset(start, terrain);
    }

    /// Starts to follow a server. The jet waits in the air until the server
    /// gives the player one.
    pub fn start_online(&mut self, terrain: &Terrain) {
        self.mission = None;
        self.active_mission_idx = None;
        self.online = true;
        self.film = None;
        self.master_arm = true;
        self.drawn_offset = (DVec3::ZERO, DQuat::IDENTITY);
        self.reset(StartPlace::Air, terrain);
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

    /// The server gave the player another jet, somewhere else.
    fn take_new_jet(&mut self, start: Start) {
        self.new_jet = true;
        self.forget_ending();
        (self.eclipse_film, self.eclipse_filmed) = (None, false);
        (self.song_dropped, self.film_ended_s) = (false, None);
        self.inputs = ControlInputs {
            fbw_mode: self.inputs.fbw_mode,
            ..match start {
                Start::Air => StartPlace::Air,
                Start::Runway => StartPlace::Runway,
            }
            .inputs()
        };
        self.feet_on_brakes = start == Start::Runway;
        // Its switches are new too, and nobody has touched them.
        self.helper = Helper::default();
        (self.trouble, self.has_flown) = (None, false);
        // The way back that was shown belongs to the jet before.
        self.ramp.reset();
        self.locked_target_id = None;
        self.effects.clear();
        self.air.clear();
        self.flexing.clear();
        self.ears.clear();
        self.others_fire.clear();
        self.gun_trace.clear();
        self.last_climb_mps = None;
        self.snap_camera();
    }

    /// A new jet: the view goes back to what it was before the crash.
    fn forget_ending(&mut self) {
        self.chute_cam = ChuteCam::default();
        if let Some(mode) = self.ending.reset() {
            self.camera.mode = mode;
        }
    }

    /// Whether the player wants the last seconds before a crash.
    pub fn show_ending(&mut self, on: bool) {
        if self.crash_demo.is_none() {
            self.ending.on = on;
        }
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

    /// Builds per-frame audio telemetry from the latest simulation state and events.
    pub fn audio_frame(&self, paused: bool) -> AudioFrameInput {
        let player = self.world.player();
        let st = &player.state;
        // Without the canopy the wind and the engine are right there.
        let in_cockpit = matches!(self.camera.mode, CameraMode::Cockpit | CameraMode::Padlock)
            && !self.ending.is_leaving();
        let sounds = self.powers(Device::Warnings);
        let knob = |s| self.inputs.panel.knob(s);
        let helmet = self.helmet_volume();
        // The ground is near: its own knob is for that.
        let ground = st.systems.flight.recovers;
        let alarm = if ground {
            Switch::TerrainVolume
        } else {
            Switch::WarningVolume
        };
        let quiet = self.inputs.panel.on(Switch::VoiceWarning) && !self.ending.is_falling();
        let warning_active = sounds
            && !quiet
            && (self.ending.is_falling()
                || player.damage.on_fire
                || (!st.all_engines_run() && !st.gear.weight_on_wheels)
                || st.worst_engine_health() < 0.35
                || self.horn_sounds()
                || ground
                || (st.alpha_rad.to_degrees() > 21.0 && !st.gear.weight_on_wheels)
                || st.is_fuel_low(&self.world.airframe.spec));
        let seeker_mode = match self.seeker_tone {
            SeekerTone::Silent => SeekerAudioMode::Silent,
            SeekerTone::Growl => SeekerAudioMode::Growl,
            SeekerTone::Lock => SeekerAudioMode::Lock,
        };
        let heard = |side| {
            let e = st.engine_on(side);
            EngineSound {
                running: e.running,
                n2: e.n2 as f32,
                afterburner: e.afterburner as f32,
            }
        };
        let left = heard(LEFT);
        let started = st.systems.starter.crank;
        let fastest = st.engines().iter().fold(0.0, |n: f64, e| n.max(e.n2)) as f32;
        AudioFrameInput {
            paused,
            in_cockpit,
            rpm_frac: left.n2,
            engine_running: left.running,
            afterburner: left.afterburner,
            right_engine: st.twin.is_some().then(|| heard(RIGHT)),
            cas_mps: st.cas_mps as f32,
            firing_gun: self.frame_events.player_gun_fired,
            seeker_mode,
            warning_active,
            seeker_down: 1.0 - helmet * knob(Switch::MissileVolume),
            warning_down: 1.0 - helmet * knob(alarm),
            trigger_threat: if self.threat_rose && sounds {
                helmet * knob(Switch::ThreatVolume)
            } else {
                0.0
            },
            hot_mic: if self.inputs.panel.on(Switch::HotMic) && sounds {
                helmet
            } else {
                0.0
            },
            beacon: if sounds && in_cockpit {
                helmet * self.beacon_loudness()
            } else {
                0.0
            },
            trigger_missile: self.frame_events.player_missile_launched,
            others_launch: self.din.launch,
            others_gun: self.din.gun,
            trigger_flare: self.frame_events.player_flare_deployed,
            trigger_explosion: !self.frame_events.explosions.is_empty(),
            trigger_release: self.frame_events.player_bomb_dropped
                || self.frame_events.player_jettisoned > 0,
            trigger_eject: self.seat_fired,
            alarm_hurries: self.ending.is_falling(),
            dull: self.film_hush(),
            silent: self.ending.is_dark() && !paused,
            trigger_hit: self.player_hit_something(),
            sonic_boom: self.boom,
            engine_unheard: self.outruns_sound,
            rush: self.rush,
            wheels: self.shaking.wheels,
            soft_ground: st.gear.soft_ground,
            slab_joint: self.shaking.joint,
            touchdown: self.shaking.touchdown,
            engine_faded: self.engine_way.0,
            engine_shift: self.engine_way.1,
            frame: if self.rides && player.is_alive() {
                self.flex_of(player.id, |f| f.heard(self.shaking.wheels))
            } else {
                FrameControls::default()
            },
            boom_far: self.air.realistic && self.boom < FAR_BOOM,
            pilot: if player.is_alive() {
                let mut body = self.body.sounds(st.pilot_g_effect as f32);
                if self.inputs.panel.on(Switch::SuitTest) && st.systems.air.suit {
                    // The test fills the suit.
                    body.suit = 1.0;
                }
                body
            } else {
                PilotControls::default()
            },
            head_yaw_rad: self.camera.head.yaw_rad(),
            thunder: self.thunder_now,
            start: StartControls {
                core_rpm: started.map_or(fastest, |c| st.engine_on(c.side).n2 as f32),
                starter: st.systems.cranking(),
                // Each engine of a twin is heard to light.
                burning: started.map_or(st.all_engines_run(), |c| st.engine_on(c.side).running),
                avionics: self.powers(Device::Displays),
                hydraulics: st.systems.pressure as f32,
                unit: if st.systems.electrics.emergency {
                    1.0
                } else {
                    st.systems.starter.speed as f32
                },
                pumps: self.powers(Device::FuelPumps),
                cabin_air: st.systems.air.suit && self.powers(Device::CabinAir),
                hydraulic_flow: self.inputs.pitch.abs().max(self.inputs.roll.abs()) as f32,
            },
            switch: None,
        }
    }

    /// The pilot's own body is in the picture.
    fn shows_body(&self) -> bool {
        self.show_body && !self.ending.is_leaving()
    }

    /// Something about the bending of jet `id`; nothing if it is new.
    fn flex_of<T: Default>(&self, id: u32, what: impl Fn(&Flexing) -> T) -> T {
        self.flexing.get(&id).map(what).unwrap_or_default()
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

    /// Whether the player's jet slides along on its skin.
    fn scrapes(&self) -> bool {
        let me = self.world.player().id;
        (self.frame_events.impacts.iter()).any(|(id, hit)| *id == me && hit.rubbed_j_per_kg > 0.0)
    }

    /// Speed at which the player's jet ran into something this frame, m/s,
    /// if it was more than a scratch.
    fn ran_into(&self) -> Option<f64> {
        let me = self.world.player().id;
        (self.frame_events.impacts.iter())
            .filter(|(id, hit)| *id == me && hit.hurts() && hit.speed_mps > BUMP_MPS)
            .map(|(_, hit)| hit.speed_mps)
            .max_by(f64::total_cmp)
    }

    /// Puts the player's jet at this Mach number and height above the ground,
    /// with full power.
    pub fn start_at(&mut self, mach: f64, agl_m: f64, terrain: &Terrain) {
        let st = &mut self.world.player_mut().state;
        let at = st.render_pos_m();
        let altitude_m = terrain.height_at(at.x, at.z) + agl_m;
        let sound_mps = AtmosphereSample::at_altitude(altitude_m).speed_of_sound_mps;
        st.pos_ned_m.z = -altitude_m;
        st.vel_ned_mps = st.vel_ned_mps.normalize_or(DVec3::X) * (mach * sound_mps);
        st.mach = mach;
        self.inputs.throttle = 1.0;
        self.effects.clear();
        self.air.clear();
        self.flexing.clear();
        self.ears.clear();
        self.others_fire.clear();
        // Inputs alone no longer tell this flight.
        self.film = None;
        self.snap_camera();
    }

    /// Begins again at this place of the map.
    pub fn reset(&mut self, start: StartPlace, terrain: &Terrain) {
        self.film = (!self.online).then(|| Film::new(start));
        let airframe = Arc::clone(&self.world.airframe);
        let (state, start) = start.spawn(&airframe.spec, terrain);
        self.world = CombatWorld::new(airframe, state, 0x5047_16C0);
        self.equip();
        self.begin(start);
    }

    /// Hands the player a new jet at this place.
    fn begin(&mut self, start: StartPlace) {
        self.forget_ending();
        self.inputs = ControlInputs {
            fbw_mode: self.inputs.fbw_mode,
            ..start.inputs()
        };
        self.checklist = start == StartPlace::Parked;
        // Nobody arms a jet that stands among others.
        self.master_arm = start != StartPlace::Parked && self.armed();
        self.auto_start_s = None;
        (self.trouble, self.has_flown) = (None, false);
        self.pointer_key = TapHold::default();
        self.helper = Helper::default();
        self.horn_silent = false;
        self.cockpit.restart(&self.places());
        self.locked_target_id = None;
        self.hit_marker_s = 0.0;
        self.note = None;
        self.note_amber = false;
        self.effects.clear();
        self.air.clear();
        self.flexing.clear();
        self.ears.clear();
        self.others_fire.clear();
        self.snap_camera();
    }

    /// Cycles locked target strictly across aircraft currently detected on the player's radar,
    /// prioritizing hostiles ahead of friendlies.
    pub fn cycle_target(&mut self, terrain: &Terrain) {
        if !self.armed() || !self.powers(Device::Radar) {
            self.locked_target_id = None;
            return;
        }
        let ground = |x: f64, z: f64| terrain.height_at(x, z);
        let mut contacts = self
            .world
            .player_radar_contacts(self.locked_target_id, &ground);
        // Sort hostiles first, then nearest slant range, then id (without
        // pinning the current lock to index 0 so repeated presses cycle cleanly).
        contacts.sort_by(|a, b| {
            a.friendly
                .cmp(&b.friendly)
                .then_with(|| a.range_m.total_cmp(&b.range_m))
                .then_with(|| a.id.cmp(&b.id))
        });
        let detected_ids: Vec<u32> = contacts.into_iter().map(|c| c.id).collect();
        if detected_ids.is_empty() {
            self.locked_target_id = None;
            self.set_note("NO RADAR CONTACTS AHEAD", panel::NOTE_S, false);
            return;
        }
        let next_idx = self
            .locked_target_id
            .and_then(|cur| detected_ids.iter().position(|&id| id == cur))
            .map_or(0, |i| (i + 1) % detected_ids.len());
        self.locked_target_id = Some(detected_ids[next_idx]);
    }

    /// Explains why the AIM-9 seeker has no IR lock.
    fn aim9_no_lock_reason(&self) -> &'static str {
        let player = self.world.player();
        if let Some(tid) = self.locked_target_id
            && let Some(tgt) = self.world.aircraft_by_id(tid).filter(|a| a.is_alive())
        {
            let rel = tgt.state.pos_ned_m - player.state.pos_ned_m;
            let range = rel.length().max(1.0);
            let nose = (player.state.att * DVec3::X).normalize();
            let off_bore = nose.dot(rel / range).clamp(-1.0, 1.0).acos();
            let max_ir = tgt.ir_source().lock_range_m(player.state.pos_ned_m);
            let gimbal = self.world.aim9_spec.gimbal_limit_rad * 0.75;
            if range > max_ir {
                return "TOO FAR FOR AIM-9";
            }
            if off_bore > gimbal {
                return "POINT NOSE AT TARGET";
            }
        }
        "NO IR LOCK — TARGET IN CIRCLE"
    }

    /// Attempts to launch an AIM-9, respecting `require_missile_lock`.
    fn try_launch_aim9(&mut self, terrain: &Terrain) {
        let player = self.world.player();
        if player.aim9_count == 0 {
            self.set_note("NO AIM-9 LEFT", panel::NOTE_S, true);
            return;
        }
        if let Some(why) = self.missile_waits(StoreKind::Aim9m) {
            self.set_note(why, panel::NOTE_S, true);
            return;
        }
        let ground = |x: f64, z: f64| terrain.height_at(x, z);
        let seeker = self
            .world
            .player_seeker(self.locked_target_id, true, &ground);
        if self.require_missile_lock && seeker.locked_target_id.is_none() {
            let reason = self.aim9_no_lock_reason();
            self.set_note(reason, panel::NOTE_S, true);
            return;
        }
        self.pending_fire_missile = true;
        self.set_note("AIM-9 LAUNCHED", panel::NOTE_S, false);
    }

    /// Attempts to launch an AIM-120 with clear feedback when blocked.
    fn try_launch_aim120(&mut self, terrain: &Terrain) {
        let player = self.world.player();
        if player.aim120_count == 0 {
            self.set_note("NO AIM-120 LEFT", panel::NOTE_S, true);
            return;
        }
        if player.state.gear.weight_on_wheels {
            self.set_note("CANNOT LAUNCH ON GROUND", panel::NOTE_S, true);
            return;
        }
        if let Some(why) = self.missile_waits(StoreKind::Aim120c) {
            self.set_note(why, panel::NOTE_S, true);
            return;
        }
        let ground = |x: f64, z: f64| terrain.height_at(x, z);
        let contact = self.locked_target_id.and_then(|tid| {
            let contacts = self
                .world
                .player_radar_contacts(self.locked_target_id, &ground);
            contacts.into_iter().find(|c| c.id == tid)
        });
        if contact.is_some_and(|c| c.jammed) {
            self.set_note("TARGET JAMS — GET CLOSER", panel::NOTE_S, true);
            return;
        }
        if contact.is_some_and(|c| c.remembered) {
            self.set_note("RADAR LOST SIGHT OF IT", panel::NOTE_S, true);
            return;
        }
        let valid_lock = contact.is_some();
        if !valid_lock {
            self.locked_target_id = None;
            self.set_note("NO RADAR LOCK — PRESS TAB", panel::NOTE_S, true);
            return;
        }
        self.pending_fire_aim120 = true;
        self.set_note("AIM-120 LAUNCHED", panel::NOTE_S, false);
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

    /// Fires or drops the selected weapon, or says why not.
    fn fire_selected(&mut self, terrain: &Terrain) {
        if !self.armed() {
            return;
        }
        if !self.powers(Device::Stores) {
            self.set_note("NO WEAPON POWER", panel::NOTE_S, true);
        } else if !self.master_arm {
            self.set_note("MASTER ARM SAFE — PRESS N", panel::NOTE_S, true);
        } else {
            let player = self.world.player();
            let aim9s = player.aim9_count;
            let aim120s = player.aim120_count;
            let bombs = self.stores().count(StoreKind::Mk82);
            match self.hud_mode {
                HudMode::Nav => {
                    let locked_far = self
                        .locked_target_id
                        .and_then(|id| self.world.aircraft_by_id(id))
                        .filter(|a| a.is_alive())
                        .is_some_and(|t| {
                            (t.state.pos_ned_m - player.state.pos_ned_m).length() > 10_000.0
                        });
                    if aim120s > 0 && (locked_far || aim9s == 0) {
                        self.hud_mode = HudMode::Aim120;
                        self.try_launch_aim120(terrain);
                    } else if aim9s > 0 {
                        self.hud_mode = HudMode::Aim9;
                        self.try_launch_aim9(terrain);
                    } else if aim120s > 0 {
                        self.hud_mode = HudMode::Aim120;
                        self.try_launch_aim120(terrain);
                    } else if bombs > 0 {
                        self.hud_mode = HudMode::Bomb;
                        self.try_drop_bomb(terrain);
                    } else {
                        self.set_note("NO ORDNANCE LEFT", panel::NOTE_S, true);
                    }
                }
                HudMode::Gun => {
                    let ground = |x: f64, z: f64| terrain.height_at(x, z);
                    let seeker = self
                        .world
                        .player_seeker(self.locked_target_id, true, &ground);
                    if aim9s > 0
                        && (seeker.locked_target_id.is_some() || !self.require_missile_lock)
                    {
                        self.pending_fire_missile = true;
                        self.set_note("AIM-9 LAUNCHED", panel::NOTE_S, false);
                    } else if aim9s > 0 {
                        self.hud_mode = HudMode::Aim9;
                        let reason = self.aim9_no_lock_reason();
                        self.set_note(reason, panel::NOTE_S, true);
                    } else if aim120s > 0 {
                        self.hud_mode = HudMode::Aim120;
                        self.try_launch_aim120(terrain);
                    } else if bombs > 0 {
                        self.hud_mode = HudMode::Bomb;
                        self.set_note("NO MISSILES — SWITCHED TO BOMB", panel::NOTE_S, false);
                    } else {
                        self.set_note("NO MISSILES LEFT", panel::NOTE_S, true);
                    }
                }
                HudMode::Aim9 => self.try_launch_aim9(terrain),
                HudMode::Aim120 => self.try_launch_aim120(terrain),
                HudMode::Bomb => self.try_drop_bomb(terrain),
            }
        }
    }

    /// The second button on the panel releases as the first one does.
    fn step_second_button(&mut self, terrain: &Terrain) {
        let second = self.inputs.panel.on(Switch::AlternateRelease);
        if second && !std::mem::replace(&mut self.second_was_down, second) {
            self.fire_selected(terrain);
        }
        self.second_was_down = second;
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
        let nose = own.state.att * DVec3::X;
        self.steering
            .take(frame, may_steer, nose, self.camera.rad_per_px(), dt_s);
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
        let clamped_dt = frame_dt_s.min(0.1);
        let pace = server.as_ref().map_or(1.0, |c| c.time_scale());
        self.time_s += clamped_dt as f32;
        self.sky_elapsed_s += clamped_dt * self.sun_rate;
        self.accumulator_s = (self.accumulator_s + clamped_dt * pace).min(0.1);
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
        self.step_eclipse_film(clamped_dt);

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
        while self.accumulator_s >= SIM_DT_S && steps < 12 {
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
                };
                f.record(tick, self.world.wind);
            }
            if self.projector.is_none() {
                let was = self.ending.is_leaving();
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
        if gun_hit && self.hud_style == HudStyle::Tactical {
            self.hit_marker_s = HIT_MARKER_S;
        }
        if self.world.player_kills > kills_before && self.hud_style == HudStyle::Tactical {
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
        if self.eclipse_film.is_some()
            && let Some((shadow, place)) = self.eclipse()
        {
            // The film flies the jet.
            let st = &self.world.player().state;
            self.inputs = hold_in_shadow(st, &shadow, &place, &self.inputs);
            return PlayerCombatCommands {
                master_arm: self.master_arm,
                ..PlayerCombatCommands::default()
            };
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
        nav.radios.assisted = self.handling == Handling::Assisted;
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
    /// The livery of an aircraft of this flight.
    fn livery_of(&self, ac: &CombatAircraft) -> &str {
        // Its wreck stays behind when the player gets a new jet.
        if ac.id == self.world.player().id {
            return &self.squad.player;
        }
        let named = self.mission.as_ref().and_then(|m| m.livery_of(ac.id));
        self.squad.other(ac.id, ac.friendly, named)
    }

    /// The liveries in the air at this moment, and on the apron.
    pub fn dresses(&self) -> impl Iterator<Item = Dress> {
        let of = |ac: &CombatAircraft| (ac.airframe.spec.id.clone(), self.livery_of(ac).to_owned());
        let own = &self.world.airframe.spec.id;
        let parked = self
            .parked
            .first()
            .map(|_| (own.clone(), self.squad.wingmen.clone()));
        self.world.aircraft.iter().map(of).chain(parked)
    }

    fn parked_instances(&self, cam_pos: DVec3) -> Vec<AircraftInstance> {
        let spec = &self.world.airframe.spec;
        // Struts pressed a little; the shadow comes with the scenery.
        const SQUAT_M: f64 = 0.06;
        let livery = self.squad.numbers.of(&spec.id, &self.squad.wingmen);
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
                model: 0,
                livery,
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
        let mut night = self.sky.night(self.sky_elapsed_s);
        if let Some((_, place)) = self.eclipse() {
            night.eclipse = match &self.eclipse_film {
                Some(film) => film.eclipse(place.eclipse),
                None => place.eclipse,
            };
        }
        let palette = sky_palette(terrain, self.haze);
        self.count_targets(self.world.player().state.render_pos_m(), terrain);
        // Where the simulation has them, so what looks hidden is.
        let drift_m = self.world.clouds.drift_m();
        let drifted_s = drift_m.length() / self.day.wind.speed_mps.max(0.1);
        let clouds = CloudWeather {
            drift_m,
            time_s: self.world.clouds.time_s(),
            ..CloudWeather::new(&self.day, drifted_s)
        };

        let blend = self.blend();
        let player = self.world.player();
        let p_state = self.drawn_player(blend);
        let (hdg_rad, pitch_rad, roll_rad) = p_state.euler_rad();

        let jet_pos = p_state.render_pos_m();
        let jet_vel_render = frames::ned_to_render_vec(p_state.vel_ned_mps);
        let jet_rot = frames::sim_quat_to_render_gltf(p_state.att);
        let jet_basis = frames::sim_quat_to_render_basis(p_state.att);
        let anim = to_render_anim(&p_state.animation_state(&self.world.airframe.spec), 0.0, 0);

        let ground = |x: f64, z: f64| terrain.height_at(x, z);
        self.ramp.step(
            &self.world.airframe.spec,
            &p_state,
            self.inputs.panel.on(Switch::Chocks),
            self.online,
            dt_s,
        );
        self.note = self.note.map(|(n, s)| (n, s - dt_s)).filter(|n| n.1 > 0.0);
        if self.note.is_none() {
            self.note_amber = false;
        }
        self.camera.react(p_state.tas_mps, dt_s);
        let firing = self.pending_fire_gun && self.master_arm;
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
        self.body.alarmed = !sight.missiles.is_empty();
        self.camera.mode = self.ending.view(self.camera.mode);
        self.body.fear = self.ending.fear();
        let (right, up, forward) = jet_basis;
        let flies_to = seen_from_seat(jet_vel_render, right, up, forward);
        self.camera.gripped = self.ending.look(flies_to);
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
        let motion = Motion {
            firing: self.frame_events.player_gun_fired,
            released: self.frame_events.player_missile_launched
                || self.frame_events.player_bomb_dropped,
            ..scan::motion(&p_state, self.eye_point_local, touchdown_mps)
        };
        self.camera.look(&sight, &motion, dt_s);
        self.body.step(
            &Held {
                pitch: self.ending.haul(self.inputs.pitch as f32),
                roll: self.inputs.roll as f32,
                yaw: self.inputs.yaw as f32,
                throttle: self.inputs.throttle as f32,
                trigger: firing,
                gear_down: self.inputs.gear_down,
            },
            &Push {
                motion,
                wheels: self.shaking.wheels,
                joint: self.shaking.joint,
                look_turn_rad: self.camera.head.torso_yaw_rad(),
            },
            dt_s as f32,
        );
        // Outside, the view stays level when the jet begins to tumble.
        let (seen_rot, seen_basis) = if player.is_alive() || self.camera.mode.is_cockpit() {
            self.level_since = None;
            (jet_rot, jet_basis)
        } else {
            let heading = *self.level_since.get_or_insert(hdg_rad);
            let level = frames::quat_from_euler_ned(heading, 0.0, 0.0);
            (
                frames::sim_quat_to_render_gltf(level),
                frames::sim_quat_to_render_basis(level),
            )
        };
        let mut pose = self.camera.evaluate(
            jet_pos,
            jet_vel_render,
            seen_rot,
            seen_basis,
            self.eye_point_local,
            &ground,
            dt_s,
        );
        let risen = Vec3::Y * self.ending.risen_m() as f32;
        pose.pos_m += (jet_rot * risen).as_dvec3();
        pose.head_offset_m += risen;
        if pose.draw_cockpit {
            let seat = Vec3::Y * self.kit.seat_m as f32;
            pose.pos_m += (jet_rot * seat).as_dvec3();
            pose.head_offset_m += seat;
        }
        let outside = self
            .crash_demo
            .is_some_and(|d| matches!(d.0, CrashDemo::Chute | CrashDemo::Splash))
            && !self.ending.is_dark();
        let watched = player
            .escape
            .filter(|_| self.ending.is_drifting() || outside);
        if let Some(e) = watched {
            let at = pilot_at(&e, blend);
            self.chute_cam.film(&mut pose, &e, at, &ground, dt_s);
        }
        let shakes = motion.buffet;
        let pull = ((p_state.nz_g.abs() - 3.0) / 6.0).clamp(0.0, 1.0) as f32;
        self.rush = shakes.max(0.8 * pull);

        // The chase camera flies along, the others are passed by.
        let (ear_m, rides) = match self.camera.mode {
            CameraMode::FreeFly => (free_cam.pos_m, false),
            CameraMode::Flyby => (pose.pos_m, false),
            CameraMode::Cockpit | CameraMode::Padlock | CameraMode::Chase => (pose.pos_m, true),
        };
        self.rides = rides;
        // Whoever flies along never hears their own boom: the cone stays behind.
        let realistic = self.air.realistic;
        let mute = |a: &CombatAircraft| realistic && rides && a.is_player;
        let jets = self
            .world
            .aircraft
            .iter()
            .filter(|a| a.is_alive() && !mute(a));
        let noisy = jets.map(|a| Noisy {
            id: a.id,
            pos_m: a.state.render_pos_m(),
            vel_mps: frames::ned_to_render_vec(a.state.vel_ned_mps),
            mach: a.state.mach,
            ridden: a.is_player && rides,
        });
        self.boom = self.ears.listen(ear_m, noisy, dt_s);
        self.din = self.others_fire.listen(&self.world, ear_m);
        self.outruns_sound = !rides && p_state.mach > 1.0 && self.ears.outrun_by(player.id);
        self.engine_way = (0.0, 0.0);
        if realistic && !rides {
            let sound_mps = AtmosphereSample::at_altitude(p_state.altitude_m()).speed_of_sound_mps;
            if let Some(a) = arrival(ear_m, jet_pos, jet_vel_render, sound_mps) {
                let loud = (ENGINE_NEAR_M / a.distance_m.max(ENGINE_NEAR_M)).powf(0.8);
                self.engine_way = ((1.0 - loud) as f32, (a.pitch - 1.0) as f32);
            }
        }
        if self.boom > 0.0 {
            tracing::debug!("sonic boom, loudness {:.2}", self.boom);
            // The pilot feels little of it.
            let felt = if self.camera.mode.is_cockpit() {
                0.35
            } else {
                1.0
            };
            self.camera.strike(self.boom * felt);
        }
        if let Some(film) = &self.eclipse_film
            && watched.is_none()
        {
            let shot = film.shot(&Subject {
                jet_m: jet_pos,
                forward: jet_vel_render,
                sun: Vec3::from(sun_dir).as_dvec3(),
            });
            pose.pos_m = shot.pos_m;
            pose.basis = basis_along(shot.look);
            pose.vertical_fov_rad = shot.vertical_fov_deg.to_radians() as f32;
            pose.draw_cockpit = false;
            if film.roars_past(dt_s) {
                self.camera.strike(0.8);
            }
        }
        if watched.is_none() {
            self.camera.tremble(&mut pose, dt_s);
        }
        let scrapes = self.scrapes();
        let rolls = (p_state.gear.weight_on_wheels || scrapes) && player.is_alive();
        let over_ground = p_state.vel_ned_mps.truncate().length() as f32;
        self.shaking = self.tremor.step(
            self.time_s,
            &Forces {
                rolling_mps: rolls.then_some(over_ground),
                soft_ground: p_state.gear.soft_ground || scrapes,
                touchdown_mps: touchdown_mps.max(self.ran_into().unwrap_or(0.0)) as f32,
                afterburner: p_state.engine.afterburner as f32,
                rush: self.rush,
                cas_mps: p_state.cas_mps as f32,
                dread: self.ending.shake(),
            },
        );
        if rides {
            self.tremor.shake(&mut pose, self.camera.reaction);
        } else {
            // Heard from afar, only the engine carries.
            self.shaking = Heard::default();
        }
        let wind = frames::ned_to_render_vec(self.world.known_wind(p_state.pos_ned_m, &ground));
        let airspeed_mps = if rides {
            (jet_vel_render - wind).as_vec3()
        } else {
            Vec3::ZERO
        };

        self.eye = (pose.draw_cockpit).then(|| Eye::new(&pose, jet_rot, aspect));

        let mission_wp = self.mission.as_ref().and_then(|rt| {
            let idx = rt.latest.active_waypoint?;
            let wp = rt.desc.waypoints.get(idx)?;
            let pos = DVec3::new(wp.render_x_m, wp.altitude_m, wp.render_z_m);
            let rel = pos - pose.pos_m;
            let dist = rel.length() as f32;
            let bearing = (rel.x.atan2(-rel.z))
                .rem_euclid(std::f64::consts::TAU)
                .to_degrees() as f32;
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
                label: SteerName::new(&wp.label),
            })
        });

        let guide = self.mission.as_ref().and_then(|rt| {
            let wp = rt.desc.waypoints.get(rt.latest.active_waypoint?)?;
            let at = DVec3::new(wp.render_x_m, wp.altitude_m, wp.render_z_m);
            let (u, v, in_front) =
                project_world_to_uv(&pose.basis, pose.pos_m, pose.vertical_fov_rad, aspect, at)?;
            let rel = at - jet_pos;
            Some(HudGuide {
                uv: [u, v],
                in_front,
                distance_m: rel.x.hypot(rel.z) as f32,
                label: SteerName::new(&wp.label),
            })
        });

        let project = |at: DVec3| {
            project_world_to_uv(&pose.basis, pose.pos_m, pose.vertical_fov_rad, aspect, at)
                .filter(|&(_, _, in_front)| in_front)
                .map(|(u, v, _)| [u, v])
        };
        // With bombs selected the way to the range matters, not home.
        let to_range = (self.hud_mode == HudMode::Bomb)
            .then(|| {
                let marked = self.marked_spot(terrain).map(|at| (at, "LASER"));
                marked.or(self.range.center_m.map(|at| (at, "RANGE")))
            })
            .flatten()
            .map(|(at, label)| {
                let rel = at - pose.pos_m;
                HudSteerpoint {
                    screen_uv: project(at),
                    bearing_deg: (rel.x.atan2(-rel.z))
                        .rem_euclid(std::f64::consts::TAU)
                        .to_degrees() as f32,
                    distance_m: rel.length() as f32,
                    label: SteerName::new(label),
                }
            });
        let led = to_range.or(mission_wp).or_else(|| {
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
                    label: runway_name(af.heading_deg),
                }
            })
        });

        let steerpoint = self.steer_cue(led, pose.pos_m, project);

        // Live radar contacts (real aircraft in forward cone with terrain LOS), RWR and AIM-9 seeker.
        let power = self.panel_power();
        let powered = self.powers(Device::Radar);
        let radar_sim = if powered {
            self.world
                .player_radar_contacts(self.locked_target_id, &ground)
        } else {
            Vec::new()
        };
        // Drop radar lock honestly when the target leaves the radar picture or drops behind terrain.
        if let Some(tid) = self.locked_target_id
            && !radar_sim.iter().any(|c| c.id == tid)
        {
            let still_alive = self.world.aircraft_by_id(tid).is_some_and(|a| a.is_alive());
            self.locked_target_id = None;
            if still_alive && powered && self.hud_style == HudStyle::Tactical {
                self.note = Some(("LOCK LOST — TURN TO TARGET", panel::NOTE_S));
                self.note_amber = true;
            }
        }
        let contacts = self.drawn_contacts(&radar_sim);
        let radar_hostiles = radar_sim.iter().filter(|c| !c.friendly).count().min(255) as u8;
        let mut hud_contacts = [None; MAX_HUD_CONTACTS];
        let mut hc = 0;
        for c in radar_sim.iter().filter(|c| !c.locked) {
            if hc >= MAX_HUD_CONTACTS {
                break;
            }
            if let Some(ac) = self.world.aircraft_by_id(c.id).filter(|a| a.is_alive())
                && let Some([u, v]) = project(blend.aircraft(ac).render_pos_m())
            {
                hud_contacts[hc] = Some(HudRadarContact {
                    screen_u: u,
                    screen_v: v,
                    range_m: c.range_m as f32,
                    friendly: c.friendly && self.answers(c.id),
                });
                hc += 1;
            }
        }

        let rwr_sim = if self.powers(Device::Defence) {
            self.world.player_rwr_threats(&ground)
        } else {
            Vec::new()
        };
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
                symbol: TextLine::new(std::str::from_utf8(&th.symbol).unwrap_or("?")),
            });
        }

        let armed = self.powers(Device::Stores);
        let seeker =
            self.world
                .player_seeker(self.locked_target_id, self.master_arm && armed, &ground);
        self.seeker_tone = if armed && self.hud_mode == HudMode::Aim9 {
            seeker.tone
        } else {
            SeekerTone::Silent
        };

        let own_pose = BodyPose {
            pos_ned_m: p_state.pos_ned_m,
            vel_ned_mps: p_state.vel_ned_mps,
            att: p_state.att,
            ..player.pose()
        };
        // Both rails of the funnel pass where rounds of these ages are now.
        let mut funnel = [None; FUNNEL_POINTS];
        if self.hud_mode == HudMode::Gun && self.master_arm {
            for (k, point) in funnel.iter_mut().enumerate() {
                let f = k as f64 / (FUNNEL_POINTS - 1) as f64;
                let age = FUNNEL_AGES_S[0] + (FUNNEL_AGES_S[1] - FUNNEL_AGES_S[0]) * f;
                *point = funnel_round(&self.gun_trace, blend, age).and_then(|ned| {
                    let at = frames::ned_to_render_pos(ned);
                    Some(HudFunnelPoint {
                        uv: project(at)?,
                        half_span_rad: FUNNEL_HALF_SPAN_M / (at - pose.pos_m).length() as f32,
                    })
                });
            }
        }
        let bomb_fall = (self.hud_mode == HudMode::Bomb)
            .then(|| self.predict_bomb(&p_state, &ground))
            .flatten();
        let bombs_left = self.stores().count(StoreKind::Mk82);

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
                let gun_target = GunTarget {
                    pos_ned_m: tgt_state.pos_ned_m,
                    vel_ned_mps: tgt_state.vel_ned_mps,
                    ..tgt.gun_target()
                };
                let wind = self.world.known_wind(own_pose.pos_ned_m, &ground);
                let lcos = gun_sight(&self.world.gun_spec, &own_pose, &gun_target, wind);
                let gun_pipper_uv = match self.gun_sight {
                    GunSightMode::Lead => {
                        solve_gun_lead(&self.world.gun_spec, &own_pose, &gun_target, wind)
                            .and_then(|(aim, _)| project(frames::ned_to_render_pos(aim)))
                    }
                    GunSightMode::Lcos => {
                        lcos.and_then(|g| project(frames::ned_to_render_pos(g.point_ned_m)))
                    }
                };

                HudTargetCue {
                    screen_u: u,
                    screen_v: v,
                    in_front,
                    range_m: range_m as f32,
                    closure_mps: closure_mps as f32,
                    off_boresight_deg: off_bore_deg as f32,
                    gun_pipper_uv,
                    gun_hits: lcos.is_some_and(|g| g.miss_m < GUN_HIT_M) && range_m < GUN_RANGE_M,
                    friendly: tgt.friendly && tgt.answers,
                    jammed: radar_sim.iter().any(|c| c.locked && c.jammed),
                }
            });

        let nose = DVec3::from(jet_basis.2.map(f64::from));
        let radar_mode = self.hud_mode == HudMode::Aim120;
        let (zone, shoot) = if radar_mode {
            self.world
                .player_aim120_zone(self.locked_target_id, self.master_arm)
        } else {
            (seeker.dlz, seeker.in_shoot_zone)
        };
        let ir_max_range_m = self
            .locked_target_id
            .and_then(|id| self.world.aircraft_by_id(id))
            .filter(|a| a.is_alive())
            .map_or(0.0, |t| {
                t.ir_source().lock_range_m(p_state.pos_ned_m) as f32
            });
        let missile_cue = HudMissileCue {
            seeker_az_rad: seeker.seeker_az_rad as f32,
            seeker_el_rad: seeker.seeker_el_rad as f32,
            locked: seeker.locked_target_id.is_some(),
            in_shoot_zone: shoot,
            r_max_m: zone.r_max_m as f32,
            r_ne_m: zone.r_ne_m as f32,
            r_min_m: zone.r_min_m as f32,
            ir_max_range_m,
        };

        let page = self.page_text();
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
            // Iced probes tell too little.
            cas_kt: (p_state.cas_mps * p_state.systems.air.probe_share() * 1.943844) as f32,
            mach: p_state.mach as f32,
            altitude_m: p_state.altitude_m() as f32,
            agl_m: p_state.agl_m as f32,
            climb_mps: p_state.climb_rate_mps() as f32,
            nz_g: p_state.nz_g as f32,
            throttle: self.inputs.throttle as f32,
            afterburner: p_state.engine.afterburner as f32,
            fuel_kg: p_state.fuel_kg as f32,
            fuel_gauge_kg: Some(
                p_state
                    .systems
                    .fuel
                    .gauge_kg(&self.world.airframe.spec.systems.fuel, &self.inputs.panel)
                    as f32,
            ),
            gear_deploy: p_state.gear.deploy as f32,
            airbrake: p_state.fbw.surfaces.airbrake_frac as f32,
            fbw_normal: self.inputs.fbw_mode == FbwMode::Normal,
            autopilot: self.autopilot_text(),
            landing: self.landing_needles(),
            look: self.hud_look(page),
            heading_set_deg: (self.world.nav.heading_set_rad)
                .map(|h| h.to_degrees().rem_euclid(360.0) as f32),
            crashed: p_state.gear.crashed || player.damage.destroyed,
            vertical_fov_rad: pose.vertical_fov_rad,
            camera_label: pose.label,
            show_symbology: !matches!(self.camera.mode, CameraMode::Flyby | CameraMode::FreeFly)
                && !self.ending.is_running()
                && player.is_alive(),
            show_help: self.show_help,
            mode: self.hud_mode,
            master_arm: self.master_arm,
            armed: self.armed(),
            gun_rounds: player.gun.rounds_left,
            aim9_count: player.aim9_count,
            aim120_count: player.aim120_count,
            aim120_clock: (self.world.player_aim120_clock()).map(|(on, s)| (on, s as f32)),
            flares: player.flares_left,
            target: hud_target,
            contacts: hud_contacts,
            radar_hostiles,
            steerpoint,
            guide,
            missile: missile_cue,
            gun_cross_uv: (self.armed() && !self.camera.mode.is_cockpit())
                .then(|| {
                    let muzzle = DVec3::from_array(self.world.gun_spec.muzzle_body_m);
                    let far = p_state.att * (muzzle + DVec3::X * GUN_RANGE_M);
                    project(frames::ned_to_render_pos(p_state.pos_ned_m + far))
                })
                .flatten(),
            funnel,
            bomb: HudBomb {
                count: bombs_left,
                impact_uv: bomb_fall.and_then(|b| project(frames::ned_to_render_pos(b.pos_ned_m))),
                fall_s: bomb_fall.map_or(0.0, |b| b.fall_s as f32),
                arms: bomb_fall.is_some_and(|b| b.arms),
                result: self.bomb_result.map(|r| r.0),
            },
            gaze: self.camera.mode.is_cockpit().then(|| HudGaze {
                off_nose_rad: self.camera.head.off_nose_rad(),
                yaw_rad: self.camera.head.yaw_rad(),
                label: self.camera.focus.map_or("", |f| f.kind.label()),
                note: "",
            }),
            note: self.note.map_or("", |n| n.0),
            note_amber: self.note_amber,
            hit_marker: if self.hud_style == HudStyle::Tactical {
                (self.hit_marker_s / HIT_MARKER_S).clamp(0.0, 1.0) as f32
            } else {
                0.0
            },
            gun_sight: self.gun_sight,
            style: self.hud_style,
            steering: self.hud_steering(&pose, aspect, circle, nose),
            taxi_too_fast: self.ramp.too_fast,
            ground_mps: p_state.vel_ned_mps.truncate().length() as f32,
            ..HudState::default()
        };

        // Build complete WarningLamps & AvionicsState from real simulation state.
        let engine_fire = player.damage.on_fire;
        let [engine, right_engine] = self.engine_readouts();
        let engine_fail = [engine, right_engine].iter().flatten().any(|e| e.failed);
        let fuel_low = p_state.is_fuel_low(&self.world.airframe.spec);
        let flcs_fault = self.inputs.fbw_mode == FbwMode::Direct || player.damage.flcs_degraded;
        let stall = p_state.alpha_rad.to_degrees() > 21.0 && !p_state.gear.weight_on_wheels;
        let launch = rwr_sim.iter().any(|t| t.level >= 2);
        let bits = [engine_fail, fuel_low, stall, launch];
        let bits = (0u32..).zip(bits).fold(self.fault_bits(), |all, (k, on)| {
            all | u128::from(on) << (100 + k)
        });
        let master_caution = self.cockpit.caution(bits);
        let inside = self.part_lamps();
        let mut stores = StoresReadout {
            master_arm: self.master_arm,
            selected: match self.hud_mode {
                HudMode::Nav => SelectedWeapon::None,
                HudMode::Gun => SelectedWeapon::Gun,
                HudMode::Aim9 => SelectedWeapon::Aim9,
                HudMode::Aim120 => SelectedWeapon::Aim120,
                HudMode::Bomb => SelectedWeapon::Bomb,
            },
            gun_rounds: player.gun.rounds_left,
            aim9_count: player.aim9_count,
            aim9_carried: player.aim9_carried,
            aim120_count: player.aim120_count,
            aim120_carried: player.aim120_carried,
            bombs: bombs_left,
            seeker_lock: if radar_mode {
                self.locked_target_id.is_some()
            } else {
                seeker.locked_target_id.is_some()
            },
            flares: player.flares_left,
            chaff: player.flares_left,
            ..StoresReadout::default()
        };
        self.fill_stores(&mut stores);
        let mut avionics = AvionicsState {
            engine: engine.unwrap_or_default(),
            right_engine,
            contacts,
            threats,
            stores,
            lamps: WarningLamps {
                master_caution,
                engine_fire,
                engine_fail,
                fuel_low,
                flcs_fault: flcs_fault || inside.flcs_fault,
                stall,
                ..inside
            },
            elapsed_s: self.world.sim_time_s as f32,
            power,
            brightness: self.cockpit.brightness(&self.inputs.panel),
            booting: self.cockpit.booting(),
            screens: self.cockpit.views(self.hud_mode, self.armed()),
            lamp_test: self.cockpit.lamp_test(),
            systems: self.systems_readout(),
            test: self.test_readout(&p_state),
            recorder: self.recorder_readout(terrain),
            page,
            altimeter_off_m: self.world.nav.altimeter_off_m() as f32,
            ball_off_rad: 0.35 * (self.inputs.panel.knob(Switch::AttitudeTrim) - 0.5),
            ..AvionicsState::default()
        };

        self.fill_pages(&mut avionics);
        let films = self.fill_sensors(&mut avionics, pose.pos_m, terrain);

        let lit = self.powers(Device::ExteriorLights);
        // Helper collecting all visible external aircraft instances (skipping player in cockpit views).
        let collect_aircraft = |cam_pos: DVec3, include_player: bool| -> Vec<AircraftInstance> {
            let mut list = Vec::with_capacity(self.world.aircraft.len());
            let flying = self.world.aircraft.iter().filter(|a| a.is_alive());
            for ac in flying.chain(self.world.shown_wrecks()) {
                if ac.is_player && !include_player {
                    continue;
                }
                let drawn = if ac.is_player {
                    self.drawn_player(blend)
                } else {
                    blend.aircraft(ac)
                };
                let pos = drawn.render_pos_m();
                let rel = (pos - cam_pos).as_vec3();
                let turn = frames::sim_quat_to_render_gltf(drawn.att);
                if rel.length() > 35_000.0 {
                    continue;
                }
                let tips_empty = if ac.is_player {
                    self.stores().wingtips_empty()
                } else if !ac.stores.slots().is_empty() {
                    ac.stores.wingtips_empty()
                } else {
                    AIM9_PER_JET.saturating_sub(ac.aim9_count)
                };
                let mut anim = to_render_anim(
                    &ac.state.animation_state(&ac.airframe.spec),
                    self.wheels.get(&ac.id).map_or(0.0, |w| w.travel_m) as f32,
                    tips_empty,
                );
                anim.lights_off =
                    !ac.is_manned() || (ac.is_player && (!lit || self.eclipse_film.is_some()));
                anim.ejected = ac.state.ejection.is_some();
                anim.burnt = burnt(ac);
                anim.flex = self.flex_of(ac.id, Flexing::shape);
                anim.loose = loose_parts(ac, blend, pos, turn);
                let glance = self.glances.get(&ac.id).copied().unwrap_or_default();
                (anim.head_yaw_rad, anim.head_pitch_rad) = (glance.yaw_rad, glance.pitch_rad);
                if matches!(ac.remote, Remote::Puppet(_)) {
                    // The server says how its pilot has switched them.
                    anim.landing_light = panel::nose_lamp(&ac.last_inputs.panel);
                    anim.lamps = panel::lamps_of(&ac.last_inputs.panel);
                }
                if ac.is_player {
                    let head = &self.camera.head;
                    (anim.head_yaw_rad, anim.head_pitch_rad) = (head.yaw_rad(), head.pitch_rad());
                    anim.loadout = self.loadout as u8 + 1;
                    anim.stores_gone = self.stores().gone_mask();
                    anim.landing_light = self.lamp();
                    anim.lamps = self.jet_lamps();
                } else if let Some(loadout) = ac.stores.loadout {
                    anim.loadout = loadout as u8 + 1;
                    anim.stores_gone = ac.stores.gone_mask();
                } else if !ac.airframe.pair_in_model {
                    // The first loadout is the bare pair of AIM-9Ms.
                    anim.loadout = 1;
                    anim.stores_gone = (1 << tips_empty) - 1;
                }
                if ac.airframe.bays.is_some() && anim.bay_side_open + anim.bay_main_open <= 0.0 {
                    // Nothing to see behind shut doors but the tanks outside.
                    let tanks = tank_bits(if ac.is_player {
                        self.stores().slots()
                    } else {
                        ac.stores.slots()
                    });
                    if tanks == 0 {
                        anim.loadout = 0;
                    }
                    anim.stores_gone |= !tanks;
                }
                let slots = if ac.is_player {
                    self.stores().slots()
                } else {
                    ac.stores.slots()
                };
                anim.tanks_gone = built_in_tanks_gone(ac);
                let kind = &ac.airframe.spec.id;
                anim.stores_gone |= slots_torn(ac, slots, anim.loose.gone);
                list.push(AircraftInstance {
                    model: self.models.iter().position(|m| m == kind).unwrap_or(0) as u8,
                    livery: self.squad.numbers.of(kind, self.livery_of(ac)),
                    position_rel_m: rel,
                    rotation: turn,
                    anim,
                    forced_lod: None,
                    agl_m: Some(ac.state.agl_m as f32),
                });
            }
            list.extend(self.parked_instances(cam_pos));
            list
        };

        let ordnance = |cam_pos: DVec3| Ordnance {
            bombs: self
                .world
                .bombs
                .iter()
                .map(|b| FallingStore {
                    position_rel_m: (frames::ned_to_render_pos(blend.bomb(b)) - cam_pos).as_vec3(),
                    rotation: frames::sim_quat_to_render_gltf(b.att),
                    part: b.kind,
                })
                .collect(),
            range: self.range.props(&self.world.ground_targets),
            jumpers: jumpers(&self.world, blend, cam_pos, &ground),
        };

        let ships = || ShipScene {
            ships: self.world.ships.clone(),
            time_s: blend.age_s(self.clock_s()),
        };

        let ramp = |cam_pos: DVec3| {
            (self.ramp).scene(
                self.lamp(),
                &self.world.airframe.spec,
                &p_state,
                terrain,
                cam_pos,
            )
        };
        let people = |cam_pos: DVec3| self.ramp.people(terrain, cam_pos);

        if self.camera.mode == CameraMode::FreeFly {
            let mut sc = free_cam.scene(width, height);
            sc.view.sun_dir = sun_dir;
            sc.palette = palette;
            sc.aircraft = collect_aircraft(sc.camera_pos_m, true);
            sc.effects = self
                .effects
                .build_effect_scene(&self.world, blend, sc.camera_pos_m);
            let fire = rocket_fire(&self.world, blend, sc.camera_pos_m);
            sc.effects.particles.extend(fire);
            let eye = Viewer {
                pos_m: sc.camera_pos_m,
                forward: Vec3::from(sc.view.camera.forward),
                airspeed_mps,
                sun_dir: Vec3::from(sun_dir),
            };
            self.air
                .build(&self.world, blend, &p_state, &eye, &mut sc.effects.vapor);
            sc.ordnance = ordnance(sc.camera_pos_m);
            sc.ships = ships();
            sc.ramp = ramp(sc.camera_pos_m);
            sc.people = people(sc.camera_pos_m);
            sc.clouds = clouds;
            sc.night = night;
            sc.hud = Some(hud);
            sc.time_s = self.time_s;
            return sc;
        }

        let mut effects = self
            .effects
            .build_effect_scene(&self.world, blend, pose.pos_m);
        (effects.particles).extend(rocket_fire(&self.world, blend, pose.pos_m));
        let eye = Viewer {
            pos_m: pose.pos_m,
            forward: Vec3::from(pose.basis.forward),
            airspeed_mps,
            sun_dir: Vec3::from(sun_dir),
        };
        // Dust shows up as dark lines in the long shots of the film.
        if self.eclipse_film.is_none() {
            self.air
                .build(&self.world, blend, &p_state, &eye, &mut effects.vapor);
        }
        if pose.draw_cockpit {
            let own = |from: DVec3| {
                let all = collect_aircraft(jet_pos + from, true);
                let near = |a: &AircraftInstance| a.position_rel_m.length();
                all.into_iter().min_by(|a, b| near(a).total_cmp(&near(b)))
            };
            let filmed = films.and_then(own);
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
                people: people(pose.pos_m),
                cockpit: Some(CockpitInstance {
                    rotation: jet_rot,
                    head_offset_m: pose.head_offset_m,
                    g_effect: if self.g_vision {
                        // Lack of oxygen darkens the view as G does.
                        let air = &p_state.systems.air;
                        p_state.pilot_g_effect.max(air.hypoxia) as f32
                    } else {
                        0.0
                    },
                    fog: p_state.systems.air.blind() as f32,
                    controls: CockpitControls {
                        stick_pitch: self.body.stick().x,
                        stick_roll: self.body.stick().y,
                        yaw: self.body.stick().z,
                        throttle: self.body.throttle(),
                        canopy_open: anim.canopy_open,
                        gear_lever_down: self.body.lever_down(),
                        canopy_gone: p_state.ejection.is_some(),
                    },
                    hud,
                    avionics,
                    switches: self.cockpit.shown(),
                    lights: self.cabin_lights(),
                    // A steady camera would look into the collar of a body
                    // that swings far, so it swings less with it.
                    pilot: self
                        .shows_body()
                        .then(|| self.body.pose(0.4 + 0.6 * self.camera.head.feel.shake)),
                    filmed,
                    working: self.flex_of(player.id, |f| f.cockpit(self.shaking.wheels)),
                }),
                hud: None,
                effects,
                ui_overlay: None,
                dark: None,
                ordnance: ordnance(pose.pos_m),
                ships: ships(),
                ramp: ramp(pose.pos_m),
                clouds,
                night,
                film_look: self.eclipse_film.map_or(0.0, |f| f.look()),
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
                people: people(pose.pos_m),
                cockpit: None,
                hud: Some(hud),
                effects,
                ui_overlay: None,
                dark: None,
                ordnance: ordnance(pose.pos_m),
                ships: ships(),
                ramp: ramp(pose.pos_m),
                clouds,
                night,
                film_look: self.eclipse_film.map_or(0.0, |f| f.look()),
                studio: None,
                time_s: self.time_s,
            }
        }
    }
}

/// The name painted on a runway of this heading, `RWY34` for 340 degrees.
fn runway_name(heading_deg: f64) -> SteerName {
    let tens = (heading_deg / 10.0).round().rem_euclid(36.0) as u32;
    SteerName::new(&format!("RWY{:02}", if tens == 0 { 36 } else { tens }))
}

/// A boom quieter than this has come far enough to lose its edges.
const FAR_BOOM: f32 = 0.35;
/// Within this distance the engine is at its loudest, metres.
const ENGINE_NEAR_M: f64 = 45.0;

/// Moisture over a map: dry in the high desert, damp in the lowlands. All
/// figures are estimates; the cloud bases are where the renderer has them.
fn climate(terrain: &Terrain) -> Climate {
    let start = terrain.desc.free_flight;
    let (surface_humidity, cloud_base_m) = match terrain.desc.sky {
        SkyPreset::HighDesert => (0.32, 4_790.0),
        SkyPreset::Temperate => (0.72, 3_500.0),
        SkyPreset::Nordic => (0.76, 3_000.0),
    };
    Climate {
        surface_humidity,
        ground_m: terrain.height_at(start.x_m, start.z_m),
        cloud_base_m,
    }
}

/// Seconds the result of a bomb stays on the HUD.
const BOMB_RESULT_S: f64 = 7.0;
/// Seconds the hit-marker X stays around the gun cross after a gun hit.
const HIT_MARKER_S: f64 = 0.25;
/// Seconds the tactical kill notice stays on screen.
const KILL_NOTE_S: f64 = 2.5;
/// A round this close to a jet's centre hits it, metres, and the farthest a
/// shot is worth taking.
const GUN_HIT_M: f64 = 4.5;
const GUN_RANGE_M: f64 = 1_000.0;
/// Ages of the rounds that the funnel is drawn through, seconds.
const FUNNEL_AGES_S: [f64; 2] = [0.2, 1.4];
/// Half the wingspan the funnel is drawn for, metres.
const FUNNEL_HALF_SPAN_M: f32 = 4.73;

/// AIM-9 missiles a jet starts with, one per wingtip rail.
const AIM9_PER_JET: u8 = 2;

/// Where the funnel's imagined round of `age_s` is, between the two rounds
/// nearest to that age, NED metres.
fn funnel_round(trace: &GunTrace, blend: Blend, age_s: f64) -> Option<DVec3> {
    let mut newer = None;
    for r in trace.rounds() {
        let at = blend.projectile(r);
        if r.age_s >= age_s {
            let Some((age, from)) = newer else {
                return Some(at);
            };
            let f: f64 = (age_s - age) / (r.age_s - age);
            return Some(DVec3::lerp(from, at, f));
        }
        newer = Some((r.age_s, at));
    }
    None
}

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
        SkyPreset::Nordic => SkyPalette::nordic(),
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
        nozzle_apart: a.nozzle_apart,
        plume_apart: a.plume_apart,
        afterburner_plume: a.afterburner_plume,
        tailhook_deploy: a.tailhook_deploy,
        nozzle_vector_rad: a.nozzle_vector_rad,
        nozzle_yaw_rad: a.nozzle_yaw_rad,
        nozzle_split_rad: a.nozzle_split_rad,
        canard_l_rad: a.canard_l_rad,
        canard_r_rad: a.canard_r_rad,
        bay_side_open: a.bay_side_open,
        bay_main_open: a.bay_main_open,
        probe: a.probe,
        landing_light: LandingLight::Landing,
        ..AircraftAnim::default()
    }
}

/// Which wing tanks have left that are part of the jet's model, port and
/// starboard.
fn built_in_tanks_gone(ac: &CombatAircraft) -> [bool; 2] {
    let mut gone = [false; 2];
    if let Some(spec) = &ac.airframe.stores {
        let built_in = |k| spec.store(k).is_some_and(|s| s.part.as_deref() == Some(""));
        for s in ac.stores.slots().iter().filter(|s| !s.loaded) {
            if built_in(s.kind) {
                gone[usize::from(s.pos_body_m.y > 0.0)] = true;
            }
        }
    }
    gone
}

/// Bit of each slot that holds a fuel tank.
fn tank_bits(slots: &[sortie_sim::stores::Slot]) -> u32 {
    (slots.iter().enumerate())
        .filter(|(_, s)| s.kind.is_tank())
        .fold(0, |bits, (i, _)| bits | 1 << i)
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

    /// Flies `hold` for `s` seconds at 60 fps and gives the pilot's poses.
    fn ride(
        s: &mut FlightSession,
        terrain: &Terrain,
        seconds: f64,
        hold: ControlInputs,
    ) -> Vec<sortie_render::pilot_body::PilotPose> {
        let dt = 1.0 / 60.0;
        (0..(seconds / dt) as u32)
            .map(|_| {
                s.inputs = hold;
                s.step_sim(terrain, dt, None);
                s.build_scene(terrain, &FreeCamera::default_start(), 640, 360, dt);
                s.body.pose(1.0)
            })
            .collect()
    }

    #[test]
    fn the_pilots_body_feels_the_jet_and_sits_still_when_it_does() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let terrain = Terrain::load(&data.join("terrain/sierra")).expect("terrain");
        let jet = data.join("aircraft/f16c");
        let start = |on_runway| {
            FlightSession::new(
                AircraftSpec::load(&jet.join("aircraft.ron")).expect("f16c"),
                StoresSpec::load(&jet.join("stores.ron")).expect("stores"),
                0,
                &terrain,
                Vec3::new(0.0, 0.9, 4.4),
                if on_runway {
                    StartPlace::Runway
                } else {
                    StartPlace::Air
                },
                CameraMode::Cockpit,
            )
        };
        let widest = |all: &[sortie_render::pilot_body::PilotPose]| {
            all.iter().map(|p| p.tilt_rad.abs()).fold(0.0, f32::max)
        };
        let mut s = start(false);
        let level = s.inputs;
        let calm = ride(&mut s, &terrain, 4.0, level);
        let roll = ControlInputs { roll: 1.0, ..level };
        let rolling = ride(&mut s, &terrain, 0.6, roll);
        let after = ride(&mut s, &terrain, 1.5, level);
        let pull = ControlInputs {
            pitch: 1.0,
            ..level
        };
        let pulling = ride(&mut s, &terrain, 1.5, pull);
        assert!(widest(&calm[120..]) < 0.02, "{}", widest(&calm[120..]));
        assert!(widest(&rolling) > 0.03, "{}", widest(&rolling));
        // Rolling right carries the seat to the right: the body stays left.
        let first = rolling.iter().find(|p| p.tilt_rad.abs() > 0.02);
        assert!(first.is_some_and(|p| p.tilt_rad < 0.0));
        assert!(after.iter().any(|p| p.tilt_rad > 0.02));
        let low = pulling.iter().map(|p| p.push_m.y).fold(0.0, f32::min);
        assert!((-0.05..-0.015).contains(&low), "{low}");
        for w in [calm, rolling, after, pulling].concat().windows(2) {
            assert!((w[1].tilt_rad - w[0].tilt_rad).abs() < 0.025, "{w:?}");
            assert!(w[1].push_m.distance(w[0].push_m) < 0.012, "{w:?}");
        }

        let mut s = start(true);
        let parked = s.inputs;
        let sitting = ride(&mut s, &terrain, 5.0, parked);
        for w in sitting[180..].windows(2) {
            assert!((w[1].tilt_rad - w[0].tilt_rad).abs() < 5e-4, "{w:?}");
            assert!(w[1].push_m.distance(w[0].push_m) < 5e-4, "{w:?}");
        }
    }

    #[test]
    fn a_parked_jet_stops_the_players_and_it_is_told_felt_and_heard() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let terrain = Terrain::load(&data.join("terrain/sierra")).expect("sierra terrain");
        let jet = data.join("aircraft/f16c");
        let mut s = FlightSession::new(
            AircraftSpec::load(&jet.join("aircraft.ron")).expect("f16c"),
            StoresSpec::load(&jet.join("stores.ron")).expect("stores"),
            0,
            &terrain,
            Vec3::new(0.0, 0.9, 4.4),
            StartPlace::Runway,
            CameraMode::Cockpit,
        );
        // On the apron, rolling at the jet on stand 1 from its side.
        let field = s.pavements[0];
        let (across, along) = sortie_core::airfield::stand_m(1);
        let [x, z] = field.world_xz(across, along - 17.0);
        let st = &mut s.world.player_mut().state;
        st.pos_ned_m = DVec3::new(-z, x, st.pos_ned_m.z);
        st.vel_ned_mps = st.att * DVec3::X * 6.0;
        let hold = ControlInputs {
            throttle: 0.0,
            ..s.inputs
        };
        let (mut told, mut heard) = (false, 0.0_f32);
        for _ in 0..300 {
            ride(&mut s, &terrain, 1.0 / 60.0 + 1e-9, hold);
            told |= s.note.is_some_and(|n| n.0.contains("COLLISION"));
            heard = heard.max(s.audio_frame(false).touchdown);
        }
        let own = s.world.player();
        let p = own.state.render_pos_m();
        assert!(field.runway_space(p.x, p.z).1 < along - 5.0, "went through");
        assert!(told && heard > 0.9, "told {told}, heard {heard}");
        assert!(own.is_alive() && own.damage.airframe_hp < 0.99);
    }

    #[test]
    fn runways_are_named_by_their_heading() {
        for (heading, name) in [(340.0, "RWY34"), (73.0, "RWY07"), (358.0, "RWY36")] {
            assert_eq!(runway_name(heading).as_str(), name);
        }
    }

    #[test]
    fn a_jet_floats_on_the_sea_and_then_sinks() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let terrain = Terrain::load(&data.join("terrain/nordland")).expect("nordland");
        let jet = data.join("aircraft/f16c");
        let mut s = FlightSession::new(
            AircraftSpec::load(&jet.join("aircraft.ron")).expect("f16c"),
            StoresSpec::load(&jet.join("stores.ron")).expect("stores"),
            0,
            &terrain,
            Vec3::new(0.0, 0.9, 4.4),
            StartPlace::Runway,
            CameraMode::Cockpit,
        );
        let hold = s.inputs;
        ride(&mut s, &terrain, 1.0, hold);
        assert!(s.world.player().is_alive(), "on the runway");
        // A careful ditching on the open sea, without wheels.
        let hold = ControlInputs {
            gear_down: false,
            throttle: 0.0,
            pitch: 0.05,
            ..hold
        };
        let st = &mut s.world.player_mut().state;
        st.gear.deploy = 0.0;
        st.att = frames::quat_from_euler_ned(0.0, 8.0_f64.to_radians(), 0.0);
        st.omega_body_rad_s = DVec3::ZERO;
        st.vel_ned_mps = DVec3::new(74.0, 0.0, 0.8);
        st.pos_ned_m = DVec3::new(-60_000.0, -60_000.0, -2.6);
        ride(&mut s, &terrain, 5.0, hold);
        assert!(s.world.player().state.gear.over_water, "on the sea");
        assert!(s.world.player().is_alive(), "time to eject");
        ride(&mut s, &terrain, 50.0, hold);
        assert!(!s.world.player().is_alive(), "it stays afloat");
        // The sea goes on where the map ends.
        assert!(s.cover.is_water(-300_000.0, 0.0));
    }

    #[test]
    fn wings_bend_and_metal_clinks_in_a_hard_turn_only() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let terrain = Terrain::load(&data.join("terrain/sierra")).expect("terrain");
        let jet = data.join("aircraft/f16c");
        let mut s = FlightSession::new(
            AircraftSpec::load(&jet.join("aircraft.ron")).expect("f16c"),
            StoresSpec::load(&jet.join("stores.ron")).expect("stores"),
            0,
            &terrain,
            Vec3::new(0.0, 0.9, 4.4),
            StartPlace::Air,
            CameraMode::Cockpit,
        );
        let level = s.inputs;
        let mut fly = |hold: ControlInputs, seconds: f64| {
            let (mut work, mut groan, mut rise) = (0.0_f32, 0.0_f32, 0.0_f32);
            for _ in 0..(seconds * 60.0) as u32 {
                ride(&mut s, &terrain, 1.0 / 60.0 + 1e-9, hold);
                let heard = s.audio_frame(false).frame;
                work = work.max(heard.work[0]);
                groan = groan.max(heard.groan[0]);
                rise = rise.max(s.flex_of(s.world.player().id, Flexing::shape).wing_m[0]);
            }
            eprintln!("work {work:.2}, groan {groan:.2}, tip {rise:.3} m");
            (work, groan, rise)
        };
        fly(level, 2.0);
        let calm = fly(level, 3.0);
        let turn = fly(
            ControlInputs {
                pitch: 1.0,
                throttle: 1.0,
                ..level
            },
            2.0,
        );
        let roll = fly(ControlInputs { roll: 1.0, ..level }, 0.6);
        assert!(calm.0 < 0.05 && calm.1 == 0.0 && calm.2 < 0.03, "{calm:?}");
        assert!(turn.0 > 0.2 && turn.1 > 0.2 && turn.2 > 0.10, "{turn:?}");
        assert!(roll.0 > 0.1, "{roll:?}");
    }

    /// Largest difference between how far the jet moves in a frame and
    /// speed x time, as a fraction: (latest tick, as drawn).
    fn worst_step_error(refresh_hz: f64) -> (f64, f64) {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let terrain = Terrain::load(&data.join("terrain/sierra")).expect("terrain");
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
            StartPlace::Air,
            CameraMode::Chase,
        );
        let positions = |s: &FlightSession| {
            let p = s.world.player();
            [p.state.render_pos_m(), s.blend().aircraft(p).render_pos_m()]
        };
        s.step_sim(&terrain, 0.05, None);
        let mut last = positions(&s);
        let mut worst = [0.0_f64; 2];
        for k in 0..600 {
            // Frame times wander by 5%, as under a real vertical sync.
            let dt = (1.0 + 0.05 * (f64::from(k) * 2.399).sin()) / refresh_hz;
            s.step_sim(&terrain, dt, None);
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

    fn mission_session(id: &str) -> (Terrain, FlightSession) {
        mission_in("f16c", id)
    }

    /// The mission `id` in this kind of jet.
    pub(super) fn mission_in(jet: &str, id: &str) -> (Terrain, FlightSession) {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let missions = sortie_script::discover_missions(&data).expect("missions");
        let at = missions.iter().position(|m| m.desc.id == id).expect(id);
        let map = data.join("terrain").join(&missions[at].desc.theatre);
        let terrain = Terrain::load(&map).expect("map");
        let jet = data.join("aircraft").join(jet);
        let mut s = FlightSession::new(
            AircraftSpec::load(&jet.join("aircraft.ron")).expect("jet"),
            StoresSpec::load(&jet.join("stores.ron")).expect("stores"),
            0,
            &terrain,
            Vec3::ZERO,
            StartPlace::Air,
            CameraMode::Chase,
        );
        s.start_mission(at, &missions[at], &terrain).expect("start");
        (terrain, s)
    }

    #[test]
    fn a_film_shows_the_same_flight_at_any_speed() {
        let (terrain, mut s) = mission_session("13_coast_depot");
        for k in 0..1500_i32 {
            let t = f64::from(k);
            // Frames of 3 to 40 ms: some hold no tick, some hold four.
            let dt = 0.0215 + 0.0185 * (t * 2.399).sin();
            s.inputs.pitch = 0.12 + 0.25 * (t * 0.013).sin();
            s.inputs.roll = 0.3 * (t * 0.05).sin();
            s.inputs.throttle = 0.9;
            s.pending_fire_gun = k % 50 < 10;
            s.pending_fire_missile = k % 400 == 100;
            s.pending_deploy_flare = k % 90 == 0;
            s.pending_drop_bomb = k == 300 || k == 700;
            if k == 600 {
                s.world.wind = Wind::new(sortie_sim::wind::WindLevel::Strong, 9);
            }
            s.step_sim(&terrain, dt, None);
        }
        let film = s.take_film().expect("film");
        assert!((film.duration_s() - s.world.sim_time_s).abs() < 1e-6);

        let (_, mut again) = mission_session("13_coast_depot");
        again.show_film(film);
        for k in 0.. {
            if again.projector.as_ref().is_none_or(Projector::is_over) {
                break;
            }
            let speed = [1.0, 4.0, 0.25][k % 3];
            again.step_sim(&terrain, speed / 60.0, None);
        }
        let end = |s: &FlightSession| {
            let w = &s.world;
            let jets: Vec<_> = w
                .aircraft
                .iter()
                .map(|a| {
                    (
                        a.id,
                        a.state,
                        a.gun.rounds_left,
                        a.aim9_count,
                        a.flares_left,
                    )
                })
                .collect();
            let hits = (w.player_hits, w.player_kills, w.projectiles.len());
            (jets, hits, w.sim_time_s, s.stores().count(StoreKind::Mk82))
        };
        assert!(s.world.player().is_alive(), "the test pilot crashed");
        assert!(s.world.player().aim9_count < s.world.player().aim9_carried);
        assert_eq!(s.stores().used(StoreKind::Mk82), 2);
        assert_eq!(format!("{:?}", end(&again)), format!("{:?}", end(&s)));
    }

    /// A film starts with ships that are whole and ends with the same harm.
    #[test]
    fn a_film_burns_the_same_ship() {
        let fly = |plan: Option<ShipPlan>| {
            let (terrain, mut s) = mission_session("13_coast_depot");
            s.set_traffic(plan.into_iter().collect());
            let ground = |x: f64, z: f64| terrain.height_at(x, z);
            let mut mark = None;
            for k in 0..1500 {
                s.inputs.throttle = 0.7;
                if k == 60 {
                    s.pending_drop_bomb = true;
                    mark = s.bomb_impact(&s.world.player().state, &ground);
                }
                s.step_sim(&terrain, 1.0 / 60.0, None);
            }
            (terrain, s, frames::ned_to_render_pos(mark.expect("a mark")))
        };
        let (.., at) = fly(None);
        let plan = ShipPlan {
            kind: ShipKind::Warship,
            route: vec![(at.x - 500.0, at.z), (at.x + 500.0, at.z)],
            closed: false,
            speed_mps: 0.2,
            start_m: 500.0,
            guard: Default::default(),
        };
        let (terrain, mut s, _) = fly(Some(plan.clone()));
        let harm = s.world.ships[0].harm;
        assert!(harm.fire_m.is_some(), "missed: {harm:?}");

        let film = s.take_film().expect("film");
        let (_, mut again) = mission_session("13_coast_depot");
        again.set_traffic(vec![plan]);
        again.show_film(film);
        while !again.projector.as_ref().is_none_or(Projector::is_over) {
            again.step_sim(&terrain, 1.0 / 40.0, None);
        }
        assert_eq!(again.world.ships[0].harm, harm);
    }

    /// A crash demo of free flight, until the dark is over or time is up.
    /// Returns the seconds in the cockpit, in the dark and with sound in it.
    fn end_of(demo: CrashDemo, on: bool) -> (FlightSession, [f64; 3]) {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let terrain = Terrain::load(&data.join("terrain/sierra")).expect("sierra terrain");
        let jet = data.join("aircraft/f16c");
        let mut s = FlightSession::new(
            AircraftSpec::load(&jet.join("aircraft.ron")).expect("f16c"),
            StoresSpec::load(&jet.join("stores.ron")).expect("stores"),
            0,
            &terrain,
            Vec3::new(0.0, 0.9, 4.4),
            StartPlace::Air,
            CameraMode::Chase,
        );
        s.setup_crash_demo(demo, &terrain);
        s.ending.on = on;
        let (mut scene, mut dark, mut loud) = (0.0, 0.0, 0.0);
        let dt = 1.0 / 60.0 + 1e-9;
        for _ in 0..1_500 {
            let hold = s.inputs;
            ride(&mut s, &terrain, dt, hold);
            if s.ending.is_falling() {
                scene += dt;
                assert_eq!(s.camera.mode, CameraMode::Cockpit);
            }
            if s.ending.is_dark() {
                dark += dt;
                loud += if s.audio_frame(false).silent { 0.0 } else { dt };
            }
            if s.ending.is_over() {
                break;
            }
        }
        (s, [scene, dark, loud])
    }

    #[test]
    fn a_hopeless_dive_ends_in_the_cockpit_and_then_in_the_dark() {
        let (mut s, [scene, dark, loud]) = end_of(CrashDemo::Dive, true);
        assert!(!s.world.player().is_alive());
        assert!((1.0..5.0).contains(&scene), "{scene:.1} s of scene");
        assert!(
            (2.9..3.2).contains(&dark) && loud == 0.0,
            "{dark:.1} s dark"
        );
        s.take_new_jet(Start::Runway);
        assert!(s.feet_on_brakes, "it must not roll into the one in front");
        s.take_new_jet(Start::Air);
        assert!(!s.feet_on_brakes);
        assert_eq!(s.camera.mode, CameraMode::Chase, "the view is not back");
        assert!(!s.ending.is_running());

        let (s, [scene, dark, _]) = end_of(CrashDemo::Dive, false);
        assert!(!s.world.player().is_alive());
        assert_eq!((scene, dark), (0.0, 0.0), "it was turned off");
        assert_eq!(s.camera.mode, CameraMode::Chase);
    }

    #[test]
    fn leaving_the_jet_ends_in_the_dark_with_the_scene_on_or_off() {
        for on in [true, false] {
            let (s, [scene, dark, loud]) = end_of(CrashDemo::Eject, on);
            // One second in the jet, then the parachute if it is wanted.
            let took_s = s.time_s;
            let expected = if on { 18.0..20.5 } else { 4.0..6.0 };
            assert!(expected.contains(&took_s), "{took_s:.1} s, scene {on}");
            assert_eq!(scene, 0.0);
            assert!(
                (2.9..3.2).contains(&dark) && loud == 0.0,
                "{dark:.1} s dark"
            );
            let me = s.world.player();
            assert!(me.is_alive() && !me.is_manned(), "the jet flies on");
        }
    }

    #[test]
    fn a_landing_without_wheels_shows_no_scene() {
        let (s, [scene, dark, _]) = end_of(CrashDemo::Belly, true);
        assert!(s.world.player().is_alive());
        assert_eq!((scene, dark), (0.0, 0.0));
        assert_eq!(s.camera.mode, CameraMode::Chase);
    }

    #[test]
    fn smart_mission_start_picks_weapon_mode_and_auto_locks() {
        let (_, gunnery) = mission_session("03_gunnery");
        assert_eq!(gunnery.hud_mode, HudMode::Gun);
        assert!(gunnery.locked_target_id.is_some());

        let (_, missiles) = mission_session("04_missiles");
        assert_eq!(missiles.hud_mode, HudMode::Aim9);
        assert!(missiles.locked_target_id.is_some());

        let (_, bombing) = mission_session("06_bombing");
        assert_eq!(bombing.hud_mode, HudMode::Bomb);
        assert_eq!(bombing.locked_target_id, None);

        let (_, radar) = mission_session("15_radar_missiles");
        assert_eq!(radar.hud_mode, HudMode::Aim120);
        assert!(radar.locked_target_id.is_some());

        let (_, handling) = mission_session("00_handling");
        assert_eq!(handling.hud_mode, HudMode::Nav);
        assert_eq!(handling.locked_target_id, None);

        let (_, cold) = mission_session("02_cold_start");
        assert_eq!(cold.hud_mode, HudMode::Nav);
        assert_eq!(cold.locked_target_id, None);
        assert!(!cold.master_arm);

        let (_, intercept) = mission_session("02_intercept");
        assert_eq!(intercept.hud_mode, HudMode::Nav);
        assert_eq!(intercept.locked_target_id, None);

        let (_, eclipse) = mission_in("xf15", "21_moon_shadow");
        assert_eq!(eclipse.hud_mode, HudMode::Nav);
        assert_eq!(eclipse.locked_target_id, None);
        assert!(!eclipse.armed());
    }

    #[test]
    fn lead_and_lcos_gun_sights_project_on_opposite_sides_of_a_crossing_target() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let terrain = Terrain::load(&data.join("terrain/sierra")).expect("terrain");
        let jet = data.join("aircraft/f16c");
        let mut s = FlightSession::new(
            AircraftSpec::load(&jet.join("aircraft.ron")).expect("f16c"),
            StoresSpec::load(&jet.join("stores.ron")).expect("stores"),
            0,
            &terrain,
            Vec3::new(0.0, 0.9, 4.4),
            StartPlace::Air,
            CameraMode::Cockpit,
        );
        let p = s.world.player().state;
        let fwd = (p.att * DVec3::X).normalize();
        let right = (p.att * DVec3::Y).normalize();
        let heading = right.y.atan2(right.x);
        // Target 600 m dead ahead, crossing hard to the right at 200 m/s.
        let tgt_state = AircraftState::airborne(
            &s.world.airframe.spec,
            p.pos_ned_m + fwd * 600.0,
            heading,
            200.0,
            START_FUEL_FRACTION,
            1.0,
        );
        let tid = s.world.spawn_ai("DRONE", false, tgt_state, p.pos_ned_m);
        s.locked_target_id = Some(tid);
        s.hud_mode = HudMode::Gun;

        s.gun_sight = GunSightMode::Lead;
        let sc_lead = s.build_scene(&terrain, &FreeCamera::default_start(), 1280, 720, 0.0);
        let cue_lead = sc_lead
            .cockpit
            .expect("cockpit")
            .hud
            .target
            .expect("target");
        let lead_u = cue_lead.gun_pipper_uv.expect("lead pipper")[0];

        s.gun_sight = GunSightMode::Lcos;
        let sc_lcos = s.build_scene(&terrain, &FreeCamera::default_start(), 1280, 720, 0.0);
        let cue_lcos = sc_lcos
            .cockpit
            .expect("cockpit")
            .hud
            .target
            .expect("target");
        let lcos_u = cue_lcos.gun_pipper_uv.expect("lcos pipper")[0];

        assert!(
            lead_u > cue_lead.screen_u + 0.02,
            "lead circle must project ahead (right) of rightward-crossing target: {lead_u} vs {}",
            cue_lead.screen_u
        );
        assert!(
            lcos_u < cue_lcos.screen_u - 0.02,
            "LCOS pipper must project behind (left) of rightward-crossing target: {lcos_u} vs {}",
            cue_lcos.screen_u
        );
    }

    #[test]
    fn firing_safety_and_missile_lock_gating_give_clear_feedback() {
        let (terrain, mut s) = mission_session("00_handling");
        let blank_frame =
            || {
                sortie_input::InputMapper::new(sortie_input::InputConfig::default_profile())
                    .evaluate(&sortie_input::InputSnapshot::default(), 0.0, 0.0)
            };
        let press_action = |s: &mut FlightSession, action: ButtonAction| {
            let mut f = blank_frame();
            f.pressed[action.index()] = true;
            f.held[action.index()] = true;
            s.apply_action_frame(&f, &terrain);
        };

        // 1. Master arm safe blocks gun and missile with explicit note.
        s.master_arm = false;
        press_action(&mut s, ButtonAction::FireGun);
        assert!(!s.pending_fire_gun);
        assert_eq!(s.note.map(|n| n.0), Some("MASTER ARM SAFE — PRESS N"));

        // 2. Pulling gun trigger in NAV while armed switches to Gun and fires.
        s.master_arm = true;
        s.hud_mode = HudMode::Nav;
        press_action(&mut s, ButtonAction::FireGun);
        assert_eq!(s.hud_mode, HudMode::Gun);
        assert!(s.pending_fire_gun);

        // 3. Require missile lock ON blocks blind AIM-9 launch in Gun/Aim9 and switches to Aim9.
        s.require_missile_lock = true;
        s.pending_fire_missile = false;
        press_action(&mut s, ButtonAction::FireMissile);
        assert_eq!(s.hud_mode, HudMode::Aim9);
        assert!(!s.pending_fire_missile);
        assert_eq!(s.note.map(|n| n.0), Some("NO IR LOCK — TARGET IN CIRCLE"));

        // 4. Target too far -> explicit TOO FAR FOR AIM-9 note.
        let p = s.world.player().state;
        let fwd = (p.att * DVec3::X).normalize();
        let far_tgt = AircraftState::airborne(
            &s.world.airframe.spec,
            p.pos_ned_m + fwd * 14_000.0,
            0.0,
            220.0,
            START_FUEL_FRACTION,
            0.7,
        );
        let far_id = s.world.spawn_ai("FAR BANDIT", false, far_tgt, p.pos_ned_m);
        s.locked_target_id = Some(far_id);
        press_action(&mut s, ButtonAction::FireMissile);
        assert!(!s.pending_fire_missile);
        assert_eq!(s.note.map(|n| n.0), Some("TOO FAR FOR AIM-9"));

        // 5. Require missile lock OFF allows dumbfire launch.
        s.require_missile_lock = false;
        press_action(&mut s, ButtonAction::FireMissile);
        assert!(s.pending_fire_missile);
        assert_eq!(s.note.map(|n| n.0), Some("AIM-9 LAUNCHED"));

        // 6. Tab targeting prioritizes hostiles ahead of friendlies.
        let friend_state = AircraftState::airborne(
            &s.world.airframe.spec,
            p.pos_ned_m + fwd * 3_000.0,
            0.0,
            220.0,
            START_FUEL_FRACTION,
            0.7,
        );
        let _friend_id = s.world.spawn_ai("VIPER 2", true, friend_state, p.pos_ned_m);
        s.locked_target_id = None;
        s.cycle_target(&terrain);
        assert_eq!(
            s.locked_target_id,
            Some(far_id),
            "hostile must lock before nearer friendly"
        );

        // 7. No power blocks firing with NO WEAPON POWER.
        let (cold_terrain, mut cold) = mission_session("02_cold_start");
        cold.master_arm = true;
        let mut f = blank_frame();
        f.pressed[ButtonAction::FireGun.index()] = true;
        f.held[ButtonAction::FireGun.index()] = true;
        cold.apply_action_frame(&f, &cold_terrain);
        assert!(!cold.pending_fire_gun);
        assert_eq!(cold.note.map(|n| n.0), Some("NO WEAPON POWER"));
    }
}
