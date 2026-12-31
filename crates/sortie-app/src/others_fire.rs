//! What others fire: the launch of a missile and the burst of a gun, by jets
//! and ships, heard when the sound arrives and fainter from far away.

use std::collections::{HashSet, VecDeque};

use glam::DVec3;
use sortie_core::storms::SOUND_MPS;
use sortie_sim::combat::CombatWorld;
use sortie_sim::frames;

/// Within this distance a sound is at its loudest, metres.
const NEAR_M: f64 = 200.0;
/// Farther away nothing is heard, metres.
const GUN_HEARD_M: f64 = 4_000.0;
const LAUNCH_HEARD_M: f64 = 8_000.0;
/// A sound that a fast listener outruns for this long is forgotten, seconds.
const LOST_S: f64 = 30.0;
/// A missile that is older when it is first seen was not launched just now.
const FRESH_S: f64 = 0.5;
/// How long one round sounds, so that a burst has no gaps, seconds.
const ROUND_S: f64 = 0.06;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Gun,
    Launch,
}

#[derive(Debug, Clone, Copy)]
struct Bang {
    kind: Kind,
    at_m: DVec3,
    at_s: f64,
}

/// How loud others' weapons are in one frame, `0..=1`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Din {
    /// A launch that is heard from this frame on.
    pub launch: f32,
    /// Gunfire that is going on.
    pub gun: f32,
}

/// Sounds on their way to the listener.
#[derive(Debug, Clone, Default)]
pub struct OthersFire {
    bangs: VecDeque<Bang>,
    missiles: HashSet<u64>,
    last_s: Option<f64>,
    gun: f32,
    gun_until_s: f64,
}

impl OthersFire {
    /// Forgets everything, for a new flight.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Moves on to the present moment of `world`, with the ears at `ear_m`.
    pub fn listen(&mut self, world: &CombatWorld, ear_m: DVec3) -> Din {
        let now_s = world.sim_time_s;
        if self.last_s.is_some_and(|l| now_s < l - 1.0) {
            self.clear();
        }
        let passed_s = now_s - self.last_s.replace(now_s).unwrap_or(now_s);
        if passed_s <= 0.0 {
            return Din::default();
        }
        let me = world.player().id;
        for m in &world.missiles {
            if self.missiles.insert(m.id) && m.shooter_id != me && m.age_s < FRESH_S {
                self.bangs.push_back(Bang {
                    kind: Kind::Launch,
                    at_m: frames::ned_to_render_pos(m.pos_ned_m),
                    at_s: now_s - m.age_s,
                });
            }
        }
        // One round of each gun stands for all that left it in this frame.
        let mut guns = HashSet::new();
        for p in &world.projectiles {
            if p.shooter_id != me && p.age_s <= passed_s && guns.insert(p.shooter_id) {
                self.bangs.push_back(Bang {
                    kind: Kind::Gun,
                    at_m: frames::ned_to_render_pos(p.pos_ned_m),
                    at_s: now_s,
                });
            }
        }
        self.arrive(now_s, ear_m)
    }

    fn arrive(&mut self, now_s: f64, ear_m: DVec3) -> Din {
        let mut launch = 0.0_f32;
        let mut gun = 0.0_f32;
        self.bangs.retain(|b| {
            let away_m = b.at_m.distance(ear_m);
            if (now_s - b.at_s) * SOUND_MPS < away_m {
                return now_s - b.at_s < LOST_S;
            }
            let (loudest, heard_m) = match b.kind {
                Kind::Gun => (&mut gun, GUN_HEARD_M),
                Kind::Launch => (&mut launch, LAUNCH_HEARD_M),
            };
            *loudest = loudest.max(loudness(away_m, heard_m));
            false
        });
        if gun > 0.0 {
            (self.gun, self.gun_until_s) = (gun, now_s + ROUND_S);
        } else if now_s >= self.gun_until_s {
            self.gun = 0.0;
        }
        Din {
            launch,
            gun: self.gun,
        }
    }
}

