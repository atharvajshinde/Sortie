//! Non-cheating BFM/WVR fighter AI pilot that flies the real 6-DOF flight model.
//!
//! The AI reads only sensor/situational inputs and outputs standard
//! [`ControlInputs`] plus weapon triggers. It never modifies velocities,
//! forces or attitudes directly and obeys the exact same aircraft limits.

use glam::DVec3;

use crate::aircraft::{AircraftState, ControlInputs};
use crate::fbw::FbwMode;
use crate::missile::SeekerStatus;

/// High-level tactical state of an AI fighter pilot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiTactic {
    /// Orbiting its assigned CAP anchor point.
    Patrol,
    /// Closing on a detected enemy aircraft.
    Intercept,
    /// Maneuvering inside weapons range for gun / AIM-9 shot.
    Attack,
    /// Defending against an incoming missile or close-range rear threat.
    Evade,
    /// Emergency terrain-clearance pull-up.
    TerrainAvoid,
}

/// Situational awareness snapshot supplied to [`AiPilot::step`].
#[derive(Debug, Clone, Copy, Default)]
pub struct AiSituation {
    /// Current target aircraft position in NED metres (`None` if no target).
    pub target_pos_ned: Option<DVec3>,
    /// Current target aircraft velocity in NED m/s.
    pub target_vel_ned: Option<DVec3>,
    /// Nearest missile in sight that the warning receiver does not hear, NED
    /// metres (`None` if none threatening). It may be a heat seeker.
    pub incoming_missile_pos_ned: Option<DVec3>,
    /// Nearest radar missile whose seeker the warning receiver hears, NED
    /// metres.
    pub radar_missile_pos_ned: Option<DVec3>,
    /// It has an AIM-120 and a good shot with it.
    pub aim120_ready: bool,
    /// Live AIM-9 seeker readout for this AI's rail-mounted missiles.
    pub seeker: SeekerStatus,
    /// Where to point the gun to hit the target if it flies straight on, NED
    /// metres (`None` out of range).
    pub gun_aim_ned: Option<DVec3>,
    /// Remaining cannon rounds.
    pub gun_rounds: u16,
    /// Remaining AIM-9 missiles.
    pub aim9_count: u8,
    /// Remaining flares, and bundles of chaff.
    pub flares: u16,
}

/// Weapon and countermeasure commands issued by the AI on one tick.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AiWeaponOrders {
    /// Hold M61A1 cannon trigger.
    pub fire_gun: bool,
    /// Launch one AIM-9 missile.
    pub fire_missile: bool,
    /// Launch one AIM-120 missile.
    pub fire_aim120: bool,
    /// Release one flare and one bundle of chaff.
    pub deploy_flare: bool,
}

/// Complete per-tick output from [`AiPilot::step`].
#[derive(Debug, Clone, Copy)]
pub struct AiDecision {
    /// Active tactic for debugging/telemetry.
    pub tactic: AiTactic,
    /// Standard flight-model stick, rudder and throttle commands.
    pub controls: ControlInputs,
    /// Weapon and countermeasure triggers.
    pub weapons: AiWeaponOrders,
}

/// How good an AI pilot is. Every value behind it is ESTIMATED, tuned for a
/// fair fight. All of them fly the same jet inside the same limits.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum Skill {
    /// Pulls gently, shoots wide and slowly.
    Rookie,
    /// The usual opponent.
    #[default]
    Regular,
    /// Pulls hard, holds the gun steady and is quick with flares.
    Ace,
}

/// What a level of skill means.
struct Hand {
    /// Wander of the aim, radians.
    wander_rad: f64,
    /// Pause between two bursts, seconds.
    burst_rest_s: f64,
    /// Pause between two missiles, seconds.
    missile_rest_s: f64,
    /// Pause between two flares, seconds.
    flare_rest_s: f64,
    /// Hardest pull in a fight, share of full stick.
    pull: f64,
    /// Share of a target's turning that the gunsight is moved along with; the
    /// rest is noticed only as an error.
    follow: f64,
}

