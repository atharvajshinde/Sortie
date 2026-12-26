# SORTIE — Implementation Plan (PLAN.md)

Working name: **Sortie**. A standalone, modern replacement for Linux Air Combat (LAC), a spiritual successor with no compatibility requirement: Rust, OpenGL 3.3/GLES 3.0, built to look good and run at 60 fps on the worst systems, with highly detailed aircraft.

---

## 1. Background and scope

**What LAC is** (from the project pages): a GPLv2 WWII combat flight simulator descended from GL-117, fully rewritten into a simulator; about 54 aircraft; offline tutorial and combat missions; online multiplayer through a separate server; runs on Raspberry Pi and Steam Deck.

**Relationship to LAC: none technically, inspiration only.**
- Sortie is an **independent game**. It does **not** load LAC models, sounds, configs or missions, does **not** speak the LAC network protocol and does **not** join LAC servers. Everything uses Sortie's own formats (glTF, RON, Lua, own UDP protocol).
- LAC's source is **read-only reference material**: how it structures a sim, which features players valued (view system, strategic airfield missions, gun-camera films), what aircraft and mission types exist, and sanity-check values for flight parameters.
- **Rule:** read it, understand it, write notes in your own words (`docs/reference-notes/`), then implement independently. Never copy code, data tables or assets from LAC into Sortie. Because nothing is copied, Sortie's licence is our free choice.

**Scope:** Modern-age jet combat flight simulator (4th/4.5th-generation tactical fighters), offline missions and campaign-style play, and online multiplayer with a Sortie-native protocol and dedicated server. Best-looking, best-running sim on low-end hardware is the product's identity.

**Non-goals (v1):** WWII/propeller aircraft (removed by project direction D-004), helicopters, ground-vehicle simulation, VR, a Windows/macOS-first experience (the code stays portable, but Linux is the primary target), built-in voice chat.

---

## 2. Technology decisions and why

| Area | Choice | Reason |
|------|--------|--------|
| Language | **Rust** | Memory safety without a GC, no hitches from garbage collection, excellent tooling (`cargo`, `clippy`, `rustfmt`, tests built in). The compiler acts as a guardrail against common bug classes (aliasing, lifetimes, data races, forgotten error paths). Straightforward cross-compilation to ARM (Pi). |
| Why not C++ | Close second | Slightly more mature game-dev ecosystem, but a fast-moving C++ codebase accumulates UB, ABI and build-system problems; Rust catches most at compile time. |
| Why not C#/Java | Rejected | Runtime and GC overhead and a heavier install on the very machines we are targeting; worse for tight real-time loops and tiny binaries on a Pi. |
| Windowing/input | **SDL2** | Best joystick/HOTAS/gamepad support (essential for flight sims), force feedback, hotplug, Wayland and X11, works everywhere. |
| Graphics API | **OpenGL (GL 3.3 / GLES 3.0 common subset) via `glow`** | Runs on the widest range of old hardware and drivers: ancient Intel iGPUs, Mesa on Pi 4/5, and software rasterisers. Vulkan and wgpu exclude too many of the machines we care about. A thin renderer abstraction leaves room for a second backend later. |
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
| Terrain detail | materials by land cover at 256², photograph as tint, 20 m cells (D-852, D-853) | materials at 512², cells down to 5 m near the camera, packs (D-857) | as Medium, cells down to 2.5 m |
| Water | flat sea with waves in the shader, sky mirror and shoreline, without the smallest waves (D-770 to D-778) | + smallest waves near the camera | as Medium |
| Clouds | sprite-billboard cloud layer (few dozen) | + cloud shadows on terrain | ray-marched volumetric cumulus, plus mountain shadows (D-164, D-165) |
| Post | none (all in forward shader) | tonemap + sun glare | + bloom (half-res) |
| View distance | 15 km with haze hiding the edge | 30 km | 50 km+ |

All tiers share art direction. **Potato must not look broken; it must look simpler but intentional.**

### 5.3 Key techniques (how we get beauty cheaply)

