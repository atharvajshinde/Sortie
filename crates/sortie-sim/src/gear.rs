//! Tricycle landing gear: oleo spring-damper struts, nosewheel steering,
//! differential brakes, smooth Coulomb friction circle and ground contact.

use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

use crate::frames;

/// One retractable tricycle oleo strut specification (body FRD coordinates
/// relative to CG).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrutSpec {
    /// Strut name (`"gear_nose"`, `"gear_main_L"`, `"gear_main_R"`).
    pub name: String,
    /// Uncompressed wheel-contact position in body FRD metres relative to CG
    /// (`+X` forward, `+Y` right, `+Z` down).
    pub contact_body_m: [f64; 3],
    /// Maximum oleo compression travel in metres.
    pub max_stroke_m: f64,
    /// Spring stiffness in N/m.
    pub spring_n_per_m: f64,
    /// Compression damping in N·s/m.
    pub damp_compress_ns_per_m: f64,
    /// Rebound damping in N·s/m.
    pub damp_rebound_ns_per_m: f64,
    /// Rolling resistance coefficient.
    pub mu_roll: f64,
    /// Peak braking friction coefficient.
    pub mu_brake: f64,
    /// Lateral tire cornering friction coefficient.
    pub mu_lateral: f64,
    /// True if steerable (nosewheel).
    pub steerable: bool,
    /// True if braked (main wheels).
    pub braked: bool,
}

/// Complete tricycle gear configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GearSpec {
    /// Nosewheel strut.
    pub nose: StrutSpec,
    /// Left main strut.
    pub main_l: StrutSpec,
    /// Right main strut.
    pub main_r: StrutSpec,
    /// Retract / extend cycle time in seconds.
    pub cycle_time_s: f64,
    /// Maximum nosewheel steering angle at taxi speed in radians.
    pub max_steer_rad: f64,
    /// Minimum fuselage belly height below CG in metres (for crash / belly contact).
    pub belly_clearance_m: f64,
}

/// Live landing-gear state (deployment, compression per strut, weight-on-wheels).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GearState {
    /// Deployment fraction `0.0` (retracted) .. `1.0` (down & locked).
    pub deploy: f64,
    /// Nosewheel steering angle in radians (+ right).
    pub steer_rad: f64,
    /// Current oleo compression in metres `[nose, main_l, main_r]`.
    pub compression_m: [f64; 3],
    /// Previous step compression for strut velocity calculation.
    prev_compression_m: [f64; 3],
    /// True if any wheel is carrying ground load.
    pub weight_on_wheels: bool,
    /// True if fuselage impacted terrain (gear up or excessive sink rate).
    pub crashed: bool,
}

impl GearState {
    /// Retracted airborne state.
    pub fn retracted() -> Self {
        Self {
            deploy: 0.0,
            steer_rad: 0.0,
            compression_m: [0.0; 3],
            prev_compression_m: [0.0; 3],
            weight_on_wheels: false,
            crashed: false,
        }
    }

    /// Deployed and locked state (for runway spawn / approach).
    pub fn deployed() -> Self {
        Self {
            deploy: 1.0,
            ..Self::retracted()
        }
    }
}

/// Total ground contact forces and moments in body FRD axes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GearOutput {
    /// Total ground reaction force in body FRD axes (newtons).
    pub force_body_n: DVec3,
    /// Total ground reaction moment about CG in body FRD axes (N·m).
    pub moment_body_nm: DVec3,
}

