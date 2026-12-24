//! Shaking of the view with the jet: wheels on the ground, the afterburner
//! and rough air.
//!
//! The ground's unevenness depends on the distance rolled, so the shaking
//! quickens with speed and ends when the wheels leave the ground. Everything
//! moves with the flight's own clock and stands still in a pause.
//!
//! ESTIMATED: every size and rate here is set by eye.

use glam::{Quat, Vec3};
use sortie_render::camera::CameraBasis;

use crate::cameras::CameraPose;

/// Length of the runway's concrete slabs, metres.
const SLAB_M: f32 = 7.5;
/// Ground speed at which a runway shakes the jet fully, m/s.
const RUNWAY_FULL_MPS: f32 = 75.0;
/// The same for grass and earth.
const SOFT_FULL_MPS: f32 = 25.0;
/// Below this the jet stands, m/s.
const STANDING_MPS: f32 = 0.5;

/// Largest turn of the view by each cause, as a share of the view's height.
const RUNWAY_SHARE: f32 = 0.006;
const SOFT_SHARE: f32 = 0.011;
const KNOCK_SHARE: f32 = 0.0055;
const BURNER_SHARE: f32 = 0.0025;
const AIR_SHARE: f32 = 0.0055;

/// How fast a knock dies away, 1/s.
const KNOCK_FADE_PER_S: f32 = 11.0;
/// Descent rate that gives the hardest knock at touchdown, m/s.
const HARD_LANDING_MPS: f32 = 3.0;
/// The hardest touchdown and the lighting of the afterburner, in knocks from
/// a slab at full speed.
const LANDING_KNOCKS: f32 = 4.0;
const LIGHT_KNOCKS: f32 = 2.2;
/// Afterburner level that counts as lit, and as out again.
const LIT: (f32, f32) = (0.04, 0.01);
/// The view widens by this share in full afterburner.
const BURNER_WIDENS: f32 = 0.045;
/// Calibrated airspeeds at which fast air starts to shake the jet and shakes
/// it most, m/s, and how much of the stall's buffet that is.
const FAST_AIR_MPS: (f32, f32) = (230.0, 400.0);
const FAST_AIR_PART: f32 = 0.3;
/// The last seconds shake it this much harder than the stall's buffet.
const DREAD_PART: f32 = 1.5;

/// What acts on the jet in one frame.
#[derive(Debug, Clone, Copy, Default)]
pub struct Forces {
    /// Speed over the ground if the wheels carry the jet, m/s.
    pub rolling_mps: Option<f32>,
    /// The wheels are off the pavement.
    pub soft_ground: bool,
    /// Descent rate at the moment the wheels touched, m/s; zero otherwise.
    pub touchdown_mps: f32,
    /// Afterburner level, `0..=1`.
    pub afterburner: f32,
    /// How much the air tears at the jet, `0..=1`.
    pub rush: f32,
    /// Calibrated airspeed, m/s.
    pub cas_mps: f32,
    /// Shaking of the last seconds, `0..=1`.
    pub dread: f32,
}

/// What of it is heard, each `0..=1`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Heard {
    /// Rumble of the wheels.
    pub wheels: f32,
    /// A wheel struck a joint between two slabs in this frame.
    pub joint: f32,
    /// The wheels touched down in this frame.
    pub touchdown: f32,
}

/// The shaking at this moment.
#[derive(Debug, Clone, Default)]
pub struct Tremor {
    clock_s: Option<f32>,
    time_s: f32,
    rolled_m: f32,
    /// Smoothed strengths: runway, soft ground, afterburner and air.
    runway: f32,
    soft: f32,
    burner: f32,
    air: f32,
    /// What is left of the last knock.
    knock: f32,
    lit: bool,
}

