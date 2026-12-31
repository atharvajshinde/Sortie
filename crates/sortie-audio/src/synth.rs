//! Deterministic procedural DSP synthesis for fighter jet and combat sounds.
//!
//! Every waveform is original and generated deterministically using
//! [`sortie_core::rng::SplitMix64`] at 44.1 kHz mono `f32`.

use std::f32::consts::TAU;
use std::sync::Arc;

use sortie_core::rng::SplitMix64;

/// Audio synthesis sample rate in Hz.
pub const SAMPLE_RATE: u32 = 44_100;

/// Immutable mono PCM sound buffer generated at [`SAMPLE_RATE`].
#[derive(Debug, Clone)]
pub struct SoundBuffer {
    pub sample_rate: u32,
    pub samples: Arc<[f32]>,
    pub looping: bool,
}

impl SoundBuffer {
    /// Duration of the buffer in seconds.
    pub fn duration_s(&self) -> f32 {
        self.samples.len() as f32 / self.sample_rate.max(1) as f32
    }
}

/// Synthesises a seamless 100 Hz (6,000 rpm) M61A1 Vulcan rotary cannon loop (0.5 s).
pub fn synth_vulcan_loop() -> SoundBuffer {
    let n = (SAMPLE_RATE / 2) as usize;
    let mut rng = SplitMix64::new(0x61A1_0004);
    let mut lp = 0.0_f32;
    let mut samples = Vec::with_capacity(n);

    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        // 100 Hz impulse envelope (100 rounds/sec = 6,000 rpm).
        let phase = (t * 100.0).fract();
        let env = (-phase * 6.5).exp();
        let white = rng.next_f32() * 2.0 - 1.0;
        lp += (white - lp) * 0.35;
        let buzz = (TAU * 100.0 * t).sin() * 0.45 + (TAU * 200.0 * t).sin() * 0.28;
        let crack = lp * env * 1.4;
        let s = ((buzz + crack) * 0.65).clamp(-0.95, 0.95);
        samples.push(s);
    }
    make_looping(samples)
}

/// The cannon as the pilot has it: not a crack but a buzz through floor, seat
/// and bones (0.5 s). The airframe passes the low harmonics of the firing rate.
pub fn synth_gun_in_airframe_loop() -> SoundBuffer {
    let n = (SAMPLE_RATE / 2) as usize;
    let mut rng = SplitMix64::new(0x61A1_0C0C);
    let (mut low, mut lower) = (0.0_f32, 0.0_f32);
    let samples = (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let round = (t * 100.0).fract();
            let white = rng.next_f32() * 2.0 - 1.0;
            low += (white - low) * 0.09;
            lower += (low - lower) * 0.09;
            // Barrels differ, so every sixth round falls a little harder. Six
            // rounds do not fit the loop evenly; 50 / 3 Hz is near enough to
            // 16 Hz, which does.
            let turn = 1.0 + 0.18 * (TAU * 16.0 * t).sin();
            let blow = (-round * 5.0).exp();
            let hum = 0.42 * (TAU * 50.0 * t).sin()
                + 0.50 * (TAU * 100.0 * t).sin()
                + 0.30 * (TAU * 200.0 * t + 0.7).sin()
                + 0.12 * (TAU * 400.0 * t + 1.9).sin();
            ((hum + 5.0 * lower * blow) * turn * 0.62).clamp(-0.95, 0.95)
        })
        .collect();
    make_looping(samples)
}

/// A sound as it comes through canopy and helmet: only what is below `hz`.
pub fn muffled(sound: &SoundBuffer, hz: f32) -> SoundBuffer {
    let a = 1.0 - (-TAU * hz / sound.sample_rate as f32).exp();
    let (mut one, mut two) = (0.0_f32, 0.0_f32);
    let samples: Vec<f32> = sound
        .samples
        .iter()
        .map(|s| {
            one += (s - one) * a;
            two += (one - two) * a;
            two
        })
        .collect();
    SoundBuffer {
        samples: Arc::from(samples),
        ..sound.clone()
    }
}

/// Synthesises the AIM-9 Sidewinder caged search growl loop (1.0 s).
pub fn synth_seeker_growl_loop() -> SoundBuffer {
    let n = SAMPLE_RATE as usize;
    let mut samples = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let am = 0.65 + 0.35 * (TAU * 28.0 * t).sin();
        let tone = 0.55 * (TAU * 310.0 * t).sin()
            + 0.30 * (TAU * 465.0 * t).sin()
            + 0.15 * (TAU * 620.0 * t).sin();
        samples.push((tone * am * 0.25).clamp(-0.9, 0.9));
    }
    make_looping(samples)
}

