//! Lit opaque-mesh pass (per-pixel "lite" lighting, camera-relative).

use glam::{Mat3, Mat4, Quat, Vec3, Vec4};
use sortie_gl::{BlendMode, CullMode, DepthMode, Gl, GlError, Program, ProgramDesc, Uniform};

use crate::color::Srgb8;
use crate::mesh::{ATTRIBUTE_BINDINGS, GpuMesh};
use crate::shaders;
use crate::sky::{SkyPalette, SkyView};

/// Near clip plane in metres. Close enough for a cockpit canopy frame.
pub const NEAR_PLANE_M: f32 = 0.25;
/// Far clip plane in metres for the current (pre-terrain) scenes.
pub const FAR_PLANE_M: f32 = 20_000.0;

/// Strength of the hemisphere ambient relative to the palette's sky
/// colours. Chosen so the sun-to-shade contrast of a lit matte surface is
/// about 3:1, typical of a clear day with some haze; at the first value
/// tried (0.9) shaded olive paint crushed to near black, losing the cool
/// shadow tone the art bible asks for.
const SKY_AMBIENT_SCALE: f32 = 1.3;
/// Fraction of the ground colour bounced back up into shadowed undersides.
const GROUND_BOUNCE: f32 = 0.55;

/// One mesh placed in the world.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshInstance {
    /// Position relative to the camera, in metres (Y up). Rendering is
    /// camera-relative (PLAN.md §4.2); callers subtract the camera position
    /// in f64 before converting to f32.
    pub position_rel_m: Vec3,
    /// Orientation.
    pub rotation: Quat,
}

impl MeshInstance {
    fn model_matrix(&self) -> Mat4 {
        Mat4::from_rotation_translation(self.rotation, self.position_rel_m)
    }
}

/// Projection times camera-relative view for `view`.
///
/// The camera sits at the origin (rendering is camera-relative). The view
/// matrix maps the camera basis to GL eye space (right = +X, up = +Y,
/// forward = -Z); the projection is the standard OpenGL perspective with
/// clip-space depth in `-1..=1`.
pub fn view_projection(view: &SkyView) -> Mat4 {
    let b = &view.camera;
    let (r, u, f) = (Vec3::from(b.right), Vec3::from(b.up), Vec3::from(b.forward));
    // Rows of the rotation are the camera axes; built column-major.
    let look = Mat4::from_cols(
        Vec4::new(r.x, u.x, -f.x, 0.0),
        Vec4::new(r.y, u.y, -f.y, 0.0),
        Vec4::new(r.z, u.z, -f.z, 0.0),
        Vec4::W,
    );
    let focal = 1.0 / (view.vertical_fov_rad * 0.5).tan();
    let (n, far) = (NEAR_PLANE_M, FAR_PLANE_M);
    let proj = Mat4::from_cols(
        Vec4::new(focal / view.aspect, 0.0, 0.0, 0.0),
        Vec4::new(0.0, focal, 0.0, 0.0),
        Vec4::new(0.0, 0.0, (far + n) / (n - far), -1.0),
        Vec4::new(0.0, 0.0, 2.0 * far * n / (n - far), 0.0),
    );
    proj * look
}

/// The lit mesh program and its uniforms.
#[derive(Debug)]
pub struct LitPass {
    program: Program,
    u_model: Uniform,
    u_normal_matrix: Uniform,
    u_view_proj: Uniform,
    u_sun_dir: Uniform,
    u_sun_color: Uniform,
    u_sky_ambient: Uniform,
    u_ground_ambient: Uniform,
    u_haze_color: Uniform,
    u_haze_density_per_m: Uniform,
}

