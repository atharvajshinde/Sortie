//! How a flight begins: the jet and what it carries, a mission, a free or an
//! online flight, and starting again.

use glam::{DQuat, DVec3, Vec3};
use sortie_core::ships::Ship;
use sortie_core::sky_state::SkyState;
use sortie_net::protocol::Start;
use sortie_render::airbase::parked_jets;
use sortie_render::hud::{GunSightMode, HudMode, HudStyle};
use sortie_script::{MissionRuntime, PlayerStart, ScriptError, desc::MissionEntry};
use sortie_sim::aircraft::{AircraftSpec, ControlInputs};
use sortie_sim::airframe::Airframe;
use sortie_sim::atmosphere::AtmosphereSample;
use sortie_sim::clouds::Clouds;
use sortie_sim::combat::{CombatTickEvents, CombatWorld};
use sortie_sim::frames;
use sortie_sim::gun::GunTrace;
use sortie_sim::missile::SeekerTone;
use sortie_sim::moisture::Climate;
use sortie_sim::stores::{StoreKind, StoresSpec};
use sortie_sim::systems::{Failures, Groups, Handling, Helper};
use sortie_terrain::{SkyPreset, Terrain};
use std::collections::HashMap;
use std::sync::Arc;

use super::chute_cam::ChuteCam;
use super::ending::Ending;
use super::test_kit::TestKit;
use super::{FlightSession, screens};
use crate::airflow::Airflow;
use crate::boom::Ears;
use crate::cameras::{CameraMode, CameraRig};
use crate::cockpit::Cockpit;
use crate::effects_sim::CombatEffects;
use crate::film::Film;
use crate::marks::Examiner;
use crate::night_film::{FilmScript, NightFilm};
use crate::others_fire::{Din, OthersFire};
use crate::pilot::body::Body;
use crate::ramp::Ramp;
use crate::range::Range;
use crate::start_place::StartPlace;
use crate::steering::Steering;
use crate::tap_hold::TapHold;
use crate::thunder::Thunder;
use crate::tremor::{Heard, Tremor};
use crate::wardrobe::Squad;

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
        let span_m = spec.aero.wingspan_m;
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
            camera: CameraRig::new(initial_camera, render_pos, fwd_d).sized(span_m),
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
            night_film: None,
            wants_film: true,
            reel: None,
            tour: None,
            active_mission_idx: None,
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
            chute_fired: false,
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
            cinema: false,
            eye: None,
            pointer_at: None,
            pointer_key: TapHold::default(),
            view_note: (0.0, 0.0),
            wanted_pointer: false,
            checklist: start == StartPlace::Parked,
            auto_start_s: None,
            handling: Handling::default(),
            own: Groups::NONE,
            trouble: None,
            has_flown: false,
            failures: Failures::default(),
            helper: Helper::default(),
            examiner: Examiner::default(),
            hint: false,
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
        self.night_film = FilmScript::load(&entry.dir).map(NightFilm::new);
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

    /// The server gave the player another jet, somewhere else.
    pub(super) fn take_new_jet(&mut self, start: Start) {
        self.new_jet = true;
        self.forget_ending();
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
    pub(super) fn begin(&mut self, start: StartPlace) {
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
        (self.examiner, self.hint) = (Examiner::default(), false);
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
}

/// Moisture over a map: dry in the high desert, damp in the lowlands. All
/// figures are estimates; the cloud bases are where the renderer has them.
fn climate(terrain: &Terrain) -> Climate {
    let start = terrain.desc.free_flight;
    let (surface_humidity, cloud_base_m) = match terrain.desc.sky {
        SkyPreset::HighDesert => (0.32, 4_790.0),
        SkyPreset::Temperate => (0.72, 3_500.0),
        SkyPreset::Nordic => (0.76, 3_000.0),
        SkyPreset::HighMountain => (0.55, 5_300.0),
    };
    Climate {
        surface_humidity,
        ground_m: terrain.height_at(start.x_m, start.z_m),
        cloud_base_m,
    }
}
