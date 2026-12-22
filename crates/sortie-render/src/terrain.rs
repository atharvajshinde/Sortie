//! Tiled geomipmapped terrain renderer (CDLOD with static height streams,
//! distance morphing, skirts, baked macro/surface/detail maps and sky-cube
//! water reflection).

use glam::{DVec2, DVec3, Mat4, Vec3, Vec4};
use sortie_gl::{
    AttribKind, BlendMode, Buffer, BufferKind, BufferUsage, CubeTarget, CullMode, DepthMode,
    Filter, Gl, GlError, IndexType, Program, ProgramDesc, Texture2d, TextureDesc, TextureFormat,
    Uniform, VertexArray, VertexAttribute, Wrap,
};
use sortie_terrain::Terrain;
use sortie_terrain::bake::{self, RgbaRaster};
use sortie_terrain::lod::{
    Aabb, CHUNK_CELLS, ChunkDraw, ChunkGrid, LodRanges, LodSettings, LodTree, NODE_VERTS,
};

use crate::atmosphere::{AtmosphereUniforms, QualityTier};
use crate::color::Srgb8;
use crate::scene::Scene;
use crate::shaders;

/// Attribute location of the shared grid coordinates + skirt flag.
const ATTR_GRID: u32 = 0;
/// Attribute location of per-node quantised height + morph target.
const ATTR_HEIGHT: u32 = 1;

const TERRAIN_ATTRIBUTES: &[(u32, &str)] = &[(ATTR_GRID, "a_grid"), (ATTR_HEIGHT, "a_height")];

const HEIGHT_ATTRIBUTE: VertexAttribute = VertexAttribute {
    location: ATTR_HEIGHT,
    components: 2,
    kind: AttribKind::U16,
    offset: 0,
};

/// Bytes per vertex in the static height stream (`[u16; 2]`).
const HEIGHT_STRIDE_BYTES: usize = 4;

/// Camera-relative 6-plane view frustum for AABB culling.
#[derive(Debug, Clone, Copy)]
pub struct Frustum {
    /// Planes `(nx, ny, nz, d)` pointing inwards; point `p` is inside when
    /// `n.dot(p) + d >= 0`.
    planes: [Vec4; 6],
}

impl Frustum {
    /// Extracts the 6 clip planes from an OpenGL `-1..1` view-projection matrix
    /// (Gribb-Hartmann method).
    pub fn from_view_proj(vp: Mat4) -> Self {
        let r0 = vp.row(0);
        let r1 = vp.row(1);
        let r2 = vp.row(2);
        let r3 = vp.row(3);
        let raw = [
            r3 + r0, // left
            r3 - r0, // right
            r3 + r1, // bottom
            r3 - r1, // top
            r3 + r2, // near
            r3 - r2, // far
        ];
        let planes = raw.map(|p| {
            let len = p.truncate().length();
            if len > 1e-8 { p / len } else { p }
        });
        Self { planes }
    }

    /// True if the camera-relative AABB `[min, max]` intersects or lies inside
    /// the frustum.
    pub fn intersects_aabb_rel(&self, min: Vec3, max: Vec3) -> bool {
        for p in &self.planes {
            let n = p.truncate();
            let pos = Vec3::new(
                if n.x >= 0.0 { max.x } else { min.x },
                if n.y >= 0.0 { max.y } else { min.y },
                if n.z >= 0.0 { max.z } else { min.z },
            );
            if n.dot(pos) + p.w < 0.0 {
                return false;
            }
        }
        true
    }

    /// True if world-space `aabb` intersects the frustum for a camera at
    /// `camera_pos_m`.
    pub fn intersects_world_aabb(&self, aabb: &Aabb, camera_pos_m: DVec3) -> bool {
        let min = (aabb.min - camera_pos_m).as_vec3();
        let max = (aabb.max - camera_pos_m).as_vec3();
        self.intersects_aabb_rel(min, max)
    }
}

