//! Sun shadows of who ejects, on Medium and High: on themselves, on the seat
//! and, once they are down, on the ground.
//!
//! The solid bodies of the nearest ejection are drawn once more from the sun
//! into a small depth map. The people shader looks up what it leaves of the
//! sun; one patch of ground per frame is darkened by the same map.

use glam::{Mat4, Vec2, Vec3};
use sortie_gl::{
    AttribKind, BlendMode, Buffer, BufferKind, BufferUsage, CullMode, DepthMode, DepthTarget, Gl,
    GlError, Program, ProgramDesc, Uniform, VertexArray, Viewport,
};

use crate::atmosphere::QualityTier;
use crate::people::{PeopleProgram, attr};
use crate::shaders;
use crate::sun_shadow::{FRAG, VERT, light_matrix};

/// Half the width of the map: a pilot in the seat, or lying, with the kit
/// beside them.
const RADIUS_M: f32 = 2.4;
/// Farther away nobody sees these shadows, metres.
const SEEN_M: f32 = 200.0;
/// The sun is down, as the sine of its height.
const SUN_GONE: f32 = -0.05;
/// The ground that a very low sun would shade is cut off, metres.
const LONGEST_M: f32 = 30.0;
/// Texture unit of the map; the pictures of the people have 0 and 1.
const UNIT: u32 = 2;

/// Ground near a pilot who is down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Ground {
    /// Under the hips, camera-relative metres.
    pub at: Vec3,
    /// Rise to the east and to the south for each metre.
    pub slope: Vec2,
}

/// What throws the shadow in this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Caster {
    pub middle: Vec3,
    pub ground: Option<Ground>,
}

/// The nearest of `all` that is worth a shadow.
pub(super) fn nearest(all: impl Iterator<Item = Caster>) -> Option<Caster> {
    all.filter(|c| c.middle.length() < SEEN_M)
        .min_by(|a, b| a.middle.length().total_cmp(&b.middle.length()))
}

/// Where the rays through the corners of the map meet the ground.
fn patch(c: Vec3, ground: Ground, sun: Vec3) -> Option<[Vec3; 4]> {
    let up = Vec3::new(-ground.slope.x, 1.0, -ground.slope.y);
    let falls = up.dot(sun);
    if falls < 0.02 {
        return None;
    }
    let to_sun = light_matrix(Vec3::ZERO, sun, RADIUS_M).inverse();
    let corner = |x: f32, y: f32| {
        let from = c + to_sun.transform_vector3(Vec3::new(x, y, 0.0));
        let way = (up.dot(from - ground.at - Vec3::Y * 0.03) / falls).min(LONGEST_M);
        from - sun * way
    };
    Some([
        corner(-1.0, -1.0),
        corner(1.0, -1.0),
        corner(1.0, 1.0),
        corner(-1.0, 1.0),
    ])
}

/// Map and programs.
#[derive(Debug)]
pub(super) struct FigureShadow {
    map: DepthTarget,
    cast: Program,
    cast_light: Uniform,
    cast_model: Uniform,
    ground: Program,
    ground_view_proj: Uniform,
    ground_tex: Uniform,
    ground_matrix: Uniform,
    ground_shade: Uniform,
    ground_radius_m: Uniform,
    vbo: Buffer,
    vao: VertexArray,
    lit_tex: Uniform,
    lit_matrix: Uniform,
    lit_on: Uniform,
    /// Camera-relative metres to clip space of the map, and who throws it.
    frame: Option<(Mat4, Caster)>,
}

