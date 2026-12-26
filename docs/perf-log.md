# Performance log

Measurements per milestone. Method unless stated: `just bench` (release
build, vsync off, `glFinish` every frame so `frame_cost` is the full
serialised CPU+GPU cost of a frame, 600 frames, statistics over the last 240).
llvmpipe runs use SDL's offscreen driver (EGL pbuffer).

Dev machine: Intel Core i5-1235U (Alder Lake, 10 cores / 12 threads), Iris Xe Graphics (ADL GT2),
Mesa 26.3.1, LLVM 23.1.5, Linux 7.3 (CachyOS), 15 GiB RAM.

## M0: window, sky gradient, profiler overlay (2026-11-28)

Scene: one full-screen analytic sky pass (sky gradient, sun glow and disc,
distant-ground haze, sRGB encode, dither) plus the profiler overlay (one
batched draw of ~440 quads). 1280×720.

| Renderer | API / dialect | frame_cost mean | p99 | fps (serialised) | GPU time | Draws | Tris | Texture |
|----------|---------------|-----------------|-----|------------------|----------|-------|------|---------|
| llvmpipe (256-bit) | GL 4.6 / GLSL 140 | 9.73 ms | 12.04 ms | 102.6 | n/a (software) | 2 | 871 | 5.1 KB |
| llvmpipe (256-bit) | GLES 3.2 / ESSL 300 | 10.80 ms | 14.29 ms | 92.4 | n/a (software) | 2 | 883 | 5.1 KB |
| Iris Xe (ADL GT2) | GL 4.6 / GLSL 140 | 1.84 ms | 4.61 ms | 533 | 0.49 ms (p99 0.54) | 2 | 895 | 5.1 KB |

Observations:

- **The full-screen analytic sky costs about 9 ms per 720p frame on llvmpipe**,
  more than half a 60 fps budget, while the GPU does it in about 0.4 ms. Most
  of it is per-pixel transcendental maths (`pow`, `exp`, sRGB encode). For M2's
  Potato tier the sky should be evaluated per vertex on a modestly tessellated
  dome (or at reduced resolution) with only encode and dither per pixel; terrain
  will also cover much of the screen. Re-measure in M2.
- Triangle counts vary slightly between runs because the profiler's text
  changes length; the overlay is one draw call regardless.
- Hardware frame cost is dominated by `glFinish` round trips, not shading
  (GPU time 0.49 ms).
- Vsync: the dev machine's compositor did not throttle SDL's X11 or Wayland
  backends (frame interval about 5 ms with vsync requested). Environmental;
  revisit with presentation timing in M11.
- Image agreement: hardware vs llvmpipe GL vs llvmpipe GLES differ by at most
  4/255 per channel (mean 0.005), only at the anti-aliased sun edge.

## M1: renderer core, lit test mesh (2026-12-04)

Scene `lit-mesh`: analytic sky pass, one lit torus (2 304 triangles,
20-byte vertices, per-pixel key + hemisphere ambient + specular + haze) and
the profiler overlay. 1280×720, `just bench 600 lit-mesh`.

| Renderer | API / dialect | frame_cost mean | p99 | GPU time | Draws | Tris | Texture |
|----------|---------------|-----------------|-----|----------|-------|------|---------|
| Iris Xe (ADL GT2) | GL 4.6 / GLSL 140 | 0.88 ms | 1.48 ms | 0.44 ms (p99 0.44) | 3 | 3 207 | 5.1 KB |
| llvmpipe (256-bit) | GL 4.6 / GLSL 140 | *23.6 ms (provisional)* | *28.5 ms* | n/a | 3 | 3 183 | 5.1 KB |
| llvmpipe (256-bit) | GLES 3.2 / ESSL 300 | *23.9 ms (provisional)* | *29.7 ms* | n/a | 3 | 3 191 | 5.1 KB |

**The llvmpipe rows are not valid absolute numbers.** A game was using
about two CPU cores during the run (load average 14.7 on 12 threads), and
llvmpipe rasterises on the CPU. The `sky` scene, which measured 9.7 ms in
M0, measured 21.0 ms in the same conditions. The relative cost of the
lit-mesh pass under that load was about +5.6 ms (sky 21.0 → lit-mesh 26.6
in a back-to-back 300-frame pair). Re-measure on an idle machine at the
start of M2, before the terrain budget work. The hardware GPU-timer figure
(0.44 ms) is unaffected and is the same as M0's sky-only 0.49 ms within
noise, so the torus costs almost nothing on a GPU.

Golden-image agreement (D-032), 640×360, scene time 2 s, against goldens
rendered on llvmpipe GL:

| Renderer / API | sky: max / mean | lit-mesh: max / mean | outliers > 8/255 |
|----------------|-----------------|----------------------|------------------|
| llvmpipe GLES | 0 / 0.000 | 0 / 0.000 | 0 |
| Iris Xe GL 3.1 context | 7 / 0.005 | 58 / 0.004 | < 0.001% (silhouette pixels) |
| Iris Xe GLES 3.0 context | 7 / 0.005 | 58 / 0.004 | < 0.001% (silhouette pixels) |

## M2: real-world Sierra Range terrain, shared atmosphere, sky cubemap (2026-12-21)

Scene `terrain`: 40.96 × 40.96 km **Sierra Range** (real-world U.S. Geological
Survey 3DEP 2049² elevation 990–4,440 m over Owens Valley & Mt. Whitney +
4096² USGS satellite orthophotography `albedo.png` + offline-baked 2049²
normals/12-direction horizon AO `normal_ao.png` + 4 Poly Haven CC0 micro-detail
textures packed into `detail.png`, flattened 3,000 m Sierra Range AFB RWY 16/34,
64² sky environment cubemap for fresnel water reflection + sun glint, shared
exponential aerial perspective, drawn before the sky pass for early-Z
rejection) plus profiler overlay. 1280×720.

| Renderer | API / tier | frame_cost mean | p99 | fps (serialised) | GPU time | Draws | Tris | Texture |
|----------|------------|-----------------|-----|------------------|----------|-------|------|---------|
| llvmpipe (256-bit) | GL 4.6 / sky | 6.58 ms | 8.29 ms | 149.3 | n/a (software) | 2 | 871 | 0.13 MB |
| llvmpipe (256-bit) | GL 4.6 / lit-mesh | 7.86 ms | 14.24 ms | 120.9 | n/a (software) | 3 | 3 187 | 0.13 MB |
| llvmpipe (256-bit) | GL 4.6 / Sierra Potato | 49.37 ms | 80.38 ms | 20.1 | n/a (software) | 42 | 100 099 | 28.13 MB |
| llvmpipe (256-bit) | GLES 3.2 / Sierra Potato | 71.94 ms | 116.67 ms | 13.7 | n/a (software) | 42 | 99 467 | 28.13 MB |
| Iris Xe (ADL GT2) | GL 4.6 / Sierra Potato | 2.43 ms | 6.84 ms | 403.3 | 1.86 ms (p99 5.23) | 43 | 100 119 | 28.13 MB |
| Iris Xe (ADL GT2) | GL 4.6 / Sierra Medium | 2.83 ms | 6.50 ms | 346.7 | 1.99 ms (p99 5.33) | 65 | 155 163 | 108.15 MB |

Observations:

- **Potato budget met with large headroom even over 3,400 m alpine relief:**
  42–43 draw calls (budget ≤ 150), ~100 k triangles (budget ≤ 150 k), 28.1 MB
  texture memory (budget ≤ 128 MB), max LOD border gap 0.08 m. Iris Xe runs
  Potato at 1.86 ms GPU (403 fps) and Medium at 1.99 ms GPU (347 fps).
- **Offline pre-bake wins:** loading pre-baked `albedo.png` + `normal_ao.png` +
  `detail.png` cut terrain load/upload time by ~10× (from 3.8 s to 333–493 ms).
- **Early-Z sky skip works:** drawing opaque terrain/meshes before the sky at
  depth `1.0` (`DepthMode::TestOnly`) eliminates sky shading over terrain
  pixels, bringing `lit-mesh` on llvmpipe down to 7.86 ms (121 fps).
- **GL 3.1 vs GLES 3.0 agreement on Sierra Range (1280×720):** max channel
  difference 1/255, mean 0.026, 0.000% outliers.

## M4: CC-BY aircraft & 3D cockpit integration (`sortie-assets`, `sortie-render`) (2026-12-21)

Scenes over real-world **Sierra Range** with baked `meshopt` F-16C Block 50
(`data/aircraft/f16c/`, CC-BY 4.0):

- `aircraft-chase`: single F-16C (LOD0 29,215 tris, animated flaperons /
  stabilators / rudder, additive Mach-diamond afterburner plume) + HUD +
  profiler overlay.
- `aircraft-cockpit`: first-person 3D F-16C cockpit (`f16c_cockpit_*.glb`,
  34,455 tris, anchored at `eye_point_cockpit`, animated stick/throttle/pedals,
  live CPU-rasterised `mfd_L`/`mfd_R`/`rwr`/`ded` avionics, translucent
  `hud_combiner` with collimated HUD) + profiler overlay.
- `aircraft-formation`: **16 F-16Cs on Potato tier** (`1×LOD0 + 1×LOD1 +
  7×LOD2 + 7×LOD3`, `LOD2`/`LOD3` merged into 1 static draw call per aircraft,
  shared `1024²` texture atlas = 5.33 MB for all 16 jets) + Sierra Range +
  profiler overlay.

1280×720, `vsync=false`, `glFinish` per frame, 60 frames on Mesa llvmpipe:

| Renderer | API / scene / tier | frame_cost mean | p99 | fps (serialised) | Draws | Tris | Texture |
|----------|--------------------|-----------------|-----|------------------|-------|------|---------|
| llvmpipe (256-bit) | GL 4.6 / `aircraft-formation` Potato (16 jets) | 46.65 ms | 58.87 ms | 21.0 | 75 | 146 729 | 33.46 MB |
| llvmpipe (256-bit) | GLES 3.2 / `aircraft-formation` Potato (16 jets) | 44.62 ms | 64.31 ms | 21.9 | 75 | 146 737 | 33.46 MB |
| llvmpipe (256-bit) | GL 4.6 / `aircraft-chase` Potato | 51.45 ms | 57.32 ms | 19.4 | 47 | 125 216 | 33.46 MB |
| llvmpipe (256-bit) | GL 4.6 / `aircraft-cockpit` Potato | 69.46 ms | 76.25 ms | 13.9 | 58 | 149 988 | 38.99 MB |
| llvmpipe (256-bit) | GL 4.6 / `aircraft-chase` Medium | 124.06 ms | 195.40 ms | 8.1 | 62 | 159 792 | 134.81 MB |
| llvmpipe (256-bit) | GL 4.6 / `aircraft-cockpit` Medium | 186.17 ms | 207.71 ms | 5.3 | 79 | 198 004 | 161.67 MB |

GL 3.1 vs GLES 3.0 agreement on llvmpipe (1280×720):

| Scene | Max channel diff | Mean channel diff | Outliers (> 8/255) |
|-------|------------------|-------------------|--------------------|
| `aircraft-chase` (Medium) | 2 / 255 | 0.017 | 0.000% |
| `aircraft-cockpit` (Medium) | 3 / 255 | 0.010 | 0.000% |
| `aircraft-formation` (Potato, 16 jets) | 1 / 255 | 0.008 | 0.000% |

Observations:

- **16-aircraft Potato budget strictly met on both GL 3.1 and GLES 3.0:**
  75 draw calls (budget ≤ 150), 146.7 k triangles (budget ≤ 150 k), and
  33.46 MB total texture VRAM including terrain (budget ≤ 128 MB; all 16
  F-16Cs share one 5.33 MB `1024²` sRGB atlas).
- **Static batching of far LODs (`LOD2`/`LOD3`) pays off:** merging rest-pose
  nodes by material cuts distant jets to 1 draw call each, keeping 16 active
  jets + terrain + sky + overlay under half the Potato draw-call ceiling.
- **Potato vertex-lit shader vs Medium lite-PBR:** ~2.4× faster on software
  llvmpipe (`51.5 ms` vs `124.1 ms` in `aircraft-chase`) while preserving
  identical warm-key/cool-fill palette and aerial haze.

---

## M5–M6 — Controls, cameras, combat effects, Lua missions & audio (`m5-flight`)

Release build (`target/release/sortie`, `--tier potato --size 1280x720 --no-vsync --no-profiler --bench`, `glFinish()` every frame) on headless `SDL_VIDEODRIVER=offscreen`, `LIBGL_ALWAYS_SOFTWARE=1` (Mesa llvmpipe LLVM 23.1.7, GL 4.6 / GLSL 140):

