//! M61A1 20x102 mm Vulcan rotary cannon exterior ballistics and swept per-part hit volumes.
//!
//! Follows `docs/reference-notes/ballistics.md`:
//! * Point-mass 3-DOF exterior ballistics integrated with **Heun (RK2)** at 120 Hz.
//! * Mach-dependent drag coefficient `C_D(M)` evaluated against the ISA atmosphere along the path.
//! * Sub-tick emission timing (`ballistics.md` §5.3) to avoid tick-boundary tracer striping.
//! * Deterministic per-gun `SplitMix64` RNG dispersion.
//! * Swept segment collision in the target's FRD body frame against per-part hit volumes.
//!
//! Published data citations:
//! * USAF TO 1F-16CM-1-1 & General Dynamics Ordnance and Tactical Systems M61A1 specification:
//!   - Capacity: 511 rounds (F-16C standard drum).
//!   - Cyclic rate: 6,000 rpm (100 rounds/s).
//!   - Calibre: 20x102 mm (d = 0.020 m).
//!   - Projectile mass (M56A3 HEI / PGU-28/B): 0.102 kg (101–102 g, MIL-C-48009).
//!   - Muzzle velocity: 1,050 m/s (1,030–1,050 m/s from 1.52 m M61A1 barrel).
//!   - Dispersion: 8 mrad 80% circle -> ~2.3 mrad 1-sigma angular dispersion.
//! * Estimated values (`estimated = true` in [`GunSpec`]):
//!   - Rotary spin-up time (0.15 s), tracer ratio (1 in 5) and burn time (2.5 s),
//!     recoil gas factor (1.4), muzzle body coordinates, transonic `C_D(M)` curve,
//!     and simplified F-16C hit-volume dimensions.

use std::f64::consts::PI;

use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};
use sortie_core::rng::SplitMix64;

use crate::GRAVITY_MPS2;
use crate::atmosphere::AtmosphereSample;
use crate::bombs::ground_crossing;
use crate::stores::GunFit;
use crate::table::Table1D;

/// Aircraft subsystem / structural region struck by a projectile or blast.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HitPart {
    /// Forward/mid/aft fuselage structure and fuel cells.
    Fuselage,
    /// Cockpit canopy and pilot area.
    Cockpit,
    /// Intake duct, turbine core and exhaust nozzle.
    Engine,
    /// Left wing panel and flaperon.
    WingLeft,
    /// Right wing panel and flaperon.
    WingRight,
    /// Horizontal stabilators.
    Stabilator,
    /// Vertical fin and rudder.
    Fin,
}

/// Simplified body-frame OBB hit volume attached to one [`HitPart`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HitVolume {
    /// Stable volume id (breaks ties deterministically).
    pub id: u8,
    /// Part damaged when struck.
    pub part: HitPart,
    /// Center in aircraft FRD body metres (`+X` forward, `+Y` right, `+Z` down).
    pub center_body_m: [f64; 3],
    /// Half-extents along body `(X, Y, Z)` in metres.
    pub half_extents_m: [f64; 3],
    /// True if dimensions are estimated from published outer mould-line figures.
    pub estimated: bool,
}

/// Hit volumes of a jet with this wing span: the F-16C's, scaled (estimate).
pub fn hit_volumes(wingspan_m: f64) -> Vec<HitVolume> {
    let k = wingspan_m / 9.45;
    let mut all = f16c_hit_volumes();
    for v in &mut all {
        v.center_body_m = v.center_body_m.map(|x| x * k);
        v.half_extents_m = v.half_extents_m.map(|x| x * k);
    }
    all
}

/// Default F-16C Block 50 per-part hit volumes (15.06 m length, 9.45 m span, 4.88 m height;
/// dimensions estimated from USAF F-16C general-arrangement three-view).
pub fn f16c_hit_volumes() -> Vec<HitVolume> {
    vec![
        HitVolume {
            id: 0,
            part: HitPart::Cockpit,
            center_body_m: [3.2, 0.0, -0.55],
            half_extents_m: [1.5, 0.55, 0.65],
            estimated: true,
        },
        HitVolume {
            id: 1,
            part: HitPart::Fuselage,
            center_body_m: [0.8, 0.0, 0.05],
            half_extents_m: [4.6, 0.85, 0.80],
            estimated: true,
        },
        HitVolume {
            id: 2,
            part: HitPart::Engine,
            center_body_m: [-4.1, 0.0, 0.05],
            half_extents_m: [2.7, 0.72, 0.72],
            estimated: true,
        },
        HitVolume {
            id: 3,
            part: HitPart::WingLeft,
            center_body_m: [-0.9, -2.75, 0.05],
            half_extents_m: [1.85, 2.05, 0.28],
            estimated: true,
        },
        HitVolume {
            id: 4,
            part: HitPart::WingRight,
            center_body_m: [-0.9, 2.75, 0.05],
            half_extents_m: [1.85, 2.05, 0.28],
            estimated: true,
        },
        HitVolume {
            id: 5,
            part: HitPart::Stabilator,
            center_body_m: [-5.1, 0.0, 0.05],
            half_extents_m: [1.05, 2.75, 0.25],
            estimated: true,
        },
        HitVolume {
            id: 6,
            part: HitPart::Fin,
            center_body_m: [-5.1, 0.0, -1.85],
            half_extents_m: [1.55, 0.28, 1.55],
            estimated: true,
        },
    ]
}

