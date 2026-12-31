//! The frame's air and light: solves [`SkyModel`] when the day changes,
//! keeps sky tables for the sun's path, uploads the slice for the camera's
//! altitude, and derives sunlight, ambient light and exposure.

use std::f32::consts::PI;
use std::sync::Arc;

use sortie_core::eclipse::{Eclipse, ShadowNear};
use sortie_core::night::NightSky;
use sortie_gl::{Filter, Gl, GlError, Texture2d, TextureDesc, TextureFormat, Wrap};

use crate::color::linear_to_srgb;
use crate::sky::{SkyPalette, SkyView};
use crate::sky_model::{
    self, Air, EARTH_RADIUS_M, RAYLEIGH_PER_M, RAYLEIGH_SCALE_HEIGHT_M, Rgb, SkyModel, SkyTexel,
    TableSize,
};
use crate::worker::{Job, Progress};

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
/// What a full moon adds to that glow.
const MOONLIT_GLOW: Rgb = [0.0055, 0.0090, 0.0170];
/// Light on the ground from the stars and the air's own glow, more than what
/// one sees of them, so that a ridge can be told from the sky it stands in.
const STARLIGHT: Rgb = [0.0110, 0.0165, 0.0270];
/// Light of a full moon high up on a surface facing it, in scene units. Set
/// by eye: with the exposure of dusk the true value would show nothing.
const MOONLIGHT: Rgb = [0.100, 0.145, 0.215];
/// Sine of the sun's height below which the moon starts to light the world
/// in its place, and that where it does so fully: -6 and -11 degrees. No
/// place a jet reaches sees the sun itself any more.
const MOON_TAKES_OVER: [f32; 2] = [-0.1045, -0.1908];
/// Share of haze extinction that is scattering; the rest is absorbed.
/// Typical of continental haze (estimate).
const HAZE_SCATTER_SHARE: f32 = 0.9;
/// The plain beyond the map stays flat this far from the camera, then
/// curves away with the Earth, so a map's edge meets it without a step.
pub const PLAIN_FLAT_M: f32 = 85_000.0;
/// Altitude for daylight on the ground when setting the exposure.
const EXPOSURE_ALTITUDE_M: f32 = 1_500.0;

/// Altitude at which the sunlight on the high clouds is taken.
const HIGH_CLOUD_M: f32 = 9_000.0;

/// Light and air of one frame, in scene units (linear, exposed).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AirLight {
    /// Sunlight on a surface facing the sun.
    pub sun: Rgb,
    /// Colour of the sun's disc and glare from the camera's altitude, which
    /// still sees the sun after it has set on the ground.
    pub disc: Rgb,
    /// Sunlight on the high clouds, which keep it after sunset.
    pub high_sun: Rgb,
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
    /// Towards what gives `sun`: the sun, or the moon at night.
    pub key_dir: [f32; 3],
    /// Unit vector in x and z towards the sun, even when it is down: the sky
    /// is brightest there.
    pub sun_flat: [f32; 2],
    /// Colour of the moon's lit face, as displayed.
    pub moon: Rgb,
    /// Magnitude of the faintest star that shows.
    pub faintest_star: f32,
    /// 0 by day and at dusk, 1 once the night is complete.
    pub night: f32,
    /// Murk under bad-weather clouds: colour, extinction per metre.
    pub murk: [f32; 4],
    /// Height of the ceiling that it hangs from, metres MSL.
    pub murk_top_m: f32,
    /// 1 for a camera below that, 0 above.
    pub under_murk: f32,
    /// Beam of the player's own landing or taxi light.
    pub lamp: crate::lamp::Beam,
    /// Lamps near what is lit: burning reheats for the ground, else the
    /// strongest at the object.
    pub near: crate::near_lamps::NearLamps,
    /// The moon before the sun, for `atmosphere.frag`: its middle from the
    /// sun's in radii of the sun, up and right; how much darker the sky is;
    /// how far the corona is out. All zero without an eclipse.
    pub eclipse: [f32; 4],
    /// Its shadow: the middle from the camera, metres east and south, the
    /// radius of the full shadow, and one over the width of the half shadow.
    pub shadow: [f32; 4],
    /// Sun, sky and ground light of the open day, for the land, which darkens
    /// by where it lies and not by where the camera is.
    pub open_day: [Rgb; 3],
}