impl Skill {
    fn hand(self) -> Hand {
        match self {
            Self::Rookie => Hand {
                wander_rad: 0.007,
                burst_rest_s: 1.6,
                missile_rest_s: 14.0,
                flare_rest_s: 1.1,
                pull: 0.55,
                follow: 0.88,
            },
            Self::Regular => Hand {
                wander_rad: 0.003,
                burst_rest_s: 0.7,
                missile_rest_s: 7.5,
                flare_rest_s: 0.45,
                pull: 0.78,
                follow: 0.93,
            },
            Self::Ace => Hand {
                wander_rad: 0.0015,
                burst_rest_s: 0.45,
                missile_rest_s: 6.0,
                flare_rest_s: 0.35,
                pull: 0.92,
                follow: 0.95,
            },
        }
    }
}

/// Stateful AI fighter pilot controlling one aircraft via [`ControlInputs`].
#[derive(Debug, Clone)]
pub struct AiPilot {
    /// Patrol orbit anchor in NED metres.
    pub patrol_anchor_ned: DVec3,
    /// How good this pilot is.
    pub skill: Skill,
    /// A target drone: flies its circle and takes no notice of anybody.
    pub drone: bool,
    /// Flies straight to this place instead of a circle while it sees nobody.
    pub bound_for_ned: Option<DVec3>,
    /// Minimum safe AGL clearance in metres.
    pub min_agl_m: f64,
    /// Current tactical state.
    pub tactic: AiTactic,
    /// Cooldown before next AIM-9 launch (seconds).
    missile_cooldown_s: f64,
    /// Cooldown before next flare dispense (seconds).
    flare_cooldown_s: f64,
    /// Remaining burst timer for cannon fire (seconds).
    gun_burst_s: f64,
    /// Time until the next burst may start (seconds).
    gun_rest_s: f64,
    /// Direction of the gun's aim point one tick ago, and how fast it turns.
    last_aim_dir: Option<DVec3>,
    aim_rate: DVec3,
    /// Break-turn direction (`+1.0` right, `-1.0` left).
    evade_side: f64,
    /// Elapsed combat clock for deterministic break-side alternation.
    clock_s: f64,
}

/// ESTIMATED: half the size of the spot worth shooting at, and the length of
/// a burst.
const HIT_HALF_SIZE_M: f64 = 4.0;
const BURST_S: f64 = 0.5;
/// Time to see what one AIM-120 does before firing the next.
const AIM120_REST_S: f64 = 14.0;
/// Speed towards a radar missile, or away from it, below which chaff is worth
/// dropping, and the pause between two bundles.
const CHAFF_BELOW_MPS: f64 = 90.0;
const CHAFF_REST_S: f64 = 0.8;
/// Speed of an aircraft on its way somewhere; slow, for a damaged jet.
const TRANSIT_MPS: f64 = 165.0;

impl AiPilot {
    /// Creates a new AI fighter pilot patrolling around `patrol_anchor_ned`.
    pub fn new(patrol_anchor_ned: DVec3) -> Self {
        Self {
            patrol_anchor_ned,
            skill: Skill::default(),
            drone: false,
            bound_for_ned: None,
            min_agl_m: 320.0,
            tactic: AiTactic::Patrol,
            missile_cooldown_s: 3.0,
            flare_cooldown_s: 0.0,
            gun_burst_s: 0.0,
            gun_rest_s: 0.0,
            last_aim_dir: None,
            aim_rate: DVec3::ZERO,
            evade_side: 1.0,
            clock_s: 0.0,
        }
    }