| Scenario | Frames | Mean `frame_cost` (ms) | p99 `frame_cost` (ms) | FPS (llvmpipe) | Draw calls (≤ 150) | Triangles (≤ 150k) | Texture MB (≤ 128) |
|---|---:|---:|---:|---:|---:|---:|---:|
| `--scene terrain` (Sierra Range baseline) | 120 | 35.26 | 38.79 | 28.2 | 40 | 98,561 | 28.13 |
| `--combat-demo` (2× F-16C + M61A1 tracers + AIM-9 smoke + flares + kill fireball) | 120 | 39.02 | 43.89 | 25.6 | 54 | 136,686 | 38.99 |
| `--mission 02_intercept` (RWY 34 scramble + AI bandit + Lua 5.4 VM + HUD/banner) | 120 | 34.99 | 38.86 | 28.5 | 56 | 138,992 | 38.99 |
| `--open-menu` (Start Menu overlay + live Sierra Range 3D backdrop) | 60 | 41.01 | 45.17 | 24.3 | 51 | 137,020 | 38.99 |

- **Effects budget:** `EffectsPass` adds at most 2 draw calls (1 alpha-blended smoke/contrails + 1 additive tracers/flares/explosions), 0 texture bytes, and < 3,000 triangles on Potato; total combat scene stays at **54–56 draws, 136.7–139.0k tris, 38.99 MB textures**.
- **Headless mission throughput:** All 4 automated end-to-end Lua mission runs (`01_training` win & lose, `02_intercept` win & lose) at 120 Hz on real Sierra Range terrain complete in ~0.20 s wall time in `cargo test`.

---

## M5: scripted F-16C cockpit (`sortie-render::cockpit`) (2026-12-21)

Same PC as above, Mesa llvmpipe, `aircraft-cockpit`, 1280×720, no vsync,
`glFinish` per frame. The old build (`main`) and the new one were run in turn,
4 times each on GL 4.6: 60 frames per run on Potato, 20 on Medium and High.

| Tier | Old frame cost, 4 runs | New frame cost, 4 runs | Change of the median |
|------|------------------------|------------------------|----------------------|
| Potato | 37.5, 63.5, 62.6, 72.6 ms | 38.7, 60.8, 59.3, 59.8 ms | 63.0 → 59.6 ms, within the noise |
| Medium | 150.6, 152.1, 151.8, 150.6 ms | 163.2, 162.8, 164.6, 165.4 ms | 151.2 → 163.9 ms (+8%) |
| High | 215.6, 216.0, 219.0, 217.7 ms | 215.6, 217.3, 214.7, 216.6 ms | 216.9 → 216.1 ms, no change |

The first Potato pair ran much faster than the rest, before the CPU settled, so
Potato numbers are only good to about ±10%. Not measured on a hardware GPU.

| Tier | Draws old → new | Triangles in frame old → new | Texture MB old → new |
|------|-----------------|------------------------------|----------------------|
| Potato | 58 → 73 (limit 150) | 149,948 → 137,578 (limit 150,000) | 39.0 → 45.7 (limit 128) |
| High | 123 → 158 | 294,608 → 367,241 | 161.7 → 248.4 (limit 1 GB) |

| Cockpit model | Old | New |
|---------------|-----|-----|
| High triangles | 34,455 | 54,241 |
| Potato triangles | 34,455 | 22,117 |
| Materials High / Potato | - | 5 / 4 |

GL and GLES pictures on High differ by at most 4 of 255 levels in the forward,
down, left and right views. The High and Medium triangle counts include a
second pass over the cockpit for the shadow map.

Looked at in rounds, with the faults found and fixed:

1. Sky showed around the panel edges and under the deck; the interior was too
   blue; tapes and belts were hard to read.
2. The new block under the deck hid the top row of up-front keys and the
   corners of the RWR and DED; the headrest was blank.
3. Mach and altitude windows were buried behind the dial faces; gauge titles
   overlapped their numbers; lamp text sizes were uneven.
4. Lit lamps bled into their neighbours on Potato; canopy reflections were too
   weak to see.

---

## M5: graphics and UI (graphics session, `m5-graphics`) (2026-12-22)

Potato, 1280x720, Mesa llvmpipe, desktop GL, `--bench --frames 90 --no-vsync`. Frame cost is CPU time per
frame including software rasterisation. The machine was shared with other jobs, so absolute numbers drift
by up to 10 ms between sessions; each line compares two binaries run alternately in one session and gives
the median of three runs.

| Change | terrain | runway | chase | cockpit | combat | menu |
|--------|---------|--------|-------|---------|--------|------|
| Task 5: glare, grade, terrain light (t4 -> t5, ms) | 43.8 -> 44.6 | | 47.7 -> 48.2 | 57.4 -> 58.4 | 48.4 -> 48.5 | 34.4 -> 34.7 |
| Task 6: airfield, tint, anti-repetition, cheaper water and detail (t5 -> t6, ms) | 35.3 -> 31.1 | 43.4 -> 39.1 | 48.2 -> 40.2 | | | |
| Task 7: clouds, cloud shadow on Medium/High (t6 -> t7, ms) | 24.1 -> 26.6 | 39.2 -> 39.7 | 40.1 -> 41.1 | 50.4 -> 51.1 | 41.1 -> 41.6 | 28.8 -> 29.5 |
| Task 8: trees, airbase, Potato terrain range (t7 -> t8, ms) | 26.7 -> 30.9 | 39.5 -> 39.6 | 41.1 -> 41.4 | 51.1 -> 51.8 | 41.5 -> 41.8 | 29.6 -> 29.7 |

Draw calls, triangles and texture memory did not change in task 6 (terrain scene 41 to 42 draws,
101k triangles, 28.6 MB; runway 54 draws, 137k triangles, 46.2 MB).

Task 7 adds 1 draw call, about 200 triangles and 0.3 MB of texture in every scene with terrain. The
terrain scene's +2.5 ms is within that scene's run-to-run spread (a cloud-only toggle measured +0 to
+0.7 ms).

Task 8 timings were taken before the Potato terrain range change; that change only removes work. Draw
calls and triangles on Potato after task 8 (`.scratch/bin/budget.sh`), against the 150 / 150k limits:

| Scene | Draw calls | Triangles | Texture MB |
|-------|------------|-----------|------------|
| terrain | 40 | 83,995 | 29.0 |
| aircraft-chase | 45 | 106,466 | 34.4 |
| aircraft-cockpit | 69 | 113,312 | 46.6 |
| aircraft-formation (16 jets) | 70 | 127,921 | 34.4 |
| flight, chase | 48 | 114,694 | 46.6 |
| flight, cockpit | 68 | 111,148 | 46.6 |
| runway | 48 | 118,428 | 46.6 |
| mission 02 | 50 | 119,050 | 46.6 |
| combat demo | 51 | 116,904 | 46.6 |
| menu | 27 | 67,880 | 46.6 |
| forest, low (free camera) | 33 to 50 | 73k to 116k | 46.6 |

Before task 8 the formation scene was at 146,141 triangles and the cockpit scene at 137,036.

Rejected in task 7: the cloud-shadow lookup as a uniform branch in one terrain program (+4 to +6 ms).

Rejected in task 6: a third, large-scale detail texture fetch (+3 to +5 ms); the first airfield shader
without region branches (+4.9 ms in the runway view).

Task 9: final image pass, dynamic resolution, compressed terrain colour. Same setup; medians of 2 to 3
alternating runs per line. Numbers in a line come from one session; lines from different sessions are
not comparable.

| Change | terrain | runway | chase | cockpit | combat | menu |
|--------|---------|--------|-------|---------|--------|------|
| Potato, render scale pinned at 1 against dynamic (240 frames, ms) | 35.1 -> 28.1 | 38.4 -> 31.9 | 38.3 -> 31.5 | 49.0 -> 38.3 | 38.8 -> 32.1 | 29.5 -> 25.9 |
| Potato, render scale 1 against 0.6 (ms) | 35.2 -> 25.2 | 38.1 -> 29.2 | 38.2 -> 29.2 | 48.4 -> 35.7 | 38.5 -> 29.7 | 29.0 -> 23.5 |
| High, FXAA off -> on (ms) | 182.9 -> 190.9 | | 177.7 -> 186.5 | | | |
| Potato GL, terrain colour RGBA8 -> S3TC (ms) | 22.5 -> 26.7 | | 31.3 -> 35.9 | | | 29.0 -> 33.6 |
| High GL, terrain colour RGBA8 -> S3TC (ms) | 142.2 -> 192.0 | | 138.2 -> 186.9 | | | 95.0 -> 120.6 |
| Potato GLES, terrain colour RGBA8 -> ETC2 (ms) | 35.3 -> 35.3 | | 37.9 -> 37.9 | | | 29.1 -> 29.0 |
| High GLES, terrain colour RGBA8 -> ETC2 (ms) | 142.9 -> 143.3 | | 137.8 -> 139.1 | | | 95.8 -> 95.9 |

- Potato at scale 1 draws straight to the window, so the pass costs nothing until the frame time needs it.
  On llvmpipe the controller settles near the 0.6 floor, because no scale reaches 16.7 ms there.
- FXAA costs 8 to 9 ms on High under llvmpipe (4.5%). It is one full-screen pass of 9 fetches per pixel,
  about 0.1 to 0.3 ms on an integrated GPU at 720p (estimate, not measured here).
- llvmpipe decodes S3TC on every texel fetch, which makes it 15% (Potato) to 35% (High) slower. Mesa
  unpacks ETC2 to RGBA8 at upload, so it costs nothing there. Compression is therefore off on software
  renderers and on for hardware, where decoding is free and the macro colour shrinks 4x: Potato 2048²
  21.3 -> 5.3 MB, High 4096² 85.3 -> 21.3 MB (with mips; computed from the block size). Encoding at load
  on this 16-thread CPU: BC3 111 ms (2048²) and 435 ms (4096²); ETC2 565 ms and 1957 ms. A 4-core
  board would take roughly 4x as long (estimate).
- `examples/texcomp_check.rs` reads compressed and plain uploads back through the driver. For 1024² of
  Sierra macro colour it measured BC3 at 40.0 dB PSNR and ETC2 at 40.0 dB (39.0 dB before the
  ETC2 encoder tried both roundings of each base channel), with alpha (land-use class)
  exact in both.

Task 10: High-tier aircraft sun shadow (D-161); bloom not added (D-162). t9c -> t10a, medians of 3 (High)
and 2 (Potato) alternating runs.

| Tier | terrain | runway | chase | cockpit | combat | menu |
|------|---------|--------|-------|---------|--------|------|
| High (ms) | 112.0 -> 119.2 (no jet; noise) | 124.7 -> 127.7 | 138.0 -> 138.0 | 209.3 -> 209.2 | 138.9 -> 139.2 | 94.7 -> 94.7 |
| Potato (ms) | 35.0 -> 34.7 | 38.1 -> 38.0 | 37.6 -> 37.8 | 48.1 -> 48.5 | 38.5 -> 38.4 | 28.7 -> 28.7 |

The shadow only exists below 600 m AGL. In the runway view it adds 6 draw calls (the LOD 1 parts),
8,017 triangles, 0.5 MB (mask and depth) and +3.0 ms (2.4%) on llvmpipe. Elsewhere it costs nothing.
The terrain scene has no aircraft, so its +7 ms is run-to-run spread; its first runs were 84.6 and
90.9 ms.

Graphics session total: base (merge a6b8757, before any graphics task) against final (task 10), Potato,
llvmpipe, desktop GL, render scale 1, medians of 3 alternating runs in one session.

| Scene | Base ms | Final ms | Change |
|-------|---------|----------|--------|
| terrain | 49.8 | 38.7 | -22% |
| runway | 43.7 | 39.0 | -11% |
| chase | 48.3 | 37.9 | -22% |
| cockpit | 57.8 | 48.6 | -16% |
| combat | 48.9 | 38.5 | -21% |
| menu | 51.8 | 28.9 | -44% |

Final Potato budget: 27 to 70 draw calls, 67,880 to 127,921 triangles, at most 46.6 MB of textures in
every scene (limits 150 / 150,000 / 128 MB). Dynamic resolution then takes a further 18 to 22% off on
llvmpipe. Not measured: any hardware GPU, including the effect of texture compression.

## High-tier graphics pass (volumetric clouds, shadows, jet skin), 2026-12-22

RTX 4050 Laptop, Windows, desktop GL 3.1, 1920x1080, no vsync, 500 frames (600 for the view from above).

| View | Tier | GPU ms | p99 | Draws | Triangles | Textures MB |
|------|------|--------|-----|-------|-----------|-------------|
| chase | High | 1.19 | 1.24 | 124 | 322,221 | 229.5 |
| cockpit | High | 1.43 | 1.50 | 166 | 390,397 | 229.5 |
| runway chase | High | 1.20 | 2.09 | 137 | 353,588 | 229.5 |
| inside a cloud | High | 3.04 | 3.44 | 60 | 146,983 | 229.5 |
| chase | High, GLES 3.2 | 1.23 | 1.52 | 124 | 323,349 | 229.5 |
| chase | Medium | 0.36 | 0.37 | 75 | 186,643 | 189.2 |
| chase | Potato | 0.22 | 0.23 | 47 | 112,912 | 30.6 |

Not measured: llvmpipe and any integrated GPU. The golden images could not be run on this machine (no Mesa).

## New F-16C exterior, 2026-12-22

RTX 4050 Laptop, Windows, desktop GL 3.1, 1920x1080, no vsync, 400 frames, one run each. Before -> after.

