//! Sortie: a modern jet combat flight simulator.
//!
//! Launches directly into playable F-16C Block 50 flight over the real-world
//! Sierra Range (Owens Valley & Mt. Whitney) with 120 Hz 6-DOF + FLCS
//! fly-by-wire physics, modern fighter HUD, Chase & Cockpit views, and
//! keyboard/joystick controls. Pass `--scene sky|lit-mesh|terrain` for
//! deterministic renderer verification & benchmark modes.

#![forbid(unsafe_code)]

mod cli;

use std::process::ExitCode;
use std::time::{Duration, Instant};

use glam::{DVec3, Vec3};
use sdl2::event::{Event, WindowEvent};
use sdl2::joystick::Joystick;
use sdl2::keyboard::{Keycode, Scancode};
use sortie_assets::{AircraftAssetTier, load_cockpit, load_external_bundle};
use sortie_gl::{GlWindow, WindowConfig, WindowError};
use sortie_render::QualityTier;
use sortie_render::Renderer;
use sortie_render::aircraft::{AircraftAnim, AircraftInstance, CockpitControls, CockpitInstance};
use sortie_render::avionics::{AvionicsState, EngineReadout};
use sortie_render::camera::{CameraBasis, direction};
use sortie_render::capture;
use sortie_render::hud::HudState;
use sortie_render::profiler::ProfilerSummary;
use sortie_render::scene::Scene;
use sortie_render::sky::{SkyPalette, SkyView};
use sortie_sim::SIM_DT_S;
use sortie_sim::aircraft::{AircraftSpec, AircraftState, ControlInputs, step_aircraft};
use sortie_sim::animation::AircraftAnimationState;
use sortie_sim::fbw::FbwMode;
use sortie_sim::frames;
use sortie_terrain::Terrain;

use crate::cli::{Command, Options};

