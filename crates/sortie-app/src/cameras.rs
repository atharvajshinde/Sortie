//! Camera modes, cockpit head-look & zoom, chase, flyby, padlock and terrain clearance.

use glam::{DVec3, Quat, Vec3};
use sdl2::keyboard::Scancode;
use sortie_input::{ActionFrame, AxisAction, ButtonAction};
use sortie_render::camera::{CameraBasis, clamp_above_terrain, direction};
use sortie_render::scene::Scene;
use sortie_render::sky::{SkyPalette, SkyView};

/// Default cockpit resting head pitch (-8 deg frames HUD + glare shield + MFDs).
const DEFAULT_COCKPIT_PITCH_RAD: f32 = -8.0 * std::f32::consts::PI / 180.0;
const COCKPIT_DEFAULT_FOV_DEG: f32 = 66.0;
const EXTERNAL_DEFAULT_FOV_DEG: f32 = 60.0;
const MIN_FOV_DEG: f32 = 24.0;
const MAX_FOV_DEG: f32 = 78.0;

/// Chase boom length and height, metres. The F-16C is 15 m long.
const CHASE_ARM_M: f64 = 19.0;
const CHASE_HEIGHT_M: f64 = 3.6;
/// Rate at which the chase boom swings round to follow the jet's attitude, 1/s.
const CHASE_SWING_PER_S: f64 = 6.0;
/// Most the view widens with speed, degrees.
const SPEED_FOV_DEG: f64 = 8.0;
/// True airspeeds at which it starts to widen and is widest, m/s.
const SPEED_FOV_RANGE_MPS: (f64, f64) = (120.0, 420.0);
/// Farthest the chase camera drops back under acceleration, metres, and the
/// acceleration that takes it there, m/s².
const CHASE_DROP_BACK_M: f64 = 4.0;
const CHASE_DROP_BACK_AT_MPS2: f64 = 10.0;
/// Pilot's head sinks this far per G above one, up to a limit, metres.
const HEAD_SINK_M_PER_G: f64 = 0.006;
const HEAD_SINK_RANGE_M: (f64, f64) = (-0.02, 0.045);
/// Pilot's head moves back this far at [`CHASE_DROP_BACK_AT_MPS2`], metres.
const HEAD_BACK_M: f64 = 0.02;

/// World height the flyby camera tries to fit in the frame around the jet, metres.
const FLYBY_FRAMED_HEIGHT_M: f64 = 34.0;

/// Active camera view during flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraMode {
    /// First-person 3D cockpit with head-look and FOV zoom.
    Cockpit,
    /// Trailing external chase camera with smooth lag and orbit.
    Chase,
    /// Fixed-point external flyby camera that jumps ahead for repeated passes.
    Flyby,
    /// First-person cockpit camera tracking the locked bandit inside neck limits.
    Padlock,
    /// Free-fly terrain inspection camera.
    FreeFly,
}

impl CameraMode {
    /// Advances to the next view mode.
    pub fn next(self) -> Self {
        match self {
            Self::Cockpit => Self::Chase,
            Self::Chase => Self::Flyby,
            Self::Flyby => Self::Padlock,
            Self::Padlock => Self::FreeFly,
            Self::FreeFly => Self::Cockpit,
        }
    }

    /// Short HUD label for this view mode.
    pub fn label(self) -> &'static str {
        match self {
            Self::Cockpit => "COCKPIT",
            Self::Chase => "CHASE",
            Self::Flyby => "FLYBY",
            Self::Padlock => "PADLOCK",
            Self::FreeFly => "FREE",
        }
    }

    /// True if this view renders from inside the 3D cockpit.
    pub fn is_cockpit(self) -> bool {
        matches!(self, Self::Cockpit | Self::Padlock)
    }

    /// Parses a CLI camera name.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "cockpit" => Some(Self::Cockpit),
            "chase" => Some(Self::Chase),
            "flyby" => Some(Self::Flyby),
            "padlock" => Some(Self::Padlock),
            "free" => Some(Self::FreeFly),
            _ => None,
        }
    }
}

