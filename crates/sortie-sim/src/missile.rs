//! Air-to-air missiles in flight, the AIM-9M's infrared seeker, and flares.
//! The AIM-120C's radar guidance is in [`crate::radar_missile`].
//!
//! Published data citations (USAF AIM-9M Fact Sheet / Raytheon public figures):
//! * Launch mass: 85.3 kg; diameter: 0.127 m (5 in); WDU-17/B warhead: 9.4 kg.
//! * All-aspect InSb IR seeker with ±40 deg uncaged gimbal limit, 2.5 deg caged IFOV cone.
//! * Maximum lateral maneuverability: ~35 G.
//! * Estimated parameters (`estimated = true` in [`MissileSpec`]):
//!   Mk 36 propellant mass (27.3 kg), burn time (5.2 s), average thrust (12.0 kN),
//!   Mach drag polar, induced-drag factor, PN navigation constant (N = 4.0),
//!   fuze arm delay (0.6 s), proximity trigger radius (9.0 m), and IR flare decay curve.

use std::f64::consts::PI;

use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};
use sortie_core::rng::SplitMix64;
use sortie_core::stores::MissileMake;

use crate::GRAVITY_MPS2;
use crate::atmosphere::AtmosphereSample;
use crate::clouds::Clouds;
use crate::echo::{Chaff, Echo};
use crate::radar_missile::RadarGuide;
use crate::table::Table1D;

/// Cockpit audio state of the AIM-9 seeker head.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SeekerTone {
    /// Missile mode not selected or zero missiles remaining.
    #[default]
    Silent,
    /// Low-pitched caged search growl (no lock).
    Growl,
    /// High-pitched steady lock tone (IR source tracked).
    Lock,
}

/// Static specification of an air-to-air missile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MissileSpec {
    /// Designation.
    pub name: String,
    /// Primary published citation.
    pub source: String,
    /// True if motor thrust curve / drag / IR thresholds are estimated.
    pub estimated: bool,
    /// Wet launch mass in kg.
    pub launch_mass_kg: f64,
    /// Dry burnout mass in kg (`estimated`).
    pub burnout_mass_kg: f64,
    /// Body diameter in metres.
    pub diameter_m: f64,
    /// Rocket motor burn time in seconds (`estimated`).
    pub burn_time_s: f64,
    /// Average motor thrust during burn in newtons (`estimated`).
    pub thrust_n: f64,
    /// Maximum flight time before self-destruct in seconds (`estimated`).
    pub max_flight_time_s: f64,
    /// Minimum useful speed in m/s before losing control (`estimated`).
    pub min_speed_mps: f64,
    /// Proportional navigation constant `N` (`estimated`).
    pub pn_gain: f64,
    /// Maximum structural lateral acceleration in G.
    pub max_g: f64,
    /// Caged acquisition cone half-angle in radians.
    pub caged_cone_rad: f64,
    /// Uncaged tracking gimbal half-angle limit in radians.
    pub gimbal_limit_rad: f64,
    /// Guidance start delay after rail launch in seconds (`estimated`).
    pub guidance_delay_s: f64,
    /// Proximity fuze arming delay in seconds (`estimated`).
    pub fuze_arm_delay_s: f64,
    /// Optical proximity fuze detonation radius in metres (`estimated`).
    pub fuze_radius_m: f64,
    /// Maximum blast damage radius in metres (`estimated`).
    pub blast_radius_m: f64,
    /// Zero-lift drag coefficient `C_D0(M)` (`estimated`).
    pub cd0_mach: Table1D,
}

impl MissileSpec {
    /// Standard USAF AIM-9M Sidewinder specification.
    pub fn aim9m() -> Self {
        Self {
            name: "AIM-9M Sidewinder".to_owned(),
            source: "USAF AIM-9 Sidewinder Fact Sheet (85.3 kg, 0.127 m, WDU-17/B 9.4 kg, ±40 deg gimbal)"
                .to_owned(),
            estimated: true,
            launch_mass_kg: 85.3,
            burnout_mass_kg: 58.0,
            diameter_m: 0.127,
            burn_time_s: 5.2,
            thrust_n: 12_000.0,
            max_flight_time_s: 28.0,
            min_speed_mps: 180.0,
            pn_gain: 4.0,
            max_g: 35.0,
            caged_cone_rad: 3.5f64.to_radians(), // slightly generous acquisition ring for gameplay feel
            gimbal_limit_rad: 40.0f64.to_radians(),
            guidance_delay_s: 0.25,
            fuze_arm_delay_s: 0.55,
            fuze_radius_m: 9.0,
            blast_radius_m: 18.0,
            cd0_mach: Table1D::new(vec![
                (0.0, 0.38),
                (0.80, 0.42),
                (1.05, 0.82),
                (1.25, 0.78),
                (1.80, 0.58),
                (2.50, 0.46),
                (3.50, 0.40),
            ]),
        }
    }

    /// AIM-120C. Mass, size and warhead are published; the rest is estimated.
    pub fn aim120c() -> Self {
        Self {
            name: "AIM-120C AMRAAM".to_owned(),
            source: "Published AIM-120C figures: 356 lb (161.5 kg), 7 in (0.178 m), 40 lb warhead"
                .to_owned(),
            estimated: true,
            launch_mass_kg: 161.5,
            burnout_mass_kg: 110.0,
            diameter_m: 0.178,
            burn_time_s: 8.0,
            thrust_n: 15_000.0,
            max_flight_time_s: 80.0,
            min_speed_mps: 250.0,
            pn_gain: 4.0,
            max_g: 30.0,
            // It has no use for a pilot's aim: the radar points it.
            caged_cone_rad: 0.0,
            gimbal_limit_rad: 70.0f64.to_radians(),
            guidance_delay_s: 0.5,
            fuze_arm_delay_s: 1.5,
            fuze_radius_m: 10.0,
            blast_radius_m: 22.0,
            cd0_mach: Table1D::new(vec![
                (0.0, 0.30),
                (0.80, 0.33),
                (1.05, 0.66),
                (1.25, 0.62),
                (1.80, 0.48),
                (2.50, 0.38),
                (3.50, 0.31),
                (4.50, 0.27),
            ]),
        }
    }