    /// Computes standard flight controls and weapon orders for one simulation tick.
    pub fn step<F>(
        &mut self,
        own: &AircraftState,
        sit: &AiSituation,
        ground_height_m: &F,
        dt_s: f64,
    ) -> AiDecision
    where
        F: Fn(f64, f64) -> f64,
    {
        self.clock_s += dt_s;
        self.missile_cooldown_s = (self.missile_cooldown_s - dt_s).max(0.0);
        self.flare_cooldown_s = (self.flare_cooldown_s - dt_s).max(0.0);
        self.gun_burst_s = (self.gun_burst_s - dt_s).max(0.0);

        let mut weapons = AiWeaponOrders::default();
        let hand = self.skill.hand();

        // Sample the corridor, including ridges hidden below the far endpoint.
        let mut ground_ahead = f64::NEG_INFINITY;
        let mut terrain_danger = own.agl_m < self.min_agl_m
            || own.agl_m - height_to_level_off_m(own) < 0.5 * self.min_agl_m;
        for step in 1..=7 {
            let pos = own.pos_ned_m + own.vel_ned_mps * (0.5 * f64::from(step));
            let ground = ground_height_m(pos.y, -pos.x);
            ground_ahead = ground_ahead.max(ground);
            terrain_danger |= -pos.z < ground + self.min_agl_m * 0.85;
        }

        // 2. Check defensive threat (incoming missile or enemy close behind 3-9 line).
        let missile_threat = sit
            .incoming_missile_pos_ned
            .filter(|m_pos| (*m_pos - own.pos_ned_m).length() < 4_800.0);

        let rear_threat = match (sit.target_pos_ned, sit.target_vel_ned) {
            (Some(tp), Some(_)) => {
                let rel_body = own.att.conjugate() * (tp - own.pos_ned_m);
                let dist = rel_body.length();
                dist < 1_300.0 && rel_body.x < -120.0
            }
            _ => false,
        };

        // 3. Select tactic and desired 3D aim point in NED.
        let (tactic, aim_point_ned, desired_speed_mps, allow_ab) = if terrain_danger {
            let fwd_horiz = DVec3::new(own.vel_ned_mps.x, own.vel_ned_mps.y, 0.0)
                .try_normalize()
                .unwrap_or(DVec3::X);
            let safe_alt = (ground_ahead + self.min_agl_m + 550.0).max(-own.pos_ned_m.z + 300.0);
            let pull_target = DVec3::new(
                own.pos_ned_m.x + fwd_horiz.x * 1_800.0,
                own.pos_ned_m.y + fwd_horiz.y * 1_800.0,
                -safe_alt,
            );
            (AiTactic::TerrainAvoid, pull_target, 260.0, true)
        } else if let Some(m_pos) = missile_threat {
            if self.flare_cooldown_s <= 0.0 && sit.flares > 0 {
                weapons.deploy_flare = true;
                self.flare_cooldown_s = hand.flare_rest_s;
            }
            // Break perpendicular to missile line-of-sight and drop out of AB to starve IR seeker.
            let to_m = (m_pos - own.pos_ned_m).try_normalize().unwrap_or(DVec3::X);
            let perp = to_m.cross(DVec3::Z).try_normalize().unwrap_or(DVec3::Y) * self.evade_side;
            let break_pt = own.pos_ned_m + perp * 2_000.0 + DVec3::new(0.0, 0.0, -250.0);
            (AiTactic::Evade, break_pt, 230.0, false)
        } else if let Some(m_pos) = sit.radar_missile_pos_ned {
            // Fly across its beam, the way that takes less turning, and down:
            // there its seeker cannot tell the jet from the ground, or from
            // chaff once the jet is nearly across.
            let to_m = (m_pos - own.pos_ned_m).try_normalize().unwrap_or(DVec3::X);
            if to_m.dot(own.vel_ned_mps).abs() < CHAFF_BELOW_MPS
                && self.flare_cooldown_s <= 0.0
                && sit.flares > 0
            {
                weapons.deploy_flare = true;
                self.flare_cooldown_s = hand.flare_rest_s.max(CHAFF_REST_S);
            }
            let across = to_m.cross(DVec3::Z).try_normalize().unwrap_or(DVec3::Y);
            let side = if across.dot(own.vel_ned_mps) < 0.0 {
                -1.0
            } else {
                1.0
            };
            let notch = own.pos_ned_m + across * side * 3_000.0 + DVec3::Z * 500.0;
            (AiTactic::Evade, notch, 260.0, true)
        } else if rear_threat {
            if ((self.clock_s * 0.2) as i64) % 2 == 0 {
                self.evade_side = 1.0;
            } else {
                self.evade_side = -1.0;
            }
            let right = (own.att * DVec3::Y) * self.evade_side;
            let break_pt = own.pos_ned_m + right * 1_500.0 + DVec3::new(0.0, 0.0, -300.0);
            (AiTactic::Evade, break_pt, 225.0, true)
        } else if let (Some(tp), Some(tv)) = (sit.target_pos_ned, sit.target_vel_ned) {
            let rel = tp - own.pos_ned_m;
            let range = rel.length();
            if range < 5_500.0 {
                // Close-in attack: compute ballistic gun lead when inside 1.8 km, else pure/lead intercept.
                let aim = if range < 1_800.0 {
                    // A pilot's hand wanders a little about the right point.
                    let (a, b) = (self.clock_s * 1.7, self.clock_s * 2.3);
                    let wander = (own.att * DVec3::new(0.0, a.sin(), b.cos())) * range;
                    sit.gun_aim_ned.unwrap_or(tp) + wander * hand.wander_rad
                } else {
                    tp + tv * (range / 420.0).min(4.0)
                };

                // Weapon employment logic (honest sensor & geometry checks).
                let aim_body = own.att.conjugate() * (aim - own.pos_ned_m);
                let aim_dist = aim_body.length().max(1.0);
                let off_aim_rad = (aim_body.x / aim_dist).clamp(-1.0, 1.0).acos();

                if sit.aim9_count > 0
                    && sit.seeker.in_shoot_zone
                    && self.missile_cooldown_s <= 0.0
                    && range > 900.0
                    && range < 4_800.0
                {
                    weapons.fire_missile = true;
                    self.missile_cooldown_s = hand.missile_rest_s;
                }

                // Short bursts, and only with the nose on the aim point: the
                // drum holds five seconds of fire.
                let on_target_rad = HIT_HALF_SIZE_M / range + 0.002;
                self.gun_rest_s = (self.gun_rest_s - dt_s).max(0.0);
                if sit.gun_aim_ned.is_some()
                    && self.gun_rest_s <= 0.0
                    && range < 1_000.0
                    && off_aim_rad < on_target_rad
                {
                    self.gun_burst_s = BURST_S;
                    self.gun_rest_s = BURST_S + hand.burst_rest_s;
                }
                weapons.fire_gun = self.gun_burst_s > 0.0
                    && sit.gun_rounds > 0
                    && off_aim_rad < 3.0 * on_target_rad;

                // In tail chase, match speed near gun range and close faster farther out.
                let target_spd = if range < 1_800.0 && tv.dot(rel) > 0.0 {
                    let closing = (range - 500.0) * 0.12;
                    (tv.dot(rel.normalize()) + closing).clamp(165.0, 270.0)
                } else if range < 700.0 {
                    195.0
                } else {
                    240.0
                };
                (AiTactic::Attack, aim, target_spd, range > 900.0)
            } else {
                if sit.aim120_ready && self.missile_cooldown_s <= 0.0 {
                    weapons.fire_aim120 = true;
                    self.missile_cooldown_s = AIM120_REST_S;
                }
                let lead_t = (range / 450.0).min(6.0);
                let aim = tp + tv * lead_t;
                (AiTactic::Intercept, aim, 270.0, true)
            }
        } else if let Some(goal) = self.bound_for_ned {
            (AiTactic::Patrol, goal, TRANSIT_MPS, false)
        } else {
            // Smooth circular CAP orbit around patrol anchor.
            let orbit_angle = self.clock_s * 0.08;
            let orbit_r = 2_800.0;
            let wp = DVec3::new(
                self.patrol_anchor_ned.x + orbit_r * orbit_angle.cos(),
                self.patrol_anchor_ned.y + orbit_r * orbit_angle.sin(),
                self.patrol_anchor_ned.z,
            );
            (AiTactic::Patrol, wp, 220.0, false)
        };
        self.tactic = tactic;

        // 4. Bank-to-turn guidance mapped to standard FLCS ControlInputs.
        let mut controls = compute_flight_controls(
            own,
            aim_point_ned,
            desired_speed_mps,
            allow_ab,
            tactic,
            hand.pull,
        );
        let aim_dir = (aim_point_ned - own.pos_ned_m).normalize_or(DVec3::X);
        if tactic == AiTactic::Attack && sit.gun_aim_ned.is_some() {
            if let Some(last) = self.last_aim_dir {
                // Eased, so the wander and a new target do not jerk the stick.
                let rate = ((aim_dir - last) / dt_s).clamp_length_max(0.4);
                self.aim_rate += (rate - self.aim_rate) * (dt_s / 0.25).min(1.0);
            }
            self.last_aim_dir = Some(aim_dir);
            if (own.att * DVec3::X).dot(aim_dir) > 0.82 {
                track_gun(own, aim_dir, self.aim_rate * hand.follow, &mut controls);
            }
        } else {
            self.last_aim_dir = None;
            self.aim_rate = DVec3::ZERO;
        }

        AiDecision {
            tactic,
            controls,
            weapons,
        }
    }
}

