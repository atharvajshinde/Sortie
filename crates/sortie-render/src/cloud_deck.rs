//! A closed deck of stratocumulus as one curved sheet, for Potato and Medium.
//! Drawn as billboards it would cover every pixel of the sky ten times over.
//! High marches through it with the other low clouds.

use glam::DVec2;
use sortie_core::clouds::{CloudField, CloudMap, PuffKind};
use sortie_gl::{
    AttribKind, BlendMode, Buffer, BufferKind, BufferUsage, CullMode, DepthMode, Filter, Gl,
    GlError, Program, ProgramDesc, Texture2d, TextureDesc, TextureFormat, Uniform, VertexArray,
    VertexAttribute, Wrap,
};

use crate::atmosphere::{AtmosphereUniforms, QualityTier};
use crate::cloud_light::CloudLightUniforms;
use crate::clouds::CloudFrame;
use crate::high_clouds::{detail_tile, disc};

const FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/cloud_light.frag"),
    include_str!("../../../data/shaders/cloud_deck.frag"),
);
/// Side of the texture with the deck's lumps, in texels.
const LUMPS_SIZE: usize = 256;
/// Side of that texture on the sky, metres.
const LUMPS_M: f64 = 9_000.0;
/// The sheet lies this far above the cloud base when seen from below, and
/// from above, metres.
const HEIGHTS_M: [f64; 2] = [60.0, 520.0];
/// Within this height of the sheet it thins out; the whiteout takes over.
const HALF_DEPTH_M: f64 = 180.0;
/// Thickness that the map stores as 1, metres.
const FULL_M: f32 = 900.0;

/// The sheet on the GPU.
#[derive(Debug)]
pub struct CloudDeck {
    program: Program,
    atmo: AtmosphereUniforms,
    light: CloudLightUniforms,
    vao: VertexArray,
    _vbo: Buffer,
    vertices: usize,
    /// How thick the deck is, from above, repeating.
    cover: Texture2d,
    lumps: Texture2d,
    /// Corner of that map in the field's frame, and its side.
    map: (DVec2, f64),
    base_m: f64,
    u_view_proj: Uniform,
    u_height_rel_m: Uniform,
    u_cover: Uniform,
    u_lumps: Uniform,
    u_map: Uniform,
    u_lumps_at: Uniform,
    u_presence: Uniform,
    u_gloom: Uniform,
}

