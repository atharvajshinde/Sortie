//! The frame's air and light: solves [`SkyModel`] when the day changes,
//! keeps the sky table for the current sun, uploads the slice for the
//! camera's altitude, and derives sunlight, ambient light and exposure.

use std::f32::consts::PI;

use sortie_gl::{Filter, Gl, GlError, Texture2d, TextureDesc, TextureFormat, Wrap};

use crate::sky::{SkyPalette, SkyView};
use crate::sky_model::{
    self, Air, EARTH_RADIUS_M, RAYLEIGH_PER_M, RAYLEIGH_SCALE_HEIGHT_M, Rgb, SkyModel, SkyTexel,
    TableSize,
};

/// Texture unit the sky table stays bound to. Every pass binds its own
/// textures from unit 0 up, so the top one is free.
pub const SKY_TABLE_UNIT: u32 = 15;

const SIZE: TableSize = TableSize::DEFAULT;

/// Sunlight on a surface facing the sun at the reference 30 degrees, in
/// scene units: a white surface lands just below the display's white.
const DAY_EXPOSURE: f32 = 1.3;
/// Art adjustment: the sky and its fill light against the sun. The true
/// ratio, shown without a camera's tone curve, looks like dusk at noon.
const SKY_GAIN: f32 = 2.7;
/// How much of a drop in daylight the exposure makes up for: 0 none, 1 all.
const ADAPTATION: f32 = 0.6;
/// Share of the reference daylight below which the exposure stops opening.
const ADAPTATION_FLOOR: f32 = 3.0e-4;
/// Glow of the night sky in scene units, so that night is never pure black.
const NIGHT_GLOW: Rgb = [0.0040, 0.0058, 0.0110];
/// Share of haze extinction that is scattering; the rest is absorbed.
/// Typical of continental haze (estimate).
const HAZE_SCATTER_SHARE: f32 = 0.9;
/// The plain beyond the map stays flat this far from the camera, then
/// curves away with the Earth, so a map's edge meets it without a step.
pub const PLAIN_FLAT_M: f32 = 85_000.0;
/// Altitude for daylight on the ground when setting the exposure.
const EXPOSURE_ALTITUDE_M: f32 = 1_500.0;

/// Light and air of one frame, in scene units (linear, exposed).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AirLight {
    /// Sunlight on a surface facing the sun.
    pub sun: Rgb,
    /// Colour of the sun's disc and glare from the camera's altitude, which
    /// still sees the sun after it has set on the ground.
    pub disc: Rgb,
    /// Light from the upper hemisphere.
    pub sky_ambient: Rgb,
    /// Light bounced up from the ground.
    pub ground_ambient: Rgb,
    /// Mean haze colour at the horizon.
    pub horizon: Rgb,
    /// Rayleigh extinction at the camera, 1/m.
    pub rayleigh_per_m: Rgb,
    /// Haze extinction at the camera, 1/m.
    pub haze_per_m: f32,
    /// Reciprocal Rayleigh and haze scale heights, 1/m.
    pub inv_scale_height: [f32; 2],
    /// Sine of the visible horizon's elevation: zero or below.
    pub horizon_y: f32,
}

impl Default for AirLight {
    fn default() -> Self {
        Self {
            sun: [0.0; 3],
            disc: [0.0; 3],
            sky_ambient: NIGHT_GLOW,
            ground_ambient: [0.0; 3],
            horizon: NIGHT_GLOW,
            rayleigh_per_m: [0.0; 3],
            haze_per_m: 0.0,
            inv_scale_height: [1.0 / RAYLEIGH_SCALE_HEIGHT_M, 1.0],
            horizon_y: 0.0,
        }
    }
}

fn luminance(c: Rgb) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// Sine of the horizon's elevation over the plain `height_m` below: flat to
/// [`PLAIN_FLAT_M`], then falling away as (d - flat)² / 2R.
fn plain_horizon_y(height_m: f32) -> f32 {
    let (flat, r) = (f64::from(PLAIN_FLAT_M), f64::from(EARTH_RADIUS_M));
    let h = f64::from(height_m.max(0.0));
    let slope = ((flat * flat + 2.0 * r * h).sqrt() - flat) / r;
    -(slope / (1.0 + slope * slope).sqrt()) as f32
}

