//! Modern low-bypass afterburning turbofan jet propulsion model.

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::aero::SurfaceShares;
use crate::atmosphere::AtmosphereSample;
use crate::systems::StartSpec;
use crate::table::Table1D;

/// Core speed that the air alone keeps up in a dead engine at Mach 1, the most
/// it ever gives, and the Mach number at which it begins to (estimated).
const WINDMILL_N2: f64 = 0.35;
const WINDMILL_FROM_MACH: f64 = 0.1;
/// Below this core speed there is too little air for any flame.
const NO_FLAME_N2: f64 = 0.05;
/// A failed start hangs at this core speed and gas temperature (estimated).
const HUNG_N2: f64 = 0.16;
const HUNG_EGT_C: f64 = 820.0;
/// Extra gas temperature while an engine runs up (estimated).
const RUN_UP_EGT_C: f64 = 240.0;
/// A dead engine coasts down with this time constant (estimated).
const COAST_S: f64 = 6.0;

/// Static specification of one turbofan engine installation (or summed
/// twin-engine powerplant).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineSpec {
    /// Engine designation (e.g. `"General Electric F110-GE-129"`).
    pub name: String,
    /// Published data source citation.
    pub source: String,
    /// Number of engines (`1` for F-16C, `2` for F-15C / F/A-18C).
    pub count: u8,
    /// Where the engines of a twin push; `None` for a jet with one or more than two.
    #[serde(default)]
    pub pair: Option<PairSpec>,
    /// Lateral thrust-line offsets in body FRD `+Y` (right) metres for aircraft with
    /// more than two engines (empty for 1- or 2-engine jets).
    #[serde(default)]
    pub arms_m: Vec<f64>,
    /// Total sea-level static idle thrust in newtons (all engines combined).
    pub idle_thrust_sl_n: f64,
    /// Total sea-level static military (100% dry) thrust in newtons.
    pub mil_thrust_sl_n: f64,
    /// Total sea-level static maximum afterburner thrust in newtons.
    pub ab_thrust_sl_n: f64,
    /// Throttle position `[0..1]` at the military-power detent (above = AB);
    /// 1 for an engine without afterburner.
    pub mil_detent: f64,
    /// Core N2 idle fraction (e.g. `0.58`).
    pub n2_idle: f64,
    /// Core spool-up time constant below 75% N2, in seconds.
    pub spool_up_low_s: f64,
    /// Core spool-up time constant above 75% N2, in seconds.
    pub spool_up_high_s: f64,
    /// Core spool-down time constant in seconds.
    pub spool_down_s: f64,
    /// Afterburner light-off / modulation time constant in seconds.
    pub ab_lag_s: f64,
    /// Sea-level dry thrust-specific fuel consumption in `kg/(N·s)`.
    pub tsfc_mil_kg_per_ns: f64,
    /// Sea-level afterburner incremental TSFC in `kg/(N·s)`.
    pub tsfc_ab_kg_per_ns: f64,
    /// Minimum idle fuel flow in `kg/s`.
    pub idle_fuel_flow_kg_s: f64,
    /// Angular momentum of the rotors at full speed, kg·m²/s; zero for a pair
    /// that turns opposite ways.
    pub angular_momentum_kg_m2_s: f64,
    /// Mach ram-effect thrust multiplier in dry military power.
    pub mach_dry_table: Table1D,
    /// Mach ram-effect thrust multiplier for afterburner augmentation.
    pub mach_ab_table: Table1D,
    /// Highest air pressure that the engine takes at its face, Pa. Above it the
    /// control system holds the pressure inside by burning less. Left out where
    /// the tables of Mach number already keep the jet to its published speeds.
    #[serde(default)]
    pub max_face_pressure_pa: Option<f64>,
    /// Nozzles that swing the thrust up and down; most jets have none.
    #[serde(default)]
    pub vectoring: Option<VectoringSpec>,
    /// How long it runs with the jet hanging in the straps; left out where no
    /// figure was published.
    #[serde(default)]
    pub negative_g: Option<NegativeGSpec>,
    /// How it is started.
    pub start: StartSpec,
}

