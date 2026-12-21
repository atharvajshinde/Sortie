//! Live playable flight session state, 120 Hz stepping and scene assembly.

use glam::{DVec3, Vec3};
use sortie_input::ActionFrame;
use sortie_render::aircraft::{AircraftAnim, AircraftInstance, CockpitControls, CockpitInstance};
use sortie_render::avionics::{
    AvionicsState, EngineReadout, MAX_CONTACTS, RadarContact, SelectedWeapon, StoresReadout,
};
use sortie_render::camera::direction;
use sortie_render::hud::{HudAim9Cue, HudMode, HudState, HudSteerpoint};
use sortie_render::scene::Scene;
use sortie_render::sky::{SkyPalette, SkyView};
use sortie_sim::SIM_DT_S;
use sortie_sim::aircraft::{AircraftSpec, AircraftState, ControlInputs, step_aircraft};
use sortie_sim::animation::AircraftAnimationState;
use sortie_sim::fbw::FbwMode;
use sortie_sim::frames;
use sortie_terrain::Terrain;

use crate::cameras::{CameraMode, CameraRig, FreeCamera};
use crate::input::apply_flight_axes;

/// Live playable F-16C flight session over Sierra Range.
pub struct FlightSession {
    pub spec: AircraftSpec,
    pub state: AircraftState,
    pub inputs: ControlInputs,
    pub camera: CameraRig,
    pub hud_mode: HudMode,
    pub master_arm: bool,
    pub show_help: bool,
    accumulator_s: f64,
    eye_point_local: Vec3,
    time_s: f32,
}

impl FlightSession {
    /// Creates a new flight session either airborne or on Sierra Range AFB RWY 34.
    pub fn new(
        spec: AircraftSpec,
        terrain: &Terrain,
        eye_point_local: Vec3,
        start_on_runway: bool,
        initial_camera: CameraMode,
    ) -> Self {
        let state = if start_on_runway {
            spawn_on_airfield(&spec, terrain)
        } else {
            spawn_airborne_sierra(&spec)
        };
        let inputs = ControlInputs {
            throttle: if start_on_runway { 0.0 } else { 0.78 },
            gear_down: start_on_runway,
            ..ControlInputs::default()
        };
        let render_pos = state.render_pos_m();
        let (_, _, fwd) = frames::sim_quat_to_render_basis(state.att);
        let fwd_d = DVec3::new(f64::from(fwd[0]), f64::from(fwd[1]), f64::from(fwd[2]));
        Self {
            spec,
            state,
            inputs,
            camera: CameraRig::new(initial_camera, render_pos, fwd_d),
            hud_mode: HudMode::Nav,
            master_arm: true,
            show_help: true,
            accumulator_s: 0.0,
            eye_point_local,
            time_s: 0.0,
        }
    }

    /// Resets the aircraft to the airborne Owens Valley spawn.
    pub fn reset_airborne(&mut self) {
        self.state = spawn_airborne_sierra(&self.spec);
        self.inputs = ControlInputs {
            throttle: 0.78,
            gear_down: false,
            fbw_mode: self.inputs.fbw_mode,
            ..ControlInputs::default()
        };
        self.snap_camera();
    }

    /// Resets the aircraft to Sierra Range AFB Runway 34.
    pub fn reset_runway(&mut self, terrain: &Terrain) {
        self.state = spawn_on_airfield(&self.spec, terrain);
        self.inputs = ControlInputs {
            throttle: 0.0,
            gear_down: true,
            fbw_mode: self.inputs.fbw_mode,
            ..ControlInputs::default()
        };
        self.snap_camera();
    }

    fn snap_camera(&mut self) {
        let render_pos = self.state.render_pos_m();
        let (_, _, fwd) = frames::sim_quat_to_render_basis(self.state.att);
        let fwd_d = DVec3::new(f64::from(fwd[0]), f64::from(fwd[1]), f64::from(fwd[2]));
        self.camera.snap_to_jet(render_pos, fwd_d);
    }

