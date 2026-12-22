//! Analytic sky, distant-plain background pass and sky environment cubemap.

use sortie_gl::{
    BlendMode, CUBE_FACES, CubeTarget, CullMode, DepthMode, Gl, GlError, Program, ProgramDesc,
    Uniform, VertexArray, Viewport,
};

use crate::atmosphere::AtmosphereUniforms;
use crate::camera::CameraBasis;
use crate::color::Srgb8;
use crate::shaders;

/// Resolution of each face of the baked sky environment cubemap (PLAN.md §5.3.5).
pub const SKY_CUBE_SIZE: u32 = 64;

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
    /// Albedo of distant ground before lighting and haze.
    pub ground: Srgb8,
    /// Sea-level haze extinction coefficient in 1/m. Visibility (Koschmieder,
    /// 2% contrast) is about `3.912 / density`.
    pub haze_density_per_m: f32,
    /// Exponential scale height of the haze layer in metres.
    pub haze_scale_height_m: f32,
    /// How far distant haze meets the sky colour at the horizon: 0 leaves
    /// the ground haze a little darker, 1 blends the horizon away.
    pub horizon_blend: f32,
}

impl SkyPalette {
    /// The High tier's air: clearer, with a deeper blue overhead, so far
    /// ridges keep their colour, and no visible seam at the horizon.
    pub fn clear_air(self) -> Self {
        let deepen = |c: Srgb8, k: [f32; 3]| {
            Srgb8(std::array::from_fn(|i| {
                (f32::from(c.0[i]) * k[i]).round().clamp(0.0, 255.0) as u8
            }))
        };
        Self {
            zenith: deepen(self.zenith, [0.72, 0.88, 1.0]),
            horizon: deepen(self.horizon, [0.93, 0.98, 1.02]),
            haze_density_per_m: self.haze_density_per_m * 0.62,
            horizon_blend: 1.0,
            ..self
        }
    }

    /// Temperate Europe, late-morning summer light: deep clear sky blue
    /// overhead, luminous haze band at the horizon and natural green-olive
    /// farmland. See `docs/art-bible.md`.
    pub const TEMPERATE_MORNING: Self = Self {
        zenith: Srgb8::new(52, 92, 150),
        horizon: Srgb8::new(190, 205, 212),
        sun: Srgb8::new(255, 240, 214),
        ground: Srgb8::new(84, 98, 64),
        // About 45 km visibility at sea level: a clear summer day with light haze.
        haze_density_per_m: 3.912 / 45_000.0,
        haze_scale_height_m: 2200.0,
        horizon_blend: 0.0,
    };

    /// High-altitude Eastern Sierra / Owens Valley crisp morning air: deep
    /// mountain cobalt overhead, luminous warm-clean high-desert horizon haze,
    /// long 70 km visibility suited to supersonic jet ops over 4,400 m peaks.
    pub const SIERRA_MORNING: Self = Self {
        zenith: Srgb8::new(38, 78, 146),
        horizon: Srgb8::new(192, 208, 220),
        sun: Srgb8::new(255, 242, 218),
        ground: Srgb8::new(136, 130, 116),
        haze_density_per_m: 3.912 / 70_000.0,
        haze_scale_height_m: 2800.0,
        horizon_blend: 0.0,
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
    /// Camera altitude above sea level in metres.
    pub camera_altitude_m: f32,
    /// Unit vector towards the sun, Y up.
    pub sun_dir: [f32; 3],
}

/// Camera bases for the 6 GL cubemap faces (+X, -X, +Y, -Y, +Z, -Z).
/// Matches OpenGL spec Table 8.19 so `texture(u_sky_cube, dir)` returns
/// the exact sky radiance along `dir`.
const CUBE_FACE_BASES: [CameraBasis; CUBE_FACES] = [
    // +X: sc = -z, tc = -y
    CameraBasis {
        right: [0.0, 0.0, -1.0],
        up: [0.0, -1.0, 0.0],
        forward: [1.0, 0.0, 0.0],
    },
    // -X: sc = +z, tc = -y
    CameraBasis {
        right: [0.0, 0.0, 1.0],
        up: [0.0, -1.0, 0.0],
        forward: [-1.0, 0.0, 0.0],
    },
    // +Y: sc = +x, tc = +z
    CameraBasis {
        right: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        forward: [0.0, 1.0, 0.0],
    },
    // -Y: sc = +x, tc = -z
    CameraBasis {
        right: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, -1.0],
        forward: [0.0, -1.0, 0.0],
    },
    // +Z: sc = +x, tc = -y
    CameraBasis {
        right: [1.0, 0.0, 0.0],
        up: [0.0, -1.0, 0.0],
        forward: [0.0, 0.0, 1.0],
    },
    // -Z: sc = -x, tc = -y
    CameraBasis {
        right: [-1.0, 0.0, 0.0],
        up: [0.0, -1.0, 0.0],
        forward: [0.0, 0.0, -1.0],
    },
];