/// Exposure for `daylight`, the light on level ground, against the same at
/// the reference sun. A fixed curve, so screenshots repeat exactly.
fn exposure(daylight: f32, reference: f32) -> f32 {
    let floor = reference * ADAPTATION_FLOOR;
    DAY_EXPOSURE * ((reference + floor) / (daylight + floor)).powf(ADAPTATION)
}

/// Nearest half-precision float to a finite `v` >= 0, saturating at the
/// largest one.
fn half_bits(v: f32) -> u16 {
    const SMALLEST_NORMAL: f32 = 6.103_515_6e-5;
    if v < SMALLEST_NORMAL {
        return (v.max(0.0) * 16_777_216.0).round() as u16;
    }
    let bits = v.min(65_504.0).to_bits();
    // Rebias the exponent from 127 to 15 and round away 13 mantissa bits.
    ((bits - (112 << 23) + 0x1000) >> 13).min(0x7bff) as u16
}

/// Light on a level surface from the sky above, from one altitude slice.
fn sky_irradiance(slice: &[SkyTexel], horizon_mu: f32) -> Rgb {
    let mut sum = [0.0; 3];
    let edge = |e: usize| {
        let v = (e as f32 / SIZE.elevation as f32).clamp(0.5, 1.0);
        sky_model::table_view_mu(v, horizon_mu).max(0.0)
    };
    for e in SIZE.elevation / 2..SIZE.elevation {
        // Integral of mu d(mu) over the row.
        let (lo, hi) = (edge(e), edge(e + 1));
        let ring = PI * (hi * hi - lo * lo);
        let row = &slice[e * SIZE.azimuth..(e + 1) * SIZE.azimuth];
        for (z, px) in row.iter().enumerate() {
            let width = sky_model::azimuth_share(z, SIZE.azimuth);
            for c in 0..3 {
                sum[c] += px.radiance[c] * ring * width;
            }
        }
    }
    sum
}

/// Mean haze colour in the rows at the horizon.
fn horizon_mean(slice: &[SkyTexel]) -> Rgb {
    let row = &slice[SIZE.elevation / 2 * SIZE.azimuth..][..SIZE.azimuth];
    let mut sum = [0.0; 3];
    for (z, px) in row.iter().enumerate() {
        for c in 0..3 {
            sum[c] += px.haze[c] * sky_model::azimuth_share(z, SIZE.azimuth);
        }
    }
    sum
}

#[derive(Debug)]
struct SunTable {
    mu_sun: f32,
    texels: Vec<SkyTexel>,
    exposure: f32,
}

/// The solved sky and its texture.
#[derive(Debug)]
pub struct AirState {
    texture: Texture2d,
    model: Option<(Air, SkyModel)>,
    reference_daylight: f32,
    table: Option<SunTable>,
    uploaded_altitude_m: Option<f32>,
    slice: Vec<SkyTexel>,
}

impl AirState {
    /// Allocates the sky texture; nothing is solved until the first frame.
    pub fn new(gl: &Gl) -> Result<Self, GlError> {
        let texture = gl.create_texture_2d(&TextureDesc {
            width: SIZE.azimuth as u32 * 2,
            height: SIZE.elevation as u32,
            format: TextureFormat::Rgba16f,
            filter: Filter::Linear,
            wrap: Wrap::Clamp,
            anisotropy: 1.0,
            data: None,
        })?;
        Ok(Self {
            texture,
            model: None,
            reference_daylight: 1.0,
            table: None,
            uploaded_altitude_m: None,
            slice: Vec::new(),
        })
    }

