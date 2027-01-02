//! Tricycle landing gear: oleo spring-damper struts, nosewheel steering,
//! differential brakes, tyres that bend before they slip, and legs that fold.

use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};
use sortie_core::airfield::Layout;

use crate::systems::Wheel;
use crate::{GRAVITY_MPS2, frames};

/// Stiffness of a tyre along the ground per newton of load, 1/m (estimated: a
/// wheel slips after bending 3 to 4 cm). It must follow the load, or the light
/// nosewheel would steer the jet round.
const TYRE_PER_M: f64 = 22.0;
/// Damping of a standing tyre per newton of load, s/m (estimated).
const TYRE_DAMP_S_PER_M: f64 = 1.5;
/// Rolling distance after which a tyre has forgotten its bend, m (estimated).
const RELAX_M: f64 = 0.5;
/// Added rolling resistance on firm dry grass and earth (estimated).
const GRASS_ROLL: f64 = 0.06;
/// Part of the grip left there (estimated).
const GRASS_GRIP: f64 = 0.55;

/// Ground speeds between which the steering for taxiing gives way to that of
/// a take-off run, m/s (estimated; taxiing ends at 15.4).
const TAXI_STEER_MPS: (f64, f64) = (15.5, 35.0);
/// Part of the sideways force that would tip the jet over which full pedal
/// may use while taxiing (estimated).
const TIP_SHARE: f64 = 0.6;
/// Ground speeds between which the wheel stops lagging behind the pedals,
/// m/s (estimated; every jet here lifts off above the second one).
const STEER_LAG_MPS: (f64, f64) = (10.0, 60.0);
/// How fast the nosewheel turns at walking speed, rad/s (estimated).
const TAXI_STEER_RATE_RAD_S: f64 = 0.6;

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
    /// The same at walking speed; `max_steer_rad` if left out.
    #[serde(default)]
    pub taxi_steer_rad: Option<f64>,
    /// How fast a wheel may meet the ground before its leg folds, m/s.
    pub leg_breaks_mps: f64,
    /// The right one of two small wheels under the wing tips, which keep the
    /// wings of a jet on narrow gear off the ground.
    #[serde(default)]
    pub outrigger: Option<StrutSpec>,
}

impl GearSpec {
    /// Largest nosewheel angle at this ground speed: wide at walking speed,
    /// then no more than keeps the jet on its wheels, and in a take-off run
    /// the schedule for that.
    pub fn steer_limit_rad(&self, ground_speed_mps: f64) -> f64 {
        // High authority at taxi, gentle at 100 kt.
        let run =
            self.max_steer_rad * (1.0 / (1.0 + (ground_speed_mps / 28.0).powi(2))).clamp(0.12, 1.0);
        let wheelbase = self.nose.contact_body_m[0] - self.main_l.contact_body_m[0];
        let curve = TIP_SHARE * self.tipping_mps2() / ground_speed_mps.powi(2).max(1e-3);
        let taxi = self.taxi_steer_rad.unwrap_or(self.max_steer_rad);
        let taxi = taxi.min((wheelbase * curve).atan());
        taxi + (run - taxi) * ease(TAXI_STEER_MPS, ground_speed_mps)
    }

    /// Sideways acceleration that lifts a main wheel off level ground, m/s².
    fn tipping_mps2(&self) -> f64 {
        let ([nose, _, _], [main, half_track, height]) =
            (self.nose.contact_body_m, self.main_r.contact_body_m);
        // It tips over the line from the nosewheel to the outer main wheel.
        let line = DVec3::new(nose - main, half_track.abs(), 0.0);
        let arm = nose * half_track.abs() / line.length().max(1e-3);
        GRAVITY_MPS2 * arm / height.max(0.1)
    }

    /// The nosewheel angle a step after `now_rad` with the pedals at `input`.
    fn steer(&self, now_rad: f64, input: f64, ground_speed_mps: f64, dt_s: f64) -> f64 {
        let goal = input.clamp(-1.0, 1.0) * self.steer_limit_rad(ground_speed_mps);
        let lag = 1.0 - ease(STEER_LAG_MPS, ground_speed_mps);
        if lag <= 0.0 {
            return goal;
        }
        let most = TAXI_STEER_RATE_RAD_S * dt_s / lag;
        now_rad + (goal - now_rad).clamp(-most, most)
    }
}