    /// R-73. Mass, size and warhead are published; the rest is estimated, from the
    /// AIM-9M by mass: a bigger motor, and vanes in its jet for tighter turns.
    pub fn r73() -> Self {
        Self {
            name: "R-73".to_owned(),
            source: "Export catalogue of the Russian FSVTS: 105 kg, 0.17 m. Rosoboronexport: 8 kg warhead"
                .to_owned(),
            launch_mass_kg: 105.0,
            burnout_mass_kg: 72.0,
            diameter_m: 0.170,
            burn_time_s: 5.5,
            thrust_n: 15_000.0,
            max_g: 40.0,
            gimbal_limit_rad: 45.0f64.to_radians(),
            ..Self::aim9m()
        }
    }

    /// Derby. Mass and size are published; the rest is estimated, from the
    /// AIM-120C by mass: a smaller motor, and so less reach.
    pub fn derby() -> Self {
        Self {
            name: "Derby".to_owned(),
            source:
                "Flight International: 118 kg, 3.6 m, 0.16 m. Airforce Technology: 23 kg warhead"
                    .to_owned(),
            launch_mass_kg: 118.0,
            burnout_mass_kg: 82.0,
            diameter_m: 0.160,
            burn_time_s: 6.5,
            thrust_n: 12_500.0,
            max_flight_time_s: 65.0,
            ..Self::aim120c()
        }
    }

    /// Mass `age_s` after launch, kg: the propellant burns evenly.
    #[inline]
    pub fn mass_kg(&self, age_s: f64) -> f64 {
        let burnt = (age_s / self.burn_time_s.max(0.1)).clamp(0.0, 1.0);
        self.launch_mass_kg - (self.launch_mass_kg - self.burnout_mass_kg) * burnt
    }

    /// Reference cross-sectional area in m^2.
    #[inline]
    pub fn ref_area_m2(&self) -> f64 {
        0.25 * PI * self.diameter_m * self.diameter_m
    }
}

/// Aircraft heat source visible to an IR seeker.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IrAircraftSource {
    /// Entity id.
    pub id: u32,
    /// Position in NED metres.
    pub pos_ned_m: DVec3,
    /// Velocity in NED m/s.
    pub vel_ned_mps: DVec3,
    /// Forward unit vector in NED (used for aspect calculation).
    pub forward_ned: DVec3,
    /// Afterburner stage `0.0..=1.0`.
    pub afterburner: f64,
    /// Core RPM fraction `0.0..=1.0`.
    pub rpm_frac: f64,
    /// True if alive and burning.
    pub alive: bool,
    /// How strongly it echoes the radar of a missile.
    pub echo: Echo,
}

impl IrAircraftSource {
    /// Effective IR intensity (`0.4..=3.2`) as seen from `viewer_pos_ned`.
    /// Tailpipe aspect (behind target) and afterburner dramatically increase signature.
    pub fn apparent_ir_strength(&self, viewer_pos_ned: DVec3) -> f64 {
        if !self.alive {
            return 0.0;
        }
        let to_viewer = viewer_pos_ned - self.pos_ned_m;
        let dist = to_viewer.length().max(1.0);
        let dir = to_viewer / dist;
        // rear_aspect = +1 directly behind nozzle, -1 dead head-on.
        let rear_aspect = (-dir.dot(self.forward_ned)).clamp(-1.0, 1.0);
        let aspect_gain = 0.45 + 0.55 * (rear_aspect * 0.5 + 0.5);
        let power_ir =
            0.35 + 0.65 * self.rpm_frac.clamp(0.0, 1.0) + 2.0 * self.afterburner.clamp(0.0, 1.0);
        power_ir * aspect_gain
    }

    /// Maximum IR lock acquisition range in metres for this aspect and power setting.
    pub fn lock_range_m(&self, viewer_pos_ned: DVec3) -> f64 {
        let strength = self.apparent_ir_strength(viewer_pos_ned);
        (3_600.0 * strength.sqrt()).clamp(1_200.0, 9_500.0)
    }
}

/// One burning MJU-7/B-style infrared countermeasure flare in flight.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flare {
    /// Unique deterministic id.
    pub id: u64,
    /// Dispensing aircraft id.
    pub owner_id: u32,
    /// Position in NED metres.
    pub pos_ned_m: DVec3,
    /// Velocity in NED m/s.
    pub vel_ned_mps: DVec3,
    /// Elapsed burn time in seconds.
    pub age_s: f64,
    /// Total burn duration in seconds.
    pub lifetime_s: f64,
}

impl Flare {
    /// Spawns a flare ejected downward and aft from `(pos_ned, vel_ned, att)`.
    pub fn dispense(
        id: u64,
        owner_id: u32,
        pos_ned_m: DVec3,
        vel_ned_mps: DVec3,
        att: DQuat,
        rng: &mut SplitMix64,
    ) -> Self {
        let jitter = DVec3::new(
            rng.range_f64(-2.0, 2.0),
            rng.range_f64(-6.0, 6.0),
            rng.range_f64(14.0, 22.0), // FRD +Z is downward ejection
        );
        let eject_ned = att * (DVec3::new(-8.0, 0.0, 0.0) + jitter);
        Self {
            id,
            owner_id,
            pos_ned_m: pos_ned_m + att * DVec3::new(-3.0, 0.0, 0.8),
            vel_ned_mps: vel_ned_mps + eject_ned,
            age_s: 0.0,
            lifetime_s: 4.2,
        }
    }