/// LOD settings calibrated for `tier` and `tree`'s cell size so
/// `LodRanges::validate` holds (no cracks, no pops) on any heightfield spacing
/// while keeping Potato comfortably inside its draw-call and triangle budgets.
pub fn lod_settings_for_tier(tier: QualityTier, tree: &LodTree) -> LodSettings {
    // Morphing starts this far through each level's band. A node may reach
    // one diagonal beyond its range, and that must still be before the next
    // level starts morphing, so the finest range must be at least
    // diagonal / ratio. Potato starts later (a 38% morph zone) for a ~20%
    // shorter range and fewer terrain triangles; the others keep 50%.
    let morph_start_ratio = match tier {
        QualityTier::Potato => 0.62,
        QualityTier::Medium | QualityTier::High => 0.50,
    };
    let (finest_level, target_cells) = match tier {
        QualityTier::Potato => (2u32.min(tree.root_level()), 52.0),
        QualityTier::Medium => (1u32.min(tree.root_level()), 56.0),
        QualityTier::High => (0, 64.0),
    };
    let mut max_diag = 0.0_f64;
    for level in finest_level..tree.root_level() {
        let n = tree.nodes_per_side(level);
        let scale = f64::from(1u32 << (level - finest_level));
        for iz in 0..n {
            for ix in 0..n {
                let d = tree.node_bounds(level, ix, iz).diagonal() / scale;
                max_diag = max_diag.max(d);
            }
        }
    }
    let min_safe_range = max_diag / morph_start_ratio * 1.03;
    let finest_range_m = (target_cells * tree.cell_size_m(finest_level)).max(min_safe_range);
    LodSettings {
        finest_level,
        finest_range_m,
        morph_start_ratio,
    }
}

/// GPU-resident terrain data for one loaded map.
#[derive(Debug)]
pub struct TerrainGpu {
    tree: LodTree,
    ranges: LodRanges,
    tier: QualityTier,
    vao: VertexArray,
    _grid_vbo: Buffer,
    _grid_ibo: Buffer,
    heights_vbo: Buffer,
    macro_tex: Texture2d,
    surface_tex: Texture2d,
    detail_tex: Texture2d,
    origin_m: DVec2,
    extent_m: f64,
    base_level_m: f32,
    distant_plain_linear: [f32; 3],
    runway: Option<RunwaySurface>,
    /// Reusable draw list so rendering performs zero per-frame allocations.
    draws: Vec<ChunkDraw>,
}

impl TerrainGpu {
    /// Bakes textures and uploads all static terrain buffers for `terrain`
    /// under `tier`.
    pub fn upload(gl: &Gl, terrain: &Terrain, tier: QualityTier) -> Result<Self, GlError> {
        let t0 = std::time::Instant::now();
        let tree = LodTree::build(&terrain.heightfield).ok_or_else(|| GlError::Create {
            kind: "terrain LOD tree",
            message: format!(
                "heightfield size {} is not 32*2^k + 1",
                terrain.heightfield.size()
            ),
        })?;
        let settings = lod_settings_for_tier(tier, &tree);
        let ranges = LodRanges::new(tree.levels(), &settings);
        if let Err(msg) = ranges.validate(&tree) {
            tracing::warn!("terrain LOD ranges warning: {msg}");
        }

        let grid = ChunkGrid::new();
        let mut grid_vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Static)?;
        grid_vbo.upload(grid.vertices.as_flattened())?;

        let mut grid_ibo = gl.create_buffer(BufferKind::Index, BufferUsage::Static)?;
        let index_bytes: Vec<u8> = grid.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        grid_ibo.upload(&index_bytes)?;

