//! The low clouds: camera-facing billboards drawn back to front in one
//! alpha-blended call, with a sheet for closed decks, or a ray-marched volume
//! on High. A map of them, which the terrain shader looks up along the
//! sunlight, casts their shadows on Medium and High.
//!
//! Where they are is decided by [`sortie_core::clouds`], which the simulation
//! asks too. The field repeats itself beyond its edges and drifts with the
//! wind as a whole: everything here is laid out in the field's own frame,
//! which [`CloudWeather::drift_m`] shifts against the world.

use std::sync::Arc;

use glam::{DVec2, DVec3, Mat4, Vec3};
use sortie_core::clouds::{CloudField, CloudMap, CloudSettings, EXTINCTION_PER_M, Puff, PuffKind};
use sortie_core::rng::{SplitMix64, hash2, hash2_unit};
use sortie_core::sky_effects::SkyEffects;
use sortie_core::sky_state::{SkyState, Weather};
use sortie_core::storms::Storms;
use sortie_gl::{
    Filter, Gl, GlError, Program, RenderTarget, Texture2d, TextureDesc, TextureFormat, Uniform,
    Wrap,
};
use sortie_terrain::Terrain;

use crate::air::AirLight;
use crate::atmosphere::{AtmosphereUniforms, QualityTier};
use crate::cloud_deck::CloudDeck;
use crate::cloud_light::{CloudLight, CloudLightUniforms};
use crate::cloud_quads::{CloudQuads, Look};
use crate::cloud_volume::{CloudVolume, bake_sun_map, encode_tops};
use crate::color::Srgb8;
use crate::high_clouds::{HighClouds, Sheet};
use crate::light_shafts::{LightShafts, ShaftClouds};
use crate::rain::RainPass;
use crate::scene::Scene;
use crate::sun_map::{SunMap, low_sun_fade};

const CLOUD_FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/cloud_light.frag"),
    include_str!("../../../data/shaders/cloud.frag"),
);

/// Side of one puff tile in the density atlas, in texels.
const PUFF_TILE: u32 = 128;
/// Tiles in the atlas: pictures of a kind across, kinds down.
const ATLAS: (u32, u32) = (4, 2);
/// Height above the cloud base that casts the shadow, in metres.
const SHADOW_HEIGHT_M: f64 = 150.0;

/// The day's clouds, as one frame needs them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloudWeather {
    /// How far the wind has carried the low clouds, metres in x and z.
    pub drift_m: DVec2,
    /// How far their billows have risen meanwhile, metres.
    pub churn_m: f64,
    /// Unit vector the wind blows towards, x and z.
    pub wind_dir: DVec2,
    /// Share of the sky under cirrus, 0 to 1.
    pub cirrus: f32,
    /// Share of the sky under the middle layer, 0 to 1.
    pub middle: f32,
    /// Which low clouds there are.
    pub weather: Weather,
    /// Time on the clouds' clock, by which lightning strikes, seconds.
    pub time_s: f64,
}

impl CloudWeather {
    /// The clouds of `sky`, `elapsed_s` seconds into the flight.
    pub fn new(sky: &SkyState, elapsed_s: f64) -> Self {
        let wind_dir = DVec2::from_array(sky.wind.towards());
        Self {
            drift_m: wind_dir * sky.wind.speed_mps * elapsed_s,
            churn_m: sky.weather.churn_mps() * elapsed_s,
            wind_dir,
            cirrus: sky.cirrus as f32,
            middle: sky.middle as f32,
            weather: sky.weather,
            time_s: elapsed_s,
        }
    }
}

impl Default for CloudWeather {
    fn default() -> Self {
        Self::new(&SkyState::default(), 0.0)
    }
}

/// How one frame draws the clouds.
#[derive(Debug, Clone, Copy)]
pub struct CloudFrame<'a> {
    pub scene: &'a Scene,
    pub view_proj: Mat4,
    /// Size of the picture in pixels.
    pub size: (u32, u32),
    /// Lamps in the clouds, and the jet's shadow on them.
    pub light: &'a CloudLight,
    pub effects: SkyEffects,
    /// The target drawn into, if it is not the window: its depth is that of
    /// the solid scene.
    pub opaque: Option<&'a RenderTarget>,
}

/// Share of the daylight on the lower parts of the clouds as seen from
/// `above_m` over their base. From over the deck of a storm one sees what the
/// sun shines on, from below it what it does not.
pub(crate) fn light_among(weather: Weather, above_m: f64) -> f32 {
    let t = ((above_m - 100.0) / 420.0).clamp(0.0, 1.0) as f32;
    let below = weather.light_below();
    below + (1.0 - below) * t * t * (3.0 - 2.0 * t)
}