impl Default for AirLight {
    fn default() -> Self {
        Self {
            sun: [0.0; 3],
            disc: [0.0; 3],
            high_sun: [0.0; 3],
            sky_ambient: NIGHT_GLOW,
            ground_ambient: [0.0; 3],
            horizon: NIGHT_GLOW,
            rayleigh_per_m: [0.0; 3],
            haze_per_m: 0.0,
            inv_scale_height: [1.0 / RAYLEIGH_SCALE_HEIGHT_M, 1.0],
            horizon_y: 0.0,
            key_dir: [0.0, 1.0, 0.0],
            sun_flat: [1.0, 0.0],
            moon: [0.0; 3],
            faintest_star: f32::NEG_INFINITY,
            night: 0.0,
            murk: [0.0; 4],
            murk_top_m: 0.0,
            under_murk: 0.0,
            lamp: crate::lamp::Beam::default(),
            near: crate::near_lamps::NearLamps::default(),
            eclipse: [0.0; 4],
            shadow: [0.0; 4],
            open_day: [[0.0; 3]; 3],
        }
    }
}

/// Daylight left to the eye in totality. In truth it is some 100,000 times less;
/// the eye adapts, and the pilot has to see the instruments (estimated).
const TOTALITY_LEFT: f32 = 0.03;
/// A shadow this far away, or nearer, is seen on land and in the air, metres.
const SEEN_FROM_M: f32 = 90_000.0;
/// Faintest star of a total eclipse: only the brightest and the planets show.
const TOTALITY_FAINTEST: f32 = 2.2;
/// What the twilight round the horizon gives in totality: rose, not gold.
const SHADOW_EDGE_GLOW: Rgb = [0.115, 0.082, 0.105];
/// The light of the corona, by which a jet can be made out (estimated).
const CORONA_KEY: Rgb = [0.050, 0.058, 0.072];
/// How the eye follows a sun that grows thinner: this power of what shows.
const EYE: f32 = 0.40;
/// The light of a thin sun: colder to the eye, and with less colour.
const THIN_SUN: Rgb = [0.90, 0.98, 1.12];

