//! When a sonic boom is heard.
//!
//! A jet faster than sound drags a cone of sound behind it, whose half angle
//! has the sine 1/M. Outside the cone the jet cannot be heard yet. The boom
//! comes when the cone sweeps over the listener.

use std::collections::HashMap;

use glam::DVec3;

/// Below this Mach number a jet can make its next boom.
const REARM_MACH: f64 = 0.97;
/// A listener cannot move faster than this, m/s: the camera has jumped.
const JUMP_MPS: f64 = 1_500.0;
/// The same jet does not boom twice within this time, seconds.
const PAUSE_S: f64 = 2.0;
/// Distance at which a boom is at its loudest, metres.
const FULL_M: f64 = 60.0;
/// Quieter booms than this are left out.
const FAINT: f64 = 0.03;

/// One jet, as the listener has it. Render axes.
#[derive(Debug, Clone, Copy)]
pub struct Noisy {
    pub id: u32,
    pub pos_m: DVec3,
    pub vel_mps: DVec3,
    pub mach: f64,
    /// The listener flies along with this one, so it booms as it passes
    /// Mach 1 itself.
    pub ridden: bool,
}

#[derive(Debug, Clone, Copy)]
struct Heard {
    /// The sound of the jet reaches the listener.
    reached: bool,
    quiet_s: f64,
}

/// The listener's ears.
#[derive(Debug, Default)]
pub struct Ears {
    jets: HashMap<u32, Heard>,
    last_pos_m: Option<DVec3>,
}

impl Ears {
    /// Forgets every jet, for a new flight.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Whether the jet flies ahead of its own sound, so that the listener
    /// does not hear it yet.
    pub fn outrun_by(&self, id: u32) -> bool {
        self.jets.get(&id).is_some_and(|h| !h.reached)
    }

    /// Moves on by one frame. Returns how loud a boom is heard in it, `0..=1`.
    pub fn listen(
        &mut self,
        ear_m: DVec3,
        jets: impl IntoIterator<Item = Noisy>,
        dt_s: f64,
    ) -> f32 {
        if dt_s <= 0.0 {
            return 0.0;
        }
        let jumped = self
            .last_pos_m
            .replace(ear_m)
            .is_none_or(|p| p.distance(ear_m) > JUMP_MPS * dt_s + 5.0);
        if jumped {
            self.jets.clear();
        }
        let mut seen = Vec::new();
        let mut loudest = 0.0_f64;
        for jet in jets {
            seen.push(jet.id);
            let inside = in_cone(ear_m, &jet);
            let Some(heard) = self.jets.get_mut(&jet.id) else {
                let reached = jet.mach <= 1.0 && !jet.ridden || inside;
                // Ridden below Mach 1, the boom is still to come.
                self.jets.insert(
                    jet.id,
                    Heard {
                        reached,
                        quiet_s: 0.0,
                    },
                );
                continue;
            };
            heard.quiet_s = (heard.quiet_s - dt_s).max(0.0);
            if jet.mach < REARM_MACH {
                // Its sound runs ahead of it again.
                heard.reached = !jet.ridden;
            } else if jet.mach > 1.0 {
                let arrives = inside && !heard.reached;
                heard.reached = inside;
                if arrives && heard.quiet_s <= 0.0 {
                    heard.quiet_s = PAUSE_S;
                    // The pressure falls with the distance to the power of 3/4.
                    let r = jet.pos_m.distance(ear_m).max(FULL_M);
                    loudest = loudest.max((FULL_M / r).powf(0.75));
                }
            }
        }
        self.jets.retain(|id, _| seen.contains(id));
        if loudest < FAINT { 0.0 } else { loudest as f32 }
    }
}

/// Whether the sound of a jet faster than sound has reached `ear_m`.
fn in_cone(ear_m: DVec3, jet: &Noisy) -> bool {
    if jet.mach <= 1.0 {
        return false;
    }
    if jet.ridden {
        return true;
    }
    let forward = jet.vel_mps.normalize_or(DVec3::X);
    let behind = (jet.pos_m - ear_m).dot(forward);
    let aside = (jet.pos_m - ear_m - forward * behind).length();
    behind > 0.0 && aside * (jet.mach * jet.mach - 1.0).sqrt() <= behind
}

/// How a sound that travels to a standing listener arrives there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Arrival {
    /// How far it has come, metres.
    pub distance_m: f64,
    /// Its pitch against that on board.
    pub pitch: f64,
}

