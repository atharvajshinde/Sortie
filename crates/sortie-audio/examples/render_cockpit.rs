//! Renders a scripted minute in the cockpit to a WAV file for listening, and
//! prints how loud each part is.
//!
//! `cargo run -p sortie-audio --example render_cockpit -- OUT.wav [PILOT 0-1]`

#![allow(clippy::print_stdout)]

use std::io::Write;

use sortie_audio::{AudioFrameInput, AudioLevels, FighterMixer, FrameControls, PilotControls};

const RATE: u32 = 44_100;
const FPS: usize = 60;

/// Name, seconds, G, seconds for one breath, its loudest flow, and faintness.
const PARTS: [(&str, usize, f32, f32, f32, f32); 9] = [
    ("cruise", 10, 1.0, 3.7, 0.2, 0.0),
    ("head right", 5, 1.0, 3.7, 0.2, 0.0),
    ("missile near", 8, 1.0, 1.9, 0.5, 0.0),
    ("hard turn", 10, 7.0, 3.0, 1.0, 0.1),
    ("rolling left", 5, 2.0, 1.9, 0.5, 0.0),
    ("buffet", 6, 4.0, 1.9, 0.5, 0.0),
    ("greying out", 8, 8.5, 3.0, 1.0, 0.8),
    ("gun", 4, 1.0, 1.6, 0.8, 0.0),
    ("missile away", 5, 1.0, 1.6, 0.8, 0.0),
];

/// The airframe `t` seconds into a part, as the flight model gives it.
fn frame(name: &str, t: f32) -> FrameControls {
    let since = |s: f32| (-s.max(0.0) * 1.8).exp();
    match name {
        // Pulled for a second; then the wings ring out and the load stays.
        "hard turn" => FrameControls {
            work: [0.10 + 0.6 * since(t - 1.0); 2],
            groan: [if t < 1.2 { 0.8 } else { 0.0 }; 2],
            rattle: 0.1,
        },
        // The start and the stop of a roll.
        "rolling left" => {
            let blow = 0.7 * since(t) + if t > 2.5 { 0.7 * since(t - 2.5) } else { 0.0 };
            FrameControls {
                work: [0.5 * blow, blow],
                ..FrameControls::default()
            }
        }
        "buffet" => FrameControls {
            work: [0.6; 2],
            groan: [0.1; 2],
            rattle: 0.9,
        },
        _ => FrameControls::default(),
    }
}

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "cockpit.wav".to_owned());
    let pilot = args.next().and_then(|v| v.parse().ok()).unwrap_or(0.7);
    let mut mixer = FighterMixer::new(RATE, 2);
    mixer.set_levels(AudioLevels {
        pilot,
        ..AudioLevels::default()
    });
    let mut block = vec![0.0_f32; RATE as usize / FPS * 2];
    let mut pcm = Vec::new();
    for (name, seconds, g, breath_s, flow, faint) in PARTS {
        let (mut sum, mut peak) = (0.0_f32, 0.0_f32);
        for k in 0..seconds * FPS {
            let t = k as f32 / FPS as f32;
            let phase = (t / breath_s).fract();
            let straining = g > 4.5;
            // Straining: a quick gasp, then held. Otherwise in and out.
            let part = if straining { phase / 0.18 } else { phase };
            let airflow = if part < 1.0 {
                let wave = flow * (std::f32::consts::TAU * part).sin();
                if straining { -wave } else { wave }
            } else {
                0.0
            };
            mixer.apply_frame(
                &AudioFrameInput {
                    in_cockpit: true,
                    engine_running: true,
                    rpm_frac: 0.9,
                    cas_mps: 220.0,
                    firing_gun: name == "gun" && (0.5..2.5).contains(&t),
                    trigger_missile: name == "missile away" && k == FPS,
                    head_yaw_rad: if name == "head right" { 1.4 } else { 0.0 },
                    frame: frame(name, t),
                    pilot: PilotControls {
                        airflow,
                        strain: f32::from(u8::from(straining)),
                        effort: ((g - 2.0) / 5.0).clamp(0.0, 1.0),
                        faint,
                        suit: ((g - 2.0) / 6.0).clamp(0.0, 1.0),
                    },
                    ..AudioFrameInput::default()
                },
                1.0 / FPS as f32,
            );
            mixer.mix(&mut block);
            for s in &block {
                sum += s * s;
                peak = peak.max(s.abs());
                pcm.extend_from_slice(&((s * 32_767.0) as i16).to_le_bytes());
            }
        }
        let rms = (sum / (seconds * FPS * block.len()) as f32).sqrt();
        println!("{name:>14}: level {rms:.3}, peak {peak:.3}");
    }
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