/// 0 while the sun lights the world, 1 when only the moon does.
fn darkness(mu_sun: f32) -> f32 {
    let [from, to] = MOON_TAKES_OVER;
    let t = ((from - mu_sun) / (from - to)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Light of the moon against that of a full one. In truth a half moon gives a
/// tenth; the eye, which adapts, sees more.
fn moon_share(lit: f64) -> f32 {
    (lit.clamp(0.0, 1.0) as f32).powf(1.6)
}

/// Magnitude of the faintest star seen with the sun at `mu_sun` and
/// `moonlight` between 0 and 1.
fn faintest_star(mu_sun: f32, moonlight: f32) -> f32 {
    // Sun height in degrees and magnitude.
    const SEEN: [[f32; 2]; 6] = [
        [-16.0, 6.7],
        [-12.0, 5.4],
        [-9.0, 3.8],
        [-6.0, 1.5],
        [-3.0, -1.5],
        [0.0, -5.0],
    ];
    let sun_deg = mu_sun.asin().to_degrees();
    let mut faintest = SEEN[0][1];
    for w in SEEN.windows(2) {
        let ([x0, a], [x1, b]) = (w[0], w[1]);
        if sun_deg > x0 {
            faintest = a + (b - a) * ((sun_deg - x0) / (x1 - x0)).min(1.0);
        }
    }
    faintest - 1.3 * moonlight
}

impl AirLight {
    /// The light where only `sunlight` of the sun gets past the clouds. The
    /// blue from the sky goes with it; the cloud's own grey takes its place.
    pub fn under_cloud(&self, sunlight: f32) -> Self {
        let lost = 1.0 - sunlight.clamp(0.0, 1.0);
        let grey = luminance(self.sky_ambient);
        let from_cloud = 0.10 * lost * luminance(self.sun);
        Self {
            sun: self.sun.map(|c| c * (1.0 - lost)),
            sky_ambient: self
                .sky_ambient
                .map(|c| (c + (grey - c) * 0.7 * lost) * (1.0 - 0.35 * lost) + from_cloud),
            ground_ambient: self.ground_ambient.map(|c| c * (1.0 - 0.6 * lost)),
            ..*self
        }
    }

    /// This light during an eclipse.
    pub fn eclipsed(&self, seen: &Eclipse, shadow: Option<ShadowNear>) -> Self {
        // From full daylight, too, the shadow is seen when it is near.
        let near = |s: &ShadowNear| {
            let [x, z] = s.middle_rel_m;
            seen.covered > 0.0 || x.hypot(z) - s.penumbra_radius_m < SEEN_FROM_M
        };
        let Some(shadow) = shadow.filter(near) else {
            return *self;
        };
        // The eye makes up for much of the loss until the very end.
        let open = (1.0 - seen.covered).max(0.0).powf(EYE);
        let left = TOTALITY_LEFT + (1.0 - TOTALITY_LEFT) * open;
        // The corona fades in with the last hundredths of the sun.
        let corona = (1.0 - (1.0 - seen.covered) / 0.03).clamp(0.0, 1.0);
        // The warm light of the morning turns to silver (as in atmosphere.frag).
        let lost = 1.0 - open;
        let cold = 0.5 * crate::canopy::smoothstep(0.0, 0.12, lost) + 0.5 * lost;
        let silver = |c: Rgb| -> Rgb {
            let grey = luminance(c);
            std::array::from_fn(|i| c[i] + (grey * THIN_SUN[i] - c[i]) * cold)
        };
        let dim = |c: Rgb, by: f32| silver(c).map(|v| v * by);
        let glow = |c: Rgb, share: f32| -> Rgb {
            let c = silver(c);
            std::array::from_fn(|i| c[i] * left + SHADOW_EDGE_GLOW[i] * share * corona)
        };
        let key = dim(self.sun, open);
        Self {
            sun: std::array::from_fn(|i| key[i] + CORONA_KEY[i] * corona),
            disc: dim(self.disc, open),
            high_sun: dim(self.high_sun, open),
            sky_ambient: glow(self.sky_ambient, 0.22),
            ground_ambient: glow(self.ground_ambient, 0.16),
            horizon: glow(self.horizon, 0.8),
            // The moon turns its dark side to us.
            moon: [0.0; 3],
            // No star shows before the corona does.
            faintest_star: if corona > 0.0 {
                (self.faintest_star).max(-5.0 + (TOTALITY_FAINTEST + 5.0) * corona)
            } else {
                self.faintest_star
            },
            night: self.night.max(0.8 * corona),
            // The shadow runs towards the sun, so whoever is still ahead of it
            // sees the moon behind the sun on its way: higher in the sky.
            eclipse: [
                -seen.moon_off[0],
                seen.moon_off[1],
                (1.0 - left).max(1e-4),
                corona,
            ],
            shadow: [
                shadow.middle_rel_m[0],
                shadow.middle_rel_m[1],
                shadow.umbra_radius_m,
                1.0 / (shadow.penumbra_radius_m - shadow.umbra_radius_m).max(1.0),
            ],
            open_day: [self.sun, self.sky_ambient, self.ground_ambient],
            ..*self
        }
    }

    /// The same light in the thick air under a closed ceiling at `top_m`,
    /// which lets `left` of the daylight through. `lit` is 0 for a camera
    /// below it and 1 above, where the mist shines like the clouds.
    pub fn with_murk(&self, per_m: f32, top_m: f32, left: f32, lit: f32) -> Self {
        let grey = left * (0.14 * luminance(self.sun) + 0.72 * luminance(self.sky_ambient));
        let bright = 0.36 * luminance(self.sun) + 0.62 * luminance(self.sky_ambient);
        let v = grey + (bright - grey) * lit;
        Self {
            murk: [0.87 * v, 0.99 * v, 1.13 * v, per_m],
            murk_top_m: top_m,
            under_murk: 1.0 - lit,
            ..*self
        }
    }

    /// What to multiply displayed colours by that were chosen for daylight,
    /// such as those of smoke: 1 by day.
    pub fn smoke_tint(&self) -> Rgb {
        std::array::from_fn(|i| {
            let light = 0.5 * self.sun[i] + self.sky_ambient[i];
            let shown = (light / 0.42).clamp(0.0, 1.0).powf(0.62);
            1.0 + (shown - 1.0) * self.night
        })
    }

    /// Colour of thin cloud in this light, as displayed.
    pub fn cloud_tint(&self) -> Rgb {
        std::array::from_fn(|i| {
            linear_to_srgb((0.55 * self.sun[i] + 0.65 * self.sky_ambient[i]).clamp(0.0, 1.0))
        })
    }

    /// Brightness of the Milky Way, as displayed: only once the faint stars
    /// are out.
    pub fn milky_way(&self) -> f32 {
        0.24 * ((self.faintest_star - 4.6) / 2.0).clamp(0.0, 1.0)
    }
}

pub(crate) fn luminance(c: Rgb) -> f32 {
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
            for (sum, radiance) in sum.iter_mut().zip(px.radiance) {
                *sum += radiance * ring * width;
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
        for (sum, haze) in sum.iter_mut().zip(px.haze) {
            *sum += haze * sky_model::azimuth_share(z, SIZE.azimuth);
        }
    }
    sum
}

/// Sun movement between two sky tables, in radians. At real speed the sun
/// takes at least two minutes to cross it.
const SUN_STEP_RAD: f32 = 0.5 * PI / 180.0;
/// Threads that fill a table while the player waits for it.
const LOADING_THREADS: usize = 4;

#[derive(Debug)]
struct SunTable {
    texels: Vec<SkyTexel>,
    /// Natural logarithm of the exposure, which blends evenly.
    ln_exposure: f32,
}

impl SunTable {
    fn new(model: &SkyModel, mu_sun: f32, reference_daylight: f32, threads: usize) -> Self {
        Self {
            texels: model.table(SIZE, mu_sun, threads),
            ln_exposure: exposure(daylight(model, mu_sun), reference_daylight).ln(),
        }
    }
}

/// The two tables either side of the sun. `t` is the share of the second.
struct Blend<'a> {
    /// Sun height that the keys count from.
    origin_rad: f32,
    keys: [i32; 2],
    tables: [&'a SunTable; 2],
    t: f32,
}

/// Sky tables along the sun's path: the first at exactly the height the sun
/// had then, the others whole steps above or below, filled on a worker
/// thread before the sun gets there.
#[derive(Debug, Default)]
struct SunTables {
    /// Sun height of table 0.
    origin_rad: f32,
    held: Vec<(i32, SunTable)>,
    job: Option<(i32, Job<SunTable>)>,
}

impl SunTables {
    fn holds(&self, key: i32) -> bool {
        self.held.iter().any(|(k, _)| *k == key)
    }

    /// Makes ready for the sun at `mu_sun`. Fills a table on this thread
    /// only when none is near. With `wait`, both neighbours are finished.
    fn follow(&mut self, model: &Arc<SkyModel>, reference_daylight: f32, mu_sun: f32, wait: bool) {
        let height = mu_sun.asin();
        let at = (height - self.origin_rad) / SUN_STEP_RAD;
        let low = at.floor() as i32;
        if !(self.holds(low) || self.holds(low + 1)) {
            let started = std::time::Instant::now();
            let table = SunTable::new(model, mu_sun, reference_daylight, LOADING_THREADS);
            *self = Self {
                origin_rad: height,
                held: vec![(0, table)],
                job: None,
            };
            tracing::info!("sky table filled in {} ms", started.elapsed().as_millis());
            return;
        }
        // A sun that stands still needs only its own table.
        if at == 0.0 {
            return;
        }
        let part = at - low as f32;
        let nearly = match part {
            p if p > 0.6 => low + 2,
            p if p < 0.4 => low - 1,
            _ => low,
        };
        loop {
            if let Some((key, job)) = &self.job {
                match job.poll(wait) {
                    Progress::Running => return,
                    Progress::Done(table) => {
                        self.held.retain(|(k, _)| (low - 1..=low + 2).contains(k));
                        self.held.push((*key, table));
                    }
                    Progress::Failed => {}
                }
                self.job = None;
            }
            let Some(key) = [low, low + 1, nearly].into_iter().find(|k| !self.holds(*k)) else {
                return;
            };
            let model = model.clone();
            let mu = (self.origin_rad + key as f32 * SUN_STEP_RAD)
                .clamp(-PI / 2.0, PI / 2.0)
                .sin();
            self.job = Some((
                key,
                Job::start(move || SunTable::new(&model, mu, reference_daylight, 1)),
            ));
            if !wait {
                return;
            }
        }
    }

    /// What to show for the sun at `mu_sun`; the nearer table alone while the
    /// other is not ready.
    fn blend(&self, mu_sun: f32) -> Option<Blend<'_>> {
        let at = (mu_sun.asin() - self.origin_rad) / SUN_STEP_RAD;
        let low = at.floor() as i32;
        let get = |key: i32| self.held.iter().find(|(k, _)| *k == key).map(|(_, t)| t);
        let (a, b, keys, t) = match (get(low), get(low + 1)) {
            (Some(a), Some(b)) => (a, b, [low, low + 1], at - low as f32),
            (Some(a), None) => (a, a, [low; 2], 0.0),
            (None, Some(b)) => (b, b, [low + 1; 2], 0.0),
            (None, None) => return None,
        };
        Some(Blend {
            origin_rad: self.origin_rad,
            keys,
            tables: [a, b],
            t,
        })
    }
}

/// What the texture holds, and the light measured from it.
#[derive(Debug, Clone, Copy)]
struct Uploaded {
    altitude_m: f32,
    origin_rad: f32,
    keys: [i32; 2],
    t: f32,
    exposure: f32,
    /// Moonlight in the air, from 0 to 1.
    moonlight: f32,
    /// Light on level ground from the sky, and the mean haze at the horizon,
    /// before exposure.
    irradiance: Rgb,
    horizon: Rgb,
}

impl Uploaded {
    /// Five metres, or a hundredth of a sun step, change the sky by less
    /// than one display level.
    fn serves(&self, altitude_m: f32, moonlight: f32, blend: &Blend<'_>) -> bool {
        (self.altitude_m - altitude_m).abs() <= 5.0
            // After a jump of the sun the same keys mean another sky.
            && self.origin_rad == blend.origin_rad
            && self.keys == blend.keys
            && (self.t - blend.t).abs() <= 0.01
            && (self.moonlight - moonlight).abs() <= 0.01
    }
}

/// The solved sky and its texture.
#[derive(Debug)]
pub struct AirState {
    texture: Texture2d,
    model: Option<(Air, Arc<SkyModel>)>,
    reference_daylight: f32,
    tables: SunTables,
    uploaded: Option<Uploaded>,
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
            tables: SunTables::default(),
            uploaded: None,
            slice: Vec::new(),
        })
    }

    /// Returns `palette` with this frame's light filled in, and leaves the
    /// matching sky table bound to [`SKY_TABLE_UNIT`]. A new kind of air, or
    /// a sun that has jumped, takes a noticeable part of a second; a frame
    /// that only moves the camera, or the sun at its own pace, costs one
    /// small upload. `wait` finishes background work, for repeatable images.
    pub fn resolve(
        &mut self,
        palette: &SkyPalette,
        view: &SkyView,
        night: &NightSky,
        ground: Rgb,
        plain_y_m: f32,
        wait: bool,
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
            self.model = Some((air, Arc::new(model)));
            self.tables = SunTables::default();
            self.uploaded = None;
            tracing::info!("sky model solved in {} ms", started.elapsed().as_millis());
        }
        let Some((_, model)) = &self.model else {
            return Ok(*palette);
        };
        let mu_sun = view.sun_dir[1].clamp(-1.0, 1.0);
        self.tables
            .follow(model, self.reference_daylight, mu_sun, wait);
        let Some(blend) = self.tables.blend(mu_sun) else {
            return Ok(*palette);
        };

        let altitude = view.camera_altitude_m.clamp(0.0, sky_model::TABLE_TOP_M);
        let dark = darkness(mu_sun);
        let mu_moon = night.moon_dir.y as f32;
        let share = moon_share(night.moon_lit);
        // It lights the air from soon after it rises.
        let moonlight = dark * share * (mu_moon * 5.0 + 0.1).clamp(0.0, 1.0);
        let night_glow: Rgb = std::array::from_fn(|i| NIGHT_GLOW[i] + MOONLIT_GLOW[i] * moonlight);
        let up_to_date = self
            .uploaded
            .filter(|u| u.serves(altitude, moonlight, &blend));
        let sky = match up_to_date {
            Some(u) => u,
            None => {
                let [a, b] = blend.tables;
                let weights = [(&a.texels[..], 1.0 - blend.t), (&b.texels[..], blend.t)];
                sky_model::blend_slice(SIZE, weights, altitude, &mut self.slice);
                let exposure = (a.ln_exposure + (b.ln_exposure - a.ln_exposure) * blend.t).exp();
                self.texture.update_sub_image(
                    0,
                    0,
                    SIZE.azimuth as u32 * 2,
                    SIZE.elevation as u32,
                    &encode_slice(&self.slice, exposure, night_glow),
                )?;
                Uploaded {
                    altitude_m: altitude,
                    origin_rad: blend.origin_rad,
                    keys: blend.keys,
                    t: blend.t,
                    exposure,
                    moonlight,
                    irradiance: sky_irradiance(&self.slice, sky_model::horizon_mu(altitude)),
                    horizon: horizon_mean(&self.slice),
                }
            }
        };
        self.uploaded = Some(sky);
        self.texture.bind(SKY_TABLE_UNIT)?;

        let k = sky.exposure;
        let lit = |c: Rgb| c.map(|v| v * k);
        // The ground's daylight, not that of a jet far above it.
        let ground_m = altitude.min(4_000.0);
        let moon_is_key = dark > 0.0;
        let key = |h_m: f32| -> Rgb {
            if moon_is_key {
                let through = model.sun_transmittance(h_m, mu_moon);
                std::array::from_fn(|i| MOONLIGHT[i] * through[i] * share * dark)
            } else {
                lit(model.sun_transmittance(h_m, mu_sun))
            }
        };
        let sun = key(ground_m);
        let glow =
            |c: Rgb, gain: f32| -> Rgb { std::array::from_fn(|i| c[i] * k * gain + night_glow[i]) };
        let mut sky_ambient = glow(sky.irradiance, SKY_GAIN);
        for (c, star) in sky_ambient.iter_mut().zip(STARLIGHT) {
            *c += star * dark;
        }
        let up = if moon_is_key { mu_moon } else { mu_sun }.max(0.0);
        let [sx, _, sz] = view.sun_dir;
        let flat = sx.hypot(sz).max(1e-6);
        // By day the moon is a little brighter than the sky.
        let night_face = ((0.05 - mu_sun) / 0.20).clamp(0.0, 1.0);
        let moon_level = 0.15 + 0.80 * night_face;
        let thin = |scale: f32| (-view.camera_altitude_m / scale).exp();
        let light = AirLight {
            sun,
            disc: if moon_is_key {
                [0.0; 3]
            } else {
                lit(model.sun_transmittance(altitude, mu_sun))
            },
            high_sun: key(HIGH_CLOUD_M),
            sky_ambient,
            ground_ambient: std::array::from_fn(|i| ground[i] * (sun[i] * up + sky_ambient[i])),
            horizon: roll_off(glow(sky.horizon, PI * SKY_GAIN)),
            rayleigh_per_m: RAYLEIGH_PER_M.map(|b| b * thin(RAYLEIGH_SCALE_HEIGHT_M)),
            haze_per_m: palette.haze_density_per_m * thin(palette.haze_scale_height_m),
            inv_scale_height: [
                1.0 / RAYLEIGH_SCALE_HEIGHT_M,
                1.0 / palette.haze_scale_height_m,
            ],
            horizon_y: plain_horizon_y(view.camera_altitude_m - plain_y_m),
            key_dir: if moon_is_key {
                night.moon_dir.as_vec3().to_array()
            } else {
                view.sun_dir
            },
            sun_flat: [sx / flat, sz / flat],
            moon: model
                .sun_transmittance(altitude, mu_moon)
                .map(|t| t * moon_level),
            faintest_star: faintest_star(mu_sun, moonlight),
            night: dark,
            murk: [0.0; 4],
            murk_top_m: 0.0,
            under_murk: 0.0,
            lamp: crate::lamp::Beam::default(),
            near: crate::near_lamps::NearLamps::default(),
            eclipse: [0.0; 4],
            shadow: [0.0; 4],
            open_day: [[0.0; 3]; 3],
        };
        let light = light.eclipsed(&night.eclipse, night.shadow);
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
fn encode_slice(slice: &[SkyTexel], exposure: f32, night_glow: Rgb) -> Vec<u8> {
    let gain = exposure * PI * SKY_GAIN;
    let mut out = Vec::with_capacity(slice.len() * 16);
    let mut put = |c: &Rgb| {
        let lit = std::array::from_fn(|i| c[i] * gain + night_glow[i]);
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
    fn an_eclipse_darkens_by_steps_and_leaves_a_glow() {
        let day = AirLight {
            sun: [1.0; 3],
            disc: [1.0; 3],
            sky_ambient: [0.2, 0.3, 0.5],
            horizon: [0.5; 3],
            ..AirLight::default()
        };
        let from = |covered: f32, middle_m: f32| {
            let seen = Eclipse {
                covered,
                ..Eclipse::default()
            };
            day.eclipsed(
                &seen,
                Some(ShadowNear {
                    middle_rel_m: [-middle_m, 0.0],
                    umbra_radius_m: 6_000.0,
                    penumbra_radius_m: 20_000.0,
                }),
            )
        };
        let at = |covered| from(covered, 9_000.0);
        assert_eq!(from(0.0, 200_000.0), day, "far away");
        // Near, it lies on the land, but the light on the jet is that of the day.
        let near = from(0.0, 40_000.0);
        assert!(near.eclipse[2] > 0.0 && near.eclipse[2] < 1e-3);
        assert_eq!(
            AirLight {
                eclipse: day.eclipse,
                shadow: day.shadow,
                open_day: day.open_day,
                ..near
            },
            day
        );
        let (half, total) = (at(0.5), at(1.0));
        assert!(half.sun[0] < 1.0 && half.sun[0] > 0.5);
        assert_eq!(half.eclipse[3], 0.0, "no corona beside the sun");
        assert!(half.sun[2] > half.sun[0], "silver, not gold");
        assert!(luminance(total.sun) < 0.1, "only the corona is left");
        assert_eq!(total.open_day[0], day.sun, "the land has its own shadow");
        assert!(luminance(total.horizon) > luminance(total.sky_ambient));
        assert!(total.faintest_star > 1.0 && total.eclipse[3] == 1.0);
    }

    #[test]
    fn a_cloud_takes_the_sun_and_the_blue() {
        let day = AirLight {
            sun: [1.0, 0.95, 0.9],
            sky_ambient: [0.1, 0.2, 0.4],
            ground_ambient: [0.1; 3],
            ..AirLight::default()
        };
        assert_eq!(day.under_cloud(1.0), day);
        let dull = day.under_cloud(0.1);
        assert!(dull.sun[0] < 0.11);
        let blueness = |c: Rgb| c[2] / c[0];
        assert!(blueness(dull.sky_ambient) < 0.6 * blueness(day.sky_ambient));
        assert!(luminance(dull.sky_ambient) > 0.5 * luminance(day.sky_ambient));
    }

    #[test]
    fn the_moon_takes_over_where_no_sun_is_left() {
        let sin = |deg: f32| deg.to_radians().sin();
        assert_eq!(darkness(sin(-5.9)), 0.0);
        assert_eq!(darkness(sin(-11.1)), 1.0);
        // Even at the top of the sky table the sun has set by then.
        let model = SkyModel::new(Air {
            haze_scattering_per_m: 2.0e-5,
            haze_absorption_per_m: 2.0e-6,
            haze_scale_height_m: 2_000.0,
            ground_albedo: [0.2; 3],
        });
        assert_eq!(model.sun_transmittance(16_000.0, sin(-6.0)), [0.0; 3]);
        assert!(moon_share(0.5) > 0.1 && moon_share(0.5) < 0.5);
    }

    #[test]
    fn smoke_does_not_glow_at_night() {
        let dusk = AirLight::default();
        assert_eq!(dusk.smoke_tint(), [1.0; 3]);
        let night = AirLight { night: 1.0, ..dusk };
        let moonlit = AirLight {
            sun: MOONLIGHT,
            ..night
        };
        for c in 0..3 {
            assert!(night.smoke_tint()[c] < 0.2);
            assert!((0.25..0.7).contains(&moonlit.smoke_tint()[c]));
        }
    }

    #[test]
    fn stars_come_out_evenly() {
        let at = |deg: f32| faintest_star(deg.to_radians().sin(), 0.0);
        assert!(at(5.0) < -4.0 && at(-20.0) > 6.5);
        for i in 0..400 {
            let deg = -20.0 + 0.05 * i as f32;
            let fewer = at(deg) - at(deg + 0.05);
            assert!((-1e-4..0.07).contains(&fewer), "{deg}: {fewer}");
        }
        // A full moon drowns the faint ones, and the Milky Way.
        let light = |moon| AirLight {
            faintest_star: faintest_star(-0.5, moon),
            ..AirLight::default()
        };
        assert!(light(1.0).milky_way() < 0.6 * light(0.0).milky_way());
    }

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

    #[test]
    fn a_jump_of_the_sun_needs_a_new_upload() {
        let model = Arc::new(SkyModel::new(Air::CLEAN));
        let mut tables = SunTables::default();
        tables.follow(&model, 1.0, 0.8, true);
        let noon = tables.blend(0.8).expect("a table");
        let shown = Uploaded {
            altitude_m: 0.0,
            origin_rad: noon.origin_rad,
            keys: noon.keys,
            t: noon.t,
            exposure: 1.0,
            moonlight: 0.0,
            irradiance: [0.0; 3],
            horizon: [0.0; 3],
        };
        assert!(shown.serves(0.0, 0.0, &noon));
        assert!(!shown.serves(0.0, 0.5, &noon));
        tables.follow(&model, 1.0, 0.0, true);
        let sunset = tables.blend(0.0).expect("a table");
        assert_eq!((shown.keys, shown.t), (sunset.keys, sunset.t));
        assert!(!shown.serves(0.0, 0.0, &sunset));
    }

    #[test]
    fn blended_tables_follow_the_sun_closely() {
        let model = Arc::new(SkyModel::new(Air::CLEAN));
        let reference = daylight(&model, 0.5);
        let mut tables = SunTables::default();
        let mu = |deg: f32| deg.to_radians().sin();
        tables.follow(&model, reference, mu(-1.0), true);
        // The first table is for exactly the sun it was asked for.
        assert_eq!(
            tables.blend(mu(-1.0)).map(|b| (b.keys, b.t)),
            Some(([0, 0], 0.0))
        );
        assert!(tables.job.is_none());
        // Down through dusk, where the light changes fastest.
        for deg in [-1.25, -1.6, -2.25] {
            tables.follow(&model, reference, mu(deg), true);
            let b = tables.blend(mu(deg)).expect("tables ready");
            assert_ne!(b.keys[0], b.keys[1], "{deg}");
            let mut got = Vec::new();
            let weights = [
                (&b.tables[0].texels[..], 1.0 - b.t),
                (&b.tables[1].texels[..], b.t),
            ];
            sky_model::blend_slice(SIZE, weights, 1_500.0, &mut got);
            let k = (b.tables[0].ln_exposure * (1.0 - b.t) + b.tables[1].ln_exposure * b.t).exp();
            let want = SunTable::new(&model, mu(deg), reference, 4);
            let mut exact = Vec::new();
            sky_model::blend_slice(
                SIZE,
                [(&want.texels[..], 1.0), (&want.texels[..], 0.0)],
                1_500.0,
                &mut exact,
            );
            let e = sky_irradiance(&got, 0.0)[1] * k;
            let x = sky_irradiance(&exact, 0.0)[1] * want.ln_exposure.exp();
            assert!((e / x - 1.0).abs() < 0.03, "{deg}: {e} {x}");
        }
        assert!(tables.held.len() <= 4);
    }
}
