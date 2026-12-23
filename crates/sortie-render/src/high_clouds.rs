//! The layers above the cumulus: cirrus near 10 km and a middle sheet of
//! altocumulus below it (docs/sky-plan.md, S3). Each is one curved disc
//! around the camera, so it is seen from below, from above and edge on, and
//! the depth test hides it behind terrain and jets.

use std::f64::consts::TAU;

use glam::{DVec2, DVec3, Mat4};
use sortie_core::rng::SplitMix64;
use sortie_gl::{
    AttribKind, BlendMode, Buffer, BufferKind, BufferUsage, CullMode, DepthMode, Filter, Gl,
    GlError, Program, ProgramDesc, Texture2d, TextureDesc, TextureFormat, Uniform, VertexArray,
    VertexAttribute, Wrap,
};

use crate::atmosphere::{AtmosphereUniforms, QualityTier};
use crate::scene::Scene;

const VERT: &str = include_str!("../../../data/shaders/high_clouds.vert");
/// Fragment shader of one layer; the defines come first.
macro_rules! frag {
    ($defines:literal) => {
        concat!(
            $defines,
            include_str!("../../../data/shaders/common.frag"),
            include_str!("../../../data/shaders/atmosphere.frag"),
            include_str!("../../../data/shaders/high_clouds.frag"),
        )
    };
}

/// Side of the detail texture in texels.
const TILE_SIZE: usize = 512;
/// Radii of the disc's rings, in metres. The outermost lies inside the far
/// clip plane and past the distance where the shader has faded the sheet out.
const RINGS_M: [f32; 14] = [
    300.0, 800.0, 2_000.0, 4_000.0, 8_000.0, 14_000.0, 22_000.0, 34_000.0, 50_000.0, 72_000.0,
    100_000.0, 130_000.0, 165_000.0, 205_000.0,
];
const SECTORS: usize = 48;
/// Within this height of a sheet it thins out, so that the camera passes
/// through it without meeting an edge.
const HALF_DEPTH_M: f64 = 350.0;
/// Slow waves of the cover, along and across the wind in radians per metre.
/// The shader has the same constants.
const WAVES: [[f64; 2]; 3] = [[0.7e-4, 1.6e-4], [-1.3e-4, 2.1e-4], [2.9e-4, 1.1e-4]];

/// One of the two layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sheet {
    Middle,
    Cirrus,
}

impl Sheet {
    /// Side of the detail texture on the sky, in metres.
    fn tile_m(self) -> f64 {
        match self {
            Self::Middle => 14_000.0,
            Self::Cirrus => 34_000.0,
        }
    }

    /// Speed against the wind at the low clouds: it freshens with height.
    fn wind_factor(self) -> f64 {
        match self {
            Self::Middle => 1.6,
            Self::Cirrus => 2.6,
        }
    }
}

/// Value noise that repeats after one unit in both directions.
struct Lattice {
    nx: usize,
    ny: usize,
    values: Vec<f32>,
}

impl Lattice {
    fn new(nx: usize, ny: usize, seed: u64) -> Self {
        let mut rng = SplitMix64::new(seed);
        let values = (0..nx * ny).map(|_| rng.next_f64() as f32).collect();
        Self { nx, ny, values }
    }

    fn at(&self, u: f32, v: f32) -> f32 {
        let (x, y) = (
            u.rem_euclid(1.0) * self.nx as f32,
            v.rem_euclid(1.0) * self.ny as f32,
        );
        let ease = |t: f32| t * t * (3.0 - 2.0 * t);
        let (sx, sy) = (ease(x.fract()), ease(y.fract()));
        let get = |i: usize, j: usize| self.values[j % self.ny * self.nx + i % self.nx];
        let (i, j) = (x as usize, y as usize);
        let row = |j: usize| get(i, j) * (1.0 - sx) + get(i + 1, j) * sx;
        row(j) * (1.0 - sy) + row(j + 1) * sy
    }
}

/// Octaves of [`Lattice`] noise, each twice as fine and half as strong.
struct Octaves(Vec<Lattice>);

impl Octaves {
    fn new(nx: usize, ny: usize, count: usize, seed: u64) -> Self {
        Self(
            (0..count)
                .map(|k| Lattice::new(nx << k, ny << k, seed + k as u64))
                .collect(),
        )
    }

    /// In `0..=1`, with a mean of about a half.
    fn at(&self, u: f32, v: f32) -> f32 {
        let (mut sum, mut norm, mut amp) = (0.0, 0.0, 1.0);
        for l in &self.0 {
            sum += l.at(u, v) * amp;
            norm += amp;
            amp *= 0.5;
        }
        sum / norm
    }
}

/// Rounded cells on a repeating grid of `n` a side: 1 at a cell's middle.
struct Billows {
    n: i32,
    points: Vec<[f32; 2]>,
}

