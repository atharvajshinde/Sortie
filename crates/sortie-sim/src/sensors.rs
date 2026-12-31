//! Deterministic airborne radar scanning, RWR bearing and ballistic lead computation.
//!
//! All contacts are derived strictly from real simulated aircraft states —
//! never fabricated placeholders.

use glam::{DQuat, DVec3};

use crate::echo::Echo;
use crate::gun::{BodyPose, GunSpec, Projectile, heun_step_projectile, nominal_round};

/// Default APG-68-like air-to-air radar scan envelope for F-16C.
pub const DEFAULT_RADAR_RANGE_M: f64 = 35_000.0;
/// Radar horizontal half-scan angle (`±60 deg`).
pub const RADAR_MAX_AZ_RAD: f64 = 60.0 * std::f64::consts::PI / 180.0;
/// Radar vertical half-scan angle (`±30 deg`).
pub const RADAR_MAX_EL_RAD: f64 = 30.0 * std::f64::consts::PI / 180.0;

/// Minimal target kinematics fed into radar scanning.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SensorTarget {
    /// Stable entity identifier.
    pub id: u32,
    /// Target world position in NED metres.
    pub pos_ned_m: DVec3,
    /// Target world velocity in NED m/s.
    pub vel_ned_mps: DVec3,
    /// True if friendly.
    pub friendly: bool,
    /// True if still airborne / active.
    pub alive: bool,
    /// How strongly it echoes the radar.
    pub echo: Echo,
}

/// One real aircraft detected inside the player's radar cone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RadarContactSim {
    /// Target entity identifier.
    pub id: u32,
    /// Bearing from nose in body FRD radians (`+` right).
    pub azimuth_rad: f64,
    /// Elevation from nose in body FRD radians (`+` up).
    pub elevation_rad: f64,
    /// Slant range in metres.
    pub range_m: f64,
    /// Closing speed in m/s (`+` = closing).
    pub closure_mps: f64,
    /// True if currently designated / locked.
    pub locked: bool,
    /// True if identified as friendly.
    pub friendly: bool,
    /// Its noise hides how far it is. Range and closure are then what they
    /// really are, and nobody may show or use them.
    pub jammed: bool,
    /// It is out of sight, and shown where it should be by now.
    pub remembered: bool,
}

/// Where a radar looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Volume {
    /// Range against an echo of 1 m^2.
    pub range_m: f64,
    /// What it reaches beyond that because it dwells longer, or less because
    /// it sends weakly.
    pub gain: f64,
    /// To either side of the nose.
    pub side_rad: f64,
    /// From the lowest to the highest place, from the nose.
    pub up_rad: (f64, f64),
    /// The same above the horizon, if that counts too.
    pub above_horizon_rad: Option<(f64, f64)>,
}

impl Volume {
    /// Everything the antenna can see.
    pub const fn search(range_m: f64) -> Self {
        Self {
            range_m,
            gain: 1.0,
            side_rad: RADAR_MAX_AZ_RAD,
            up_rad: (-RADAR_MAX_EL_RAD, RADAR_MAX_EL_RAD),
            above_horizon_rad: None,
        }
    }
}

/// A jet below the radar that comes nearer or goes away more slowly than this
/// over the ground looks like the ground (estimated, as in
/// [`crate::radar_missile`]).
const NOTCH_MPS: f64 = 45.0;
/// The beam must point down this steeply for that, as a sine.
const DOWN_SIN: f64 = 0.035;
/// An ordinary echo is too strong for that any closer.
const CLUTTER_ENDS_M: f64 = 4_000.0;
/// The noise of a jammer is seen from farther than a jet, by this much.
const NOISE_REACH: f64 = 1.5;

/// Tests unobstructed terrain line-of-sight between two NED points by marching
/// samples along the segment and checking altitude against `ground_height_m(render_x, render_z)`.
pub fn has_terrain_los<F>(a_ned: DVec3, b_ned: DVec3, ground_height_m: &F) -> bool
where
    F: Fn(f64, f64) -> f64,
{
    let dist = (b_ned - a_ned).length();
    if dist < 20.0 {
        return true;
    }
    let steps = ((dist / 250.0).ceil() as usize).clamp(8, 64);
    for i in 1..steps {
        let t = i as f64 / steps as f64;
        let p = a_ned.lerp(b_ned, t);
        let alt_m = -p.z;
        // Render coords: x = East = ned.y, z = South = -ned.x.
        let ground_y = ground_height_m(p.y, -p.x);
        if alt_m < ground_y + 2.0 {
            return false;
        }
    }
    true
}

