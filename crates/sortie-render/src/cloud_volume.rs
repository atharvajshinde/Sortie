//! High-tier volumetric clouds, the map of cloud tops, and mountain shadows.
//!
//! The shape comes from the same [`CloudField`] the puff billboards use, so
//! every tier has its clouds in the same places. It is flattened into a map
//! of cloud-top heights that the shader ray-marches together with a tiling
//! noise volume.

use glam::{DVec2, Mat4, Vec3};
use sortie_gl::{
    BlendMode, CullMode, DepthMode, Filter, Gl, GlError, Program, ProgramDesc, Texture2d,
    Texture3d, TextureDesc, TextureFormat, Uniform, VertexArray, Wrap,
};
use sortie_terrain::Heightfield;

use crate::atmosphere::AtmosphereUniforms;
use crate::clouds::CloudField;
use crate::scene::Scene;
use crate::shaders;

const FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/cloud_volume.frag"),
);

/// Side of the cloud-top map in texels (about 94 m each over Sierra).
const TOPS_SIZE: usize = 2048;
/// Side of the noise volume in texels.
const NOISE_SIZE: usize = 96;
/// Distance the skip channel stores as 1; the shader has the same constant.
const SKIP_MAX_M: f32 = 4000.0;

/// Cloud tops over a square region that repeats beyond its edges.
#[derive(Debug, Clone)]
pub struct CloudTops {
    /// Top height over the layer depth, `0..=1`, row by row.
    values: Vec<f32>,
    size: usize,
    extent_m: f64,
}

impl CloudTops {
    /// Flattens `field` over the square at `origin_m` with side `extent_m`.
    pub fn new(field: &CloudField, origin_m: DVec2, extent_m: f64, size: usize) -> Self {
        let mut values = vec![0.0f32; size * size];
        let texel = extent_m / size as f64;
        let depth = field.top_m - field.base_m;
        let wrap = |k: i64| k.rem_euclid(size as i64) as usize;
        for p in &field.puffs {
            // Wider than the billboard: the noise eats the rim.
            let r = p.radius_m * 1.7;
            let c = (DVec2::new(p.center_m.x, p.center_m.z) - origin_m) / texel;
            let rt = r / texel;
            for j in (c.y - rt).floor() as i64..=(c.y + rt).ceil() as i64 {
                for i in (c.x - rt).floor() as i64..=(c.x + rt).ceil() as i64 {
                    let d = DVec2::new(i as f64 + 0.5, j as f64 + 0.5).distance(c) * texel;
                    if d >= r {
                        continue;
                    }
                    let rim = 1.0 - (d / r).powi(2);
                    let top = (p.center_m.y - field.base_m + p.radius_m * 0.9) / depth;
                    // Overlapping puffs add up softly, so a cluster is one
                    // mound with the tallest part where they crowd.
                    let v = (top * 0.72 * rim.powf(0.8)).min(0.95) as f32;
                    let cell = &mut values[wrap(j) * size + wrap(i)];
                    *cell = cell.max(v) + 0.22 * cell.min(v) * (1.0 - cell.max(v));
                }
            }
        }
        Self {
            values,
            size,
            extent_m,
        }
    }

    /// Texels for the shader: R the top, G the horizontal distance to the
    /// nearest cloud over [`SKIP_MAX_M`], rounded down so a ray never
    /// jumps past an edge.
    fn texels(&self) -> Vec<u8> {
        let n = self.size;
        let texel = (self.extent_m / n as f64) as f32;
        let mut dist: Vec<f32> = self
            .values
            .iter()
            .map(|&v| if v > 0.0 { 0.0 } else { f32::MAX })
            .collect();
        // Two-pass chamfer distance transform. The 0.92 undoes its worst
        // overestimate of the true distance.
        let diagonal = std::f32::consts::SQRT_2;
        let mut relax = |i: usize, j: usize, ahead: bool| {
            let (left, right) = ((i + n - 1) % n, (i + 1) % n);
            let (side, row) = if ahead {
                (right, (j + 1) % n)
            } else {
                (left, (j + n - 1) % n)
            };
            let near = dist[j * n + side].min(dist[row * n + i]) + 1.0;
            let corner = dist[row * n + left].min(dist[row * n + right]) + diagonal;
            let cell = &mut dist[j * n + i];
            *cell = cell.min(near).min(corner);
        };
        // Twice, so that distances also cross the edge where it repeats.
        for _ in 0..2 {
            for j in 0..n {
                for i in 0..n {
                    relax(i, j, false);
                }
            }
            for j in (0..n).rev() {
                for i in (0..n).rev() {
                    relax(i, j, true);
                }
            }
        }
        self.values
            .iter()
            .zip(&dist)
            .flat_map(|(&v, &d)| {
                let far = (d * 0.92 * texel / SKIP_MAX_M).min(1.0);
                [(v * 255.0).round() as u8, (far * 255.0) as u8, 0, 255]
            })
            .collect()
    }

