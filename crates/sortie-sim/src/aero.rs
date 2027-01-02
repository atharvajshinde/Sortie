//! Transonic and supersonic modern-fighter aerodynamic force & moment model.
//!
//! Grounded in NASA Technical Paper 1538 (Nguyen et al., 1979) and Stevens &
//! Lewis (*Aircraft Control and Simulation*): full-range angle-of-attack lift,
//! drag and pitching-moment tables with Mach wave-drag rise, supersonic
//! aerodynamic-centre shift, ground effect, high-AoA post-stall departure and
//! per-surface health factors so combat damage alters handling.

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::canard::{self, CanardSpec};
use crate::table::Table1D;

/// Aerodynamic reference geometry and stability/control tables for an aircraft.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AeroSpec {
    /// Reference wing area `S` in m^2.
    pub wing_area_m2: f64,
    /// Reference wingspan `b` in metres.
    pub wingspan_m: f64,
    /// Mean aerodynamic chord `c_bar` in metres.
    pub mac_m: f64,
    /// Lift coefficient `CL(alpha_deg)` for clean wings-level flight (`-180..+180 deg`).
    pub cl_alpha_deg: Table1D,
    /// Zero-lift parasitic + transonic/supersonic wave drag `CD0(mach)`.
    pub cd0_mach: Table1D,
    /// Induced drag factor `K(mach)` where `CD_i = K * CL^2`.
    pub k_induced_mach: Table1D,
    /// Subsonic-to-supersonic lift-curve multiplier `f_CL(mach)`.
    pub cl_mach_scale: Table1D,
    /// Drag beyond `CD0 + K CL^2` once the flow separates, over alpha in degrees.
    pub cd_separation_deg: Table1D,
    /// Pitching-moment coefficient `Cm(alpha_deg)` at reference CG, tail level.
    pub cm_alpha_deg: Table1D,
    /// Pitching moment added by the tail at its nose-up stop, over alpha in degrees.
    pub cm_tail_up_deg: Table1D,
    /// The same at the nose-down stop (negative).
    pub cm_tail_down_deg: Table1D,
    /// Supersonic aerodynamic-centre nose-down trim shift `dCm(mach)`.
    pub cm_mach_shift: Table1D,

    /// Leading-edge flap lift bonus per radian of LEF deflection.
    pub cl_lef: f64,
    /// Trailing-edge flap/flaperon symmetric lift increment per radian.
    pub cl_flap: f64,
    /// Stabilator lift derivative `CL_de` (per radian).
    pub cl_de: f64,
    /// Pitch damping `Cm_q` over alpha in degrees (normalised by `c_bar / (2V)`).
    pub cm_q_deg: Table1D,
    /// Alpha-dot pitch damping derivative `Cm_adot`.
    pub cm_adot: f64,

    /// Side-force due to sideslip `CY_beta` (per rad, negative).
    pub cy_beta: f64,
    /// Side-force due to rudder `CY_dr` (per rad).
    pub cy_dr: f64,
    /// Roll due to sideslip `Cl_beta` (per rad, negative = stable), over alpha in degrees, as the next five.
    pub cl_beta_deg: Table1D,
    /// Roll damping `Cl_p` (per rad, negative).
    pub cl_p_deg: Table1D,
    /// Roll due to yaw rate `Cl_r` (per rad, positive).
    pub cl_r_deg: Table1D,
    /// Roll control power `Cl_da` (per rad of differential flaperon/stabilator).
    pub cl_da: f64,
    /// Roll due to rudder `Cl_dr` (per rad).
    pub cl_dr: f64,

    /// Directional weathercock stability `Cn_beta` (per rad, positive = stable).
    pub cn_beta_deg: Table1D,
    /// Yaw due to roll rate `Cn_p` (per rad).
    pub cn_p_deg: Table1D,
    /// Yaw damping `Cn_r` (per rad, negative).
    pub cn_r_deg: Table1D,
    /// Adverse yaw due to aileron `Cn_da` (per rad).
    pub cn_da: f64,
    /// Rudder yaw control power `Cn_dr` (per rad, negative = nose left for +rudder).
    pub cn_dr: f64,

    /// Speedbrake drag coefficient increment at full deployment (`delta_sb = 1.0`).
    pub cd_airbrake: f64,
    /// Landing gear drag coefficient increment when fully extended.
    pub cd_gear: f64,
    /// Symmetric trailing-edge flap drag increment at full flap.
    pub cd_flap: f64,
    /// Sideslip drag coefficient `CD_beta2` (`CD += cd_beta2 * beta^2`).
    pub cd_beta2: f64,
    /// Maximum stabilator deflection in radians.
    pub max_stabilator_rad: f64,
    /// Maximum flaperon roll deflection in radians.
    pub max_flaperon_rad: f64,
    /// Maximum rudder deflection in radians.
    pub max_rudder_rad: f64,
    /// Maximum leading-edge flap deflection in radians.
    pub max_lef_rad: f64,
    /// Maximum speedbrake opening angle in radians.
    pub max_airbrake_rad: f64,
    /// A jet without a tailplane: flaps along the wing's rear edge turn together
    /// for pitch and against each other for roll, within one travel.
    #[serde(default)]
    pub elevons: bool,
    /// Small wings ahead of the main one; most jets have none.
    #[serde(default)]
    pub canards: Option<CanardSpec>,
    /// Variable-geometry wing sweep; most jets have none.
    #[serde(default)]
    pub sweep: Option<SweepSpec>,
}