/// Static specification of one aircraft cannon installation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GunSpec {
    /// Weapon designation.
    pub name: String,
    /// Primary published citation.
    pub source: String,
    /// True if any aerodynamic drag / thermal / geometry parameters are estimated.
    pub estimated: bool,
    /// Magazine / drum capacity in rounds.
    pub capacity_rounds: u16,
    /// Cyclic fire rate in rounds per second.
    pub cyclic_rate_rps: f64,
    /// Rotary barrel spin-up time to full rate in seconds (`estimated`).
    pub spin_up_s: f64,
    /// Projectile mass in kilograms.
    pub projectile_mass_kg: f64,
    /// Projectile calibre / reference diameter in metres.
    pub caliber_m: f64,
    /// Nominal muzzle velocity in m/s.
    pub muzzle_velocity_mps: f64,
    /// 1-sigma angular dispersion in radians (elevation and azimuth).
    pub dispersion_rad: f64,
    /// 1-sigma fractional muzzle-velocity spread (`estimated`).
    pub mv_jitter_frac: f64,
    /// Emit one visible tracer every N rounds (`estimated`).
    pub tracer_every_n: u16,
    /// Tracer luminous burn time in seconds (`estimated`).
    pub tracer_burn_s: f64,
    /// Maximum flight lifetime in seconds.
    pub max_lifetime_s: f64,
    /// Minimum useful speed in m/s before cull.
    pub min_speed_mps: f64,
    /// Muzzle position in aircraft FRD body metres, from the model.
    pub muzzle_body_m: [f64; 3],
    /// Recoil propellant-gas multiplier (`estimated`).
    pub recoil_factor: f64,
    /// Mach-dependent drag coefficient `C_D(M)` (`estimated` from M56/G1 20 mm profile).
    pub cd_mach: Table1D,
}

impl GunSpec {
    /// Standard F-16C Block 50 M61A1 Vulcan 20×102 mm specification.
    pub fn m61a1_f16c() -> Self {
        Self {
            name: "M61A1 Vulcan 20x102mm".to_owned(),
            source:
                "USAF TO 1F-16CM-1-1 & General Dynamics M61A1 / MIL-C-48009 M56A3 published specs"
                    .to_owned(),
            estimated: true, // spin-up, tracer ratio/burn, muzzle coords and C_D(M) curve
            capacity_rounds: 511,
            cyclic_rate_rps: 100.0, // 6,000 rpm published
            spin_up_s: 0.15,
            projectile_mass_kg: 0.102, // 102 g published
            caliber_m: 0.020,
            muzzle_velocity_mps: 1_050.0, // published M61A1/PGU-28B
            dispersion_rad: 0.0023,       // ~8 mrad 80% circle published
            mv_jitter_frac: 0.006,
            tracer_every_n: 5,
            tracer_burn_s: 2.5,
            max_lifetime_s: 4.0,
            min_speed_mps: 150.0,
            // `gun_muzzle_0` of the aircraft model; a test compares them.
            muzzle_body_m: [3.05, -0.795, -0.288],
            recoil_factor: 1.4,
            // Estimated 20x102 mm spin-stabilised HEI projectile drag polar (peak at M ~1.15).
            cd_mach: Table1D::new(vec![
                (0.0, 0.19),
                (0.60, 0.19),
                (0.85, 0.22),
                (0.98, 0.36),
                (1.15, 0.50),
                (1.40, 0.44),
                (1.80, 0.37),
                (2.40, 0.31),
                (3.20, 0.27),
                (4.00, 0.25),
            ]),
        }
    }

    /// Reference cross-sectional area `A = pi * d^2 / 4` in m^2.
    #[inline]
    pub fn ref_area_m2(&self) -> f64 {
        0.25 * PI * self.caliber_m * self.caliber_m
    }
}

