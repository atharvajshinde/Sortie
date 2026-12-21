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

Desert, Mountain/Alpine, Maritime/Island and Winter palettes arrive with their
theatres (M8).
