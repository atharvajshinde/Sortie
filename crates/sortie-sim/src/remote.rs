//! What the combat world needs for games over a network: aircraft flown from
//! elsewhere, aircraft only shown here, and hits judged by what the shooter
//! saw.

use std::collections::VecDeque;

use crate::aircraft::{AircraftState, ControlInputs};
use crate::combat::PlayerCombatCommands;
use crate::gun::BodyPose;

/// Poses kept for each aircraft, ticks (0.53 s).
const HISTORY_TICKS: usize = 64;

/// Commands of a human pilot on another machine, set before each tick.
#[derive(Debug, Clone, Copy, Default)]
pub struct RemotePilot {
    /// Flight controls.
    pub inputs: ControlInputs,
    /// Weapons and sensors.
    pub cmds: PlayerCombatCommands,
    /// How far in the past this pilot sees the other aircraft, ticks. The
    /// pilot's shells are tested against the others where they were then.
    pub view_lag_ticks: f64,
}

/// An aircraft simulated on another machine and only shown here.
#[derive(Debug, Clone, Copy)]
pub struct Puppet {
    /// Where it is at the end of the next tick.
    pub next: AircraftState,
    /// Its cannon is firing.
    pub firing: bool,
}

/// Who controls an aircraft, besides the local player and the AI.
#[derive(Debug, Clone, Copy, Default)]
// A game has a few dozen aircraft at most, so the unused bytes do not matter.
#[allow(clippy::large_enum_variant)]
pub enum Remote {
    /// Nobody elsewhere.
    #[default]
    None,
    /// A human on another machine; this world flies the aircraft.
    Pilot(RemotePilot),
    /// Another machine flies it; this world shows it.
    Puppet(Puppet),
}

/// The recent poses of one aircraft, one for each tick.
#[derive(Debug, Clone, Default)]
pub struct PoseHistory {
    poses: VecDeque<BodyPose>,
}

impl PoseHistory {
    /// Adds the pose at the end of a tick.
    pub fn push(&mut self, pose: BodyPose) {
        if self.poses.len() == HISTORY_TICKS {
            self.poses.pop_front();
        }
        self.poses.push_back(pose);
    }