    /// The tops alone, one byte each.
    pub fn cover_texels(&self) -> Vec<u8> {
        self.values
            .iter()
            .map(|&v| (v * 255.0).round() as u8)
            .collect()
    }
}

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Sunlight reaching the ground (R8, one texel per height sample, 255 = full
/// sun), counting the mountains in the way.
///
/// The shadows come from one sweep away from the sun: each row of
/// samples inherits the shadow ceiling of the row before it, lowered by the
/// sun's slope, so the cost is linear in the number of samples.
pub fn bake_sun_map(hf: &Heightfield, sun: Vec3) -> Vec<u8> {
    let n = hf.size() as usize;
    // A sun on or below the horizon shades like one just above it, so
    // nothing changes at the moment its own light runs out.
    let sun = Vec3::new(sun.x, sun.y.max(0.004), sun.z);
    let mut ceiling: Vec<f32> = hf
        .samples()
        .iter()
        .map(|&q| hf.dequantise(q) as f32)
        .collect();
    let (sx, sz) = (f64::from(sun.x), f64::from(sun.z));
    // Walk along the axis the sun is most aligned with, sunward rows first.
    let along_x = sx.abs() >= sz.abs();
    let (major, minor) = if along_x { (sx, sz) } else { (sz, sx) };
    if major.abs() > 1e-6 {
        let drift = minor / major.abs();
        let drop = (hf.spacing_m() * f64::from(sun.y) / major.abs()) as f32;
        let index = |row: usize, k: usize| if along_x { k * n + row } else { row * n + k };
        let mut previous = vec![0.0f32; n];
        for step in 1..n {
            let (row, sunward) = if major > 0.0 {
                (n - 1 - step, n - step)
            } else {
                (step, step - 1)
            };
            for (k, v) in previous.iter_mut().enumerate() {
                *v = ceiling[index(sunward, k)];
            }
            for k in 0..n {
                let at = (k as f64 + drift).clamp(0.0, (n - 1) as f64);
                let i = (at as usize).min(n - 2);
                let f = (at - i as f64) as f32;
                let above = previous[i] * (1.0 - f) + previous[i + 1] * f - drop;
                let cell = &mut ceiling[index(row, k)];
                *cell = cell.max(above);
            }
        }
    }
    let mut out = Vec::with_capacity(n * n);
    for iz in 0..n {
        for ix in 0..n {
            let ground = hf.height_at_sample(ix as i64, iz as i64);
            // Fades over a few metres of depth, like a penumbra.
            let depth = f64::from(ceiling[iz * n + ix]) - ground;
            let mountain = 1.0 - smoothstep(1.0, 28.0, depth);
            out.push((mountain * 255.0).round() as u8);
        }
    }
    out
}

/// Tiling RGBA8 noise: R broad and G fine billows (inverted cellular noise,
/// three octaves each), `size`³ texels.
fn noise_volume(size: usize) -> Vec<u8> {
    let broad = [Cells::new(4, 1), Cells::new(8, 2), Cells::new(16, 3)];
    let fine = [Cells::new(8, 4), Cells::new(16, 5), Cells::new(32, 6)];
    let octaves = |set: &[Cells; 3], p: Vec3| {
        let v = 0.58 * set[0].billow(p) + 0.28 * set[1].billow(p) + 0.14 * set[2].billow(p);
        (v.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    let mut out = Vec::with_capacity(size.pow(3) * 4);
    for z in 0..size {
        for y in 0..size {
            for x in 0..size {
                let p = (Vec3::new(x as f32, y as f32, z as f32) + 0.5) / size as f32;
                out.extend_from_slice(&[octaves(&broad, p), octaves(&fine, p), 0, 255]);
            }
        }
    }
    out
}

/// One random point per cell of a wrapping `n`³ grid.
struct Cells {
    n: i32,
    points: Vec<Vec3>,
}

impl Cells {
    fn new(n: i32, seed: u64) -> Self {
        let mut rng = sortie_core::rng::SplitMix64::new(seed);
        let points = (0..n.pow(3))
            .map(|_| {
                Vec3::new(
                    rng.next_f64() as f32,
                    rng.next_f64() as f32,
                    rng.next_f64() as f32,
                )
            })
            .collect();
        Self { n, points }
    }

    /// 1 at a cell's point falling to 0 a cell away; `p` in `0..1`.
    fn billow(&self, p: Vec3) -> f32 {
        let g = p * self.n as f32;
        let c = g.floor().as_ivec3();
        let mut best = f32::INFINITY;
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let q = c + glam::IVec3::new(dx, dy, dz);
                    let w = q.rem_euclid(glam::IVec3::splat(self.n));
                    let i = ((w.z * self.n + w.y) * self.n + w.x) as usize;
                    best = best.min((q.as_vec3() + self.points[i]).distance_squared(g));
                }
            }
        }
        1.0 - best.sqrt().min(1.0)
    }
}

