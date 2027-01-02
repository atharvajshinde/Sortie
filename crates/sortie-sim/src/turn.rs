//! Holds a bank and a pull for the turn ring, the way to fly with the mouse.
//!
//! The pilot says how far the wings tip and how hard the jet pulls, never where
//! to go: nothing here knows a place or a direction in the world. In a bank the
//! jet pulls by itself what a level turn needs there, so that the nose does not
//! fall. The output is ordinary stick and pedal, so the flight computer keeps
//! its G and angle-of-attack limits.
//!
//! ESTIMATED: the gains are tuned on all the jets by the tests below, not
//! taken from a real autopilot.

use std::f64::consts::PI;

use crate::aircraft::AircraftState;
use crate::atmosphere::AtmosphereSample;
use crate::fbw::{FbwMode, FbwSpec};

/// Roll rate asked for per radian of bank error, 1/s.
const ROLL_PER_S: f64 = 2.5;
/// Largest roll command.
const ROLL_MOST: f64 = 0.8;
/// Steepest bank the ring asks for. Steeper than this a level turn needs more
/// G than a fighter may pull.
const STEEPEST_RAD: f64 = 80.0 * PI / 180.0;
/// Part of the allowed G that a level turn at the steepest bank takes.
const LEVEL_TURN_SHARE: f64 = 0.8;
/// Cosine of the climb angle below which bank loses its meaning, and above
/// which it is held in full: straight up there is no bank.
const LEVEL_ENOUGH: (f64, f64) = (0.15, 0.45);
/// Pulling harder than this over the top, the jet finishes its loop before it
/// rolls upright.
const LOOP_PULL: f64 = 0.3;
/// Direct law: stick for each G that is missing, and against each radian a
/// second of pitching.
const DIRECT_PER_G: f64 = 0.15;
const DIRECT_DAMPING: f64 = 0.6;
/// Direct law: part of the roll command, or the wings rock.
const DIRECT_ROLL: f64 = 0.5;
/// Pedal per radian of sideslip with one engine of a twin out.
const FEET_PER_RAD: f64 = 5.0;
/// Below this airspeed on the wheels the elevator does nothing useful, m/s.
const ROTATE_FROM_MPS: f64 = 50.0;

/// Stick and pedals, each `-1..=1` with the signs of
/// [`ControlInputs`](crate::aircraft::ControlInputs).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Steer {
    /// Pull is positive.
    pub pitch: f64,
    /// Right is positive.
    pub roll: f64,
    /// Right is positive.
    pub yaw: f64,
}

/// The steepest bank that this jet is asked to hold.
pub fn steepest_rad(fbw: &FbwSpec) -> f64 {
    let g = (fbw.max_g_pos * LEVEL_TURN_SHARE).max(1.2);
    (1.0 / g).acos().min(STEEPEST_RAD)
}

/// Controls that hold `bank_rad` (right is positive) and `pull`: 0 keeps the
/// nose from falling, 1 is all the G the jet allows, -1 pushes.
pub fn hold(own: &AircraftState, fbw: &FbwSpec, mode: FbwMode, bank_rad: f64, pull: f64) -> Steer {
    if own.gear.weight_on_wheels {
        return on_wheels(own, bank_rad / steepest_rad(fbw), pull);
    }
    let (_, climb, bank) = own.euler_rad();
    let level = smoothstep(LEVEL_ENOUGH, climb.cos());
    let error = (bank_rad - bank + PI).rem_euclid(2.0 * PI) - PI;
    let looping = pull > LOOP_PULL && bank.cos() < 0.0;
    let mut roll = if looping {
        0.0
    } else {
        (ROLL_PER_S * error * level / fbw.max_roll_rate_deg_s.to_radians())
            .clamp(-ROLL_MOST, ROLL_MOST)
    };

    let air = AtmosphereSample::at_altitude(own.altitude_m());
    let (most, least) = fbw.stick_g(air.dynamic_pressure_pa(own.tas_mps));
    // Weight across the wings, more of it the steeper the bank; on its back
    // the jet only carries what its flight computer does.
    let weight = climb.cos() * bank.cos();
    let carried = if bank.cos() > 0.0 {
        let steepest = steepest_rad(fbw).cos();
        let full = climb.cos() / bank.cos().max(steepest);
        // Past the steepest bank it lets go evenly.
        full * (bank.cos() / steepest).min(1.0)
    } else {
        weight
    };
    let carried = carried.clamp(least, most);
    let g = if pull >= 0.0 {
        carried + pull * (most - carried)
    } else {
        carried + pull * (carried - least)
    };
    let mut pitch = stick_for(g, fbw.hands_off_g(weight), most, least);
    if mode == FbwMode::Direct {
        // Nobody else keeps the G that is asked for.
        roll *= DIRECT_ROLL;
        pitch += DIRECT_PER_G * (g - own.nz_g);
    }
    // A pilot steps on the pedal of the engine that still runs.
    let yaw = if own.pulls_unevenly() {
        (FEET_PER_RAD * own.beta_rad).clamp(-0.6, 0.6)
    } else {
        0.0
    };
    let (pitch, roll) = by_law(mode, own, pitch, roll);
    Steer { pitch, roll, yaw }
}

