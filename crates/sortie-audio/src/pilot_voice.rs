//! What pilots hear of themselves: the breath in the mask, the strain
//! against G, the heart, and the G-suit.
//!
//! The sounds follow the body the renderer draws, so chest and breath agree.
//! ESTIMATED: every pitch, rate and loudness is set by ear.

use std::f32::consts::{PI, TAU};

use sortie_core::rng::SplitMix64;

/// The pilot's body in one frame.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PilotControls {
    /// Air through the mask, `-1` out hard to `1` in hard.
    pub airflow: f32,
    /// Holding the breath against G, `0..=1`.
    pub strain: f32,
    /// Out of breath, `0..=1`.
    pub effort: f32,
    /// Sight and hearing fade, `0..=1`.
    pub faint: f32,
    /// Pressure of the G-suit, `0..=1`.
    pub suit: f32,
    /// Afraid for their life, `0..=1`.
    pub fear: f32,
}

/// Two-pole resonator for noise, unit gain at its middle.
#[derive(Debug, Clone, Copy)]
struct Band {
    a1: f32,
    a2: f32,
    gain: f32,
    y1: f32,
    y2: f32,
}

impl Band {
    fn new(hz: f32, width_hz: f32, rate: f32) -> Self {
        let r = (-PI * width_hz / rate).exp();
        let w = TAU * hz / rate;
        let (a1, a2) = (2.0 * r * w.cos(), -r * r);
        // Gain of the poles at the middle frequency.
        let gain = (1.0 - r) * (1.0 - 2.0 * r * (2.0 * w).cos() + r * r).sqrt();
        Self {
            a1,
            a2,
            gain,
            y1: 0.0,
            y2: 0.0,
        }
    }

