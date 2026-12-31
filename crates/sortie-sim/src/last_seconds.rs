//! Knows when a jet can no longer be saved.
//!
//! It flies the jet ahead with the real flight model, with every way out worth
//! trying: wings level or banked to either side, pulled hard, pulled gently or
//! held level. Only when all of them end in a crash that nobody survives does
//! it say so. A hard landing on the belly is a way out too.

use std::f64::consts::PI;

use crate::aircraft::{AircraftState, ControlInputs};
use crate::airfield::WIDEST_JET_M;
use crate::combat::CombatWorld;
use crate::damage::is_lost;
use crate::fbw::FbwMode;

/// How far ahead it looks, seconds, and in what steps.
const AHEAD_S: f64 = 4.0;
const STEP_S: f64 = 1.0 / 60.0;
/// Every way out is flown twice: over the ground as it is, and over ground this
/// much lower, metres. An escape that was flown a little better than here must
/// never be called impossible.
const DOUBT_M: f64 = 2.0;
/// Ways out: bank, degrees, and pull.
const WAYS: [(f64, f64); 9] = [
    (0.0, 1.0),
    (0.0, 0.5),
    (0.0, 0.2),
    (0.0, 0.0),
    (45.0, 1.0),
    (-45.0, 1.0),
    (75.0, 1.0),
    (-75.0, 1.0),
    (180.0, 0.0),
];

/// Watches one jet.
#[derive(Debug, Clone, Default)]
pub struct LastSeconds {
    next: usize,
    /// Ways in a row that failed.
    failed: usize,
}

/// How one way out ends.
#[derive(Debug, Clone, Copy, PartialEq)]
enum End {
    Saved,
    /// Nobody survives the crash, this many seconds from now.
    Dead(f64),
}

impl LastSeconds {
    /// Looks at the player's jet for one tick: seconds until it hits, if no
    /// way out is left. It tries one way in each tick, so it is cheap.
    pub fn watch<F>(&mut self, world: &CombatWorld, ground_m: &F) -> Option<f64>
    where
        F: Fn(f64, f64) -> f64,
    {
        let jet = world.player();
        let now = &jet.state;
        if !jet.is_alive() || now.gear.crashed || !in_danger(now, ground_m) {
            self.failed = 0;
            return None;
        }
        self.next = (self.next + 1) % WAYS.len();
        match fly(world, WAYS[self.next], ground_m) {
            End::Saved => {
                self.failed = 0;
                None
            }
            End::Dead(_) => {
                self.failed += 1;
                if self.failed < WAYS.len() {
                    return None;
                }
                let seconds = doomed(world, ground_m);
                if seconds.is_none() {
                    self.failed = 0;
                }
                seconds
            }
        }
    }
}

/// Tries every way out: seconds until the jet hits, if none is left.
pub fn doomed<F>(world: &CombatWorld, ground_m: &F) -> Option<f64>
where
    F: Fn(f64, f64) -> f64,
{
    let mut latest: f64 = 0.0;
    for way in WAYS {
        match fly(world, way, ground_m) {
            End::Saved => return None,
            End::Dead(s) => latest = latest.max(s),
        }
    }
    Some(latest)
}

/// Whether the ground, or something on it, is near the path ahead. A quick
/// look that spares the rest.
fn in_danger<F>(now: &AircraftState, ground_m: &F) -> bool
where
    F: Fn(f64, f64) -> f64,
{
    let rolls = now.gear.weight_on_wheels && now.vel_ned_mps.z.abs() < 3.0;
    if rolls && now.vel_ned_mps.length() < 30.0 {
        return false;
    }
    // It floats and goes down slowly: no fall, and there is time to eject.
    if now.gear.over_water && now.agl_m < 3.0 && now.vel_ned_mps.length() < 50.0 {
        return false;
    }
    (0..=8).any(|k| {
        let t = AHEAD_S * f64::from(k) / 8.0;
        let p = now.pos_ned_m + now.vel_ned_mps * t;
        -p.z < ground_m(p.y, -p.x) + 12.0
    })
}

fn fly<F>(world: &CombatWorld, way: (f64, f64), ground_m: &F) -> End
where
    F: Fn(f64, f64) -> f64,
{
    // A larger one is known less well.
    let span_m = world.player().airframe.spec.aero.wingspan_m;
    let doubt_m = DOUBT_M * (span_m / WIDEST_JET_M).max(1.0);
    // A jet that touches the ground already would only fall onto the lower one.
    match fly_over(world, way, &|x, z| ground_m(x, z) - doubt_m) {
        End::Dead(_) => fly_over(world, way, ground_m),
        saved => saved,
    }
}

fn fly_over<F>(world: &CombatWorld, (bank_deg, pull): (f64, f64), ground_m: &F) -> End
where
    F: Fn(f64, f64) -> f64,
{
    let jet = world.player();
    let (mut s, mut damage) = (jet.state, jet.damage);
    let hands = jet.last_inputs;
    let mut touched_s: Option<f64> = None;
    let steps = (AHEAD_S / STEP_S) as u32;
    for k in 1..=steps {
        let t = f64::from(k) * STEP_S;
        let inputs = way_out(&s, &hands, bank_deg.to_radians(), pull);
        let hit = world.fly_alone(&mut s, &inputs, world.sim_time_s + t, ground_m, STEP_S);
        if let Some(h) = hit {
            h.harm(&mut damage, jet.airframe.spec.limits.toughness);
            touched_s.get_or_insert(t);
        }
        if s.gear.crashed || is_lost(&s, &damage) {
            return End::Dead(t);
        }
        // It lies on the ground, or climbs away from it.
        if touched_s.is_some_and(|since| t - since > 1.0) {
            return End::Saved;
        }
        if touched_s.is_none() && s.vel_ned_mps.z < -8.0 && clear_ahead(&s, ground_m) {
            return End::Saved;
        }
    }
    End::Saved
}

/// Whether a climbing jet clears the ground ahead of it.
fn clear_ahead<F>(s: &AircraftState, ground_m: &F) -> bool
where
    F: Fn(f64, f64) -> f64,
{
    (0..=6).all(|k| {
        let p = s.pos_ned_m + s.vel_ned_mps * (0.5 * f64::from(k));
        -p.z > ground_m(p.y, -p.x) + 15.0
    })
}

/// Rolls to this bank by the shortest way and pulls once the lift points there.
fn way_out(s: &AircraftState, hands: &ControlInputs, bank_rad: f64, pull: f64) -> ControlInputs {
    let (_, pitch_rad, now_rad) = s.euler_rad();
    let mut off = bank_rad - now_rad;
    off = (off + PI).rem_euclid(2.0 * PI) - PI;
    // Straight up or down there is no bank: pull through at once.
    let steep = pitch_rad.abs() > 75f64.to_radians();
    let roll = if steep {
        0.0
    } else {
        (off * 3.0 - s.omega_body_rad_s.x * 0.35).clamp(-1.0, 1.0)
    };
    let holds = pull == 0.0;
    let level = ((-pitch_rad) * 2.0 + 0.05 * s.vel_ned_mps.z).clamp(-0.3, 1.0);
    ControlInputs {
        roll,
        pitch: if holds {
            level
        } else if steep || off.abs() < 70f64.to_radians() {
            pull
        } else {
            0.0
        },
        yaw: 0.0,
        throttle: if holds { hands.throttle } else { 1.0 },
        airbrake: 0.0,
        fbw_mode: FbwMode::Normal,
        eject: false,
        brake_l: 0.0,
        brake_r: 0.0,
        ..*hands
    }
}

#[cfg(test)]
mod tests;
