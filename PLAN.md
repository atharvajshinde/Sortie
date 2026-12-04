# SORTIE — Implementation Plan (PLAN.md)

Working name: **Sortie**. A standalone, modern replacement for Linux Air Combat (LAC), a spiritual successor with no compatibility requirement: Rust, OpenGL 3.1/GLES 3.0, built to look good and run at 60 fps on the worst systems, with highly detailed aircraft.

---

## 1. Background and scope

**What LAC is** (from the project pages): a GPLv2 WWII combat flight simulator descended from GL-117, fully rewritten into a simulator; about 54 aircraft; offline tutorial and combat missions; online multiplayer through a separate server; runs on Raspberry Pi and Steam Deck.

**Relationship to LAC: none technically, inspiration only.**
- Sortie is an **independent game**. It does **not** load LAC models, sounds, configs or missions, does **not** speak the LAC network protocol and does **not** join LAC servers. Everything uses Sortie's own formats (glTF, RON, Lua, own UDP protocol).
- LAC's source is **read-only reference material**: how it structures a sim, which features players valued (view system, strategic airfield missions, gun-camera films), what aircraft and mission types exist, and sanity-check values for flight parameters.
- **Rule:** read it, understand it, write notes in your own words (`docs/reference-notes/`), then implement independently. Never copy code, data tables or assets from LAC into Sortie. Because nothing is copied, Sortie's licence is our free choice.

**Scope:** WWII-era propeller combat sim, offline missions and campaign-style play, and online multiplayer with a Sortie-native protocol and dedicated server. Best-looking, best-running sim on low-end hardware is the product's identity.

**Non-goals (v1):** modern jets, helicopters, ground-vehicle simulation, VR, a Windows/macOS-first experience (the code stays portable, but Linux is the primary target), built-in voice chat.

---

## 2. Technology decisions and why

| Area | Choice | Reason |
|------|--------|--------|
| Language | **Rust** | Memory safety without a GC, no hitches from garbage collection, excellent tooling (`cargo`, `clippy`, `rustfmt`, tests built in). The compiler acts as a guardrail against the bug classes AI-written code is prone to (aliasing, lifetimes, data races, forgotten error paths). Straightforward cross-compilation to ARM (Pi). |
| Why not C++ | Close second | Slightly more mature game-dev ecosystem, but a vibe-coded C++ codebase accumulates UB, ABI and build-system problems; Rust catches most at compile time. |
| Why not C#/Java | Rejected | Runtime and GC overhead and a heavier install on the very machines we are targeting; worse for tight real-time loops and tiny binaries on a Pi. |
| Windowing/input | **SDL2** | Best joystick/HOTAS/gamepad support (essential for flight sims), force feedback, hotplug, Wayland and X11, works everywhere. |
| Graphics API | **OpenGL (GL 3.1 / GLES 3.0 common subset) via `glow`** | Runs on the widest range of old hardware and drivers: ancient Intel iGPUs, Mesa on Pi 4/5, and software rasterisers. Vulkan and wgpu exclude too many of the machines we care about. A thin renderer abstraction leaves room for a second backend later. |
| ECS | `hecs` | Tiny, fast, no scheduling framework to fight. |
| Math | `glam` (f32 render, f64 sim positions) | SIMD, ubiquitous. |
| Audio | `kira` | Positional audio, tweening, doppler-friendly, simple. |
| Model I/O | `gltf` crate, `meshopt` | glTF is a modern open format with animation, skinning and PBR data; `meshopt` generates LODs. |
| Scripting | Lua 5.4 through `mlua` (vendored) | Tiny, fast, moddable, and mission authors know it. |
| Data | RON/TOML via `serde` | Human-editable aircraft, terrain and mission-metadata files. |
| Networking | `std::net` UDP plus own framing, Sortie-native protocol and dedicated server | Full control; the headless deterministic sim is reused server-side. |

**Renderer shader policy:** write GLSL ES 3.00 (`#version 300 es`). At load, prepend the correct header (`#version 300 es` on GLES, `#version 140`/`330 core` on desktop GL, with a small compatibility macro prelude). One shader source tree, no per-platform forks.

---

## 3. Repository layout

