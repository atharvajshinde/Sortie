//! Terrain shader program variants, pack compile-time defines, and uniform handles.

use sortie_gl::{Gl, GlError, Program, ProgramDesc, Uniform};

use crate::atmosphere::{AtmosphereUniforms, QualityTier};
use crate::hd_tiles;
use crate::sea::GroundLook;
use crate::shaders;

use super::TERRAIN_ATTRIBUTES;

/// What the programs for a pack are compiled for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PackLook {
    /// Whether it has colour, or only shape.
    pub colour: bool,
}

impl PackLook {
    /// All that is the same for every tile is written into the program: a
    /// uniform would take a register from the ground.
    pub(super) fn defines(self) -> String {
        let [cs, co, ns, no] = hd_tiles::inner_parts();
        let colour = if self.colour {
            "#define HD_COLOUR 1\n"
        } else {
            ""
        };
        format!(
            "#define HD_TILE 1\n{colour}#define HD_INNER vec4({cs:.8}, {co:.8}, {ns:.8}, {no:.8})\n"
        )
    }
}

/// The lighting variants of the terrain program.
#[derive(Debug)]
pub(super) struct ProgramSet {
    plain: TerrainProgram,
    shadowed: TerrainProgram,
    /// High: richer near ground and the combined sun map, without and with
    /// the aircraft shadow.
    rich: TerrainProgram,
    rich_aircraft: TerrainProgram,
}

