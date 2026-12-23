//! Fair-weather cumulus: camera-facing puff billboards grouped into
//! clusters and drawn back to front in one alpha-blended call, plus a map of
//! them that the terrain shader looks up along the sunlight for cloud shadows
//! on Medium and High.
//!
//! The layer sits above the highest terrain on the map, so puffs never cut
//! into a mountain. The field repeats itself beyond its edges and drifts with
//! the wind as a whole: everything here is laid out in the field's own frame,
//! which [`CloudWeather::drift_m`] shifts against the world.

use std::sync::Arc;

use glam::{DVec2, DVec3, Mat4, Vec3};
use sortie_core::sky_state::SkyState;
use sortie_gl::{
    AttribKind, BlendMode, Buffer, BufferKind, BufferUsage, CullMode, DepthMode, Filter, Gl,
    GlError, Program, ProgramDesc, Texture2d, TextureDesc, TextureFormat, Uniform, VertexArray,
    VertexAttribute, Wrap,
};
use sortie_terrain::Terrain;

use crate::atmosphere::{AtmosphereUniforms, QualityTier};
use crate::cloud_volume::{CloudTops, CloudVolume, bake_sun_map};
use crate::color::Srgb8;
use crate::high_clouds::{HighClouds, Sheet};
use crate::scene::Scene;
use crate::sun_map::{SunMap, low_sun_fade};

const CLOUD_VERT: &str = include_str!("../../../data/shaders/cloud.vert");
const CLOUD_FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/cloud.frag"),
);

const ATTR_POSITION: u32 = 0;
const ATTR_CORNER: u32 = 1;
const ATTR_PARAMS: u32 = 2;
/// Bytes per vertex: position (3 x f32), corner (2 x f32), params (4 x u8).
const STRIDE: usize = 24;
/// Puffs per cluster before tier limits.
const PUFFS_PER_CLUSTER: usize = 12;
/// Side of one puff tile in the 2 x 2 density atlas, in texels.
const PUFF_TILE: u32 = 128;
/// Side of the map of clouds in texels, for shadows on Medium. High uses
/// the finer one of [`CloudVolume`].
const COVER_SIZE: usize = 1024;
/// Height above the cloud base that casts the shadow, in metres.
const SHADOW_HEIGHT_M: f64 = 150.0;
/// Conservative upper bound on a cluster's horizontal radius (half_w * stretch + puff r).
const MAX_CLUSTER_REACH_M: f64 = 4_500.0;

/// The day's clouds, as one frame needs them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloudWeather {
    /// How far the wind has carried the low clouds, metres in x and z.
    pub drift_m: DVec2,
    /// Unit vector the wind blows towards, x and z.
    pub wind_dir: DVec2,
    /// Share of the sky under cirrus, 0 to 1.
    pub cirrus: f32,
    /// Share of the sky under the middle layer, 0 to 1.
    pub middle: f32,
}

impl CloudWeather {
    /// The clouds of `sky`, `elapsed_s` seconds into the flight.
    pub fn new(sky: &SkyState, elapsed_s: f64) -> Self {
        let wind_dir = DVec2::from_array(sky.wind.towards());
        Self {
            drift_m: wind_dir * sky.wind.speed_mps * elapsed_s,
            wind_dir,
            cirrus: sky.cirrus as f32,
            middle: sky.middle as f32,
        }
    }
}

impl Default for CloudWeather {
    fn default() -> Self {
        Self::new(&SkyState::default(), 0.0)
    }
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
    /// High only: sunlight past the mountains, see [`SunMap::current`].
    pub mountains: Option<(&'a Texture2d, [f32; 4])>,
}

/// How the cloud field is laid out over a map.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloudSettings {
    /// Spacing of the jittered grid that places clusters, in metres.
    pub cell_m: f64,
    /// Fraction of grid cells that hold a cluster.
    pub coverage: f64,
    /// Lowest allowed cloud base, metres MSL.
    pub min_base_m: f64,
    /// Gap between the highest terrain and the cloud base, in metres.
    pub base_clearance_m: f64,
    /// Depth of the layer from base to the tallest tops, in metres.
    pub thickness_m: f64,
    /// How far the field reaches beyond the map edge before it repeats, in
    /// metres.
    pub margin_m: f64,
    /// Seed for the deterministic layout.
    pub seed: u64,
}

