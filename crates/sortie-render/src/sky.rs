//! Analytic sky and distant-haze background pass.

use sortie_gl::{
    BlendMode, CullMode, DepthMode, Gl, GlError, Program, ProgramDesc, Uniform, VertexArray,
};

use crate::camera::CameraBasis;
use crate::color::Srgb8;
use crate::shaders;

/// Colours and haze parameters for one sky preset (one theatre and time of
/// day). Values are authored in sRGB and documented in `docs/art-bible.md`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkyPalette {
    /// Sky colour straight up.
    pub zenith: Srgb8,
    /// Sky colour at the horizon, away from the sun's glow.
    pub horizon: Srgb8,
    /// Sunlight colour (disc and glow tint).
    pub sun: Srgb8,
    /// Lit albedo of distant ground before haze.
    pub ground: Srgb8,
    /// Haze extinction coefficient in 1/m. Visibility (Koschmieder,
    /// 2% contrast) is about `3.912 / density`.
    pub haze_density_per_m: f32,
}

impl SkyPalette {
    /// Temperate Europe, late-morning summer light: a slightly desaturated,
    /// period-film blue overhead, a warm milky haze band at the horizon and
    /// muted green-olive farmland. See `docs/art-bible.md`.
    pub const TEMPERATE_MORNING: Self = Self {
        zenith: Srgb8::new(52, 92, 150),
        horizon: Srgb8::new(190, 205, 212),
        sun: Srgb8::new(255, 240, 214),
        ground: Srgb8::new(68, 84, 54),
        // About 45 km visibility: a clear summer day with some haze.
        haze_density_per_m: 3.912 / 45_000.0,
    };
}

/// Where the sky is viewed from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkyView {
    /// Camera orientation.
    pub camera: CameraBasis,
    /// Vertical field of view in radians.
    pub vertical_fov_rad: f32,
    /// Viewport width / height.
    pub aspect: f32,
    /// Camera height above the (flat) distant ground in metres.
    pub camera_altitude_m: f32,
    /// Unit vector towards the sun, Y up.
    pub sun_dir: [f32; 3],
}

/// Full-screen sky pass. One draw call, three vertices.
#[derive(Debug)]
pub struct SkyPass {
    program: Program,
    vao: VertexArray,
    u_tan_half_fov: Uniform,
    u_cam_right: Uniform,
    u_cam_up: Uniform,
    u_cam_forward: Uniform,
    u_sun_dir: Uniform,
    u_zenith: Uniform,
    u_horizon: Uniform,
    u_sun_color: Uniform,
    u_ground: Uniform,
    u_camera_altitude_m: Uniform,
    u_haze_density_per_m: Uniform,
}

impl SkyPass {
    /// Compiles the sky program.
    pub fn new(gl: &Gl) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label: "sky",
            vertex: shaders::FULLSCREEN_VERT,
            fragment: shaders::SKY_FRAG,
            attributes: &[],
            fragment_output: "frag_color",
        })?;
        Ok(Self {
            vao: gl.create_empty_vertex_array()?,
            u_tan_half_fov: program.uniform("u_tan_half_fov"),
            u_cam_right: program.uniform("u_cam_right"),
            u_cam_up: program.uniform("u_cam_up"),
            u_cam_forward: program.uniform("u_cam_forward"),
            u_sun_dir: program.uniform("u_sun_dir"),
            u_zenith: program.uniform("u_zenith"),
            u_horizon: program.uniform("u_horizon"),
            u_sun_color: program.uniform("u_sun_color"),
            u_ground: program.uniform("u_ground"),
            u_camera_altitude_m: program.uniform("u_camera_altitude_m"),
            u_haze_density_per_m: program.uniform("u_haze_density_per_m"),
            program,
        })
    }

    /// Draws the sky over the whole viewport.
    pub fn draw(&self, gl: &Gl, view: &SkyView, palette: &SkyPalette) -> Result<(), GlError> {
        let p = &self.program;
        let tan_v = (view.vertical_fov_rad * 0.5).tan();
        p.set_vec2(&self.u_tan_half_fov, [tan_v * view.aspect, tan_v]);
        p.set_vec3(&self.u_cam_right, view.camera.right);
        p.set_vec3(&self.u_cam_up, view.camera.up);
        p.set_vec3(&self.u_cam_forward, view.camera.forward);
        p.set_vec3(&self.u_sun_dir, view.sun_dir);
        p.set_vec3(&self.u_zenith, palette.zenith.to_linear());
        p.set_vec3(&self.u_horizon, palette.horizon.to_linear());
        p.set_vec3(&self.u_sun_color, palette.sun.to_linear());
        p.set_vec3(&self.u_ground, palette.ground.to_linear());
        p.set_f32(&self.u_camera_altitude_m, view.camera_altitude_m);
        p.set_f32(&self.u_haze_density_per_m, palette.haze_density_per_m);
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::Disabled);
        gl.set_cull(CullMode::None);
        p.bind();
        gl.draw_triangles(&self.vao, 0, 3)
    }
}