```
sortie/
├── Cargo.toml                 # workspace
├── CLAUDE.md                  # = SORTIE_PROMPT.md
├── PLAN.md                    # this file
├── NOTICE                     # acknowledgements (LAC as inspiration)
├── docs/
│   ├── decisions.md           # every dependency & architectural decision, one line each
│   ├── perf-log.md            # per-milestone measurements
│   └── reference-notes/       # M0 study of LAC, in our own words
├── crates/
│   ├── sortie-core/           # math, units, time, ids, logging, config, errors
│   ├── sortie-gl/             # the ONLY crate with GL calls: context, buffers, shaders, textures, FBOs, state cache, capability detection
│   ├── sortie-render/         # renderer: passes, materials, terrain, sky, water, aircraft, particles, UI
│   ├── sortie-assets/         # glTF loader, texture pipeline, LOD generation, asset packs, caching
│   ├── sortie-sim/            # flight dynamics, engines, weapons, damage, AI, world state (NO rendering, NO GL, deterministic)
│   ├── sortie-terrain/        # heightfield, tiles, biome maps, collision queries, object placement
│   ├── sortie-audio/          # engine/gun/wind sounds, doppler, cockpit vs external mixes
│   ├── sortie-input/          # SDL2 input, bindings, joystick calibration
│   ├── sortie-net/            # protocol, client, interpolation, prediction; optional server
│   ├── sortie-script/         # Lua mission runtime and API
│   ├── sortie-ui/             # HUD, instruments, menus, text rendering
│   ├── sortie-app/            # the game binary: state machine, main loop
│   └── sortie-tools/          # CLI tools: model validator, LOD baker, terrain baker, texture packer, screenshot harness, flight-test runner
├── data/
│   ├── aircraft/<id>/         # aircraft.ron, model.glb, textures/, sounds/, cockpit.glb
│   ├── terrain/<id>/          # terrain.ron, height.png/.r16, biome.png, objects.ron
│   ├── missions/<id>/         # mission.lua, mission.ron
│   └── shaders/               # GLSL sources
├── tests/                     # integration tests, golden screenshots
└── assets/CREDITS.md
```

Crates are created in the milestone that first gives them real content (no empty placeholder crates; `docs/decisions.md` D-010). M0 created `sortie-core`, `sortie-gl`, `sortie-render` and `sortie-app`; M1 added `sortie-tools` (screenshot harness and golden-image comparison, D-013).

Rules: `sortie-sim` has **no dependency on rendering, SDL or GL**, so it is deterministic, headless-testable and shareable with a dedicated server. `sortie-gl` is the sole home of `unsafe`.

---

## 4. Core architecture

### 4.1 Main loop
Fixed-timestep simulation at **120 Hz** (accumulator pattern), render at display rate with **interpolation** between the last two sim states. Sim never blocks on rendering. Input is sampled once per frame and queued with timestamps. Cap the number of catch-up steps per frame to avoid the spiral of death.

### 4.2 Coordinates and precision
World positions are **f64** in the sim. Rendering is **camera-relative** (subtract camera position in f64, then cast to f32) so there is no jitter at 50 km from the origin. Terrain tiles and objects are stored in tile-local f32 coordinates plus an f64 tile origin.

### 4.3 State and data flow
`hecs` entities with components (`Transform`, `RigidBody`, `Aircraft`, `Engine`, `Weapons`, `Damage`, `AiBrain`, `NetId`, `Renderable`). Systems are plain functions run in a fixed, documented order. Rendering reads a **snapshot** (`RenderScene`) extracted from the world each frame, so the renderer holds no references into the sim.

### 4.4 Determinism
Sim uses a seeded RNG and no wall-clock time. Same inputs produce the same state, which enables **replay recording** (inputs plus seed), **gun-camera films** (a LAC feature), **regression tests**, and **lockstep debugging for netcode**.

---

## 5. Graphics: good-looking on terrible hardware

### 5.1 Hardware targets (the "worst systems")
Reference devices, in descending order of ambition: Steam Deck/modern iGPU (High), 2015–2018 Intel HD/UHD and AMD Vega 3 (Medium), 2012–2014 Intel HD 4000 class and Raspberry Pi 4/5 (Potato), **Mesa llvmpipe software rendering** (correctness and "can it possibly run" reference, CI-friendly). Verify each device's real GL/GLES version and extension list in M1 and adjust budgets from measurements.