/// Smooth step from 0 at `lo` to 1 at `hi`.
fn ease((lo, hi): (f64, f64), x: f64) -> f64 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Hard ground of one airfield, in metres and radians of the render world.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pavement {
    /// Middle of the runway, x (east) and z (south).
    pub centre_m: [f64; 2],
    /// Heading along the runway.
    pub heading_rad: f64,
    /// Half its length.
    pub half_length_m: f64,
    /// Half its width.
    pub half_width_m: f64,
    /// Where taxiway, links and base lie.
    pub layout: Layout,
}

impl Pavement {
    /// Hard ground of an airfield with this runway.
    pub fn new(centre_m: [f64; 2], heading_deg: f64, length_m: f64, width_m: f64) -> Self {
        Self {
            centre_m,
            heading_rad: heading_deg.to_radians(),
            half_length_m: 0.5 * length_m,
            half_width_m: 0.5 * width_m,
            layout: Layout::Standard,
        }
    }

    /// The same with this layout.
    pub fn with_layout(self, layout: Layout) -> Self {
        Self { layout, ..self }
    }

    /// Whether a point lies on the runway, its shoulders, the taxiway, the
    /// connectors or the apron.
    pub fn covers(&self, x_m: f64, z_m: f64) -> bool {
        let (s, c) = self.heading_rad.sin_cos();
        let (dx, dz) = (x_m - self.centre_m[0], z_m - self.centre_m[1]);
        let across = dx * c + dz * s;
        let along = dx * s - dz * c;
        (self.layout).paved(across, along, self.half_length_m, self.half_width_m)
    }
}