        let mut heights_vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Static)?;
        let height_bytes: Vec<u8> = tree
            .vertex_heights()
            .iter()
            .flat_map(|pair| {
                let a = pair[0].to_le_bytes();
                let b = pair[1].to_le_bytes();
                [a[0], a[1], b[0], b[1]]
            })
            .collect();
        heights_vbo.upload(&height_bytes)?;

        let grid_attrs = [VertexAttribute {
            location: ATTR_GRID,
            components: 4,
            kind: AttribKind::U8,
            offset: 0,
        }];
        let vao =
            gl.create_vertex_array(&grid_vbo, Some((&grid_ibo, IndexType::U16)), 4, &grid_attrs)?;
        gl.set_vertex_attribute_source(
            &vao,
            &heights_vbo,
            &HEIGHT_ATTRIBUTE,
            HEIGHT_STRIDE_BYTES,
            0,
        )?;

        let max_tex = gl.caps().max_texture_size;
        let max_macro = tier.max_terrain_macro_size().min(max_tex);
        let max_surface = tier.max_terrain_surface_size().min(max_tex);
        let anisotropy = tier.terrain_anisotropy();

        let macro_raster = downsample_to_limit(
            bake::load_or_bake_macro_color(terrain).map_err(|e| GlError::Create {
                kind: "terrain macro texture",
                message: e.to_string(),
            })?,
            max_macro,
            true,
        );
        let surface_raster = downsample_to_limit(
            bake::load_or_bake_surface(terrain).map_err(|e| GlError::Create {
                kind: "terrain surface texture",
                message: e.to_string(),
            })?,
            max_surface,
            false,
        );
        let detail_raster = bake::load_or_bake_detail(terrain).map_err(|e| GlError::Create {
            kind: "terrain detail texture",
            message: e.to_string(),
        })?;

        let macro_tex = upload_macro(gl, &macro_raster, anisotropy)?;
        let surface_tex = gl.create_texture_2d(&TextureDesc {
            width: surface_raster.width,
            height: surface_raster.height,
            format: TextureFormat::Rgba8,
            filter: Filter::Trilinear,
            wrap: Wrap::Clamp,
            anisotropy,
            data: Some(surface_raster.bytes()),
        })?;
        let detail_tex = gl.create_texture_2d(&TextureDesc {
            width: detail_raster.width,
            height: detail_raster.height,
            format: TextureFormat::Rgba8,
            filter: Filter::Trilinear,
            wrap: Wrap::Repeat,
            anisotropy,
            data: Some(detail_raster.bytes()),
        })?;

        let dp = terrain.desc.palette.distant_plain;
        let distant_plain_linear = Srgb8::new(dp[0], dp[1], dp[2]).to_linear();
        tracing::info!(
            "terrain `{}` uploaded in {:.0} ms (tier {}, macro {}², surface {}², {} LOD nodes, {:.1} MB textures)",
            terrain.desc.name,
            t0.elapsed().as_secs_f64() * 1000.0,
            tier.name(),
            macro_tex.width(),
            surface_tex.width(),
            tree.node_count(),
            (macro_tex.size_bytes() + surface_tex.size_bytes() + detail_tex.size_bytes()) as f64
                / (1024.0 * 1024.0),
        );

        Ok(Self {
            tree,
            ranges,
            tier,
            vao,
            _grid_vbo: grid_vbo,
            _grid_ibo: grid_ibo,
            heights_vbo,
            macro_tex,
            surface_tex,
            detail_tex,
            origin_m: terrain.heightfield.origin_m(),
            extent_m: terrain.heightfield.extent_m(),
            base_level_m: terrain.desc.base_level_m as f32,
            distant_plain_linear,
            runway: terrain.desc.airfields.first().map(RunwaySurface::from_desc),
            draws: Vec::with_capacity(256),
        })
    }

    /// Distant plain linear RGB albedo, matching the terrain edge blend.
    pub fn distant_plain_linear(&self) -> [f32; 3] {
        self.distant_plain_linear
    }

    /// Elevation of the distant plain beyond the map edge, in metres.
    pub fn base_level_m(&self) -> f32 {
        self.base_level_m
    }

    /// Active quality tier.
    pub fn tier(&self) -> QualityTier {
        self.tier
    }
}

/// Shader parameters for the procedural pavement of a map's first airfield.
#[derive(Debug, Clone, Copy, PartialEq)]
struct RunwaySurface {
    center_xz_m: [f32; 2],
    dir_xz: [f32; 2],
    size_m: [f32; 2],
    digits: [f32; 4],
}

impl RunwaySurface {
    fn from_desc(af: &sortie_terrain::desc::AirfieldDesc) -> Self {
        let hdg = af.heading_deg.to_radians();
        let along = runway_designator(af.heading_deg);
        let reciprocal = runway_designator(af.heading_deg + 180.0);
        Self {
            center_xz_m: [af.center_x_m as f32, af.center_z_m as f32],
            dir_xz: [hdg.sin() as f32, -hdg.cos() as f32],
            size_m: [af.length_m as f32, af.width_m as f32],
            digits: [along.0, along.1, reciprocal.0, reciprocal.1],
        }
    }
}