    /// Returns `palette` with this frame's light filled in, and leaves the
    /// matching sky table bound to [`SKY_TABLE_UNIT`]. Solving a new kind of
    /// air or sun height takes a noticeable part of a second; a frame that
    /// only moves the camera costs one small upload.
    pub fn resolve(
        &mut self,
        palette: &SkyPalette,
        view: &SkyView,
        ground: Rgb,
        plain_y_m: f32,
    ) -> Result<SkyPalette, GlError> {
        let air = Air {
            haze_scattering_per_m: palette.haze_density_per_m * HAZE_SCATTER_SHARE,
            haze_absorption_per_m: palette.haze_density_per_m * (1.0 - HAZE_SCATTER_SHARE),
            haze_scale_height_m: palette.haze_scale_height_m,
            ground_albedo: ground,
        };
        if self.model.as_ref().is_none_or(|(a, _)| *a != air) {
            let started = std::time::Instant::now();
            let model = SkyModel::new(air);
            self.reference_daylight = daylight(&model, 30f32.to_radians().sin());
            self.model = Some((air, model));
            self.table = None;
            tracing::info!("sky model solved in {} ms", started.elapsed().as_millis());
        }
        let Some((_, model)) = &self.model else {
            return Ok(*palette);
        };
        let mu_sun = view.sun_dir[1].clamp(-1.0, 1.0);
        if self.table.as_ref().is_none_or(|t| t.mu_sun != mu_sun) {
            let started = std::time::Instant::now();
            self.table = Some(SunTable {
                mu_sun,
                texels: model.table(SIZE, mu_sun),
                exposure: exposure(daylight(model, mu_sun), self.reference_daylight),
            });
            self.uploaded_altitude_m = None;
            tracing::info!("sky table filled in {} ms", started.elapsed().as_millis());
        }
        let Some(table) = &self.table else {
            return Ok(*palette);
        };

        let altitude = view.camera_altitude_m.clamp(0.0, sky_model::TABLE_TOP_M);
        // Five metres change the sky by far less than one display level.
        if self
            .uploaded_altitude_m
            .is_none_or(|a| (a - altitude).abs() > 5.0)
        {
            sky_model::blend_slice(SIZE, &table.texels, altitude, &mut self.slice);
            self.texture.update_sub_image(
                0,
                0,
                SIZE.azimuth as u32 * 2,
                SIZE.elevation as u32,
                &encode_slice(&self.slice, table.exposure),
            )?;
            self.uploaded_altitude_m = Some(altitude);
        }
        self.texture.bind(SKY_TABLE_UNIT)?;

        let k = table.exposure;
        let lit = |c: Rgb| c.map(|v| v * k);
        // The ground's daylight, not that of a jet far above it.
        let sun = lit(model.sun_transmittance(altitude.min(4_000.0), mu_sun));
        let glow =
            |c: Rgb, gain: f32| -> Rgb { std::array::from_fn(|i| c[i] * k * gain + NIGHT_GLOW[i]) };
        let sky_ambient = glow(
            sky_irradiance(&self.slice, sky_model::horizon_mu(altitude)),
            SKY_GAIN,
        );
        let up = mu_sun.max(0.0);
        let thin = |scale: f32| (-view.camera_altitude_m / scale).exp();
        let light = AirLight {
            sun,
            disc: lit(model.sun_transmittance(altitude, mu_sun)),
            sky_ambient,
            ground_ambient: std::array::from_fn(|i| ground[i] * (sun[i] * up + sky_ambient[i])),
            horizon: roll_off(glow(horizon_mean(&self.slice), PI * SKY_GAIN)),
            rayleigh_per_m: RAYLEIGH_PER_M.map(|b| b * thin(RAYLEIGH_SCALE_HEIGHT_M)),
            haze_per_m: palette.haze_density_per_m * thin(palette.haze_scale_height_m),
            inv_scale_height: [
                1.0 / RAYLEIGH_SCALE_HEIGHT_M,
                1.0 / palette.haze_scale_height_m,
            ],
            horizon_y: plain_horizon_y(view.camera_altitude_m - plain_y_m),
        };
        Ok(SkyPalette { light, ..*palette })
    }
}

/// Luminance of sun and sky on level ground, before exposure.
fn daylight(model: &SkyModel, mu_sun: f32) -> f32 {
    let mut slice = Vec::with_capacity(SIZE.elevation * SIZE.azimuth);
    model.fill_slice(SIZE, EXPOSURE_ALTITUDE_M, mu_sun, &mut slice);
    let sky = sky_irradiance(&slice, sky_model::horizon_mu(EXPOSURE_ALTITUDE_M));
    let sun = model.sun_transmittance(EXPOSURE_ALTITUDE_M, mu_sun);
    luminance(sun) * mu_sun.max(0.0) + luminance(sky)
}