/// Output of one camera evaluation step, guaranteed above terrain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraPose {
    /// World camera position in render Y-up metres.
    pub pos_m: DVec3,
    /// Orthonormal camera basis.
    pub basis: CameraBasis,
    /// Vertical field of view in radians.
    pub vertical_fov_rad: f32,
    /// True when the 3D cockpit should be drawn instead of the player's external mesh.
    pub draw_cockpit: bool,
    /// Pilot's head away from the design eye point, metres in cockpit space.
    pub head_offset_m: Vec3,
    /// HUD label (may reflect `"PADLOCK (NO TGT)"` when padlock has no target).
    pub label: &'static str,
}

/// Stateful flight camera rig supporting cockpit head-look, zoom, chase, flyby and padlock.
#[derive(Debug, Clone)]
pub struct CameraRig {
    /// Active view mode.
    pub mode: CameraMode,
    /// Cockpit head-look azimuth in radians (`+` right, clamped ±155 deg).
    pub head_yaw_rad: f32,
    /// Cockpit head-look elevation in radians (`+` up, clamped -45..+85 deg).
    pub head_pitch_rad: f32,
    /// Cockpit FOV in degrees.
    pub cockpit_fov_deg: f32,
    /// External FOV in degrees.
    pub external_fov_deg: f32,
    /// Chase orbit yaw offset in radians.
    pub chase_orbit_yaw: f32,
    /// Chase orbit pitch offset in radians.
    pub chase_orbit_pitch: f32,
    /// Strength of the view's reaction to speed and G, `0` (rigid) to `1`.
    pub reaction: f32,
    /// Airspeed at the last frame, for the acceleration along the path.
    last_speed_mps: Option<f64>,
    /// Smoothed acceleration along the path, m/s².
    accel_mps2: f64,
    /// Extra view angle from speed, degrees at the default zoom.
    speed_fov_deg: f64,
    /// Smoothed head movement in cockpit space, metres.
    head_offset_m: Vec3,
    /// Smoothed chase camera position relative to the jet. Smoothing the
    /// offset rather than the world position keeps the distance independent
    /// of airspeed.
    chase_offset_m: DVec3,
    /// Fixed world position for the current flyby pass.
    flyby_pos_m: DVec3,
    /// True once `flyby_pos_m` has been placed ahead of the jet.
    flyby_seeded: bool,
    /// Alternates left/right flyby side (`+1` or `-1`).
    flyby_side: f64,
}

impl CameraRig {
    /// Initialises the camera rig anchored behind the starting aircraft pose.
    pub fn new(initial_mode: CameraMode, jet_pos: DVec3, jet_fwd: DVec3) -> Self {
        let chase_offset_m = chase_rest_offset(jet_fwd);
        Self {
            mode: initial_mode,
            head_yaw_rad: 0.0,
            head_pitch_rad: DEFAULT_COCKPIT_PITCH_RAD,
            cockpit_fov_deg: COCKPIT_DEFAULT_FOV_DEG,
            external_fov_deg: EXTERNAL_DEFAULT_FOV_DEG,
            chase_orbit_yaw: 0.0,
            chase_orbit_pitch: 0.0,
            reaction: 1.0,
            last_speed_mps: None,
            accel_mps2: 0.0,
            speed_fov_deg: 0.0,
            head_offset_m: Vec3::ZERO,
            chase_offset_m,
            flyby_pos_m: jet_pos + chase_offset_m,
            flyby_seeded: false,
            flyby_side: 1.0,
        }
    }

    /// Snaps chase/flyby state immediately after an aircraft teleport or reset.
    pub fn snap_to_jet(&mut self, jet_fwd: DVec3) {
        self.chase_offset_m = chase_rest_offset(jet_fwd);
        self.flyby_seeded = false;
        self.last_speed_mps = None;
        self.accel_mps2 = 0.0;
        self.head_offset_m = Vec3::ZERO;
    }

