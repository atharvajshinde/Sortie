//! The pane of the head-up display as a plate of glass (`hud_glass.frag`).

use glam::{Mat3, Mat4, Vec3};
use sortie_gl::{Gl, GlError, Program, ProgramDesc, Uniform, VertexArray};

use crate::aircraft::CockpitInstance;
use crate::atmosphere::AtmosphereUniforms;
use crate::cockpit::CockpitLight;
use crate::shaders;

/// How much of the glass shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HudGlass {
    /// Coated and wiped by hand.
    #[default]
    Real,
    /// Clean, and hardly mirrors anything.
    Clear,
    /// No pane, only its frame and the symbols.
    Off,
}

/// Name of the pane's node in the cockpit models.
pub(crate) const PANE_NODE: &str = "hud_combiner";

/// Share of light through a coated pane, and what the coating mirrors. For a
/// thin neutral coating of head-up displays 77 % and 23 % are published (Laser
/// Focus World, "Rugate coatings enhance performance of head-up displays").
/// ESTIMATED: a third less here, so that targets behind it stay easy to see.
const COATED: (f32, f32) = (0.83, 0.15);
/// The same of the clear pane; estimated.
const CLEAN: (f32, f32) = (0.93, 0.05);

/// Length along the pane for each metre of height: it leans by 0.18.
const LEAN: f32 = 1.016;

/// The pane of a jet, in cockpit axes from the design eye point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Pane {
    centre_m: Vec3,
    half_m: [f32; 2],
    /// Colour of what the coating mirrors, its strongest part 1; estimated.
    hue: Vec3,
}

impl Pane {
    /// The pane of the jets that have this glass so far, from the corners of
    /// its outline. The other jets keep the plain tint.
    pub(crate) fn of(id: &str, corners: Option<[Vec3; 4]>, eye: Vec3) -> Option<Self> {
        let hue = match id {
            "f16c" => Vec3::new(0.88, 1.0, 0.84),
            // Its coating favours the green of the symbols more.
            "f22a" => Vec3::new(0.80, 1.0, 0.86),
            _ => return None,
        };
        let c = corners?;
        let lo = c.into_iter().reduce(Vec3::min)?;
        let hi = c.into_iter().reduce(Vec3::max)?;
        let half = 0.5 * (hi - lo);
        Some(Self {
            centre_m: 0.5 * (lo + hi) - eye,
            half_m: [half.x, half.y * LEAN],
            hue,
        })
    }
}

/// Draws the pane.
pub(crate) struct HudGlassPass {
    program: Program,
    atmo: AtmosphereUniforms,
    u_model: Uniform,
    u_view_proj: Uniform,
    u_rich: Uniform,
    u_to_cockpit: Uniform,
    u_head: Uniform,
    u_centre: Uniform,
    u_half: Uniform,
    u_film: Uniform,
    u_through: Uniform,
    u_smears: Uniform,
    u_glow: Uniform,
    pub(crate) look: HudGlass,
}

impl std::fmt::Debug for HudGlassPass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HudGlassPass")
            .field("look", &self.look)
            .finish_non_exhaustive()
    }
}

const UNIT_SKY: u32 = 2;

impl HudGlassPass {
    pub(crate) fn new(gl: &Gl) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label: "hud-glass",
            vertex: shaders::HUD_GLASS_VERT,
            fragment: shaders::HUD_GLASS_FRAG,
            attributes: &[(0, "a_position")],
            fragment_output: "frag_color",
        })?;
        program.bind();
        program.set_i32(&program.uniform("u_sky_cube"), UNIT_SKY as i32);
        Ok(Self {
            atmo: AtmosphereUniforms::new(&program),
            u_model: program.uniform("u_model"),
            u_view_proj: program.uniform("u_view_proj"),
            u_rich: program.uniform("u_rich"),
            u_to_cockpit: program.uniform("u_to_cockpit"),
            u_head: program.uniform("u_head"),
            u_centre: program.uniform("u_centre"),
            u_half: program.uniform("u_half"),
            u_film: program.uniform("u_film"),
            u_through: program.uniform("u_through"),
            u_smears: program.uniform("u_smears"),
            u_glow: program.uniform("u_glow"),
            look: HudGlass::default(),
            program,
        })
    }

    /// Draws the pane over the picture. Blending, depth and culling are set
    /// for glass already.
    pub(crate) fn draw(
        &self,
        gl: &Gl,
        (vao, index_count): (&VertexArray, usize),
        (model, view_proj): (Mat4, Mat4),
        pane: &Pane,
        inst: &CockpitInstance,
        (light, rich): (&CockpitLight<'_>, bool),
    ) -> Result<(), GlError> {
        let ((through, film), smears) = match self.look {
            HudGlass::Real => (COATED, 1.0),
            HudGlass::Clear => (CLEAN, 0.0),
            HudGlass::Off => return Ok(()),
        };
        let p = &self.program;
        p.bind();
        self.atmo
            .apply(p, light.view, light.palette, light.ground_linear);
        light.sky_cube.bind(UNIT_SKY)?;
        p.set_mat4(&self.u_model, &model.to_cols_array());
        p.set_mat4(&self.u_view_proj, &view_proj.to_cols_array());
        p.set_f32(&self.u_rich, if rich { 1.0 } else { 0.0 });
        let to_cockpit = Mat3::from_quat(inst.rotation.inverse());
        p.set_mat3(&self.u_to_cockpit, &to_cockpit.to_cols_array());
        p.set_vec3(&self.u_head, inst.head_offset_m.to_array());
        p.set_vec3(&self.u_centre, pane.centre_m.to_array());
        p.set_vec2(&self.u_half, pane.half_m);
        p.set_vec3(&self.u_film, (pane.hue * film).to_array());
        p.set_f32(&self.u_through, through);
        p.set_f32(&self.u_smears, smears);
        let on = inst.avionics.hud_on() && inst.hud.show_symbology;
        p.set_f32(&self.u_glow, if on { inst.hud.brightness } else { 0.0 });
        gl.draw_indexed_triangles(vao, 0, index_count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_two_jets_have_the_new_pane() {
        let eye = Vec3::new(0.0, 1.0, 0.2);
        let corner = |x: f32, y: f32| eye + Vec3::new(x, y - 0.034, 0.5865);
        let corners = [
            corner(0.097, 0.0925),
            corner(-0.097, 0.0925),
            corner(0.097, -0.0925),
            corner(-0.097, -0.0925),
        ];
        let pane = |id| Pane::of(id, Some(corners), eye);
        for id in ["f15c", "fa18c", "f35a", "tejas", "xf15"] {
            assert_eq!(pane(id), None, "{id}");
        }
        for id in ["f16c", "f22a"] {
            let p = pane(id).expect("pane");
            assert!((p.centre_m - Vec3::new(0.0, -0.034, 0.5865)).length() < 1e-5);
            assert!((p.half_m[0] - 0.097).abs() < 1e-5);
            assert!((p.half_m[1] - 0.094).abs() < 1e-3);
        }
        assert_eq!(Pane::of("f16c", None, eye), None);
    }

    /// The pilot must be able to see out: what the pane keeps and what it
    /// mirrors is never more than all the light.
    #[test]
    fn no_pane_makes_light() {
        for (through, film) in [COATED, CLEAN] {
            assert!(through + film <= 1.0 && through > 0.7);
        }
    }
}
