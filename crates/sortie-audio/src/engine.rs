//! Real-time stereo procedural fighter audio mixer backed by SDL2 audio.

use std::path::Path;

use sdl2::Sdl;
use sdl2::audio::{AudioCallback, AudioDevice, AudioSpecDesired};
use sortie_core::ramp::SwitchKind;

use crate::film_voice::{FilmControls, FilmMusic, FilmVoice};
use crate::frame_voice::{FrameControls, FrameVoice};
use crate::jet::{EngineSound, JetControls, JetVoice};
use crate::music::{MusicStatus, MusicVoice, StereoPcm};
use crate::pilot_voice::{PilotControls, PilotVoice};
use crate::start_voice::{StartControls, StartVoice};
use crate::switches::synth_switch;
use crate::synth::{self, SAMPLE_RATE, SoundBuffer};

/// AIM-9 seeker audio mode requested by the simulation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SeekerAudioMode {
    #[default]
    Silent,
    Growl,
    Lock,
}

/// Per-frame telemetry driving continuous mixes and one-shot combat audio.
#[derive(Debug, Clone, Copy, Default)]
pub struct AudioFrameInput {
    /// True when paused or in menu (mutes flight loops cleanly).
    pub paused: bool,
    /// True when viewing from inside the 3D cockpit (attenuates external roar, boosts avionics tones).
    pub in_cockpit: bool,
    /// Core engine RPM fraction `0.0..=1.0`.
    pub rpm_frac: f32,
    /// True if engine is running.
    pub engine_running: bool,
    /// Afterburner stage `0.0..=1.0`.
    pub afterburner: f32,
    /// The right engine of a twin; the three values above are then the left
    /// one's.
    pub right_engine: Option<EngineSound>,
    /// Calibrated airspeed in m/s.
    pub cas_mps: f32,
    /// True while M61A1 Vulcan cannon is firing.
    pub firing_gun: bool,
    /// Active AIM-9 seeker tone.
    pub seeker_mode: SeekerAudioMode,
    /// How far the pilot has turned the seeker down, `0.0..=1.0`.
    pub seeker_down: f32,
    /// How far the alarm is turned down.
    pub warning_down: f32,
    /// One-shot trigger: the warning receiver hears something worse than
    /// before, this loud; 0 for nothing.
    pub trigger_threat: f32,
    /// Loudness of the pilot's own breath on the intercom, 0 when the
    /// microphone is not left open.
    pub hot_mic: f32,
    /// Loudness of the letters of a beacon at this moment.
    pub beacon: f32,
    /// True when any cockpit master caution / pull-up / stall alarm is active.
    pub warning_active: bool,
    /// One-shot trigger: player launched an AIM-9.
    pub trigger_missile: bool,
    /// One-shot trigger: somebody else's launch is heard this loud, 0 for none.
    pub others_launch: f32,
    /// Loudness of somebody else's gun, 0 for none.
    pub others_gun: f32,
    /// One-shot trigger: player dispensed a flare.
    pub trigger_flare: bool,
    /// One-shot trigger: nearby explosion detonated.
    pub trigger_explosion: bool,
    /// One-shot trigger: a bomb left its rack.
    pub trigger_release: bool,
    /// The canopy goes and the ejection seat fires.
    pub trigger_eject: bool,
    /// The parachute of the player's seat is fired.
    pub trigger_chute: bool,
    /// The ground is near and nothing helps: the alarm hurries.
    pub alarm_hurries: bool,
    /// The film of the mission, while it runs.
    pub film: Option<FilmControls>,
    /// Nothing at all is heard, from this frame on.
    pub silent: bool,
    /// One-shot trigger: a round of the player's struck something.
    pub trigger_hit: bool,
    /// Loudness of a sonic boom that arrives in this frame, 0 for none.
    pub sonic_boom: f32,
    /// The jet flies ahead of its own sound: nothing of it is heard yet.
    pub engine_unheard: bool,
    /// How much the air tears at the jet, `0.0..=1.0`.
    pub rush: f32,
    /// Rumble of the wheels on the ground, `0.0..=1.0`.
    pub wheels: f32,
    /// The wheels are off the pavement.
    pub soft_ground: bool,
    /// Loudness of a slab joint struck in this frame, 0 for none.
    pub slab_joint: f32,
    /// Loudness of a touchdown in this frame, 0 for none.
    pub touchdown: f32,
    /// Loss of the engine's loudness on the way to the listener, `0.0..=1.0`.
    pub engine_faded: f32,
    /// Change of its pitch as the jet comes or goes, 0 for none.
    pub engine_shift: f32,
    /// The boom has come far: longer, and without its sharp edges.
    pub boom_far: bool,
    /// The pilot's body, heard only in the cockpit.
    pub pilot: PilotControls,
    /// Creaking and clinking of the airframe.
    pub frame: FrameControls,
    /// Turn of the pilot's head, radians, `+` right.
    pub head_yaw_rad: f32,
    /// Thunder that arrives now: how near its lightning was, 0 at the edge of
    /// hearing to 1.
    pub thunder: Option<f32>,
    /// Starter, light-off, avionics and hydraulics; all zero for none.
    pub start: StartControls,
    /// A control of the cockpit was moved in this frame.
    pub switch: Option<SwitchKind>,
}

/// Loudness of the clicks of the cockpit's controls.
const SWITCH_GAIN: f32 = 0.35;

/// Loudness of the radio.
const SPEECH_GAIN: f32 = 0.8;
/// What is left of the jet and the weapons while somebody speaks.
const BEHIND_SPEECH: f32 = 0.6;

struct LoopVoice {
    buf: SoundBuffer,
    phase: f64,
    gain: f32,
    target_gain: f32,
    rate: f32,
    target_rate: f32,
}

impl LoopVoice {
    fn new(buf: SoundBuffer) -> Self {
        Self {
            buf,
            phase: 0.0,
            gain: 0.0,
            target_gain: 0.0,
            rate: 1.0,
            target_rate: 1.0,
        }
    }