    /// Follows the jet's speed and load factor, which widen the view, let
    /// the chase camera fall back and push the pilot's head. Call once per
    /// frame before [`Self::evaluate`].
    pub fn react(&mut self, speed_mps: f64, nz_g: f64, dt_s: f64) {
        if dt_s <= 0.0 {
            return;
        }
        let accel = self
            .last_speed_mps
            .map_or(0.0, |last| (speed_mps - last) / dt_s);
        self.last_speed_mps = Some(speed_mps);
        self.accel_mps2 += (accel - self.accel_mps2) * (1.0 - (-dt_s / 0.5).exp());

        let (lo, hi) = SPEED_FOV_RANGE_MPS;
        let t = ((speed_mps - lo) / (hi - lo)).clamp(0.0, 1.0);
        self.speed_fov_deg = SPEED_FOV_DEG * t * t * (3.0 - 2.0 * t);

        let sink =
            ((nz_g - 1.0) * HEAD_SINK_M_PER_G).clamp(HEAD_SINK_RANGE_M.0, HEAD_SINK_RANGE_M.1);
        let back = HEAD_BACK_M * (self.accel_mps2 / CHASE_DROP_BACK_AT_MPS2).clamp(-1.0, 1.0);
        let target = Vec3::new(0.0, -sink as f32, -back as f32);
        self.head_offset_m += (target - self.head_offset_m) * (1.0 - (-dt_s / 0.12).exp()) as f32;
    }

    /// `zoom_deg` widened by speed, in radians. The widening shrinks with
    /// the zoom, so a zoomed view stays zoomed.
    fn view_angle_rad(&self, zoom_deg: f32, default_deg: f32) -> f32 {
        let extra = self.speed_fov_deg as f32 * self.reaction * (zoom_deg / default_deg);
        (zoom_deg + extra).to_radians()
    }

    /// Resets cockpit head look, chase orbit and FOV zoom to their defaults.
    pub fn center_view(&mut self) {
        self.head_yaw_rad = 0.0;
        self.head_pitch_rad = DEFAULT_COCKPIT_PITCH_RAD;
        self.cockpit_fov_deg = COCKPIT_DEFAULT_FOV_DEG;
        self.external_fov_deg = EXTERNAL_DEFAULT_FOV_DEG;
        self.chase_orbit_yaw = 0.0;
        self.chase_orbit_pitch = 0.0;
    }

    /// Switches camera mode, seeding flyby position cleanly on transition.
    pub fn set_mode(&mut self, mode: CameraMode) {
        if self.mode != mode {
            self.mode = mode;
            if mode == CameraMode::Flyby {
                self.flyby_seeded = false;
            }
        }
    }

    /// Applies head-look, orbit, zoom and view-selection actions from `frame`.
    pub fn apply_input(&mut self, frame: &ActionFrame, dt_s: f64) {
        if frame.just_pressed(ButtonAction::CameraCockpit) {
            self.set_mode(CameraMode::Cockpit);
        } else if frame.just_pressed(ButtonAction::CameraChase) {
            self.set_mode(CameraMode::Chase);
        } else if frame.just_pressed(ButtonAction::CameraFlyby) {
            self.set_mode(CameraMode::Flyby);
        } else if frame.just_pressed(ButtonAction::CameraPadlock) {
            self.set_mode(CameraMode::Padlock);
        } else if frame.just_pressed(ButtonAction::CycleCamera) {
            let next = self.mode.next();
            self.set_mode(next);
        }
        if frame.just_pressed(ButtonAction::CenterView) {
            self.center_view();
        }

        let look_yaw = frame.axis(AxisAction::LookYaw);
        let look_pitch = frame.axis(AxisAction::LookPitch);
        let zoom_in = frame.axis(AxisAction::Zoom);
        let dt = dt_s as f32;

        // Zoom adjusts active FOV smoothly.
        if zoom_in.abs() > 1e-4 {
            let delta = zoom_in * 42.0 * dt.max(0.016);
            if self.mode.is_cockpit() {
                self.cockpit_fov_deg =
                    (self.cockpit_fov_deg - delta).clamp(MIN_FOV_DEG, MAX_FOV_DEG);
            } else {
                self.external_fov_deg =
                    (self.external_fov_deg - delta).clamp(MIN_FOV_DEG, MAX_FOV_DEG);
            }
        }

        match self.mode {
            CameraMode::Cockpit => {
                // Head look moves freely via hat/numpad/stick, or mouse when FreeLook is held.
                let rate = 2.0_f32;
                let allow_look = frame.is_held(ButtonAction::FreeLook)
                    || look_yaw.abs() > 0.01
                    || look_pitch.abs() > 0.01;
                if allow_look {
                    self.head_yaw_rad = (self.head_yaw_rad + look_yaw * rate * dt)
                        .clamp(-155f32.to_radians(), 155f32.to_radians());
                    self.head_pitch_rad = (self.head_pitch_rad + look_pitch * rate * dt)
                        .clamp(-45f32.to_radians(), 85f32.to_radians());
                }
            }
            CameraMode::Chase => {
                let rate = 1.8_f32;
                self.chase_orbit_yaw = (self.chase_orbit_yaw + look_yaw * rate * dt)
                    .clamp(-std::f32::consts::PI, std::f32::consts::PI);
                self.chase_orbit_pitch = (self.chase_orbit_pitch + look_pitch * rate * dt)
                    .clamp(-35f32.to_radians(), 60f32.to_radians());
            }
            CameraMode::Flyby | CameraMode::Padlock | CameraMode::FreeFly => {}
        }
    }

