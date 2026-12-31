//! The airframe at work: screws that click and ping in their holes, panels
//! that clank, and joints that groan as the load on them changes.
//!
//! Every blow excites a few modes of a piece of metal, which ring at
//! unrelated pitches and die away; a loose screw bounces, so one slip is
//! several ever weaker and closer clinks. A groan is the same metal driven by
//! a joint that sticks and slips some tens of times a second.
//!
//! ESTIMATED: every pitch, rate and loudness is set by ear and by numbers.

use std::f32::consts::{FRAC_PI_2, TAU};

use sortie_core::rng::SplitMix64;

/// How hard the airframe works, left side first, each `0..=1`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FrameControls {
    /// How fast the wings bend: joints slip.
    pub work: [f32; 2],
    /// Slow change under a high load: joints groan.
    pub groan: [f32; 2],
    /// Buffet and rough ground rattle everything loose.
    pub rattle: f32,
}

impl FrameControls {
    fn within_limits(self) -> Self {
        Self {
            work: self.work.map(|v| v.clamp(0.0, 1.0)),
            groan: self.groan.map(|v| v.clamp(0.0, 1.0)),
            rattle: self.rattle.clamp(0.0, 1.0),
        }
    }
}

/// Swing of the hardest blow, before all that follows it.
const LOUDNESS: f32 = 0.36;
const MODES: usize = 4;
/// Blows that ring at the same time; more take the place of the oldest.
const PIECES: usize = 20;
/// Samples between two decisions whether something slips.
const CONTROL_SAMPLES: u32 = 64;

/// A decaying tone, turned by a fixed angle each sample.
#[derive(Debug, Clone, Copy, Default)]
struct Mode {
    re: f32,
    im: f32,
    cos: f32,
    sin: f32,
}

impl Mode {
    fn new(hz: f32, decay_s: f32, rate: f32) -> Self {
        // Above the hearable band there is nothing to ring.
        if hz > 0.42 * rate {
            return Self::default();
        }
        let keep = (-1.0 / (decay_s * rate)).exp();
        let (sin, cos) = (TAU * hz / rate).sin_cos();
        Self {
            re: 0.0,
            im: 0.0,
            cos: cos * keep,
            sin: sin * keep,
        }
    }

    fn next(&mut self) -> f32 {
        let re = self.re * self.cos - self.im * self.sin;
        self.im = self.re * self.sin + self.im * self.cos;
        self.re = re;
        self.im
    }
}

/// One struck piece of metal.
#[derive(Debug, Clone, Copy, Default)]
struct Piece {
    modes: [Mode; MODES],
    share: [f32; MODES],
    /// Loudness in the left and right ear.
    ears: [f32; 2],
    /// Blows still to come, their strength, and samples until the next one.
    bounces: u32,
    force: f32,
    wait: f32,
    gap: f32,
    /// Samples until it no longer rings.
    left: u32,
}

impl Piece {
    fn next(&mut self) -> f32 {
        if self.left == 0 {
            return 0.0;
        }
        self.left -= 1;
        if self.bounces > 0 {
            self.wait -= 1.0;
            if self.wait <= 0.0 {
                self.bounces -= 1;
                for (m, share) in self.modes.iter_mut().zip(self.share) {
                    m.re += self.force * share;
                }
                self.force *= 0.62;
                self.gap *= 0.72;
                self.wait = self.gap;
            }
        }
        self.modes.iter_mut().map(Mode::next).sum()
    }
}

/// Joint of one side that sticks and slips.
#[derive(Debug, Clone, Copy)]
struct Joint {
    modes: [Mode; MODES],
    until_slip: f32,
    /// Slowly wandering strength: metal creaks in bursts.
    burst: f32,
    burst_goal: f32,
}

/// The sound of the player's airframe; silent while nothing gives.
#[derive(Debug, Clone)]
pub struct FrameVoice {
    rate: f32,
    rng: SplitMix64,
    audible: f32,
    master: f32,
    target: FrameControls,
    now: FrameControls,
    pieces: [Piece; PIECES],
    oldest: usize,
    joints: [Joint; 2],
    until_control: u32,
}