/// Live per-aircraft cannon state (ammo drum, spin-up, sub-tick phase, RNG).
#[derive(Debug, Clone)]
pub struct GunState {
    /// Rounds remaining in the drum.
    pub rounds_left: u16,
    /// Rounds in a full drum.
    pub capacity_rounds: u16,
    /// Rate beside that of the [`GunSpec`].
    rate: f64,
    /// Energy of a hit beside that of the [`GunSpec`].
    punch: f64,
    /// How well its drive turns the barrels, `0.0..=1.0`.
    pub drive: f64,
    /// Total rounds fired so far (drives belt tracer pattern).
    pub rounds_fired: u32,
    /// Rotary barrel spin fraction `0.0..=1.0`.
    pub spin_frac: f64,
    /// Sub-tick emission phase accumulator `[0, 1)`.
    phase: f64,
    /// Deterministic dispersion RNG.
    rng: SplitMix64,
    /// True if cannon fired at least one round on the most recent tick.
    pub firing_now: bool,
}

impl GunState {
    /// Creates a loaded gun with deterministic RNG `seed`.
    pub fn new(spec: &GunSpec, seed: u64) -> Self {
        Self {
            rounds_left: spec.capacity_rounds,
            capacity_rounds: spec.capacity_rounds,
            rate: 1.0,
            punch: 1.0,
            drive: 1.0,
            rounds_fired: 0,
            spin_frac: 0.0,
            phase: 0.0,
            rng: SplitMix64::new(seed),
            firing_now: false,
        }
    }

    /// Makes it the cannon of this jet, with a full drum.
    pub fn fitted(mut self, fit: Option<&GunFit>) -> Self {
        if let Some(fit) = fit {
            (self.capacity_rounds, self.rounds_left) = (fit.rounds, fit.rounds);
            (self.rate, self.punch) = (fit.rate, fit.punch);
        }
        self
    }

    /// Approximate normal deviate using Box-Muller from 2 uniform draws.
    fn next_normal(&mut self) -> f64 {
        let u1 = self.rng.next_f64().clamp(1e-12, 1.0 - 1e-12);
        let u2 = self.rng.next_f64();
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    }
}

/// Pose snapshot of a moving shooter or target at one tick boundary.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyPose {
    /// Entity id.
    pub id: u32,
    /// World CG position in NED metres.
    pub pos_ned_m: DVec3,
    /// World CG velocity in NED m/s.
    pub vel_ned_mps: DVec3,
    /// Attitude rotating FRD body vectors into world NED.
    pub att: DQuat,
    /// Angular rate in FRD body rad/s.
    pub omega_body_rad_s: DVec3,
}

/// One live cannon projectile in flight.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Projectile {
    /// Unique deterministic projectile id.
    pub id: u64,
    /// Entity id of the firing aircraft.
    pub shooter_id: u32,
    /// Previous tick position in NED metres (for tracer streak rendering).
    pub prev_pos_ned_m: DVec3,
    /// Current position in NED metres.
    pub pos_ned_m: DVec3,
    /// Current velocity in NED m/s.
    pub vel_ned_mps: DVec3,
    /// Elapsed flight time in seconds.
    pub age_s: f64,
    /// Remaining tracer burn time in seconds (`0.0` = dark round).
    pub tracer_remaining_s: f64,
    /// Projectile mass in kg.
    pub mass_kg: f64,
    /// Reference cross-sectional area in m^2.
    pub area_m2: f64,
    /// True on the emission tick after its partial sub-tick step so `step_projectiles`
    /// tests hits without double-stepping a full extra `dt_s`.
    pub freshly_emitted: bool,
}

/// Target targetable by swept projectile intersection.
#[derive(Debug, Clone)]
pub struct HitTarget<'a> {
    /// Entity id.
    pub id: u32,
    /// Pose at start of tick `t_k`.
    pub pose_start: BodyPose,
    /// Pose at end of tick `t_{k+1}`.
    pub pose_end: BodyPose,
    /// Bounding sphere radius around CG in metres (broadphase reject).
    pub bounding_radius_m: f64,
    /// Per-part OBB volumes in body FRD frame.
    pub volumes: &'a [HitVolume],
}

/// Record of one confirmed projectile impact on an aircraft part.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProjectileHit {
    /// Projectile identifier.
    pub projectile_id: u64,
    /// Firing aircraft entity id.
    pub shooter_id: u32,
    /// Struck aircraft entity id.
    pub target_id: u32,
    /// Struck structural part.
    pub part: HitPart,
    /// Impact point in world NED metres.
    pub pos_ned_m: DVec3,
    /// Impact relative speed in m/s.
    pub impact_speed_mps: f64,
    /// Impact kinetic energy in joules.
    pub kinetic_energy_j: f64,
    /// Its flight as the jet sees it.
    pub way_ned_mps: DVec3,
}