    /// Evaluates the world-space camera pose for the current frame, strictly
    /// clamping above terrain in every mode.
    #[allow(clippy::too_many_arguments)]
    pub fn evaluate<F>(
        &mut self,
        jet_pos: DVec3,
        jet_vel_render: DVec3,
        jet_rot: Quat,
        jet_basis: ([f32; 3], [f32; 3], [f32; 3]),
        eye_point_local: Vec3,
        padlock_target: Option<DVec3>,
        ground_height_m: &F,
        dt_s: f64,
    ) -> CameraPose
    where
        F: Fn(f64, f64) -> f64,
    {
        let (right_a, up_a, fwd_a) = jet_basis;
        let right_v = Vec3::from(right_a);
        let up_v = Vec3::from(up_a);
        let fwd_v = Vec3::from(fwd_a);
        let head_offset_m = self.head_offset_m * self.reaction;

        match self.mode {
            CameraMode::Cockpit => {
                let raw_eye = jet_pos + (jet_rot * (eye_point_local + head_offset_m)).as_dvec3();
                let eye = clamp_above_terrain(raw_eye, ground_height_m(raw_eye.x, raw_eye.z), 1.0);
                let basis = cockpit_head_basis(
                    right_v,
                    up_v,
                    fwd_v,
                    self.head_yaw_rad,
                    self.head_pitch_rad,
                );
                CameraPose {
                    pos_m: eye,
                    basis,
                    vertical_fov_rad: self
                        .view_angle_rad(self.cockpit_fov_deg, COCKPIT_DEFAULT_FOV_DEG),
                    draw_cockpit: true,
                    head_offset_m,
                    label: self.mode.label(),
                }
            }
            CameraMode::Padlock => {
                let raw_eye = jet_pos + (jet_rot * (eye_point_local + head_offset_m)).as_dvec3();
                let eye = clamp_above_terrain(raw_eye, ground_height_m(raw_eye.x, raw_eye.z), 1.0);
                let (yaw, pitch, label) = if let Some(tgt) = padlock_target {
                    let to_tgt = (tgt - eye).as_vec3();
                    if to_tgt.length_squared() > 1e-4 {
                        // Project target vector into jet local (right, up, fwd).
                        let lx = to_tgt.dot(right_v);
                        let ly = to_tgt.dot(up_v);
                        let lz = to_tgt.dot(fwd_v);
                        let desired_yaw = lx
                            .atan2(lz)
                            .clamp(-160f32.to_radians(), 160f32.to_radians());
                        let horiz = (lx * lx + lz * lz).sqrt().max(1e-4);
                        let desired_pitch = ly
                            .atan2(horiz)
                            .clamp(-45f32.to_radians(), 85f32.to_radians());
                        let slew = 1.0 - (-dt_s as f32 * 12.0).exp();
                        self.head_yaw_rad += (desired_yaw - self.head_yaw_rad) * slew;
                        self.head_pitch_rad += (desired_pitch - self.head_pitch_rad) * slew;
                        (self.head_yaw_rad, self.head_pitch_rad, "PADLOCK")
                    } else {
                        (0.0, DEFAULT_COCKPIT_PITCH_RAD, "PADLOCK (NO TGT)")
                    }
                } else {
                    let slew = 1.0 - (-dt_s as f32 * 8.0).exp();
                    self.head_yaw_rad += (0.0 - self.head_yaw_rad) * slew;
                    self.head_pitch_rad += (DEFAULT_COCKPIT_PITCH_RAD - self.head_pitch_rad) * slew;
                    (self.head_yaw_rad, self.head_pitch_rad, "PADLOCK (NO TGT)")
                };
                let basis = cockpit_head_basis(right_v, up_v, fwd_v, yaw, pitch);
                CameraPose {
                    pos_m: eye,
                    basis,
                    vertical_fov_rad: self
                        .view_angle_rad(self.cockpit_fov_deg, COCKPIT_DEFAULT_FOV_DEG),
                    draw_cockpit: true,
                    head_offset_m,
                    label,
                }
            }
            CameraMode::Chase => {
                let fwd_d = fwd_v.as_dvec3();
                let up_d = up_v.as_dvec3();
                let right_d = right_v.as_dvec3();

                let (sy, cy) = (self.chase_orbit_yaw as f64).sin_cos();
                let (sp, cp) = (self.chase_orbit_pitch as f64).sin_cos();
                let arm_dir = (-fwd_d * cy + right_d * sy) * cp + up_d * sp;
                let drop_back = CHASE_DROP_BACK_M
                    * f64::from(self.reaction)
                    * (self.accel_mps2 / CHASE_DROP_BACK_AT_MPS2).clamp(0.0, 1.0);
                let target_offset = arm_dir * (CHASE_ARM_M + drop_back) + up_d * CHASE_HEIGHT_M;

                // Swing the boom, then restore its length: a straight blend
                // between two directions would cut the corner through the jet.
                let lag = 1.0 - (-dt_s * CHASE_SWING_PER_S).exp();
                let swung = self.chase_offset_m.lerp(target_offset, lag);
                self.chase_offset_m = swung
                    .try_normalize()
                    .map_or(target_offset, |d| d * target_offset.length());
                let mut cam = jet_pos + self.chase_offset_m;

                // Clamp both camera position and midpoint against terrain so hills never bury the camera.
                cam = clamp_above_terrain(cam, ground_height_m(cam.x, cam.z), 2.5);
                let mid = (cam + jet_pos) * 0.5;
                let g_mid = ground_height_m(mid.x, mid.z);
                if mid.y < g_mid + 1.0 {
                    cam.y = cam.y.max(g_mid + 4.0);
                }

                // Look ahead of the jet from behind, and straight at it once
                // the pilot orbits round to the side or front.
                let look_ahead = 14.0 * (cy * cp).max(0.0);
                let look_target = jet_pos + fwd_d * look_ahead + up_d * 1.2;
                let blended_up = (DVec3::Y * 0.65 + up_d * 0.35).normalize();
                let basis = CameraBasis::look_at(cam, look_target, blended_up);
                CameraPose {
                    pos_m: cam,
                    basis,
                    vertical_fov_rad: self
                        .view_angle_rad(self.external_fov_deg, EXTERNAL_DEFAULT_FOV_DEG),
                    draw_cockpit: false,
                    head_offset_m: Vec3::ZERO,
                    label: self.mode.label(),
                }
            }
            CameraMode::Flyby => {
                let speed = jet_vel_render.length();
                let travel_dir = if speed > 15.0 {
                    jet_vel_render / speed
                } else {
                    fwd_v.as_dvec3()
                };
                let dist = (self.flyby_pos_m - jet_pos).length();
                let ahead = (self.flyby_pos_m - jet_pos).dot(travel_dir);
                // Re-place camera ahead of the jet on entry or once the jet passes > 360 m beyond it.
                if !self.flyby_seeded || dist > 900.0 || ahead < -360.0 {
                    let lead_m = (speed * 1.8).clamp(32.0, 420.0);
                    let mut side = travel_dir.cross(DVec3::Y);
                    if side.length_squared() < 1e-6 {
                        side = DVec3::X;
                    } else {
                        side = side.normalize();
                    }
                    let raw = jet_pos
                        + travel_dir * lead_m
                        + side * ((18.0 + lead_m * 0.03) * self.flyby_side)
                        + DVec3::Y * (2.0 + lead_m * 0.015);
                    self.flyby_pos_m = clamp_above_terrain(raw, ground_height_m(raw.x, raw.z), 3.0);
                    self.flyby_side = -self.flyby_side;
                    self.flyby_seeded = true;
                }
                let g_fly = ground_height_m(self.flyby_pos_m.x, self.flyby_pos_m.z);
                self.flyby_pos_m = clamp_above_terrain(self.flyby_pos_m, g_fly, 3.0);
                let d_now = (jet_pos - self.flyby_pos_m).length();
                // Zoom like a tracking camera operator so the jet stays a readable
                // size all the way through the pass; the zoom keys scale it.
                let framed = 2.0 * (FLYBY_FRAMED_HEIGHT_M * 0.5).atan2(d_now);
                let zoom = self.external_fov_deg / EXTERNAL_DEFAULT_FOV_DEG;
                let dynamic_fov = (framed.to_degrees() as f32 * zoom).clamp(3.0, 60.0);
                let basis = CameraBasis::look_at(self.flyby_pos_m, jet_pos, DVec3::Y);
                CameraPose {
                    pos_m: self.flyby_pos_m,
                    basis,
                    vertical_fov_rad: dynamic_fov.to_radians(),
                    draw_cockpit: false,
                    head_offset_m: Vec3::ZERO,
                    label: self.mode.label(),
                }
            }
            CameraMode::FreeFly => CameraPose {
                pos_m: jet_pos,
                basis: CameraBasis {
                    right: right_a,
                    up: up_a,
                    forward: fwd_a,
                },
                vertical_fov_rad: 55f32.to_radians(),
                draw_cockpit: false,
                head_offset_m: Vec3::ZERO,
                label: self.mode.label(),
            },
        }
    }
}