/// Full-screen sky pass. One draw call, three vertices.
#[derive(Debug)]
pub struct SkyPass {
    program: Program,
    vao: VertexArray,
    atmo: AtmosphereUniforms,
    u_tan_half_fov: Uniform,
    u_cam_right: Uniform,
    u_cam_up: Uniform,
    u_cam_forward: Uniform,
    u_plain_albedo: Uniform,
    u_plain_y_m: Uniform,
    u_sun_disc: Uniform,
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
        let atmo = AtmosphereUniforms::new(&program);
        Ok(Self {
            vao: gl.create_empty_vertex_array()?,
            atmo,
            u_tan_half_fov: program.uniform("u_tan_half_fov"),
            u_cam_right: program.uniform("u_cam_right"),
            u_cam_up: program.uniform("u_cam_up"),
            u_cam_forward: program.uniform("u_cam_forward"),
            u_plain_albedo: program.uniform("u_plain_albedo"),
            u_plain_y_m: program.uniform("u_plain_y_m"),
            u_sun_disc: program.uniform("u_sun_disc"),
            program,
        })
    }

    /// Draws the sky and distant plain over uncovered pixels (at the far depth
    /// plane, using `DepthMode::TestOnly` so early-Z skips pixels already drawn
    /// by opaque terrain or meshes).
    pub fn draw(
        &self,
        gl: &Gl,
        view: &SkyView,
        palette: &SkyPalette,
        plain_albedo_linear: [f32; 3],
        plain_y_m: f32,
    ) -> Result<(), GlError> {
        let p = &self.program;
        p.bind();
        self.atmo.apply(p, view, palette, plain_albedo_linear);
        let tan_v = (view.vertical_fov_rad * 0.5).tan();
        p.set_vec2(&self.u_tan_half_fov, [tan_v * view.aspect, tan_v]);
        p.set_vec3(&self.u_cam_right, view.camera.right);
        p.set_vec3(&self.u_cam_up, view.camera.up);
        p.set_vec3(&self.u_cam_forward, view.camera.forward);
        p.set_vec3(&self.u_plain_albedo, plain_albedo_linear);
        p.set_f32(&self.u_plain_y_m, plain_y_m);
        p.set_f32(&self.u_sun_disc, 1.0);
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestOnly);
        gl.set_cull(CullMode::None);
        gl.draw_triangles(&self.vao, 0, 3)
    }

    /// Renders all 6 faces of the sky environment cubemap (without the hard sun
    /// disc, which would alias at 64x64; specular glints are analytic) and builds
    /// its mip chain.
    pub fn bake_cube(
        &self,
        gl: &Gl,
        target: &CubeTarget,
        view: &SkyView,
        palette: &SkyPalette,
        plain_albedo_linear: [f32; 3],
        plain_y_m: f32,
    ) -> Result<(), GlError> {
        let size = target.size();
        let p = &self.program;
        p.bind();
        let probe_view = SkyView {
            camera: CUBE_FACE_BASES[0],
            vertical_fov_rad: std::f32::consts::FRAC_PI_2,
            aspect: 1.0,
            camera_altitude_m: view.camera_altitude_m.max(plain_y_m + 50.0),
            sun_dir: view.sun_dir,
        };
        self.atmo
            .apply(p, &probe_view, palette, plain_albedo_linear);
        p.set_vec2(&self.u_tan_half_fov, [1.0, 1.0]);
        p.set_vec3(&self.u_plain_albedo, plain_albedo_linear);
        p.set_f32(&self.u_plain_y_m, plain_y_m);
        p.set_f32(&self.u_sun_disc, 0.0);
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::Disabled);
        gl.set_cull(CullMode::None);
        gl.set_viewport(Viewport::full(size, size))?;

        for (face, basis) in CUBE_FACE_BASES.iter().enumerate() {
            target.bind_face(face)?;
            p.set_vec3(&self.u_cam_right, basis.right);
            p.set_vec3(&self.u_cam_up, basis.up);
            p.set_vec3(&self.u_cam_forward, basis.forward);
            gl.draw_triangles(&self.vao, 0, 3)?;
        }
        target.finish()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn cube_face_bases_match_gl_sampling_convention() {
        // Test ray at (ndc_x, ndc_y) on each face against GL cubemap Table 8.19:
        // +X: (1, -t, -s), -X: (-1, -t, +s), +Y: (s, 1, t),
        // -Y: (s, -1, -t), +Z: (s, -t, 1), -Z: (-s, -t, -1).
        let (s, t) = (0.3_f32, -0.6_f32);
        let expected = [
            Vec3::new(1.0, -t, -s),
            Vec3::new(-1.0, -t, s),
            Vec3::new(s, 1.0, t),
            Vec3::new(s, -1.0, -t),
            Vec3::new(s, -t, 1.0),
            Vec3::new(-s, -t, -1.0),
        ];
        for (face, (basis, exp)) in CUBE_FACE_BASES.iter().zip(expected).enumerate() {
            let ray =
                Vec3::from(basis.forward) + s * Vec3::from(basis.right) + t * Vec3::from(basis.up);
            assert!(
                (ray - exp).length() < 1e-6,
                "face {face}: got {ray:?}, expected {exp:?}"
            );
        }
    }
}