/// A round leaving the muzzle of `shooter` now, without dispersion: what the
/// gunsight reckons with.
pub fn nominal_round(spec: &GunSpec, shooter: &BodyPose) -> Projectile {
    let muzzle = DVec3::from_array(spec.muzzle_body_m);
    let at = shooter.pos_ned_m + shooter.att * muzzle;
    let leaving = shooter.omega_body_rad_s.cross(muzzle) + DVec3::X * spec.muzzle_velocity_mps;
    Projectile {
        id: 0,
        shooter_id: shooter.id,
        prev_pos_ned_m: at,
        pos_ned_m: at,
        vel_ned_mps: shooter.vel_ned_mps + shooter.att * leaving,
        age_s: 0.0,
        tracer_remaining_s: 0.0,
        mass_kg: spec.projectile_mass_kg,
        area_m2: spec.ref_area_m2(),
        freshly_emitted: false,
    }
}

/// Advances a gun by `dt_s`, emitting any sub-tick rounds into `projectiles`
/// and returning `(emitted_count, recoil_force_body_x_n)`.
#[allow(clippy::too_many_arguments)]
pub fn step_gun_fire(
    spec: &GunSpec,
    gun: &mut GunState,
    trigger_down: bool,
    pose_start: BodyPose,
    pose_end: BodyPose,
    next_proj_id: &mut u64,
    projectiles: &mut Vec<Projectile>,
    dt_s: f64,
) -> (u32, f64) {
    gun.firing_now = false;
    if trigger_down && gun.rounds_left > 0 {
        let rate_up = 1.0 / spec.spin_up_s.max(0.01);
        gun.spin_frac = (gun.spin_frac + rate_up * dt_s).min(1.0);
    } else {
        gun.spin_frac = (gun.spin_frac - 3.5 * dt_s).max(0.0);
        gun.phase = 0.0;
        return (0, 0.0);
    }

    // Begin firing once barrels reach 40% speed, ramping smoothly to full cyclic rate.
    if gun.spin_frac < 0.4 {
        return (0, 0.0);
    }
    let eff_rate = spec.cyclic_rate_rps * gun.rate * gun.drive * gun.spin_frac;
    let prev_phase = gun.phase;
    gun.phase += eff_rate * dt_s;
    let to_fire = gun.phase.floor() as u32;
    if to_fire == 0 {
        return (0, 0.0);
    }
    gun.phase -= f64::from(to_fire);

    let area = spec.ref_area_m2();
    let muzzle_body = DVec3::from_array(spec.muzzle_body_m);
    let mut emitted = 0u32;

    for n in 1..=to_fire {
        if gun.rounds_left == 0 {
            break;
        }
        // Sub-tick emission fraction u in [0, 1] (`ballistics.md` §5.3).
        let u = ((f64::from(n) - prev_phase) / (eff_rate * dt_s)).clamp(0.0, 1.0);
        let rem_dt = (1.0 - u) * dt_s;

        let p_emit = pose_start.pos_ned_m.lerp(pose_end.pos_ned_m, u);
        let v_emit = pose_start.vel_ned_mps.lerp(pose_end.vel_ned_mps, u);
        let att_emit = pose_start.att.lerp(pose_end.att, u).normalize();
        let omega_emit = pose_start
            .omega_body_rad_s
            .lerp(pose_end.omega_body_rad_s, u);

        // Fixed 3 RNG draws per round (azimuth, elevation, MV jitter) for determinism.
        let az_err = gun.next_normal() * spec.dispersion_rad;
        let el_err = gun.next_normal() * spec.dispersion_rad;
        let mv_err = gun.next_normal() * spec.mv_jitter_frac;

        let bore_body = DVec3::new(1.0, az_err, -el_err).normalize();
        let mv = spec.muzzle_velocity_mps * (1.0 + mv_err);
        let x0 = p_emit + att_emit * muzzle_body;
        let v0 = v_emit + att_emit * (omega_emit.cross(muzzle_body) + bore_body * mv);

        let is_tracer = spec.tracer_every_n > 0
            && gun
                .rounds_fired
                .is_multiple_of(u32::from(spec.tracer_every_n));

        let mut proj = Projectile {
            id: *next_proj_id,
            shooter_id: pose_start.id,
            prev_pos_ned_m: x0,
            pos_ned_m: x0,
            vel_ned_mps: v0,
            age_s: 0.0,
            tracer_remaining_s: if is_tracer { spec.tracer_burn_s } else { 0.0 },
            // Heavier and wider alike, so it flies the same way.
            mass_kg: spec.projectile_mass_kg * gun.punch,
            area_m2: area * gun.punch,
            freshly_emitted: true,
        };
        *next_proj_id += 1;

        // Advance from sub-tick instant to tick end with one partial Heun step.
        if rem_dt > 1e-6 {
            heun_step_projectile(spec, &mut proj, DVec3::ZERO, rem_dt);
            proj.prev_pos_ned_m = x0;
        }

        projectiles.push(proj);
        gun.rounds_left -= 1;
        gun.rounds_fired += 1;
        emitted += 1;
    }

    gun.firing_now = emitted > 0;
    let recoil_n = -spec.recoil_factor
        * spec.projectile_mass_kg
        * gun.punch
        * spec.muzzle_velocity_mps
        * f64::from(emitted)
        / dt_s.max(1e-5);
    (emitted, recoil_n)
}

