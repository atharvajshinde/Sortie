//! Camera modes, cockpit head-look & zoom, chase, flyby, padlock and terrain clearance.

use glam::{DVec3, Quat, Vec3};
use sdl2::keyboard::Scancode;
use sortie_input::{ActionFrame, AxisAction, ButtonAction};
use sortie_render::camera::{CameraBasis, clamp_above_terrain, direction};
use sortie_render::scene::Scene;
use sortie_render::sky::{SkyPalette, SkyView};

use crate::pilot::head::Aim;
use crate::pilot::{Attention, AutoLook, Focus, Head, Motion, Sight};

#[cfg(test)]
mod tests;

const MIN_FOV_DEG: f32 = 24.0;
const MAX_FOV_DEG: f32 = 78.0;
/// Views start as wide as they go; the zoom keys only narrow them.
const COCKPIT_DEFAULT_FOV_DEG: f32 = MAX_FOV_DEG;
const EXTERNAL_DEFAULT_FOV_DEG: f32 = MAX_FOV_DEG;

/// Chase boom length and height, metres. The F-16C is 15 m long.
const CHASE_ARM_M: f64 = 19.0;
const CHASE_HEIGHT_M: f64 = 3.6;
/// Wingspan up to which the boom is long enough, metres. It grows with wider jets.
const CHASE_SPAN_M: f64 = 18.0;
/// Rate at which the chase boom swings round to follow the jet's attitude, 1/s.
const CHASE_SWING_PER_S: f64 = 6.0;
/// The same while it follows the aim circle, which the hand moves.
const CHASE_SWING_AIM_PER_S: f64 = 14.0;
/// Rate at which the chase view goes over to the aim circle and back, 1/s.
const CHASE_AIM_BLEND_PER_S: f64 = 5.0;
/// The head turns a third of the way to the aim circle, or more to keep the circle this
/// near the middle of the view.
const AIM_FOLLOW: f32 = 0.35;
const AIM_IN_VIEW_RAD: f32 = 22.0 * std::f32::consts::PI / 180.0;
/// With the circle farther from the nose than this, auto look waits.
const AIM_BUSY_RAD: f32 = 12.0 * std::f32::consts::PI / 180.0;
/// Most the view widens with speed, degrees.
const SPEED_FOV_DEG: f64 = 8.0;
/// True airspeeds at which it starts to widen and is widest, m/s.
const SPEED_FOV_RANGE_MPS: (f64, f64) = (120.0, 420.0);
/// From the cockpit the view stays calm longer and then widens faster, and
/// all the way only near the ground, below the first height and up to the
/// second, metres.
const COCKPIT_SPEED_FOV_MPS: (f64, f64) = (170.0, 400.0);
const RUSHING_GROUND_M: (f32, f32) = (150.0, 1_500.0);
const HIGH_UP_SHARE: f32 = 0.55;
/// Hard G narrows it by up to this, between these load factors, over so long.
const TUNNEL_DEG: f32 = 5.0;
const TUNNEL_G: (f32, f32) = (4.0, 9.0);
const TUNNEL_S: (f64, f64) = (0.5, 0.9);
/// Farthest the chase camera drops back under acceleration, metres, and the
/// acceleration that takes it there, m/s².
const CHASE_DROP_BACK_M: f64 = 4.0;
const CHASE_DROP_BACK_AT_MPS2: f64 = 10.0;