/// How the two engines of a twin lie.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairSpec {
    /// How far beside the centre of gravity each engine's thrust passes, metres.
    pub lateral_m: f64,
    /// Data source citation.
    pub source: String,
    /// True if it is an estimate.
    pub estimated: bool,
}

/// How long fuel and oil still reach the engine at negative G.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NegativeGSpec {
    /// Seconds with afterburner.
    pub afterburner_s: f64,
    /// Seconds without.
    pub dry_s: f64,
    /// Seconds upright after which it has its full time again.
    pub refill_s: f64,
    /// Data source citation.
    pub source: String,
    /// True if any value is an estimate.
    pub estimated: bool,
}

/// Exhaust nozzles that turn in pitch and help the tail.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VectoringSpec {
    /// Farthest the thrust turns either way, degrees.
    pub max_deg: f64,
    /// How far the nozzles lie behind the centre of gravity, metres.
    pub arm_m: f64,
    /// Fastest movement, deg/s.
    pub rate_deg_s: f64,
    /// Below this dynamic pressure the nozzles use their whole travel, Pa.
    pub full_below_pa: f64,
    /// Above this one the tail alone is enough and they stay straight, Pa.
    pub none_above_pa: f64,
    /// Data source citation.
    pub source: String,
    /// True if any value is an estimate.
    pub estimated: bool,
    /// Round nozzles that swing sideways too, each on its own; flat ones only
    /// go up and down.
    #[serde(default)]
    pub every_way: Option<EveryWay>,
}

/// What a pair of round nozzles does besides pitching.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EveryWay {
    /// Sideways swing at full rudder, as a share of `max_deg`.
    pub yaw_share: f64,
    /// How far each swings up or down against the other at full aileron, as a
    /// share of `max_deg`.
    pub roll_share: f64,
}

impl VectoringSpec {
    /// Where the flight computer wants the thrust, radians, positive for nose
    /// up: it follows the tail, given as a share of its travel (positive nose
    /// down), and leaves the work to it at high speed.
    fn target_rad(&self, tail_share: f64, qbar_pa: f64) -> f64 {
        let fade = (self.none_above_pa - qbar_pa) / (self.none_above_pa - self.full_below_pa);
        -self.max_deg.to_radians() * tail_share.clamp(-1.0, 1.0) * fade.clamp(0.0, 1.0)
    }

    /// Where the flight computer wants the nozzles: common pitch, common yaw and
    /// half the difference in pitch. No nozzle goes past `max_deg` in any
    /// direction; asked for more, all three give way alike.
    fn targets_rad(&self, shares: SurfaceShares, qbar_pa: f64) -> [f64; 3] {
        let pitch = self.target_rad(shares.tail, qbar_pa);
        let Some(e) = &self.every_way else {
            return [pitch, 0.0, 0.0];
        };
        // The same fade: full rudder or aileron counts as full tail does.
        let yaw = e.yaw_share * self.target_rad(shares.rudder, qbar_pa);
        let split = -e.roll_share * self.target_rad(shares.roll, qbar_pa);
        let farthest = (pitch.abs() + split.abs()).hypot(yaw);
        let share = (self.max_deg.to_radians() / farthest.max(1e-9)).min(1.0);
        [pitch * share, yaw * share, split * share]
    }
}

impl EngineSpec {
    /// Whether there is more thrust to be had than without a flame.
    pub fn has_afterburner(&self) -> bool {
        self.ab_thrust_sl_n > self.mil_thrust_sl_n
    }