/// Painted designator for a runway heading in degrees, as (tens, units);
/// tens is -1 for single-digit numbers, which carry no leading zero.
fn runway_designator(heading_deg: f64) -> (f32, f32) {
    let mut n = (heading_deg.rem_euclid(360.0) / 10.0).round() as i32 % 36;
    if n == 0 {
        n = 36;
    }
    let tens = if n >= 10 { (n / 10) as f32 } else { -1.0 };
    (tens, (n % 10) as f32)
}

fn downsample_to_limit(mut raster: RgbaRaster, limit: u32, srgb: bool) -> RgbaRaster {
    while raster.width > limit || raster.height > limit {
        raster = raster.downsample(srgb);
    }
    raster
}

/// Terrain render pass: the terrain program with and without cloud
/// shadows. Two compiled variants rather than a uniform switch, because
/// llvmpipe pays for the shadow fetch even when a uniform turns it off.
#[derive(Debug)]
pub struct TerrainPass {
    plain: TerrainProgram,
    shadowed: TerrainProgram,
    /// High: richer near ground and the combined sun map, without and with
    /// the aircraft shadow.
    rich: TerrainProgram,
    rich_aircraft: TerrainProgram,
}

/// One compiled terrain program and its uniforms.
#[derive(Debug)]
struct TerrainProgram {
    program: Program,
    atmo: AtmosphereUniforms,
    u_view_proj: Uniform,
    u_node_origin_rel_m: Uniform,
    u_node_origin_uv: Uniform,
    u_node_origin_world_m: Uniform,
    u_cell_m: Uniform,
    u_cell_uv: Uniform,
    u_morph_m: Uniform,
    u_skirt_m: Uniform,
    u_height_base_rel_m: Uniform,
    u_height_quantum_m: Uniform,
    u_macro: Uniform,
    u_surface: Uniform,
    u_detail: Uniform,
    u_sky_cube: Uniform,
    u_surface_texels: Uniform,
    u_detail_strength: Uniform,
    u_camera_alt_m: Uniform,
    u_cloud_shadow: Uniform,
    u_ac_shadow: Uniform,
    u_ac_light: Uniform,
    u_ac_center: Uniform,
    u_rwy_center: Uniform,
    u_rwy_dir: Uniform,
    u_rwy_size: Uniform,
    u_rwy_digits: Uniform,
}

impl TerrainPass {
    /// Compiles the terrain program variants.
    pub fn new(gl: &Gl) -> Result<Self, GlError> {
        let shadowed_frag = format!("#define CLOUD_SHADOWS 1\n{}", shaders::TERRAIN_FRAG);
        let aircraft_frag = format!(
            "#define CLOUD_SHADOWS 1\n#define RICH 1\n#define AIRCRAFT_SHADOW 1\n{}",
            shaders::TERRAIN_FRAG
        );
        let rich_frag = format!(
            "#define CLOUD_SHADOWS 1\n#define RICH 1\n{}",
            shaders::TERRAIN_FRAG
        );
        Ok(Self {
            plain: TerrainProgram::new(gl, "terrain", shaders::TERRAIN_FRAG)?,
            shadowed: TerrainProgram::new(gl, "terrain-cloud-shadows", &shadowed_frag)?,
            rich: TerrainProgram::new(gl, "terrain-rich", &rich_frag)?,
            rich_aircraft: TerrainProgram::new(gl, "terrain-rich-aircraft", &aircraft_frag)?,
        })
    }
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
            u_detail: program.uniform("u_detail"),
            u_sky_cube: program.uniform("u_sky_cube"),
            u_surface_texels: program.uniform("u_surface_texels"),
            u_detail_strength: program.uniform("u_detail_strength"),
            u_camera_alt_m: program.uniform("u_camera_alt_m"),
            u_cloud_shadow: program.uniform("u_cloud_shadow"),
            u_ac_shadow: program.uniform("u_ac_shadow"),
            u_ac_light: program.uniform("u_ac_light"),
            u_ac_center: program.uniform("u_ac_center"),
            u_rwy_center: program.uniform("u_rwy_center"),
            u_rwy_dir: program.uniform("u_rwy_dir"),
            u_rwy_size: program.uniform("u_rwy_size"),
            u_rwy_digits: program.uniform("u_rwy_digits"),
            program,
        })
    }
}

