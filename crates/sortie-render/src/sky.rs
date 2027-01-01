//! Sky, distant-plain background pass and sky environment cubemap.

use sortie_gl::{
    BlendMode, CUBE_FACES, CubeTarget, CullMode, DepthMode, Gl, GlError, Program, ProgramDesc,
    Uniform, VertexArray, Viewport,
};

use crate::air::{AirLight, PLAIN_FLAT_M};
use crate::atmosphere::AtmosphereUniforms;
use crate::camera::CameraBasis;
use crate::color::Srgb8;
use crate::sea::{GroundLook, Sea, WAVES_UNIT};
use crate::shaders;
use crate::sky_model::EARTH_RADIUS_M;

/// Resolution of each face of the baked sky environment cubemap.
pub const SKY_CUBE_SIZE: u32 = 64;

/// What is authored about the air of one theatre. Its colours follow from
/// the physics in [`crate::sky_model`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkyPalette {
    /// Albedo of distant ground before lighting and haze.
    pub ground: Srgb8,
    /// Extinction by haze alone at sea level in 1/m. Clean air adds about
    /// 1.4e-5; visibility (Koschmieder, 2% contrast) is 3.912 / the sum.
    pub haze_density_per_m: f32,
    /// Exponential scale height of the haze layer in metres.
    pub haze_scale_height_m: f32,
    /// This frame's light, filled in by the renderer.
    pub light: AirLight,
}

impl SkyPalette {
    fn new(ground: Srgb8, haze_density_per_m: f32, haze_scale_height_m: f32) -> Self {
        Self {
            ground,
            haze_density_per_m,
            haze_scale_height_m,
            light: AirLight::default(),
        }
    }

    /// Temperate Europe in summer: green-olive farmland, light haze and
    /// about 60 km visibility at sea level.
    pub fn temperate() -> Self {
        Self::new(Srgb8::new(84, 98, 64), 5.0e-5, 1_500.0)
    }

    /// Eastern Sierra and Owens Valley: clear desert air, about 110 km
    /// visibility at sea level.
    pub fn sierra() -> Self {
        Self::new(Srgb8::new(136, 130, 116), 2.2e-5, 2_000.0)
    }

    /// Norwegian coast in clean Arctic air: about 85 km visibility at sea
    /// level. The haze adds up to an optical depth of 0.048, measured at
    /// ALOMAR, Andenes, on clear days of July 2005 (the yearly mean is about
    /// 0.1). ESTIMATED: how fast it thins out with height.
    pub fn nordic() -> Self {
        Self::new(Srgb8::new(40, 62, 74), 3.2e-5, 1_500.0)
    }

    /// Kashmir valley and the high range. ESTIMATED: about 100 km visibility
    /// on the valley floor at 1,600 m after rain, and much more above it. The
    /// density is that at sea level, as in the others.
    pub fn kashmir() -> Self {
        Self::new(Srgb8::new(122, 116, 98), 5.0e-5, 1_800.0)
    }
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
    u_disc_color: Uniform,
    u_plain_km: Uniform,
    u_waves: Uniform,
    u_sea_time_s: Uniform,
    u_sea_eye: Uniform,
}

/// The sea beyond the map, as the sky pass draws it.
#[derive(Debug, Clone, Copy)]
pub struct SeaBeyond<'a> {
    /// Its waves.
    pub sea: &'a Sea,
    /// Time that moves them, seconds.
    pub time_s: f32,
    /// Camera x and z, world metres.
    pub eye_xz_m: [f32; 2],
}

impl SkyPass {
    /// Compiles the sky program with a plain below the horizon.
    pub fn new(gl: &Gl) -> Result<Self, GlError> {
        Self::compile(gl, "sky", shaders::SKY_FRAG)
    }

    /// Compiles the sky program with the sea of `look` below the horizon.
    pub fn with_sea(gl: &Gl, look: GroundLook) -> Result<Self, GlError> {
        let fragment = format!("{}{}", look.defines(), shaders::SKY_SEA_FRAG);
        Self::compile(gl, "sky-sea", &fragment)
    }

    fn compile(gl: &Gl, label: &'static str, fragment: &str) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label,
            vertex: shaders::FULLSCREEN_VERT,
            fragment,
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
            u_disc_color: program.uniform("u_disc_color"),
            u_plain_km: program.uniform("u_plain_km"),
            u_waves: program.uniform("u_waves"),
            u_sea_time_s: program.uniform("u_sea_time_s"),
            u_sea_eye: program.uniform("u_sea_eye"),
            program,
        })
    }

    /// Draws the sky and distant plain over uncovered pixels (at the far depth
    /// plane, using `DepthMode::TestOnly` so early-Z skips pixels already drawn
    /// by opaque terrain or meshes). `beyond` goes with [`Self::with_sea`].
    pub fn draw(
        &self,
        gl: &Gl,
        view: &SkyView,
        palette: &SkyPalette,
        plain_albedo_linear: [f32; 3],
        plain_y_m: f32,
        beyond: Option<SeaBeyond<'_>>,
    ) -> Result<(), GlError> {
        let p = &self.program;
        p.bind();
        if let Some(b) = beyond {
            b.sea.bind()?;
            p.set_i32(&self.u_waves, WAVES_UNIT as i32);
            p.set_f32(&self.u_sea_time_s, b.time_s);
            p.set_vec2(&self.u_sea_eye, b.eye_xz_m);
        }
        self.atmo
            .apply_to_land(p, view, palette, plain_albedo_linear);
        let tan_v = (view.vertical_fov_rad * 0.5).tan();
        p.set_vec2(&self.u_tan_half_fov, [tan_v * view.aspect, tan_v]);
        p.set_vec3(&self.u_cam_right, view.camera.right);
        p.set_vec3(&self.u_cam_up, view.camera.up);
        p.set_vec3(&self.u_cam_forward, view.camera.forward);
        p.set_vec3(&self.u_plain_albedo, plain_albedo_linear);
        p.set_f32(&self.u_plain_y_m, plain_y_m);
        p.set_vec2(
            &self.u_plain_km,
            [PLAIN_FLAT_M / 1_000.0, EARTH_RADIUS_M / 1_000.0],
        );
        p.set_vec3(&self.u_disc_color, palette.light.disc);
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
            .apply_to_land(p, &probe_view, palette, plain_albedo_linear);
        p.set_vec2(&self.u_tan_half_fov, [1.0, 1.0]);
        p.set_vec3(&self.u_plain_albedo, plain_albedo_linear);
        p.set_f32(&self.u_plain_y_m, plain_y_m);
        p.set_vec2(
            &self.u_plain_km,
            [PLAIN_FLAT_M / 1_000.0, EARTH_RADIUS_M / 1_000.0],
        );
        p.set_vec3(&self.u_disc_color, palette.light.disc);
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