/// Falls with distance, and to nothing at `heard_m`.
fn loudness(away_m: f64, heard_m: f64) -> f32 {
    let fades = (1.0 - away_m / heard_m).max(0.0);
    ((NEAR_M / away_m.max(NEAR_M)).powf(0.7) * fades) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT_S: f64 = 1.0 / 60.0;

    /// Listens for `seconds`: when the first sound of each kind arrives, and
    /// how loud it is.
    fn wait(
        fire: &mut OthersFire,
        seconds: f64,
        ear: impl Fn(f64) -> DVec3,
    ) -> [Option<(f64, f32)>; 2] {
        let mut heard = [None; 2];
        for k in 1..=(seconds / DT_S) as u32 {
            let t = f64::from(k) * DT_S;
            let din = fire.arrive(t, ear(t));
            for (h, level) in heard.iter_mut().zip([din.launch, din.gun]) {
                if level > 0.0 && h.is_none() {
                    *h = Some((t, level));
                }
            }
        }
        heard
    }

    fn bang(kind: Kind, x_m: f64) -> OthersFire {
        OthersFire {
            bangs: VecDeque::from([Bang {
                kind,
                at_m: DVec3::X * x_m,
                at_s: 0.0,
            }]),
            ..OthersFire::default()
        }
    }

    #[test]
    fn a_launch_is_heard_late_and_fainter_from_far_away() {
        let near = wait(&mut bang(Kind::Launch, 500.0), 20.0, |_| DVec3::ZERO)[0];
        let far = wait(&mut bang(Kind::Launch, 3_000.0), 20.0, |_| DVec3::ZERO)[0];
        let ((t1, l1), (t2, l2)) = (near.expect("near"), far.expect("far"));
        assert!((t1 - 500.0 / SOUND_MPS).abs() < 0.03 && (t2 - 3_000.0 / SOUND_MPS).abs() < 0.03);
        assert!(l1 > 2.0 * l2 && l2 > 0.05, "{l1} {l2}");
        assert_eq!(
            wait(&mut bang(Kind::Launch, 9_000.0), 40.0, |_| DVec3::ZERO)[0],
            None
        );
    }

    #[test]
    fn a_listener_faster_than_sound_does_not_hear_what_is_behind() {
        let mut fire = bang(Kind::Launch, -500.0);
        assert_eq!(wait(&mut fire, 40.0, |t| DVec3::X * 500.0 * t)[0], None);
        assert!(fire.bangs.is_empty());
    }

    #[test]
    fn a_burst_ends_with_its_last_round() {
        let mut fire = bang(Kind::Gun, 100.0);
        assert!(wait(&mut fire, 1.0, |_| DVec3::ZERO)[1].is_some());
        assert_eq!(fire.arrive(1.1, DVec3::ZERO), Din::default());
    }

    #[test]
    fn a_warship_is_heard_and_the_own_gun_is_not_heard_twice() {
        use sortie_core::ships::{Guard, Ship};
        use sortie_script::discover_missions;
        use sortie_sim::SIM_DT_S;
        use sortie_sim::aircraft::{AircraftSpec, AircraftState};
        use sortie_sim::combat::PlayerCombatCommands;

        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let missions = discover_missions(&data).expect("missions");
        let hunt = missions
            .iter()
            .find(|m| m.desc.id == "23_under_the_radar")
            .expect("mission");
        let spec = AircraftSpec::load(&data.join("aircraft/f16c/aircraft.ron")).expect("aircraft");
        let mut ships = Ship::fleet(&hunt.desc.ships);
        assert_eq!(ships[0].guard, Guard::Enemy);
        ships.truncate(1);
        let at = ships[0].pose(0.0).pos_m;
        let mut loudest = Din::default();
        let inputs = sortie_sim::aircraft::ControlInputs {
            throttle: 0.8,
            ..Default::default()
        };
        // Past the ship: from afar for its missile, from near for its guns.
        for (from_m, seconds) in [(6_000.0, 40.0), (1_500.0, 15.0)] {
            let pos = DVec3::new(at.x - from_m, 500.0, at.z + 500.0);
            let pos = frames::render_to_ned_pos(pos);
            let me = AircraftState::airborne(&spec, pos, 90_f64.to_radians(), 220.0, 0.6, 0.8);
            let mut world = CombatWorld::new(spec.clone(), me, 5);
            world.ships.clone_from(&ships);
            let mut fire = OthersFire::default();
            for tick in 0..(seconds / SIM_DT_S) as u32 {
                let shoots = from_m > 5_000.0 && tick < 120;
                let cmds = PlayerCombatCommands {
                    master_arm: true,
                    fire_gun: shoots,
                    ..PlayerCombatCommands::default()
                };
                world.step_tick(&inputs, &cmds, &|_, _| 0.0, SIM_DT_S);
                if tick % 2 == 0 {
                    let din = fire.listen(&world, world.player().state.render_pos_m());
                    if shoots {
                        assert_eq!(din, Din::default(), "own gun");
                    }
                    loudest.launch = loudest.launch.max(din.launch);
                    loudest.gun = loudest.gun.max(din.gun);
                }
            }
        }
        assert!(loudest.launch > 0.02, "{loudest:?}");
        assert!(loudest.gun > 0.05, "{loudest:?}");
    }
}
