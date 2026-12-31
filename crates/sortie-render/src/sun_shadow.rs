//! High-tier sun shadow of the nearest low aircraft on the terrain.
//!
//! The aircraft is drawn from the sun into a small silhouette mask (an
//! orthographic view centred on the aircraft); the terrain shader projects
//! each ground point along the sun direction into that mask. Softening
//! grows with the distance behind the aircraft, as the sun's 0.53 degree
//! disc makes it, and the shadow fades out where the real umbra ends. One
//! extra draw of the aircraft into 256 x 256 texels and one terrain variant.

use glam::{Mat4, Vec3, Vec4};
use sortie_gl::{
    BlendMode, CullMode, DepthMode, DepthTarget, Gl, GlError, Program, ProgramDesc, RenderTarget,
    Texture2d, Uniform, Viewport,
};

use crate::aircraft::{AIRCRAFT_ATTRIBUTES, AircraftGpu, AircraftInstance, RIG_ATTRIBUTES};
use crate::atmosphere::QualityTier;
use crate::scene::Scene;
use crate::shaders;

pub(crate) const VERT: &str = include_str!("../../../data/shaders/ac_shadow.vert");
pub(crate) const FRAG: &str = include_str!("../../../data/shaders/ac_shadow.frag");

/// Mask resolution: about 10 cm per texel over a fighter.
const MASK_SIZE: u32 = 256;
/// Half-width of the mask in metres; covers a 19.4 m F-15 at any attitude.
const RADIUS_M: f32 = 12.5;
/// Height above ground below which a shadow is drawn. Above it the shadow
/// lies so far away that the umbra has gone.
const MAX_AGL_M: f32 = 600.0;
/// Sine of the sun height at which even a jet at altitude is out of the
/// sunlight, so its shadow can stop without a visible change.
const SUN_GONE: f32 = -0.05;
/// LOD with animated gear and surfaces, so the shadow matches the jet.
const CASTER_LOD: usize = 1;

/// Resolution of the self-shadow depth map: 1.2 cm per texel.
const SELF_SIZE: u32 = 2048;
/// Beyond this distance the jet is too small for its own shadow to show.
const SELF_MAX_M: f32 = 400.0;

/// The mask and how the terrain shader maps a camera-relative point into it.
#[derive(Debug, Clone, Copy)]
pub struct ShadowFrame {
    /// Camera-relative metres to mask clip space.
    pub light: Mat4,
    /// Aircraft centre, camera-relative metres.
    pub center_rel_m: Vec3,
    /// Mask half-width in metres.
    pub radius_m: f32,
}

/// Renders the aircraft shadow mask each frame on High.
#[derive(Debug)]
pub struct AircraftShadow {
    program: Program,
    u_light: Uniform,
    u_model: Uniform,
    rig_program: Program,
    rig_light: Uniform,
    rig_model: Uniform,
    rig_bones: Uniform,
    rig_flex: Uniform,
    target: RenderTarget,
    frame: Option<ShadowFrame>,
    self_map: DepthTarget,
    self_frame: Option<ShadowFrame>,
}