1. **Aerial perspective is the single biggest quality lever.** Per-pixel exponential height fog tinted by sun direction (Rayleigh-ish blue away from the sun, warm Mie glow toward it) computed analytically in the fragment shader. It costs almost nothing, hides draw-distance popping, and makes every scene look expensive.
2. **Baked lighting wherever possible.** Terrain gets a baked macro colour plus baked directional shading and ambient occlusion into a per-tile texture. Aircraft get baked AO in vertex colours or the albedo. Static objects get baked vertex colours.
3. **Terrain: geomipmapping with prebuilt index buffers per LOD level**, tile-based, heights baked into static VBOs (no vertex-texture-fetch, which is slow or absent on the worst GPUs), skirts to hide cracks, vertex-morphing attribute to avoid pops. Frustum and distance culling per tile. Texture: one baked macro-colour tile (e.g. 512²) plus one tiling detail texture blended by distance.
4. **Trees, buildings, props via instancing** (core in GL 3.3 and GLES 3.0, which is why 3.3 is the desktop minimum, D-512). Trees are crossed cards built in the vertex shader from 16 bytes each, in fixed tiles that are culled against the view. Buildings are one static mesh; clutter has its own tiles.
5. **Sky:** analytic gradient from sun elevation (cheap Preetham/Hosek-style or lookup-table version), a sun disc and glare sprite, and a small baked sky **cubemap (64² per face) used for aircraft ambient and reflections**. This is the current sky; `docs/sky-plan.md` replaces the gradient with a physically based one and adds time of day, more cloud layers, weather and night.
6. **Clouds** (Potato and Medium; High ray-marches them, D-164) are camera-facing billboard clusters with soft lighting baked from sun direction, sorted back to front on a distance budget, with fade near the camera.
7. **Water:** the sea is flat ground on every tier, drawn by one function (`data/shaders/sea.frag`) in the terrain and sky shaders: waves, a mirror of the sky, the sun's glitter, and a shoreline from distances worked out when the map loads. It replaced the planned mesh around the coast, because nothing shows where the map ends (D-770 to D-778).
8. **Dynamic resolution scaling** driven by a rolling GPU/CPU frame-time average; render to an offscreen target when scaling is active (single FBO, no MSAA on Potato) and upscale with a sharpening pass.
9. **State sorting and batching:** sort by shader, then texture, then mesh; state cache in `sortie-gl` removes redundant GL calls; texture atlases for decals, UI, sprites and foliage.
10. **Texture compression:** ship PNG/KTX2 sources, bake to **S3TC (DXT1/5)** for desktop and **ETC2** for GLES at install/first-run, with mip chains; fall back to uncompressed on missing support. Cap anisotropy by tier.
11. **Shader permutations** are few and explicit (feature flags compiled on demand and cached), never a giant uber-shader with dynamic branching on Potato.
12. **Level-of-detail for everything** with hysteresis to prevent flicker: terrain, aircraft, trees, buildings, effects (smoke/fire particle counts scale with tier).
13. **Cockpit rendering budget:** the 3D cockpit is rendered only in cockpit views; exterior views use a cheap proxy interior.
14. **The airbase and its people have shapes for near and far:** close detail is drawn within 60, 100 or 200 m by tier, people have three levels of detail and share one draw (D-660, D-670).
15. **Pre-warm everything:** shader compile, texture upload and mesh upload happen during loading screens, never mid-flight (no hitches).

### 5.4 Art direction (the anti-"samey" rules)
Crisp modern aviation realism: natural daylight colour with clean atmospheric depth, warm key light, cool shadows, long visible horizon haze, strong value contrast between tactical-grey/aggressor aircraft and background so jets read at distance, plus crisp contrails and incandescent afterburner plumes. Fixed palette per theatre (Temperate Europe, Desert/Arid, Mountain/Alpine, Maritime/Island, Winter) defined in `terrain.ron` and sky presets: sun colour, sky zenith/horizon colours, fog colour, terrain tints. No flat default skyboxes, no default-grey lighting, no unlit "test-looking" materials in any shipped scene. Every milestone with visuals ends with a **screenshot critique** against `docs/art-bible.md` and iterate.