    fn next_sample(&mut self, out_rate: f64, smooth_alpha: f32) -> f32 {
        self.gain += (self.target_gain - self.gain) * smooth_alpha;
        self.rate += (self.target_rate - self.rate) * smooth_alpha;
        let len = self.buf.samples.len();
        if len == 0 || (self.gain < 1e-4 && self.target_gain < 1e-4) {
            return 0.0;
        }
        let i0 = (self.phase as usize) % len;
        let i1 = (i0 + 1) % len;
        let frac = (self.phase - self.phase.floor()) as f32;
        let sample = self.buf.samples[i0] * (1.0 - frac) + self.buf.samples[i1] * frac;
        let step = f64::from(self.rate) * (f64::from(self.buf.sample_rate) / out_rate.max(1.0));
        self.phase = (self.phase + step).rem_euclid(len as f64);
        sample * self.gain
    }
}

struct OneShotVoice {
    buf: SoundBuffer,
    phase: f64,
    gain: f32,
}

impl OneShotVoice {
    fn next_sample(&mut self, out_rate: f64) -> Option<f32> {
        let len = self.buf.samples.len();
        let idx = self.phase as usize;
        if idx >= len {
            return None;
        }
        let s0 = self.buf.samples[idx];
        let s1 = self.buf.samples[(idx + 1).min(len - 1)];
        let frac = (self.phase - self.phase.floor()) as f32;
        let step = f64::from(self.buf.sample_rate) / out_rate.max(1.0);
        self.phase += step;
        Some((s0 * (1.0 - frac) + s1 * frac) * self.gain)
    }
}

/// Volume of each group of sounds, 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioLevels {
    /// Everything, including music.
    pub master: f32,
    /// Engine, airflow and the working airframe.
    pub engine: f32,
    /// Gun, missiles, flares and explosions.
    pub weapons: f32,
    /// Cockpit warnings and the missile seeker tone.
    pub warnings: f32,
    /// The pilot's breath, heart and G-suit.
    pub pilot: f32,
    /// Spoken radio calls.
    pub radio: f32,
}

impl Default for AudioLevels {
    fn default() -> Self {
        Self {
            master: 1.0,
            engine: 1.0,
            weapons: 1.0,
            warnings: 1.0,
            pilot: 1.0,
            radio: 1.0,
        }
    }
}

const MAX_ONE_SHOTS: usize = 16;
/// Loudness of the working airframe from the chase view.
const FRAME_FROM_OUTSIDE: f32 = 0.4;

/// Lock-guarded real-time stereo audio mixer running inside the SDL2 audio callback.
pub struct FighterMixer {
    out_rate: f64,
    channels: usize,
    jet: JetVoice,
    pilot: PilotVoice,
    frame: FrameVoice,
    start: StartVoice,
    film: FilmVoice,
    switch_sfx: [(SwitchKind, SoundBuffer); 5],
    /// How dull the world sounds as the pilot faints, `0..=1`, and how far
    /// the head is turned, `-1` left to `1`: goals and present values.
    faint: (f32, f32),
    turned: (f32, f32),
    dulled: [[f32; 2]; 2],
    vulcan: LoopVoice,
    /// The gun as felt on board.
    vulcan_aboard: LoopVoice,
    /// The gun of somebody else: the air has taken its crack.
    far_gun: LoopVoice,
    growl: LoopVoice,
    lock_tone: LoopVoice,
    beacon: LoopVoice,
    missile_sfx: SoundBuffer,
    missile_aboard_sfx: SoundBuffer,
    flare_sfx: SoundBuffer,
    explosion_sfx: SoundBuffer,
    release_sfx: SoundBuffer,
    seat_sfx: SoundBuffer,
    chute_sfx: SoundBuffer,
    thunder_near_sfx: SoundBuffer,
    thunder_far_sfx: SoundBuffer,
    hit_sfx: SoundBuffer,
    boom_sfx: SoundBuffer,
    far_boom_sfx: SoundBuffer,
    thud_sfx: SoundBuffer,
    joint_sfx: SoundBuffer,
    touchdown_sfx: SoundBuffer,
    hit_cooldown_s: f32,
    warning_sfx: SoundBuffer,
    threat_sfx: SoundBuffer,
    own_mic: f32,
    one_shots: Vec<OneShotVoice>,
    warning_cooldown_s: f32,
    /// The radio call on the air, and the end of one that was cut off.
    speech: Option<OneShotVoice>,
    cut_speech: Option<OneShotVoice>,
    /// How far the jet and the weapons step back behind it.
    behind_speech: f32,
    music: MusicVoice,
    levels: AudioLevels,
    /// Nothing is heard, and how far the sound has come back since.
    silent: bool,
    /// How loud the jet is to be in a film, and is.
    in_film: [f32; 2],
    gate: f32,
}

impl std::fmt::Debug for FighterMixer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FighterMixer")
            .field("out_rate", &self.out_rate)
            .field("channels", &self.channels)
            .field("one_shots", &self.one_shots.len())
            .finish()
    }
}