    /// Current IR intensity of the burning pyrotechnic flare (peaks quickly, decays smoothly).
    pub fn ir_strength(&self) -> f64 {
        if self.age_s >= self.lifetime_s {
            return 0.0;
        }
        let ramp = (self.age_s / 0.15).clamp(0.0, 1.0);
        let fade = (1.0 - (self.age_s / self.lifetime_s)).powf(0.7);
        2.6 * ramp * fade
    }
}

/// Advances all active flares by `dt_s` (high aerodynamic drag + gravity) and removes burnt-out ones.
pub fn step_flares<F, W>(flares: &mut Vec<Flare>, wind_ned_mps: &W, ground_height_m: &F, dt_s: f64)
where
    F: Fn(f64, f64) -> f64,
    W: Fn(DVec3) -> DVec3,
{
    let mut keep = 0usize;
    for i in 0..flares.len() {
        let mut fl = flares[i];
        let atmo = AtmosphereSample::at_altitude(-fl.pos_ned_m.z);
        let through_air = fl.vel_ned_mps - wind_ned_mps(fl.pos_ned_m);
        let speed = through_air.length();
        // Compact flare cartridge decelerates rapidly in the airstream (ballistic coeff ~22 kg/m^2, est.).
        let drag_acc = if speed > 0.1 {
            -through_air * (0.5 * atmo.density_kg_m3 * speed / 22.0)
        } else {
            DVec3::ZERO
        };
        fl.vel_ned_mps += (drag_acc + DVec3::new(0.0, 0.0, GRAVITY_MPS2)) * dt_s;
        fl.pos_ned_m += fl.vel_ned_mps * dt_s;
        fl.age_s += dt_s;
        let ground = ground_height_m(fl.pos_ned_m.y, -fl.pos_ned_m.x);
        if fl.age_s < fl.lifetime_s && (-fl.pos_ned_m.z) > ground {
            flares[keep] = fl;
            keep += 1;
        }
    }
    flares.truncate(keep);
}

/// Launch zone of a missile: from how far it reaches the target.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Dlz {
    /// If the target flies on as it does now, metres.
    pub r_max_m: f64,
    /// If the target turns and runs, metres.
    pub r_ne_m: f64,
    /// Any closer is too close, metres.
    pub r_min_m: f64,
}

/// Computes an approximate AIM-9M Dynamic Launch Zone from shooter altitude, speed and closure.
pub fn compute_dlz(altitude_m: f64, shooter_tas_mps: f64, closure_mps: f64) -> Dlz {
    let atmo = AtmosphereSample::at_altitude(altitude_m);
    let alt_boost = (1.0 / atmo.density_ratio().clamp(0.25, 1.0)).powf(0.35);
    let speed_boost = (shooter_tas_mps / 250.0).clamp(0.65, 1.6);
    let closure_factor = (1.0 + closure_mps / 500.0).clamp(0.45, 1.75);
    let r_max_m = (7_500.0 * alt_boost * speed_boost * closure_factor).clamp(2_500.0, 16_000.0);
    let r_ne_m = (r_max_m * 0.48).clamp(1_200.0, r_max_m * 0.65);
    Dlz {
        r_max_m,
        r_ne_m,
        r_min_m: 450.0,
    }
}

/// Result of evaluating the aircraft's rail-mounted AIM-9 seeker head.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SeekerStatus {
    /// Audio tone to play in the cockpit.
    pub tone: SeekerTone,
    /// Locked aircraft entity id (if locked onto an aircraft).
    pub locked_target_id: Option<u32>,
    /// Seeker azimuth offset from nose in body FRD radians (`+` right).
    pub seeker_az_rad: f64,
    /// Seeker elevation offset from nose in body FRD radians (`+` up).
    pub seeker_el_rad: f64,
    /// True if locked and inside launch parameters.
    pub in_shoot_zone: bool,
    /// Computed DLZ for the locked/designated target.
    pub dlz: Dlz,
}

