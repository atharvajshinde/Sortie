//! AIM-120C radar guidance and its launch zone (`docs/weapons-plan.md`).
//!
//! The missile flies towards where it believes the target is. Until its own
//! seeker can see the target, the radar of the jet that fired it keeps that
//! belief true. Without that help it goes on where the target was heading.
//!
//! ESTIMATED: every figure in this file. None of the real ones are public.

use glam::DVec3;

use crate::atmosphere::AtmosphereSample;
use crate::missile::{Dlz, IrAircraftSource, MissileSpec};
use crate::sensors::has_terrain_los;

/// The missile's own seeker takes over at this range from the target.
pub const SEEKER_RANGE_M: f64 = 12_000.0;
/// A target that comes towards the seeker, or leaves it, more slowly than
/// this looks like the ground behind it.
const NOTCH_MPS: f64 = 45.0;
/// The target is too strong an echo to hide any closer than this.
const BURN_THROUGH_M: f64 = 1_500.0;
/// Half-width of the patch of sky the seeker searches around its belief.
const SEARCH_RAD: f64 = 0.16;
/// The seeker gives up after this long without the target.
const MEMORY_S: f64 = 4.0;

/// What a radar missile knows about its target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RadarGuide {
    /// The aircraft it was fired at.
    pub target_id: u32,
    /// Where it believes the target is, NED metres.
    pub believed_pos_ned_m: DVec3,
    /// How it believes the target moves, NED m/s.
    pub believed_vel_ned_mps: DVec3,
    /// Its own seeker is on, which the target can hear.
    pub active: bool,
    /// Time since the seeker last saw the target.
    pub blind_s: f64,
}

impl RadarGuide {
    /// Fired at `target`, which the jet's radar sees.
    pub fn new(target: &IrAircraftSource) -> Self {
        Self {
            target_id: target.id,
            believed_pos_ned_m: target.pos_ned_m,
            believed_vel_ned_mps: target.vel_ned_mps,
            active: false,
            blind_s: 0.0,
        }
    }

    /// One tick of looking for `target` from the missile's place. `linked` is
    /// whether the jet that fired it still sees the target. False once the
    /// missile has nothing left to follow.
    pub(crate) fn look<F>(
        &mut self,
        pos_ned_m: DVec3,
        target: Option<&IrAircraftSource>,
        linked: bool,
        ground_height_m: &F,
        dt_s: f64,
    ) -> bool
    where
        F: Fn(f64, f64) -> f64,
    {
        self.believed_pos_ned_m += self.believed_vel_ned_mps * dt_s;
        let believed = self.believed_pos_ned_m - pos_ned_m;
        self.active |= believed.length() < SEEKER_RANGE_M;
        let Some(t) = target else {
            return false;
        };
        let sees = if self.active {
            seeker_sees(pos_ned_m, believed, t, ground_height_m)
        } else {
            linked
        };
        if sees {
            self.believed_pos_ned_m = t.pos_ned_m;
            self.believed_vel_ned_mps = t.vel_ned_mps;
            self.blind_s = 0.0;
        } else if self.active {
            self.blind_s += dt_s;
        }
        self.blind_s < MEMORY_S
    }
}

fn seeker_sees<F>(from: DVec3, believed: DVec3, t: &IrAircraftSource, ground_height_m: &F) -> bool
where
    F: Fn(f64, f64) -> f64,
{
    let rel = t.pos_ned_m - from;
    let range = rel.length().max(1.0);
    let los = rel / range;
    if range > SEEKER_RANGE_M * 1.1 {
        return false;
    }
    if range > BURN_THROUGH_M {
        let off = believed.normalize_or(los).dot(los).clamp(-1.0, 1.0).acos();
        let looks_down = los.z > 0.0;
        if off > SEARCH_RAD || (looks_down && t.vel_ned_mps.dot(los).abs() < NOTCH_MPS) {
            return false;
        }
    }
    has_terrain_los(from, t.pos_ned_m, ground_height_m)
}

/// Slowest a missile may be and still catch a jet.
const USEFUL_MPS: f64 = 420.0;
/// Speed of a target that turns and runs.
const RUNNING_MPS: f64 = 300.0;
/// Too close for the missile to turn and arm.
const R_MIN_M: f64 = 1_500.0;

