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
- **D-004: Modern-age jet combat pivot.** Sortie drops all WWII/propeller
  elements and targets modern-era tactical jet aviation (4th/4.5th-gen
  fighters, turbofan engines with afterburners, fly-by-wire flight controls,
  transonic/supersonic aerodynamics, glass cockpits/HUDs, rotary autocannons
  and guided missiles). Supersedes the WWII scope from M0. (M2)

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
- **D-013: `sortie-tools` created in M1 with `shots`, `golden` and
  `compare`.** Verification scenes (`sortie_render::scene::TestScene`) are
  pure functions of time and viewport size, rendered into a fixed-size
  offscreen `RenderTarget` from a hidden window, so captures do not depend on
  window size, desktop or profiler text. The game binary keeps
  `--screenshot`/`--bench` for live frames and gains `--scene`, `--time` and
  `--no-profiler`. Scripted flythrough benchmarks follow in M2. (M1)
- **D-014: The SDL window and context setup lives in `sortie-gl`**
  (`GlWindow`), shared by the game and the harness. SDL initialisation and the
  event pump stay with each binary. (M1)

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

- **D-032: Golden images are rendered on llvmpipe at 640×360, scene time
  2 s, and compared with a cross-driver tolerance**: a pixel is an outlier
  when any channel differs by more than 8/255; at most 0.5% outliers and a
  mean channel difference of at most 1.0. Measured in M1: llvmpipe GLES vs
  the llvmpipe GL goldens is bit-identical; Iris Xe (GL and GLES) differs by
  at most 58/255 on a few silhouette pixels (outliers < 0.001%, mean 0.004).
  The `cargo test` suite runs the comparison through both API paths. (M1)
- **D-033: Scene-colour fragment shaders share `data/shaders/common.frag`**
  (highlight roll-off, sRGB encode, triangular dither), prepended at compile
  time with `concat!`, so every pass encodes identically. No runtime
  `#include` mechanism until content shaders need one. (M1)
- **D-034: Camera-relative rendering from the first mesh.** Instances carry
  a camera-relative f32 position (`MeshInstance::position_rel_m`) and the
  view matrix has no translation (PLAN §4.2). View and projection matrices
  are written out explicitly (standard GL `-1..1` depth) rather than through
  glam's camera helpers, and are unit-tested. Near/far for pre-terrain scenes
  are 0.25 m / 20 km; the depth-precision plan for 15–50 km terrain is an M2
  decision. (M1)
- **D-035: Lit-mesh vertex format is 20 bytes**: position `3×f32`, normal
  `3×i8` normalised (+1 pad byte), linear albedo + baked AO `4×u8`
  normalised. Normals are renormalised per fragment, which also hides the
  GL 3.1 vs GLES 3.0 difference in signed-normalised conversion. (M1)
- **D-036: Lit shading model (Medium/High path)**: warm directional key from
  the palette's sun colour, hemisphere ambient (palette sky average × 1.3
  from above, sun-lit ground bounce × 0.55 from below) multiplied by baked AO,
  a weak normalised Blinn-Phong specular for semi-matte paint, and the same
  Beer-Lambert haze as the sky. Ambient scale was raised from 0.9 after the
  M1 screenshot critique: shaded olive paint crushed to near black, losing
  the cool shadow tone the art bible asks for. The Potato per-vertex variant
  arrives with the material system in M4. (M1)

## Simulation

- **D-040: Sim frames, state and integrator follow
  `docs/reference-notes/flight-dynamics.md` §13**: local NED world, FRD body,
  f64 state, unit-quaternion attitude, semi-implicit Euler at 120 Hz with a
  documented step order, hybrid strip aerodynamics. (M0, implemented in M3)
- **D-041: Sustained-turn performance is a hard flight-validation gate only
  where published turn data exists.** Where exact sustained-turn charts are not
  publicly tabulated for a specific weight/configuration, turn rate and radius
  are checked against the validated drag polar, CL_max and thrust curve and
  marked `estimated = true`. (M0, updated M2)
- **D-042: Modern turbofan propulsion and fly-by-wire control laws.** Replaces
  the M0 piston/propeller model (`propeller.md` replaced by
  `jet-propulsion.md`). Engines model dry military + afterburner thrust across
  altitude and Mach number with realistic spool lag and TSFC; modern fighters
  include a pitch G-command / roll-rate FBW system with AoA and G limiters plus
  a toggleable Direct Law mode. (M2, implemented in M3)

## Content

- **D-050 (superseded by D-051):** Original WWII hero shortlist retired under
  the modern-age pivot (D-004).
- **D-051: Modern hero aircraft roster: F-16C Fighting Falcon (Block 50,
  F110-GE-129), F-15C Eagle (2× F100-PW-220), and F/A-18C Hornet (2×
  F404-GE-400).** Diverse modern roles (agile lightweight FBW multirole,
  Mach 2.5 twin-engine air-superiority heavy, carrier-capable high-AoA
  multirole), backed by authoritative open NASA/USAF data (NASA TP-1538 for
  F-16, NASA HARV for F/A-18, USAF flight manuals for F-15C/F-16C). Full data
  in `docs/reference-notes/hero-aircraft.md`. (M2)
- **D-052: Source verified CC0/CC-BY 3D models + aggressive `meshopt`/Blender
  optimisation pipeline (no procedural jet meshes in Rust).** Hand-coded
  procedural aircraft meshes look blocky compared to artist-made models. All
  aircraft and 3D world assets (starting with F-16C, then F-15C, F/A-18C and
  modern airfield props/hangars) are sourced from open CC0 or CC-BY `.glb`/
  `.gltf` models (strictly compatible with `MIT OR Apache-2.0`; no GPL, no
  NC/ND, no copyrighted rips; fall back to another verified source if blocked
  by login/CAPTCHA/licensing), logged with exact source URL, author and licence
  in `assets/CREDITS.md`. Engineering effort goes into `sortie-tools bake`
  (`meshopt` + headless Blender preprocessing): normalise real-world metre
  scale, canonical glTF `+Z` forward / `+Y` up orientation (mapped to world
  `-Z` forward in the renderer) and CG origin; strip unused vertex attributes;
  run vertex-cache, overdraw and vertex-fetch optimisation; generate LOD0
  (~25–40 k tris), LOD1 (~8 k), LOD2 (~2 k) and LOD3 (~400) preserving
  silhouettes and UV seams; consolidate materials (≤ 4 draw calls/aircraft on
  Potato) and downscale/pack textures (1024² Potato / 2048² High) to hold the
  16-aircraft Potato budget (≤ 150 draws, ≤ 150 k tris, ≤ 128 MB textures);
  preserve or cleanly split animated sub-nodes/pivots and attach afterburner,
  contrail and hardpoint empties. Each aircraft splits into two outputs:
  `external.glb` (LOD0–LOD3 with heavy interior geometry stripped to a cheap
  proxy tub + pilot silhouette behind tinted glass) and `cockpit.glb`
  (first-person only: 30–60 k tris, ≤ 6 draw calls, 2048² High / 1024² Potato,
  detailed glare shield, canopy frame, ejection seat and side consoles,
  separated `stick`/`throttle`/`pedals`/`canopy` pivots, clean UV-mapped
  `hud_combiner`/`mfd_L`/`mfd_R`/`rwr`/`ded` display quads and
  `eye_point_cockpit` empty for M5 live glass-cockpit rendering). (M2,
  implemented in M4)
- **D-053: `sortie-assets` runtime `.glb` loader with zero new dependencies.**
  Loads baked multi-LOD external aircraft bundles (`lod0..lod3`, decoding
  embedded PNGs once on `lod0` via `png` 0.18 and sharing GPU textures across
  all LODs and instances) and `cockpit_<tier>.glb`, extracting §6.2 empties and
  3D display quads (`hud_combiner`, `mfd_L`, `mfd_R`, `rwr`, `ded`) under
  `#![forbid(unsafe_code)]`. `LOD2`/`LOD3` merge rest-pose nodes by material
  into 1 draw call per distant aircraft on upload. (M4)

- **D-100: The F-16C cockpit is modelled by script, not sourced.** A search of
  Sketchfab and the Objaverse mirror found no usable base: the CC-BY F-16
  models with an interior need a login, and the photogrammetry cockpit is
  non-commercial. `tools/blender/cockpit_f16c.py` builds an original model.
  The F-15C and F/A-18C followed in D-440. (M5)
- **D-101: Layout from public F-16 references, sizes estimated.** RWR upper
  left, up-front controls and DED under the HUD, a 4 x 4 inch class MFD each
  side of the centre pedestal, flight dials on the pedestal, engine dials on
  the right, side stick right, throttle left. Panel positions and sizes in the
  script are estimates, not taken from drawings. (M5)
- **D-102: Cockpit limits per tier.** High 120,000 triangles and 2048² textures,
  Potato 35,000 and 1024². The limit is on materials (6), not draw calls,
  because every needle and lever is its own node and so its own draw. (M5)
- **D-103: The cockpit has its own render pass and depth range.** Panels and
  canopy come closer than the world's 0.25 m near plane. The cockpit is drawn
  with a 0.06 m near plane, squeezed in front of the world's depth. (M5)
- **D-104: Tangents come from screen-space derivatives.** The vertex stays at 24
  bytes, and models without a normal map cost nothing extra. (M5)
- **D-105: One sun shadow map covers only the cockpit.** 2048² on High, 1024² on
  Medium, none on Potato, where the baked sky light is multiplied into the
  colour texture instead. (M5)
- **D-106: Displays are vector strokes drawn on the CPU, one surface a frame.**
  Every value comes from `HudState` or `AvionicsState`. Systems the simulator
  does not model (oil and hydraulic pressure, oxygen, EPU fuel, cabin
  altitude) show a parked needle with an OFF flag; their caution lamps stay
  dark. (M5)

## Networking

Design in `docs/reference-notes/network.md`.

- **D-060: Client/server, server-authoritative multiplayer.** Clients send
  inputs and requests only; the server simulates everything with headless
  `sortie-sim`. The dedicated server and an in-process listen server (2-player
  direct connect) share one code path. Lockstep and peer-to-peer are rejected:
  slowest-link latency, desync on cross-platform float drift, no referee for
  hits, and rollback cost on a Pi. (M0, implemented in M10)
- **D-061: Own UDP transport over `std::net`.** 1 200-byte payload cap (IPv6
  minimum MTU with margin), 13-byte header with 16-bit wrapping sequences and
  a 32-bit ack field, reliable-ordered `Control`/`Events` channels and
  unreliable `Snapshot`/`Input`/`Time` channels, fragmentation for reliable
  messages only. Hand-written bit-packed little-endian codec, not `serde`, for
  per-field bit widths. (M0, implemented in M10)
- **D-062: Stateless challenge-token handshake.** Salted session tag, requests
  padded so replies never amplify, 5 s timeout, disconnect sent 3 times.
  Protocol version, sim version and the content manifest hash must match or
  the connection is rejected with the reason; content is not downloaded over
  the game protocol in v1. (M0, implemented in M10)
- **D-063: Rates: server tick 120 Hz, snapshots 30 Hz (15 Hz on constrained
  links), client input packets 60 Hz carrying the last 8 ticks.** Inputs are
  quantised before local use; levers are sent as states and one-shot actions
  as counters, so loss cannot drop or double an action. (M0, implemented in
  M10)
- **D-064: Snapshots use per-entity delta coding against the client's acked
  baseline**, with integer predictive position deltas, quantisation of 1/64 m
  position, 12-bit smallest-three attitude (≈ 0.034°), 1/32 m/s velocity,
  separate high-precision owner records, and a priority accumulator with
  distance bands (30/10/3/1 Hz). Snapshots never fragment. (M0, implemented
  in M10)
- **D-065: The player's own aircraft is fully predicted and reconciled.** A
  state hash per snapshot detects mismatch; the client rewinds to the server
  state and re-simulates its stored inputs, smoothing the visual error with
  τ = 0.1 s. Cross-platform bit-exactness reduces corrections but is not
  required. (M0, implemented in M10)
- **D-066: Remote aircraft are interpolated ≈ 100 ms in the past** (adaptive
  70–250 ms, Hermite position from position and velocity, slerp attitude),
  with second-order extrapolation capped at 250 ms, fading to 1 s, then held
  with a "link lost" marker. No AI takeover of remote players. (M0,
  implemented in M10)
- **D-067: Hits are resolved only on the server, with lag compensation inside
  `sortie-sim`.** Each projectile carries the shooter's view lag, validated
  against the server's estimate and capped at 250 ms, and is collided against
  a 64-tick pose history. Lag offsets travel with the inputs, so session
  replays reproduce hits exactly. (M0, implemented in M10)
- **D-068: Clock synchronisation by 4 Hz ping/pong** with RFC 6298-style
  SRTT/RTTVAR, a min-RTT server-time estimate and slewed (not stepped)
  corrections. The client's prediction lead is held by a controller on
  server-reported input slack, with ±2 % tick-schedule dilation. (M0,
  implemented in M10)
- **D-069: Security posture: never trust client state.** Bounded,
  non-panicking decoders, size checks before parsing, per-address and
  per-client rate limits, `view_lag` clamping, no encryption in v1,
  keyed-hash challenge token and password proof (hash crate justified when
  added), local-only server administration. (M0, implemented in M10)
- **D-070: Network testing through a `Transport` trait** with in-memory and
  seeded, simulated-clock link-conditioner implementations (latency, jitter,
  bursty loss, reorder, duplication, bandwidth cap), server session tapes for
  deterministic replay, golden wire vectors, `proptest`, and `cargo-fuzz` in
  a nightly-only fuzz crate outside the workspace. (M0, implemented in M10)
- **D-071: The dedicated server is a `sortie-server` binary target of
  `sortie-net` behind a `server` feature**, linking `sortie-sim`,
  `sortie-terrain` and `sortie-script` but no SDL, GL or audio, so it runs on a
  headless Pi. PLAN §3 layout unchanged. (M0, implemented in M10)

## Terrain

- **D-080: Terrain is generated offline and committed as data.** The Vale
  generator (`sortie_terrain::generate`, run by `sortie-tools terrain`)
  writes `data/terrain/vale/` once; the game only loads files. Players on
  different versions therefore always share the same ground, and the
  generator can change without silently changing a shipped map. (M2)
- **D-081: The Vale map is 2049² heights at 20 m (40.96 km square)** stored
  as 16-bit PNG over −20…600 m (9.5 mm steps), with a 4096² land-use map
  (10 m texels, 4-bit class plus 4-bit field variant, 16 classes including
  water). 20 m matches the LOD chunking (`32·2^6 + 1`) and keeps every
  node's static vertex stream within the Potato budget. (M2)
- **D-082: Fields are laid out in farm blocks.** A 1.5 km Voronoi diagram
  of farms gives each block an orientation, elongation and field size;
  fields are a low-jitter Voronoi in the farm's stretched frame, so they
  come out as near-rectangular strips with consistent orientation inside a
  farm, as in enclosed European farmland. Farm boundaries carry thick,
  mostly continuous hedges; internal boundaries thinner, gappier ones.
  Villages string out along the roads (ribbon development). A uniform
  Voronoi was tried first and read as stained glass from altitude. (M2)
- **D-083: Hydraulic erosion is the droplet model described by Beyer
  (2015)**, implemented from the description, in grid-spacing units so the
  parameters do not depend on map scale. The river bed is cut back in after
  erosion so the water surface stays level. (M2)
- **D-084: Real-world open terrain data replaces procedural Voronoi for the
  shipped M2 theatre ("Sierra Range").** Procedural Voronoi fields looked too
  flat and basic for modern high-speed jet combat. `scripts/fetch_terrain.py`
  downloads 100% Public Domain U.S. Geological Survey 3DEP elevation (2049²,
  20 m spacing, 40.96 × 40.96 km over Owens Valley & Eastern Sierra Nevada, CA:
  Mt. Whitney 4,418 m to Owens Valley 1,123 m, UTM 11N EPSG:26911) and USGS The
  National Map `USGSImageryOnly` orthophotography (4096² `albedo.png`), bakes
  offline 2049² surface normals + 12-direction horizon AO (`normal_ao.png`) and
  derived land-use (`landuse.png`), flattens and paints a 3,000 m modern
  military runway (`Sierra Range AFB RWY 16/34`) on the valley floor, and packs
  4 Poly Haven CC0 photographic micro-detail maps (`aerial_rocks_02`,
  `aerial_grass_rock`, `sand_01`, `snow_02`) into `detail.png` for slope- and
  biome-blended shading in `terrain.frag`. Pre-baking offline also cuts terrain
  load time by ~10× while keeping Potato strictly inside budget. (M2)

## Controls, combat, scripting and audio (M5–M6)

- **D-120: Rebindable input system in `sortie-input` with SDL2 hot-plug and RON persistence.**
  Separates logical flight/combat actions (8 `AxisAction`s, 21 `ButtonAction`s) from raw keyboard, mouse, gamepad and joystick/HOTAS inputs. Applies bipolar/unipolar deadzone, saturation, exponential curve and axis invert calibration; persists user bindings to `$XDG_CONFIG_HOME/sortie/controls.ron` with an in-game `F2` rebind/calibration overlay (`rebind_ui.rs` + `ui_overlay.rs`). (M5)
- **D-121: Five-mode terrain-clamped camera rig (`Cockpit`, `Chase`, `Flyby`, `Padlock`, `FreeFly`).**
  `CameraBasis::look_at` and `clamp_above_terrain` guarantee the camera never clips beneath Sierra Range terrain (including chase midpoint clamping and dynamic flyby repositioning ahead of the aircraft). (M5)
- **D-122: Honest sensor and weapon physics in `sortie-sim`.**
  Radar (`scan_radar`, ±60° az / ±30° el / 35 km), AIM-9 IR seeker (`evaluate_seeker`), in-flight missile tracking (`step_missiles`), RWR (`player_rwr_threats`) and AI target/missile spotting all enforce terrain line-of-sight (`has_terrain_los`). AIM-9 launches track strictly what the IR seeker locked (no radar-id cheat fallback), passive IR missiles never trigger RWR launch warnings, and AI fighters fly the identical 6-DOF `step_aircraft` flight model via standard `ControlInputs`. (M5–M6)
- **D-123: M61A1 Vulcan cannon and AIM-9M Sidewinder models with cited specs and marked estimates.**
  M61A1 uses published USAF/GD parameters (511 rounds, 6,000 rpm, 102 g, 1,050 m/s, 2.3 mrad dispersion, 4:1 tracer belt) integrated via Heun RK2 with sub-tick emission, swept target-frame per-part OBB intersection (`f16c_hit_volumes`) and body-axis recoil impulse. AIM-9M uses published USAF figures (85.3 kg, 0.127 m diameter, ±40° gimbal, 35 G) with clearly marked estimated motor burn/thrust/drag/fuze parameters, 3D true proportional navigation (`N = 4.0`), swept CPA proximity fuze and deterministic IR flare seduction. (M6)
- **D-124: Batched 3D combat effects pass (`effects.rs` + `effects.{vert,frag}`).**
  Renders tracers, missile smoke trails (distance-interpolated every ~7.5 m along missile flight paths), flares, contrails, damage smoke/fire and layered explosions in at most 2 draw calls per frame (1 alpha-blended + 1 additive), 0 texture bytes, explosions prioritised ahead of old smoke puffs under Potato's particle cap (< 3,000 tris on Potato). (M6)
- **D-125: Sandboxed Lua 5.4 mission scripting via vendored `mlua` 0.12 (`sortie-script`).**
  Exposes only `TABLE | STRING | MATH | UTF8` stdlib modules (`os`, `io`, `package` blocked) to `data/missions/<id>/mission.{ron,lua}` scripts. Ships `01_training` and `02_intercept` with Start/Pause/Debrief menus, objective banner, and automated headless end-to-end win/lose tests on real Sierra Range terrain. (M6)
- **D-126: Procedural fighter audio in `sortie-audio` backed by `sdl2::audio` instead of `kira`.**
  Evaluated `kira 0.12` (pulls in `triple_buffer` under MPL-2.0, violating D-002 / `deny.toml`) and `kira 0.8` (pulls in `ringbuf 0.3.3` with RUSTSEC-2026-0293). Built a deterministic 44.1 kHz procedural DSP synthesiser (turbofan, afterburner, wind, 100 Hz M61A1 Vulcan, AIM-9 growl/lock tones, missile launch, flare pop, explosion, cockpit warning beep) with a smooth-interpolated stereo `FighterMixer` on `sdl2::audio` — zero new crates, zero `deny.toml` exceptions, and silent no-op fallback when no audio device exists. (M6)

## Graphics and UI (M5, graphics session)

- **D-150: Three faces in one signed-distance-field atlas.** The faces are now B612 (D-261); the method is unchanged.
  The 5 x 8 bitmap font looked like debug output and only scaled in whole steps. Roboto (SIL OFL 1.1) is
  plain and very legible on small screens; Roboto Mono keeps HUD digits from shifting. `sortie-tools bake-font`
  rasterises each glyph at 160 px per em, runs an exact Euclidean distance transform and samples it to 40 px
  per em with a 5 px range: 306 glyphs in a 1024 x 512 R8 texture (0.5 MB). The overlay shader spreads the
  edge over one screen pixel with `fwidth`, so text is sharp from 720p to 4K, and draws halos by lowering
  the threshold. The atlas and metrics are embedded like the engine shaders. No kerning (Roboto 3 keeps it
  in GPOS, which `ab_glyph` does not read); spacing is good enough for UI text without it.
- **D-151: Anti-aliased overlay lines in the same draw call.** Each overlay vertex carries a pixel distance
  across its stroke, so lines, circles and the HUD ladder get a one-pixel soft edge with no extra pass or
  MSAA. Rectangles and text share the batch, so the whole 2D layer stays one draw call.
- **D-152: superseded by the UI redesign (D-260).** It was one near-black theme with a blue accent.
- **D-153: Sun glare in the sky shader only; a cheap grade in the shared output.** Glare (a bright core a few
  degrees wide and six faint spikes) is added to sky pixels within 20 degrees of the sun, so terrain,
  aircraft and the canopy frame occlude it with no depth read, query or extra pass. The grade is +8%
  saturation in linear light and a polynomial S-curve (10% towards smoothstep) in display space; a first
  version with `pow()` per pixel cost 6 to 8% on llvmpipe and was replaced. Terrain gets a 1.18x key and a
  lower, bluer sky fill than the shared matte model (warm key, cool fill); aircraft and cockpit shaders are
  untouched. Measured cost on Potato llvmpipe: +0.1 to +1.0 ms (0.2 to 2%).
- **D-154: Airfield pavement drawn in the terrain shader, in runway space.** The macro albedo has 10 m
  texels, so up close the runway was a dark smear. The terrain shader now draws the first airfield's
  runway, shoulders, blast pads, taxiway, connectors and apron analytically from `AirfieldDesc` (centre,
  heading, length, width) with FAA-style markings: threshold bars, two-digit designators from the heading,
  aiming point, touchdown zone bars, dashed centreline, side stripes, yellow chevrons and taxi lines.
  Markings use an exact box filter over the pixel footprint, so they stay sharp up close and fade to
  their true average instead of shimmering. It fades out between 3 and 5 km, where the macro texture takes
  over. Taxiway and apron offsets are constants that must match `scripts/fetch_terrain.py`. Only one
  airfield is drawn (the only one that exists); designators use true heading, not magnetic heading.
- **D-155: Cheaper terrain shading pays for the new terrain detail.** The sky-cube water reflection was
  sampled for every terrain pixel; it now runs only where there is water, and the near detail layer is
  fetched only within 2.8 km (`textureGrad`, with gradients taken outside the branch). That saved more
  than the airfield, the anti-repetition (near layer rotated 36 degrees against the far one, its weight
  and the brightness varied by the far layer's spare channels) and the height and slope tint (grey-blue
  rock above 2,700 m, a warmer valley floor below 1,700 m, darker scree on steep slopes) cost. A third
  large-scale detail fetch was tried and dropped: +3 to +5 ms on llvmpipe. Net on Potato llvmpipe:
  terrain -4.2 ms, runway -4.3 ms, chase -7.9 ms (medians of three alternating runs against task 5).