/// Evaluates the rail-mounted AIM-9 seeker against real aircraft (and optionally
/// uncages onto `designated_id` within gimbal limits) that neither ground nor
/// cloud hides.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_seeker<F>(
    spec: &MissileSpec,
    own_id: u32,
    own_pos_ned: DVec3,
    own_vel_ned: DVec3,
    own_att: DQuat,
    designated_id: Option<u32>,
    targets: &[IrAircraftSource],
    master_arm: bool,
    missiles_left: u8,
    clouds: &Clouds,
    ground_height_m: &F,
) -> SeekerStatus
where
    F: Fn(f64, f64) -> f64,
{
    if missiles_left == 0 {
        return SeekerStatus::default();
    }
    let att_inv = own_att.conjugate();
    let own_tas = own_vel_ned.length();
    let own_alt = -own_pos_ned.z;

    let mut best: Option<(f64, &IrAircraftSource, f64, f64, f64)> = None;
    for t in targets {
        if !t.alive || t.id == own_id {
            continue;
        }
        let rel = t.pos_ned_m - own_pos_ned;
        let range = rel.length();
        let max_ir_range = t.lock_range_m(own_pos_ned);
        if range < 100.0 || range > max_ir_range {
            continue;
        }
        let rel_body = att_inv * rel;
        if rel_body.x <= 0.0 {
            continue;
        }
        let off_bore = (rel_body.x / range).clamp(-1.0, 1.0).acos();
        // Radar-slaved uncaging allows locking the designated target up to ±30 deg;
        // otherwise require target inside the caged acquisition cone (3.5 deg).
        let max_cone = if designated_id == Some(t.id) {
            spec.gimbal_limit_rad * 0.75
        } else {
            spec.caged_cone_rad
        };
        if off_bore > max_cone {
            continue;
        }
        if !clouds.let_see(own_pos_ned, t.pos_ned_m, ground_height_m) {
            continue;
        }
        let az = rel_body.y.atan2(rel_body.x);
        let el = (-rel_body.z).atan2(rel_body.x.hypot(rel_body.y).max(1e-6));
        let score = t.apparent_ir_strength(own_pos_ned) / (range * 1e-3).powi(2);
        if best.is_none_or(|(bs, ..)| score > bs) {
            best = Some((score, t, az, el, range));
        }
    }

    if let Some((_, tgt, az, el, range)) = best {
        let los = (tgt.pos_ned_m - own_pos_ned) / range;
        let closure = -(tgt.vel_ned_mps - own_vel_ned).dot(los);
        let dlz = compute_dlz(own_alt, own_tas, closure);
        let in_shoot_zone = master_arm && range >= dlz.r_min_m && range <= dlz.r_max_m;
        SeekerStatus {
            tone: SeekerTone::Lock,
            locked_target_id: Some(tgt.id),
            seeker_az_rad: az,
            seeker_el_rad: el,
            in_shoot_zone,
            dlz,
        }
    } else {
        // Still compute DLZ if a radar-designated target exists.
        let dlz = designated_id
            .and_then(|id| targets.iter().find(|t| t.id == id && t.alive))
            .map(|tgt| {
                let rel = tgt.pos_ned_m - own_pos_ned;
                let range = rel.length().max(1.0);
                let closure = -(tgt.vel_ned_mps - own_vel_ned).dot(rel / range);
                compute_dlz(own_alt, own_tas, closure)
            })
            .unwrap_or_default();
        SeekerStatus {
            tone: SeekerTone::Growl,
            locked_target_id: None,
            seeker_az_rad: 0.0,
            seeker_el_rad: 0.0,
            in_shoot_zone: false,
            dlz,
        }
    }
}

/// What a missile in flight follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissileTrack {
    /// Tracking aircraft entity id.
    Aircraft(u32),
    /// Seduced onto a burning flare decoy id.
    Flare(u64),
    /// Lost lock (flying ballistic).
    Lost,
}

/// One missile in flight.
#[derive(Debug, Clone)]
pub struct ActiveMissile {
    /// Unique missile id.
    pub id: u64,
    /// Launching aircraft entity id.
    pub shooter_id: u32,
    /// Whose it is, which says how it flies.
    pub make: MissileMake,
    /// What it follows.
    pub track: MissileTrack,
    /// Radar guidance of an AIM-120C; an AIM-9 has none.
    pub radar: Option<RadarGuide>,
    /// Previous tick position in NED metres.
    pub prev_pos_ned_m: DVec3,
    /// Current position in NED metres.
    pub pos_ned_m: DVec3,
    /// Current velocity in NED m/s.
    pub vel_ned_mps: DVec3,
    /// Previous unit line-of-sight vector (for LOS rotation rate computation).
    prev_los_unit: Option<DVec3>,
    /// Flight age in seconds.
    pub age_s: f64,
    /// True while rocket motor is burning (drives smoke trail + flame).
    pub motor_burning: bool,
    /// Deterministic flare-seduction RNG.
    rng: SplitMix64,
    /// Accumulated time between flare seduction checks.
    decoy_check_accum_s: f64,
}

impl ActiveMissile {
    /// Launches a new AIM-9 from a rail `rail_right_m` to the right of the
    /// middle of the jet; to the left if negative.
    #[allow(clippy::too_many_arguments)]
    pub fn launch(
        id: u64,
        shooter_id: u32,
        target_id: Option<u32>,
        shooter_pos_ned: DVec3,
        shooter_vel_ned: DVec3,
        shooter_att: DQuat,
        rail_right_m: f64,
        seed: u64,
    ) -> Self {
        let rail_body = DVec3::new(-0.5, rail_right_m, 0.25);
        let pos = shooter_pos_ned + shooter_att * rail_body;
        let rail_kick = shooter_att * DVec3::new(18.0, 0.0, 1.5);
        Self {
            id,
            shooter_id,
            make: MissileMake::default(),
            track: target_id.map_or(MissileTrack::Lost, MissileTrack::Aircraft),
            radar: None,
            prev_pos_ned_m: pos,
            pos_ned_m: pos,
            vel_ned_mps: shooter_vel_ned + rail_kick,
            prev_los_unit: None,
            age_s: 0.0,
            motor_burning: true,
            rng: SplitMix64::new(seed),
            decoy_check_accum_s: 0.0,
        }
    }

    /// Launches an AIM-120C at `target` from `at_body_m` on the jet.
    pub fn launch_radar(
        id: u64,
        shooter_id: u32,
        target: &IrAircraftSource,
        at_body_m: DVec3,
        (pos_ned, vel_ned, att): (DVec3, DVec3, DQuat),
    ) -> Self {
        let pos = pos_ned + att * at_body_m;
        // Off the rail and a little down, clear of the wing.
        let kick = att * DVec3::new(15.0, 0.0, 3.0);
        let mut m = Self::launch(id, shooter_id, Some(target.id), pos, vel_ned, att, 0.0, id);
        m.pos_ned_m = pos;
        m.prev_pos_ned_m = pos;
        m.vel_ned_mps = vel_ned + kick;
        m.radar = Some(RadarGuide::new(target));
        m
    }