impl Default for CloudSettings {
    /// Scattered summer cumulus: roughly a third of the sky, bases a few
    /// hundred metres above the highest peaks.
    fn default() -> Self {
        Self {
            cell_m: 6500.0,
            coverage: 0.5,
            min_base_m: 3500.0,
            base_clearance_m: 350.0,
            thickness_m: 1100.0,
            margin_m: 14_000.0,
            seed: 0x5eed_c10d,
        }
    }
}

/// One billboard.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Puff {
    /// Centre in world metres.
    pub center_m: DVec3,
    /// Billboard half-size in metres.
    pub radius_m: f64,
    /// Density atlas tile, 0..4.
    pub tile: u8,
    /// Order within its cluster; lower tiers draw only the first few.
    pub rank: u8,
}

/// A generated cloud layer with a spatial grid so per-frame culling visits
/// only cells near the camera regardless of map size.
#[derive(Debug, Clone, PartialEq)]
pub struct CloudField {
    /// All puffs, cluster by cluster.
    pub puffs: Vec<Puff>,
    /// Flat cloud base, metres MSL.
    pub base_m: f64,
    /// Highest tops, metres MSL.
    pub top_m: f64,
    /// Grid north-west corner in world metres.
    grid_origin: DVec2,
    /// Grid cell spacing in metres.
    grid_cell_m: f64,
    /// Grid cells per side (`grid_cells * grid_cells` entries in `cell_ranges`).
    grid_cells: i64,
    /// For each cell `iz * grid_cells + ix`: `(first_puff, puff_count)`.
    cell_ranges: Vec<(u32, u32)>,
}

impl CloudField {
    /// A field without its culling grid, for tests that read only `puffs`.
    #[cfg(test)]
    pub(crate) fn ungridded(puffs: Vec<Puff>, base_m: f64, top_m: f64) -> Self {
        Self {
            puffs,
            base_m,
            top_m,
            grid_origin: DVec2::ZERO,
            grid_cell_m: 1.0,
            grid_cells: 0,
            cell_ranges: Vec::new(),
        }
    }

    /// Lays out clusters over the square map at `origin` with side
    /// `extent` whose highest point is `terrain_max_m`.
    pub fn generate(origin: DVec2, extent: f64, terrain_max_m: f64, s: &CloudSettings) -> Self {
        let base_m = s.min_base_m.max(terrain_max_m + s.base_clearance_m);
        let top_m = base_m + s.thickness_m;
        let lo = origin - DVec2::splat(s.margin_m);
        let cells = ((extent + 2.0 * s.margin_m) / s.cell_m).ceil() as i64;
        let mut puffs = Vec::new();
        let mut cell_ranges = Vec::with_capacity((cells * cells) as usize);
        for iz in 0..cells {
            for ix in 0..cells {
                let mut rng = Rng::new(s.seed, ix, iz);
                if rng.next() > s.coverage {
                    cell_ranges.push((0, 0));
                    continue;
                }
                let start = puffs.len() as u32;
                let c = lo
                    + DVec2::new(
                        (ix as f64 + 0.15 + 0.7 * rng.next()) * s.cell_m,
                        (iz as f64 + 0.15 + 0.7 * rng.next()) * s.cell_m,
                    );
                let half_w = 700.0 + 1300.0 * rng.next();
                let dome = s.thickness_m * (0.45 + 0.55 * rng.next());
                // Clusters share a loose west-east stretch, as if lined up
                // by the wind.
                let stretch = 1.25 + 0.35 * rng.next();
                for k in 0..PUFFS_PER_CLUSTER {
                    let (off, d) = if k == 0 {
                        (DVec2::ZERO, 0.0)
                    } else {
                        let a = rng.next() * std::f64::consts::TAU;
                        let d = half_w * rng.next().sqrt() * 0.85;
                        (DVec2::new(a.cos() * d * stretch, a.sin() * d), d)
                    };
                    let edge = d / half_w;
                    let radius_m = if k == 0 {
                        half_w * 0.6
                    } else {
                        half_w * (0.30 + 0.22 * rng.next()) * (1.0 - 0.35 * edge)
                    };
                    let rise = dome * (1.0 - edge * edge) * (0.35 + 0.65 * rng.next());
                    let y = (base_m + radius_m * 0.45 + rise).min(top_m - radius_m * 0.4);
                    let y = y.max(base_m + radius_m * 0.4);
                    puffs.push(Puff {
                        center_m: DVec3::new(c.x + off.x, y, c.y + off.y),
                        radius_m,
                        tile: (rng.next() * 4.0).min(3.0) as u8,
                        rank: k as u8,
                    });
                }
                cell_ranges.push((start, PUFFS_PER_CLUSTER as u32));
            }
        }
        Self {
            puffs,
            base_m,
            top_m,
            grid_origin: lo,
            grid_cell_m: s.cell_m,
            grid_cells: cells,
            cell_ranges,
        }
    }