/// Variable-geometry wing sweep aerodynamic scaling and automatic Mach schedule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SweepSpec {
    /// Minimum (forward / spread) leading-edge sweep angle in degrees (`wing_sweep = 0.0`).
    pub min_deg: f64,
    /// Maximum (aft / swept) leading-edge sweep angle in degrees (`wing_sweep = 1.0`).
    pub max_deg: f64,
    /// Wingspan when fully swept (`wing_sweep = 1.0`), metres.
    pub swept_wingspan_m: f64,
    /// Lift-curve multiplier when fully swept (`wing_sweep = 1.0`).
    pub swept_cl_scale: f64,
    /// Induced-drag factor `K` multiplier when fully swept (`wing_sweep = 1.0`).
    pub swept_k_scale: f64,
    /// Zero-lift wave-drag multiplier at transonic/supersonic speeds when spread (`wing_sweep = 0.0`).
    pub spread_wave_drag_scale: f64,
    /// Sweep actuator rate in full-travel units per second (`0..1` per second).
    pub rate_per_s: f64,
    /// Automatic sweep fraction `0.0..=1.0` as a function of Mach number.
    pub auto_mach: Table1D,
    /// Data source citation.
    pub source: String,
    /// True if aerodynamic scaling factors are estimated.
    pub estimated: bool,
}

impl SweepSpec {
    /// How far back the wings are at this angle of the leading edge,
    /// `0.0..=1.0`.
    pub fn fraction(&self, deg: f64) -> f64 {
        ((deg - self.min_deg) / (self.max_deg - self.min_deg)).clamp(0.0, 1.0)
    }

    /// Validates physical sanity of variable-sweep parameters.
    pub fn validate(&self) -> Result<(), String> {
        if !(self.min_deg >= 0.0 && self.max_deg > self.min_deg && self.max_deg <= 85.0) {
            return Err("invalid wing sweep angle bounds".to_owned());
        }
        if !(self.swept_wingspan_m > 1.0
            && (0.2..=1.2).contains(&self.swept_cl_scale)
            && self.swept_k_scale >= 1.0
            && self.spread_wave_drag_scale >= 1.0
            && self.rate_per_s > 0.0)
        {
            return Err("invalid wing sweep scaling or actuator rate".to_owned());
        }
        self.auto_mach.validate("auto_mach")?;
        Ok(())
    }
}

