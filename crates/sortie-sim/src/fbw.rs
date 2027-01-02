//! Modern digital Fly-By-Wire Flight Control System (FLCS).
//!
//! Models the F-16C / modern 4th-gen fighter control laws:
//! * **Pitch axis**: G-command (hands-off 1 G flight, `+9 G` / `-3 G` structural
//!   limiter) smoothly blended with an automatic **25 deg AoA limiter** and
//!   pitch-rate damping, plus approach-mode AoA stability when gear is down.
//! * **Roll axis**: Roll-rate command (up to `max_roll_rate_rad_s`, scaled down
//!   at high AoA for departure resistance).
//! * **Yaw axis**: Yaw damper + turn-coordination aileron-rudder interconnect (ARI).
//! * **Leading-Edge Flaps (LEF)**: NASA TP-1538 automatic AoA/dynamic-pressure
//!   schedule (`lef_deg = 1.38 * alpha_deg - 9.05 * (qbar / p_s) + 1.45`).
//! * **Direct Law**: Bypasses augmentation for testing raw airframe dynamics,
//!   deep stalls and spins.

use serde::{Deserialize, Serialize};

use crate::aero::{AeroSpec, SurfaceDeflections};
use crate::systems::{Aids, SurfacePower};

/// Flight control law operating mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FbwMode {
    /// Full digital fly-by-wire augmentation (G/AoA limiter, roll-rate command, yaw damper).
    #[default]
    Normal,
    /// Unaugmented direct surface mapping (for stall/spin tests or battle-damaged FLCS).
    Direct,
}

/// Fly-by-wire tuning parameters stored in `aircraft.ron`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FbwSpec {
    /// Maximum positive commanded load factor in normal law (e.g. `9.0` G).
    pub max_g_pos: f64,
    /// Maximum negative commanded load factor (e.g. `-3.0` G).
    pub max_g_neg: f64,
    /// Soft AoA limiter ceiling in degrees (e.g. `25.0` deg for F-16C).
    pub max_aoa_deg: f64,
    /// Maximum roll rate command in deg/s (e.g. `240.0` deg/s for F-16C).
    pub max_roll_rate_deg_s: f64,
    /// Pitch proportional gain (rad stabilator per G error).
    pub kp_g: f64,
    /// Pitch integrator gain (rad stabilator per G·s) for hands-off 1 G trim.
    pub ki_g: f64,
    /// Pitch-rate damping gain (rad stabilator per rad/s).
    pub kd_q: f64,
    /// Roll-rate proportional gain (rad flaperon per rad/s error).
    pub kp_roll: f64,
    /// Yaw damper gain (rad rudder per rad/s yaw rate).
    pub kd_yaw: f64,
    /// Sideslip stiffness gain (rad rudder per rad beta).
    pub kp_beta: f64,
    /// Actuator servo time constant in seconds (~0.05 s for modern hydraulic servos).
    pub actuator_tau_s: f64,
    /// Fastest movement of the whole tail, deg/s.
    pub stabilator_rate_deg_s: f64,
    /// Fastest movement of the flaperons or ailerons, deg/s.
    pub flaperon_rate_deg_s: f64,
    /// Fastest movement of the rudder, deg/s.
    pub rudder_rate_deg_s: f64,
    /// Fastest movement of the leading-edge flaps, deg/s.
    pub lef_rate_deg_s: f64,
    /// With the wheels out, the landing flaps are fully out up to this speed
    /// and in again 40 m/s above it. A heavy jet needs them for longer.
    #[serde(default = "flaps_full_to_mps")]
    pub flaps_full_to_mps: f64,
    /// Dynamic pressure from which the wing can give the full `max_g_pos`, Pa.
    pub full_g_qbar_pa: f64,
    /// Nose-down tail per radian of angle of attack: the stability that the
    /// airframe itself has not.
    pub k_alpha: f64,
    /// Limiter: tail per radian of angle of attack away from the limit.
    pub k_alpha_limit: f64,
    /// Limiter: tail per rad/s at which the angle of attack grows.
    pub k_alpha_rate: f64,
    /// Tail angle in degrees that holds the jet at `max_aoa_deg`: about zero for
    /// a neutral airframe, well nose up (negative) for a stable one.
    pub tail_at_limit_deg: f64,
    /// What a centred stick asks for.
    #[serde(default)]
    pub hands_off: HandsOff,
    /// Angle of attack at which full stick begins to ask for less roll, and
    /// that at which only a quarter is left, degrees.
    #[serde(default = "roll_fade_deg")]
    pub roll_fade_deg: (f64, f64),
}

