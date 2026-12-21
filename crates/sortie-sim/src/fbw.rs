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
}

/// Persistent internal state of the FLCS integrators and servo actuators.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FbwState {
    /// Pitch trim integrator (rad stabilator).
    pub pitch_integrator_rad: f64,
    /// Filtered current surface deflections (tracks actuator lag).
    pub surfaces: SurfaceDeflections,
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
    /// World cosine of bank angle (`down.z`), for 1 G upright trim target.
    pub gravity_body_z_g: f64,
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

        // Automatic NASA TP-1538 leading-edge flap schedule:
        // lef_deg = 1.38 * alpha_deg - 9.05 * (qbar / p_s) + 1.45, clamped 0..max_lef
        let q_over_ps = s.qbar_pa / s.static_pressure_pa.max(1000.0);
        let lef_deg = (1.38 * s.alpha_rad.to_degrees() - 9.05 * q_over_ps + 1.45)
            .clamp(0.0, aero.max_lef_rad.to_degrees());
        let target_lef = if cmd.gear_frac > 0.5 {
            aero.max_lef_rad * 0.65
        } else {
            lef_deg.to_radians()
        };

        // Automatic trailing-edge landing flaps extend smoothly with gear at low speed.
        let target_flap = if cmd.gear_frac > 0.25 {
            ((120.0 - s.tas_mps) / 40.0).clamp(0.0, 1.0) * cmd.gear_frac
        } else {
            0.0
        };

        // Gain scheduling by dynamic pressure so servos don't oscillate at Mach 2.0
        // and still retain full authority at 120 kt approach speed.
        let q_ref = 16_000.0; // ~160 m/s sea level
        let q_gain = (q_ref / s.qbar_pa.max(2_500.0)).sqrt().clamp(0.28, 2.2);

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
                let stab = if cmd.weight_on_wheels || s.tas_mps < 45.0 {
                    // On ground / takeoff roll: direct nose rotation authority with smooth damping.
                    self.pitch_integrator_rad *= (-dt_s * 4.0).exp();
                    (-pitch_in * aero.max_stabilator_rad * 0.85 + fbw.kd_q * s.q_rad_s)
                        .clamp(-aero.max_stabilator_rad, aero.max_stabilator_rad)
                } else {
                    // Commanded load factor: 0 stick holds 1 G (projected along body Z),
                    // full aft stick commands +max_g_pos, full forward commands max_g_neg.
                    let g_base = s.gravity_body_z_g.clamp(-1.0, 1.0);
                    let g_cmd = if pitch_in >= 0.0 {
                        g_base + pitch_in * (fbw.max_g_pos - g_base).max(1.0)
                    } else {
                        g_base + pitch_in * (g_base - fbw.max_g_neg).max(1.0)
                    };

                    // F-16C FLCS AoA limiter: above 15 deg, progressively reduces allowed
                    // aft-stick G command and pushes nose down above 25 deg so the jet rides
                    // the 25 deg alpha floor cleanly without departing even at full aft stick.
                    let alpha_deg = s.alpha_rad.to_degrees();
                    let aoa_onset = fbw.max_aoa_deg * 0.70;
                    let aoa_excess = (alpha_deg - aoa_onset).max(0.0);
                    let aoa_span = (fbw.max_aoa_deg - aoa_onset).max(1.0);
                    let aoa_frac = aoa_excess / aoa_span;
                    let g_aoa_cap = if aoa_frac > 0.0 {
                        fbw.max_g_pos * (1.0 - aoa_frac).max(0.0) + 1.05 * aoa_frac.min(1.0)
                            - 5.0 * (aoa_frac - 1.0).max(0.0)
                    } else {
                        fbw.max_g_pos
                    };
                    let neg_aoa_excess = (-alpha_deg - 10.0).max(0.0);
                    let g_eff_cmd = (g_cmd.min(g_aoa_cap) + neg_aoa_excess * 0.5)
                        .clamp(fbw.max_g_neg, fbw.max_g_pos);

                    let g_err = g_eff_cmd - s.nz_g;
                    // Anti-windup: freeze nose-up integration only once past the 25 deg AoA floor.
                    if aoa_frac > 1.02 {
                        self.pitch_integrator_rad *= (-dt_s * 3.0).exp();
                    } else if self.pitch_integrator_rad.abs() < aero.max_stabilator_rad * 0.7
                        || g_err * self.pitch_integrator_rad > 0.0
                    {
                        self.pitch_integrator_rad =
                            (self.pitch_integrator_rad - fbw.ki_g * g_err * q_gain * dt_s).clamp(
                                -aero.max_stabilator_rad * 0.65,
                                aero.max_stabilator_rad * 0.65,
                            );
                    }
                    // Direct nose-down AoA floor restoring bias above 84% of max_aoa_deg.
                    let aoa_push = ((alpha_deg - fbw.max_aoa_deg * 0.84).max(0.0) * 0.085)
                        .min(aero.max_stabilator_rad * 0.85);
                    // Positive stabilator = trailing edge down = nose down -> negative sign on g_err.
                    let u_stab = self.pitch_integrator_rad - fbw.kp_g * g_err * q_gain
                        + fbw.kd_q * s.q_rad_s * q_gain
                        + aoa_push;
                    u_stab.clamp(-aero.max_stabilator_rad, aero.max_stabilator_rad)
                };

                // --- Roll axis: roll-rate command with high-AoA rolloff ---
                let aoa_roll_scale = (1.0
                    - (s.alpha_rad.to_degrees().abs() - 15.0).max(0.0) / 20.0)
                    .clamp(0.25, 1.0);
                let p_cmd = roll_in * fbw.max_roll_rate_deg_s.to_radians() * aoa_roll_scale;
                let ail = (fbw.kp_roll * (p_cmd - s.p_rad_s) * q_gain)
                    .clamp(-aero.max_flaperon_rad, aero.max_flaperon_rad);

                // --- Yaw axis: rudder command + yaw damper + sideslip suppression + ARI ---
                let ari = -0.18 * ail * (s.alpha_rad.max(0.0) / 0.35).clamp(0.0, 1.0);
                let rud = (-yaw_in * aero.max_rudder_rad
                    + fbw.kd_yaw * s.r_rad_s * q_gain
                    + fbw.kp_beta * s.beta_rad * q_gain
                    + ari)
                    .clamp(-aero.max_rudder_rad, aero.max_rudder_rad);

                (stab, ail, rud)
            }
        };

        // First-order hydraulic actuator lag for every control surface.
        let a_fast = 1.0 - (-dt_s / fbw.actuator_tau_s.max(0.01)).exp();
        let a_slow = 1.0 - (-dt_s / 0.45).exp();
        let surf = &mut self.surfaces;
        surf.stabilator_rad += (target_stab - surf.stabilator_rad) * a_fast;
        surf.aileron_rad += (target_ail - surf.aileron_rad) * a_fast;
        surf.rudder_rad += (target_rud - surf.rudder_rad) * a_fast;
        surf.lef_rad += (target_lef - surf.lef_rad) * a_slow;
        surf.flap_frac += (target_flap - surf.flap_frac) * a_slow;
        surf.airbrake_frac += (cmd.airbrake.clamp(0.0, 1.0) - surf.airbrake_frac) * a_slow;
        surf.gear_frac = cmd.gear_frac.clamp(0.0, 1.0);
        *surf
    }
}