/// Chase boom offset directly behind and above a jet pointing along `jet_fwd`.
fn chase_rest_offset(jet_fwd: DVec3) -> DVec3 {
    -jet_fwd * CHASE_ARM_M + DVec3::Y * CHASE_HEIGHT_M
}

/// Rotates the pilot's view inside the aircraft body frame by `(yaw_rad, pitch_rad)`.
fn cockpit_head_basis(
    right_v: Vec3,
    up_v: Vec3,
    fwd_v: Vec3,
    yaw_rad: f32,
    pitch_rad: f32,
) -> CameraBasis {
    let (sy, cy) = yaw_rad.sin_cos();
    let (sp, cp) = pitch_rad.sin_cos();
    // Horizontal yaw around aircraft up_v:
    let yaw_fwd = (fwd_v * cy + right_v * sy).normalize();
    let yaw_right = (right_v * cy - fwd_v * sy).normalize();
    // Vertical pitch around yaw_right:
    let look_fwd = (yaw_fwd * cp + up_v * sp).normalize();
    let look_up = (up_v * cp - yaw_fwd * sp).normalize();
    CameraBasis {
        right: yaw_right.to_array(),
        up: look_up.to_array(),
        forward: look_fwd.to_array(),
    }
}

/// Direction to the sun over Sierra Range: mid-morning, off to the side of
/// the runway and of the usual course to the mountains, so that shapes are
/// modelled by light and shadow and not lit flat from behind.
pub fn morning_sun() -> [f32; 3] {
    direction(76f32.to_radians(), 30f32.to_radians())
}