impl TerrainPass {
    /// Selects visible LOD chunks and draws the terrain front-to-back-ish
    /// (finer levels naturally first during quadtree traversal, which helps
    /// early-Z rejection on steep ridges).
    pub fn draw(
        &self,
        gl: &Gl,
        terrain: &mut TerrainGpu,
        scene: &Scene,
        view_proj: Mat4,
        sky_cube: &CubeTarget,
    ) -> Result<(), GlError> {
        self.draw_with_cloud_shadow(gl, terrain, scene, view_proj, sky_cube, None)
    }

    /// As [`Self::draw`], darkening sunlight with `cloud_shadow` (a map
    /// over the terrain, 1 = full sun) when given.
    pub fn draw_with_cloud_shadow(
        &self,
        gl: &Gl,
        terrain: &mut TerrainGpu,
        scene: &Scene,
        view_proj: Mat4,
        sky_cube: &CubeTarget,
        cloud_shadow: Option<&Texture2d>,
    ) -> Result<(), GlError> {
        self.draw_with_shadows(gl, terrain, scene, view_proj, sky_cube, cloud_shadow, None)
    }

    /// As [`Self::draw_with_cloud_shadow`], also darkening sunlight under
    /// the aircraft whose mask is given (only together with cloud shadows).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_with_shadows(
        &self,
        gl: &Gl,
        terrain: &mut TerrainGpu,
        scene: &Scene,
        view_proj: Mat4,
        sky_cube: &CubeTarget,
        cloud_shadow: Option<&Texture2d>,
        aircraft_shadow: Option<(&Texture2d, crate::sun_shadow::ShadowFrame)>,
    ) -> Result<(), GlError> {
        let aircraft_shadow = aircraft_shadow.filter(|_| cloud_shadow.is_some());
        let tp = if aircraft_shadow.is_some() {
            &self.rich_aircraft
        } else if cloud_shadow.is_some() && terrain.tier == QualityTier::High {
            &self.rich
        } else if cloud_shadow.is_some() {
            &self.shadowed
        } else {
            &self.plain
        };
        let camera_pos_m = scene.camera_pos_m;
        let frustum = Frustum::from_view_proj(view_proj);
        let mut visible = |aabb: &Aabb| frustum.intersects_world_aabb(aabb, camera_pos_m);
        terrain.tree.select(
            camera_pos_m,
            &terrain.ranges,
            &mut visible,
            &mut terrain.draws,
        );

        if terrain.draws.is_empty() {
            return Ok(());
        }

        let p = &tp.program;
        p.bind();
        tp.atmo
            .apply(p, &scene.view, &scene.palette, terrain.distant_plain_linear);
        p.set_mat4(&tp.u_view_proj, &view_proj.to_cols_array());
        p.set_f32(
            &tp.u_height_base_rel_m,
            (terrain.tree.height_offset_m() - camera_pos_m.y) as f32,
        );
        p.set_f32(
            &tp.u_height_quantum_m,
            terrain.tree.height_quantum_m() as f32,
        );
        p.set_f32(&tp.u_surface_texels, terrain.surface_tex.width() as f32);
        p.set_f32(
            &tp.u_detail_strength,
            terrain.tier.terrain_detail_strength(),
        );
        p.set_f32(&tp.u_camera_alt_m, camera_pos_m.y as f32);
        match terrain.runway {
            Some(rw) => {
                p.set_vec2(&tp.u_rwy_center, rw.center_xz_m);
                p.set_vec2(&tp.u_rwy_dir, rw.dir_xz);
                p.set_vec2(&tp.u_rwy_size, rw.size_m);
                p.set_vec4(&tp.u_rwy_digits, rw.digits);
            }
            None => p.set_vec2(&tp.u_rwy_size, [0.0, 0.0]),
        }

        terrain.macro_tex.bind(0)?;
        terrain.surface_tex.bind(1)?;
        terrain.detail_tex.bind(2)?;
        sky_cube.bind(3)?;
        p.set_i32(&tp.u_macro, 0);
        p.set_i32(&tp.u_surface, 1);
        p.set_i32(&tp.u_detail, 2);
        p.set_i32(&tp.u_sky_cube, 3);
        if let Some(tex) = cloud_shadow {
            tex.bind(4)?;
            p.set_i32(&tp.u_cloud_shadow, 4);
        }
        if let Some((tex, f)) = aircraft_shadow {
            tex.bind(5)?;
            p.set_i32(&tp.u_ac_shadow, 5);
            p.set_mat4(&tp.u_ac_light, &f.light.to_cols_array());
            let c = f.center_rel_m;
            p.set_vec4(&tp.u_ac_center, [c.x, c.y, c.z, f.radius_m]);
        }

        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);
        gl.set_cull(CullMode::Back);

        let inv_extent = 1.0 / terrain.extent_m;
        let node_bytes = NODE_VERTS as usize * HEIGHT_STRIDE_BYTES;

        for draw in &terrain.draws {
            let level = draw.level;
            let node_origin = terrain.tree.node_origin(level, draw.ix, draw.iz);
            let cell_m = terrain.tree.cell_size_m(level);
            let info = terrain.tree.node(level, draw.ix, draw.iz);
            let (m_start, m_end) = terrain.ranges.morph_zone_m(level);
            let morph_uniform = if m_end.is_finite() {
                [m_start as f32, m_end as f32]
            } else {
                // Root level never morphs.
                [1.0e12, 2.0e12]
            };
            let skirt_m = ((cell_m * 0.35) as f32).max(info.max_morph_m + 1.5);

            p.set_vec2(
                &tp.u_node_origin_rel_m,
                [
                    (node_origin.x - camera_pos_m.x) as f32,
                    (node_origin.y - camera_pos_m.z) as f32,
                ],
            );
            p.set_vec2(
                &tp.u_node_origin_uv,
                [
                    ((node_origin.x - terrain.origin_m.x) * inv_extent) as f32,
                    ((node_origin.y - terrain.origin_m.y) * inv_extent) as f32,
                ],
            );
            p.set_vec2(
                &tp.u_node_origin_world_m,
                [node_origin.x as f32, node_origin.y as f32],
            );
            p.set_f32(&tp.u_cell_m, cell_m as f32);
            p.set_f32(&tp.u_cell_uv, (cell_m * inv_extent) as f32);
            p.set_vec2(&tp.u_morph_m, morph_uniform);
            p.set_f32(&tp.u_skirt_m, skirt_m);

            let node_idx = terrain.tree.node_index(level, draw.ix, draw.iz);
            gl.set_vertex_attribute_source(
                &terrain.vao,
                &terrain.heights_vbo,
                &HEIGHT_ATTRIBUTE,
                HEIGHT_STRIDE_BYTES,
                node_idx * node_bytes,
            )?;

            for (first_block, block_count) in draw.runs() {
                gl.draw_indexed_triangles(
                    &terrain.vao,
                    first_block * ChunkGrid::QUADRANT_INDICES,
                    block_count * ChunkGrid::QUADRANT_INDICES,
                )?;
            }
        }
        let _ = CHUNK_CELLS;
        Ok(())
    }
}

