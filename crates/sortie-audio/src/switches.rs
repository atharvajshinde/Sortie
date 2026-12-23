//! Clicks of the cockpit's controls and relays.
//!
//! ESTIMATED: every pitch, decay and loudness is set by numbers, not taken
//! from recordings.

use std::f32::consts::TAU;

use sortie_core::ramp::SwitchKind;

use crate::synth::{SoundBuffer, struck};

/// One blow within a click: when, how hard, and the modes it excites.
struct Blow {
    at_s: f32,
    force: f32,
    /// Pitch in Hz, decay in seconds, and share.
    modes: &'static [(f32, f32, f32)],
    /// Decay of the dry tick of the contact itself, seconds, and its share.
    tick: (f32, f32),
}

/// Small metal lever against its stop.
const SNAP: &[(f32, f32, f32)] = &[
    (2_350.0, 0.007, 0.5),
    (3_900.0, 0.004, 0.35),
    (640.0, 0.012, 0.4),
];
/// Hollow plastic and thin metal of a cover.
const COVER: &[(f32, f32, f32)] = &[
    (1_150.0, 0.014, 0.55),
    (1_900.0, 0.009, 0.35),
    (420.0, 0.02, 0.35),
];
/// Ball that drops into a detent.
const DETENT: &[(f32, f32, f32)] = &[
    (1_650.0, 0.006, 0.5),
    (2_800.0, 0.004, 0.3),
    (510.0, 0.01, 0.35),
];
/// Cap of a push-button on its dome.
const CAP: &[(f32, f32, f32)] = &[(780.0, 0.009, 0.6), (1_480.0, 0.006, 0.3)];
/// Armature of a relay on its core, felt through the panel.
const ARMATURE: &[(f32, f32, f32)] =
    &[(185.0, 0.03, 0.6), (430.0, 0.018, 0.45), (960.0, 0.01, 0.3)];

fn blows(kind: SwitchKind) -> &'static [Blow] {
    match kind {
        // Over the centre, then against the stop.
        SwitchKind::Toggle => &[
            Blow {
                at_s: 0.0,
                force: 0.35,
                modes: SNAP,
                tick: (0.0012, 0.5),
            },
            Blow {
                at_s: 0.013,
                force: 0.8,
                modes: SNAP,
                tick: (0.002, 0.5),
            },
        ],
        // The spring lets go, and the cover lands and bounces once.
        SwitchKind::Guard => &[
            Blow {
                at_s: 0.0,
                force: 0.25,
                modes: DETENT,
                tick: (0.002, 0.4),
            },
            Blow {
                at_s: 0.055,
                force: 0.75,
                modes: COVER,
                tick: (0.003, 0.4),
            },
            Blow {
                at_s: 0.092,
                force: 0.22,
                modes: COVER,
                tick: (0.002, 0.3),
            },
        ],
        SwitchKind::Knob => &[Blow {
            at_s: 0.0,
            force: 0.5,
            modes: DETENT,
            tick: (0.0015, 0.4),
        }],
        // Down, and up again as the finger leaves.
        SwitchKind::Button => &[
            Blow {
                at_s: 0.0,
                force: 0.6,
                modes: CAP,
                tick: (0.002, 0.35),
            },
            Blow {
                at_s: 0.085,
                force: 0.3,
                modes: CAP,
                tick: (0.0012, 0.35),
            },
        ],
        // The contacts bounce.
        SwitchKind::Relay => &[
            Blow {
                at_s: 0.0,
                force: 0.8,
                modes: ARMATURE,
                tick: (0.002, 0.3),
            },
            Blow {
                at_s: 0.007,
                force: 0.3,
                modes: ARMATURE,
                tick: (0.001, 0.3),
            },
        ],
    }
}

/// The sound of one control being moved.
pub fn synth_switch(kind: SwitchKind) -> SoundBuffer {
    let blows = blows(kind);
    let end = blows.last().map_or(0.0, |b| b.at_s) + 0.09;
    let seed = 0x5317_C400 + kind as u64;
    struck(seed, end, move |t, white| {
        let fade = ((end - t) / 0.01).clamp(0.0, 1.0);
        let sum: f32 = blows
            .iter()
            .filter(|b| t >= b.at_s)
            .map(|b| {
                let t = t - b.at_s;
                // A ramp of a third of a millisecond keeps it from popping.
                let start = (t / 0.0003).min(1.0);
                let ring: f32 = b
                    .modes
                    .iter()
                    .map(|&(hz, decay, share)| share * (-t / decay).exp() * (TAU * hz * t).sin())
                    .sum();
                let (decay, share) = b.tick;
                start * b.force * (ring + share * (-t / decay).exp() * white)
            })
            .sum();
        fade * sum
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::SAMPLE_RATE;

    /// Mean pitch, weighted by energy, up to 8 kHz.
    fn centre_hz(s: &[f32]) -> f32 {
        let power = |hz: f32| {
            let w = TAU * hz / SAMPLE_RATE as f32;
            let (mut re, mut im) = (0.0_f32, 0.0_f32);
            for (i, x) in s.iter().enumerate() {
                let (sin, cos) = (w * i as f32).sin_cos();
                re += x * cos;
                im += x * sin;
            }
            re * re + im * im
        };
        let (mut sum, mut all) = (0.0, 0.0);
        for k in 1..160 {
            let hz = 50.0 * k as f32;
            let p = power(hz);
            sum += p * hz;
            all += p;
        }
        sum / all
    }

    #[test]
    fn switches_are_short_clean_and_audible() {
        for kind in SwitchKind::ALL {
            let s = synth_switch(kind);
            let peak = s.samples.iter().fold(0.0_f32, |m, x| m.max(x.abs()));
            assert!((0.2..0.94).contains(&peak), "{kind:?}: peak {peak}");
            assert!(s.duration_s() < 0.2, "{kind:?}");
            // It starts and ends in silence.
            assert!(s.samples[0].abs() < 0.02 && s.samples[s.samples.len() - 1].abs() < 0.01);
        }
    }

    #[test]
    fn each_kind_has_its_own_pitch() {
        let hz = |k| centre_hz(&synth_switch(k).samples);
        let [toggle, guard, knob, button, relay] = SwitchKind::ALL.map(hz);
        println!("{toggle:.0} {guard:.0} {knob:.0} {button:.0} {relay:.0}");
        assert!(relay < 0.7 * button && button < 0.9 * guard);
        assert!(guard < 0.9 * toggle && knob < toggle);
    }
}