impl FigureShadow {
    /// The program that draws the bodies looks into this map.
    pub(super) fn new(gl: &Gl, tier: QualityTier, lit: &PeopleProgram) -> Result<Self, GlError> {
        let cast = gl.create_program(&ProgramDesc {
            label: "figure-cast",
            vertex: VERT,
            fragment: FRAG,
            attributes: &[(0, "a_position")],
            fragment_output: "frag_color",
        })?;
        let ground = gl.create_program(&ProgramDesc {
            label: "figure-shadow",
            vertex: shaders::FIGURE_SHADOW_VERT,
            fragment: shaders::FIGURE_SHADOW_FRAG,
            attributes: &[(0, "a_position")],
            fragment_output: "frag_color",
        })?;
        let vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Stream)?;
        let place = [attr(0, 3, AttribKind::F32, 0)];
        let vao = gl.create_vertex_array(&vbo, None, 12, &place)?;
        Ok(Self {
            map: gl.create_depth_target(match tier {
                QualityTier::High => 2048,
                QualityTier::Medium | QualityTier::Potato => 1024,
            })?,
            cast_light: cast.uniform("u_light"),
            cast_model: cast.uniform("u_model"),
            cast,
            ground_view_proj: ground.uniform("u_view_proj"),
            ground_tex: ground.uniform("u_shadow_tex"),
            ground_matrix: ground.uniform("u_shadow_matrix"),
            ground_shade: ground.uniform("u_shade"),
            ground_radius_m: ground.uniform("u_radius_m"),
            ground,
            vbo,
            vao,
            lit_tex: lit.program.uniform("u_shadow_tex"),
            lit_matrix: lit.program.uniform("u_shadow_matrix"),
            lit_on: lit.program.uniform("u_shadow_on"),
            frame: None,
        })
    }

    /// Draws `count` indices of the bodies from the sun. `size` is that of
    /// the picture, whose framebuffer and viewport are bound again after it.
    pub(super) fn cast(
        &mut self,
        gl: &Gl,
        caster: Option<Caster>,
        sun: Vec3,
        (bodies, count): (&VertexArray, usize),
        size: (u32, u32),
    ) -> Result<(), GlError> {
        self.frame = None;
        let Some(caster) = caster.filter(|_| sun.y > SUN_GONE) else {
            return Ok(());
        };
        let light = light_matrix(caster.middle, sun, RADIUS_M);
        let output = gl.current_target();
        gl.bind_depth_target(&self.map);
        gl.set_viewport(Viewport::full(self.map.size(), self.map.size()))?;
        gl.clear_frame([0.0; 4]);
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);
        gl.set_cull(CullMode::None);
        self.cast.bind();
        self.cast.set_mat4(&self.cast_light, &light.to_cols_array());
        self.cast
            .set_mat4(&self.cast_model, &Mat4::IDENTITY.to_cols_array());
        gl.draw_indexed_triangles(bodies, 0, count)?;
        gl.restore_target(output);
        gl.set_viewport(Viewport::full(size.0, size.1))?;
        self.frame = Some((light, caster));
        Ok(())
    }

    /// Hands the map to the bound program of the bodies.
    pub(super) fn apply(&self, lit: &PeopleProgram) -> Result<(), GlError> {
        self.map.bind_texture(UNIT)?;
        lit.program.set_i32(&self.lit_tex, UNIT as i32);
        let on = if self.frame.is_some() { 1.0 } else { 0.0 };
        lit.program.set_f32(&self.lit_on, on);
        if let Some((light, _)) = self.frame {
            lit.program
                .set_mat4(&self.lit_matrix, &to_texture(light).to_cols_array());
        }
        Ok(())
    }

    /// Darkens the ground by `shade`, a colour and its opacity.
    pub(super) fn draw_ground(
        &mut self,
        gl: &Gl,
        sun: Vec3,
        shade: [f32; 4],
        view_proj: Mat4,
    ) -> Result<(), GlError> {
        let Some((light, caster)) = self.frame.filter(|_| shade[3] > 0.01) else {
            return Ok(());
        };
        let Some([a, b, c, d]) = caster.ground.and_then(|g| patch(caster.middle, g, sun)) else {
            return Ok(());
        };
        let bytes: Vec<u8> = [a, b, c, a, c, d]
            .iter()
            .flat_map(|p| p.to_array())
            .flat_map(f32::to_le_bytes)
            .collect();
        self.vbo.upload(&bytes)?;
        let p = &self.ground;
        p.bind();
        p.set_mat4(&self.ground_view_proj, &view_proj.to_cols_array());
        p.set_mat4(&self.ground_matrix, &to_texture(light).to_cols_array());
        p.set_vec4(&self.ground_shade, shade);
        p.set_f32(&self.ground_radius_m, RADIUS_M);
        self.map.bind_texture(UNIT)?;
        p.set_i32(&self.ground_tex, UNIT as i32);
        gl.set_cull(CullMode::None);
        gl.set_depth(DepthMode::TestOnly);
        gl.set_blend(BlendMode::Alpha);
        gl.draw_triangles(&self.vao, 0, 6)
    }
}

/// Clip space of the map to where its texels are.
fn to_texture(light: Mat4) -> Mat4 {
    Mat4::from_translation(Vec3::splat(0.5)) * Mat4::from_scale(Vec3::splat(0.5)) * light
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_patch_lies_on_the_slope_down_sun_of_the_body() {
        let sun = Vec3::new(0.6, 0.5, 0.2).normalize();
        let ground = Ground {
            at: Vec3::new(3.0, -2.0, -9.0),
            slope: Vec2::new(0.1, -0.05),
        };
        let hips = ground.at + Vec3::Y;
        let corners = patch(hips, ground, sun).expect("the sun is up");
        for c in corners {
            let d = c - ground.at;
            let rise = d.x * ground.slope.x + d.z * ground.slope.y;
            assert!((d.y - rise - 0.03).abs() < 1e-3, "{c}");
        }
        let middle = corners.iter().sum::<Vec3>() / 4.0 - ground.at;
        assert!(middle.x < 0.0 && middle.z < 0.0, "{middle}");
        // Its corners are those of the map.
        let light = light_matrix(hips, sun, RADIUS_M);
        for c in corners {
            let p = light.project_point3(c);
            assert!((p.x.abs() - 1.0).abs() < 1e-3 && (p.y.abs() - 1.0).abs() < 1e-3);
        }
    }

    #[test]
    fn no_patch_on_a_slope_that_the_sun_does_not_reach() {
        let ground = Ground {
            at: Vec3::ZERO,
            slope: Vec2::new(-1.0, 0.0),
        };
        let sun = Vec3::new(-1.0, 0.3, 0.0).normalize();
        assert_eq!(patch(Vec3::Y, ground, sun), None);
    }

    #[test]
    fn the_nearest_ejection_throws_the_shadow() {
        let at = |z: f32| Caster {
            middle: Vec3::new(0.0, 0.0, z),
            ground: None,
        };
        assert_eq!(nearest([at(50.0), at(-20.0)].into_iter()), Some(at(-20.0)));
        assert_eq!(nearest([at(900.0)].into_iter()), None);
    }
}
