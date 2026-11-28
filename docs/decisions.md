# Decisions log

One entry per architectural decision or dependency, newest last within each
section. Format: **ID: decision.** Reason. (Milestone)

## Scope and licensing

- **D-001: Sortie is independent of LAC.** No LAC formats, protocol, assets,
  code, data tables or text. LAC's source is reference reading only; notes are
  in `docs/reference-notes/` in our own words. (M0, PLAN §1)
- **D-002: Licence `MIT OR Apache-2.0`, copyright "The Sortie contributors".**
  Nothing is inherited from GPL code, so a permissive licence is our free
  choice; `deny.toml` rejects copyleft dependencies. `NOTICE` credits LAC and
  GL-117 as inspiration only. (M0)
- **D-003: Rust edition 2024, workspace resolver 3, stable toolchain.**
  Developed on rustc 1.100. No `rust-toolchain.toml`: distro Rust is used and
  no nightly features are needed. (M0)

## Workspace

- **D-010: Crates are created in the milestone that gives them real
  content.** M0 has `sortie-core`, `sortie-gl`, `sortie-render`, `sortie-app`.
  `sortie-sim`, `-terrain`, `-assets`, `-audio`, `-input`, `-net`, `-script`,
  `-ui` and `-tools` follow their milestones (PLAN §3 layout unchanged). Empty
  placeholder crates would violate the no-placeholder rule. (M0)
- **D-011: Lint policy in the workspace manifest.** `unsafe_code = deny`
  everywhere; only `sortie-gl` opts back in, with a crate-level safety model
  and `clippy::undocumented_unsafe_blocks = deny` so every `unsafe` block names
  its invariant. `clippy::unwrap_used`, `todo`, `unimplemented`, `dbg_macro`
  are denied. (M0)
- **D-012: Screenshot and benchmark modes live in the game binary for M0**
  (`--screenshot`, `--frames`, `--bench`). The golden-image harness and
  scripted flythrough benchmarks move to `sortie-tools` in M1/M2 when there is
  a scene to fly through. (M0)

## Rendering platform

- **D-020: `sortie-gl` depends on `sdl2` to construct contexts safely.**
  `Gl::from_sdl` checks the SDL context is current before loading entry
  points, so the app needs no `unsafe` and `sortie-gl` stays the only crate
  with `unsafe` (PLAN §3 rule). (M0)
- **D-021: Context fallback chain: desktop GL 3.1 → GL 3.2 core
  forward-compatible → GLES 3.0.** The 3.2 core step covers macOS and strict
  drivers. Drivers may return a newer context than requested (Mesa returns
  4.6 for a 3.1 request); that is fine because the shader dialect is chosen by
  API family, not by version. (M0)
- **D-022: Shader dialect headers are fixed: `#version 140` (desktop) and
  `#version 300 es` (GLES)**, whatever the context version, so every shader is
  compiled at the floor of the target range on every machine. No `layout`
  qualifiers; attribute and fragment-output locations are bound by name before
  linking. Sources containing `#version` are rejected. (M0)
- **D-023: Built-in engine shaders are embedded with `include_str!` from
  `data/shaders/`.** The binary always has a working renderer; data-pack
  shaders arrive with the asset system. (M0)
- **D-024: Colour pipeline: palettes authored in 8-bit sRGB, shading in linear
  light, sRGB encoding in the shader, plus a triangular ±1 LSB dither.** The
  default framebuffer's sRGB capability is unreliable across GL/GLES/EGL, so
  encoding is explicit; the dither removes 8-bit banding in sky gradients.
  (M0)
- **D-025: Every frame starts with a full colour+depth clear**, even when every
  pixel is redrawn, so tile-based GPUs (Pi V3D, Mali) skip reloading the
  previous frame. (M0)
- **D-026: GPU timer queries are disabled on software renderers and results
  over 1 s are discarded.** Mesa llvmpipe returns raw timestamps or never
  resolves `GL_TIME_ELAPSED` queries, and "GPU time" is not a separate
  quantity on a CPU rasteriser anyway. The profiler shows "n/a (software
  renderer)". (M0)