    /// Launches a ship's missile at `target` from this place, NED metres.
    pub fn launch_from_ship(
        shooter_id: u32,
        target: &IrAircraftSource,
        pos_ned_m: DVec3,
        vel_ned_mps: DVec3,
    ) -> Self {
        Self {
            id: 0,
            shooter_id,
            make: MissileMake::default(),
            track: MissileTrack::Aircraft(target.id),
            radar: Some(RadarGuide::from_ship(target)),
            prev_pos_ned_m: pos_ned_m,
            pos_ned_m,
            vel_ned_mps,
            prev_los_unit: None,
            age_s: 0.0,
            motor_burning: true,
            rng: SplitMix64::new(0),
            decoy_check_accum_s: 0.0,
        }
    }

    /// The same missile of another make.
    pub fn of(mut self, make: MissileMake) -> Self {
        self.make = make;
        self
    }

    /// The same missile with a number, and luck of its own.
    pub fn numbered(mut self, id: u64, seed: u64) -> Self {
        self.id = id;
        self.rng = SplitMix64::new(seed);
        self
    }

    /// Its own radar is on and follows this aircraft, which can hear it.
    pub fn is_heard_by(&self, aircraft_id: u32) -> bool {
        self.track == MissileTrack::Aircraft(aircraft_id) && self.radar.is_some_and(|g| g.active)
    }
}

/// Terminal event emitted when a missile detonates or expires.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MissileDetonation {
    /// Missile id.
    pub missile_id: u64,
    /// Launching aircraft id.
    pub shooter_id: u32,
    /// Detonation world position in NED metres.
    pub pos_ned_m: DVec3,
    /// Reach of its blast in metres.
    pub blast_radius_m: f64,
    /// Struck aircraft id and closest distance in metres (`None` = terrain/self-destruct miss).
    pub hit_target: Option<(u32, f64)>,
}

/// What the missiles in the air can meet and see.
#[derive(Debug, Clone, Copy)]
pub struct MissileScene<'a> {
    /// AIM-9M.
    pub aim9: &'a MissileSpec,
    /// AIM-120C.
    pub aim120: &'a MissileSpec,
    /// R-73 and Derby.
    pub indian: &'a [MissileSpec; 2],
    /// What a warship fires.
    pub ship: &'a MissileSpec,
    /// Every aircraft.
    pub targets: &'a [IrAircraftSource],
    /// Burning flares.
    pub flares: &'a [Flare],
    /// Clouds of chaff.
    pub chaff: &'a [Chaff],
    /// Shooter and target of each pair in which the shooter's radar sees the
    /// target.
    pub links: &'a [(u32, u32)],
    /// What hides a target or a flare from an AIM-9.
    pub clouds: &'a Clouds,
}