    /// The pose `ticks` before the newest one, or `None` if the aircraft was
    /// not there yet.
    pub fn before(&self, ticks: f64) -> Option<BodyPose> {
        let back = ticks.max(0.0);
        let whole = back.floor();
        let newest = self.poses.len().checked_sub(1)?;
        let i = newest.checked_sub(whole as usize)?;
        let late = self.poses.get(i)?;
        let frac = back - whole;
        if frac < 1e-9 {
            return Some(*late);
        }
        let early = self.poses.get(i.checked_sub(1)?)?;
        Some(BodyPose {
            id: late.id,
            pos_ned_m: late.pos_ned_m.lerp(early.pos_ned_m, frac),
            vel_ned_mps: late.vel_ned_mps.lerp(early.vel_ned_mps, frac),
            att: late.att.slerp(early.att, frac),
            omega_body_rad_s: late.omega_body_rad_s.lerp(early.omega_body_rad_s, frac),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{DQuat, DVec3};

    #[test]
    fn a_pose_between_two_ticks_lies_between_them() {
        let mut h = PoseHistory::default();
        for i in 0..100 {
            h.push(BodyPose {
                id: 2,
                pos_ned_m: DVec3::X * f64::from(i),
                vel_ned_mps: DVec3::ZERO,
                att: DQuat::IDENTITY,
                omega_body_rad_s: DVec3::ZERO,
            });
        }
        assert_eq!(h.before(0.0).map(|p| p.pos_ned_m.x), Some(99.0));
        assert_eq!(h.before(12.25).map(|p| p.pos_ned_m.x), Some(86.75));
        assert!(h.before(63.0).is_some());
        assert!(h.before(63.5).is_none());
    }

    /// A target crosses the gun line at 200 m/s. Returns the hits a pilot
    /// scores who lines up on where the target was `drawn` ticks ago while
    /// the world believes in a view lag of `told` ticks. The aim
    /// expects shells to average `shell_mps`.
    fn hits(shell_mps: f64, drawn: f64, told: f64) -> usize {
        use crate::SIM_DT_S;
        use crate::aircraft::AircraftSpec;
        use crate::combat::CombatWorld;
        use std::path::Path;

        let file = "../../data/aircraft/f16c/aircraft.ron";
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
        let spec = AircraftSpec::load(&path).expect("aircraft");
        let ground = |_: f64, _: f64| 0.0;
        let mut world = CombatWorld::without_player(spec, 4);
        let target_speed = 200.0;
        let shooter = AircraftState::airborne(
            &world.airframe.spec,
            DVec3::new(0.0, 0.0, -3_000.0),
            0.0,
            240.0,
            0.5,
            0.8,
        );
        let jet = world.airframe.clone();
        let gun = world.spawn_remote(
            jet.clone(),
            "A",
            true,
            shooter,
            Remote::Pilot(RemotePilot::default()),
        );
        let target = AircraftState::airborne(
            &world.airframe.spec,
            // The pilot sees the same picture whatever the delay.
            DVec3::new(
                400.0 + 240.0 * drawn * SIM_DT_S,
                -300.0 + target_speed * drawn * SIM_DT_S,
                -3_000.0,
            ),
            std::f64::consts::FRAC_PI_2,
            target_speed,
            0.5,
            0.8,
        );
        let puppet = |s| {
            Remote::Puppet(Puppet {
                next: s,
                firing: false,
            })
        };
        let prey = world.spawn_remote(jet, "B", false, target, puppet(target));
        let mut total = 0;
        for tick in 0..400 {
            let t = f64::from(tick) * SIM_DT_S;
            let mut s = target;
            s.pos_ned_m.x += 240.0 * t;
            s.pos_ned_m.y += target_speed * t;
            // The shooter holds still on a line through the point the target
            // will have reached, as the pilot sees it, when the shells arrive.
            let mut g = shooter;
            g.pos_ned_m.x += 240.0 * t;
            let seen = s.pos_ned_m.y - target_speed * drawn * SIM_DT_S;
            let ahead = 400.0;
            let (mut aim, mut drop_rad) = (seen, 0.0);
            for _ in 0..4 {
                let range = (aim - g.pos_ned_m.y).hypot(ahead);
                let flight_s = range / shell_mps;
                drop_rad = 0.5 * crate::GRAVITY_MPS2 * flight_s * flight_s / range;
                aim = seen + target_speed * flight_s;
            }
            g.att = DQuat::from_rotation_z((aim - g.pos_ned_m.y).atan2(ahead))
                * DQuat::from_rotation_y(drop_rad);
            g.omega_body_rad_s = DVec3::ZERO;
            for a in &mut world.aircraft {
                if a.id == gun {
                    a.state = g;
                    a.state.vel_ned_mps = DVec3::X * 240.0;
                    a.remote = Remote::Pilot(RemotePilot {
                        inputs: ControlInputs::default(),
                        cmds: PlayerCombatCommands {
                            master_arm: true,
                            fire_gun: tick > 60,
                            ..PlayerCombatCommands::default()
                        },
                        view_lag_ticks: told,
                    });
                } else if a.id == prey {
                    a.remote = puppet(s);
                    a.damage = crate::damage::DamageState::default();
                }
            }
            let events = world.step_tick(
                &ControlInputs::default(),
                &PlayerCombatCommands::default(),
                &ground,
                SIM_DT_S,
            );
            total += events.gun_hits.len();
        }
        total
    }

    #[test]
    fn a_pilot_hits_what_the_screen_shows_whatever_the_delay() {
        let (near, shell_mps) = (0..20)
            .map(|i| 860.0 + 10.0 * f64::from(i))
            .map(|v| (hits(v, 0.0, 0.0), v))
            .max_by_key(|(n, _)| *n)
            .expect("tried some");
        assert!(near > 10, "the setup hits: {near}");
        for lag in [6.0, 18.5, 30.0] {
            let far = hits(shell_mps, lag, lag);
            let ratio = far as f64 / near as f64;
            assert!(
                (0.85..=1.15).contains(&ratio),
                "{lag} ticks: {far} of {near}"
            );
        }
        // Without looking back, the same aim misses.
        let blind = hits(shell_mps, 30.0, 0.0);
        assert!(blind * 5 < near, "{blind} of {near}");
    }
}
