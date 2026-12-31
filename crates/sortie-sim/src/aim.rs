//! Flies the jet towards a direction in the sky, for mouse steering.
//!
//! The output is ordinary stick and pedal, so the flight computer keeps its G
//! and angle-of-attack limits. The rule: turn the path at a rate proportional
//! to the angle between nose and aim, add the lift that carries the weight, and
//! bank so that the wings point along the sum.
//!
//! ESTIMATED: the gains are tuned on all the jets by the tests below, not
//! taken from a real autopilot.

use std::f64::consts::PI;

use glam::{DQuat, DVec3};

use crate::GRAVITY_MPS2;
use crate::aircraft::AircraftState;
use crate::atmosphere::AtmosphereSample;
use crate::fbw::{FbwMode, FbwSpec};

/// Turn rate asked for per radian of error, 1/s.
const TURN_PER_S: f64 = 1.1;
/// The same for a heavy jet, to the side and up or down (estimated). It rolls so
/// slowly that a quicker turn would swing past the aim and back.
const GENTLE_TURN_PER_S: (f64, f64) = (0.2, 0.6);
/// Roll rate asked for per radian of bank error, 1/s. Faster than this the jet
/// rocks its wings round the aim in slow flight.
const ROLL_PER_S: f64 = 2.0;
/// Largest roll command for a small and for a big error.
const ROLL_MOST: (f64, f64) = (0.35, 0.8);
/// Errors below the first angle are corrected with little bank and may push
/// the nose down; above the second the jet rolls and pulls.
const FINE_RAD: (f64, f64) = (0.10, 0.45);
/// Pedal per radian of sideslip with one engine of a twin out.
const FEET_PER_RAD: f64 = 5.0;
/// Jets with less G than this are flown like airliners, with no more bank than
/// that (estimated).
const GENTLE_G: f64 = 4.0;
const GENTLE_BANK_RAD: f64 = 1.05;
const GENTLE_ROLL_PER_S: f64 = 0.5;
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