/// `light` in the thick air under the clouds of `weather`, whose base is at
/// `base_m`, for a camera at `eye_m`. Clear weather changes nothing.
pub(crate) fn in_murk(light: &AirLight, weather: Weather, base_m: f64, eye_m: f64) -> AirLight {
    let per_m = weather.murk_per_m() as f32;
    if per_m <= 0.0 {
        return *light;
    }
    let below = weather.light_below();
    let lit = (light_among(weather, eye_m - base_m) - below) / (1.0 - below);
    let ceiling_m = base_m + 0.5 * CloudSettings::of(weather).ragged_m;
    light.with_murk(per_m, ceiling_m as f32, below, lit)
}

/// What dims the sun on the ground.
#[derive(Debug, Clone, Copy)]
pub struct GroundShade<'a> {
    /// Map of the clouds from above (red: how high they reach), repeating.
    pub clouds: &'a Texture2d,
    /// World corner of that map in x and z, 1 / its side, shadow strength.
    pub rect: [f32; 4],
    /// Way along the sunlight in x and z per metre of height, and the height
    /// that casts the shadow.
    pub ray: [f32; 3],
    /// Depth of the cloud layer, metres.
    pub depth_m: f32,
    /// High only: sunlight past the mountains, see [`SunMap::current`].
    pub mountains: Option<(&'a Texture2d, [f32; 4])>,
}

/// Lattice value noise in `[0, 1]`, smoothly interpolated.
fn value_noise(x: f64, y: f64, seed: u64) -> f64 {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let h = |i: f64, j: f64| f64::from(hash2_unit(seed, i as i64, j as i64));
    let s = |t: f64| t * t * (3.0 - 2.0 * t);
    let (sx, sy) = (s(fx), s(fy));
    let a = h(x0, y0) + (h(x0 + 1.0, y0) - h(x0, y0)) * sx;
    let b = h(x0, y0 + 1.0) + (h(x0 + 1.0, y0 + 1.0) - h(x0, y0 + 1.0)) * sx;
    a + (b - a) * sy
}