impl AircraftShadow {
    /// Compiles the mask program and allocates the mask.
    pub fn new(gl: &Gl) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label: "aircraft-shadow-mask",
            vertex: VERT,
            fragment: FRAG,
            attributes: AIRCRAFT_ATTRIBUTES,
            fragment_output: "frag_color",
        })?;
        let rig_program = gl.create_program(&ProgramDesc {
            label: "aircraft-shadow-mask-rig",
            vertex: &format!("{}{VERT}", shaders::BONES_VERT),
            fragment: FRAG,
            attributes: RIG_ATTRIBUTES,
            fragment_output: "frag_color",
        })?;
        Ok(Self {
            rig_light: rig_program.uniform("u_light"),
            rig_model: rig_program.uniform("u_model"),
            rig_bones: rig_program.uniform("u_bones"),
            rig_flex: rig_program.uniform("u_flex"),
            rig_program,
            u_light: program.uniform("u_light"),
            u_model: program.uniform("u_model"),
            program,
            target: gl.create_render_target(MASK_SIZE, MASK_SIZE)?,
            frame: None,
            self_map: gl.create_depth_target(SELF_SIZE)?,
            self_frame: None,
        })
    }

    /// Draws the mask for the nearest aircraft below `MAX_AGL_M`, or clears
    /// the shadow. Restores the caller's framebuffer, not its viewport.
    pub fn prepare(
        &mut self,
        gl: &Gl,
        fleet: &[AircraftGpu],
        scene: &Scene,
        tier: QualityTier,
    ) -> Result<(), GlError> {
        self.frame = None;
        self.self_frame = None;
        let sun = Vec3::from_array(scene.view.sun_dir).normalize_or_zero();
        if tier != QualityTier::High || sun.y <= SUN_GONE {
            return Ok(());
        }
        self.prepare_self(gl, fleet, scene, sun)?;
        let caster = scene
            .aircraft
            .iter()
            .filter(|a| a.agl_m.is_some_and(|h| (0.0..MAX_AGL_M).contains(&h)))
            .min_by(|a, b| {
                a.position_rel_m
                    .length_squared()
                    .total_cmp(&b.position_rel_m.length_squared())
            });
        let Some(inst) = caster else {
            return Ok(());
        };
        let Some(aircraft) = fleet.get(usize::from(inst.model)) else {
            return Ok(());
        };
        let center = inst.position_rel_m;
        let light = light_matrix(center, sun, RADIUS_M);

        let output = gl.current_target();
        gl.bind_render_target(Some(&self.target));
        gl.set_viewport(Viewport::full(MASK_SIZE, MASK_SIZE))?;
        gl.clear_frame([0.0; 4]);
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::Disabled);
        gl.set_cull(CullMode::None);
        self.draw_caster(gl, aircraft, CASTER_LOD, inst, light)?;
        gl.restore_target(output);
        self.frame = Some(ShadowFrame {
            light,
            center_rel_m: center,
            radius_m: RADIUS_M,
        });
        Ok(())
    }

    /// Draws the depth map with which the nearest aircraft shadows itself.
    fn prepare_self(
        &mut self,
        gl: &Gl,
        fleet: &[AircraftGpu],
        scene: &Scene,
        sun: Vec3,
    ) -> Result<(), GlError> {
        let nearest = scene.aircraft.iter().min_by(|a, b| {
            a.position_rel_m
                .length_squared()
                .total_cmp(&b.position_rel_m.length_squared())
        });
        let Some(inst) = nearest.filter(|i| i.position_rel_m.length() < SELF_MAX_M) else {
            return Ok(());
        };
        let Some(aircraft) = fleet.get(usize::from(inst.model)) else {
            return Ok(());
        };
        let center = inst.position_rel_m;
        let light = light_matrix(center, sun, RADIUS_M);
        let output = gl.current_target();
        gl.bind_depth_target(&self.self_map);
        gl.set_viewport(Viewport::full(SELF_SIZE, SELF_SIZE))?;
        gl.clear_frame([0.0; 4]);
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);
        gl.set_cull(CullMode::None);
        self.draw_caster(gl, aircraft, 0, inst, light)?;
        gl.restore_target(output);
        self.self_frame = Some(ShadowFrame {
            light,
            center_rel_m: center,
            radius_m: RADIUS_M,
        });
        Ok(())
    }

    /// Draws one posed aircraft from the sun. Clear canopies cast nothing.
    fn draw_caster(
        &self,
        gl: &Gl,
        aircraft: &AircraftGpu,
        lod: usize,
        inst: &AircraftInstance,
        light: Mat4,
    ) -> Result<(), GlError> {
        let root = Mat4::from_rotation_translation(inst.rotation, inst.position_rel_m);
        if aircraft.is_hinged() {
            let p = &self.rig_program;
            p.bind();
            p.set_mat4(&self.rig_light, &light.to_cols_array());
            p.set_mat4(&self.rig_model, &root.to_cols_array());
            p.set_vec4_array(&self.rig_flex, &aircraft.flex_rows(&inst.anim));
            for (mesh, rows) in aircraft.rig_opaque(lod, &inst.anim) {
                p.set_vec4_array(&self.rig_bones, &rows);
                gl.draw_indexed_triangles(&mesh.vao, 0, mesh.index_count)?;
            }
            if let Some((mesh, rows, _)) = aircraft
                .stores
                .as_ref()
                .and_then(|s| s.visible(&inst.anim, lod))
            {
                p.set_vec4_array(&self.rig_bones, &rows);
                gl.draw_indexed_triangles(&mesh.vao, 0, mesh.index_count)?;
            }
            return Ok(());
        }
        self.program.bind();
        self.program.set_mat4(&self.u_light, &light.to_cols_array());
        for (prim, node) in aircraft.posed_primitives(lod, &inst.anim) {
            self.program
                .set_mat4(&self.u_model, &(root * node).to_cols_array());
            gl.draw_indexed_triangles(&prim.vao, 0, prim.index_count)?;
        }
        Ok(())
    }

    /// This frame's self-shadow map and the aircraft it belongs to.
    pub fn self_shadow(&self) -> Option<(&DepthTarget, ShadowFrame)> {
        self.self_frame.map(|f| (&self.self_map, f))
    }

    /// This frame's mask, if an aircraft casts a shadow.
    pub fn frame(&self) -> Option<(&Texture2d, ShadowFrame)> {
        self.frame.map(|f| (self.target.color(), f))
    }
}

/// Orthographic view from the sun, centred on `center`: x and y span
/// `radius_m` either side, depth +-4 radii along the sun direction.
pub(crate) fn light_matrix(center: Vec3, sun: Vec3, radius_m: f32) -> Mat4 {
    let up = if sun.y.abs() > 0.95 { Vec3::Z } else { Vec3::Y };
    let x = up.cross(sun).normalize();
    let y = sun.cross(x);
    let k = 1.0 / radius_m;
    let kz = 1.0 / (4.0 * radius_m);
    Mat4::from_cols(
        (x * k).extend(-x.dot(center) * k),
        (y * k).extend(-y.dot(center) * k),
        (-sun * kz).extend(sun.dot(center) * kz),
        Vec4::W,
    )
    .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centre_maps_to_mask_centre_and_sun_ray_stays_put() {
        let c = Vec3::new(30.0, -5.0, -80.0);
        let sun = Vec3::new(0.4, 0.7, -0.3).normalize();
        let l = light_matrix(c, sun, RADIUS_M);
        let p = l.project_point3(c);
        assert!(p.x.abs() < 1e-4 && p.y.abs() < 1e-4, "{p}");
        // A point straight down-sun of the centre lands on the same texel.
        let q = l.project_point3(c - sun * 30.0);
        assert!(q.x.abs() < 1e-4 && q.y.abs() < 1e-4, "{q}");
        // A wingtip 12 m to the side stays inside the mask.
        let side = sun.cross(Vec3::Y).normalize() * 12.0;
        let w = l.project_point3(c + side);
        assert!(w.x.abs() < 1.0 && w.y.abs() < 1.0, "{w}");
    }
}