/// Evaluates landing gear extension, strut contacts, tire friction and belly impact.
#[allow(clippy::too_many_arguments)]
pub fn step_gear<F>(
    spec: &GearSpec,
    state: &mut GearState,
    gear_down_cmd: bool,
    steer_input: f64,
    brake_l: f64,
    brake_r: f64,
    pos_ned_m: DVec3,
    vel_ned_mps: DVec3,
    att: DQuat,
    omega_body_rad_s: DVec3,
    ground_height_m: &F,
    dt_s: f64,
) -> GearOutput
where
    F: Fn(f64, f64) -> f64,
{
    let rate = 1.0 / spec.cycle_time_s.max(0.5);
    if gear_down_cmd {
        state.deploy = (state.deploy + rate * dt_s).min(1.0);
    } else if !state.weight_on_wheels {
        state.deploy = (state.deploy - rate * dt_s).max(0.0);
    }

    // Speed-scheduled nosewheel steering (high authority at taxi, gentle at 100 kt).
    let ground_speed = vel_ned_mps.x.hypot(vel_ned_mps.y);
    let steer_scale = (1.0 / (1.0 + (ground_speed / 28.0).powi(2))).clamp(0.12, 1.0);
    state.steer_rad = steer_input.clamp(-1.0, 1.0) * spec.max_steer_rad * steer_scale;

    let mut total_force_ned = DVec3::ZERO;
    let mut total_moment_body = DVec3::ZERO;
    let mut any_wow = false;

    let struts = [
        (&spec.nose, 0usize, 0.0),
        (&spec.main_l, 1usize, brake_l.clamp(0.0, 1.0)),
        (&spec.main_r, 2usize, brake_r.clamp(0.0, 1.0)),
    ];

    let att_inv = att.conjugate();
    let omega_ned = att * omega_body_rad_s;

    if state.deploy > 0.85 {
        for (strut, idx, brake) in struts {
            let r_body = DVec3::from_array(strut.contact_body_m);
            let r_ned = att * r_body;
            let wheel_ned = pos_ned_m + r_ned;
            // Query terrain elevation at render (x=east, z=-north)
            let wheel_render = frames::ned_to_render_pos(wheel_ned);
            let ground_y = ground_height_m(wheel_render.x, wheel_render.z);
            let wheel_alt = -wheel_ned.z;
            let comp = (ground_y - wheel_alt).max(0.0);

            let prev = state.compression_m[idx];
            state.prev_compression_m[idx] = prev;
            state.compression_m[idx] = comp.min(strut.max_stroke_m * 1.4);

            if comp <= 0.0 {
                continue;
            }
            any_wow = true;

            // Vertical wheel velocity (+ downwards into ground).
            let wheel_vel_ned = vel_ned_mps + omega_ned.cross(r_ned);
            let v_down = wheel_vel_ned.z;
            let damp = if v_down > 0.0 {
                strut.damp_compress_ns_per_m
            } else {
                strut.damp_rebound_ns_per_m
            };

            // Progressive bump stop above 85% stroke prevents ground punch-through on hard landings.
            let bump = if comp > strut.max_stroke_m * 0.85 {
                let over = comp - strut.max_stroke_m * 0.85;
                over * strut.spring_n_per_m * 4.5
            } else {
                0.0
            };
            let f_normal = (comp * strut.spring_n_per_m + bump + v_down * damp).max(0.0);
            if f_normal <= 0.0 {
                continue;
            }

            // Tire horizontal frame in NED (forward along wheel heading, right perpendicular).
            let fwd_raw = att * DVec3::X;
            let mut fwd_h = DVec3::new(fwd_raw.x, fwd_raw.y, 0.0);
            if fwd_h.length_squared() < 1e-6 {
                fwd_h = DVec3::X;
            } else {
                fwd_h = fwd_h.normalize();
            }
            if strut.steerable {
                let (ss, cs) = state.steer_rad.sin_cos();
                fwd_h = DVec3::new(
                    fwd_h.x * cs - fwd_h.y * ss,
                    fwd_h.x * ss + fwd_h.y * cs,
                    0.0,
                );
            }
            let right_h = DVec3::new(-fwd_h.y, fwd_h.x, 0.0);

            let v_fwd = wheel_vel_ned.dot(fwd_h);
            let v_lat = wheel_vel_ned.dot(right_h);

            // Smooth tanh Coulomb friction avoids zero-speed chatter.
            let mu_long = strut.mu_roll
                + if strut.braked {
                    strut.mu_brake * brake
                } else {
                    0.0
                };
            let f_long = -mu_long * f_normal * (v_fwd / 0.8).tanh();
            let f_lat = -strut.mu_lateral * f_normal * (v_lat / 1.2).tanh();

            // Friction circle clamp.
            let max_horiz = (strut.mu_brake.max(strut.mu_lateral)) * f_normal;
            let h_mag = f_long.hypot(f_lat);
            let scale = if h_mag > max_horiz && h_mag > 1e-6 {
                max_horiz / h_mag
            } else {
                1.0
            };

            // Normal force points UP (-Z in NED).
            let f_wheel_ned = DVec3::new(0.0, 0.0, -f_normal)
                + fwd_h * (f_long * scale)
                + right_h * (f_lat * scale);
            total_force_ned += f_wheel_ned;
            let f_wheel_body = att_inv * f_wheel_ned;
            total_moment_body += r_body.cross(f_wheel_body);
        }
    } else {
        state.compression_m = [0.0; 3];
    }

    state.weight_on_wheels = any_wow;

    // Check fuselage belly ground contact / crash.
    let cg_render = frames::ned_to_render_pos(pos_ned_m);
    let ground_y = ground_height_m(cg_render.x, cg_render.z);
    let agl = (-pos_ned_m.z) - ground_y;
    if agl < spec.belly_clearance_m {
        if state.deploy < 0.85 || vel_ned_mps.z > 8.5 {
            state.crashed = true;
        }
        // Soft belly-stop reaction so crashed airframes rest on terrain instead of falling to -inf.
        let pen = (spec.belly_clearance_m - agl).max(0.0);
        let f_up = (pen * 800_000.0 + vel_ned_mps.z.max(0.0) * 120_000.0).max(0.0);
        let drag = -DVec3::new(vel_ned_mps.x, vel_ned_mps.y, 0.0) * 15_000.0;
        total_force_ned += DVec3::new(drag.x, drag.y, -f_up);
    }

    GearOutput {
        force_body_n: att_inv * total_force_ned,
        moment_body_nm: total_moment_body,
    }
}
