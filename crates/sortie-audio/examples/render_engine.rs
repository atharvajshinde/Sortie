//! Renders the F-16C engine through the game mixer to a WAV file for listening.
//!
//! `cargo run --release -p sortie-audio --example render_engine -- OUT.wav [cockpit]`

#![allow(clippy::print_stdout)]

use std::io::Write;

use sortie_audio::{AudioFrameInput, FighterMixer};

const RATE: u32 = 44_100;
const FRAMES_PER_S: usize = 60;
const SECONDS: usize = 26;

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "engine.wav".to_owned());
    let in_cockpit = args.next().as_deref() == Some("cockpit");
    let mut mixer = FighterMixer::new(RATE, 2);
    let mut block = vec![0.0_f32; RATE as usize / FRAMES_PER_S * 2];
    let mut pcm = Vec::new();
    let start = std::time::Instant::now();
    for frame in 0..SECONDS * FRAMES_PER_S {
        let t = frame as f32 / FRAMES_PER_S as f32;
        // Idle 0-4 s, spool up 4-9, military to 13, afterburner 13-20, back to idle.
        let n2 = if t < 20.0 {
            0.6 + 0.4 * ((t - 4.0) / 5.0).clamp(0.0, 1.0)
        } else {
            0.6 + 0.4 * (-(t - 20.0) / 1.3).exp()
        };
        let afterburner = if (13.0..20.0).contains(&t) {
            1.0 - (-(t - 13.0) / 0.35).exp()
        } else {
            0.0
        };
        mixer.apply_frame(
            &AudioFrameInput {
                in_cockpit,
                rpm_frac: n2,
                engine_running: true,
                afterburner,
                cas_mps: if in_cockpit { 220.0 } else { 0.0 },
                ..AudioFrameInput::default()
            },
            1.0 / FRAMES_PER_S as f32,
        );
        mixer.mix(&mut block);
        for s in &block {
            pcm.extend_from_slice(&((s * 32_767.0) as i16).to_le_bytes());
        }
    }
    println!(
        "{SECONDS} s rendered in {:.3} s",
        start.elapsed().as_secs_f32()
    );
    let bytes = pcm.len() as u32;
    let mut f = std::fs::File::create(path)?;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + bytes).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16_u32.to_le_bytes())?;
    f.write_all(&[1, 0, 2, 0])?;
    f.write_all(&RATE.to_le_bytes())?;
    f.write_all(&(RATE * 4).to_le_bytes())?;
    f.write_all(&[4, 0, 16, 0])?;
    f.write_all(b"data")?;
    f.write_all(&bytes.to_le_bytes())?;
    f.write_all(&pcm)
}
