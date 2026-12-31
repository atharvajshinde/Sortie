//! Shafts of sunlight through broken cloud, on High. A half-size picture is
//! marched through the map of cloud tops and the depth of the opaque scene,
//! then blended in: brighter where a gap lets the sun into the haze, darker
//! under a cloud. On average it changes nothing.

use glam::DVec2;
use sortie_gl::{
    BlendMode, CullMode, DepthMode, Gl, GlError, Program, ProgramDesc, RenderTarget, Texture2d,
    Uniform, VertexArray, Viewport,
};

use crate::atmosphere::AtmosphereUniforms;
use crate::lit::{FAR_PLANE_M, NEAR_PLANE_M};
use crate::scene::Scene;
use crate::shaders;
use crate::sun_map::low_sun_fade;

const FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/light_shafts.frag"),
);
const JOIN_FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/light_shafts_join.frag"),
);
/// How strongly shafts show. ESTIMATED: set by eye.
const STRENGTH: f32 = 11.0;
/// The shafts begin this far above the cloud base, metres.
const ABOVE_BASE_M: f64 = 120.0;

/// The clouds that the sun shines past.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ShaftClouds<'a> {
    /// Their map, red the root of how high they reach.
    pub tops: &'a Texture2d,
    /// Its corner in the clouds' frame, and its side, metres.
    pub map: (DVec2, f64),
    pub base_m: f64,
    /// Share of the sky that they cover.
    pub cover: f32,
}

/// The pass on the GPU.
#[derive(Debug)]
pub(crate) struct LightShafts {
    march: Program,
    march_atmo: AtmosphereUniforms,
    join: Program,
    join_atmo: AtmosphereUniforms,
    vao: VertexArray,
    half: Option<RenderTarget>,
    u_tan_half_fov: Uniform,
    u_cam_right: Uniform,
    u_cam_up: Uniform,
    u_cam_forward: Uniform,
    u_cam_xz: Uniform,
    u_map: Uniform,
    u_shafts: Uniform,
    u_tops: Uniform,
    u_depth: Uniform,
    u_uv_scale: Uniform,
    u_planes: Uniform,
    u_picture: Uniform,
    u_texel: Uniform,
}

/// How strongly shafts show in `scene` under this share of cloud: most when
/// half the sky is covered, and not with the sun near the horizon.
fn strength(scene: &Scene, cover: f32) -> f32 {
    let broken = (4.0 * cover * (1.0 - cover)).clamp(0.0, 1.0);
    let day = 1.0 - scene.palette.light.night;
    STRENGTH * broken * low_sun_fade(scene.view.sun_dir[1]) * day
}

impl LightShafts {
    pub(crate) fn new(gl: &Gl) -> Result<Self, GlError> {
        let program = |label, fragment| {
            gl.create_program(&ProgramDesc {
                label,
                vertex: shaders::FULLSCREEN_VERT,
                fragment,
                attributes: &[],
                fragment_output: "frag_color",
            })
        };
        let march = program("light-shafts", FRAG)?;
        let join = program("light-shafts-join", JOIN_FRAG)?;
        Ok(Self {
            march_atmo: AtmosphereUniforms::new(&march),
            join_atmo: AtmosphereUniforms::new(&join),
            vao: gl.create_empty_vertex_array()?,
            half: None,
            u_tan_half_fov: march.uniform("u_tan_half_fov"),
            u_cam_right: march.uniform("u_cam_right"),
            u_cam_up: march.uniform("u_cam_up"),
            u_cam_forward: march.uniform("u_cam_forward"),
            u_cam_xz: march.uniform("u_cam_xz"),
            u_map: march.uniform("u_map"),
            u_shafts: march.uniform("u_shafts"),
            u_tops: march.uniform("u_tops"),
            u_depth: march.uniform("u_depth"),
            u_uv_scale: march.uniform("u_uv_scale"),
            u_planes: march.uniform("u_planes"),
            u_picture: join.uniform("u_shaft_picture"),
            u_texel: join.uniform("u_texel"),
            march,
            join,
        })
    }

