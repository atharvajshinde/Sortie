//! Coarse but real land behind the edge of a map, so that mountains do not
//! end in a line. A ring of large triangles in square pieces; those out of
//! view are not drawn.

use glam::{DVec2, DVec3, Mat4};
use sortie_gl::{
    AttribKind, BlendMode, Buffer, BufferKind, BufferUsage, CullMode, DepthMode, Filter, Gl,
    GlError, Program, ProgramDesc, Texture2d, TextureDesc, TextureFormat, Uniform, VertexArray,
    VertexAttribute, Wrap,
};
use sortie_terrain::Terrain;
use sortie_terrain::far::FarGround;
use sortie_terrain::lod::Aabb;

use crate::air::PLAIN_FLAT_M;
use crate::atmosphere::{AtmosphereUniforms, QualityTier};
use crate::lit::FAR_PLANE_M;
use crate::scene::Scene;
use crate::sky_model::EARTH_RADIUS_M;
use crate::terrain::Frustum;

const VERT: &str = include_str!("../../../data/shaders/far_land.vert");
const FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/far_land.frag"),
);

/// Cells of the heights along a side of a piece.
const PIECE: usize = 32;
/// Skirts along the edge of the map hang down this far: the map is finer
/// there and may be lower between two points of the ring.
const SKIRT_M: f32 = 1_500.0;
/// Pieces of a drawn cell's side along the edge of the map, which it follows.
const ALONG_EDGE: usize = 32;

/// Cells of the heights that one drawn cell spans.
const fn step(tier: QualityTier) -> usize {
    match tier {
        QualityTier::Potato => 4,
        QualityTier::Medium => 2,
        QualityTier::High => 1,
    }
}

#[derive(Debug)]
struct Piece {
    bounds: Aabb,
    first: usize,
    count: usize,
}

/// The ring on the graphics card.
#[derive(Debug)]
pub(crate) struct FarLand {
    program: Program,
    atmo: AtmosphereUniforms,
    u_view_proj: Uniform,
    u_origin_rel_m: Uniform,
    u_far_m: Uniform,
    u_colour: Uniform,
    u_slopes: Uniform,
    u_noise: Uniform,
    u_rich: Uniform,
    u_end_m: Uniform,
    _vbo: Buffer,
    vao: VertexArray,
    pieces: Vec<Piece>,
    colour: Texture2d,
    slopes: Texture2d,
    middle_m: DVec2,
    side_m: f64,
    /// Half the side of the map inside.
    hole_m: f64,
    rich: bool,
}

/// Triangles of the ring relative to its middle, and its pieces in the world.
fn mesh(far: &FarGround, hole: std::ops::Range<usize>, step: usize) -> (Vec<[f32; 3]>, Vec<Piece>) {
    let hf = far.heights();
    let cells = hf.size() as usize - 1;
    let middle = hf.origin_m() + DVec2::splat(hf.extent_m() * 0.5);
    let half = hf.extent_m() * 0.5;
    let at = |i: usize, j: usize| {
        let of = |k: usize| (k as f64 * hf.spacing_m() - half) as f32;
        [of(i), hf.height_at_sample(i as i64, j as i64) as f32, of(j)]
    };
    let inside = |i: usize, j: usize| hole.contains(&i) && hole.contains(&j);
    let (mut out, mut pieces) = (Vec::new(), Vec::new());
    for pj in (0..cells).step_by(PIECE) {
        for pi in (0..cells).step_by(PIECE) {
            if inside(pi, pj) {
                continue;
            }
            let first = out.len();
            for j in (pj..pj + PIECE).step_by(step) {
                for i in (pi..pi + PIECE).step_by(step) {
                    let (a, b) = (at(i, j), at(i + step, j));
                    let (c, d) = (at(i, j + step), at(i + step, j + step));
                    // The side along the map, and the two corners across from it.
                    let beside = [
                        (i >= step && inside(i - step, j), [a, c, b, d]),
                        (inside(i + step, j), [b, d, a, c]),
                        (j >= step && inside(i, j - step), [a, b, c, d]),
                        (inside(i, j + step), [c, d, a, b]),
                    ];
                    let Some((_, [p, q, r, s])) = beside.into_iter().find(|b| b.0) else {
                        // The same diagonal as in the physics.
                        out.extend([a, d, b, a, c, d]);
                        continue;
                    };
                    let edge: Vec<[f32; 3]> = (0..=ALONG_EDGE)
                        .map(|k| {
                            let t = k as f32 / ALONG_EDGE as f32;
                            let (x, z) = (p[0] + (q[0] - p[0]) * t, p[2] + (q[2] - p[2]) * t);
                            let y = far.height_at(middle.x + f64::from(x), middle.y + f64::from(z));
                            [x, y as f32, z]
                        })
                        .collect();
                    // Two fans from the corners across, and what is between them.
                    let low = |v: [f32; 3]| [v[0], v[1] - SKIRT_M, v[2]];
                    for (k, e) in edge.windows(2).enumerate() {
                        let (e, f) = (e[0], e[1]);
                        out.extend([e, f, if k < ALONG_EDGE / 2 { r } else { s }]);
                        out.extend([e, low(e), f, f, low(e), low(f)]);
                    }
                    out.extend([edge[ALONG_EDGE / 2], s, r]);
                }
            }
            let (mut min, mut max) = (DVec3::INFINITY, DVec3::NEG_INFINITY);
            for v in &out[first..] {
                let p = DVec3::from(v.map(f64::from)) + DVec3::new(middle.x, 0.0, middle.y);
                min = min.min(p);
                max = max.max(p);
            }
            // The far end sinks behind the curve of the Earth.
            min.y -= 2_500.0;
            pieces.push(Piece {
                bounds: Aabb { min, max },
                first,
                count: out.len() - first,
            });
        }
    }
    (out, pieces)
}