/// Synthesises the AIM-9 Sidewinder high-pitched IR lock tone loop (0.5 s).
pub fn synth_seeker_lock_loop() -> SoundBuffer {
    let n = (SAMPLE_RATE / 2) as usize;
    let mut samples = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let warble = (TAU * 8.0 * t).sin() * 18.0;
        let tone = 0.72 * (TAU * (980.0 + warble) * t).sin() + 0.28 * (TAU * 1960.0 * t).sin();
        samples.push((tone * 0.28).clamp(-0.9, 0.9));
    }
    make_looping(samples)
}

/// The tone in which a beacon sends its letters, 1,020 Hz.
pub fn synth_beacon_tone() -> SoundBuffer {
    // Half a second holds 510 whole waves, so the loop has no seam.
    let samples = (0..SAMPLE_RATE / 2)
        .map(|i| 0.3 * (TAU * 1020.0 * i as f32 / SAMPLE_RATE as f32).sin())
        .collect();
    SoundBuffer {
        samples,
        sample_rate: SAMPLE_RATE,
        looping: true,
    }
}

/// Synthesises a one-shot AIM-9 rocket launch whoosh (1.6 s).
pub fn synth_missile_launch() -> SoundBuffer {
    let n = (SAMPLE_RATE as f32 * 1.6) as usize;
    let mut rng = SplitMix64::new(0x0909_0005);
    let mut lp = 0.0_f32;
    let mut samples = Vec::with_capacity(n);

    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let white = rng.next_f32() * 2.0 - 1.0;
        lp += (white - lp) * (0.28 - 0.16 * (t / 1.6).min(1.0));
        let attack = (t / 0.04).min(1.0);
        let decay = (-t * 2.1).exp();
        let pop = (-t * 45.0).exp() * (TAU * 140.0 * t).sin() * 0.6;
        let s = ((lp * 1.6 + pop) * attack * decay).clamp(-0.95, 0.95) * 0.75;
        samples.push(s);
    }
    SoundBuffer {
        sample_rate: SAMPLE_RATE,
        samples: Arc::from(samples),
        looping: false,
    }
}

/// Synthesises a one-shot IR flare ejection pop & sizzle (0.35 s).
pub fn synth_flare_pop() -> SoundBuffer {
    let n = (SAMPLE_RATE as f32 * 0.35) as usize;
    let mut rng = SplitMix64::new(0xF1A2_0006);
    let mut samples = Vec::with_capacity(n);

    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let white = rng.next_f32() * 2.0 - 1.0;
        let pop = (-t * 60.0).exp() * (TAU * 220.0 * t).sin() * 0.8;
        let sizzle = (-t * 10.0).exp() * white * 0.35;
        let s = (pop + sizzle).clamp(-0.95, 0.95) * 0.55;
        samples.push(s);
    }
    SoundBuffer {
        sample_rate: SAMPLE_RATE,
        samples: Arc::from(samples),
        looping: false,
    }
}

/// Clunk of the ejector that pushes a bomb off its rack (0.3 s).
pub fn synth_bomb_release() -> SoundBuffer {
    struck(0xB0B0_0082, 0.3, |t, white| {
        let thump = (-t * 22.0).exp() * (TAU * 74.0 * t).sin();
        let latch = (-t * 90.0).exp() * (0.5 * white + 0.5 * (TAU * 610.0 * t).sin());
        0.75 * thump + 0.45 * latch
    })
}

/// An ejection as the pilot hears it (2.2 s): the canopy is blown off, the
/// catapult fires 0.16 s later, the rocket burns for 0.32 s, and the wind is
/// left. ESTIMATED: made by ear.
pub fn synth_seat_fires() -> SoundBuffer {
    const SEAT_S: f32 = 0.16;
    const ENDS_S: f32 = 0.48;
    let (mut low, mut mid) = (0.0_f32, 0.0_f32);
    struck(0x5EA7_0F12, 2.2, move |t, white| {
        low += (white - low) * 0.05;
        mid += (white - mid) * 0.30;
        let bang = |since: f32, hz: f32| {
            if since < 0.0 {
                return 0.0;
            }
            let crack = (-since * 70.0).exp() * white;
            0.6 * crack + (-since * 15.0).exp() * (TAU * hz * since).sin()
        };
        let burns =
            ((t - SEAT_S) / 0.02).clamp(0.0, 1.0) * (1.0 - (t - ENDS_S) / 0.10).clamp(0.0, 1.0);
        let gusts = 0.75 + 0.25 * (TAU * 5.3 * t).sin() * (TAU * 2.1 * t).cos();
        let wind = (t / 0.10).min(1.0) * (-t * 1.3).exp() * gusts;
        0.55 * bang(t, 95.0)
            + 0.80 * bang(t - SEAT_S, 58.0)
            + burns * (0.55 * mid + 1.5 * low)
            + 0.55 * wind * (mid - low)
    })
}

