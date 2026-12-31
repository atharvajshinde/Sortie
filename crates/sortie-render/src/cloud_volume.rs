//! High-tier volumetric clouds and mountain shadows.
//!
//! The shape comes from the same map of cloud tops that tells the simulation
//! what a cloud hides. The shader marches rays through it together with a
//! tiling noise volume, at half the resolution of the picture. No earlier
//! frame is used, so nothing can smear behind a jet or in a fast roll.

use glam::{DVec2, DVec3, Vec3};
use sortie_core::clouds::{BASE_RISE_M, CloudField, CloudMap};
use sortie_gl::{
    BlendMode, CullMode, DepthMode, Filter, Gl, GlError, Program, ProgramDesc, RenderTarget,
    Texture2d, Texture3d, TextureDesc, TextureFormat, Uniform, VertexArray, Viewport, Wrap,
};
use sortie_terrain::Heightfield;

use crate::atmosphere::AtmosphereUniforms;
use crate::cloud_light::CloudLightUniforms;
use crate::clouds::{CloudFrame, light_among};
use crate::lit::{FAR_PLANE_M, NEAR_PLANE_M};
use crate::shaders;

const FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/cloud_light.frag"),
    include_str!("../../../data/shaders/cloud_volume.frag"),
);

const HIDE_FRAG: &str = include_str!("../../../data/shaders/cloud_hide.frag");
const JOIN_FRAG: &str = include_str!("../../../data/shaders/cloud_join.frag");

/// Pixels along the side of a tile of `cloud_hide.frag`.
const TILE_PX: u32 = 8;
const TILE_DEFINE: &str = "#define TILE 8\n";

/// Side of the cloud-top map in texels (about 94 m each over Sierra).
const TOPS_SIZE: usize = 2048;
/// Side of the noise volume in texels.
const NOISE_SIZE: usize = 96;
/// Distance the skip channel stores as 1; the shader has the same constant.
const SKIP_MAX_M: f32 = 4000.0;
/// Sizes over which broad and fine billows repeat, metres; as in the shader.
const BROAD_M: f64 = 2300.0;
const FINE_M: f64 = 520.0;

/// Cloud tops as bytes, over the depth of the layer. The root keeps low clouds
/// fine under a tall storm; the shaders square it.
pub(crate) fn encode_tops(map: &CloudMap) -> impl Iterator<Item = u8> + '_ {
    let depth = (map.top_m - map.base_m) as f32;
    map.tops_m
        .iter()
        .map(move |t| ((t / depth).clamp(0.0, 1.0).sqrt() * 255.0).round() as u8)
}

/// Texels for the shader: R the top, G the horizontal distance to the nearest
/// cloud over [`SKIP_MAX_M`], rounded down so a ray never jumps past an edge,
/// B the anvils, A where the clouds begin.
fn texels(map: &CloudMap) -> Vec<u8> {
    let n = map.size;
    let texel = (map.tile_m().1 / n as f64) as f32;
    let anvil = |i: usize| map.anvils.get(i).copied().unwrap_or(0.0);
    let mut dist: Vec<f32> = map
        .tops_m
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            if v > 0.0 || anvil(i) > 0.0 {
                0.0
            } else {
                f32::MAX
            }
        })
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
    encode_tops(map)
        .enumerate()
        .flat_map(|(i, top)| {
            let far = (dist[i] * 0.92 * texel / SKIP_MAX_M).min(1.0);
            [
                top,
                (far * 255.0) as u8,
                (anvil(i) * 255.0).round() as u8,
                (f64::from(map.floors_m[i]) / BASE_RISE_M * 255.0).round() as u8,
            ]
        })
        .collect()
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
    light: CloudLightUniforms,
    vao: VertexArray,
    /// Corner of the map in the field's own frame, and its side.
    map: (DVec2, f64),
    tops_tex: Texture2d,
    noise: Texture3d,
    /// The clouds at half resolution: colour times cover, cover, and in the
    /// depth how far they are.
    half: Option<RenderTarget>,
    hide: Program,
    u_hide_depth: Uniform,
    u_hide_last: Uniform,
    tiles: Option<RenderTarget>,
    join: Program,
    u_join_clouds: Uniform,
    u_join_depth: Uniform,
    u_join_texel: Uniform,
    u_tan_half_fov: Uniform,
    u_cam_right: Uniform,
    u_cam_up: Uniform,
    u_cam_forward: Uniform,
    u_view_proj: Uniform,
    u_cam_xz: Uniform,
    u_map: Uniform,
    u_layer_m: Uniform,
    u_gloom: Uniform,
    u_roll: Uniform,
    u_fine_roll: Uniform,
    u_shred: Uniform,
    u_tops: Uniform,
    u_noise: Uniform,
    u_hide: Uniform,
    u_hide_size: Uniform,
    u_planes: Uniform,
}