/// Controls that bring the nose of `own` to `aim_ned`, a direction in the world.
pub fn steer(own: &AircraftState, fbw: &FbwSpec, mode: FbwMode, aim_ned: DVec3) -> Steer {
    let Some(aim) = (own.att.conjugate() * aim_ned).try_normalize() else {
        return Steer::default();
    };
    if own.gear.weight_on_wheels {
        return on_wheels(own, aim);
    }
    let off_nose = aim.x.clamp(-1.0, 1.0).acos();
    let coarse = smoothstep(FINE_RAD, off_nose);

    // Lift wanted across the nose, as an acceleration in body axes (y right, z down).
    let up = own.att.conjugate() * DVec3::NEG_Z;
    let up = DVec3::new(0.0, up.y, up.z);
    let side = DVec3::new(0.0, aim.y, aim.z)
        .try_normalize()
        .unwrap_or(DVec3::NEG_Z);
    let gentle = fbw.max_g_pos < GENTLE_G;
    let side = match up.try_normalize() {
        // Towards something behind it a heavy jet turns; it never loops.
        Some(u) if gentle && aim.x < 0.0 => {
            let right = DVec3::X.cross(u);
            right * if aim.dot(right) < 0.0 { -1.0 } else { 1.0 }
        }
        _ => side,
    };
    let per_s = match up.try_normalize() {
        Some(u) if gentle => {
            let rise = u * side.dot(u);
            (side - rise) * GENTLE_TURN_PER_S.0 + rise * GENTLE_TURN_PER_S.1
        }
        _ => side * TURN_PER_S,
    };
    let turn = per_s * (off_nose * own.tas_mps.max(60.0));
    let lift = turn + up * GRAVITY_MPS2;

    // Near the aim the jet stays upright and pushes, instead of rolling over
    // to pull at something just below the nose.
    let level = up.length();
    let mut bank_to = lift;
    if let Some(u) = up.try_normalize() {
        let least = 0.8 * GRAVITY_MPS2 * level;
        let missing = (least - lift.dot(u)).max(0.0);
        bank_to += u * (missing * (1.0 - coarse) * level);
    }
    let mut bank_error = bank_to.y.atan2(-bank_to.z);
    // Wings of 2 or 3 G turn no tighter beyond this bank: the jet only falls.
    if gentle && up.length() > 0.2 {
        let upright = up.y.atan2(-up.z);
        let bank = (bank_error - upright + PI).rem_euclid(2.0 * PI) - PI;
        bank_error = upright + bank.clamp(-GENTLE_BANK_RAD, GENTLE_BANK_RAD);
        bank_error = (bank_error + PI).rem_euclid(2.0 * PI) - PI;
    }
    // With almost no lift wanted its direction means nothing.
    let sure = (bank_to.length() / (0.5 * GRAVITY_MPS2)).min(1.0);
    let roll_per_s = if gentle {
        GENTLE_ROLL_PER_S
    } else {
        ROLL_PER_S
    };
    let roll_rate = roll_per_s * bank_error * sure;
    let most = ROLL_MOST.0 + (ROLL_MOST.1 - ROLL_MOST.0) * coarse;
    let roll = (roll_rate / fbw.max_roll_rate_deg_s.to_radians()).clamp(-most, most);

    // The part of the wanted lift that the wings can give at this bank. In a
    // big turn the jet waits for the bank rather than pushing.
    let air = AtmosphereSample::at_altitude(own.altitude_m());
    let (stick_back_g, stick_forward_g) = fbw.stick_g(air.dynamic_pressure_pa(own.tas_mps));
    let g = (-lift.z / GRAVITY_MPS2).clamp(stick_forward_g * (1.0 - coarse), stick_back_g);
    let hands_off = fbw.hands_off_g(-up.z);
    let pitch = if g >= hands_off {
        (g - hands_off) / (stick_back_g - hands_off).max(0.1)
    } else {
        (g - hands_off) / (hands_off - stick_forward_g).max(0.1)
    };
    // A pilot steps on the pedal of the engine that still runs.
    let feet = if own.pulls_unevenly() {
        FEET_PER_RAD * own.beta_rad
    } else {
        0.0
    };
    let yaw = (aim.y * 2.0 * (1.0 - coarse)).clamp(-0.25, 0.25) + feet.clamp(-0.6, 0.6);

    let (pitch, roll) = match mode {
        FbwMode::Normal => (pitch, roll),
        // The stick is the tail itself here, with nobody damping it.
        FbwMode::Direct => (
            pitch * 0.5 - 0.6 * own.omega_body_rad_s.y,
            roll - 0.25 * own.omega_body_rad_s.x,
        ),
    };
    Steer {
        pitch: pitch.clamp(-1.0, 1.0),
        roll: roll.clamp(-1.0, 1.0),
        yaw,
    }
}

/// Nosewheel towards the aim, and the nose up once fast enough to fly.
fn on_wheels(own: &AircraftState, aim: DVec3) -> Steer {
    let heading_error = aim.y.atan2(aim.x);
    let lift_nose = if own.tas_mps > ROTATE_FROM_MPS {
        (-aim.z * 3.0 - 0.5 * own.omega_body_rad_s.y).clamp(0.0, 1.0)
    } else {
        0.0
    };
    Steer {
        pitch: lift_nose,
        roll: 0.0,
        yaw: (heading_error * 2.5 - own.omega_body_rad_s.z * 0.8).clamp(-1.0, 1.0),
    }
}

/// `dir` turned right and up by the given angles as somebody upright sees it,
/// kept within `reach_rad` of `nose`. All in NED.
pub fn push_aim(dir: DVec3, right_rad: f64, up_rad: f64, nose: DVec3, reach_rad: f64) -> DVec3 {
    // Past straight up there is no right; near it the last few degrees hold.
    let across = DVec3::Z.cross(dir).try_normalize().unwrap_or(DVec3::Y);
    let elevation = (-dir.z).clamp(-1.0, 1.0).asin();
    let most = 88f64.to_radians();
    let up_rad = (elevation + up_rad).clamp(-most, most) - elevation;
    // Sideways movement is an angle on the sky, not a change of heading.
    let heading = right_rad / elevation.cos().max(0.2);
    let turned =
        DQuat::from_axis_angle(DVec3::Z, heading) * (DQuat::from_axis_angle(across, up_rad) * dir);
    within(turned.normalize(), nose, reach_rad)
}