### 5.2 Quality tiers (auto-selected by a 10-second benchmark flythrough on first run, user-overridable)

| | **Potato** | **Medium** | **High** |
|---|---|---|---|
| Internal resolution | 720p-class with dynamic scaling (0.6–1.0×) and sharp upscale | native, dynamic scaling floor 0.8× | native |
| Draw calls/frame | ≤ 150 | ≤ 400 | ≤ 1000 |
| Triangles/frame | ≤ 150 k | ≤ 500 k | ≤ 1.5 M |
| Texture memory | ≤ 128 MB | ≤ 384 MB | ≤ 1 GB |
| Shadows | blob shadow decals (aircraft) | 1 cascade, aircraft only, 1024² | 2–3 cascades, 2048² |
| Lighting | per-vertex diffuse + baked AO, spec from baked map | per-pixel lite-PBR | per-pixel lite-PBR + env reflections |
| Anti-aliasing | none (alpha-to-coverage on foliage off) | FXAA | MSAA 4× or FXAA |
| Terrain detail | geomipmap, 1 texture layer + baked macro colour | + detail texture, distance blend | + normal detail, tessellation-free displacement via mesh density |
| Water | flat tint + sky gradient + fresnel | + scrolling normal | + planar-ish reflection via env cube + foam at shoreline |
| Clouds | sprite-billboard cloud layer (few dozen) | + cloud shadows on terrain | + volumetric-looking layered cards |
| Post | none (all in forward shader) | tonemap + sun glare | + bloom (half-res) |
| View distance | 15 km with haze hiding the edge | 30 km | 50 km+ |

All tiers share art direction. **Potato must not look broken; it must look simpler but intentional.**

### 5.3 Key techniques (how we get beauty cheaply)

1. **Aerial perspective is the single biggest quality lever.** Per-pixel exponential height fog tinted by sun direction (Rayleigh-ish blue away from the sun, warm Mie glow toward it) computed analytically in the fragment shader. It costs almost nothing, hides draw-distance popping, and makes every scene look expensive.
2. **Baked lighting wherever possible.** Terrain gets a baked macro colour plus baked directional shading and ambient occlusion into a per-tile texture. Aircraft get baked AO in vertex colours or the albedo. Static objects get baked vertex colours.
3. **Terrain: geomipmapping with prebuilt index buffers per LOD level**, tile-based, heights baked into static VBOs (no vertex-texture-fetch, which is slow or absent on the worst GPUs), skirts to hide cracks, vertex-morphing attribute to avoid pops. Frustum and distance culling per tile. Texture: one baked macro-colour tile (e.g. 512²) plus one tiling detail texture blended by distance.
4. **Trees, buildings, props via instancing** (when `ARB_instanced_arrays`/GL 3.1 instancing is available; batched static meshes otherwise). Trees are 3 LODs: low-poly mesh, crossed-quad billboards, and impostor sprites, with a single shared atlas.
5. **Sky:** analytic gradient from sun elevation (cheap Preetham/Hosek-style or lookup-table version), a sun disc and glare sprite, a star-free day sky with optional dusk/dawn presets, and a small baked sky **cubemap (64² per face) used for aircraft ambient and reflections**.
6. **Clouds** are camera-facing billboard clusters with soft lighting baked from sun direction, sorted back to front on a distance budget, with fade near the camera.
7. **Water:** a large single mesh around the coast with depth-tint from a baked shoreline distance map, a fresnel blend of sky colour and deep colour, and (Medium+) a scrolling normal map and sparkle.
8. **Dynamic resolution scaling** driven by a rolling GPU/CPU frame-time average; render to an offscreen target when scaling is active (single FBO, no MSAA on Potato) and upscale with a sharpening pass.
9. **State sorting and batching:** sort by shader, then texture, then mesh; state cache in `sortie-gl` removes redundant GL calls; texture atlases for decals, UI, sprites and foliage.
10. **Texture compression:** ship PNG/KTX2 sources, bake to **S3TC (DXT1/5)** for desktop and **ETC2** for GLES at install/first-run, with mip chains; fall back to uncompressed on missing support. Cap anisotropy by tier.
11. **Shader permutations** are few and explicit (feature flags compiled on demand and cached), never a giant uber-shader with dynamic branching on Potato.
12. **Level-of-detail for everything** with hysteresis to prevent flicker: terrain, aircraft, trees, buildings, effects (smoke/fire particle counts scale with tier).
13. **Cockpit rendering budget:** the 3D cockpit is rendered only in cockpit views; exterior views use a cheap proxy interior.
14. **Pre-warm everything:** shader compile, texture upload and mesh upload happen during loading screens, never mid-flight (no hitches).