/// The ray-marched cloud pass.
#[derive(Debug)]
pub struct CloudVolume {
    program: Program,
    atmo: AtmosphereUniforms,
    vao: VertexArray,
    /// Corner of the map in the field's own frame, and its side.
    map: (DVec2, f64),
    tops_tex: Texture2d,
    noise: Texture3d,
    u_tan_half_fov: Uniform,
    u_cam_right: Uniform,
    u_cam_up: Uniform,
    u_cam_forward: Uniform,
    u_view_proj: Uniform,
    u_cam_xz: Uniform,
    u_map: Uniform,
    u_layer_m: Uniform,
    u_tops: Uniform,
    u_noise: Uniform,
}

impl CloudVolume {
    /// Builds the cloud-top map and noise for `field`.
    pub fn new(gl: &Gl, field: &CloudField) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label: "cloud-volume",
            vertex: shaders::FULLSCREEN_VERT,
            fragment: FRAG,
            attributes: &[],
            fragment_output: "frag_color",
        })?;
        let map = field.tile_m();
        let bytes = CloudTops::new(field, map.0, map.1, TOPS_SIZE).texels();
        let tops_tex = gl.create_texture_2d(&TextureDesc {
            width: TOPS_SIZE as u32,
            height: TOPS_SIZE as u32,
            format: TextureFormat::Rgba8,
            filter: Filter::Linear,
            wrap: Wrap::Repeat,
            anisotropy: 1.0,
            data: Some(&bytes),
        })?;
        let noise = gl.create_texture_3d(NOISE_SIZE as u32, &noise_volume(NOISE_SIZE))?;
        Ok(Self {
            atmo: AtmosphereUniforms::new(&program),
            vao: gl.create_empty_vertex_array()?,
            map,
            tops_tex,
            noise,
            u_tan_half_fov: program.uniform("u_tan_half_fov"),
            u_cam_right: program.uniform("u_cam_right"),
            u_cam_up: program.uniform("u_cam_up"),
            u_cam_forward: program.uniform("u_cam_forward"),
            u_view_proj: program.uniform("u_view_proj"),
            u_cam_xz: program.uniform("u_cam_xz"),
            u_map: program.uniform("u_map"),
            u_layer_m: program.uniform("u_layer_m"),
            u_tops: program.uniform("u_tops"),
            u_noise: program.uniform("u_noise"),
            program,
        })
    }

    /// The cloud-top map, for shadows.
    pub fn tops(&self) -> &Texture2d {
        &self.tops_tex
    }

    /// Draws the layer over the finished opaque scene and sky.
    pub fn draw(
        &self,
        gl: &Gl,
        scene: &Scene,
        view_proj: Mat4,
        ground_linear: [f32; 3],
        layer_m: [f32; 2],
    ) -> Result<(), GlError> {
        let p = &self.program;
        let view = &scene.view;
        p.bind();
        self.atmo.apply(p, view, &scene.palette, ground_linear);
        let tan_v = (view.vertical_fov_rad * 0.5).tan();
        p.set_vec2(&self.u_tan_half_fov, [tan_v * view.aspect, tan_v]);
        p.set_vec3(&self.u_cam_right, view.camera.right);
        p.set_vec3(&self.u_cam_up, view.camera.up);
        p.set_vec3(&self.u_cam_forward, view.camera.forward);
        p.set_mat4(&self.u_view_proj, &view_proj.to_cols_array());
        // The camera in the frame of the drifting field.
        let cam = DVec2::new(scene.camera_pos_m.x, scene.camera_pos_m.z) - scene.clouds.drift_m;
        p.set_vec2(&self.u_cam_xz, cam.as_vec2().to_array());
        let (o, side) = self.map;
        p.set_vec3(&self.u_map, [o.x as f32, o.y as f32, side as f32]);
        p.set_vec2(&self.u_layer_m, layer_m);
        self.tops_tex.bind(0)?;
        self.noise.bind(1)?;
        p.set_i32(&self.u_tops, 0);
        p.set_i32(&self.u_noise, 1);
        gl.set_blend(BlendMode::Alpha);
        gl.set_depth(DepthMode::TestOnly);
        gl.set_cull(CullMode::None);
        gl.draw_triangles(&self.vao, 0, 3)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clouds::Puff;
    use glam::DVec3;

    fn one_puff() -> CloudField {
        CloudField::ungridded(
            vec![Puff {
                center_m: DVec3::new(0.0, 5200.0, 0.0),
                radius_m: 800.0,
                tile: 0,
                rank: 0,
            }],
            4800.0,
            5900.0,
        )
    }

    #[test]
    fn tops_peak_over_the_puff_and_vanish_away_from_it() {
        let t = CloudTops::new(&one_puff(), DVec2::splat(-10_000.0), 20_000.0, 256);
        let at = |x: f64| {
            let i = ((x + 10_000.0) / 20_000.0 * 256.0).rem_euclid(256.0) as usize;
            t.values[128 * 256 + i]
        };
        assert!(at(0.0) > 0.6);
        // The skip distance is zero on the cloud and never too long.
        let texels = t.texels();
        let skip = |x: f64| {
            let i = ((x + 10_000.0) / 20_000.0 * 256.0) as usize;
            f64::from(texels[(128 * 256 + i) * 4 + 1]) / 255.0 * f64::from(SKIP_MAX_M)
        };
        assert_eq!(skip(0.0), 0.0);
        assert!(
            (1200.0..=1650.0).contains(&skip(3_000.0)),
            "{}",
            skip(3_000.0)
        );
        assert_eq!(at(3_000.0), 0.0);
    }

    #[test]
    fn a_cloud_on_the_border_carries_on_at_the_other_side() {
        let size = 256;
        let middle = CloudTops::new(&one_puff(), DVec2::splat(-10_000.0), 20_000.0, size);
        let border = CloudTops::new(&one_puff(), DVec2::ZERO, 20_000.0, size);
        let (a, b) = (middle.texels(), border.texels());
        // The same picture, half a side further on in both directions.
        for (j, i) in [(128, 128), (128, 140), (120, 100), (3, 250), (0, 0)] {
            let k = ((j + 128) % size) * size + (i + 128) % size;
            let (want, got) = (&a[(j * size + i) * 4..][..2], &b[k * 4..][..2]);
            assert!(
                want.iter().zip(got).all(|(x, y)| x.abs_diff(*y) <= 1),
                "{j} {i}"
            );
        }
    }

    #[test]
    fn a_ridge_shades_the_side_away_from_the_sun() {
        // A 400 m wall across the middle of flat ground, sun 45 degrees up in
        // the east (+X) or the west.
        let n = 129u32;
        let spacing = 20.0;
        let mut heights = vec![0.0f32; (n * n) as usize];
        for z in 0..n {
            heights[(z * n + 64) as usize] = 400.0;
        }
        let hf = Heightfield::from_heights(n, spacing, DVec2::ZERO, 0.0, 500.0, &heights)
            .expect("height field");
        let at = |map: &[u8], ix: u32| map[(64 * n + ix) as usize];
        let east = bake_sun_map(&hf, Vec3::new(1.0, 1.0, 0.0).normalize());
        // 200 m behind the wall is in shade, 600 m behind it is not.
        assert_eq!(at(&east, 54), 0);
        assert_eq!(at(&east, 34), 255);
        assert_eq!(at(&east, 74), 255);
        let west = bake_sun_map(&hf, Vec3::new(-1.0, 1.0, 0.0).normalize());
        assert_eq!(at(&west, 74), 0);
        assert_eq!(at(&west, 54), 255);
    }

    #[test]
    fn noise_tiles_and_uses_its_range() {
        let c = Cells::new(4, 9);
        let a = c.billow(Vec3::new(0.0, 0.3, 0.7));
        let b = c.billow(Vec3::new(1.0, 0.3, 0.7));
        assert!((a - b).abs() < 1e-5);
        let v = noise_volume(16);
        let (lo, hi) = v
            .as_chunks::<4>()
            .0
            .iter()
            .fold((255u8, 0u8), |(l, h), t| (l.min(t[0]), h.max(t[0])));
        assert!(lo < 100 && hi > 150, "{lo}..{hi}");
    }
}