| View | Tier | GPU ms | Draws | Triangles | Textures MB |
|------|------|--------|-------|-----------|-------------|
| chase scene | High | 0.97 -> 1.26 | 102 -> 93 | 267,225 -> 287,109 | 115.9 -> 121.2 |
| 16-jet formation | High | 2.16 -> 3.39 | 108 -> 102 | 245,964 -> 278,614 | 115.9 -> 121.2 |
| runway chase | High | 1.18 -> 1.73 | 137 -> 123 | 353,588 -> 385,932 | 229.5 -> 234.8 |
| chase scene | Potato | 0.21 -> 0.22 | 45 -> 41 | 106,472 -> 103,060 | 18.4 -> 18.4 |
| 16-jet formation | Potato | 0.19 -> 0.20 | 70 -> 69 | 127,921 -> 134,726 | 18.4 -> 18.4 |
| runway chase | Potato | 0.34 -> 0.30 | 48 -> 44 | 118,426 -> 115,014 | 30.6 -> 30.6 |

LOD triangles: High 39,689 / 21,511 / 1,676 / 487, Potato 25,803 / 20,768 / 1,418 / 487. LOD1 misses its 8k target:
texture seams stop the simplifier. Not measured: llvmpipe (no Mesa found on this machine).

## UI redesign, menus and hangar, 2026-12-22

Potato, 1280x720, Mesa llvmpipe, desktop GL, `--bench --frames 90 --no-vsync`. Medians of 3 alternating runs
against the build before the redesign, on a PC with other work running.

| View | Before ms | After ms | Draw calls | Triangles | Textures MB |
|------|-----------|----------|------------|-----------|-------------|
| Main menu | 42.1 | 9.9 | 23 -> 4 | 64,198 -> 26,222 | 46.6 -> 18.2 |
| Settings, flight keys | - | 9.0 | 4 | 26,658 | 18.2 |
| Mission 02 | 44.9 | 45.9 | 46 | 115,660 | 46.6 |

The menu is cheaper because it no longer draws a map. The flight difference is inside the run-to-run spread
(44.2 to 67.7 ms before, 45.3 to 46.3 ms after). Not measured: any hardware GPU.

## F-16C detail pass, 2026-12-22

This PC, Linux, 1280x720, offscreen desktop GL 3.1, no vsync. Before is commit `ed755a7`. Iris Xe: GPU ms, mean of two
300-frame runs (Potato formation: median of eight 800-frame runs, which ranged 1.91-2.57 before and 1.82-2.44 after).
llvmpipe: frame cost ms, mean of two 25-frame runs, so differences of a few percent there are noise.

| View | Tier | Iris Xe ms | llvmpipe ms | Draws | Triangles |
|------|------|-----------|-------------|-------|-----------|
| chase scene | Potato | 2.15 -> 1.86 | 40.1 -> 40.0 | 41 -> 42 | 102,754 -> 99,212 |
| 16-jet formation | Potato | 2.25 -> 2.00 | 33.3 -> 30.4 | 69 -> 70 | 131,846 -> 119,855 |
| chase scene | High | 4.12 -> 3.90 | 206.9 -> 228.0 | 93 -> 94 | 286,803 -> 286,605 |
| 16-jet formation | High | 7.88 -> 7.67 | 257.7 -> 267.5 | 102 -> 103 | 275,734 -> 264,542 |

Texture memory is unchanged. High on llvmpipe costs about 10% more in the chase scene; llvmpipe is meant for Potato.
LOD triangles: High 39,588 / 7,677 / 2,076 / 454, Potato 22,257 / 7,677 / 2,076 / 454.

## Sky plan S0 and S1 (2026-12-22)

llvmpipe (LLVM 23.1.7), Potato, 1280x720, desktop GL, 100 frames. Fastest of three alternating runs, `ed755a7` -> S1.

| Scene | Frame cost ms |
|-------|---------------|
| terrain | 40.7 -> 41.7 |
| aircraft chase | 46.2 -> 43.1 |
| sky | 12.3 -> 12.0 |

**Not reliable yet:** other jobs kept the load near 8 on 12 threads, and one binary varied from 46 to 81 ms. Repeat on a
quiet machine. No GPU was measured.

Solving the air takes 0.4 to 0.5 s and filling a table 0.4 to 0.6 s (4 threads, same loaded machine), once per map and
sun height. The sky texture is 0.125 MB; no draw call was added.

---

## Sierra Range 164 km map expansion (`sierra-164km`) (2026-12-22)

163.84 × 163.84 km outer map (80 m heights, 40 m albedo/landuse, 2049² normals/AO) surrounding the
40.96 × 40.96 km core (20 m heights, 10 m albedo/landuse, 2049² normals/AO) in one nested 9-level
quadtree, with 240 km far clip plane, cloud spatial grid + camera-centred 40.96 km cloud-shadow window,
full-map `TreeGround`, and Potato `morph_start_ratio = 0.72` (D-230..D-237).

Same PC as above, Mesa llvmpipe (LLVM 23.1.7, 256-bit), desktop GL 4.6, 1280×720, `--no-vsync --bench`
(`glFinish` per frame). Before (`main` at `89e4f7a`, 40.96 km map) and after (`sierra-164km`, 163.84 km
map) were run alternately 3 times in one session for `terrain` Potato (300 frames each); High (30 frames)
and peak RSS (separate child processes) were measured in the same session. **llvmpipe is a CPU software
rasteriser, not a GPU; no hardware GPU was measured.**

| Scene / tier | Metric | Before (41 km) | After (164 km) | Change / Limit |
|---|---|---|---|---|
| `terrain` Potato (300f, median of 3) | `frame_cost` mean | 43.83 ms (43.83, 45.68, 42.74) | 46.10 ms (48.43, 46.10, 45.30) | +5.2% (within 10% limit) |
| `terrain` Potato (300f, median of 3) | `frame_cost` p99 | 54.90 ms | 58.29 ms | +6.2% |
| `terrain` Potato | Draw calls | 41 | 43 | ≤ 150 |
| `terrain` Potato | Triangles | 90,521 | 91,517 | ≤ 150,000 |
| `terrain` Potato | Texture memory | 29.04 MB | 55.71 MB | ≤ 128 MB |
| `terrain` Potato | Height VBO | 26.8 MiB (5,461 nodes) | 26.8 MiB (5,461 nodes) | 0% (L0/L1 skipped) |
| `terrain` Potato (median of 3) | Terrain upload time | 611 ms (611, 574, 614) | 1,144 ms (1,167, 1,138, 1,144) | +533 ms (2× PNGs decoded sequentially) |
| `terrain` Potato | Peak RSS | 350.1 MB | 430.9 MB | +80.8 MB |
| `terrain` High (30f) | `frame_cost` mean | 178.39 ms | 182.38 ms | +2.2% |
| `terrain` High | Draw calls / Triangles | 109 / 262,460 | 96 / 239,658 | −13 draws / −22.8k tris |
| `terrain` High | Texture memory | 116.15 MB | 222.83 MB | ≤ 1 GB |
| `terrain` High | Height VBO | 26.8 MiB (5,461 nodes) | 51.9 MiB (10,581 nodes) | +25.1 MiB |
| `terrain` High | Terrain upload time | 520 ms | 915 ms | +395 ms |
| `terrain` High | Peak RSS | 453.7 MB | 603.6 MB | +149.9 MB |
| `aircraft-formation` Potato (16 jets) | Draws / Tris / Tex | 70 / 127,921 / 34.4 MB | 70 / 129,239 / 61.04 MB | ≤ 150 / ≤ 150k / ≤ 128 MB |
| `aircraft-cockpit` Potato | Draws / Tris / Tex | 69 / 113,312 / 46.6 MB | 72 / 124,012 / 73.27 MB | ≤ 150 / ≤ 150k / ≤ 128 MB |

- **Zero >10% regression on llvmpipe:** Potato `terrain` median frame cost increased by +5.2% (+2.27 ms)
  while rendering 16× the geographic area (163.84² vs 40.96² km).
- **GL vs GLES golden agreement on 164 km `terrain`:** max 12/255, mean 0.051, 0.001% outliers (limits:
  mean ≤ 1.0, outliers ≤ 0.5%).
- **Sequential texture decode/downsample** kept Peak RSS to 430.9 MB on Potato and 603.6 MB on High on
  this 16 GB machine.

## All branches merged, 2026-12-22

Potato, 1280x720, llvmpipe, desktop GL, 30 frames. Counts only: several scenes ran at once, so times were not kept.

| Scene | Draws (150) | Triangles (150,000) | Textures MB (128) |
|---|---|---|---|
| `terrain` | 40 | 89,205 | 55.8 |
| `aircraft-chase` | 45 | 110,492 | 61.2 |
| `aircraft-formation` (16 jets) | 70 | 121,173 | 61.2 |
| `aircraft-cockpit` | 72 | 124,012 | 73.4 |
| Mission 02 | 52 | 117,588 | 73.4 |
| Main menu | 5 | 22,684 | 18.3 |

## Bolt-on stores, 2026-12-22

llvmpipe, `jet-views clean:low-quarter`, 640x360, F-16C without stores -> with the heaviest loadout (`strike`), LOD0.

| Tier | Draws | Triangles |
|------|-------|-----------|
| High | 19 -> 20 | 81,840 -> 87,176 |
| Potato | 13 -> 14 | 44,526 -> 46,822 |

Only the player's jet carries stores. Their textures are always loaded: about 2.7 MB on Potato and 24 MB on High. Frame
time was not measured: this machine has no GPU.

## Runway and airbase detail, 2026-12-22

llvmpipe on 4 cores, 1280x720, scale 1, before -> after. Potato frame cost is the median of three 40-frame runs, old and
new alternating; runs differ by up to 20%, so read it as a trend.

| View | Potato ms | Potato draws | Potato triangles | High draws | High triangles |
|------|-----------|--------------|------------------|------------|----------------|
| over the base | 41.2 -> 48.7 | 34 -> 45 | 69,275 -> 82,593 | 103 -> 114 | 246,701 -> 261,295 |
| on the apron | 41.0 -> 51.2 | 30 -> 41 | 60,321 -> 73,639 | 99 -> 111 | 236,729 -> 329,978 |
| runway chase | 45.9 -> 49.0 | 45 -> 49 | 116,012 -> 124,834 | 126 -> 130 | 389,786 -> 398,608 |

Texture memory is unchanged. The airbase mesh is 7,282 triangles. High on the apron draws the nearest parked jets at LOD1
(21k triangles each). Not measured on a GPU: this machine has none.

## Stores and airbase merged into main, 2026-12-22

Potato, 1280x720, llvmpipe, desktop GL. `a0256b8` -> merged. Median frame cost of three alternating 30-frame runs, with
other light work on the PC (load about 6 on 12 threads).

| View | Frame cost ms | Draws (150) | Triangles (150,000) | Textures MB (128) |
|------|---------------|-------------|---------------------|-------------------|
| runway chase | 45.6 -> 53.2 | 50 -> 55 | 116,950 -> 126,740 | 76.1 |
| on the apron | 40.1 -> 49.1 | 43 -> 54 | 83,361 -> 99,311 | 76.1 |
| runway cockpit | - | 78 | 130,280 | 76.1 |
| `aircraft-formation` (16 jets) | - | 70 | 128,167 | 63.8 |
| Mission 02 | - | 56 | 127,366 | 76.1 |

The runway chase costs about 17% more and the apron 22%, from the detailed pavement and base. No hardware GPU was measured.

## Motion blur and 3D resolution, 2026-12-22

Iris Xe, 1280x720, desktop GL, flyby camera low over the valley, 200 frames, two runs each. GPU ms, both runs. The PC was
in use by other jobs and the runs disagree widely, so read these as rough.

| Tier | Setting | GPU ms |
|---|---|---|
| Medium | blur off | 1.1, 3.2 |
| Medium | blur full | 2.8, 3.2 |
| High | blur off | 3.2, 5.4 |
| High | blur full | 3.2, 3.2 |
| High | 3D resolution 70% | 2.6, 3.1 |
| High | 3D resolution 50% | 2.4, 2.5 |

No extra texture memory: depth moved from a renderbuffer to a texture of the same size.

## Sense of speed, first batch, 2026-12-22

Free camera above the free-flight start (11800, 10600), heading 326, 960x540, llvmpipe, 12 frames. Counts only: the
machine was shared, so software-rendered times were not kept. The jet and cockpit are not in these views.

| Tier, height | Draws before | Draws after | Triangles before | Triangles after |
|---|---|---|---|---|
| Potato, 60 m | 39 | 52 | 85,087 | 92,701 |
| Potato, 300 m | 40 | 41 | 87,647 | 87,707 |
| High, 60 m | 100 | 137 | 247,535 | 325,139 |
| High, 300 m | 102 | 130 | 252,655 | 274,579 |

- Worst clutter found on Potato (3 places, 12 headings, widest view): 13,470 triangles and 19 draws (limit 15,000).
- Intel Iris Xe, High, 1920x1080, 300 frames, two runs: 27.1 to 30.0 ms of GPU time at 60 m. At 300 m the runs disagree
  (27.3 to 28.9 ms, then 33.6 to 26.8 ms), so there is no clear cost there. Other programs were running.