- **D-156: Cumulus as lit puff billboards above the peaks; shadows from a baked map.** Clusters of 12 puffs
  are placed on a jittered 6.5 km grid (half the cells filled) over the map and 14 km beyond it. The base is
  350 m above the highest terrain (4,790 m MSL on Sierra), so no puff can cut into a mountain; a
  world-height fade gives flat bases. Each puff samples a 2 x 2 RGBA atlas (density plus its gradient,
  generated at load from value noise) and is lit as a sphere tilted by the gradient, so billows have their
  own sun and shade sides; undersides are darker and haze is the shared aerial perspective. All puffs go
  in one alpha-blended draw call, sorted back to front on the CPU, fading near the camera and at the draw
  distance. Potato draws 5 puffs per cluster to 32 km, Medium 8 to 45 km, High 12 to 60 km. Medium and
  High bake a 256² cloud-shadow map over the terrain (puffs projected along the sun, splatted, blurred;
  rebaked only when the sun moves) and the terrain shader multiplies its sunlight by it. The shadow
  lookup is a separate compiled terrain variant: as a uniform branch it cost about 4 ms on Potato
  llvmpipe, which apparently ran the fetch anyway. Clouds are static. Measured on Potato llvmpipe:
  +0.5 to +1.0 ms in flight scenes, 1 extra draw call, about 200 triangles, 0.3 MB texture.
- **D-157: Trees as batched crossed cards, only on wooded land use; a small modelled airbase.** GL 3.1
  has no vertex attribute divisor, so trees are batched rather than instanced: every tree within range is
  written into one static vertex buffer around a batch origin and rebuilt when the camera has moved 300 m.
  Trees stand on a fixed jittered 14 m grid (70% filled) wherever land use is conifer, broadleaf, orchard
  or hedgerow and the ground is gentler than 0.9 rise over run, so a tree never moves between batches.
  Each is two crossed alpha-tested cards (three within 350 m on Medium and High) from a generated 128 x 128
  silhouette atlas; beyond range the forest is the macro texture. Potato: 1.5 km, at most 2,500 trees
  (10k triangles); Medium 2.5 km and 9,000; High 3.5 km and 22,000. The airbase east of the apron (four
  hardened shelters, two hangars, a tower, six support buildings, three fuel tanks, about 1k triangles)
  is generated in runway space from `AirfieldDesc` and casts sun-projected ground shadows (convex hull of
  each footprint and its copy moved along the sunlight). Scenery costs 3 draw calls. The layer keeps a
  copy of the heightfield (8 MB) and a one-bit woodland mask (2 MB) to re-place trees.
- **D-158: Shorter Potato terrain range from a corrected crack-safety rule.** A node can reach one
  diagonal past its range, which must stay before the next level starts morphing: range >= diagonal /
  morph-start ratio. The settings used diagonal / (1 - ratio), the same only at 0.5. Potato now starts
  morphing at 62% of each band (was 50%), which shortens its finest range by about 20% and removes about
  20k terrain triangles from every scene with no visible change; `LodRanges::validate` still passes.
- **D-159: One final image pass: FXAA on Medium and High, dynamic resolution on Potato.** On Medium and
  High the 3D scene is drawn offscreen and a luma-edge FXAA pass writes it to the window. On Potato the
  scene goes straight to the window until frames run long. Then a controller lowers the 3D resolution
  in 0.05 steps, down to 0.6. It goes down quickly over 18 ms and up slowly under 12.5 ms of GPU time.
  Without timer queries it uses the frame interval, probing upward every 4 s while frames are on time.
  The reduced image is upscaled with a 5-tap sharpen, clamped to the neighbourhood so it cannot add
  halos. The HUD and menus are always drawn afterwards at full resolution. `--frames` runs pin the
  scale to 1 so benchmarks and goldens repeat; `--render-scale` overrides it.
- **D-160: Terrain macro colour block-compressed on hardware, plain on software renderers.** BC3 on desktop
  GL (S3TC with sRGB) and ETC2 RGBA8 with EAC alpha on GLES. Both use 1 byte per texel, a quarter of
  RGBA8. Our own encoders in `texcomp.rs` run at load with a CPU-built, linear-light mip chain. There
  is no new dependency and no cache. Encoding takes 0.1 to 2 s on a 16-thread CPU, the slowest being ETC2 at
  4096², which only GLES High would use. Only the macro colour is
  compressed. The surface texture holds normals and horizon AO, and the detail texture holds four
  masks; block artefacts in those would show as lighting faults. llvmpipe decodes S3TC per fetch, which
  measured 15 to 35% slower, so software renderers keep RGBA8. `SORTIE_TEXTURE_COMPRESSION=0|1`
  overrides the choice.
- **D-161: High-tier aircraft sun shadow from a silhouette mask.** The nearest aircraft below 600 m AGL
  is drawn from the sun into a 256² mask, using LOD 1 so the gear and control surfaces match. A third
  terrain program variant projects each ground point along the sun into the mask. The blur widens by
  the sun's angular radius (0.00465 rad) times the distance behind the aircraft, and the shadow fades
  out between 150 and 700 m, where a fighter's umbra ends. It costs one extra draw of the aircraft and
  five mask fetches per terrain pixel near the aircraft. Points on the sunward side are skipped, so
  ridges above the jet stay lit. Only one aircraft casts; Potato keeps its blob decal, and Medium has
  none.
- **D-162: No bloom.** The scene target is display-encoded RGBA8. A bright pass therefore catches white
  cloud tops, runway paint and snow as much as real light sources, and reads as haze. A float target
  needs `EXT_color_buffer_float`, which is outside the GLES 3.0 subset. The sun glow is already in the
  sky shader (D-153) and the afterburner is emissive, so bloom would add cost and mostly glow.
- **D-163: External cameras hold the jet's framing.** The chase camera smooths its offset from the jet, not its
  world position, so the distance no longer grows with airspeed (at 215 m/s the old lag doubled it). The
  flyby camera zooms to keep the jet a constant size through the pass. The free camera starts beside the
  jet, looking at it. Padlock falls back to the nearest live bandit within 10 km. Flyby and free views
  hide the flight symbology, which only makes sense when looking along the nose.
- **D-164: High ray-marches its clouds.** One full-screen pass marches the cloud layer through a map of cloud
  tops (built from the same puff layout the other tiers draw, so clouds sit in the same places) carved by a
  96³ tiling noise volume, with a short second march to the sun for self-shadowing. The map also stores the
  distance to the nearest cloud, so rays jump over clear air. 3D textures are core in GL 3.1 and GLES 3.0.
  Potato and Medium keep billboards; the pass costs far too much for them.
- **D-165: High has one sun map over the terrain.** Mountain shadows (one linear sweep of the height field away
  from the sun) and cloud shadows are baked together at one texel per height sample, once per sun position.
- **D-166: The High jet has its own shadow and a procedural skin.** The source atlas is mostly flat colour, so
  the shader lays out panel seams, fasteners, tone and grime in metres on the airframe. The layout is
  decorative, not a copy of the real F-16 panel plan. Atlas rectangles pick out the canopy and exhaust.
- **D-167: The starting tier follows the GPU.** Software renderers get Potato, known discrete cards High,
  everything else Medium; `--tier` overrides. Before, a fast GPU started on Medium and never showed High.
- **D-168: The sun moved to azimuth 76°, elevation 30°.** At 118° it stood behind the usual course to the
  mountains and lit everything flat. The High tier also gets clearer air, a horizon without a seam and a
  contrast and colour grade in the post pass.
- **D-169: A player for the user's own music; none is shipped.** `F4` opens it, and it reads WAV and MP3 files
  from `<config>/sortie/music`. Commercial songs cannot meet the asset rule (CC0, CC-BY or original), so
  tracks stay outside the repository; `.gitignore` also skips audio files in its root. Tracks are decoded
  whole on a worker thread, which keeps file access out of the audio callback at about 10 MB per minute,
  with a 20 minute limit. Speed is plain resampling, so pitch follows it. Ogg Vorbis is left out because
  `lewton` needs the BSD-3-Clause `ogg` crate, which `deny.toml` does not allow. WAV samples are converted
  in Rust: `sdl2` 0.39 declares `SDL_AudioCVT` as packed, which is wrong for MSVC and crashes there.
- **D-173: The afterburner is a ray-marched volume drawn after the sky.** It writes no depth, so drawn before the
  sky it was painted over wherever sky lay behind it. One bounding cylinder per engine, 6, 14 or 28 steps on
  Potato, Medium and High. Shock-cell spacing, length and colours are artistic, not measured.
- **D-171: The F-16C exterior is built by script from a CC0 model.** `tools/blender/f16c_external.py` takes the
  airframe skin from mgg8's model and adds gear, bays, nozzle, pilot, missiles and all texturing. The model's
  wheelbase is 3.99 m; the simulation's was 5.0 m until D-180.
- **D-172: Hinged aircraft use a matrix palette.** A model with the empty `rig_hinged` has every moving node's
  origin on its hinge and its local +X along it; `<node>_alt` holds the other pose. All parts are one draw, plus one
  for blended glass, animated at every LOD (`rig.rs`). The bone index uses the vertex's padding byte.
  The F-16C no longer uses the procedural skin of D-166; the F-15C and F/A-18C still do.
- **D-175: `bake` reads per-part LOD targets** from the mesh extra `lod_tris`; zero drops the part at that LOD.
- **D-177: The F-16C's far models are built by the script, not by `bake`.** `bake` simplified across texture seams,
  which smeared the paint. `f16c_external.py` now writes `<master>_lod1..3.glb`, and `bake` uses such files when they
  sit beside the master. Every simplified face takes its texture from one chart of the original. LOD2 has a whole fin
  and nozzle, LOD3 whole shells and a dark solid canopy, so rudder and petals stop moving there (beyond 500 m).
- **D-178: Far models are tested against the full one.** `jet-views --check-lods` compares outline and colour from five
  sides on llvmpipe; `tests/far_models.rs` runs it on Potato and High. The models before D-177 fail it.
- **D-179: Aircraft lights are one additive draw for all jets** (`jet_lights.rs`), placed by the model's empties.
  Wingtip and tail lights follow the usual sectors (110 degrees a side, 140 aft), the beacon flashes every 1.2 s, the
  landing light needs the gear down. Colours, sizes and flash timing are artistic. They do not light the ground.
- **D-180: The F-16C's simulated wheelbase is 4.0 m** (13.17 ft, aerospaceweb.org/aircraft/fighter/f16), as on the
  model. It was 5.0 m without a source, so the nose wheel was drawn 1.02 m aft of its contact point.
- **D-181: Hinged aircraft get more light from below** than the shared ambient gives, on every tier, because the belly
  read as black over sunlit ground. The amount is judged by eye.
- **D-176: The canopy (`O`) and tailhook (`J`) have keys.** The simulation had both but no way to use them.
- **D-290: Stores bolt onto the F-16C at its `hardpoint_*` empties; the aircraft model is not changed.** Loadouts, masses
  and drag areas are in `data/aircraft/f16c/stores.ron`; the models come from `tools/blender/stores.py`. A loadout is one
  skinned mesh with a bone per store, so it costs one draw call. Uneven loads do not roll the jet: there is no roll trim.
- **D-291: The AIM-120C and Mk 82 are carried but cannot be released yet**, and the menu says so. `docs/weapons-plan.md`
  has the status. `sortie-tools` now depends on `sortie-sim` to read the loadouts.
- **D-292: The airbase is one procedural mesh with finishes drawn by the shader, and the runway is still painted by
  `terrain.frag`.** No textures or model files are added. `airbase.rs` holds the layout; the spare byte of each normal
  picks a finish (ribbed metal, concrete panels, windows, fence, lamps) that `scenery.frag` draws in metres and averages
  over the pixel. Roads, pads, parking stands and pavement wear are painted by `terrain.frag`, so positions there and in
  `airbase.rs` must agree. Lamps are camera-facing quads kept about a pixel wide; the glide-slope lamps turn from red to
  white at their own angle for a 3 degree approach. The four parked F-16Cs are drawn like any other aircraft but are
  scenery only: like the buildings, they cannot be hit or collided with. Their lights are off.
- **D-293: The loadout is chosen on the hangar's Loadout page** and saved with the settings, instead of on the old start
  menu. `--loadout` overrides it. Fixed-length runs (`--frames`) use the default, `dogfight`, so screenshots do not
  depend on the player's choice.

## UI redesign

- **D-260: "Chart and kneeboard" interface, described in `DESIGN.md`.** Printed cards, ink text and one magenta
  accent replace the dark panels. Layout is still a pure function shared by drawing and mouse hit-testing.
- **D-261: B612 replaces Roboto.** It was drawn for cockpit screens and is under SIL OFL 1.1. Atlas size stays
  1024 x 512; `²` was added.
- **D-262: Menus are a stack of pages built from live state.** One function returns the rows of a page, and
  drawing, input and tests all use it. It replaces three separate state machines (start menu, music, controls).
- **D-263: Settings in `settings.ron` and flights in `logbook.ron`, beside `controls.ron`.** Written to a
  temporary file and renamed. A damaged file is kept as `.bad` and defaults are used. Runs with `--frames`
  never write them and ignore saved graphics settings, so screenshots and benchmarks stay repeatable.
- **D-264: The main menu loads no map.** The jet stands on a drawing sheet; a map is loaded when a flight on it
  starts, and the previous one is freed first.
- **D-265: Maps are found by scanning `data/terrain/`.** `terrain.ron` may give a free-flight start and a sky,
  and `mission.ron` names its map in `theatre`.
- **D-266: Only the F-16C appears in the interface.** The other two aircraft are not finished. Their files stay.

## Physical sky (sky plan S0 and S1, 2026-12-22)

- **D-240: The sky table is one 2D slice.** The CPU blends two of 16 altitude slices and uploads 128 x 128 RGBA16F
  texels (128 KB) when the camera has climbed 5 m. The plan had a 3D table; this needs one fetch and no 3D texture.
- **D-241: The table also stores a haze colour**, radiance / (1 - transmittance). It has no step at the horizon, so one
  fetch gives the right haze at any distance, for ground and for mountains above the horizon.
- **D-242: Wavelengths are 640, 550 and 450 nm**, not the papers' 680, 550 and 440, which made dusk magenta.
- **D-243: One kind of air for every tier.** High no longer has clearer air than Potato (`clear_air` is gone).
- **D-244: The plain stays flat for 85 km around the camera**, then curves with the Earth. It suits the
  41 km map. On the planned 164 km map the plain lies about 490 m low at the opposite edge and 1,700 m low at the opposite
  corner (calculated), about 0.4 degrees: a possible gap to check when that map is merged.
- **D-245: The sky table owns texture unit 15.** Passes bind their own textures from unit 0 up.
- **D-246: Aircraft on Potato keep per-vertex haze with one density**, so `aircraft_potato.vert` is unchanged.

## Sierra 164 km map expansion (`sierra-164km`)

- **D-230: 163.84 km Sierra Range via optional `outer` terrain section and one nested quadtree.**
  The 40.96 km core (2049² heights @ 20 m, 4096² albedo @ 10 m, UTM 11N `376000..416960 E`, `4044000..4084960 N`)
  stays untouched at centre detail, surrounded by a 163.84 km outer map (2049² heights @ 80 m, 4096² albedo @ 40 m,
  `314560..478400 E`, `3982560..4146400 N`) configured under `TerrainDesc::outer: Option<OuterTerrainDesc>`
  (`#[serde(default)]`). Maps without `outer` (such as Vale) load and render identically. `LodTree` builds one
  9-level quadtree (levels 0..1 core only, levels 2..8 full map); lower tiers skip building and uploading finer
  levels (Potato starts at level 2: 5,461 nodes / 28.1 MB height VBO, matching the 41 km map).
- **D-231: Crack-free core/outer join via shared quantisation, surface easing, and `div_ceil(2)` border halving.**
  Core and outer height PNGs share `min_m = -10 m` and `max_m = 4440 m` (6.79 cm quantum) so every 4th core
  sample matches its outer sample bit-for-bit. Over the outer 640 m of the core, heights ease into the outer
  NW-SE triangulated surface, and all four core border lines are built from the 80 m outer samples by the same
  `div_ceil(2)` halving used in `node_heights`. Level 0 and Level 1 border vertices therefore have `h == morph_target`
  and agree with Level 2 outer triangles to `< 0.1 m` across all cameras, corners, and tiers.
- **D-232: Decoupled distant-plain `base_level_m`, unblended landuse classification, and CA/NV border colour match.**
  The outer 12 km rim blends to `base_level_m = 10 m` (strictly below the lowest interior basin at 20.4 m so
  `sky.frag` never renders sky below the horizon). Landuse classification keeps a separate `CLASSIFY_BASE_M = 1160 m`
  and uses the unblended raw DEM so outer-rim flattening never creates false lakes. Across the oblique CA/NV
  boundary in the NE outer quadrant, Nevada imagery is linear-light mean/std matched to California with a ±4 px
  feather. The core's outer 1 km of albedo, material alpha, and normals/AO blends smoothly to the outer maps.
- **D-233: Core/outer texture routing by node and quadrant, with dual-map fallback for levels 7–8.**
  With 32-cell chunks, the core aligns with node borders up to level 5 and quadrant borders at level 6, so draws
  split cleanly into core-only and outer-only batches (two texture binds per frame) for every node within 96 km
  (Potato) / 121 km (High). Only levels 7–8 straddle within a quadrant; a `#define DUAL_MAPS 1` shader variant
  (sampling gradients outside the branch) handles them at zero cost during normal in-map flight.
- **D-234: Far clip plane raised from 65 km to 240 km.** Covers the 231.7 km diagonal of the 163.84 km map so
  clear-air ridges at altitude are never clipped; depth precision near the camera is set by `NEAR_PLANE_M = 0.25 m`.
- **D-235: Cloud spatial grid and camera-centred 40.96 km cloud-shadow window.**
  `CloudField` indexes clusters by its 6.5 km generation grid so `CloudLayer::draw` and `bake_shadow` visit only
  nearby cells, keeping per-frame CPU cost flat despite ~8× more clusters over 163.84 km. Cloud shadows stay
  256² over a 40.96 km window snapped to a 4,096 m grid around the camera (preserving 160 m texel sharpness) and
  fade smoothly to full sun over the outer 10% of the window via `v_world_xz`.
- **D-236: Leaving-area HUD warning without invisible walls or objective hiding.**
  Within 8 km of (or beyond) the outer map edge, `with_leaving_area_banner` displays the true return heading to
  `(0, 0)` using the existing `UiBanner`, appending to active mission objectives rather than replacing them.
  Flying past the edge remains stable over the distant plain.
- **D-237: Alpine altitude gate on terrain snow weight and Potato `morph_start_ratio = 0.72`.**
  Gating `snow` in `terrain.frag` by `smoothstep(2550, 2850, h_m)` removes pale snow-specular rings where
  bilinear macro-alpha interpolation between forest (`1.0`) and scrub (`0.5`) crosses `0.784` at low elevation.
  Raising Potato `morph_start_ratio` from `0.62` to `0.72` keeps every scene (including 16-jet `aircraft-formation`)
  under the 150,000-triangle Potato limit while `LodRanges::validate` passes with 1.03× margin.
- **D-280: On High the sun map stays on the terrain core.** It holds mountain and cloud shadows at one texel per
  20 m height sample, so it is baked only when the sun moves. Medium keeps the camera-centred window of D-235.
  Outside the 41 km core, High therefore draws no cloud or mountain shadows on the ground.
- **D-281: The game prefers the data beside its own executable to `./data`.** A build started from another checkout
  used to read that checkout's files, which it may not understand.
- **D-282: Far-model colour limits raised from 10 to 11 (LOD2) and 17 to 18 (LOD3).** The physical sky lights the jet
  more strongly, which scales the differences: the quarter view went from 9.1 to 10.3 and from 15.9 to 17.2 with
  the same models.
- **D-283: Motion blur runs inside the final image pass, on Medium and High.** Each pixel's path since the last frame
  comes from the depth buffer and the two camera poses. The four nearest jets carry their own motion and the cockpit
  has none, so what the pilot follows stays sharp. Light keeps the shutter open for a quarter of each frame, Full for
  half; streaks stop at 6% of the picture's height. Low has none: it draws straight to the screen and has no budget
  for it. Fixed-length runs (`--frames`) leave it off unless asked, so reference pictures do not depend on speed.
- **D-284: The frame rate limit waits before the controls are read.** Waiting after drawing would add the wait to the
  control delay. Frames keep to a fixed grid and a long one is not made up for. Dynamic resolution ignores the time
  spent waiting and aims for the limit when that is below 60.
- **D-285: 3D resolution works on every quality, 40 to 100%.** Automatic still adapts on Low only (60% at the
  lowest). Menus and the HUD are always drawn at full resolution.
- **Known:** above 2,550 m the snow rings of D-237 remain as thin pale lines around some trees, because single
  10 m texels between forest and rock carry the alpha that means snow.

## Sense of speed (2026-12-22)

- **D-300: Moving things are drawn between the last two physics ticks** (`sortie-app/src/drawn.rs`), up to 8.3 ms in
  the past. Drawing the latest 120 Hz tick made some frames move 0 ticks and others 2. The simulation is unchanged.
- **D-301: Sagebrush and boulders on scrub and rock, in 160 m tiles.** Each tile has its own vertex buffer, stored in
  the order its objects appear with approach, so distant tiles draw a prefix. At most 3 tiles are built per frame.
  Range 450 m on Potato, 700 m on Medium, 900 m on High. They stand on the terrain mesh as drawn on that tier, are kept off the
  airfield, and like the trees cannot be hit. The Vale is only 0.05% scrub, so it gets almost none.
- **D-302: The view reacts to speed and G.** It widens by up to 8 degrees between 120 and 420 m/s, the chase camera
  falls back up to 4 m at 10 m/s² and the pilot's head sinks up to 4.5 cm. "Camera shake" (Settings, Interface) scales
  all of it; 0% is rigid. The cockpit moves with the head, so the HUD stays on the world.
- **D-303: Free flight starts about 400 m above ground at 250 m/s**, heading 326 on Sierra: over the runway, with the
  ground below 1,182 m for 30 km. The start was 1,128 m above ground, heading 302 towards the mountains.