/// The parachute from the mortar to the moment it is full (2.6 s): a shot,
/// lines and cloth rattling out, the blow as it fills, and flapping that dies
/// down. ESTIMATED: made by ear.
pub fn synth_chute_opens() -> SoundBuffer {
    const FULL_S: f32 = 1.35;
    let (mut low, mut mid) = (0.0_f32, 0.0_f32);
    struck(0xC9C9_0028, 2.6, move |t, white| {
        low += (white - low) * 0.07;
        mid += (white - mid) * 0.35;
        let shot = (-t * 55.0).exp() * (0.5 * white + (TAU * 130.0 * t).sin());
        // Cloth beats faster and louder until it is taut.
        let grows = (t / FULL_S).min(1.0);
        let beat = (TAU * (11.0 * t + 6.0 * t * t)).sin().max(0.0).powi(3);
        let rattle = grows
            * beat
            * if t < FULL_S {
                1.0
            } else {
                (-(t - FULL_S) * 4.0).exp()
            };
        let since = t - FULL_S;
        let blow = if since < 0.0 {
            0.0
        } else {
            (since / 0.012).min(1.0)
                * (-since * 9.0).exp()
                * ((TAU * 47.0 * since).sin() + 1.6 * low + 0.35 * white)
        };
        0.45 * shot + 0.50 * rattle * mid + 0.85 * blow + 0.10 * (mid - low) * (-t * 0.5).exp()
    })
}

/// Short crack of a cannon round striking metal (0.12 s).
pub fn synth_gun_hit() -> SoundBuffer {
    struck(0x2020_0102, 0.12, |t, white| {
        let crack = (-t * 85.0).exp() * white;
        let ring = (-t * 48.0).exp() * ((TAU * 1_480.0 * t).sin() + (TAU * 2_310.0 * t).sin());
        0.55 * crack + 0.22 * ring
    })
}

/// Double bang of a sonic boom and its echo (2.4 s). The pressure jumps up,
/// falls evenly to as far below, and jumps back: an N on paper.
pub fn synth_sonic_boom() -> SoundBuffer {
    // Between the shocks of nose and tail, seconds, for a jet close by.
    const APART_S: f32 = 0.085;
    let (mut low, mut echo) = (0.0_f32, 0.0_f32);
    struck(0x5041_C001, 2.4, move |t, white| {
        low += (white - low) * 0.045;
        echo += (low - echo) * 0.05;
        let n = if t < APART_S {
            (t / 0.0012).min(1.0) * (1.0 - 2.0 * t / APART_S)
        } else {
            -(-(t - APART_S) / 0.0015).exp()
        };
        let crack = |since: f32| {
            if since < 0.0 {
                0.0
            } else {
                (-since * 95.0).exp() * white
            }
        };
        let thump = (-t * 7.0).exp() * (TAU * 38.0 * t).sin();
        let rumble = (1.0 - (-t * 14.0).exp()) * (-t * 2.0).exp() * (2.2 * low + 7.0 * echo);
        0.50 * n + 0.42 * (crack(t) + 0.85 * crack(t - APART_S)) + 0.45 * thump + 0.75 * rumble
    })
}

/// The same from far away (3 s): the shocks have drawn apart on their way and
/// lost their edges, so it is two dull blows and a long roll.
pub fn synth_far_boom() -> SoundBuffer {
    const APART_S: f32 = 0.19;
    let (mut low, mut echo) = (0.0_f32, 0.0_f32);
    struck(0x5041_C003, 3.0, move |t, white| {
        low += (white - low) * 0.018;
        echo += (low - echo) * 0.04;
        let blow = |since: f32| {
            if since < 0.0 {
                return 0.0;
            }
            let start = (since / 0.009).min(1.0);
            start * (-since * 16.0).exp() * (TAU * 31.0 * since).sin()
        };
        let roll = (1.0 - (-t * 7.0).exp()) * (-t * 1.5).exp() * (3.0 * low + 9.0 * echo);
        0.75 * (blow(t) + 0.8 * blow(t - APART_S)) + 0.8 * roll
    })
}