impl FighterMixer {
    /// Builds a new mixer at the given device output sample rate and channel count.
    pub fn new(out_rate: u32, channels: u8) -> Self {
        Self {
            silent: false,
            in_film: [1.0; 2],
            gate: 1.0,
            out_rate: f64::from(out_rate.max(8_000)),
            channels: usize::from(channels.max(1)),
            jet: JetVoice::new(f64::from(out_rate.max(8_000))),
            pilot: PilotVoice::new(f64::from(out_rate.max(8_000))),
            frame: FrameVoice::new(f64::from(out_rate.max(8_000))),
            start: StartVoice::new(f64::from(out_rate.max(8_000))),
            film: FilmVoice::new(f64::from(out_rate.max(8_000))),
            switch_sfx: SwitchKind::ALL.map(|k| (k, synth_switch(k))),
            faint: (0.0, 0.0),
            turned: (0.0, 0.0),
            dulled: [[0.0; 2]; 2],
            vulcan_aboard: LoopVoice::new(synth::synth_gun_in_airframe_loop()),
            vulcan: LoopVoice::new(synth::synth_vulcan_loop()),
            far_gun: LoopVoice::new(synth::muffled(&synth::synth_vulcan_loop(), 900.0)),
            growl: LoopVoice::new(synth::synth_seeker_growl_loop()),
            lock_tone: LoopVoice::new(synth::synth_seeker_lock_loop()),
            beacon: LoopVoice::new(synth::synth_beacon_tone()),
            missile_sfx: synth::synth_missile_launch(),
            missile_aboard_sfx: synth::muffled(&synth::synth_missile_launch(), 700.0),
            flare_sfx: synth::synth_flare_pop(),
            explosion_sfx: synth::synth_explosion(),
            release_sfx: synth::synth_bomb_release(),
            seat_sfx: synth::synth_seat_fires(),
            chute_sfx: synth::synth_chute_opens(),
            thunder_near_sfx: synth::synth_thunder_near(),
            thunder_far_sfx: synth::synth_thunder_far(),
            hit_sfx: synth::synth_gun_hit(),
            boom_sfx: synth::synth_sonic_boom(),
            far_boom_sfx: synth::synth_far_boom(),
            thud_sfx: synth::synth_mach_thud(),
            joint_sfx: synth::synth_slab_joint(),
            touchdown_sfx: synth::synth_touchdown(),
            hit_cooldown_s: 0.0,
            warning_sfx: synth::synth_warning_beep(),
            threat_sfx: synth::synth_threat_chirp(),
            own_mic: 1.0,
            one_shots: Vec::with_capacity(MAX_ONE_SHOTS),
            warning_cooldown_s: 0.0,
            speech: None,
            cut_speech: None,
            behind_speech: 1.0,
            music: MusicVoice::default(),
            levels: AudioLevels::default(),
        }
    }

    /// Sets the volume of each group of sounds.
    pub fn set_levels(&mut self, levels: AudioLevels) {
        self.levels = levels;
    }

    /// Updates target loop gains/rates and triggers one-shot effects for one game frame.
    pub fn apply_frame(&mut self, input: &AudioFrameInput, dt_s: f32) {
        self.silent = input.silent;
        self.in_film[0] = input.film.map_or(1.0, |f| f.roar.clamp(0.0, 1.0));
        if input.silent {
            self.one_shots.clear();
        }
        // Music gives way to sounds the pilot must hear. It plays on in menus.
        self.music.set_ducked(
            self.speech.is_some()
                || !input.paused
                    && (input.warning_active || input.seeker_mode != SeekerAudioMode::Silent),
        );
        self.jet.set(JetControls {
            audible: !input.paused && !input.engine_unheard,
            in_cockpit: input.in_cockpit,
            running: input.engine_running,
            n2: input.rpm_frac,
            afterburner: input.afterburner,
            right: input.right_engine,
            cas_mps: input.cas_mps,
            rush: input.rush,
            wheels: input.wheels,
            soft_ground: input.soft_ground,
            faded: input.engine_faded,
            shift: input.engine_shift,
        });
        let aboard = input.in_cockpit && !input.paused;
        let breath = input.film.map_or(0.0, |f| f.breath);
        self.pilot
            .set(input.pilot, aboard || breath > 0.0 && !input.paused);
        // An open microphone brings the own breath into the ears, and so does
        // the camera at the mask.
        self.own_mic = if input.film.is_some() {
            0.13 * breath
        } else {
            1.0 + 1.5 * input.hot_mic
        };
        // Outside, wind and engine leave little of it.
        let creaks = match (input.paused, input.in_cockpit) {
            (true, _) => 0.0,
            (false, true) => 1.0,
            (false, false) => FRAME_FROM_OUTSIDE,
        };
        self.frame.set(input.frame, creaks);
        self.film.set(input.film.as_ref().filter(|_| !input.paused));
        self.start.set(input.start, !input.paused, input.in_cockpit);
        (self.faint.0, self.turned.0) = if aboard {
            (input.pilot.faint.clamp(0.0, 1.0), input.head_yaw_rad.sin())
        } else {
            (0.0, 0.0)
        };
        if input.paused {
            self.vulcan_aboard.target_gain = 0.0;
            self.vulcan.target_gain = 0.0;
            self.far_gun.target_gain = 0.0;
            self.growl.target_gain = 0.0;
            self.lock_tone.target_gain = 0.0;
            self.beacon.target_gain = 0.0;
            return;
        }

        // Canopy attenuates external roar (~-5 dB) while keeping cockpit avionics clear.
        let ext_scale = if input.in_cockpit { 0.56_f32 } else { 1.0_f32 };

        // 1. M61A1 Vulcan rotary cannon.
        let gun = if input.firing_gun {
            self.levels.weapons
        } else {
            0.0
        };
        // From inside it is a buzz in the airframe with little of the crack.
        (self.vulcan.target_gain, self.vulcan_aboard.target_gain) = if input.in_cockpit {
            (0.16 * gun, 0.80 * gun)
        } else {
            (0.78 * gun, 0.0)
        };

        self.far_gun.target_gain =
            0.9 * input.others_gun.clamp(0.0, 1.0) * ext_scale * self.levels.weapons;

        // 2. AIM-9 seeker growl / lock tone.
        self.growl.target_gain = if input.seeker_mode == SeekerAudioMode::Growl {
            0.28 * self.levels.warnings * (1.0 - input.seeker_down)
        } else {
            0.0
        };
        self.lock_tone.target_gain = if input.seeker_mode == SeekerAudioMode::Lock {
            0.38 * self.levels.warnings * (1.0 - input.seeker_down)
        } else {
            0.0
        };
        self.beacon.target_gain = 0.3 * input.beacon * self.levels.radio;

        // 3. One-shot combat events.
        if input.trigger_missile {
            if input.in_cockpit {
                // The rail lets go, then the motor passes outside.
                self.spawn_one_shot(self.release_sfx.clone(), 0.60 * self.levels.weapons);
                self.spawn_one_shot(self.missile_aboard_sfx.clone(), 1.1 * self.levels.weapons);
            } else {
                self.spawn_one_shot(self.missile_sfx.clone(), 0.72 * self.levels.weapons);
            }
        }
        if input.others_launch > 0.0 {
            // The one heard on board is dull already.
            let (sound, level) = if input.in_cockpit {
                (&self.missile_aboard_sfx, 0.9)
            } else {
                (&self.missile_sfx, 0.7)
            };
            let level = level * input.others_launch.min(1.0) * self.levels.weapons;
            self.spawn_one_shot(sound.clone(), level);
        }
        if input.trigger_flare {
            self.spawn_one_shot(
                self.flare_sfx.clone(),
                0.50 * ext_scale * self.levels.weapons,
            );
        }
        if input.trigger_explosion {
            self.spawn_one_shot(
                self.explosion_sfx.clone(),
                0.85 * ext_scale * self.levels.weapons,
            );
        }

        if input.trigger_eject {
            self.spawn_one_shot(self.seat_sfx.clone(), 1.1 * self.levels.weapons);
        }
        if input.trigger_chute {
            self.spawn_one_shot(self.chute_sfx.clone(), 0.8 * self.levels.weapons);
        }
        if input.trigger_release {
            self.spawn_one_shot(self.release_sfx.clone(), 0.75 * self.levels.weapons);
        }
        if let Some(near) = input.thunder {
            // Air takes the crack out of thunder within a few kilometres.
            let crack = ((near - 0.65) / 0.35).clamp(0.0, 1.0);
            let level = ext_scale * self.levels.engine;
            if crack > 0.0 {
                self.spawn_one_shot(self.thunder_near_sfx.clone(), 1.1 * crack * level);
            }
            let rumble = (0.25 + 0.9 * near) * (1.0 - 0.5 * crack);
            self.spawn_one_shot(self.thunder_far_sfx.clone(), rumble * level);
        }
        if input.sonic_boom > 0.0 {
            let (sound, level) = if input.in_cockpit {
                (&self.thud_sfx, 0.55)
            } else if input.boom_far {
                (&self.far_boom_sfx, 1.6)
            } else {
                (&self.boom_sfx, 1.0)
            };
            self.spawn_one_shot(
                sound.clone(),
                level * input.sonic_boom.min(1.0) * self.levels.engine,
            );
        }
        for (sound, level) in [
            (&self.joint_sfx, 0.5 * input.slab_joint),
            (&self.touchdown_sfx, 0.9 * input.touchdown),
        ] {
            if level > 0.0 {
                self.one_shots.push(OneShotVoice {
                    buf: sound.clone(),
                    phase: 0.0,
                    gain: level.min(1.0) * self.levels.engine,
                });
            }
        }
        // Nobody outside hears a switch.
        if let Some(kind) = input.switch.filter(|_| input.in_cockpit)
            && let Some((_, sound)) = self.switch_sfx.iter().find(|(k, _)| *k == kind)
        {
            self.spawn_one_shot(sound.clone(), SWITCH_GAIN * self.levels.engine);
        }
        // Rounds land up to a hundred a second; a rattle says enough.
        self.hit_cooldown_s = (self.hit_cooldown_s - dt_s).max(0.0);
        if input.trigger_hit && self.hit_cooldown_s <= 0.0 {
            self.spawn_one_shot(self.hit_sfx.clone(), 0.55 * self.levels.weapons);
            self.hit_cooldown_s = 0.07;
        }

        if input.trigger_threat > 0.0 {
            let loud = 0.30 * self.levels.warnings * input.trigger_threat;
            self.spawn_one_shot(self.threat_sfx.clone(), loud);
        }

        // 4. Periodic cockpit warning beep.
        self.warning_cooldown_s = (self.warning_cooldown_s - dt_s).max(0.0);
        if input.warning_active && self.warning_cooldown_s <= 0.0 {
            let loud = 0.35 * self.levels.warnings * (1.0 - input.warning_down);
            self.spawn_one_shot(self.warning_sfx.clone(), loud);
            self.warning_cooldown_s = if input.alarm_hurries { 0.30 } else { 0.75 };
        }
    }

