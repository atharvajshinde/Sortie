//! Tiled geomipmapped terrain renderer (CDLOD with static height streams,
//! distance morphing, skirts, baked macro/surface/detail maps and sky-cube
//! water reflection).

use std::sync::Arc;

use glam::{DVec2, DVec3, Mat4, Vec3, Vec4};
use sortie_gl::{
    AttribKind, BlendMode, Buffer, BufferKind, BufferUsage, CubeTarget, CullMode, DepthMode,
    Filter, Gl, GlError, IndexType, Program, ProgramDesc, Texture2d, TextureDesc, TextureFormat,
    Uniform, VertexArray, VertexAttribute, Wrap,
};
use sortie_terrain::Terrain;
use sortie_terrain::bake::{self, RgbaRaster};
use sortie_terrain::horizon::{Horizon, LowGround};
use sortie_terrain::lod::{
    Aabb, CHUNK_CELLS, ChunkDraw, ChunkGrid, LodRanges, LodSettings, LodTree, NODE_VERTS,
    NodeRegion,
};
use sortie_terrain::near::Surface;
use sortie_terrain::pack::{Pack, TileKey};

use crate::atmosphere::{AtmosphereUniforms, QualityTier};
use crate::clouds::GroundShade;
use crate::color::Srgb8;
use crate::hd_tiles::{self, HdTiles, Tile};
use crate::materials::{GroundTextures, MATERIAL_UNIT, NOISE_UNIT, RELIEF_UNIT, WAYS_UNIT};
use crate::near_ground::{self, NearDraw, NearGround};
use crate::scene::Scene;
use crate::sea::{GroundLook, Reach, Sea, ShoreMap, WAVES_UNIT};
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

