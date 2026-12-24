//! The pilot's body as a weight in its straps.
//!
//! The jet moves and the body lags: the chest leans against the harness, the
//! shoulders sag under G, elbows and knees swing. The muscles then brace and
//! take part of the lean back. Hands move the controls with the speed of an
//! arm, the shoulders follow a turn of the head, and the pilot breathes.
//!
//! ESTIMATED: how far everything moves is set by eye. The springs of the trunk
//! follow the usual findings for seated people, whose body resonates near
//! 4 to 5 Hz up and down and near 1 to 2 Hz sideways and fore and aft (M. J.
//! Griffin, Handbook of Human Vibration, 1990).

use glam::Vec3;
use sortie_audio::PilotControls;
use sortie_render::pilot_body::PilotPose;

use super::head::Motion;
use super::weight::{AT_REST_G, Sprung, approach, soft, steps};

/// Springs: natural frequency (rad/s) and damping ratio.
const LEAN: (f32, f32) = (9.4, 0.42);
const SINK: (f32, f32) = (26.0, 0.40);
const TURN: (f32, f32) = (6.5, 0.80);
const SHOULDERS: (f32, f32) = (18.0, 0.45);
const ELBOWS: (f32, f32) = (11.0, 0.33);
const KNEES: (f32, f32) = (12.5, 0.38);
const STICK: (f32, f32) = (30.0, 0.85);
const THROTTLE: (f32, f32) = (13.0, 1.0);

/// Lean of the chest, radians for each G and the most the harness allows.
const TILT_RAD: (f32, f32) = (0.11, 0.12);
const FORWARD_RAD: (f32, f32) = (0.10, 0.10);
/// The seat's back is just behind.
const BACK_LIMIT_RAD: f32 = 0.03;
/// The chest slumps forward this far for each G above one.
const SLUMP_RAD_PER_G: f32 = 0.006;
/// The spine and the cushion give, metres for each G and the most.
const SINK_M: (f32, f32) = (0.0045, 0.032);
/// Shoulders sag against the chest.
const SAG_M: (f32, f32) = (0.005, 0.034);
/// Swing of the elbows: sideways, down, fore and aft, metres for each G.
const ELBOW_M_PER_G: Vec3 = Vec3::new(0.075, 0.011, 0.05);
const ELBOW_LIMIT_M: f32 = 0.085;
/// Swing of both knees to one side, and how far they fall apart under G.
const KNEE_SIDE_M_PER_G: f32 = 0.055;
const KNEE_APART_M_PER_G: f32 = 0.006;
const KNEE_LIMIT_M: f32 = 0.045;

/// The muscles notice a steady push in this time and take back this share.
const BRACE_PER_S: f32 = 1.3;
const BRACED: f32 = 0.55;
/// A straining pilot is this much stiffer.
const TENSE: f32 = 0.35;
/// The chest leans and turns after the hand on the gear lever.
const REACH_LEAN_RAD: f32 = 0.05;
const REACH_TURN_RAD: f32 = 0.10;
/// A hard pull on the stick comes from the shoulder.
const PULL_LEAN_RAD: f32 = 0.012;

/// Shaking of the seat, G: at the stall and on a runway.
const BUFFET_G: f32 = 0.75;
const WHEELS_G: f32 = 0.16;
/// Speed that a slab joint and a touchdown give the body, m/s.
const JOINT_MPS: f32 = 0.05;
const TOUCHDOWN_MPS: f32 = 0.17;
/// An arm weighs more under G: the reach slows by this share for each G.
const HEAVY_ARM: f32 = 0.13;
/// Nobody sits quite still, radians.
const FIDGET_RAD: f32 = 0.006;