/// Four-octave fractal value noise in `[0, 1]`.
fn fbm(x: f64, y: f64, seed: u64) -> f64 {
    let (mut sum, mut amp, mut freq, mut norm) = (0.0, 0.5, 1.0, 0.0);
    for octave in 0..4u64 {
        sum += value_noise(x * freq, y * freq, seed.wrapping_add(octave)) * amp;
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    sum / norm
}

/// Atlas of puff tiles (RGBA8, `tile` square each): R is density, a soft disc;
/// G and B are its gradient across and up the tile, which the shader turns
/// into billow normals. The first row holds billows with lumpy edges, the
/// second the drawn-out ice of anvils.
pub fn puff_atlas(tile: u32) -> Vec<u8> {
    let (across, down) = ATLAS;
    let side = (tile * across) as usize;
    let t = tile as usize;
    let mut out = vec![0u8; side * t * down as usize * 4];
    let mut dens = vec![0.0f64; t * t];
    for k in 0..across * down {
        let seed = 0xc1_0d00 + u64::from(k);
        let icy = k >= across;
        for j in 0..t {
            for i in 0..t {
                let u = (i as f64 + 0.5) / t as f64 * 2.0 - 1.0;
                let v = (j as f64 + 0.5) / t as f64 * 2.0 - 1.0;
                let r = (u * u + v * v).sqrt();
                let edge = 1.0 - smoothstep(0.82, 0.99, r);
                let body = 1.0 - r * r;
                let d = if icy {
                    let n = fbm(u * 1.1 + 5.0, v * 5.0 + 5.0, seed);
                    body * (0.25 + 0.75 * n)
                } else {
                    let n = fbm(u * 2.6 + 5.0, v * 2.6 + 5.0, seed);
                    body * (0.10 + 1.60 * n) - 0.08
                };
                dens[j * t + i] = d.clamp(0.0, 1.0) * edge;
            }
        }
        let (ox, oy) = ((k % across) as usize * t, (k / across) as usize * t);
        let at = |i: i64, j: i64| {
            dens[(j.clamp(0, t as i64 - 1) as usize) * t + i.clamp(0, t as i64 - 1) as usize]
        };
        // Gradient per unit of the -1..1 corner coordinate, scaled into the
        // byte range; a density step across a tenth of the puff is ~1.
        let scale = t as f64 / 2.0 / 2.0 * 0.1;
        for j in 0..t {
            for i in 0..t {
                let (ii, jj) = (i as i64, j as i64);
                let gx = (at(ii + 1, jj) - at(ii - 1, jj)) * scale;
                let gy = (at(ii, jj + 1) - at(ii, jj - 1)) * scale;
                let o = ((oy + j) * side + ox + i) * 4;
                out[o] = (dens[j * t + i] * 255.0).round() as u8;
                out[o + 1] = ((gx.clamp(-1.0, 1.0) * 0.5 + 0.5) * 255.0).round() as u8;
                out[o + 2] = ((gy.clamp(-1.0, 1.0) * 0.5 + 0.5) * 255.0).round() as u8;
                out[o + 3] = 255;
            }
        }
    }
    out
}

pub(crate) fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Whether `tier` draws this puff: only the first of each cloud where every
/// pixel counts, and the rolls of a deck as one sheet.
fn is_drawn(p: &Puff, tier: QualityTier) -> bool {
    // Towers are few, and full of holes with too few puffs.
    let share = match (tier, p.of >= 14) {
        (QualityTier::Potato, false) => 0.42,
        (QualityTier::Potato, true) => 0.60,
        (QualityTier::Medium, false) => 0.67,
        (QualityTier::Medium, true) => 0.95,
        (QualityTier::High, _) => 1.0,
    };
    p.kind != PuffKind::Roll && f32::from(p.rank) < f32::from(p.of) * share
}

/// Half-width of a billboard over its puff's radius. Fewer puffs have to be
/// wider to close the gaps between them.
fn puff_width(tier: QualityTier) -> f32 {
    match tier {
        QualityTier::Potato => 2.0,
        _ => 1.7,
    }
}

/// Height above the base at which a puff is drawn. Those of low clouds sit
/// closer to it than they are, so that a cluster closes up into one
/// flat-bottomed mound.
fn drawn_rise_m(rise_m: f64) -> f64 {
    0.55 * rise_m + 0.45 * (rise_m - 1100.0).max(0.0)
}

/// Farthest drawn puff on `tier`, in metres; haze hides the cut-off.
fn max_distance_m(tier: QualityTier, weather: Weather) -> f32 {
    let clear = match tier {
        QualityTier::Potato => 32_000.0,
        QualityTier::Medium => 45_000.0,
        QualityTier::High => 60_000.0,
    };
    // Thick air hides them sooner, and there are more of them.
    match weather {
        Weather::Storm => 0.75 * clear,
        _ => clear,
    }
}

/// GPU cloud layer for one map.
#[derive(Debug)]
pub struct CloudLayer {
    tier: QualityTier,
    /// Corner, side and highest point of the map underneath, metres.
    ground: (DVec2, f64, f64),
    /// Height of the plain round the map, metres.
    plain_m: f64,
    low: LowClouds,
    ground_linear: [f32; 3],
    program: Program,
    atmo: AtmosphereUniforms,
    light: CloudLightUniforms,
    u_view_proj: Uniform,
    u_puffs: Uniform,
    u_cam_right: Uniform,
    u_cam_up: Uniform,
    u_layer_m: Uniform,
    u_near_sun: Uniform,
    u_gloom: Uniform,
    quads: CloudQuads,
    rain: RainPass,
    /// High: shafts of light under them.
    shafts: Option<LightShafts>,
    atlas: Texture2d,
    /// High: sunlight on the ground past the mountains.
    sun_map: Option<SunMap>,
    /// Its north-west corner.
    sun_map_origin_m: DVec2,
    /// Distance, puff, and its centre from the camera.
    order: Vec<(f32, u32, Vec3)>,
    /// High tier: the ray march of the low clouds.
    volume: Option<CloudVolume>,
    sheets: HighClouds,
}

/// The low clouds of one weather.
#[derive(Debug)]
struct LowClouds {
    weather: Weather,
    field: CloudField,
    /// The same clouds from above, for light and sight.
    map: CloudMap,
    /// Share of the sky that they cover.
    cover: f32,
    /// Medium: their map as a texture, for shadows.
    shadows: Option<Texture2d>,
    /// Potato and Medium: closed parts as a sheet.
    deck: Option<CloudDeck>,
}

impl LowClouds {
    fn new(
        gl: &Gl,
        weather: Weather,
        (corner, side, highest_m): (DVec2, f64, f64),
        tier: QualityTier,
    ) -> Result<Self, GlError> {
        let start = std::time::Instant::now();
        let settings = CloudSettings::of(weather);
        let field = CloudField::generate(corner, side, highest_m, &settings);
        let map = CloudMap::new(&field, CloudMap::SIZE);
        let shadows = if tier == QualityTier::Medium {
            Some(gl.create_texture_2d(&TextureDesc {
                width: map.size as u32,
                height: map.size as u32,
                format: TextureFormat::R8,
                filter: Filter::Linear,
                wrap: Wrap::Repeat,
                anisotropy: 1.0,
                data: Some(&encode_tops(&map).collect::<Vec<u8>>()),
            })?)
        } else {
            None
        };
        let deck = match tier {
            QualityTier::High => None,
            _ => CloudDeck::new(gl, &field, tier)?,
        };
        tracing::info!(
            "clouds: {}, {} puffs, base {:.0} m, tops {:.0} m, laid out in {} ms",
            weather.name(),
            field.puffs.len(),
            field.base_m,
            field.top_m,
            start.elapsed().as_millis()
        );
        Ok(Self {
            weather,
            cover: cover(&map),
            field,
            map,
            shadows,
            deck,
        })
    }

    /// A place in the world as the drifting field counts.
    fn at(&self, scene: &Scene, world_m: DVec3) -> DVec3 {
        let drift = scene.clouds.drift_m;
        world_m - DVec3::new(drift.x, 0.0, drift.y)
    }
}

/// Share of a map that is under thick cloud.
fn cover(map: &CloudMap) -> f32 {
    let thick = map
        .tops_m
        .iter()
        .zip(&map.floors_m)
        .filter(|(top, floor)| *top - *floor > 400.0)
        .count();
    thick as f32 / map.tops_m.len().max(1) as f32
}

/// Share of the sunlight left at an optical depth of `tau`. Three decay rates
/// stand in for light that is thrown about; the ray march has the same.
fn light_through(tau: f64) -> f32 {
    (0.52 * (-tau).exp() + 0.30 * (-0.30 * tau).exp() + 0.18 * (-0.07 * tau).exp()) as f32
}

impl CloudLayer {
    /// Lays out the usual clouds over `terrain` and uploads the puff atlas.
    pub fn new(gl: &Gl, terrain: &Terrain, tier: QualityTier) -> Result<Self, GlError> {
        let ground = (
            terrain.origin_m(),
            terrain.extent_m(),
            terrain.clouds_over_m(),
        );
        let low = LowClouds::new(gl, Weather::default(), ground, tier)?;
        let program = CloudQuads::program(gl, "clouds", CLOUD_FRAG)?;
        let atlas_bytes = puff_atlas(PUFF_TILE);
        let atlas = gl.create_texture_2d(&TextureDesc {
            width: PUFF_TILE * ATLAS.0,
            height: PUFF_TILE * ATLAS.1,
            format: TextureFormat::Rgba8,
            filter: Filter::Trilinear,
            wrap: Wrap::Clamp,
            anisotropy: 1.0,
            data: Some(&atlas_bytes),
        })?;
        let volume = match tier {
            QualityTier::High => Some(CloudVolume::new(gl, &low.field)?),
            _ => None,
        };
        let dp = terrain.desc.palette.distant_plain;
        // Its texels are centred on the height samples.
        let sun_map = (tier == QualityTier::High).then(|| {
            let hf = terrain.heightfield.clone();
            let (size, extent) = (hf.size(), hf.extent_m() + hf.spacing_m());
            SunMap::new(size, extent, Arc::new(move |sun, _| bake_sun_map(&hf, sun)))
        });
        let hf = &terrain.heightfield;
        let sun_map_origin_m = hf.origin_m() - DVec2::splat(hf.spacing_m() * 0.5);
        Ok(Self {
            ground_linear: Srgb8::new(dp[0], dp[1], dp[2]).to_linear(),
            atmo: AtmosphereUniforms::new(&program),
            light: CloudLightUniforms::new(&program),
            u_view_proj: program.uniform("u_view_proj"),
            u_puffs: program.uniform("u_puffs"),
            u_cam_right: program.uniform("u_cam_right"),
            u_cam_up: program.uniform("u_cam_up"),
            u_layer_m: program.uniform("u_layer_m"),
            u_near_sun: program.uniform("u_near_sun"),
            u_gloom: program.uniform("u_gloom"),
            program,
            quads: CloudQuads::new(gl)?,
            rain: RainPass::new(gl)?,
            shafts: match tier {
                QualityTier::High => Some(LightShafts::new(gl)?),
                _ => None,
            },
            atlas,
            sun_map,
            sun_map_origin_m,
            sheets: HighClouds::new(gl, tier, low.field.top_m)?,
            order: Vec::new(),
            volume,
            tier,
            ground,
            plain_m: terrain.desc.base_level_m,
            low,
        })
    }

    /// Lays out the clouds of another weather, if that has changed.
    fn follow_weather(&mut self, gl: &Gl, weather: Weather) -> Result<(), GlError> {
        if weather == self.low.weather {
            return Ok(());
        }
        self.low = LowClouds::new(gl, weather, self.ground, self.tier)?;
        if let Some(v) = &mut self.volume {
            v.replace(gl, &self.low.field)?;
        }
        self.sheets.lie_over(self.low.field.top_m);
        Ok(())
    }

    /// Lowest base of the clouds of `weather` over this map, metres MSL.
    pub fn base_m(&self, weather: Weather) -> f64 {
        let s = CloudSettings::of(weather);
        s.base_over(self.ground.2)
    }

    /// Share of the daylight that reaches open ground, apart from the
    /// shadows of the clouds. Potato has no such shadows: there it all gets
    /// darker by their share of the sky instead.
    pub fn light_on_ground(&self) -> f32 {
        let below = self.low.weather.light_below();
        match self.tier {
            QualityTier::Potato => below * (1.0 - 0.6 * self.low.cover),
            _ => below,
        }
    }

    /// Share of the sunlight that reaches a place `rel_m` from the camera
    /// through the low clouds.
    pub fn sunlight(&self, scene: &Scene, rel_m: Vec3) -> f32 {
        let map = &self.low.map;
        let from = self.low.at(scene, scene.camera_pos_m + rel_m.as_dvec3());
        let [_, up, _] = scene.view.sun_dir;
        let sun = Vec3::from_array(scene.view.sun_dir).as_dvec3();
        let to_top = (map.top_m - from.y) / f64::from(up.max(0.05));
        let tau = map.depth_between(from, from + sun * to_top.clamp(0.0, 30_000.0), 60.0);
        1.0 + (light_through(tau) - 1.0) * low_sun_fade(up)
    }

    /// How much of a place `rel_m` from the camera shows through the low
    /// clouds, 0 to 1. For what is drawn after them.
    pub fn sight(&self, scene: &Scene, rel_m: Vec3) -> f32 {
        let eye = self.low.at(scene, scene.camera_pos_m);
        let tau = self.low.map.depth_between(eye, eye + rel_m.as_dvec3(), 6.0);
        // What the eye cannot make out any more is gone.
        if tau >= 6.0 { 0.0 } else { (-tau).exp() as f32 }
    }

    /// The thunderclouds of the day, in the drifting frame of the clouds.
    pub fn storms(&self) -> &Storms {
        &self.low.map.storms
    }

    /// Height of the plain round the map, metres.
    pub fn plain_m(&self) -> f64 {
        self.plain_m
    }

    /// How hard it rains round the camera, 0 to 1.
    pub fn rain(&self, scene: &Scene) -> f64 {
        self.storms()
            .rain_at(self.low.at(scene, scene.camera_pos_m))
    }

    /// How wet a canopy gets where the camera is, 0 to 1: from rain, and less
    /// from the drops of a cloud.
    pub fn wetness(&self, scene: &Scene) -> f32 {
        self.rain(scene).max(0.45 * self.round_camera(scene)) as f32
    }

    /// Thickness of the cloud round the camera, 0 to 1.
    fn round_camera(&self, scene: &Scene) -> f64 {
        self.low.map.density(self.low.at(scene, scene.camera_pos_m))
    }

    /// Follows the weather, and on High keeps the map of sunlight past the
    /// mountains up to date with the sun. `wait` finishes background work first, for repeatable
    /// images.
    pub fn prepare(&mut self, gl: &Gl, scene: &Scene, wait: bool) -> Result<(), GlError> {
        self.follow_weather(gl, scene.clouds.weather)?;
        let Some(map) = &mut self.sun_map else {
            return Ok(());
        };
        let sun = Vec3::from_array(scene.view.sun_dir);
        map.update(gl, sun, self.sun_map_origin_m, wait)
    }

    /// What dims the sun on the ground in `scene`: nothing on Potato.
    pub fn shade(&self, scene: &Scene) -> Option<GroundShade<'_>> {
        let (clouds, mountains, strength) = match (&self.volume, &self.sun_map) {
            (Some(v), Some(map)) => (v.tops(), Some(map.current()?), 0.72),
            _ => (self.low.shadows.as_ref()?, None, 0.60),
        };
        let (origin, side) = self.low.field.tile_m();
        // Whole copies of the field make no difference; near the world's
        // origin single precision is at its best.
        let drift = scene.clouds.drift_m;
        let corner = origin + drift - (drift / side).round() * side;
        let [sx, sy, sz] = scene.view.sun_dir;
        // Lower suns cast no cloud shadows (`low_sun_fade`).
        let up = sy.max(0.05);
        Some(GroundShade {
            clouds,
            rect: [
                corner.x as f32,
                corner.y as f32,
                (1.0 / side) as f32,
                strength * low_sun_fade(sy),
            ],
            ray: [
                sx / up,
                sz / up,
                (self.low.field.base_m + SHADOW_HEIGHT_M) as f32,
            ],
            depth_m: (self.low.field.top_m - self.low.field.base_m) as f32,
            mountains,
        })
    }

    /// Draws every cloud layer, the farthest from the camera's height first.
    /// Call after the sky.
    pub fn draw(&mut self, gl: &Gl, frame: &CloudFrame<'_>) -> Result<(), GlError> {
        let (scene, view_proj) = (frame.scene, frame.view_proj);
        let away = |height_m: f64| (height_m - scene.camera_pos_m.y).abs();
        let low = away(0.5 * (self.low.field.base_m + self.low.field.top_m));
        let mut sheets = [Sheet::Middle, Sheet::Cirrus].map(|s| (away(self.sheets.height_m(s)), s));
        sheets.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, s) in sheets.iter().filter(|(d, _)| *d >= low) {
            self.sheets
                .draw(gl, scene, view_proj, self.ground_linear, *s)?;
        }
        // Rain and shafts of light lie under the clouds.
        let under = scene.camera_pos_m.y < self.low.field.base_m;
        if !under {
            self.draw_beneath(gl, frame)?;
        }
        self.draw_low(gl, frame)?;
        if under {
            self.draw_beneath(gl, frame)?;
        }
        for (_, s) in sheets.iter().filter(|(d, _)| *d < low) {
            self.sheets
                .draw(gl, scene, view_proj, self.ground_linear, *s)?;
        }
        Ok(())
    }

    /// What the low clouds do to the air beneath them.
    fn draw_beneath(&mut self, gl: &Gl, frame: &CloudFrame<'_>) -> Result<(), GlError> {
        let scene = frame.scene;
        if frame.effects.rain {
            self.rain.draw(
                gl,
                &mut self.quads,
                scene,
                &self.low.map.storms,
                (self.low.at(scene, scene.camera_pos_m), self.plain_m),
                (frame.view_proj, self.ground_linear),
            )?;
        }
        if frame.effects.shafts
            && let (Some(shafts), Some(volume), Some(opaque)) =
                (&mut self.shafts, &self.volume, frame.opaque)
        {
            let clouds = ShaftClouds {
                tops: volume.tops(),
                map: self.low.field.tile_m(),
                base_m: self.low.field.base_m,
                cover: self.low.cover,
            };
            shafts.draw(gl, scene, clouds, opaque, self.ground_linear, frame.size)?;
        }
        Ok(())
    }

    /// The low clouds: a ray-marched volume on High, otherwise the deck and
    /// the visible puffs back to front. Then the cloud round the camera.
    fn draw_low(&mut self, gl: &Gl, frame: &CloudFrame<'_>) -> Result<(), GlError> {
        let scene = frame.scene;
        let round = self.round_camera(scene);
        let layer_m = [self.low.field.base_m as f32, self.low.field.top_m as f32];
        if let Some(volume) = &mut self.volume {
            volume.draw(gl, frame, self.ground_linear, layer_m)?;
        } else {
            // Seen from below, the deck hides the towers that stand on it.
            let under = scene.camera_pos_m.y < self.low.field.base_m;
            if !under && let Some(deck) = &self.low.deck {
                deck.draw(gl, frame, self.ground_linear)?;
            }
            self.add_puffs(scene);
            if under {
                self.flush(gl, frame, layer_m)?;
            }
            if under && let Some(deck) = &self.low.deck {
                deck.draw(gl, frame, self.ground_linear)?;
            }
            self.add_veils(scene, round);
        }
        self.add_wisps(scene, round);
        self.flush(gl, frame, layer_m)
    }

    /// The visible puffs, the farthest first.
    fn add_puffs(&mut self, scene: &Scene) {
        let cam = self.low.at(scene, scene.camera_pos_m);
        let fwd = Vec3::from_array(scene.view.camera.forward);
        let tier = self.tier;
        let max_d = max_distance_m(tier, self.low.weather);

        self.order.clear();
        let cam_xz = DVec2::new(cam.x, cam.z);
        let reach = DVec2::splat(f64::from(max_d) + 1500.0);
        let field = &self.low.field;
        let order = &mut self.order;
        field.for_each_in_rect(cam_xz - reach, cam_xz + reach, |i, shift| {
            let p = &field.puffs[i];
            if !is_drawn(p, tier) {
                return;
            }
            let y = field.base_m + drawn_rise_m(p.center_m.y - field.base_m);
            let at = DVec3::new(p.center_m.x + shift.x, y, p.center_m.z + shift.y);
            let rel = (at - cam).as_vec3();
            let r = p.radius_m as f32;
            let d = rel.length();
            if d > max_d + r || rel.dot(fwd) < -2.0 * r {
                return;
            }
            order.push((d, i as u32, rel));
        });
        self.order.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));

        let wide = puff_width(tier);
        for &(d, i, rel) in &self.order {
            let p = &self.low.field.puffs[i as usize];
            let (r, half_h) = (p.radius_m as f32, p.half_height_m as f32);
            // Fade out when the camera flies into a puff, and towards the
            // draw distance.
            let fade =
                smoothstep32(r * 0.6, r * 2.0, d) * (1.0 - smoothstep32(0.75 * max_d, max_d, d));
            if fade <= 0.0 {
                continue;
            }
            let (kind, strength) = match p.kind {
                PuffKind::Anvil => (1, 0.8),
                _ => (0, 1.0),
            };
            let look = Look {
                tile: [p.tile, kind],
                fade: fade * strength,
                near: false,
            };
            self.quads
                .push_facing(&scene.view.camera, rel, [r * wide, r, half_h], look);
        }
    }

    /// Whiteout: sheets of even cloud ahead of a camera inside one, each
    /// hiding what lies beyond it.
    fn add_veils(&mut self, scene: &Scene, round: f64) {
        if round <= 0.0 {
            return;
        }
        let fwd = Vec3::from_array(scene.view.camera.forward);
        let tan = (scene.view.vertical_fov_rad * 0.5).tan();
        let corner = tan * scene.view.aspect.max(1.0) * 1.6;
        let nearer = VEILS_M.into_iter().skip(1).chain([0.0]);
        for (at, nearer) in VEILS_M.into_iter().zip(nearer) {
            let through = round * EXTINCTION_PER_M * f64::from(at - nearer);
            let r = at * corner;
            let look = Look {
                tile: [0, 0],
                fade: 1.0 - (-through).exp() as f32,
                near: true,
            };
            self.quads
                .push_facing(&scene.view.camera, fwd * at, [r; 3], look);
        }
    }

    /// Shreds of cloud that rush past a camera inside one. They hang still in
    /// the air, each in its own cell of a lattice.
    fn add_wisps(&mut self, scene: &Scene, round: f64) {
        if round <= 0.02 {
            return;
        }
        let cam = self.low.at(scene, scene.camera_pos_m);
        let fwd = Vec3::from_array(scene.view.camera.forward);
        let home = (cam / WISP_CELL_M).floor().as_i64vec3();
        let mut wisps = Vec::new();
        for dz in -WISP_CELLS..=WISP_CELLS {
            for dy in -WISP_CELLS..=WISP_CELLS {
                for dx in -WISP_CELLS..=WISP_CELLS {
                    let c = home + glam::I64Vec3::new(dx, dy, dz);
                    let seed = hash2(hash2(0x315f, c.x, c.y), c.z, 0);
                    let mut rng = SplitMix64::new(seed);
                    let off = DVec3::new(rng.next_f64(), rng.next_f64(), rng.next_f64());
                    let rel = ((c.as_dvec3() + off) * WISP_CELL_M - cam).as_vec3();
                    let d = rel.length();
                    // Gone before it could cut through the jet, and faded in
                    // from afar.
                    let near = smoothstep32(12.0, 30.0, d);
                    let far = 1.0 - smoothstep32(60.0, WISP_REACH_M, d);
                    let fade = near * far * round as f32 * 0.30;
                    if fade > 0.005 && rel.dot(fwd) > 0.0 {
                        let r = rng.range_f64(7.0, 16.0) as f32;
                        wisps.push((d, rel, r, rng.below(4) as u8, fade));
                    }
                }
            }
        }
        wisps.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        for (_, rel, r, tile, fade) in wisps {
            let look = Look {
                tile: [tile, 0],
                fade,
                near: false,
            };
            self.quads
                .push_facing(&scene.view.camera, rel, [r * 1.8, r, r], look);
        }
    }

    /// Draws the quads collected so far.
    fn flush(&mut self, gl: &Gl, frame: &CloudFrame<'_>, layer_m: [f32; 2]) -> Result<(), GlError> {
        if self.quads.is_empty() {
            return Ok(());
        }
        let scene = frame.scene;
        let p = &self.program;
        p.bind();
        self.atmo
            .apply_to_land(p, &scene.view, &scene.palette, self.ground_linear);
        self.light.apply(p, frame.light);
        p.set_mat4(&self.u_view_proj, &frame.view_proj.to_cols_array());
        p.set_vec3(&self.u_cam_right, scene.view.camera.right);
        p.set_vec3(&self.u_cam_up, scene.view.camera.up);
        p.set_vec2(&self.u_layer_m, layer_m);
        let here = self.sunlight(scene, Vec3::ZERO);
        p.set_f32(&self.u_near_sun, here);
        let above_m = scene.camera_pos_m.y - f64::from(layer_m[0]);
        p.set_f32(&self.u_gloom, light_among(scene.clouds.weather, above_m));
        self.atlas.bind(0)?;
        p.set_i32(&self.u_puffs, 0);
        self.quads.draw(gl)
    }
}