    /// Says a radio call at once, or with `None` stops in the middle of one.
    pub fn speak(&mut self, words: Option<SoundBuffer>, loud: f32) {
        self.cut_speech = self.speech.take();
        self.speech = words.map(|buf| OneShotVoice {
            buf,
            phase: 0.0,
            gain: SPEECH_GAIN * loud,
        });
    }

    /// The voice on the radio. One that was cut off fades within a few
    /// milliseconds, so that it does not click.
    fn next_speech(&mut self) -> f32 {
        let mut sum = 0.0;
        if let Some(v) = &mut self.speech {
            match v.next_sample(self.out_rate) {
                Some(s) => sum += s,
                None => self.speech = None,
            }
        }
        if let Some(v) = &mut self.cut_speech {
            v.gain *= 1.0 - (400.0 / self.out_rate) as f32;
            match v.next_sample(self.out_rate) {
                Some(s) if v.gain > 1e-3 => sum += s,
                _ => self.cut_speech = None,
            }
        }
        sum * self.levels.radio
    }

    fn spawn_one_shot(&mut self, buf: SoundBuffer, gain: f32) {
        if self.one_shots.len() >= MAX_ONE_SHOTS {
            self.one_shots.remove(0);
        }
        self.one_shots.push(OneShotVoice {
            buf,
            phase: 0.0,
            gain,
        });
    }