impl Tremor {
    /// Moves on to `clock_s`, the flight's own time.
    pub fn step(&mut self, clock_s: f32, f: &Forces) -> Heard {
        let Some(last_s) = self.clock_s.replace(clock_s) else {
            // An afterburner that already burns does not light.
            self.lit = f.afterburner > LIT.0;
            self.burner = f.afterburner;
            return Heard::default();
        };
        let dt = (clock_s - last_s).clamp(0.0, 0.1);
        if dt == 0.0 {
            return Heard::default();
        }
        self.time_s += dt;
        self.knock *= (-KNOCK_FADE_PER_S * dt).exp();
        let mut heard = Heard::default();

        let speed = f.rolling_mps.unwrap_or(0.0);
        let rolls = speed > STANDING_MPS;
        let on_runway = (speed / RUNWAY_FULL_MPS).min(1.0);
        let (mut runway, mut soft) = (0.0, 0.0);
        if rolls && f.soft_ground {
            soft = (speed / SOFT_FULL_MPS).min(1.0).sqrt();
        } else if rolls {
            runway = on_runway.powf(0.8);
        }
        if rolls {
            let slab = (self.rolled_m / SLAB_M).floor();
            self.rolled_m += speed * dt;
            if !f.soft_ground && (self.rolled_m / SLAB_M).floor() > slab {
                // Joints differ, or they would sound like a machine.
                let uneven = 0.7 + 0.3 * (slab * 2.4).sin();
                heard.joint = (0.25 + 0.75 * on_runway) * uneven;
                self.strike(heard.joint);
            }
        }
        if f.touchdown_mps > 0.0 {
            heard.touchdown = (f.touchdown_mps / HARD_LANDING_MPS).clamp(0.15, 1.0);
            self.strike(LANDING_KNOCKS * heard.touchdown);
        }
        if f.afterburner > LIT.0 && !self.lit {
            self.lit = true;
            self.strike(LIGHT_KNOCKS);
        } else if f.afterburner < LIT.1 {
            self.lit = false;
        }

        let (from, to) = FAST_AIR_MPS;
        let fast = FAST_AIR_PART * ((f.cas_mps - from) / (to - from)).clamp(0.0, 1.0);
        let ease = |per_s: f32| 1.0 - (-per_s * dt).exp();
        self.runway += (runway - self.runway) * ease(12.0);
        self.soft += (soft - self.soft) * ease(12.0);
        self.burner += (f.afterburner - self.burner) * ease(5.0);
        let air = f.rush.max(fast) + DREAD_PART * f.dread;
        self.air += (air - self.air) * ease(6.0);
        heard.wheels = runway.max(soft);
        heard
    }

    fn strike(&mut self, knock: f32) {
        self.knock = self.knock.max(knock);
    }

    /// Turn of the view up, right and clockwise, as shares of its height.
    fn turn(&self) -> Vec3 {
        // Waves of the ground, by their lengths in metres.
        let over = |length_m: f32, phase: f32| {
            (std::f32::consts::TAU * (self.rolled_m / length_m).fract() + phase).sin()
        };
        let ground = Vec3::new(
            0.45 * over(23.0, 0.0) + 0.35 * over(11.3, 1.1) + 0.2 * over(6.1, 2.7),
            0.4 * over(17.0, 0.6) + 0.2 * over(8.3, 2.0),
            0.5 * over(19.0, 1.9) + 0.3 * over(9.7, 0.3),
        );
        // Waves in time, by their rates in rad/s.
        let at = |rate: f32, phase: f32| (self.time_s * rate + phase).sin();
        let engine = Vec3::new(
            0.6 * at(83.0, 0.0) + 0.4 * at(57.0, 1.3),
            0.5 * at(71.0, 0.7),
            0.3 * at(44.0, 2.1),
        );
        let air = Vec3::new(
            0.55 * at(49.0, 0.4) + 0.45 * at(77.0, 2.2),
            0.4 * at(38.0, 1.6),
            0.8 * at(31.0, 0.9) + 0.4 * at(53.0, 0.1),
        );
        // A knock throws the view up first.
        let knock = Vec3::new(1.0, 0.25 * at(47.0, 0.0), 0.3 * at(39.0, 0.8))
            * (self.knock * self.knock_wave());
        ground * (RUNWAY_SHARE * self.runway + SOFT_SHARE * self.soft)
            + engine * (BURNER_SHARE * self.burner)
            + air * (AIR_SHARE * self.air)
            + knock * KNOCK_SHARE
    }

    fn knock_wave(&self) -> f32 {
        (self.time_s * 62.0).cos()
    }