/// Passing Mach 1 as felt on board: a dull thud through the airframe (0.7 s).
pub fn synth_mach_thud() -> SoundBuffer {
    let mut low = 0.0_f32;
    struck(0x5041_C002, 0.7, move |t, white| {
        low += (white - low) * 0.03;
        let start = (t / 0.012).min(1.0);
        let thud = (-t * 9.0).exp() * (TAU * (46.0 - 14.0 * t) * t).sin();
        start * (0.7 * thud + 1.6 * (-t * 6.0).exp() * low)
    })
}

/// Wheels striking the joint between two slabs of a runway (0.16 s).
pub fn synth_slab_joint() -> SoundBuffer {
    let mut low = 0.0_f32;
    struck(0x5AB0_0075, 0.16, move |t, white| {
        low += (white - low) * 0.06;
        // The main wheels follow the nose wheel within one blow.
        let start = (t / 0.004).min(1.0);
        let knock = (-t * 34.0).exp() * (TAU * 68.0 * t).sin();
        let end = ((0.16 - t) / 0.02).clamp(0.0, 1.0);
        start * end * (0.75 * knock + 1.3 * (-t * 45.0).exp() * low)
    })
}

/// Tyres hitting the runway: a thump of the struts and a squeal (0.6 s).
pub fn synth_touchdown() -> SoundBuffer {
    let (mut low, mut high) = (0.0_f32, 0.0_f32);
    struck(0x5AB0_0076, 0.6, move |t, white| {
        low += (white - low) * 0.04;
        high += (white - high) * 0.4;
        let start = (t / 0.005).min(1.0);
        let end = ((0.6 - t) / 0.05).clamp(0.0, 1.0);
        let thump = (-t * 11.0).exp() * (TAU * (52.0 - 18.0 * t) * t).sin();
        // The squeal falls as the tyre comes up to speed.
        let squeal = (-t * 15.0).exp() * (TAU * (1_150.0 - 900.0 * t) * t).sin();
        start * end * (0.75 * thump + 1.8 * (-t * 7.0).exp() * low + squeal * (0.1 + 0.25 * high))
    })
}

/// One-shot sound of `seconds` from time and white noise.
pub(crate) fn struck(seed: u64, seconds: f32, mut at: impl FnMut(f32, f32) -> f32) -> SoundBuffer {
    let n = (SAMPLE_RATE as f32 * seconds) as usize;
    let mut rng = SplitMix64::new(seed);
    let samples: Vec<f32> = (0..n)
        .map(|i| {
            let white = rng.next_f32() * 2.0 - 1.0;
            at(i as f32 / SAMPLE_RATE as f32, white).clamp(-0.95, 0.95)
        })
        .collect();
    SoundBuffer {
        sample_rate: SAMPLE_RATE,
        samples: Arc::from(samples),
        looping: false,
    }
}

/// Thunder close by: a tearing crack, then the roll of the longer parts of
/// the bolt (4.5 s).
pub fn synth_thunder_near() -> SoundBuffer {
    let (mut low, mut deep) = (0.0_f32, 0.0_f32);
    struck(0x7A11_0001, 4.5, move |t, white| {
        low += (white - low) * 0.16;
        deep += (low - deep) * 0.018;
        let tear = (-t * 7.0).exp() * (0.6 + 0.4 * (TAU * 31.0 * t).sin());
        let roll = (t * 9.0).min(1.0) * (-t * 0.95).exp() * swell(t);
        0.75 * low * tear + 5.5 * deep * roll
    })
}

/// Thunder from afar: only the low rumble is left, in slow swells (7 s).
pub fn synth_thunder_far() -> SoundBuffer {
    let (mut low, mut deep) = (0.0_f32, 0.0_f32);
    struck(0x7A11_0002, 7.0, move |t, white| {
        low += (white - low) * 0.030;
        deep += (low - deep) * 0.015;
        let shape = (t * 1.4).min(1.0) * (1.0 - t / 7.0).max(0.0).powf(1.4);
        9.0 * deep * shape * swell(t)
    })
}

/// How the roll of thunder comes and goes.
fn swell(t: f32) -> f32 {
    0.62 + 0.24 * (TAU * 0.9 * t + 0.8).sin() + 0.14 * (TAU * 2.3 * t).sin()
}