    /// Validates physical sanity of engine parameters.
    pub fn validate(&self) -> Result<(), String> {
        if self.count == 0 || self.count > 8 {
            return Err("engine count must be between 1 and 8".to_owned());
        }
        if !(self.idle_thrust_sl_n >= 0.0
            && self.mil_thrust_sl_n > self.idle_thrust_sl_n
            && self.ab_thrust_sl_n >= self.mil_thrust_sl_n)
        {
            return Err("invalid thrust hierarchy (idle < mil <= ab)".to_owned());
        }
        // Without an afterburner the whole way of the lever is dry thrust.
        let detent_fits = if self.has_afterburner() {
            (0.4..=0.95).contains(&self.mil_detent)
        } else {
            self.mil_detent == 1.0
        };
        if !detent_fits {
            return Err(format!("mil_detent {} out of range", self.mil_detent));
        }
        if (self.count == 2) != self.pair.as_ref().is_some_and(|p| p.lateral_m > 0.0) {
            return Err("two engines need the distance between them, others have none".to_owned());
        }
        if self.count > 2 {
            if self.arms_m.len() != usize::from(self.count)
                || self.arms_m.iter().any(|a| !a.is_finite())
            {
                return Err(
                    "multi-engine aircraft need one finite lateral arm per engine".to_owned(),
                );
            }
        } else if !self.arms_m.is_empty() {
            return Err("arms_m is only for aircraft with more than two engines".to_owned());
        }
        if let Some(v) = &self.vectoring
            && !((0.0..=45.0).contains(&v.max_deg)
                && v.arm_m > 0.0
                && v.rate_deg_s > 0.0
                && v.none_above_pa > v.full_below_pa
                && v.every_way.as_ref().is_none_or(|e| {
                    self.count == 2
                        && (0.0..=1.0).contains(&e.yaw_share)
                        && (0.0..=1.0).contains(&e.roll_share)
                }))
        {
            return Err("invalid thrust vectoring".to_owned());
        }
        self.mach_dry_table.validate("mach_dry_table")?;
        self.mach_ab_table.validate("mach_ab_table")?;
        if let Some(n) = &self.negative_g
            && !(n.afterburner_s > 0.0 && n.dry_s > 0.0 && n.refill_s > 0.0)
        {
            return Err("negative G times must be positive".to_owned());
        }
        self.start.validate(self.n2_idle)?;
        Ok(())
    }

    /// Share of the thrust that is left where the air is dense and fast.
    fn pressure_limit(&self, atmo: &AtmosphereSample, mach: f64) -> f64 {
        let Some(most_pa) = self.max_face_pressure_pa else {
            return 1.0;
        };
        // Loss of a good intake with ramps, MIL-E-5007D.
        let kept = 1.0 - 0.075 * (mach - 1.0).max(0.0).powf(1.35);
        let face_pa = atmo.pressure_pa * (1.0 + 0.2 * mach * mach).powf(3.5) * kept.max(0.5);
        (most_pa / face_pa).min(1.0)
    }

    /// Altitude lapse factor for a modern low-bypass turbofan:
    /// `sigma^0.75` up to the 11 km tropopause, then proportional to density
    /// in the isothermal stratosphere.
    pub fn altitude_lapse(atmo: &AtmosphereSample) -> f64 {
        let trop = AtmosphereSample::at_altitude(11_000.0);
        if atmo.altitude_m <= 11_000.0 {
            atmo.density_ratio().powf(0.75)
        } else {
            let base = trop.density_ratio().powf(0.75);
            base * (atmo.density_kg_m3 / trop.density_kg_m3)
        }
    }
}

/// What the jet's systems give the engine in one step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineFeed {
    /// Fuel flows.
    pub fuel: bool,
    /// The igniters have power.
    pub spark: bool,
    /// The starter turns the core.
    pub cranked: bool,
}

impl EngineFeed {
    /// A running jet's: all but the starter.
    pub const RUNNING: Self = Self {
        fuel: true,
        spark: true,
        cranked: false,
    };
}

