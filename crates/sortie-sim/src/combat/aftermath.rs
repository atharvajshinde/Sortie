//! What comes after a jet is lost: its pieces, and its pilot under a parachute.

use glam::DVec3;
use sortie_core::breakup::Breaks;
use sortie_core::rng::SplitMix64;

use super::{CombatAircraft, CombatWorld};
use crate::ejection::{Ejection, Verdict, needed_height_m};
use crate::escape::Escape;
use crate::loose::Surroundings;

/// Share of the computer's pilots who get out of a jet that was shot down, and
/// when they do, seconds after the hit (estimated).
const GET_OUT: f64 = 0.7;
const OUT_AFTER_S: (f64, f64) = (0.7, 2.3);
/// They leave only this much higher than the seat needs, metres.
const SPARE_M: f64 = 40.0;

/// Whether the pilot of a lost jet fires the seat in this tick.
fn leaves_now(ac: &CombatAircraft, dt_s: f64) -> bool {
    let piloted = ac.ai.as_ref().is_some_and(|ai| !ai.drone);
    if ac.is_alive() || !piloted || ac.state.ejection.is_some() || ac.state.gear.crashed {
        return false;
    }
    let mut luck = SplitMix64::new(u64::from(ac.id) ^ 0xC4A5);
    let (gets_out, when) = (luck.next_f64() < GET_OUT, luck.next_f64());
    let at_s = OUT_AFTER_S.0 + (OUT_AFTER_S.1 - OUT_AFTER_S.0) * when;
    gets_out
        && (at_s..at_s + dt_s).contains(&ac.destroyed_age_s)
        && ac.state.agl_m > needed_height_m(&ac.state) + SPARE_M
}

impl CombatWorld {
    /// Moves everything on that has come off the jets, by one tick. It never
    /// touches a jet that flies, so nothing else depends on it.
    pub(super) fn step_aftermath<F>(&mut self, time_s: f64, ground_height_m: &F, dt_s: f64)
    where
        F: Fn(f64, f64) -> f64,
    {
        let wind = self.wind;
        let blows = |p: DVec3| wind.at(p, -p.z - ground_height_m(p.y, -p.x), time_s);
        let around = Surroundings {
            ground_m: ground_height_m,
            wind_mps: &blows,
            solids: &self.solids,
        };
        for ac in self.aircraft.iter_mut().chain(&mut self.wrecks) {
            if !self.follower && leaves_now(ac, dt_s) {
                let out = Ejection::from_jet(&ac.state, &ac.last_inputs);
                ac.state.ejection = Some(out).filter(|e| e.verdict == Verdict::Lived);
            }
            let breaks = Breaks::of(&ac.airframe.spec.id);
            ac.pieces
                .follow(breaks, ac.state.torn, &ac.prev_pose, ac.id);
            ac.pieces.step(breaks, &around, dt_s);
            match (ac.state.ejection, &mut ac.escape) {
                (None, out) => *out = None,
                (Some(e), out @ None) => {
                    *out = Some(Escape::from_jet(&ac.state, breaks, e.verdict));
                }
                (Some(_), Some(out)) => out.step(&around, dt_s),
            }
        }
    }
}
