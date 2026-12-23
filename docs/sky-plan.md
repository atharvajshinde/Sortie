# Sky plan

The plan for the best sky Sortie can draw within its hardware rules: OpenGL 3.1 / GLES 3.0, no float render
targets, and a Potato tier that must still hold its budget. `PLAN.md` §5 sets the limits, `docs/art-bible.md`
sets the look, and this file says what to build, in what order, and how we know each stage is done.

Status on 2026-12-23: S0, S1 and S2 are built. S6 is built on `sky-finishing`. S3 and S4 are built on `sky-high-clouds`, S5 mostly: the light of an
afterburner on nearby cloud and a flown night landing are missing. High meets its time limits on the
RTX 4050 (`docs/perf-log.md`). Golden images, llvmpipe and integrated GPU times for S3 to S5 are still to be done.

## 1. The target

- **Any time of day.** The sky is computed from the sun's height and the air. Noon, golden hour, dusk and
  night come from one model, not from separate sets of hand-picked colours.
- **It changes as you climb.** Milky and bright at 500 m; at 15 km nearly indigo overhead, with a thin bright
  band of haze below you and a horizon that visibly drops.
- **It has layers.** Cumulus low down, broken sheets in the middle, cirrus above. Flying up through them is
  an event.
- **It lights everything.** Terrain, water, clouds, jets and cockpit take their sun and ambient colour from
  the same sky.
- **Same sky on every tier.** Potato has less detail, but the same colours, sun and cloud positions.

Aircraft must still stand out against it at gun range (art bible, principle 4).

## 2. Where we are

Two High-tier 1280x720 frames from the 2026-12-22 build, one looking at the sun from 3,000 m and one looking
at the peaks from 9,500 m, plus the code behind them:

| # | Problem | Cause |
|---|---------|-------|
| 1 | A faint ring in the sky about 20° from the sun | `sky.frag` stops the glare at `mu > 0.94`. The remaining 0.003 is large next to the High zenith's red channel (about 0.011 linear) |
| 2 | The blue near the sun turns lavender | White haze glow is added over a fixed gradient; there is no wavelength-dependent scattering |
| 3 | From 9,500 m the sky overhead has the same colours as at 3,000 m | `sky_radiance` depends on direction only, never on camera height |
| 4 | From 9,500 m the horizon is a wide grey-brown band | The flat plain runs to a horizon at exactly 0°, through haze of one density for all colours |
| 5 | The upper two thirds of the sky are empty | There is one cloud layer, and nothing above it |
| 6 | Clouds are much alike and never move | One `CloudSettings` for the map, one species, no wind |
| 7 | Always the same mid-morning | `morning_sun()` and `SIERRA_MORNING` are hard-coded. The sun position (azimuth 76°, elevation 30°) does not occur at this latitude: at 30° elevation the midsummer sun is already at about 82° |
| 8 | Bright colours can shift hue as they roll off | `soft_clip` works on each channel separately, which will turn sunsets yellow |

Worth keeping: the shared `atmosphere.frag`, the output dither, one cloud layout for every tier (D-164), and
the volumetric cumulus itself.

## 3. Main design choices

**A. Compute the sky on the CPU and look it up on the GPU.** A Rust module integrates Rayleigh, Mie and ozone
scattering, with a multiple-scattering term, into a small table: view elevation x azimuth from the sun x
camera altitude. It is uploaded as `RGBA16F`. GLES 3.0 can *sample and filter* that format without an
extension; only *rendering* to it needs one, and we never do. This gives a physically based sky with HDR range
on every target GPU, and the model can be unit-tested without a window. Starting size: 64 azimuth x 128
elevation x 16 altitudes, 1 MB. Elevation is spaced so most rows sit near the horizon.
*Rejected:* a GPU-rendered table (needs float targets or bands in 8 bits), per-pixel integration (far too slow
for Potato), and a fitted formula such as Preetham or Hosek-Wilkie (made for an observer on the ground).

**B. Haze uses the same air.** Distant surfaces fade with separate red, green and blue transmittance, Rayleigh
and haze each having its own scale height. Far ridges turn blue, and low suns turn haze orange. The formula
stays closed-form, and the in-scattered colour comes from the sky table.

**C. Exposure is set on the CPU.** The scene is stored display-encoded in 8 bits, so exposure is applied in
the shader before encoding. It follows a fixed curve of sun elevation and camera altitude, not a measurement
of the image, so screenshots repeat. Roll-off changes to preserve hue.

