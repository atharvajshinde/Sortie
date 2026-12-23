//! Small movements of the pilot's body: breathing, the trigger finger and the
//! left hand, which leaves the throttle to move the landing gear lever.
//!
//! ESTIMATED: every rate and time here is set by eye.

use glam::Vec3;
use sortie_audio::PilotControls;
use sortie_render::pilot_body::PilotPose;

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
    trigger: f32,
    /// Seconds since the left hand set off, if it is away.
    reaching_s: Option<f32>,
    /// Position of the gear lever.
    lever_down: bool,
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
            trigger: 0.0,
            reaching_s: None,
            lever_down: gear_down,
        }
    }

    /// Gear lever of the cockpit. It follows the command when the hand gets
    /// there; the gear itself does not wait for it.
    pub fn lever_down(&self) -> bool {
        self.lever_down
    }

    /// Moves on by one frame.
    pub fn step(&mut self, nz_g: f32, trigger: bool, gear_down: bool, dt_s: f32) {
        if dt_s <= 0.0 {
            return;
        }
        let work = ((nz_g.abs() - LOAD_G.0) / (LOAD_G.1 - LOAD_G.0)).clamp(0.0, 1.0);
        let work = if self.alarmed { work.max(FEAR) } else { work };
        let time = if work > self.effort {
            TIRE_S
        } else {
            RECOVER_S
        };
        self.effort += (work - self.effort) * (1.0 - (-dt_s / time).exp());
        let straining = nz_g > STRAIN_G;
        let rate = if straining {
            1.0 / STRAIN_S
        } else {
            CALM_HZ + (HARD_HZ - CALM_HZ) * self.effort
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
        self.breath += (full - self.breath) * (1.0 - (-dt_s * 12.0).exp());
        self.flow_per_s = (self.breath - before) / dt_s;
        self.straining = straining;
        self.suit = ((nz_g - SUIT_G.0) / (SUIT_G.1 - SUIT_G.0)).clamp(0.0, 1.0);

        let pull = if trigger { 1.0 } else { 0.0 };
        self.trigger += (pull - self.trigger) * (1.0 - (-dt_s * 30.0).exp());

        if let Some(t) = &mut self.reaching_s {
            *t += dt_s;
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
        }
    }

    /// Pose to draw, with the turn of the shoulders and the push of G from the
    /// head's own movement.
    pub fn pose(&self, torso_yaw_rad: f32, push_m: Vec3) -> PilotPose {
        PilotPose {
            torso_yaw_rad,
            push_m,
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

    /// Breaths in 20 s at `nz_g`, after `warm_s` of it.
    fn breaths(nz_g: f32, warm_s: f32) -> usize {
        let mut b = Body::new(false);
        for _ in 0..(warm_s / DT) as u32 {
            b.step(nz_g, false, false, DT);
        }
        let mut last = b.phase;
        (0..(20.0 / DT) as u32)
            .filter(|_| {
                b.step(nz_g, false, false, DT);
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
            b.step(7.0, false, false, DT);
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
                b.step(nz_g, false, false, DT);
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
            b.step(1.0, false, false, DT);
            let r = b.pose(0.0, Vec3::ZERO).reach;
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
            b.step(1.0, false, k > 70, DT);
        }
        assert!(b.lever_down());
        assert_eq!(b.pose(0.0, Vec3::ZERO).reach, 0.0);
    }

    #[test]
    fn trigger_finger_is_quick() {
        let mut b = Body::new(false);
        for _ in 0..6 {
            b.step(1.0, true, false, DT);
        }
        assert!(b.pose(0.0, Vec3::ZERO).trigger > 0.9);
    }
}