impl CloudDeck {
    /// The rolls of `field`, or `None` if it has none.
    pub fn new(gl: &Gl, field: &CloudField, tier: QualityTier) -> Result<Option<Self>, GlError> {
        let mut rolls = field.clone();
        rolls.ragged_m = 0.0; // the sheet is even
        rolls.puffs.retain(|p| p.kind == PuffKind::Roll);
        if rolls.puffs.is_empty() {
            return Ok(None);
        }
        let size = match tier {
            QualityTier::Potato => 256,
            _ => 512,
        };
        let map = CloudMap::new(&rolls, size);
        let texels: Vec<u8> = map
            .tops_m
            .iter()
            .map(|t| ((t / FULL_M).min(1.0) * 255.0).round() as u8)
            .collect();
        let texture = |size: usize, format, filter, data: &[u8]| {
            gl.create_texture_2d(&TextureDesc {
                width: size as u32,
                height: size as u32,
                format,
                filter,
                wrap: Wrap::Repeat,
                anisotropy: 1.0,
                data: Some(data),
            })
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
        let program = gl.create_program(&ProgramDesc {
            label: "cloud-deck",
            vertex: include_str!("../../../data/shaders/high_clouds.vert"),
            fragment: FRAG,
            attributes: &[(0, "a_position")],
            fragment_output: "frag_color",
        })?;
        Ok(Some(Self {
            atmo: AtmosphereUniforms::new(&program),
            light: CloudLightUniforms::new(&program),
            vao,
            _vbo: vbo,
            vertices: vertices.len(),
            cover: texture(size, TextureFormat::R8, Filter::Linear, &texels)?,
            lumps: texture(
                LUMPS_SIZE,
                TextureFormat::Rgba8,
                Filter::Trilinear,
                &detail_tile(LUMPS_SIZE),
            )?,
            map: map.tile_m(),
            base_m: field.base_m,
            u_view_proj: program.uniform("u_view_proj"),
            u_height_rel_m: program.uniform("u_height_rel_m"),
            u_cover: program.uniform("u_cover"),
            u_lumps: program.uniform("u_lumps"),
            u_map: program.uniform("u_map"),
            u_lumps_at: program.uniform("u_lumps_at"),
            u_presence: program.uniform("u_presence"),
            u_gloom: program.uniform("u_gloom"),
            program,
        }))
    }

    /// Draws the sheet over the finished opaque scene and sky.
    pub fn draw(
        &self,
        gl: &Gl,
        frame: &CloudFrame<'_>,
        ground_linear: [f32; 3],
    ) -> Result<(), GlError> {
        let scene = frame.scene;
        let sheets = seen_at(scene.camera_pos_m.y - self.base_m);
        let p = &self.program;
        p.bind();
        self.atmo
            .apply(p, &scene.view, &scene.palette, ground_linear);
        self.light.apply(p, frame.light);
        p.set_mat4(&self.u_view_proj, &frame.view_proj.to_cols_array());
        // The camera on the map, and among the lumps, both as fractions.
        let cam = DVec2::new(scene.camera_pos_m.x, scene.camera_pos_m.z) - scene.clouds.drift_m;
        let (corner, side) = self.map;
        let at = (cam - corner) / side;
        let at = at - at.floor();
        let lumps = cam / LUMPS_M;
        let lumps = lumps - lumps.floor();
        p.set_vec3(&self.u_map, [at.x as f32, at.y as f32, (1.0 / side) as f32]);
        p.set_vec3(
            &self.u_lumps_at,
            [lumps.x as f32, lumps.y as f32, (1.0 / LUMPS_M) as f32],
        );
        p.set_f32(&self.u_gloom, scene.clouds.weather.light_below());
        self.cover.bind(0)?;
        self.lumps.bind(1)?;
        p.set_i32(&self.u_cover, 0);
        p.set_i32(&self.u_lumps, 1);
        gl.set_blend(BlendMode::Alpha);
        gl.set_depth(DepthMode::TestOnly);
        gl.set_cull(CullMode::None);
        for (rel_m, presence) in sheets.into_iter().filter(|s| s.1 > 0.0) {
            p.set_f32(&self.u_height_rel_m, rel_m);
            p.set_f32(&self.u_presence, presence);
            gl.draw_triangles(&self.vao, 0, self.vertices)?;
        }
        Ok(())
    }
}

/// Heights of the underside and the top against a camera `above_m` over the
/// cloud base, and how much of each shows: from between them both do, from
/// outside only the nearer.
fn seen_at(above_m: f64) -> [(f32, f32); 2] {
    let [low, high] = HEIGHTS_M;
    let middle = 0.5 * (low + high);
    [(low, above_m < high), (high, above_m > low)].map(|(sheet, seen)| {
        let rel = sheet - above_m;
        // One that is hidden behind the other fades before it goes.
        let hidden = ((rel.abs() - (high - middle)).max(0.0) / (middle - low)).min(1.0);
        let behind = (above_m - middle) * (sheet - middle) < 0.0;
        let t = (rel.abs() / HALF_DEPTH_M).min(1.0);
        let near = t * t * (3.0 - 2.0 * t);
        let shows = if behind { 1.0 - hidden } else { 1.0 };
        (rel as f32, if seen { (near * shows) as f32 } else { 0.0 })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sheet_is_the_underside_from_below_and_the_top_from_above() {
        assert_eq!(seen_at(-1_000.0), [(1_060.0, 1.0), (1_520.0, 0.0)]);
        assert_eq!(seen_at(1_520.0), [(-1_460.0, 0.0), (-1_000.0, 1.0)]);
        // Half way through, both are there.
        assert!(seen_at(290.0).iter().all(|s| s.1 > 0.9));
        // A sheet is gone before it would cut the view, and never jumps.
        assert_eq!(seen_at(60.0)[0].1, 0.0);
        assert_eq!(seen_at(520.0)[1].1, 0.0);
        for m in -300..900 {
            let (a, b) = (seen_at(f64::from(m)), seen_at(f64::from(m + 1)));
            assert!(
                a.iter().zip(b).all(|(a, b)| (a.1 - b.1).abs() < 0.03),
                "{m}"
            );
        }
    }
}
