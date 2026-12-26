//! `sortie-audio`: procedural modern fighter audio engine backed by SDL2 audio.
//!
//! All sound effects (F110 turbofan, afterburner roar, airframe wind, M61A1
//! Vulcan rotary cannon, AIM-9 launch, Sidewinder growl & lock tone, flares,
//! explosions and cockpit warning tones) are synthesised deterministically at
//! startup from original Rust DSP.
//!
//! There are two exceptions. Music, which Sortie does not ship: [`MusicPlayer`]
//! plays WAV and MP3 files from a folder the user fills. And the voices on the
//! [`radio`], small MP3 files that a script makes offline.
//!
//! Built on `sdl2::audio` rather than `kira` because `kira 0.9–0.12` depends on
//! `triple_buffer` (MPL-2.0, disallowed by `deny.toml` / D-002) and `kira 0.8`
//! depends on `ringbuf 0.3` (RUSTSEC-2026-0293). See `docs/decisions.md` D-125.
//!
//! If no system audio output device is available (e.g. headless CI or muted
//! container), [`AudioEngine::new_or_silent`] logs a warning and degrades cleanly
//! into a silent no-op backend without failing launch.

#![forbid(unsafe_code)]

pub mod engine;
pub mod frame_voice;
pub mod jet;
pub mod music;
pub mod pilot_voice;
pub mod player;
pub mod radio;
pub mod start_voice;
pub mod switches;
pub mod synth;

pub use engine::{AudioEngine, AudioFrameInput, AudioLevels, FighterMixer, SeekerAudioMode};
pub use frame_voice::FrameControls;
pub use jet::EngineSound;
pub use pilot_voice::PilotControls;
pub use player::{MusicPlayer, MusicSettings, PlayState, RepeatMode};
pub use sortie_core::ramp::SwitchKind;
pub use start_voice::StartControls;
