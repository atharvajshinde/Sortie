//! Lit opaque-mesh pass (per-pixel "lite" lighting, camera-relative).

use glam::{Mat3, Mat4, Quat, Vec3, Vec4};
use sortie_gl::{BlendMode, CullMode, DepthMode, Gl, GlError, Program, ProgramDesc, Uniform};

use crate::atmosphere::AtmosphereUniforms;
use crate::mesh::{ATTRIBUTE_BINDINGS, GpuMesh};
use crate::shaders;
use crate::sky::{SkyPalette, SkyView};

/// Near clip plane in metres. Close enough for a cockpit canopy frame.
pub const NEAR_PLANE_M: f32 = 0.25;
/// Far clip plane in metres for terrain and long-range jet flight (covers the
/// 232 km diagonal of the 163.84 km Sierra map without clipping distant ridges).
pub const FAR_PLANE_M: f32 = 240_000.0;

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

/// Projection times camera-relative view for `view` using default near/far planes.
pub fn view_projection(view: &SkyView) -> Mat4 {
    view_projection_with_planes(view, NEAR_PLANE_M, FAR_PLANE_M)
}

/// Projection times camera-relative view for `view` with explicit clip planes.
///
/// The camera sits at the origin (rendering is camera-relative). The view
/// matrix maps the camera basis to GL eye space (right = +X, up = +Y,
/// forward = -Z); the projection is the standard OpenGL perspective with
/// clip-space depth in `-1..=1`.
pub fn view_projection_with_planes(view: &SkyView, near_m: f32, far_m: f32) -> Mat4 {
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
    let proj = Mat4::from_cols(
        Vec4::new(focal / view.aspect, 0.0, 0.0, 0.0),
        Vec4::new(0.0, focal, 0.0, 0.0),
        Vec4::new(0.0, 0.0, (far_m + near_m) / (near_m - far_m), -1.0),
        Vec4::new(0.0, 0.0, 2.0 * far_m * near_m / (near_m - far_m), 0.0),
    );
    proj * look
}

/// The lit mesh program and its uniforms.
#[derive(Debug)]
pub struct LitPass {
    program: Program,
    atmo: AtmosphereUniforms,
    u_model: Uniform,
    u_normal_matrix: Uniform,
    u_view_proj: Uniform,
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
        let atmo = AtmosphereUniforms::new(&program);
        Ok(Self {
            atmo,
            u_model: program.uniform("u_model"),
            u_normal_matrix: program.uniform("u_normal_matrix"),
            u_view_proj: program.uniform("u_view_proj"),
            program,
        })
    }

    /// Sets per-frame state and uniforms shared by every mesh this frame.
    pub fn begin(
        &self,
        gl: &Gl,
        view: &SkyView,
        palette: &SkyPalette,
        ground_linear: [f32; 3],
        view_proj: Mat4,
    ) {
        let p = &self.program;
        p.bind();
        p.set_mat4(&self.u_view_proj, &view_proj.to_cols_array());
        self.atmo.apply(p, view, palette, ground_linear);
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);
        gl.set_cull(CullMode::Back);
    }

    /// Draws one mesh instance. Call after [`LitPass::begin`].
    pub fn draw(&self, gl: &Gl, mesh: &GpuMesh, instance: &MeshInstance) -> Result<(), GlError> {
        self.place(instance.position_rel_m, instance.rotation);
        mesh.draw(gl)
    }

    /// Places what is drawn next. Call after [`LitPass::begin`].
    pub(crate) fn place(&self, position_rel_m: Vec3, rotation: Quat) {
        let at = MeshInstance {
            position_rel_m,
            rotation,
        };
        let model = at.model_matrix();
        let normal = Mat3::from_mat4(model).inverse().transpose();
        self.program.set_mat4(&self.u_model, &model.to_cols_array());
        self.program
            .set_mat3(&self.u_normal_matrix, &normal.to_cols_array());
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
}