- **D-304: The game opens with an airshow set to a song the player supplies.** Requested by the project owner. Four
  jets fly 64 beats (51 s at 75.2 BPM) over the home airfield at dusk. Poses, camera, smoke and flares are functions
  of the song position, so it follows pauses and speed changes; it is choreography, not simulation. The bank
  comes from the lift each path needs, so turns, barrel rolls and crossings look flown. "Airshow" in the hangar plays it again. The jet behind the menus no longer dances to the song (D-170, withdrawn at the owner's request). `--show-beat` draws one beat for screenshots.
- **D-305: Sortie does not start without that song.** Requested by the project owner. The recording cannot be shipped
  (D-169), so a page names it and its folder, and the game goes on once the file is there. Runs with `--frames`,
  `--bench` or `--show-beat` do not need it, so tests and CI work without it. Without a sound device the show runs
  silently, but the file is still needed.
- **D-306: The logo in the game is worked out from the README's SVG.** It is turned into pixels once per size and drawn
  with the overlay's rectangles, which needs no texture, shader or crate.

## Canopy glass (2026-12-22)

- **D-310: The canopy shows wear, an edge and the cockpit in it** (`cockpit_glass.rs`, `cockpit.frag`; Medium and High).
  Before, clear glass reflected a smooth sky onto a smooth sky and could not be seen. Scratches glint where they run
  across the direction to the sun, so together they ring it. Dust is soft because the eye is focused far away. Wear is a
  1024x1024 texture made at load. Strengths, including the reflection raised by 1.7, are set by eye, not measured.
- **D-311: The reflected cockpit is one picture taken from under the canopy, looking down**, 256x512, not a cube map.
  Reflected rays that meet the cockpit all go down, so one pass is enough. They are met at one level, 0.32 m below the
  eye, so the ghost is a little out of place for parts far above or below that. It is redrawn every 12 frames, or
  every 3 while the light moves over the panels.
- **Known:** Potato still has no canopy glass; its cockpit model has none. The F-15C and F/A-18C cockpit models have none
  on any quality.

## The pilot (2026-12-22)

- **D-320: The player has a body in the F-16C cockpit**, made by `tools/blender/pilot_f16c.py`: torso, legs, arms and
  gloved hands. The hands start from the MakeHuman base mesh (CC0). High has 34,930 triangles, Low 5,248. Eleven joints
  move it in the vertex shader (`pilot.vert`), at two joints for each vertex, in one draw. Hands follow the stick and
  throttle, and the left hand works the gear lever. Body sizes and colours are estimates.
- **D-321: The body has no head or helmet.** The helmet's shadow covered the airspeed, altitude and attitude dials when
  the sun was behind. Readable dials matter more.
- **D-322: The head looks by itself** (`pilot/attention.rs`): at missiles, bandits, warnings, turns, the runway and the
  instruments, each with its own switch. The player's own look always comes first. Default: in fights only.
- **D-323: The mouse moves the head by a distance, not a speed.** It used to go through the look axes as a rate, about
  0.8 degrees for 100 pixels at 60 fps and different at other frame rates. Now 100 pixels are 12 degrees at any frame
  rate, in free look only, with the pointer held in the window. A tap of `C` keeps free look on.
- **D-324: A steered head has weight.** It follows the mouse within 0.2 s without swinging past, gets stiff beyond 95
  degrees and leans up to 2.5 degrees into a turn. All amounts are set by eye, not measured.
- **D-325: Free look also works in padlock**, and letting go returns to the target. Padlock without a target looks like
  the cockpit, so a mouse that did nothing there looked like a fault.
- **D-326: Flights start in the cockpit**, no longer in the chase view.
- **D-327: The pilot's head seen from outside is cut from the jet's mesh when it loads**, by distance from the helmet's
  centre, and turns with the player's head. The baked jets stay as they are.
- **Known:** the F-15C and F/A-18C cockpits have no body. *(Fixed by D-443.)*

## Start-up

- **D-328: Sortie opens on black with a card** (`opening_card.rs`), before the airshow. The game, the
  opening's map and its first picture load behind it, so the airshow follows directly, without a loading card. It lasts at least 2.9 s (3.8 s since D-498) and any key or button skips it. Launches that go straight to
  a flight, a menu page, a test scene, a recording or a benchmark do not show it.

## Mouse steering (2026-12-22)

- **D-340: The mouse flies the jet to a circle in the sky** (`sim/aim.rs`, `app/steering.rs`), on by default. A virtual
  stick, or no steering, can be chosen under Settings, Pilot. Output is ordinary stick and pedal, so the flight computer
  keeps its limits. Turn rate is 1.1 per second times the error, roll rate 2.0 per second times the bank error, chosen
  by a sweep over 320 sets of gains: faster rolling rocked the wings by about 20 degrees at 140 m/s, now under 3.
- **D-341: Free look takes the mouse and the keys fly.** Asked for by the project owner. On release the circle starts
  at the nose, so nothing jumps. A held key takes its own axis; a stick or gamepad keeps the jet until the mouse moves.
- **D-342: The circle and the stick go back to the middle when the mouse rests** for 0.2 s, after the first version felt
  twitchy. It can be switched off. The jet and view follow the circle 0.14 s late. Speeds and delays are set by feel.
- **D-343: The chase view follows the circle and stays level;** its pitch ladder goes to where the nose is. In the
  cockpit the head turns a third of the way, or more if the circle would leave the view.
- **D-344: The F-16C flies on NASA TP-1538's own tables** (wind tunnel, low speed): lift, drag, pitch, roll and yaw
  over angle of attack from -20 to 90 degrees, the tail's strength at each angle, inertia, rates of the surfaces and
  the engine's spin. `tools/aero/f16c_tables.py` holds the copied numbers and writes the data file. The page numbers
  were read by eye from scans. Backwards flight, and all effects of Mach number, stay estimates.
- **D-345: The limiter looks ahead.** The airframe is neutral, and above 25 degrees the tail is too weak to bring the
  nose back. So the flight computer brakes on how fast the angle of attack grows. Full stick in any direction stays
  below 30 degrees in the tests, from 90, 140 and 250 m/s.
- **D-346: Normal law gets the jet out of a spin or deep stall by itself,** by rocking the tail in time with the nose.
  In the real F-16 the pilot does that with an override switch. A deep stall ends in seconds. A 15 to 25 second spin
  takes about 20 seconds and 2 km of height. In Direct law nothing helps the pilot.
- **D-347: The rudder pushed the nose away from the wind** when the jet slipped: the sign was wrong since M3, hidden by
  a fin twice as strong as the real one. Fixed, and the nose now follows the flight path in a roll.
- **D-348: Two published targets were wrong.** The stall target was 66 m/s without a source; NASA's lift gives 62.2 m/s
  at sea level and our test weight. The sustained turn of 21 to 22 deg/s at Mach 0.85 would need over 11 G; 9 G gives
  17.5. The model holds 15.7 deg/s, 8.1 G.
- **D-349: Full stick asks for less G in slow flight:** no more than about 1.3 times what the wing can give there. It
  used to mean 9 G at any speed, so on approach the jet swung between -6 and 26 degrees. The gains now fade with air
  pressure, and G settles in 1 to 2 seconds from 80 to 400 m/s.
- **D-350: The scripted test pilot looks ten seconds ahead for ridges,** because it now meets the Inyo Mountains on
  another path home.
- **D-351: Wind is a fixed function of place and time,** not a running filter: all jets, shells, flares and missiles
  meet the same gusts, and a replay repeats them. Light (4 m/s at the windsock) is the default; calm and strong
  (12 m/s) are on the Pilot page. Gust strength near the ground follows MIL-F-8785C; higher up it is estimated. Smooth
  noise in three sizes (600, 200, 60 m) stands in for its spectra. The AI and missions have the same wind.
- **D-352: Tyres bend before they slip.** Friction used to fade out at a standstill, so a jet with full brakes crept
  5 cm/s. Grip follows the load on each wheel. Stiffness is estimated.
- **D-353: Off the pavement** the wheels roll 4 times harder and keep 55 percent of their grip (estimated). Hard ground
  is the runway, taxiway, connectors and apron that the map draws, and the base behind the apron as a whole.
- **D-354: On the wheels the flight computer holds the wings level** and keeps the rudder out of the wind. Without it a
  side wind of 9 m/s tipped the jet over, and a keyboard cannot feel that coming. Direct law leaves it to the pilot.
- **D-355: A wingtip or the canopy on the ground is a crash.** A jet on its back used to count as flying.
- **D-356: Pilots tire under G as in NASA TP-1538:** 300 s to blackout at 5 G, 10 s at 9 G. Sight comes back within
  2 s of easing off, strength takes about 25 s at 1 G (estimated), so the second hard turn is shorter than the first.
  AI pilots tire too and ease off as they grey out.
- **D-357: Past 1.1 times the G limit the wings bend,** and at 1.5 times they last 2 s (estimated). The flight computer
  never goes there; direct law at high speed does.
- **D-358: The F/A-18C flies on published fits to NASA's HARV data** (Chakraborty, Seiler and Balas, AIAA 2009, tables
  7 and 8), with mass, inertia and actuators from NASA TM-107601. Below 10 degrees its pitching moment is an estimate:
  the fit asks for 7 degrees of tail to fly level, which does not suit a fast, clean jet.
- **D-359: The F-15C's aerodynamic curves are estimates.** Size, inertia and actuators follow the F-15-like aircraft of
  NASA CR-186019, but no coefficient tables were found that could be read. Thrust and drag against Mach number are
  estimates for both jets, set to meet their published speeds and climb. `tools/aero/twin_jets.py` writes both files.
- **D-360: Climb is now measured as energy gained.** The old test started at 62 degrees and mostly read that angle back.
  Measured properly, the F-16C climbed at 296 m/s against a published 255, so its thrust near Mach 0.8 came down.
- **D-361: One jet per flight.** *(Replaced by D-433.)* The jet chosen in the Hangar is also the one every AI pilot flies, because the renderer
  holds one aircraft model at a time. Loadouts are the same for all three.
- **D-362: The F-15C and F/A-18C models are not finished.** *(Replaced by D-437.)* The F-15C's gear is fixed down and the F/A-18C has none.
  Their wheels, pylons and nozzles are placed from the model's skin or published sizes, not from its rough markers.
  Until the models are replaced, the F-15C's wheels sink about 0.3 m into the ground.
- **D-363: The F-15C and F/A-18C do not spin like the F-16C.** They are stable, so full back stick in direct law departs
  past 28 degrees but does not lock into a flat spin. All three recover with hands off.

## Multiplayer (2026-12-22)

Design in `docs/reference-notes/network.md`. These are the places where the code differs from it, and why.

- **D-400: `sortie-net` holds protocol, server and client; `sortie-server` is its binary.** It links the simulation and
  the terrain, but no SDL, GL or sound. A player who hosts from the game runs the same server on a second thread and
  joins it over the loopback address, so there is one code path.
- **D-401: Snapshots carry whole records, without delta coding.** Another aircraft takes 35 bytes, the own one 170. Ten
  players and 22 AI pilots need 171 kbit/s for each player, inside the budget of the design. Baselines for every client
  and aircraft would be much more code for a saving nobody needs yet.
- **D-402: The server sends the exact state of the own aircraft, and the client compares it with limits** (5 cm,
  5 cm/s, 0.06 degrees) instead of a hash. A last-bit difference between two processors then costs nothing. Beyond the
  limits the client takes the server's state and flies the remembered commands again.
- **D-403: Shells are judged with the shooter's delay of the moment, not the one at firing.** The delay is how old the
  picture on the shooter's screen is, so this is where the shooter sees the target while the shell flies. The limit
  is 0.25 s. A test compares the hits at 0 to 0.25 s of delay.
- **D-404: Missiles and flares are not predicted.** They appear when the server's answer arrives, one round trip after
  the button. Missiles are not corrected for delay: they steer themselves.
- **D-405: Keys for the handshake come from the standard library's hash seeds**, which the operating system supplies.
  No crate was added. There is no password and no encryption yet.
- **D-406: One reliable channel each way, no fragmentation.** The longest message, a full score board, fits a packet.
- **D-407: Everybody starts in the air**, 1,800 m above the ground, away from enemies and facing the fight. Bombs,
  loadouts and runway starts are not part of online games yet.

## Gun and bombs (2026-12-22)

- **D-450: The gunsight flies the real round.** Lead and pipper use the round's own drag, gravity and muzzle
  (`sensors.rs`), where a rough formula missed by up to 18 m at 800 m and 54 m at 1,200 m. In 36 steady cases at 400 to
  1,200 m a perfectly aimed round now passes within 0.61 m. The mark shows where a round fired now goes: put it on the target.
- **D-451: The funnel is made of imagined rounds** fired all the time, so it bends with the turn and needs no radar lock.
  It is hidden while a turn reverses, when it folds back on itself.
- **D-452: Enemies use the same lead, but not the target's turn, and fire short bursts.** In the test they hit with about
  4% of rounds against a straight flyer, 2% in a gentle turn and 0.2% in a hard one. Wander and burst length are tuned by feel.
- **D-453: `Enter` drops a Mk 82 when `CCIP` is selected with `M`.** No new key. Bombs need master arm and wheels off the
  ground, and leave from their own rack positions with their weight and drag. This ends D-291 for the Mk 82.
- **D-454: Every map has a bombing range 6 to 9 km from its airbase**, on the flattest dry ground found at load, so no map
  file changes. Target strength and blast reach are estimates. It is drawn in the airbase's batch: no extra draw call.

## Dependencies

Each crate added to the workspace, with its justification.

| Crate | Used by | Why |
|-------|---------|-----|
| `sdl2` 0.39 (`bundled`, `static-link`) | gl, app, render (dev: `texcomp_check` example) | Locked decision. Bundled and statically linked SDL 2.32 so builds need no system SDL and every player runs the same SDL; SDL itself is zlib-licensed. |
| `glow` 0.18 | gl | Locked decision. Thin GL/GLES function loader with no abstraction layer of its own. |
| `thiserror` 2 | all libs | Locked convention for library error types. |
| `tracing` 0.1 | all | Locked convention for logs. |
| `tracing-subscriber` 0.3 (`fmt`, `env-filter`, `ansi`) | core | Formats `tracing` output and reads `RUST_LOG`; default features trimmed. |
| `png` 0.18 | render, terrain, assets | Reads and writes screenshots/goldens and decodes embedded PNG textures in baked `.glb` bundles. Pure Rust, small; `image` would pull many unused codecs. |
| `ureq` 3.6 (`rustls-no-provider`, `rustls-webpki-roots`) | fetch | Blocking HTTPS client for downloading packs (D-880): redirects and byte ranges, no async runtime. MIT OR Apache-2.0. |
| `rustls` 0.23 (`ring`, `std`, `tls12`) | fetch | TLS for `ureq` with the `ring` provider, which builds with a C compiler alone (the default `aws-lc-rs` wants CMake and NASM on Windows). Apache-2.0 OR ISC OR MIT. |
| `libc` 0.2 | fetch (Unix) | `statvfs`, for the free space before a download. Already in the tree. MIT OR Apache-2.0. |
| `nanomp3` 0.2 (`std` only) | audio | Decodes the user's MP3 files (D-169). Pure Rust without `unsafe`, MIT OR Apache-2.0, no dependencies beyond its own core crate; `symphonia` is MPL-2.0, which D-002 rules out. |
| `serde` 1 (`derive`) | terrain, sim, audio, tools | Locked decision (data files via `serde`). |
| `ron` 0.12 | terrain, sim, audio, tools | Locked decision for human-edited data files (`terrain.ron`, `aircraft.ron`, bake manifests). |
| `glam` 0.34 | render, sim, assets, app, tools | Locked decision. SIMD vector/matrix/quaternion maths for transforms; default features only. |
| `gltf` 1.4 (`utils`, `names`, `extras`) | assets, tools | Locked decision (PLAN §2). Parses glTF 2.0 `.glb` meshes, nodes, materials and embedded buffers without pulling in unused image decoders. |
| `meshopt` 0.7 | tools | Locked decision (PLAN §2, D-052). Vertex-cache, overdraw, vertex-fetch optimisation and seam-preserving LOD simplification (`meshoptimizer` bindings). |
| `mlua` 0.12 (`lua54`, `vendored`) | script | Locked decision (PLAN §2, D-125). Sandboxed Lua 5.4 mission runtime statically vendored with zero system Lua requirement. |
| `serde`, `ron` | app | Read and write `settings.ron` and `logbook.ron` (D-263). Already used by the other crates. |
| `ab_glyph` 0.2 | tools | Reads TrueType outlines and rasterises them for `bake-font` (D-150). Pure Rust, Apache-2.0, two small dependencies (`ab_glyph_rasterizer`, `ttf-parser`); not linked into the game. |
| `serde_json` 1 | tools | Emits and rewrites glTF 2.0 JSON chunks cleanly during `.glb` baking (`sortie-tools bake`). |

Tools (not linked into the game): `cargo-deny` 0.22 for licence, advisory,
ban and source checks (`deny.toml`); `just` for task running.

## Missions (2026-12-22)

- **D-410: Fourteen missions, six of them training.** Each training flight teaches one thing: handling, take-off and
  landing, gun, missiles, missile defence, bombs. The menu lists training first.
- **D-411: A script asks for new aircraft by group number** (`deploy = 2`) instead of describing them in Lua, so every
  aircraft of a mission stands in its `mission.ron` and a test can check that none starts inside a hill.
- **D-412: AI pilots have three levels of skill.** The level changes the wander of the aim, the pauses between shots and
  flares, and how hard they pull. The jet and its limits are the same for all. The values are estimates.
- **D-413: A friend without a patrol point stays near the player.** Before, a wingman circled where it had started.
- **D-414: Every mission is flown by the computer in the tests** (`sortie-script/tests/fights.rs`), with the AI pilot in
  the player's seat. Won out of 8 flights with different gusts: all six training flights but the landing one, which has
  its own test, 8; Pair 8; Ace 8; Depot 8; Convoy 5; Four against two 4; Hold the base 4; Vale sweep 3. This shows that they can be won,
  not how hard they are for a person: **nobody has flown them by hand yet.** The test itself flies each four times.

## Online play in the game (2026-12-22)

- **D-415: Online, everybody flies the F-16C with two AIM-9Ms.** *(Replaced by D-434.)* A world holds one kind of aircraft, and the server adds no
  stores. The player's own choice of jet comes back afterwards. Several kinds in one game need a specification for each
  aircraft in `CombatWorld`; that is later work.
- **D-416: Servers are found by asking the local network once a second.** There is no list of servers on the internet,
  because that needs a machine that somebody runs. Over the internet the address is typed, and the host has to let UDP
  port 47600 through the router.
- **D-417: Joining by address first asks the server what it plays.** The client needs the name of the map to prove that it
  has the same files. A map name from the network is used only if it is plain letters and such a folder exists.
- **D-418: The game does not stop behind a menu.** The stick is let go and the throttle stays. Chat is one line on the news
  card, so whoever writes still sees the sky.
- **D-419: A client that loads its map may be silent for 60 s.** Loading blocks the program, which is longer than the
  time-out of 6 s on a slow machine.

## Packaging (2026-12-22)

- **D-420: The programs look for their data in `../share/sortie`** after the folders of a checkout and an archive. One rule
  then serves the Arch package, the `.deb`, the AppImage and the Flatpak.
- **D-421: Release files are built on Ubuntu 22.04.** A program needs a C library as new as the one it was built with, so
  a file built on Arch today runs only on systems from 2026. Raspberry Pi OS (Debian 12) has 2.36 and Ubuntu 22.04 has 2.35.
- **D-422: The Flatpak packs the finished build** instead of compiling again. Flathub wants a build from source; that
  needs a list of every crate and is not done.
- **D-423: A tag makes a draft release.** A person looks at it and publishes it.
- **D-444: Windows gets one installer, made with Inno Setup** by `packaging/windows/package.ps1`. It installs for the
  current user, so it asks for no administrator rights, and removes everything except the player's settings. The C runtime
  is built into the programs, so nothing else has to be installed. The packaged game opens no console window; other
  builds keep theirs, because `--help` and `--bench` print there. The installer is not signed, so Windows warns about it.
- **D-445: Crate `winresource` (MIT), for building on Windows only.** It puts the icon and version into `sortie.exe`.
  `packaging/windows/sortie.ico` is drawn from the SVG icon.

## Campaign (2026-12-22)

- **D-424: The campaign is all the fights (nine then, ten since "Long range") in a fixed order with five jets.** A failed flight is flown again and a lost jet
  is not replaced, so every flight matters without a second set of rules. Missiles and fuel are not counted.
- **D-425: Leaving or restarting a flight costs nothing unless the jet is already lost.** Whoever restarts to save a jet
  only cheats themselves, and a crash of the program must not cost one.
- **D-426: `R` and `T` start a mission again.** Before, they put a new jet into an empty sky while the script went on.

## Films (2026-12-22)

- **D-427: A film holds the pilot's inputs for each tick, not pictures or positions.** The simulation repeats itself exactly,
  so the film flies the mission again and any camera can look at it. A test compares the end of both flights bit for bit.
  It takes 0.86 MB of memory per minute (120 bytes a tick); recording stops after 30 minutes.
- **D-428: Films are not saved to disk.** A film is only right for the same version of the program and its data. Saving
  needs a check for that, and a list to choose from.
- **D-429: Online games and the demos have no film**, because more than the inputs decides what happens in them.
- **D-430: `--keys` also works in flight**, with waits (`+90`) and held keys (`W*30`). It allows repeatable checks of whole
  flights without a display.

## Escort (2026-12-22)

- **D-431: Aircraft to protect fly straight to their goal at 165 m/s and do not defend themselves.** They are damaged jets
  in the story, so no new model is needed and the player knows what they will do. The computer pilot won the mission 8 of
  8 times and lost one of the two jets each time.

## When the game cannot go on (2026-12-22)

- **D-432: An error or a crash opens a system message window and writes `crash.txt`** beside the settings. Started from a
  desktop menu there is no terminal to read. The file holds the version, the system type, the reason and the call stack,
  and is never sent anywhere. Runs with `--frames` do neither, because nobody is there to close the window.

## Several kinds of jet in one flight (2026-12-23)

- **D-433: Every aircraft carries its own `Airframe`** (flight data, missile rail, hit volumes), shared by all of its kind.
  The renderer holds the player's jet and any others the flight needs, without their cockpits. In the missions the
  enemies now fly F-15Cs and F/A-18Cs. The ace keeps the player's kind, because the mission says so. Wingmen fly the
  player's kind.
- **D-434: Online, each player picks one of the three jets before joining**, and the AI pilots fly all three. Everybody
  still has two AIM-9Ms and no other stores. The kind is a number from a fixed list, sent with "ready" and on the score
  board. Protocol version 3; the hash of the game files covers all three jets.
- **D-435: The test flights of a mission now really differ.** The gusts alone changed nothing high up: the eight escort
  flights of D-431 were one flight eight times. Each try now also has its own seed, start speed and heading. Won out of
  16 with the new enemies: Escort 16, Pair 15, Four against two 13, Depot 12, Vale sweep 12, Hold the base 10,
  Convoy 9, and the Ace in the player's kind 11. `FLIGHTS=16` sets the number.
- **D-436: From the cockpit, Potato draws other jets with simpler models**, because the cockpit takes most of its
  triangles. A close jet costs 8,000 triangles instead of 22,000.
- **D-437: New F-15C and F/A-18C exteriors, from the CC0 models by mgg8.** `tools/blender/twin_jets_external.py` takes only
  their skin, nozzles and glass, and builds gear, bays, doors, movable surfaces, airbrake, pilot, pylons, far models and
  textures with the F-16C's tools. The F-16C comes out byte for byte the same after sharing them. Markings are invented.
  Wheels, belly and pylons in the flight and store data now come from these models. Where the centre of gravity lies is
  an estimate. The nozzles do not move yet.
- **D-438: The spin test ends before the ground.** The F-15C recovers within 10 s, but dives into the ground 30 s after
  the stick is let go, and the test was judging the bounce. It now lasts 28 s and fails if a jet comes below 100 m.
- **D-439: Potato's outside views use the full jet model up to 80 m**, not 200 m: a jet is about 140 pixels wide there.
  The shared cockpit of the F-15C and F/A-18C also came down from 34,615 to 26,533 triangles on Potato, with no visible
  change.
- **D-440: The F-15C and F/A-18C have cockpits of their own**, built by `tools/blender/cockpit_twins.py` from the F-16C
  cockpit's parts. The F-16C's comes out byte for byte the same. The arrangement follows public descriptions; sizes,
  positions and most side switches are estimates, and the tub, walls and seat are the F-16C's. The old shared cockpit, its
  script and the CC BY parts it used are gone, so every cockpit and store is now Sortie's own work.
- **D-441: The instruments light up when the sun goes down.** White markings and needles glow pale green on every quality
  level, chosen in the shader by how light and colourless the paint is, so the models needed no change. Before, only the
  screens could be read at dusk. On Medium and High, light bounced around inside the cockpit went from 6% to 16% of the
  sky's, so dials can be read in the shade. Both strengths are set by eye.
- **D-442: The AIM-120C can be fired.** It needs a radar lock. The launching jet's radar guides it until its own seeker
  takes over 12 km from the target; without that help it flies to where the target was heading. Its seeker loses a jet
  that flies across its beam below it, and ignores flares. The warning receiver hears that seeker, and the computer's
  pilots then turn across it and dive. `MRM` on the HUD shows a launch zone worked out by flying the missile, and the
  seconds until its seeker is on (A) or it arrives (T). The computer fires from 70% of the zone's reach. Mass, size and
  warhead are published; motor, drag and seeker figures are estimates. New missions: Radar missiles (training) and Long
  range (two against two, also in the campaign). Online, every jet still carries only two AIM-9s.
- **D-443: The F-15C and F/A-18C have a pilot's body too**, from the same script as the F-16C's, which takes `--jet`. The
  right hand holds the centre stick, and the right shoulder comes 4 cm forward to reach it (an estimate). Name tag and
  kneeboard name the jet; its fuel and angle of attack are those in `aircraft.ron`. The F-16C's body stays as it was.
  Each costs 34,930 triangles on High and 5,248 on Potato, and one draw.