/// Breaths per second at rest and when worked hard.
const CALM_HZ: f32 = 0.27;
const HARD_HZ: f32 = 0.75;
/// Load factor where breathing starts to be work, and where it is hardest.
const LOAD_G: (f32, f32) = (2.0, 7.0);
/// Above this the pilot strains: holds a full breath and snatches a new one
/// every [`STRAIN_S`].
const STRAIN_G: f32 = 4.5;
const STRAIN_S: f32 = 3.0;
/// How hard fear alone makes the pilot breathe, with a missile on the way.
const FEAR: f32 = 0.55;
/// Change of the chest that counts as air rushing at full strength, 1/s.
const FULL_FLOW_PER_S: f32 = 3.5;
/// The G-suit fills from the first load factor and is hard at the second.
const SUIT_G: (f32, f32) = (2.0, 8.0);
/// Seconds to get out of breath, and to recover.
const TIRE_S: f32 = 3.0;
const RECOVER_S: f32 = 14.0;
/// Fear for one's life takes the breath in this time, and adds these breaths
/// each second.
const FRIGHT_S: f32 = 0.35;
const PANT_HZ: f32 = 0.65;

/// Left hand: out to the lever, on it, and back, seconds.
const OUT_S: f32 = 0.55;
const HOLD_S: f32 = 0.35;
const BACK_S: f32 = 0.65;
/// The lever moves this long after the hand has arrived.
const PUSH_S: f32 = 0.10;

/// The pilot's body between frames.
#[derive(Debug, Clone)]
pub struct Body {
    /// Effort, `0` calm to `1` out of breath.
    effort: f32,
    /// Part of the breath, `0..1`; in is the first 40%.
    phase: f32,
    breath: f32,
    /// Air into the chest, `+` in, 1/s, and whether the breath is held.
    flow_per_s: f32,
    straining: bool,
    /// Pressure of the G-suit, `0..=1`.
    suit: f32,
    /// A missile is on its way here.
    pub alarmed: bool,
    /// Afraid for their life, `0..=1`.
    pub fear: f32,
    trigger: f32,
    /// Seconds since the left hand set off, if it is away.
    reaching_s: Option<f32>,
    /// Position of the gear lever.
    lever_down: bool,

    /// Forward, turn and tilt of the chest, radians: `x` forward, `y` left,
    /// `z` right. The turn has a spring of its own.
    lean: Sprung,
    turn: Sprung,
    /// The spine and cushion give, metres.
    sink: Sprung,
    shoulders: Sprung,
    elbows: Sprung,
    /// `x`: both to the left. `y`: apart.
    knees: Sprung,
    /// Pitch, roll and yaw as hand and feet hold them, `-1..=1`.
    stick: Sprung,
    /// `x`: the lever, `0..=1`.
    throttle: Sprung,
    /// The part of the push the muscles have noticed, G.
    braced_g: Vec3,
    time_s: f32,
    fresh: bool,
}

/// Where the player holds the controls.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Held {
    pub pitch: f32,
    pub roll: f32,
    pub yaw: f32,
    pub throttle: f32,
    pub trigger: bool,
    pub gear_down: bool,
}

/// What acts on the body in one frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Push {
    pub motion: Motion,
    /// Rumble of the wheels and a knock from a slab joint, `0..=1`.
    pub wheels: f32,
    pub joint: f32,
    /// Where the shoulders want to turn, radians, `+` right.
    pub look_turn_rad: f32,
}

impl Body {
    pub fn new(gear_down: bool) -> Self {
        Self {
            effort: 0.0,
            phase: 0.0,
            breath: 0.0,
            flow_per_s: 0.0,
            straining: false,
            suit: 0.0,
            alarmed: false,
            fear: 0.0,
            trigger: 0.0,
            reaching_s: None,
            lever_down: gear_down,
            lean: Sprung::default(),
            turn: Sprung::default(),
            sink: Sprung::default(),
            shoulders: Sprung::default(),
            elbows: Sprung::default(),
            knees: Sprung::default(),
            stick: Sprung::default(),
            throttle: Sprung::default(),
            braced_g: Vec3::ZERO,
            time_s: 0.0,
            fresh: true,
        }
    }