/// Synthesises a one-shot explosion boom & shockwave rumble (1.8 s).
pub fn synth_explosion() -> SoundBuffer {
    let n = (SAMPLE_RATE as f32 * 1.8) as usize;
    let mut rng = SplitMix64::new(0xB00A_0007);
    let mut lp = 0.0_f32;
    let mut sub = 0.0_f32;
    let mut samples = Vec::with_capacity(n);

    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let white = rng.next_f32() * 2.0 - 1.0;
        lp += (white - lp) * 0.08;
        sub += (lp - sub) * 0.025;
        let thump = (-t * 12.0).exp() * (TAU * (62.0 - 25.0 * t.min(1.0)) * t).sin();
        let blast = (-t * 1.9).exp() * (sub * 3.0 + lp * 0.5);
        let s = ((thump * 0.9 + blast) * 0.85).clamp(-0.98, 0.98);
        samples.push(s);
    }
    SoundBuffer {
        sample_rate: SAMPLE_RATE,
        samples: Arc::from(samples),
        looping: false,
    }
}

/// Synthesises a crisp cockpit warning dual-tone beep (0.28 s).
pub fn synth_warning_beep() -> SoundBuffer {
    let n = (SAMPLE_RATE as f32 * 0.28) as usize;
    let mut samples = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let freq = if t < 0.14 { 880.0 } else { 660.0 };
        let env = (t / 0.008).min(1.0) * ((0.28 - t) / 0.015).clamp(0.0, 1.0);
        let s = (TAU * freq * t).sin() * env * 0.30;
        samples.push(s);
    }
    SoundBuffer {
        sample_rate: SAMPLE_RATE,
        samples: Arc::from(samples),
        looping: false,
    }
}

/// Three quick rising chirps: the warning receiver hears something new.
pub fn synth_threat_chirp() -> SoundBuffer {
    const CHIRP_S: f32 = 0.07;
    let n = (SAMPLE_RATE as f32 * 3.0 * CHIRP_S) as usize;
    let mut phase = 0.0f32;
    let samples: Vec<f32> = (0..n)
        .map(|i| {
            let t = (i as f32 / SAMPLE_RATE as f32) % CHIRP_S;
            phase = (phase + (1500.0 + 12_000.0 * t) / SAMPLE_RATE as f32).fract();
            let env = (t / 0.004).min(1.0) * ((CHIRP_S - t) / 0.02).clamp(0.0, 1.0);
            (TAU * phase).sin() * env * 0.30
        })
        .collect();
    SoundBuffer {
        sample_rate: SAMPLE_RATE,
        samples: Arc::from(samples),
        looping: false,
    }
}

/// Crossfades the last 20 ms into the start so loops have zero click artefacts.
fn make_looping(mut samples: Vec<f32>) -> SoundBuffer {
    let xfade = (SAMPLE_RATE / 50) as usize; // 20 ms
    if samples.len() > xfade * 2 {
        let len = samples.len();
        for i in 0..xfade {
            let a = i as f32 / xfade as f32;
            let tail = samples[len - xfade + i];
            let head = samples[i];
            samples[len - xfade + i] = tail * (1.0 - a) + head * a;
        }
    }
    SoundBuffer {
        sample_rate: SAMPLE_RATE,
        samples: Arc::from(samples),
        looping: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_synthesised_sounds_are_finite_and_audible() {
        let sounds = [
            ("vulcan", synth_vulcan_loop()),
            ("growl", synth_seeker_growl_loop()),
            ("lock", synth_seeker_lock_loop()),
            ("missile", synth_missile_launch()),
            ("flare", synth_flare_pop()),
            ("explosion", synth_explosion()),
            ("bomb release", synth_bomb_release()),
            ("gun in the airframe", synth_gun_in_airframe_loop()),
            ("muffled launch", muffled(&synth_missile_launch(), 700.0)),
            ("gun hit", synth_gun_hit()),
            ("seat", synth_seat_fires()),
            ("parachute", synth_chute_opens()),
            ("warning", synth_warning_beep()),
            ("near thunder", synth_thunder_near()),
            ("far thunder", synth_thunder_far()),
            ("sonic boom", synth_sonic_boom()),
            ("far boom", synth_far_boom()),
            ("mach thud", synth_mach_thud()),
            ("slab joint", synth_slab_joint()),
            ("touchdown", synth_touchdown()),
        ];
        for (name, buf) in sounds {
            assert!(!buf.samples.is_empty(), "{name} should have samples");
            let mut peak = 0.0_f32;
            for &s in buf.samples.iter() {
                assert!(s.is_finite(), "{name} produced non-finite sample");
                peak = peak.max(s.abs());
            }
            assert!(peak > 0.05, "{name} peak too quiet: {peak}");
            assert!(peak <= 1.0, "{name} clipped above 1.0: {peak}");
        }
    }
}