/// Height that a jet loses until it flies level: it rolls upright, then pulls
/// about 5.5 G.
fn height_to_level_off_m(own: &AircraftState) -> f64 {
    const PULL_MPS2: f64 = 44.0;
    const ROLL_RAD_S: f64 = 2.5;
    let speed = own.vel_ned_mps.length().max(1.0);
    let sink = own.vel_ned_mps.z.max(0.0);
    let (_, _, roll) = own.euler_rad();
    let level = (1.0 - (sink / speed).powi(2)).max(0.0).sqrt();
    sink * (0.4 + roll.abs() / ROLL_RAD_S) + speed * speed * (1.0 - level) / PULL_MPS2
}

/// Closest that an AI pilot wants to pass another jet, metres, and how long
/// before that it begins to turn away, seconds (estimated).
const PASS_M: f64 = 28.0;
const PASS_S: f64 = 1.6;

/// Turns away from a jet that is about to be hit. Everything else has to wait.
pub fn keep_clear(
    own: &AircraftState,
    others: impl Iterator<Item = (DVec3, DVec3)>,
    controls: &mut ControlInputs,
) {
    if own.agl_m < 60.0 {
        return;
    }
    let mut soonest: Option<(f64, DVec3)> = None;
    for (pos, vel) in others {
        let (gap, closing) = (pos - own.pos_ned_m, vel - own.vel_ned_mps);
        let when = -gap.dot(closing) / closing.length_squared().max(1.0);
        if !(0.0..PASS_S).contains(&when) {
            continue;
        }
        let miss = gap + closing * when;
        if miss.length() < PASS_M && soonest.is_none_or(|(s, _)| when < s) {
            soonest = Some((when, miss));
        }
    }
    let Some((_, miss)) = soonest else { return };
    let up = own.att * DVec3::NEG_Z;
    let away = own.att.conjugate() * (-miss).try_normalize().unwrap_or(up);
    let bank_err = away.y.atan2(-away.z);
    // Pulling moves a jet faster than rolling first and pushing.
    let pull = bank_err.abs() < 100f64.to_radians();
    controls.pitch = if pull { 0.85 } else { -0.35 };
    controls.roll = if pull {
        (bank_err * 1.6 - own.omega_body_rad_s.x * 0.35).clamp(-1.0, 1.0)
    } else {
        0.0
    };
}