/// Uploads the macro colour block-compressed when the context samples a
/// suitable format natively (a quarter of the memory and bandwidth),
/// otherwise as plain sRGB RGBA8.
fn upload_macro(gl: &Gl, raster: &RgbaRaster, anisotropy: f32) -> Result<Texture2d, GlError> {
    if let Some(format) = macro_block_format(gl) {
        let t0 = std::time::Instant::now();
        let levels = crate::texcomp::compress_srgba_mips(
            raster.bytes(),
            raster.width,
            raster.height,
            format,
        );
        tracing::info!(
            "terrain macro colour {}² encoded as {format:?} in {:.0} ms",
            raster.width,
            t0.elapsed().as_secs_f64() * 1000.0
        );
        return gl.create_compressed_texture_2d(&sortie_gl::CompressedTextureDesc {
            width: raster.width,
            height: raster.height,
            format,
            levels: &levels,
            wrap: Wrap::Clamp,
            anisotropy,
        });
    }
    gl.create_texture_2d(&TextureDesc {
        width: raster.width,
        height: raster.height,
        format: TextureFormat::Srgba8,
        filter: Filter::Trilinear,
        wrap: Wrap::Clamp,
        anisotropy,
        data: Some(raster.bytes()),
    })
}

/// Software renderers (llvmpipe) decode S3TC on every texel fetch, which
/// measured 15% (Potato) to 35% (High) slower frames, and they gain no
/// bandwidth, so they get plain RGBA8. Hardware decodes for free.
/// `SORTIE_TEXTURE_COMPRESSION=0|1` overrides the choice for testing.
fn macro_block_format(gl: &Gl) -> Option<sortie_gl::CompressedFormat> {
    let wanted = match std::env::var("SORTIE_TEXTURE_COMPRESSION").as_deref() {
        Ok("0") => false,
        Ok("1") => true,
        _ => !gl.caps().software_renderer,
    };
    wanted.then(|| gl.caps().srgba_block_format()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::{CameraBasis, direction};
    use crate::lit::view_projection;
    use crate::sky::SkyView;

    #[test]
    fn runway_designators_follow_heading() {
        assert_eq!(runway_designator(340.0), (3.0, 4.0));
        assert_eq!(runway_designator(160.0), (1.0, 6.0));
        assert_eq!(runway_designator(4.0), (3.0, 6.0));
        assert_eq!(runway_designator(184.0), (1.0, 8.0));
        assert_eq!(runway_designator(92.0), (-1.0, 9.0));
        assert_eq!(runway_designator(-20.0), (3.0, 4.0));
    }

    #[test]
    fn frustum_culls_boxes_behind_and_outside() {
        let view = SkyView {
            camera: CameraBasis::from_heading_pitch(0.0, 0.0),
            vertical_fov_rad: 60f32.to_radians(),
            aspect: 16.0 / 9.0,
            camera_altitude_m: 1000.0,
            sun_dir: direction(0.5, 0.5),
        };
        let f = Frustum::from_view_proj(view_projection(&view));
        // Ahead along -Z.
        assert!(f.intersects_aabb_rel(Vec3::new(-5.0, -5.0, -60.0), Vec3::new(5.0, 5.0, -40.0)));
        // Behind camera (+Z).
        assert!(!f.intersects_aabb_rel(Vec3::new(-5.0, -5.0, 10.0), Vec3::new(5.0, 5.0, 20.0)));
        // Far to the right (+X) at z = -50.
        assert!(
            !f.intersects_aabb_rel(Vec3::new(500.0, -5.0, -60.0), Vec3::new(520.0, 5.0, -40.0))
        );
        // Straddling the left edge.
        assert!(f.intersects_aabb_rel(Vec3::new(-100.0, -5.0, -60.0), Vec3::new(0.0, 5.0, -40.0)));
    }

    #[test]
    fn tier_lod_settings_validate_on_test_map() {
        let g = sortie_terrain::generate::generate_vale(
            &sortie_terrain::generate::ValeParams::test_map(),
        )
        .expect("generates");
        let tree = LodTree::build(&g.heightfield).expect("valid tree");
        for tier in [QualityTier::Potato, QualityTier::Medium, QualityTier::High] {
            let ranges = LodRanges::new(tree.levels(), &lod_settings_for_tier(tier, &tree));
            assert!(
                ranges.validate(&tree).is_ok(),
                "tier {tier:?} failed LOD validation: {:?}",
                ranges.validate(&tree)
            );
        }
    }

    #[test]
    fn sierra_lod_selection_has_no_gaps_or_budget_overrun() {
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/terrain/sierra");
        if !dir.join("terrain.ron").is_file() {
            return;
        }
        let terrain = Terrain::load(&dir).expect("loads sierra");
        let tree = LodTree::build(&terrain.heightfield).expect("tree");
        let scene = crate::scene::TestScene::Terrain.frame(2.0, 1280, 720);
        let vp = view_projection(&scene.view);
        let frustum = Frustum::from_view_proj(vp);
        for tier in [QualityTier::Potato, QualityTier::Medium] {
            let settings = lod_settings_for_tier(tier, &tree);
            let ranges = LodRanges::new(tree.levels(), &settings);
            let valid = ranges.validate(&tree);
            let mut draws = Vec::new();
            let mut vis = |b: &Aabb| frustum.intersects_world_aabb(b, scene.camera_pos_m);
            tree.select(scene.camera_pos_m, &ranges, &mut vis, &mut draws);
            let mut draw_calls = 0usize;
            let mut tris = 0usize;
            for d in &draws {
                for (_, blocks) in d.runs() {
                    draw_calls += 1;
                    tris += blocks * ChunkGrid::QUADRANT_INDICES / 3;
                }
            }
            // Check coverage around the Sierra peak at (-12900, 5350)
            let mut uncovered = 0usize;
            for gz in (-18000..=18000).step_by(500) {
                for gx in (-18000..=18000).step_by(500) {
                    let (x, z) = (f64::from(gx), f64::from(gz));
                    let h = terrain.heightfield.height_at(x, z);
                    let pt = Aabb {
                        min: DVec3::new(x - 10.0, h - 10.0, z - 10.0),
                        max: DVec3::new(x + 10.0, h + 10.0, z + 10.0),
                    };
                    if frustum.intersects_world_aabb(&pt, scene.camera_pos_m) {
                        let c = draws.iter().filter(|d| d.covers(&tree, x, z)).count();
                        if c == 0 {
                            uncovered += 1;
                        }
                    }
                }
            }
            // Check watertightness across every border between drawn chunks!
            let mut max_step = 0.0_f64;
            let mut worst = (0.0, 0.0, 0u32, 0u32);
            for d in &draws {
                let o = tree.node_origin(d.level, d.ix, d.iz);
                let s = tree.node_size_m(d.level);
                let eps = 0.05;
                for t in 0..=8 {
                    let f = f64::from(t) / 8.0;
                    let edges = [
                        (o.x + f * s, o.y + eps, o.x + f * s, o.y - eps),
                        (o.x + f * s, o.y + s - eps, o.x + f * s, o.y + s + eps),
                        (o.x + eps, o.y + f * s, o.x - eps, o.y + f * s),
                        (o.x + s - eps, o.y + f * s, o.x + s + eps, o.y + f * s),
                    ];
                    for (ax, az, bx, bz) in edges {
                        if !d.covers(&tree, ax, az) {
                            continue;
                        }
                        if let Some(nb) = draws.iter().find(|n| n.covers(&tree, bx, bz)) {
                            let ha = tree.rendered_height(d, &ranges, scene.camera_pos_m, ax, az);
                            let hb = tree.rendered_height(nb, &ranges, scene.camera_pos_m, bx, bz);
                            let gap = (ha - hb).abs();
                            if gap > max_step {
                                max_step = gap;
                                worst = (ax, az, d.level, nb.level);
                            }
                        }
                    }
                }
            }
            eprintln!(
                "tier={tier:?} finest={} range={:.0}m valid={valid:?} nodes={} calls={draw_calls} tris={tris} uncovered={uncovered} max_border_gap={max_step:.2}m at ({:.0},{:.0}) L{}->L{}",
                settings.finest_level,
                settings.finest_range_m,
                draws.len(),
                worst.0,
                worst.1,
                worst.2,
                worst.3,
            );
            assert_eq!(
                uncovered, 0,
                "found uncovered terrain inside frustum for {tier:?}"
            );
            assert!(
                max_step < 0.5,
                "border gap {max_step} m too large for {tier:?}"
            );
            match tier {
                QualityTier::Potato => {
                    assert!(draw_calls <= 150, "Potato terrain draws {draw_calls} > 150");
                    assert!(tris <= 150_000, "Potato terrain tris {tris} > 150_000");
                }
                QualityTier::Medium => {
                    assert!(draw_calls <= 400, "Medium terrain draws {draw_calls} > 400");
                    assert!(tris <= 500_000, "Medium terrain tris {tris} > 500_000");
                }
                QualityTier::High => {}
            }
        }
    }
}