/// How fast the trembling after a sonic boom dies away, 1/s, and its size at
/// the start as a share of the view's height.
const JOLT_FADE_PER_S: f32 = 5.0;
const JOLT_VIEW_SHARE: f32 = 0.014;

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
            // The padlock turns the view by itself, so it has only its own key.
            Self::Flyby | Self::Padlock => Self::FreeFly,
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

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much speed widens the pilot's view, degrees at the default zoom.
fn cockpit_widening_deg(speed_mps: f64, agl_m: f32) -> f32 {
    let (lo, hi) = COCKPIT_SPEED_FOV_MPS;
    let fast = smoothstep(((speed_mps - lo) / (hi - lo)) as f32);
    let (low, high) = RUSHING_GROUND_M;
    let near = 1.0 - smoothstep((agl_m - low) / (high - low));
    SPEED_FOV_DEG as f32 * fast * (HIGH_UP_SHARE + (1.0 - HIGH_UP_SHARE) * near)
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

/// A press of the free look key that is shorter than this, and in which the
/// mouse hardly moves, looks ahead again: seconds and pixels.
const TAP: (f32, f32) = (0.25, 12.0);
/// Turn of the view for each pixel of mouse movement at 100% and default zoom.
const MOUSE_LOOK_RAD_PER_PX: f32 = 0.12 * std::f32::consts::PI / 180.0;
/// The key of free look while it is down.
#[derive(Debug, Clone, Copy, Default)]
struct Hold {
    down_s: f32,
    /// How far the mouse has moved meanwhile, pixels.
    moved_px: f32,
    /// A finger drags the view. It has no key to look ahead again, so that
    /// happens when it is lifted.
    finger: bool,
}

/// Stateful flight camera rig supporting cockpit head-look, zoom, chase, flyby and padlock.
#[derive(Debug, Clone)]
pub struct CameraRig {
    /// Active view mode.
    pub mode: CameraMode,
    /// The pilot's head, for the views from the cockpit.
    pub head: Head,
    /// What the pilot looks at by themselves.
    pub attention: Attention,
    /// Where the player has turned the head, until auto look takes over.
    own_look: Option<Aim>,
    /// The key of free look is down.
    free_look: Option<Hold>,
    /// The view stays where free look left it, until the player looks ahead.
    stays: bool,
    /// Speed of the mouse in free look, 1 is normal; negative pitch inverts.
    pub mouse_look: [f32; 2],
    /// Direction of the aim circle in the world, while the mouse steers by it.
    pub steer_to: Option<Vec3>,
    /// Where fear makes the pilot look, over everything else.
    pub gripped: Option<Aim>,
    /// How far the chase view has gone over to the circle, `0..=1`, and where
    /// the circle was last.
    chase_aim: (f64, DVec3),
    /// What the pilot looks at now.
    pub focus: Option<Focus>,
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
    /// The same from the cockpit, less what hard G takes away.
    cockpit_speed_fov_deg: f32,
    tunnel_deg: f32,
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
    /// What is left of a sonic boom's blow, `0..=1`, and the seconds since it.
    jolt: (f32, f32),
    /// Length of the chase boom, 1 for a fighter.
    boom: f64,
}

impl CameraRig {
    /// Initialises the camera rig anchored behind the starting aircraft pose.
    pub fn new(initial_mode: CameraMode, jet_pos: DVec3, jet_fwd: DVec3) -> Self {
        let chase_offset_m = chase_rest_offset(jet_fwd);
        Self {
            mode: initial_mode,
            head: Head::default(),
            attention: Attention::default(),
            own_look: None,
            free_look: None,
            stays: false,
            mouse_look: [1.0; 2],
            gripped: None,
            steer_to: None,
            chase_aim: (0.0, jet_fwd),
            focus: None,
            cockpit_fov_deg: COCKPIT_DEFAULT_FOV_DEG,
            external_fov_deg: EXTERNAL_DEFAULT_FOV_DEG,
            chase_orbit_yaw: 0.0,
            chase_orbit_pitch: 0.0,
            reaction: 1.0,
            last_speed_mps: None,
            accel_mps2: 0.0,
            speed_fov_deg: 0.0,
            cockpit_speed_fov_deg: 0.0,
            tunnel_deg: 0.0,
            chase_offset_m,
            flyby_pos_m: jet_pos + chase_offset_m,
            flyby_seeded: false,
            flyby_side: 1.0,
            jolt: (0.0, 0.0),
            boom: 1.0,
        }
    }

    /// The same with a chase boom that suits a jet of this wingspan.
    pub fn sized(mut self, wingspan_m: f64) -> Self {
        let boom = (wingspan_m / CHASE_SPAN_M).max(1.0);
        self.chase_offset_m *= boom / self.boom;
        self.boom = boom;
        self
    }

    /// Snaps chase/flyby state immediately after an aircraft teleport or reset.
    pub fn snap_to_jet(&mut self, jet_fwd: DVec3) {
        self.chase_offset_m = chase_rest_offset(jet_fwd) * self.boom;
        self.flyby_seeded = false;
        self.last_speed_mps = None;
        self.accel_mps2 = 0.0;
        self.tunnel_deg = 0.0;
        self.head.settle();
        self.head.snap(Aim::REST);
        self.attention.reset();
        self.own_look = None;
        self.stays = false;
        self.focus = None;
        self.steer_to = None;
        self.chase_aim = (0.0, jet_fwd);
    }

    /// Follows the jet's speed, which widens the view and lets the chase
    /// camera fall back. Call once per frame before [`Self::look`].
    pub fn react(&mut self, speed_mps: f64, dt_s: f64) {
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
    }

    /// Moves the pilot's head: to where the player turned it, or to what the
    /// pilot finds worth a look in `sight`. Call once per frame before
    /// [`Self::evaluate`].
    pub fn look(&mut self, sight: &Sight, motion: &Motion, dt_s: f64) {
        let dt = dt_s as f32;
        if self.stays {
            // Nothing takes this look away but the player.
            self.attention.steered();
        }
        let speed = self.last_speed_mps.unwrap_or(0.0);
        self.cockpit_speed_fov_deg = cockpit_widening_deg(speed, motion.agl_m);
        let (lo, hi) = TUNNEL_G;
        let tunnel = TUNNEL_DEG * smoothstep((motion.felt_g.y - lo) / (hi - lo));
        let takes_s = if tunnel > self.tunnel_deg {
            TUNNEL_S.0
        } else {
            TUNNEL_S.1
        };
        self.tunnel_deg +=
            (tunnel - self.tunnel_deg) * (1.0 - (-dt_s.max(0.0) / takes_s).exp()) as f32;
        let gaze = (self.head.yaw_rad(), self.head.pitch_rad());
        self.focus = match self.mode {
            // The player may look away from the target for a while.
            CameraMode::Padlock if !self.attention.is_steered() => {
                self.attention.padlock(sight, gaze, dt)
            }
            _ => self.attention.update(sight, gaze, dt),
        };
        let circle = self
            .steer_to
            .filter(|_| self.mode == CameraMode::Cockpit && !self.attention.is_steered())
            .map(|to| {
                let off = self.attention.settings.mode == AutoLook::Off;
                towards_circle(sight, to, if off { 0.0 } else { AIM_FOLLOW })
            });
        if circle.is_some_and(|(off_nose, _)| off_nose > AIM_BUSY_RAD) {
            self.focus = None;
        }
        let taken_over = self.focus.is_some()
            || (circle.is_some() && self.attention.settings.mode != AutoLook::Off)
            || (!self.attention.is_steered()
                && (self.mode == CameraMode::Padlock
                    || self.attention.settings.mode == AutoLook::Always));
        if taken_over {
            self.own_look = None;
        }
        let aim = self
            .focus
            .map(|f| f.aim)
            .or(self.own_look)
            .or(circle.map(|(_, aim)| aim))
            .unwrap_or(Aim::REST);
        let gripped = (self.gripped).filter(|_| self.attention.settings.mode != AutoLook::Off);
        let aim = gripped.unwrap_or(aim);
        self.head.step(aim, motion, dt);
    }

    /// `zoom_deg` widened by speed and narrowed by G, in radians. Both shrink
    /// with the zoom, so a zoomed view stays zoomed.
    fn view_angle_rad(&self, zoom_deg: f32, default_deg: f32) -> f32 {
        let reacts_deg = if self.mode.is_cockpit() {
            self.cockpit_speed_fov_deg - self.tunnel_deg
        } else {
            self.speed_fov_deg as f32
        };
        let extra = reacts_deg * self.reaction * (zoom_deg / default_deg);
        (zoom_deg + extra).to_radians()
    }

    /// Resets cockpit head look, chase orbit and FOV zoom to their defaults.
    pub fn center_view(&mut self) {
        self.look_ahead();
        self.cockpit_fov_deg = COCKPIT_DEFAULT_FOV_DEG;
        self.external_fov_deg = EXTERNAL_DEFAULT_FOV_DEG;
    }

    /// The pilot looks ahead again, or at what auto look finds, and the chase
    /// camera goes back behind the jet. The zoom stays.
    fn look_ahead(&mut self) {
        self.own_look = None;
        self.stays = false;
        self.attention.released();
        self.chase_orbit_yaw = 0.0;
        self.chase_orbit_pitch = 0.0;
    }

    /// The mouse belongs to free look, so it cannot steer.
    pub fn free_look_on(&self) -> bool {
        self.free_look.is_some()
    }

    /// The player looks round or has left the view turned.
    pub fn looks_round(&self) -> bool {
        self.free_look_on() || self.stays
    }

    /// How far a pixel of mouse movement turns the view at the present zoom.
    pub fn rad_per_px(&self) -> f32 {
        let (zoom, normal) = if self.mode.is_cockpit() {
            (self.cockpit_fov_deg, COCKPIT_DEFAULT_FOV_DEG)
        } else {
            (self.external_fov_deg, EXTERNAL_DEFAULT_FOV_DEG)
        };
        // A zoomed view turns less, so the picture moves as fast.
        MOUSE_LOOK_RAD_PER_PX * zoom / normal
    }

    /// The mouse turns the view now, so the pointer belongs to the game.
    pub fn uses_mouse(&self) -> bool {
        self.free_look_on() && (self.mode.is_cockpit() || self.mode == CameraMode::Chase)
    }

    /// Forgets a key that was down when a menu opened. A view that it has turned
    /// stays; any other goes on as before, for no note tells the player here
    /// that the mouse no longer steers.
    pub fn drop_free_look_key(&mut self) {
        let Some(hold) = self.free_look.take() else {
            return;
        };
        if hold.moved_px >= TAP.1 && !hold.finger {
            self.stays = true;
        } else if !self.stays {
            self.own_look = None;
            self.attention.released();
        }
    }

    /// Follows the key of free look: a tap looks ahead, and after a hold the
    /// view stays where it is.
    fn step_free_look(&mut self, frame: &ActionFrame, dt_s: f32) {
        if frame.just_pressed(ButtonAction::FreeLook) {
            self.free_look = Some(Hold::default());
        } else if frame.is_held(ButtonAction::FreeLook) && self.free_look.is_none() {
            self.free_look = Some(Hold {
                finger: !self.stays,
                ..Hold::default()
            });
        }
        if !self.mode.is_cockpit() && self.mode != CameraMode::Chase {
            // These views have nothing to turn.
            self.free_look = None;
        }
        let Some(hold) = &mut self.free_look else {
            return;
        };
        if frame.is_held(ButtonAction::FreeLook) {
            hold.down_s += dt_s;
            hold.moved_px += frame.mouse_look_px.iter().map(|p| p.abs()).sum::<f32>();
            return;
        }
        let Hold {
            down_s,
            moved_px,
            finger,
        } = *hold;
        self.free_look = None;
        if finger {
            self.own_look = None;
            self.attention.released();
        } else if down_s < TAP.0 && moved_px < TAP.1 {
            self.look_ahead();
        } else {
            self.stays = true;
        }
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
            // A view left turned would keep the head from the target.
            self.look_ahead();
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

        self.step_free_look(frame, dt);
        let mouse = if self.uses_mouse() {
            let per_px = self.rad_per_px();
            [0, 1].map(|k| frame.mouse_look_px[k] * self.mouse_look[k] * per_px)
        } else {
            [0.0; 2]
        };

        match self.mode {
            CameraMode::Cockpit | CameraMode::Padlock => {
                // Hat, numpad or stick set a speed; the mouse in free look
                // moves the head by a distance.
                let rate = 2.0_f32;
                let looks = look_yaw.abs() > 0.01 || look_pitch.abs() > 0.01;
                if looks || self.free_look_on() {
                    self.attention.steered();
                    let from = self.own_look.unwrap_or(Aim {
                        yaw_rad: self.head.yaw_rad(),
                        pitch_rad: self.head.pitch_rad(),
                        steered: true,
                    });
                    self.own_look = Some(
                        Aim {
                            yaw_rad: from.yaw_rad + look_yaw * rate * dt,
                            pitch_rad: from.pitch_rad + look_pitch * rate * dt,
                            steered: true,
                        }
                        .pushed(mouse[0], mouse[1]),
                    );
                }
            }
            CameraMode::Chase => {
                let rate = 1.8_f32;
                self.chase_orbit_yaw = (self.chase_orbit_yaw + look_yaw * rate * dt + mouse[0])
                    .clamp(-std::f32::consts::PI, std::f32::consts::PI);
                self.chase_orbit_pitch =
                    (self.chase_orbit_pitch + look_pitch * rate * dt + mouse[1])
                        .clamp(-35f32.to_radians(), 60f32.to_radians());
            }
            CameraMode::Flyby | CameraMode::FreeFly => {}
        }
    }

    /// A blow of air strikes the camera, `0..=1`.
    pub fn strike(&mut self, strength: f32) {
        if strength > self.jolt.0 {
            self.jolt = (strength.min(1.0), 0.0);
        }
    }

    /// Lets the view tremble after [`Self::strike`]. Call once per frame.
    pub fn tremble(&mut self, pose: &mut CameraPose, dt_s: f64) {
        let (strength, time_s) = &mut self.jolt;
        *strength *= (-JOLT_FADE_PER_S * dt_s as f32).exp();
        *time_s += dt_s as f32;
        if *strength < 0.01 {
            *strength = 0.0;
            return;
        }
        // A narrow view magnifies the shaking, so it follows the angle seen.
        let size = JOLT_VIEW_SHARE * pose.vertical_fov_rad * *strength * self.reaction;
        let t = *time_s;
        let up_down = size * (t * 71.0).cos();
        let sideways = 0.6 * size * (t * 53.0 + 0.8).sin();
        let (right, up, forward) = (
            Vec3::from(pose.basis.right),
            Vec3::from(pose.basis.up),
            Vec3::from(pose.basis.forward),
        );
        let turn = Quat::from_axis_angle(right, up_down) * Quat::from_axis_angle(up, sideways);
        pose.basis = CameraBasis {
            right: (turn * right).to_array(),
            up: (turn * up).to_array(),
            forward: (turn * forward).to_array(),
        };
    }

    /// Forward, up and right for the chase camera, and how far they are the
    /// aim circle's: the jet's own axes, or a level view towards the circle.
    fn chase_axes(&mut self, fwd: DVec3, up: DVec3, dt_s: f64) -> (DVec3, DVec3, DVec3, f64) {
        let (blend, last) = &mut self.chase_aim;
        let goal = if let Some(to) = self.steer_to {
            *last = to.as_dvec3();
            // Only a look that the player has left there stays as an offset.
            if !self.stays {
                let ease = 1.0 - (-dt_s * CHASE_AIM_BLEND_PER_S).exp();
                self.chase_orbit_yaw -= self.chase_orbit_yaw * ease as f32;
                self.chase_orbit_pitch -= self.chase_orbit_pitch * ease as f32;
            }
            1.0
        } else {
            0.0
        };
        *blend += (goal - *blend) * (1.0 - (-dt_s * CHASE_AIM_BLEND_PER_S).exp());
        if *blend < 1e-3 {
            return (fwd, up, fwd.cross(up).normalize(), 0.0);
        }
        let aimed_up = last.cross(DVec3::Y).cross(*last).normalize_or(up);
        let forward = fwd.lerp(*last, *blend).normalize_or(fwd);
        let up = up.lerp(aimed_up, *blend);
        let right = forward.cross(up).normalize_or(fwd.cross(DVec3::Y));
        (forward, right.cross(forward), right, *blend)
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

        match self.mode {
            CameraMode::Cockpit | CameraMode::Padlock => {
                let head_offset_m = self.head.eye_offset_m();
                let raw_eye = jet_pos + (jet_rot * (eye_point_local + head_offset_m)).as_dvec3();
                let eye = clamp_above_terrain(raw_eye, ground_height_m(raw_eye.x, raw_eye.z), 1.0);
                let basis = cockpit_head_basis(
                    right_v,
                    up_v,
                    fwd_v,
                    self.head.yaw_rad(),
                    self.head.view_pitch_rad(),
                    self.head.roll_rad(),
                );
                CameraPose {
                    pos_m: eye,
                    basis,
                    vertical_fov_rad: self
                        .view_angle_rad(self.cockpit_fov_deg, COCKPIT_DEFAULT_FOV_DEG),
                    draw_cockpit: true,
                    head_offset_m,
                    label: if self.mode == CameraMode::Padlock && self.focus.is_none() {
                        "PADLOCK (NO TGT)"
                    } else {
                        self.mode.label()
                    },
                }
            }
            CameraMode::Chase => {
                let (fwd_d, up_d, right_d, aimed) =
                    self.chase_axes(fwd_v.as_dvec3(), up_v.as_dvec3(), dt_s);

                let (sy, cy) = (self.chase_orbit_yaw as f64).sin_cos();
                let (sp, cp) = (self.chase_orbit_pitch as f64).sin_cos();
                let arm_dir = (-fwd_d * cy + right_d * sy) * cp + up_d * sp;
                let drop_back = CHASE_DROP_BACK_M
                    * f64::from(self.reaction)
                    * (self.accel_mps2 / CHASE_DROP_BACK_AT_MPS2).clamp(0.0, 1.0);
                let target_offset =
                    (arm_dir * (CHASE_ARM_M + drop_back) + up_d * CHASE_HEIGHT_M) * self.boom;

                // Swing the boom, then restore its length: a straight blend
                // between two directions would cut the corner through the jet.
                let swing = CHASE_SWING_PER_S + (CHASE_SWING_AIM_PER_S - CHASE_SWING_PER_S) * aimed;
                let lag = 1.0 - (-dt_s * swing).exp();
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

/// Angle between the nose and the aim circle, and where the head turns for it:
/// by the share `follow` of the way, or more so that the circle stays in view.
fn towards_circle(sight: &Sight, to: Vec3, follow: f32) -> (f32, Aim) {
    let off_nose = sight.forward.angle_between(to);
    let turn = (off_nose * follow).max(off_nose - AIM_IN_VIEW_RAD);
    let gaze = match sight.forward.cross(to).try_normalize() {
        Some(axis) => Quat::from_axis_angle(axis, turn) * sight.forward,
        None => sight.forward,
    };
    let (x, y, z) = (
        gaze.dot(sight.right),
        gaze.dot(sight.up),
        gaze.dot(sight.forward),
    );
    // The resting view looks a little down; that fades as the head turns.
    let rest = Aim::REST.pitch_rad * (1.0 - turn / AIM_IN_VIEW_RAD).max(0.0);
    let aim = Aim {
        yaw_rad: x.atan2(z),
        pitch_rad: y.atan2(x.hypot(z)) + rest,
        steered: false,
    };
    (off_nose, aim.clamped())
}

/// Turns the pilot's view inside the aircraft body frame by `yaw_rad` and
/// `pitch_rad`, then tilts it clockwise by `roll_rad`.
fn cockpit_head_basis(
    right_v: Vec3,
    up_v: Vec3,
    fwd_v: Vec3,
    yaw_rad: f32,
    pitch_rad: f32,
    roll_rad: f32,
) -> CameraBasis {
    let (sy, cy) = yaw_rad.sin_cos();
    let (sp, cp) = pitch_rad.sin_cos();
    // Horizontal yaw around aircraft up_v:
    let yaw_fwd = (fwd_v * cy + right_v * sy).normalize();
    let yaw_right = (right_v * cy - fwd_v * sy).normalize();
    // Vertical pitch around yaw_right:
    let look_fwd = (yaw_fwd * cp + up_v * sp).normalize();
    let look_up = (up_v * cp - yaw_fwd * sp).normalize();
    let (sr, cr) = roll_rad.sin_cos();
    CameraBasis {
        right: (yaw_right * cr - look_up * sr).to_array(),
        up: (look_up * cr + yaw_right * sr).to_array(),
        forward: look_fwd.to_array(),
    }
}

/// Direction to the sun for looking at terrain outside a flight:
/// mid-morning, so that shapes are modelled by light and shadow.
fn morning_sun() -> [f32; 3] {
    direction(76f32.to_radians(), 30f32.to_radians())
}

/// Interactive free-fly camera for inspecting terrain.
#[derive(Debug, Clone)]
pub struct FreeCamera {
    pub pos_m: DVec3,
    pub heading_rad: f32,
    pub pitch_rad: f32,
}

/// Lowest free camera above the ground: a person crouching.
const FREE_CAMERA_LOWEST_M: f64 = 1.2;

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

        // Walking pace beside things on the ground, faster with height.
        let near_ground = ((self.pos_m.y - ground_y) / 70.0).clamp(0.03, 1.0);
        let speed_mps = near_ground
            * if keys.is_scancode_pressed(Scancode::LShift)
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
        self.pos_m = clamp_above_terrain(self.pos_m, ground_y, FREE_CAMERA_LOWEST_M);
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
            people: Vec::new(),
            cockpit: None,
            hud: None,
            effects: sortie_render::effects::EffectScene::default(),
            ui_overlay: None,
            dark: None,
            ordnance: sortie_render::scene::Ordnance::default(),
            ships: Default::default(),
            ramp: sortie_render::ramp::RampScene::default(),
            clouds: sortie_render::clouds::CloudWeather::default(),
            night: sortie_core::night::NightSky::default(),
            studio: None,
            time_s: 0.0,
        }
    }
}