impl Billows {
    fn new(n: i32, seed: u64) -> Self {
        let mut rng = SplitMix64::new(seed);
        let points = (0..n * n)
            .map(|_| [rng.next_f64() as f32, rng.next_f64() as f32])
            .collect();
        Self { n, points }
    }

    fn at(&self, u: f32, v: f32) -> f32 {
        let (x, y) = (u * self.n as f32, v * self.n as f32);
        let (cx, cy) = (x.floor() as i32, y.floor() as i32);
        let mut best = f32::MAX;
        for j in cy - 1..=cy + 1 {
            for i in cx - 1..=cx + 1 {
                let k = j.rem_euclid(self.n) * self.n + i.rem_euclid(self.n);
                let [px, py] = self.points[k as usize];
                let (dx, dy) = (i as f32 + px - x, j as f32 + py - y);
                best = best.min(dx * dx + dy * dy);
            }
        }
        1.0 - best.sqrt().min(1.0)
    }
}

/// The repeating detail texture, `size` square RGBA8: R cirrus fibres that
/// run along u, G altocumulus cells, B soft patches.
pub(crate) fn detail_tile(size: usize) -> Vec<u8> {
    let bend = Octaves::new(2, 3, 2, 11);
    let fibres = Octaves::new(3, 16, 5, 21);
    let patches = Octaves::new(4, 5, 4, 31);
    let (cells, lumps) = (Billows::new(18, 41), Billows::new(41, 42));
    let mut out = Vec::with_capacity(size * size * 4);
    for j in 0..size {
        for i in 0..size {
            let (u, v) = (
                (i as f32 + 0.5) / size as f32,
                (j as f32 + 0.5) / size as f32,
            );
            let b = bend.at(u, v) - 0.5;
            // Fibres sway across the wind; their contrast is stretched
            // because octaves crowd around the mean.
            let r = (fibres.at(u + 0.10 * b, v + 0.13 * b) - 0.5) * 2.1 + 0.5;
            let g = 0.72 * cells.at(u + 0.03 * b, v + 0.05 * b) + 0.28 * lumps.at(u, v);
            let p = (patches.at(u, v) - 0.5) * 1.8 + 0.5;
            let byte = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
            out.extend([byte(r), byte(g), byte(p), 255]);
        }
    }
    out
}

/// The disc as triangles: x and z in metres.
pub(crate) fn disc() -> Vec<[f32; 2]> {
    let at = |r: f32, s: usize| {
        let (sin, cos) = ((s % SECTORS) as f32 / SECTORS as f32 * TAU as f32).sin_cos();
        [r * cos, r * sin]
    };
    let mut out = Vec::new();
    let mut inner = 0.0;
    for outer in RINGS_M {
        for s in 0..SECTORS {
            let [a, b, c, d] = [
                at(inner, s),
                at(outer, s),
                at(outer, s + 1),
                at(inner, s + 1),
            ];
            out.extend([a, b, c]);
            if inner > 0.0 {
                out.extend([a, c, d]);
            }
        }
        inner = outer;
    }
    out
}

#[derive(Debug)]
struct SheetProgram {
    program: Program,
    atmo: AtmosphereUniforms,
    u_view_proj: Uniform,
    u_height_rel_m: Uniform,
    u_tile: Uniform,
    u_frame: Uniform,
    u_tile_at: Uniform,
    u_wave_at: Uniform,
    u_sheet_sun: Uniform,
    u_presence: Uniform,
}

impl SheetProgram {
    fn new(gl: &Gl, label: &'static str, fragment: &'static str) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label,
            vertex: VERT,
            fragment,
            attributes: &[(0, "a_position")],
            fragment_output: "frag_color",
        })?;
        Ok(Self {
            atmo: AtmosphereUniforms::new(&program),
            u_view_proj: program.uniform("u_view_proj"),
            u_height_rel_m: program.uniform("u_height_rel_m"),
            u_tile: program.uniform("u_tile"),
            u_frame: program.uniform("u_frame"),
            u_tile_at: program.uniform("u_tile_at"),
            u_wave_at: program.uniform("u_wave_at"),
            u_sheet_sun: program.uniform("u_sheet_sun"),
            u_presence: program.uniform("u_presence"),
            program,
        })
    }
}

/// Where a sheet's pattern stands over the camera.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pattern {
    /// Tile coordinates along and across the wind, in `0..1`.
    tile_at: [f32; 2],
    /// Phases of the slow waves, in `0..TAU`.
    wave_at: [f32; 3],
}