- Largest error of the jet's drawn movement per frame against speed x time, with frame times wandering by 5%: 50% at
  60 fps and 100% at 120 and 144 fps before, under 0.03% after (D-300).

## Sense of speed merged with stores and airbase, 2026-12-22

Potato, 1280x720, llvmpipe. Counts only. Limits: 150 draws, 150,000 triangles, 128 MB of textures.

| View | Draws | Triangles | Textures MB |
|---|---|---|---|
| free flight, `strike` loadout | 51 | 132,648 | 76.1 |
| runway cockpit | 85 | 132,384 | 76.1 |
| Mission 02 | 64 | 129,296 | 76.1 |
| runway chase | 63 | 128,690 | 76.1 |
| `aircraft-formation` (16 jets) | 70 | 128,167 | 63.9 |

## Opening airshow, 2026-12-22

Potato, 1280x720, llvmpipe. Counts only: other programs were running. Limits: 150 draws, 150,000 triangles, 128 MB of
textures. With the full jet model the third part drew 186,679 triangles, so Potato uses the next lighter one within 250 m.

| Beat | Draws | Triangles | Textures MB |
|---|---|---|---|
| 20.5, barrel rolls | 52 | 117,513 | 76.1 |
| 35.75, crossing | 55 | 124,481 | 76.1 |
| 40.3, opposite rolls | 50 | 122,419 | 76.1 |
| 45, third turn | 49 | 120,343 | 76.1 |

## The pilot's body, 2026-12-22

Potato, 1280x720, llvmpipe. Counts only: frame times were not compared, because the processor was shared. Limits: 150
draws, 150,000 triangles, 128 MB of textures.

| View | Draws without | Draws with | Triangles without | Triangles with | Textures MB |
|---|---|---|---|---|---|
| runway cockpit | 85 | 86 | 132,740 | 137,988 | 81.5 |
| Mission 02, on the runway | 89 | 90 | 134,028 | 139,276 | 81.5 |

## Flight model on NASA tables, 2026-12-22

Release build, one jet, best of 20 runs of 60,000 steps: 731 ns per step before, 1,542 ns after. Sixteen jets at 120
steps per second need about 3 ms of processor time per second.

Measured again with all three jets and the wind (same method, gentle turn, so not comparable with the line above):

| Jet | Calm | Strong wind |
|---|---|---|
| F-16C | 700 ns | 1,085 ns |
| F-15C | 663 ns | 1,046 ns |
| F/A-18C | 691 ns | not measured: that run ended early |

## Multiplayer, 2026-12-22

Simulated networks with a simulated clock (`crates/sortie-net/tests/game.rs`), so results repeat. "Off" is the 99th
percentile of the distance between where another aircraft within 10 km is drawn and where it was. Traffic includes
IPv4 and UDP headers.

| Link (one way) | Players + AI | Time | Off | Guessed | Own flight corrected | Down | Up |
|---|---|---|---|---|---|---|---|
| 1 ms | 2 | 60 s | 0.011 m | 0% | 0.06% of snapshots | 59 kbit/s | 51 kbit/s |
| 20 ms, 0.1% loss | 2 | 60 s | 0.011 m | 0% | 0.06% | 59 kbit/s | 50 kbit/s |
| 40 ms, 2% loss in runs | 2 | 120 s | 0.011 m | 1.5% | 0.6% | 57 kbit/s | 51 kbit/s |
| 40 ms, 2% loss in runs | 10 | 60 s | 0.135 m | 2.7% | 0.8% | 117 kbit/s | 65 kbit/s |
| 40 ms, 2% loss in runs | 10 + 22 | 600 s | 0.112 m | 2.6% | 0.6% | 171 kbit/s | 65 kbit/s |

Measured again with the new flight model and strong wind. The test's players now turn back to the fight; before, they flew
up to 200 km away, so most of the ten minutes tested empty air:

| Link (one way) | Players + AI | Time | Off | Guessed | Own flight corrected | Down | Up |
|---|---|---|---|---|---|---|---|
| 40 ms, 2% loss in runs | 10 | 60 s | 0.117 m | 2.9% | 0.8% | 118 kbit/s | 58 kbit/s |
| 40 ms, 2% loss in runs | 10 + 22 | 600 s | 0.047 m | 1.7% | 0.6% | 229 kbit/s | 55 kbit/s |

Measured with protocol 14, where the server runs the systems of each jet and sends them to its pilot twice a second (26 December 2026):

| Link (one way) | Players + AI | Time | Off | Guessed | Own flight corrected | Down | Up |
|---|---|---|---|---|---|---|---|
| 1 ms | 2 | 60 s | 0.011 m | 0% | 0.06% | 72 kbit/s | 55 kbit/s |
| 40 ms, 2% loss in runs | 2 | 120 s | 0.019 m | 1.4% | 0.4% | 70 kbit/s | 52 kbit/s |
| 40 ms, 2% loss in runs | 10 | 60 s | 0.129 m | 2.9% | 0.5% | 143 kbit/s | 61 kbit/s |
| 40 ms, 2% loss in runs | 10 + 22 | 600 s | 0.069 m | 2.1% | 0.5% | 251 kbit/s | 56 kbit/s |

- The run with 0.6% found a fault: a client left leaking fuel and engine fire out of its own flight, so a damaged jet was corrected
  in up to 19% of snapshots (11.5% for the worst player over the run). Now 0.6%.
- In single half minutes with hard manoeuvres nearby, "off" reached 1.6 m for one player.

- Nobody was disconnected, also not at 250 ms with 20% loss (60 s).
- The design hoped for less than 1% guessed. Losses come in runs of about four packets, longer than the 0.1 s the view
  is behind, so that is not reached.
- `sortie-server` with 24 AI pilots and no players: 0.9% of one core, longest tick 0.1 ms, on the development PC. **Not
  measured:** a Raspberry Pi, and real links outside this machine.

## Gun, bombs and the bombing range (2026-12-22)

llvmpipe, Potato, 1280x720, free camera 260 m from the centre of the range with the whole range in view:

| Draw calls | Triangles | Textures |
|---|---|---|
| 57 (limit 150) | 109,923 (limit 150,000) | 81.5 MB (limit 128 MB) |

The range joins the airbase's batch. A falling bomb is one draw call. No timing on real hardware was taken.

## Frame cost with the large map, airbase and pilot (2026-12-22)

`--bench --no-vsync --render-scale 1`, 1280×720, offscreen, commit 6d98a76. 400 frames on Iris Xe, 40 on llvmpipe, whose
99th percentile is therefore the worst frame or two. `frame_cost` is the whole frame with `glFinish`.

| View | Tier | Iris Xe, mean (p99) | GPU time | llvmpipe, mean (p99) | Draws | Triangles | Textures |
|---|---|---|---|---|---|---|---|
| Chase scene | Potato | 3.60 (3.73) ms | 2.80 ms | 25.8 (29.0) ms | 45 | 117,482 | 31.9 MB |
| Formation | Potato | 4.26 (4.33) ms | 3.33 ms | 23.3 (26.6) ms | 70 | 128,167 | 31.9 MB |
| Runway, cockpit | Potato | 6.13 (9.21) ms | 4.10 ms | 37.4 (44.3) ms | 86 | 138,828 | 49.5 MB |
| Mission 07, cockpit | Potato | 5.09 (8.63) ms | 3.17 ms | not measured | 79 | 140,955 | 49.5 MB |
| Chase scene | High | 5.89 (6.11) ms | 4.95 ms | 125 (133) ms | 84 | 277,641 | 195 MB |
| Formation | High | 7.12 (7.27) ms | 6.12 ms | 208 (240) ms | 108 | 279,792 | 195 MB |
| Runway, cockpit | High | 8.84 (12.50) ms | 6.30 ms | 303 (414) ms | 191 | 493,691 | 363 MB |
| Mission 07, cockpit | High | 8.56 (12.23) ms | 5.78 ms | not measured | 157 | 441,238 | 363 MB |

- Potato stays inside its limits of 150 draws, 150,000 triangles and 128 MB. Mission 07 leaves 9,000 triangles.
- GPU times are not comparable with the older tables: the clock of the chip follows the load, and these runs were short.

## Peaks over whole flights on Potato (2026-12-23)

`--bench` now also reports the most draws and triangles of any frame. 70 s each, 1280x720, Iris Xe, the player's jet
flying itself or straight on:

| Flight | View | Draws | Triangles | Textures |
|---|---|---|---|---|
| Mission 08, enemies of two kinds | Cockpit | 83 | 146,196 | 65.5 MB |
| Mission 11 | Cockpit | 85 | 150,080 | 57.5 MB |
| Mission 14 | Chase | 71 | 142,902 | 57.5 MB |
| Dogfight demo over the airbase | Padlock | 84 | **156,057** | 49.5 MB |

The dogfight demo goes 4% over the limit of 150,000 triangles for some frames. That is terrain and cockpit, not jets.

After the new F-15C and F/A-18C models, the 80 m rule for the full model (D-439) and the lighter shared cockpit:

| Flight | View | F-16C | F-15C | F/A-18C |
|---|---|---|---|---|
| Mission 08 | Cockpit; chase for the last two | 146,094 | 135,084 | 134,198 |
| Mission 11 | Cockpit | 149,876 | 148,898 | 148,955 |
| Mission 14 | Chase | 133,126 | not measured | not measured |
| Dogfight demo over the airbase | Padlock | **156,057** | **156,450** | **156,524** |

Draws stayed at 85 or fewer. Before the last two changes the demo reached 166,466 with the F/A-18C.

With their own cockpits (D-440), same runs:

| Flight | View | F-15C | F/A-18C |
|---|---|---|---|
| Mission 08 | Chase | 135,084 | 134,198 |
| Mission 11 | Cockpit | 144,232 | 143,728 |
| Dogfight demo over the airbase | Padlock | **151,708** | **156,335** |

At most 87 draws. The cockpits alone:

| Cockpit | High | Potato |
|---|---|---|
| F-15C | 53,838 triangles, 29 draws | 21,863 triangles, 28 draws |
| F/A-18C | 51,899 triangles, 22 draws | 21,302 triangles, 21 draws |

## Memory over ten minutes (2026-12-22)

Game in the chase view with a server beside it: the game grew from 232 MB at 2 minutes to 244 MB at 10, in steps. The
server stayed at 62.4 MB. Ten minutes are too short to tell whether the game's steps go on.

## A body in the F-15C and F/A-18C (2026-12-23)

Like in the F-16C, the pilot's body adds 34,930 triangles on High, 5,248 on Potato, and one draw. Potato's cockpits with
body are now 27,111 triangles (F-15C) and 26,550 (F/A-18C), inside the 35,000 for a cockpit. The dogfight demo was already
over 150,000 on Potato in these two jets, so there it goes about 5,000 further over (calculated, not measured).

## Vapour and streaming air (2026-12-23)

Windows 11, GeForce RTX 4050 Laptop, 1280x720, 400 frames, `cargo build` (the optimised development profile), chase view:

| Quality | Flight | GPU | Whole frame | Peak draws | Peak triangles |
|---|---|---|---|---|---|
| Potato | Normal start | 0.12 ms | 0.88 ms | 51 | 130,554 |
| Potato | Mach 1, full cone | 0.14 ms | 0.84 ms | 52 | 132,784 |
| High | Normal start | 1.40 ms | 2.90 ms | 146 | 381,837 |
| High | Mach 1, full cone | 0.89 ms | 2.15 ms | 129 | 374,721 |

- The two flights see different ground, so only the size of the numbers compares. The cone costs too little to show.
- Before the change, the normal start peaked at 130,512 triangles on Potato, so the streaks add about 40.
- Not measured on llvmpipe or the Iris Xe: this computer has neither set up.

## Realistic air effects (2026-12-23)

Same computer and size, 400 frames, Vale, chase view with a full cone. Other programs were using the computer and the
figures scattered up to eightfold, so these are the lowest of the runs. Read them as rough:

| Quality | Vivid GPU | Realistic GPU |
|---|---|---|
| Potato, three layers of noise | 0.12 ms | 0.22 ms |
| Potato, one layer (as shipped) | not separable | 0.17 ms |
| High | 0.84 ms | 0.93 ms |

- Peak triangles on Potato: 94,091 vivid, 94,169 realistic. One more draw call while vapour shows.
- Not measured on llvmpipe or an Intel GPU, where the noise will weigh more.

## Canopy glass (2026-12-23)

Windows 11, GeForce RTX 4050 Laptop, 1280x720, F-16C cockpit scene, 900 frames, `cargo build` (the optimised development
profile), sun in view, mean GPU time of three alternating runs each:

| Quality | Glass off | Glass natural |
|---|---|---|
| High | 1.03 ms | 1.14 ms |
| Potato | 0.47 ms | 0.45 ms |

- Runs differ by up to 0.2 ms, so High costs about 0.1 ms more and Potato's veil is too cheap to show.
- No draw is added on High, one on Potato. Not measured on llvmpipe or the Iris Xe: this computer has neither set up.

## Clouds, weather and night (sky plan S3 to S5), 2026-12-23