impl FarLand {
    /// Loads the far land of `terrain`, if it has any.
    pub(crate) fn new(
        gl: &Gl,
        terrain: &Terrain,
        tier: QualityTier,
    ) -> Result<Option<Self>, GlError> {
        let (Some(far), Some(desc)) = (&terrain.far, &terrain.desc.far) else {
            return Ok(None);
        };
        let hf = far.heights();
        let failed = |message: String| GlError::Create {
            kind: "far land",
            message,
        };
        let cells = hf.size() as usize - 1;
        let from = ((terrain.origin_m() - hf.origin_m()) / hf.spacing_m()).round();
        let wide = (terrain.extent_m() / hf.spacing_m()).round() as usize;
        let from = from.x as usize;
        if !cells.is_multiple_of(PIECE)
            || !from.is_multiple_of(PIECE)
            || !wide.is_multiple_of(PIECE)
        {
            return Err(failed(format!(
                "the map lies at cells {from} + {wide} of {cells}"
            )));
        }
        let (points, pieces) = mesh(far, from..from + wide, step(tier));
        let mut vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Static)?;
        let bytes: Vec<u8> = points
            .as_flattened()
            .iter()
            .flat_map(|f| f.to_ne_bytes())
            .collect();
        vbo.upload(&bytes)?;
        let vao = gl.create_vertex_array(
            &vbo,
            None,
            12,
            &[VertexAttribute {
                location: 0,
                components: 3,
                kind: AttribKind::F32,
                offset: 0,
            }],
        )?;
        let picture = |file: &str, srgb: bool| {
            let mut r = sortie_terrain::bake::load_raster(&terrain.dir.join(file))
                .map_err(|e| failed(e.to_string()))?;
            if tier == QualityTier::Potato {
                r = r.downsample(srgb);
            }
            gl.create_texture_2d(&TextureDesc {
                width: r.width,
                height: r.height,
                format: if srgb {
                    TextureFormat::Srgba8
                } else {
                    TextureFormat::Rgba8
                },
                filter: Filter::Trilinear,
                wrap: Wrap::Clamp,
                anisotropy: tier.terrain_anisotropy(),
                data: Some(r.bytes()),
            })
        };
        let program = gl.create_program(&ProgramDesc {
            label: "far-land",
            vertex: VERT,
            fragment: FRAG,
            attributes: &[(0, "a_position")],
            fragment_output: "frag_color",
        })?;
        Ok(Some(Self {
            atmo: AtmosphereUniforms::new(&program),
            u_view_proj: program.uniform("u_view_proj"),
            u_origin_rel_m: program.uniform("u_origin_rel_m"),
            u_far_m: program.uniform("u_far_m"),
            u_colour: program.uniform("u_colour"),
            u_slopes: program.uniform("u_slopes"),
            u_noise: program.uniform("u_noise"),
            u_rich: program.uniform("u_rich"),
            u_end_m: program.uniform("u_end_m"),
            program,
            _vbo: vbo,
            vao,
            pieces,
            colour: picture(&desc.color_file, true)?,
            slopes: picture(&desc.normal_file, false)?,
            middle_m: terrain.middle_m(),
            side_m: hf.extent_m(),
            hole_m: terrain.extent_m() * 0.5,
            rich: tier == QualityTier::High,
        }))
    }

    /// Memory of its pictures, bytes.
    pub(crate) fn size_bytes(&self) -> usize {
        self.colour.size_bytes() + self.slopes.size_bytes()
    }

    /// Which pieces nearer ground hides, by `hides`.
    pub(crate) fn hidden(&self, mut hides: impl FnMut(&Aabb) -> bool) -> Vec<bool> {
        self.pieces.iter().map(|p| hides(&p.bounds)).collect()
    }

    /// Draws what is in view and not `hidden`. Call after the map, which hides
    /// most of it. `noise` are the patches of the ground.
    pub(crate) fn draw(
        &self,
        gl: &Gl,
        scene: &Scene,
        view_proj: Mat4,
        noise: &Texture2d,
        ground_linear: [f32; 3],
        hidden: &[bool],
    ) -> Result<(), GlError> {
        let cam = scene.camera_pos_m;
        let frustum = Frustum::from_view_proj(view_proj);
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for (p, hidden) in self.pieces.iter().zip(hidden) {
            if *hidden || !frustum.intersects_world_aabb(&p.bounds, cam) {
                continue;
            }
            match runs.last_mut() {
                Some((first, count)) if *first + *count == p.first => *count += p.count,
                _ => runs.push((p.first, p.count)),
            }
        }
        if runs.is_empty() {
            return Ok(());
        }
        let p = &self.program;
        p.bind();
        self.atmo
            .apply_to_land(p, &scene.view, &scene.palette, ground_linear);
        p.set_mat4(&self.u_view_proj, &view_proj.to_cols_array());
        let origin = DVec3::new(self.middle_m.x, 0.0, self.middle_m.y) - cam;
        p.set_vec3(&self.u_origin_rel_m, origin.as_vec3().to_array());
        p.set_vec4(
            &self.u_far_m,
            [
                (1.0 / self.side_m) as f32,
                self.hole_m as f32,
                PLAIN_FLAT_M,
                0.5 / EARTH_RADIUS_M,
            ],
        );
        p.set_f32(&self.u_rich, if self.rich { 1.0 } else { 0.0 });
        p.set_f32(&self.u_end_m, FAR_PLANE_M);
        self.colour.bind(0)?;
        self.slopes.bind(1)?;
        noise.bind(2)?;
        p.set_i32(&self.u_colour, 0);
        p.set_i32(&self.u_slopes, 1);
        p.set_i32(&self.u_noise, 2);
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);
        gl.set_cull(CullMode::None);
        for (first, count) in runs {
            gl.draw_triangles(&self.vao, first, count)?;
        }
        gl.set_cull(CullMode::Back);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sortie_terrain::heightfield::Heightfield;

    #[test]
    fn the_ring_leaves_the_map_out_and_has_skirts_round_it() {
        let field = |cells: u32, corner: f64| {
            let n = (cells + 1) as usize;
            let flat = vec![0; n * n];
            Heightfield::from_samples(cells + 1, 10.0, DVec2::splat(corner), 0.0, 1.0, flat)
                .expect("a field")
        };
        let far = FarGround::new(field(96, -480.0), &field(32, -160.0));
        let (points, pieces) = mesh(&far, 32..64, 4);
        assert_eq!(pieces.len(), 8);
        // Two triangles a cell; for the 32 along the map two fans and skirts.
        let along = 32 * (3 * ALONG_EDGE + 1);
        assert_eq!(points.len(), 3 * ((8 * 64 - 32) * 2 + along));
        for t in points.as_chunks::<3>().0 {
            let mid = |k: usize| t.iter().map(|p| p[k]).sum::<f32>() / 3.0;
            assert!(mid(0).abs() > 159.0 || mid(2).abs() > 159.0);
        }
    }
}