### 5.5 Performance engineering
- Built-in **profiler overlay**: processor and GPU time (via `GL_TIME_ELAPSED` queries where available) of 21 parts of the frame, frame-time graph, draw calls, triangles, texture MB, entity counts.
- **Budget asserts in debug builds** that log loudly when a tier's draw-call/triangle budget is exceeded.
- `sortie-tools bench` runs scripted camera flythroughs per tier and writes results to `docs/perf-log.md`.
- No per-frame heap allocation in hot paths (arena/scratch buffers reused). Verified with an allocation counter in tests.

---

## 6. Aircraft: detailed models and systems

### 6.1 Visual detail targets (per hero aircraft)

| Item | Target |
|------|--------|
| LOD0 (close, external) | Potato: 20–25 k tris, at most 40 k. High: no limit (D-589) |
| LOD1 (medium) | ~8 k |
| LOD2 (far) | ~2 k |
| LOD3 (very far) | ~400 |
| Beyond that | silhouette impostor sprite (8-direction, pre-rendered) |
| Cockpit (separate mesh, cockpit views only) | High ≤ 120 k tris, Potato ≤ 35 k, with modelled glass cockpit, HUD combiner, MFDs, ejection seat, HOTAS stick/throttle, canopy frame |
| Textures (High) | 2048² albedo + 1024² packed (R=roughness, G=metalness, B=AO) + 1024² normal (2048² on the F-22A and F-35A, D-590) |
| Textures (Potato) | 1024² albedo with baked panel lines/AO, no normal map |

LODs 1–3 are **generated automatically** with `meshopt` (simplification preserving animated-node boundaries and UV seams), then hand-checked. Detail is carried by **modelled geometry where silhouettes matter** (blended strakes/LERX, engine intakes, variable exhaust nozzle petals, landing-gear struts and bays, weapon pylons and wingtip rails, bubble canopy framing, dorsal spine/antennas) and by **textures where it doesn't** (panel lines, rivets, radar-absorbent/tactical grey weathering, intake warnings, national markings).

### 6.2 Model contract (glTF node-name conventions; validated by `sortie-tools validate-model`)
- `root` → `fuselage`, `wing_L`, `wing_R`, `tail_*`, `intake`, etc.
- **Animated parts are separate nodes with a correctly placed pivot:** `aileron_L/R` (or `flaperon_L/R`), `lef_L/R` (leading-edge flaps/slats), `stabilator_L/R` (or `elevator_L/R`), `rudder` (or `rudder_L/R`), `airbrake_L/R`, `gear_nose` (+ `gear_door_nose`), `gear_main_L/R` (+ `gear_door_*`), `tailhook`, `canopy`, `nozzle` (variable exhaust petals), `nozzle_flap_*` (square nozzles that tip up and down), `nozzle_L/R` (round nozzles that swing every way about their pivot, D-712), `canard_L/R` (all-moving, hinge pointing to port, D-713), `afterburner_plume` (additive/emissive core + shock diamonds).
- **Empties:** `hardpoint_*`, `gun_muzzle_*`, `nozzle_center_*`, `nav_light_*`, `landing_light`, `cg`, `eye_point_cockpit`, `contrail_L/R`, `wheel_contact_*`, `damage_smoke_*`, `countermeasure_dispenser`.
- **Separate 3D cockpit (`cockpit.glb`, first-person views only):** High ≤ 120 k tris, Potato ≤ 35 k, ≤ 6 materials, `2048²` High / `1024²` Potato. Detailed glare shield, canopy frame, ejection seat and side consoles; separated animated pivots `stick`, `throttle`, `pedals`, `canopy`; clean `[0, 1]²` UV-mapped display quads `hud_combiner`, `mfd_L`, `mfd_R`, `rwr`, `ded` plus `eye_point_cockpit` empty so M5 renders live HUD and glass-cockpit symbology directly onto them. Each control a hand can move is a node `ctl_<id>` with its origin at the real hinge or shaft, in a material of `cockpit_tub`, exported at its first stop; `cockpit_controls.ron` beside the model lists them with axis and stops (D-620). `gear_handle` keeps its name. External `model.glb` strips heavy interior geometry and keeps only a lightweight proxy tub + pilot silhouette behind tinted canopy glass.
- **Damage:** each damageable part has an `_dmg1`/`_dmg2` variant node (holes, scorched/torn skin, missing control surface) that swaps in. Fire/smoke emitters attach to `damage_smoke_*`.
- **Skins:** `skins/<name>.png` swap for the albedo (e.g. Have Glass V tactical grey, USAF air superiority grey, aggressor splinter camo); decal sets (national markings, tail codes) come from `aircraft.ron`.
- Exhaust/Afterburner: nozzle iris animates with throttle/AB stage; glowing afterburner cone & shock diamonds scale smoothly with reheat thrust.

