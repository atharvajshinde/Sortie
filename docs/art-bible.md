# Art bible

The look Sortie aims for, described in words (no copyrighted imagery is
embedded). Every rendering milestone ends with a screenshot critique against
this document. Values are 8-bit sRGB as authored; shading happens in linear
light.

## Principles

1. **Crisp modern aviation realism.** The reference is modern high-altitude
   air-to-air photography: clean, natural daylight greens and earth tones, deep
   clear sky blues overhead transitioning smoothly into bright atmospheric
   Rayleigh/Mie horizon haze, realistic brushed/matte low-visibility tactical
   grey finishes on modern composite and aluminium airframes, and vivid
   incandescent orange-blue afterburner plumes and crisp white contrails.
   Neither cartoonishly over-saturated nor washed in a sepia/vintage filter.
2. **Warm key, cool fill.** Sunlight is warm white; shadows and the sky's
   ambient are cool. Never neutral grey lighting.
3. **Aerial perspective everywhere.** Distance is shown by haze that brightens
   and desaturates towards the horizon colour and glows warm towards the sun.
   Long visible horizons. Haze hides the view-distance limit; it is never a
   flat fog wall.
4. **Aircraft read at distance.** Keep strong value contrast between aircraft
   and background: dark-on-light against the sky, light-on-dark against
   terrain. Effects and haze must not wash a plane out before it is out of
   gun range.
5. **Simpler, never broken.** The Potato tier drops detail, not intent: the
   same palette, haze and sun on every tier.
6. **No test-scene tells.** No flat default skybox, unlit materials, pure
   black or pure white surfaces, or untextured grey anywhere in a shipped
   scene.

## Sky and haze model (M0, refined in M2)

- Sky colour rises from the horizon colour to the zenith colour along
  `1 - exp(-4 * sin(elevation))`: most of the change happens in the lowest
  20 degrees, as in real hazy skies.
- Near the horizon the sky is tinted warm towards the sun and cool away from
  it.
- The sun has a real-size disc (0.27 degree radius), a tight aureole and a
  broad forward-scattering glow (Henyey-Greenstein, g = 0.76) that is
  strongest through the thick air near the horizon.
- Distant ground is seen through Beer-Lambert haze. In-scattered haze over the
  ground is 10% dimmer than the sky just above the horizon, which draws the
  soft horizon line seen in aerial photographs.
- Highlights above linear 0.8 roll off smoothly instead of clipping. The
  output is dithered (±1 LSB, triangular) so gradients never band.

## Theatre palettes

### Temperate Europe, late-morning summer (`SkyPalette::TEMPERATE_MORNING`)

| Role | sRGB | Notes |
|------|------|-------|
| Zenith | 52, 92, 150 | Deep clear high-altitude sky blue, no artificial cyan |
| Horizon haze | 190, 205, 212 | Pale milky grey-blue with a faint green-cyan lean, so the mid-sky blend does not drift to lavender |
| Sun | 255, 240, 214 | Warm white |
| Distant ground albedo | 68, 84, 54 | Muted farmland olive before haze |
| Visibility | 45 km | Clear summer day with some haze |

Critique history:

- M0 pass 1: sky washed out (slow gradient curve), sun glow a large milky
  blob, lumpy sun disc, ground a beige fog bank, panel text overflowing.
- M0 pass 2: exponential gradient and deeper zenith, aureole plus weak broad
  glow, chord-distance disc with 1.5 px AA; ground still too fogged, mid-sky
  slightly lavender.
- M0 pass 3: 45 km visibility, darker farmland, cyan-leaning horizon, haze
  dimming for a visible horizon line. Accepted as the M0 backdrop: reads as a
  hazy summer morning seen from 1.5 km.
- M2 pass 1 (Sierra Range, D-084): replaced procedural Voronoi Vale with real
  40.96 km USGS 3DEP + National Map satellite imagery over Owens Valley &
  Mt. Whitney (4,418 m) plus 4 Poly Haven CC0 micro-detail maps. Huge leap in
  realism, but sub-texel runway edge stripes aliased at 10 m texel scale and
  shadowed valley greens were slightly washed out by a +0.008 linear pedestal.
- M2 pass 2 (Sierra Range): anti-aliased runway geometry & markings, removed
  linear pedestal, added +14% natural saturation, framed RWY 16/34 leading into
  Owens River, Alabama Hills and Mt. Whitney. Zoom inspection caught shadowed
  ridge pixels above 2,500 m misclassified as water (producing sky-blue grazing
  reflection on one peak) and Potato triangle count over budget (299 k).
- M2 pass 3 (Sierra Range): gated water classification by AO/elevation and
  downward view angle in `terrain.frag`, and tuned LOD morph ratio (0.50) +
  tier levels (Potato 42 draws / 100 k tris / 28.1 MB, 0.08 m max border gap).
  All peaks solid, water reflections clean, GL 3.1 vs GLES 3.0 agree within
  1/255 (mean 0.026). Accepted for M2.
- M4 pass 1 (F-16C external, 3D cockpit & 16-jet Potato formation): integrated
  CC-BY `meshopt`-baked F-16C and 3D cockpit (`sortie-assets`, `AircraftPass`).
  Visual inspection caught three real defects: (1) `nozzle_center_0` sat 1.41 m
  aft of the real fuselage nozzle exit, detaching the afterburner plume; (2)
  large flaperon deflection about the un-centered split origin created a small
  wing-edge seam gap; (3) `cockpit_tub` panel backing occluded the left edge of
  `mfd_R` and `hud_combiner` glass was too milky (`alpha 0.22`), while the
  16-jet Potato scene hit 169.7 k tris (over 150 k).
- M4 pass 2: resolved nozzle exit anchor from aft `fuselage` vertices, hinged
  control surfaces around their mesh chord bounds, offset `mfd_L/R`/`rwr`/`ded`
  2.6 cm clear of panel bezels, lightened `hud_combiner` glass (`alpha 0.09`),
  added subtle cool cockpit bounce fill, and framed a sweeping 16-jet echelon.
  All cockpit displays read cleanly, wing seams vanished, and plumes attached to
  the nozzle — but the dorsal tail root pulled the nozzle Y-center ~0.4 m high,
  and 16-jet Potato sat at 159.8 k tris.
- M4 pass 3: narrowed nozzle-lip vertex filter to the aftmost 15 cm ring to
  center the plume dead-on `(0.005, -0.438, -5.974)` inside the titanium
  nozzle, and tuned the 16-jet Potato spread (`1×LOD0 + 1×LOD1 + 7×LOD2 +
  7×LOD3`) to 75 draws / 146.7 k tris / 33.46 MB textures. GL 3.1 vs GLES 3.0
  agree within 1–3/255 (mean ≤ 0.017, 0.000% outliers). Accepted for M4.

Desert, Mountain/Alpine, Maritime/Island and Winter palettes arrive with their
theatres (M8).