    /// Corner of the field and the side after which it repeats, in metres.
    pub fn tile_m(&self) -> (DVec2, f64) {
        (self.grid_origin, self.grid_cells as f64 * self.grid_cell_m)
    }

    /// Calls `f(puff_index, shift)` for every puff in grid cells intersecting
    /// `[min_xz, max_xz]` expanded by `MAX_CLUSTER_REACH_M`. `shift` moves the
    /// puff to the copy of the field that is meant.
    fn for_each_in_rect(&self, min_xz: DVec2, max_xz: DVec2, mut f: impl FnMut(usize, DVec2)) {
        let pad = DVec2::splat(MAX_CLUSTER_REACH_M);
        let lo = ((min_xz - pad - self.grid_origin) / self.grid_cell_m).floor();
        let hi = ((max_xz + pad - self.grid_origin) / self.grid_cell_m).floor();
        let n = self.grid_cells;
        for iz in lo.y as i64..=hi.y as i64 {
            for ix in lo.x as i64..=hi.x as i64 {
                let (wx, wz) = (ix.rem_euclid(n), iz.rem_euclid(n));
                let (start, count) = self.cell_ranges[(wz * n + wx) as usize];
                let shift = DVec2::new((ix - wx) as f64, (iz - wz) as f64) * self.grid_cell_m;
                for i in start..start + count {
                    f(i as usize, shift);
                }
            }
        }
    }
}

/// Small deterministic generator (SplitMix64) seeded per grid cell.
struct Rng(u64);