#[derive(Debug, thiserror::Error)]
enum AppError {
    #[error("SDL initialisation failed: {0}")]
    Sdl(String),
    #[error(transparent)]
    Window(#[from] WindowError),
    #[error(transparent)]
    Render(#[from] sortie_render::RenderError),
    #[error(transparent)]
    Gl(#[from] sortie_gl::GlError),
    #[error(transparent)]
    Capture(#[from] capture::CaptureError),
    #[error(transparent)]
    Terrain(#[from] sortie_terrain::TerrainError),
    #[error(transparent)]
    Sim(#[from] sortie_sim::SimError),
    #[error(transparent)]
    Asset(#[from] sortie_assets::AssetError),
    #[error("data directory not found (set SORTIE_DATA or run from repo root)")]
    MissingDataDir,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CameraMode {
    Chase,
    CockpitHud,
    FreeFly,
}

impl CameraMode {
    fn next(self) -> Self {
        match self {
            Self::Chase => Self::CockpitHud,
            Self::CockpitHud => Self::FreeFly,
            Self::FreeFly => Self::Chase,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Chase => "CHASE",
            Self::CockpitHud => "HUD",
            Self::FreeFly => "FREE",
        }
    }
}

/// Interactive free-fly camera for inspecting terrain.
#[derive(Debug, Clone)]
struct FreeCamera {
    pos_m: DVec3,
    heading_rad: f32,
    pitch_rad: f32,
}

impl FreeCamera {
    fn default_start() -> Self {
        Self {
            pos_m: DVec3::new(12400.0, 2050.0, 11200.0),
            heading_rad: 302f32.to_radians(),
            pitch_rad: -5.5f32.to_radians(),
        }
    }

    fn update(&mut self, keys: &sdl2::keyboard::KeyboardState<'_>, dt_s: f64, ground_y: f64) {
        let forward_in = f64::from(keys.is_scancode_pressed(Scancode::W))
            - f64::from(keys.is_scancode_pressed(Scancode::S));
        let strafe_in = f64::from(keys.is_scancode_pressed(Scancode::D))
            - f64::from(keys.is_scancode_pressed(Scancode::A));
        let climb_in = f64::from(keys.is_scancode_pressed(Scancode::Space))
            - f64::from(keys.is_scancode_pressed(Scancode::C));
        let yaw_in = f64::from(keys.is_scancode_pressed(Scancode::Right))
            - f64::from(keys.is_scancode_pressed(Scancode::Left));
        let pitch_in = f64::from(keys.is_scancode_pressed(Scancode::Up))
            - f64::from(keys.is_scancode_pressed(Scancode::Down));

        let turn_rate = 1.2_f32;
        self.heading_rad = (self.heading_rad + yaw_in as f32 * turn_rate * dt_s as f32)
            .rem_euclid(std::f32::consts::TAU);
        self.pitch_rad = (self.pitch_rad + pitch_in as f32 * turn_rate * dt_s as f32)
            .clamp(-82f32.to_radians(), 82f32.to_radians());

        let speed_mps = if keys.is_scancode_pressed(Scancode::LShift)
            || keys.is_scancode_pressed(Scancode::RShift)
        {
            650.0
        } else {
            220.0
        };
        let basis = CameraBasis::from_heading_pitch(self.heading_rad, self.pitch_rad);
        let fwd = DVec3::new(
            f64::from(basis.forward[0]),
            f64::from(basis.forward[1]),
            f64::from(basis.forward[2]),
        );
        let right = DVec3::new(
            f64::from(basis.right[0]),
            f64::from(basis.right[1]),
            f64::from(basis.right[2]),
        );
        self.pos_m +=
            (fwd * forward_in + right * strafe_in + DVec3::Y * climb_in) * (speed_mps * dt_s);
        let min_y = ground_y + 15.0;
        if self.pos_m.y < min_y {
            self.pos_m.y = min_y;
        }
    }

    fn scene(&self, width: u32, height: u32) -> Scene {
        let aspect = width as f32 / height.max(1) as f32;
        Scene {
            view: SkyView {
                camera: CameraBasis::from_heading_pitch(self.heading_rad, self.pitch_rad),
                vertical_fov_rad: 55f32.to_radians(),
                aspect,
                camera_altitude_m: self.pos_m.y as f32,
                sun_dir: direction(118f32.to_radians(), 28f32.to_radians()),
            },
            camera_pos_m: self.pos_m,
            palette: SkyPalette::SIERRA_MORNING,
            show_terrain: true,
            test_mesh: None,
            aircraft: Vec::new(),
            cockpit: None,
            hud: None,
            time_s: 0.0,
        }
    }
}

/// Live playable F-16C flight session over Sierra Range.
struct FlightSession {
    spec: AircraftSpec,
    state: AircraftState,
    inputs: ControlInputs,
    camera_mode: CameraMode,
    show_help: bool,
    accumulator_s: f64,
    smooth_pitch: f64,
    smooth_roll: f64,
    smooth_yaw: f64,
    chase_pos_m: DVec3,
    eye_point_local: Vec3,
    time_s: f32,
}

impl FlightSession {
    fn new(
        spec: AircraftSpec,
        terrain: &Terrain,
        eye_point_local: Vec3,
        start_on_runway: bool,
        free_fly: bool,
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
        let chase_pos_m = render_pos
            - DVec3::new(f64::from(fwd[0]), f64::from(fwd[1]), f64::from(fwd[2])) * 24.0
            + DVec3::Y * 5.0;
        Self {
            spec,
            state,
            inputs,
            camera_mode: if free_fly {
                CameraMode::FreeFly
            } else {
                CameraMode::Chase
            },
            show_help: true,
            accumulator_s: 0.0,
            smooth_pitch: 0.0,
            smooth_roll: 0.0,
            smooth_yaw: 0.0,
            chase_pos_m,
            eye_point_local,
            time_s: 0.0,
        }
    }

    fn reset_airborne(&mut self) {
        self.state = spawn_airborne_sierra(&self.spec);
        self.inputs = ControlInputs {
            throttle: 0.78,
            gear_down: false,
            fbw_mode: self.inputs.fbw_mode,
            ..ControlInputs::default()
        };
        self.snap_chase_camera();
    }

    fn reset_runway(&mut self, terrain: &Terrain) {
        self.state = spawn_on_airfield(&self.spec, terrain);
        self.inputs = ControlInputs {
            throttle: 0.0,
            gear_down: true,
            fbw_mode: self.inputs.fbw_mode,
            ..ControlInputs::default()
        };
        self.snap_chase_camera();
    }

    fn snap_chase_camera(&mut self) {
        let render_pos = self.state.render_pos_m();
        let (_, _, fwd) = frames::sim_quat_to_render_basis(self.state.att);
        self.chase_pos_m = render_pos
            - DVec3::new(f64::from(fwd[0]), f64::from(fwd[1]), f64::from(fwd[2])) * 24.0
            + DVec3::Y * 5.0;
    }

    fn sample_controls(
        &mut self,
        keys: &sdl2::keyboard::KeyboardState<'_>,
        joystick: Option<&Joystick>,
        dt_s: f64,
    ) {
        // Keyboard pitch: S / Down pulls stick aft (+nose up), W / Up pushes stick forward (-nose down).
        let kb_pitch = f64::from(
            keys.is_scancode_pressed(Scancode::S) || keys.is_scancode_pressed(Scancode::Down),
        ) - f64::from(
            keys.is_scancode_pressed(Scancode::W) || keys.is_scancode_pressed(Scancode::Up),
        );
        let kb_roll = f64::from(
            keys.is_scancode_pressed(Scancode::D) || keys.is_scancode_pressed(Scancode::Right),
        ) - f64::from(
            keys.is_scancode_pressed(Scancode::A) || keys.is_scancode_pressed(Scancode::Left),
        );
        let kb_yaw = f64::from(keys.is_scancode_pressed(Scancode::E))
            - f64::from(keys.is_scancode_pressed(Scancode::Q));

        // Smooth keyboard stick inputs so digital keys feel crisp yet controllable.
        let alpha = 1.0 - (-dt_s * 12.0).exp();
        self.smooth_pitch += (kb_pitch - self.smooth_pitch) * alpha;
        self.smooth_roll += (kb_roll - self.smooth_roll) * alpha;
        self.smooth_yaw += (kb_yaw - self.smooth_yaw) * alpha;

        let mut pitch = self.smooth_pitch;
        let mut roll = self.smooth_roll;
        let mut yaw = self.smooth_yaw;

        // Optional SDL2 joystick / gamepad axes (axis 0 = roll, axis 1 = pitch, axis 2/3 = throttle/yaw).
        if let Some(js) = joystick {
            let deadzone = |v: i16| {
                let f = f64::from(v) / 32767.0;
                if f.abs() < 0.08 { 0.0 } else { f }
            };
            if let Ok(ax) = js.axis(0) {
                let v = deadzone(ax);
                if v != 0.0 {
                    roll = v;
                }
            }
            if let Ok(ay) = js.axis(1) {
                let v = deadzone(ay);
                if v != 0.0 {
                    pitch = v;
                }
            }
            if let Ok(az) = js.axis(2) {
                let v = deadzone(az);
                if v != 0.0 {
                    yaw = v;
                }
            }
        }

        let thr_up = keys.is_scancode_pressed(Scancode::LShift)
            || keys.is_scancode_pressed(Scancode::RShift)
            || keys.is_scancode_pressed(Scancode::Equals);
        let thr_dn = keys.is_scancode_pressed(Scancode::LCtrl)
            || keys.is_scancode_pressed(Scancode::RCtrl)
            || keys.is_scancode_pressed(Scancode::Minus);
        let thr_delta = (f64::from(thr_up) - f64::from(thr_dn)) * 0.45 * dt_s;
        self.inputs.throttle = (self.inputs.throttle + thr_delta).clamp(0.0, 1.0);

        let braking = keys.is_scancode_pressed(Scancode::Space);
        self.inputs.brake_l = if braking { 1.0 } else { 0.0 };
        self.inputs.brake_r = if braking { 1.0 } else { 0.0 };
        self.inputs.pitch = pitch.clamp(-1.0, 1.0);
        self.inputs.roll = roll.clamp(-1.0, 1.0);
        self.inputs.yaw = yaw.clamp(-1.0, 1.0);
    }

    fn step_sim(&mut self, terrain: &Terrain, frame_dt_s: f64) {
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

    fn build_scene(
        &mut self,
        terrain: &Terrain,
        free_cam: &FreeCamera,
        width: u32,
        height: u32,
        dt_s: f64,
    ) -> Scene {
        let aspect = width as f32 / height.max(1) as f32;
        let sun_dir = direction(118f32.to_radians(), 28f32.to_radians());
        let fov = 60f32.to_radians();
        let (hdg_rad, pitch_rad, roll_rad) = self.state.euler_rad();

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
            vertical_fov_rad: fov,
            camera_label: self.camera_mode.label(),
            show_help: self.show_help,
        };

        let jet_pos = self.state.render_pos_m();
        let jet_rot = frames::sim_quat_to_render_gltf(self.state.att);
        let (right, up, forward) = frames::sim_quat_to_render_basis(self.state.att);
        let anim = to_render_anim(&self.state.animation_state(&self.spec));
        let agl_m = Some(self.state.agl_m as f32);

        match self.camera_mode {
            CameraMode::CockpitHud => {
                // Anchor camera directly at the F-16C `eye_point_cockpit` empty,
                // looking slightly downward (-8 deg) at 66 deg VFOV so the HUD combiner,
                // horizon, backup gauges, MFDs, RWR, DED and HOTAS frame cleanly.
                let eye = jet_pos + (jet_rot * self.eye_point_local).as_dvec3();
                let cockpit_fov = 66f32.to_radians();
                let head_pitch = -8f32.to_radians();
                let (sh, ch) = head_pitch.sin_cos();
                let fwd_v = Vec3::from(forward);
                let up_v = Vec3::from(up);
                let look_fwd = (fwd_v * ch + up_v * sh).normalize();
                let look_up = (up_v * ch - fwd_v * sh).normalize();
                let cockpit_hud = HudState {
                    vertical_fov_rad: cockpit_fov,
                    ..hud
                };
                Scene {
                    view: SkyView {
                        camera: CameraBasis {
                            right,
                            up: look_up.to_array(),
                            forward: look_fwd.to_array(),
                        },
                        vertical_fov_rad: cockpit_fov,
                        aspect,
                        camera_altitude_m: eye.y as f32,
                        sun_dir,
                    },
                    camera_pos_m: eye,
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
                        hud: cockpit_hud,
                        avionics: AvionicsState {
                            engine: EngineReadout {
                                rpm_frac: self.state.engine.n2 as f32,
                                egt_c: self.state.engine.egt_c as f32,
                                nozzle_open: self.state.engine.nozzle_open as f32,
                                fuel_flow_kg_s: self.state.engine.fuel_flow_kg_s as f32,
                                running: self.state.engine.running,
                            },
                            ..AvionicsState::default()
                        },
                    }),
                    hud: None,
                    time_s: self.time_s,
                }
            }
            CameraMode::Chase => {
                // Smooth trailing chase camera behind & slightly above the jet.
                let fwd_d = DVec3::new(
                    f64::from(forward[0]),
                    f64::from(forward[1]),
                    f64::from(forward[2]),
                );
                let up_d = DVec3::new(f64::from(up[0]), f64::from(up[1]), f64::from(up[2]));
                let target_cam = jet_pos - fwd_d * 23.0 + up_d * 5.2;
                let lag = 1.0 - (-dt_s * 9.0).exp();
                self.chase_pos_m += (target_cam - self.chase_pos_m) * lag;
                let ground_cam = terrain
                    .heightfield
                    .height_at(self.chase_pos_m.x, self.chase_pos_m.z);
                if self.chase_pos_m.y < ground_cam + 3.0 {
                    self.chase_pos_m.y = ground_cam + 3.0;
                }
                let look_target = jet_pos + fwd_d * 18.0 + up_d * 1.2;
                let cam_fwd = (look_target - self.chase_pos_m).normalize();
                // Blend camera up between world Y and aircraft up for natural bank feel.
                let blended_up = (DVec3::Y * 0.65 + up_d * 0.35).normalize();
                let cam_right = cam_fwd.cross(blended_up).normalize();
                let cam_up = cam_right.cross(cam_fwd).normalize();
                let basis = CameraBasis {
                    right: [cam_right.x as f32, cam_right.y as f32, cam_right.z as f32],
                    up: [cam_up.x as f32, cam_up.y as f32, cam_up.z as f32],
                    forward: [cam_fwd.x as f32, cam_fwd.y as f32, cam_fwd.z as f32],
                };
                Scene {
                    view: SkyView {
                        camera: basis,
                        vertical_fov_rad: fov,
                        aspect,
                        camera_altitude_m: self.chase_pos_m.y as f32,
                        sun_dir,
                    },
                    camera_pos_m: self.chase_pos_m,
                    palette: SkyPalette::SIERRA_MORNING,
                    show_terrain: true,
                    test_mesh: None,
                    aircraft: vec![AircraftInstance {
                        position_rel_m: (jet_pos - self.chase_pos_m).as_vec3(),
                        rotation: jet_rot,
                        anim,
                        forced_lod: None,
                        agl_m,
                    }],
                    cockpit: None,
                    hud: Some(hud),
                    time_s: self.time_s,
                }
            }
            CameraMode::FreeFly => {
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
                sc
            }
        }
    }
}

fn to_render_anim(a: &AircraftAnimationState) -> AircraftAnim {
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

fn aircraft_asset_tier(tier: QualityTier) -> AircraftAssetTier {
    match tier {
        QualityTier::Potato => AircraftAssetTier::Potato,
        QualityTier::Medium | QualityTier::High => AircraftAssetTier::High,
    }
}

fn spawn_airborne_sierra(spec: &AircraftSpec) -> AircraftState {
    // Spawn above Owens Valley near Sierra Range AFB, 2,250 m MSL, 230 m/s (~445 kt),
    // heading 302 deg straight towards Alabama Hills & Mt. Whitney (4,418 m).
    let pos_ned = frames::render_to_ned_pos(DVec3::new(11800.0, 2250.0, 10600.0));
    AircraftState::airborne(spec, pos_ned, 302f64.to_radians(), 230.0, 0.65, 0.78)
}

fn spawn_on_airfield(spec: &AircraftSpec, terrain: &Terrain) -> AircraftState {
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

fn main() -> ExitCode {
    let command = match cli::parse(std::env::args().skip(1)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("sortie: {e}\n\n{}", cli::USAGE);
            return ExitCode::from(2);
        }
    };
    let opts = match command {
        Command::Help => {
            eprintln!("{}", cli::USAGE);
            return ExitCode::SUCCESS;
        }
        Command::Version => {
            eprintln!("sortie {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Command::Run(opts) => opts,
    };
    if let Err(e) = sortie_core::logging::init() {
        eprintln!("sortie: {e}");
    }
    match run(&opts) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn run(opts: &Options) -> Result<(), AppError> {
    let sdl = sdl2::init().map_err(AppError::Sdl)?;
    let video = sdl.video().map_err(AppError::Sdl)?;
    let joystick_sub = sdl.joystick().ok();
    let active_joystick = joystick_sub.as_ref().and_then(|js| {
        let count = js.num_joysticks().ok()?;
        if count > 0 {
            let opened = js.open(0).ok()?;
            tracing::info!("opened joystick `{}`", opened.name());
            Some(opened)
        } else {
            None
        }
    });
    let mut event_pump = sdl.event_pump().map_err(AppError::Sdl)?;
    tracing::info!(
        "SDL {} video driver `{}`",
        sdl2::version::version(),
        video.current_video_driver()
    );
    let window = GlWindow::create(
        &video,
        &WindowConfig {
            title: "Sortie — Modern Jet Flight Simulator".to_owned(),
            width: opts.width,
            height: opts.height,
            fullscreen: opts.fullscreen,
            vsync: opts.vsync,
            api: opts.gl,
            hidden: false,
        },
    )?;
    let mut renderer = Renderer::new(window.gl().clone())?;
    renderer.profiler.visible = !opts.no_profiler;

    let flight_mode = opts.scene.is_none();
    let needs_terrain = flight_mode || opts.scene.is_some_and(|s| s.needs_terrain());
    let needs_aircraft = flight_mode || opts.scene.is_some_and(|s| s.needs_aircraft());
    let needs_cockpit = flight_mode || opts.scene.is_some_and(|s| s.needs_cockpit());

    let data_dir = if needs_terrain || needs_aircraft || needs_cockpit {
        Some(sortie_core::paths::find_data_dir().ok_or(AppError::MissingDataDir)?)
    } else {
        None
    };

    let terrain = if needs_terrain && let Some(dir) = &data_dir {
        let sierra = dir.join("terrain/sierra");
        let terrain_dir = if sierra.join("terrain.ron").is_file() {
            sierra
        } else {
            dir.join("terrain/vale")
        };
        let t = Terrain::load(&terrain_dir)?;
        renderer.load_terrain(&t, opts.tier)?;
        Some(t)
    } else {
        None
    };

    let eye_point_local = if (needs_aircraft || needs_cockpit)
        && let Some(dir) = &data_dir
    {
        let ac_dir = dir.join("aircraft/f16c");
        let asset_tier = aircraft_asset_tier(opts.tier);
        let bundle = load_external_bundle(&ac_dir, "f16c", asset_tier)?;
        let eye = bundle.lods[0].empties.eye_point_cockpit;
        let cockpit = if needs_cockpit {
            Some(load_cockpit(&ac_dir, "f16c", asset_tier)?)
        } else {
            None
        };
        renderer.load_aircraft(&bundle, cockpit.as_ref(), opts.tier)?;
        eye
    } else {
        Vec3::new(0.0, 0.814, 3.313)
    };

    let mut flight = if flight_mode {
        let dir = data_dir.as_ref().ok_or(AppError::MissingDataDir)?;
        let t = terrain.as_ref().ok_or(AppError::MissingDataDir)?;
        let spec = AircraftSpec::load(&dir.join("aircraft/f16c/aircraft.ron"))?;
        tracing::info!("loaded aircraft `{}`", spec.name);
        Some(FlightSession::new(
            spec,
            t,
            eye_point_local,
            opts.runway,
            opts.free_fly,
        ))
    } else {
        None
    };

    let mut free_cam = FreeCamera::default_start();
    let mut free_cam_override = opts.free_fly;
    let mut frame: u64 = 0;
    let mut previous_start: Option<Instant> = None;
    let run_started = Instant::now();
    'main: loop {
        let start = Instant::now();
        let interval = previous_start.map(|p| start - p);
        previous_start = Some(start);

        for event in event_pump.poll_iter() {
            match event {
                Event::Quit { .. }
                | Event::KeyDown {
                    keycode: Some(Keycode::Escape),
                    ..
                } => break 'main,
                Event::KeyDown {
                    keycode: Some(Keycode::F3),
                    repeat: false,
                    ..
                } => renderer.profiler.visible = !renderer.profiler.visible,
                Event::KeyDown {
                    keycode: Some(key),
                    repeat: false,
                    ..
                } => {
                    if let Some(fl) = &mut flight {
                        match key {
                            Keycode::G => fl.inputs.gear_down = !fl.inputs.gear_down,
                            Keycode::B => {
                                fl.inputs.airbrake =
                                    if fl.inputs.airbrake > 0.5 { 0.0 } else { 1.0 };
                            }
                            Keycode::V => {
                                fl.camera_mode = fl.camera_mode.next();
                                if fl.camera_mode == CameraMode::FreeFly {
                                    free_cam.pos_m =
                                        fl.state.render_pos_m() + DVec3::new(0.0, 25.0, 60.0);
                                }
                            }
                            Keycode::F => {
                                fl.inputs.fbw_mode = match fl.inputs.fbw_mode {
                                    FbwMode::Normal => FbwMode::Direct,
                                    FbwMode::Direct => FbwMode::Normal,
                                };
                            }
                            Keycode::H => fl.show_help = !fl.show_help,
                            Keycode::R => fl.reset_airborne(),
                            Keycode::T => {
                                if let Some(t) = &terrain {
                                    fl.reset_runway(t);
                                }
                            }
                            _ => {}
                        }
                    } else if key == Keycode::R {
                        free_cam = FreeCamera::default_start();
                        free_cam_override = opts.free_fly;
                    }
                }
                Event::Window {
                    win_event: WindowEvent::SizeChanged(..),
                    ..
                } => {
                    let (w, h) = window.drawable_size();
                    tracing::debug!("drawable resized to {w}x{h}");
                }
                _ => {}
            }
        }

        let (width, height) = window.drawable_size();
        let dt_s = interval
            .map(|d| d.as_secs_f64().min(0.1))
            .unwrap_or(1.0 / 60.0);

        let scene = if let (Some(fl), Some(t)) = (&mut flight, &terrain) {
            let keys = event_pump.keyboard_state();
            if fl.camera_mode == CameraMode::FreeFly {
                let ground_y = t.heightfield.height_at(free_cam.pos_m.x, free_cam.pos_m.z);
                free_cam.update(&keys, dt_s, ground_y);
            } else {
                fl.sample_controls(&keys, active_joystick.as_ref(), dt_s);
            }
            fl.step_sim(t, dt_s);
            fl.build_scene(t, &free_cam, width, height, dt_s)
        } else {
            let test_scene = opts
                .scene
                .unwrap_or(sortie_render::scene::TestScene::Terrain);
            if test_scene.needs_terrain() && opts.time_s.is_none() && !opts.bench {
                let keys = event_pump.keyboard_state();
                if keys.is_scancode_pressed(Scancode::W)
                    || keys.is_scancode_pressed(Scancode::S)
                    || keys.is_scancode_pressed(Scancode::A)
                    || keys.is_scancode_pressed(Scancode::D)
                {
                    free_cam_override = true;
                }
                if free_cam_override {
                    let ground_y = terrain.as_ref().map_or(1160.0, |t| {
                        t.heightfield.height_at(free_cam.pos_m.x, free_cam.pos_m.z)
                    });
                    free_cam.update(&keys, dt_s, ground_y);
                }
            }
            if test_scene.needs_terrain() && free_cam_override {
                free_cam.scene(width, height)
            } else {
                let time_s = opts
                    .time_s
                    .unwrap_or_else(|| run_started.elapsed().as_secs_f32());
                test_scene.frame(time_s, width, height)
            }
        };

        renderer.prepare_sky_cube(&scene)?;
        renderer.render(width, height, &scene)?;
        frame += 1;
        let last_frame = opts.frames.is_some_and(|n| frame >= n);

        if opts.bench {
            renderer.gl().finish();
        }
        let cpu = start.elapsed();
        if last_frame && let Some(path) = &opts.screenshot {
            let image = renderer.gl().read_pixels_rgba(width, height)?;
            capture::write_png(path, &image)?;
            tracing::info!(
                "wrote {}x{} screenshot to {}",
                width,
                height,
                path.display()
            );
        }
        window.swap();
        if let Some(interval) = interval {
            renderer.record_frame(cpu, interval);
        }
        if last_frame {
            break;
        }
    }

    renderer.gl().finish();
    let elapsed = run_started.elapsed();
    if let Some(summary) = renderer.profiler.summary() {
        log_summary(&summary, frame, elapsed);
        if opts.bench {
            print_bench(&summary, &renderer, &window, opts, frame, elapsed);
        }
    }

    drop(renderer);
    drop(window);
    drop(event_pump);
    drop(active_joystick);
    drop(joystick_sub);
    drop(video);
    drop(sdl);
    tracing::info!("clean shutdown after {frame} frames");
    Ok(())
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn log_summary(s: &ProfilerSummary, frames: u64, elapsed: Duration) {
    tracing::info!(
        "{frames} frames in {:.2} s; last {} frames: interval {:.2} ms (p99 {:.2}), cpu {:.2} ms (p99 {:.2}), gpu {}",
        elapsed.as_secs_f64(),
        s.frames,
        ms(s.interval_mean),
        ms(s.interval_p99),
        ms(s.cpu_mean),
        ms(s.cpu_p99),
        match (s.gpu_mean, s.gpu_p99) {
            (Some(m), Some(p)) => format!("{:.2} ms (p99 {:.2})", ms(m), ms(p)),
            _ => "n/a".to_owned(),
        }
    );
}

/// One machine-readable line per run, for `just bench` and the perf log.
#[allow(clippy::print_stdout)] // stdout is this mode's output channel
fn print_bench(
    s: &ProfilerSummary,
    renderer: &Renderer,
    window: &GlWindow,
    opts: &Options,
    frames: u64,
    elapsed: Duration,
) {
    let caps = renderer.gl().caps();
    let (w, h) = window.drawable_size();
    let gpu = |d: Option<Duration>| d.map_or_else(|| "n/a".to_owned(), |d| format!("{:.3}", ms(d)));
    println!(
        "bench renderer=\"{}\" api=\"{}\" tier={} size={}x{} vsync={} frames={} wall_s={:.2} \
         interval_ms={:.3} interval_p99_ms={:.3} fps={:.1} frame_cost_ms={:.3} frame_cost_p99_ms={:.3} \
         gpu_ms={} gpu_p99_ms={} draw_calls={} triangles={} texture_mb={:.3}",
        caps.renderer,
        caps.api_label(),
        opts.tier.name(),
        w,
        h,
        opts.vsync,
        frames,
        elapsed.as_secs_f64(),
        ms(s.interval_mean),
        ms(s.interval_p99),
        1.0 / s.interval_mean.as_secs_f64().max(1e-9),
        ms(s.cpu_mean),
        ms(s.cpu_p99),
        gpu(s.gpu_mean),
        gpu(s.gpu_p99),
        s.last_frame.draw_calls,
        s.last_frame.triangles,
        renderer.gl().texture_bytes() as f64 / (1024.0 * 1024.0),
    );
}