impl ProgramSet {
    pub(super) fn new(
        gl: &Gl,
        look: GroundLook,
        labels: [&'static str; 4],
        defines: &str,
    ) -> Result<Self, GlError> {
        let (look, body) = (look.defines(), look.terrain_shader());
        let [plain, shadowed, rich, rich_aircraft] = labels;
        let layout = sortie_core::airfield::glsl();
        let program = |label, extra: &str| {
            let fragment = format!("{look}{defines}{extra}{layout}{body}");
            TerrainProgram::new(gl, label, &fragment)
        };
        Ok(Self {
            plain: program(plain, "")?,
            shadowed: program(shadowed, "#define CLOUD_SHADOWS 1\n")?,
            rich: program(rich, "#define CLOUD_SHADOWS 1\n#define RICH 1\n")?,
            rich_aircraft: program(
                rich_aircraft,
                "#define CLOUD_SHADOWS 1\n#define RICH 1\n#define AIRCRAFT_SHADOW 1\n",
            )?,
        })
    }

    pub(super) fn pick(
        &self,
        tier: QualityTier,
        cloud_shadow: bool,
        aircraft_shadow: bool,
    ) -> &TerrainProgram {
        if aircraft_shadow {
            &self.rich_aircraft
        } else if cloud_shadow && tier == QualityTier::High {
            &self.rich
        } else if cloud_shadow {
            &self.shadowed
        } else {
            &self.plain
        }
    }
}

/// One compiled terrain program and its uniforms.
#[derive(Debug)]
pub(super) struct TerrainProgram {
    pub(super) program: Program,
    pub(super) atmo: AtmosphereUniforms,
    pub(super) u_view_proj: Uniform,
    pub(super) u_node_origin_rel_m: Uniform,
    pub(super) u_node_origin_uv: Uniform,
    pub(super) u_node_origin_world_m: Uniform,
    pub(super) u_cell_m: Uniform,
    pub(super) u_cell_uv: Uniform,
    pub(super) u_morph_m: Uniform,
    pub(super) u_skirt_m: Uniform,
    pub(super) u_height_base_rel_m: Uniform,
    pub(super) u_height_quantum_m: Uniform,
    pub(super) u_macro: Uniform,
    pub(super) u_surface: Uniform,
    pub(super) u_materials: Uniform,
    pub(super) u_noise: Uniform,
    pub(super) u_relief: Uniform,
    pub(super) u_ways: Uniform,
    pub(super) u_ways_rect: Uniform,
    pub(super) u_hd_colour: Uniform,
    pub(super) u_hd_slope: Uniform,
    pub(super) u_hd_rect: Uniform,
    pub(super) u_sky_cube: Uniform,
    pub(super) u_surface_texels: Uniform,
    pub(super) u_camera_alt_m: Uniform,
    pub(super) u_clouds: Uniform,
    pub(super) u_clouds_rect: Uniform,
    pub(super) u_clouds_ray: Uniform,
    pub(super) u_clouds_depth_m: Uniform,
    pub(super) u_sun_map: Uniform,
    pub(super) u_sun_map_rect: Uniform,
    pub(super) u_core_macro: Uniform,
    pub(super) u_core_surface: Uniform,
    pub(super) u_core_surface_texels: Uniform,
    pub(super) u_core_uv_rect: Uniform,
    pub(super) u_ac_shadow: Uniform,
    pub(super) u_ac_light: Uniform,
    pub(super) u_ac_center: Uniform,
    pub(super) u_rwy_center: Uniform,
    pub(super) u_rwy_dir: Uniform,
    pub(super) u_rwy_size: Uniform,
    pub(super) u_rwy_digits: Uniform,
    pub(super) u_base: Uniform,
    pub(super) u_waves: Uniform,
    pub(super) u_sea_time_s: Uniform,
}

impl TerrainProgram {
    fn new(gl: &Gl, label: &'static str, fragment: &str) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label,
            vertex: shaders::TERRAIN_VERT,
            fragment,
            attributes: TERRAIN_ATTRIBUTES,
            fragment_output: "frag_color",
        })?;
        let atmo = AtmosphereUniforms::new(&program);
        Ok(Self {
            atmo,
            u_view_proj: program.uniform("u_view_proj"),
            u_node_origin_rel_m: program.uniform("u_node_origin_rel_m"),
            u_node_origin_uv: program.uniform("u_node_origin_uv"),
            u_node_origin_world_m: program.uniform("u_node_origin_world_m"),
            u_cell_m: program.uniform("u_cell_m"),
            u_cell_uv: program.uniform("u_cell_uv"),
            u_morph_m: program.uniform("u_morph_m"),
            u_skirt_m: program.uniform("u_skirt_m"),
            u_height_base_rel_m: program.uniform("u_height_base_rel_m"),
            u_height_quantum_m: program.uniform("u_height_quantum_m"),
            u_macro: program.uniform("u_macro"),
            u_surface: program.uniform("u_surface"),
            u_materials: program.uniform("u_materials"),
            u_noise: program.uniform("u_noise"),
            u_relief: program.uniform("u_relief"),
            u_ways: program.uniform("u_ways"),
            u_ways_rect: program.uniform("u_ways_rect"),
            u_hd_colour: program.uniform("u_hd_colour"),
            u_hd_slope: program.uniform("u_hd_slope"),
            u_hd_rect: program.uniform("u_hd_rect"),
            u_sky_cube: program.uniform("u_sky_cube"),
            u_surface_texels: program.uniform("u_surface_texels"),
            u_camera_alt_m: program.uniform("u_camera_alt_m"),
            u_clouds: program.uniform("u_clouds"),
            u_clouds_rect: program.uniform("u_clouds_rect"),
            u_clouds_ray: program.uniform("u_clouds_ray"),
            u_clouds_depth_m: program.uniform("u_clouds_depth_m"),
            u_sun_map: program.uniform("u_sun_map"),
            u_sun_map_rect: program.uniform("u_sun_map_rect"),
            u_core_macro: program.uniform("u_core_macro"),
            u_core_surface: program.uniform("u_core_surface"),
            u_core_surface_texels: program.uniform("u_core_surface_texels"),
            u_core_uv_rect: program.uniform("u_core_uv_rect"),
            u_ac_shadow: program.uniform("u_ac_shadow"),
            u_ac_light: program.uniform("u_ac_light"),
            u_ac_center: program.uniform("u_ac_center"),
            u_rwy_center: program.uniform("u_rwy_center"),
            u_rwy_dir: program.uniform("u_rwy_dir"),
            u_rwy_size: program.uniform("u_rwy_size"),
            u_rwy_digits: program.uniform("u_rwy_digits"),
            u_base: program.uniform("u_base"),
            u_waves: program.uniform("u_waves"),
            u_sea_time_s: program.uniform("u_sea_time_s"),
            program,
        })
    }
}
