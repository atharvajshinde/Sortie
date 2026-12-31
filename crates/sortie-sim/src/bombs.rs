//! Free-fall bombs and the continuously computed impact point (CCIP).

use glam::{DQuat, DVec3};

use crate::GRAVITY_MPS2;
use crate::atmosphere::AtmosphereSample;
use crate::stores::StoreKind;
use crate::table::Table1D;

/// Specification of a free-fall bomb.
#[derive(Debug, Clone, PartialEq)]
pub struct BombSpec {
    /// Mass in kg.
    pub mass_kg: f64,
    /// Body diameter in metres.
    pub diameter_m: f64,
    /// Zero-lift drag coefficient over Mach number (`estimated`).
    pub cd_mach: Table1D,
    /// Speed the ejector gives it, away from the rack, m/s (`estimated`).
    pub eject_mps: f64,
    /// Time after release until the fuze arms, seconds (`estimated`).
    pub arm_delay_s: f64,
    /// Radius within which the blast damages aircraft, metres (`estimated`).
    pub blast_radius_m: f64,
    /// Radius of the drawn explosion, metres (artistic).
    pub fireball_radius_m: f64,
}

impl BombSpec {
    /// Mk 82 low-drag general-purpose bomb with conical fins. Published:
    /// 510 lb (231 kg), 10.75 in (0.273 m). The rest is estimated.
    pub fn mk82() -> Self {
        Self {
            mass_kg: 231.0,
            diameter_m: 0.273,
            cd_mach: Table1D::new(vec![
                (0.0, 0.12),
                (0.80, 0.13),
                (0.95, 0.22),
                (1.10, 0.36),
                (1.50, 0.33),
                (2.00, 0.29),
            ]),
            eject_mps: 3.0,
            arm_delay_s: 2.0,
            blast_radius_m: 60.0,
            fireball_radius_m: 26.0,
        }
    }

    fn accel(&self, pos_ned_m: DVec3, vel_ned_mps: DVec3, wind_ned_mps: DVec3) -> DVec3 {
        self.accel_of(1.0, pos_ned_m, vel_ned_mps, wind_ned_mps)
    }

    /// The same for something that the air slows `more` times as much.
    fn accel_of(
        &self,
        more: f64,
        pos_ned_m: DVec3,
        vel_ned_mps: DVec3,
        wind_ned_mps: DVec3,
    ) -> DVec3 {
        let through_air = vel_ned_mps - wind_ned_mps;
        let atmo = AtmosphereSample::at_altitude(-pos_ned_m.z);
        let speed = through_air.length();
        let area = 0.25 * std::f64::consts::PI * self.diameter_m * self.diameter_m;
        let cd = self.cd_mach.eval(atmo.mach(speed));
        let drag = 0.5 * atmo.density_kg_m3 * speed * cd * area / self.mass_kg * more;
        DVec3::new(0.0, 0.0, GRAVITY_MPS2) - through_air * drag
    }

    /// Velocity just after release from an aircraft flying at `vel_ned_mps`.
    fn release_velocity(&self, vel_ned_mps: DVec3, att: DQuat) -> DVec3 {
        vel_ned_mps + att * DVec3::new(0.0, 0.0, self.eject_mps)
    }
}

/// One falling bomb.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bomb {
    /// Deterministic id assigned by the world.
    pub id: u64,
    /// Aircraft that dropped it.
    pub shooter_id: u32,
    /// Position in NED metres.
    pub pos_ned_m: DVec3,
    /// Velocity in NED m/s.
    pub vel_ned_mps: DVec3,
    /// Body FRD to NED; the fins turn the nose into the airflow.
    pub att: DQuat,
    /// Time since release, seconds.
    pub age_s: f64,
    /// What falls: whatever is thrown off a jet falls like a bomb.
    pub kind: StoreKind,
    /// Its fuse is live after so many seconds; never if infinite.
    pub arm_s: f64,
    /// It was meant to hit something.
    pub aimed: bool,
}