    /// Applies an evaluated [`ActionFrame`] to continuous flight inputs.
    pub fn apply_action_frame(&mut self, frame: &ActionFrame) {
        apply_flight_axes(frame, &mut self.inputs);
    }

    /// Advances the fixed-timestep 120 Hz flight simulation.
    pub fn step_sim(&mut self, terrain: &Terrain, frame_dt_s: f64) {
        self.time_s += frame_dt_s.min(0.1) as f32;
        self.accumulator_s = (self.accumulator_s + frame_dt_s.min(0.1)).min(0.1);
        let ground = |x: f64, z: f64| terrain.heightfield.height_at(x, z);
        let mut steps = 0;
        while self.accumulator_s >= SIM_DT_S && steps < 12 {
            step_aircraft(
                &self.spec,
                &mut self.state,
                &self.inputs,
                DVec3::ZERO,
                &ground,
                SIM_DT_S,
            );
            self.accumulator_s -= SIM_DT_S;
            steps += 1;
        }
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
        let sun_dir = direction(118f32.to_radians(), 28f32.to_radians());
        let (hdg_rad, pitch_rad, roll_rad) = self.state.euler_rad();

        let jet_pos = self.state.render_pos_m();
        let jet_vel_render = frames::ned_to_render_vec(self.state.vel_ned_mps);
        let jet_rot = frames::sim_quat_to_render_gltf(self.state.att);
        let jet_basis = frames::sim_quat_to_render_basis(self.state.att);
        let anim = to_render_anim(&self.state.animation_state(&self.spec));
        let agl_m = Some(self.state.agl_m as f32);

        let ground = |x: f64, z: f64| terrain.heightfield.height_at(x, z);
        let pose = self.camera.evaluate(
            jet_pos,
            jet_vel_render,
            jet_rot,
            jet_basis,
            self.eye_point_local,
            None,
            &ground,
            dt_s,
        );

        let steerpoint = terrain.desc.airfields.first().map(|af| {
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
        });

        // Scan real aircraft only — empty world produces zero radar contacts.
        let radar_contacts_sim = sortie_sim::sensors::scan_radar(
            self.state.pos_ned_m,
            self.state.vel_ned_mps,
            self.state.att,
            &[],
            None,
            sortie_sim::sensors::DEFAULT_RADAR_RANGE_M,
        );
        let mut contacts = [None; MAX_CONTACTS];
        for (slot, c) in contacts.iter_mut().zip(radar_contacts_sim.iter()) {
            *slot = Some(RadarContact {
                azimuth_rad: c.azimuth_rad as f32,
                elevation_rad: c.elevation_rad as f32,
                range_m: c.range_m as f32,
                closure_mps: c.closure_mps as f32,
                locked: c.locked,
                friendly: c.friendly,
            });
        }

        let hud = HudState {
            heading_deg: hdg_rad.to_degrees() as f32,
            pitch_rad: pitch_rad as f32,
            roll_rad: roll_rad as f32,
            alpha_rad: self.state.alpha_rad as f32,
            beta_rad: self.state.beta_rad as f32,
            cas_kt: (self.state.cas_mps * 1.943844) as f32,
            mach: self.state.mach as f32,
            altitude_m: self.state.altitude_m() as f32,
            agl_m: self.state.agl_m as f32,
            climb_mps: self.state.climb_rate_mps() as f32,
            nz_g: self.state.nz_g as f32,
            throttle: self.inputs.throttle as f32,
            afterburner: self.state.engine.afterburner as f32,
            fuel_kg: self.state.fuel_kg as f32,
            gear_deploy: self.state.gear.deploy as f32,
            airbrake: self.state.fbw.surfaces.airbrake_frac as f32,
            fbw_normal: self.inputs.fbw_mode == FbwMode::Normal,
            crashed: self.state.gear.crashed,
            vertical_fov_rad: pose.vertical_fov_rad,
            camera_label: pose.label,
            show_help: self.show_help,
            mode: self.hud_mode,
            master_arm: self.master_arm,
            gun_rounds: 511,
            aim9_count: 2,
            flares: 30,
            target: None,
            steerpoint,
            aim9: HudAim9Cue::default(),
        };

        if self.camera.mode == CameraMode::FreeFly {
            let mut sc = free_cam.scene(width, height);
            let rel = (jet_pos - sc.camera_pos_m).as_vec3();
            if rel.length() < 30_000.0 {
                sc.aircraft.push(AircraftInstance {
                    position_rel_m: rel,
                    rotation: jet_rot,
                    anim,
                    forced_lod: None,
                    agl_m,
                });
            }
            sc.hud = Some(hud);
            sc.time_s = self.time_s;
            return sc;
        }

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
                palette: SkyPalette::SIERRA_MORNING,
                show_terrain: true,
                test_mesh: None,
                aircraft: Vec::new(),
                cockpit: Some(CockpitInstance {
                    rotation: jet_rot,
                    controls: CockpitControls {
                        stick_pitch: self.inputs.pitch as f32,
                        stick_roll: self.inputs.roll as f32,
                        yaw: self.inputs.yaw as f32,
                        throttle: self.inputs.throttle as f32,
                        canopy_open: anim.canopy_open,
                    },
                    hud,
                    avionics: AvionicsState {
                        engine: EngineReadout {
                            rpm_frac: self.state.engine.n2 as f32,
                            egt_c: self.state.engine.egt_c as f32,
                            nozzle_open: self.state.engine.nozzle_open as f32,
                            fuel_flow_kg_s: self.state.engine.fuel_flow_kg_s as f32,
                            running: self.state.engine.running,
                        },
                        contacts,
                        stores: StoresReadout {
                            master_arm: self.master_arm,
                            selected: match self.hud_mode {
                                HudMode::Nav => SelectedWeapon::None,
                                HudMode::Gun => SelectedWeapon::Gun,
                                HudMode::Aim9 => SelectedWeapon::Aim9,
                            },
                            gun_rounds: 511,
                            aim9_count: 2,
                            seeker_lock: false,
                            flares: 30,
                            chaff: 30,
                        },
                        ..AvionicsState::default()
                    },
                }),
                hud: None,
                ui_overlay: None,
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
                palette: SkyPalette::SIERRA_MORNING,
                show_terrain: true,
                test_mesh: None,
                aircraft: vec![AircraftInstance {
                    position_rel_m: (jet_pos - pose.pos_m).as_vec3(),
                    rotation: jet_rot,
                    anim,
                    forced_lod: None,
                    agl_m,
                }],
                cockpit: None,
                hud: Some(hud),
                ui_overlay: None,
                time_s: self.time_s,
            }
        }
    }
}