### 5.4 Art direction (the anti-"samey" rules)
Painterly-realistic WWII: slightly desaturated, warm key light, cool shadows, long visible horizon haze, strong value contrast between aircraft and background so planes read at distance. Fixed palette per theatre (Desert, Mountain/Alpine, Pacific, Temperate Europe, Winter) defined in `terrain.ron` and sky presets: sun colour, sky zenith/horizon colours, fog colour, terrain tints. No flat default skyboxes, no default-grey lighting, no unlit "test-looking" materials in any shipped scene. Every milestone with visuals ends with a **screenshot critique**: compare against reference photographs and period colour film (described in words in `docs/art-bible.md`; no copyrighted imagery is embedded) and iterate.

### 5.5 Performance engineering
- Built-in **profiler overlay**: CPU frame, sim, render-build, GL-submit, GPU time (via `GL_TIME_ELAPSED` query where available), draw calls, triangles, texture MB, entity counts.
- **Budget asserts in debug builds** that log loudly when a tier's draw-call/triangle budget is exceeded.
- `sortie-tools bench` runs scripted camera flythroughs per tier and writes results to `docs/perf-log.md`.
- No per-frame heap allocation in hot paths (arena/scratch buffers reused). Verified with an allocation counter in tests.

---

## 6. Aircraft: detailed models and systems

### 6.1 Visual detail targets (per hero aircraft)

| Item | Target |
|------|--------|
| LOD0 (close, external) | 25–60 k tris |
| LOD1 (medium) | ~8 k |
| LOD2 (far) | ~2 k |
| LOD3 (very far) | ~400 |
| Beyond that | silhouette impostor sprite (8-direction, pre-rendered) |
| Cockpit (separate mesh, cockpit views only) | 30–60 k tris with modelled instruments, switches, gunsight, seat, harness, canopy frame |
| Textures (High) | 2048² albedo + 1024² packed (R=roughness, G=metalness, B=AO) + 1024² normal |
| Textures (Potato) | 1024² albedo with baked panel lines/AO, no normal map |

LODs 1–3 are **generated automatically** with `meshopt` (simplification preserving animated-node boundaries and UV seams), then hand-checked. Detail is carried by **modelled geometry where silhouettes matter** (cowling, exhaust stacks, radiator scoops, landing-gear struts and wells, wing gun ports, antenna masts, canopy framing, bomb racks) and by **textures where it doesn't** (panel lines, rivets, paint chipping, exhaust staining, oil streaks).

### 6.2 Model contract (glTF node-name conventions; validated by `sortie-tools validate-model`)
- `root` → `fuselage`, `wing_L`, `wing_R`, `tail_*`, etc.
- **Animated parts are separate nodes with a correctly placed pivot:** `aileron_L/R`, `elevator_L/R`, `rudder`, `flap_L/R`, `slat_*`, `gear_main_L/R` (+ `gear_door_*`), `gear_tail`, `tailhook`, `canopy`, `prop` (+ `prop_blur` disc), `spinner`, `cowl_flap_*`, `bomb_bay_door_*`.
- **Empties:** `hardpoint_*`, `gun_muzzle_*`, `exhaust_*`, `nav_light_*`, `landing_light`, `cg`, `eye_point_*`, `contrail_L/R`, `wheel_contact_*`, `damage_smoke_*`.
- **Damage:** each damageable part has an `_dmg1`/`_dmg2` variant node (holes, torn skin, missing aileron) that swaps in. Fire/smoke emitters attach to `damage_smoke_*`.
- **Skins:** `skins/<name>.png` swap for the albedo; decal sets (national markings, codes) come from `aircraft.ron`.
- Propeller: spinning blade mesh at idle, **blur disc crossfade** with RPM, correct rotation direction per type.