### 6.3 Content pipeline (sourced CC0/CC-BY assets + aggressive optimisation)
1. **No procedural jet meshes in Rust.** Source real, high-quality artist-made **CC0 or CC-BY** `.glb`/`.gltf` models from the open web (strictly permissive licences compatible with `MIT OR Apache-2.0` — never GPL, NC/ND, or copyrighted rips). Start with the **F-16C**, then **F-15C** and **F/A-18C** (preferring models that include a detailed 3D cockpit interior, or sourcing a matching CC0/CC-BY modern fighter cockpit `.glb`), plus modern airfield props/hangars in M8. If a specific download is blocked by login, CAPTCHA or licensing, fall back to another verified CC0/CC-BY source rather than bypassing anything. Record every asset's exact source URL, author and licence in `assets/CREDITS.md`.
2. **Preprocess & rig (headless Blender script + `sortie-tools bake` using `meshopt`):**
   - Split each aircraft into two outputs: **`external.glb`** (LOD0–LOD3 with heavy interior geometry stripped to a lightweight cockpit tub + pilot silhouette behind tinted glass) and **`cockpit.glb`** (first-person only: High ≤ 120 k tris, Potato ≤ 35 k, ≤ 6 materials, `2048²` High / `1024²` Potato, separated `stick`/`throttle`/`pedals`/`canopy` pivots, clean UV-mapped `hud_combiner`/`mfd_L`/`mfd_R`/`rwr`/`ded` display quads, and `eye_point_cockpit` empty).
   - Normalise real-world scale (metres), orientation (`+Z` forward / `+Y` up per glTF 2.0 convention), origin at CG, and strip unused vertex attributes.
   - Preserve existing animated sub-nodes and pivots (or cleanly split major control surfaces, landing gear, canopy and exhaust nozzle if the source mesh is merged) and attach afterburner, contrail, gun, wheel-contact and hardpoint empties per §6.2.
   - Consolidate/merge materials (≤ 4 draw calls per external aircraft on Potato tier; ≤ 6 materials for `cockpit.glb`) and downscale/pack textures (`1024²` Potato / `2048²` High) to stay strictly inside the Potato budget (≤ 150 draw calls, ≤ 150 k tris, ≤ 128 MB texture memory with 16 jets on screen).
   - Run `meshopt` vertex-cache, overdraw and vertex-fetch optimisation and generate multi-LOD meshes: LOD0 (§6.1), LOD1 (~8 k), LOD2 (~2 k), LOD3 (~400), preserving silhouettes, animated-node boundaries and UV seams. Write the runtime `.glb` asset bundle with a content hash.
   - Paint the other liveries over the finished colour picture (`tools/blender/liveries.py`), one picture per livery and tier; mesh and all other pictures are shared, and only liveries in use are on the GPU.
3. `sortie-tools validate-model` checks naming, pivots, scale/orientation, tri budgets per LOD, material/draw-call count (≤ 4 per LOD0 on Potato), texture memory budget, UV seams and required empties.
4. Turntable screenshots of every aircraft at every LOD are generated into `docs/aircraft-gallery/` for visual review.
5. **Placeholder policy:** until a validated, licence-clean Sortie model exists for a type, that type isn't shipped. No low-quality stand-ins or hand-coded blocky placeholder jets in releases.

### 6.4 Roster plan
Start with **three modern hero fighters** chosen for diversity and public aerodynamic/performance data quality (`docs/decisions.md` D-051): **F-16C Fighting Falcon (Block 50)** (single-engine lightweight agile FBW fighter; NASA TP-1538 wind-tunnel dataset), **F-15C Eagle** (twin-engine Mach 2.5 heavy air-superiority fighter), and **F/A-18C Hornet** (twin-engine carrier-capable high-AoA multirole fighter; NASA HARV dataset). Get the F-16C to full fidelity first, then bring F-15C and F/A-18C online and expand with additional modern jets (Eurofighter Typhoon, JAS 39 Gripen, MiG-29, Su-27, Mirage 2000, A-10C) over time.