/// Holds the nose on a moving aim point: turns as fast as the point does, plus
/// a share of what is still missing, with the lift vector pointing that way.
fn track_gun(own: &AircraftState, aim_dir: DVec3, aim_rate: DVec3, out: &mut ControlInputs) {
    /// Share of the error taken out per second.
    const CLOSE_PER_S: f64 = 1.6;
    let nose = own.att * DVec3::X;
    let turn = aim_rate + (aim_dir - nose) * CLOSE_PER_S;
    let lift_ned = turn * own.tas_mps - DVec3::Z * crate::GRAVITY_MPS2;
    let lift = own.att.conjugate() * lift_ned;
    let bank_err = lift.y.atan2(-lift.z);
    let g = (-lift.z / crate::GRAVITY_MPS2).clamp(-0.5, 7.5);
    let rates = own.omega_body_rad_s;
    out.roll = (bank_err * 1.6 - rates.x * 0.35).clamp(-1.0, 1.0);
    // The stick asks for g beyond 1.
    out.pitch = ((g - 1.0) / 8.0).clamp(-0.3, 0.8);
    out.yaw = (own.att.conjugate() * (aim_dir - nose)).y.clamp(-0.1, 0.1) * 2.0;
}

/// Converts a desired 3D NED aim point and airspeed into standard FLCS stick & throttle commands.
fn compute_flight_controls(
    own: &AircraftState,
    aim_ned: DVec3,
    desired_tas_mps: f64,
    allow_ab: bool,
    tactic: AiTactic,
    pull: f64,
) -> ControlInputs {
    let rel_body = own.att.conjugate() * (aim_ned - own.pos_ned_m);
    let dist = rel_body.length().max(1.0);
    let dir_b = rel_body / dist; // +X forward, +Y right, +Z down

    // Angle between nose (+X) and desired vector in body frame.
    let off_nose = dir_b.x.clamp(-1.0, 1.0).acos();
    let (_, pitch_euler, roll_euler) = own.euler_rad();

    let (roll_cmd, pitch_cmd) = if tactic == AiTactic::TerrainAvoid {
        // Wings level and crisp nose-up pull until climbing safely.
        let r = (-roll_euler * 1.8 - own.omega_body_rad_s.x * 0.45).clamp(-1.0, 1.0);
        // Pulled on its back, a jet only dives harder.
        let p = if roll_euler.abs() < 80f64.to_radians() {
            ((22f64.to_radians() - pitch_euler) * 2.5).clamp(0.15, 0.95)
        } else {
            0.0
        };
        (r, p)
    } else if off_nose < 12f64.to_radians() {
        // Fine tracking mode: small wings-level roll + direct pitch/yaw alignment for gun tracking.
        let desired_bank = (dir_b.y * 9.0).clamp(-0.9, 0.9);
        let r =
            ((desired_bank - roll_euler) * 1.4 - own.omega_body_rad_s.x * 0.35).clamp(-1.0, 1.0);
        let p = (-dir_b.z * 9.0 - own.omega_body_rad_s.y * 0.30).clamp(-0.6, 0.85);
        (r, p)
    } else {
        // Bank-to-turn: align aircraft lift vector (-Z body) toward target direction in YZ plane.
        let bank_err = dir_b.y.atan2(-dir_b.z);
        let r = (bank_err * 1.35 - own.omega_body_rad_s.x * 0.32).clamp(-1.0, 1.0);
        // Pull hard only once lift vector is roughly aligned with the target (avoids diving turns).
        let align = bank_err.cos().max(0.0);
        let pull_gain = if tactic == AiTactic::Evade {
            (pull + 0.07).min(0.95)
        } else {
            pull
        };
        let p = ((off_nose * 1.6).min(1.0) * align * pull_gain - own.omega_body_rad_s.y * 0.18)
            .clamp(-0.35, 0.85);
        (r, p)
    };

    // Guard against low-speed stall: ease off pitch pull and push full throttle below 115 m/s.
    let stall_guard = if own.tas_mps < 115.0 { 0.35 } else { 1.0 };
    let pitch_final = (pitch_cmd * stall_guard).clamp(-0.4, 0.85);
    let yaw_cmd = (dir_b.y * 2.0).clamp(-0.3, 0.3);

    // Energy-aware throttle + speedbrake controller.
    let spd_err = desired_tas_mps - own.tas_mps;
    let max_thr = if allow_ab || own.tas_mps < 145.0 {
        1.0
    } else {
        0.74 // stay just below military detent (no AB plume)
    };
    let throttle = (0.68 + spd_err * 0.012).clamp(0.15, max_thr);
    let airbrake = if spd_err < -55.0 && tactic == AiTactic::Attack {
        0.8
    } else {
        0.0
    };

    ControlInputs {
        pitch: pitch_final,
        roll: roll_cmd,
        yaw: yaw_cmd,
        throttle,
        airbrake,
        gear_down: false,
        brake_l: 0.0,
        brake_r: 0.0,
        canopy_open: false,
        tailhook_down: false,
        fbw_mode: FbwMode::Normal,
        ..ControlInputs::default()
    }
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::SIM_DT_S;
    use crate::aircraft::{step_aircraft, test_jets as jets};

    #[test]
    fn ai_pursues_target_using_real_flight_model_without_cheating() {
        for spec in jets() {
            let mut ai_state = AircraftState::airborne(
                &spec,
                DVec3::new(0.0, 0.0, -3000.0),
                0.0, // facing north
                230.0,
                0.65,
                0.75,
            );
            let mut pilot = AiPilot::new(DVec3::new(0.0, 0.0, -3000.0));
            // Target starts 3.5 km to the east and flies gently north-east.
            let mut tgt_pos = DVec3::new(1500.0, 3500.0, -3000.0);
            let tgt_vel = DVec3::new(160.0, 40.0, 0.0);
            let start_dist = (tgt_pos - ai_state.pos_ned_m).length();
            let ground = |_: f64, _: f64| 0.0;

            for _ in 0..(18 * 120) {
                tgt_pos += tgt_vel * SIM_DT_S;
                let sit = AiSituation {
                    target_pos_ned: Some(tgt_pos),
                    target_vel_ned: Some(tgt_vel),
                    incoming_missile_pos_ned: None,
                    radar_missile_pos_ned: None,
                    aim120_ready: false,
                    seeker: SeekerStatus::default(),
                    gun_aim_ned: None,
                    gun_rounds: 511,
                    aim9_count: 2,
                    flares: 30,
                };
                let dec = pilot.step(&ai_state, &sit, &ground, SIM_DT_S);
                step_aircraft(
                    &spec,
                    &mut ai_state,
                    &dec.controls,
                    DVec3::ZERO,
                    &ground,
                    SIM_DT_S,
                );
                assert!(ai_state.altitude_m() > 500.0, "AI crashed while pursuing");
                assert!(
                    ai_state.nz_g < 10.5 && ai_state.nz_g > -4.0,
                    "G limit violated: {}",
                    ai_state.nz_g
                );
            }
            let end_dist = (tgt_pos - ai_state.pos_ned_m).length();
            assert!(
                end_dist < start_dist * 0.65,
                "AI failed to close range: start={start_dist:.0}, end={end_dist:.0}"
            );
        }
    }

    #[test]
    fn ai_evades_incoming_missile_cuts_ab_and_deploys_flares() {
        for spec in jets() {
            let ai_state = AircraftState::airborne(
                &spec,
                DVec3::new(0.0, 0.0, -3000.0),
                0.0,
                230.0,
                0.65,
                1.0,
            );
            let mut pilot = AiPilot::new(DVec3::new(0.0, 0.0, -3000.0));
            let sit = AiSituation {
                target_pos_ned: Some(DVec3::new(-3000.0, 0.0, -3000.0)),
                target_vel_ned: Some(DVec3::new(230.0, 0.0, 0.0)),
                incoming_missile_pos_ned: Some(DVec3::new(-1800.0, 100.0, -3000.0)),
                radar_missile_pos_ned: None,
                aim120_ready: false,
                seeker: SeekerStatus::default(),
                gun_aim_ned: None,
                gun_rounds: 511,
                aim9_count: 2,
                flares: 30,
            };
            let ground = |_: f64, _: f64| 0.0;
            let dec = pilot.step(&ai_state, &sit, &ground, SIM_DT_S);
            assert_eq!(dec.tactic, AiTactic::Evade);
            assert!(dec.weapons.deploy_flare);
            assert!(
                dec.controls.throttle < 0.75,
                "AI should cut AB when evading IR missile"
            );
        }
    }

    #[test]
    fn ai_stays_across_the_beam_of_a_radar_missile_until_the_end() {
        for spec in jets() {
            let own = AircraftState::airborne(&spec, DVec3::Z * -3000.0, 0.0, 250.0, 0.65, 0.75);
            let mut pilot = AiPilot::new(own.pos_ned_m);
            // 2 km to the east: the jet already flies across its path.
            let missile = own.pos_ned_m + DVec3::Y * 2_000.0;
            let sit = AiSituation {
                target_pos_ned: None,
                target_vel_ned: None,
                incoming_missile_pos_ned: None,
                radar_missile_pos_ned: Some(missile),
                aim120_ready: false,
                seeker: SeekerStatus::default(),
                gun_aim_ned: None,
                gun_rounds: 511,
                aim9_count: 2,
                flares: 30,
            };
            let dec = pilot.step(&own, &sit, &|_, _| 0.0, SIM_DT_S);
            assert_eq!(dec.tactic, AiTactic::Evade);
            assert!(dec.weapons.deploy_flare, "chaff works here");
            assert!(dec.controls.roll.abs() < 0.3, "{}", dec.controls.roll);
        }
    }

    #[test]
    fn avoids_a_ridge_between_the_jet_and_the_lookahead_endpoint() {
        for spec in jets() {
            let mut own =
                AircraftState::airborne(&spec, DVec3::new(0., 0., -2000.), 0., 240., 0.65, 1.);
            own.agl_m = 2000.;
            let mut pilot = AiPilot::new(own.pos_ned_m);
            let sit = AiSituation::default();
            assert_eq!(
                pilot.step(&own, &sit, &|_, _| 0., SIM_DT_S).tactic,
                AiTactic::Patrol
            );
            let ridge = |_: f64, z: f64| {
                if (-520.0..-320.0).contains(&z) {
                    2100.
                } else {
                    0.
                }
            };
            assert_eq!(
                pilot.step(&own, &sit, &ridge, SIM_DT_S).tactic,
                AiTactic::TerrainAvoid
            );
        }
    }

    #[test]
    fn ai_recovers_from_steep_dive_before_terrain() {
        for spec in jets() {
            let mut ai_state = AircraftState::airborne(
                &spec,
                DVec3::new(0.0, 0.0, -1800.0),
                0.0,
                240.0,
                0.65,
                0.75,
            );
            ai_state.att = crate::frames::quat_from_euler_ned(0.0, -30f64.to_radians(), 0.0);
            ai_state.vel_ned_mps = ai_state.att * DVec3::new(240.0, 0.0, 0.0);
            let mut pilot = AiPilot::new(DVec3::new(0.0, 0.0, -3000.0));
            let ground = |_: f64, _: f64| 1200.0;
            let sit = AiSituation {
                target_pos_ned: None,
                target_vel_ned: None,
                incoming_missile_pos_ned: None,
                radar_missile_pos_ned: None,
                aim120_ready: false,
                seeker: SeekerStatus::default(),
                gun_aim_ned: None,
                gun_rounds: 511,
                aim9_count: 2,
                flares: 30,
            };
            for _ in 0..(8 * 120) {
                let dec = pilot.step(&ai_state, &sit, &ground, SIM_DT_S);
                step_aircraft(
                    &spec,
                    &mut ai_state,
                    &dec.controls,
                    DVec3::ZERO,
                    &ground,
                    SIM_DT_S,
                );
                assert!(!ai_state.gear.crashed, "AI crashed into terrain!");
                assert!(
                    ai_state.altitude_m() > 1210.0,
                    "alt={}",
                    ai_state.altitude_m()
                );
            }
            assert!(ai_state.climb_rate_mps() > 0.0);
        }
    }
}