/// From how far `spec` reaches a target, by flying it straight at
/// `altitude_m`: if the target flies on, and if it turns and runs.
/// `closure_mps` is how fast jet and target approach now.
pub fn launch_zone(
    spec: &MissileSpec,
    altitude_m: f64,
    shooter_tas_mps: f64,
    closure_mps: f64,
) -> Dlz {
    const DT_S: f64 = 0.1;
    let atmo = AtmosphereSample::at_altitude(altitude_m);
    let area = spec.ref_area_m2();
    let away_mps = shooter_tas_mps - closure_mps;
    let (mut speed, mut flown, mut t) = (shooter_tas_mps, 0.0_f64, 0.0_f64);
    let (mut r_max_m, mut r_ne_m) = (0.0_f64, 0.0_f64);
    while t < spec.max_flight_time_s {
        let burning = t < spec.burn_time_s;
        if !burning && speed < USEFUL_MPS {
            break;
        }
        let drag = atmo.dynamic_pressure_pa(speed) * area * spec.cd0_mach.eval(atmo.mach(speed));
        let thrust = if burning { spec.thrust_n } else { 0.0 };
        speed += (thrust - drag) / spec.mass_kg(t) * DT_S;
        flown += speed * DT_S;
        t += DT_S;
        r_max_m = r_max_m.max(flown - away_mps * t);
        r_ne_m = r_ne_m.max(flown - RUNNING_MPS * t);
    }
    Dlz {
        r_max_m,
        r_ne_m: r_ne_m.min(r_max_m),
        r_min_m: R_MIN_M,
    }
}

#[cfg(test)]
mod tests {
    use crate::clouds::Clouds;
    use glam::{DQuat, DVec3};

    use super::*;
    use crate::SIM_DT_S;
    use crate::missile::{
        ActiveMissile, Flare, MissileDetonation, MissileScene, MissileTrack, step_missiles,
    };

    const ALTITUDE_M: f64 = 6_000.0;

    fn jet(range_m: f64, vel_ned_mps: DVec3) -> IrAircraftSource {
        IrAircraftSource {
            id: 2,
            pos_ned_m: DVec3::new(range_m, 0.0, -ALTITUDE_M),
            vel_ned_mps,
            forward_ned: vel_ned_mps.normalize_or(DVec3::X),
            afterburner: 0.0,
            rpm_frac: 0.9,
            alive: true,
        }
    }

    fn fired_at(target: &IrAircraftSource) -> ActiveMissile {
        let own = (
            DVec3::new(0.0, 0.0, -ALTITUDE_M),
            DVec3::new(260.0, 0.0, 0.0),
            DQuat::IDENTITY,
        );
        ActiveMissile::launch_radar(1, 1, target, DVec3::new(-0.8, 3.3, 0.5), own)
    }

    /// Flies one missile at `target`, which `steer` turns each tick given the
    /// missile and the time. `linked` says when the jet's radar helps.
    fn fly(
        mut target: IrAircraftSource,
        flares: &[Flare],
        linked: impl Fn(f64) -> bool,
        mut steer: impl FnMut(&mut IrAircraftSource, &ActiveMissile, f64),
    ) -> (MissileDetonation, bool) {
        let (aim9, aim120) = (MissileSpec::aim9m(), MissileSpec::aim120c());
        let mut missiles = vec![fired_at(&target)];
        let mut lost = false;
        // Radar looks through a closed layer around the target.
        let clouds = Clouds::blanket(500.0, 12_000.0);
        for k in 0.. {
            let t = f64::from(k) * SIM_DT_S;
            steer(&mut target, &missiles[0], t);
            target.pos_ned_m += target.vel_ned_mps * SIM_DT_S;
            let pair = [(1, 2)];
            let scene = MissileScene {
                aim9: &aim9,
                aim120: &aim120,
                targets: &[target],
                flares,
                links: if linked(t) { &pair } else { &[] },
                clouds: &clouds,
            };
            let still = |_: DVec3| DVec3::ZERO;
            let ends = step_missiles(&scene, &mut missiles, &still, &|_, _| 0.0, SIM_DT_S);
            if let Some(end) = ends.first() {
                return (*end, lost);
            }
            lost |= missiles[0].track == MissileTrack::Lost;
        }
        unreachable!("a missile always ends")
    }

    fn straight(_: &mut IrAircraftSource, _: &ActiveMissile, _: f64) {}