impl Bomb {
    /// Drops a bomb from `store_body_m` on an aircraft.
    pub fn release(
        spec: &BombSpec,
        shooter_id: u32,
        store_body_m: DVec3,
        pos_ned_m: DVec3,
        vel_ned_mps: DVec3,
        att: DQuat,
    ) -> Self {
        Self {
            id: 0,
            shooter_id,
            pos_ned_m: pos_ned_m + att * store_body_m,
            vel_ned_mps: spec.release_velocity(vel_ned_mps, att),
            att,
            age_s: 0.0,
            kind: StoreKind::Mk82,
            arm_s: spec.arm_delay_s,
            aimed: true,
        }
    }

    /// Something of this kind that is only thrown off, and never explodes.
    pub fn jettison(
        spec: &BombSpec,
        (shooter_id, kind): (u32, StoreKind),
        store_body_m: DVec3,
        (pos_ned_m, vel_ned_mps, att): (DVec3, DVec3, DQuat),
    ) -> Self {
        Self {
            kind,
            arm_s: f64::INFINITY,
            aimed: false,
            ..Self::release(spec, shooter_id, store_body_m, pos_ned_m, vel_ned_mps, att)
        }
    }

    /// Its fuse is live after `arm_s` seconds.
    pub fn fused(mut self, arm_s: f64) -> Self {
        self.arm_s = arm_s;
        self
    }

    /// It fell by its own weight: nothing pushed it off the rack.
    pub fn unpushed(mut self, spec: &BombSpec) -> Self {
        self.vel_ned_mps -= self.att * DVec3::new(0.0, 0.0, spec.eject_mps);
        self
    }

    /// Attaches a world id to a released bomb.
    pub fn with_id(mut self, id: u64) -> Self {
        self.id = id;
        self
    }
}

/// A bomb that has reached the ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BombImpact {
    /// Aircraft that dropped it.
    pub shooter_id: u32,
    /// Where it struck, NED metres.
    pub pos_ned_m: DVec3,
    /// False if the fuze had not armed yet, so it did not explode.
    pub armed: bool,
    /// It was meant to hit something.
    pub aimed: bool,
}

/// Fraction of the segment `a -> b` at which it meets the ground, if `b` is
/// below it.
pub(crate) fn ground_crossing<F>(a: DVec3, b: DVec3, ground_height_m: &F) -> Option<f64>
where
    F: Fn(f64, f64) -> f64,
{
    let above = |p: DVec3| -p.z - ground_height_m(p.y, -p.x);
    let hb = above(b);
    (hb <= 0.0).then(|| {
        let ha = above(a);
        if ha > hb {
            (ha / (ha - hb)).clamp(0.0, 1.0)
        } else {
            0.0
        }
    })
}

/// Advances every bomb by `dt_s` and removes those that struck the ground.
pub fn step_bombs<F, W>(
    spec: &BombSpec,
    bombs: &mut Vec<Bomb>,
    wind_ned_mps: &W,
    ground_height_m: &F,
    dt_s: f64,
) -> Vec<BombImpact>
where
    F: Fn(f64, f64) -> f64,
    W: Fn(DVec3) -> DVec3,
{
    let mut impacts = Vec::new();
    bombs.retain_mut(|b| {
        let from = b.pos_ned_m;
        let wind = wind_ned_mps(from);
        b.vel_ned_mps += spec.accel_of(b.kind.drag_beside_mk82(), from, b.vel_ned_mps, wind) * dt_s;
        b.pos_ned_m += b.vel_ned_mps * dt_s;
        b.age_s += dt_s;
        // Weathercock with a 0.6 s time constant.
        let nose = b.att * DVec3::X;
        let turn = DQuat::from_rotation_arc(nose, (b.vel_ned_mps - wind).normalize_or(nose));
        b.att = (DQuat::IDENTITY.slerp(turn, (dt_s / 0.6).min(1.0)) * b.att).normalize();
        match ground_crossing(from, b.pos_ned_m, ground_height_m) {
            Some(t) => {
                impacts.push(BombImpact {
                    shooter_id: b.shooter_id,
                    pos_ned_m: from.lerp(b.pos_ned_m, t),
                    armed: b.age_s >= b.arm_s,
                    aimed: b.aimed,
                });
                false
            }
            None => true,
        }
    });
    impacts
}