/// Live dynamic state of the turbofan powerplant.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EngineState {
    /// Core rotor speed fraction `n2_idle..=1.0` (0 when flamed out).
    pub n2: f64,
    /// Afterburner stage `0.0..=1.0`.
    pub afterburner: f64,
    /// Current net thrust in newtons (along body +X).
    pub thrust_n: f64,
    /// Current fuel flow in kg/s.
    pub fuel_flow_kg_s: f64,
    /// Variable exhaust nozzle opening fraction `0.0..=1.0` (for glTF animation).
    pub nozzle_open: f64,
    /// Exhaust gas temperature in degrees Celsius (for cockpit/HUD).
    pub egt_c: f64,
    /// Engine health multiplier `0.0..=1.0` (1.0 = healthy).
    pub health: f64,
    /// How much of its time at negative G is used up, `0.0..=1.0`.
    pub starved: f64,
    /// True if engine is running (has fuel and health > 0.05).
    pub running: bool,
    /// Lit too early: it burns without speeding up, until the fuel is cut.
    pub hung: bool,
    /// How far the nozzles turn the thrust, radians, positive for nose up.
    pub vector_rad: f64,
    /// How far they turn it sideways, radians, positive for nose right.
    pub vector_yaw_rad: f64,
    /// How much farther than `vector_rad` the right nozzle swings, and the left
    /// one less, radians, positive for right wing down.
    pub vector_split_rad: f64,
}