impl CloudVolume {
    /// Builds the cloud-top map and noise for `field`.
    pub fn new(gl: &Gl, field: &CloudField) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label: "cloud-volume",
            vertex: shaders::FULLSCREEN_VERT,
            fragment: &format!("{TILE_DEFINE}{FRAG}"),
            attributes: &[],
            fragment_output: "frag_color",
        })?;
        let join = gl.create_program(&ProgramDesc {
            label: "cloud-join",
            vertex: shaders::FULLSCREEN_VERT,
            fragment: JOIN_FRAG,
            attributes: &[],
            fragment_output: "frag_color",
        })?;
        let hide = gl.create_program(&ProgramDesc {
            label: "cloud-hide",
            vertex: shaders::FULLSCREEN_VERT,
            fragment: &format!("{TILE_DEFINE}{HIDE_FRAG}"),
            attributes: &[],
            fragment_output: "frag_color",
        })?;
        let noise = gl.create_texture_3d(NOISE_SIZE as u32, &noise_volume(NOISE_SIZE))?;
        Ok(Self {
            atmo: AtmosphereUniforms::new(&program),
            light: CloudLightUniforms::new(&program),
            vao: gl.create_empty_vertex_array()?,
            map: field.tile_m(),
            tops_tex: tops_texture(gl, field)?,
            noise,
            half: None,
            tiles: None,
            u_hide_depth: hide.uniform("u_depth"),
            u_hide_last: hide.uniform("u_last"),
            hide,
            u_join_clouds: join.uniform("u_clouds"),
            u_join_depth: join.uniform("u_depth"),
            u_join_texel: join.uniform("u_texel"),
            join,
            u_tan_half_fov: program.uniform("u_tan_half_fov"),
            u_cam_right: program.uniform("u_cam_right"),
            u_cam_up: program.uniform("u_cam_up"),
            u_cam_forward: program.uniform("u_cam_forward"),
            u_view_proj: program.uniform("u_view_proj"),
            u_cam_xz: program.uniform("u_cam_xz"),
            u_map: program.uniform("u_map"),
            u_layer_m: program.uniform("u_layer_m"),
            u_gloom: program.uniform("u_gloom"),
            u_roll: program.uniform("u_roll"),
            u_fine_roll: program.uniform("u_fine_roll"),
            u_shred: program.uniform("u_shred"),
            u_tops: program.uniform("u_tops"),
            u_noise: program.uniform("u_noise"),
            u_hide: program.uniform("u_hide"),
            u_hide_size: program.uniform("u_hide_size"),
            u_planes: program.uniform("u_planes"),
            program,
        })
    }

    /// Takes the clouds of another weather.
    pub fn replace(&mut self, gl: &Gl, field: &CloudField) -> Result<(), GlError> {
        self.map = field.tile_m();
        self.tops_tex = tops_texture(gl, field)?;
        Ok(())
    }

    /// The cloud-top map, for shadows.
    pub fn tops(&self) -> &Texture2d {
        &self.tops_tex
    }

    /// Finds the farthest solid thing in each tile of the frame, so that the
    /// march can leave out rays that end behind it. Nothing may be cut short
    /// inside the cloud: the half-size picture must not hold edges of solid
    /// things. False if there is nothing to gain or no depth to read.
    fn find_hidden(
        &mut self,
        gl: &Gl,
        frame: &CloudFrame<'_>,
        layer_m: [f32; 2],
    ) -> Result<bool, GlError> {
        let y = frame.scene.camera_pos_m.y as f32;
        let Some(opaque) = frame.opaque.filter(|_| y < layer_m[0] || y > layer_m[1]) else {
            return Ok(false);
        };
        let (w, h) = (
            frame.size.0.div_ceil(TILE_PX),
            frame.size.1.div_ceil(TILE_PX),
        );
        let fits = |t: &RenderTarget| (t.width(), t.height()) == (w, h);
        let tiles = match self.tiles.take().filter(fits) {
            Some(t) => t,
            None => gl.create_render_target(w, h)?,
        };
        gl.bind_render_target(Some(&tiles));
        self.tiles = Some(tiles);
        gl.set_viewport(Viewport::full(w, h))?;
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);
        gl.set_cull(CullMode::None);
        gl.clear_frame([0.0; 4]);
        self.hide.bind();
        opaque.bind_depth(0)?;
        self.hide.set_i32(&self.u_hide_depth, 0);
        let last = [frame.size.0 as f32 - 1.0, frame.size.1 as f32 - 1.0];
        self.hide.set_vec2(&self.u_hide_last, last);
        gl.draw_triangles(&self.vao, 0, 3)?;
        Ok(true)
    }

    /// Draws the layer over the finished opaque scene and sky.
    pub fn draw(
        &mut self,
        gl: &Gl,
        frame: &CloudFrame<'_>,
        ground_linear: [f32; 3],
        layer_m: [f32; 2],
    ) -> Result<(), GlError> {
        let (scene, size) = (frame.scene, frame.size);
        let (w, h) = (size.0.div_ceil(2), size.1.div_ceil(2));
        let output = gl.current_target();
        let hides = self.find_hidden(gl, frame, layer_m)?;
        let fits = |t: &RenderTarget| (t.width(), t.height()) == (w, h);
        let half = match self.half.take().filter(fits) {
            Some(t) => t,
            None => gl.create_render_target(w, h)?,
        };
        gl.bind_render_target(Some(&half));
        gl.set_viewport(Viewport::full(w, h))?;
        gl.clear_frame([0.0; 4]);
        let half = &*self.half.insert(half);

        let p = &self.program;
        let view = &scene.view;
        p.bind();
        self.atmo
            .apply_to_land(p, view, &scene.palette, ground_linear);
        self.light.apply(p, frame.light);
        let tan_v = (view.vertical_fov_rad * 0.5).tan();
        p.set_vec2(&self.u_tan_half_fov, [tan_v * view.aspect, tan_v]);
        p.set_vec3(&self.u_cam_right, view.camera.right);
        p.set_vec3(&self.u_cam_up, view.camera.up);
        p.set_vec3(&self.u_cam_forward, view.camera.forward);
        p.set_mat4(&self.u_view_proj, &frame.view_proj.to_cols_array());
        // The camera in the frame of the drifting field.
        let cam = DVec2::new(scene.camera_pos_m.x, scene.camera_pos_m.z) - scene.clouds.drift_m;
        p.set_vec2(&self.u_cam_xz, cam.as_vec2().to_array());
        let (o, side) = self.map;
        p.set_vec3(&self.u_map, [o.x as f32, o.y as f32, side as f32]);
        p.set_vec2(&self.u_layer_m, layer_m);
        let above_m = scene.camera_pos_m.y - f64::from(layer_m[0]);
        p.set_f32(&self.u_gloom, light_among(scene.clouds.weather, above_m));
        // The two sizes of billows part ways, so that shapes change; shreds
        // under the base run ahead with the wind.
        let (wind, churn_m) = (scene.clouds.wind_dir, scene.clouds.churn_m);
        let [roll, fine_roll, shred] = rolls(wind, churn_m);
        p.set_vec3(&self.u_roll, roll);
        p.set_vec3(&self.u_fine_roll, fine_roll);
        p.set_vec3(&self.u_shred, shred);
        self.tops_tex.bind(0)?;
        self.noise.bind(1)?;
        p.set_i32(&self.u_tops, 0);
        p.set_i32(&self.u_noise, 1);
        p.set_i32(&self.u_hide, 2);
        match self.tiles.as_ref().filter(|_| hides) {
            Some(tiles) => {
                tiles.bind_depth(2)?;
                let (fw, fh) = (size.0 as f32, size.1 as f32);
                p.set_vec4(&self.u_hide_size, [fw, fh, 1.0 / w as f32, 1.0 / h as f32]);
                p.set_vec2(&self.u_planes, [NEAR_PLANE_M, FAR_PLANE_M]);
            }
            None => p.set_vec2(&self.u_planes, [0.0; 2]),
        }
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);
        gl.set_cull(CullMode::None);
        gl.draw_triangles(&self.vao, 0, 3)?;

        // The march knows nothing of terrain or jets, so the half-size
        // picture holds no edges of theirs: the full-size depth test cuts
        // the clouds cleanly.
        gl.restore_target(output);
        gl.set_viewport(Viewport::full(size.0, size.1))?;
        let p = &self.join;
        p.bind();
        half.color().bind(0)?;
        half.bind_depth(1)?;
        p.set_i32(&self.u_join_clouds, 0);
        p.set_i32(&self.u_join_depth, 1);
        p.set_vec2(&self.u_join_texel, [1.0 / w as f32, 1.0 / h as f32]);
        gl.set_blend(BlendMode::Alpha);
        gl.set_depth(DepthMode::TestOnly);
        gl.draw_triangles(&self.vao, 0, 3)
    }
}