/// Evaluates projectile acceleration `(drag + gravity)` in NED m/s^2.
pub fn projectile_accel_ned(
    spec: &GunSpec,
    pos_ned_m: DVec3,
    vel_ned_mps: DVec3,
    wind_ned_mps: DVec3,
    mass_kg: f64,
    area_m2: f64,
    vacuum: bool,
) -> DVec3 {
    let g = DVec3::new(0.0, 0.0, GRAVITY_MPS2);
    if vacuum {
        return g;
    }
    let atmo = AtmosphereSample::at_altitude(-pos_ned_m.z);
    let v_rel = vel_ned_mps - wind_ned_mps;
    let speed = v_rel.length();
    if speed < 1e-3 {
        return g;
    }
    let mach = atmo.mach(speed);
    let cd = spec.cd_mach.eval(mach);
    let drag_acc = -v_rel * (0.5 * atmo.density_kg_m3 * area_m2 * cd * speed / mass_kg);
    drag_acc + g
}

/// Integrates one projectile by `dt_s` using Heun's method (RK2, `ballistics.md` §7.1).
pub fn heun_step_projectile(spec: &GunSpec, p: &mut Projectile, wind_ned_mps: DVec3, dt_s: f64) {
    heun_step_projectile_with_mode(spec, p, wind_ned_mps, dt_s, false);
}

/// Integrates one projectile with optional `vacuum` mode (for analytic parabola tests).
pub fn heun_step_projectile_with_mode(
    spec: &GunSpec,
    p: &mut Projectile,
    wind_ned_mps: DVec3,
    dt_s: f64,
    vacuum: bool,
) {
    p.prev_pos_ned_m = p.pos_ned_m;
    let a0 = projectile_accel_ned(
        spec,
        p.pos_ned_m,
        p.vel_ned_mps,
        wind_ned_mps,
        p.mass_kg,
        p.area_m2,
        vacuum,
    );
    let x_pred = p.pos_ned_m + p.vel_ned_mps * dt_s;
    let v_pred = p.vel_ned_mps + a0 * dt_s;
    let a1 = projectile_accel_ned(
        spec,
        x_pred,
        v_pred,
        wind_ned_mps,
        p.mass_kg,
        p.area_m2,
        vacuum,
    );
    p.pos_ned_m += 0.5 * (p.vel_ned_mps + v_pred) * dt_s;
    p.vel_ned_mps += 0.5 * (a0 + a1) * dt_s;
    p.age_s += dt_s;
    p.tracer_remaining_s = (p.tracer_remaining_s - dt_s).max(0.0);
}

/// Where one round met the ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroundImpact {
    /// Aircraft that fired it.
    pub shooter_id: u32,
    /// Where it struck, NED metres.
    pub pos_ned_m: DVec3,
    /// Its velocity then, NED m/s.
    pub vel_ned_mps: DVec3,
}

/// Rounds without dispersion that the sight imagines leaving the muzzle all
/// the time. Where they are now is where a real burst would be, so a line
/// through them bends as the jet turns: the gunsight funnel.
#[derive(Debug, Clone, Default)]
pub struct GunTrace {
    rounds: std::collections::VecDeque<Projectile>,
    since_last_s: f64,
}

impl GunTrace {
    const EVERY_S: f64 = 0.04;
    const LAST_S: f64 = 1.8;

    /// Forgets all rounds, for a jump to another place.
    pub fn clear(&mut self) {
        self.rounds.clear();
        self.since_last_s = 0.0;
    }