impl EngineState {
    /// Initialises a running engine at the given steady throttle `[0..1]`.
    pub fn at_throttle(spec: &EngineSpec, throttle: f64) -> Self {
        let thr = throttle.clamp(0.0, 1.0);
        let dry_cmd = (thr / spec.mil_detent).clamp(0.0, 1.0);
        let ab_cmd = if thr > spec.mil_detent && spec.has_afterburner() {
            ((thr - spec.mil_detent) / (1.0 - spec.mil_detent)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let n2 = spec.n2_idle + (1.0 - spec.n2_idle) * dry_cmd;
        Self {
            n2,
            afterburner: ab_cmd,
            thrust_n: 0.0,
            fuel_flow_kg_s: spec.idle_fuel_flow_kg_s,
            nozzle_open: nozzle_from_state(spec, n2, ab_cmd),
            egt_c: egt_from_state(spec, n2, ab_cmd),
            health: 1.0,
            starved: 0.0,
            running: true,
            hung: false,
            vector_rad: 0.0,
            vector_yaw_rad: 0.0,
            vector_split_rad: 0.0,
        }
    }

    /// An engine that has stood overnight.
    pub fn cold() -> Self {
        Self {
            n2: 0.0,
            afterburner: 0.0,
            thrust_n: 0.0,
            fuel_flow_kg_s: 0.0,
            nozzle_open: 0.75,
            egt_c: 15.0,
            health: 1.0,
            starved: 0.0,
            running: false,
            hung: false,
            vector_rad: 0.0,
            vector_yaw_rad: 0.0,
            vector_split_rad: 0.0,
        }
    }

    /// Counts the time at negative G. False once fuel no longer reaches the
    /// engine: it goes out and lights again when the jet is upright.
    pub fn fed(&mut self, spec: &EngineSpec, nz_g: f64, dt_s: f64) -> bool {
        let Some(n) = &spec.negative_g else {
            return true;
        };
        let hanging = nz_g < 0.0;
        let share = if !hanging {
            -dt_s / n.refill_s
        } else if self.afterburner > 0.0 {
            dt_s / n.afterburner_s
        } else {
            dt_s / n.dry_s
        };
        self.starved = (self.starved + share).clamp(0.0, 1.0);
        !(hanging && self.starved >= 1.0)
    }

    /// Swings the nozzles, if they can, to help the surfaces.
    pub fn step_vectoring(
        &mut self,
        spec: &EngineSpec,
        shares: SurfaceShares,
        qbar_pa: f64,
        centred: bool,
        dt_s: f64,
    ) {
        let Some(v) = &spec.vectoring else { return };
        let targets = if centred || !self.running {
            [0.0; 3]
        } else {
            v.targets_rad(shares, qbar_pa)
        };
        let most = v.rate_deg_s.to_radians() * dt_s;
        let now = [
            &mut self.vector_rad,
            &mut self.vector_yaw_rad,
            &mut self.vector_split_rad,
        ];
        for (now, target) in now.into_iter().zip(targets) {
            *now += (target - *now).clamp(-most, most);
        }
    }

    /// Thrust in body FRD axes, and its moment about the centre of gravity.
    pub fn thrust_body(&self, spec: &EngineSpec) -> (DVec3, DVec3) {
        let half_n = 0.5 * self.thrust_n;
        self.thrust_of_two(spec, half_n, half_n)
    }

    /// The same with the thrust of the left and of the right engine; of a jet
    /// with one engine these are halves of it.
    pub(crate) fn thrust_of_two(
        &self,
        spec: &EngineSpec,
        left_n: f64,
        right_n: f64,
    ) -> (DVec3, DVec3) {
        let lateral_m = spec.pair.as_ref().map_or(0.0, |p| p.lateral_m);
        let arm_m = spec.vectoring.as_ref().map_or(0.0, |v| v.arm_m);
        let (sy, cy) = self.vector_yaw_rad.sin_cos();
        let mut sum = (DVec3::ZERO, DVec3::ZERO);
        for (side, thrust_n) in [(-1.0, left_n), (1.0, right_n)] {
            let (sp, cp) = (self.vector_rad + side * self.vector_split_rad).sin_cos();
            let force = DVec3::new(cp * cy, -cp * sy, sp) * thrust_n;
            sum.0 += force;
            sum.1 += DVec3::new(-arm_m, side * lateral_m, 0.0).cross(force);
        }
        sum
    }

    /// Advances spool dynamics and computes net thrust and fuel burn for one step.
    pub fn step(
        &mut self,
        spec: &EngineSpec,
        throttle: f64,
        atmo: &AtmosphereSample,
        mach: f64,
        feed: EngineFeed,
        dt_s: f64,
    ) {
        let thr = throttle.clamp(0.0, 1.0);
        self.step_flame(spec, feed);

        let (target_n2, target_ab) = if self.running {
            let dry_cmd = (thr / spec.mil_detent).clamp(0.0, 1.0);
            let ab_cmd = if thr > spec.mil_detent {
                ((thr - spec.mil_detent) / (1.0 - spec.mil_detent)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (spec.n2_idle + (1.0 - spec.n2_idle) * dry_cmd, ab_cmd)
        } else {
            (0.0, 0.0)
        };

        let run_up = self.running.then(|| run_up_share(spec, self.n2)).flatten();
        if run_up.is_some() {
            let rate = (spec.n2_idle - spec.start.light_off_n2) / spec.start.run_up_s;
            self.n2 = (self.n2 + rate * dt_s).min(spec.n2_idle);
        } else if self.running {
            // Exact exponential first-order lag for core N2 spool.
            let tau_n2 = if target_n2 > self.n2 {
                if self.n2 < 0.75 {
                    spec.spool_up_low_s
                } else {
                    spec.spool_up_high_s
                }
            } else {
                spec.spool_down_s
            };
            let alpha_n2 = 1.0 - (-dt_s / tau_n2.max(0.05)).exp();
            self.n2 += (target_n2 - self.n2) * alpha_n2;
        } else {
            self.turn_unlit(spec, feed, mach, dt_s);
        }

        // Afterburner engages only once core is spooled near military RPM.
        let ab_allowed = if self.running && self.n2 >= 0.94 && spec.has_afterburner() {
            target_ab
        } else {
            0.0
        };
        let alpha_ab = 1.0 - (-dt_s / spec.ab_lag_s.max(0.05)).exp();
        self.afterburner += (ab_allowed - self.afterburner) * alpha_ab;
        if self.afterburner < 1e-4 {
            self.afterburner = 0.0;
        }

        if !self.running {
            self.afterburner = 0.0;
            self.thrust_n = 0.0;
            self.nozzle_open = 0.75;
            let (flow, egt_c, tau_s) = if self.hung {
                (0.5 * spec.idle_fuel_flow_kg_s, HUNG_EGT_C, 3.0)
            } else {
                (0.0, atmo.temperature_k - 273.15, 8.0)
            };
            self.fuel_flow_kg_s = flow;
            self.egt_c += (egt_c - self.egt_c) * (1.0 - (-dt_s / tau_s).exp());
            return;
        }

        // Normalised dry spool fraction 0..1 above flight idle, shaped by ^2.6.
        let dry_frac = ((self.n2 - spec.n2_idle) / (1.0 - spec.n2_idle).max(1e-4)).clamp(0.0, 1.0);
        let m = mach.max(0.0);
        let alt_factor = EngineSpec::altitude_lapse(atmo) * spec.pressure_limit(atmo, m);

        let dry_sl = spec.idle_thrust_sl_n
            + (spec.mil_thrust_sl_n - spec.idle_thrust_sl_n) * dry_frac.powf(2.6);
        let ab_sl = (spec.ab_thrust_sl_n - spec.mil_thrust_sl_n) * self.afterburner;

        let t_dry = dry_sl * alt_factor * spec.mach_dry_table.eval(m);
        let t_ab = ab_sl * alt_factor * spec.mach_ab_table.eval(m);

        self.thrust_n = (t_dry + t_ab) * self.health;
        let ff_dry = t_dry * spec.tsfc_mil_kg_per_ns * (1.0 + 0.25 * m);
        let ff_ab = t_ab * spec.tsfc_ab_kg_per_ns * (1.0 + 0.15 * m);
        self.fuel_flow_kg_s = (ff_dry + ff_ab).max(spec.idle_fuel_flow_kg_s * alt_factor);
        self.nozzle_open = nozzle_from_state(spec, self.n2, self.afterburner);
        self.egt_c = egt_from_state(spec, self.n2, self.afterburner);
        if let Some(share) = run_up {
            self.thrust_n *= (self.n2 / spec.n2_idle).powi(2);
            self.egt_c += RUN_UP_EGT_C * (1.0 - share);
        }
    }

    /// Lights the engine, lets a start hang, or puts the flame out.
    fn step_flame(&mut self, spec: &EngineSpec, feed: EngineFeed) {
        if !feed.fuel || self.health <= 0.05 {
            self.running = false;
            self.hung = false;
        } else if !self.running && !self.hung && feed.spark && self.n2 >= NO_FLAME_N2 {
            self.running = self.n2 >= spec.start.light_off_n2;
            self.hung = !self.running;
        }
    }

    /// Core speed without a proper flame: the starter, the air or the last of
    /// its swing turns it.
    fn turn_unlit(&mut self, spec: &EngineSpec, feed: EngineFeed, mach: f64, dt_s: f64) {
        let wind = WINDMILL_N2
            * ((mach - WINDMILL_FROM_MACH) / (1.0 - WINDMILL_FROM_MACH)).clamp(0.0, 1.0);
        let held = if self.hung { wind.max(HUNG_N2) } else { wind };
        if feed.cranked && !self.hung && self.n2 < spec.start.crank_n2 {
            let rate = spec.start.crank_n2 / spec.start.crank_s;
            self.n2 = (self.n2 + rate * dt_s).min(spec.start.crank_n2);
        } else {
            let held = if feed.cranked && !self.hung {
                held.max(spec.start.crank_n2)
            } else {
                held
            };
            self.n2 += (held - self.n2) * (1.0 - (-dt_s / COAST_S).exp());
            if held == 0.0 && self.n2 < 1e-3 {
                self.n2 = 0.0;
            }
        }
    }
}

/// How far a lit engine is on its way from light-off to idle, `0.0..1.0`;
/// `None` at idle and above.
fn run_up_share(spec: &EngineSpec, n2: f64) -> Option<f64> {
    let low = spec.start.light_off_n2;
    (n2 < 0.999 * spec.n2_idle).then(|| ((n2 - low) / (spec.n2_idle - low)).clamp(0.0, 1.0))
}

fn nozzle_from_state(spec: &EngineSpec, n2: f64, ab: f64) -> f64 {
    let dry_frac = ((n2 - spec.n2_idle) / (1.0 - spec.n2_idle).max(1e-4)).clamp(0.0, 1.0);
    // Convergent nozzle closes from 0.55 at idle to 0.25 at military, then flares to 1.0 in AB.
    let dry_nozzle = 0.55 - 0.30 * dry_frac;
    dry_nozzle + (1.0 - dry_nozzle) * ab
}

fn egt_from_state(spec: &EngineSpec, n2: f64, ab: f64) -> f64 {
    let dry_frac = ((n2 - spec.n2_idle) / (1.0 - spec.n2_idle).max(1e-4)).clamp(0.0, 1.0);
    440.0 + 430.0 * dry_frac + 180.0 * ab
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOSE_UP: SurfaceShares = SurfaceShares {
        tail: -1.0,
        roll: 0.0,
        rudder: 0.0,
    };

    fn f110_spec() -> EngineSpec {
        EngineSpec {
            name: "F110-GE-129".to_owned(),
            source: "USAF / GE published".to_owned(),
            count: 1,
            pair: None,
            arms_m: Vec::new(),
            idle_thrust_sl_n: 3_200.0,
            mil_thrust_sl_n: 76_300.0,
            ab_thrust_sl_n: 129_400.0,
            mil_detent: 0.75,
            n2_idle: 0.60,
            spool_up_low_s: 2.0,
            spool_up_high_s: 0.85,
            spool_down_s: 1.3,
            ab_lag_s: 0.35,
            tsfc_mil_kg_per_ns: 2.15e-5,
            tsfc_ab_kg_per_ns: 5.55e-5,
            idle_fuel_flow_kg_s: 0.14,
            angular_momentum_kg_m2_s: 216.9,
            mach_dry_table: Table1D::new(vec![
                (0.0, 1.0),
                (0.3, 0.94),
                (0.9, 1.06),
                (1.2, 1.12),
                (1.6, 1.02),
                (2.2, 0.75),
            ]),
            mach_ab_table: Table1D::new(vec![
                (0.0, 1.0),
                (0.3, 0.96),
                (0.9, 1.24),
                (1.4, 1.56),
                (1.9, 1.72),
                (2.2, 1.58),
            ]),
            max_face_pressure_pa: None,
            negative_g: None,
            vectoring: None,
            start: StartSpec {
                crank_n2: 0.25,
                crank_s: 12.0,
                light_off_n2: 0.20,
                run_up_s: 20.0,
                starter_ceiling_m: 6_100.0,
                source: "test".to_owned(),
                estimated: true,
            },
        }
    }

    #[test]
    fn vectored_thrust_helps_the_tail_when_slow_and_rests_when_fast() {
        let mut spec = f110_spec();
        let mut eng = EngineState::at_throttle(&spec, 1.0);
        eng.thrust_n = 100_000.0;
        eng.step_vectoring(&spec, NOSE_UP, 3_000.0, false, 1.0);
        assert_eq!(eng.thrust_body(&spec).1.length(), 0.0);

        spec.vectoring = Some(VectoringSpec {
            max_deg: 20.0,
            arm_m: 5.0,
            rate_deg_s: 40.0,
            full_below_pa: 9_000.0,
            none_above_pa: 20_000.0,
            source: "test".to_owned(),
            estimated: true,
            every_way: None,
        });
        assert!(spec.validate().is_ok());
        // Tail fully nose up: the thrust pushes the back down.
        eng.step_vectoring(&spec, NOSE_UP, 3_000.0, false, 0.1);
        assert!((eng.vector_rad.to_degrees() - 4.0).abs() < 1e-9);
        eng.step_vectoring(&spec, NOSE_UP, 3_000.0, false, 1.0);
        let (force, moment) = eng.thrust_body(&spec);
        assert!((eng.vector_rad.to_degrees() - 20.0).abs() < 1e-9);
        assert!((force.length() - 100_000.0).abs() < 1e-6);
        assert!(force.z > 0.0 && (moment.y - 5.0 * force.z).abs() < 1e-6);
        eng.step_vectoring(&spec, NOSE_UP, 40_000.0, false, 1.0);
        assert_eq!(eng.vector_rad, 0.0);
    }

    #[test]
    fn round_nozzles_turn_the_jet_about_every_axis_within_their_travel() {
        let mut spec = f110_spec();
        spec.count = 2;
        spec.pair = Some(PairSpec {
            lateral_m: 0.65,
            source: "test".to_owned(),
            estimated: true,
        });
        spec.vectoring = Some(VectoringSpec {
            max_deg: 20.0,
            arm_m: 6.0,
            rate_deg_s: 80.0,
            full_below_pa: 9_000.0,
            none_above_pa: 20_000.0,
            source: "test".to_owned(),
            estimated: true,
            every_way: Some(EveryWay {
                yaw_share: 1.0,
                roll_share: 0.5,
            }),
        });
        assert!(spec.validate().is_ok());
        let after = |tail, roll, rudder, qbar_pa| {
            let mut eng = EngineState::at_throttle(&spec, 1.0);
            eng.thrust_n = 100_000.0;
            let shares = SurfaceShares { tail, roll, rudder };
            eng.step_vectoring(&spec, shares, qbar_pa, false, 1.0);
            for side in [-1.0, 1.0] {
                let pitch = eng.vector_rad + side * eng.vector_split_rad;
                assert!(pitch.hypot(eng.vector_yaw_rad).to_degrees() < 20.0 + 1e-9);
            }
            eng.thrust_body(&spec).1
        };
        // Tail up lifts the nose, right aileron drops the right wing, and
        // rudder to the right (negative) swings the nose right.
        let (pitch, roll, yaw) = (
            after(-1.0, 0.0, 0.0, 3_000.0),
            after(0.0, 1.0, 0.0, 3_000.0),
            after(0.0, 0.0, -1.0, 3_000.0),
        );
        assert!(pitch.y > 200_000.0 && pitch.x.abs() < 1.0 && pitch.z.abs() < 1.0);
        assert!(roll.x > 10_000.0 && roll.y.abs() < 1.0 && roll.z.abs() < 1.0);
        assert!(yaw.z > 200_000.0 && yaw.x.abs() < 1.0 && yaw.y.abs() < 1.0);
        let all = after(-1.0, 1.0, -1.0, 3_000.0);
        assert!(all.x > 0.0 && all.y > 0.0 && all.z > 0.0);
        assert_eq!(after(-1.0, 1.0, -1.0, 40_000.0).length(), 0.0);
    }

    #[test]
    fn static_mil_and_ab_thrust_match_spec() {
        let spec = f110_spec();
        assert!(spec.validate().is_ok());
        let sl = AtmosphereSample::at_altitude(0.0);

        let mut eng = EngineState::at_throttle(&spec, 0.75);
        eng.step(&spec, 0.75, &sl, 0.0, EngineFeed::RUNNING, 1.0 / 120.0);
        assert!((eng.thrust_n - 76_300.0).abs() < 100.0);
        assert!(eng.nozzle_open < 0.30);

        let mut eng_ab = EngineState::at_throttle(&spec, 1.0);
        eng_ab.step(&spec, 1.0, &sl, 0.0, EngineFeed::RUNNING, 1.0 / 120.0);
        assert!((eng_ab.thrust_n - 129_400.0).abs() < 150.0);
        assert!(eng_ab.nozzle_open > 0.95);
        assert!(eng_ab.fuel_flow_kg_s > eng.fuel_flow_kg_s * 2.5);
    }

    #[test]
    fn fuel_starvation_flames_out_cleanly() {
        let spec = f110_spec();
        let sl = AtmosphereSample::at_altitude(0.0);
        let mut eng = EngineState::at_throttle(&spec, 1.0);
        let dry = EngineFeed {
            fuel: false,
            ..EngineFeed::RUNNING
        };
        for _ in 0..240 {
            eng.step(&spec, 1.0, &sl, 0.5, dry, 1.0 / 120.0);
        }
        assert!(!eng.running);
        assert_eq!(eng.thrust_n, 0.0);
        assert_eq!(eng.afterburner, 0.0);
    }

    #[test]
    fn an_engine_without_afterburner_never_shows_one() {
        for jet in crate::aircraft::test_jets() {
            let at_full = EngineState::at_throttle(&jet.engine, 1.0).afterburner;
            assert_eq!(at_full > 0.0, jet.engine.has_afterburner(), "{}", jet.id);
            if !jet.engine.has_afterburner() {
                // The last bit of the lever still does something.
                let turns = |t| EngineState::at_throttle(&jet.engine, t).n2;
                assert!(turns(1.0) == 1.0 && turns(0.97) < 0.995, "{}", jet.id);
            }
        }
    }
}