/// How far broad billows, fine billows and the shreds under the base have
/// moved within a cloud, as shares of the noise that they come from. It
/// repeats, so whole parts are dropped and precision holds on long flights.
fn rolls(wind_dir: DVec2, churn_m: f64) -> [[f32; 3]; 3] {
    let moved = |along: f64, up: f64, size_m: f64| {
        let way = DVec3::new(wind_dir.x * along, up, wind_dir.y * along) * churn_m / size_m;
        (way - way.floor()).as_vec3().to_array()
    };
    [
        moved(0.35, 0.8, BROAD_M),
        moved(-0.25, 1.0, FINE_M),
        moved(2.2, -0.3, FINE_M),
    ]
}

fn tops_texture(gl: &Gl, field: &CloudField) -> Result<Texture2d, GlError> {
    gl.create_texture_2d(&TextureDesc {
        width: TOPS_SIZE as u32,
        height: TOPS_SIZE as u32,
        format: TextureFormat::Rgba8,
        filter: Filter::Linear,
        wrap: Wrap::Repeat,
        anisotropy: 1.0,
        data: Some(&texels(&CloudMap::new(field, TOPS_SIZE))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sortie_core::clouds::CloudSettings;
    use sortie_core::sky_state::Weather;

    #[test]
    fn billows_roll_on_without_a_jump() {
        let wind = DVec2::new(0.6, 0.8);
        for s in 0..20_000 {
            let at = |t: f64| rolls(wind, 7.0 * t);
            let (a, b) = (at(f64::from(s)), at(f64::from(s) + 0.02));
            for (a, b) in a.iter().flatten().zip(b.iter().flatten()) {
                assert!((0.0..=1.0).contains(a));
                // Where it repeats, 1 is the same place as 0.
                let step = (a - b).abs();
                assert!(step.min(1.0 - step) < 0.001, "{a} to {b}");
            }
        }
        assert_ne!(rolls(wind, 100.0), rolls(wind, 0.0));
    }

    #[test]
    fn a_ray_never_jumps_over_a_cloud() {
        for w in [Weather::Scattered, Weather::Storm] {
            let s = CloudSettings::of(w);
            let field = CloudField::generate(DVec2::splat(-20_000.0), 40_000.0, 1_000.0, &s);
            let n = 256;
            let map = CloudMap::new(&field, n);
            let bytes = texels(&map);
            let cloudy: Vec<bool> = (0..n * n)
                .map(|i| map.tops_m[i] > 0.0 || map.anvils.get(i).is_some_and(|a| *a > 0.0))
                .collect();
            let texel = map.tile_m().1 / n as f64;
            for from in (0..n * n).step_by(97) {
                let skip = f64::from(bytes[from * 4 + 1]) / 255.0 * f64::from(SKIP_MAX_M);
                assert!(!cloudy[from] || skip == 0.0);
                let (i, j) = ((from % n) as f64, (from / n) as f64);
                let wrap = |d: f64| d - (d / n as f64).round() * n as f64;
                let nearest = (0..n * n)
                    .filter(|k| cloudy[*k])
                    .map(|k| wrap((k % n) as f64 - i).hypot(wrap((k / n) as f64 - j)))
                    .fold(f64::MAX, f64::min);
                assert!(skip <= nearest * texel + 1.0, "{w:?}: {skip} m");
            }
        }
    }

    /// The simulation reckons with a fixed share that the noise eats.
    #[test]
    fn the_noise_eats_as_much_as_the_simulation_thinks() {
        let v = noise_volume(48);
        let (mut broad, mut fine) = (0.0, 0.0);
        for t in v.as_chunks::<4>().0 {
            broad += f64::from(t[0]) / 255.0;
            fine += f64::from(t[1]) / 255.0;
        }
        let n = (v.len() / 4) as f64;
        // As in `density` of the shader, above the shreds at the base.
        let eaten = 1.25 * (0.72 - (broad / n - 0.20 * (1.0 - fine / n)));
        assert!((eaten - 0.34).abs() < 0.12, "{eaten}");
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