/// What the flight computer does with a centred stick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum HandsOff {
    /// It asks for +1 G at any bank: the path bends down in a turn, and a jet
    /// on its back pulls itself towards the ground.
    #[default]
    OneG,
    /// It asks for no pitch rate: the nose stays where it points, upside down
    /// too.
    HoldsNose,
}

fn flaps_full_to_mps() -> f64 {
    80.0
}

/// The fade of a jet whose fins lose their grip near 30 degrees.
fn roll_fade_deg() -> (f64, f64) {
    (15.0, 28.0)
}

/// Persistent internal state of the FLCS integrators and servo actuators.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FbwState {
    /// Pitch trim integrator (rad stabilator).
    pub pitch_integrator_rad: f64,
    /// Filtered current surface deflections (tracks actuator lag).
    pub surfaces: SurfaceDeflections,
    /// Heading that is held on the wheels while the pedals are centred, rad.
    pub held_heading_rad: Option<f64>,
}

/// Pedals that count as centred.
const PEDAL_REST: f64 = 0.02;
/// Slowest roll on which a heading is held, m/s.
const HOLD_FROM_MPS: f64 = 3.0;
/// A heading is taken once the nose points along the roll within this angle,
/// rad: after a landing with the nose into the wind the wheels turn it first.
const HOLD_WITHIN_RAD: f64 = 0.02;
/// Pedal for each radian off the heading, and for each rad/s of turning.
const HOLD_GAIN: (f64, f64) = (8.0, 2.0);
/// Most pedal of the hold. It is enough for light wind; in strong wind the
/// pilot has to help.
const HOLD_MOST: f64 = 0.25;

/// What the hold of the heading on the wheels looks at.
#[derive(Debug, Clone, Copy)]
pub struct GroundRoll {
    /// Pedals of the pilot, -1 to 1.
    pub yaw: f64,
    /// Whether the jet rolls on whole wheels without brakes and the flight
    /// computer may steer. A brake or a leg that fails must be felt.
    pub free: bool,
    /// Heading of the nose, rad.
    pub heading_rad: f64,
    /// Speed over the ground, north and east, m/s.
    pub ground_mps: [f64; 2],
    /// Yaw rate, rad/s.
    pub r_rad_s: f64,
}

/// The angle from `b` to `a` the short way round, rad.
fn turn_rad(a: f64, b: f64) -> f64 {
    let d = a - b;
    d.sin().atan2(d.cos())
}

impl FbwState {
    /// Pedals for rudder and nosewheel: the pilot's, or with those centred what
    /// keeps a rolling jet on its heading. The wind on the fin and the drag of
    /// the ailerons would otherwise turn it off the runway.
    pub fn hold_runway(&mut self, roll: GroundRoll) -> f64 {
        let [north, east] = roll.ground_mps;
        if !roll.free || roll.yaw.abs() > PEDAL_REST || north.hypot(east) < HOLD_FROM_MPS {
            self.held_heading_rad = None;
            return roll.yaw;
        }
        if self.held_heading_rad.is_none()
            && turn_rad(roll.heading_rad, east.atan2(north)).abs() < HOLD_WITHIN_RAD
        {
            self.held_heading_rad = Some(roll.heading_rad);
        }
        let Some(held) = self.held_heading_rad else {
            return roll.yaw;
        };
        let (by_angle, by_rate) = HOLD_GAIN;
        (-by_angle * turn_rad(roll.heading_rad, held) - by_rate * roll.r_rad_s)
            .clamp(-HOLD_MOST, HOLD_MOST)
    }
}