/// Advances all missiles by `dt_s`, applying rocket thrust, Mach +
/// induced drag, flare decoy checks, 3D proportional navigation, and swept CPA
/// proximity-fuze detonation.
pub fn step_missiles<F, W>(
    scene: &MissileScene<'_>,
    missiles: &mut Vec<ActiveMissile>,
    wind_ned_mps: &W,
    ground_height_m: &F,
    dt_s: f64,
) -> Vec<MissileDetonation>
where
    F: Fn(f64, f64) -> f64,
    W: Fn(DVec3) -> DVec3,
{
    let (targets, flares) = (scene.targets, scene.flares);
    let mut detonations = Vec::new();
    let mut keep = 0usize;

    for i in 0..missiles.len() {
        let mut m = missiles[i].clone();
        let spec = match m.radar {
            Some(g) if g.needs_light => scene.ship,
            radar => match (m.make, radar.is_some()) {
                (MissileMake::American, false) => scene.aim9,
                (MissileMake::American, true) => scene.aim120,
                (MissileMake::Indian, radar) => &scene.indian[usize::from(radar)],
            },
        };
        let area = spec.ref_area_m2();
        m.prev_pos_ned_m = m.pos_ned_m;
        m.age_s += dt_s;
        m.motor_burning = m.age_s <= spec.burn_time_s;

        let mass = spec.mass_kg(m.age_s);

        let speed = m.vel_ned_mps.length().max(1.0);
        let fwd = m.vel_ned_mps / speed;
        let atmo = AtmosphereSample::at_altitude(-m.pos_ned_m.z);
        let through_air = m.vel_ned_mps - wind_ned_mps(m.pos_ned_m);
        let airspeed = through_air.length().max(1.0);
        let mach = atmo.mach(airspeed);
        let qbar = atmo.dynamic_pressure_pa(airspeed);

        // 1. Check flare seduction periodically (10 Hz) when tracking an aircraft.
        m.decoy_check_accum_s += dt_s;
        if let MissileTrack::Aircraft(tid) = m.track
            && m.radar.is_none()
            && m.decoy_check_accum_s >= 0.10
        {
            m.decoy_check_accum_s -= 0.10;
            if let Some(tgt) = targets.iter().find(|t| t.id == tid && t.alive) {
                let tgt_rel = tgt.pos_ned_m - m.pos_ned_m;
                let tgt_dist = tgt_rel.length().max(1.0);
                let tgt_ir = tgt.apparent_ir_strength(m.pos_ned_m) / (tgt_dist * tgt_dist);
                for fl in flares {
                    let fl_rel = fl.pos_ned_m - m.pos_ned_m;
                    let fl_dist = fl_rel.length().max(1.0);
                    let fl_dir = fl_rel / fl_dist;
                    let off_bore = fwd.dot(fl_dir).clamp(-1.0, 1.0).acos();
                    // Flare must lie within seeker's tracking FOV (~14 deg), range, and terrain LOS.
                    if off_bore < 14.0f64.to_radians()
                        && fl_dist < 4_500.0
                        && scene
                            .clouds
                            .let_see(m.pos_ned_m, fl.pos_ned_m, ground_height_m)
                    {
                        let fl_ir = fl.ir_strength() / (fl_dist * fl_dist);
                        let ratio = fl_ir / (fl_ir + tgt_ir).max(1e-18);
                        // High-IR flare vs non-AB jet -> high decoy probability per check.
                        let p_decoy = (ratio * 0.55).clamp(0.0, 0.72);
                        if m.rng.next_f64() < p_decoy {
                            m.track = MissileTrack::Flare(fl.id);
                            m.prev_los_unit = None;
                            break;
                        }
                    }
                }
            }
        }

        // 2. Resolve tracked target position & velocity, enforcing IR range, terrain LOS & gimbal limits.
        let tracked_kinematics: Option<(DVec3, DVec3)> = match m.track {
            MissileTrack::Aircraft(tid) if m.radar.is_some() => {
                let target = targets.iter().find(|t| t.id == tid && t.alive);
                let linked = scene.links.contains(&(m.shooter_id, tid));
                // Chaff gets a chance ten times a second, as flares do.
                let mut luck = None;
                if m.decoy_check_accum_s >= 0.10 {
                    m.decoy_check_accum_s -= 0.10;
                    luck = Some(&mut m.rng);
                }
                m.radar.as_mut().and_then(|g| {
                    let decoys = (scene.chaff, luck);
                    g.look(m.pos_ned_m, target, linked, decoys, ground_height_m, dt_s)
                        .then_some((g.believed_pos_ned_m, g.believed_vel_ned_mps))
                })
            }
            MissileTrack::Aircraft(tid) => targets
                .iter()
                .find(|t| t.id == tid && t.alive)
                .filter(|t| {
                    let d = (t.pos_ned_m - m.pos_ned_m).length();
                    let max_track = t.lock_range_m(m.pos_ned_m) * 1.15;
                    d <= max_track
                        && scene
                            .clouds
                            .let_see(m.pos_ned_m, t.pos_ned_m, ground_height_m)
                })
                .map(|t| (t.pos_ned_m, t.vel_ned_mps)),
            MissileTrack::Flare(fid) => flares
                .iter()
                .find(|f| f.id == fid && f.ir_strength() > 0.1)
                .filter(|f| {
                    (f.pos_ned_m - m.pos_ned_m).length() <= 5_000.0
                        && scene
                            .clouds
                            .let_see(m.pos_ned_m, f.pos_ned_m, ground_height_m)
                })
                .map(|f| (f.pos_ned_m, f.vel_ned_mps)),
            MissileTrack::Lost => None,
        };

        let mut lat_accel = DVec3::ZERO;
        if let Some((t_pos, t_vel)) = tracked_kinematics {
            let rel = t_pos - m.pos_ned_m;
            let dist = rel.length().max(1.0);
            let los = rel / dist;
            let off_bore = fwd.dot(los).clamp(-1.0, 1.0).acos();
            if off_bore > spec.gimbal_limit_rad {
                m.track = MissileTrack::Lost;
                m.prev_los_unit = None;
            } else if m.age_s >= spec.guidance_delay_s {
                if let Some(prev_los) = m.prev_los_unit {
                    // 3D True Proportional Navigation: a_cmd = N * V_c * (omega_los x los).
                    let omega_los = prev_los.cross(los) / dt_s.max(1e-5);
                    let closing_speed = (-(t_vel - m.vel_ned_mps).dot(los)).max(speed * 0.5);
                    let mut a_pn = spec.pn_gain * closing_speed * omega_los.cross(los);
                    // Gravity bias (counteract downward +Z gravity perpendicular to flight path).
                    let g_ned = DVec3::new(0.0, 0.0, GRAVITY_MPS2);
                    a_pn -= g_ned - fwd * g_ned.dot(fwd);
                    // Project perpendicular to velocity vector so guidance only turns, never adds free thrust.
                    a_pn -= fwd * a_pn.dot(fwd);
                    // Available aero lateral G scales with dynamic pressure.
                    let q_scale = (qbar / 35_000.0).clamp(0.08, 1.0);
                    let max_lat = spec.max_g * GRAVITY_MPS2 * q_scale;
                    let mag = a_pn.length();
                    if mag > max_lat {
                        a_pn *= max_lat / mag;
                    }
                    lat_accel = a_pn;
                }
                m.prev_los_unit = Some(los);
            }
        } else {
            m.track = MissileTrack::Lost;
            m.prev_los_unit = None;
        }

        // 3. Thrust, zero-lift drag and induced maneuver drag.
        let thrust_acc = if m.motor_burning {
            fwd * (spec.thrust_n / mass)
        } else {
            DVec3::ZERO
        };
        let cd0 = spec.cd0_mach.eval(mach);
        let lat_g = lat_accel.length() / GRAVITY_MPS2;
        let cd_ind = 0.0018 * lat_g * lat_g;
        let drag_acc = -through_air / airspeed * (qbar * area * (cd0 + cd_ind) / mass);
        let total_acc = thrust_acc + drag_acc + lat_accel + DVec3::new(0.0, 0.0, GRAVITY_MPS2);

        m.vel_ned_mps += total_acc * dt_s;
        m.pos_ned_m += m.vel_ned_mps * dt_s;

        // 4. Swept proximity-fuze check against every live aircraft (except shooter).
        let mut detonated = false;
        if m.age_s >= spec.fuze_arm_delay_s {
            let mut closest: Option<(u32, f64, DVec3)> = None;
            for tgt in targets {
                if !tgt.alive || tgt.id == m.shooter_id {
                    continue;
                }
                // Relative swept segment over this tick.
                let t_prev = tgt.pos_ned_m - tgt.vel_ned_mps * dt_s;
                let a = m.prev_pos_ned_m - t_prev;
                let b = m.pos_ned_m - tgt.pos_ned_m;
                let (cpa_t, cpa_dist) = segment_closest_to_origin(a, b);
                if cpa_dist <= spec.fuze_radius_m && closest.is_none_or(|(_, bd, _)| cpa_dist < bd)
                {
                    let det_pos = m.prev_pos_ned_m.lerp(m.pos_ned_m, cpa_t);
                    closest = Some((tgt.id, cpa_dist, det_pos));
                }
            }
            if let Some((tid, dist, det_pos)) = closest {
                detonations.push(MissileDetonation {
                    missile_id: m.id,
                    shooter_id: m.shooter_id,
                    pos_ned_m: det_pos,
                    blast_radius_m: spec.blast_radius_m,
                    hit_target: Some((tid, dist)),
                });
                detonated = true;
            }
        }
        if detonated {
            continue;
        }

        // 5. Terrain impact or energy/lifetime expiry.
        let ground = ground_height_m(m.pos_ned_m.y, -m.pos_ned_m.x);
        let alt = -m.pos_ned_m.z;
        let hit_ground = alt <= ground;
        let expired = m.age_s >= spec.max_flight_time_s
            || (!m.motor_burning && m.vel_ned_mps.length() < spec.min_speed_mps);
        if hit_ground || expired {
            detonations.push(MissileDetonation {
                missile_id: m.id,
                shooter_id: m.shooter_id,
                pos_ned_m: m.pos_ned_m,
                blast_radius_m: spec.blast_radius_m,
                hit_target: None,
            });
            continue;
        }

        missiles[keep] = m;
        keep += 1;
    }
    missiles.truncate(keep);
    detonations
}