RTX 4050 Laptop, Windows, desktop GL 3.1, 1920x1080, `cargo build` (the optimised development profile), no vsync, 500
frames, render scale 1, motion blur and canopy glass off. "Before" is commit 08b0c85, which already has S1 and S2.

| View | Tier | GPU ms before | GPU ms now | Draws now | Triangles now | Textures MB now |
|---|---|---|---|---|---|---|
| runway chase | High | 1.88 | 1.29 | 146 | 386,754 | 377.7 |
| free camera at 5,150 m, in the default clouds before, in a storm now | High | 3.41 | 1.77 | 61 | 155,512 | 377.7 |
| the same place, overcast | High | | 1.83 to 2.00 | 62 | 156,812 | 377.7 |
| runway chase, moonlight | High | | 1.39 | 149 | 403,082 | 377.7 |
| runway chase | Medium | 0.56 | 0.68 | 111 | 253,990 | 318.3 |
| storm | Medium | | 0.92 to 0.94 | 53 | 109,226 | 318.9 |
| runway chase, moonlight | Medium | | 0.56 to 0.76 | 113 | 270,321 | 318.3 |
| runway chase | Potato | 0.34 | 0.38 | 65 | 132,376 | 51.1 |
| storm | Potato | | 0.67 to 0.70 | 34 | 68,121 | 51.5 |
| runway chase, moonlight | Potato | | 0.37 to 0.39 | 67 | 134,883 | 51.1 |

- High's runway, storm and moonlight rows are means of two runs that agreed within 0.05 ms, with no other game or build
  running. Medium's and Potato's runway rows are medians of three alternating runs.
- The other rows are two runs each. Another copy of the game was open for part of that time. High's storm read 2.56 to
  2.85 ms then, so High's overcast is probably lower than shown.
- High meets its limits of 2.0 ms in the chase view and 3.0 ms inside cloud. Potato stays under 150 draws, 150,000
  triangles and 128 MB.
- Not measured: llvmpipe, any integrated GPU, and Medium against the build before S1, which its limit refers to.

## Finishing touches of the sky (S6, 2026-12-23)

Windows 11, GeForce RTX 4050 Laptop, 1920x1080, optimised development profile, last 240 of 300 frames, mean GPU time.
Runs marked * shared the computer with other work and differ by up to 0.7 ms, so they only show that nothing is expensive.

| Effect, on High | Scene | Off | On | Extra draws |
|---|---|---|---|---|
| Shafts | broken, 3,500 m, chase, 2 runs | 2.23, 2.39 ms | 2.53, 2.46 ms | 2 |
| Drops | inside overcast, cockpit, 2 runs | 2.07, 2.06 ms | 2.11, 2.24 ms | 0 |
| Lightning, no flash guaranteed in view | storm, 4,500 m, chase, 1 run | 2.05 ms | 2.01 ms | 0 |
| Rain | same | 2.05 ms | 1.94 ms | 1 |
| Contrails, too low for one to form | same | 2.05 ms | 1.92 ms | 0 |
| Glory* | above overcast, chase, 2 runs | 4.52, 4.63 ms | 4.44, 5.03 ms | 0 |

- All six in the storm add 2 to 3 draws on High and 1 on Medium and Potato. The time on Medium and Potato* is lost in the noise.
- In these two views High is, with none of them,
  already over its 2.0 ms for a chase view: 2.2 ms in broken cloud and 4.5 ms just above overcast.
- Not measured: a contrail or a flash filling the view, llvmpipe and the Iris Xe. This computer has neither of the last two set up.
- After the later change to uneven cloud bases (D-484), a free camera 3,000 m above a storm cost 3.8 to 5.4 ms, which is over the
  limit, and one inside it 1.6 to 1.9 ms. Measured while the shader still changed; the final version is not measured.

## Airframe flex (2026-12-23)

Windows 11, GeForce RTX 4050 Laptop, 1280x720, 500 frames, release build, median GPU time of three alternating runs each:

| Quality | Scene | Before | After |
|---|---|---|---|
| Potato | aircraft-formation | 0.098 ms | 0.097 ms |
| Potato | aircraft-cockpit | 0.196 ms | 0.199 ms |
| High | aircraft-formation | 1.273 ms | 1.279 ms |
| High | aircraft-cockpit | 1.164 ms | 1.146 ms |

- The cost is smaller than the scatter between runs (up to 0.2 ms). No draw or triangle is added.
- Not measured on llvmpipe or the Iris Xe: this computer has neither set up.

## Less work per frame (2026-12-23)

Iris Xe (the dev machine above), release build, vsync off, mean of three runs each, the builds taking turns, PC otherwise idle.
`frame_cost`, mean and 99th percentile of the last 240 frames.

**High at 2560x1440, resolution 100 %, full motion blur, all sky effects** (300 frames). "New" is D-510 to D-515.

| View | Old mean | New mean | Old p99 | New p99 |
|---|---|---|---|---|
| Runway cockpit | 26.5 ms | 22.1 ms | 32.2 ms | 24.0 ms |
| Mission cockpit | 25.4 ms | 22.5 ms | 35.3 ms | 25.8 ms |
| Low, fast flight | 28.8 ms | 26.2 ms | 37.9 ms | 30.7 ms |
| Cockpit above overcast | 48.6 ms | 36.9 ms | 57.1 ms | 40.8 ms |
| Chase | 17.7 ms | 18.7 ms | 18.8 ms | 19.7 ms |

- Chase is within the scatter: single runs of the old build took 15.7 to 18.1 ms, of the new one 16.4 to 18.9 ms.

Stage by stage, a second set of runs:

| Build | Above overcast, mean | p99 | Chase, mean | p99 |
|---|---|---|---|---|
| Old | 48.2 ms | 58.9 ms | 16.9 ms | 18.2 ms |
| Timers (D-510) | 46.7 ms | 54.5 ms | 18.1 ms | 19.1 ms |
| Cockpit first (D-511) | 46.3 ms | 53.6 ms | 18.0 ms | 18.9 ms |
| Hidden cloud rays (D-514) | 38.3 ms | 44.8 ms | 17.5 ms | 19.4 ms |
| Lamps, trees (D-513, D-515) | 37.3 ms | 41.3 ms | 18.2 ms | 19.6 ms |

- Cockpit first shows no gain larger than the scatter in these two views.
- Above overcast the clouds take 24.7 ms of the 37.2 ms, everything else under 3 ms each. In low flight: clouds 8.0 ms, ground 5.7 ms.
- Simulation and scene take about 0.08 ms of processor time (High, 1280x720, runway), so threads for them would gain nothing.

Fewer reads of the fine cloud noise (D-516), a third set:

| Build | Above overcast, mean | p99 | Low flight, mean | p99 |
|---|---|---|---|---|
| Before | 36.9 ms | 41.4 ms | 24.9 ms | 29.2 ms |
| Fine noise only where it counts | 30.7 ms | 34.2 ms | 24.2 ms | 28.1 ms |
| Also sunlight every second step inside clouds | 29.7 ms | 33.1 ms | 24.4 ms | 27.9 ms |

- The last row is not in the game: 1 ms is within the scatter and it changes the picture.

**High at 1280x720** (400 frames, no motion blur), the only two views timed at this size:

| Build | Runway, mean | p99 | Mission, mean | p99 |
|---|---|---|---|---|
| Old | 9.2 ms | 12.8 ms | 8.9 ms | 12.8 ms |
| Cockpit first | 8.8 ms | 14.5 ms | 8.8 ms | 13.1 ms |
| Hidden cloud rays | 8.8 ms | 12.4 ms | 9.4 ms | 15.0 ms |
| Lamps, trees | 8.2 ms | 9.4 ms | 8.0 ms | 9.5 ms |

Tried and left out: ground tiles drawn nearest first, with a texture lookup skipped where it has faded out. At 2560x1440 it was
2.1 ms faster in the chase view and within 1.5 ms either way in the others, and it changes thin seams between tiles.

**Old game against D-510 to D-516**, no motion blur, mean / p99:

| View | High 1280x720, old | new | High 1920x1080, old | new |
|---|---|---|---|---|
| Runway cockpit | - | - | 17.6 / 24.7 ms | 15.5 / 20.2 ms |
| Mission cockpit | - | - | 16.4 / 26.0 ms | 13.6 / 15.5 ms |
| Above overcast | 16.6 / 20.2 ms | 11.0 / 11.8 ms | 33.6 / 50.7 ms | 19.5 / 22.4 ms |
| Chase | 5.7 / 6.0 ms | 5.6 / 5.9 ms | 10.4 / 11.6 ms | 10.7 / 11.3 ms |
| Low, fast flight | 10.4 / 15.1 ms | 8.5 / 10.3 ms | 17.9 / 26.2 ms | 15.8 / 20.2 ms |

- The old game above overcast at 1920x1080 ranged from 29.0 to 42.3 ms between runs, so that gain is uncertain in size.
- Potato at 1280x720 was faster in four of five views (runway 9.6 to 5.0 ms, others 1.4 to 1.7 ms less) and level in chase, but its
  runs scattered by up to 6 ms. At 1920x1080 only the runway was timed: 6.2 to 5.1 ms.
- 3,600 frames of low flight on High: p99 is 1.25 times the mean at 1280x720 and 1.21 times at 2560x1440 with full motion blur
  (mean 22.5 ms, worst frame 29.9 ms). The target was 1.3. The worst frames come from building scenery, up to 5.7 ms.

Not measured: the other Potato views at 1920x1080, speed on llvmpipe, other graphics chips.

## F-22A and F-35A (2026-12-23)

Model sizes, from `verify_glb_budget.py`. All pass their budgets.

| Model | High | Potato | Far 1 | Far 2 | Far 3 |
|---|---|---|---|---|---|
| F-22A, triangles | 36,278 | 20,817 | 7,571 | 1,993 | 337 |
| F-35A, triangles | 38,027 | 20,927 | 7,513 | 1,996 | 340 |
| F-22A cockpit, triangles | 42,116 | 17,111 | | | |
| F-35A cockpit, triangles | 35,805 | 12,886 | | | |

- Sixteen jets on Potato come to 57,510 triangles for the F-22A and about the same for the F-35A, of 150,000 allowed.
- Moving parts: 51 on the F-22A and 41 on the F-35A, of 56 the shader can take.
- `data/aircraft/f22a` is 47 MB and `f35a` 45 MB. The older three are 54 to 58 MB.
- Frame time was not measured: this work was done on a cloud computer without a graphics card.

## Liveries (2026-12-23)

Linux, Mesa llvmpipe (LLVM 20), 1280x720, `sortie-tools jet-views --formation`: 16 jets of one kind.

| Quality | Jet | Liveries | Draw calls | Triangles | Textures |
|---|---|---|---|---|---|
| Potato | F-16C | 1 | 72 | 130,765 | 72.6 MB |
| Potato | F-16C | 5 | 72 | 130,765 | 78.0 MB |
| Potato | F/A-18C | 5 | 81 | 128,985 | 78.0 MB |
| Medium | F-16C | 1 | 101 | 211,061 | 288.7 MB |
| Medium | F-16C | 5 | 101 | 211,061 | 310.0 MB |
| High | F-16C | 1 | 112 | 243,867 | 335.6 MB |
| High | F-16C | 5 | 112 | 243,867 | 420.9 MB |
| High | F-15C | 5 | 121 | 234,978 | 420.9 MB |

- A livery adds no draw call: the jets were one call each before, and still are. It only changes which picture is bound.
- One added livery takes 1.3 MB on Potato, 5.3 MB on Medium (both compressed) and 21.3 MB on High.
- An online game hosted on Potato with all three jets loaded: 99.1 MB before, 103.1 MB with three added liveries in use. All
  twelve at once would be 115 MB by calculation, under the limit of 128 MB. A GPU without block compression takes at most
  four added ones, 21 MB, which is 120 MB.
- Game data: 278.8 MB before, 239.4 MB without the unused pictures of the far models, 274.4 MB with the 24 livery
  pictures (35.0 MB).
- Not measured: frame time on a real GPU.

## The base from a few metres, before the close-up work (2026-12-23)

`scripts/base_views.py --bench --frames 200`, 1280x720, scale 1, Iris Xe, commit after 093f1fe. Frame cost with `glFinish`. Another job
shared the PC, so read the times as a trend; draws, triangles and textures are exact.

| View | Tier | Frame, mean (p99) | GPU | Draws | Triangles | Textures |
|---|---|---|---|---|---|---|
| Beside a parked jet (`stand-left`) | Potato | 3.57 (3.96) ms | 2.63 ms | 61 | 109,368 | 51.1 MB |
| Down the flight line (`line`) | Potato | 4.25 (7.62) ms | 3.35 ms | 64 | 114,455 | 51.1 MB |
| Into the open hangar (`hangar`) | Potato | 3.74 (6.13) ms | 2.95 ms | 69 | 113,331 | 51.1 MB |
| `stand-left` | Medium | 5.07 (6.78) ms | 4.01 ms | 109 | 224,184 | 309.5 MB |
| `line` | Medium | 5.06 (6.65) ms | 4.05 ms | 108 | 211,605 | 309.5 MB |
| `hangar` | Medium | 4.65 (5.86) ms | 3.70 ms | 115 | 216,079 | 309.5 MB |
| `stand-left` | High | 5.46 (10.45) ms | 6.10 ms | 149 | 336,253 | 368.5 MB |
| `line` | High | 6.38 (10.64) ms | 6.99 ms | 150 | 330,795 | 368.5 MB |
| `hangar` | High | 5.20 (12.60) ms | 5.22 ms | 156 | 332,573 | 368.5 MB |