    /// Gear lever of the cockpit. It follows the command when the hand gets
    /// there; the gear itself does not wait for it.
    pub fn lever_down(&self) -> bool {
        self.lever_down
    }

    /// Moves on by one frame.
    pub fn step(&mut self, held: &Held, push: &Push, dt_s: f32) {
        if dt_s <= 0.0 {
            return;
        }
        let nz_g = push.motion.felt_g.y;
        self.breathe(nz_g, dt_s);
        let pull = if held.trigger { 1.0 } else { 0.0 };
        self.trigger += (pull - self.trigger) * approach(30.0, dt_s);
        self.move_left_hand(held.gear_down, nz_g, dt_s);
        self.sway(held, push, dt_s);
    }

    fn breathe(&mut self, nz_g: f32, dt_s: f32) {
        let work = ((nz_g.abs() - LOAD_G.0) / (LOAD_G.1 - LOAD_G.0)).clamp(0.0, 1.0);
        let work = if self.alarmed { work.max(FEAR) } else { work };
        let work = work.max(self.fear);
        let time = if self.fear > 0.0 {
            FRIGHT_S
        } else if work > self.effort {
            TIRE_S
        } else {
            RECOVER_S
        };
        self.effort += (work - self.effort) * (1.0 - (-dt_s / time).exp());
        // Nobody holds the breath in fear.
        let straining = nz_g > STRAIN_G && self.fear <= 0.0;
        let rate = if straining {
            1.0 / STRAIN_S
        } else {
            CALM_HZ + (HARD_HZ - CALM_HZ) * self.effort + PANT_HZ * self.fear
        };
        self.phase = (self.phase + rate * dt_s).fract();
        let full = if straining {
            // A quick gasp out and in, then the breath is held.
            1.0 - 0.7 * bump(self.phase / 0.18)
        } else {
            let depth = 0.55 + 0.45 * self.effort;
            depth
                * if self.phase < 0.4 {
                    ease(self.phase / 0.4)
                } else {
                    1.0 - ease((self.phase - 0.4) / 0.6)
                }
        };
        // Straining starts at any part of a breath, so the chest eases over.
        let before = self.breath;
        self.breath += (full - self.breath) * approach(12.0, dt_s);
        self.flow_per_s = (self.breath - before) / dt_s;
        self.straining = straining;
        self.suit = ((nz_g - SUIT_G.0) / (SUIT_G.1 - SUIT_G.0)).clamp(0.0, 1.0);
    }

    fn move_left_hand(&mut self, gear_down: bool, nz_g: f32, dt_s: f32) {
        if let Some(t) = &mut self.reaching_s {
            *t += dt_s / (1.0 + HEAVY_ARM * (nz_g.abs() - 1.0).max(0.0));
            if *t >= OUT_S + PUSH_S && *t < OUT_S + HOLD_S {
                self.lever_down = gear_down;
            } else if *t >= OUT_S + HOLD_S + BACK_S {
                self.reaching_s = None;
            }
        } else if gear_down != self.lever_down {
            self.reaching_s = Some(0.0);
        }
    }

    /// Left hand, `0` on the throttle to `1` on the gear lever.
    fn reach(&self) -> f32 {
        let Some(t) = self.reaching_s else { return 0.0 };
        if t < OUT_S {
            ease(t / OUT_S)
        } else {
            1.0 - ease((t - OUT_S - HOLD_S) / BACK_S)
        }
    }

    /// What is heard of the body. `g_effect` is what G does to the sight,
    /// `1` blackout to `-1` red-out.
    pub fn sounds(&self, g_effect: f32) -> PilotControls {
        PilotControls {
            airflow: self.flow_per_s / FULL_FLOW_PER_S,
            strain: f32::from(u8::from(self.straining)),
            effort: self.effort,
            faint: g_effect.max(-0.5 * g_effect),
            suit: self.suit,
            fear: self.fear,
        }
    }