    #[test]
    fn it_hits_a_jet_20_km_away_that_turns_gently() {
        let target = jet(20_000.0, DVec3::new(-250.0, 0.0, 0.0));
        let (end, _) = fly(
            target,
            &[],
            |_| true,
            |t, _, _| {
                let turn = DQuat::from_rotation_z(0.05 * SIM_DT_S);
                t.vel_ned_mps = turn * t.vel_ned_mps;
            },
        );
        assert_eq!(end.hit_target.map(|h| h.0), Some(2), "{end:?}");
    }

    #[test]
    fn without_the_jets_radar_it_finds_only_a_target_that_flies_on() {
        let target = jet(24_000.0, DVec3::new(-250.0, 0.0, 0.0));
        let (end, _) = fly(target, &[], |t| t < 2.0, straight);
        assert!(end.hit_target.is_some(), "flying on: {end:?}");
        // It turns hard as soon as nobody watches, and is far away by the
        // time the seeker looks.
        let turned = |t: &mut IrAircraftSource, _: &ActiveMissile, time: f64| {
            if time > 2.0 {
                t.vel_ned_mps = DVec3::new(0.0, 300.0, 0.0);
            }
        };
        let (end, lost) = fly(target, &[], |t| t < 2.0, turned);
        assert!(lost && end.hit_target.is_none(), "turned: {end:?}");
        let (end, _) = fly(target, &[], |_| true, turned);
        assert!(end.hit_target.is_some(), "with help: {end:?}");
    }

    #[test]
    fn a_jet_across_the_beam_hides_only_below_the_missile() {
        let across = |down_mps: f64| {
            move |t: &mut IrAircraftSource, m: &ActiveMissile, _: f64| {
                if m.radar.is_some_and(|g| g.active) {
                    let los = (t.pos_ned_m - m.pos_ned_m).normalize();
                    let beam = los.cross(DVec3::Z).normalize();
                    t.vel_ned_mps = beam * 280.0 + DVec3::Z * down_mps;
                }
            }
        };
        let target = jet(18_000.0, DVec3::new(-250.0, 0.0, 0.0));
        let (end, lost) = fly(target, &[], |_| true, across(60.0));
        assert!(lost && end.hit_target.is_none(), "below: {end:?}");
        let (end, lost) = fly(target, &[], |_| true, across(-60.0));
        assert!(!lost && end.hit_target.is_some(), "above: {end:?}");
    }

    #[test]
    fn flares_do_not_draw_it_away() {
        let target = jet(14_000.0, DVec3::new(-200.0, 0.0, 0.0));
        let flares: Vec<_> = (0..20)
            .map(|k| Flare {
                id: k,
                owner_id: 2,
                pos_ned_m: DVec3::new(9_000.0 + 100.0 * k as f64, 60.0, -ALTITUDE_M),
                vel_ned_mps: DVec3::ZERO,
                age_s: 0.5,
                lifetime_s: 4.2,
            })
            .collect();
        let (end, lost) = fly(target, &flares, |_| true, straight);
        assert!(!lost && end.hit_target.is_some());
    }

    #[test]
    fn the_launch_zone_agrees_with_flying_it() {
        let spec = MissileSpec::aim120c();
        let coming = DVec3::new(-250.0, 0.0, 0.0);
        let zone = launch_zone(&spec, ALTITUDE_M, 260.0, 510.0);
        let hits = |range: f64| {
            let (end, _) = fly(jet(range, coming), &[], |_| true, straight);
            end.hit_target.is_some()
        };
        assert!(hits(zone.r_min_m) && hits(zone.r_max_m * 0.9));
        // The zone is careful: a slow missile still meets a jet that flies
        // straight at it, but not from anywhere.
        assert!(!hits(zone.r_max_m * 1.7));
        // A target that runs from the start is caught from inside, not from
        // well outside.
        let runs = |range: f64| {
            let (end, _) = fly(jet(range, -coming * 1.2), &[], |_| true, straight);
            end.hit_target.is_some()
        };
        assert!(runs(zone.r_ne_m * 0.9) && !runs(zone.r_ne_m * 1.25));
        // Thin air carries it farther.
        assert!(launch_zone(&spec, 1_000.0, 260.0, 510.0).r_max_m < 0.7 * zone.r_max_m);
    }
}