### 6.3 Content pipeline (all original or licence-clean)
1. Author in Blender (or generate parametric parts with build123d scripts exported to glTF for rigid structures such as struts, racks and gear).
2. `sortie-tools bake` packs textures, generates LODs, bakes AO, compresses textures and writes a runtime asset bundle with a content hash.
3. `sortie-tools validate-model` checks naming, pivots, tri budgets, material count (≤ 4 per LOD0 on Potato path), UV overlap and texel density.
4. Turntable screenshots of every aircraft at every LOD are generated into `docs/aircraft-gallery/` for visual review.
5. **Placeholder policy:** until a Sortie model exists for a type, that type isn't shipped. No low-quality stand-ins in releases; development builds may use the validator's grey-box test models.

### 6.4 Roster plan
Start with **three hero aircraft** chosen for diversity: a US fighter, a German fighter, and a British fighter (confirm with me in M0; each needs reliable published performance data). Get them to full fidelity (model, cockpit, flight model, sounds, damage) before scaling. Then add aircraft in batches of 4–6, using the validator and tests as the gate, working toward a roster of comparable breadth (roughly 50 types) over time. Bombers and multi-engine aircraft come after the single-engine pipeline is proven.

---

## 7. Simulation

### 7.1 Flight dynamics (`sortie-sim`)
- **6-DOF rigid body**, f64 state, semi-implicit/RK4 integration at 120 Hz.
- **Aerodynamics:** per-aircraft coefficient tables (CL, CD, Cm vs alpha; control-surface derivatives; sideslip effects) with lift and drag split per surface group (wing, tail, fuselage) so damage can change behaviour. Stall with hysteresis and post-stall behaviour, spins, high-speed compressibility drag rise and Mach tuck for diving fighters, flap and gear drag, ground effect.
- **Atmosphere:** ISA with density, temperature and speed-of-sound vs altitude; optional wind, gusts and turbulence.
- **Engine and propeller:** power vs altitude curves with supercharger stages, manifold pressure/RPM governor (constant-speed prop), torque and P-factor, gyroscopic effect, fuel flow, overheating, negative-g carburettor cut for relevant types, oil/coolant state.
- **Ground handling:** spring-damper gear contacts per wheel, differential brakes, tailwheel dynamics, taxi, takeoff and landing, belly landings, ditching.
- **Structural/g-loads:** over-g damage, pilot g-effects (grey-out, blackout, red-out) as an option.
- **Data-driven:** all aircraft values in `aircraft.ron`, each with `source` and `estimated` flags.
- **Validation tests (acceptance gates, automated):** for each aircraft the headless runner measures max level speed at several altitudes, climb rate at sea level and altitude, stall speed clean and dirty, sustained turn rate/radius, takeoff roll, and glide ratio, and asserts they land within ±5% (hard) of published data and within ±2% (target). Failure fails CI. *A metric is a hard gate only where published data exists for that aircraft.* (M0 finding: no published sustained-turn data was found for any proposed hero, so for them turn rate/radius is reported and plausibility-checked against a reference derived from the validated drag polar, CL_max and power curve, marked `estimated = true`, without failing CI; see `docs/decisions.md` D-041.)

### 7.2 Weapons and damage
Guns with ballistics (muzzle velocity, drag, gravity, convergence, tracer pattern, ammo belts), bombs, rockets, drop tanks. Hit detection against simplified **per-part hit volumes** (not the render mesh), with armour/penetration abstraction and subsystem damage (engine, fuel, control surfaces, pilot, gear). Damage feeds back into aerodynamics and visual damage-state swaps.

### 7.3 AI
Behaviour-tree/state-machine pilots: patrol, intercept, attack, defend, evade, return to base, formation flying, bomber defence and escort. Difficulty scales perception, reaction time and gunnery, **not** physics cheating. AI flies the real flight model through the same controls.

### 7.4 World
Terrain collision (fast heightfield queries with a per-tile spatial cache), airfields with runways and facilities, destructible ground targets and strategic airfield objectives (as in LAC), day/night and weather presets.

