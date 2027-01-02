//! GPU-resident terrain buffers, baked textures, runway surface parameters,
//! and macro-texture compression.

use std::sync::Arc;

use glam::{DVec2, DVec3};
use sortie_core::airfield::Layout;
use sortie_gl::{
    AttribKind, Buffer, BufferKind, BufferUsage, Filter, Gl, GlError, IndexType, Texture2d,
    TextureDesc, TextureFormat, VertexArray, VertexAttribute, Wrap,
};
use sortie_terrain::Terrain;
use sortie_terrain::bake::{self, RgbaRaster};
use sortie_terrain::horizon::{Horizon, LowGround};
use sortie_terrain::lod::{ChunkDraw, ChunkGrid, LodRanges, LodTree};
use sortie_terrain::near::Surface;
use sortie_terrain::pack::Pack;

use crate::atmosphere::QualityTier;
use crate::color::Srgb8;
use crate::far_land::FarLand;
use crate::hd_tiles::HdTiles;
use crate::materials::GroundTextures;
use crate::near_ground::{NearDraw, NearGround};
use crate::sea::{Reach, Sea, ShoreMap};

use super::culling::lod_for_tier;
use super::{ATTR_GRID, HEIGHT_ATTRIBUTE, HEIGHT_STRIDE_BYTES};

/// Outer map textures and world mapping for a nested terrain.
#[derive(Debug)]
pub(super) struct OuterTextures {
    pub(super) shore: Option<ShoreMap>,
    pub(super) macro_tex: Texture2d,
    pub(super) surface_tex: Texture2d,
    pub(super) origin_m: DVec2,
    pub(super) extent_m: f64,
}

/// GPU-resident terrain data for one loaded map.
#[derive(Debug)]
pub struct TerrainGpu {
    pub(super) tree: LodTree,
    pub(super) ranges: LodRanges,
    pub(super) tier: QualityTier,
    pub(super) vao: VertexArray,
    _grid_vbo: Buffer,
    _grid_ibo: Buffer,
    pub(super) heights_vbo: Buffer,
    pub(super) macro_tex: Texture2d,
    pub(super) surface_tex: Texture2d,
    /// Where land and water meet, on maps with a sea.
    shore: Option<ShoreMap>,
    pub(super) outer_tex: Option<OuterTextures>,
    pub(super) ground: GroundTextures,
    pub(super) near: NearGround,
    pub(super) horizon: Horizon,
    pub(super) hd: Option<HdTiles>,
    /// Land behind the edge of the map.
    pub(super) far: Option<FarLand>,
    pub(super) sea: Option<Sea>,
    pub(super) origin_m: DVec2,
    pub(super) extent_m: f64,
    base_level_m: f32,
    pub(super) distant_plain_linear: [f32; 3],
    pub(super) runway: Option<RunwaySurface>,
    /// Reusable draw lists so rendering performs zero per-frame allocations.
    pub(super) draws: Vec<ChunkDraw>,
    pub(super) core_draws: Vec<ChunkDraw>,
    pub(super) outer_draws: Vec<ChunkDraw>,
    pub(super) straddle_draws: Vec<ChunkDraw>,
    pub(super) near_draws: Vec<NearDraw>,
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
        let (settings, ranges) = lod_for_tier(tier, &tree);
        let ranges = ranges.with_finer(settings.morph_start_ratio);
        let heights = surface.pack_heights().cloned();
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
        let hd = pack
            .zip(heights)
            .and_then(|(p, h)| HdTiles::new(gl, p, h, terrain.origin_m(), tier));

        let sea = if has_sea {
            Some(Sea::new(gl, anisotropy)?)
        } else {
            None
        };

        let far = FarLand::new(gl, terrain, tier)?;
        let tex_bytes = far.as_ref().map_or(0, FarLand::size_bytes)
            + macro_tex.size_bytes()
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
            far,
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

    /// Whether a square of ground is by the sea, in it or away from it.
    pub(super) fn reach(&self, corner_m: DVec2, side_m: f64) -> Reach {
        let outer = self.outer_tex.as_ref().and_then(|o| o.shore.as_ref());
        [self.shore.as_ref(), outer]
            .into_iter()
            .flatten()
            .map(|s| s.around(corner_m, side_m))
            .find(|r| *r != Reach::Shore)
            .unwrap_or(Reach::Shore)
    }

    /// Whether a square of ground needs the program that draws the airfield.
    pub(super) fn on_airfield(&self, corner_m: DVec2, side_m: f64, eye: DVec3) -> bool {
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
pub(super) struct RunwaySurface {
    pub(super) center_xz_m: [f32; 2],
    pub(super) dir_xz: [f32; 2],
    pub(super) size_m: [f32; 2],
    pub(super) digits: [f32; 4],
    /// `Layout::lamps_moved_m` of the field.
    pub(super) moved_m: [f32; 4],
    /// Whether there is pavement on the left of the runway too.
    pub(super) civil: bool,
}

impl RunwaySurface {
    fn from_desc(af: &sortie_terrain::desc::AirfieldDesc) -> Self {
        let hdg = af.heading_deg.to_radians();
        let [along, reciprocal] = af.numbers().map(painted_digits);
        Self {
            center_xz_m: [af.center_x_m as f32, af.center_z_m as f32],
            dir_xz: [hdg.sin() as f32, -hdg.cos() as f32],
            size_m: [af.length_m as f32, af.width_m as f32],
            digits: [along.0, along.1, reciprocal.0, reciprocal.1],
            moved_m: af.layout.lamps_moved_m(),
            civil: af.layout == Layout::Srinagar,
        }
    }

    /// Whether a circle on the ground touches what `terrain.frag` paints and
    /// lights of the airfield.
    pub(super) fn touches(&self, mid_m: DVec2, radius_m: f64) -> bool {
        let of = |v: [f32; 2]| DVec2::new(f64::from(v[0]), f64::from(v[1]));
        let (dir, size) = (of(self.dir_xz), of(self.size_m));
        let rel = mid_m - of(self.center_xz_m);
        let (across, along) = (rel.dot(DVec2::new(-dir.y, dir.x)), rel.dot(dir));
        // The far lamps shine to 480 m.
        let beside = across > -0.5 * size.y - 16.0 - radius_m
            && across < 480.0 + radius_m
            && along.abs() < 0.5 * size.x + 80.0 + radius_m;
        let civil = self.civil
            && across > -450.0 - radius_m
            && across < 130.0 + radius_m
            && along > -2_140.0 - radius_m
            && along < -1_500.0 + radius_m;
        beside || civil
    }
}

/// `AIRFIELD_FAR_M` in `terrain.frag`: from here on the airfield is faded out.
const AIRFIELD_FAR_M: f64 = 5000.0;

/// A runway number as it is painted, (tens, units); tens is -1 for
/// single-digit numbers, which carry no leading zero.
pub(super) fn painted_digits(n: u32) -> (f32, f32) {
    let tens = if n >= 10 { (n / 10) as f32 } else { -1.0 };
    (tens, (n % 10) as f32)
}

fn downsample_to_limit(mut raster: RgbaRaster, limit: u32, srgb: bool) -> RgbaRaster {
    while raster.width > limit || raster.height > limit {
        raster = raster.downsample(srgb);
    }
    raster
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