    /// Flies the rounds on by `dt_s` and lets the next one go from `shooter`.
    pub fn step(&mut self, spec: &GunSpec, shooter: &BodyPose, wind_ned_mps: DVec3, dt_s: f64) {
        for p in &mut self.rounds {
            heun_step_projectile(spec, p, wind_ned_mps, dt_s);
        }
        while self.rounds.back().is_some_and(|p| p.age_s > Self::LAST_S) {
            self.rounds.pop_back();
        }
        self.since_last_s += dt_s;
        if self.rounds.is_empty() || self.since_last_s >= Self::EVERY_S {
            self.since_last_s = 0.0;
            self.rounds.push_front(nominal_round(spec, shooter));
        }
    }

    /// The rounds, latest first.
    pub fn rounds(&self) -> impl Iterator<Item = &Projectile> {
        self.rounds.iter()
    }
}

/// Advances all live projectiles by `dt_s`, tests swept segment hits against
/// `targets` and `ground_height_m`, removes expired/impacted rounds, adds those
/// that struck the ground to `ground_impacts`, and returns
/// all confirmed [`ProjectileHit`]s in deterministic order.
pub fn step_projectiles<F, W>(
    spec: &GunSpec,
    projectiles: &mut Vec<Projectile>,
    targets: &[HitTarget<'_>],
    wind_ned_mps: &W,
    ground_height_m: &F,
    ground_impacts: &mut Vec<GroundImpact>,
    dt_s: f64,
) -> Vec<ProjectileHit>
where
    F: Fn(f64, f64) -> f64,
    W: Fn(DVec3) -> DVec3,
{
    let mut hits = Vec::new();
    let mut keep_idx = 0usize;

    for i in 0..projectiles.len() {
        let mut proj = projectiles[i];
        if proj.freshly_emitted {
            proj.freshly_emitted = false;
        } else {
            let wind = wind_ned_mps(proj.pos_ned_m);
            heun_step_projectile(spec, &mut proj, wind, dt_s);
        }

        // Swept test against every candidate target in deterministic target order.
        let mut struck = false;
        for tgt in targets {
            if proj.shooter_id == tgt.id && proj.age_s < 0.08 {
                continue;
            }
            if let Some(hit) = sweep_projectile_vs_target(&proj, tgt) {
                hits.push(hit);
                struck = true;
                break;
            }
        }
        if struck {
            continue;
        }

        if let Some(t) = ground_crossing(proj.prev_pos_ned_m, proj.pos_ned_m, ground_height_m) {
            ground_impacts.push(GroundImpact {
                shooter_id: proj.shooter_id,
                pos_ned_m: proj.prev_pos_ned_m.lerp(proj.pos_ned_m, t),
                vel_ned_mps: proj.vel_ned_mps,
            });
            continue;
        }
        let alive =
            proj.age_s < spec.max_lifetime_s && proj.vel_ned_mps.length() >= spec.min_speed_mps;

        if alive {
            projectiles[keep_idx] = proj;
            keep_idx += 1;
        }
    }
    projectiles.truncate(keep_idx);
    hits
}

/// Tests a projectile's swept segment `[prev_pos_ned_m -> pos_ned_m]` in the
/// target's body FRD frame against all per-part OBB volumes.
pub fn sweep_projectile_vs_target(proj: &Projectile, tgt: &HitTarget<'_>) -> Option<ProjectileHit> {
    // Broadphase sphere check around swept target midpoint.
    let seg_mid = 0.5 * (proj.prev_pos_ned_m + proj.pos_ned_m);
    let seg_half = 0.5 * (proj.pos_ned_m - proj.prev_pos_ned_m).length();
    let tgt_mid = 0.5 * (tgt.pose_start.pos_ned_m + tgt.pose_end.pos_ned_m);
    let tgt_disp = 0.5 * (tgt.pose_end.pos_ned_m - tgt.pose_start.pos_ned_m).length();
    let max_d = tgt.bounding_radius_m + seg_half + tgt_disp + 1.0;
    if (seg_mid - tgt_mid).length_squared() > max_d * max_d {
        return None;
    }

    // Transform segment endpoints into target body FRD frame at both tick boundaries (`ballistics.md` §7.3).
    let a = tgt.pose_start.att.conjugate() * (proj.prev_pos_ned_m - tgt.pose_start.pos_ned_m);
    let b = tgt.pose_end.att.conjugate() * (proj.pos_ned_m - tgt.pose_end.pos_ned_m);

    let mut best: Option<(f64, u8, HitPart)> = None;
    for vol in tgt.volumes {
        let center = DVec3::from_array(vol.center_body_m);
        let half = DVec3::from_array(vol.half_extents_m);
        if let Some(t_enter) = segment_aabb_intersect(a - center, b - center, half) {
            let better = match best {
                None => true,
                Some((bt, bid, _)) => {
                    t_enter < bt - 1e-9 || ((t_enter - bt).abs() <= 1e-9 && vol.id < bid)
                }
            };
            if better {
                best = Some((t_enter, vol.id, vol.part));
            }
        }
    }

    let (t_hit, _, part) = best?;
    let hit_pos_ned = proj.prev_pos_ned_m.lerp(proj.pos_ned_m, t_hit);
    let tgt_vel = tgt
        .pose_start
        .vel_ned_mps
        .lerp(tgt.pose_end.vel_ned_mps, t_hit);
    let rel_speed = (proj.vel_ned_mps - tgt_vel).length();
    let ke = 0.5 * proj.mass_kg * rel_speed * rel_speed;
    Some(ProjectileHit {
        projectile_id: proj.id,
        shooter_id: proj.shooter_id,
        target_id: tgt.id,
        part,
        pos_ned_m: hit_pos_ned,
        impact_speed_mps: rel_speed,
        kinetic_energy_j: ke,
        way_ned_mps: proj.vel_ned_mps - tgt_vel,
    })
}

/// Slab intersection of segment `a -> b` against axis-aligned box `[-half, +half]`.
/// Returns entry parameter `t in [0, 1]` on hit.
pub(crate) fn segment_aabb_intersect(a: DVec3, b: DVec3, half: DVec3) -> Option<f64> {
    let d = b - a;
    let mut t_min = 0.0_f64;
    let mut t_max = 1.0_f64;
    for axis in 0..3 {
        let (a_i, d_i, h_i) = (a[axis], d[axis], half[axis]);
        if d_i.abs() < 1e-12 {
            if a_i < -h_i || a_i > h_i {
                return None;
            }
        } else {
            let inv = 1.0 / d_i;
            let mut t1 = (-h_i - a_i) * inv;
            let mut t2 = (h_i - a_i) * inv;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            t_min = t_min.max(t1);
            t_max = t_max.min(t2);
            if t_min > t_max {
                return None;
            }
        }
    }
    Some(t_min)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SIM_DT_S;

    #[test]
    fn m61a1_drag_curve_peaks_transonically_and_decelerates_monotonically() {
        let spec = GunSpec::m61a1_f16c();
        assert_eq!(spec.capacity_rounds, 511);
        assert!(spec.cd_mach.eval(1.15) > spec.cd_mach.eval(0.6));
        assert!(spec.cd_mach.eval(1.15) > spec.cd_mach.eval(2.5));

        let mut p = Projectile {
            id: 1,
            shooter_id: 1,
            prev_pos_ned_m: DVec3::new(0.0, 0.0, -500.0),
            pos_ned_m: DVec3::new(0.0, 0.0, -500.0),
            vel_ned_mps: DVec3::new(1050.0, 0.0, 0.0),
            age_s: 0.0,
            tracer_remaining_s: 2.5,
            mass_kg: spec.projectile_mass_kg,
            area_m2: spec.ref_area_m2(),
            freshly_emitted: false,
        };
        let mut prev_vx = p.vel_ned_mps.x;
        for _ in 0..180 {
            heun_step_projectile(&spec, &mut p, DVec3::ZERO, SIM_DT_S);
            assert!(
                p.vel_ned_mps.x < prev_vx,
                "horizontal speed must decay monotonically"
            );
            prev_vx = p.vel_ned_mps.x;
        }
        // After 1.5 s, 20 mm M56 round has travelled ~1.0–1.35 km and dropped ~8.5–10.5 m (less than 11 m vacuum due to drag on vz).
        assert!(
            p.pos_ned_m.x > 950.0 && p.pos_ned_m.x < 1450.0,
            "x={}",
            p.pos_ned_m.x
        );
        assert!(
            p.pos_ned_m.z > -500.0 + 7.5 && p.pos_ned_m.z < -500.0 + 11.05,
            "gravity drop out of physical bounds: z={}",
            p.pos_ned_m.z
        );
    }

    #[test]
    fn heun_matches_exact_vacuum_parabola() {
        let spec = GunSpec::m61a1_f16c();
        let mut p = Projectile {
            id: 1,
            shooter_id: 1,
            prev_pos_ned_m: DVec3::ZERO,
            pos_ned_m: DVec3::ZERO,
            vel_ned_mps: DVec3::new(1000.0, 0.0, 0.0),
            age_s: 0.0,
            tracer_remaining_s: 0.0,
            mass_kg: spec.projectile_mass_kg,
            area_m2: spec.ref_area_m2(),
            freshly_emitted: false,
        };
        let steps = 240; // 2.0 s
        for _ in 0..steps {
            heun_step_projectile_with_mode(&spec, &mut p, DVec3::ZERO, SIM_DT_S, true);
        }
        let t = steps as f64 * SIM_DT_S;
        let expected_x = 1000.0 * t;
        let expected_z = 0.5 * GRAVITY_MPS2 * t * t;
        assert!((p.pos_ned_m.x - expected_x).abs() < 1e-6);
        assert!((p.pos_ned_m.z - expected_z).abs() < 1e-6);
    }

    #[test]
    fn firing_respects_511_drum_tracers_and_subtick_spacing() {
        let spec = GunSpec::m61a1_f16c();
        let mut gun = GunState::new(&spec, 42);
        let mut projs = Vec::new();
        let mut next_id = 1;
        let pose = BodyPose {
            id: 1,
            pos_ned_m: DVec3::new(0.0, 0.0, -2000.0),
            vel_ned_mps: DVec3::new(200.0, 0.0, 0.0),
            att: DQuat::IDENTITY,
            omega_body_rad_s: DVec3::ZERO,
        };
        // Hold trigger for 7 seconds (exceeds 511 rounds / 100 rps = 5.11 s + spin-up).
        for _ in 0..(7 * 120) {
            step_gun_fire(
                &spec,
                &mut gun,
                true,
                pose,
                pose,
                &mut next_id,
                &mut projs,
                SIM_DT_S,
            );
        }
        assert_eq!(gun.rounds_left, 0);
        assert_eq!(gun.rounds_fired, 511);
        assert_eq!(projs.len(), 511);
        let tracers = projs.iter().filter(|p| p.tracer_remaining_s > 0.0).count();
        assert_eq!(tracers, 103); // 0, 5, 10, ..., 510
    }

    #[test]
    fn swept_hit_distinguishes_wing_engine_and_miss() {
        let spec = GunSpec::m61a1_f16c();
        let vols = f16c_hit_volumes();
        let pose_start = BodyPose {
            id: 2,
            pos_ned_m: DVec3::new(500.0, 0.0, -2000.0),
            vel_ned_mps: DVec3::new(200.0, 0.0, 0.0),
            att: DQuat::IDENTITY,
            omega_body_rad_s: DVec3::ZERO,
        };
        let pose_end = BodyPose {
            pos_ned_m: pose_start.pos_ned_m + pose_start.vel_ned_mps * SIM_DT_S,
            ..pose_start
        };
        let tgt = HitTarget {
            id: 2,
            pose_start,
            pose_end,
            bounding_radius_m: 12.0,
            volumes: &vols,
        };

        // Round slicing through right wing (+Y = +2.75 m) at high speed (10 m in one tick).
        let wing_proj = Projectile {
            id: 10,
            shooter_id: 1,
            prev_pos_ned_m: DVec3::new(492.0, 2.8, -2000.0),
            pos_ned_m: DVec3::new(506.0, 2.8, -2000.0),
            vel_ned_mps: DVec3::new(1200.0, 0.0, 0.0),
            age_s: 0.4,
            tracer_remaining_s: 1.0,
            mass_kg: spec.projectile_mass_kg,
            area_m2: spec.ref_area_m2(),
            freshly_emitted: false,
        };
        let hit = sweep_projectile_vs_target(&wing_proj, &tgt).expect("wing hit");
        assert_eq!(hit.part, HitPart::WingRight);
        assert!(hit.kinetic_energy_j > 40_000.0);

        // Round striking rear engine nozzle from astern.
        let eng_proj = Projectile {
            id: 11,
            prev_pos_ned_m: DVec3::new(490.0, 0.0, -1999.95),
            pos_ned_m: DVec3::new(497.5, 0.0, -1999.95),
            ..wing_proj
        };
        let eng_hit = sweep_projectile_vs_target(&eng_proj, &tgt).expect("engine hit");
        assert_eq!(eng_hit.part, HitPart::Engine);

        // Round passing cleanly above the vertical fin.
        let miss_proj = Projectile {
            id: 12,
            prev_pos_ned_m: DVec3::new(490.0, 0.0, -2010.0),
            pos_ned_m: DVec3::new(510.0, 0.0, -2010.0),
            ..wing_proj
        };
        assert!(sweep_projectile_vs_target(&miss_proj, &tgt).is_none());
    }
}