    /// Mixes interleaved `f32` audio frames into `out` with soft-clip limiting.
    pub fn mix(&mut self, out: &mut [f32]) {
        // ~20 ms smoothing time constant for click-free parameter updates.
        let smooth_alpha = (1.0 - (-1.0 / (0.020 * self.out_rate)).exp()) as f32;
        let ch = self.channels;
        for frame in out.chunks_mut(ch) {
            let (engine, metal) = (self.jet.next_frame(), self.frame.next_frame());
            let start = self.start.next_sample();
            let jet =
                [0, 1].map(|ear| (engine[ear] + metal[ear] + start).tanh() * self.levels.engine);
            let mut sum = self.vulcan.next_sample(self.out_rate, smooth_alpha)
                + self.vulcan_aboard.next_sample(self.out_rate, smooth_alpha)
                + self.far_gun.next_sample(self.out_rate, smooth_alpha)
                + self.growl.next_sample(self.out_rate, smooth_alpha)
                + self.lock_tone.next_sample(self.out_rate, smooth_alpha)
                + self.beacon.next_sample(self.out_rate, smooth_alpha);

            let mut i = 0;
            while i < self.one_shots.len() {
                if let Some(s) = self.one_shots[i].next_sample(self.out_rate) {
                    sum += s;
                    i += 1;
                } else {
                    self.one_shots.swap_remove(i);
                }
            }

            let jet = self.through_the_helmet(jet, sum, smooth_alpha);
            self.in_film[1] += (self.in_film[0] - self.in_film[1]) * smooth_alpha;
            let jet = jet.map(|s| s * self.in_film[1]);
            // Turned down to nothing, a voice leaves the jet as loud as it is.
            let speaks = self.speech.is_some() && self.levels.radio > 0.0;
            let behind = if speaks { BEHIND_SPEECH } else { 1.0 };
            self.behind_speech += (behind - self.behind_speech) * smooth_alpha * 0.2;
            let jet = jet.map(|s| s * self.behind_speech);
            let film = self.film.next_frame();
            let sum =
                self.pilot.next_sample() * self.levels.pilot * self.own_mic + self.next_speech();

            // Silence comes at once and goes slowly.
            self.gate = if self.silent {
                0.0
            } else {
                self.gate + (1.0 - self.gate) * smooth_alpha * 0.05
            };
            let master = self.levels.master.clamp(0.0, 1.0) * self.gate;
            // Weapons and tones are mono; the jet and music are stereo.
            let music = self.music.next_frame(self.out_rate, smooth_alpha);
            if let [mono] = frame {
                *mono = master
                    * limit(
                        sum + 0.5 * (jet[0] + jet[1] + music[0] + music[1] + film[0] + film[1]),
                    );
            } else {
                for (c, sample) in frame.iter_mut().enumerate() {
                    *sample = master * limit(sum + jet[c % 2] + music[c % 2] + film[c % 2]);
                }
            }
        }
    }
}

impl FighterMixer {
    /// What reaches the pilot's ears of the jet and of the other sounds. The
    /// wind is loudest ahead on the windscreen, so it is on the left of a
    /// head turned right; and everything grows dull as the pilot faints.
    fn through_the_helmet(&mut self, jet: [f32; 2], sum: f32, ease: f32) -> [f32; 2] {
        self.turned.1 += (self.turned.0 - self.turned.1) * ease;
        self.faint.1 += (self.faint.0 - self.faint.1) * ease * 0.1;
        let side = 0.38 * self.turned.1;
        let mut ears = [jet[0] * (1.0 + side) + sum, jet[1] * (1.0 - side) + sum];
        let faint = self.faint.1;
        if faint > 0.02 {
            let hz = 350.0 + 9_000.0 * (1.0 - faint).powi(3);
            let a = 1.0 - (-std::f32::consts::TAU * hz / self.out_rate as f32).exp();
            for (ear, [one, two]) in ears.iter_mut().zip(&mut self.dulled) {
                *one += (*ear - *one) * a;
                *two += (*one - *two) * a;
                let dull = (faint * 4.0).min(1.0);
                *ear += (*two * (1.0 - 0.35 * faint) - *ear) * dull;
            }
        } else {
            self.dulled = ears.map(|e| [e; 2]);
        }
        ears
    }
}

/// Gentle soft limiter prevents harsh clipping during simultaneous explosions + Vulcan.
fn limit(sum: f32) -> f32 {
    (sum * 0.85).tanh()
}

impl AudioCallback for FighterMixer {
    type Channel = f32;

    fn callback(&mut self, out: &mut [f32]) {
        self.mix(out);
    }
}

/// Top-level audio engine that degrades cleanly to a no-op if no audio device exists.
pub struct AudioEngine {
    device: Option<AudioDevice<FighterMixer>>,
    tape: Option<Tape>,
    /// The music of the film to come, on its way.
    film: Option<FilmMusic>,
}

/// Sound that is written down and not played, as long as each frame says.
struct Tape {
    mixer: FighterMixer,
    samples: Vec<f32>,
    /// Seconds told so far; the samples follow it without drifting.
    time_s: f64,
}

impl std::fmt::Debug for AudioEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioEngine")
            .field("active", &self.device.is_some())
            .finish()
    }
}

impl AudioEngine {
    /// Attempts to open the default SDL2 audio output device.
    /// Never errors: returns a silent no-op engine if audio hardware is absent.
    pub fn new_or_silent(sdl: &Sdl) -> Self {
        match Self::try_init(sdl) {
            Ok(device) => {
                let spec = device.spec();
                tracing::info!(
                    "procedural audio engine initialised ({} Hz, {} ch, {} samples)",
                    spec.freq,
                    spec.channels,
                    spec.samples
                );
                Self {
                    device: Some(device),
                    tape: None,
                    film: None,
                }
            }
            Err(reason) => {
                tracing::warn!("audio device unavailable ({reason}); running silently");
                Self::silent()
            }
        }
    }

    /// Creates an explicitly silent audio engine (used for headless screenshots/benchmarks).
    pub fn silent() -> Self {
        Self {
            device: None,
            tape: None,
            film: None,
        }
    }

    /// An engine without a device that keeps what would be heard, for
    /// [`Self::take_wav`].
    pub fn recording() -> Self {
        Self {
            device: None,
            tape: Some(Tape {
                mixer: FighterMixer::new(SAMPLE_RATE, 2),
                samples: Vec::new(),
                time_s: 0.0,
            }),
            film: None,
        }
    }

    /// Leaves out all that [`Self::recording`] has heard so far.
    pub fn forget_tape(&mut self) {
        if let Some(tape) = &mut self.tape {
            tape.samples.clear();
            tape.time_s = 0.0;
        }
    }