    /// Draws the shafts into the bound target, a picture of `size` pixels.
    /// `opaque` is the target that holds the depth of the solid scene.
    pub(crate) fn draw(
        &mut self,
        gl: &Gl,
        scene: &Scene,
        clouds: ShaftClouds<'_>,
        opaque: &RenderTarget,
        ground_linear: [f32; 3],
        size: (u32, u32),
    ) -> Result<(), GlError> {
        let strength = strength(scene, clouds.cover);
        if strength <= 0.01 {
            return Ok(());
        }
        let (w, h) = (size.0.div_ceil(2), size.1.div_ceil(2));
        let output = gl.current_target();
        let fits = |t: &RenderTarget| (t.width(), t.height()) == (w, h);
        let half = match self.half.take().filter(fits) {
            Some(t) => t,
            None => gl.create_render_target(w, h)?,
        };
        gl.bind_render_target(Some(&half));
        gl.set_viewport(Viewport::full(w, h))?;
        gl.clear_frame([0.0; 4]);
        let half = &*self.half.insert(half);

        let (p, view) = (&self.march, &scene.view);
        p.bind();
        self.march_atmo
            .apply(p, view, &scene.palette, ground_linear);
        let tan_v = (view.vertical_fov_rad * 0.5).tan();
        p.set_vec2(&self.u_tan_half_fov, [tan_v * view.aspect, tan_v]);
        p.set_vec3(&self.u_cam_right, view.camera.right);
        p.set_vec3(&self.u_cam_up, view.camera.up);
        p.set_vec3(&self.u_cam_forward, view.camera.forward);
        let cam = DVec2::new(scene.camera_pos_m.x, scene.camera_pos_m.z) - scene.clouds.drift_m;
        p.set_vec2(&self.u_cam_xz, cam.as_vec2().to_array());
        let (corner, side) = clouds.map;
        p.set_vec3(&self.u_map, [corner.x as f32, corner.y as f32, side as f32]);
        let base_m = (clouds.base_m + ABOVE_BASE_M) as f32;
        p.set_vec3(&self.u_shafts, [base_m, 1.0 - clouds.cover, strength]);
        let used = |part: u32, whole: u32| part as f32 / whole as f32;
        p.set_vec2(
            &self.u_uv_scale,
            [used(size.0, opaque.width()), used(size.1, opaque.height())],
        );
        p.set_vec2(&self.u_planes, [NEAR_PLANE_M, FAR_PLANE_M]);
        clouds.tops.bind(0)?;
        opaque.bind_depth(1)?;
        p.set_i32(&self.u_tops, 0);
        p.set_i32(&self.u_depth, 1);
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::Disabled);
        gl.set_cull(CullMode::None);
        gl.draw_triangles(&self.vao, 0, 3)?;

        gl.restore_target(output);
        gl.set_viewport(Viewport::full(size.0, size.1))?;
        let p = &self.join;
        p.bind();
        self.join_atmo.apply(p, view, &scene.palette, ground_linear);
        half.color().bind(0)?;
        p.set_i32(&self.u_picture, 0);
        p.set_vec2(&self.u_texel, [1.0 / w as f32, 1.0 / h as f32]);
        gl.set_blend(BlendMode::Alpha);
        gl.draw_triangles(&self.vao, 0, 3)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::TestScene;

    #[test]
    fn shafts_need_gaps_between_clouds_and_a_sun() {
        let mut scene = TestScene::Terrain.frame(0.0, 640, 360);
        assert!(strength(&scene, 0.5) > 1.0);
        assert_eq!(strength(&scene, 0.0), 0.0);
        assert_eq!(strength(&scene, 1.0), 0.0);
        scene.view.sun_dir = [1.0, 0.03, 0.0];
        assert_eq!(strength(&scene, 0.5), 0.0);
    }
}
