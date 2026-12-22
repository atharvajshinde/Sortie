# Sky and air

Notes for `crates/sortie-render/src/sky_model.rs`. Written from the papers; none of their code was used.

## Sources

- E. Bruneton, F. Neyret, *Precomputed Atmospheric Scattering*, 2008: scattering integrals, Rayleigh and haze profiles.
- S. Hillaire, *A Scalable and Production Ready Sky and Atmosphere Rendering Technique*, 2020: ozone layer, haze
  coefficients, and a closed form for every scattering order above the first.

## Model

- Earth radius 6,360 km, atmosphere 100 km deep.
- Clean air scatters as wavelength^-4 with an 8 km scale height. Haze scatters forward (Henyey-Greenstein, g = 0.8).
- Ozone only absorbs, in a triangular layer from 10 to 40 km, strongest at 25 km. It keeps the sky blue after sunset.
- Higher scattering orders are treated as equal in all directions, so together they form a geometric series.

## Three wavelengths on a display

The papers use 680, 550 and 440 nm. Used directly as red, green and blue they gave a magenta dusk here, because ozone
absorbs far less at 680 nm than at the red a display shows. Sortie uses 640, 550 and 450 nm. Rayleigh values follow from
the wavelength law. The red and blue ozone values are **estimates** scaled from the published green one.

## What is not physical

- Sky light is 2.7 times stronger relative to the sun than in the model (`SKY_GAIN`). A display cannot show the real range.
- Exposure follows a fixed curve of sun height (`ADAPTATION`). Bright sky near the sun is rolled off below white.
- The ground is flat for 85 km around the camera and curves only beyond that.
- Haze is assumed to absorb 10% of what it removes from a ray (estimate).