    /// Shakes the view. `strength` is the player's setting, `0..=1`.
    pub fn shake(&self, pose: &mut CameraPose, strength: f32) {
        // A narrow view magnifies the shaking, so it follows the angle seen.
        let turn = self.turn() * (pose.vertical_fov_rad * strength);
        let [right, up, forward] =
            [pose.basis.right, pose.basis.up, pose.basis.forward].map(Vec3::from);
        let by = Quat::from_axis_angle(right, turn.x)
            * Quat::from_axis_angle(up, -turn.y)
            * Quat::from_axis_angle(forward, turn.z);
        pose.basis = CameraBasis {
            right: (by * right).to_array(),
            up: (by * up).to_array(),
            forward: (by * forward).to_array(),
        };
        pose.vertical_fov_rad *= 1.0 + BURNER_WIDENS * self.burner * strength;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cameras::{CameraMode, CameraRig};
    use glam::DVec3;

    const DT: f32 = 1.0 / 60.0;

    fn pose() -> CameraPose {
        let mut rig = CameraRig::new(CameraMode::Chase, DVec3::Y * 100.0, DVec3::NEG_Z);
        let level = (
            Vec3::X.to_array(),
            Vec3::Y.to_array(),
            Vec3::NEG_Z.to_array(),
        );
        rig.evaluate(
            DVec3::Y * 100.0,
            DVec3::ZERO,
            Quat::IDENTITY,
            level,
            Vec3::ZERO,
            &|_, _| 0.0,
            0.0,
        )
    }

    /// Farthest the view turns from its calm direction, degrees.
    fn shaken_deg(t: &Tremor, strength: f32) -> f32 {
        let calm = pose();
        let mut p = calm;
        t.shake(&mut p, strength);
        Vec3::from(p.basis.forward)
            .angle_between(Vec3::from(calm.basis.forward))
            .to_degrees()
    }

    /// Largest shaking within `seconds`, after half a second to settle, and
    /// the joints heard.
    fn run(t: &mut Tremor, from_s: f32, seconds: f32, f: &Forces) -> (f32, u32) {
        let (mut most, mut joints) = (0.0_f32, 0);
        for k in 0..(seconds / DT) as u32 {
            let heard = t.step(from_s + k as f32 * DT, f);
            joints += u32::from(heard.joint > 0.0);
            if k > 30 {
                most = most.max(shaken_deg(t, 1.0));
            }
        }
        (most, joints)
    }

    fn rolling(mps: f32) -> Forces {
        Forces {
            rolling_mps: Some(mps),
            ..Forces::default()
        }
    }

    #[test]
    fn the_runway_shakes_more_with_speed_and_stops_at_lift_off() {
        assert_eq!(run(&mut Tremor::default(), 0.0, 2.0, &rolling(0.0)).0, 0.0);
        let (taxi, _) = run(&mut Tremor::default(), 0.0, 4.0, &rolling(8.0));
        let mut t = Tremor::default();
        let (fast, _) = run(&mut t, 0.0, 4.0, &rolling(75.0));
        assert!(taxi > 0.01 && fast > 1.8 * taxi, "{taxi} {fast}");
        assert!((0.2..1.0).contains(&fast), "{fast}");
        run(&mut t, 4.0, 1.5, &Forces::default());
        assert!(shaken_deg(&t, 1.0) < 0.01);
    }

    #[test]
    fn grass_is_rougher_than_the_runway_and_has_no_joints() {
        let grass = Forces {
            soft_ground: true,
            ..rolling(30.0)
        };
        let (rough, none) = run(&mut Tremor::default(), 0.0, 4.0, &grass);
        let (paved, joints) = run(&mut Tremor::default(), 0.0, 4.0, &rolling(30.0));
        assert!(rough > 1.5 * paved, "{rough} {paved}");
        assert_eq!(none, 0);
        // 120 m of slabs.
        assert!((15..=16).contains(&joints), "{joints}");
    }

    #[test]
    fn the_afterburner_kicks_when_it_lights_and_then_trembles() {
        let mut t = Tremor::default();
        t.step(0.0, &Forces::default());
        let burning = Forces {
            afterburner: 1.0,
            ..Forces::default()
        };
        let mut kick = 0.0_f32;
        for k in 1..10 {
            t.step(k as f32 * DT, &burning);
            kick = kick.max(shaken_deg(&t, 1.0));
        }
        let (steady, _) = run(&mut t, 10.0 * DT, 3.0, &burning);
        assert!(steady > 0.02 && kick > 2.0 * steady, "{kick} {steady}");
        let mut p = pose();
        let calm = p.vertical_fov_rad;
        t.shake(&mut p, 1.0);
        assert!(p.vertical_fov_rad > 1.03 * calm);
    }

    #[test]
    fn a_hard_landing_knocks_harder_than_a_soft_one() {
        let land = |mps: f32| {
            let mut t = Tremor::default();
            t.step(0.0, &Forces::default());
            let touch = Forces {
                touchdown_mps: mps,
                ..rolling(70.0)
            };
            let heard = t.step(DT, &touch);
            (heard.touchdown, t.knock)
        };
        let (soft, hard) = (land(0.6), land(3.0));
        assert!(hard.0 > 2.0 * soft.0 && hard.1 > 2.0 * soft.1);
    }

    #[test]
    fn a_pause_freezes_it_and_the_setting_turns_it_off() {
        let mut t = Tremor::default();
        run(&mut t, 0.0, 1.0, &rolling(60.0));
        let clock = t.clock_s.expect("ran");
        let before = shaken_deg(&t, 1.0);
        assert_eq!(t.step(clock, &rolling(60.0)), Heard::default());
        assert_eq!(shaken_deg(&t, 1.0), before);
        let (calm, mut p) = (pose(), pose());
        t.shake(&mut p, 0.0);
        assert_eq!(p.vertical_fov_rad, calm.vertical_fov_rad);
        assert!(Vec3::from(p.basis.forward).distance(Vec3::from(calm.basis.forward)) < 1e-6);
    }
}
