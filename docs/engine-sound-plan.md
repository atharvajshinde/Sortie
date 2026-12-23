# F-16C engine sound plan

How to make the F-16C sound like the real aircraft, from the cockpit, from the chase camera and from the
ground. It covers the engine and the airflow noise that masks it. Guns, missiles, the F-15C and the F/A-18C
come later.

Status: 2026-12-22. First pass of E2-E4 is in `crates/sortie-audio/src/jet.rs`, not yet approved by ear. E1 is partly
done (`--example render_engine`; recordings in the untracked `assets/raw/f16c/audio_refs`). E5 and E6 not started.

## 1. The target

- **On the ground, idling:** a clear fan and compressor whine from the front, a hot, rough hiss from behind.
- **Throttle up:** the whine climbs with the rotor, and the roar grows much faster than the pitch does.
- **Afterburner:** a light-off thump, then a deep, tearing roar with crackle.
- **Flyby:** almost nothing as the jet approaches, a slam as it passes, then a long falling rumble. Above
  Mach 1 there is silence, then a boom, then the roar.
- **Cockpit:** mostly rushing air and air conditioning, with the engine as a low rumble felt through the
  airframe. It is not the outside sound turned down.

## 2. Where we are

| # | Problem | Cause in the code |
|---|---------|-------------------|
| 1 | The engine sounds like a repeating machine | `synth.rs` makes one 2-second loop for the engine and one for the afterburner |
| 2 | Throttle changes sound like a tape speeding up | `engine.rs` changes the loop's playback rate, so roar and whine shift together. In reality they change separately |
| 3 | The whine is three fixed sine waves | 520, 1040 and 1560 Hz, not tied to any rotor or blade count |
| 4 | The afterburner has no real crackle | "Crackle" is white noise cubed, plus an 18 Hz wobble |
| 5 | The cockpit is the outside mix at 56% volume | One `ext_scale` factor, no filtering, no cabin sound |
| 6 | No Doppler, distance, direction or sound delay | `AudioFrameInput` carries no positions. `PLAN.md` M6 lists Doppler, but it is missing |
| 7 | A flameout cuts the engine off instead of winding it down | Gain goes to zero when `engine_running` is false, although the simulation still models the falling N2 |
| 8 | Other jets are silent | Only the player has an engine voice |

## 3. Main design choices

**A. Generate the engine live, and use real recordings to tune it.** Several sources run continuously in the
mixer, each driven by the simulation, so nothing repeats and every throttle position is covered.
*Rejected as the main method:* playing recorded loops. The flyby recordings we can use already contain Doppler,
distance and echo, and no usable recording found so far covers steady settings from idle to afterburner.

**B. Separate the source from its path to the ear.** The jet makes a sound; distance, direction, air, ground
and canopy then change it. One engine model therefore serves every camera and every other F-16.

**C. Use sound delay for Doppler.** Each jet writes its sound into a delay line, read back at the time the
sound now arriving was emitted. Doppler, the late arrival of a distant jet and the silence ahead of a
supersonic one all follow from this, with no special effects for each.

**D. The chase camera is an exception.** Its microphone rides with the jet: fixed delay, no Doppler. Strict
physics would make the engine vanish whenever a supersonic jet is seen from the front.

**E. No new crates.** Filters, delay lines and noise are small pieces of Rust. Recordings kept only for
tuning stay out of the repository.

## 4. The engine model

| Layer | What it is | Driven by |
|-------|------------|-----------|
| Fan and compressor tones | Blade-passing tones and harmonics, with slight drift | Fan speed and N2 |
| Buzz-saw | Many tones at multiples of shaft speed, heard from the front at high power | Fan speed |
| Core and turbine | Mid-band rough noise and a thin high whine | N2, temperature |
| Jet roar | Broadband noise; both peak frequency and level depend on exhaust speed and nozzle size | Thrust, nozzle, airspeed |
| Crackle | Random sharp pressure jumps with slower recovery, strongest behind the jet | Afterburner, high dry power |
| Afterburner | Light-off thump, extra low end, combustion roughness | Afterburner level and its changes |

The simulation provides N2, afterburner, nozzle, thrust and temperature. It has no fan speed (N1), so audio
will estimate one from N2 and mark it `estimated = true`. Sound constants go in an F-16C data file with sources.

**Path to the ear:** direction (whine forward, roar at an angle behind), distance loss, loss of high
frequencies in air, ground reflection, and a soft echo in mountains.

