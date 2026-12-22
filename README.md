# Sortie

A free, open-source modern jet combat flight simulator for Linux, written from scratch
in Rust. The goal is realistic supersonic/transonic flight, detailed modern tactical aircraft,
glass cockpits and HUDs, missiles and rotary cannons, and online dogfights,
with good-looking graphics at a steady 60 fps on very modest hardware: old Intel
integrated graphics, a Raspberry Pi 5, a Steam Deck on battery, or even a
software renderer.

## Status

**Early development, but you can fly it.** What works today:

- An F-16C Block 50 with a 6-DOF flight model, fly-by-wire laws and an
  afterburning engine, checked against published performance by automated tests.
- The Sierra Range map with a detailed airbase, trees, clouds and haze.
- A 3D cockpit with HUD, radar, stores and RWR displays, plus chase, flyby,
  padlock and free cameras.
- The cannon, AIM-9 missiles, flares, battle damage and AI opponents.
- Four loadouts to choose in the hangar. The AIM-120C and Mk 82 add weight and drag but cannot be fired yet.
- Two Lua missions, a training flight and an intercept, plus free flight.
- Keyboard, mouse, gamepad and joystick input, all rebindable in the game.

The F-15C and F/A-18C have models but no flight data yet, so they cannot be flown.
Multiplayer has not been started. The roadmap and acceptance criteria are in
[`PLAN.md`](PLAN.md), and measured performance is in
[`docs/perf-log.md`](docs/perf-log.md).

## Building

You need a recent stable Rust toolchain (edition 2024), a C compiler and CMake.
SDL2 is built from source and linked statically, so a system SDL is not needed,
but SDL only enables the video and audio backends whose development headers are
installed.

Arch and derivatives:

```sh
sudo pacman -S --needed base-devel rust cmake mesa libx11 libxext libxrandr \
    libxcursor libxi libxfixes libxss wayland wayland-protocols libxkbcommon \
    alsa-lib libpulse
```

Debian and Ubuntu (install Rust through [rustup](https://rustup.rs)):

```sh
sudo apt install build-essential cmake libegl1-mesa-dev libgl1-mesa-dev \
    libgles2-mesa-dev libx11-dev libxext-dev libxrandr-dev libxcursor-dev \
    libxi-dev libxfixes-dev libxss-dev libwayland-dev wayland-protocols \
    libxkbcommon-dev libdrm-dev libgbm-dev libudev-dev libdbus-1-dev \
    libasound2-dev libpulse-dev
```

Then:

```sh
cargo run --release -p sortie-app
```

`Esc` opens the pause menu, `F2` the controls screen, `H` shows key hints and `F3`
toggles the profiler. `F4` opens the music player. `cargo run --release -p sortie-app -- --help` lists every
option and the default keys.

### Your own music

Sortie ships no music, but it can play yours. Put WAV or MP3 files in the
`music` folder next to the game's settings, then press `F4`:

- Windows: `%APPDATA%\sortie\music`
- Linux: `~/.config/sortie/music` (or under `$XDG_CONFIG_HOME`)

In flight, `P` plays or pauses, `,` and `.` change track. The player has volume,
speed (50 to 150%), shuffle and repeat, and it can start with the game. Music gets
quieter while a warning or missile tone sounds. Tracks can be up to 20 minutes
long and use about 10 MB of memory per minute.

If a file with "Macarena" in its name is in the folder, the main menu gets an item that
plays it, and the jet behind the menu dances along.

## Development

Tasks are run with [`just`](https://github.com/casey/just). Linting also needs
[`cargo-deny`](https://github.com/EmbarkStudios/cargo-deny).

| Command | Does |
|---------|------|
| `just build` | Release build of every crate |
| `just test` | Test suite |
| `just lint` | `rustfmt`, `clippy` with warnings as errors, dependency policy |
| `just shots` | Headless reference screenshots on Mesa llvmpipe, into `target/shots/` |
| `just bench` | Frame-cost benchmark |

See [`CONTRIBUTING.md`](CONTRIBUTING.md) before sending changes.

## Layout

| Path | Contents |
|------|----------|
| `crates/sortie-core` | Shared basics: logging, frame statistics, random numbers |
| `crates/sortie-sim` | Flight model, weapons, damage, sensors and AI, with no graphics |
| `crates/sortie-gl` | The only crate that calls OpenGL |
| `crates/sortie-render` | Renderer, HUD, cockpit displays and menus |
| `crates/sortie-terrain` | Terrain generation, baking and level of detail |
| `crates/sortie-assets` | Aircraft model loading |
| `crates/sortie-input` | Devices, bindings and calibration |
| `crates/sortie-audio` | Synthesised sound and the music player |
| `crates/sortie-script` | Lua missions |
| `crates/sortie-tools` | Baking, validation, screenshots and golden images |
| `crates/sortie-app` | The game binary |
| `data/` | Shaders, aircraft, terrain, fonts and missions |
| `docs/` | Decisions, art bible, performance log, reference notes |

## Independence

Sortie was inspired by Linux Air Combat but is a separate project. It shares no
code, assets, file formats or network protocol with it. See [`NOTICE`](NOTICE).

## Licence

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or the
[MIT licence](LICENSE-MIT), at your option. Asset attributions are in
[`assets/CREDITS.md`](assets/CREDITS.md).

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in Sortie by you, as defined in the Apache-2.0 licence, shall be
dual licensed as above, without any additional terms or conditions.