impl FrameVoice {
    pub fn new(rate_hz: f64) -> Self {
        let rate = rate_hz as f32;
        // The two sides are not built quite alike.
        let joint = |k: f32| Joint {
            modes: [
                (147.0, 0.05),
                (263.0, 0.045),
                (431.0, 0.035),
                (718.0, 0.022),
            ]
            .map(|(hz, s)| Mode::new(hz * k, s, rate)),
            until_slip: 0.0,
            burst: 0.0,
            burst_goal: 0.0,
        };
        Self {
            rate,
            rng: SplitMix64::new(0x5C2E_3000),
            audible: 0.0,
            master: 0.0,
            target: FrameControls::default(),
            now: FrameControls::default(),
            pieces: [Piece::default(); PIECES],
            oldest: 0,
            joints: [joint(1.0), joint(1.09)],
            until_control: 0,
        }
    }

    /// `audible` is how much of it reaches the listener, `0..=1`.
    pub fn set(&mut self, controls: FrameControls, audible: f32) {
        self.audible = audible.clamp(0.0, 1.0);
        self.target = controls.within_limits();
    }

    fn between(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.rng.next_f32()
    }

    /// Strikes something on side `i`, or anywhere if `None`.
    fn strike(&mut self, side: Option<usize>, force: f32) {
        let screw = self.rng.next_f32() < 0.72;
        // Pitches of the modes over the lowest: a short bar and a plate.
        let (base, ratios, decay_s) = if screw {
            let hz = self.between(1_700.0, 3_900.0);
            (hz, [1.0, 1.52, 2.31, 3.17], self.between(0.022, 0.075))
        } else {
            let hz = self.between(380.0, 980.0);
            (hz, [1.0, 1.59, 2.65, 4.15], self.between(0.05, 0.13))
        };
        let mut piece = Piece::default();
        for (k, ratio) in ratios.into_iter().enumerate() {
            let hz = base * ratio * self.between(0.97, 1.03);
            piece.modes[k] = Mode::new(hz, decay_s / (1.0 + 0.45 * k as f32), self.rate);
            piece.share[k] = self.between(0.4, 1.0) / (1.0 + 0.5 * k as f32);
        }
        // From hard left at 0 to hard right at 1, never quite there.
        let place = match side {
            Some(0) => self.between(0.10, 0.45),
            Some(_) => self.between(0.55, 0.90),
            None => self.between(0.2, 0.8),
        };
        let (right, left) = (place * FRAC_PI_2).sin_cos();
        piece.ears = [left, right];
        piece.bounces = if screw { 2 + self.rng.below(4) } else { 1 };
        piece.gap = self.between(0.018, 0.045) * self.rate;
        // Many blows are weak and few strong.
        let luck = self.rng.next_f32();
        piece.force = force * (0.25 + 0.75 * luck * luck) * LOUDNESS;
        piece.left = ((0.12 + 7.0 * decay_s) * self.rate) as u32;
        self.pieces[self.oldest] = piece;
        self.oldest = (self.oldest + 1) % PIECES;
    }

    fn decide(&mut self) {
        let dt = CONTROL_SAMPLES as f32 / self.rate;
        let ease = 1.0 - (-dt / 0.03).exp();
        let (t, n) = (self.target, &mut self.now);
        for i in 0..2 {
            n.work[i] += (t.work[i] - n.work[i]) * ease;
            n.groan[i] += (t.groan[i] - n.groan[i]) * ease;
        }
        n.rattle += (t.rattle - n.rattle) * ease;
        let now = self.now;
        for (i, work) in now.work.into_iter().enumerate() {
            if work > 0.01 && self.rng.next_f32() < 14.0 * work * dt {
                self.strike(Some(i), 0.45 + 0.55 * work);
            }
            if self.rng.next_f32() < 7.0 * dt {
                self.joints[i].burst_goal = self.rng.next_f32();
            }
            let j = &mut self.joints[i];
            j.burst += (j.burst_goal - j.burst) * (dt / 0.06).min(1.0);
        }
        if now.rattle > 0.02 && self.rng.next_f32() < 24.0 * now.rattle * dt {
            self.strike(None, 0.40 + 0.60 * now.rattle);
        }
    }