/// Stick that asks for `g`, where `most` and `least` are its stops and
/// `hands_off` its middle.
pub(crate) fn stick_for(g: f64, hands_off: f64, most: f64, least: f64) -> f64 {
    if g >= hands_off {
        (g - hands_off) / (most - hands_off).max(0.1)
    } else {
        (g - hands_off) / (hands_off - least).max(0.1)
    }
}

/// Pitch and roll for this flight control law.
pub(crate) fn by_law(mode: FbwMode, own: &AircraftState, pitch: f64, roll: f64) -> (f64, f64) {
    let (pitch, roll) = match mode {
        FbwMode::Normal => (pitch, roll),
        // The stick is the tail itself here, with nobody damping it.
        FbwMode::Direct => (
            pitch * 0.5 - DIRECT_DAMPING * own.omega_body_rad_s.y,
            roll - 0.25 * own.omega_body_rad_s.x,
        ),
    };
    (pitch.clamp(-1.0, 1.0), roll.clamp(-1.0, 1.0))
}

/// The nosewheel turns with the bank, and the nose comes up once the jet is
/// fast enough to fly.
fn on_wheels(own: &AircraftState, right: f64, pull: f64) -> Steer {
    Steer {
        pitch: if own.tas_mps > ROTATE_FROM_MPS {
            (pull - 0.5 * own.omega_body_rad_s.y).clamp(0.0, 1.0)
        } else {
            0.0
        },
        roll: 0.0,
        yaw: right.clamp(-1.0, 1.0),
    }
}