impl LitPass {
    /// Compiles the lit program.
    pub fn new(gl: &Gl) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label: "lit",
            vertex: shaders::LIT_VERT,
            fragment: shaders::LIT_FRAG,
            attributes: ATTRIBUTE_BINDINGS,
            fragment_output: "frag_color",
        })?;
        Ok(Self {
            u_model: program.uniform("u_model"),
            u_normal_matrix: program.uniform("u_normal_matrix"),
            u_view_proj: program.uniform("u_view_proj"),
            u_sun_dir: program.uniform("u_sun_dir"),
            u_sun_color: program.uniform("u_sun_color"),
            u_sky_ambient: program.uniform("u_sky_ambient"),
            u_ground_ambient: program.uniform("u_ground_ambient"),
            u_haze_color: program.uniform("u_haze_color"),
            u_haze_density_per_m: program.uniform("u_haze_density_per_m"),
            program,
        })
    }

    /// Sets per-frame state and uniforms shared by every mesh this frame.
    pub fn begin(&self, gl: &Gl, view: &SkyView, palette: &SkyPalette) {
        let p = &self.program;
        p.bind();
        p.set_mat4(&self.u_view_proj, &view_projection(view).to_cols_array());
        p.set_vec3(&self.u_sun_dir, view.sun_dir);
        p.set_vec3(&self.u_sun_color, palette.sun.to_linear());
        let lighting = HemisphereLight::from_palette(palette);
        p.set_vec3(&self.u_sky_ambient, lighting.sky);
        p.set_vec3(&self.u_ground_ambient, lighting.ground);
        p.set_vec3(&self.u_haze_color, palette.horizon.to_linear());
        p.set_f32(&self.u_haze_density_per_m, palette.haze_density_per_m);
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);
        gl.set_cull(CullMode::Back);
    }

    /// Draws one mesh instance. Call after [`LitPass::begin`].
    pub fn draw(&self, gl: &Gl, mesh: &GpuMesh, instance: &MeshInstance) -> Result<(), GlError> {
        let model = instance.model_matrix();
        let normal = Mat3::from_mat4(model).inverse().transpose();
        self.program.set_mat4(&self.u_model, &model.to_cols_array());
        self.program
            .set_mat3(&self.u_normal_matrix, &normal.to_cols_array());
        mesh.draw(gl)
    }
}

/// Hemisphere ambient derived from a sky palette: the average sky colour
/// from above, warm ground bounce from below.
#[derive(Debug, Clone, Copy, PartialEq)]
struct HemisphereLight {
    sky: [f32; 3],
    ground: [f32; 3],
}

impl HemisphereLight {
    fn from_palette(palette: &SkyPalette) -> Self {
        let avg = |a: Srgb8, b: Srgb8| {
            let (a, b) = (a.to_linear(), b.to_linear());
            std::array::from_fn(|i| 0.5 * (a[i] + b[i]) * SKY_AMBIENT_SCALE)
        };
        let ground = palette.ground.to_linear();
        let sun = palette.sun.to_linear();
        Self {
            sky: avg(palette.zenith, palette.horizon),
            // Bounce light is the ground albedo lit by the sun.
            ground: std::array::from_fn(|i| ground[i] * sun[i] * GROUND_BOUNCE),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::{CameraBasis, direction};

    fn view() -> SkyView {
        SkyView {
            camera: CameraBasis::from_heading_pitch(0.4, 0.1),
            vertical_fov_rad: 0.9,
            aspect: 16.0 / 9.0,
            camera_altitude_m: 1000.0,
            sun_dir: direction(0.5, 0.4),
        }
    }

    #[test]
    fn point_ahead_projects_to_screen_centre() {
        let v = view();
        let ahead = Vec3::from(v.camera.forward) * 50.0;
        let clip = view_projection(&v) * ahead.extend(1.0);
        let ndc = clip.truncate() / clip.w;
        assert!(ndc.x.abs() < 1e-5 && ndc.y.abs() < 1e-5);
        assert!(ndc.z > -1.0 && ndc.z < 1.0);
    }

    #[test]
    fn near_and_far_planes_map_to_clip_bounds() {
        let v = view();
        let f = Vec3::from(v.camera.forward);
        let vp = view_projection(&v);
        let z = |d: f32| {
            let c = vp * (f * d).extend(1.0);
            c.z / c.w
        };
        assert!((z(NEAR_PLANE_M) + 1.0).abs() < 1e-4);
        assert!((z(FAR_PLANE_M) - 1.0).abs() < 1e-3);
        // Behind the camera is clipped (w < 0).
        assert!((vp * (-f).extend(1.0)).w < 0.0);
    }

    #[test]
    fn camera_right_and_up_map_to_positive_ndc() {
        let v = view();
        let f = Vec3::from(v.camera.forward) * 50.0;
        let vp = view_projection(&v);
        let ndc = |p: Vec3| {
            let c = vp * p.extend(1.0);
            c.truncate() / c.w
        };
        assert!(ndc(f + Vec3::from(v.camera.right)).x > 0.0);
        assert!(ndc(f + Vec3::from(v.camera.up)).y > 0.0);
    }

    #[test]
    fn hemisphere_ambient_is_cool_above_and_warm_below() {
        let l = HemisphereLight::from_palette(&SkyPalette::TEMPERATE_MORNING);
        assert!(l.sky[2] > l.sky[0], "sky ambient should be bluish");
        assert!(
            l.ground[1] > l.ground[2],
            "ground bounce should be warm/green"
        );
        assert!(l.ground.iter().sum::<f32>() < l.sky.iter().sum::<f32>());
    }
}