**Cockpit:** airflow noise that follows dynamic pressure, air-conditioning hiss, and low-frequency engine
rumble through the structure. Buffet at high angle of attack adds a shudder. An optional helmet filter sits on top.

## 5. Reference material

Licences below were read from the Freesound pages on 2026-12-22. Nothing has been downloaded or listened to.

| Recording | Licence | Use |
|-----------|---------|-----|
| [F16 fighter jet start up](https://freesound.org/s/322178), Belgian F-16, 60 s | CC0 | Idle and spool-up tones |
| [Fighter jet at night 09](https://freesound.org/people/Kyster/sounds/80518/), F-16 over Denmark, 5 min 24 s | CC BY 4.0 | Flyby shape, Doppler, distance |
| [Eurofighter Typhoon Flyby 001](https://freesound.org/people/TimoSchmied/sounds/640501/), 16 s | CC BY 4.0 | Close-pass character only; different aircraft |

Known gaps:

- **Engine type.** Ours is the F110-GE-129. Belgian and Danish F-16s flew with Pratt & Whitney F100 engines,
  which sound different at idle. These recordings can set the general character, not the exact F110 tones.
- **Afterburner.** We have no confirmed F110 afterburner recording. US military footage on DVIDS is the next
  place to look, checking the rights on each clip.
- **Numbers.** Fan blade count and rotor rpm were not in the search results. If no public source turns up,
  measure the tones from an F110 recording or mark them as estimates.
- **Papers to obtain.** Plotkin, Lee and Downing's F-16C in-flight noise directivity model, and NATO
  RTO-EN-HFM-111 chapter 5 on cockpit noise. Both downloads failed (404 and 403). A search summary of the NATO
  note gives 115-120 dB in fast low-level flight, and about 10 dB(A) more with air conditioning at maximum defog.

## 6. Stages

Each stage leaves the game working and better than before.

| Stage | Build | Done when |
|-------|-------|-----------|
| **E1. Listening bench** | A `sortie-tools` command that renders fixed scenarios to WAV with spectrograms and frequency-band levels; collect references; write `docs/reference-notes/engine-sound.md` | The current sound is rendered as the "before" set, and every target number has a source or an estimate mark |
| **E2. Dry engine** | Live tones, core noise and jet roar from idle to military power; correct wind-down | 60 s at fixed throttle has no audible repeat; a slow throttle sweep has no steps or clicks; you approve the clips |
| **E3. Afterburner** | Light-off, roar, crackle, shutdown | Crackle is measurable as a skewed pressure signal, not only louder noise; you approve the clips |
| **E4. Cockpit** | Cabin air, airflow, structure rumble, buffet, helmet option | At high speed airflow masks the engine; afterburner is still noticeable; warning tones stay clear |
| **E5. Outside world** | Positions, delay, Doppler, direction, air loss, ground reflection, stereo, sonic boom; voices for the nearest other F-16s | At 300 m and Mach 0.9 the closest-approach sound arrives about 0.9 s late; Doppler matches theory in tests; no clicks on camera changes |
| **E6. Final mix** | Loudness balance with guns, missiles and music; Potato settings; volume controls | No clipping in the loudest scenario; budget met; results in `docs/perf-log.md` |

E2 and E3 make the largest difference in the chase view, E4 in the cockpit. E5 makes flybys convincing.

## 7. Limits

- **CPU:** the whole mixer should stay under 5% of one Raspberry Pi 5 core, and under 3% with Potato settings
  (fewer harmonics, player voice plus one other). These are goals to test, not measurements.
- **Memory:** under 16 MB for delay lines.
- **Audio thread:** no allocation, file access or waiting inside the callback.
- **Simulation:** flight behaviour does not change. Audio only reads its state.

## 8. How we judge it

Tests can prove pitch, delay, level, loop-free output and CPU cost. Spectrograms can show how close we are to a
recording. Neither proves that it sounds real, so E2 to E5 each end with short before/after clips for the
project owner to approve, on headphones and on speakers.

## 9. Start-up and what is not included

The sounds of a start from cold exist since D-648 (`start_voice.rs`; `cargo run --release -p sortie-audio --example
render_start` writes one to a WAV file). They have been checked by measurement and spectrogram
(`media/ground/start-spectrogram.png`) and heard by nobody yet. The cold start itself is separate work.

Not included:

The F-15C and F/A-18C, and new weapon
sounds. The model is built so that another engine is mostly a new data file.