pub(crate) fn smoothstep((lo, hi): (f64, f64), x: f64) -> f64 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SIM_DT_S;
    use crate::aircraft::{AircraftSpec, ControlInputs, step_aircraft, test_jets as jets};
    use glam::DVec3;

    /// Flies north from 5,000 m; `hand` gives bank in degrees and pull at each
    /// second. Returns the jet at every tick.
    fn fly(
        spec: &AircraftSpec,
        tas_mps: f64,
        seconds: f64,
        mode: FbwMode,
        hand: impl Fn(f64) -> (f64, f64),
    ) -> Vec<AircraftState> {
        let start = DVec3::new(0.0, 0.0, -5000.0);
        let mut s = AircraftState::airborne(spec, start, 0.0, tas_mps, 0.5, 0.8);
        let mut all = vec![];
        for k in 0..(seconds / SIM_DT_S) as usize {
            let (bank_deg, pull) = hand(k as f64 * SIM_DT_S);
            let c = hold(&s, &spec.fbw, mode, bank_deg.to_radians(), pull);
            let inputs = ControlInputs {
                pitch: c.pitch,
                roll: c.roll,
                yaw: c.yaw,
                throttle: 0.9,
                fbw_mode: mode,
                ..ControlInputs::default()
            };
            let none = DVec3::ZERO;
            step_aircraft(spec, &mut s, &inputs, none, &|_, _| -9000.0, SIM_DT_S);
            all.push(s);
        }
        all
    }

    fn bank_deg(s: &AircraftState) -> f64 {
        s.euler_rad().2.to_degrees()
    }

    #[test]
    fn it_holds_the_bank_it_is_given() {
        for spec in jets() {
            for (bank, tas, within) in [
                (5.0, 250.0, 2.0),
                (-30.0, 250.0, 2.0),
                (60.0, 250.0, 2.5),
                (75.0, 300.0, 3.0),
                (30.0, 140.0, 4.0),
            ] {
                let f = fly(&spec, tas, 10.0, FbwMode::Normal, |_| (bank, 0.0));
                let late = f[(within / SIM_DT_S) as usize..]
                    .iter()
                    .fold(0.0_f64, |a, s| a.max((bank_deg(s) - bank).abs()));
                eprintln!("{} bank {bank:+.0} at {tas}: {late:.2} deg off", spec.id);
                assert!(late < 2.0, "{} {bank} at {tas}: {late:.2}", spec.id);
            }
        }
    }

    #[test]
    fn a_turn_without_a_pull_hardly_loses_height() {
        for spec in jets() {
            for bank in [0.0, 30.0, 60.0, 70.0] {
                let f = fly(&spec, 250.0, 10.0, FbwMode::Normal, |_| (bank, 0.0));
                let end = f[f.len() - 1];
                let (rose, climb) = (end.altitude_m() - 5000.0, end.euler_rad().1.to_degrees());
                eprintln!(
                    "{} bank {bank}: {rose:+.0} m in 10 s, nose {climb:+.1}",
                    spec.id
                );
                assert!(rose.abs() < 250.0, "{} {bank}: {rose:+.0} m", spec.id);
            }
        }
    }

    #[test]
    fn a_full_pull_gives_the_g_of_the_jet_and_no_more() {
        for spec in jets() {
            let f = fly(&spec, 300.0, 4.0, FbwMode::Normal, |_| (70.0, 1.0));
            let most = f.iter().fold(0.0_f64, |a, s| a.max(s.nz_g));
            let limit = spec.fbw.max_g_pos;
            eprintln!("{} pulls {most:.1} of {limit:.1} G", spec.id);
            assert!(
                most > 0.75 * limit && most < limit + 0.7,
                "{}: {most:.1}",
                spec.id
            );
        }
    }

    #[test]
    fn a_held_pull_loops_and_letting_go_ends_upright() {
        for spec in jets() {
            let f = fly(&spec, 320.0, 40.0, FbwMode::Normal, |t| {
                (0.0, if t < 12.0 { 0.8 } else { 0.0 })
            });
            assert!(
                f.iter().any(|s| s.euler_rad().2.cos() < -0.9),
                "{} never went over the top",
                spec.id
            );
            let end = bank_deg(&f[f.len() - 1]);
            eprintln!("{} after the loop: bank {end:+.1}", spec.id);
            assert!(end.abs() < 5.0, "{}: {end:+.1}", spec.id);
        }
    }

    #[test]
    fn the_wings_do_not_rock() {
        for spec in jets() {
            for (tas, mode, most) in [
                (140.0, FbwMode::Normal, 1.0),
                (330.0, FbwMode::Normal, 1.0),
                (230.0, FbwMode::Direct, 1.0),
            ] {
                let f = fly(&spec, tas, 20.0, mode, |_| (30.0, 0.0));
                let late = &f[(12.0 / SIM_DT_S) as usize..];
                let (lo, hi) = late.iter().fold((f64::MAX, f64::MIN), |(lo, hi), s| {
                    (lo.min(bank_deg(s)), hi.max(bank_deg(s)))
                });
                eprintln!("{} at {tas} {mode:?}: bank {lo:.2} to {hi:.2}", spec.id);
                assert!(
                    hi - lo < most,
                    "{} at {tas} {mode:?}: {lo:.2} to {hi:.2}",
                    spec.id
                );
            }
        }
    }

    #[test]
    fn on_the_runway_it_steers_the_nosewheel() {
        let spec = jets().remove(0);
        let mut s = AircraftState::on_runway(&spec, 0.0, 0.0, 0.0, 0.0, 0.5);
        s.gear.weight_on_wheels = true;
        let half = 0.5 * steepest_rad(&spec.fbw);
        let c = hold(&s, &spec.fbw, FbwMode::Normal, half, 1.0);
        assert!((c.yaw - 0.5).abs() < 1e-9 && c.roll == 0.0 && c.pitch == 0.0);
        s.tas_mps = 80.0;
        let c = hold(&s, &spec.fbw, FbwMode::Normal, 0.0, 0.6);
        assert!(c.pitch > 0.3 && c.yaw == 0.0);
    }
}