/// Rolls the brightest sky off below the display's white, keeping its hue, so
/// that the sun's disc still stands out from the haze glowing around it.
fn roll_off(c: Rgb) -> Rgb {
    const KNEE: f32 = 0.45;
    const TOP: f32 = 0.90;
    let peak = c[0].max(c[1]).max(c[2]);
    if peak <= KNEE {
        return c;
    }
    let rolled = KNEE + (TOP - KNEE) * (1.0 - ((KNEE - peak) / (TOP - KNEE)).exp());
    c.map(|v| v * rolled / peak)
}

/// Sky (left half) and haze (right half) as native-endian RGBA16F texels.
fn encode_slice(slice: &[SkyTexel], exposure: f32) -> Vec<u8> {
    let gain = exposure * PI * SKY_GAIN;
    let mut out = Vec::with_capacity(slice.len() * 16);
    let mut put = |c: &Rgb| {
        let lit = std::array::from_fn(|i| c[i] * gain + NIGHT_GLOW[i]);
        for v in roll_off(lit) {
            out.extend(half_bits(v).to_ne_bytes());
        }
        out.extend(half_bits(1.0).to_ne_bytes());
    };
    for row in slice.as_chunks::<{ SIZE.azimuth }>().0 {
        row.iter().for_each(|px| put(&px.radiance));
        row.iter().for_each(|px| put(&px.haze));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_floats_round_trip() {
        let back = |h: u16| {
            let (e, m) = (i32::from(h >> 10), f32::from(h & 0x3ff));
            if e == 0 {
                m / 16_777_216.0
            } else {
                (1.0 + m / 1024.0) * 2f32.powi(e - 15)
            }
        };
        assert_eq!((half_bits(0.0), half_bits(1.0)), (0, 0x3c00));
        assert_eq!(half_bits(1.0e9), 0x7bff);
        for v in [1.0e-6, 6.1e-5, 0.003, 0.5, 0.999_99, 1.7, 300.0] {
            let got = back(half_bits(v));
            assert!((got - v).abs() <= v * 0.0005 + 3.1e-8, "{v}: {got}");
        }
    }

    #[test]
    fn roll_off_is_smooth_bounded_and_keeps_hue() {
        assert_eq!(roll_off([0.1, 0.2, 0.4]), [0.1, 0.2, 0.4]);
        let mut last = 0.0;
        for i in 1..400 {
            let x = i as f32 * 0.01;
            let [r, _, b] = roll_off([x * 0.5, x * 0.7, x]);
            assert!(b >= last && b <= 0.9 && b - last <= 0.0101, "{x}: {b}");
            assert!((r / b - 0.5).abs() < 1e-4);
            last = b;
        }
    }

    #[test]
    fn horizon_sinks_as_the_camera_climbs() {
        assert_eq!(plain_horizon_y(0.0), 0.0);
        assert_eq!(plain_horizon_y(-50.0), 0.0);
        let low = plain_horizon_y(1_000.0);
        let high = plain_horizon_y(14_000.0);
        assert!(high < low && low < 0.0, "{low} {high}");
        // Never below the true horizon of a round Earth.
        assert!(high > sky_model::horizon_mu(14_000.0));
    }

    #[test]
    fn exposure_opens_at_dusk_but_not_fully() {
        assert!((exposure(1.0, 1.0) - DAY_EXPOSURE).abs() < 1e-3);
        let mut last = DAY_EXPOSURE;
        for light in [0.3, 0.1, 0.01, 0.001, 0.0] {
            let k = exposure(light, 1.0);
            assert!(k > last && k * light < DAY_EXPOSURE, "{light}: {k}");
            last = k;
        }
    }

    #[test]
    fn irradiance_of_a_uniform_sky_is_pi() {
        let px = SkyTexel {
            radiance: [1.0; 3],
            haze: [1.0; 3],
        };
        let e = sky_irradiance(&vec![px; SIZE.azimuth * SIZE.elevation], 0.0);
        assert!((e[1] - PI).abs() < 0.05, "{e:?}");
        assert!((horizon_mean(&vec![px; SIZE.azimuth * SIZE.elevation])[0] - 1.0).abs() < 1e-3);
    }
}