/// The same from the fine chunks, in metres over the chunk's base.
const NEAR_HEIGHT_ATTRIBUTE: VertexAttribute = VertexAttribute {
    kind: AttribKind::F32,
    ..HEIGHT_ATTRIBUTE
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
    // diagonal / ratio. Potato starts later (a 23% morph zone) for a third
    // shorter range and fewer terrain triangles; the others keep 50%.
    let morph_start_ratio = match tier {
        QualityTier::Potato => 0.77,
        QualityTier::Medium | QualityTier::High => 0.50,
    };
    let (finest_level, target_cells) = match tier {
        QualityTier::Potato => (2u32.min(tree.root_level()), 50.0),
        QualityTier::Medium => (1u32.min(tree.root_level()), 56.0),
        QualityTier::High => (0, 64.0),
    };
    let mut max_diag = 0.0_f64;
    let start_level = finest_level.max(tree.built_min_level());
    for level in start_level..tree.root_level() {
        let (xs, zs) = tree.level_node_range(level);
        let scale = f64::from(1u32 << (level - finest_level));
        for iz in zs {
            for ix in xs.clone() {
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

/// Outer map textures and world mapping for a nested terrain.
#[derive(Debug)]
struct OuterTextures {
    shore: Option<ShoreMap>,
    macro_tex: Texture2d,
    surface_tex: Texture2d,
    origin_m: DVec2,
    extent_m: f64,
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
    /// Where land and water meet, on maps with a sea.
    shore: Option<ShoreMap>,
    outer_tex: Option<OuterTextures>,
    ground: GroundTextures,
    near: NearGround,
    horizon: Horizon,
    hd: Option<HdTiles>,
    sea: Option<Sea>,
    origin_m: DVec2,
    extent_m: f64,
    base_level_m: f32,
    distant_plain_linear: [f32; 3],
    runway: Option<RunwaySurface>,
    /// Reusable draw lists so rendering performs zero per-frame allocations.
    draws: Vec<ChunkDraw>,
    core_draws: Vec<ChunkDraw>,
    outer_draws: Vec<ChunkDraw>,
    straddle_draws: Vec<ChunkDraw>,
    near_draws: Vec<NearDraw>,
}

impl TerrainGpu {
    /// Bakes textures and uploads all static terrain buffers for `terrain`
    /// under `tier`.
    pub fn upload(
        gl: &Gl,
        terrain: &Terrain,
        surface: Arc<Surface>,
        pack: Option<Arc<Pack>>,
        tier: QualityTier,
    ) -> Result<Self, GlError> {
        let t0 = std::time::Instant::now();
        // Potato's finest level is 2 (80 m) and Medium's is 1 (40 m), so skip
        // building and uploading unused finer levels to save RAM and load time.
        let min_level = match tier {
            QualityTier::Potato => 2,
            QualityTier::Medium => 1,
            QualityTier::High => 0,
        };
        let tree =
            LodTree::build_for_terrain(terrain, min_level).ok_or_else(|| GlError::Create {
                kind: "terrain LOD tree",
                message: format!(
                    "heightfield size {} is not 32*2^k + 1 (or outer misaligned)",
                    terrain.heightfield.size()
                ),
            })?;
        let settings = lod_settings_for_tier(tier, &tree);
        let ranges =
            LodRanges::new(tree.levels(), &settings).with_finer(settings.morph_start_ratio);
        let near = NearGround::new(
            surface,
            &tree,
            tier,
            settings.finest_level,
            settings.finest_range_m,
            settings.morph_start_ratio,
        );
        if let Err(msg) = ranges.validate(&tree) {
            tracing::warn!("terrain LOD ranges warning: {msg}");
        }

        let horizon = Horizon::new(
            LowGround::new(terrain),
            &ranges,
            tree.levels(),
            tree.cell_size_m(0),
        );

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
        let height_vbo_bytes = height_bytes.len();
        heights_vbo.upload(&height_bytes)?;
        drop(height_bytes);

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

        let has_sea = terrain.desc.sea_level_m.is_some();
        // Decode, downsample and upload one texture at a time to keep peak RAM low.
        let macro_tex = {
            let r = downsample_to_limit(
                bake::load_or_bake_macro_color(terrain).map_err(|e| GlError::Create {
                    kind: "terrain macro texture",
                    message: e.to_string(),
                })?,
                max_macro,
                true,
            );
            upload_macro(gl, &r, anisotropy)?
        };
        let mut shore = None;
        let surface_tex = {
            let mut r = downsample_to_limit(
                bake::load_or_bake_surface(terrain).map_err(|e| GlError::Create {
                    kind: "terrain surface texture",
                    message: e.to_string(),
                })?,
                max_surface,
                false,
            );
            if has_sea {
                let extent_m = terrain.heightfield.extent_m();
                crate::sea::note_shore(&mut r, &terrain.land_use, extent_m);
                shore = Some(ShoreMap::new(&r, terrain.heightfield.origin_m(), extent_m));
            }
            gl.create_texture_2d(&TextureDesc {
                width: r.width,
                height: r.height,
                format: TextureFormat::Rgba8,
                filter: Filter::Trilinear,
                wrap: Wrap::Clamp,
                anisotropy,
                data: Some(r.bytes()),
            })?
        };
        let outer_tex = if let Some(outer) = &terrain.outer {
            let outer_macro_tex = {
                let r = bake::load_or_bake_outer_macro_color(terrain)
                    .map_err(|e| GlError::Create {
                        kind: "terrain outer macro texture",
                        message: e.to_string(),
                    })?
                    .ok_or_else(|| GlError::Create {
                        kind: "terrain outer macro texture",
                        message: "missing outer terrain".to_owned(),
                    })?;
                let r = downsample_to_limit(r, max_macro, true);
                upload_macro(gl, &r, anisotropy)?
            };
            let mut shore = None;
            let outer_surface_tex = {
                let r = bake::load_or_bake_outer_surface(terrain)
                    .map_err(|e| GlError::Create {
                        kind: "terrain outer surface texture",
                        message: e.to_string(),
                    })?
                    .ok_or_else(|| GlError::Create {
                        kind: "terrain outer surface texture",
                        message: "missing outer terrain".to_owned(),
                    })?;
                let mut r = downsample_to_limit(r, max_surface, false);
                if has_sea {
                    let extent_m = outer.heightfield.extent_m();
                    crate::sea::note_shore(&mut r, &outer.land_use, extent_m);
                    shore = Some(ShoreMap::new(&r, outer.heightfield.origin_m(), extent_m));
                }
                gl.create_texture_2d(&TextureDesc {
                    width: r.width,
                    height: r.height,
                    format: TextureFormat::Rgba8,
                    filter: Filter::Trilinear,
                    wrap: Wrap::Clamp,
                    anisotropy,
                    data: Some(r.bytes()),
                })?
            };
            Some(OuterTextures {
                shore,
                macro_tex: outer_macro_tex,
                surface_tex: outer_surface_tex,
                origin_m: outer.heightfield.origin_m(),
                extent_m: outer.heightfield.extent_m(),
            })
        } else {
            None
        };
        let ground = GroundTextures::new(gl, terrain, tier)?;
        let hd = pack.and_then(|p| HdTiles::new(gl, p, terrain.origin_m(), tier));

        let sea = if has_sea {
            Some(Sea::new(gl, anisotropy)?)
        } else {
            None
        };

        let tex_bytes = macro_tex.size_bytes()
            + surface_tex.size_bytes()
            + ground.size_bytes()
            + outer_tex
                .as_ref()
                .map_or(0, |o| o.macro_tex.size_bytes() + o.surface_tex.size_bytes());
        let dp = terrain.desc.palette.distant_plain;
        let distant_plain_linear = Srgb8::new(dp[0], dp[1], dp[2]).to_linear();
        tracing::info!(
            "terrain `{}` uploaded in {:.0} ms (tier {}, macro {}², surface {}², {} LOD nodes, {:.1} MB heights, {:.1} MB textures)",
            terrain.desc.name,
            t0.elapsed().as_secs_f64() * 1000.0,
            tier.name(),
            macro_tex.width(),
            surface_tex.width(),
            tree.node_count(),
            height_vbo_bytes as f64 / (1024.0 * 1024.0),
            tex_bytes as f64 / (1024.0 * 1024.0),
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
            shore,
            outer_tex,
            ground,
            near,
            horizon,
            hd,
            origin_m: terrain.heightfield.origin_m(),
            extent_m: terrain.heightfield.extent_m(),
            sea,
            base_level_m: terrain.desc.beyond_level_m() as f32,
            distant_plain_linear,
            runway: terrain.desc.airfields.first().map(RunwaySurface::from_desc),
            draws: Vec::with_capacity(256),
            core_draws: Vec::with_capacity(128),
            outer_draws: Vec::with_capacity(128),
            straddle_draws: Vec::with_capacity(16),
            near_draws: Vec::with_capacity(128),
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

    /// The open sea, on maps that have one.
    pub fn sea(&self) -> Option<&Sea> {
        self.sea.as_ref()
    }

    /// Whether drawing waits until the ground around the camera has all its
    /// detail (for pictures) or fills it in while flying.
    pub fn set_patient(&mut self, patient: bool) {
        self.near.patient = patient;
    }

    /// Whether a square of ground is by the sea, in it or away from it.
    fn reach(&self, corner_m: DVec2, side_m: f64) -> Reach {
        let outer = self.outer_tex.as_ref().and_then(|o| o.shore.as_ref());
        [self.shore.as_ref(), outer]
            .into_iter()
            .flatten()
            .map(|s| s.around(corner_m, side_m))
            .find(|r| *r != Reach::Shore)
            .unwrap_or(Reach::Shore)
    }

    /// Whether a square of ground needs the program that draws the airfield.
    fn on_airfield(&self, corner_m: DVec2, side_m: f64, eye: DVec3) -> bool {
        let Some(rw) = &self.runway else {
            return false;
        };
        let mid = corner_m + DVec2::splat(0.5 * side_m);
        let reach = side_m * std::f64::consts::FRAC_1_SQRT_2;
        if (mid - DVec2::new(eye.x, eye.z)).length() - reach > AIRFIELD_FAR_M {
            return false;
        }
        rw.touches(mid, reach)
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

/// `AIRFIELD_FAR_M` in `terrain.frag`: from here on the airfield is faded out.
const AIRFIELD_FAR_M: f64 = 5000.0;

impl RunwaySurface {
    /// Whether a circle on the ground touches what `terrain.frag` paints and
    /// lights of the airfield.
    fn touches(&self, mid_m: DVec2, radius_m: f64) -> bool {
        let of = |v: [f32; 2]| DVec2::new(f64::from(v[0]), f64::from(v[1]));
        let (dir, size) = (of(self.dir_xz), of(self.size_m));
        let rel = mid_m - of(self.center_xz_m);
        let (across, along) = (rel.dot(DVec2::new(-dir.y, dir.x)), rel.dot(dir));
        // The far lamps shine to 480 m.
        across > -0.5 * size.y - 16.0 - radius_m
            && across < 480.0 + radius_m
            && along.abs() < 0.5 * size.x + 80.0 + radius_m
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

/// Terrain render pass: one set of programs for nodes on a single map, one
/// for coarse nodes that straddle the core/outer texture boundary.
#[derive(Debug)]
pub struct TerrainPass {
    look: GroundLook,
    pack: Option<PackLook>,
    single: ProgramSet,
    /// For the ground of the airfield, with its pavement and lamps.
    field: ProgramSet,
    /// Ground away from any shore and open water, on maps with a sea.
    dry: Option<ProgramSet>,
    water: Option<ProgramSet>,
    /// All of them again for ground under a tile of a pack: open ground,
    /// airfield, dry ground.
    tiled: Option<(ProgramSet, ProgramSet, Option<ProgramSet>)>,
    dual: ProgramSet,
}

/// What the programs for a pack are compiled for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PackLook {
    /// Whether it has colour, or only shape.
    pub colour: bool,
}

impl PackLook {
    /// All that is the same for every tile is written into the program: a
    /// uniform would take a register from the ground (D-856).
    fn defines(self) -> String {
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
struct ProgramSet {
    plain: TerrainProgram,
    shadowed: TerrainProgram,
    /// High: richer near ground and the combined sun map, without and with
    /// the aircraft shadow.
    rich: TerrainProgram,
    rich_aircraft: TerrainProgram,
}

impl ProgramSet {
    fn new(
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

    fn pick(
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
    u_materials: Uniform,
    u_noise: Uniform,
    u_relief: Uniform,
    u_ways: Uniform,
    u_ways_rect: Uniform,
    u_hd_colour: Uniform,
    u_hd_slope: Uniform,
    u_hd_rect: Uniform,
    u_sky_cube: Uniform,
    u_surface_texels: Uniform,
    u_camera_alt_m: Uniform,
    u_clouds: Uniform,
    u_clouds_rect: Uniform,
    u_clouds_ray: Uniform,
    u_clouds_depth_m: Uniform,
    u_sun_map: Uniform,
    u_sun_map_rect: Uniform,
    u_core_macro: Uniform,
    u_core_surface: Uniform,
    u_core_surface_texels: Uniform,
    u_core_uv_rect: Uniform,
    u_ac_shadow: Uniform,
    u_ac_light: Uniform,
    u_ac_center: Uniform,
    u_rwy_center: Uniform,
    u_rwy_dir: Uniform,
    u_rwy_size: Uniform,
    u_rwy_digits: Uniform,
    u_waves: Uniform,
    u_sea_time_s: Uniform,
}

impl TerrainPass {
    /// Compiles the terrain program variants for maps of this look.
    /// With `pack` also those that draw the tiles of a pack.
    pub fn new(gl: &Gl, look: GroundLook, pack: Option<PackLook>) -> Result<Self, GlError> {
        let sea = look.has_sea();
        let by_the_sea = |labels, defines: &str| {
            sea.then(|| ProgramSet::new(gl, look, labels, defines))
                .transpose()
        };
        let tiled = if let Some(pack) = pack {
            let tile = pack.defines();
            Some((
                ProgramSet::new(
                    gl,
                    look,
                    [
                        "terrain-tile",
                        "terrain-cloud-shadows-tile",
                        "terrain-rich-tile",
                        "terrain-rich-aircraft-tile",
                    ],
                    &tile,
                )?,
                ProgramSet::new(
                    gl,
                    look,
                    [
                        "terrain-field-tile",
                        "terrain-cloud-shadows-field-tile",
                        "terrain-rich-field-tile",
                        "terrain-rich-aircraft-field-tile",
                    ],
                    &format!("{tile}#define AIRFIELD 1\n"),
                )?,
                by_the_sea(
                    [
                        "terrain-dry-tile",
                        "terrain-cloud-shadows-dry-tile",
                        "terrain-rich-dry-tile",
                        "terrain-rich-aircraft-dry-tile",
                    ],
                    &format!("#undef SEA\n#define DRY 1\n{tile}"),
                )?,
            ))
        } else {
            None
        };
        Ok(Self {
            look,
            pack,
            tiled,
            dry: by_the_sea(
                [
                    "terrain-dry",
                    "terrain-cloud-shadows-dry",
                    "terrain-rich-dry",
                    "terrain-rich-aircraft-dry",
                ],
                "#undef SEA\n#define DRY 1\n",
            )?,
            water: by_the_sea(
                [
                    "terrain-water",
                    "terrain-cloud-shadows-water",
                    "terrain-rich-water",
                    "terrain-rich-aircraft-water",
                ],
                "#define OPEN_SEA 1\n",
            )?,
            single: ProgramSet::new(
                gl,
                look,
                [
                    "terrain",
                    "terrain-cloud-shadows",
                    "terrain-rich",
                    "terrain-rich-aircraft",
                ],
                "",
            )?,
            field: ProgramSet::new(
                gl,
                look,
                [
                    "terrain-field",
                    "terrain-cloud-shadows-field",
                    "terrain-rich-field",
                    "terrain-rich-aircraft-field",
                ],
                "#define AIRFIELD 1\n",
            )?,
            dual: ProgramSet::new(
                gl,
                look,
                [
                    "terrain-dual",
                    "terrain-cloud-shadows-dual",
                    "terrain-rich-dual",
                    "terrain-rich-aircraft-dual",
                ],
                "#define DUAL_MAPS 1\n",
            )?,
        })
    }

    /// The look its programs were compiled for.
    pub fn look(&self) -> GroundLook {
        self.look
    }

    /// The pack whose tiles it can draw.
    pub fn pack_look(&self) -> Option<PackLook> {
        self.pack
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
            u_waves: program.uniform("u_waves"),
            u_sea_time_s: program.uniform("u_sea_time_s"),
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
        self.draw_with_shade(gl, terrain, scene, view_proj, sky_cube, None)
    }

    /// As [`Self::draw`], darkening sunlight with `shade` when given.
    pub fn draw_with_shade(
        &self,
        gl: &Gl,
        terrain: &mut TerrainGpu,
        scene: &Scene,
        view_proj: Mat4,
        sky_cube: &CubeTarget,
        shade: Option<&GroundShade<'_>>,
    ) -> Result<(), GlError> {
        self.draw_with_shadows(gl, terrain, scene, view_proj, sky_cube, shade, None)
    }

    /// As [`Self::draw_with_shade`], also darkening sunlight under
    /// the aircraft whose mask is given (only together with cloud shadows).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_with_shadows(
        &self,
        gl: &Gl,
        terrain: &mut TerrainGpu,
        scene: &Scene,
        view_proj: Mat4,
        sky_cube: &CubeTarget,
        shade: Option<&GroundShade<'_>>,
        aircraft_shadow: Option<(&Texture2d, crate::sun_shadow::ShadowFrame)>,
    ) -> Result<(), GlError> {
        let aircraft_shadow = aircraft_shadow.filter(|_| shade.is_some());
        let camera_pos_m = scene.camera_pos_m;
        let frustum = Frustum::from_view_proj(view_proj);
        let horizon = &mut terrain.horizon;
        horizon.look_from(camera_pos_m);
        let mut visible =
            |aabb: &Aabb| frustum.intersects_world_aabb(aabb, camera_pos_m) && !horizon.hides(aabb);
        terrain.near.prepare(gl, camera_pos_m)?;
        terrain.tree.select(
            camera_pos_m,
            &terrain.ranges,
            &mut visible,
            &mut terrain.draws,
        );
        terrain.near_draws.clear();
        for draw in &mut terrain.draws {
            terrain.near.refine(
                &terrain.tree,
                draw,
                camera_pos_m,
                &mut visible,
                &mut terrain.near_draws,
            );
        }
        for draw in &mut terrain.draws {
            terrain.tree.trim(draw, &mut visible);
        }
        terrain.draws.retain(|d| d.quadrants != 0);
        for draw in &mut terrain.near_draws {
            terrain.near.trim(draw, &mut visible);
        }
        terrain.near_draws.retain(|d| d.quadrants != 0);

        if terrain.draws.is_empty() && terrain.near_draws.is_empty() {
            return Ok(());
        }

        // Partition draws into core-only, outer-only, and straddling (split by
        // quadrant first so Level 6 splits cleanly into core/outer draws and
        // only Levels 7-8 need the dual-map shader).
        terrain.core_draws.clear();
        terrain.outer_draws.clear();
        terrain.straddle_draws.clear();
        if terrain.outer_tex.is_some() {
            for &draw in &terrain.draws {
                match terrain.tree.node_region(draw.level, draw.ix, draw.iz) {
                    NodeRegion::Core => terrain.core_draws.push(draw),
                    NodeRegion::Outer => terrain.outer_draws.push(draw),
                    NodeRegion::Straddles => {
                        let (mut core_m, mut outer_m, mut strad_m) = (0u8, 0u8, 0u8);
                        for q in 0..4 {
                            if draw.quadrants & (1 << q) == 0 {
                                continue;
                            }
                            match terrain
                                .tree
                                .quadrant_region(draw.level, draw.ix, draw.iz, q)
                            {
                                NodeRegion::Core => core_m |= 1 << q,
                                NodeRegion::Outer => outer_m |= 1 << q,
                                NodeRegion::Straddles => strad_m |= 1 << q,
                            }
                        }
                        if core_m != 0 {
                            terrain.core_draws.push(ChunkDraw {
                                quadrants: core_m,
                                ..draw
                            });
                        }
                        if outer_m != 0 {
                            terrain.outer_draws.push(ChunkDraw {
                                quadrants: outer_m,
                                ..draw
                            });
                        }
                        if strad_m != 0 {
                            terrain.straddle_draws.push(ChunkDraw {
                                quadrants: strad_m,
                                ..draw
                            });
                        }
                    }
                }
            }
        } else {
            terrain.core_draws.extend_from_slice(&terrain.draws);
        }

        if let Some(hd) = &mut terrain.hd {
            loop {
                for d in &terrain.near_draws {
                    hd.want(tile_of(d.key));
                }
                for d in &terrain.draws {
                    hd.want(node_tile(d));
                }
                if !(hd.prepare(gl, terrain.near.patient)? && terrain.near.patient) {
                    break;
                }
            }
        }

        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);
        gl.set_cull(CullMode::Back);

        let terrain: &TerrainGpu = terrain;
        // Which program and which tile each piece of ground needs.
        let near_lamps = &scene.palette.light.near;
        let lit = |corner: DVec2, side_m: f64| {
            let mid =
                corner + DVec2::splat(0.5 * side_m) - DVec2::new(camera_pos_m.x, camera_pos_m.z);
            let radius = side_m * std::f64::consts::FRAC_1_SQRT_2;
            near_lamps.reach_ground(mid.x as f32, mid.y as f32, radius as f32)
        };
        let kind = |corner: DVec2, side_m: f64, key: TileKey| {
            let hd = terrain.hd.as_ref().filter(|_| self.tiled.is_some());
            let tile = hd.and_then(|hd| hd.over(key));
            let ground = if terrain.on_airfield(corner, side_m, camera_pos_m) || lit(corner, side_m)
            {
                Ground::Field
            } else {
                match terrain.reach(corner, side_m) {
                    Reach::Land if self.dry.is_some() => Ground::Dry,
                    Reach::Water if self.water.is_some() => Ground::Water,
                    _ => Ground::Open,
                }
            };
            // Nothing in a pack changes the sea.
            let tile = tile.filter(|_| ground != Ground::Water);
            (ground, tile)
        };
        let near_ones: Vec<(&NearDraw, bool, Ground, Option<Tile<'_>>)> = terrain
            .near_draws
            .iter()
            .filter_map(|d| {
                let at = terrain.near.placed(d.key)?;
                let side = at.cell_m * f64::from(CHUNK_CELLS);
                let (field, tile) = kind(at.corner_m, side, tile_of(d.key));
                Some((d, terrain.near.in_core(d.key), field, tile))
            })
            .collect();
        let sorted = |draws: &[ChunkDraw]| -> Vec<(ChunkDraw, Ground, Option<Tile<'_>>)> {
            draws
                .iter()
                .map(|d| {
                    let corner = terrain.tree.node_origin(d.level, d.ix, d.iz);
                    let side = terrain.tree.cell_size_m(d.level) * f64::from(CHUNK_CELLS);
                    let (field, tile) = kind(corner, side, node_tile(d));
                    (*d, field, tile)
                })
                .collect()
        };
        let (core_ones, outer_ones) = (sorted(&terrain.core_draws), sorted(&terrain.outer_draws));
        let [tile_open, tile_field, tile_dry] = match &self.tiled {
            Some((open, field, dry)) => [Some(open), Some(field), dry.as_ref()],
            None => [None; 3],
        };
        let sets = [
            (tile_field, Ground::Field, true),
            (tile_open, Ground::Open, true),
            (tile_dry, Ground::Dry, true),
            (Some(&self.field), Ground::Field, false),
            (Some(&self.single), Ground::Open, false),
            (self.dry.as_ref(), Ground::Dry, false),
            (self.water.as_ref(), Ground::Water, false),
        ];
        for (set, ground, tiled) in sets {
            let Some(set) = set else { continue };
            let fits = move |g: Ground, t: &Option<Tile<'_>>| g == ground && t.is_some() == tiled;
            let near = |core: bool| {
                near_ones
                    .iter()
                    .filter(move |(_, c, f, t)| *c == core && fits(*f, t))
                    .map(|(d, _, _, t)| (*d, *t))
            };
            let core_on = || {
                core_ones
                    .iter()
                    .filter(|(_, f, t)| fits(*f, t))
                    .map(|(d, _, t)| (*d, *t))
            };
            let outer_on = || {
                outer_ones
                    .iter()
                    .filter(|(_, f, t)| fits(*f, t))
                    .map(|(d, _, t)| (*d, *t))
            };
            let core = near(true).next().is_some() || core_on().next().is_some();
            let outer = near(false).next().is_some() || outer_on().next().is_some();
            if !core && !outer {
                continue;
            }
            let tp = set.pick(terrain.tier, shade.is_some(), aircraft_shadow.is_some());
            bind_common_uniforms(
                tp,
                terrain,
                scene,
                view_proj,
                sky_cube,
                shade,
                aircraft_shadow,
            )?;
            if core {
                let maps = MapPlace {
                    origin_m: terrain.origin_m,
                    extent_m: terrain.extent_m,
                };
                terrain.macro_tex.bind(0)?;
                terrain.surface_tex.bind(1)?;
                tp.program
                    .set_f32(&tp.u_surface_texels, terrain.surface_tex.width() as f32);
                draw_near(gl, tp, terrain, near(true), maps, camera_pos_m)?;
                draw_batch(gl, tp, terrain, core_on(), maps, camera_pos_m)?;
            }
            if outer && let Some(o) = &terrain.outer_tex {
                let maps = MapPlace {
                    origin_m: o.origin_m,
                    extent_m: o.extent_m,
                };
                o.macro_tex.bind(0)?;
                o.surface_tex.bind(1)?;
                tp.program
                    .set_f32(&tp.u_surface_texels, o.surface_tex.width() as f32);
                draw_near(gl, tp, terrain, near(false), maps, camera_pos_m)?;
                draw_batch(gl, tp, terrain, outer_on(), maps, camera_pos_m)?;
            }
        }

        if !terrain.straddle_draws.is_empty()
            && let Some(outer) = &terrain.outer_tex
        {
            let tp_dual = self
                .dual
                .pick(terrain.tier, shade.is_some(), aircraft_shadow.is_some());
            bind_common_uniforms(
                tp_dual,
                terrain,
                scene,
                view_proj,
                sky_cube,
                shade,
                aircraft_shadow,
            )?;
            outer.macro_tex.bind(0)?;
            outer.surface_tex.bind(1)?;
            terrain.macro_tex.bind(6)?;
            terrain.surface_tex.bind(7)?;
            tp_dual
                .program
                .set_f32(&tp_dual.u_surface_texels, outer.surface_tex.width() as f32);
            tp_dual.program.set_i32(&tp_dual.u_core_macro, 6);
            tp_dual.program.set_i32(&tp_dual.u_core_surface, 7);
            tp_dual.program.set_f32(
                &tp_dual.u_core_surface_texels,
                terrain.surface_tex.width() as f32,
            );
            tp_dual.program.set_vec4(
                &tp_dual.u_core_uv_rect,
                [
                    terrain.origin_m.x as f32,
                    terrain.origin_m.y as f32,
                    (1.0 / terrain.extent_m) as f32,
                    0.0,
                ],
            );
            draw_batch(
                gl,
                tp_dual,
                terrain,
                terrain.straddle_draws.iter().map(|d| (*d, None)),
                MapPlace {
                    origin_m: outer.origin_m,
                    extent_m: outer.extent_m,
                },
                camera_pos_m,
            )?;
        }

        let _ = CHUNK_CELLS;
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
fn bind_common_uniforms(
    tp: &TerrainProgram,
    terrain: &TerrainGpu,
    scene: &Scene,
    view_proj: Mat4,
    sky_cube: &CubeTarget,
    shade: Option<&GroundShade<'_>>,
    aircraft_shadow: Option<(&Texture2d, crate::sun_shadow::ShadowFrame)>,
) -> Result<(), GlError> {
    let camera_pos_m = scene.camera_pos_m;
    let p = &tp.program;
    p.bind();
    tp.atmo
        .apply(p, &scene.view, &scene.palette, terrain.distant_plain_linear);
    p.set_mat4(&tp.u_view_proj, &view_proj.to_cols_array());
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

    if let Some(sea) = &terrain.sea {
        sea.bind()?;
        p.set_i32(&tp.u_waves, WAVES_UNIT as i32);
        p.set_f32(&tp.u_sea_time_s, scene.time_s);
    }
    terrain.ground.bind()?;
    p.set_i32(&tp.u_materials, MATERIAL_UNIT as i32);
    p.set_i32(&tp.u_noise, NOISE_UNIT as i32);
    p.set_i32(&tp.u_relief, RELIEF_UNIT as i32);
    p.set_i32(&tp.u_ways, WAYS_UNIT as i32);
    p.set_vec3(&tp.u_ways_rect, terrain.ground.ways_rect);
    if terrain.hd.is_some() {
        p.set_i32(&tp.u_hd_colour, hd_tiles::COLOUR_UNIT as i32);
        p.set_i32(&tp.u_hd_slope, hd_tiles::SLOPE_UNIT as i32);
    }
    sky_cube.bind(3)?;
    p.set_i32(&tp.u_macro, 0);
    p.set_i32(&tp.u_surface, 1);
    p.set_i32(&tp.u_sky_cube, 3);
    if let Some(shade) = shade {
        shade.clouds.bind(4)?;
        p.set_i32(&tp.u_clouds, 4);
        p.set_vec4(&tp.u_clouds_rect, shade.rect);
        p.set_vec3(&tp.u_clouds_ray, shade.ray);
        p.set_f32(&tp.u_clouds_depth_m, shade.depth_m);
        if let Some((tex, rect)) = shade.mountains {
            tex.bind(8)?;
            p.set_i32(&tp.u_sun_map, 8);
            p.set_vec4(&tp.u_sun_map_rect, rect);
        }
    }
    if let Some((tex, f)) = aircraft_shadow {
        tex.bind(5)?;
        p.set_i32(&tp.u_ac_shadow, 5);
        p.set_mat4(&tp.u_ac_light, &f.light.to_cols_array());
        let c = f.center_rel_m;
        p.set_vec4(&tp.u_ac_center, [c.x, c.y, c.z, f.radius_m]);
    }
    Ok(())
}

/// Square that the bound maps cover.
#[derive(Debug, Clone, Copy)]
struct MapPlace {
    origin_m: DVec2,
    extent_m: f64,
}

/// The tile of a pack over a chunk finer than those of the quadtree.
fn tile_of(key: sortie_terrain::near::Key) -> TileKey {
    let down = (-key.level).max(0);
    TileKey {
        level: key.level.max(0) as u8,
        ix: (key.ix >> down) as u32,
        iz: (key.iz >> down) as u32,
    }
}

/// What a piece of ground needs of its program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ground {
    /// Airfield pavement and markings, and the light of reheats at night.
    Field,
    /// Everything but those.
    Open,
    /// Neither those nor the sea.
    Dry,
    /// Only the sea.
    Water,
}

/// The tile over a node of the quadtree, which has the same squares.
fn node_tile(d: &ChunkDraw) -> TileKey {
    TileKey {
        level: d.level as u8,
        ix: d.ix,
        iz: d.iz,
    }
}

/// Lays a tile of a pack over what is drawn next, for programs with
/// `HD_TILE`.
fn lay_tile(tp: &TerrainProgram, tile: Option<Tile<'_>>) -> Result<(), GlError> {
    let Some(tile) = tile else {
        return Ok(());
    };
    let p = &tp.program;
    tile.slopes.bind(hd_tiles::SLOPE_UNIT)?;
    if let Some(t) = tile.colour {
        t.bind(hd_tiles::COLOUR_UNIT)?;
    }
    let [x, z, k] = tile.rect;
    p.set_vec4(&tp.u_hd_rect, [x, z, k, f32::from(tile.level)]);
    Ok(())
}

fn draw_batch<'a>(
    gl: &Gl,
    tp: &TerrainProgram,
    terrain: &TerrainGpu,
    draws: impl Iterator<Item = (ChunkDraw, Option<Tile<'a>>)>,
    map: MapPlace,
    camera_pos_m: DVec3,
) -> Result<(), GlError> {
    let p = &tp.program;
    let inv_extent = 1.0 / map.extent_m;
    let node_bytes = NODE_VERTS as usize * HEIGHT_STRIDE_BYTES;
    p.set_f32(
        &tp.u_height_base_rel_m,
        (terrain.tree.height_offset_m() - camera_pos_m.y) as f32,
    );
    p.set_f32(
        &tp.u_height_quantum_m,
        terrain.tree.height_quantum_m() as f32,
    );

    for (draw, tile) in draws {
        let level = draw.level;
        let node_origin = terrain.tree.node_origin(level, draw.ix, draw.iz);
        let cell_m = terrain.tree.cell_size_m(level);
        let info = terrain.tree.node(level, draw.ix, draw.iz);
        let (m_start, m_end) = terrain.ranges.morph_zone_m(level);
        let morph_uniform = if m_end.is_finite() {
            [m_start as f32, m_end as f32]
        } else {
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
                ((node_origin.x - map.origin_m.x) * inv_extent) as f32,
                ((node_origin.y - map.origin_m.y) * inv_extent) as f32,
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

        lay_tile(tp, tile)?;
        let node_idx = terrain.tree.node_index(level, draw.ix, draw.iz);
        gl.set_vertex_attribute_source(
            &terrain.vao,
            &terrain.heights_vbo,
            &HEIGHT_ATTRIBUTE,
            HEIGHT_STRIDE_BYTES,
            node_idx * node_bytes,
        )?;

        for (first, count) in draw.runs() {
            gl.draw_indexed_triangles(&terrain.vao, first, count)?;
        }
    }
    Ok(())
}

/// Draws the fine chunks around the camera with the maps already bound.
fn draw_near<'a>(
    gl: &Gl,
    tp: &TerrainProgram,
    terrain: &TerrainGpu,
    draws: impl Iterator<Item = (&'a NearDraw, Option<Tile<'a>>)>,
    map: MapPlace,
    camera_pos_m: DVec3,
) -> Result<(), GlError> {
    let p = &tp.program;
    let inv_extent = 1.0 / map.extent_m;
    p.set_f32(&tp.u_height_quantum_m, 1.0);
    for (draw, tile) in draws {
        let Some(at) = terrain.near.placed(draw.key) else {
            continue;
        };
        lay_tile(tp, tile)?;
        let rel = at.corner_m - DVec2::new(camera_pos_m.x, camera_pos_m.z);
        let uv = (at.corner_m - map.origin_m) * inv_extent;
        p.set_vec2(&tp.u_node_origin_rel_m, rel.as_vec2().to_array());
        p.set_vec2(&tp.u_node_origin_uv, uv.as_vec2().to_array());
        p.set_vec2(&tp.u_node_origin_world_m, at.corner_m.as_vec2().to_array());
        p.set_f32(&tp.u_cell_m, at.cell_m as f32);
        p.set_f32(&tp.u_cell_uv, (at.cell_m * inv_extent) as f32);
        p.set_vec2(&tp.u_morph_m, at.morph_m);
        p.set_f32(&tp.u_skirt_m, at.skirt_m);
        p.set_f32(&tp.u_height_base_rel_m, (at.base_m - camera_pos_m.y) as f32);
        gl.set_vertex_attribute_source(
            &terrain.vao,
            at.vbo,
            &NEAR_HEIGHT_ATTRIBUTE,
            near_ground::STRIDE,
            0,
        )?;
        for (first, count) in draw.runs() {
            gl.draw_indexed_triangles(&terrain.vao, first, count)?;
        }
    }
    Ok(())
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
    fn pack_programs_carry_their_constants() {
        let with = PackLook { colour: true }.defines();
        let without = PackLook { colour: false }.defines();
        assert!(with.contains("#define HD_COLOUR 1\n") && !without.contains("HD_COLOUR"));
        for d in [with, without] {
            assert!(d.starts_with("#define HD_TILE 1\n") && d.ends_with(")\n"));
            assert!(d.contains("#define HD_INNER vec4(0.98437500, 0.00781250, "));
        }
    }

    #[test]
    fn only_ground_near_the_runway_is_airfield() {
        let rw = RunwaySurface {
            center_xz_m: [1000.0, 500.0],
            // North.
            dir_xz: [0.0, -1.0],
            size_m: [3000.0, 45.0],
            digits: [3.0, 6.0, 1.0, 8.0],
        };
        let at = |x, z, r| rw.touches(DVec2::new(x, z), r);
        assert!(at(1000.0, 500.0, 1.0));
        assert!(at(1000.0, 500.0 - 1570.0, 1.0));
        assert!(!at(1000.0, 500.0 - 1590.0, 1.0));
        // The base is on the right of the runway, looking along it.
        assert!(at(1470.0, 500.0, 1.0));
        assert!(!at(1490.0, 500.0, 1.0));
        assert!(!at(950.0, 500.0, 1.0));
        assert!(at(950.0, 500.0, 20.0));
    }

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
    fn tier_lod_settings_validate_without_an_outer_map() {
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/terrain/nordland");
        let terrain = Terrain::load(&dir).expect("loads nordland");
        // Without its outer part, which every other test here has.
        let tree = LodTree::build(&terrain.heightfield).expect("valid tree");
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
        let scene = crate::scene::TestScene::Terrain.frame(2.0, 1280, 720);
        let vp = view_projection(&scene.view);
        let frustum = Frustum::from_view_proj(vp);
        let full_half = terrain.extent_m() * 0.5;
        for tier in [QualityTier::Potato, QualityTier::Medium, QualityTier::High] {
            let min_level = match tier {
                QualityTier::Potato => 2,
                QualityTier::Medium => 1,
                QualityTier::High => 0,
            };
            let tree = LodTree::build_for_terrain(&terrain, min_level).expect("tree");
            let settings = lod_settings_for_tier(tier, &tree);
            let ranges = LodRanges::new(tree.levels(), &settings);
            let valid = ranges.validate(&tree);
            assert!(valid.is_ok(), "tier {tier:?} failed validate: {valid:?}");

            // Unculled selection must cover the full map exactly once (no gaps, no overlaps).
            let mut all_draws = Vec::new();
            tree.select(scene.camera_pos_m, &ranges, &mut |_| true, &mut all_draws);
            let probe_n = 80;
            for j in 0..probe_n {
                for i in 0..probe_n {
                    let x = -full_half
                        + (f64::from(i) + 0.37) / f64::from(probe_n) * terrain.extent_m();
                    let z = -full_half
                        + (f64::from(j) + 0.61) / f64::from(probe_n) * terrain.extent_m();
                    let count = all_draws.iter().filter(|d| d.covers(&tree, x, z)).count();
                    assert_eq!(
                        count, 1,
                        "full-map point ({x:.0},{z:.0}) covered {count} times on {tier:?}"
                    );
                }
            }

            let mut draws = Vec::new();
            let mut vis = |b: &Aabb| frustum.intersects_world_aabb(b, scene.camera_pos_m);
            tree.select(scene.camera_pos_m, &ranges, &mut vis, &mut draws);
            let mut draw_calls = 0usize;
            let mut tris = 0usize;
            for d in &draws {
                for (_, count) in d.runs() {
                    draw_calls += 1;
                    tris += count / 3;
                }
            }
            let mut uncovered = 0usize;
            let step = (terrain.extent_m() / 64.0) as i32;
            let lim = (full_half - 1000.0) as i32;
            for gz in (-lim..=lim).step_by(step as usize) {
                for gx in (-lim..=lim).step_by(step as usize) {
                    let (x, z) = (f64::from(gx), f64::from(gz));
                    let h = terrain.height_at(x, z);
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

    #[test]
    fn sierra_core_outer_agreement_and_border_watertightness() {
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/terrain/sierra");
        if !dir.join("terrain.ron").is_file() {
            return;
        }
        let terrain = Terrain::load(&dir).expect("loads sierra");
        // Runway must remain fixed at Sierra Range AFB RWY 16/34.
        let af = terrain.desc.airfields.first().expect("airfield");
        assert!((af.center_x_m - 9840.0).abs() < 1e-6);
        assert!((af.center_z_m - 7680.0).abs() < 1e-6);
        assert!((af.elevation_m - 1123.4).abs() < 1e-6);
        assert!(
            (terrain.height_at(af.center_x_m, af.center_z_m) - af.elevation_m).abs() < 0.2,
            "runway center height mismatch"
        );

        let Some(outer) = &terrain.outer else {
            return;
        };
        let core = &terrain.heightfield;
        let ohf = &outer.heightfield;
        assert_eq!(core.min_m(), ohf.min_m());
        assert_eq!(core.max_m(), ohf.max_m());

        // 1. Every shared sample agrees bit-for-bit.
        let off = 768i64;
        for oj in 0..=512i64 {
            for oi in 0..=512i64 {
                assert_eq!(
                    core.sample(oi * 4, oj * 4),
                    ohf.sample(off + oi, off + oj),
                    "shared sample mismatch at ({oi}, {oj})"
                );
            }
        }

        // 2. Whole border line agrees at every 20 m step (within 1 quantum < 0.08 m).
        let core_half = core.extent_m() * 0.5;
        let max_border_diff = core.quantum_m() + 1e-4;
        for k in 0..=2048 {
            let p = -core_half + f64::from(k) * 20.0;
            for (x, z) in [
                (p, -core_half),
                (p, core_half),
                (-core_half, p),
                (core_half, p),
            ] {
                let d = (core.height_at(x, z) - ohf.height_at(x, z)).abs();
                assert!(
                    d <= max_border_diff,
                    "border height diff {d:.4} m at ({x}, {z})"
                );
            }
        }

        // 3. `Terrain::height_at` is continuous along lines crossing all 4 core borders.
        for &offset in &[-15_000.0, -4_000.0, 0.0, 9_840.0, 18_500.0] {
            for (ax, az, bx, bz) in [
                (offset, -core_half + 0.01, offset, -core_half - 0.01),
                (offset, core_half - 0.01, offset, core_half + 0.01),
                (-core_half + 0.01, offset, -core_half - 0.01, offset),
                (core_half - 0.01, offset, core_half + 0.01, offset),
            ] {
                let step = (terrain.height_at(ax, az) - terrain.height_at(bx, bz)).abs();
                assert!(
                    step < 0.1,
                    "height_at discontinuity {step:.4} m across border near ({ax}, {az})"
                );
            }
        }

        // 4. `rendered_height` agrees across the core border within 0.1 m on every tier
        //    for cameras near, above, far from the border, and close to all 4 corners.
        let cameras = [
            DVec3::new(9840.0, 1400.0, 20480.0),    // low on south edge
            DVec3::new(9840.0, 5500.0, 20480.0),    // above south edge
            DVec3::new(0.0, 4000.0, -20480.0),      // north edge
            DVec3::new(-20480.0, 4200.0, 0.0),      // west crest edge
            DVec3::new(20480.0, 3000.0, 0.0),       // east edge
            DVec3::new(20480.0, 2500.0, 20480.0),   // SE corner
            DVec3::new(-20480.0, 3800.0, 20480.0),  // SW corner
            DVec3::new(-20480.0, 4200.0, -20480.0), // NW corner
            DVec3::new(20480.0, 3200.0, -20480.0),  // NE corner
            DVec3::new(9840.0, 6000.0, 50000.0),    // far outside core
        ];
        for tier in [QualityTier::Potato, QualityTier::Medium, QualityTier::High] {
            let min_level = match tier {
                QualityTier::Potato => 2,
                QualityTier::Medium => 1,
                QualityTier::High => 0,
            };
            let tree = LodTree::build_for_terrain(&terrain, min_level).expect("tree");
            let settings = lod_settings_for_tier(tier, &tree);
            let ranges = LodRanges::new(tree.levels(), &settings);
            let mut draws = Vec::new();
            for cam in cameras {
                tree.select(cam, &ranges, &mut |_| true, &mut draws);
                let eps = 0.02;
                let mut worst = 0.0_f64;
                for k in 0..=256 {
                    let p = -core_half + f64::from(k) * (core.extent_m() / 256.0);
                    for (ax, az, bx, bz) in [
                        (p, -core_half + eps, p, -core_half - eps),
                        (p, core_half - eps, p, core_half + eps),
                        (-core_half + eps, p, -core_half - eps, p),
                        (core_half - eps, p, core_half + eps, p),
                    ] {
                        let da = draws
                            .iter()
                            .find(|d| d.covers(&tree, ax, az))
                            .expect("core");
                        let db = draws
                            .iter()
                            .find(|d| d.covers(&tree, bx, bz))
                            .expect("outer");
                        let ha = tree.rendered_height(da, &ranges, cam, ax, az);
                        let hb = tree.rendered_height(db, &ranges, cam, bx, bz);
                        worst = worst.max((ha - hb).abs());
                    }
                }
                assert!(
                    worst < 0.1,
                    "border rendered_height crack {worst:.4} m on {tier:?} for cam {cam}"
                );
            }
        }
    }
}