/// Closest point on segment `a -> b` to the origin: returns `(t in [0, 1], distance)`.
fn segment_closest_to_origin(a: DVec3, b: DVec3) -> (f64, f64) {
    let ab = b - a;
    let len_sq = ab.length_squared();
    if len_sq < 1e-12 {
        return (0.0, a.length());
    }
    let t = (-a.dot(ab) / len_sq).clamp(0.0, 1.0);
    let p = a + ab * t;
    (t, p.length())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn still(_: DVec3) -> DVec3 {
        DVec3::ZERO
    }

    use crate::SIM_DT_S;

    fn scene<'a>(
        aim9: &'a MissileSpec,
        indian: &'a [MissileSpec; 2],
        targets: &'a [IrAircraftSource],
        flares: &'a [Flare],
        clouds: &'a Clouds,
    ) -> MissileScene<'a> {
        MissileScene {
            aim9,
            aim120: aim9,
            indian,
            ship: aim9,
            targets,
            flares,
            chaff: &[],
            links: &[],
            clouds,
        }
    }

    #[test]
    fn seeker_locks_in_cone_and_rejects_outside_cone() {
        let spec = MissileSpec::aim9m();
        let own_pos = DVec3::new(0.0, 0.0, -3000.0);
        let own_vel = DVec3::new(250.0, 0.0, 0.0);
        let own_att = DQuat::IDENTITY;

        // Target dead ahead at 2.5 km in afterburner: strong lock.
        let tgt_ahead = IrAircraftSource {
            id: 2,
            pos_ned_m: DVec3::new(2500.0, 0.0, -3000.0),
            vel_ned_mps: DVec3::new(220.0, 0.0, 0.0),
            forward_ned: DVec3::X,
            afterburner: 1.0,
            rpm_frac: 1.0,
            alive: true,
            echo: Echo::default(),
        };
        let flat = |_: f64, _: f64| 0.0;
        let st = evaluate_seeker(
            &spec,
            1,
            own_pos,
            own_vel,
            own_att,
            None,
            &[tgt_ahead],
            true,
            2,
            &Clouds::default(),
            &flat,
        );
        assert_eq!(st.tone, SeekerTone::Lock);
        assert_eq!(st.locked_target_id, Some(2));
        assert!(st.in_shoot_zone);

        // Target behind a 4,000 m mountain ridge: seeker cannot acquire.
        let ridge = |_rx: f64, rz: f64| {
            let north = -rz;
            if (800.0..=1400.0).contains(&north) {
                4_000.0
            } else {
                0.0
            }
        };
        let st_blocked = evaluate_seeker(
            &spec,
            1,
            own_pos,
            own_vel,
            own_att,
            Some(2),
            &[tgt_ahead],
            true,
            2,
            &Clouds::default(),
            &ridge,
        );
        assert_eq!(st_blocked.locked_target_id, None);
        assert_eq!(st_blocked.tone, SeekerTone::Growl);

        // Target 20 deg off boresight without radar designation: caged growl only.
        let tgt_off = IrAircraftSource {
            pos_ned_m: DVec3::new(2000.0, 900.0, -3000.0),
            ..tgt_ahead
        };
        let st_off = evaluate_seeker(
            &spec,
            1,
            own_pos,
            own_vel,
            own_att,
            None,
            &[tgt_off],
            true,
            2,
            &Clouds::default(),
            &flat,
        );
        assert_eq!(st_off.tone, SeekerTone::Growl);
        assert_eq!(st_off.locked_target_id, None);
    }

    #[test]
    fn aim9_hits_maneuvering_target_with_pn_and_proximity_fuse() {
        let spec = MissileSpec::aim9m();
        let mut tgt = IrAircraftSource {
            id: 2,
            pos_ned_m: DVec3::new(2200.0, 150.0, -3500.0),
            vel_ned_mps: DVec3::new(230.0, 20.0, 0.0),
            forward_ned: DVec3::X,
            afterburner: 0.8,
            rpm_frac: 1.0,
            alive: true,
            echo: Echo::default(),
        };
        let mut missiles = vec![ActiveMissile::launch(
            1,
            1,
            Some(2),
            DVec3::new(0.0, 0.0, -3500.0),
            DVec3::new(260.0, 0.0, 0.0),
            DQuat::IDENTITY,
            1.0,
            7,
        )];
        let ground = |_: f64, _: f64| 0.0;
        let mut hit = None;
        let mut peak_speed = 0.0_f64;

        for step in 0..(12 * 120) {
            // Target pulls a steady 4 G turn to the right.
            let t = step as f64 * SIM_DT_S;
            let turn_acc = DVec3::new(0.0, 38.0 * (t * 0.4).cos(), -10.0);
            tgt.vel_ned_mps += turn_acc * SIM_DT_S;
            tgt.vel_ned_mps = tgt.vel_ned_mps.normalize() * 235.0;
            tgt.pos_ned_m += tgt.vel_ned_mps * SIM_DT_S;
            tgt.forward_ned = tgt.vel_ned_mps.normalize();

            if let Some(m) = missiles.first() {
                peak_speed = peak_speed.max(m.vel_ned_mps.length());
            }
            let dets = step_missiles(
                &scene(
                    &spec,
                    &[MissileSpec::r73(), MissileSpec::derby()],
                    &[tgt],
                    &[],
                    &Clouds::default(),
                ),
                &mut missiles,
                &still,
                &ground,
                SIM_DT_S,
            );
            if let Some(d) = dets.into_iter().next() {
                hit = d.hit_target;
                break;
            }
        }
        assert!(
            peak_speed > 650.0,
            "expected Mach 2+ boost, got {peak_speed}"
        );
        let (tid, dist) = hit.expect("AIM-9 should intercept maneuvering target");
        assert_eq!(tid, 2);
        assert!(dist <= spec.fuze_radius_m);
    }

    #[test]
    fn aim9_misses_out_of_gimbal_and_extreme_range_target() {
        let spec = MissileSpec::aim9m();
        let ground = |_: f64, _: f64| 0.0;

        // Target 70 deg off boresight (outside ±40 deg gimbal) -> loses lock and misses.
        let tgt_gimbal = IrAircraftSource {
            id: 2,
            pos_ned_m: DVec3::new(400.0, 1400.0, -3000.0),
            vel_ned_mps: DVec3::new(0.0, 240.0, 0.0),
            forward_ned: DVec3::Y,
            afterburner: 1.0,
            rpm_frac: 1.0,
            alive: true,
            echo: Echo::default(),
        };
        let mut missiles = vec![ActiveMissile::launch(
            1,
            1,
            Some(2),
            DVec3::new(0.0, 0.0, -3000.0),
            DVec3::new(250.0, 0.0, 0.0),
            DQuat::IDENTITY,
            1.0,
            11,
        )];
        let mut hit = None;
        for _ in 0..(30 * 120) {
            let dets = step_missiles(
                &scene(
                    &spec,
                    &[MissileSpec::r73(), MissileSpec::derby()],
                    &[tgt_gimbal],
                    &[],
                    &Clouds::default(),
                ),
                &mut missiles,
                &still,
                &ground,
                SIM_DT_S,
            );
            for d in dets {
                if d.hit_target.is_some() {
                    hit = d.hit_target;
                }
            }
            if missiles.is_empty() {
                break;
            }
        }
        assert!(hit.is_none(), "out-of-gimbal launch should miss");
    }

    #[test]
    fn flares_decoy_incoming_aim9_when_defender_cuts_ab_and_breaks() {
        let spec = MissileSpec::aim9m();
        let ground = |_: f64, _: f64| 0.0;
        let mut rng = SplitMix64::new(99);
        let mut tgt = IrAircraftSource {
            id: 2,
            pos_ned_m: DVec3::new(1900.0, 0.0, -3500.0),
            vel_ned_mps: DVec3::new(230.0, 0.0, 0.0),
            forward_ned: DVec3::X,
            afterburner: 0.0, // Defender throttled back out of afterburner
            rpm_frac: 0.75,
            alive: true,
            echo: Echo::default(),
        };
        let mut missiles = vec![ActiveMissile::launch(
            1,
            1,
            Some(2),
            DVec3::new(0.0, 0.0, -3500.0),
            DVec3::new(250.0, 0.0, 0.0),
            DQuat::IDENTITY,
            1.0,
            1234,
        )];
        let mut flares = Vec::new();
        let mut next_flare_id = 1u64;
        let mut seduced = false;
        let mut hit_aircraft = false;

        for step in 0..(12 * 120) {
            // Defender pops a flare every 0.35 s while breaking hard left (6 G).
            if step % 42 == 10 && flares.len() < 12 {
                flares.push(Flare::dispense(
                    next_flare_id,
                    2,
                    tgt.pos_ned_m,
                    tgt.vel_ned_mps,
                    DQuat::IDENTITY,
                    &mut rng,
                ));
                next_flare_id += 1;
            }
            tgt.vel_ned_mps += DVec3::new(0.0, -58.0, -18.0) * SIM_DT_S;
            tgt.vel_ned_mps = tgt.vel_ned_mps.normalize() * 230.0;
            tgt.pos_ned_m += tgt.vel_ned_mps * SIM_DT_S;
            tgt.forward_ned = tgt.vel_ned_mps.normalize();

            step_flares(&mut flares, &still, &ground, SIM_DT_S);
            let dets = step_missiles(
                &scene(
                    &spec,
                    &[MissileSpec::r73(), MissileSpec::derby()],
                    &[tgt],
                    &flares,
                    &Clouds::default(),
                ),
                &mut missiles,
                &still,
                &ground,
                SIM_DT_S,
            );
            if let Some(m) = missiles.first()
                && matches!(m.track, MissileTrack::Flare(_))
            {
                seduced = true;
            }
            for d in dets {
                if d.hit_target.is_some() {
                    hit_aircraft = true;
                }
            }
            if missiles.is_empty() {
                break;
            }
        }
        assert!(seduced, "expected flares to seduce AIM-9 seeker");
        assert!(
            !hit_aircraft,
            "decoyed AIM-9 should miss the defending aircraft"
        );
    }
}