    /// What [`Self::recording`] has heard so far, as a stereo WAV file.
    pub fn take_wav(&mut self) -> Option<Vec<u8>> {
        let samples = std::mem::take(&mut self.tape.as_mut()?.samples);
        let bytes = (samples.len() * 2) as u32;
        let mut out = Vec::with_capacity(44 + samples.len() * 2);
        out.extend(b"RIFF");
        out.extend((36 + bytes).to_le_bytes());
        out.extend(b"WAVEfmt ");
        out.extend(16_u32.to_le_bytes());
        out.extend(1_u16.to_le_bytes());
        out.extend(2_u16.to_le_bytes());
        out.extend(SAMPLE_RATE.to_le_bytes());
        out.extend((SAMPLE_RATE * 4).to_le_bytes());
        out.extend(4_u16.to_le_bytes());
        out.extend(16_u16.to_le_bytes());
        out.extend(b"data");
        out.extend(bytes.to_le_bytes());
        for s in samples {
            out.extend(((s.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes());
        }
        Some(out)
    }

    /// True if a live audio device is active.
    pub fn is_active(&self) -> bool {
        self.device.is_some()
    }

    fn try_init(sdl: &Sdl) -> Result<AudioDevice<FighterMixer>, String> {
        let audio = sdl.audio()?;
        let desired = AudioSpecDesired {
            freq: Some(SAMPLE_RATE as i32),
            channels: Some(2),
            samples: Some(1024),
        };
        let device = audio.open_playback(None, &desired, |spec| {
            FighterMixer::new(spec.freq.max(8_000) as u32, spec.channels)
        })?;
        device.resume();
        Ok(device)
    }

    /// Updates continuous loops and fires one-shot combat/warning sounds for one frame.
    pub fn update(&mut self, input: &AudioFrameInput, dt_s: f32) {
        if let Some(tape) = &mut self.tape {
            tape.mixer.apply_frame(input, dt_s);
            tape.time_s += f64::from(dt_s);
            let until = (tape.time_s * f64::from(SAMPLE_RATE)) as usize * 2;
            let from = tape.samples.len();
            tape.samples.resize(until.max(from), 0.0);
            tape.mixer.mix(&mut tape.samples[from..]);
        }
        let Some(dev) = &mut self.device else {
            return;
        };
        let mut guard = dev.lock();
        guard.apply_frame(input, dt_s);
    }

    /// Sets the volume of each group of sounds.
    pub fn set_levels(&mut self, levels: AudioLevels) {
        if let Some(tape) = &mut self.tape {
            tape.mixer.set_levels(levels);
        }
        if let Some(dev) = &mut self.device {
            dev.lock().set_levels(levels);
        }
    }

    /// Says a radio call at once, or with `None` stops in the middle of one.
    pub fn speak(&mut self, words: Option<SoundBuffer>, loud: f32) {
        if let Some(dev) = &mut self.device {
            dev.lock().speak(words, loud);
        }
    }

    /// Replaces the music track, starting at its beginning; `None` unloads it.
    pub fn set_music_track(&mut self, track: Option<StereoPcm>) {
        if let Some(dev) = &mut self.device {
            // The lock ends with this statement, so the old track (tens of
            // megabytes) is freed without holding up the audio callback.
            let old = dev.lock().music.replace(track);
            drop(old);
        }
    }

    /// Plays or pauses the music. `volume` is 0..=1, `speed` 1 is normal.
    pub fn set_music(&mut self, playing: bool, volume: f32, speed: f32) {
        if let Some(dev) = &mut self.device {
            dev.lock().music.set(playing, volume, speed);
        }
    }

    /// Gets the music of a film ready, and sets how loud it will be, 0..=1.
    /// To be called in every frame; `None` in flights without a film.
    pub fn prepare_film(&mut self, music: Option<&Path>, volume: f32) {
        // A tape has the time to wait for it.
        let wait = self.tape.is_some();
        let mut mixers = |f: &mut dyn FnMut(&mut FilmVoice)| {
            if let Some(tape) = &mut self.tape {
                f(&mut tape.mixer.film);
            }
            if let Some(dev) = &mut self.device {
                f(&mut dev.lock().film);
            }
        };
        let Some(path) = music else {
            if self.film.take().is_some() {
                let mut old = Vec::new();
                mixers(&mut |f| old.push(f.replace(None)));
            }
            return;
        };
        mixers(&mut |f| f.set_volume(volume));
        if !self.film.as_ref().is_some_and(|f| f.is_of(path)) {
            self.film = Some(FilmMusic::start(path));
        }
        if let Some(pcm) = self.film.as_mut().and_then(|f| f.take(wait)) {
            let mut old = Vec::new();
            mixers(&mut |f| old.push(f.replace(Some(pcm.clone()))));
        }
    }

    /// Moves the music back to the start of the track.
    pub fn restart_music(&mut self) {
        if let Some(dev) = &mut self.device {
            dev.lock().music.restart();
        }
    }

    /// Position in the loaded music track, if there is one.
    pub fn music_status(&mut self) -> Option<MusicStatus> {
        self.device.as_mut()?.lock().music.status()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(samples: &[f32]) -> f32 {
        let sum_sq: f32 = samples.iter().map(|s| s * s).sum();
        (sum_sq / samples.len().max(1) as f32).sqrt()
    }

    #[test]
    fn silent_engine_handles_all_updates_without_panicking() {
        let mut audio = AudioEngine::silent();
        assert!(!audio.is_active());
        audio.update(
            &AudioFrameInput {
                paused: false,
                in_cockpit: true,
                rpm_frac: 0.95,
                engine_running: true,
                afterburner: 0.8,
                cas_mps: 220.0,
                firing_gun: true,
                seeker_mode: SeekerAudioMode::Lock,
                warning_active: true,
                trigger_missile: true,
                trigger_flare: true,
                trigger_explosion: true,
                trigger_release: true,
                trigger_hit: true,
                sonic_boom: 1.0,
                rush: 1.0,
                ..AudioFrameInput::default()
            },
            1.0 / 60.0,
        );
    }

    #[test]
    fn a_recording_is_as_long_as_its_frames() {
        let mut audio = AudioEngine::recording();
        for _ in 0..90 {
            audio.update(&AudioFrameInput::default(), 1.0 / 30.0);
        }
        let wav = audio.take_wav().expect("a recording");
        let frames = (wav.len() - 44) / 4;
        assert!(frames.abs_diff(3 * SAMPLE_RATE as usize) < 10, "{frames}");
        assert!(AudioEngine::silent().take_wav().is_none());
    }

    #[test]
    fn a_boom_breaks_the_silence_of_a_jet_that_outruns_its_sound() {
        let mut mixer = FighterMixer::new(44_100, 2);
        let mut buf = vec![0.0_f32; 8_820];
        let mut hear = |engine_unheard, sonic_boom| {
            let input = AudioFrameInput {
                engine_running: true,
                rpm_frac: 1.0,
                engine_unheard,
                sonic_boom,
                ..AudioFrameInput::default()
            };
            mixer.apply_frame(&input, 0.1);
            mixer.mix(&mut buf);
            rms(&buf)
        };
        assert!(hear(true, 0.0) < 1e-3);
        assert!(hear(true, 1.0) > 0.1);
        assert!((0..30).map(|_| hear(true, 0.0)).last() < Some(1e-3));
        assert!(hear(false, 0.0) > 0.02);
    }

    #[test]
    fn the_world_grows_dull_as_the_pilot_faints_and_only_in_the_cockpit() {
        // Share of quick changes in the sound: its brightness.
        let bright = |faint, in_cockpit| {
            let mut mixer = FighterMixer::new(44_100, 2);
            let mut buf = vec![0.0_f32; 88_200];
            for _ in 0..3 {
                let input = AudioFrameInput {
                    in_cockpit,
                    engine_running: true,
                    rpm_frac: 1.0,
                    cas_mps: 250.0,
                    pilot: PilotControls {
                        faint,
                        ..PilotControls::default()
                    },
                    ..AudioFrameInput::default()
                };
                mixer.apply_frame(&input, 1.0);
                mixer.mix(&mut buf);
            }
            let left: Vec<f32> = buf.iter().step_by(2).copied().collect();
            let steps: Vec<f32> = left.windows(2).map(|w| w[1] - w[0]).collect();
            rms(&steps) / rms(&left)
        };
        assert!(bright(0.9, true) < 0.6 * bright(0.0, true));
        assert!((bright(0.9, false) / bright(0.0, false) - 1.0).abs() < 0.05);
    }

    #[test]
    fn wind_moves_to_the_other_ear_as_the_head_turns() {
        let mut mixer = FighterMixer::new(44_100, 2);
        let mut buf = vec![0.0_f32; 88_200];
        let input = AudioFrameInput {
            in_cockpit: true,
            cas_mps: 250.0,
            head_yaw_rad: 1.4,
            ..AudioFrameInput::default()
        };
        for _ in 0..2 {
            mixer.apply_frame(&input, 1.0);
            mixer.mix(&mut buf);
        }
        let ear = |i: usize| rms(&buf.iter().skip(i).step_by(2).copied().collect::<Vec<_>>());
        assert!(ear(0) > 1.5 * ear(1), "{} {}", ear(0), ear(1));
    }

    #[test]
    fn mixer_produces_audible_output_and_mutes_on_pause() {
        let mut mixer = FighterMixer::new(44_100, 2);
        let mut buf = vec![0.0_f32; 4096];

        // Engine + afterburner + gun + explosion should produce strong non-clipping audio.
        mixer.apply_frame(
            &AudioFrameInput {
                paused: false,
                in_cockpit: false,
                rpm_frac: 0.95,
                engine_running: true,
                afterburner: 1.0,
                cas_mps: 250.0,
                firing_gun: true,
                seeker_mode: SeekerAudioMode::Lock,
                warning_active: true,
                trigger_missile: true,
                trigger_flare: true,
                trigger_explosion: true,
                trigger_release: true,
                trigger_hit: true,
                sonic_boom: 1.0,
                rush: 1.0,
                ..AudioFrameInput::default()
            },
            1.0 / 60.0,
        );
        mixer.mix(&mut buf);
        let active_rms = rms(&buf);
        assert!(active_rms > 0.08, "active mix too quiet: {active_rms}");
        assert!(
            buf.iter().all(|s| s.is_finite() && s.abs() <= 1.0),
            "mix samples must stay finite and bounded"
        );

        // Cockpit attenuation should lower external roar relative to external camera.
        let mut ext_mixer = FighterMixer::new(44_100, 2);
        let mut pit_mixer = FighterMixer::new(44_100, 2);
        let base = AudioFrameInput {
            engine_running: true,
            rpm_frac: 0.95,
            afterburner: 1.0,
            ..AudioFrameInput::default()
        };
        ext_mixer.apply_frame(&base, 0.016);
        pit_mixer.apply_frame(
            &AudioFrameInput {
                in_cockpit: true,
                ..base
            },
            0.016,
        );
        let mut ext_buf = vec![0.0_f32; 8192];
        let mut pit_buf = vec![0.0_f32; 8192];
        ext_mixer.mix(&mut ext_buf);
        pit_mixer.mix(&mut pit_buf);
        assert!(
            rms(&pit_buf) < rms(&ext_buf),
            "cockpit canopy should attenuate external jet roar"
        );

        // Pausing should smoothly decay continuous loops to silence.
        ext_mixer.apply_frame(
            &AudioFrameInput {
                paused: true,
                ..base
            },
            0.016,
        );
        for _ in 0..8 {
            ext_mixer.mix(&mut ext_buf);
        }
        assert!(
            rms(&ext_buf) < 0.005,
            "paused mix should decay to near-silence, got {}",
            rms(&ext_buf)
        );
    }

    #[test]
    fn weapons_of_others_are_heard_and_stop() {
        let mut mixer = FighterMixer::new(44_100, 2);
        let mut hear = |others_launch, others_gun, seconds: usize| {
            let input = AudioFrameInput {
                in_cockpit: true,
                others_launch,
                others_gun,
                ..AudioFrameInput::default()
            };
            mixer.apply_frame(&input, 0.1);
            let mut block = vec![0.0; 88_200 * seconds];
            mixer.mix(&mut block);
            rms(&block)
        };
        let nothing = hear(0.0, 0.0, 1);
        assert!(hear(1.0, 0.0, 1) > nothing + 0.02);
        hear(0.0, 0.0, 2);
        assert!(hear(0.0, 1.0, 1) > nothing + 0.02);
        hear(0.0, 0.0, 1);
        assert!(hear(0.0, 0.0, 1) < nothing + 0.002);
    }

    #[test]
    fn a_radio_call_is_heard_over_a_burner_and_stops_when_cut_off() {
        let word = || SoundBuffer {
            sample_rate: 16_000,
            samples: (0..16_000)
                .map(|i| 0.35 * (i as f32 * std::f32::consts::TAU * 900.0 / 16_000.0).sin())
                .collect(),
            looping: false,
        };
        // Level of the tone alone, behind a jet that would drown it if loud.
        let level = |radio: f32, cut: bool| {
            let mut mixer = FighterMixer::new(44_100, 2);
            mixer.set_levels(AudioLevels {
                radio,
                ..AudioLevels::default()
            });
            let input = AudioFrameInput {
                in_cockpit: true,
                engine_running: true,
                rpm_frac: 1.0,
                afterburner: 1.0,
                cas_mps: 250.0,
                ..AudioFrameInput::default()
            };
            let mut block = vec![0.0; 44_100];
            mixer.apply_frame(&input, 0.5);
            mixer.mix(&mut block);
            mixer.speak(Some(word()), 1.0);
            if cut {
                mixer.mix(&mut vec![0.0; 2_000]);
                mixer.speak(None, 1.0);
            }
            mixer.mix(&mut block);
            let (mut re, mut im) = (0.0, 0.0);
            for (i, s) in block.iter().step_by(2).enumerate() {
                let a = i as f32 * std::f32::consts::TAU * 900.0 / 44_100.0;
                re += s * a.cos();
                im += s * a.sin();
            }
            (2.0 * re.hypot(im) / 22_050.0, rms(&block))
        };
        let (quiet, _) = level(0.0, false);
        let (tone, all) = level(1.0, false);
        assert!(tone > 8.0 * quiet, "{tone} {quiet}");
        // The voice carries at least half of the power that is heard.
        assert!(tone * tone / 2.0 > 0.5 * all * all, "{tone} {all}");
        assert!(level(1.0, true).0 < 0.1 * tone);
    }

    #[test]
    fn tones_follow_the_knobs_of_the_cockpit() {
        let hear = |input: AudioFrameInput| {
            let mut mixer = FighterMixer::new(44_100, 2);
            let mut block = vec![0.0; 44_100];
            mixer.apply_frame(&input, 0.5);
            mixer.mix(&mut block);
            rms(&block)
        };
        let still = AudioFrameInput {
            in_cockpit: true,
            engine_unheard: true,
            ..AudioFrameInput::default()
        };
        let quiet = hear(still);
        let growls = |seeker_down| {
            hear(AudioFrameInput {
                seeker_mode: SeekerAudioMode::Growl,
                seeker_down,
                ..still
            })
        };
        assert!(growls(0.0) > quiet + 0.01);
        assert!((growls(1.0) - quiet).abs() < 1e-4);
        assert!(growls(0.5) < growls(0.0));
        let warns = |warning_down| {
            hear(AudioFrameInput {
                warning_active: true,
                warning_down,
                ..still
            })
        };
        assert!(warns(0.0) > quiet + 0.01);
        assert!((warns(1.0) - quiet).abs() < 1e-4);
        assert!(
            hear(AudioFrameInput {
                beacon: 1.0,
                ..still
            }) > quiet + 0.01
        );
    }

    /// Level of the cockpit at idle on the ground with this much rumble.
    fn on_the_ground(wheels: f32, start: StartControls) -> f32 {
        let mut mixer = FighterMixer::new(44_100, 2);
        let mut block = vec![0.0; 44_100 * 2];
        for _ in 0..2 {
            let input = AudioFrameInput {
                in_cockpit: true,
                engine_running: true,
                rpm_frac: 0.62,
                wheels,
                start,
                ..AudioFrameInput::default()
            };
            mixer.apply_frame(&input, 1.0);
            mixer.mix(&mut block);
        }
        rms(&block)
    }

    #[test]
    fn taxiing_is_heard_over_an_idling_engine_and_its_systems() {
        let on = StartControls {
            core_rpm: 0.62,
            burning: true,
            avionics: true,
            hydraulics: 1.0,
            ..StartControls::default()
        };
        // What `tremor.rs` gives at 10 m/s.
        let taxi = (10.0_f32 / 75.0).powf(0.8);
        let (stands, rolls) = (on_the_ground(0.0, on), on_the_ground(taxi, on));
        assert!(rolls > 1.4 * stands);
        // The systems stay behind the engine.
        assert!(stands < 1.5 * on_the_ground(0.0, StartControls::default()));
    }

    #[test]
    fn a_switch_clicks_in_the_cockpit_only() {
        for kind in SwitchKind::ALL {
            let peak = |in_cockpit| {
                let mut mixer = FighterMixer::new(44_100, 2);
                let input = AudioFrameInput {
                    in_cockpit,
                    switch: Some(kind),
                    ..AudioFrameInput::default()
                };
                mixer.apply_frame(&input, 0.016);
                let mut block = vec![0.0; 8_820];
                mixer.mix(&mut block);
                block.iter().fold(0.0_f32, |m, s| m.max(s.abs()))
            };
            assert!(peak(true) > 0.05, "{kind:?}");
            assert!(peak(false) < 0.001, "{kind:?}");
        }
    }

    #[test]
    fn volume_sliders_scale_full_burner_output() {
        let render = |levels: AudioLevels| {
            let mut mixer = FighterMixer::new(44_100, 2);
            mixer.set_levels(levels);
            let input = AudioFrameInput {
                engine_running: true,
                rpm_frac: 1.0,
                afterburner: 1.0,
                cas_mps: 280.0,
                ..AudioFrameInput::default()
            };
            let mut warm = vec![0.0; 44_100];
            mixer.apply_frame(&input, 0.5);
            mixer.mix(&mut warm);
            let mut block = vec![0.0; 44_100];
            mixer.apply_frame(&input, 0.5);
            mixer.mix(&mut block);
            rms(&block)
        };
        let full = render(AudioLevels::default());
        let engine_off = render(AudioLevels {
            engine: 0.0,
            ..AudioLevels::default()
        });
        let engine_half = render(AudioLevels {
            engine: 0.25,
            ..AudioLevels::default()
        });
        let master_half = render(AudioLevels {
            master: 0.25,
            ..AudioLevels::default()
        });
        assert!(engine_off < 0.002, "engine_off={engine_off}");
        assert!(
            engine_half < 0.40 * full,
            "engine_half={engine_half} full={full}"
        );
        let master_ratio = master_half / full;
        assert!(
            (0.20..=0.30).contains(&master_ratio),
            "master_ratio={master_ratio} (master_half={master_half}, full={full})"
        );
    }
}