    /// Swings the weights of the body.
    fn sway(&mut self, held: &Held, push: &Push, dt_s: f32) {
        let m = &push.motion;
        let hold = Vec3::new(held.pitch, held.roll, held.yaw);
        let lever = Vec3::X * held.throttle;
        if self.fresh {
            // A flight starts with the hands where the controls already are.
            self.fresh = false;
            self.stick = Sprung::resting(hold);
            self.throttle = Sprung::resting(lever);
        }
        self.sink.speed.y -=
            TOUCHDOWN_MPS * m.touchdown_mps.clamp(0.0, 4.0) + JOINT_MPS * push.joint;
        self.shoulders.speed.y -= 0.8 * TOUCHDOWN_MPS * m.touchdown_mps.clamp(0.0, 4.0);

        let reach = self.reach();
        let tense = 1.0 + TENSE * self.effort;
        let (n, h) = steps(dt_s);
        for _ in 0..n {
            self.time_s = (self.time_s + h) % 3600.0;
            let g = m.felt_g - AT_REST_G + self.shaking_g(m.buffet, push.wheels);
            self.braced_g += (g - self.braced_g) * approach(BRACE_PER_S, h);
            let loose = g - self.braced_g * BRACED;

            let t = self.time_s;
            let fidget = Vec3::new(
                (t * 0.91).sin() + 0.6 * (t * 1.67 + 1.0).sin(),
                0.0,
                (t * 0.73 + 2.0).sin() + 0.6 * (t * 1.39).sin(),
            ) * (FIDGET_RAD / 1.6);
            let forward =
                -FORWARD_RAD.0 * loose.z + SLUMP_RAD_PER_G * g.y.max(0.0) + REACH_LEAN_RAD * reach
                    - PULL_LEAN_RAD * self.stick.at.x;
            let forward = if forward < 0.0 {
                soft(forward, BACK_LIMIT_RAD)
            } else {
                soft(forward, FORWARD_RAD.1)
            };
            let tilt = soft(TILT_RAD.0 * loose.x, TILT_RAD.1);
            let lean = Vec3::new(forward, 0.0, tilt) + fidget;
            self.lean.step(lean, LEAN.0 * tense, LEAN.1, h);
            // The back of the seat stops the chest without a bounce.
            if self.lean.at.x < -BACK_LIMIT_RAD {
                self.lean.at.x = -BACK_LIMIT_RAD;
                self.lean.speed.x = self.lean.speed.x.max(0.0);
            }
            let turn = Vec3::Y * (push.look_turn_rad + REACH_TURN_RAD * reach);
            self.turn.step(turn, TURN.0, TURN.1, h);

            let down = |(per_g, most): (f32, f32)| Vec3::Y * -soft(per_g * g.y, most);
            self.sink.step(down(SINK_M), SINK.0 * tense, SINK.1, h);
            let sag = down(SAG_M) * (1.0 - 0.4 * self.effort);
            self.shoulders
                .step(sag, SHOULDERS.0 * tense, SHOULDERS.1, h);

            let elbows =
                (-Vec3::new(loose.x, g.y, loose.z) * ELBOW_M_PER_G).clamp_length_max(ELBOW_LIMIT_M);
            self.elbows.step(elbows, ELBOWS.0 * tense, ELBOWS.1, h);
            let knees = Vec3::new(
                soft(-KNEE_SIDE_M_PER_G * loose.x, KNEE_LIMIT_M),
                soft(KNEE_APART_M_PER_G * g.y, KNEE_LIMIT_M),
                0.0,
            );
            self.knees.step(knees, KNEES.0 * tense, KNEES.1, h);

            self.stick.step(hold, STICK.0, STICK.1, h);
            self.throttle.step(lever, THROTTLE.0, THROTTLE.1, h);
        }
    }