These are free-camera views without a cockpit. The runway cockpit view on Potato is the tight one, at 138,828 triangles.

## Cockpit controls as nodes (2026-12-23)

Before and after giving every switch its own node (D-620 to D-626). Mesa llvmpipe, 1280x720 forward view of `sortie-tools
cockpit-views`, High / Potato. "Model draws" are the meshes in the cockpit file, "scene draws" the whole frame.

| Jet | Controls (simulated) | Triangles before | after | Model draws before | after | Scene draws before | after | Folder before | after |
|---|---|---|---|---|---|---|---|---|---|
| F-16C | 200 (58) | 54,241 / 22,117 | 55,843 / 23,025 | 26 / 25 | 225 / 224 | 154 / 76 | 353 / 275 | 58.5 MB | 53.2 MB |
| F-15C | 169 (60) | 53,838 / 21,863 | 55,308 / 22,683 | 29 / 28 | 197 / 196 | 157 / 79 | 325 / 247 | 56.4 MB | 51.1 MB |
| F/A-18C | 195 (60) | 51,899 / 21,302 | 52,979 / 21,898 | 22 / 21 | 216 / 215 | 150 / 72 | 344 / 266 | 55.0 MB | 49.8 MB |
| F-22A | 189 (60) | 42,116 / 17,111 | 43,158 / 17,745 | 15 / 14 | 203 / 202 | 143 / 65 | 331 / 253 | 36.3 MB | 36.7 MB |
| F-35A | 77 (29) | 35,805 / 12,886 | 37,825 / 14,160 | 19 / 18 | 95 / 94 | 146 / 68 | 222 / 144 | 34.8 MB | 35.3 MB |

- **Until the renderer draws resting controls as one batch, four of the five cockpits are over the 150 draw calls of Potato.** All
  controls use the materials of the tub, so a batch can take them.
- Materials (5 on High, 4 on Potato) and texture memory are unchanged. The folders of the older three shrank because the newer
  Blender packs the same pictures tighter.
- Not measured: frame time on a real GPU.

## Taxi line, taxi light and ground crew (2026-12-23)

`--bench`, 1280x720, noon, llvmpipe on 4 shared cores. "Before" is commit 093f1fe.

| View | Tier | Draws before | Draws after | Triangles before | Triangles after |
|------|------|--------------|-------------|------------------|-----------------|
| The apron from outside, player's jet on the runway | Potato | 59 | 59 | 96,126 | 96,126 |
| The same | High | 139 | 139 | 306,476 | 306,476 |
| On the runway, chase | Potato | 65 | 65 | 130,855 | 130,855 |
| On the runway, cockpit | Potato | 88 | 88 | 139,977 | 139,977 |
| On the stand with line and crew, F-16C chase | Potato | - | 73 | - | 136,357 |
| The same, F-16C cockpit | Potato | - | 99 | - | 148,877 |
| The same, F-15C cockpit (most draws and triangles of the five) | Potato | - | 103 | - | 149,057 |
| The same, F-16C chase | High | - | 189 | - | 442,738 |
| The same, F-16C cockpit | High | - | 244 | - | 598,798 |

No flight could start on the stand before, so those views have no "before". Line, crew and chocks are two draws. The line is
under 350 triangles; crew and chocks added about 410 in the cockpit view.

The lamp's light is worked out in the fragment shaders and costs one comparison when it is off. Frame cost on the runway, two
runs each of 150 frames, Potato: noon 58.7 and 62.6 ms before, 61.0 and 60.7 ms after; starlight (lamp lit) 59.6 and 58.7 ms
before, 58.1 and 59.1 ms after. The runs differ more among themselves than before from after. Not measured on a real GPU.

## Working switches drawn as one batch (2026-12-23)

Intel Iris Xe (ADL GT2), 1280x720, cockpit of the F-16C on the runway, 900 frames, last 240 counted. "Before" is commit 093f1fe.
Two runs each, in turns, **while another job compiled on the same PC**, so the times are upper limits and not a comparison.

| Tier | Draws before | after | Triangles before | after | Frame before | after | GPU before | after |
|---|---|---|---|---|---|---|---|---|
| Potato | 87 | 88 | 140,066 | 140,974 | 5.8, 7.3 ms | 7.0, 7.5 ms | 4.2, 4.9 ms | 5.0, 5.0 ms |
| High | 203 | 205 | 485,991 | 489,195 | 7.9, 11.9 ms | 12.7, 13.0 ms | 6.3, 9.1 ms | 9.7, 9.9 ms |

The switches no longer cost a draw call each: the 169 to 200 extra ones in the table above are one or two.

Potato, looking ahead from the stand with line and crew (limits: 150 draws, 150,000 triangles):

| Jet | Draws | Triangles |
|---|---|---|
| F-15C | 103 | 149,776 |
| F-16C | 99 | 149,950 |
| F/A-18C | 95 | 148,265 |
| F-22A | 89 | 145,198 |
| F-35A | 92 | 141,311 |

The F-16C was 144 over before the taxi line got points every 4 m in turns and 32 m on straights. Only 50 are left.

## Six people of the airbase (2026-12-24)

`sortie-tools people-views`, 1280x720, all six 8 m from the camera on the runway. The same view is drawn first without them.

| Tier | Draws without | with | Triangles without | with | Textures without | with |
|---|---|---|---|---|---|---|
| Potato | 40 | 42 | 77,421 | 80,350 | 32.61 MB | 33.95 MB |
| High | 100 | 102 | 201,353 | 250,218 | 135.17 MB | 177.83 MB |

So they add 2 draws on both tiers, 2,929 triangles on Potato (limit 3,000) and 48,865 on High (limit 50,000). Both counts of
triangles include the contact shadows. `data/people` is 16.3 MB. Frame times were not measured.

| Triangles | LOD0 | LOD1 | LOD2 |
|---|---|---|---|
| Limit | 12,000 | 2,500 | 500 |
| Most of the six | 11,970 | 2,473 | 493 |

## The airbase from a few metres (2026-12-24)

Intel Iris Xe (ADL GT2), 1280x720, morning, clear, 60 frames, by `scripts/base_views.py --bench`. "Before" is commit b5c0d81.
Other sessions were open on the same PC and 60 frames are few, so the GPU times are a rough guide only.

| View | Tier | Draws before | after | Triangles before | after | GPU before | after |
|---|---|---|---|---|---|---|---|
| stand | Potato | 69 | 71 | 109,287 | 101,395 | 2.927 | 2.582 ms |
| stand-left | Potato | 61 | 66 | 103,503 | 101,034 | 4.093 | 3.256 ms |
| stand-right | Potato | 60 | 66 | 107,725 | 106,583 | 4.709 | 3.202 ms |
| crew | Potato | 64 | 69 | 116,082 | 113,638 | 3.461 | 3.440 ms |
| bottle | Potato | 59 | 65 | 108,086 | 105,430 | 3.345 | 2.906 ms |
| line | Potato | 64 | 69 | 114,455 | 113,998 | 2.556 | 2.666 ms |
| hangar | Potato | 69 | 74 | 113,333 | 108,916 | 4.451 | 4.012 ms |
| shelter | Potato | 67 | 72 | 111,487 | 106,704 | 3.377 | 2.460 ms |
| tower | Potato | 69 | 74 | 114,489 | 110,176 | 3.097 | 3.478 ms |
| yard | Potato | 58 | 63 | 99,279 | 97,493 | 3.146 | 3.475 ms |
| taxiway | Potato | 62 | 65 | 112,487 | 110,343 | 3.136 | 2.213 ms |
| hold | Potato | 68 | 71 | 110,573 | 102,795 | 3.097 | 2.835 ms |
| above | Potato | 62 | 64 | 106,205 | 106,107 | 3.233 | 5.739 ms |
| gate | Potato | - | 77 | - | 103,357 | - | 3.555 ms |
| park | Potato | - | 61 | - | 95,811 | - | 2.610 ms |
| stand | High | 183 | 189 | 399,557 | 392,777 | 10.950 | 11.281 ms |
| stand-left | High | 149 | 156 | 336,249 | 478,719 | 10.866 | 11.441 ms |
| stand-right | High | 153 | 159 | 356,277 | 402,697 | 9.636 | 10.141 ms |
| crew | High | 145 | 152 | 332,135 | 481,011 | 8.935 | 11.892 ms |
| bottle | High | 143 | 149 | 328,095 | 508,943 | 11.244 | 10.546 ms |
| line | High | 150 | 157 | 330,795 | 452,879 | 9.047 | 10.176 ms |
| hangar | High | 156 | 163 | 332,573 | 409,383 | 8.823 | 11.752 ms |
| shelter | High | 155 | 162 | 320,027 | 351,797 | 10.187 | 11.197 ms |
| tower | High | 158 | 165 | 345,419 | 520,783 | 8.503 | 8.976 ms |
| yard | High | 147 | 154 | 319,471 | 483,395 | 11.025 | 9.703 ms |
| taxiway | High | 153 | 160 | 341,878 | 412,782 | 11.533 | 9.658 ms |
| hold | High | 185 | 190 | 396,879 | 387,779 | 10.520 | 11.140 ms |
| above | High | 150 | 154 | 284,863 | 287,267 | 10.634 | 11.949 ms |
| gate | High | - | 167 | - | 346,979 | - | 11.164 ms |
| park | High | - | 148 | - | 423,921 | - | 9.461 ms |

Potato, looking ahead from the stand with line and crew (limits: 150 draws, 150,000 triangles). "Before" is the table of the
section above.

| Jet | Draws before | after | Triangles before | after |
|---|---|---|---|---|
| F-15C | 103 | 105 | 149,776 | 140,982 |
| F-16C | 99 | 101 | 149,950 | 140,944 |
| F/A-18C | 95 | 97 | 148,265 | 139,533 |
| F-22A | 89 | 91 | 145,198 | 136,428 |
| F-35A | 92 | 94 | 141,311 | 132,545 |

Cutting the base's far mesh into cells and leaving out those behind the eye saves more than the new things cost.

Close detail within range of a stand, the most of the seven stands: Potato 4,602 triangles (limit 5,000), Medium 57,622
(60,000), High 181,508 (200,000). A test holds these limits.

## The airbase with its crew at work (2026-12-24)

Intel Iris Xe (ADL GT2, Core i5-1235U), 1280x720, morning, clear, no vsync, last 240 of 400 to 1,600 frames. Nothing else busy on
the PC. Commit 4e9b4af. Times in ms: a whole frame, its 99th percentile, and the graphics chip alone.

| View | Jet | Tier | Frame | 99% | GPU | Draws | Triangles |
|---|---|---|---|---|---|---|---|
| Cockpit on the stand | F-16C | Potato | 4.1 | 5.4 | 2.6 | 103 | 141,863 |
| Cold start, cockpit | F-15C | Potato | 4.0 | 4.9 | 2.4 | 107 | 141,689 |
| Cockpit on the runway | F-16C | Potato | 4.6 | 5.0 | 3.4 | 88 | 139,846 |
| Cockpit on the runway | F-22A | Potato | 4.5 | 5.0 | 3.3 | 79 | 134,128 |
| Chase view, on the runway | F-22A | Potato | 3.2 | 3.5 | 2.4 | 63 | 126,930 |
| Cockpit on the runway | F-35A | Potato | 4.4 | 5.0 | 3.2 | 82 | 130,551 |
| Chase view, on the runway | F-35A | Potato | 3.3 | 3.5 | 2.4 | 63 | 127,052 |
| Along the flight line | - | Potato | 3.7 | 4.0 | 3.1 | 72 | 116,480 |
| Into the open hangar | - | Potato | 3.0 | 3.4 | 2.5 | 75 | 108,962 |
| Cockpit on the stand | F-16C | Medium | 5.6 | 6.5 | 3.9 | 214 | 519,299 |
| Cold start, cockpit | F-15C | Medium | 6.2 | 7.0 | 4.5 | 225 | 519,807 |
| Cockpit on the runway | F-16C | Medium | 4.9 | 5.8 | 3.5 | 188 | 486,644 |
| Cockpit on the runway | F-22A | Medium | 5.3 | 6.3 | 3.6 | 155 | 448,212 |
| Chase view, on the runway | F-22A | Medium | 3.4 | 3.8 | 2.5 | 113 | 295,038 |
| Cockpit on the runway | F-35A | Medium | 5.1 | 6.0 | 3.4 | 167 | 432,256 |
| Chase view, on the runway | F-35A | Medium | 5.0 | 5.2 | 4.0 | 113 | 287,723 |
| Along the flight line | - | Medium | 5.6 | 5.9 | 3.9 | 117 | 245,854 |
| Into the open hangar | - | Medium | 3.7 | 4.1 | 3.2 | 123 | 231,495 |
| Cockpit on the stand | F-16C | High | 7.4 | 9.1 | 5.3 | 279 | 690,982 |
| Cold start, cockpit | F-15C | High | 7.2 | 7.9 | 5.4 | 290 | 685,310 |
| Cockpit on the runway | F-16C | High | 7.3 | 8.2 | 5.8 | 233 | 588,408 |
| Cockpit on the runway | F-22A | High | 7.2 | 8.2 | 5.7 | 200 | 550,087 |
| Chase view, on the runway | F-22A | High | 6.2 | 6.5 | 4.9 | 154 | 472,867 |
| Cockpit on the runway | F-35A | High | 7.0 | 7.9 | 5.5 | 212 | 534,062 |
| Chase view, on the runway | F-35A | High | 6.0 | 6.2 | 4.8 | 154 | 458,165 |
| Along the flight line | - | High | 7.6 | 7.9 | 7.4 | 160 | 461,293 |
| Into the open hangar | - | High | 6.3 | 6.5 | 6.1 | 166 | 410,465 |