impl AeroSpec {
    /// Validates aerodynamic tables and reference dimensions.
    pub fn validate(&self) -> Result<(), String> {
        if !(self.wing_area_m2 > 1.0 && self.wingspan_m > 1.0 && self.mac_m > 0.2) {
            return Err("invalid wing reference geometry".to_owned());
        }
        self.cl_alpha_deg.validate("cl_alpha_deg")?;
        self.cd0_mach.validate("cd0_mach")?;
        self.k_induced_mach.validate("k_induced_mach")?;
        self.cl_mach_scale.validate("cl_mach_scale")?;
        self.cm_alpha_deg.validate("cm_alpha_deg")?;
        self.cm_mach_shift.validate("cm_mach_shift")?;
        for (table, name) in [
            (&self.cd_separation_deg, "cd_separation_deg"),
            (&self.cm_tail_up_deg, "cm_tail_up_deg"),
            (&self.cm_tail_down_deg, "cm_tail_down_deg"),
            (&self.cm_q_deg, "cm_q_deg"),
            (&self.cl_beta_deg, "cl_beta_deg"),
            (&self.cl_p_deg, "cl_p_deg"),
            (&self.cl_r_deg, "cl_r_deg"),
            (&self.cn_beta_deg, "cn_beta_deg"),
            (&self.cn_p_deg, "cn_p_deg"),
            (&self.cn_r_deg, "cn_r_deg"),
        ] {
            table.validate(name)?;
        }
        if let Some(c) = &self.canards {
            c.validate()?;
        }
        if let Some(sw) = &self.sweep {
            sw.validate()?;
        }
        Ok(())
    }
}

/// Per-surface aerodynamic integrity (`1.0` = undamaged, `0.0` = destroyed).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceHealth {
    /// Left wing panel integrity.
    pub wing_l: f64,
    /// Right wing panel integrity.
    pub wing_r: f64,
    /// Left half of the horizontal tail.
    pub tail_l: f64,
    /// Right half of the horizontal tail.
    pub tail_r: f64,
    /// Vertical tail / fin integrity.
    pub fin: f64,
    /// Pressure lines and pumps behind the surfaces.
    pub hydraulics: f64,
}

impl SurfaceHealth {
    /// What is left of the whole horizontal tail.
    pub fn tail(&self) -> f64 {
        0.5 * (self.tail_l + self.tail_r)
    }

    /// Takes `by` from the half of the tail that lies on this side of the
    /// middle, metres to the right.
    pub fn hurt_tail(&mut self, right_m: f64, by: f64) {
        let half = if right_m < 0.0 {
            &mut self.tail_l
        } else {
            &mut self.tail_r
        };
        *half = (*half - by).max(0.0);
    }

    /// How quickly the surfaces still move, `0.0..=1.0`: the emergency pumps
    /// keep a quarter (estimated).
    pub fn control_speed(&self) -> f64 {
        0.25 + 0.75 * self.hydraulics
    }
}

impl Default for SurfaceHealth {
    fn default() -> Self {
        Self {
            wing_l: 1.0,
            wing_r: 1.0,
            tail_l: 1.0,
            tail_r: 1.0,
            fin: 1.0,
            hydraulics: 1.0,
        }
    }
}

/// Control-surface deflections fed into aerodynamics for one tick (in radians,
/// except normalized deployment factors).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SurfaceDeflections {
    /// Symmetric stabilator pitch deflection in radians (+ trailing edge down -> nose down).
    pub stabilator_rad: f64,
    /// Differential roll command surface deflection in radians (+ right roll = left TE down, right TE up).
    pub aileron_rad: f64,
    /// Rudder deflection in radians (+ trailing edge left -> nose left).
    pub rudder_rad: f64,
    /// Leading-edge flap deflection in radians (`>= 0`).
    pub lef_rad: f64,
    /// Symmetric trailing-edge landing flap fraction (`0..=1`).
    pub flap_frac: f64,
    /// Airbrake deployment fraction (`0..=1`).
    pub airbrake_frac: f64,
    /// Landing gear deployment fraction (`0..=1`).
    pub gear_frac: f64,
    /// Left and right canard, radians (+ leading edge up, which lifts the nose).
    pub canard_rad: [f64; 2],
    /// Variable-geometry wing sweep fraction (`0.0` spread .. `1.0` swept).
    pub wing_sweep: f64,
}

/// Where tail, ailerons and rudder stand, each as a share of its travel. The
/// nozzles and canards follow these, so that whoever knows the surfaces of a
/// jet knows them too.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SurfaceShares {
    /// Tail, positive nose down.
    pub tail: f64,
    /// Ailerons, positive right wing down.
    pub roll: f64,
    /// Rudder, positive nose left.
    pub rudder: f64,
}