/// A leg folds past this share of its stroke if the wheel still moves this share
/// of the speed it can bear at first touch (estimated).
const DEEP_STROKE: f64 = 0.55;
const LEFT_DEEP: f64 = 0.7;
/// How far out a folded leg still shows, of its whole travel (by eye).
const FOLDED: f64 = 0.12;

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
    /// How far each tyre is bent along and across its rolling direction, m.
    tyre_bend_m: [[f64; 2]; 3],
    /// Off the pavement; set by the world before each step.
    pub soft_ground: bool,
    /// True if any wheel is carrying ground load.
    pub weight_on_wheels: bool,
    /// Over water, which carries no wheels; set by the world before each step.
    pub over_water: bool,
    /// Legs that have folded `[nose, main_l, main_r]`.
    pub broken: [bool; 3],
    /// True once it hit something so hard that nobody aboard lives.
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
            tyre_bend_m: [[0.0; 2]; 3],
            soft_ground: false,
            over_water: false,
            broken: [false; 3],
            weight_on_wheels: false,
            crashed: false,
        }
    }

    /// How far out one leg is, for the picture.
    pub fn leg_out(&self, leg: usize) -> f64 {
        if self.broken[leg] {
            self.deploy.min(FOLDED)
        } else {
            self.deploy
        }
    }

    /// What struts and tyres carry over from one tick to the next: how far each
    /// strut is pressed in, then how far each tyre is bent along and across.
    pub fn contact(&self) -> [f64; 9] {
        let ([a, b, c], [n, l, r]) = (self.compression_m, self.tyre_bend_m);
        [a, b, c, n[0], n[1], l[0], l[1], r[0], r[1]]
    }

    /// Takes over what [`Self::contact`] gave on another machine.
    pub fn set_contact(&mut self, c: [f64; 9]) {
        self.compression_m = [c[0], c[1], c[2]];
        self.tyre_bend_m = [[c[3], c[4]], [c[5], c[6]], [c[7], c[8]]];
    }

    /// Presses the struts in as far as the ground under a jet standing here
    /// does, for a jet that another machine flies.
    pub fn show_struts<F>(&mut self, spec: &GearSpec, pos_ned_m: DVec3, att: DQuat, ground_m: &F)
    where
        F: Fn(f64, f64) -> f64 + ?Sized,
    {
        for (i, strut) in [&spec.nose, &spec.main_l, &spec.main_r]
            .into_iter()
            .enumerate()
        {
            let wheel = pos_ned_m + att * DVec3::from_array(strut.contact_body_m);
            let carries = self.deploy > 0.85 && !self.broken[i] && !self.over_water;
            self.compression_m[i] = if carries {
                let at = frames::ned_to_render_pos(wheel);
                (ground_m(at.x, at.z) - at.y).clamp(0.0, strut.max_stroke_m)
            } else {
                0.0
            };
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

/// Evaluates landing gear extension, strut contacts, tire friction and legs that fold.
#[allow(clippy::too_many_arguments)]
pub fn step_gear<F>(
    spec: &GearSpec,
    state: &mut GearState,
    gear_down_cmd: bool,
    steer_input: f64,
    main_wheels: [Wheel; 2],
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

    let ground_speed = vel_ned_mps.x.hypot(vel_ned_mps.y);
    state.steer_rad = spec.steer(state.steer_rad, steer_input, ground_speed, dt_s);

    let mut total_force_ned = DVec3::ZERO;
    let mut total_moment_body = DVec3::ZERO;
    let mut any_wow = false;
    let height = |ned: DVec3| {
        let at = frames::ned_to_render_pos(ned);
        ground_height_m(at.x, at.z)
    };

    let struts = [
        (&spec.nose, 0usize, Wheel::braked(0.0)),
        (&spec.main_l, 1usize, main_wheels[0]),
        (&spec.main_r, 2usize, main_wheels[1]),
    ];

    let att_inv = att.conjugate();
    let omega_ned = att * omega_body_rad_s;

    if state.deploy > 0.85 && !state.over_water {
        for (strut, idx, wheel) in struts {
            let brake = wheel.brake.clamp(0.0, 1.0);
            if state.broken[idx] {
                state.compression_m[idx] = 0.0;
                continue;
            }
            let r_body = DVec3::from_array(strut.contact_body_m);
            let r_ned = att * r_body;
            let wheel_ned = pos_ned_m + r_ned;
            // Query terrain elevation at render (x=east, z=-north)
            let ground_y = height(wheel_ned);
            let wheel_alt = -wheel_ned.z;
            let comp = (ground_y - wheel_alt).max(0.0);

            let prev = state.compression_m[idx];
            state.prev_compression_m[idx] = prev;
            state.compression_m[idx] = comp.min(strut.max_stroke_m * 1.4);

            if comp <= 0.0 {
                state.tyre_bend_m[idx] = [0.0; 2];
                continue;
            }
            any_wow = true;

            // Vertical wheel velocity (+ downwards into ground).
            let wheel_vel_ned = vel_ned_mps + omega_ned.cross(r_ned);
            let v_down = wheel_vel_ned.z;
            // Rising ground meets the wheel sooner than level ground.
            let over_m = 2.0;
            let level = wheel_vel_ned.with_z(0.0);
            // It folds deep in its stroke, when it has taken about half of the push.
            let left_mps = spec.leg_breaks_mps * LEFT_DEEP;
            let deep = comp > DEEP_STROKE * strut.max_stroke_m;
            let fast = deep && (comp - prev) / dt_s.max(1e-5) > left_mps;
            let rise = level.try_normalize().filter(|_| fast).map_or(0.0, |d| {
                let step = d * over_m;
                (height(wheel_ned + step) - height(wheel_ned - step)) / (2.0 * over_m)
            });
            if fast && v_down + rise * level.length() > left_mps {
                state.broken[idx] = true;
                state.compression_m[idx] = 0.0;
                continue;
            }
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

            // Grip under this wheel.
            let (more_roll, grip) = if state.soft_ground {
                (GRASS_ROLL, GRASS_GRIP)
            } else {
                (0.0, 1.0)
            };
            let grip = grip * wheel.grip;
            let more_roll = more_roll + wheel.roll;
            let mu_brake = strut.mu_brake * grip;
            let mu_lateral = strut.mu_lateral * grip;
            let mu_long =
                strut.mu_roll + more_roll + if strut.braked { mu_brake * brake } else { 0.0 };

            // The tyre bends like a spring until its grip gives way, so a
            // standing wheel holds still. Rolling lays fresh tread down, which
            // forgets the bend within RELAX_M.
            let bend = &mut state.tyre_bend_m[idx];
            bend[0] += v_fwd * dt_s;
            bend[1] = (bend[1] + v_lat * dt_s) / (1.0 + v_fwd.abs() * dt_s / RELAX_M);
            let stiff = TYRE_PER_M * f_normal;
            let damp = TYRE_DAMP_S_PER_M * f_normal / (1.0 + v_fwd.abs());
            let grip_of = |bend: &mut f64, v: f64, most_n: f64| {
                let f = -(stiff * *bend + damp * v);
                if f.abs() > most_n {
                    *bend = bend.clamp(-most_n / stiff, most_n / stiff);
                    most_n.copysign(f)
                } else {
                    f
                }
            };
            let f_long = grip_of(&mut bend[0], v_fwd, mu_long * f_normal);
            let f_lat = grip_of(&mut bend[1], v_lat, mu_lateral * f_normal);

            // Friction circle clamp.
            let max_horiz = mu_brake.max(mu_lateral) * f_normal;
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
        for side in [-1.0, 1.0] {
            let Some(strut) = &spec.outrigger else { break };
            let [x, y, z] = strut.contact_body_m;
            let r_body = DVec3::new(x, side * y, z);
            let r_ned = att * r_body;
            let at = pos_ned_m + r_ned;
            let vel = vel_ned_mps + omega_ned.cross(r_ned);
            let force = prop_up(strut, height(at) + at.z, vel, att * DVec3::X);
            total_force_ned += force;
            total_moment_body += r_body.cross(att_inv * force);
        }
    } else {
        state.compression_m = [0.0; 3];
    }

    state.weight_on_wheels = any_wow;

    GearOutput {
        force_body_n: att_inv * total_force_ned,
        moment_body_nm: total_moment_body,
    }
}

/// Push of the ground on an outrigger wheel pressed `comp_m` into it, NED
/// newtons. It carries too little load to need the bending tyre of the others.
fn prop_up(strut: &StrutSpec, comp_m: f64, vel_ned_mps: DVec3, ahead: DVec3) -> DVec3 {
    if comp_m <= 0.0 {
        return DVec3::ZERO;
    }
    let damp = if vel_ned_mps.z > 0.0 {
        strut.damp_compress_ns_per_m
    } else {
        strut.damp_rebound_ns_per_m
    };
    let push = comp_m.min(strut.max_stroke_m) * strut.spring_n_per_m + vel_ned_mps.z * damp;
    let push = push.max(0.0);
    let ahead = ahead.with_z(0.0).normalize_or_zero();
    let aside = DVec3::new(-ahead.y, ahead.x, 0.0);
    // Full grip from 1 m/s on, less below it: a standing wheel does not shake.
    let drag = |way: DVec3, mu: f64| way * (-vel_ned_mps.dot(way).clamp(-1.0, 1.0) * mu * push);
    drag(ahead, strut.mu_roll) + drag(aside, strut.mu_lateral) - DVec3::Z * push
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_contact_survives_the_way_to_another_machine() {
        let sent: [f64; 9] = std::array::from_fn(|i| 0.01 * i as f64);
        let mut gear = GearState::deployed();
        gear.set_contact(sent);
        assert_eq!(gear.contact(), sent);
        assert_eq!(gear.compression_m, [0.0, 0.01, 0.02]);
    }

    #[test]
    fn grass_begins_beside_the_runway() {
        let field = Pavement {
            centre_m: [1000.0, -500.0],
            heading_rad: 326f64.to_radians(),
            half_length_m: 1500.0,
            half_width_m: 23.0,
            layout: Layout::Standard,
        };
        let at = |across: f64, along: f64| {
            let (s, c) = field.heading_rad.sin_cos();
            field.covers(
                1000.0 + c * across + s * along,
                -500.0 + s * across - c * along,
            )
        };
        assert!(at(0.0, 0.0) && at(20.0, -1490.0) && at(125.0, 700.0) && at(186.0, 60.0));
        assert!(!at(-40.0, 0.0) && !at(60.0, 300.0) && !at(0.0, 1600.0) && !at(186.0, 900.0));
    }
}
