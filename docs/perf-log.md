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