    fn run(&mut self, x: f32) -> f32 {
        let y = self.gain * x + self.a1 * self.y1 + self.a2 * self.y2;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// One pilot, always running; silent while `audible` is off.
#[derive(Debug, Clone)]
pub struct PilotVoice {
    rate: f32,
    rng: SplitMix64,
    audible: bool,
    master: f32,
    target: PilotControls,
    now: PilotControls,
    /// The suit's pressure a moment ago; air hisses while the two differ.
    suit_was: f32,
    /// Breathing in, out, and since when the valve last clicked, seconds.
    inhaling: bool,
    valve_s: f32,
    valve_level: f32,
    beat: f32,
    intake: [Band; 3],
    outlet: [Band; 2],
    chest: Band,
    suit: Band,
}

impl PilotVoice {
    pub fn new(rate_hz: f64) -> Self {
        let rate = rate_hz as f32;
        let band = |hz, width| Band::new(hz, width, rate);
        Self {
            rate,
            rng: SplitMix64::new(0x0B0D_1E50),
            audible: false,
            master: 0.0,
            target: PilotControls::default(),
            now: PilotControls::default(),
            suit_was: 0.0,
            inhaling: false,
            valve_s: 1.0,
            valve_level: 0.0,
            beat: 0.0,
            // The mask and hose ring at a few pitches as air rushes in.
            intake: [
                band(780.0, 420.0),
                band(1_650.0, 700.0),
                band(3_900.0, 2_200.0),
            ],
            outlet: [band(420.0, 380.0), band(1_050.0, 800.0)],
            chest: band(190.0, 130.0),
            suit: band(5_200.0, 3_500.0),
        }
    }

    pub fn set(&mut self, controls: PilotControls, audible: bool) {
        self.audible = audible;
        self.target = PilotControls {
            airflow: controls.airflow.clamp(-1.0, 1.0),
            strain: controls.strain.clamp(0.0, 1.0),
            effort: controls.effort.clamp(0.0, 1.0),
            faint: controls.faint.clamp(0.0, 1.0),
            suit: controls.suit.clamp(0.0, 1.0),
            fear: controls.fear.clamp(0.0, 1.0),
        };
        if self.master < 1e-4 {
            self.now = self.target;
            self.suit_was = self.target.suit;
        }
    }

    /// Next sample; it is in the middle of the head, so there is one ear.
    pub fn next_sample(&mut self) -> f32 {
        let goal = f32::from(u8::from(self.audible));
        self.master += (goal - self.master) / (0.05 * self.rate);
        if goal == 0.0 && self.master < 1e-4 {
            self.master = 0.0;
            return 0.0;
        }
        let dt = 1.0 / self.rate;
        let (t, n) = (self.target, &mut self.now);
        let quick = dt / 0.025;
        n.airflow += (t.airflow - n.airflow) * quick;
        n.strain += (t.strain - n.strain) * dt / 0.12;
        n.effort += (t.effort - n.effort) * dt / 0.5;
        n.faint += (t.faint - n.faint) * dt / 0.3;
        n.suit += (t.suit - n.suit) * dt / 0.15;
        n.fear += (t.fear - n.fear) * dt / 0.4;
        let now = self.now;
        self.suit_was += (now.suit - self.suit_was) * dt / 0.5;

        let white = self.rng.next_f32() * 2.0 - 1.0;
        let sum = self.breath(now, white, dt) + self.heart(now, dt) + self.suit_air(now, white);
        self.master * sum
    }

    fn breath(&mut self, now: PilotControls, white: f32, dt: f32) -> f32 {
        // The valves click as the air turns round. The gap between the two
        // limits keeps a held breath from chattering.
        let turned = if self.inhaling {
            now.airflow < -0.03
        } else {
            now.airflow > 0.03
        };
        if turned {
            self.inhaling = !self.inhaling;
            self.valve_s = 0.0;
            self.valve_level = 0.35 + 0.65 * now.effort.max(now.strain);
        }
        self.valve_s += dt;
        let v = self.valve_s;
        let pitch = if self.inhaling { 1_350.0 } else { 820.0 };
        let click = (-v * 190.0).exp() * ((TAU * pitch * v).sin() + 0.5 * white)
            + 0.4 * (-v * 60.0).exp() * (TAU * 240.0 * v).sin();

        let level = now.airflow.abs().powf(0.8);
        let [a, b, c] = &mut self.intake;
        let air_in = 1.5 * a.run(white) + 1.2 * b.run(white) + 0.9 * c.run(white);
        let [d, e] = &mut self.outlet;
        let air_out = 2.2 * d.run(white) + 0.9 * e.run(white);
        let air = if now.airflow > 0.0 { air_in } else { air_out };

        // Braced muscles rumble in the ears while the breath is held.
        let held = now.strain * (1.0 - level);
        let brace = 1.1 * held * self.chest.run(white);
        0.75 * level * air + 0.10 * self.valve_level * click + brace
    }

    fn heart(&mut self, now: PilotControls, dt: f32) -> f32 {
        let hz = 1.15 + 0.75 * now.effort + 0.5 * now.faint + 1.1 * now.fear;
        self.beat = (self.beat + hz * dt).fract();
        let loud =
            (0.9 * now.faint + 0.22 * (now.effort - 0.5).max(0.0) + 0.75 * now.fear).min(0.9);
        if loud < 1e-3 {
            return 0.0;
        }
        let blow = |since_s: f32, pitch: f32| {
            if since_s < 0.0 {
                return 0.0;
            }
            let start = (since_s / 0.008).min(1.0);
            start * (-since_s * 24.0).exp() * (TAU * pitch * since_s).sin()
        };
        let t = self.beat / hz;
        loud * (blow(t, 52.0) + 0.65 * blow(t - 0.16, 64.0))
    }

    fn suit_air(&mut self, now: PilotControls, white: f32) -> f32 {
        let moving = now.suit - self.suit_was;
        // Filling is louder than draining.
        let level = if moving > 0.0 {
            1.3 * moving
        } else {
            -0.5 * moving
        };
        self.suit.run(white) * level.min(0.6)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: usize = 44_100;

    fn level(c: PilotControls, audible: bool) -> f32 {
        let mut v = PilotVoice::new(RATE as f64);
        v.set(c, audible);
        let s: Vec<f32> = (0..2 * RATE)
            .map(|_| v.next_sample())
            .skip(RATE / 2)
            .collect();
        assert!(s.iter().all(|x| x.abs() < 1.0), "clips");
        (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt()
    }

    #[test]
    fn hard_breaths_are_louder_and_none_is_silent() {
        let air = |airflow| {
            level(
                PilotControls {
                    airflow,
                    ..PilotControls::default()
                },
                true,
            )
        };
        assert!(air(0.0) < 1e-3, "{}", air(0.0));
        for side in [-1.0, 1.0] {
            assert!(air(0.15 * side) > 0.004, "{}", air(0.15 * side));
            assert!(air(0.9 * side) > 2.5 * air(0.15 * side));
        }
    }

    #[test]
    fn the_heart_is_heard_when_sight_fades() {
        let c = PilotControls::default();
        assert!(level(c, true) < 1e-3);
        assert!(level(PilotControls { faint: 0.8, ..c }, true) > 0.03);
    }

    #[test]
    fn the_suit_hisses_only_while_its_pressure_changes() {
        let mut v = PilotVoice::new(RATE as f64);
        v.set(PilotControls::default(), true);
        let mut hear = |suit, samples| {
            v.set(
                PilotControls {
                    suit,
                    ..PilotControls::default()
                },
                true,
            );
            let sum: f32 = (0..samples).map(|_| v.next_sample().powi(2)).sum();
            (sum / samples as f32).sqrt()
        };
        hear(0.0, RATE / 2);
        let filling = hear(1.0, RATE / 2);
        hear(1.0, 5 * RATE);
        let full = hear(1.0, RATE / 2);
        assert!(filling > 0.02 && full < 0.05 * filling, "{filling} {full}");
    }

    #[test]
    fn nobody_is_heard_outside_the_cockpit() {
        let loud = PilotControls {
            airflow: 1.0,
            strain: 1.0,
            effort: 1.0,
            faint: 1.0,
            suit: 1.0,
            fear: 1.0,
        };
        assert_eq!(level(loud, false), 0.0);
    }
}