    /// Next stereo sample pair.
    pub fn next_frame(&mut self) -> [f32; 2] {
        self.master += (self.audible - self.master) / (0.03 * self.rate);
        if self.audible == 0.0 && self.master < 1e-4 {
            self.master = 0.0;
            return [0.0; 2];
        }
        if self.until_control == 0 {
            self.until_control = CONTROL_SAMPLES;
            self.decide();
        }
        self.until_control -= 1;

        let mut out = [0.0; 2];
        for p in &mut self.pieces {
            let s = p.next();
            out[0] += s * p.ears[0];
            out[1] += s * p.ears[1];
        }
        for i in 0..2 {
            let groan = self.now.groan[i];
            let j = &mut self.joints[i];
            if groan > 0.01 {
                j.until_slip -= 1.0;
                if j.until_slip <= 0.0 {
                    let hz = 34.0 + 46.0 * groan + 22.0 * j.burst;
                    let uneven = 0.75 + 0.5 * self.rng.next_f32();
                    j.until_slip = self.rate / hz * uneven;
                    let blow = 0.16 * groan * j.burst * j.burst;
                    for (k, m) in j.modes.iter_mut().enumerate() {
                        m.re += blow / (1.0 + 0.4 * k as f32);
                    }
                }
            }
            let s: f32 = j.modes.iter_mut().map(Mode::next).sum();
            out[i] += 0.85 * s;
            out[1 - i] += 0.45 * s;
        }
        out.map(|s| s * self.master)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: usize = 44_100;

    fn hear(v: &mut FrameVoice, c: FrameControls, seconds: usize) -> Vec<[f32; 2]> {
        v.set(c, 1.0);
        (0..seconds * RATE).map(|_| v.next_frame()).collect()
    }

    fn rms(s: &[[f32; 2]], ear: usize) -> f32 {
        (s.iter().map(|f| f[ear] * f[ear]).sum::<f32>() / s.len() as f32).sqrt()
    }

    #[test]
    fn a_resting_airframe_is_silent_and_falls_silent_again() {
        let mut v = FrameVoice::new(RATE as f64);
        assert_eq!(rms(&hear(&mut v, FrameControls::default(), 1), 0), 0.0);
        let loud = FrameControls {
            work: [1.0; 2],
            groan: [1.0; 2],
            rattle: 1.0,
        };
        let s = hear(&mut v, loud, 4);
        assert!(rms(&s, 0) > 0.02, "{}", rms(&s, 0));
        assert!(s.iter().flatten().all(|x| x.is_finite() && x.abs() < 1.5));
        hear(&mut v, FrameControls::default(), 2);
        assert!(rms(&hear(&mut v, FrameControls::default(), 1), 0) < 1e-4);
        v.set(loud, 0.0);
        let faded: Vec<_> = (0..RATE).map(|_| v.next_frame()).collect();
        assert_eq!(faded[RATE - 1], [0.0; 2]);
    }

    #[test]
    fn the_side_that_works_is_the_louder_one() {
        for side in 0..2 {
            let mut c = FrameControls::default();
            c.work[side] = 0.8;
            c.groan[side] = 0.8;
            let s = hear(&mut FrameVoice::new(RATE as f64), c, 4);
            assert!(rms(&s, side) > 1.4 * rms(&s, 1 - side), "side {side}");
        }
    }

    #[test]
    fn it_clinks_rather_than_hisses() {
        let c = FrameControls {
            work: [0.5; 2],
            ..FrameControls::default()
        };
        let s = hear(&mut FrameVoice::new(RATE as f64), c, 6);
        let peak = s.iter().map(|f| f[0].abs()).fold(0.0, f32::max);
        // Separate blows stand far above the mean; noise stays near it.
        assert!(peak > 5.0 * rms(&s, 0), "{peak} {}", rms(&s, 0));
    }

    #[test]
    fn low_output_rates_do_not_ring_falsely() {
        let c = FrameControls {
            work: [1.0; 2],
            groan: [1.0; 2],
            rattle: 1.0,
        };
        let s = hear(&mut FrameVoice::new(8_000.0), c, 1);
        assert!(s.iter().flatten().all(|x| x.is_finite() && x.abs() < 1.5));
    }
}