impl Rng {
    fn new(seed: u64, ix: i64, iz: i64) -> Self {
        let mut r = Self(
            seed ^ (ix as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
                ^ (iz as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f),
        );
        r.next();
        r
    }

    /// Uniform in `[0, 1)`.
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        (z >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Lattice value noise in `[0, 1]`, smoothly interpolated.
fn value_noise(x: f64, y: f64, seed: u64) -> f64 {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let h = |i: f64, j: f64| Rng::new(seed, i as i64, j as i64).next();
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

/// 2 x 2 atlas of puff tiles (RGBA8, `2 * tile` square): R is density, a
/// soft disc with lumpy, billowing edges; G and B are its gradient across
/// and up the tile, which the shader turns into billow normals. Each tile
/// comes from a different noise seed.
pub fn puff_atlas(tile: u32) -> Vec<u8> {
    let side = tile * 2;
    let t = tile as usize;
    let mut out = vec![0u8; (side * side * 4) as usize];
    let mut dens = vec![0.0f64; t * t];
    for k in 0..4u32 {
        for j in 0..t {
            for i in 0..t {
                let u = (i as f64 + 0.5) / t as f64 * 2.0 - 1.0;
                let v = (j as f64 + 0.5) / t as f64 * 2.0 - 1.0;
                let r = (u * u + v * v).sqrt();
                let n = fbm(u * 2.6 + 5.0, v * 2.6 + 5.0, 0xc1_0d00 + u64::from(k));
                let edge = 1.0 - smoothstep(0.82, 0.99, r);
                dens[j * t + i] = ((1.0 - r * r) * (0.10 + 1.60 * n) - 0.08).clamp(0.0, 1.0) * edge;
            }
        }
        let (ox, oy) = ((k % 2) as usize * t, (k / 2) as usize * t);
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
                let o = ((oy + j) * side as usize + ox + i) * 4;
                out[o] = (dens[j * t + i] * 255.0).round() as u8;
                out[o + 1] = ((gx.clamp(-1.0, 1.0) * 0.5 + 0.5) * 255.0).round() as u8;
                out[o + 2] = ((gy.clamp(-1.0, 1.0) * 0.5 + 0.5) * 255.0).round() as u8;
                out[o + 3] = 255;
            }
        }
    }
    out
}

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Puffs drawn per cluster on `tier`.
fn puff_limit(tier: QualityTier) -> u8 {
    match tier {
        QualityTier::Potato => 5,
        QualityTier::Medium => 8,
        QualityTier::High => PUFFS_PER_CLUSTER as u8,
    }
}

/// Half-width of a billboard over its puff's radius. Fewer puffs have to be
/// wider to close the gaps between them.
fn puff_width(tier: QualityTier) -> f32 {
    match tier {
        QualityTier::Potato => 2.0,
        _ => 1.7,
    }
}

/// Part of a puff's height above the cloud base that its billboard keeps, so
/// that the puffs of a cluster close up into one flat-bottomed mound.
const PUFF_RISE: f64 = 0.55;

/// Farthest drawn puff on `tier`, in metres; haze hides the cut-off.
fn max_distance_m(tier: QualityTier) -> f32 {
    match tier {
        QualityTier::Potato => 32_000.0,
        QualityTier::Medium => 45_000.0,
        QualityTier::High => 60_000.0,
    }
}

/// GPU cloud layer for one map.
#[derive(Debug)]
pub struct CloudLayer {
    field: CloudField,
    ground_linear: [f32; 3],
    program: Program,
    atmo: AtmosphereUniforms,
    u_view_proj: Uniform,
    u_puffs: Uniform,
    u_cam_right: Uniform,
    u_cam_up: Uniform,
    u_layer_m: Uniform,
    vbo: Buffer,
    vao: VertexArray,
    atlas: Texture2d,
    /// Medium: the map of clouds that casts their shadows.
    cover: Option<Texture2d>,
    /// High: sunlight on the ground past the mountains.
    sun_map: Option<SunMap>,
    /// Its north-west corner.
    sun_map_origin_m: DVec2,
    /// Distance, puff, and its centre from the camera.
    order: Vec<(f32, u32, Vec3)>,
    verts: Vec<u8>,
    /// High tier: ray-marched clouds.
    volume: Option<CloudVolume>,
    sheets: HighClouds,
}

impl CloudLayer {
    /// Generates the field over `terrain` and uploads the puff atlas.
    pub fn new(gl: &Gl, terrain: &Terrain, tier: QualityTier) -> Result<Self, GlError> {
        let origin_m = terrain.origin_m();
        let extent_m = terrain.extent_m();
        let field = CloudField::generate(
            origin_m,
            extent_m,
            terrain.max_m(),
            &CloudSettings::default(),
        );
        let program = gl.create_program(&ProgramDesc {
            label: "clouds",
            vertex: CLOUD_VERT,
            fragment: CLOUD_FRAG,
            attributes: &[
                (ATTR_POSITION, "a_position"),
                (ATTR_CORNER, "a_corner"),
                (ATTR_PARAMS, "a_params"),
            ],
            fragment_output: "frag_color",
        })?;
        let vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Stream)?;
        let vao = gl.create_vertex_array(
            &vbo,
            None,
            STRIDE,
            &[
                VertexAttribute {
                    location: ATTR_POSITION,
                    components: 3,
                    kind: AttribKind::F32,
                    offset: 0,
                },
                VertexAttribute {
                    location: ATTR_CORNER,
                    components: 2,
                    kind: AttribKind::F32,
                    offset: 12,
                },
                VertexAttribute {
                    location: ATTR_PARAMS,
                    components: 4,
                    kind: AttribKind::U8Norm,
                    offset: 20,
                },
            ],
        )?;
        let atlas_bytes = puff_atlas(PUFF_TILE);
        let atlas = gl.create_texture_2d(&TextureDesc {
            width: PUFF_TILE * 2,
            height: PUFF_TILE * 2,
            format: TextureFormat::Rgba8,
            filter: Filter::Trilinear,
            wrap: Wrap::Clamp,
            anisotropy: 1.0,
            data: Some(&atlas_bytes),
        })?;
        let volume = match tier {
            QualityTier::High => Some(CloudVolume::new(gl, &field)?),
            _ => None,
        };
        let cover = if tier == QualityTier::Medium {
            let (origin, side) = field.tile_m();
            let texels = CloudTops::new(&field, origin, side, COVER_SIZE).cover_texels();
            Some(gl.create_texture_2d(&TextureDesc {
                width: COVER_SIZE as u32,
                height: COVER_SIZE as u32,
                format: TextureFormat::R8,
                filter: Filter::Linear,
                wrap: Wrap::Repeat,
                anisotropy: 1.0,
                data: Some(&texels),
            })?)
        } else {
            None
        };
        let dp = terrain.desc.palette.distant_plain;
        let max_puffs = field.puffs.len();
        // Reserve enough for the visible disc around the camera (flat across map sizes).
        let visible_cap = max_puffs.min(1800);
        tracing::info!(
            "clouds: {} puffs, base {:.0} m, tops {:.0} m",
            max_puffs,
            field.base_m,
            field.top_m
        );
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
            u_view_proj: program.uniform("u_view_proj"),
            u_puffs: program.uniform("u_puffs"),
            u_cam_right: program.uniform("u_cam_right"),
            u_cam_up: program.uniform("u_cam_up"),
            u_layer_m: program.uniform("u_layer_m"),
            program,
            vbo,
            vao,
            atlas,
            cover,
            sun_map,
            sun_map_origin_m,
            sheets: HighClouds::new(gl, tier, field.top_m)?,
            order: Vec::with_capacity(visible_cap),
            verts: Vec::with_capacity(visible_cap * 6 * STRIDE),
            volume,
            field,
        })
    }

    /// Keeps the map of sunlight past the mountains up to date with the sun
    /// (High only). `wait` finishes background work first, for repeatable
    /// images.
    pub fn prepare(&mut self, gl: &Gl, scene: &Scene, wait: bool) -> Result<(), GlError> {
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
            _ => (self.cover.as_ref()?, None, 0.60),
        };
        let (origin, side) = self.field.tile_m();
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
                (self.field.base_m + SHADOW_HEIGHT_M) as f32,
            ],
            mountains,
        })
    }

    /// Draws every cloud layer, the farthest from the camera's height first.
    /// Call after the sky.
    pub fn draw(
        &mut self,
        gl: &Gl,
        scene: &Scene,
        view_proj: Mat4,
        tier: QualityTier,
    ) -> Result<(), GlError> {
        let away = |height_m: f64| (height_m - scene.camera_pos_m.y).abs();
        let low = away(0.5 * (self.field.base_m + self.field.top_m));
        let mut sheets = [Sheet::Middle, Sheet::Cirrus].map(|s| (away(self.sheets.height_m(s)), s));
        sheets.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, s) in sheets.iter().filter(|(d, _)| *d >= low) {
            self.sheets
                .draw(gl, scene, view_proj, self.ground_linear, *s)?;
        }
        self.draw_low(gl, scene, view_proj, tier)?;
        for (_, s) in sheets.iter().filter(|(d, _)| *d < low) {
            self.sheets
                .draw(gl, scene, view_proj, self.ground_linear, *s)?;
        }
        Ok(())
    }

    /// The cumulus: a ray-marched volume on High, otherwise the visible puffs
    /// back to front.
    fn draw_low(
        &mut self,
        gl: &Gl,
        scene: &Scene,
        view_proj: Mat4,
        tier: QualityTier,
    ) -> Result<(), GlError> {
        if let Some(volume) = &self.volume {
            return volume.draw(
                gl,
                scene,
                view_proj,
                self.ground_linear,
                [self.field.base_m as f32, self.field.top_m as f32],
            );
        }
        // The camera in the frame of the drifting field.
        let drift = scene.clouds.drift_m;
        let cam = scene.camera_pos_m - DVec3::new(drift.x, 0.0, drift.y);
        let right = Vec3::from_array(scene.view.camera.right);
        let up = Vec3::from_array(scene.view.camera.up);
        let fwd = Vec3::from_array(scene.view.camera.forward);
        let limit = puff_limit(tier);
        let max_d = max_distance_m(tier);

        self.order.clear();
        let cam_xz = DVec2::new(cam.x, cam.z);
        let reach = DVec2::splat(f64::from(max_d) + 1500.0);
        let field = &self.field;
        let order = &mut self.order;
        field.for_each_in_rect(cam_xz - reach, cam_xz + reach, |i, shift| {
            let p = &field.puffs[i];
            if p.rank >= limit {
                return;
            }
            let y = field.base_m + (p.center_m.y - field.base_m) * PUFF_RISE;
            let at = DVec3::new(p.center_m.x + shift.x, y, p.center_m.z + shift.y);
            let rel = (at - cam).as_vec3();
            let r = p.radius_m as f32;
            let d = rel.length();
            if d > max_d + r || rel.dot(fwd) < -2.0 * r {
                return;
            }
            order.push((d, i as u32, rel));
        });
        if self.order.is_empty() {
            return Ok(());
        }
        self.order.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));

        let wide = puff_width(tier);
        self.verts.clear();
        for &(d, i, rel) in &self.order {
            let p = &self.field.puffs[i as usize];
            let r = p.radius_m as f32;
            // Fade out when the camera flies into a puff, and towards the
            // draw distance.
            let fade =
                smoothstep32(r * 0.6, r * 2.0, d) * (1.0 - smoothstep32(0.75 * max_d, max_d, d));
            if fade <= 0.0 {
                continue;
            }
            let params = [
                (p.tile % 2) * 255,
                (p.tile / 2) * 255,
                (fade * 255.0).round() as u8,
                0,
            ];
            for (cx, cy) in [
                (-1.0, -1.0),
                (1.0, -1.0),
                (1.0, 1.0),
                (-1.0, -1.0),
                (1.0, 1.0),
                (-1.0, 1.0),
            ] {
                let pos = rel + (right * (cx * wide) + up * cy) * r;
                for f in [pos.x, pos.y, pos.z, cx, cy] {
                    self.verts.extend_from_slice(&f.to_ne_bytes());
                }
                self.verts.extend_from_slice(&params);
            }
        }
        let count = self.verts.len() / STRIDE;
        if count == 0 {
            return Ok(());
        }
        self.vbo.upload(&self.verts)?;

        let p = &self.program;
        p.bind();
        self.atmo
            .apply(p, &scene.view, &scene.palette, self.ground_linear);
        p.set_mat4(&self.u_view_proj, &view_proj.to_cols_array());
        p.set_vec3(&self.u_cam_right, right.to_array());
        p.set_vec3(&self.u_cam_up, up.to_array());
        p.set_vec2(
            &self.u_layer_m,
            [self.field.base_m as f32, self.field.top_m as f32],
        );
        self.atlas.bind(0)?;
        p.set_i32(&self.u_puffs, 0);
        gl.set_blend(BlendMode::Alpha);
        gl.set_depth(DepthMode::TestOnly);
        gl.set_cull(CullMode::None);
        gl.draw_triangles(&self.vao, 0, count)?;
        Ok(())
    }
}

