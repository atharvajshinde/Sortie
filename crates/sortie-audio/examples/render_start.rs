//! Renders a start from cold, a minute's worth of idling and the shutdown to
//! a WAV file, and prints how loud each part is.
//!
//! `cargo run -p sortie-audio --example render_start -- OUT.wav [outside]`

#![allow(clippy::print_stdout)]

mod common;

use common::RATE;
use sortie_audio::{AudioFrameInput, FighterMixer, StartControls, SwitchKind};

const FPS: usize = 60;

/// When each part begins, seconds, and its name.
const PARTS: [(f32, &str); 9] = [
    (0.0, "cold and dark"),
    (2.0, "battery on"),
    (8.0, "starter"),
    (15.0, "light-off"),
    (17.0, "speeding up"),
    (33.0, "idle"),
    (41.0, "controls check"),
    (44.0, "engine off"),
    (58.0, "battery off"),
];
const END_S: f32 = 64.0;

/// Controls moved, and when.
const SWITCHES: [(f32, SwitchKind); 13] = [
    (1.2, SwitchKind::Guard),
    (2.0, SwitchKind::Toggle),
    (2.06, SwitchKind::Relay),
    (4.0, SwitchKind::Knob),
    (4.3, SwitchKind::Knob),
    (4.6, SwitchKind::Knob),
    (5.5, SwitchKind::Button),
    (8.0, SwitchKind::Toggle),
    (8.05, SwitchKind::Relay),
    (26.5, SwitchKind::Relay),
    (44.0, SwitchKind::Toggle),
    (58.0, SwitchKind::Toggle),
    (58.05, SwitchKind::Relay),
];

/// Core speed: cranked to a fifth, then to idle under its own power.
fn core_rpm(t: f32) -> f32 {
    let cranked = 0.2 * (1.0 - (-(t - 8.0).max(0.0) / 2.6).exp());
    if t < 15.0 {
        cranked
    } else if t < 44.0 {
        let s = ((t - 15.0) / 17.0).clamp(0.0, 1.0);
        cranked + (0.62 - cranked) * s * s * (3.0 - 2.0 * s)
    } else {
        0.62 * (-(t - 44.0) / 5.0).exp()
    }
}

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "start.wav".to_owned());
    let in_cockpit = args.next().as_deref() != Some("outside");
    let mut mixer = FighterMixer::new(RATE, 2);
    let mut block = vec![0.0_f32; RATE as usize / FPS * 2];
    let mut pcm = Vec::new();
    let mut parts = [(0.0_f32, 0.0_f32, 0_usize); PARTS.len()];
    for k in 0..(END_S * FPS as f32) as usize {
        let t = k as f32 / FPS as f32;
        let n2 = core_rpm(t);
        let burning = (15.0..44.0).contains(&t);
        let pressure = ((n2 - 0.12) / 0.3).clamp(0.0, 1.0);
        let moving = (41.0..44.0).contains(&t) && (t * 2.0).fract() < 0.5;
        mixer.apply_frame(
            &AudioFrameInput {
                in_cockpit,
                rpm_frac: n2,
                engine_running: burning,
                start: StartControls {
                    core_rpm: n2,
                    starter: (8.0..26.5).contains(&t),
                    burning,
                    avionics: (2.0..58.0).contains(&t),
                    hydraulics: pressure,
                    hydraulic_flow: f32::from(u8::from(moving)),
                    ..StartControls::default()
                },
                switch: SWITCHES
                    .iter()
                    .find(|(at, _)| ((at - t) * FPS as f32).round() == 0.0)
                    .map(|(_, kind)| *kind),
                ..AudioFrameInput::default()
            },
            1.0 / FPS as f32,
        );
        mixer.mix(&mut block);
        let part = PARTS.iter().rposition(|(from, _)| t >= *from).unwrap_or(0);
        for s in &block {
            parts[part].0 += s * s;
            parts[part].1 = parts[part].1.max(s.abs());
        }
        parts[part].2 += block.len();
        common::push(&mut pcm, &block);
    }
    for ((from, name), (sum, peak, n)) in PARTS.iter().zip(parts) {
        let level = (sum / n.max(1) as f32).sqrt();
        println!("{from:>5} s {name:>15}: level {level:.4}, peak {peak:.3}");
    }
    common::write(&path, &pcm)
}