/// `dir`, or the nearest direction to it within `reach_rad` of `nose`.
fn within(dir: DVec3, nose: DVec3, reach_rad: f64) -> DVec3 {
    let angle = nose.dot(dir).clamp(-1.0, 1.0).acos();
    match nose.cross(dir).try_normalize() {
        Some(axis) if angle > reach_rad => {
            (DQuat::from_axis_angle(axis, reach_rad) * nose).normalize()
        }
        _ => dir,
    }
}

fn smoothstep((lo, hi): (f64, f64), x: f64) -> f64 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SIM_DT_S;
    use crate::aircraft::{AircraftSpec, ControlInputs, step_aircraft, test_jets as jets};

    fn direction(heading_deg: f64, pitch_deg: f64) -> DVec3 {
        let (sh, ch) = heading_deg.to_radians().sin_cos();
        let (sp, cp) = pitch_deg.to_radians().sin_cos();
        DVec3::new(ch * cp, sh * cp, -sp)
    }

    struct Flown {
        /// Off-nose angle at each tick, degrees.
        error_deg: Vec<f64>,
        /// Bank at each tick, degrees.
        bank_deg: Vec<f64>,
        max_g: f64,
        end: AircraftState,
    }

    /// Flies north at 3,000 m towards a fixed aim.
    fn fly(spec: &AircraftSpec, aim: DVec3, tas_mps: f64, seconds: f64, mode: FbwMode) -> Flown {
        let start = DVec3::new(0.0, 0.0, -3000.0);
        let mut s = AircraftState::airborne(spec, start, 0.0, tas_mps, 0.5, 0.8);
        let mut out = Flown {
            error_deg: vec![],
            bank_deg: vec![],
            max_g: 0.0,
            end: s,
        };
        for _ in 0..(seconds / SIM_DT_S) as usize {
            let c = steer(&s, &spec.fbw, mode, aim);
            let inputs = ControlInputs {
                pitch: c.pitch,
                roll: c.roll,
                yaw: c.yaw,
                throttle: 0.8,
                fbw_mode: mode,
                ..ControlInputs::default()
            };
            // Far below: a quick jet dives 3 km in the time.
            step_aircraft(
                spec,
                &mut s,
                &inputs,
                DVec3::ZERO,
                &|_, _| -9000.0,
                SIM_DT_S,
            );
            let nose = s.att * DVec3::X;
            out.error_deg.push(nose.angle_between(aim).to_degrees());
            out.bank_deg.push(s.euler_rad().2.to_degrees());
            out.max_g = out.max_g.max(s.nz_g);
        }
        out.end = s;
        out
    }

    #[test]
    fn the_nose_settles_on_the_aim() {
        for spec in jets() {
            for (heading, pitch, tas, within_s) in [
                (5.0, 0.0, 250.0, 4.0),
                (0.0, 8.0, 250.0, 4.0),
                (0.0, -8.0, 250.0, 4.0),
                (45.0, 0.0, 250.0, 7.0),
                (-90.0, 10.0, 250.0, 11.0),
                (120.0, 0.0, 250.0, 14.0),
                (30.0, -30.0, 250.0, 8.0),
                (0.0, 60.0, 280.0, 8.0),
                (30.0, 0.0, 140.0, 10.0),
                (45.0, 0.0, 330.0, 8.0),
            ] {
                let f = fly(&spec, direction(heading, pitch), tas, 20.0, FbwMode::Normal);
                let from = (within_s / SIM_DT_S) as usize;
                let settled = f.error_deg.iter().rposition(|e| *e > 1.0).unwrap_or(0);
                let late = f.error_deg[from..].iter().fold(0.0_f64, |a, b| a.max(*b));
                eprintln!(
                    "{} {heading:+.0}/{pitch:+.0} at {tas} m/s: within 1 deg from {:.1} s, later {late:.2} deg, \
                 {:.1} G, end bank {:.1} deg, {:.0} m/s",
                    spec.id,
                    settled as f64 * SIM_DT_S,
                    f.max_g,
                    f.end.euler_rad().2.to_degrees(),
                    f.end.tas_mps,
                );
                assert!(late < 1.0, "{heading}/{pitch} at {tas}: {late:.2} deg");
                assert!(f.max_g < 9.6, "{:.1} G", f.max_g);
            }
        }
    }

    #[test]
    fn a_small_error_needs_little_bank_and_never_a_roll_over() {
        for spec in jets() {
            let down = fly(&spec, direction(0.0, -5.0), 250.0, 5.0, FbwMode::Normal);
            assert!(down.bank_deg.iter().all(|b| b.abs() < 5.0));
            let aside = fly(&spec, direction(1.0, 0.0), 250.0, 5.0, FbwMode::Normal);
            let most = aside.bank_deg.iter().fold(0.0_f64, |a, b| a.max(b.abs()));
            eprintln!("{} 1 deg aside: bank up to {most:.1} deg", spec.id);
            assert!(most < 35.0, "{most:.1}");
        }
    }

    #[test]
    fn the_wings_do_not_rock_in_slow_flight() {
        for spec in jets() {
            let f = fly(&spec, direction(30.0, 0.0), 140.0, 20.0, FbwMode::Normal);
            let late = &f.bank_deg[(10.0 / SIM_DT_S) as usize..];
            let most = late.iter().fold(0.0_f64, |a, b| a.max(b.abs()));
            eprintln!(
                "{} bank after 10 s at 140 m/s: up to {most:.1} deg",
                spec.id
            );
            assert!(most < 4.0, "{}: {most:.1}", spec.id);
        }
    }

    #[test]
    fn an_aim_behind_the_jet_is_reached() {
        for spec in jets() {
            for heading in [179.0, 180.0, -170.0] {
                let f = fly(&spec, direction(heading, 0.0), 260.0, 30.0, FbwMode::Normal);
                assert!(f.error_deg[f.error_deg.len() - 1] < 1.0, "{heading}");
            }
        }
    }

    #[test]
    fn direct_law_stays_flyable() {
        for spec in jets() {
            let f = fly(&spec, direction(20.0, 5.0), 230.0, 20.0, FbwMode::Direct);
            let late = f.error_deg[f.error_deg.len() - 600..]
                .iter()
                .fold(0.0_f64, |a, b| a.max(*b));
            eprintln!("{} direct law: {late:.2} deg off in the last 5 s", spec.id);
            assert!(late < 5.0, "{late:.2}");
        }
    }

    #[test]
    fn the_aim_moves_evenly_and_stays_in_reach() {
        let nose = DVec3::X;
        let whole = push_aim(nose, 0.4, 0.2, nose, 2.0);
        let mut parts = nose;
        for _ in 0..100 {
            parts = push_aim(parts, 0.004, 0.002, nose, 2.0);
        }
        assert!(whole.angle_between(parts).to_degrees() < 2.0);
        assert!(whole.y > 0.0 && whole.z < 0.0, "right and up");
        for _ in 0..500 {
            parts = push_aim(parts, 0.01, 0.01, nose, 2.0);
            assert!(parts.is_normalized() && nose.angle_between(parts) < 2.001);
        }
    }

    #[test]
    fn on_the_runway_it_steers_the_nosewheel() {
        let spec = jets().remove(0);
        let mut s = AircraftState::on_runway(&spec, 0.0, 0.0, 0.0, 0.0, 0.5);
        s.gear.weight_on_wheels = true;
        let c = steer(&s, &spec.fbw, FbwMode::Normal, direction(20.0, 30.0));
        assert!(c.yaw > 0.5 && c.roll == 0.0 && c.pitch == 0.0);
        s.tas_mps = 80.0;
        let c = steer(&s, &spec.fbw, FbwMode::Normal, direction(0.0, 10.0));
        assert!(c.pitch > 0.3 && c.yaw.abs() < 1e-6);
    }
}