impl Pattern {
    fn new(sheet: Sheet, camera_m: DVec3, wind_dir: DVec2, drift_m: DVec2) -> Self {
        let p = DVec2::new(camera_m.x, camera_m.z) - drift_m * sheet.wind_factor();
        let (along, across) = (p.dot(wind_dir), wind_dir.perp_dot(p));
        // Different skies on the two sheets.
        let start = match sheet {
            Sheet::Middle => [1.9, 0.4, 5.1],
            Sheet::Cirrus => [0.6, 2.2, 3.7],
        };
        Self {
            tile_at: [along, across].map(|v| (v / sheet.tile_m()).rem_euclid(1.0) as f32),
            wave_at: std::array::from_fn(|k| {
                let [a, b] = WAVES[k];
                (start[k] + a * along + b * across).rem_euclid(TAU) as f32
            }),
        }
    }
}

/// Heights of the middle sheet and the cirrus over lower clouds that reach
/// `low_top_m`.
fn heights_over(low_top_m: f64) -> [f64; 2] {
    let middle_m = (low_top_m + 900.0).max(6_800.0);
    // Thunderclouds end where the cirrus is, not below it.
    [middle_m, (middle_m + 2_500.0).clamp(10_000.0, 13_500.0)]
}

/// How much of a sheet shows to a camera `rel_m` below or above it.
fn presence(rel_m: f64) -> f32 {
    let t = (rel_m.abs() / HALF_DEPTH_M).min(1.0);
    (t * t * (3.0 - 2.0 * t)) as f32
}

/// Both sheets on the GPU.
#[derive(Debug)]
pub struct HighClouds {
    middle: SheetProgram,
    cirrus: SheetProgram,
    tile: Texture2d,
    vao: VertexArray,
    _vbo: Buffer,
    vertices: usize,
    /// Heights of the middle sheet and the cirrus above sea level.
    heights_m: [f64; 2],
}

