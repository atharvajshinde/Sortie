# Art bible

The look Sortie aims for, described in words (no copyrighted imagery is
embedded). Every change to the rendering ends with a screenshot critique against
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

## Sky and haze model (S1)

- The sky is computed, not painted: sunlight through clean air, haze and ozone (`docs/reference-notes/sky.md`). Its
  colours follow from the sun's height and the camera's altitude.
- All tiers use the same air. Distance fades red, green and blue separately, so far ridges turn blue and a low sun
  turns haze orange.
- Climbing darkens the sky overhead and lowers the horizon.
- The sun has a real-size disc (0.27 degree radius). The sky around it is rolled off so that the disc still shows.
- Highlights above linear 0.8 roll off smoothly and keep their hue. The output is dithered (±1 LSB, triangular) so
  gradients never band.

## Theatre palettes

Only the haze and the ground colour are authored (`SkyPalette`).

| Theatre | Haze extinction at sea level | Haze scale height | Visibility | Distant ground, sRGB |
|---------|------------------------------|-------------------|------------|----------------------|
| Temperate Europe, `temperate()` | 5.0e-5 /m | 1,500 m | about 60 km | 84, 98, 64 |
| Sierra Nevada, `sierra()` | 2.2e-5 /m | 2,000 m | about 110 km | 136, 130, 116 |
| Himalayas, `kashmir()` | 5.0e-5 /m | 1,800 m | about 60 km | 122, 116, 98 |

The haze values are art choices within the normal range, not measurements.