**D. Weather is data.** A `SkyState` (date, time, place, haze, wind, cloud layers, seed) is loaded from RON,
chosen by the mission, and turned into everything the renderer needs. The same state always gives the same
clouds. That keeps replays and multiplayer consistent, and lets the sim ask later whether a cloud blocks a
line of sight.

**E. The sun moves smoothly.** Two sky tables, for the current and the next sun step, are blended. The next is
computed on a worker thread. Terrain sun shadows are rebuilt the same way when the sun has moved about 1°.

**Coefficients** come from published work and are cited beside the constants: Bruneton and Neyret (2008) and
Hillaire (2020) for the air, the NOAA solar equations for the sun's position. We implement from the papers,
not from their code. A new note, `docs/reference-notes/sky.md`, records this.

## 4. What each tier gets

| Feature | Potato | Medium | High |
|---|---|---|---|
| Sky colour | table, or a per-frame fit to it if fetches prove slow | table | table |
| Haze | RGB, colour per vertex if needed | RGB per pixel | RGB per pixel + shafts of light |
| Cumulus | billboards | billboards, more puffs | ray-marched at half resolution, no history (D-474) |
| Middle layer | flat textured sheet | sheet with sun shading | as Medium (D-465); ray-marched in S4 if it is missed |
| Cirrus | one texture fetch, drifting | two fetches, drifting | two fetches + halo and sun dogs |
| Cloud shadows | overall dimming by their cover | on terrain, jets and cockpit | on terrain, jets and cockpit |
| Night | bright stars, moon with its phase, moonlight | all stars | + Milky Way |

**Cost limits for the whole plan, against the build before S1.** These are targets, not measurements.

| | Potato | Medium | High |
|---|---|---|---|
| Frame time | at most +2 ms on llvmpipe at 720p | at most +0.3 ms on the RTX 4050 at 1080p | chase view at most 2.0 ms, inside cloud at most 3.0 ms, RTX 4050 at 1080p |
| Extra draw calls | 3 | 5 | 10 |
| Extra texture memory | 4 MB | 12 MB | 40 MB |

For reference, High now takes 1.19 ms in the chase view and 3.04 ms inside a cloud (`docs/perf-log.md`). The
RTX 4050 says little about a Steam Deck, which is the real High target, so High is not signed off until it has
been timed on an integrated GPU.

## 5. Stages

One stage per session. Each leaves the game shippable and ends with tests, two rounds of screenshot critique,
timings in `docs/perf-log.md` and its decisions in `docs/decisions.md`.

### S0: A way to judge it
- A `sky` screenshot set in `sortie-tools`: sun elevations 60°, 30°, 10°, 2°, -4° and -12°; altitudes 0.5, 3,
  9.5 and 15 km; looking towards, across and away from the sun. One contact sheet per tier.
- `--sun <azimuth,elevation>` in the game for quick checks.
- Run the golden tests on this Windows machine with a Mesa llvmpipe build, or settle on CI as the only place
  they run. At the moment they cannot run here.
- Fix the glare ring (problem 1). It is small and independent of the rest.

*Accept:* one command makes the contact sheets; a baseline set and baseline timings are recorded; no ring.

### S1: Physical sky and air
- `sky_model.rs`: transmittance, multiple scattering and the sky table, in plain Rust with no GL.
- `RGBA16F` textures in `sortie-gl`. The table is sampled in `atmosphere.frag`, so sky, terrain, water, jets
  and clouds all change together.
- RGB haze; sun colour, ambient light and the sky cubemap derived from the model; the exposure curve;
  hue-preserving roll-off.
- Horizon dip: beyond the terrain map the plain curves away with the Earth's radius (3.1° of dip at 9.5 km).
  Curvature starts at zero at the map edge, so no seam appears.
- `SkyPalette` shrinks to what is really authored: haze amount and tint, ground colour, and a small art
  adjustment for each theatre.

*Accept:* tests pass for transmittance against the closed-form vertical case, positive and finite values
everywhere, a bluer and darker zenith with altitude, and a redder sun at low elevation. Problems 1 to 4 and 8
are gone from the contact sheets. No banding. GL and GLES agree within the golden tolerance. The table for a
mission is ready within the loading screen, with its time recorded.

### S2: Time of day
- `SkyState` in RON, a `sky` field in `mission.ron`, and sun position from date, time and place.
- Presets: dawn, morning, noon, golden hour, dusk. The default becomes a real Sierra morning close to today's
  light (D-168).