- 60 fps allows 16.7 ms. The slowest view takes 7.6 ms.
- Potato, cockpit on the stand, all five jets: 93 to 107 draws (limit 150) and 133,170 to 141,863 triangles (limit 150,000). The
  people add at most 3 draws to any view of `base_views.py` against the table above.
- **Over the plan:** Medium on the stand draws 519,299 (F-16C) and 519,807 triangles (F-15C); the plan says 500,000. It takes 6.2 ms.

## XF-15 Altair, the fictional jet (2026-12-24)

| Exterior, triangles | LOD0 | LOD1 | LOD2 | LOD3 |
|---|---|---|---|---|
| High | 100,482 | 7,710 | 2,000 | 340 |
| Potato | 20,901 | 7,710 | 2,000 | 340 |

Cockpit: 55,020 triangles on High and 22,535 on Potato. Textures of the exterior on High: 48 MB. `data/aircraft/xf15` is 57 MB.

`--bench`, 1280x720, Intel Iris Xe, 150 frames, one run each, **while other work ran on the same PC**, so times are rough. From the
stand with line and crew, looking ahead (Potato limits: 150 draws, 150,000 triangles):

| Jet | Tier | Draws | Triangles | GPU |
|---|---|---|---|---|
| XF-15 | Potato | 103 | 140,099 | 3.9 ms |
| F-15C | Potato | 107 | 141,635 | 3.9 ms |
| XF-15 | High | 256 | 655,784 | 10.1 ms |
| F-15C | High | 261 | 596,300 | 13.5 ms |

In the air from behind on Potato: 53 draws, 125,894 triangles.

Flown by the tests with half fuel, beside the jets it borrows from:

| | XF-15 | F-15C | F-22A |
|---|---|---|---|
| Thrust to weight | 1.81 | 1.31 | 1.32 |
| Top speed at sea level | 469 m/s, Mach 1.38 | 405 m/s, Mach 1.19 | 400 m/s, Mach 1.18 |
| Top speed at 12 km | 747 m/s, Mach 2.53 | 737 m/s, Mach 2.50 | 597 m/s, Mach 2.02 |
| Best Mach number | 2.69 at 15 km | 2.50 at 11 km | 2.03 at 11 km |
| Climb rate at sea level | 422 m/s | 255 m/s | 305 m/s |
| 150 m/s to Mach 1.1 at 6 km | 20.8 s | 35.7 s | 31.9 s |
| Stall | 57.4 m/s | 57.5 m/s | 59.4 m/s |
| Take-off roll | 228 m | 287 m | 306 m |
| Landing roll | 623 m | 610 m | 601 m |
| Sustained turn, Mach 0.85, sea level | 17.4 degrees/s | 17.5 degrees/s | 17.5 degrees/s |
| Roll rate at 250 m/s | 227 degrees/s | 170 degrees/s | 173 degrees/s |
| Pitch, roll, yaw in 1.5 s at 90 m/s | 36, 174, 25 degrees | 27, 105, 15 degrees | 23, 99, 15 degrees |

Without afterburner it holds Mach 1.78 at 12 km. Rolling when slow is only a little better than in the F-16C (171 degrees).

## Crashes, ejection and harder flying (2026-12-24)

`--bench`, 1280x720, Intel Iris Xe, 150 frames, one run each, before (commit 31b701d) and after. The game shows the same scenes:

| View | Tier | Frame before | Frame after | Draws | Triangles |
|---|---|---|---|---|---|
| Low chase | Potato | 4.1 ms | 3.6 ms | 67 | 136,244 |
| Runway | Potato | 4.0 ms | 4.1 ms | 65 | 131,278 |
| Low chase | High | 7.0 ms | 7.0 ms | 177 | 424,629 |
| Runway | High | 6.4 ms | 6.5 ms | 158 | 381,805 |

The differences are noise. Texture memory did not change (52.5 MB on Potato).

Processor time, from `cargo run --release -p sortie-sim --example figures`, one F-16C:

| Job | Before | After |
|---|---|---|
| One jet, a tick at 3,000 m | 0.9 us | 1.2 us |
| One jet, a tick at 60 m | 0.9 us | 1.4 us |
| Eight jets fighting, a tick | 412 us | 409 us |
| Sliding on the belly, a tick | | 2.7 us |
| One look for a way out, a tick close to the ground | | 0.23 ms |
| The look at all nine, once, when the last seconds begin | | 0.24 ms |

A burning wreck seen from behind on Potato takes 4.3 ms a frame, with at most 78 draws and 135,276 triangles.

## The sea of Nordland (2026-12-24)

`--bench`, 1280x720, sun 205/20, offscreen driver, one heavy job at a time. Old and new in turn, two runs each; both runs are given,
frame cost in ms. "Old" is the build before the sea with the same map drawn as lakes. 200 frames on Intel Iris Xe, 25 on llvmpipe.

| View | Tier, renderer | Old | New | Draws | Triangles |
|---|---|---|---|---|---|
| Sierra, valley | Potato, Iris Xe | 4.0, 4.0 | 3.4, 3.4 | 45 | 98,519 |
| Sierra, valley | Potato, llvmpipe | 25.6, 26.2 | 26.4, 25.0 | 45 | 98,519 |
| Sierra, valley | High, Iris Xe | 5.7, 5.7 | 5.7, 5.7 | 126 | 250,853 |
| Nordland, open sea at 60 m | Potato, Iris Xe | 3.6, 3.7 | 3.7, 3.8 | 41 | 76,219 |
| Nordland, open sea at 60 m | Potato, llvmpipe | 20.9, 21.0 | 21.7, 21.8 | 41 | 76,219 |
| Nordland, open sea at 60 m | High, Iris Xe | 4.3, 4.3 | 7.4, 4.6 | 66 | 132,897 |
| Nordland, coast | Potato, Iris Xe | 4.1, 5.8 | 4.2, 4.6 | 43 | 90,127 |
| Nordland, coast | Potato, llvmpipe | 27.7, 26.5 | 30.2, 30.5 | 43 | 90,127 |
| Nordland, coast | High, Iris Xe | 5.1, 5.1 | 5.9, 5.9 | 122 | 239,841 |
| Nordland, fjord | Potato, Iris Xe | 4.4, 4.2 | 4.3, 4.3 | 51 | 92,415 |
| Nordland, fjord | Potato, llvmpipe | 43.7, 35.9 | 29.3, 29.1 | 51 | 92,415 |
| Nordland, fjord | High, Iris Xe | 5.9, 5.9 | 6.6, 6.4 | 129 | 245,149 |

- Sierra compiles the same shader text as before and draws the same, so its differences are noise or come from starting the two
  builds in different ways (`--map` is new). The 7.4 and 43.7 ms are single runs that other work on the PC disturbed.
- The sea costs 0.3 to 0.8 ms on High, at most 0.2 ms on Potato with the Iris Xe, and 1 to 4 ms on llvmpipe.
- Textures: 0.33 MB more, the wave patch. Potato uses 52.8 MB on the Iris Xe and 84.8 MB on llvmpipe (limit 128 MB), High 411.5 MB.
- Shimmer, camera still, two frames 1/60 s apart, 1280x720: the 20 rows below the horizon change by 0.01 of 255 on average, the
  20 rows from 30 below it by at most 0.09.

## Lamps on jets and people, shadows of people (2026-12-25)

`--bench`, 1280x720, **llvmpipe on 4 cores of a server, not a graphics card**. Before is main at 4d84b57. Old and new in turn, frame cost in
ms, both runs given. Runs were short: 40 frames on Potato (240 for the burner), 12 on High. The views:
crew beside a jet, a row of jets on the apron, a jet in reheat on the runway.

| View | Tier | Before | After | Draws | Triangles | Textures |
|---|---|---|---|---|---|---|
| Crew, starlight | Potato | 55.7, 56.2 | 54.2, 59.1 | 74, same | 133,057, same | 84.5 MB, same |
| Row of jets, starlight | Potato | 52.8, 54.0 | 55.5, 55.8 | 73, same | 132,633, same | 84.5 MB, same |
| Burner, starlight | Potato | 54.5 | 52.3 | 64, same | 130,676, same | 84.5 MB, same |
| Crew, morning | Potato | 58.6, 63.4 | 58.5, 59.0 | 76, same | 133,857, same | 84.5 MB, same |
| Crew, starlight | High | 219.9, 234.4 | 226.3, 210.3 | 147, now 158 | 489,260, now 491,669 | 537.4, now 545.4 MB |
| Crew, morning | High | 252.1, 267.1 | 267.6, 290.0 | 154, now 156 | 524,433, now 526,842 | 539.2, now 547.2 MB |

- Potato's differences are noise, except perhaps 2 to 3 ms with a row of jets. The day view of the crew on High is 6 to 9% dearer: the
  shadows of people.
- A pair on High and one of the burner were thrown out, because another picture was drawn at the same time.
- The limit of 0.3 ms on High for reheat and landing light can only be checked on a graphics card. That has not been done yet.

## Ships off Nordland (2026-12-25)

`--bench`, 1280x720, 25 frames, llvmpipe on a cloud computer with 4 cores, free camera. "Without" is the same build with an empty `ships.ron`.
Only draws and triangles say something about real graphics chips; the times are those of a processor.

| View | Tier | Draws without, with | Triangles without, with | Frame cost without, with (ms) |
|---|---|---|---|---|
| Warship at 200 m | Potato | 37, 41 | 68,217, 69,672 | 41.0, 41.4 |
| Warship at 3 km | Potato | 43, 46 | 79,089, 79,937 | 49.9, 53.9 |
| Warship from 3,000 m above | Potato | 20, 22 | 33,039, 33,687 | 51.2, 53.9 |
| Fishing boat and coast | Potato | 47, 48 | 96,091, 96,267 | 51.3, 53.3 |
| Warship at 200 m | High | 65, 69 | 125,739, 127,194 | 134.5, 134.5 |
| Warship at 3 km | High | 73, 76 | 144,299, 145,349 | 165.8, 167.1 |
| Warship from 3,000 m above | High | 27, 29 | 37,419, 38,269 | 101.2, 100.5 |
| Fishing boat and coast | High | 110, 111 | 236,669, 236,845 | 215.8, 206.6 |

- From the cockpit in a dive at the warship, Potato draws 73 calls and 118,624 triangles (limits 150 and 150,000).
- Ships use no textures of their own: Potato stays at 84.8 MB here, and at 94.2 MB in mission 22 (limit 128 MB).

## Detailed ground (2026-12-25)

Iris Xe, vsync off, whole frame and its ground part in ms, mean of the last frames of 100 to 200. Raw values vary by up to 25 % with the clock of
the chip, so compare the clouds, which are the same work in both builds. 2560x1440 at 100 %, no motion blur.

| View | Quality | Frame before | Frame now | Ground before | Ground now | Clouds before / now |
|---|---|---|---|---|---|---|
| Sierra, valley at 50 m | High | 13.5 | 14.8 | 5.5 | 6.4 | 5.0 / 4.3 |
| Nordland, shore at 50 m (worst case) | High | 20.8 | 23.6 | 9.8 | 12.2 | 7.0 / 7.0 |
| Sierra at 2 km | High | 15.3 | 19.8 | 5.5 | 8.2 | 6.8 / 8.4 |
| Nordland at 800 m | High | 18.8 | 21.3 | 7.7 | 9.2 | 8.0 / 9.0 |
| Sierra at 2 km | Medium | 7.1 | 9.1 | 3.8 | 5.6 | 0.9 / 0.8 |
| Nordland at 800 m | Medium | 8.5 | 10.1 | 4.9 | 6.2 | 1.0 / 1.1 |
| Nordland, shore at 50 m (worst case) | Medium | 9.3 | 14.4 | 5.0 | 10.2 | 0.6 / 0.8 |
| Nordland, shore at 50 m | Potato | 8.3 | 9.2 | 5.5 | 7.0 | 0.6 / 0.6 |

- Free flight of 900 frames at 1920x1080, High: Nordland 81.6 fps before, 80.2 now, worst frame 13.8 and 16.1 ms. Sierra 78.8 and 74.1 fps,
  worst frame 16.5 and 15.6 ms.