---

## 7. Simulation

### 7.1 Flight dynamics (`sortie-sim`)
- **6-DOF rigid body**, f64 state, semi-implicit/RK4 integration at 120 Hz.
- **Aerodynamics:** per-aircraft coefficient tables (CL, CD, Cm vs alpha and Mach; control-surface derivatives; sideslip effects) with lift and drag split per surface group (wing, stabilators, fin, fuselage) so damage changes behaviour. High-AoA vortex lift, deep-stall/post-stall departure and spin dynamics, transonic/supersonic wave drag rise and aerodynamic centre shift, speedbrake, leading-edge flaps and gear drag, ground effect.
- **Fly-by-wire (FBW) / Flight Control System:** pitch G-command / rate-command law, roll-rate command, yaw damper and turn coordination, AoA and structural G limiters, automatic leading-edge flap schedule, plus Direct Law fallback on battle damage or pilot override.
- **Atmosphere:** full ISA 0–25 km (troposphere + lower/upper stratosphere) with density, pressure, temperature and speed-of-sound vs altitude; Mach/CAS/EAS/TAS; optional wind, gusts and turbulence.
- **Turbofan jet propulsion:** dry military thrust + afterburner (reheat) thrust vs altitude and Mach number, realistic spool-up/spool-down lag, TSFC fuel flow (dry vs afterburner), variable exhaust nozzle area, overheat/fire/flameout state.
- **Ground handling:** spring-damper tricycle gear contacts (steerable nosewheel + main gear with differential brakes), taxi, takeoff, aerodynamic braking and landing, belly landings, ditching, wrecks that stay (D-734 to D-737, D-746) and lose their outer wings, tails, fins and nose in a hard impact (D-800 to D-803), tailhook/arrestor hook for carrier jets. Stands and taxi routes are plain data (`airfield.rs`), followed by the taxi line and a scripted driver (D-640 to D-644). Buildings, vehicles and parked jets are solid: boxes in `sortie-core/src/solids.rs`, swept against the hull of the jet, with damage by speed, the same on server and client (D-680 to D-687).
- **Structural/g-loads:** over-g damage, pilot g-effects (grey-out, blackout, red-out, G-suit tolerance) as an option.
- **Ejection and the last seconds:** a seat with the published limits of the ACES II, and a short cockpit scene before a crash that no way out can prevent (D-739, D-742 to D-745). Canopy, seat, pilot and parachute are seen from outside, for computer pilots too (D-805 to D-808).
- **Data-driven:** all aircraft values in `aircraft.ron`, each with `source` and `estimated` flags.
- **Validation tests (acceptance gates, automated):** for each aircraft the headless runner measures max level Mach/speed at sea level and altitude, initial climb rate, stall/approach speed, sustained and instantaneous turn rate, and takeoff roll, and asserts they land within ±5% (hard) of published data and within ±2% (target) where authoritative published data exists. Failure fails CI.

### 7.2 Weapons, sensors, and damage
Internal rotary/revolver autocannons (e.g. M61A1 20mm Vulcan) with ballistics (muzzle velocity, drag, gravity, tracer pattern, EEGS lead funnel), air-to-air missiles (IR short-range like AIM-9 and active-radar medium-range like AIM-120 with proportional navigation guidance, boost-sustain motors, and proximity fuzes), air-to-ground ordnance (Mk 82/84 bombs, Hydra 70 rockets), external fuel tanks, and chaff/flare countermeasures. Basic pulse-Doppler radar & RWR abstraction, with a radar echo for each jet and side (`docs/radar-plan.md`). Hit detection against simplified **per-part hit volumes** (not the render mesh), with subsystem damage (engine, hydraulics/FBW, fuel, radar, control surfaces, gear). Damage feeds back into aerodynamics and visual damage-state swaps.

### 7.3 AI
Behaviour-tree/state-machine pilots: patrol, intercept, attack, defend, evade, return to base, formation flying, bomber defence and escort. Difficulty scales perception, reaction time and gunnery, **not** physics cheating. AI flies the real flight model through the same controls.