/// Interactive free-fly camera for inspecting terrain.
#[derive(Debug, Clone)]
pub struct FreeCamera {
    pub pos_m: DVec3,
    pub heading_rad: f32,
    pub pitch_rad: f32,
}

impl FreeCamera {
    /// Default viewpoint over Sierra Range.
    pub fn default_start() -> Self {
        Self {
            pos_m: DVec3::new(12400.0, 2050.0, 11200.0),
            heading_rad: 302f32.to_radians(),
            pitch_rad: -5.5f32.to_radians(),
        }
    }

    /// Places the camera at `pos_m` looking at `target_m`.
    pub fn look_from(&mut self, pos_m: DVec3, target_m: DVec3) {
        let d = target_m - pos_m;
        self.pos_m = pos_m;
        self.heading_rad = (d.x.atan2(-d.z) as f32).rem_euclid(std::f32::consts::TAU);
        self.pitch_rad =
            (d.y.atan2(d.x.hypot(d.z)) as f32).clamp(-82f32.to_radians(), 82f32.to_radians());
    }

    /// Moves and turns the camera using WASD/Arrows/Space/C.
    pub fn update(&mut self, keys: &sdl2::keyboard::KeyboardState<'_>, dt_s: f64, ground_y: f64) {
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
        self.pos_m = clamp_above_terrain(self.pos_m, ground_y, 15.0);
    }