/// Share of its elevons' travel that a tailless jet always keeps for roll.
const ELEVON_ROLL_SHARE: f64 = 0.25;

impl AeroSpec {
    /// Pitch and roll commands, radians, as the jet's surfaces can give them.
    /// Elevons do both at once: pitch goes first, but roll keeps a part.
    pub fn mixed(&self, pitch_rad: f64, roll_rad: f64) -> (f64, f64) {
        if !self.elevons {
            return (pitch_rad, roll_rad);
        }
        let most = self.max_stabilator_rad;
        let for_roll = (most - pitch_rad.abs()).max(ELEVON_ROLL_SHARE * most);
        let roll = roll_rad.clamp(-for_roll, for_roll);
        let left = most - roll.abs();
        (pitch_rad.clamp(-left, left), roll)
    }
}

impl SurfaceDeflections {
    /// These deflections as shares of what `spec` allows.
    pub fn shares(&self, spec: &AeroSpec) -> SurfaceShares {
        SurfaceShares {
            tail: self.stabilator_rad / spec.max_stabilator_rad,
            roll: self.aileron_rad / spec.max_flaperon_rad,
            rudder: self.rudder_rad / spec.max_rudder_rad,
        }
    }
}

/// Evaluated aerodynamic forces and moments in body FRD axes plus diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AeroOutput {
    /// Total aerodynamic force in body FRD axes (newtons).
    pub force_body_n: DVec3,
    /// Total aerodynamic moment about CG in body FRD axes (N·m).
    pub moment_body_nm: DVec3,
    /// Angle of attack in radians.
    pub alpha_rad: f64,
    /// Angle of sideslip in radians.
    pub beta_rad: f64,
    /// Total lift coefficient.
    pub cl: f64,
    /// Total drag coefficient.
    pub cd: f64,
}

/// Holes and torn skin: how much sooner a wrecked wing stalls, as a share of
/// the angle, and the drag it adds (both estimated).
const TORN_STALL_SHARE: f64 = 0.4;
const TORN_CD: f64 = 0.018;
/// Where the drag of one wing acts, and the lift of one half of the tail, as
/// shares of the span (estimated).
const WING_ARM: f64 = 0.22;
const TAIL_ARM: f64 = 0.16;
/// Distance from the centre of gravity to the tail in mean chords, and the lift
/// of the tail per radian of angle of attack, on the wing's area (estimated).
const TAIL_BEHIND_MACS: f64 = 1.5;
const TAIL_CL_ALPHA: f64 = 0.4;