- Two-table blending, with sky and shadow rebuilds on a worker thread.
- Shadow code checked for low sun. The cloud-shadow projection currently needs the sun's vertical component
  above 0.05 (about 3°), so shadows must fade out before that.

*Accept:* solar position is within 0.1° of published NOAA values for at least five cases. A time-lapse from
noon to dusk shows no jumps. No frame exceeds twice the median because of a rebuild. Both missions name a sky.

### S3: High clouds
- A cirrus layer near 10 km, drawn as a curved sheet that works from below, inside and above: streaks combed
  by the wind, thin patches of cirrocumulus, strong forward scattering near the sun.
- A middle sheet (altocumulus) as a second, separately covered layer.
- Wind drift for every layer. Billboards, volumetrics and shadows share one offset.
- On High, a 22° halo and sun dogs, only where cirrus lies in front of the sun.

*Accept:* the sky looks complete with no cumulus at all. Climbing through each layer shows no pop, hard edge
or visible texture repeat. Potato stays within budget.

### S4: Better cumulus and real weather
- Species: small fair-weather puffs, congestus towers, stratocumulus decks, and cumulonimbus with an anvil.
  Sizes and spacing vary, with clusters, streets and gaps.
- Weather presets: clear, scattered, broken, overcast, storm. Each sets layers, haze, wind and light together.
- High: half-resolution march without history (D-474) and a depth-aware upsample, so jets keep clean outlines. The
  time saved pays for softer detail and better light in the cores.
- Medium and Potato: more puff shapes in the atlas and the same species silhouettes.
- Flying through cloud: whiteout that thickens smoothly, wisps passing the canopy, and jets and cockpit that
  darken in cloud shadow.

*Accept:* the five presets can be told apart at a glance on all tiers. No ghosting behind a jet crossing a
cloud in a fast roll. High meets its time limits, inside cloud included.

### S5: Dusk and night
- Twilight falls out of S1. This stage adds the Earth's shadow and the pink band above it, tuned against the
  model.
- Stars from a public catalogue, in their true positions and colours for the date and place, drawn as points.
  The catalogue's terms are checked first; share-alike data is not used.
- Moon with correct position and phase, moonlight on terrain and clouds, and a faint Milky Way on High.
- Readable night flying: airfield lights, cockpit lighting level, and afterburner light on nearby cloud.

*Accept:* known constellations are in the right place for a test date. A jet can take off, find the runway
again and land at night on every tier. The cockpit is readable without washing out the view.

### S6: The finishing touches
- Shafts of light through broken cloud, on High.
- Glory: the jet's shadow on a cloud below, ringed with colour.
- Contrails that depend on temperature and humidity at altitude, last longer and spread with the wind,
  replacing the fixed 7,000 m rule. Lightning inside storm clouds, with delayed thunder.
- Rain shafts under storms, and drops streaming over the canopy.
- One authored sky per theatre as each theatre arrives in M8.

Built on 2026-12-23 but for the skies of theatres that do not exist yet (D-500 to D-509). Still to be done:
llvmpipe and integrated GPU times, and golden images.

*Accept:* each effect can be switched off separately, has its own timing, and survives the question "would
anyone miss it?". Any that does not is removed.

## 6. Order and dependencies

S0, S1 and S2 come first, in that order; everything later relies on them. After that S3 gives the most visible
gain for the least cost, then S4, S5 and S6. If time runs short, S0 to S3 already make a complete sky.

This is a graphics track beside the numbered milestones. S0 to S3 need nothing from other work. The weather
and time-of-day items in M8 are delivered by S2, S4 and S5.

## 7. Risks

| Risk | Response |
|---|---|
| Table fetches cost too much on llvmpipe, where every terrain pixel needs haze | Measure at the start of S1. Fall back to haze colour per vertex, or to fitting the current formula's inputs to the table each frame |
| A correct sky is less attractive than the painted one | Compare contact sheets side by side; use the per-theatre adjustment and exposure, not changed physics |
| New air changes the look of everything already tuned | Expected. Terrain, jet and cockpit shots are reviewed in S1 and goldens are updated once, on purpose |
| Reprojected clouds smear at fighter roll rates | Reject history by depth and motion. If it still shows, use half resolution without history |
| Clouds hide enemies from the player but not from the AI | Settled in S4: the simulation uses the same clouds, which hide from eyes and heat seekers but not from radar (D-470, D-471) |
| High is tuned on a fast laptop GPU | No High sign-off without an integrated GPU timing |

## 8. Not planned

Fluid-simulated clouds, weather that evolves during a mission, live weather downloads, auroras, and bloom
(D-162 still applies).