/// Pilot command inputs into the FLCS for one step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FbwCommand {
    /// Pitch stick `-1.0` (push nose down) .. `+1.0` (pull nose up).
    pub pitch: f64,
    /// Roll stick `-1.0` (roll left) .. `+1.0` (roll right).
    pub roll: f64,
    /// Rudder pedal `-1.0` (yaw left) .. `+1.0` (yaw right).
    pub yaw: f64,
    /// Speedbrake target `0.0..=1.0`.
    pub airbrake: f64,
    /// Gear deployment fraction `0.0..=1.0`.
    pub gear_frac: f64,
    /// True while any main/nose wheel carries weight on the runway.
    pub weight_on_wheels: bool,
    /// Operating mode.
    pub mode: FbwMode,
    /// Hydraulic and electrical power behind the surfaces.
    pub power: SurfacePower,
    /// How fast damage lets them all move, `0.0..=1.0`.
    pub health: f64,
    /// What the switches of the control panel change.
    pub aids: Aids,
}

/// Flight state measurements fed into the FLCS sensors.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FbwSensors {
    /// True airspeed in m/s.
    pub tas_mps: f64,
    /// Dynamic pressure in Pa.
    pub qbar_pa: f64,
    /// Static atmospheric pressure in Pa.
    pub static_pressure_pa: f64,
    /// Angle of attack in radians.
    pub alpha_rad: f64,
    /// Sideslip angle in radians.
    pub beta_rad: f64,
    /// Normal load factor `nz` in G (`+1.0` in level 1 G flight).
    pub nz_g: f64,
    /// Body roll rate `p` in rad/s.
    pub p_rad_s: f64,
    /// Body pitch rate `q` in rad/s.
    pub q_rad_s: f64,
    /// Body yaw rate `r` in rad/s.
    pub r_rad_s: f64,
    /// Share of gravity along the body's down axis: 1 upright, -1 inverted.
    pub gravity_body_z_g: f64,
    /// Bank angle in radians.
    pub bank_rad: f64,
}

impl FbwSpec {
    /// The load factor that a centred stick asks for. `gravity_body_z_g` is the
    /// share of the weight that pulls straight down through the floor.
    pub fn hands_off_g(&self, gravity_body_z_g: f64) -> f64 {
        match self.hands_off {
            HandsOff::OneG => 1.0,
            HandsOff::HoldsNose => gravity_body_z_g.clamp(-1.0, 1.0),
        }
    }

    /// The load factors that full stick back and full stick forward ask for.
    /// Slow flight allows only little G. If full stick still meant 9 G there, the
    /// smallest movement on approach would ask for more than the wing can give.
    pub fn stick_g(&self, qbar_pa: f64) -> (f64, f64) {
        let share = (1.3 * qbar_pa / self.full_g_qbar_pa).min(1.0);
        (
            (self.max_g_pos * share).max(1.6),
            (self.max_g_neg * share).min(-0.3),
        )
    }
}