    /// Shaking of the seat in buffet and on the wheels, G.
    fn shaking_g(&self, buffet: f32, wheels: f32) -> Vec3 {
        let wave = |per_s: f32, phase: f32| {
            let t = self.time_s * per_s;
            0.6 * (t + phase).sin() + 0.4 * (t * 1.73 + 2.3 * phase).sin()
        };
        let buffet = BUFFET_G * buffet.clamp(0.0, 1.0);
        let wheels = WHEELS_G * wheels.clamp(0.0, 1.0);
        Vec3::new(
            wave(17.0, 0.0),
            2.0 * wave(33.0, 1.1),
            0.5 * wave(21.0, 2.0),
        ) * buffet
            + Vec3::new(0.7 * wave(13.0, 0.7), 2.0 * wave(29.0, 0.3), 0.0) * wheels
    }

    /// Stick (pitch, roll) and pedals as hand and feet hold them.
    pub fn stick(&self) -> Vec3 {
        self.stick.at.clamp(Vec3::NEG_ONE, Vec3::ONE)
    }

    /// Throttle lever as the hand holds it.
    pub fn throttle(&self) -> f32 {
        self.throttle.at.x.clamp(0.0, 1.0)
    }

    /// Pose to draw. `sway` is the strength of the swinging, `0..=1`.
    pub fn pose(&self, sway: f32) -> PilotPose {
        let apart = Vec3::X * self.knees.at.y;
        let aside = Vec3::X * self.knees.at.x;
        PilotPose {
            turn_rad: self.turn.at.y,
            lean_rad: self.lean.at.x * sway,
            tilt_rad: self.lean.at.z * sway,
            push_m: self.sink.at * sway,
            sag_m: -self.shoulders.at.y * sway,
            elbow_sway_m: self.elbows.at * sway,
            knee_sway_m: [aside + apart, aside - apart].map(|k| k * sway),
            breath: self.breath,
            reach: self.reach(),
            trigger: self.trigger,
        }
    }
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t * (t * (6.0 * t - 15.0) + 10.0)
}