impl HighClouds {
    /// Sheets for `tier` over cumulus that reaches `low_top_m`.
    pub fn new(gl: &Gl, tier: QualityTier, low_top_m: f64) -> Result<Self, GlError> {
        let (middle, cirrus) = match tier {
            QualityTier::Potato => (frag!(""), frag!("#define CIRRUS 1\n")),
            QualityTier::Medium => (
                frag!("#define SHADED 1\n"),
                frag!("#define CIRRUS 1\n#define SHADED 1\n"),
            ),
            QualityTier::High => (
                frag!("#define SHADED 1\n"),
                frag!("#define CIRRUS 1\n#define SHADED 1\n#define HALO 1\n"),
            ),
        };
        let vertices = disc();
        let bytes: Vec<u8> = vertices
            .iter()
            .flatten()
            .flat_map(|v| v.to_ne_bytes())
            .collect();
        let mut vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Static)?;
        vbo.upload(&bytes)?;
        let vao = gl.create_vertex_array(
            &vbo,
            None,
            8,
            &[VertexAttribute {
                location: 0,
                components: 2,
                kind: AttribKind::F32,
                offset: 0,
            }],
        )?;
        let tile = gl.create_texture_2d(&TextureDesc {
            width: TILE_SIZE as u32,
            height: TILE_SIZE as u32,
            format: TextureFormat::Rgba8,
            filter: Filter::Trilinear,
            wrap: Wrap::Repeat,
            anisotropy: tier.terrain_anisotropy(),
            data: Some(&detail_tile(TILE_SIZE)),
        })?;
        Ok(Self {
            middle: SheetProgram::new(gl, "middle-clouds", middle)?,
            cirrus: SheetProgram::new(gl, "cirrus", cirrus)?,
            tile,
            vao,
            _vbo: vbo,
            vertices: vertices.len(),
            heights_m: heights_over(low_top_m),
        })
    }

    /// Lifts the sheets over low clouds that reach `low_top_m`.
    pub fn lie_over(&mut self, low_top_m: f64) {
        self.heights_m = heights_over(low_top_m);
    }

    /// Height of `sheet` above sea level in metres.
    pub fn height_m(&self, sheet: Sheet) -> f64 {
        self.heights_m[sheet as usize]
    }

    /// Draws one sheet over the finished opaque scene and sky.
    pub fn draw(
        &self,
        gl: &Gl,
        scene: &Scene,
        view_proj: Mat4,
        ground_linear: [f32; 3],
        sheet: Sheet,
    ) -> Result<(), GlError> {
        let weather = &scene.clouds;
        let (s, cover) = match sheet {
            Sheet::Middle => (&self.middle, weather.middle),
            Sheet::Cirrus => (&self.cirrus, weather.cirrus),
        };
        let rel_m = self.height_m(sheet) - scene.camera_pos_m.y;
        let presence = presence(rel_m);
        if cover <= 0.0 || presence <= 0.0 {
            return Ok(());
        }
        let at = Pattern::new(sheet, scene.camera_pos_m, weather.wind_dir, weather.drift_m);
        let p = &s.program;
        p.bind();
        s.atmo.apply(p, &scene.view, &scene.palette, ground_linear);
        p.set_mat4(&s.u_view_proj, &view_proj.to_cols_array());
        p.set_f32(&s.u_height_rel_m, rel_m as f32);
        let wind = weather.wind_dir.as_vec2();
        let per_m = (1.0 / sheet.tile_m()) as f32;
        p.set_vec4(&s.u_frame, [wind.x, wind.y, per_m, cover]);
        p.set_vec2(&s.u_tile_at, at.tile_at);
        p.set_vec3(&s.u_wave_at, at.wave_at);
        p.set_vec3(&s.u_sheet_sun, scene.palette.light.high_sun);
        p.set_f32(&s.u_presence, presence);
        self.tile.bind(0)?;
        p.set_i32(&s.u_tile, 0);
        gl.set_blend(BlendMode::Alpha);
        gl.set_depth(DepthMode::TestOnly);
        gl.set_cull(CullMode::None);
        gl.draw_triangles(&self.vao, 0, self.vertices)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detail_repeats_without_a_seam_and_uses_its_range() {
        let n = 128;
        let t = detail_tile(n);
        let at = |i: usize, j: usize, c: usize| f32::from(t[(j % n * n + i % n) * 4 + c]);
        for c in 0..3 {
            let step = |across: bool, edge: usize| -> f32 {
                (0..n)
                    .map(|k| {
                        if across {
                            (at(edge + 1, k, c) - at(edge, k, c)).abs()
                        } else {
                            (at(k, edge + 1, c) - at(k, edge, c)).abs()
                        }
                    })
                    .sum::<f32>()
                    / n as f32
            };
            for across in [true, false] {
                // The step over the edge is like the steps inside.
                let inside = (0..n - 1).map(|e| step(across, e)).fold(0.0, f32::max);
                assert!(step(across, n - 1) <= inside * 1.3, "channel {c}");
            }
            let all = || t.iter().skip(c).step_by(4);
            let (lo, hi) = (all().min().copied(), all().max().copied());
            assert!(lo < Some(70) && hi > Some(190), "{c}: {lo:?} {hi:?}");
        }
    }

    #[test]
    fn the_disc_is_whole_and_reaches_past_the_fade() {
        let tris = disc();
        assert_eq!(tris.len() % 3, 0);
        let area: f32 = tris
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| {
                let (a, b) = (
                    [t[1][0] - t[0][0], t[1][1] - t[0][1]],
                    [t[2][0] - t[0][0], t[2][1] - t[0][1]],
                );
                0.5 * (a[0] * b[1] - a[1] * b[0])
            })
            .sum();
        // All one way round, without gaps or overlaps.
        let r = RINGS_M[RINGS_M.len() - 1];
        let want = 0.5 * SECTORS as f32 * r * r * (TAU as f32 / SECTORS as f32).sin();
        assert!((area / want - 1.0).abs() < 1e-3, "{area} {want}");
        // Even at the middle of an edge.
        assert!(r * (TAU as f32 / SECTORS as f32 / 2.0).cos() > 200_000.0);
    }

    #[test]
    fn the_pattern_stands_still_over_the_ground_but_for_the_wind() {
        let wind = DVec2::new(0.6, 0.8);
        let sheet = Sheet::Cirrus;
        let here = DVec3::new(12_000.0, 3_000.0, -4_000.0);
        let still = Pattern::new(sheet, here, wind, DVec2::ZERO);
        // A camera that flies with the wind sees the same sky.
        let drift = wind * 5_000.0;
        let carried = drift * sheet.wind_factor();
        let moved = here + DVec3::new(carried.x, 0.0, carried.y);
        let after = Pattern::new(sheet, moved, wind, drift);
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        assert!(near(still.tile_at[0], after.tile_at[0]));
        assert!(near(still.tile_at[1], after.tile_at[1]));
        assert!((0..3).all(|k| near(still.wave_at[k], after.wave_at[k])));
        // The shader steps from the camera with the same constants.
        let ahead = Pattern::new(
            sheet,
            here + DVec3::new(600.0, 0.0, 800.0),
            wind,
            DVec2::ZERO,
        );
        let turned = f64::from(ahead.wave_at[2] - still.wave_at[2]).rem_euclid(TAU);
        assert!((turned - WAVES[2][0] * 1_000.0).abs() < 1e-4, "{turned}");
    }

    #[test]
    fn a_sheet_vanishes_smoothly_around_the_camera() {
        assert_eq!(presence(0.0), 0.0);
        assert_eq!((presence(-2_000.0), presence(400.0)), (1.0, 1.0));
        let mut last = 0.0;
        for m in 1..=35 {
            let now = presence(f64::from(m) * 10.0);
            assert!(now >= last && now - last < 0.05);
            last = now;
        }
    }
}