### 7.4 World
Terrain collision (fast heightfield queries with a per-tile spatial cache), airfields with runways and facilities, destructible ground targets and strategic airfield objectives (as in LAC), day/night and weather presets. The base has a ground crew and up to 20 people at work (`sortie-app/src/crew.rs`). They are scenery on the player's own machine and change nothing in the simulation (D-660 to D-665, D-688 to D-694).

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
*Accept:* free-fly camera over a 40×40 km map (expanded to 163.84×163.84 km via a single nested core+outer quadtree in D-230..D-236, keeping the 40.96 km centre at 20 m heights / 10 m albedo and surrounding it with 80 m heights / 40 m albedo); Potato tier meets its budget at ≥ 60 fps on the reference low-end device (or ≥ 60 fps projected from llvmpipe-relative metrics where hardware isn't available); screenshot critique round complete; no visible LOD cracks or pops in a recorded flythrough.

### Phase B — Flight
**M3 — Flight model v1 (headless).** Rigid body, 0–25 km ISA atmosphere, transonic/supersonic aero tables, turbofan jet propulsion with afterburner, fly-by-wire control laws, tricycle ground contact; flight-test runner; first hero aircraft (`f16c`) data.
*Accept:* automated performance validation passes within tolerance for the F-16C; high-AoA flight, stalls/spins, afterburner climb/supersonic dash, and ground handling behave plausibly in recorded test sorties.

**M4 — Aircraft rendering and animation.** glTF loader, model validator, LOD generation, material system (lite-PBR + Potato vertex-lit path), control-surface/gear/nozzle/afterburner/canopy animation driven by sim state, blob shadows, damage-variant swapping, tactical skins.
*Accept:* hero aircraft #1 (`f16c`) at full visual spec; turntable gallery at all LODs; animations track controls correctly; Potato budget met with 16 aircraft on screen.

**M5 — Input, camera, modern HUD, 3D cockpit.** SDL2 bindings and calibration for keyboard/mouse/gamepad/joystick/HOTAS, multi-mode view system (cockpit, chase, flyby, padlock), 3D glass cockpit with working HUD combiner, MFDs and RWR, rebindable controls with saved profiles.
*Accept:* fully flyable with keyboard, gamepad and joystick; HUD and cockpit instruments agree with sim state; bindings persist.

**M6 — Playable offline slice.** Take-off, flight, landing, taxi, M61 Vulcan gunnery and AIM-9 missile combat, one training mission and one combat intercept mission in Lua; basic sound (jet turbine/afterburner, guns, missiles, wind, cockpit tones, doppler, cockpit/exterior mixes), contrails, explosions, smoke and fire effects.
*Accept:* a complete, enjoyable start-to-finish sortie on the Potato tier; first playtest notes logged.

### Phase C — Depth
**M7 — AI, weapons and damage.** Autocannon ballistics, IR/ARH air-to-air missiles, bombs/rockets, chaff/flares, radar/RWR abstraction, per-part hit volumes, subsystem damage with visual and aerodynamic consequences, AI wingmen and bandit pilots (BVR/WVR BFM).
*Accept:* scripted AI duels produce plausible, non-cheating modern dogfights; damage regression tests pass.

**M8 — Content scale-up.** Aircraft batch 2 (hero #2 F-15C, #3 F/A-18C, then 4–6 more modern jets), more theatres (Desert, Mountain, Maritime islands), trees/buildings/modern concrete airbases, weather and time of day (stages S2, S4 and S5 of `docs/sky-plan.md`).
*Accept:* every shipped aircraft passes the model validator and flight validation; every theatre meets the Potato budget.

**M9 — Missions and campaign.** Tutorials and combat missions in Lua (offence, defence, escort, strategic airfield attack), mission selection UI, gun-camera film recording and replay, debrief screen.
*Accept:* at least four narrated tutorials and a set of combat missions across theatres playable start to finish.
*Status (2026-12-25):* nine training flights and 15 combat missions, an escort among them, on two maps, each flown by the computer in the tests. One more is a race with an eclipse, flown and landed in its test as well. A campaign of the ten fights over the Sierra and Nordland with five jets, saved between sessions. Nobody has flown them by hand. A film of the flight can be watched from any camera, from the pause menu and the debrief, and kept on disk (D-655). An instructor reads the hints of the training flights out, and a wingman or controller speaks in the fights (D-910 to D-916). **Left:** flying them all by hand.

### Phase D — Multiplayer and release
**M10 — Netcode.** Sortie-native UDP protocol: join, state sync, interpolation, dead reckoning, lag-compensated hits, head-to-head mode, dedicated server built on headless `sortie-sim`.
*Accept:* 2-player and 10-player sessions are stable under simulated latency, jitter and loss; server runs headless on a Pi-class machine.
*Status (2026-12-25):* hosting, joining, a list of games on the local network, chat, scores, free for all, teams and duel work in the game and through `sortie-server`, with bombs and AIM-120s (D-651, D-652), and take-off, landing and rearming online (D-820 to D-829). The owner reports that it worked at a college (network and number of players not recorded). Ten players with 22 AI pilots stay stable for ten simulated minutes on a bad link (`docs/perf-log.md`). **Left:** a run on a Raspberry Pi, a list of servers on the internet.

**M11 — Polish and compatibility.** Menus and settings, auto-quality benchmark, resolution scaling UX, accessibility, controller profile library, save/config migration, crash handling, localisation hooks.
*Accept:* clean first-run experience on every reference machine; no known crashers; settings persist.

**M12 — Packaging and release.** AppImage and Flatpak builds (x86_64 and aarch64), Arch PKGBUILD, Raspberry Pi package, reproducible release script, docs and contributor guide, asset-credit audit.
*Accept:* installs and launches from the artefacts on a clean machine of each reference type.
*Status (2026-12-25):* `packaging/` builds `sortie-setup` (replacing Inno Setup on Windows), per-platform delta `.manifest` + `.files`, offline archives (`.zip` / `.tar.zst`), `.deb`, AppImage, Flatpak and Arch `PKGBUILD`; `.github/workflows/release.yml` builds and tests them on clean Linux and Windows runners. **Left:** a run on real reference machines, a Flathub build from source.

**0.7.0 — Simulated cockpits.** Every control, gauge and screen of all six jets gets a working system behind it. Stages, rules, progress and the list of
controls: `docs/cockpit-simulation-plan.md`.

*Status (2026-12-26):* all stages are built and version 0.7.0 is set. **Left:** a try by a person on a real PC, then the release.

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
| GL 3.3/GLES 3.0 limits constrain visuals | Budgets in §5; benchmarks from M1; every effect has a cheap fallback |
| Detailed aircraft take too long to author | Source verified CC0/CC-BY artist-made `.glb`/`.gltf` models (hero-three first) and run them through an automated headless-Blender + `meshopt` optimisation/LOD/rigging pipeline (`sortie-tools bake` + `validate-model`) |
| Flight model "feels wrong" despite passing numbers | Numeric gates plus real-pilot-style qualitative test flights logged per aircraft; tune derivatives, not just performance points |
| Accidentally copying LAC code or assets | Rule in §1; notes in our own words; asset credits audit before release |
| Code drift and sprawl | Strict crate boundaries, lint-gated CI, one milestone at a time, decisions log, separate review pass for sim/net |
| Performance claims untestable without the actual old hardware | llvmpipe as a proxy, per-frame budget counters (draw calls, tris, VRAM), and real runs on whatever low-end machines/Pi are available |

---

## 11. Resolved charter decisions
1. Which three hero aircraft? → *Pivoted to modern jet era (D-004, D-051): **F-16C Fighting Falcon (Block 50)**, **F-15C Eagle**, and **F/A-18C Hornet**.*
2. Project licence (default MIT OR Apache-2.0, valid because no LAC code is copied). → *MIT OR Apache-2.0 (D-002).*
3. Flight-model parameters: derive from published NASA/USAF/aerodynamic data only. → *Confirmed; sources catalogued in `docs/reference-notes/hero-aircraft.md`.*
4. Minimum supported GL version: desktop GL 3.3 / GLES 3.0 floor (raised from 3.1 for instancing, D-512) verified on hardware and llvmpipe.