## Vapour, sonic booms and streaming air (2026-12-23)

- **D-446: Condensation is drawn where the air expands**: a cone around the jet from Mach 0.93 to 1.10, clouds on the wings
  from 4.2 G and ribbons from the wing tips from 3 G, all fading out between 3,500 and 9,000 m, where the air holds little
  water. Engines leave a contrail above 7,000 m. These limits, the shapes and the humidity are estimates set by eye.
  They replace the round puffs at the wing tips, which showed gaps at speed.
- **D-447: Vapour is plain triangles in the smoke's batch** (`sortie-render/src/vapor.rs`), with the light the clouds
  get, so it dims at dusk. No new texture, shader or draw call. Limits: 900 triangles on Potato, 4,000 on Medium, 8,000 on
  High.
- **D-448: A boom is heard when the Mach cone sweeps over the camera.** Until then a jet faster than sound is silent in the
  flyby and free views. The chase view and the cockpit fly along, so there it comes as the jet passes Mach 1. Loudness
  falls with distance to the power of 3/4. The view shakes with it, by the "camera shake" setting.
- **D-449: Air streams past the camera**: specks that stand in the air, drift with the wind and are drawn as short
  streaks above 70 m/s. The rush of air grows near Mach 1, in hard turns and at the stall. Below 24 m (46 m above Mach 1)
  a jet tears dust from loose ground and spray from water, but nothing from grass, woods or concrete.
- **D-450: `--start-at MACH,HEIGHT`** starts a flight at that speed and height, to photograph these effects. Such a
  flight cannot be watched again, because the pilot's inputs alone no longer describe it.
- **D-451: "Air effects" in Settings > Graphics is Vivid or Realistic.** Vivid, the default, is D-446 to D-449 unchanged.
  Realistic applies at once, also in flight. `--air-effects` sets it for one run.
- **D-452: Realistic vapour follows the moisture of the air** (`sortie-sim/src/moisture.rs`). Air that speeds up over the
  jet cools; mist forms where it then carries more water than it can hold (saturation: Alduchov and Eskridge 1996).
  Contrails need air cold enough for the exhaust's own water to freeze (Schmidt-Appleman criterion after Schumann 1996),
  near 9 to 10 km in the standard atmosphere. So the high desert shows little and the Vale a lot. Estimated: the humidity
  of the maps (32% and 72% at the ground), the suction on wings and tips, how much faster the air runs near Mach 1, the
  damp patches, and how far above saturation mist starts to show.
- **D-453: Realistic vapour has its own shader** (`vapor.vert`, `vapor.frag`): noise that streams with the air tears it,
  and it glows with the sun behind it. No texture; one more draw call, only in this mode. Low quality gets one layer of
  noise instead of three. Specks of dust show only within 700 m of the ground.
- **D-454: Realistic sound travels.** Whoever flies along (cockpit, chase) hears no boom of their own. In the flyby and free
  views the engine is heard from where the jet was when the sound left it, so it rises and falls in pitch and fades with
  distance, and a boom from far away is longer and duller. Explosions and other jets are not delayed.

## Runway shake and a stronger jet (2026-12-23)

- **D-455: The view shakes with the jet** (`sortie-app/src/tremor.rs`) in the cockpit, padlock and chase views, by the
  "camera shake" setting. On a runway it follows the distance rolled: long waves, and a knock at each joint of the 7.5 m
  slabs, so it quickens with speed and stops when the wheels leave the ground. Grass and earth are rougher. A touchdown
  knocks by its descent rate. All sizes are estimates set by eye. It runs on the flight's clock, so a pause freezes it.
- **D-456: The afterburner kicks when it lights**, then the view trembles and is 4.5% wider. Buffet, hard turns and
  airspeeds above 230 m/s also shake the view. The physics does not change.
- **D-457: The afterburner is louder**: 1.2 times outside and 1.7 times in the cockpit, with more bass and crackle
  (RMS of the engine voice before the limiter). The wheels rumble, slab joints thud and tyres squeal at touchdown.

## The pilot's weight (2026-12-23)

- **D-458: The pilot's body lags the jet** (`pilot/body.rs`, `pilot/weight.rs`). Before, the chest only slid by a few
  centimetres and arms and legs did not react. Now chest, shoulders, elbows and knees are masses on damped springs. The
  body leans against the straps, swings past, and settles within about a second as the muscles brace. G presses it down
  and pushes the knees apart; below 1 G it rises. Buffet, wheels and touchdown shake it.
- **D-459: The push is what the seat really feels**, from the flight model: the force on the jet without gravity, plus the
  swing of a seat 4 to 5 m ahead of the centre of gravity and above it. So the start and the stop of a roll throw the
  pilot to opposite sides. The physics of the jet does not change.
- **D-460: Hands and feet move the controls with the speed of an arm**, and the drawn stick, throttle and pedals move with
  them. The jet still answers the player's input at once. Under G the reach for the gear lever takes longer. The
  shoulders follow a look back late.
- **D-461: The head sways, nods and tips under a sudden push**, then the neck takes it back (D-465). This
  follows the "camera shake" setting. With that at zero the view is steady and the body still moves, at 40%.
- **D-462: The body has 15 joints instead of 11**: thighs and shins bend at the knee. It is still one draw, and the models
  are unchanged.
- Spring rates of the trunk follow the resonances usual for seated people, about 4 to 5 Hz up and down and 1 to 2 Hz
  sideways (Griffin, Handbook of Human Vibration). How far everything moves is set by eye.

## Cockpit feel (2026-12-23)

Plan and reasons: `docs/cockpit-feel-plan.md`. All strengths are set by eye or ear, not measured.

- **D-463: The canopy bends the world in the final pass** (`canopy.frag`), on Medium and High. Each look is met with the
  ellipsoid that all three cockpit models use, so the picture swims as the head moves. The shift is at most 0.6% of the
  picture's height (1.3% on Strong), and zero inside the HUD glass, whose symbols are drawn later and would no longer
  lie on their targets. The depth picture tells the cockpit apart, so it stays straight. The F-15C and F/A-18C have a
  second pane ahead of the bow. Real canopies bend far less; this is made to be seen.
- **D-464: The sun glares in the eye and in the glass**: a veil, a streak across the canopy and two ghost images. 24 depth
  samples round the sun, taken in the vertex shader, tell how much of it shows, so frame and mountains hide it. That
  is three times a frame, not once a pixel. Potato has no depth picture to read: its veil ignores the canopy frame
  and mountains, and only the sill hides the sun.
- **D-465: The head braces against G within 0.35 s.** What comes faster, a pull or a gust, nods and jolts it. Side forces, and
  rolls that start or stop, push it over, by what the seat feels (D-459). Tremor of runway, burner and buffet is not in here but in the view's own.
- **D-466: From the cockpit, speed widens the view from 170 to 400 m/s**, by 8 degrees near the ground and 4.4 high up. From 4 to 9 G it
  narrows by up to 5.
- **D-467: The pilot is heard** (`pilot_voice.rs`): the breath follows the body that is drawn, faster with G or a missile near.
  Hearing dulls and the heart beats as sight fades. From inside, the gun is a buzz in the airframe. All synthesised.
  `cargo run -p sortie-audio --example render_cockpit` writes a sample.

## High clouds and wind (sky plan S3, 2026-12-23)

- **D-463: The cumulus field repeats beyond its edges and drifts as a whole.** Billboards, ray march and shadows all work in
  the field's own frame and share one offset, `CloudWeather::drift_m`. The field's side is the map plus 14 km on each
  side, so its copies stay far apart. Wind keeps to real time even when `--sun-rate` speeds up the day.
