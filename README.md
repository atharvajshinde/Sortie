<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/logo_dark.svg">
  <img src="docs/media/logo_light.svg" width="300" alt="Sortie" />
</picture>

**A free, open-source modern jet combat simulator for Linux, built to look good on slow computers.**

[![Rust: 2024 edition](https://img.shields.io/badge/Rust-2024%20edition-a3265e?style=flat-square)](Cargo.toml)
[![Graphics: OpenGL 3.1 or GLES 3.0](https://img.shields.io/badge/graphics-GL%203.1%20%7C%20GLES%203.0-4a5650?style=flat-square)](PLAN.md)
[![Flight model: 120 Hz](https://img.shields.io/badge/flight%20model-120%20Hz-4a5650?style=flat-square)](#proof)
[![Status: early development](https://img.shields.io/badge/status-early%20development-923e00?style=flat-square)](#where-it-stands)
[![Licence: MIT or Apache-2.0](https://img.shields.io/badge/licence-MIT%20or%20Apache--2.0-4a5650?style=flat-square)](#licence)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/hero_dark.jpg">
  <img src="docs/media/hero_light.jpg" width="820" alt="Four F-16Cs with afterburners lit, trailing smoke over the airbase and the mountains" />
</picture>

<sub>The opening airshow, drawn by the game. Every picture here is a screenshot on High unless it says otherwise.</sub>

[Install](#install) · [First flight](#first-flight) · [Controls](#controls) · [Proof](#proof) · [Roadmap](PLAN.md)

</div>

Fly an F-16C over 164 x 164 km of the real Sierra Nevada, built from US Geological Survey heights and satellite
pictures. The jet has a full flight model, fly-by-wire controls, a working 3D cockpit, a cannon and heat-seeking missiles.

Sortie is written from scratch in Rust. It targets 60 fps on old Intel graphics, a Raspberry Pi 5 or a Steam Deck. That
is the goal, and those machines have [not been measured yet](#frame-cost).

## Where it stands

| Works today | Not yet |
|---|---|
| **F-16C Block 50** with afterburner, stall protection and moving gear, flaps and nozzle | Finished models for the F-15C and F/A-18C: both fly, but their gear does not move yet |
| **Cockpit** with HUD, radar, stores and radar-warning displays | Multiplayer: not started |
| **Combat** against AI: 20 mm cannon, AIM-9 missiles, flares and battle damage. Mk 82 bombs and a range to drop them on | AIM-120C: it adds weight and drag, but cannot be fired |
| **Two missions** in Lua, a training flight and an intercept, plus free flight | A campaign, and more maps |
| **Hangar** with four loadouts and moving parts | Ready-made downloads: you build it yourself for now |
| **Input** from keyboard, mouse, gamepad or joystick, all rebindable | |

## Pictures

<table>
<tr>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/cockpit_dark.jpg">
  <img src="docs/media/cockpit_light.jpg" width="400" alt="View from the F-16C cockpit, with the HUD, radar and stores displays" />
</picture>
<br><sub>The F-16C cockpit. Its displays read live data from the simulation.</sub>
</td>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/afterburner_dark.jpg">
  <img src="docs/media/afterburner_light.jpg" width="400" alt="Two F-16Cs banking away with glowing exhaust nozzles" />
</picture>
<br><sub>Afterburner. It lights above 75% throttle.</sub>
</td>
</tr>
<tr>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/airbase_dark.jpg">
  <img src="docs/media/airbase_light.jpg" width="400" alt="Hangars, control tower and radar dome beside the runway" />
</picture>
<br><sub>Sierra Range airbase, with a 3 km runway.</sub>
</td>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/hangar_dark.jpg">
  <img src="docs/media/hangar_light.jpg" width="400" alt="The hangar loadout page, with the F-16C carrying missiles and drop tanks" />
</picture>
<br><sub>The hangar, where you choose what hangs under the wings.</sub>
</td>
</tr>
</table>

## One game, three quality levels

Sortie picks a level for your graphics chip, and you can change it in the settings. The sun, haze and colours stay the
same. Only the detail changes.

<table>
<tr>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/potato_dark.jpg">
  <img src="docs/media/potato_light.jpg" width="400" alt="An F-16C in the chase view on Potato, with simple round clouds" />
</picture>
<br><sub><b>Potato</b>: 45 draw calls, 117,482 triangles</sub>
</td>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/high_dark.jpg">
  <img src="docs/media/high_light.jpg" width="400" alt="The same view on High, with detailed clouds and sharper ground" />
</picture>
<br><sub><b>High</b>: 84 draw calls, 277,641 triangles</sub>
</td>
</tr>
</table>

Medium sits between them. The counts are for this view at 1280 x 720, measured on 22 December 2026.

## Install

You need a recent stable [Rust](https://rustup.rs), a C compiler and CMake. SDL2 is built for you.

Sortie opens with a song that it cannot include, and does not start without it. The first start says which one it is and
which folder your own copy goes in.

<details open>
<summary><b>Arch and derivatives</b></summary>

```sh
sudo pacman -S --needed base-devel rust cmake mesa libx11 libxext libxrandr \
    libxcursor libxi libxfixes libxss wayland wayland-protocols libxkbcommon \
    alsa-lib libpulse
```

</details>

<details>
<summary><b>Debian and Ubuntu</b></summary>

Install Rust through [rustup](https://rustup.rs), then:

```sh
sudo apt install build-essential cmake libegl1-mesa-dev libgl1-mesa-dev \
    libgles2-mesa-dev libx11-dev libxext-dev libxrandr-dev libxcursor-dev \
    libxi-dev libxfixes-dev libxss-dev libwayland-dev wayland-protocols \
    libxkbcommon-dev libdrm-dev libgbm-dev libudev-dev libdbus-1-dev \
    libasound2-dev libpulse-dev
```

</details>

Then get the game and start it:

```sh
git clone https://github.com/atharvajshinde/Sortie.git
cd Sortie
cargo run --release -p sortie-app
```

SDL only includes the display and sound systems whose development packages are installed. If there is no window or no
sound, check the list above and build again.

## First flight

1. Choose **Fly**, then **Training sortie**. You start on runway 34.
2. Hold `Shift` for full throttle. Above 75% the afterburner lights.
3. At 150 knots pull back with `S`. When you are climbing, press `G` to raise the gear.
4. Follow the diamond on the HUD north to the gate, then come back.
5. Press `G` to lower the gear, touch down below 160 knots and hold `K` to brake.

Press `H` in flight for key hints. `R` starts again in the air and `T` on the runway.

## Controls

| Key | Action | Key | Action |
|---|---|---|---|
| `W` `S` | Nose down, nose up | `Space` | Fire the cannon |
| `A` `D` | Roll left, right | `Enter` | Launch a missile, or drop a bomb in `CCIP` (`M`) |
| `Q` `E` | Rudder, and steering on the ground | `X` | Drop a flare |
| `Shift` `Ctrl` | Throttle up, down | `Tab` | Next target |
| `G` `B` `K` | Gear, airbrake, wheel brakes | `N` `M` | Master arm, weapon mode |
| `1` `2` `3` `4` | Cockpit, chase, flyby, padlock | `C` + mouse | Look around |
| Mouse | Fly to the white circle | Click | Fire the cannon |
| `L` | Auto look on, off | `Esc` | Pause |

You sit in the cockpit with a body of your own. In a fight the pilot's head turns to the threat; **Settings > Pilot**
sets what it turns to and how fast. Tap `C` to keep looking around with the mouse, and tap again to stop.

The jet flies to the circle you move with the mouse. While you look around, the keys fly it. **Settings > Pilot** has
the speed, a virtual stick instead of the circle, and a switch to turn mouse steering off.

Padlock keeps the camera on your target. `F2` shows every key and lets you change it.

<details>
<summary><b>Play your own music</b></summary>

Sortie ships no music, but it plays yours. Put WAV or MP3 files in this folder, then press `F4`:

- Linux: `~/.config/sortie/music`, or under `$XDG_CONFIG_HOME`
- Windows: `%APPDATA%\sortie\music`

In flight, `P` plays or pauses, and `,` and `.` change track. The player has volume, speed (50 to 150%), shuffle and
repeat. Music gets quieter while a warning or missile tone sounds. A track can be up to 20 minutes long and uses about
10 MB of memory per minute.

</details>

## Proof

### Does it fly like an F-16?

An automated test flies the simulated jet and compares it with published figures. Results from 22 December 2026, clean
jet at sea level unless noted:

| | Sortie | Target | Difference |
|---|---|---|---|
| Top speed | 408.8 m/s (Mach 1.20) | 408 m/s | +0.2% |
| Top speed at 12 km | 593.2 m/s (Mach 2.01) | 590 m/s | +0.5% |
| Climb rate | 260.9 m/s | 255 m/s | +2.3% |
| Stall speed | 66.8 m/s (130 knots) | 66 m/s | +1.2% |
| Take-off roll | 443 m | 520 m | -15% |
| Sustained turn | 13.4 degrees/s | 21 to 22 degrees/s | **about -38%** |

- The test allows 5% on speed, climb and stall, and 15% on take-off. The turn rate only has to be plausible, and it is
  clearly too low today.
- Sources and estimates are listed in [`hero-aircraft.md`](docs/reference-notes/hero-aircraft.md).

### Frame cost

Time to draw one frame at 1280 x 720. 60 fps allows 16.7 ms.

| View | Quality | Intel Iris Xe | No graphics chip (Mesa llvmpipe) |
|---|---|---|---|
| Chase scene | Potato | 1.86 ms | 40.0 ms |
| 16 jets in formation | Potato | 2.00 ms | 30.4 ms |
| Chase scene | High | 3.90 ms | 228 ms |
| 16 jets in formation | High | 7.67 ms | 267.5 ms |

- Iris Xe is graphics chip time only. llvmpipe is the whole frame, drawn by the processor.
- Measured on 22 December 2026, before the larger map and the detailed airbase were merged. On llvmpipe the map added
  about 5%, and the airbase about 17% in the runway view. Neither has been measured on a graphics chip.

> **Not measured yet:** Raspberry Pi, Steam Deck and older Intel graphics. Every measurement so far is in
> [`docs/perf-log.md`](docs/perf-log.md).

## Development

Tasks run with [`just`](https://github.com/casey/just). Linting also needs
[`cargo-deny`](https://github.com/EmbarkStudios/cargo-deny). Read [`CONTRIBUTING.md`](CONTRIBUTING.md) before sending
changes.

| Command | What it does |
|---|---|
| `just build` | Release build of every crate |
| `just test` | Runs the test suite |
| `just lint` | Formatting, `clippy` with warnings as errors, and dependency rules |
| `just shots` | Reference screenshots without a display or graphics chip, into `target/shots/` |
| `just bench` | Frame-cost benchmark |
| `python3 scripts/readme_media.py` | Takes the pictures on this page again, after `just build` |

<details>
<summary><b>Where everything is</b></summary>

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

</details>

| Read | For |
|---|---|
| [`PLAN.md`](PLAN.md) | Architecture, milestones and what counts as done |
| [`DESIGN.md`](DESIGN.md) | The rules behind the menus |
| [`docs/art-bible.md`](docs/art-bible.md) | How the world should look |
| [`docs/decisions.md`](docs/decisions.md) | Why things are the way they are |

## Credits

The map uses public-domain data from the US Geological Survey. The F-16C airframe is based on a CC0 model by `mgg8`, and
the lettering is [B612](https://github.com/polarsys/b612), a typeface made for cockpit displays. Every asset, author and
licence is in [`assets/CREDITS.md`](assets/CREDITS.md).

Sortie was inspired by Linux Air Combat but is a separate project. It shares no code, assets, file formats or network
protocol with it. See [`NOTICE`](NOTICE).

## Licence

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or the [MIT licence](LICENSE-MIT), at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in Sortie by you, as
defined in the Apache-2.0 licence, shall be dual licensed as above, without any additional terms or conditions.