---

## 8. Milestones (each ends with demonstrable acceptance criteria)

> Rule: finish a milestone completely (tests, screenshots, perf numbers, docs) before starting the next.

### Phase A — Foundations
**M0 — Workspace and reference study.** Workspace and tooling; SDL2 + GL context; llvmpipe works; `docs/reference-notes/` summarising (in our own words) LAC's feature set, aircraft list and typical performance figures, view system, mission types, controls and multiplayer design at a conceptual level; `docs/decisions.md` records Sortie's own scope and the hero-aircraft shortlist.
*Accept:* window runs on hardware GL and llvmpipe; notes are written from understanding, not pasted from LAC; scope decisions logged.

**M1 — Renderer core (`sortie-gl`, `sortie-render` skeleton).** Capability detection, state cache, shader loader with the version-header system, buffers, textures, FBO, profiler overlay, screenshot capture, headless harness.
*Accept:* runs on GL 3.1 and GLES 3.0 contexts; a lit, rotating test mesh renders identically (within tolerance) on hardware and llvmpipe; golden-image test infrastructure works; profiler shows draw calls/tris/time.
*Status (2026-12-04):* done. Golden tolerance and measured agreement in D-032 and `docs/perf-log.md`. llvmpipe absolute frame costs from the M1 run were contaminated by machine load and are re-measured at the start of M2.

