//! Deterministic airborne radar scanning, RWR bearing and ballistic lead computation.
//!
//! All contacts are derived strictly from real simulated aircraft states —
//! never fabricated placeholders.

use glam::{DQuat, DVec3};

use crate::GRAVITY_MPS2;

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
}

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
/// live targets inside the forward radar volume with unobstructed terrain LOS,
/// sorted deterministically (locked target first, then nearest slant range).
pub fn scan_radar<F>(
    own_pos_ned: DVec3,
    own_vel_ned: DVec3,
    own_att: DQuat,
    targets: &[SensorTarget],
    locked_id: Option<u32>,
    max_range_m: f64,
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
        if range_m < 1.0 || range_m > max_range_m {
            continue;
        }
        let rel_body = att_inv * rel_ned;
        if rel_body.x <= 0.0 {
            continue;
        }
        let az = rel_body.y.atan2(rel_body.x);
        let horiz = rel_body.x.hypot(rel_body.y).max(1e-6);
        let el = (-rel_body.z).atan2(horiz);
        if az.abs() > RADAR_MAX_AZ_RAD || el.abs() > RADAR_MAX_EL_RAD {
            continue;
        }
        if !has_terrain_los(own_pos_ned, t.pos_ned_m, ground_height_m) {
            continue;
        }
        let los_unit = rel_ned / range_m;
        let closure_mps = -(t.vel_ned_mps - own_vel_ned).dot(los_unit);
        out.push(RadarContactSim {
            id: t.id,
            azimuth_rad: az,
            elevation_rad: el,
            range_m,
            closure_mps,
            locked: locked_id == Some(t.id),
            friendly: t.friendly,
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

/// Computes an EEGS/LCOS ballistic gun intercept point in NED metres and
/// estimated time-of-flight in seconds for a round with `muzzle_speed_mps`
/// (with mild aerodynamic deceleration factor `drag_decel_per_s` ≈ 0.22 /s for 20 mm).
pub fn compute_gun_lead_ned(
    own_pos_ned: DVec3,
    own_vel_ned: DVec3,
    target_pos_ned: DVec3,
    target_vel_ned: DVec3,
    muzzle_speed_mps: f64,
) -> Option<(DVec3, f64)> {
    let rel_pos = target_pos_ned - own_pos_ned;
    let range = rel_pos.length();
    if !(15.0..=3000.0).contains(&range) {
        return None;
    }
    let rel_vel = target_vel_ned - own_vel_ned;
    let mut tof = range / muzzle_speed_mps.max(100.0);
    for _ in 0..4 {
        // Approximate 20 mm M56 speed decay over tof: v_avg ≈ MV * (1 - 0.14 * tof).
        let avg_speed = (muzzle_speed_mps * (1.0 - 0.14 * tof).clamp(0.45, 1.0)).max(200.0);
        let future_rel = rel_pos + rel_vel * tof;
        tof = (future_rel.length() / avg_speed).clamp(0.01, 4.0);
    }
    // Aim above future target position to compensate for gravity drop (-Z is up in NED).
    let aim_ned =
        target_pos_ned + rel_vel * tof + DVec3::new(0.0, 0.0, -0.5 * GRAVITY_MPS2 * tof * tof);
    Some((aim_ned, tof))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frames;

    #[test]
    fn empty_world_produces_no_contacts() {
        let flat = |_: f64, _: f64| 0.0;
        let contacts = scan_radar(
            DVec3::ZERO,
            DVec3::new(200.0, 0.0, 0.0),
            DQuat::IDENTITY,
            &[],
            None,
            DEFAULT_RADAR_RANGE_M,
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
            },
            // Behind us: must not appear on forward radar
            SensorTarget {
                id: 2,
                pos_ned_m: DVec3::new(-2000.0, 0.0, -2000.0),
                vel_ned_mps: DVec3::ZERO,
                friendly: false,
                alive: true,
            },
            // Dead target: must not appear
            SensorTarget {
                id: 3,
                pos_ned_m: DVec3::new(1500.0, 0.0, -2000.0),
                vel_ned_mps: DVec3::ZERO,
                friendly: false,
                alive: false,
            },
        ];
        let res = scan_radar(
            own_pos,
            own_vel,
            own_att,
            &targets,
            Some(1),
            DEFAULT_RADAR_RANGE_M,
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
        }];
        let contacts = scan_radar(
            own_pos,
            DVec3::new(220.0, 0.0, 0.0),
            DQuat::IDENTITY,
            &targets,
            None,
            DEFAULT_RADAR_RANGE_M,
            &ridge,
        );
        assert!(
            contacts.is_empty(),
            "radar must not see through mountain ridge"
        );
    }

    #[test]
    fn gun_lead_leads_crossing_target_and_compensates_gravity() {
        let own_pos = DVec3::new(0.0, 0.0, -1000.0);
        let own_vel = DVec3::new(200.0, 0.0, 0.0);
        let tgt_pos = DVec3::new(1000.0, 0.0, -1000.0);
        let tgt_vel = DVec3::new(200.0, 150.0, 0.0); // Crossing right at 150 m/s
        let (aim, tof) =
            compute_gun_lead_ned(own_pos, own_vel, tgt_pos, tgt_vel, 1050.0).expect("solution");
        assert!(tof > 0.8 && tof < 1.3, "tof={tof}");
        // Aim point should lead right (+Y) and slightly above (-Z) target.
        assert!(aim.y > 100.0, "expected rightward lead, got {}", aim.y);
        assert!(
            aim.z < tgt_pos.z - 2.0,
            "expected gravity compensation, got {}",
            aim.z
        );
    }
}