/// Predicted impact of a bomb released now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImpactPoint {
    /// Where it would strike, NED metres.
    pub pos_ned_m: DVec3,
    /// Time of fall in seconds.
    pub fall_s: f64,
    /// True if it would have armed by then.
    pub arms: bool,
}

/// Longest fall that [`predict_impact`] follows, seconds.
const MAX_FALL_S: f64 = 120.0;

/// Where a bomb released now from `store_body_m` would land, or `None` if
/// it would still be falling after two minutes.
pub fn predict_impact<F, W>(
    spec: &BombSpec,
    store_body_m: DVec3,
    pos_ned_m: DVec3,
    vel_ned_mps: DVec3,
    att: DQuat,
    wind_ned_mps: &W,
    ground_height_m: &F,
) -> Option<ImpactPoint>
where
    F: Fn(f64, f64) -> f64,
    W: Fn(DVec3) -> DVec3,
{
    const DT_S: f64 = 0.05;
    let mut p = pos_ned_m + att * store_body_m;
    let mut v = spec.release_velocity(vel_ned_mps, att);
    let mut t = 0.0;
    while t < MAX_FALL_S {
        // Midpoint step, so the coarse steps agree with the 120 Hz fall.
        let a = spec.accel(p, v, wind_ned_mps(p));
        let mid = v + a * (0.5 * DT_S);
        let next = p + mid * DT_S;
        if let Some(f) = ground_crossing(p, next, ground_height_m) {
            let fall_s = t + f * DT_S;
            return Some(ImpactPoint {
                pos_ned_m: p.lerp(next, f),
                fall_s,
                arms: fall_s >= spec.arm_delay_s,
            });
        }
        let half = p + mid * (0.5 * DT_S);
        v += spec.accel(half, mid, wind_ned_mps(half)) * DT_S;
        p = next;
        t += DT_S;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SIM_DT_S, frames};

    fn still(_: DVec3) -> DVec3 {
        DVec3::ZERO
    }

    /// Rolling ground 200 to 500 m high.
    fn hills(x: f64, z: f64) -> f64 {
        350.0 + 150.0 * (x / 900.0).sin() * (z / 700.0).cos()
    }

    fn fall(pitch_deg: f64, speed: f64, alt: f64) -> (ImpactPoint, BombImpact, f64) {
        let spec = BombSpec::mk82();
        let att = frames::quat_from_euler_ned(0.6, pitch_deg.to_radians(), 0.2);
        let pos = DVec3::new(100.0, -300.0, -alt);
        let vel = att * DVec3::new(speed, 0.0, 0.0);
        let at = DVec3::new(-0.3, 0.15, 1.257);
        let guess =
            predict_impact(&spec, at, pos, vel, att, &still, &hills).expect("reaches the ground");
        let mut bombs = vec![Bomb::release(&spec, 1, at, pos, vel, att)];
        let mut t = 0.0;
        loop {
            let hit = step_bombs(&spec, &mut bombs, &still, &hills, SIM_DT_S);
            t += SIM_DT_S;
            if let Some(h) = hit.first() {
                assert!(bombs.is_empty());
                return (guess, *h, t);
            }
            assert!(t < 90.0, "never landed");
        }
    }

    #[test]
    fn wind_carries_the_bomb_and_the_prediction_alike() {
        let spec = BombSpec::mk82();
        let (pos, vel) = (DVec3::new(0.0, 0.0, -2500.0), DVec3::new(230.0, 0.0, 0.0));
        let east = |_: DVec3| DVec3::new(0.0, 12.0, 0.0);
        let flat = |_: f64, _: f64| 0.0;
        let guess = predict_impact(&spec, DVec3::ZERO, pos, vel, DQuat::IDENTITY, &east, &flat)
            .expect("reaches the ground");
        let mut bombs = vec![Bomb::release(
            &spec,
            1,
            DVec3::ZERO,
            pos,
            vel,
            DQuat::IDENTITY,
        )];
        let mut hits = Vec::new();
        while hits.is_empty() {
            hits = step_bombs(&spec, &mut bombs, &east, &flat, SIM_DT_S);
        }
        assert!(guess.pos_ned_m.y > 5.0, "drift {:.1} m", guess.pos_ned_m.y);
        assert!((hits[0].pos_ned_m - guess.pos_ned_m).length() < 5.0);
    }

    #[test]
    fn ccip_matches_where_the_bomb_lands() {
        for (pitch, speed, alt) in [
            (0.0, 230.0, 1500.0),
            (-30.0, 250.0, 2500.0),
            (-5.0, 320.0, 900.0),
            (20.0, 240.0, 1200.0),
            (0.0, 420.0, 6000.0),
        ] {
            let (guess, real, t) = fall(pitch, speed, alt);
            let miss = guess.pos_ned_m.distance(real.pos_ned_m);
            assert!(
                miss < 8.0,
                "{pitch} deg {speed} m/s {alt} m: off by {miss:.1} m"
            );
            assert!((guess.fall_s - t).abs() < 0.05);
        }
    }

    #[test]
    fn drag_shortens_the_vacuum_range_only_a_little() {
        let spec = BombSpec::mk82();
        let flat = |_: f64, _: f64| 0.0;
        let vel = DVec3::new(230.0, 0.0, 0.0);
        let hit = predict_impact(
            &spec,
            DVec3::ZERO,
            DVec3::new(0.0, 0.0, -1500.0),
            vel,
            DQuat::IDENTITY,
            &still,
            &flat,
        )
        .expect("lands");
        let v0 = spec.eject_mps;
        let fall = (-v0 + (v0 * v0 + 2.0 * GRAVITY_MPS2 * 1500.0).sqrt()) / GRAVITY_MPS2;
        let ratio = hit.pos_ned_m.x / (230.0 * fall);
        assert!((0.90..0.995).contains(&ratio), "ratio {ratio:.3}");
    }

    #[test]
    fn a_low_release_does_not_arm() {
        let spec = BombSpec::mk82();
        for (height, arms) in [(15.0, false), (600.0, true)] {
            let pos = DVec3::new(0.0, 0.0, -height);
            let vel = DVec3::new(230.0, 0.0, 0.0);
            let flat = |_: f64, _: f64| 0.0;
            let guess =
                predict_impact(&spec, DVec3::ZERO, pos, vel, DQuat::IDENTITY, &still, &flat)
                    .expect("lands");
            let mut bombs = vec![Bomb::release(
                &spec,
                1,
                DVec3::ZERO,
                pos,
                vel,
                DQuat::IDENTITY,
            )];
            let mut hits = Vec::new();
            while !bombs.is_empty() {
                hits.extend(step_bombs(&spec, &mut bombs, &still, &flat, SIM_DT_S));
            }
            assert_eq!((guess.arms, hits[0].armed), (arms, arms), "{height} m");
        }
    }

    #[test]
    fn the_nose_follows_the_fall() {
        let spec = BombSpec::mk82();
        let mut b = vec![Bomb::release(
            &spec,
            1,
            DVec3::ZERO,
            DVec3::new(0.0, 0.0, -5000.0),
            DVec3::new(200.0, 0.0, 0.0),
            DQuat::IDENTITY,
        )];
        for _ in 0..(15 * 120) {
            step_bombs(&spec, &mut b, &still, &|_, _| 0.0, SIM_DT_S);
        }
        let nose = b[0].att * DVec3::X;
        assert!(nose.dot(b[0].vel_ned_mps.normalize()) > 0.99);
    }
}