/// The sound of a jet that reaches `ear_m` now. The jet has flown on since it
/// made it; its path there is taken as straight. `None` ahead of the cone.
pub fn arrival(ear_m: DVec3, pos_m: DVec3, vel_mps: DVec3, sound_mps: f64) -> Option<Arrival> {
    let rel = pos_m - ear_m;
    let along = rel.dot(vel_mps);
    // |rel - vel t| = sound t, for the latest moment t seconds ago.
    let c = sound_mps * sound_mps - vel_mps.length_squared();
    let root = along * along + c * rel.length_squared();
    if root < 0.0 || (c <= 0.0 && along <= 0.0) {
        return None;
    }
    // This form also holds where c is zero, at the speed of sound.
    let ago_s = rel.length_squared() / (along + root.sqrt()).max(1e-6);
    let from = rel - vel_mps * ago_s;
    let closing_mps = -vel_mps.dot(from.normalize_or_zero());
    Some(Arrival {
        distance_m: from.length(),
        pitch: (1.0 / (1.0 - closing_mps / sound_mps).abs().max(0.05)).clamp(0.4, 2.5),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT_S: f64 = 1.0 / 60.0;

    fn jet(x_m: f64, mach: f64, ridden: bool) -> Noisy {
        Noisy {
            id: 1,
            pos_m: DVec3::new(x_m, 0.0, 0.0),
            vel_mps: DVec3::X * mach * 340.0,
            mach,
            ridden,
        }
    }

    /// Times of the booms, while a jet flies past at `mach`, 200 m to the side.
    fn pass(mach: f64) -> Vec<f64> {
        let mut ears = Ears::default();
        let ear = DVec3::new(0.0, 0.0, 200.0);
        (0..600)
            .map(|k| f64::from(k) * DT_S)
            .filter(|t| {
                let x = (t - 5.0) * mach * 340.0;
                ears.listen(ear, [jet(x, mach, false)], DT_S) > 0.0
            })
            .collect()
    }

    #[test]
    fn the_boom_comes_after_a_fast_jet_has_passed() {
        let booms = pass(1.4);
        assert_eq!(booms.len(), 1);
        // The cone trails by r * sqrt(M^2 - 1) = 196 m, which takes 0.41 s.
        assert!((booms[0] - 5.41).abs() < 0.05, "{booms:?}");
        assert!(pass(0.95).is_empty());
    }

    #[test]
    fn a_fast_jet_is_silent_until_then() {
        let mut ears = Ears::default();
        let ear = DVec3::new(0.0, 0.0, 200.0);
        let mut quiet = |x| {
            ears.listen(ear, [jet(x, 1.4, false)], DT_S);
            ears.outrun_by(1)
        };
        assert!(quiet(-500.0) && quiet(0.0) && !quiet(400.0));
    }

    #[test]
    fn on_board_it_booms_once_for_each_time_through_mach_one() {
        let mut ears = Ears::default();
        let mut booms = 0;
        for k in 0..900 {
            // Mach 0.9 to 1.1 and back, every five seconds.
            let mach = 1.0 - 0.1 * (f64::from(k) / 300.0 * std::f64::consts::TAU).cos();
            // Close to Mach 1 the number trembles.
            let mach = mach + 0.004 * f64::from(k % 2);
            let heard = ears.listen(DVec3::ZERO, [jet(0.0, mach, true)], DT_S);
            booms += u32::from(heard > 0.9);
        }
        assert_eq!(booms, 3);
    }

    #[test]
    fn sound_comes_from_where_the_jet_was() {
        let v = DVec3::X * 170.0;
        let heard = |x: f64| arrival(DVec3::ZERO, DVec3::new(x, 0.0, 50.0), v, 340.0);
        let (coming, going) = (heard(-800.0).expect("a"), heard(800.0).expect("b"));
        // Half the speed of sound: up to twice the pitch, down to two thirds.
        assert!((coming.pitch - 2.0).abs() < 0.02, "{coming:?}");
        assert!((going.pitch - 0.667).abs() < 0.01, "{going:?}");
        assert!(coming.distance_m > 1_500.0 && going.distance_m < 600.0);
        // At and above the speed of sound, nothing arrives ahead of the jet.
        for mach in [1.0, 1.5] {
            let v = DVec3::X * 340.0 * mach;
            let ear = DVec3::ZERO;
            assert!(arrival(ear, DVec3::new(-300.0, 0.0, 50.0), v, 340.0).is_none());
            assert!(arrival(ear, DVec3::new(900.0, 0.0, 50.0), v, 340.0).is_some());
        }
    }

    #[test]
    fn another_view_does_not_boom() {
        let mut ears = Ears::default();
        let fast = [jet(0.0, 1.3, false)];
        assert_eq!(ears.listen(DVec3::X * 300.0, fast, DT_S), 0.0);
        assert_eq!(ears.listen(DVec3::X * -300.0, fast, DT_S), 0.0);
        assert!(!ears.outrun_by(1));
    }
}
