# Sortie

A free, open-source modern jet combat flight simulator for Linux, written from scratch
in Rust. The goal is realistic supersonic/transonic flight, detailed modern tactical aircraft,
glass cockpits and HUDs, missiles and rotary cannons, and online dogfights,
with good-looking graphics at a steady 60 fps on very modest hardware: old Intel
integrated graphics, a Raspberry Pi 5, a Steam Deck on battery, or even a
software renderer.

## Status

**Early development. There is nothing to fly yet.**

The foundations milestone (M0) provides the Cargo workspace, a window with an
OpenGL 3.1 / GLES 3.0 context, an analytic sky, a profiler overlay, headless
screenshot and benchmark modes, and the design notes. The renderer core (M1) is
next. The full roadmap and acceptance criteria are in [`PLAN.md`](PLAN.md), and
measured performance is in [`docs/perf-log.md`](docs/perf-log.md).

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

`Esc` quits and `F3` toggles the profiler. `cargo run --release -p sortie-app --
--help` lists all options.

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
| `crates/sortie-core` | Shared basics: logging, frame statistics |
| `crates/sortie-gl` | The only crate that calls OpenGL |
| `crates/sortie-render` | Renderer |
| `crates/sortie-app` | The game binary |
| `data/` | Shaders and, later, game data |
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
