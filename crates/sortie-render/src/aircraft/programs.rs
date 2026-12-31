//! The shader programs of the jets.

use sortie_gl::{Gl, GlError, Program, ProgramDesc, Uniform};

use super::{AIRCRAFT_ATTRIBUTES, RIG_ATTRIBUTES};
use crate::atmosphere::AtmosphereUniforms;
use crate::shaders;

pub(super) struct PbrProgram {
    pub(super) program: Program,
    pub(super) atmo: AtmosphereUniforms,
    pub(super) u_model: Uniform,
    pub(super) u_normal_matrix: Uniform,
    pub(super) u_view_proj: Uniform,
    pub(super) u_base_tex: Uniform,
    pub(super) u_orm_tex: Uniform,
    pub(super) u_sky_cube: Uniform,
    pub(super) u_base_color_factor: Uniform,
    pub(super) u_has_base_tex: Uniform,
    pub(super) u_has_orm_tex: Uniform,
    pub(super) u_metallic_factor: Uniform,
    pub(super) u_roughness_factor: Uniform,
    pub(super) u_livery: Uniform,
    pub(super) u_env_strength: Uniform,
    pub(super) u_two_sided: Uniform,
    pub(super) u_emissive_mode: Uniform,
    pub(super) u_emissive_tint: Uniform,
    pub(super) u_body: Uniform,
    pub(super) u_shadow_tex: Uniform,
    pub(super) u_shadow_matrix: Uniform,
    pub(super) u_shadow_on: Uniform,
    pub(super) u_glass_uv: Uniform,
    pub(super) u_nozzle_uv: Uniform,
    pub(super) u_normal_tex: Uniform,
    pub(super) u_bones: Uniform,
    pub(super) u_flex: Uniform,
}

impl PbrProgram {
    /// Compiles the lite-PBR program with the given shader variants, for
    /// hinged models if `bones` is set.
    pub(super) fn new(gl: &Gl, label: &str, defines: &str, bones: bool) -> Result<Self, GlError> {
        let palette = if bones { shaders::BONES_VERT } else { "" };
        let program = gl.create_program(&ProgramDesc {
            label,
            vertex: &format!("{defines}{palette}{}", shaders::AIRCRAFT_VERT),
            fragment: &format!("{defines}{}", shaders::AIRCRAFT_FRAG),
            attributes: if bones {
                RIG_ATTRIBUTES
            } else {
                AIRCRAFT_ATTRIBUTES
            },
            fragment_output: "frag_color",
        })?;
        Ok(Self::with_program(program))
    }

    /// Blended canopy glass of hinged models.
    pub(super) fn glass(gl: &Gl) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label: "aircraft-glass",
            vertex: &format!("{}{}", shaders::BONES_VERT, shaders::AIRCRAFT_VERT),
            fragment: shaders::AIRCRAFT_GLASS_FRAG,
            attributes: RIG_ATTRIBUTES,
            fragment_output: "frag_color",
        })?;
        Ok(Self::with_program(program))
    }

    fn with_program(program: Program) -> Self {
        Self {
            u_normal_tex: program.uniform("u_normal_tex"),
            u_bones: program.uniform("u_bones"),
            u_flex: program.uniform("u_flex"),
            atmo: AtmosphereUniforms::new(&program),
            u_model: program.uniform("u_model"),
            u_normal_matrix: program.uniform("u_normal_matrix"),
            u_view_proj: program.uniform("u_view_proj"),
            u_base_tex: program.uniform("u_base_tex"),
            u_orm_tex: program.uniform("u_orm_tex"),
            u_sky_cube: program.uniform("u_sky_cube"),
            u_base_color_factor: program.uniform("u_base_color_factor"),
            u_has_base_tex: program.uniform("u_has_base_tex"),
            u_has_orm_tex: program.uniform("u_has_orm_tex"),
            u_metallic_factor: program.uniform("u_metallic_factor"),
            u_roughness_factor: program.uniform("u_roughness_factor"),
            u_livery: program.uniform("u_livery"),
            u_env_strength: program.uniform("u_env_strength"),
            u_two_sided: program.uniform("u_two_sided"),
            u_emissive_mode: program.uniform("u_emissive_mode"),
            u_emissive_tint: program.uniform("u_emissive_tint"),
            u_body: program.uniform("u_body"),
            u_shadow_tex: program.uniform("u_shadow_tex"),
            u_shadow_matrix: program.uniform("u_shadow_matrix"),
            u_shadow_on: program.uniform("u_shadow_on"),
            u_glass_uv: program.uniform("u_glass_uv"),
            u_nozzle_uv: program.uniform("u_nozzle_uv"),
            program,
        }
    }
}

/// Atlas rectangle that holds nothing: the F-15C and F/A-18C atlases are not
/// mapped, so the procedural skin treats all of them as painted metal.
pub(super) const NO_RECT: [f32; 4] = [2.0, 2.0, 2.0, 2.0];

pub(crate) struct PotatoProgram {
    pub(crate) program: Program,
    pub(crate) atmo: AtmosphereUniforms,
    pub(crate) u_model: Uniform,
    pub(crate) u_normal_matrix: Uniform,
    pub(crate) u_view_proj: Uniform,
    pub(crate) u_base_tex: Uniform,
    pub(crate) u_base_color_factor: Uniform,
    pub(crate) u_has_base_tex: Uniform,
    pub(crate) u_two_sided: Uniform,
    pub(crate) u_emissive_mode: Uniform,
    pub(crate) u_emissive_tint: Uniform,
    pub(super) u_bones: Uniform,
    pub(super) u_flex: Uniform,
}

impl PotatoProgram {
    pub(super) fn variant(gl: &Gl, bones: bool) -> Result<Self, GlError> {
        if bones {
            Self::with_prelude(gl, shaders::BONES_VERT, RIG_ATTRIBUTES)
        } else {
            Self::with_prelude(gl, "", AIRCRAFT_ATTRIBUTES)
        }
    }

    /// Program with `prelude` in front of the vertex shader.
    pub(crate) fn with_prelude(
        gl: &Gl,
        prelude: &str,
        attributes: &[(u32, &str)],
    ) -> Result<Self, GlError> {
        let pot_prog = gl.create_program(&ProgramDesc {
            label: "aircraft-potato",
            vertex: &format!("{prelude}{}", shaders::AIRCRAFT_POTATO_VERT),
            fragment: shaders::AIRCRAFT_POTATO_FRAG,
            attributes,
            fragment_output: "frag_color",
        })?;
        Ok(Self {
            atmo: AtmosphereUniforms::new(&pot_prog),
            u_model: pot_prog.uniform("u_model"),
            u_normal_matrix: pot_prog.uniform("u_normal_matrix"),
            u_view_proj: pot_prog.uniform("u_view_proj"),
            u_base_tex: pot_prog.uniform("u_base_tex"),
            u_base_color_factor: pot_prog.uniform("u_base_color_factor"),
            u_has_base_tex: pot_prog.uniform("u_has_base_tex"),
            u_two_sided: pot_prog.uniform("u_two_sided"),
            u_emissive_mode: pot_prog.uniform("u_emissive_mode"),
            u_emissive_tint: pot_prog.uniform("u_emissive_tint"),
            u_bones: pot_prog.uniform("u_bones"),
            u_flex: pot_prog.uniform("u_flex"),
            program: pot_prog,
        })
    }
}

impl std::fmt::Debug for PbrProgram {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PbrProgram").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for PotatoProgram {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PotatoProgram").finish_non_exhaustive()
    }
}