- **D-464: The terrain shader looks up cloud shadows along the sunlight**, in a map of the clouds from above, instead of in
  a baked shadow map. Sun and wind can move without a bake, the shadows reach the whole map on High too (replaces
  D-235's window and that limit of D-280), and Medium needs no worker thread for them. High keeps a baked map for mountain
  shadows and pays one more texture fetch per terrain pixel.
- **D-465: Cirrus and altocumulus are two curved sheets**, drawn as real geometry so that the depth test hides them behind
  terrain and jets at no cost. Three slow waves, each bending the next, decide where a sheet is thick, so the 512² texture
  shows no repeat and every tier has the same clouds. A sheet thins out within 350 m of the camera's height, which
  is what flying through it looks like. High does not ray-march the middle layer as first planned.
- **D-466: High clouds take their sunlight at 9 km**, so they glow after sunset on the ground. They cast no shadows.
- **D-467: Sky files may give `wind`, `cirrus` and `middle`** (cover from 0 to 1); left out, they are the usual ones.
- **D-468: `sky-lapse` tells fast from sudden.** High clouds lose the last sunlight within minutes, up to 3.4 levels in 4 s,
  evenly. A step may now also be up to 0.4 of the change over 24 s; an even change has a sixth. The check also found a
  sky kept from before when the sun jumps, for example at a restart under another sky; that is fixed.
- **D-469: Cumulus billboards are wider than high** (2.0 on Potato, 1.7 on Medium) and sit closer to the base, so that the
  few puffs of a cluster close up into one flat-bottomed cloud instead of separate balls. First part of S4. No more
  puffs are drawn, but each covers more pixels; the cost is not measured yet.

## Cumulus, weather and hiding in cloud (sky plan S4, 2026-12-23)

- **D-470: Clouds hide from eyes and from heat seekers, not from radar.** Computer pilots' sight, their spotting of missiles,
  AIM-9 seekers and the player's own padlock need a line with less than three optical depths of cloud on it. Radar, the
  radar warning receiver and AIM-120s work through cloud, as they nearly do in reality. This settles the last-but-one
  risk of the sky plan.
- **D-471: One cloud layout for picture and simulation** (`sortie_core::clouds`). A seed for each weather decides where every puff
  is. The renderer draws them; the simulation asks a 1024² map of tops made from the same puffs. Clouds drift with the
  world's own wind clock, so server and players agree. `sortie-core` now uses `glam`, already in the workspace, because
  positions are vectors. The simulation leaves out the fine noise at the edges, so within some tens of metres of an edge
  picture and simulation may differ.
- **D-472: Five weathers** (`Weather`): clear, scattered, broken, overcast and storm. Each sets low clouds, high clouds, haze,
  wind and the light below the clouds together. A mission may name one with `weather`; the shipped missions name none
  and stay scattered. `--weather` overrides it. Free flight has rows for time of day and clouds, hosting one for clouds.
- **D-473: Network protocol 4.** The map message carries the weather in 3 bits, since everybody must be hidden by the same clouds.
  Older versions are refused with the usual message.
- **D-474: High marches clouds at half resolution without history.** Colour is joined at full size with a depth test against the
  mean distance of the cloud. Reprojection was planned; without it nothing can smear behind a jet in a fast roll.
- **D-475: On Potato and Medium a closed deck is a curved sheet**, one for the underside and one for the top, instead of tens of
  thousands of billboards. High marches it like every other cloud.
- **D-476: Inside a cloud, Potato and Medium draw veils** at a few distances that thicken with the cloud around the camera; High
  gets the same from its march. Wisps pass the canopy on every tier. Jets and cockpit lose sunlight in the shadow of a
  cloud. Particles, tracers, plumes and lights, which are drawn after the clouds, fade by the cloud in front of them.

## Night (sky plan S5, 2026-12-23)

- **D-477: Stars come from Wikidata (CC0), not from a published catalogue.** The terms of the Yale Bright Star Catalogue are
  unclear and those of Hipparcos exclude commercial use. `tools/stars/fetch.mjs` asks Wikidata for the stars by their
  Bright Star number and writes `data/sky/stars.csv`: 8,163 stars to magnitude 6.5. Potato draws those to 4.8.
- **D-478: Stars and moon are computed, not painted** (`sortie_core::night`, after Meeus). Tests hold the stars to 0.03 and the
  moon to 0.08 degrees against the US Naval Observatory. The moon is drawn 1.6 times its true size and without its tilt.
- **D-479: Below 6 degrees under the horizon the moon becomes the key light**: the renderer points `sun_dir` at it, so terrain,
  jets, clouds, cockpit and all shadows work by moonlight with no code of their own. It fades in until 11 degrees,
  when no height a jet reaches sees the sun any more, so nothing jumps. The sky itself still follows the sun.
- **D-480: Night is brighter than the truth.** Moonlight, starlight on the ground and the glow of the sky are set by eye, so that
  ridges, clouds and the runway can be made out on a normal display. A half moon gives a third of a full one's light.
- **D-481: The Milky Way is procedural and on High only**, placed by the true galactic axes.
- **D-482: Smoke takes the colour of the light at night.** By day and at dusk its colours stay as they were chosen.
- **D-483: Two new skies**, `moonlight` and `starlight`, can be chosen in free flight and when hosting.

## Clouds without a level, and a storm that looks like one (2026-12-23)

- **D-484: Cloud bases differ from place to place**, by up to 550 m in a storm, and hang lowest under thunderclouds. The
  map that hides jets holds the same heights (`CloudMap::floors_m`), and `base_m` is the lowest. Outlines are bent by
  noise in that map, so the picture and what hides a jet still agree. The deck of Medium and Potato stays an even sheet.
- **D-485: Overcast and storm may hide the peaks.** Their bases are capped at 3,200 m and 2,700 m. Other weather still
  clears the highest terrain by 350 m.
- **D-486: Thick air hangs under a closed ceiling** (`u_murk` in `atmosphere.frag`): half the contrast is gone after about
  9 km in a storm (estimated). It thickens near the ceiling, so slopes fade into the cloud on every tier.
- **D-487: Billows churn on High** by moving the noise that carves them, faster in worse weather (estimated). The map only
  drifts, so hiding is the same for everyone online.

## Finishing touches of the sky (sky plan S6, 2026-12-23)

- **D-500: Every effect has its own switch** (`sortie_core::sky_effects`): Settings, Graphics, Sky effects, and `--sky-effects` in
  the game and in `sky-views`, which also takes `--at X,Z`. All six are on by default. `--altitude` starts free flight higher up.
- **D-501: Lightning is a fixed function of the cloud layout and the clouds' clock** (`sortie_core::storms`). Nothing is sent over the
  network, and a film shows the same flashes again. A cell flashes about once in 17 s, 30% of them to the ground (estimated).
- **D-502: Flashes are kept mild for eyes that flicker troubles.** One discharge has at most three strokes, at least 0.16 s apart, and
  the land brightens only a little. Several storms can still flash together, so the menu names the switch as the way out.
- **D-503: Lamps in clouds are shared** (`CloudLight`, `cloud_light.frag`): up to four places with radius and colour light the low
  clouds on every tier. Lightning uses them; the light of an afterburner on cloud is meant to use them too.
- **D-504: Thunder arrives at 329 m/s, from up to 15 km.** Within about 5 km it cracks, beyond that it only rumbles. It is worked out
  from the same flashes each frame, so no list of pending sounds can go wrong.
- **D-505: Contrails follow the Schmidt-Appleman criterion** (`sortie_sim::contrail`) instead of the 7,000 m rule. They last up to 150 s
  in moist air and seconds in dry air. How moist the air is follows from the day's cirrus (estimated). They are ribbons in the draw
  call that smoke already uses, and drift with the simulation's wind. The trails that `airflow.rs` drew
  are gone; wing tips keep theirs.
- **D-506: Rain dims but never hides.** The computer's pilots do not know about rain, so it takes away far less sight than in nature.
  Distant rain is three curtains a cell in one draw; around the camera the shared haze thickens instead.
- **D-507: Drops on the canopy are computed in the final pass** and work with the canopy glass switched off. Potato has none, because it
  has no offscreen picture to bend.
- **D-508: Shafts are the difference from evenly lit haze**, marched at half size on High only. On average they change nothing, so the
  shared air model stays right. Their strength is exaggerated (set by eye): in clean desert air true ones would hardly show.
- **D-509: No new skies per theatre yet.** Sierra and Vale are the only maps. New theatres come with M8 and bring their sky with them.

## Website and flight panel (2026-12-23)

- **D-488: The website is one static page in `website/`**, without a framework, tracker or outside font. The game
  takes its pictures and video; the colours are those of the game's dusk, with Archivo (OFL) for lettering. MIT is named first because it is the shorter licence; Apache-2.0
  stays the alternative. See `docs/website-plan.md`.
- **D-490: Flight data at the top right of every view, on see-through dark glass** (`draw_flight_panel`). The cockpit's HUD
  and displays are too small to read on small or low-resolution screens; this is drawn at the screen's own resolution.
  It replaces the white status strip at the bottom left of the outside views, and adds no draw call. Menus hide it, and
  the music notice sits below it. The name of the view, which the strip had, is gone.

## Airframe flex (2026-12-23)

Plan: `docs/airframe-flex-plan.md`. All sizes, pitches and loudnesses are estimates set by eye and by numbers.

- **D-491: Wings, tailplanes and fins sit on damped springs** (`sortie-app/src/flexing.rs`), driven by the flight model's
  G, roll acceleration, surfaces and airspeed, for every jet. A wingtip rises 0.3 to 0.4 m at the limit load, swings past
  and rings at 6.5 Hz. A wing with its missiles hangs on its own lift, so a quarter of the weight does not bend it.
  Drawing and sound only: the flight does not change.
- **D-492: The vertex shader bends the finished jet** (`bones.vert`, `flex.rs`), so flaps, pylons, missiles, shadow and
  lamps follow without changes to the models. Wingtip vortices start at the bent tips.
- **D-493: Screws are found in the cockpit mesh when it loads** (`fasteners.rs`): small round caps, open underneath, that
  touch nothing else, 400 to 470 in each detailed cockpit. A spare byte of the vertex numbers them, and the shader slides
  them up to 2.2 mm the way the load pushes and rattles them in buffet. No draw call is added.
- **D-494: The canopy frame gives up to 6 mm downwards and 9 mm sideways.** The HUD glass stays put, or its symbols would no
  longer lie on their targets.
- **D-495: The metal is heard** (`frame_voice.rs`): pings of bouncing screws, clanks of panels and groaning joints, from the
  side whose wing works. It follows the change of load, so a steady turn falls quiet and level flight is silent. Full
  in the cockpit, 40% from the chase view, nothing from the other views. It follows the engine volume. All synthesised.

## Sound dropouts on Linux (2026-12-23)

- **D-496: The game keeps 80 ms of sound in reserve on Linux** (`sound_reserve.rs`). SDL asks PulseAudio or PipeWire for one
  23 ms block, and a late block left a 5 to 11 ms hole: 181 of them in a 28 s recording of a real flight. Measured in
  copies flying side by side: 60 dropouts in 23 s as it was, none with 80 ms. With the processor overloaded (load 22 on
  12 threads) 1,309 ms of sound was lost in 36 s as it was, 186 ms with 80 ms, and 120 ms was no better. Blocks of 2048
  and 4096 samples lost more sound, not less. The reserve is `PULSE_LATENCY_MSEC`; the game sets it by starting itself
  again once, since setting it in place needs `unsafe`. A value the player has set is kept.

## Opening card (2026-12-23)

- **D-497: The opening card shows the GitHub, Open Source Initiative and Rust marks** (`sortie-render/src/title_card.rs`).
  The marks fade in one by one, without captions. The marks are plain
  white, because their owners ask for them unaltered. The card now lasts at least 4.1 s, from 2.9 s; any key still skips it.
  `sortie-tools title-card` saves pictures of it.
- **D-498: The studio's name is gone from the opening card**, which now shows only the three marks. A studio name did not
  suit a free, open-source game. The card lasts at least 3.8 s.

## Performance (2026-12-23)

Numbers are in `docs/perf-log.md`. D-497 to D-509 were taken, so these start at D-510.

- **D-510: Each part of the frame is timed on its own** (`sections.rs`, `lap_timer.rs`), in F3 and `--bench`. Timer queries may not
  nest, so they follow one another. About half the frames, chosen by a scrambled count, use one query for the whole
  frame instead, which shows what the many cost. The GPU total now includes the cockpit displays and shadow maps; it
  used to start after them, so older GPU numbers in the log are a little low. Potato's automatic resolution sees them too.
- **D-511: The cockpit's solid parts are drawn first.** It has its own nearer depth range, but the order does not depend on that:
  the depth test gives the same picture in any order for solid things. Glass stays last.
- **D-512: The desktop minimum is OpenGL 3.3, from 3.1.** Instanced arrays are core there. We accept losing graphics chips from
  before about 2010; those with OpenGL ES 3.0 still run. Supersedes D-157's batch and D-021's versions.
- **D-513: The forest stands in fixed tiles of 560 m** (`forest.rs`), 16 bytes a tree instead of 336 to 504, planted two tiles a frame,
  200 m before they come into range. No worker thread: a tile costs too little to need one. The rebuild of the whole
  forest every 300 m is gone, and tiles out of view are not drawn. Range and the third card now follow the camera, not the last
  rebuild, so single trees at the edge of the range differ from before.
- **D-514: Cloud rays that end behind something solid are not marched.** `cloud_hide.frag` finds the farthest depth in each tile of 8 x 8
  pixels. A ray is left out only if every pixel that could use it is nearer than where any neighbouring ray enters the
  cloud layer. Clouds beyond 22 km are drawn at a capped depth, so nothing beyond 15 km hides a ray. From inside the
  layer no ray can be left out.
- **D-515: Lamps in the cockpit are drawn only when they change**, and strokes skip pixels out of their reach before the slow distance.
  Painting the lamp sheet caused the regular spikes: every fifth frame drew 45 lamps stroke by stroke.
- **D-516: The fine cloud noise is read only where it can change the result.** It moves the density by a known amount at most, so
  where the cloud is solid or empty either way it is left out. The picture stays the same. Working out the sunlight every second step
  deep inside a cloud was tried too: it gained 1 ms of 31 and changes the picture, so it is not used.

## F-22A and F-35A (2026-12-23)

- **D-560: Two more jets, `f22a` and `f35a`.** The F-35 is the A: internal cannon and 9 g. All five jets can be picked in the
  hangar and online. The missions keep the jets they had.
- **D-561: Their figures come from public sources, named in `data/aircraft/<id>/aircraft.ron`.** Marked as estimates there: the
  aerodynamic coefficients, inertias and the F-22's dry thrust, among others. The climb rates are often printed but not official. The F-35A's cannon rounds could
  not be confirmed. The 27.5 degree limit of angle of attack is the game's own for both; the real jets go further.
- **D-562: The F-22's nozzles turn up to 20 degrees with the tail**, less at high speed and not at all on the ground. The
  simulation, the model and the flame use the same angle.
- **D-563: Weapons are inside.** Doors open 0.35 s before a shot and shut 1.2 s after the last one. A missile waits for its
  doors, and so does a bomb. Weapons in a bay add mass but no drag, and are drawn only while a door is open. The timing is an
  estimate. The network carries the doors, so its protocol is now version 5.
- **D-564: Two loadouts are not real.** The F-35A carries AIM-9Ms in its bays, because each jet in the game has a
  heat-seeking missile and online carries nothing else. Plain Mk 82s stand in for the guided bombs of both jets.
- **D-565: Stealth is left out.** The radars in the game see every jet at a fixed range and have no size for a target. Giving two
  jets a smaller range would change every fight, so it needs a decision of its own.
- **D-566: Neither has an airbrake.** On a jet whose model has no airbrake, the rudders swing outward and the flaps go down
  instead. This is drawn by `rig.rs`; the drag is the flight model's.
- **D-567: The F-35A's shape is altered from a model of the B.** A script lowers its back behind the cockpit. The lift-fan
  doors are not painted, and the cannon's fairing is added.
- **D-568: The F-22's flame is flat.** The model says how wide and high its nozzles are, and the same flame is drawn in that
  shape.
- **D-569: The F-35A has no HUD glass; its symbols are in the helmet.** They keep to a pane in front of the pilot that is not
  drawn, larger than the glass of the other jets. Unlike in the real helmet, they do not follow the head.
- **D-570: Cockpit layouts follow public descriptions, sizes are estimates.** The F-22A has four displays, two small ones and a
  keypad; the F-35A has one panel-wide display and standby dials. Tub, walls and seat are the F-16C's.
- **D-571: Model lettering is set in B612 Bold.** The scripts still named Roboto, which D-261 took out of the repository.
- **D-572: The line between wing and tail may slant** (`flex.rs`, `bones.vert`). The tailplanes of both jets reach forward
  past the back of the wing, and with a straight line the bend tore the wing there. The other jets keep the straight line.
- **D-573: Every jet still fires the same cannon**, the F-16C's M61A1 with 511 rounds. The real F-22A has 480 rounds and the
  F-35A a 25 mm cannon. The hangar now says "20 mm" and no longer names the model.

## Liveries (2026-12-23)

Pictures of all of them: `docs/aircraft-gallery/liveries.jpg`, made by `scripts/livery_sheet.py`. How to add one: `tools/blender/README.md`.

- **D-580: The far models carry no pictures.** The game always drew LOD1 to LOD3 with the pictures of LOD0, so the copies
  inside the 18 far files were never seen. `sortie-tools bake` leaves them out now, and `bake --strip-far` took them out of
  the files already there: 39.3 MB. `serde_json` gets its `float_roundtrip` feature, so that rewriting a file does not
  change the last digit of its numbers.
- **D-581: A livery is painted over the shipped picture, not from the source model** (`tools/blender/liveries.py`). The mesh says
  where each texel lies. Today's picture divided by the grey that the paint scripts put there leaves the panel lines,
  wear, dirt and occlusion, and the new paint is multiplied by those. Old markings are taken off first. Parts that share
  texels left and right get symmetric patterns and no lettering. The source models were not at hand, and this way also
  keeps every texture coordinate. Squadrons, codes (`QX`, `ZL`, `NX`) and badges are invented. `standard` is untouched, and
  so keeps the older F-16C's `SW` code and shield.
- **D-582: One data file and one colour picture per tier.** `data/aircraft/<jet>/liveries.ron` lists id, name, picture and, if
  wanted, a factor for the roughness and what the wingmen wear. `sortie-assets` reads it, so that crate now uses `ron` and
  `serde`, which the workspace already had. Only liveries in use are on the GPU (`sortie-app/src/wardrobe.rs`). They are decoded
  on other threads; until one is there the jet is grey, or keeps its last paint in the Hangar. Medium and Potato
  compress the added pictures in blocks, a quarter of the memory. A Potato GPU without block compression gets at
  most four, and further jets stay grey.
- **D-583: Who wears what.** The player's choice is saved for each jet. Wingmen and parked jets match it, except that a
  squadron has one `leader` and the others wear `standard`. Enemies wear `aggressor`. The airshow flies in `display`. A mission
  can name a livery for the player (`livery` beside `loadout`) and for each AI aircraft (`livery` beside `aircraft`). An
  unknown livery is drawn as `standard`. A film shows the liveries of its flight, because the choice is only offered
  between flights.
- **D-584: Online, everybody sees the livery each pilot chose.** The client sends the id when it is ready, and the
  server's roster lists each id once and refers to it by number, so that a full roster still fits one message. Computer
  pilots wear `aggressor`, or `standard` on the blue team. The protocol is version 7:
  versions 5 (bay doors) and 6 (liveries) were made on two branches, and the game has both.
- **D-585: The layout of an airfield is in one file, `sortie_core::airfield`.** The simulation, the renderer and the
  terrain shader read the same numbers; the shader gets them as `#define`s. Only `scripts/fetch_terrain.py` keeps a copy,
  and a test compares it. One stand (`PLAYER_STAND`) stays free for the player.
- **D-586: Detail of the base that only matters close up is a layer of its own** (`scenery/close.rs`), in 32 m cells. It is
  drawn within 90 m on Potato, 140 m on Medium and 200 m on High, and dissolves over the last quarter. The base seen from
  the air stays as it was. Near any stand it may have at most 5,000 triangles on Potato, 60,000 on Medium and 200,000 on
  High, which a test checks. People get 3,000 on Potato and 50,000 on High beside that.
- **D-587: The base is military only.** No civilian cars, no coloured car park. Everybody on it wears a uniform or
  flight-line gear.
- **D-588: The free camera goes down to 1.2 m instead of 15 m** and moves at walking pace near the ground, so that the base
  can be inspected. `scripts/base_views.py` takes pictures and timings from fixed places at eye height.
- **D-720: On the F-22A, `liveries.py` also finds skin that lies under heat stain and shade.** It knew skin by its clean grey
  alone. Two access panels between the tails, the tail booms, the sting between the nozzles and some panels below are darker
  than that, so they passed for hardware and stayed grey on every paint. Now the known heat stain is added to the grey, and an
  even shade is allowed: shade darkens red, green and blue alike, so what is left differs in hue by under 0.5 % on skin and
  by 4 % or more on metal and bay parts. Dark inner surfaces come nearer in hue, but are darker than any skin. The rule is
  switched on for this jet only (`stained`), so the pictures of the others stay as they are.

## Cockpit controls that move (2026-12-23)

- **D-620: Every switch in a cockpit is a node of its own, listed in `cockpit_controls.ron`.** The nodes are called `ctl_<id>`
  (`gear_handle` keeps its old name) and have their origin at the real hinge or shaft. The scripts in `tools/blender` write the
  list of each jet while they build the panels, and `sortie-assets` reads and checks it. Values of the stops count from the
  pose in the model, so the first stop is 0 and a turn by the value is all the game has to do. The gear handle alone
  stands midway in the model, as before. Switches without a function are `ctl_ns_<number>`.

## Cockpit that works, and starting cold (2026-12-23)

- **D-600: The switches of the jet's systems are part of the pilot's inputs** (`ControlInputs::switches`). A film records the
  inputs, so it repeats a cold start exactly. The default is a jet ready to fly, so AI jets, old behaviour and the online
  protocol stay as they were. Online, the battery, generator, starter, fuel and parking brake answer "Not available online".
- **D-601: The flight keeps what a switch sets, not the panel.** A click changes a copy of the state (`cockpit::Places`) and
  the flight takes it over; keys do the same. The panel can never disagree with the jet. The cockpit itself only
  remembers covers, knobs, pages and switches without a system.
- **D-602: Battery power is not full power.** The battery feeds lamps, engine gauges and the flight computer. Screens, HUD,
  radar, weapons and flares need the generator or, in the air, the emergency unit.
- **D-603: Too early fuel gives a hung start, not a broken engine.** Cutting the fuel puts it right, and the checklist says so.
- **D-604: Twins start both engines together**, because the simulation has one summed engine for them.
- **D-605: All switches are one draw call per material** (`sortie-render/src/cockpit_switches.rs`). Their vertices are moved on the
  CPU, and only when one moves. A draw call for each of about a hundred switches would break the Potato budget.
- **D-606: A control is picked by a sphere round its middle**, and the pointer's distance counts in units of that sphere, so a
  small button wins beside a large lever. No triangles are tested.
- **D-607: Left Alt frees the pointer, while held or from a tap.** It is free by itself while a cold jet is being started. The
  middle button turns the view, which then stays where it was put. I starts the jet, Z is the parking brake, 0 the light.
- **D-608: The automatic start leaves the parking brake to the pilot**, who must be ready to steer.
- **D-609: Pages of the screens are on the bottom row of buttons**, found by where they are in the model, since jets number
  them differently. Selecting a weapon brings its page back.
- **D-610: Holding the caution reset lights every lamp.** The real jets have a button of their own for this, but the models
  do not name one.
- **D-611: `LastFlight::Free` stores a start place instead of `runway: bool`.** Older settings files load and start in the air.
- **D-612: The open canopy leaves the windscreen glass behind.** The cockpit models have both in one mesh. The renderer cuts it
  along the lean of the bow when it loads the model (`split_canopy` in `sortie-render/src/cockpit.rs`). The canopy also
  turned the wrong way, down through the pilot; a test now checks that it rises in all five jets.
- **D-613: A parked jet starts with its weapons safe**, like the switch in the model. Every other start stays armed.
- **D-614: The pilot's own switches for lamp and chocks drive the ground work.** The ground branch had a second state for each and
  the key `I` for the lamp; both are gone.

## Cockpit controls: what was built (2026-12-23)

- **D-621: No shadow is baked under a moving part.** While the shadows are baked, levers stand 45 mm and covers 60 mm clear of
  the panel. The game's own shadow map still shades them where they stand. Covers are hollow, with a bat switch
  underneath, and the inside is baked as when it is open.
- **D-622: The first stop is the position in a parked, cold jet**, as the session that reads the list asked, and the cockpit
  at rest differs from before where that asks for it. Battery, generator, starter and exterior
  lights are off, the parking brake is set, `master_arm` is safe, and knobs with a free range stand at their lowest. Switches
  without a function keep the position they had. All stops and travels (24° either side of the middle for a bat switch, 270°
  for a knob, 2 mm for most buttons and 0.3 mm for a touch key) are estimates.
- **D-623: Where a jet has no such switch, it takes the closest physical place**, and the comment in its file says so. The names
  follow public descriptions; which switch of a panel stands where is an estimate, as the panels were before. The F-35A has
  most of them on its touch screen, so `osb_L_1` to `osb_L_5` and `osb_R_1` to `osb_R_5` are keys in the strip under each half
  of the display. The other jets have twenty keys on each side.
- **D-624: Keys of a display are numbered clockwise from the left end of the top row**, as in public descriptions of the F-16C.
  On the F-15C, `osb_L` is the radar scope and `osb_R` the armament display, both on the left. On the F-22A, `osb_R` is the large
  display in the middle.
- **D-625: The models did not need a change of the renderer** (D-605 draws them as one batch since). It drew a node it does not know at its place in the model
  (`crates/sortie-render/src/cockpit.rs`, `node_matrix`), so all controls appear at rest. Each costs a draw call until
  resting ones are drawn as one batch; numbers in `docs/perf-log.md`. All of them use the materials of `cockpit_tub`.
- **D-626: `ctl_ns_` switches are nodes on Potato too.** The largest Potato cockpit has 23,025 triangles of 35,000 allowed, so
  nothing had to stay in the tub, and the same list serves both tiers.

## Taxiing, ground crew and start-up sounds (2026-12-23)

Pictures: `docs/media/ground/`. Measurements: `docs/perf-log.md`.

- **D-640: One free stand, one route, all as numbers in `sortie-sim/src/airfield.rs`.** The base has six stands, four of them
  taken. The player gets stand -1, else 2: the first with 4 m between wingtips (estimated). The route follows the painted
  lines with turns of 20 m radius to either end of the runway. Tests check every point of it: paved under the widest wing
  (F-22A, 13.56 m) with a metre to spare, and 10 m clear of whatever stands on the base. Of the two maps only Sierra has an
  airfield, so the Vale has no stand and no route.
- **D-641: Advised taxi speeds.** 30 kt at most and 10 kt in turns, from AFMAN 11-2F-16V3, 3.3.1, as players quote it
  publicly; the document itself could not be opened. The route advises 12 m/s on straights and 4 m/s on the stand (estimated).
- **D-642: The nosewheel turns farther at walking speed.** 45 degrees for the F-15C, F/A-18C, F-22A and F-35A (estimated: 45 is
  quoted for the F-15's manoeuvring range, and the F/A-18's 75 needs a mode of its own). The F-16C keeps its 32. The wheel
  now moves at up to 34 degrees a second at a walk. From 15.5 to 35 m/s all this fades into the steering that take-offs and
  landings had before.
- **D-643: Steering cannot tip a taxiing jet over.** Full pedal used to roll the F-16C onto a wingtip from 6 m/s on. Below
  15.5 m/s the wheel now turns no farther than 0.6 of the sideways pull that lifts a main wheel, worked out from the track,
  the wheelbase and the height of the centre of gravity. Above that nothing changed: full pedal at 25 m/s still tips it.
- **D-644: A line on the ground leads to the runway** (`scenery/ramp.rs`). Pale blue, half transparent, wider than the yellow
  paint so that it shows on both sides of it. It begins ahead of the nosewheel, shows the next 500 m, and is there only on
  the ground, off the runway and within 30 m of the route. Settings, Interface, "Taxi line" switches it off. "SLOW DOWN"
  appears above 15 m/s, goes below 14, and never on the runway.
- **D-645: The landing light has a taxi setting and lights the ground** (`lamp.rs`, `lamp_light` in `atmosphere.frag`). Key `0`:
  off, taxi, landing. Flights begin with it at landing, as it was before. The beams have the numbers of common lamps: 50 x 10
  degrees and 75,000 cd for the taxi light, 600,000 cd for the landing light, from dealers' lists. The landing beam's 12
  degrees and the aim are estimated. The landing beam keeps 3 degrees below the horizon while the nose is high, because
  real ones are set for the approach. By day no beam is drawn on the ground, only the lamp itself. Terrain, plants, buildings
  and the crew are lit; **jets are not**, since Potato lights them per vertex with other code. Only the player's own lamp
  lights the ground.
- **D-646: One crew member and two pairs of chocks** (`scenery/crew.rs`), posed on the processor, so no new model or skin. The
  signals are the marshalling signals of ICAO Annex 2 as national guides describe them. Sources differ on "chocks removed";
  the version with the arms up was taken, because it is easier to see. The chocks slide out by themselves. The crew
  stands outside the path of the wings (tested for all jets and both ends) and is gone once the jet is 160 m away. Never online.
- **D-647: The crew follows the chocks, which are a switch of the pilot's inputs.** They are in on a cold stand and go when only
  the parking brake is left to do; 7 s later the crew waves the jet forward. So films show the crew too. `--taxi-demo 0`
  shows it without a start, and `--taxi-demo <metres>` starts farther along the route.
- **D-648: Start-up sounds follow plain values** (`start_voice.rs`): starter, light-off, avionics hum and fans, hydraulic pump. All
  levels and pitches are estimated, except the 400 Hz of aircraft power (MIL-STD-704). The five switch sounds are made once
  at launch (`switches.rs`). Wheels at taxi speed are 3.3 dB louder over the idling engine than without them.
- **D-649: `sortie-render` uses `sortie-sim` in tests**, to check the routes against the base's real mesh. The game itself does
  not get that dependency.
- **D-650: Potato draws parked jets in detail within 20 m, not 28.** The next stand is 22 m away, and with that jet in detail the
  view from the F-16C's cockpit on the stand was over 150,000 triangles even without line and crew.

## Weapons online (2026-12-23)

- **D-651: Online loadouts come from the Hangar and are checked by the server.** The client sends its chosen loadout index
  with `Ready`, and the roster carries each pilot's loadout so everyone draws the right pylons and dropped stores. An unknown
  loadout index for that jet is refused (`Refusal::Loadout`, ending the connection). Protocol version 8.
- **D-652: The server owns ammo, AIM-120s, bombs, bay doors and hits.** Commands pack four 4-bit mod-16 press counters
  (AIM-9, AIM-120, bomb, flare) in the same 16 bits that two 8-bit counters took, so upstream traffic does not grow. Shots
  that the player's loadout does not carry or has spent are ignored by the server. Snapshots carry `stores_gone` on every
  aircraft, `radar` and `active` flags on missiles (so online RWR launch warnings and HUD AIM-120 clocks match offline),
  falling `BombRecord`s, and the owner's stores drag, bay doors, and remaining AIM-120/bomb counts.
- **D-653: Online AI pilots keep the jet's default loadout (index 0).** Loadout 0 is every jet's air-to-air light
  loadout (`AIM-9M` + gun), keeping AI bots predictable in dogfights while human players can bring any Hangar loadout
  including AIM-120Cs and Mk 82s.
- **D-654: `Page::Online` exposes a `Loadout` selector right below `Jet`.** It shares the Hangar's `settings.loadout`
  value, so picking a loadout in either place carries directly into online play.

## Films kept on disk (2026-12-23)

- **D-655: Films are saved under `<config_dir>/films/*.film` with an exact binary tick stream.** This replaces D-428.
  Each file starts with magic `SRTIFILM`, a `u16` format version (`1`), a bounded UTF-8 RON header (flight metadata,
  aircraft, loadout, livery, sky, weather, program version, program fingerprint, and FNV-1a data fingerprint over the
  map, aircraft, stores, and mission/script files), an exact IEEE-754 little-endian stream of wind changes and 120 Hz
  ticks (rejecting non-finite numbers and unknown enum tags), and a trailing 64-bit FNV-1a checksum over the whole file.
  Writes are atomic (`store::save_bytes` via `.tmp` + rename). Any version, program or data mismatch, truncation or bit
  flip is refused with a plain-English error and never panics.
- **D-656: Save from Debrief; list, watch and delete under Main → Films.** Saving from `Page::Debrief` stores the film
  once per flight. `Page::Films` lists saved films newest-first, marks incompatible or damaged files clearly so they
  cannot be launched while still letting the player delete them, and replays compatible films with their recorded
  aircraft, loadout, livery, sky and weather before restoring the player's own settings afterwards.
- **D-657: A film also keeps every switch and the place of the start.** Films and the cockpit's switches were made on two
  branches. Without the switches a saved cold start would play with a running engine. They take two bytes per tick.

## More detail on the F-22A and F-35A (2026-12-23)

- **D-589: The exteriors of the High tier have no triangle limit.** The limit was 40,000, and both jets had used most of it before
  they had any small parts. The owner of the project asked for its removal. Potato keeps its limit and its models, and the
  far models keep their sizes, so only jets seen from close by cost more.
- **D-590: The normal map of these two jets is 2048 pixels wide on High**, as large as the colours. At 1024 a panel seam was
  thinner than a texel and vanished. It costs 16 MB of texture memory for each of the two jets on High.
- **D-591: Small parts are made by `stealth_jets_detail.py` and only High shows them.** They are laid onto the skin by casting
  rays at it. Places and sizes come from looking at public photographs and are estimates. The seams between a door and the
  body are still straight cuts; the saw teeth are thin plates on the door that cover them.
- **D-592: Bays and inner sides of doors have a least brightness.** Light is baked with the weapon doors shut, which left both
  black once the doors opened.
- **D-593: The F-22A and F-35A have the same four added liveries as the older jets.** The small parts of D-591 take their colour
  from swatches, which no livery repaints, so bolts and vents stay grey on every paint. `liveries.py` leaves those
  surfaces out when it works out what each part of the texture is: their greys are too close to the skin's.

## People of the airbase (2026-12-24)

- **D-660: Bodies come from MakeHuman, everything else is made here.** Base mesh, skeleton, weights and body shapes are CC0.
  Clothes, equipment and pictures are made by `tools/blender/people.py`. Skin under clothes is cut away before a file is
  written. Nobody is modelled on a real person, and there are no names, unit badges or company marks.
- **D-661: Six people share one atlas and one draw.** They are posed on the CPU, two joints per vertex, and drawn together;
  their contact shadows are a second draw. Nothing is loaded while a scene has no people.
- **D-662: LOD2 of thin things is a shape of its own.** Thinning by script shredded caps, ear cups, rifle, wands and cable.
  They now have small hand-set shapes in `people_gear.py`. LOD2 is all that Potato ever shows, so it is seen from close by.
  Pockets are only paint at LOD2.
- **D-663: Two weights per vertex must change smoothly.** The third weight is subtracted from the others instead of being cut
  off, which made cloth jump and tear at the hip and the armpit.
- **D-664: Hands are posed by the direction of the fingers and of the thumb**, not by an angle of roll, which was guesswork.
- **D-665: The build runs three people at a time.** Six at once ran a PC with 16 GB out of memory beside other work.

## The airbase from a few metres (2026-12-24)

- **D-670: The airbase has a simple shape for afar and a detailed one for close by.** The two change over by complementary dither, so
  neither shows through the other. Close detail is seen to 60 m on Potato, 100 m on Medium and 200 m on High; at 90 m and
  140 m the lower two tiers were over their limits of 5,000 and 60,000 triangles.
- **D-671: Both shapes are cut into cells, and cells out of view are not drawn.** That frees about 9,000 triangles in the F-16C's
  cockpit view on the stand, which had 50 left.
- **D-672: Nothing civilian is left.** Cars and the car park became a fenced park for military vehicles in olive, tan and grey.
  Vehicles are types, not copies of a maker's model, and carry no maker's name. Sizes are estimates.
- **D-673: Gear stands in the lanes between the stands and touches no jet.** Parked jets are of the player's own type, so a ladder
  or cover fitted to one jet would be wrong on the next.
- **D-674: Stores on trailers are marked inert with a blue band.** The markings of the squadron are invented.
- **D-675: Lamps of the base light the ground and the base in the shader** (`base_lights.frag`): four flood lights and six posts at
  fixed places, at night only. A test compares the flood lights and the open shelter with the model. Strengths are set by eye. Jets and crew are not lit by them.
- **D-676: Contact shadows and paint are blended quads in at most two draws**, pulled 0.8 % towards the eye against flicker.
- **D-677: Things that let the sun through cast a lighter shadow.** Sun shadows are the outlines of footprints, and a full one under
  a ladder looked like a slab. The share is an estimate for each kind.
- **D-678: Runway edge lamps are sunk where a link joins the runway**, so nothing stands within the path of the wings.
- **D-679: The footprint of the open hangar and the open shelter is the whole building.** Their doorways therefore count as solid, though
  they look open.

## Solid things on the airbase (2026-12-24)

- **D-680: What stops a jet is a second list of boxes, in `sortie-core/src/solids.rs`.** The simulation must not depend on the
  renderer, and a server has none. Tests in `sortie-render` (`solids_test.rs`) compare the list with the drawn base both ways:
  a drawn point above 0.7 m that is not solid fails, and so does a box with nothing drawn at it. Edge lights, distance signs,
  approach lights and windsocks are made to break off on real airfields, so they stop nothing.
- **D-681: A jet is about 20 boxes, measured from its model by `tools/aero/hulls.py`.** The hit volumes for shells are the
  F-16C's scaled by span and miss the nose by metres, so they stay for shells only. Landing gear is not in the hull.
- **D-682: Contacts are swept and answered with an impulse** (`sortie-sim/src/solids.rs`). The way of one tick is tested against
  every box near by with separating axes, so a wall of any thickness stops a jet of any speed, and a caught wingtip turns the
  jet. A jet bounces with 5% of its speed and rubs with a friction of 0.4 (both estimated).
- **D-683: Damage goes with the square of the speed of the touch.** Below 0.7 m/s it is a scratch. A wing or tail is torn off
  about 13 m/s faster than that, and the body breaks at 16 m/s. All estimated: no public figures were found.
- **D-684: The parked jets are of the kind that each pilot flies, also for the server.** They are drawn that way (the rest of the
  squadron), so two players online can see different jets on the same stand. Each hits what that player sees.
- **D-685: Protocol version 9.** No message changed, but a client of version 8 would fly through a wall that its server holds
  it at, and be pulled back every tick. A client works out contacts and bent wings itself; the server alone takes from the
  airframe, as with shells.
- **D-686: Rolling and braking stay as they were.** Measured on level concrete with 90% fuel: full brakes from 10 m/s stop the
  five jets in 11.4 to 13.3 m. After 60 s of idle thrust the F-16C rolls at 5.6 m/s, the F-15C at 2.7, the F-22A at 2.5 and
  the F-35A at 0.2; the F/A-18C needs a touch of throttle to start. The idle thrusts behind this are estimates.
- **D-687: The solid list follows the detailed base, object by object.** Carts, trailers, walls of concrete and baskets, posts, nets,
  the radar and the vehicle park are one table of footprints in `solids.rs`; `solids_test.rs` compares it with the drawn base, now also
  with the detail that is only drawn close up. Taxiway signs break off, so they stop nothing. The open hangar and the open shelter are
  solid as whole buildings (see D-679). The protocol stays at version 9: no release was made with the shorter list.

## The ground crew at work (2026-12-24)

- **D-688: The crew is scenery, stepped by the picture and not by the simulation.** It reads where the jet is and never answers, so
  there is no change to the protocol, and a film shows the same people as the flight. Nothing is random; steps are 1/120 s long
  whatever the frame rate. Tests compare two frame rates.
- **D-689: The simple state machine was extended, not replaced.** `CrewState` got the return: receiving and stopped. Four people
  look after the jet: crew chief, marshaller and two who handle the chocks.
- **D-690: Signals are those of ICAO Annex 2, ninth edition (1990), Appendix 1, 5.1**, read in the copy at law.resource.org, in our own
  words in `people/motion.rs`. The annex has no salute at the end; ours is the ordinary military one.
- **D-691: Feet stay where they are put.** Legs are solved from the places of the feet on the ground, so nothing slides: a test
  allows 6 mm in 1/30 s. Arms, trunk and head are posed by the act and blended from the last one.
- **D-692: The marshaller shows what the jet must do next.** That follows from the taxi route, its place and its speed: turn, slow
  down above the taxi speed, stop when the jet leaves the route or reaches the mark. The marshaller stands where the pilot sees them, but
  never within reach of a wing: tests taxi all five jets out by both routes and in by four, and nobody comes within 0.5 m of the hull.
- **D-693: The others walk fixed rounds** (`crew/rounds.rs`): 16 on High, 8 on Medium, 2 on Potato, beside the four. Anybody
  steps aside for a jet that comes. A test walks every round against the solid shapes.
- **D-694: A computer pilot flies a whole circuit** (`sortie-sim/src/circuit.rs`), for the test of all five jets and for
  `--trip-demo`: stand, runway, take-off, landing and back to the stand.

## XF-15 Altair, a fictional jet (2026-12-24)

- **D-710: The game has one jet that never existed.** The XF-15 Altair is an imagined experimental F-15 with two F119-class
  engines, canards and round nozzles that swing every way. Its idea comes from NASA's F-15 ACTIVE; everything else is made
  up. The hangar, the README and `data/aircraft/xf15/aircraft.ron` say so. Every input is marked as an estimate with its
  reason, and no performance target was set: the figures in its file are what came out, kept so that a change is noticed.
- **D-711: It is for free flight only, and the server refuses it.** `free_flight_only` in its data file is the one switch.
  `ONLINE_JETS` in `sortie-net` is a list of its own next to `sortie_sim::aircraft::JETS`, and a server gives no place to a jet
  outside it, whatever the client says. Missions, the campaign, dogfights and scripts refuse it too. The protocol is unchanged.
- **D-712: Thrust vectoring got sideways turn and a split between the two nozzles as an option** (`EveryWay` in `propulsion.rs`).
  The F-22A does not have it and takes the same path as before. In models the nodes are `nozzle_L` and `nozzle_R`, whose origin
  is the pivot; flames turn with them.
- **D-713: Canards are an optional part of the aerodynamics** (`canard.rs`), with their own lift curve, actuators and mixing.
  Nodes `canard_L` and `canard_R` turn about a hinge that points to port. `unchanged_test.rs` compares the flown path of the
  five older jets with that of commit b5c0d81.
- **D-714: Its engines give up near Mach 2.7, not its airframe.** Thrust falls once the air at the compressor's face passes about
  250 C, and a limit on the pressure there holds the speed down low. Both are estimates. Without the second it went Mach 1.76 at sea level.
- **D-715: A jet without weapons shows no weapon anywhere.** No armament or countermeasure panel in the cockpit, no arm state or
  flares on the HUD, and a page with canards and nozzles where others list their stores. Keys for weapons answer "THIS JET IS UNARMED".
- **D-716: The alpha of a livery's picture is the share that is paint.** Liveries only replaced the colour, so bare metal looked
  like grey paint. Older liveries are opaque and look as before. Only High reads it.
- **D-717: "SORTIE" under the canopy rail is geometry on High.** Letters 5 cm tall would be four texels high in the
  atlas. As thin plates they are sharp and take the livery's colour. On Potato a speck in the picture stands for them.
- **D-718: The stars of Aquila on its back come from the game's own star table** (`data/sky/stars.csv`, Wikidata, CC0), projected about
  Altair, scaled and turned to fit the wings. Their places relative to each other are the real ones as seen in the sky.

## Radar echo, stealth and chaff (2026-12-24)

The whole of it is in `docs/radar-plan.md`.

- **D-721: A radar sees as far as the echo of its target allows.** This replaces D-565. The range goes with the fourth root of the
  radar cross section and stops at the old 35 km. Every jet but the F-22A and F-35A is above that limit from all sides, so fights
  between the older jets are seen as before.
- **D-722: The echoes are estimates**, in `stores.ron` because the bays that spoil them are there. The two nose figures are the
  usual unofficial ones; side, tail and open doors are guesses.
- **D-723: Until a seeker can see a stealthy target, the missile is guided as if its seeker were still off.** Otherwise every
  AIM-120 would give up after 4 s of seeing nothing, with the launching jet's radar still on the target.
- **D-724: One press releases a flare and a bundle of chaff.** The cockpit's button says `CHAFF FLARE`, and its chaff counter
  never moved. There is one count now, no new key, and nothing new on the network. Real jets can release them separately.
- **D-725: Chaff works only across the missile's path and beside the jet.** One look in ten a second may take the strongest
  cloud, with a chance of 1% at equal echoes that was tuned until a quarter of perfect defences failed.
- **D-726: A pilot who hears a radar missile stays across its path.** Computer pilots broke off inside 4.5 km as if it were a heat
  seeker, and so turned back into its view. In "Long range" the computer in the player's seat now wins 24 of 24 flights; it won 5
  of 24 before. The attack autopilot of the tests comes from another side on each pass, because it could repeat a failed one for ever.
- **D-727: Network protocol 10 and film format 2.** The bytes are the same, but an older version would see other contacts, and
  an old film would play out differently.

## Crashes, ejection and harder flying (2026-12-24)

- **D-730: A centred stick asks for +1 G at any bank.** Before, it asked for the weight's share, so a jet on its back flew on
  level by itself. Now a steep turn loses height unless one pulls, and an inverted jet curves down unless one pushes. The F-16's
  flight manual, in its Falcon BMS edition, says so ("attempts to maintain 1g flight regardless of flight condition"). For the F-15C, F/A-18C and F-22A no
  public source of this detail was found: the same law is an estimate. The F-35A keeps its nose where it points, because its
  makers call it "naturally a pitch-rate-command system" (Canin, "Tailored to Trap", Avionics, December 2012).
- **D-731: Engines go out in long negative G where a limit is published**: 10 s in afterburner and 30 s without for the F-16C
  (Falcon BMS edition of TO 1F-16CM-1), 10 s for the F/A-18C (A1-F18AC-NFM-000) and the F-15C (quoted second hand from the F-15E's manual). They
  light again by themselves. The F-22A and F-35A have no published limit, so they have none here.
- **D-732: Damage bends the flight.** A torn wing stalls sooner and drags more, half a tail rolls the jet, and lost hydraulics
  slow the surfaces to a quarter. All sizes are estimates. An undamaged jet flies exactly as before: the F-35A, whose law
  did not change, still has the figures of commit b5c0d81 in `unchanged_test.rs`.
- **D-733: Computer pilots move the gunsight along with 88 to 95% of a target's turn.** The old law made them pull a little too
  little in turns; with the new one they hit a hard-turning jet five times as often as a straight one. The share was tuned
  until turning was a defence again.
- **D-734: What touches the ground is the hull itself.** `tools/aero/hulls.py` now also writes the 15 to 20 points of each model that
  stand out farthest. They meet the ground one by one with push and friction, up to twelve in a tick. The belly spring and the
  wingtip check are gone. The boxes stay for buildings, trees, water and other jets: their corners stick out of the real shape by up to
  0.5 m, and scraped the runway in normal landings.
- **D-735: A leg folds deep in its stroke.** Land jets are designed for 3 m/s at landing weight (MIL-A-8862). Here a leg
  bears 5.5 m/s, and 7.5 m/s on the F/A-18C, which is built for decks. Each leg is judged by itself. What they bear beyond the design
  figure is an estimate.
- **D-736: Sliding wears a jet away.** 12 kJ for each kilogram destroys it, so a belly landing at 70 m/s costs about a quarter to a half.
  A jet that slides on its canopy kills its pilot. Water brakes harder, lets the bow ride up while it is fast, and
  floods the engine; a jet put down gently floats for a while and then sinks (D-746). All of it is estimated.
- **D-737: Wrecks stay for the flight, six at most.** They slide and tumble with the same physics until they lie still on points all round their middle, burn for 150 s and then
  smoulder. In water nothing burns. The oldest goes first. Nothing breaks off. Server and client keep them by themselves; the
  protocol only carries which legs are folded and whether a jet is empty.
- **D-738: Computer pilots turn away from a jet they are about to hit, and level off in time.** Jets now collide in the air. They look
  1.6 s ahead and keep 28 m. They also count the height that a dive costs, and roll upright before they pull.
- **D-739: The seat follows the published table of the ACES II** (height by pitch, bank, speed and sink rate). `needed_height_m` is within 10%
  of seven of its rows, and 600 knots is the fastest. The F/A-18C and F-35A have Martin-Baker seats; that they need the same is an estimate.
- **D-740: Network protocol 11 and film format 3.** The flight itself changed and there is one more switch, so older films no longer play.
- **D-741: A missile defence flight also ends when the enemies have no missiles left.** One of them can lose its way without ever
  following the player, and then the mission never ended. Scripts can read `ctx.enemy_missiles`.
- **D-742: The last seconds start only when nothing helps.** Near the ground the real flight model flies nine ways out, one in each tick,
  over the ground as it is and over ground 2 m lower. Only if all end in a deadly crash does the scene begin. Tests fly low over hills,
  pull out of dives, land with and without wheels and take off, with every jet: the scene never starts when the pilot lives.
- **D-743: The scene is fear, not panic.** Every view cuts to the cockpit and the HUD goes. The breath and heart quicken, the eyes go between the
  ground and the instruments, both hands haul at the stick, the alarm hurries and the shaking grows. The player still flies. No voice,
  no injury, no jokes. At the impact picture and sound end in the same frame, 3 s of black silence follow, and the debrief fades in.
  Times and strengths were set by eye. **Settings > Pilot > Last seconds** turns it off.
- **D-744: Backspace, held for 0.5 s, ejects.** `K` and `M` were taken. The push shown is 12 G, the figure published for the ACES II. The
  screen goes dark after 0.4 s with the scene on or off, because there is nothing to fly any more. The debrief says whether the pilot lived and why.
- **D-745: The empty jet belongs to the player's own machine once the player flies again.** Online each machine flies it on by itself, as with
  wrecks. Computer pilots do not eject.
- **D-746: A ditched jet fills with water in 14 s** (estimated) and goes under after 8 to 24 s, depending on the jet. A card names the key to
  eject. What an engine has left below 5% health counts the water, so the network needs no new field.
- **D-747: The pilot feels the ground.** The push of the ground on the hull counts in the G reading, up to 3 G. Harder than that is a blow.
- **D-748: Smoke and dust fade close to the eye**, because one flat picture there covered the whole cockpit.
- **D-749: `--crash-demo belly|wreck|water|dive|eject`** shows each ending, for pictures and to try it. It draws no HUD.

## Nordland, a map with a sea (2026-12-24)

- **D-760: Nordland is baked by a script of its own**, `scripts/fetch_nordland.py`. It borrows what fits from `fetch_terrain.py` and leaves
  that and Sierra alone. Heights are Kartverket's NHM, colour is Sentinel-2 cloudless 2016 (the only year under CC BY), land cover and
  water are ESA WorldCover 2021. Its UTM formulas agree with Kartverket's transformation service to under 1 mm at four points.
- **D-761: Height sample 0 is the sea, exactly 0 m.** Dry ground starts at 0.6 m (our choice), so no land shares the sea's height. What is
  sea comes from the land cover together with the heights: WorldCover alone takes asphalt for water, and the heights have holes at sea.
- **D-762: The height server sends sparse TIFF files.** Pillow reads the file's header as heights where a tile is missing, so the
  script has a small reader that marks those tiles as empty.
- **D-763: A lake is the water whose neighbours differ by less than 0.25 m.** It gets one level. Rivers that leave it stay on their slope.
- **D-764: The shore along the east and south edge is invented.** Beyond the map there is only sea, so land there goes down to it over about
  10 km, valleys first. Lakes on ground that slopes for this reason are left out; the largest is Storglomvatnet beside Svartisen.
- **D-765: The runway is not the real one of Bodø.** It lies at x 3600, z 11150, heading 073, because the base's buildings need 446 m on its
  south side. Of the places tried this one is dry throughout, needs 1.7 m of levelling on average and has 10 m or more of room
  under a 3 degree approach at both ends. The real runway is painted over with grass.
- **D-766: Colours are graded with two reference tones**, woods and bare rock, matched to the same classes in Sierra. The sea has one deep
  blue, so the seam of the mosaic is gone; pale shallows are kept where the satellite saw them. Water is alpha 0 exactly where land use says Water.
- **D-767: On the 80 m map ridges keep their own height** instead of an average, which cost summits up to 39 m. An island smaller
  than the grid keeps one point.
- **D-768: The licence of the colour layer is taken from the layer itself.** EOX's WMS capabilities (read 2026-12-24) say of
  `s2cloudless`, "layer for 2016", that it is released under CC BY 4.0. Their general licence page of the same day describes only
  non-commercial and paid use and does not mention 2016. We use the 2016 layer only, with the wording that its entry gives.

### The sea of Nordland

- **D-770: The sea is compiled in, not switched on.** `GroundLook` (`sortie-render/src/sea.rs`) puts definitions in front of the terrain and
  sky shaders of a map with `sea_level_m`. Sierra and Vale get the same shader text as before, so their pictures and cost cannot change.
- **D-771: Terrain and sky draw the sea with one function** (`data/shaders/sea.frag`), from world position and pixel size, never from texture
  coordinates of a map. That is why no line shows where the map ends. The surface is flat on every tier.
- **D-772: Waves too small for a pixel become roughness.** The wave patch keeps the squares of its slopes; their average in the mip chain,
  less the square of the average slope, is what was lost. It widens the glitter and dulls the mirror (Bruneton et al. 2010, eq. 26).
  Steepness is that of a wind of about 7 m/s (Cox & Munk 1954). The waves of the patch follow k^-4 (Phillips 1958).
- **D-773: The shoreline comes from distances, not from texels.** The spare alpha of the surface map holds the metres to the shore, worked out
  from the land use when a map loads. It costs no memory, has no steps, and also gives shallows, wet rock, a broken swash line and
  calmer water behind land. There is no depth data: pale shallows are a guess from the distance to land.
- **D-774: Where coarse ground rises out of the sea before the shore, it is drawn as wet rock**, near the camera. Otherwise the water would
  climb hillsides on Potato, whose finest cells are 80 m.
- **D-775: The Nordic haze is a measured clear day.** Its optical depth is 0.048, as measured at ALOMAR, Andenes, in the first days of July 2005
  (AMS conference paper 120185); the yearly mean there is about 0.1. That gives 85 km of visibility. ESTIMATED: the scale height of
  1,500 m, the humidity and the height of the cloud base.
- **D-776: Lasting snow shows from 450 to 700 m on a Nordic map**, not 2,550 to 2,850 m. Bushes and rocks there have their own colours, by eye.
- **D-777: Plants and rocks keep one land-use texel away from water** on maps with a sea, since the drawn shoreline is smoother than the texels.
- **D-778: The sun's glitter is held back** (`g / (1 + 0.55 g)`), because the real one would burn out every wave in it.

### Flying and fighting in Nordland

- **D-780: The sea is water to the simulation, also beyond the map.** A jet put down gently floats and then sinks (D-746), for the
  player, computer pilots and the server alike. This replaces a check in the game's session that wrecked it at the first touch.
  The trees that stop a jet keep off the shore like the drawn ones (D-777), by the same function.
- **D-781: `--map` chooses the map of the first flight**, so that a start on any runway can be photographed and tried from the command line.
- **D-782: Nordland's three fights are not in the campaign.** It is written for the Sierra and the Vale. Its test now asks for every
  fight of those two maps.
- **D-783: Mission 18 is flown by a rule, not by a model of a radar.** Above 700 m for more than 8 s in all, the radar has the jet and two
  fighters come. The mission says so in its briefing. 700 m is about the height of the walls of the fjord.
- **D-784: Raiders are `escorted` aircraft of the enemy**: they fly straight to their goal and never fight. Scripts get `escorted.first_m`,
  the way that the first one still has. They are F/A-18Cs, since the game has no bombers, and no ships are faked.
- **D-785: "Dusk" in Nordland is the midnight sun**, and "Dark night" is a twilight. The skies keep their dates in June and August, and
  the sun is worked out for 67.4 degrees north, where it does not set in June. That is right, so no sky was changed.

## Racing the moon, an eclipse over the Sierra (2026-12-25)

- **D-790: The eclipse is fictional, its numbers are borrowed.** Mach 2.05 is what Concorde 001 flew on 30 June 1973, and 74 minutes of
  totality what it got (Beckman et al., Nature 246, 72, 1973). The moon is 1.076 times as wide as the sun, as over Mauritania that day
  (NASA path table, 10:43 UT). The shadow is 12 km wide instead of 247 km, and 74 s stand for 74 min, so that it all fits on the map.
- **D-791: The shadow belongs to the mission file** (`eclipse`), at the height of flight, in a straight line at constant speed. Everything
  follows from the mission's time and the place of the jet (`sortie-core/src/eclipse.rs`), so films need nothing new.
- **D-792: A mission can bring its own jet** (`aircraft`). This is the only way for a jet for free flight only into a mission (changes D-711).
  The choice in the Hangar stays as it was. The campaign leaves such missions out.
- **D-793: The whole picture darkens by what the player's jet sees.** Ground outside the shadow darkens with it; the shadow's edge is
  shown by a glow all round the horizon, not by a line on the ground. In totality 3% of the daylight is left (estimated): far
  more than in truth, because the eye adapts and the instruments have to be read.
- **D-794: The eclipsed sun is drawn 2.6 times its size**, as large as it feels. The moon at night is drawn 1.6 times.
- **D-795: The song comes from the player's own folder** and is not shipped, because it is under copyright. The edits of the Concorde
  flight use remixes of "On the Floor" with hardtekk. The game finds the drop itself (the largest lasting jump of the bass) and holds
  the song until the shadow is as far away in time as the drop is into the song. If the jet enters sooner or later than expected, the
  song goes to the drop at that moment.
- **D-796: The mission starts in the air, 12.5 km ahead of the shadow's middle, and ends on the runway.** Takeoff was tried and taken out at
  the owner's wish. After the 74 s the shadow speeds up (120 m/s2) and runs off ahead. In
  a test run the sun was still covered 10 s later and full daylight was back by 21 s.
- **D-797: When the sun goes out, the flyby camera takes over in slow motion for 16.5 s**, with three passes: close by, across the burning
  horizon, and over the camera's shoulder into the black sun, where it stays. It is the view of the `V` key with other numbers: that one stands still, so a
  jet at Mach 2 is gone in about a second; this one falls back along the jet at a fraction of its speed and is slowest where the
  jet is nearest. A film of ten shots cut to the beat was too abrupt for the owner, and they
  preferred a pass-by to the one slow move round the jet that came next. An autopilot
  holds the jet in the shadow and the seconds count. Space or the camera key ends it. The sources of the flight of 1973 stand in
  D-790 only, not in the game.
- **D-798: The song's first strong drop counts**, not its strongest. In the owner's file the game first took the one at 69 s; the first is at
  about 23 s. If the drop comes up to 4 s before the shadow, the film begins with it, and the last of the sun fades in its first second.

## Reference pictures of the sea (2026-12-25)

- **D-799: The picture `nordland-sea` may have 2% outliers, all others still 0.5%** (extends D-032). The reference comes from Mesa 26.3 with
  LLVM 23.1. The CI server's llvmpipe with LLVM 20.1 has 1.36% (GL) and 1.18% (GLES) of the pixels off by more than 8/255, at most 39, mean
  0.83: small waves are filtered a little differently and their glitter shows it. The limit for the mean stays at 1.0.

## The Vale is gone (2026-12-25)

- **D-870: The invented map, the Vale, is removed at the owner's wish,** with the generator that made it (replaces D-080 and D-081 as far as they
  speak of it; it stays in the git history). Two real maps are left, and the work goes into those.
- **D-871: Its two fights moved to Nordland:** the sweep over the Vestfjord, and the depot at dawn on the coast north-east of it, reached low
  over the sea from the west. The campaign still has ten flights. A film saved in the Vale can no longer be played, and says so.

## Lamps that light jets and people (2026-12-25)

- **D-840: The strongest lamps near each object are picked on the processor** (`near_lamps.rs`): four for each jet or person on Medium
  and High, two on Potato. The ground keeps its own sum over all lamps of the base (`base_lights.frag`), with the same strengths; a test
  compares the two lists. A lamp counts in full only when it is 1.6 times as strong as the first one left out, so none switches on
  or off while a jet rolls.
- **D-841: Potato lights jets at each vertex and people on the processor**, where their vertices are moved anyway, so everybody still
  goes in one draw. Medium and High draw each person alone at night, and only there: at most 20 more draws.
- **D-842: A lit reheat is one orange lamp for each jet**, a third of the way down its flames, with 250 on the scale where a flood light
  has 1,500 (estimated, no measurement was found; 420 lit the runway too evenly and too far). It also lights the ground and buildings, up
  to a height of 150 m. From the seat the player's own jet is not drawn, so its flame is told to the renderer with the landing light.
- **D-843: The landing light lights others, not the jet that carries it.** Its narrow beam would paint the belly white, because nothing
  keeps it off. Potato counts it as one more lamp with the mean light over nose, tail and wing tips. Only the player's jet has a beam.
- **D-844: Lamplight passes through things.** No depth map is drawn from the lamps, so a hangar or a wing does not shade what is
  behind it, as was already so on the ground. In the cockpit lamps reach what stands above the sill only. The rim there is
  almost black, so it takes 2.2 times the light, or nobody would see it.
- **D-845: People cast one shadow in their own shape**, on Medium up to 45 m and on High up to 80 m, at most 16 at a time. It
  falls from the sun, the moon or the strongest lamp, whichever leaves the darker one. Where two are alike neither shows, so that a shadow
  fades over instead of jumping. All are drawn into one mask on level ground: two draws, and 8 MB of textures on High.
- **D-846: A person in the shade of a building or a jet casts no shadow of the sun.** Buildings and parked jets are tested on the
  processor, the nearest flying or rolling jet by its own mask, on High.
- **D-847: By day nothing changes but people's shadows.** The list of lamps is empty below 2% of the night's light, and the shaders skip it.

## Ships off Nordland (2026-12-25)

- **D-830: Where a ship is follows from the clock alone.** A course is a list of corners, rounded to the turning circle of the ship. Place,
  heading and roll come from the mission time (online the server's), so films and all players see the same. The only state is the harm:
  strength left, where and since when it burns, since when and to which side it sinks (`sortie-core/src/ships.rs`).
- **D-831: Each map may have a `ships.ron`; a mission with its own `ships` replaces it.** Nordland has two cargo ships, three fishing boats and a
  warship on closed courses. A test follows every course and wants open water all round, four half lengths wide.
- **D-832: Three designs of our own, made by `tools/blender/ships.py`,** with no real ship's name, number or flag. Four levels of detail with
  colours per vertex and no textures. Potato never takes the finest. All sizes, speeds, motions and strengths are estimated.
- **D-833: The solid parts of a ship are at most eight boxes.** The same boxes stop jets, shells and bombs, and cast the shadow and the mirror image
  on the water. The hull boxes do not shade the ship itself, because a real hull has no such corners. A jet that touches a box is lost.
- **D-834: The hull is cut at the drawn sea in its fragment shader** and drawn a few depth steps nearer than the water, so the waterline does
  not flicker from afar. The wake is one strip per ship, all in one draw: churned lane, bow wave, and feathers inside Kelvin's
  19.5 degrees. Within nine ship lengths low puffs of spray stand at the bow.
- **D-835: Smoke, flames, foam and spray are worked out from the clock,** without a memory, so a film may jump and a player who joins late sees them.
- **D-836: Lamps and windows come on when the sun is below 7 degrees.** The side, stern and masthead lights shine in the arcs of the rules of the
  road at sea. They are drawn by the pass for the lamps of jets.
- **D-837: A Mk 82 on the deck takes 55% of the warship's strength,** so two sink it; so do 450 rounds of 20 mm, and any mixture. It burns after the
  first, leans and settles by the stern after the last, and is gone after 200 s. It does not shoot. All of this is estimated.
- **D-838: Online the server tells the harm of a ship when it changes, and all of it to those who join** (`ServerMessage::Ship`, protocol 12). Ships are
  whole again each round. The format of saved films goes to 4, because flights over Nordland now play out differently.
- **D-839: Mission 22, "Before the fjord":** sink the warship within 13 minutes, before it reaches the skerries. Two rookies guard it. Sinking a
  fishing boat or the cargo ship loses it. In its test the computer wins 4 of 4, after about 460 s and 5.2 km short of the fjord.

## Weapons that explain themselves (2026-12-25)

- **D-872: A trigger that does nothing says why,** and an AIM-9 waits for a lock (Settings, Interface, can turn that off). With no weapon chosen
  the trigger picks one. Missions that begin in the air start with a fitting weapon and, if the radar sees one, a locked enemy.
- **D-873: The HUD shows more than the real one:** other radar contacts, cues, hits and an arrow to a target out of view, and its gun sight
  leads the target. "Minimal real" and "Real LCOS" bring back the F-16's own.

## Detailed ground and terrain packs (2026-12-25)

- **D-851: The ground has a shape between the height samples** (`sortie-terrain/src/relief.rs`): gullies down the slopes, broken rock on
  steep faces, hummocks on flat land, all from one table that tiles. `height = flat + freedom * (bicubic - flat + shape)`. Freedom is 0 on
  airfields and water and fades out at shores, so runways stay as flat as they were. The simulation, a server without a picture and the
  renderer all use this one function. The height of the ground therefore changed, and the network protocol went from 11 to 12.
- **D-852: Near the camera the ground is made of materials, the photograph is only its tint.** Eight photographed CC0 surfaces of Poly Haven,
  chosen by land cover, slope, height and moisture. Each pixel shows the strongest one or two, blended by their heights. Steep ground is
  textured from the side. Brightness, height and slope share one texture, so a material costs one read.
- **D-853: Fine ground comes in chunks built on two worker threads** as the camera nears: cells down to 2.5 m on High, 5 m on Medium, 20 m on
  Potato. The quadtree behind them is unchanged.
- **D-854: The sun is taken out of the photographs** (`scripts/delight_albedo.py`): shading and mountain shadows are fitted from the height
  data and divided out, because the game lights the ground itself.
- **D-855: Roads and streams are a map of distances** (`ways.png`, `scripts/fetch_ways.py`), so their edges and lane lines stay sharp at any
  distance. Nothing grows on them.
- **D-856: The terrain shader is split so that the Iris Xe runs it 16 pixels wide.** The driver falls back to 8, at about half the speed, when
  too many values are alive at once. Airfield paint (`AIRFIELD`), pack tiles (`HD_TILE`), land away from the sea (`DRY`) and open water
  (`OPEN_SEA`) are program variants of their own, and
  `terrain.frag` finishes each step before the next one reads its textures. Keep it so: a value kept across the material reads can undo it.
  The light of reheats (D-842) is only in the `AIRFIELD` programs, and ground within 300 m of a burning one is drawn with them.
- **D-857: A pack is one file, `.sortiepack`**: a header with version, length and checksum, a description with its credits, an index,
  then tiles with a checksum each. Tiles are read and decoded on worker threads into a fixed amount of memory (96 MB on Medium, 224 MB on
  High), at most one upload a frame.
- **D-858: What is in the packs.** Sierra: USGS 3DEP heights, USGS orthophotos, USA Structures buildings. Nordland: Kartverket's NHM heights and
  N50 buildings; no colour, because no finer free one was found (the later Sentinel-2 mosaics of EOX are non-commercial). Buildings are boxes
  with a roof.
- **D-859: A pack changes the picture only.** The simulation always uses the heights of the game, so missions, films and online flights are the
  same with and without one. Where the real ground differs, the picture follows it by a few centimetres on flat land and up to some metres on
  steep faces. Potato ignores packs.
- **D-860: Packs lie in `packs/` in the player's folder** and are switched on and off under Settings > Packs. They are installed by putting
  the file there or with `--install-pack FILE`. The game does not download them itself: that would need a new crate for HTTPS. The page
  shows the address and the folder.
- **D-861: The colour of a pack is read after the materials are chosen, and its programs were tried out one by one.** The map decides what the
  ground is made of, the pack only tints it: chosen by the fine photograph, dark trees made green blobs. `LATE_TONES` and the two ways to
  write the slope in `terrain.frag` give the same colour and differ only in the registers they need. With them every pack program but those of
  the airfield runs 16 wide on the Iris Xe; the airfield falls back without a pack too.
- **D-862: The pack keeps the crags of the game.** Its samples are 2.5 m apart, so rock seen close up needs invented shape below that, on steep
  ground only.
- **D-863: Buildings give way to the map.** A real building that would stand on a road or stream of the game is moved by up to 12 m. If that does
  not help, or it stands in water, on ground below 0.5 m by the sea, or on an airfield, it is left out: 86 of 2,362 in Sierra, 573 of 4,251
  in Nordland. The centre of Bodø stays empty, because N50 has no single houses there.
- **D-864: Kartverket's heights are asked for at 1.25 m and averaged to 2.5 m.** Asked for at 2.5 m, the server answers from a copy with 10 m
  between samples, which showed as hatching on rock.
- **D-865: The letters of the game include æ, ø, å and ©,** for the names and credits of the packs.
- **D-866: Potato may go over 150,000 triangles in a low fight** (up to 201,386 measured). The owner chose to leave it; the frame times are in
  `docs/perf-log.md`.

## Two engines, and nozzles that move (2026-12-25)

- **D-810: Each engine of a twin has its own state**, `AircraftState::twin` (`sortie-sim/src/twin.rs`): speed, flame, nozzle, thrust, fuel
  flow, heat, health and starting. `AircraftState::engine` stays what everybody else reads: thrust and flow are the sum, the rest is the mean.
  Whoever writes to it changes both engines alike. The figures in the data files stay those of both engines together, and each gives half,
  so a twin with both running flies as before. `cargo run --release -p sortie-sim --example figures` prints the same table for all six jets.
- **D-811: Thrust off the middle turns the jet.** The arm is 0.68 m for the F/A-18C, worked out from NASA TM-107601: the engine meets the
  airframe 18.9 in beside the middle and 232.5 in behind the centre of gravity, turned by 1.98 degrees. NASA TM-110216 draws 0.71 m for a
  modified F/A-18. ESTIMATED for the others, as the model's nozzles lie: F-15C and XF-15 0.675 m, F-22A 0.665 m. The small side
  force of the turned engines is left out.
- **D-812: Nothing was added to the flight computers for a dead engine.** What they had, yaw damper and a rudder against sideslip, holds
  the jet with a small slip left over, and the pilot's pedal takes that away. No public source was found that says these jets do it by
  themselves. Mouse steering is a pilot, not a flight computer, so with one engine out it steps on the pedal too.
  Measured in the program with the other engine in burner, about 400 m above the ground: the worst slip is 3 degrees for the F-15C and
  5 for the F/A-18C near Mach 0.37, and 9 and 15% of the pedal hold it at zero near Mach 0.58.
- **D-813: Online, both engines of a twin are still one.** The messages have room for one engine and were not changed. Servers and clients
  therefore fly twins without D-810, so that nobody has to guess which engine was hit, and no jet is corrected for it. To change
  that, send both engines and drop the two places in `combat.rs` that clear `twin`.
- **D-814: One starter, one engine after the other.** The right one first (second hand, see `docs/reference-notes/cold-start.md`). Each engine has its own
  fuel and starter switch, and the checklist, the automatic start and the films know both. Films have format 4, since a twin that is hit
  now flies differently. One running engine gives full electrical power and hydraulic pressure.
- **D-815: The petals of the F-15C and F/A-18C are parts of their own** (`tools/blender/moving_nozzles.py`), 15 and 12 for each nozzle as on
  the F100 and F404, on every level of detail. The radii are ESTIMATED: from 0.33 to 0.49 m, and from 0.27 to 0.40 m. A rig may
  have 72 parts instead of 56, which is 216 of the 256 `vec4` that GLES 3.0 promises to a vertex shader. The flame is as wide as the nozzle.
- **D-816: Damage goes to the engine on the side that was hit**, for shells and for collisions. A hit within 0.15 m of the middle hurts both.
  A fire eats at the engine that is worse off. A blast hurts both, one somewhat more. Water fills both.
- **D-817: Two engines sound as loud as the one voice did**, since each has half of its power. At different speeds their tones beat. A dead one
  leaves the other alone. A heat seeker sees the mean of both, which is the same as adding up each one's heat.

## Wrecks in pieces, and the parachute (2026-12-25)

- **D-800: A jet breaks at seven places**: outer wings, both sides of the tail, one or two fins, and the nose. This replaces "Nothing breaks off"
  in D-737. `tools/aero/breaks.py` finds the lines from the collision hulls and writes `sortie-core/src/breakup/table.rs`, so simulation and
  renderer agree on them. The middle of a jet never breaks in two.
- **D-801: A part goes when it hits something itself or when a blow to the rest jerks it off.** The first takes 13.7 m/s, or 20 m/s for the nose:
  the speeds at which the part or the jet was lost before. The second takes a change of speed within one tick of 28 m/s for wings, 36 for the
  tail, 42 for fins and 55 for the nose. Water rips parts off from 95 m/s, or 28 m/s flat. The last six figures are estimates. A gentle
  belly landing stays far below all of them.
- **D-802: Pieces are pure followers.** They start with the jet's speed, tumble, bounce, slide and stay, and nothing that flies ever feels them.
  Only the seven bits of what is missing are state, so films, server and clients agree. **Network protocol 12, film format 4**; older films
  no longer play.
- **D-803: The models are cut when they load.** A second copy of each mesh is cut along jagged lines and closed with a dark face. A whole jet is drawn
  from the first copy, with the same pictures and cost as before; a broken one takes two draws, however many pieces there are. Its wings do not bend.
- **D-804: On Potato only a lone wreck is drawn in full.** With more broken jets in view the nearest gets the second model (about 7,600 triangles)
  and the others at most the third (about 2,000). Five wrecks in full went over the limit of 150,000 triangles. The figures are in `perf-log.md`.
- **D-805: An ejection is seen from outside**: canopy, seat with its rocket, drogue, pilot, parachute, and the parachute falling over downwind. The
  times are published for the ACES II; sizes, masses and sinking speed are estimates
  ([notes](reference-notes/crashes-and-ejection.md)). Who lives is still decided by D-739 alone. All ejections of a frame take one draw.
- **D-806: Computer pilots eject**, which replaces the end of D-745. Seven of ten leave a jet that was shot down, 0.7 to 2.3 s after the hit, if it is
  40 m higher than the seat needs. Both figures are estimates. The choice follows from the number of the jet, so films repeat it.
- **D-807: After an ejection that the pilot survives, the view goes along with the parachute** before the dark of D-743 and D-744. It lasts 14 s, longer
  if the pilot is below 55 m, and ends 4.5 s after the landing. A new press of the eject key ends it. Who does not survive sees the dark at
  once, and so does everybody with **Last seconds** turned off. The debrief is unchanged.
- **D-808: Nobody steers the parachute.** It drifts with the wind of the flight. The flight is over by then, and there is nothing to land for.
- **D-809: `--crash-demo` also knows `wrecks`, `chute` and `splash`**: five wrecks together with a computer pilot who gets out, and an ejection seen from
  outside from the first moment, over land and over a lake.

## Take-off and landing online (2026-12-25)

- **D-820: The host chooses where players begin**: in the air (the default, as before) or on the runway. A map without an airfield has only
  the air; the menu says so and `sortie-server --start runway` refuses to run. AI pilots always begin in the air.
- **D-821: Players line up in one half of the runway**, right of the centre line, 50 m apart, the foremost first. With one airfield blue has one
  end and red the other, so two who take off towards each other pass 22 m apart. With two airfields each side has its own; no map
  has two yet. Without sides the end with fewer jets is taken. A place counts as taken if somebody will be there within 8 s. Who finds
  none for 10 s begins in the air.
- **D-822: A jet on the runway is safe until it rolls 6 m, reaches 5 m/s, shoots, or 20 s have passed.** Shots and blasts do nothing to it, missiles do
  not see it, AI pilots leave it alone, and jets pass through it. It lasts up to 40 s while another jet is within 25 m, so that two
  that overlap do not blow up.
- **D-823: Stopping on the airfield gives everything back after 12 s**: fuel to the level of the start, all weapons, flares and repairs. The server decides.
  A hit or a movement begins the time again. A jet with a broken leg cannot be repaired. 12 s is a choice for play, not a real time.
  It works in both kinds of start.
- **D-824: The owner's record carries the state of the tyres while there is weight on the wheels.** Their bend and the pressed struts decide where a
  braked jet comes to rest. Without them, prediction would creep away from the server and be pulled back. In the air it costs nothing.
- **D-825: Each command names the aircraft that it is for**, in 5 bits. A jet that began on the runway holds its brakes until the first command for
  itself arrives; otherwise it would start with the throttle that its pilot held in the last one. Server and client use the same rule.
- **D-826: Other jets' struts are not sent.** They follow from the ground under the wheels. The angle of the nosewheel is sent, with 6 bits.
- **D-827: The protocol version is 12.** The packets for the list of games and for a refusal keep their layout, so that older programs still read
  "The server runs a different version of Sortie."
- **D-828: When a client sets its clock, its jet goes along**, and the server says so when commands come too early. Before, a jump of the clock put the own jet
  back by its way in one round trip (38 m at the 99th percentile while rolling, at 300 ms and 5 % loss; now 6 and 15 mm in two runs). And a client more than one
  second ahead was told that it was late, so it ran away for good.
- **The parking brake works online** (part of D-828). The battery, generator, starter and fuel switches still answer "Not available online".
- **D-829: `sortie-tools online-trip` flies the proof.** Two computer pilots play over real UDP sockets on 127.0.0.1, through a made-up bad link with
  delay, jitter and loss. Both take off, one lands and is rearmed, and it prints how far jets are from the server's.

## Downloading and installing packs (2026-12-25)

- **D-880: The game may download packs, after a click** (replaces the last part of D-860). `sortie-fetch` does HTTPS only (plain HTTP to this
  computer, for tests), follows redirects, resumes, and sends no name, version or system: the User-Agent is `downloader/1.0`. It blocks, so
  it runs on its own thread. New licences in `deny.toml`: ISC, BSD-3-Clause and CDLA-Permissive-2.0, all permissive.
- **D-881: Downloads and dropped files are handled on threads of their own** (`installs.rs`), so no frame waits. A download goes to a `.part`
  file in the packs folder, is checked part by part, must be for the map asked for, and is renamed; a damaged one is deleted. A dropped
  song is copied and never replaces a different one of the same name. Packs are published as a release with the fixed tag `packs-1`.
  `SORTIE_PACKS_URL` points the game at a test server, and `--drop FILE` acts as a drop on the window.
- **D-882: One line in the main menu and above the missions mentions a map's missing pack,** on Medium and High only, never in flight.
  `Del` on it, or a switch under Settings > Packs, removes it for good.

## In-game delta updates and Sortie Setup (2026-12-25)

- **D-885: `sortie-update` implements per-file delta releases without adding new third-party dependencies.** Each platform ships
  `sortie-<platform>.files` (every shipped file compressed individually with zlib via `flate2`, already locked for `png`) and
  `sortie-<platform>.manifest` (RON: format, version, platform, and per file: validated relative path, size, SHA-256, byte offset,
  compressed length, executable bit). SHA-256 is pure-Rust FIPS 180-4 (`sha256.rs`). Adjacent needed byte ranges are coalesced and
  fetched with `sortie-fetch`, decompressed with strict size and SHA-256 checks into `.sortie-update/stage/`.
- **D-886: Updates swap through a persistent journal (`journal.ron`) with automatic rollback at every phase.** Old files are moved into
  `.sortie-update/backup/` before staged files are moved into place; `rollback` restores every backed-up file idempotently after a power
  cut, locked-file error, or crash before the new version reaches the main menu (`confirm_launch`). Player config and packs
  (`~/.config/sortie`, `%APPDATA%\sortie`) are never touched.
- **D-887: In-game updater checks once at startup on a worker thread (opt-out in Settings > Updates), never during a flight, never
  without a click.** Online version mismatches also link to Settings > Updates. Writable installs (Windows Setup, Linux `~/.local`,
  unpacked `.tar.zst`) update in place; AppImage, Flatpak and system `.deb` installs notify and open the GitHub release page.
- **D-888: `sortie-setup` replaces Inno Setup on Windows and adds a Linux setup program.** Drawn with `ab_glyph` (embedded B612 font)
  onto an SDL2 software canvas so it needs no OpenGL. Uses `sortie-update` and `sortie-fetch` to install, registers Start Menu /
  desktop shortcuts and per-user Windows `HKCU\...\Uninstall\Sortie` (no admin rights), handles `--uninstall` and `--apply-update`
  swap-helper duties, and packs delta releases (`--pack-release`). A full offline `.zip` (Windows) and `.tar.zst` (Linux) remain available.

## Warships that shoot back (0.6.0, 2026-12-25)

- **D-900: A warship has a radar, one missile in the air at a time, and two 20 mm guns** (`sortie-sim/src/ship_defence.rs`). `guard` in `ships.ron` or
  a mission says whom it shoots at: `Peaceful` (the default), `WhenHit` (every jet, from the first hit) or `Enemy` (the player's side).
  The warship off Nordland is `WhenHit`, so whoever leaves it alone is left alone. Mission 22 keeps its peaceful one and its balance.
- **D-901: The missile needs the light of the ship's radar until it hits.** Behind a hill, low over the waves, or once the ship is sinking, it
  goes blind. Chaff and a turn across it work as against an AIM-120. The warning receiver hears the ship from 35 km and the missile from its
  launch. Mass, size and warhead are the published ones of a RIM-7M; thrust, drag, 22 g and the reach of 11 km are estimated.
- **D-902: Low and fast is the way in.** The radar sees 22 km, but a jet below 40 m only within 4 km. The crew needs 8 s to fire, and nearer
  than 1.8 km the missile is of no use, so a jet at 270 m/s gets through. All four figures are chosen for the game. In the tests a pilot who
  comes in low wins mission 23 in 8 of 8 flights, and one who dives from 1,500 m is shot down.
- **D-903: The guns fire by the clock of the ships,** 0.9 s in every 2.6 s, so every machine of an online game shows the same bursts without a
  message; the server alone counts hits and sends the missiles. Their aim wanders by 10 mrad (estimated). Rate and magazine are those published
  for the Phalanx Block 1. What a ship fires never hurts a ship. A pilot lost to a ship counts as a crash, and nobody gets the kill.
- **D-904: Network protocol 13 and film format 5,** because flights near a warship now end differently. Older films no longer play.

## Spoken radio calls (0.6.0, 2026-12-25)

- **D-910: The words are in `data/radio/lines.ron`, the voices are made offline.** `scripts/radio_voices.py` speaks every line and writes a small mono
  MP3. The game only plays files, with the decoder that it has for music, so there is no new crate and no speech program in it. A file is
  named after its words, so a changed line cannot play the old recording, and a test fails until the script has run again.
- **D-911: Two voices, both free for any use.** The wingman is Piper's `en_US-joe-medium`: recorded for speech programs, given away as CC0, and
  trained from a CC0 voice. The controller, who is also the instructor, is `en_US-libritts-high` (CC BY 4.0, trained from scratch), with five
  of its speakers averaged so that it is nobody's voice. Many other Piper voices do not qualify, because they were recorded or first trained under
  terms that forbid commercial use. Piper itself is GPL; it is a tool on the maker's computer, and nothing of it is shipped.
- **D-912: A speech recogniser checks each line** (Whisper `base.en`), after the sound of the radio set is put on it. The script repeats a line up to
  six times and keeps the attempt that was understood best.
- **D-913: One voice at a time.** Missiles and "check your six" cut everything else off. The rest wait, the important ones first, and lapse after 2.5 s
  (bandits), 5 s (kills) or 15 s (fuel, losses). The same call comes again after 3 to 120 s at the earliest, a hint after 30 s. While
  somebody speaks, jet, weapons and warning tones drop to 60 % and music gives way.
- **D-914: The wingman speaks while Viper 2 lives, the controller otherwise.** In training only the instructor speaks, apart from low fuel. A bandit is called
  once within 12 km, by the clock and as high or low, and again after a minute. Fuel is called at 20 %, before the alarm at 15 %. These
  figures are chosen for the game.
- **D-915: Online, only what the player's own jet knows is said**: missiles with their radar on, kills and low fuel. No calls about heat seekers or enemies
  behind, which would give other people's ambushes away.
- **D-916: Subtitles stand on the objective card,** with the name of the speaker. The instructor has none, because the hint that is read out is there
  already. Whoever turns **Flight hints** off hears no hints either. At 0 % volume the subtitles stay; **Radio calls: Off** removes both.
  Films and the scene of the eclipse are without radio.

## Weapons of others are heard (0.6.0, 2026-12-25)

- **D-920: Launches and guns of everybody else make a sound** (`others_fire.rs`): enemies, wingmen, other players and ships. It leaves where the weapon
  fired and arrives at 340 m/s, so it comes late, and whoever flies away faster than sound does not hear it.
- **D-921: Launches carry 8 km and guns 4 km,** at full loudness within 200 m. These figures are chosen for the game: in a real cockpit the
  own engine would drown nearly all of it. From the cockpit both sound dull. The volume is the one for **Weapons**.

## Packs with pictures (0.6.0, 2026-12-26)

- **D-930: Each pack has a page with pictures of the same place without and with it,** and an edge between them to drag. They are taken in the game
  by `scripts/pack_pictures.py` and lie in `data/pictures/`. Take them again when the ground changes its look. Installing by hand has its own page.

## Speed (0.6.0, 2026-12-26)

- **D-931: Every program draws once in the first frame,** outside the picture (`NOWHERE` in `renderer.rs`). Drivers finish a program when something is
  first drawn with it. Trees, bushes, ships, aircraft glass and parachutes did that in flight. A new pass whose things may come into sight later must
  do the same.
- **D-932: A program declares only the textures it reads, and all of them are bound whenever it draws.** Otherwise a driver may build it anew each time
  something else is left in the slot, as happened to the buildings and the cockpit.
- **D-933: Creating a render target leaves the bound one bound.** It used to bind the window, so the first frame with people was drawn past the
  picture on Medium and High.
- **D-934: Ground behind nearer ground is not drawn** (`sortie-terrain/src/horizon.rs`). The test only uses the lowest points of the ground in front, so
  it never hides what can be seen; two tests check that against lines of sight and against the shape of the fine ground. Quarters of a chunk
  out of view are left out too, and whole chunks have no skirts inside.
- **D-935: Potato morphs its ground over the last 23 % of each range** instead of 28 %, so that the ranges can be 6 % shorter. With D-934 this
  ends D-866: the eight low fights measured stay under 150,000 triangles.
- **D-936: A reduced 3D resolution is stretched with AMD's FSR 1** (`fsr1_easu.frag`, `fsr1_rcas.frag`, MIT, in NOTICE) in place of the sharpening of
  D-159. The picture is anti-aliased, graded and blurred before it, and the film's grain comes after it. Sharpening is at 0.5: AMD's 0.87 gave the
  picture more fine contrast than it has at full resolution. Potato has no sharpening, which costs a pass and brought the picture no closer to the full
  one. Its lowest automatic resolution stays 60 %.
- **D-937: Real FSR 3 waits for a Vulkan renderer,** because AMD's code runs only on Direct3D 12 and Vulkan. Vulkan would come beside OpenGL, which
  stays for old PCs; the game would choose at launch. Begin with a trial of ground, sky and one jet, and go on only if it is faster on a real PC.
- **D-938: The reflection of the cockpit in the canopy is drawn over six frames,** a sixth of the triangles in each, into a second picture that is shown
  when it is finished. It was drawn at once, every 12th frame and every 3rd while turning, and that frame took up to 60 % longer.
- **D-939: Equal vertices are joined when they are loaded or built** (`weld.rs`). The pilot had three for every triangle, and bushes six for a card of
  four corners. Shadow maps of the cockpit have shapes of their own with places only, a third of the vertices. No triangle changes.
- **D-940: A bush that is still wholly in the ground is left out in its vertex shader,** before its shadow is looked up.
- **D-941: The game can be played without its song** (changes D-305). The page that asks for it has "Play without the song", which is remembered. The
  airshow still opens the game once the song is there. New players stopped at that page, and a phone has no window to drop a file on.

## Android (trial, 2026-12-26)

- **D-942: The game is a library** (`sortie-app/src/lib.rs`) that the program and the Android app both start. `sortie-android` holds only `SDL_main`, which
  SDL calls by its name, and is the second place besides `sortie-gl` where unsafe code is allowed.
- **D-943: The app is built without Gradle** by `android/build.sh`, and `.github/workflows/android.yml` starts it on an emulated phone. SDL's Java files
  come from the `sdl2-sys` crate, so they always fit the library. The app needs Android 8 and OpenGL ES 3.0, and Automatic means Low on
  it. Its files are unpacked once after installing. If it stops while it starts on Medium or High, the next start goes back to
  Automatic. The automatic 3D resolution adapts on every level there, not only on Low.
- **D-944: `android/test.keystore` is public on purpose.** It lets one test build replace another. A release needs a key of its own, kept out of the
  repository.
- **D-945: Fingers fly with a stick that starts where the left thumb lands,** a throttle at the right edge and buttons beside it (`touch.rs`). Dragging
  elsewhere looks round, a tap works a switch of the cockpit. They change the frame of actions, not the bindings. A gamepad takes over
  when it is used, and the next touch takes back. `--touch 420` shows all this on a PC, for a screen of 420 dots per inch.
- **D-946: On a touch screen, menus and HUD go by the inch,** not by the number of pixels, as far as a page still fits. Texts that name keys are reworded
  from one table; a test fails when a mission names a key that is not in it.
- **D-947: On a touch screen a long menu list scrolls** under the finger and coasts after a flick, instead of being split into pages. A row is chosen
  when the finger leaves it without having moved, never when it lands. The overlay cuts the rows off at the edges of the list.

### Cockpit simulation, stage 0

- **D-948: Every control has a lasting id that says what it does,** the same in every jet whatever is printed there. The numbers `ctl_ns_<n>` (D-626)
  are gone. A script stops at a control without an id. Only covers end in `_guard`, so the guard channel is `guard_receiver`.
  Whether a control has a function no longer follows from having an id: `SIMULATED` in `cockpit_controls.py` lists those.
- **D-949: The nodes were renamed inside the baked models,** not baked again. The scripts were checked to build the same parts, decals and
  movements as before, and the models' binary data, with its hash, is unchanged. A new bake would have changed every texture for nothing.
- **D-950: `systems.ron` is a draft that nothing in the game reads yet.** Its loader checks what later stages rely on: the tanks add up to
  the fuel in `aircraft.ron` and balance at the centre of gravity, so a full jet flies as before; each source can carry the buses it names
  alone; something moves every surface that a jet cannot do without.
- **D-951: Sources for the systems were read as search extracts,** and `docs/reference-notes/cockpit-systems.md` says so for each. Power of generators,
  shares of tanks and radar ranges were not found in open sources and are marked `estimated`.

### Cockpit simulation, stage 1

- **D-952: `Panel` holds one byte for each control that does something,** in one list (`Switch`) for all jets. A number means the same in every jet; the
  stops of a control are matched to it by name, so jets may label and arrange them as they like. A stage that gives a control its function adds one
  row: id, stops, position in flight and parked. Controls without a function stay with the cockpit, which nobody else needs to ask.
- **D-953: A film keeps moves of controls, not positions** (format 6). Thirty minutes at 120 ticks a second would otherwise hold a copy of the whole panel for
  every tick. The knobs of the instrument lights and the HUD are on the panel now, so a film shows them as they were.
- **D-954: The setting Assisted / Full and its helper come with stage 2,** not stage 1. No switch exists yet that the helper would set, so
  the setting would have done nothing.

### Cockpit simulation, stage 2

- **D-955: A bus takes the first source that works,** in the order of `systems.ron`, and everything asks one question: has this device power?
  `AircraftSpec` carries its `systems.ron`, and online games compare that file too. Flight computer, engine control and the F-35A's electric
  actuators hang on the battery bus in every jet, so that a jet that has lost everything else flies as it did before. The battery's
  power in the files was raised to match and is an estimate.
- **D-956: After a flame-out only the emergency and battery buses live.** The emergency unit used to feed the whole jet; now screens, HUD, radar and weapons
  stay dark until an engine runs. In the air it still starts by itself.
- **D-957: A generator trips when its engine takes a hit** and comes back with the reset button, or by switching it off and on in a jet without one.
  An engine with less than 35 % health has no generator any more. Losses by place of the hit come with stage 11.
- **D-958: The helper owns the switches that 0.6.0 did not have,** and only until the pilot moves one; then that one is the pilot's until the next flight. It
  works on the panel before a tick, so films hold what it did and do not need it. The setting is "Cockpit systems" on the Interface page: Assisted is the default, Full
  leaves every switch to the pilot and the checklist names each that stands wrong. The automatic start calls the helper in Full too.
  Online the server keeps everything running until stage 12.
- **D-959: The ground crew brings a power cart** 20 s after the battery of a jet on chocks is empty, so a forgotten battery no longer ends the flight. The F-15C and the XF-15
  need EXT PWR at RESET to let it in.
- **D-960: New outside lamps get their places from the shape of the jet,** by rays against its model, not from new nodes: the models stay as baked. All
  of them, and the floodlights in the cockpit, are off in ordinary flight, so the picture stays that of 0.6.0. A dead jet's instrument lights are now dark.

### Cockpit simulation, stage 3

- **D-961: `fuel_kg` stays the sum of all tanks,** and `systems/fuel.rs` knows which tank it is in. Whoever changes the sum from outside (the server, the
  ground crew, a mission) need not know the tanks: they follow in the planned order.
- **D-962: The balance moves only by what differs from the planned order.** The figures of the flight model hold for a jet whose tanks empty as they should, so such a
  jet flies to the last bit as before. A shut valve, a hole in one wing or a stopped transfer makes it nose- or wing-heavy.
- **D-963: A leak empties the tank that was hit.** A holed wing stops leaking when it is dry; a hole in the body goes on to the next tank. This is the one change
  to fights: until the first leak opens, they are the same to the last bit.
- **D-964: Without pumps fuel still runs down to the engines** below 6,000 m, too little for the afterburner. With pumps an engine whose feed tank is dry drinks from the other's,
  without a switch.
- **D-965: The dump pipe hangs on the transfer line,** so the feed tanks are what is left. No jet here has a separate switch for a stop level.
- **D-966: Jets with tanks outside start with all tanks full.** Without them nothing changes. The F-16C's model has had wing tanks from the start, and its drag
  table counts them; the new loadout fills them. The F-35A and the XF-15 carry none.
- **D-967: The refuelling probe is a part of the stores model** that grows out of its hinge. The jets' own models stay as baked.

### Cockpit simulation, stage 4

- **D-968: Each hydraulic system has its own pressure,** from the engines that `systems.ron` gives it. A consumer on several systems gets 60 % of its speed from the best of them and
  the rest from their mean (estimated), so one lost system slows and only the last one stops. With all of them up the flight is the same to the last bit.
- **D-969: In every jet with hydraulic surfaces one system has an emergency pump.** That is published for the F-16C only. For the F-15C, F/A-18C, F-22A and XF-15 it stands for what
  windmilling engines and accumulators still give; without it a jet that has lost both engines could no longer be steered, which 0.6.0 allowed. An estimate.
- **D-970: The F-35A's surfaces need no pressure,** only power. They now move on the battery alone, before the engine turns.
- **D-971: A dead engine of a twin takes its system along.** Fights are the same to the last bit until the first engine dies.
- **D-972: A hit slows all surfaces as before and does not yet drain one system.** Losses by place of the hit are stage 11.
- **D-973: Without pressure the wheels fall when the lever goes down.** The F-16C also needs DN REL, which the helper presses in Assisted. They do not come up again, and a lowered hook stays down.
- **D-974: The accumulator holds four or five uses of the brakes.** A use lasts as long as a pedal is pressed. Without anti-skid a hard braked wheel locks above
  10 m/s, grips 70 % and bursts after 2.5 s (all estimated).
- **D-975: Only the F-16C has a horn for forgotten wheels,** because only its cockpit has the button that silences it. It sounds when the lamp TO/LDG CONFIG lights in the air. Online, where the
  server cannot see the new switches until stage 12, the lever alone lets the wheels fall and the brakes hang on the battery's bus.

### Cockpit simulation, stage 5

- **D-976: The cabin holds 2,438 m (8,000 ft) until the shell bears no more,** then 34 kPa over the air outside. Without bleed air it seeps away in about a minute; DUMP and RAM empty it in seconds, and a
  sudden loss fogs the canopy.
- **D-977: Lack of oxygen uses the times of useful consciousness** of source 21 in `reference-notes/cockpit-systems.md` at four heights, and estimates between them. It darkens the view as G does; an unconscious
  pilot lets go of the stick, and oxygen brings them back in 15 s (estimated).
- **D-978: In Assisted the helper opens the emergency oxygen** when the usual supply fails above 3,000 m of cabin height, and presses AB RESET after a stall.
- **D-979: Avionics without cooling shut down after five minutes in the air** (screens and radar), and come back below half of that heat.
- **D-980: Ice forms only for the player's own jet offline,** in cloud between 0 and -25 °C, and only where the heat is switched off. The heat is on in every jet at the start, also where a real switch
  rests at automatic. Switching it off gives 1 % of thrust, so the figures of the flight model stand for heat on.
- **D-981: The backup engine control has no afterburner, 90 % of the thrust, and can stall** when the throttle opens fast at a high angle of attack and low speed. The afterburner is then locked until AB RESET or
  idle.
- **D-982: A fire dies 15 s after the fuel to that engine is cut, or at once with the bottle,** which works once and only with the fuel cut. After 10 s a fire has eaten the hydraulic system on its side. This is a change to
  fights, but only for jets that burn that long.
- **D-983: SOURCE of the F-15C and XF-15 is a knob without named stops:** one end is normal, the other off. The F-16C's has all four.
- **D-984: ENG FUEL of the F/A-18C cuts the fuel to both engines.** Its meaning in the real jet was not found; a guess.
- **D-985: Throttle FRICTION slows the lever for keys only,** from as fast as before to 30 % of that. A throttle on the desk has its own.

### Cockpit simulation, stage 6

- **D-986: The autopilot sits between the stick and the flight computer,** so it can do nothing that a pilot could not. It lets go at a quarter of the stick, 60 degrees of bank, 46 of pitch or 20 of angle of attack
  (all estimated), and its switches fall back.
- **D-987: The key `9` holds height and heading in every jet.** Only the F-16C and the F/A-18C have a switch, and a key that does nothing in four jets would be worse than an autopilot without a switch.
- **D-988: STRG SEL steers to what the HUD shows as the steerpoint:** the mission's, the bombing range with bombs selected, or the airfield. HDG SEL holds the heading of the moment until stage 7 gives the knob a function.
- **D-989: The jet pulls up by itself only while the autopilot flies,** five seconds before the ground. A pilot who flies low by hand is left alone.
- **D-990: CAT stays at I also with bombs.** The helper does not set III, because that would change how every jet with bombs has flown so far.
- **D-991: Controls of the F-15's control panel (CAS, RATIO) are simplified:** an axis at RESET passes the stick straight on, and EMER halves the stick.
- **D-992: TF and ADV MODE give a warning below 150 m,** because the F-16C of this game has no terrain following.
- **D-993: The HAND knob and the trim of the attitude indicator wait** for the stage that has something for them to do.
- **D-994: Only the player's jet has a navigation (`CombatWorld.nav`).** Other jets steer by true places, so the 16 jets cost nothing more.
- **D-995: While the pilot chooses nothing, the steerpoint is the one the game led to before:** the mission's, the range with bombs, or the airfield. The HUD is
  the same as before as long as the platform has no error.
- **D-996: The drift is 0.4 m/s when aligned and up to 15 m/s more when not (estimated), in one direction.** Satellites take it away in some seconds.
  Alignment takes 240 s, or 90 s from the stored heading (estimated).
- **D-997: A point that the pilot has edited stays theirs,** also when the mission moves it. DATA LOAD brings the mission's points back.
- **D-998: Letters, channels and frequencies of the beacons are made up,** like the airfields. The Morse code and reach of the stations are real.
- **D-999: The five knobs for heading, course, steerpoint and channels turn without an end.** Only how far they were turned counts.
- **D-1000: The tower also speaks on the emergency frequency,** so it is lost only when the guard receiver is off as well. The flight is heard on channel 2 alone.
- **D-1001: In Assisted and online every voice is heard on any channel.** Volumes and power count there too, because the pilot asked for them.
- **D-1002: A voice that is not heard has no subtitle and does not turn the jet down.** It is lost, and is not said again.
- **D-1003: A jet that does not answer is left out of the data link.** The wingmen of this game never shoot at a friend, so nothing worse follows yet.
- **D-1004: Navigation and radio switches work online,** since they change only what the pilot sees and hears.
- **D-1005: Each jet has a `displays.ron`** with the names of its pages and what each button round a screen does. Code knows a dozen kinds of key and no jet.
  Which page stands in which place of a menu is estimated.
- **D-1006: Screens and the switches of the HUD belong to the cockpit, not to the simulation.** They change only what the pilot sees, so films and online
  games carry nothing more. A film therefore shows the pages that fit the moment, not those the pilot had chosen.
- **D-1007: A button without a label does nothing, and one with a label does what it says.** A test goes through every page and menu of every jet.
- **D-1008: The lower screens of the F/A-18C and F-22A are live** and begin with the horizontal situation, in place of a compass card behind glass. The
  threat screen of the F-22A has its own 20 buttons.
- **D-1009: The two halves of the F-35A's screen can each be split into four.** The jet's real screen can be divided more freely; how is not published.
- **D-1010: The map shows heights in 32 by 32 squares,** looked up four rows a frame while a screen shows it. Ground above the jet is red, ground less than
  150 m below it amber.
- **D-1011: The usual places of the HUD's switches give the HUD as it was.** Only the HUD in the cockpit obeys them, not the one of the outside view.
- **D-1012: The rockers of a screen move by a tenth a push.** In their usual places the picture is the one of before.
- **D-1013: Each jet has its own radar range** (`systems.ron`, estimated), also when a computer flies it. A jet with every switch in its flight place sees at
  least as far as before.
- **D-1014: A target hides in the echo of the ground only more than 2° below the jet and beyond 4 km.** Otherwise the drones of the gunnery lesson, level with
  the player, could not be locked.
- **D-1015: The radar warms up for 60 s after a cold start and cools four times slower.** A jet that begins in the air is warm.
- **D-1016: Radar mode, search width and antenna are the pilot's own** and the helper never moves them. The page of the radar has buttons for them, because
  only the F-15C has knobs.
- **D-1017: A contact from the data link cannot be locked,** since a missile needs the own radar.
- **D-1018: A jammer is never switched on by the helper.** It gives the jet away, and nobody expects that of a switch they did not touch.
- **D-1019: The buttons of a screen never switch the dispenser off.** Jets without a knob for it could not see why no flares leave.
- **D-1020: No flares leave on the ground, and a note says so,** as for a dispenser that is off or in standby.
- **D-1021: The camera for targets is a second small picture (128 by 128) from the game's own renderer,** drawn every sixth frame and read back three frames later, so nothing
  waits for the graphics card. It has no clouds: where they are in the way the page says CLOUDS. Potato shows marks alone.
- **D-1022: The laser measures and marks; no bomb follows it.** The jets of this game carry only Mk 82 without guidance. With bombs selected the HUD leads to the mark.
- **D-1023: The picture on the HUD is drawn in 48 patches across,** which is enough for hills and a runway and needs no new pass.
- **D-1024: The camera of the F-35A's helmet turns the light of a dark night into green daylight** for the world outside. By day it changes nothing.
- **D-1025: The warning receiver has a sound of its own,** three chirps when it hears something worse than before. Its knob set the loudness of nothing until now.
- **D-1026: The simulation owns what hangs on the player's jet, offline too.** Until now the app kept a second list. Films drop the same bombs because they repeat
  the same commands and switches. Jets of the computer and of tests that never chose a loadout only count their missiles, as before.
- **D-1027: Without power for the stores nothing fires, and afterwards the AIM-9 needs 20 s to cool and the AIM-120 10 s to warm up** (estimated). A seeker without
  power stays cold for a minute. A flight begins with all of them ready.
- **D-1028: The emergency jettison leaves only the first pair of AIM-9s,** needs no master arm and works on the battery alone. That it empties the pylons follows a
  published Navy training text; that every jet does it in the same way is estimated. On the wheels it does nothing, except in the F-16C with GND JETT on.
- **D-1029: A selective jettison takes a kind of store, chosen on the page of the weapons, and in the F/A-18C also single stations.** The kind has a key on the screen
  since only the F/A-18C has buttons for stations. The F-16C and F-15C have no button for it and get one on the page.
- **D-1030: What is thrown off falls like a bomb and never explodes.** A tank is slowed 20 times as much as a Mk 82 and a missile 1.5 times (estimated). Fuel goes with its tank.
- **D-1031: The F-16C's wing tanks can leave, although they are part of its body.** The renderer finds them in the mesh by their place, so no model was baked again. Their
  mass and drag were in the airframe's figures, so dropping them makes the jet lighter and cleaner than before (240 kg and 0.05 m2 each, estimated).
- **D-1032: Number, spacing, fuse and release of bombs are keys on the page of the weapons.** No jet has more than two bombs, so the number is 1 or 2. The usual places
  drop one bomb by hand with the fuse of before.
- **D-1033: The computer drops a bomb when the predicted impact meets the target,** which is what the laser marks, else what is nearest on the ground within 4 km of
  the mark. The button only gives leave; a second press takes it back. The bomb itself stays unguided (D-1022).
- **D-1034: A hook can hang.** The bomb then needs the second button (F-16C ALT REL, F/A-18C AUX REL by its own weight), or an emergency jettison. A broken hook (D-1039) makes
  every store on its side hang.
- **D-1035: Each jet has its own gun drum:** F-16C 511, F-15C 940, F/A-18C 578, F-22A 480 rounds, F-35A 180 of 25 mm at 3,300 a minute. Until now all had the F-16C's. The
  gun needs hydraulic pressure. That a 25 mm hit counts twice is estimated, and 940 is the figure that is commonly named, not an official one.
- **D-1036: Doors that are kept shut forget an order,** so nothing leaves by surprise when they open again.
- **D-1037: The XF-15's cameras show canards, nozzles and fins from outside, against an empty sky,** with the small picture of the camera for targets. Its recorder keeps the last 80
  samples of six values, and the ground warns by radio when the strain gauges come near the limit. The jet is fictional, and so is all of this.
- **D-1038: Seat, suit and hand rest act on the pilot.** The seat moves the eyes by up to 5 cm, a suit far too warm or cold costs 30% of the time a pilot bears G, and a hand
  without its rest pulls up to 25% less in a hard turn (all estimated). In their usual places they change nothing.
- **D-1039: A jet has a map of what is inside it** (`inside:` in `systems.ron`): a box for each part, 20 and more per jet. A round goes 3 m into the jet and breaks the first part
  on its way with a chance of 60%; a warhead breaks parts on its own side. Where the boxes are and how likely it is are estimated. Fuel leaks and dead hydraulics
  no longer come from dice: a hit that opens a line empties that system, and a hole empties that tank.
- **D-1040: Wrong handling breaks things only with Cockpit systems on Full.** An overheated starter, an engine run far too hot, wheels lowered or left out above their
  speed. Flaps cannot be overstressed, because every one of these flight computers retracts them by airspeed.
- **D-1041: Random failures are off by default.** Rare is about one in 20 minutes of flight, Often one in 3. They have dice of their own, so the rest of a flight does
  not change. What a flight forgives is stored in each tick of a film, and the film format is version 7: older films are refused, as at every change.
- **D-1042: An engine without oil runs for about a minute and then wrecks itself** (estimated).
- **D-1043: The master caution follows the whole list of faults.** Pressing it puts the lamp out until something new breaks, and mends nothing. On the ground a jet that
  is not started does not call its pilot. A hole in a tank has no lamp of its own, only the caution and the list.
- **D-1044: The checklist has 15 further pages:** 10 for things that break or burn, then before taxi, before take-off, descent, landing and shutdown. The right one opens by itself, and the key of
  the automatic start does its next step. With the helper at work a card appears only when something is wrong. A card that only tells the pilot something goes after 15 s.
- **D-1045: The lists are our own words for what this simulation does,** not copies of a flight manual.
- **D-1046: Missions can break and mend parts, move switches, read them and set how often things fail** (`breaks`, `repairs`, `controls`, `failures` in what `step` returns;
  `player.broken` and `player.controls` in what it gets). A name that does not exist is an error, a part that this jet lacks is passed over.
- **D-1047: Online, every switch works, and the server runs the systems of each jet** as the client does. "Not available online" is gone. A client sends each move of a
  switch once, reliably, with the tick from which it counts; stick and throttle go as before. `PROTOCOL_VERSION` is 14, so 0.6.0 and 0.7.0 cannot play together.
- **D-1048: Twice a second, and at once when something breaks, a pilot gets the whole state of the own systems from the server** (about 300 bytes). One list of values
  (`systems/exchange.rs`) serves to send, to receive and to compare. If the client was right nothing happens, else it flies the last moments again with the true state.
- **D-1049: A switch that moved twice moves again one tick later on the server** if both moves come late together, so that no press of a button is lost.
- **D-1050: Both engines of a twin are separate online too.** Until now a server flew them as one, so one could not be shut down.
- **D-1051: Others see how the lamps outside are switched, and a friend that does not answer is drawn like anybody.** The identity switch, the radio's power and an electrical
  failure all silence a jet. A jammer that is on hides its jet from other pilots' radar.
- **D-1052: Online nothing breaks by wrong handling or by chance,** only by hits: one pilot's choice of a harder game must not decide a fight between several.
- **D-1053: A new jet online has a new cockpit,** ready to fly, whatever was switched off in the last one.
- **D-1054: The jet speaks in a voice of its own,** clean and not over the radio: PULL UP, ALTITUDE, fires, WARNING, CAUTION, BINGO, FLARES LOW and FLARES OUT. The words
  and what sets them off are the same in all six jets and estimated. The ground silences everybody else. Its loudness follows the knobs for the helmet and the warnings, and where
  a jet has a switch for the voice, that switch silences it.
- **D-1055: The jet's voice is a third Piper voice from the same model as the controller's** (`en_US-libritts-high`, CC BY 4.0), five other speakers averaged, so no new
  licence comes in and it is again nobody's voice.
- **D-1056: Three sounds more in the cockpit:** the turbine that starts the engines, the fuel pumps and the air of the cabin. They are synthesised and quiet, and stop with
  the thing that makes them. How they sound is estimated; nobody has listened to them yet.
- **D-1057: Six training flights teach the cockpit:** power, fuel, finding the way, radar, jammer and dispenser, emergencies. Each can be flown in any jet, and says so where a jet
  has no jammer or a second supply takes over. A test wins each of them, four in every jet and the two that end with a landing in the F-16C.
- **D-1058: Mission scripts read the systems:** `player.fuel_flow_kg_s`, `fuel_leak_kg_s`, `hydraulics`, `cabin_alt_m`, `hypoxia`, `autopilot`, `power_source`, `jammer`,
  `dispenser_automatic`, `radar_mode`, `radar_locked`, `landing` and `tacan_m`.
- **D-1059: One test turns every control of every jet** in eight situations and compares the jet with one left alone. It found that the temperature knob of the F-15C and the XF-15 did
  nothing, since it only counted beside a defogger that they lack. Now cold air alone mists the canopy at height unless the defogger is at full. Only the F-16C's key for ships
  is left out, because it needs a warship; it has its own test.
- **D-1060: The edge smoothing of Medium and High leaves the screens of the cockpit alone.** It ran small letters together, so that pages were easier to read on Potato than on High.
  A screen marks its pixels in the alpha channel of the picture, which nothing else uses, and `post.frag` skips them.