/// Scans `targets` from `(own_pos_ned, own_vel_ned, own_att)` and returns all
/// live targets inside the forward radar volume, near enough for their echo, with unobstructed terrain LOS,
/// sorted deterministically (locked target first, then nearest slant range).
pub fn scan_radar<F>(
    own_pos_ned: DVec3,
    own_vel_ned: DVec3,
    own_att: DQuat,
    targets: &[SensorTarget],
    locked_id: Option<u32>,
    volume: &Volume,
    ground_height_m: &F,
) -> Vec<RadarContactSim>
where
    F: Fn(f64, f64) -> f64,
{
    let att_inv = own_att.conjugate();
    let mut out = Vec::new();
    for t in targets {
        if !t.alive {
            continue;
        }
        let rel_ned = t.pos_ned_m - own_pos_ned;
        let range_m = rel_ned.length();
        let share = t.echo.range_share(-rel_ned);
        let jammed = t.echo.hides_range(range_m);
        let reach_m = volume.range_m
            * if jammed {
                NOISE_REACH
            } else {
                share * volume.gain
            };
        if range_m < 1.0 || range_m > reach_m {
            continue;
        }
        let los_unit = rel_ned / range_m;
        let looks_down = los_unit.z > DOWN_SIN && range_m > CLUTTER_ENDS_M * share;
        if looks_down && !jammed && t.vel_ned_mps.dot(los_unit).abs() < NOTCH_MPS {
            continue;
        }
        let rel_body = att_inv * rel_ned;
        if rel_body.x <= 0.0 {
            continue;
        }
        let az = rel_body.y.atan2(rel_body.x);
        let horiz = rel_body.x.hypot(rel_body.y).max(1e-6);
        let el = (-rel_body.z).atan2(horiz);
        let (low, high) = volume.up_rad;
        if az.abs() > volume.side_rad || el < low || el > high {
            continue;
        }
        let above = -los_unit.z.asin();
        if (volume.above_horizon_rad).is_some_and(|(low, high)| above < low || above > high) {
            continue;
        }
        if !has_terrain_los(own_pos_ned, t.pos_ned_m, ground_height_m) {
            continue;
        }
        let closure_mps = -(t.vel_ned_mps - own_vel_ned).dot(los_unit);
        out.push(RadarContactSim {
            id: t.id,
            azimuth_rad: az,
            elevation_rad: el,
            range_m,
            closure_mps,
            locked: locked_id == Some(t.id),
            friendly: t.friendly,
            jammed,
            remembered: false,
        });
    }
    out.sort_by(|a, b| {
        b.locked
            .cmp(&a.locked)
            .then_with(|| a.range_m.total_cmp(&b.range_m))
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

/// Farthest target the gunsight reckons with, metres.
const GUN_SIGHT_RANGE_M: f64 = 3_000.0;
/// Longest flight of a round it follows, seconds.
const GUN_SIGHT_TOF_S: f64 = 3.5;

/// A target as the gunsight sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GunTarget {
    /// Position in NED metres.
    pub pos_ned_m: DVec3,
    /// Velocity in NED m/s.
    pub vel_ned_mps: DVec3,
    /// Acceleration in NED m/s^2; zero if unknown.
    pub acc_ned_mps2: DVec3,
}

impl GunTarget {
    fn at(&self, t: f64) -> DVec3 {
        self.pos_ned_m + self.vel_ned_mps * t + self.acc_ned_mps2 * (0.5 * t * t)
    }
}

/// What the gunsight shows for a round fired now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GunSight {
    /// The spot beside the target, where it is now, that the round will pass
    /// as far from the target as the spot is. On the target means a hit.
    pub point_ned_m: DVec3,
    /// Closest pass in metres.
    pub miss_m: f64,
    /// Time of flight in seconds.
    pub tof_s: f64,
}

/// Flies `round` with real drag and gravity until it is closest to `target`.
/// Gives the offset from target to round then, and the time.
fn closest_pass(
    spec: &GunSpec,
    mut round: Projectile,
    target: &GunTarget,
    wind_ned_mps: DVec3,
) -> Option<(DVec3, f64)> {
    const DT_S: f64 = 0.02;
    let mut t = 0.0;
    let mut offset = round.pos_ned_m - target.at(0.0);
    while t < GUN_SIGHT_TOF_S {
        heun_step_projectile(spec, &mut round, wind_ned_mps, DT_S);
        let next = round.pos_ned_m - target.at(t + DT_S);
        let step = next - offset;
        // Fraction of this step at which the round is nearest.
        let f = -offset.dot(step) / step.length_squared().max(1e-9);
        if f < 1.0 {
            let f = f.max(0.0);
            return Some((offset + step * f, t + f * DT_S));
        }
        offset = next;
        t += DT_S;
    }
    None
}

fn in_gun_range(shooter: &BodyPose, target: &GunTarget) -> bool {
    let range = (target.pos_ned_m - shooter.pos_ned_m).length();
    (15.0..=GUN_SIGHT_RANGE_M).contains(&range)
}

/// Where a round fired now passes `target`: the pipper of the gunsight.
pub fn gun_sight(
    spec: &GunSpec,
    shooter: &BodyPose,
    target: &GunTarget,
    wind_ned_mps: DVec3,
) -> Option<GunSight> {
    if !in_gun_range(shooter, target) {
        return None;
    }
    let (offset, tof_s) = closest_pass(spec, nominal_round(spec, shooter), target, wind_ned_mps)?;
    Some(GunSight {
        point_ned_m: target.pos_ned_m + offset,
        miss_m: offset.length(),
        tof_s,
    })
}

/// Point to aim the bore at so that a round fired now hits `target`, NED
/// metres, and the time of flight in seconds.
pub fn solve_gun_lead(
    spec: &GunSpec,
    shooter: &BodyPose,
    target: &GunTarget,
    wind_ned_mps: DVec3,
) -> Option<(DVec3, f64)> {
    if !in_gun_range(shooter, target) {
        return None;
    }
    let mut round = nominal_round(spec, shooter);
    let bore = shooter.att * DVec3::X * spec.muzzle_velocity_mps;
    let carried = round.vel_ned_mps - bore;
    let mut aim = target.pos_ned_m;
    let mut tof_s = 0.0;
    for _ in 0..8 {
        let dir = (aim - round.pos_ned_m).try_normalize()?;
        round.vel_ned_mps = carried + dir * spec.muzzle_velocity_mps;
        let (offset, t) = closest_pass(spec, round, target, wind_ned_mps)?;
        tof_s = t;
        if offset.length() < 0.05 {
            break;
        }
        aim -= offset;
    }
    Some((aim, tof_s))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SIM_DT_S;
    use crate::frames;
    use crate::gun::GunTrace;

    #[test]
    fn empty_world_produces_no_contacts() {
        let flat = |_: f64, _: f64| 0.0;
        let contacts = scan_radar(
            DVec3::ZERO,
            DVec3::new(200.0, 0.0, 0.0),
            DQuat::IDENTITY,
            &[],
            None,
            &Volume::search(DEFAULT_RADAR_RANGE_M),
            &flat,
        );
        assert!(contacts.is_empty());
    }

    #[test]
    fn detects_ahead_right_high_target_and_filters_behind() {
        let flat = |_: f64, _: f64| 0.0;
        let own_pos = DVec3::new(0.0, 0.0, -2000.0);
        let own_vel = DVec3::new(250.0, 0.0, 0.0);
        let own_att = frames::quat_from_euler_ned(0.0, 0.0, 0.0);
        let targets = [
            // Ahead 4 km, right 1 km, higher by 500 m, flying toward us at 250 m/s
            SensorTarget {
                id: 1,
                pos_ned_m: DVec3::new(4000.0, 1000.0, -2500.0),
                vel_ned_mps: DVec3::new(-250.0, 0.0, 0.0),
                friendly: false,
                alive: true,
                echo: Echo::default(),
            },
            // Behind us: must not appear on forward radar
            SensorTarget {
                id: 2,
                pos_ned_m: DVec3::new(-2000.0, 0.0, -2000.0),
                vel_ned_mps: DVec3::ZERO,
                friendly: false,
                alive: true,
                echo: Echo::default(),
            },
            // Dead target: must not appear
            SensorTarget {
                id: 3,
                pos_ned_m: DVec3::new(1500.0, 0.0, -2000.0),
                vel_ned_mps: DVec3::ZERO,
                friendly: false,
                alive: false,
                echo: Echo::default(),
            },
        ];
        let res = scan_radar(
            own_pos,
            own_vel,
            own_att,
            &targets,
            Some(1),
            &Volume::search(DEFAULT_RADAR_RANGE_M),
            &flat,
        );
        assert_eq!(res.len(), 1);
        let c = res[0];
        assert_eq!(c.id, 1);
        assert!(c.locked);
        assert!(c.azimuth_rad > 0.0 && c.azimuth_rad < 0.35);
        assert!(c.elevation_rad > 0.0 && c.elevation_rad < 0.2);
        assert!(c.closure_mps > 450.0);
    }

    #[test]
    fn mountain_ridge_blocks_terrain_los_and_radar() {
        // 3,000 m mountain ridge across north = 2,000..3,000 m (render z = -3,000..-2,000).
        let ridge = |_rx: f64, rz: f64| {
            let north = -rz;
            if (2_000.0..=3_000.0).contains(&north) {
                3_000.0
            } else {
                500.0
            }
        };
        let own_pos = DVec3::new(0.0, 0.0, -1_800.0);
        let tgt_pos = DVec3::new(5_000.0, 0.0, -1_800.0);
        assert!(!has_terrain_los(own_pos, tgt_pos, &ridge));
        assert!(has_terrain_los(
            DVec3::new(0.0, 0.0, -3_500.0),
            DVec3::new(5_000.0, 0.0, -3_500.0),
            &ridge
        ));
        let targets = [SensorTarget {
            id: 7,
            pos_ned_m: tgt_pos,
            vel_ned_mps: DVec3::ZERO,
            friendly: false,
            alive: true,
            echo: Echo::default(),
        }];
        let contacts = scan_radar(
            own_pos,
            DVec3::new(220.0, 0.0, 0.0),
            DQuat::IDENTITY,
            &targets,
            None,
            &Volume::search(DEFAULT_RADAR_RANGE_M),
            &ridge,
        );
        assert!(
            contacts.is_empty(),
            "radar must not see through mountain ridge"
        );
    }

    /// Closest pass, metres, of a real round without dispersion that leaves
    /// the muzzle towards `aim`, against a target with steady acceleration.
    fn miss_m(own: &BodyPose, aim: DVec3, tgt: (DVec3, DVec3, DVec3)) -> f64 {
        let mut spec = GunSpec::m61a1_f16c();
        spec.dispersion_rad = 0.0;
        spec.mv_jitter_frac = 0.0;
        let muzzle = own.pos_ned_m + own.att * DVec3::from_array(spec.muzzle_body_m);
        // Turn the jet so that its bore points at the aim point.
        let mut p = nominal_round(&spec, own);
        p.pos_ned_m = muzzle;
        p.vel_ned_mps = own.vel_ned_mps + (aim - muzzle).normalize() * spec.muzzle_velocity_mps;
        let mut best = f64::MAX;
        let mut t = 0.0;
        let dt = 0.001;
        while t < 3.5 {
            heun_step_projectile(&spec, &mut p, DVec3::ZERO, dt);
            t += dt;
            let at = tgt.0 + tgt.1 * t + 0.5 * tgt.2 * t * t;
            best = best.min((p.pos_ned_m - at).length());
        }
        best
    }

    #[test]
    fn rounds_fired_at_the_aim_point_hit_a_steady_target() {
        let mut worst = 0.0_f64;
        for alt in [500.0, 3_000.0, 8_000.0] {
            for range in [400.0, 800.0, 1_200.0] {
                for heading in [0.0_f64, 45.0, 90.0, 180.0] {
                    let own = BodyPose {
                        id: 1,
                        pos_ned_m: DVec3::new(0.0, 0.0, -alt),
                        vel_ned_mps: DVec3::new(230.0, 0.0, 0.0),
                        att: DQuat::IDENTITY,
                        omega_body_rad_s: DVec3::ZERO,
                    };
                    let pos = own.pos_ned_m + DVec3::new(range, 0.0, -20.0);
                    let h = heading.to_radians();
                    let vel = DVec3::new(230.0 * h.cos(), 230.0 * h.sin(), 0.0);
                    let aim = lead(&own, pos, vel, DVec3::ZERO);
                    let miss = miss_m(&own, aim, (pos, vel, DVec3::ZERO));
                    worst = worst.max(miss);
                }
            }
        }
        assert!(worst < 1.0, "worst miss {worst:.2} m");
    }

    fn lead(own: &BodyPose, pos: DVec3, vel: DVec3, acc: DVec3) -> DVec3 {
        let target = GunTarget {
            pos_ned_m: pos,
            vel_ned_mps: vel,
            acc_ned_mps2: acc,
        };
        let spec = GunSpec::m61a1_f16c();
        solve_gun_lead(&spec, own, &target, DVec3::ZERO)
            .expect("in range")
            .0
    }

    #[test]
    fn the_lead_follows_a_turning_target_and_the_pipper_says_how_far_off_a_shot_is() {
        let att = frames::quat_from_euler_ned(0.3, 0.05, 0.8);
        let own = BodyPose {
            id: 1,
            pos_ned_m: DVec3::new(0.0, 0.0, -2_000.0),
            vel_ned_mps: att * DVec3::new(220.0, 0.0, 10.0),
            att,
            omega_body_rad_s: DVec3::new(0.0, 0.25, 0.0),
        };
        let pos = own.pos_ned_m + att * DVec3::new(700.0, 8.0, -12.0);
        // A 6 g turn.
        let (vel, acc) = (DVec3::new(100.0, 190.0, 0.0), DVec3::new(-52.0, 27.0, 0.0));
        let target = GunTarget {
            pos_ned_m: pos,
            vel_ned_mps: vel,
            acc_ned_mps2: acc,
        };
        let spec = GunSpec::m61a1_f16c();
        let aimed = lead(&own, pos, vel, acc);
        // `miss_m` leaves out what the jet's own turn adds at the muzzle.
        let still = BodyPose {
            omega_body_rad_s: DVec3::ZERO,
            ..own
        };
        assert!(miss_m(&still, lead(&still, pos, vel, acc), (pos, vel, acc)) < 1.0);
        assert!((aimed - pos).length() > 50.0, "it leads");

        let shown = gun_sight(&spec, &still, &target, DVec3::ZERO).expect("in range");
        let muzzle = still.pos_ned_m + att * DVec3::from_array(spec.muzzle_body_m);
        let real = miss_m(&still, muzzle + att * DVec3::X * 100.0, (pos, vel, acc));
        assert!((shown.miss_m - real).abs() < 1.0, "{} {real}", shown.miss_m);
    }

    #[test]
    fn the_sight_knows_the_wind() {
        let spec = GunSpec::m61a1_f16c();
        let shot = |aim_with: DVec3| {
            let mut own = BodyPose {
                id: 1,
                pos_ned_m: DVec3::new(0.0, 0.0, -3_000.0),
                vel_ned_mps: DVec3::X * 200.0,
                att: DQuat::IDENTITY,
                omega_body_rad_s: DVec3::ZERO,
            };
            let target = GunTarget {
                pos_ned_m: DVec3::new(1_000.0, 0.0, -3_000.0),
                vel_ned_mps: DVec3::X * 200.0,
                acc_ned_mps2: DVec3::ZERO,
            };
            let across = DVec3::Y * 24.0;
            for _ in 0..4 {
                let (aim, _) = solve_gun_lead(&spec, &own, &target, aim_with).expect("in range");
                let muzzle = own.pos_ned_m + own.att * DVec3::from_array(spec.muzzle_body_m);
                own.att = DQuat::from_rotation_arc(DVec3::X, (aim - muzzle).normalize());
            }
            gun_sight(&spec, &own, &target, across)
                .expect("in range")
                .miss_m
        };
        assert!(shot(DVec3::Y * 24.0) < 0.3, "{}", shot(DVec3::Y * 24.0));
        assert!(shot(DVec3::ZERO) > 3.0, "{}", shot(DVec3::ZERO));
    }

    #[test]
    fn the_funnel_is_where_real_rounds_are() {
        let spec = GunSpec::m61a1_f16c();
        let mut trace = GunTrace::default();
        let mut own = BodyPose {
            id: 1,
            pos_ned_m: DVec3::new(0.0, 0.0, -3_000.0),
            vel_ned_mps: DVec3::new(230.0, 0.0, 0.0),
            att: DQuat::IDENTITY,
            omega_body_rad_s: DVec3::new(0.0, 0.0, 0.3),
        };
        // A flat turn to the right at 0.3 rad/s.
        for i in 0..240 {
            let yaw = f64::from(i) * SIM_DT_S * 0.3;
            own.att = DQuat::from_rotation_z(yaw);
            own.vel_ned_mps = own.att * DVec3::X * 230.0;
            own.pos_ned_m += own.vel_ned_mps * SIM_DT_S;
            trace.step(&spec, &own, DVec3::ZERO, SIM_DT_S);
        }
        let side = |p: &Projectile| (own.att.conjugate() * (p.pos_ned_m - own.pos_ned_m)).y;
        let far = trace.rounds().last().expect("rounds");
        assert!(far.age_s > 1.5);
        // They were fired before the nose came round, so they trail left.
        assert!(side(far) < -100.0, "{}", side(far));
        let sides: Vec<f64> = trace.rounds().map(side).collect();
        assert!(sides.windows(2).all(|w| w[1] < w[0]), "a smooth bend");
    }
}