/// Converts simulation animation angles into renderer animation values.
pub fn to_render_anim(a: &AircraftAnimationState) -> AircraftAnim {
    AircraftAnim {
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

/// Spawns an F-16C airborne over Owens Valley heading toward Mt. Whitney.
pub fn spawn_airborne_sierra(spec: &AircraftSpec) -> AircraftState {
    // Spawn above Owens Valley near Sierra Range AFB, 2,250 m MSL, 230 m/s (~445 kt),
    // heading 302 deg straight towards Alabama Hills & Mt. Whitney (4,418 m).
    let pos_ned = frames::render_to_ned_pos(DVec3::new(11800.0, 2250.0, 10600.0));
    AircraftState::airborne(spec, pos_ned, 302f64.to_radians(), 230.0, 0.65, 0.78)
}

/// Spawns an F-16C parked near the southern threshold of Sierra Range AFB RWY 34.
pub fn spawn_on_airfield(spec: &AircraftSpec, terrain: &Terrain) -> AircraftState {
    if let Some(af) = terrain.desc.airfields.first() {
        let hdg = af.heading_deg.to_radians();
        // Start near the southern threshold (1,250 m aft of runway center) facing down RWY 34.
        let fx = hdg.sin();
        let fz = -hdg.cos();
        let start_x = af.center_x_m - fx * (af.length_m * 0.42);
        let start_z = af.center_z_m - fz * (af.length_m * 0.42);
        AircraftState::on_runway(spec, start_x, start_z, af.elevation_m, hdg, 0.65)
    } else {
        spawn_airborne_sierra(spec)
    }
}