    /// Builds a terrain scene from this free-fly camera.
    pub fn scene(&self, width: u32, height: u32) -> Scene {
        let aspect = width as f32 / height.max(1) as f32;
        Scene {
            view: SkyView {
                camera: CameraBasis::from_heading_pitch(self.heading_rad, self.pitch_rad),
                vertical_fov_rad: 55f32.to_radians(),
                aspect,
                camera_altitude_m: self.pos_m.y as f32,
                sun_dir: morning_sun(),
            },
            camera_pos_m: self.pos_m,
            palette: SkyPalette::sierra(),
            show_terrain: true,
            test_mesh: None,
            aircraft: Vec::new(),
            cockpit: None,
            hud: None,
            effects: sortie_render::effects::EffectScene::default(),
            ui_overlay: None,
            studio: None,
            time_s: 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level_basis() -> ([f32; 3], [f32; 3], [f32; 3]) {
        ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0])
    }

    #[test]
    fn chase_and_flyby_never_drop_under_steep_terrain() {
        let ground = |_: f64, _: f64| 2000.0;
        let jet = DVec3::new(0.0, 2001.5, 0.0);
        let vel = DVec3::new(0.0, 0.0, -220.0);
        let mut rig = CameraRig::new(CameraMode::Chase, jet, DVec3::NEG_Z);
        let chase = rig.evaluate(
            jet,
            vel,
            Quat::IDENTITY,
            level_basis(),
            Vec3::Y,
            None,
            &ground,
            0.1,
        );
        assert!(
            chase.pos_m.y >= 2002.5,
            "chase below terrain: {}",
            chase.pos_m.y
        );

        rig.set_mode(CameraMode::Flyby);
        let flyby = rig.evaluate(
            jet,
            vel,
            Quat::IDENTITY,
            level_basis(),
            Vec3::Y,
            None,
            &ground,
            0.1,
        );
        assert!(
            flyby.pos_m.y >= 2003.0,
            "flyby below terrain: {}",
            flyby.pos_m.y
        );
        assert!(flyby.pos_m.z < jet.z, "flyby should spawn ahead of jet");
    }

    #[test]
    fn chase_distance_does_not_depend_on_airspeed() {
        let ground = |_: f64, _: f64| 0.0;
        let settled_distance = |speed_mps: f64| {
            let mut jet = DVec3::new(0.0, 3000.0, 0.0);
            let vel = DVec3::NEG_Z * speed_mps;
            let mut rig = CameraRig::new(CameraMode::Chase, jet, DVec3::NEG_Z);
            let dt = 1.0 / 60.0;
            let mut distance = 0.0;
            for _ in 0..180 {
                jet += vel * dt;
                let pose = rig.evaluate(
                    jet,
                    vel,
                    Quat::IDENTITY,
                    level_basis(),
                    Vec3::Y,
                    None,
                    &ground,
                    dt,
                );
                distance = (pose.pos_m - jet).length();
            }
            distance
        };
        let parked = settled_distance(0.0);
        assert!((settled_distance(600.0) - parked).abs() < 0.01);
        assert!((15.0..25.0).contains(&parked), "distance {parked}");
    }

    #[test]
    fn free_camera_faces_the_jet_it_is_placed_near() {
        let mut cam = FreeCamera::default_start();
        let from = DVec3::new(10.0, 1020.0, 40.0);
        let jet = DVec3::new(-30.0, 1000.0, -5.0);
        cam.look_from(from, jet);
        let basis = CameraBasis::from_heading_pitch(cam.heading_rad, cam.pitch_rad);
        let expected = (jet - from).normalize().as_vec3();
        assert!(Vec3::from(basis.forward).dot(expected) > 0.9999);
    }