- **D-027: Benchmarks call `glFinish` every frame** and report the result as
  `frame_cost`: full serialised CPU+GPU cost per frame. Without it, deferred
  drivers (llvmpipe on an EGL pbuffer never flushes on swap) report only
  command submission. Conservative by design. (M0)
- **D-028: Headless runs use SDL's `offscreen` video driver (EGL pbuffer) with
  `LIBGL_ALWAYS_SOFTWARE=1`.** No X server or GPU needed, so `just shots` and
  `just bench` run in CI. Verified: hardware Iris Xe, llvmpipe GL and
  llvmpipe GLES produce the same image within 4/255 (mean 0.005). (M0)
- **D-029: Vsync prefers adaptive (late-swap tearing), then classic vsync.**
  On the dev machine's compositor neither X11 nor Wayland SDL backends
  throttle; this is environment behaviour, recorded in the perf log. (M0)
- **D-030: Overlay text uses an original 5×8 bitmap font** written as
  reviewable row strings in `font.rs`, rasterised to a 96×54 R8 atlas at
  start-up. No external font file or licence to track. (M0)
- **D-031: Render-side world convention is right-handed Y-up with heading 0
  along −Z.** The simulation uses local NED with FRD body axes
  (`docs/reference-notes/flight-dynamics.md` §1); conversion happens in one
  `frames` module when the sim exists (M3). (M0)

## Simulation

- **D-040: Sim frames, state and integrator follow
  `docs/reference-notes/flight-dynamics.md` §13**: local NED world, FRD body,
  f64 state, unit-quaternion attitude, semi-implicit Euler at 120 Hz with a
  documented step order, hybrid strip aerodynamics. (M0, implemented in M3)
- **D-041: Sustained-turn performance is a hard flight-validation gate only
  where published turn data exists.** None was found for the three proposed
  heroes. For them, turn rate and radius are reported by the flight-test
  runner and checked for plausibility against a reference derived from the
  validated drag polar, CL_max and power curve, marked `estimated = true`;
  they do not fail CI. PLAN §7.1 updated accordingly. (M0)

## Content

- **D-050: Proposed hero aircraft (awaiting owner confirmation, PLAN §6.4):
  P-51D Mustang (data quality A), Spitfire LF Mk IX with Merlin 66 (A),
  Bf 109 G-6 with DB 605A (B).** Best-documented fighter of each nation,
  contemporaries over north-west Europe in 1944, with distinct handling.
  Trade-off: all three are liquid-cooled V-12s; the Fw 190 A-8 (radial,
  quality B) is the recommended first type of the next batch, or a swap for
  the Bf 109 G-6 if engine variety matters more now. Full data and gaps:
  `docs/reference-notes/hero-aircraft.md`. (M0)

## Dependencies

Each crate added to the workspace, with its justification.

| Crate | Used by | Why |
|-------|---------|-----|
| `sdl2` 0.39 (`bundled`, `static-link`) | gl, app | Locked decision. Bundled and statically linked SDL 2.32 so builds need no system SDL and every player runs the same SDL; SDL itself is zlib-licensed. |
| `glow` 0.18 | gl | Locked decision. Thin GL/GLES function loader with no abstraction layer of its own. |
| `thiserror` 2 | all libs | Locked convention for library error types. |
| `tracing` 0.1 | all | Locked convention for logs. |
| `tracing-subscriber` 0.3 (`fmt`, `env-filter`, `ansi`) | core | Formats `tracing` output and reads `RUST_LOG`; default features trimmed. |
| `png` 0.18 | app | Writes screenshots for the visual-verification loop. Pure Rust, small; `image` would pull many unused codecs. |

Tools (not linked into the game): `cargo-deny` 0.22 for licence, advisory,
ban and source checks (`deny.toml`); `just` for task running.