fn smoothstep32(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sierra_like() -> CloudField {
        CloudField::generate(
            DVec2::splat(-20_480.0),
            40_960.0,
            4440.0,
            &CloudSettings::default(),
        )
    }

    #[test]
    fn layer_clears_the_highest_terrain() {
        let f = sierra_like();
        assert!(f.base_m >= 4440.0 + 350.0 - 1e-9);
        for p in &f.puffs {
            // The visible part of a puff starts at the base plane; its
            // centre is never below it.
            assert!(p.center_m.y >= f.base_m, "{p:?}");
            assert!(p.center_m.y <= f.top_m, "{p:?}");
            assert!(p.radius_m > 100.0 && p.radius_m < 1500.0, "{p:?}");
        }
    }

    #[test]
    fn layout_is_deterministic_and_scattered() {
        let a = sierra_like();
        let b = sierra_like();
        assert_eq!(a, b);
        let clusters = a.puffs.len() / PUFFS_PER_CLUSTER;
        // 11 x 11 cells at 50% coverage.
        assert!((35..=85).contains(&clusters), "{clusters} clusters");
        assert!(a.puffs.iter().all(|p| p.tile < 4));
    }

    #[test]
    fn potato_draws_a_few_dozen_clusters_cheaply() {
        let f = sierra_like();
        let potato = f
            .puffs
            .iter()
            .filter(|p| p.rank < puff_limit(QualityTier::Potato))
            .count();
        // Two triangles each, far inside the 150k budget.
        assert!(potato * 2 < 1000, "{potato} puffs");
    }

    #[test]
    fn atlas_tiles_are_soft_discs() {
        let t = 32;
        let a = puff_atlas(t);
        let side = (t * 2) as usize;
        for tile in 0..4usize {
            let (ox, oy) = ((tile % 2) * t as usize, (tile / 2) * t as usize);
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

    #[test]
    fn spatial_grid_visits_every_nearby_puff_on_164km_map() {
        let field = CloudField::generate(
            DVec2::splat(-81_920.0),
            163_840.0,
            4440.0,
            &CloudSettings::default(),
        );
        let cam = DVec3::new(12_345.0, 3_000.0, -23_456.0);
        let max_d = max_distance_m(QualityTier::Potato);
        let (_, side) = field.tile_m();
        let reach = DVec2::splat(f64::from(max_d) + 1500.0);
        // In the middle, over the seam between two copies, and far outside.
        for cam in [
            cam,
            DVec3::new(-95_000.0, 3_000.0, 80_000.0),
            cam + side * 3.0,
        ] {
            let cam = DVec3::new(cam.x, 3_000.0, cam.z);
            let cam_xz = DVec2::new(cam.x, cam.z);
            let near = |p: DVec3, r: f64| (p - cam).length() <= f64::from(max_d) + r;
            let mut grid_hits = Vec::new();
            field.for_each_in_rect(cam_xz - reach, cam_xz + reach, |i, shift| {
                let p = &field.puffs[i];
                if near(p.center_m + DVec3::new(shift.x, 0.0, shift.y), p.radius_m) {
                    grid_hits.push(i);
                }
            });
            let mut brute = Vec::new();
            for (i, p) in field.puffs.iter().enumerate() {
                // The copy nearest to the camera; the reach is under half a side.
                let to = DVec2::new(p.center_m.x, p.center_m.z) - cam_xz;
                let to = to - (to / side).round() * side;
                let at = DVec3::new(cam.x + to.x, p.center_m.y, cam.z + to.y);
                if near(at, p.radius_m) {
                    brute.push(i);
                }
            }
            grid_hits.sort_unstable();
            assert!(!brute.is_empty());
            assert_eq!(grid_hits, brute);
        }
        let cam_xz = DVec2::new(cam.x, cam.z);
        // Grid visits only a small fraction of the full 164 km field.
        let mut visited = 0usize;
        field.for_each_in_rect(cam_xz - reach, cam_xz + reach, |_, _| visited += 1);
        assert!(
            visited < field.puffs.len() / 3,
            "grid visited {visited} of {} puffs",
            field.puffs.len()
        );
    }
}