**M2 — Terrain and sky (the look of the world).** Height-field import and baker, tiled geomipmapping with morphing and skirts, baked macro colour and AO, detail layer, analytic aerial-perspective fog, sky gradient with sun glare, sky cubemap, first theatre palette.
*Accept:* free-fly camera over a 40×40 km map; Potato tier meets its budget at ≥ 60 fps on the reference low-end device (or ≥ 60 fps projected from llvmpipe-relative metrics where hardware isn't available); screenshot critique round complete; no visible LOD cracks or pops in a recorded flythrough.

### Phase B — Flight
**M3 — Flight model v1 (headless).** Rigid body, atmosphere, aero tables, engine/prop model, ground contact; flight-test runner; first hero aircraft data.
*Accept:* automated performance validation passes within tolerance for the first aircraft; stalls, spins and ground handling behave plausibly in recorded test sorties.

**M4 — Aircraft rendering and animation.** glTF loader, model validator, LOD generation, material system (lite-PBR + Potato vertex-lit path), control-surface/gear/prop/canopy animation driven by sim state, blob shadows, damage-variant swapping, skins.
*Accept:* hero aircraft #1 at full visual spec; turntable gallery at all LODs; animations track controls correctly; Potato budget met with 16 aircraft on screen.

**M5 — Input, camera, HUD, cockpit.** SDL2 bindings and calibration for keyboard/mouse/gamepad/joystick/HOTAS, Air Warrior-style view system, 3D cockpit with working gauges and gunsight, HUD/instrument panel, rebindable controls with saved profiles.
*Accept:* fully flyable with keyboard, gamepad and joystick; cockpit instruments agree with sim state; bindings persist.

**M6 — Playable offline slice.** Take-off, flight, landing, taxi, gunnery, one training mission and one combat mission in Lua; basic sound (engine RPM-pitched, guns, wind, doppler, cockpit/exterior mixes), explosions, smoke and fire effects.
*Accept:* a complete, enjoyable start-to-finish sortie on the Potato tier; first external playtest feedback logged.

### Phase C — Depth
**M7 — AI, weapons and damage.** Ballistics, bombs/rockets, per-part hit volumes, subsystem damage with visual and aerodynamic consequences, AI wingmen and enemies, formation and bomber escort behaviour.
*Accept:* scripted AI duels produce plausible, non-cheating dogfights; damage regression tests pass.

**M8 — Content scale-up.** Aircraft batch 2 (hero #2, #3, then 4–6 more), more theatres (Desert, Mountain, Pacific islands), trees/buildings/airfields, weather and time of day.
*Accept:* every shipped aircraft passes the model validator and flight validation; every theatre meets the Potato budget.

**M9 — Missions and campaign.** Tutorials and combat missions in Lua (offence, defence, escort, strategic airfield attack), mission selection UI, gun-camera film recording and replay, debrief screen.
*Accept:* at least four narrated tutorials and a set of combat missions across theatres playable start to finish.

### Phase D — Multiplayer and release
**M10 — Netcode.** Sortie-native UDP protocol: join, state sync, interpolation, dead reckoning, lag-compensated hits, head-to-head mode, dedicated server built on headless `sortie-sim`.
*Accept:* 2-player and 10-player sessions are stable under simulated latency, jitter and loss; server runs headless on a Pi-class machine.

**M11 — Polish and compatibility.** Menus and settings, auto-quality benchmark, resolution scaling UX, accessibility, controller profile library, save/config migration, crash handling, localisation hooks.
*Accept:* clean first-run experience on every reference machine; no known crashers; settings persist.

**M12 — Packaging and release.** AppImage and Flatpak builds (x86_64 and aarch64), Arch PKGBUILD, Raspberry Pi package, reproducible release script, docs and contributor guide, asset-credit audit.
*Accept:* installs and launches from the artefacts on a clean machine of each reference type.

---

## 9. Testing and verification strategy

| Layer | Method |
|-------|--------|
| Unit | Math, units, parsers, atmosphere, aero tables, ballistics: `cargo test` |
| Flight performance | Headless **flight-test runner** with published-data assertions per aircraft (see §7.1) |
| Determinism | Replay a recorded input stream twice; states must match bit-for-bit |
| File formats | Fuzz and property tests on glTF, RON, protocol packets (`proptest`/`cargo-fuzz`) |
| Rendering | **Headless screenshot harness** with fixed camera/time/seed, compared to golden images with a perceptual tolerance, run on llvmpipe in CI. Every rendering milestone includes a human-style critique of the screenshots |
| Performance | `sortie-tools bench` scripted flythroughs per tier: draw calls, tris, VRAM, frame times. Regressions beyond 10% fail |
| Network | Simulated latency/jitter/loss harness; protocol conformance and replay tests |
| Soak | 1-hour automated flight with AI, checks memory growth and frame-time drift |

---

## 10. Risks and mitigations

| Risk | Mitigation |
|------|-----------|
| Netcode complexity and cheating | Deterministic sim, server-authoritative hits, loss/jitter test harness from the start of M10 |
| GL 3.1/GLES 3.0 limits constrain visuals | Budgets in §5; benchmarks from M1; every effect has a cheap fallback |
| Detailed aircraft take too long to author | Hero-three first; validator and automated LODs; parametric generation for rigid hardware; ship fewer, better aircraft first |
| Flight model "feels wrong" despite passing numbers | Numeric gates plus real-pilot-style qualitative test flights logged per aircraft; tune derivatives, not just performance points |
| Accidentally copying LAC code or assets | Rule in §1; notes in our own words; asset credits audit before release |
| AI-generated code drift and sprawl | Strict crate boundaries, lint-gated CI, one-milestone-per-session rule, decisions log, separate review pass for sim/net |
| Performance claims untestable without the actual old hardware | llvmpipe as a proxy, per-frame budget counters (draw calls, tris, VRAM), and real runs on whatever low-end machines/Pi are available |

---

## 11. Open questions to resolve in M0 (decide, log in `docs/decisions.md`, ask me only if truly blocked)
1. Which three hero aircraft? (suggestion: P-51D Mustang, Bf 109G/K, Spitfire Mk IX, subject to data availability) → *M0: proposed P-51D, Spitfire LF Mk IX, Bf 109 G-6 (D-050); awaiting owner confirmation, with the in-line vs radial trade-off noted.*
2. Project licence (default MIT OR Apache-2.0, valid because no LAC code is copied; change if you prefer GPL). → *M0: MIT OR Apache-2.0 (D-002).*
3. Flight-model parameters: derive from published data only, using LAC's values purely as a cross-check. → *M0: confirmed; sources catalogued in `docs/reference-notes/hero-aircraft.md`, method in `flight-dynamics.md` §8–9.*
4. Minimum supported GL version after real-device testing (3.1 vs 3.3) and whether a GL 2.1 fallback is worth the cost. → *Still open: M0 verified the 3.1/ES 3.0 floor on Intel Xe and llvmpipe only; needs a Pi and an old iGPU (M1/M2).*