impl FbwState {
    /// Updates FLCS control laws and servo actuators for one simulation step.
    pub fn step(
        &mut self,
        fbw: &FbwSpec,
        aero: &AeroSpec,
        cmd: &FbwCommand,
        s: &FbwSensors,
        dt_s: f64,
    ) -> SurfaceDeflections {
        let pitch_in = cmd.pitch.clamp(-1.0, 1.0);
        let roll_in = cmd.roll.clamp(-1.0, 1.0);
        let yaw_in = cmd.yaw.clamp(-1.0, 1.0);
        let aids = &cmd.aids;
        let max_aoa_deg = fbw.max_aoa_deg + aids.alpha_more_deg;

        // Automatic NASA TP-1538 leading-edge flap schedule:
        // lef_deg = 1.38 * alpha_deg - 9.05 * (qbar / p_s) + 1.45, clamped 0..max_lef
        let q_over_ps = s.qbar_pa / s.static_pressure_pa.max(1000.0);
        let lef_deg = (1.38 * s.alpha_rad.to_degrees() - 9.05 * q_over_ps + 1.45)
            .clamp(0.0, aero.max_lef_rad.to_degrees());
        let target_lef = if aids.leading_locked {
            self.surfaces.lef_rad
        } else if cmd.gear_frac > 0.5 {
            aero.max_lef_rad * 0.65
        } else {
            lef_deg.to_radians()
        };

        // Automatic trailing-edge landing flaps extend smoothly with gear at low speed.
        let target_flap = if cmd.gear_frac > 0.25 {
            ((fbw.flaps_full_to_mps + 40.0 - s.tas_mps) / 40.0).clamp(0.0, 1.0) * cmd.gear_frac
        } else {
            0.0
        };
        let target_flap = if aids.flaps_out {
            ((150.0 - s.tas_mps) / 20.0)
                .clamp(0.0, 1.0)
                .max(target_flap)
        } else {
            target_flap
        };

        // Gain scheduling by dynamic pressure so servos don't oscillate at Mach 2.0
        // and still retain full authority at 120 kt approach speed.
        let q_ref = 16_000.0; // ~160 m/s sea level
        let q_gain = (q_ref / s.qbar_pa.max(2_500.0)).sqrt().clamp(0.28, 2.2);

        // Lift and tail force both grow with the air pressure, so what answers to
        // G must fade twice as fast.
        let g_gain = q_gain * q_gain;

        let (target_stab, target_ail, target_rud) = match cmd.mode {
            FbwMode::Direct => {
                // Direct Law: stick maps linearly to control surfaces (plus small bleed of integrator).
                self.pitch_integrator_rad *= (-dt_s * 2.0).exp();
                (
                    -pitch_in * aero.max_stabilator_rad,
                    roll_in * aero.max_flaperon_rad,
                    -yaw_in * aero.max_rudder_rad,
                )
            }
            FbwMode::Normal => {
                // --- Pitch axis ---
                let stab = if cmd.weight_on_wheels {
                    // On ground / takeoff roll: direct nose rotation authority with smooth damping.
                    self.pitch_integrator_rad *= (-dt_s * 4.0).exp();
                    (-pitch_in * aero.max_stabilator_rad + fbw.kd_q * s.q_rad_s)
                        .clamp(-aero.max_stabilator_rad, aero.max_stabilator_rad)
                } else {
                    // Commanded load factor: a centred stick has its own,
                    // full aft stick commands +max_g_pos, full forward commands max_g_neg.
                    let g_base = fbw.hands_off_g(s.gravity_body_z_g);
                    let (most_g, least_g) = fbw.stick_g(s.qbar_pa);
                    let most_g = most_g * aids.g_share;
                    let g_cmd = if pitch_in >= 0.0 {
                        g_base + pitch_in * (most_g - g_base)
                    } else {
                        g_base + pitch_in * (g_base - least_g)
                    };

                    let alpha_deg = s.alpha_rad.to_degrees();
                    let neg_aoa_excess = (-alpha_deg - 10.0).max(0.0);
                    let g_eff_cmd = (g_cmd + neg_aoa_excess * 0.5)
                        .clamp(fbw.max_g_neg, fbw.max_g_pos * aids.g_share);
                    let g_err = g_eff_cmd - s.nz_g;
                    // Positive stabilator = trailing edge down = nose down -> negative sign on g_err.
                    let for_g = self.pitch_integrator_rad - fbw.kp_g * g_err * g_gain
                        + fbw.kd_q * s.q_rad_s * q_gain
                        + fbw.k_alpha * s.alpha_rad * q_gain;

                    // The angle-of-attack limiter. The airframe is neutral and the
                    // tail is weak up there, so it must brake the nose early: it
                    // looks at how fast the angle grows, not only at the angle.
                    let path_rate =
                        (s.nz_g - s.gravity_body_z_g) * crate::GRAVITY_MPS2 / s.tas_mps.max(30.0);
                    let alpha_rate = s.q_rad_s - path_rate;
                    let over = s.alpha_rad - max_aoa_deg.to_radians();
                    let for_alpha = fbw.tail_at_limit_deg.to_radians()
                        + (fbw.k_alpha_limit * over + fbw.k_alpha_rate * alpha_rate) * q_gain;

                    // A stable jet needs more than the usual share to trim near the limit.
                    let most_trim = (aero.max_stabilator_rad * 0.65)
                        .max(fbw.tail_at_limit_deg.abs().to_radians());
                    // While the limiter holds the nose, the G error must not wind up.
                    if for_alpha > for_g && g_err > 0.0 {
                        self.pitch_integrator_rad *= (-dt_s * 0.5).exp();
                    } else {
                        self.pitch_integrator_rad = (self.pitch_integrator_rad
                            - fbw.ki_g * g_err * g_gain.max(q_gain) * dt_s)
                            .clamp(-most_trim, most_trim);
                    }
                    for_g
                        .max(for_alpha)
                        .clamp(-aero.max_stabilator_rad, aero.max_stabilator_rad)
                };

                // --- Roll axis: roll-rate command with high-AoA rolloff ---
                let (fade_from, fade_to) = fbw.roll_fade_deg;
                let aoa_roll_scale = (1.0
                    - (s.alpha_rad.to_degrees().abs() - fade_from).max(0.0)
                        / (fade_to - fade_from))
                    .clamp(0.25, 1.0);
                let p_cmd = roll_in
                    * fbw.max_roll_rate_deg_s.to_radians()
                    * aoa_roll_scale
                    * aids.roll_share;
                // On the wheels it holds the wings level: a side wind tips a jet
                // with narrow gear over, and only a real stick lets one feel it.
                let p_cmd = if cmd.weight_on_wheels {
                    p_cmd - 3.0 * s.bank_rad
                } else {
                    p_cmd
                };
                let ail = (fbw.kp_roll * (p_cmd - s.p_rad_s) * q_gain)
                    .clamp(-aero.max_flaperon_rad, aero.max_flaperon_rad);

                // --- Yaw axis: rudder command + yaw damper + sideslip suppression + ARI ---
                let ari = -0.18 * ail * (s.alpha_rad.max(0.0) / 0.35).clamp(0.0, 1.0);
                // Rolling round the flight path, not round the nose, keeps the
                // air straight on: the nose must then swing with the roll.
                let yaw_rate = s.r_rad_s - s.p_rad_s * s.alpha_rad.clamp(-0.5, 0.5).tan();
                // On a runway the jet must point along it, not into the wind.
                let slip = if cmd.weight_on_wheels {
                    0.0
                } else {
                    s.beta_rad
                };
                let rud = (-yaw_in * aero.max_rudder_rad + fbw.kd_yaw * yaw_rate * q_gain
                    - fbw.kp_beta * slip * q_gain
                    + ari)
                    .clamp(-aero.max_rudder_rad, aero.max_rudder_rad);

                // Past 29 deg the pilot loses roll and yaw: the surfaces only
                // stop the nose from swinging (NASA TP-1538, appendix A).
                // Past 40 deg full nose down is too weak to break a deep stall, so
                // the tail rocks the nose with its own swing until it falls
                // through. In the real jet the pilot does this by hand.
                let stab = if s.alpha_rad.to_degrees() > max_aoa_deg + 15.0
                    && !cmd.weight_on_wheels
                    && s.q_rad_s > 0.0
                {
                    -aero.max_stabilator_rad
                } else {
                    stab
                };
                if s.alpha_rad.to_degrees() > max_aoa_deg + 4.0 {
                    (
                        stab,
                        (-s.r_rad_s * 1.0).clamp(-aero.max_flaperon_rad, aero.max_flaperon_rad),
                        (0.75 * s.r_rad_s).clamp(-aero.max_rudder_rad, aero.max_rudder_rad),
                    )
                } else {
                    (stab, ail, rud)
                }
            }
        };

        // An axis without help obeys the stick alone, and the self-test moves
        // one after the other.
        let direct = (
            -pitch_in * aero.max_stabilator_rad,
            roll_in * aero.max_flaperon_rad,
            -yaw_in * aero.max_rudder_rad,
        );
        let [pitch_off, roll_off, yaw_off] = aids.unaided;
        let mut target_stab = if pitch_off { direct.0 } else { target_stab };
        let mut target_ail = if roll_off { direct.1 } else { target_ail };
        let mut target_rud = if yaw_off { direct.2 } else { target_rud };
        if let Some(done) = aids.sweep {
            let part = |i: f64| {
                let x = done * 3.0 - i;
                if (0.0..1.0).contains(&x) {
                    0.8 * (std::f64::consts::TAU * x).sin()
                } else {
                    0.0
                }
            };
            target_stab = part(0.0) * aero.max_stabilator_rad;
            target_ail = part(1.0) * aero.max_flaperon_rad;
            target_rud = part(2.0) * aero.max_rudder_rad;
        }

        let (target_stab, target_ail) = aero.mixed(target_stab, target_ail);

        // First-order hydraulic actuator lag for every control surface.
        let a_fast = 1.0 - (-dt_s / fbw.actuator_tau_s.max(0.01)).exp();
        let a_slow = 1.0 - (-dt_s / 0.45).exp();
        let power = |of: f64| of * cmd.health;
        let surf = &mut self.surfaces;
        let toward = |now: &mut f64, target: f64, share: f64, rate_deg_s: f64, power: f64| {
            let most = rate_deg_s.to_radians() * dt_s * power;
            *now += ((target - *now) * share).clamp(-most, most);
        };
        let lef_share = 1.0 - (-dt_s / 0.136).exp();
        toward(
            &mut surf.stabilator_rad,
            target_stab,
            a_fast,
            fbw.stabilator_rate_deg_s,
            power(cmd.power.tail),
        );
        toward(
            &mut surf.aileron_rad,
            target_ail,
            a_fast,
            fbw.flaperon_rate_deg_s,
            power(cmd.power.roll),
        );
        toward(
            &mut surf.rudder_rad,
            target_rud,
            a_fast,
            fbw.rudder_rate_deg_s,
            power(cmd.power.rudder),
        );
        toward(
            &mut surf.lef_rad,
            target_lef,
            lef_share,
            fbw.lef_rate_deg_s,
            power(cmd.power.leading),
        );
        surf.flap_frac += (target_flap - surf.flap_frac) * (a_slow * power(cmd.power.flaps));
        surf.airbrake_frac += (cmd.airbrake.clamp(0.0, 1.0) - surf.airbrake_frac)
            * (a_slow * power(cmd.power.airbrake));
        surf.gear_frac = cmd.gear_frac.clamp(0.0, 1.0);
        if let Some(c) = &aero.canards {
            let targets = c.targets_rad(surf.shares(aero), s.alpha_rad);
            for (now, target) in surf.canard_rad.iter_mut().zip(targets) {
                toward(now, target, a_fast, c.rate_deg_s, power(cmd.power.canards));
            }
        }
        *surf
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rolls along a runway to the north at 50 m/s with the nose this far off.
    fn rolling(yaw: f64, heading_rad: f64) -> GroundRoll {
        GroundRoll {
            yaw,
            free: true,
            heading_rad,
            ground_mps: [50.0, 0.0],
            r_rad_s: 0.0,
        }
    }

    #[test]
    fn the_runway_heading_is_held_until_the_pilot_uses_the_pedals() {
        let mut f = FbwState::default();
        assert!(f.hold_runway(rolling(0.0, 0.0)).abs() < 1e-9);
        assert!(f.hold_runway(rolling(0.0, 0.02)) < -0.1, "back to the left");
        assert!(f.hold_runway(rolling(0.0, -0.02)) > 0.1);
        assert!(f.hold_runway(rolling(0.0, 0.5)) >= -HOLD_MOST);
        assert_eq!(f.hold_runway(rolling(0.6, 0.02)), 0.6, "the pilot's own");
        assert_eq!(f.held_heading_rad, None);
        // Pedals let go: the new heading counts.
        assert!(f.hold_runway(rolling(0.0, 0.01)).abs() < 1e-9);
    }

    #[test]
    fn no_heading_is_held_across_the_roll_at_rest_or_in_the_air() {
        let mut f = FbwState::default();
        assert_eq!(f.hold_runway(rolling(0.0, 0.1)), 0.0, "landed askew");
        let slow = GroundRoll {
            ground_mps: [1.0, 0.0],
            ..rolling(0.0, 0.0)
        };
        let flying = GroundRoll {
            free: false,
            ..rolling(0.0, 0.0)
        };
        for r in [slow, flying] {
            assert_eq!(f.hold_runway(r), 0.0);
            assert_eq!(f.held_heading_rad, None);
        }
    }
}