- The first version of this ground cost 30 ms more. What made it affordable: every ground program but those for the shore and the airfield now
  runs 16 pixels wide (D-856).
- Most in ten views of each map: Potato 79 draws, 143,775 triangles, 49 MB of textures; Medium 185, 390,134, 127 MB; High 246, 755,873, 158 MB.

## Several wrecks in view (2026-12-25)

`--crash-demo wrecks --camera chase --profiler`, F-16C, Sierra, 1280x720, offscreen on llvmpipe. Five broken jets and a sixth whose pilot
ejects. Draws, triangles and textures are from the profiler panel. Other work ran on the PC, so frame times are left out.

| Tier | Moment | Draws | Triangles | Textures |
|---|---|---|---|---|
| Potato, every wreck in full | 9 s | 94 | 240,221 | 85.8 MB |
| Potato, as it is now (D-804) | 6.7 s | 98 | 138,660 | 85.8 MB |
| High | 3.7 s | 199 | 608,807 | 560.5 MB |

- Limits on Potato: 150 draws, 150,000 triangles, 128 MB. The first row had four computer jets, without the one whose pilot ejects.
- Not measured: frame times on a real GPU, and other jets than the F-16C on Potato. Their smaller models have about as many triangles.

Measured again with all branches of the round together, so over the detailed ground: `--crash-demo wrecks`, chase camera, Potato, 1280x720,
500 frames on the Iris Xe, mean and most triangles in a frame (limit 150,000):

| Jet | Sierra | Nordland |
|---|---|---|
| F-16C | 163,559, 248,839 | 183,868, 256,225 |
| F-15C | 173,865, 251,649 | 191,386, 254,739 |
| F/A-18C | 165,272, 246,290 | 183,884, 249,808 |

- Over the limit. A single jet parked in the Sierra already draws 186,827, so most of it is ground, plants and the base.
- The frames over Nordland took 9.2 ms in the mean, 99 % of them under 10.9 ms.

## Terrain packs and fights (2026-12-25)

Iris Xe, vsync off, resolution 100 %, no motion blur, whole frame and its ground and cloud parts in ms. "Without" is the same build with
`--no-packs`. Runs alternated without, with, with, without; both values are given. Textures are all textures of the game.

Camera still, 2560x1440, 120 frames:

| View | Quality | Frame without | Frame with | Ground without | Ground with | Clouds without / with | Textures without / with |
|---|---|---|---|---|---|---|---|
| Sierra, valley from 1,400 m | High | 14.9, 14.8 | 15.2, 15.2 | 6.6, 6.4 | 5.4, 5.4 | 4.3, 4.3 / 5.0, 5.0 | 473 / 503 MB |
| Sierra, valley from 1,400 m | Medium | 8.2, 8.3 | 8.9, 10.5 | 5.4, 5.3 | 5.3, 6.2 | 0.1, 0.1 / 0.3, 0.3 | 385 / 410 MB |
| Nordland, shore at 50 m | High | 20.5, 24.3 | 24.4, 23.7 | 10.0, 12.0 | 11.3, 10.9 | 5.8, 6.9 / 7.1, 6.9 | 474 / 486 MB |
| Nordland, shore at 50 m | Medium | 14.6, 15.3 | 11.8, 11.7 | 9.6, 10.0 | 7.4, 7.3 | 0.7, 0.8 / 0.6, 0.6 | 386 / 396 MB |

- The clock of the chip moves between runs, most of all in the Nordland rows. Measured against the clouds there, the ground on High costs about
  8 % less with the pack (1.6 instead of 1.7 times the clouds).

Fast low flight, start at Mach 0.9 and 150 m, 1920x1080, 900 frames:

| Map | Quality | Frame without | Frame with | Worst frame without | Worst frame with | Textures without / with |
|---|---|---|---|---|---|---|
| Sierra | High | 17.8, 18.1 | 18.9, 18.8 | 21.8, 21.2 | 22.8, 25.7 | 463 / 533 MB |
| Sierra | Medium | 11.1, 12.3 | 11.2, 12.0 | 13.9, 16.1 | 14.7, 16.8 | 373 / 435 MB |
| Nordland | High | 14.0, 14.1 | 14.4, 14.4 | 19.3, 15.9 | 17.9, 18.3 | 463 / 484 MB |
| Nordland | Medium | 10.6 | 10.5, 10.3 | 12.9 | 13.1, 14.5 | 373 / 391 MB |

- No hitch from loading: the worst frames with a pack are at most 4.5 ms longer than without.
- **Medium goes over its texture limit of 384 MB with a pack**, by up to 51 MB. Without one it already uses 373 to 386 MB in these views.
- Every pack program but those of the airfield runs 16 pixels wide. The airfield falls back to 8 without a pack too.

Fight 11_outnumbered, the build before the detailed ground against the one after, no pack, 1920x1080, 500 to 600 frames:

| Quality | Frame | 99 % of frames under | Worst frame | Ground | Peak draws | Peak triangles | Textures |
|---|---|---|---|---|---|---|---|
| High | 25.8 → 25.8 ms | 35.6 → 31.5 | 55.9 → 37.1 | 3.9 → 4.2 | 208 → 228 | 526,440 → 538,280 | 510 → 540 MB |
| Medium | 13.9 → 14.7 ms | 17.2 → 22.9 | 18.0 → 27.5 | 2.5 → 3.4 | 187 → 194 | 478,835 → 485,923 | 406 → 434 MB |
| Potato | 10.4 → 10.9 ms | 13.4 → 15.4 | 16.0 → 16.1 | 3.5 → 4.4 | 87 → 91 | 134,913 → 141,925 | 62 → 81 MB |

Low fights on Potato, start at Mach 0.7 and 60 m, 1280x720, 600 frames, most triangles in a frame (limit 150,000):

| Mission | Before | After |
|---|---|---|
| 07_pair | 155,722 | 201,386 |
| 11_outnumbered | 155,851 | 197,545 |
| 18_below_the_ridges | 132,281 | 173,877 |
| 20_lofoten_wall | 111,907 | 150,941 |

- Over the limit, by the owner's choice (D-866). Draw calls stay at 131 or fewer.

## Hitches and hidden ground (2026-12-26)

Cloud machine without a GPU: llvmpipe (LLVM 20.1.2, 256 bits), 4 cores, driver's shader cache off. Potato, 1280x720 at 40 % resolution, 600 frames, start
at Mach 0.7 and 60 m, no packs. Old is the merge of 0.6.0's radio calls and ships. Two runs each for 07_pair, one for the other.

| Mission | Frame | 99 % of frames under | Worst frame | Peak draws | Peak triangles |
|---|---|---|---|---|---|
| 07_pair | 20.1, 20.2 → 18.9, 17.9 ms | 28.0, 28.4 → 28.4, 26.7 ms | 693, 680 → 56, 53 ms | 129 → 117 | 204,310 → 149,026 |
| 18_below_the_ridges | 22.7 → 20.5 ms | 32.3 → 29.2 ms | 353 → 33 ms | 106 → 103 | 175,141 → 143,781 |

- The worst frames were programs that the driver built in flight (D-931, D-932). **How long a real GPU's driver took for them is not measured**;
  it depends on the driver and its cache.
- Most triangles in a frame in the other low fights: 11_outnumbered 208,448 → 147,174, 20_lofoten_wall 180,881 → 136,969, 10_ace 143,536,
  01_training 139,455, 22_before_the_fjord 139,230, 12_vestfjord_sweep 135,529.
- On High, hiding ground behind ridges takes 07_pair from 808,096 to 766,582 triangles (peak, 300 frames).

## FSR 1 (2026-12-26)

Same machine. Likeness to the picture at full resolution, 1280x720, mission 07_pair from the cockpit at 300 m, one picture each (PSNR in dB, higher is
closer; structural likeness, 1 is the same):

| Tier, 3D resolution | Old upscale | FSR 1 as used |
|---|---|---|
| Potato, 60 % | 33.31, 0.943 | 33.63, 0.946 |
| Potato, 80 % | 35.29, 0.962 | 35.72, 0.965 |
| Medium, 60 % | 36.29, 0.961 | 36.39, 0.959 |
| Medium, 80 % | 38.85, 0.976 | 38.59, 0.973 |

On Medium the two are equally close; FSR's gain there is smoother edges. Cost on Potato at 40 %, two runs of 300 frames: 25.9 and 27.5 ms a frame
before, 27.9 and 28.3 ms with FSR. With the sharpening pass it was about 3.3 ms more than before. **Not measured on a real GPU.**

Later on the same day the old upscaler took 28.5 ms too, so most of that difference is the machine's own.

## Fewer vertices, no stutter from the cockpit (2026-12-26)

Same machine, shader cache off, 07_pair with `--dogfight-demo` at Mach 0.7 and 60 m, 1280x720. Two runs each, FSR 1 in both, before and after
D-938 to D-940:

| Tier, 3D resolution, frames | Frame before | Frame after | Worst before | Worst after |
|---|---|---|---|---|
| Potato, 40 %, 300 | 29.3, 28.3 ms | 27.3, 28.5 ms | 56, 59 ms | 55, 56 ms |
| Medium, 60 %, 160 | 101.6, 100.5 ms | 90.5, 92.4 ms | 131, 129 ms | 96, 99 ms |
| High, 60 %, 130 | 137.9, 139.5 ms | 125.1, 127.4 ms | 176, 176 ms | 135, 136 ms |

- With the window at 320x240 and 40 %, where little but vertices is left, plants, buildings and trees fell from 39.5 to 19.0 ms on High and from
  14.6 to 7.0 ms on Medium.
- Potato's worst frame was the sun's glare being prepared by the driver when it first came into view. The glare, the G veil, smoke and tracers are now drawn
  once unseen in the first frames (D-931). After that the worst of 600 frames was 36 ms.
- Six pictures of all tiers before and after: at most 3 of 921,600 pixels differ by more than 8 of 255.
- llvmpipe works out vertices on the CPU, so **a real GPU gains less from fewer vertices**. Not measured on one.

## Systems of the jets (2026-12-26)

`cargo run --release -p sortie-sim --example figures`, 4 shared cores of a server, median of 101 spans. A frame is two ticks at 60 frames per
second. The plan of 0.7.0 allows 100 us for 16 jets.

| | Before stage 1 | Stage 1 | Stage 2 | Stage 3 | Stage 4 | Stage 5 | Stage 6 | Stage 7 | Stage 9 | Stage 10 | Stage 11 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Systems of 16 jets, us per frame | not measured | 0.13 | 0.62 | 1.95 | 2.42 | 4.85 | 4.86 | 4.92 | 4.96 | 4.86 | 4.93 |
| Eight jets at 3,000 m, us per tick | 299.2 | 299.7 | 299.7 | 300.3 | 301.6 | 302.8 | 304.8 | 304.3 | 305.6 | 306.4 | 306.1 |

The first line leaves out the trim and the autopilot of stage 6, which run with the flight computer. One jet went from 1.2 to 1.3 us per tick with them, so
for 16 jets they take about 3 us per frame.
The navigation of stage 7 and the stores of stage 10 belong to the player's jet alone and are not in the first line.

Cockpit of the F-16C at noon, High, 960x540, 80 frames on llvmpipe, three runs each in turn: 119.3, 121.0, 119.4 ms at stage 1 and 121.3, 119.9,
118.2 ms at stage 2, so no difference that can be told from noise. Fourteen pictures of the six cockpits by day and night, one of them on Potato, and of
an F-15C from outside are the same in every pixel.

Screens of stage 8, drawing one of them once, us, best of 15 runs of 40 on the same idle machine. One surface is drawn per frame.

| | Stage 7 | Stage 8, 256 px | Stage 8, 384 px (F-35A) |
|---|---|---|---|
| Radar | 116 | 90 | 162 |
| Stores | 160 | 130 | 229 |
| Engine | 277 | 202 | 328 |
| Hydraulics and electrics | 248 | 207 | 348 |
| Small threat display | 48 | 34 | |
| Display below the HUD | 130 | 95 | |
| Situation, map | none | 118, 261 | 198, 356 |
| Four parts at once | none | none | 309 |

With radar and engine page that is 114 us per frame at stage 7. Now it is 84 in the F-16C, 90 in the F/A-18C, 104 in the F-22A (threat and lower screen
with buttons) and 124 in the F-35A: 8% more, within the 10% allowed. Strokes got faster because rows of a slanted one skip what is out of reach and
because rounding no longer calls a function. The averages count the sheet of lamps as nothing, since it is drawn only when something on it changes.

Stage 9: a radar page takes 76 us at 256 px, the ground map 82, the threats 86 and the page of the camera 209, against 172 for the engine page, the dearest until
then. At 384 px (F-35A) these are 146, 138, 161, 296 and 290. The cockpit of the F-16C, measured as above in turn with stage 8: 125.2 and 125.1 ms before, 125.7 and
124.1 ms after. With the camera on it goes from 127.2 to 129.0 ms (two runs each), because its small picture of the world is drawn every sixth frame. **Not measured on a real card.**