/// Evaluates 6-DOF aerodynamic forces and moments in FRD body axes.
#[allow(clippy::too_many_arguments)]
pub fn evaluate(
    spec: &AeroSpec,
    vel_air_body_mps: DVec3,
    omega_body_rad_s: DVec3,
    alpha_dot_rad_s: f64,
    density_kg_m3: f64,
    mach: f64,
    agl_m: f64,
    surfaces: &SurfaceDeflections,
    health: &SurfaceHealth,
) -> AeroOutput {
    let speed = vel_air_body_mps.length();
    if speed < 0.25 {
        return AeroOutput::default();
    }

    // Fade forces smoothly at taxi speed (< 3 m/s) to avoid 1/V singularities.
    let v_fade = ((speed - 0.25) / 2.75).clamp(0.0, 1.0);
    let qbar = 0.5 * density_kg_m3 * speed * speed;
    let alpha = vel_air_body_mps.z.atan2(vel_air_body_mps.x);
    let alpha_deg = alpha.to_degrees();
    let beta = (vel_air_body_mps.y / speed).clamp(-1.0, 1.0).asin();

    // The slopes were measured to 10 deg of sideslip; the moments level off
    // beyond 25 deg.
    let beta_met = beta.clamp(-0.45, 0.45);

    let s = spec.wing_area_m2;
    let b = if let Some(sw) = &spec.sweep {
        let f = surfaces.wing_sweep.clamp(0.0, 1.0);
        spec.wingspan_m + (sw.swept_wingspan_m - spec.wingspan_m) * f
    } else {
        spec.wingspan_m
    };
    let cbar = spec.mac_m;
    let v_safe = speed.max(15.0);
    let p_hat = omega_body_rad_s.x * b / (2.0 * v_safe);
    let q_hat = omega_body_rad_s.y * cbar / (2.0 * v_safe);
    let r_hat = omega_body_rad_s.z * b / (2.0 * v_safe);
    let adot_hat = alpha_dot_rad_s * cbar / (2.0 * v_safe);

    // Wing integrity averages left and right panels; asymmetry induces roll moment.
    let wing_avg = 0.5 * (health.wing_l + health.wing_r);

    // McCormick ground-effect factor phi(h/b) reduces induced drag and boosts lift near runway.
    let h_over_b = (agl_m / b).clamp(0.08, 4.0);
    let ge_phi = (16.0 * h_over_b).powi(2) / (1.0 + (16.0 * h_over_b).powi(2));
    let ge_lift_boost = 1.0 + 0.12 * (1.0 - ge_phi);

    // Mach scaling on lift and control authority (slight supersonic control stiffening).
    let mut mach_cl = spec.cl_mach_scale.eval(mach);
    if let Some(sw) = &spec.sweep {
        let f = surfaces.wing_sweep.clamp(0.0, 1.0);
        mach_cl *= 1.0 + (sw.swept_cl_scale - 1.0) * f;
    }
    let ctrl_mach = if mach > 1.05 {
        (1.0 / (1.0 + 0.35 * (mach - 1.05))).clamp(0.45, 1.0)
    } else {
        1.0
    };

    // High-AoA effectiveness rolloff past deep stall (~35 deg).
    let stall_blend = ((alpha_deg.abs() - 32.0) / 22.0).clamp(0.0, 1.0);

    // Lift coefficient (clean + LEF + TE flaps + stabilator).
    let cl_devices = spec.cl_lef * surfaces.lef_rad * (1.0 - 0.5 * stall_blend)
        + spec.cl_flap * surfaces.flap_frac * (1.0 - 0.6 * stall_blend);
    // A torn wing keeps the slope of its lift but lets go sooner.
    let cl_side = |whole: f64| {
        let k = 1.0 - TORN_STALL_SHARE * (1.0 - whole);
        whole * (k * spec.cl_alpha_deg.eval(alpha_deg / k) * mach_cl * ge_lift_boost + cl_devices)
    };
    let (cl_left, cl_right) = (cl_side(health.wing_l), cl_side(health.wing_r));
    let cl_wing = 0.5 * (cl_left + cl_right);
    let tail_health = health.tail();
    let cl_tail = spec.cl_de * surfaces.stabilator_rad * tail_health * ctrl_mach;
    let cl = cl_wing + cl_tail;

    // Drag coefficient: parasitic + transonic/supersonic wave drag + induced drag
    // + post-stall crossflow separation + speedbrake/gear/flap/sideslip.
    let mut cd0 = spec.cd0_mach.eval(mach);
    let mut k_ind = spec.k_induced_mach.eval(mach) * ge_phi;
    if let Some(sw) = &spec.sweep {
        let f = surfaces.wing_sweep.clamp(0.0, 1.0);
        k_ind *= 1.0 + (sw.swept_k_scale - 1.0) * f;
        let transonic = ((mach - 0.72) / 0.28).clamp(0.0, 1.0);
        let spread = 1.0 - f;
        cd0 *= 1.0 + (sw.spread_wave_drag_scale - 1.0) * spread * transonic;
    }
    let cd_sep = spec.cd_separation_deg.eval(alpha_deg.abs());
    let cd_ctrl = spec.cd_airbrake * surfaces.airbrake_frac
        + spec.cd_gear * surfaces.gear_frac
        + spec.cd_flap * surfaces.flap_frac
        + spec.cd_beta2 * beta * beta
        + 0.04 * surfaces.stabilator_rad.abs();
    let torn = |whole: f64| TORN_CD * (1.0 - whole);
    let cd_torn = torn(health.wing_l) + torn(health.wing_r);
    let cd = cd0 + k_ind * cl_wing * cl_wing + cd_sep + cd_ctrl + cd_torn;

    // Side force coefficient (in wind/body Y).
    let cy = (spec.cy_beta * beta + spec.cy_dr * surfaces.rudder_rad * ctrl_mach) * health.fin;

    // Convert Lift & Drag from wind axes to FRD body axes:
    //   X_body = -D cos(a) + L sin(a)
    //   Z_body = -D sin(a) - L cos(a)
    let (sa, ca) = alpha.sin_cos();
    let cx = -cd * ca + cl * sa;
    let cz = -cd * sa - cl * ca;
    let force_body_n = DVec3::new(cx, cy, cz) * (qbar * s * v_fade);

    // Pitching moment (FRD +Y = nose up):
    // Includes Cm(alpha), supersonic AC aft shift, pitch damping, and stabilator authority.
    let throw = surfaces.stabilator_rad / spec.max_stabilator_rad;
    let tail = throw.abs()
        * if throw > 0.0 {
            spec.cm_tail_down_deg.eval(alpha_deg)
        } else {
            spec.cm_tail_up_deg.eval(alpha_deg)
        };
    let cm = spec.cm_alpha_deg.eval(alpha_deg)
        + spec.cm_mach_shift.eval(mach) * cl_wing
        + (spec.cm_q_deg.eval(alpha_deg) * q_hat + spec.cm_adot * adot_hat) * tail_health
        + tail * tail_health * ctrl_mach;

    // Roll moment (FRD +X = right wing down):
    // Includes dihedral, roll damping,
    // yaw-roll coupling, differential flaperon/stabilator control, and wing damage asymmetry.
    let cl_roll_asym = 0.18 * (cl_left - cl_right);
    // The half of the tail that is left lifts or presses beside the middle.
    let tail_lift = TAIL_CL_ALPHA * alpha.sin() - tail * ctrl_mach / TAIL_BEHIND_MACS;
    let tail_roll = 0.5 * (health.tail_l - health.tail_r) * tail_lift * TAIL_ARM;
    let cl_mom = spec.cl_beta_deg.eval(alpha_deg) * beta_met
        + spec.cl_p_deg.eval(alpha_deg) * p_hat
        + spec.cl_r_deg.eval(alpha_deg) * r_hat
        + spec.cl_da * surfaces.aileron_rad * wing_avg * ctrl_mach * (1.0 - 0.55 * stall_blend)
        + spec.cl_dr * surfaces.rudder_rad * health.fin * ctrl_mach
        + cl_roll_asym
        + tail_roll;

    // Yaw moment (FRD +Z = nose right):
    // Past 30 deg the fuselage blankets the fin: the jet then turns its side to
    // the wind by itself, which starts a spin. A lost fin never helps.
    let fin_blank = (1.0 - 0.65 * stall_blend) * health.fin;
    let cn_beta = spec.cn_beta_deg.eval(alpha_deg);
    let cn_beta = if cn_beta > 0.0 {
        cn_beta * health.fin
    } else {
        cn_beta
    };
    let cn_mom = cn_beta * beta_met
        + spec.cn_p_deg.eval(alpha_deg) * p_hat
        + spec.cn_r_deg.eval(alpha_deg) * health.fin * r_hat
        + spec.cn_da * surfaces.aileron_rad * wing_avg * ctrl_mach
        + spec.cn_dr * surfaces.rudder_rad * fin_blank * ctrl_mach
        + WING_ARM * (torn(health.wing_r) - torn(health.wing_l));

    let mut force_body_n = force_body_n;
    let mut moment_body_nm = DVec3::new(cl_mom * b, cm * cbar, cn_mom * b) * (qbar * s * v_fade);
    if let Some(c) = &spec.canards {
        let (force, moment) = canard::evaluate(
            c,
            surfaces.canard_rad,
            vel_air_body_mps,
            omega_body_rad_s,
            qbar * v_fade * ctrl_mach,
        );
        force_body_n += force;
        moment_body_nm += moment;
    }

    AeroOutput {
        force_body_n,
        moment_body_nm,
        alpha_rad: alpha,
        beta_rad: beta,
        cl,
        cd,
    }
}