/// Up and down again while `t` goes from 0 to 1.
fn bump(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    (std::f32::consts::PI * t).sin().powi(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    fn pull(nz_g: f32) -> Push {
        felt(Vec3::Y * nz_g)
    }

    fn felt(felt_g: Vec3) -> Push {
        Push {
            motion: Motion {
                felt_g,
                ..Motion::default()
            },
            ..Push::default()
        }
    }

    fn gear(gear_down: bool) -> Held {
        Held {
            gear_down,
            ..Held::default()
        }
    }

    /// Breaths in 20 s at `nz_g`, after `warm_s` of it.
    fn breaths(nz_g: f32, warm_s: f32) -> usize {
        let mut b = Body::new(false);
        for _ in 0..(warm_s / DT) as u32 {
            b.step(&gear(false), &pull(nz_g), DT);
        }
        let mut last = b.phase;
        (0..(20.0 / DT) as u32)
            .filter(|_| {
                b.step(&gear(false), &pull(nz_g), DT);
                let new = b.phase < last;
                last = b.phase;
                new
            })
            .count()
    }

    #[test]
    fn breathes_faster_under_load_and_holds_when_straining() {
        let (calm, hard) = (breaths(1.0, 0.0), breaths(4.0, 10.0));
        assert!((4..=7).contains(&calm), "{calm}");
        assert!(hard > calm + 2, "{hard} against {calm}");
        let mut b = Body::new(false);
        let mut full = 0;
        for _ in 0..600 {
            b.step(&gear(false), &pull(7.0), DT);
            full += u32::from(b.breath > 0.85);
        }
        assert!(full > 400, "held for {full} of 600 frames");
    }

    #[test]
    fn breath_is_heard_more_under_load_and_with_a_missile_near() {
        let loudest = |nz_g: f32, alarmed| {
            let mut b = Body::new(false);
            b.alarmed = alarmed;
            let mut most = 0.0_f32;
            for k in 0..1200 {
                b.step(&gear(false), &pull(nz_g), DT);
                if k > 600 {
                    most = most.max(b.sounds(0.0).airflow.abs());
                }
            }
            most
        };
        let calm = loudest(1.0, false);
        assert!((0.05..0.35).contains(&calm), "{calm}");
        assert!(loudest(1.0, true) > 1.7 * calm);
        assert!(loudest(4.0, false) > 1.5 * calm);
        assert!(loudest(7.0, false) > 2.5 * calm);
        assert_eq!(Body::new(false).sounds(-0.8).faint, 0.4);
    }

    #[test]
    fn left_hand_moves_the_gear_lever_and_comes_back() {
        let mut b = Body::new(true);
        let (mut last, mut touched) = (0.0_f32, false);
        for k in 0..180 {
            let was = b.lever_down();
            b.step(&gear(false), &pull(1.0), DT);
            let r = b.pose(1.0).reach;
            assert!((r - last).abs() < 0.08, "hand jumps at frame {k}");
            if was && !b.lever_down() {
                touched = true;
                assert!(r > 0.99, "lever moved without the hand");
            }
            last = r;
        }
        assert!(touched && last == 0.0);
    }

    #[test]
    fn a_second_gear_command_on_the_way_back_gets_its_own_reach() {
        let mut b = Body::new(true);
        for k in 0..400 {
            b.step(&gear(k > 70), &pull(1.0), DT);
        }
        assert!(b.lever_down());
        assert_eq!(b.pose(1.0).reach, 0.0);
    }

    #[test]
    fn trigger_finger_is_quick() {
        let mut b = Body::new(false);
        for _ in 0..6 {
            let held = Held {
                trigger: true,
                ..Held::default()
            };
            b.step(&held, &pull(1.0), DT);
        }
        assert!(b.pose(1.0).trigger > 0.9);
    }

    /// Runs `s` seconds and gives every pose.
    fn poses(b: &mut Body, push: &Push, s: f32, dt: f32) -> Vec<PilotPose> {
        (0..(s / dt).round() as u32)
            .map(|_| {
                b.step(&gear(false), push, dt);
                b.pose(1.0)
            })
            .collect()
    }

    #[test]
    fn a_sideways_push_throws_the_body_the_other_way_past_its_rest() {
        let mut b = Body::new(false);
        // The jet jumps to the left, so the pilot leans to the right.
        let all = poses(&mut b, &felt(Vec3::new(0.8, 1.0, 0.0)), 5.0, DT);
        let most = all.iter().map(|p| p.tilt_rad).fold(0.0, f32::max);
        let rest = all.last().expect("poses").tilt_rad;
        assert!((0.05..0.16).contains(&most), "{most}");
        assert!(rest > 0.01 && most > 1.4 * rest, "{most} against {rest}");
        let early = all[2];
        assert!(early.tilt_rad < 0.3 * most, "no weight: {}", early.tilt_rad);
        assert!(all[15].elbow_sway_m.x < -0.02 && all[15].knee_sway_m[0].x < 0.0);
        // Let go, it swings through the middle to the other side.
        let after = poses(&mut b, &pull(1.0), 3.0, DT);
        assert!(after.iter().any(|p| p.tilt_rad < -0.005));
    }

    #[test]
    fn g_presses_the_body_down_and_weightlessness_lifts_it() {
        let at = |g: f32| {
            let mut b = Body::new(false);
            *poses(&mut b, &pull(g), 4.0, DT).last().expect("poses")
        };
        let (heavy, light) = (at(8.0), at(-1.0));
        assert!((-0.034..-0.02).contains(&heavy.push_m.y), "{heavy:?}");
        assert!(heavy.sag_m > 0.012 && heavy.lean_rad > 0.02, "{heavy:?}");
        assert!(light.push_m.y > 0.005 && light.sag_m < -0.005, "{light:?}");
        assert!(light.elbow_sway_m.y > 0.0 && heavy.elbow_sway_m.y < -0.04);
    }

    #[test]
    fn braking_leans_forward_and_the_seat_stops_the_way_back() {
        let lean = |z: f32| {
            let mut b = Body::new(false);
            let all = poses(&mut b, &felt(Vec3::new(0.0, 1.0, z)), 2.0, DT);
            all.iter()
                .map(|p| p.lean_rad)
                .fold(0.0, |a: f32, l| if l.abs() > a.abs() { l } else { a })
        };
        assert!(lean(-0.8) > 0.05);
        assert!(
            (-BACK_LIMIT_RAD..-0.02).contains(&lean(1.5)),
            "{}",
            lean(1.5)
        );
    }

    #[test]
    fn nothing_leaves_its_limits_however_wild_the_ride() {
        for dt in [1.0 / 20.0, 1.0 / 60.0, 1.0 / 240.0] {
            let mut b = Body::new(false);
            for k in 0..(20.0 / dt) as u32 {
                let t = k as f32 * dt;
                let mut p = felt(Vec3::new(
                    12.0 * (9.4 * t).sin().signum(),
                    12.0 * (26.0 * t).sin().signum(),
                    12.0 * (11.0 * t).cos().signum(),
                ));
                p.motion.buffet = 1.0;
                (p.wheels, p.joint) = (1.0, 1.0);
                p.motion.touchdown_mps = if k % 40 == 0 { 9.0 } else { 0.0 };
                b.step(&gear(false), &p, dt);
                let q = b.pose(1.0);
                assert!(q.tilt_rad.abs() < 0.3 && q.lean_rad.abs() < 0.3, "{q:?}");
                assert!(q.push_m.length() < 0.12 && q.sag_m.abs() < 0.12, "{q:?}");
                assert!(q.elbow_sway_m.length() < 0.3, "{q:?}");
                assert!(q.knee_sway_m[0].length() < 0.25, "{q:?}");
            }
        }
    }

    #[test]
    fn the_sway_does_not_depend_on_the_frame_rate() {
        let push = felt(Vec3::new(0.6, 5.0, -0.4));
        let at = |fps: f32| {
            let mut b = Body::new(false);
            *poses(&mut b, &push, 0.5, 1.0 / fps).last().expect("poses")
        };
        let (slow, fast) = (at(30.0), at(240.0));
        assert!((slow.tilt_rad - fast.tilt_rad).abs() < 0.004);
        assert!((slow.lean_rad - fast.lean_rad).abs() < 0.004);
        assert!(slow.push_m.distance(fast.push_m) < 0.002);
    }

    #[test]
    fn the_shoulders_follow_a_look_back_late() {
        let mut b = Body::new(false);
        let push = Push {
            look_turn_rad: 0.42,
            ..Push::default()
        };
        let all = poses(&mut b, &push, 2.0, DT);
        assert!(all[4].turn_rad < 0.08, "{}", all[4].turn_rad);
        assert!((all[119].turn_rad - 0.42).abs() < 0.01);
    }

    #[test]
    fn hands_start_on_the_controls_and_move_them_with_an_arms_speed() {
        let mut b = Body::new(false);
        let mut held = Held {
            throttle: 0.8,
            pitch: 0.3,
            ..Held::default()
        };
        b.step(&held, &pull(1.0), DT);
        assert!((b.throttle() - 0.8).abs() < 1e-4 && (b.stick().x - 0.3).abs() < 1e-4);
        (held.throttle, held.pitch) = (0.0, -1.0);
        b.step(&held, &pull(1.0), DT);
        assert!(b.throttle() > 0.7 && b.stick().x > 0.0, "jumps");
        for _ in 0..12 {
            b.step(&held, &pull(1.0), DT);
        }
        assert!(b.stick().x < -0.9, "too slow: {}", b.stick().x);
        for _ in 0..60 {
            b.step(&held, &pull(1.0), DT);
        }
        assert!(b.throttle() < 0.02);
    }

    #[test]
    fn a_heavy_arm_takes_longer_to_the_gear_lever() {
        let time = |g: f32| {
            let mut b = Body::new(true);
            (1..600)
                .find(|_| {
                    b.step(&gear(false), &pull(g), DT);
                    !b.lever_down()
                })
                .expect("arrives")
        };
        assert!(time(5.0) > time(1.0) + 10);
    }
}