    #[test]
    fn padlock_tracks_target_and_handles_missing_target() {
        let ground = |_: f64, _: f64| 0.0;
        let jet = DVec3::new(0.0, 1500.0, 0.0);
        let target = DVec3::new(400.0, 1700.0, -400.0);
        let mut rig = CameraRig::new(CameraMode::Padlock, jet, DVec3::NEG_Z);
        let mut pose = rig.evaluate(
            jet,
            DVec3::NEG_Z * 200.0,
            Quat::IDENTITY,
            level_basis(),
            Vec3::new(0.0, 0.8, 3.0),
            Some(target),
            &ground,
            0.5,
        );
        for _ in 0..10 {
            pose = rig.evaluate(
                jet,
                DVec3::NEG_Z * 200.0,
                Quat::IDENTITY,
                level_basis(),
                Vec3::new(0.0, 0.8, 3.0),
                Some(target),
                &ground,
                0.2,
            );
        }
        assert_eq!(pose.label, "PADLOCK");
        let expected = (target - pose.pos_m).normalize().as_vec3();
        let actual = Vec3::from(pose.basis.forward);
        assert!(actual.dot(expected) > 0.99, "dot={}", actual.dot(expected));

        let no_tgt = rig.evaluate(
            jet,
            DVec3::NEG_Z * 200.0,
            Quat::IDENTITY,
            level_basis(),
            Vec3::new(0.0, 0.8, 3.0),
            None,
            &ground,
            0.2,
        );
        assert_eq!(no_tgt.label, "PADLOCK (NO TGT)");
    }

    #[test]
    fn cockpit_head_look_and_zoom_respect_limits_and_center() {
        let mut rig = CameraRig::new(CameraMode::Cockpit, DVec3::ZERO, DVec3::NEG_Z);
        let mut frame = ActionFrame {
            axes: [0.0; AxisAction::COUNT],
            throttle: 0.5,
            held: [false; ButtonAction::COUNT],
            pressed: [false; ButtonAction::COUNT],
        };
        frame.axes[AxisAction::LookYaw.index()] = 1.0;
        frame.axes[AxisAction::Zoom.index()] = 1.0;
        for _ in 0..60 {
            rig.apply_input(&frame, 0.1);
        }
        assert!(rig.head_yaw_rad <= 155f32.to_radians() + 1e-4);
        assert!((rig.cockpit_fov_deg - MIN_FOV_DEG).abs() < 1e-4);

        rig.center_view();
        assert_eq!(rig.head_yaw_rad, 0.0);
        assert!((rig.cockpit_fov_deg - COCKPIT_DEFAULT_FOV_DEG).abs() < 1e-4);
    }

    #[test]
    fn view_reacts_to_speed_and_g_and_not_at_zero_strength() {
        let settle = |reaction: f32, speed0: f64, accel: f64, nz: f64, mode: CameraMode| {
            let mut rig = CameraRig::new(mode, DVec3::new(0.0, 3000.0, 0.0), DVec3::NEG_Z);
            rig.reaction = reaction;
            let dt = 1.0 / 60.0;
            for k in 0..240 {
                rig.react(speed0 + accel * dt * f64::from(k), nz, dt);
                rig.evaluate(
                    DVec3::new(0.0, 3000.0, 0.0),
                    DVec3::NEG_Z * speed0,
                    Quat::IDENTITY,
                    level_basis(),
                    Vec3::Y,
                    None,
                    &|_, _| 0.0,
                    dt,
                );
            }
            rig.evaluate(
                DVec3::new(0.0, 3000.0, 0.0),
                DVec3::NEG_Z * speed0,
                Quat::IDENTITY,
                level_basis(),
                Vec3::Y,
                None,
                &|_, _| 0.0,
                dt,
            )
        };
        let distance = |p: CameraPose| (p.pos_m - DVec3::new(0.0, 3000.0, 0.0)).length();
        let slow = settle(1.0, 60.0, 0.0, 1.0, CameraMode::Chase);
        let fast = settle(1.0, 450.0, 0.0, 1.0, CameraMode::Chase);
        let widened = (fast.vertical_fov_rad - slow.vertical_fov_rad).to_degrees();
        assert!((widened - 8.0).abs() < 0.01, "{widened}");
        let pushed = settle(1.0, 200.0, 10.0, 1.0, CameraMode::Chase);
        let back = distance(pushed) - distance(slow);
        assert!((3.5..=4.1).contains(&back), "{back}");

        let pulling = settle(1.0, 200.0, 0.0, 7.0, CameraMode::Cockpit);
        assert!((-0.046..-0.03).contains(&pulling.head_offset_m.y));
        let rigid = settle(0.0, 450.0, 10.0, 7.0, CameraMode::Cockpit);
        assert_eq!(rigid.head_offset_m, Vec3::ZERO);
        assert_eq!(rigid.vertical_fov_rad, COCKPIT_DEFAULT_FOV_DEG.to_radians());
    }
}