/// Distances of the whiteout's sheets, the farthest first, metres.
const VEILS_M: [f32; 3] = [220.0, 90.0, 35.0];
/// Lattice that holds one wisp a cell, metres, and cells searched each way.
const WISP_CELL_M: f64 = 32.0;
const WISP_CELLS: i64 = 3;
/// Wisps show up to here, metres; within the searched cells.
const WISP_REACH_M: f32 = 95.0;

fn smoothstep32(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn potato_draws_a_few_hundred_puffs_in_any_weather() {
        for w in Weather::ALL {
            let s = CloudSettings::of(w);
            let f = CloudField::generate(DVec2::splat(-20_480.0), 40_960.0, 4440.0, &s);
            let reach = DVec2::splat(f64::from(max_distance_m(QualityTier::Potato, w)));
            let mut drawn = 0;
            f.for_each_in_rect(-reach, reach, |i, _| {
                drawn += usize::from(is_drawn(&f.puffs[i], QualityTier::Potato));
            });
            // Two triangles each, far inside the 150k budget.
            assert!(drawn < 2_500, "{w:?}: {drawn}");
        }
    }

    #[test]
    fn low_clouds_close_up_and_towers_keep_their_height() {
        assert!(drawn_rise_m(600.0) < 400.0);
        assert!(drawn_rise_m(6_500.0) > 5_900.0);
        let steps: Vec<f64> = (0..70)
            .map(|k| drawn_rise_m(f64::from(k) * 100.0))
            .collect();
        assert!(steps.is_sorted());
    }

    #[test]
    fn atlas_tiles_are_soft_discs() {
        let t = 32;
        let a = puff_atlas(t);
        let side = (t * ATLAS.0) as usize;
        for tile in 0..(ATLAS.0 * ATLAS.1) as usize {
            let across = ATLAS.0 as usize;
            let (ox, oy) = ((tile % across) * t as usize, (tile / across) * t as usize);
            let at = |i: usize, j: usize| a[((oy + j) * side + ox + i) * 4];
            // Corners are empty, the centre is dense.
            assert_eq!(at(0, 0), 0);
            assert_eq!(at(t as usize - 1, t as usize - 1), 0);
            assert!(at(t as usize / 2, t as usize / 2) > 100);
        }
    }

    #[test]
    fn wind_carries_the_clouds_along() {
        let sky = SkyState::default();
        let w = CloudWeather::new(&sky, 100.0);
        assert_eq!(CloudWeather::new(&sky, 0.0).drift_m, DVec2::ZERO);
        assert!((w.drift_m.length() - 100.0 * sky.wind.speed_mps).abs() < 1e-6);
        assert!(w.drift_m.dot(w.wind_dir) > 0.0);
    }
}
