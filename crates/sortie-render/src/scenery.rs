//! Static scenery: the airbase buildings beside the first airfield's apron
//! with their ground shadows, trees where the land-use map says forest
//! (`forest`), small things on open ground (`clutter`), and the detail of the
//! base that is only drawn close up (`close`).

pub(crate) mod close;
mod clutter;
mod forest;
mod houses;
mod plants;
mod ramp;
mod town;

use std::cell::Cell;
use std::sync::Arc;

use glam::{DVec2, DVec3, Mat4, Vec2, Vec3};
use sortie_gl::{
    AttribKind, BlendMode, Buffer, BufferKind, BufferUsage, CullMode, DepthMode, Gl, GlError,
    Program, ProgramDesc, Uniform, VertexArray, VertexAttribute,
};
use sortie_terrain::heightfield::Heightfield;
use sortie_terrain::landuse::LandUse;
use sortie_terrain::near::Surface;
use sortie_terrain::pack::Pack;
use sortie_terrain::town::Town;
use sortie_terrain::woods::{DRY_VALLEY_M, Soil};
use sortie_terrain::{SkyPreset, Terrain};

use crate::airbase::{Footprint, build_airbase};
use crate::atmosphere::{AtmosphereUniforms, QualityTier};
use crate::clouds::GroundShade;
use crate::color::Srgb8;
use crate::near_lamps::BasePlace;
use crate::range::{RangeProp, build_range};
use crate::renderer::NOWHERE;
use crate::scene::Scene;
use crate::sun_map::low_sun_fade;
use crate::uploads::UploadLimit;

const SCENERY_VERT: &str = include_str!("../../../data/shaders/scenery.vert");
const SCENERY_FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/near_lamps.frag"),
    include_str!("../../../data/shaders/base_lights.frag"),
    include_str!("../../../data/shaders/scenery.frag"),
);

/// Shadows of clouds and mountains on what `plant_shade.vert` is part of.
#[derive(Debug)]
struct PlantShade {
    u_camera_m: Uniform,
    u_shaded: Uniform,
    u_clouds: Uniform,
    u_clouds_depth_m: Uniform,
    u_clouds_rect: Uniform,
    u_clouds_ray: Uniform,
    u_sun_map: Uniform,
    u_sun_map_rect: Uniform,
}

impl PlantShade {
    fn new(p: &Program) -> Self {
        Self {
            u_camera_m: p.uniform("u_camera_m"),
            u_shaded: p.uniform("u_shaded"),
            u_clouds: p.uniform("u_clouds"),
            u_clouds_depth_m: p.uniform("u_clouds_depth_m"),
            u_clouds_rect: p.uniform("u_clouds_rect"),
            u_clouds_ray: p.uniform("u_clouds_ray"),
            u_sun_map: p.uniform("u_sun_map"),
            u_sun_map_rect: p.uniform("u_sun_map_rect"),
        }
    }

    /// Sets the uniforms of the bound program `p`. Uses units 4 and 8, where
    /// the terrain has the same maps.
    fn apply(
        &self,
        p: &Program,
        camera_m: DVec3,
        shade: Option<&GroundShade<'_>>,
    ) -> Result<(), GlError> {
        p.set_i32(&self.u_clouds, 4);
        p.set_i32(&self.u_sun_map, 8);
        p.set_vec3(&self.u_camera_m, camera_m.as_vec3().to_array());
        let Some(s) = shade else {
            p.set_f32(&self.u_shaded, 0.0);
            return Ok(());
        };
        s.clouds.bind(4)?;
        p.set_vec4(&self.u_clouds_rect, s.rect);
        p.set_vec3(&self.u_clouds_ray, s.ray);
        p.set_f32(&self.u_clouds_depth_m, s.depth_m);
        if let Some((map, rect)) = s.mountains {
            map.bind(8)?;
            p.set_vec4(&self.u_sun_map_rect, rect);
            p.set_f32(&self.u_shaded, 2.0);
        } else {
            p.set_f32(&self.u_shaded, 1.0);
        }
        Ok(())
    }
}

const ATTR_POSITION: u32 = 0;
const ATTR_NORMAL: u32 = 1;
const ATTR_COLOR: u32 = 2;
const ATTR_UV: u32 = 3;
/// Bytes per vertex: position (3 x f32), normal (4 x i8), colour (4 x u8),
/// uv (2 x f32).
const STRIDE: usize = 28;

/// Small deterministic hash generator (SplitMix64) seeded per grid point.
struct Rng(u64);

impl Rng {
    fn new(seed: u64, ix: i64, iz: i64) -> Self {
        let mut r = Self(
            seed ^ (ix as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
                ^ (iz as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f),
        );
        r.next();
        r
    }

    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        (z >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// What tree placement needs from a map: its heights and a one-bit
/// woodland mask at land-use resolution (core + optional outer), kept so
/// the layer can re-place trees as the camera moves.
#[derive(Debug, Clone)]
pub struct TreeGround {
    surface: Arc<Surface>,
    /// Corner and side of the core and of the outer map.
    core: (DVec2, f64),
    outer: Option<(DVec2, f64)>,
    cover: OpenCover,
    outer_cover: Option<OpenCover>,
    base_level_m: f64,
    sky: SkyPreset,
}

/// What covers the ground, as far as plants and stones care.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Growth {
    Rock,
    Scrub,
    Meadow,
    Wood,
}

/// One bit per land-use texel for each [`Growth`]; none for water, houses and
/// roads.
#[derive(Debug, Clone)]
struct OpenCover {
    open: Vec<u64>,
    rock: Vec<u64>,
    meadow: Vec<u64>,
    wood: Vec<u64>,
    leafy: Vec<u64>,
    size: u32,
}

impl OpenCover {
    fn new(
        lu: &sortie_terrain::LandUseMap,
        coast: bool,
        kept_free: impl Fn(usize) -> bool,
    ) -> Self {
        Self {
            open: land_use_mask(lu, coast, &kept_free, |c| {
                matches!(c, LandUse::Scrub | LandUse::Rock)
            }),
            rock: land_use_mask(lu, coast, &kept_free, |c| c == LandUse::Rock),
            meadow: land_use_mask(lu, coast, &kept_free, |c| {
                matches!(c, LandUse::Pasture | LandUse::Meadow | LandUse::Fallow)
            }),
            wood: land_use_mask(lu, coast, &kept_free, LandUse::is_canopy),
            leafy: land_use_mask(lu, false, &|_| false, |c| {
                c.is_canopy() && c != LandUse::Conifer
            }),
            size: lu.size(),
        }
    }
}

/// One bit per texel of `lu` whose class is `wanted`. On a map with a `coast`
/// texels next to water are left out: the shoreline is drawn smoother than
/// its texels, and nothing may stand in the sea.
fn land_use_mask(
    lu: &sortie_terrain::LandUseMap,
    coast: bool,
    kept_free: &impl Fn(usize) -> bool,
    wanted: impl Fn(LandUse) -> bool,
) -> Vec<u64> {
    let size = lu.size();
    let n = size as usize * size as usize;
    let mut mask = vec![0u64; n.div_ceil(64)];
    for (k, cover) in lu.texels().iter().enumerate() {
        if wanted(cover.class())
            && !(coast && sortie_terrain::woods::next_to_water(lu, k))
            && !kept_free(k)
        {
            mask[k / 64] |= 1 << (k % 64);
        }
    }
    mask
}

fn mask_at((corner, side): (DVec2, f64), mask: &[u64], size: u32, x: f64, z: f64) -> bool {
    let texel = side / f64::from(size);
    let i = ((x - corner.x) / texel).floor() as i64;
    let j = ((z - corner.y) / texel).floor() as i64;
    let n = i64::from(size);
    if i < 0 || j < 0 || i >= n || j >= n {
        return false;
    }
    let k = (j * n + i) as usize;
    mask[k / 64] & (1 << (k % 64)) != 0
}

impl TreeGround {
    /// Copies heights and woodland (conifer, broadleaf, orchard and
    /// hedgerow classes) from `terrain` (core and optional outer).
    pub fn new(terrain: &Terrain, surface: Arc<Surface>) -> Self {
        let coast = terrain.desc.sea_level_m.is_some();
        let square = |hf: &Heightfield| (hf.origin_m(), hf.extent_m());
        Self {
            surface,
            core: square(&terrain.heightfield),
            outer: terrain.outer.as_ref().map(|o| square(&o.heightfield)),
            cover: OpenCover::new(&terrain.land_use, coast, |k| {
                sortie_terrain::woods::on_way(terrain, terrain.land_use.size(), k)
            }),
            outer_cover: terrain
                .outer
                .as_ref()
                .map(|o| OpenCover::new(&o.land_use, coast, |_| false)),
            base_level_m: terrain.desc.base_level_m,
            sky: terrain.desc.sky,
        }
    }

    /// True if world `(x, z)` lies within the map.
    pub fn contains(&self, x: f64, z: f64) -> bool {
        self.surface.contains(x, z)
    }

    /// Ground height at world `(x, z)`.
    pub fn height_at(&self, x: f64, z: f64) -> f64 {
        self.surface.height_at(x, z)
    }

    /// The masks over `(x, z)`, with the square they cover.
    fn covers(&self, x: f64, z: f64) -> Option<((DVec2, f64), &OpenCover)> {
        if self.surface.in_core(x, z) {
            Some((self.core, &self.cover))
        } else {
            Some((self.outer?, self.outer_cover.as_ref()?))
        }
    }

    /// What grows at world `(x, z)`.
    pub(crate) fn growth(&self, x: f64, z: f64) -> Option<Growth> {
        let (at, c) = self.covers(x, z)?;
        let is = |mask: &[u64]| mask_at(at, mask, c.size, x, z);
        if is(&c.open) {
            Some(if is(&c.rock) {
                Growth::Rock
            } else {
                Growth::Scrub
            })
        } else if is(&c.meadow) {
            Some(Growth::Meadow)
        } else {
            is(&c.wood).then_some(Growth::Wood)
        }
    }

    /// Height of the ground as drawn near the camera with terrain cells of
    /// `cell_m` metres, so that small things neither float nor sink on the
    /// coarser tiers.
    fn drawn_height_at(&self, x: f64, z: f64, cell_m: f64) -> f64 {
        self.surface.drawn_height_at(x, z, cell_m)
    }

    /// Whether land use at world `(x, z)` grows trees.
    pub fn wooded(&self, x: f64, z: f64) -> bool {
        self.covers(x, z)
            .is_some_and(|(at, c)| mask_at(at, &c.wood, c.size, x, z))
    }
}

impl Soil for TreeGround {
    fn contains(&self, x: f64, z: f64) -> bool {
        Self::contains(self, x, z)
    }

    fn wooded(&self, x: f64, z: f64) -> bool {
        Self::wooded(self, x, z)
    }

    fn height_at(&self, x: f64, z: f64) -> f64 {
        Self::height_at(self, x, z)
    }

    fn broadleaf(&self, x: f64, z: f64, y: f64) -> bool {
        (self.sky == SkyPreset::HighDesert && y < DRY_VALLEY_M)
            || self
                .covers(x, z)
                .is_some_and(|(at, c)| mask_at(at, &c.leafy, c.size, x, z))
    }
}

/// Surface treatments the scenery shader draws from metre coordinates, sent
/// in the spare byte of the normal. The numbers must match `scenery.frag`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Finish {
    /// Flat colour, trees and shadows.
    Plain = 0,
    /// Ribbed sheet metal.
    Ribbed = 1,
    /// Cast concrete panels with rain streaks.
    Panels = 2,
    /// Rendered wall with rows of windows.
    Windows = 3,
    /// Glazing with mullions.
    Glass = 4,
    /// Sliding hangar door leaves.
    Door = 5,
    /// Chain-link mesh.
    Fence = 6,
    /// Small lamp seen from every side.
    Lamp = 7,
    /// Bright lamp seen only from the side it faces.
    Beam = 8,
    /// Glide-slope lamp: white above its angle (alpha, in 1/50 degree), red
    /// below.
    Papi = 9,
    /// Shines at night: lenses of flood lights and lit signs.
    Lit = 10,
    /// Courses of sandbags.
    Sandbag = 11,
    /// Wire baskets filled with earth.
    Basket = 12,
    /// Camouflage net, with holes.
    Net = 13,
    /// Coils of razor wire seen from the side; `uv` 0 to 1 across them.
    Razor = 14,
    /// Slats of a grille or a roller shutter.
    Louvre = 15,
    /// Canvas over bows 1 m apart.
    Canvas = 16,
    /// Yellow and black stripes.
    Hazard = 17,
    // The rest are for ground marks and panes, which are blended.
    /// Soft contact shadow; `uv` runs from -1 to 1 and the normal's x and z
    /// hold the soft share of each half side.
    Soft = 20,
    /// Paint on the ground, lit like it.
    Paint = 21,
    /// Clear glass.
    Pane = 22,
    /// Shadow of a building in the sun.
    Shade = 23,
}

/// Added to the finish of the simple shapes that close detail replaces: they
/// dissolve where it appears.
pub(crate) const STAND_IN: u8 = 32;
/// Added to the finish of what stands inside a building: no sun, little sky,
/// and the lamps under the roof.
pub(crate) const INDOOR: u8 = 64;

/// Vertex writer for the shared layout. Faces are drawn double-sided, so
/// winding does not matter; each face's normal is turned away from
/// `inside`, the centre of the solid being built.
pub(crate) struct Mesh {
    pub(crate) bytes: Vec<u8>,
    pub(crate) inside: Vec3,
    /// [`STAND_IN`], [`INDOOR`] or 0 for what is written next.
    pub(crate) flag: u8,
}

impl Mesh {
    pub(crate) fn new() -> Self {
        Self {
            bytes: Vec::new(),
            inside: Vec3::ZERO,
            flag: 0,
        }
    }

    fn outward(&self, n: Vec3, face_center: Vec3) -> Vec3 {
        if n.dot(face_center - self.inside) < 0.0 {
            -n
        } else {
            n
        }
    }

    fn vertex(&mut self, p: Vec3, n: Vec3, color: [u8; 4], uv: Vec2) {
        self.finished(p, n, color, uv, Finish::Plain);
    }

    pub(crate) fn finished(&mut self, p: Vec3, n: Vec3, color: [u8; 4], uv: Vec2, finish: Finish) {
        for f in [p.x, p.y, p.z] {
            self.bytes.extend_from_slice(&f.to_ne_bytes());
        }
        let q = |c: f32| (c.clamp(-1.0, 1.0) * 127.0).round() as i8 as u8;
        self.bytes
            .extend_from_slice(&[q(n.x), q(n.y), q(n.z), finish as u8 | self.flag]);
        self.bytes.extend_from_slice(&color);
        for f in [uv.x, uv.y] {
            self.bytes.extend_from_slice(&f.to_ne_bytes());
        }
    }

    /// Flat quad `a b c d` in a plain colour.
    pub(crate) fn quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3, color: [u8; 4]) {
        self.face([a, b, c, d], [Vec2::ZERO; 4], color, Finish::Plain);
    }

    /// Flat quad with a finish; `uv` is in metres.
    pub(crate) fn face(&mut self, p: [Vec3; 4], uv: [Vec2; 4], color: [u8; 4], finish: Finish) {
        let n = self.outward(
            (p[2] - p[0]).cross(p[3] - p[1]).normalize_or_zero(),
            (p[0] + p[1] + p[2] + p[3]) * 0.25,
        );
        for k in [0, 1, 2, 0, 2, 3] {
            self.finished(p[k], n, color, uv[k], finish);
        }
    }

    pub(crate) fn triangle(&mut self, a: Vec3, b: Vec3, c: Vec3, color: [u8; 4]) {
        let n = self.outward((b - a).cross(c - a).normalize_or_zero(), (a + b + c) / 3.0);
        for p in [a, b, c] {
            self.vertex(p, n, color, Vec2::ZERO);
        }
    }

    /// Lamp at `at` facing `dir`: the vertex shader turns it to the camera
    /// and keeps it from shrinking below a pixel.
    pub(crate) fn lamp(&mut self, at: Vec3, dir: Vec3, color: [u8; 4], finish: Finish) {
        let c = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| Vec2::new(x, y));
        for k in [0, 1, 2, 0, 2, 3] {
            self.finished(at, dir, color, c[k], finish);
        }
    }
}

/// Ground shadows of `footprints` for a sun towards `sun_dir`: the convex
/// hull of each footprint and its copy shifted along the sunlight, on the
/// ground. Parked jets drop the outline in `silhouettes`
/// instead. All fade out as the sun gets low (see [`low_sun_fade`]).
fn building_shadows(
    footprints: &[Footprint],
    silhouettes: &[[DVec2; 3]],
    sun_dir: Vec3,
) -> Vec<u8> {
    let mut mesh = Mesh::new();
    let fade = low_sun_fade(sun_dir.y);
    let alpha = (115.0 * fade).round() as u8;
    let jet_alpha = (130.0 * fade).round() as u8;
    if alpha == 0 {
        return mesh.bytes;
    }
    let shift = -DVec2::new(f64::from(sun_dir.x), f64::from(sun_dir.z)) / f64::from(sun_dir.y);
    for f in footprints {
        let mut pts: Vec<DVec2> = f.corners.to_vec();
        pts.extend(f.corners.iter().map(|c| *c + shift * f.height_m));
        let hull = convex_hull(&pts);
        if hull.len() < 3 {
            continue;
        }
        // The vertex shader brings it nearer to the eye than the ground.
        let y = (f.ground_m + 0.02) as f32;
        let alpha = (f32::from(alpha) * f.shade) as u8;
        let v = |p: DVec2| Vec3::new(p.x as f32, y, p.y as f32);
        for k in 1..hull.len() - 1 {
            // Upward-facing (counter-clockwise seen from above).
            let (a, b, c) = (v(hull[0]), v(hull[k]), v(hull[k + 1]));
            for p in [a, c, b] {
                mesh.finished(p, Vec3::Y, [0, 0, 0, alpha], Vec2::ZERO, Finish::Shade);
            }
        }
    }
    for t in silhouettes {
        for p in t.map(|p| p + shift * JET_SHADOW_HEIGHT_M) {
            let at = Vec3::new(p.x as f32, 0.02, p.y as f32);
            mesh.finished(at, Vec3::Y, [0, 0, 0, jet_alpha], Vec2::ZERO, Finish::Shade);
        }
    }
    mesh.bytes
}

/// See [`SceneryLayer::open_to_sun`]; `p` is relative to the airfield.
fn open_to_sun(
    footprints: &[Footprint],
    silhouettes: &[[DVec2; 3]],
    p: DVec2,
    sun_dir: Vec3,
) -> f32 {
    /// Lower things shade the legs at most.
    const TALL_M: f64 = 2.2;
    /// Farther from its corners nothing throws a shadow that matters.
    const FAR_M: f64 = 150.0;
    if sun_dir.y <= 0.0 {
        return 0.0;
    }
    let to_sun = DVec2::new(f64::from(sun_dir.x), f64::from(sun_dir.z)) / f64::from(sun_dir.y);
    let tall = |f: &&Footprint| {
        f.height_m > TALL_M && f.shade > 0.5 && f.corners[0].distance_squared(p) < FAR_M * FAR_M
    };
    let tall: Vec<&Footprint> = footprints.iter().filter(tall).collect();
    let spots = [(0.0, 0.0), (0.5, 0.0), (-0.5, 0.0), (0.0, 0.5), (0.0, -0.5)];
    let open = spots.iter().filter(|(x, z)| {
        let q = p + DVec2::new(*x, *z);
        let under_jet = q + to_sun * JET_SHADOW_HEIGHT_M;
        !tall
            .iter()
            .any(|f| meets(&f.corners, q, q + to_sun * f.height_m))
            && !silhouettes.iter().any(|t| meets(t, under_jet, under_jet))
    });
    open.count() as f32 / spots.len() as f32
}

/// Whether the way from `a` to `b` touches the convex shape `corners`, which
/// may run either way round.
fn meets(corners: &[DVec2], a: DVec2, b: DVec2) -> bool {
    let n = corners.len();
    let edge = |i: usize| (corners[i], corners[(i + 1) % n] - corners[i]);
    let area: f64 = (0..n)
        .map(|i| corners[i].perp_dot(corners[(i + 1) % n]))
        .sum();
    let (mut from, mut to) = (0.0_f64, 1.0_f64);
    for i in 0..n {
        let (at, along) = edge(i);
        // How far each end is inside of this edge.
        let inside = |p: DVec2| along.perp_dot(p - at) * area.signum();
        let (s, e) = (inside(a), inside(b));
        if s < 0.0 && e < 0.0 {
            return false;
        }
        if s < 0.0 {
            from = from.max(s / (s - e));
        } else if e < 0.0 {
            to = to.min(s / (s - e));
        }
    }
    from <= to
}

/// Height of a parked jet's wing, which throws most of its shadow.
const JET_SHADOW_HEIGHT_M: f64 = 1.9;

/// Convex hull (Andrew's monotone chain), counter-clockwise in x/z.
fn convex_hull(points: &[DVec2]) -> Vec<DVec2> {
    let mut p = points.to_vec();
    p.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let cross = |o: DVec2, a: DVec2, b: DVec2| (a - o).perp_dot(b - o);
    let mut lower: Vec<DVec2> = Vec::new();
    for &q in &p {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], q) <= 0.0 {
            lower.pop();
        }
        lower.push(q);
    }
    let mut upper: Vec<DVec2> = Vec::new();
    for &q in p.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], q) <= 0.0 {
            upper.pop();
        }
        upper.push(q);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Layout of a vertex of [`STRIDE`] bytes.
const ATTRIBUTES: [VertexAttribute; 4] = [
    VertexAttribute {
        location: ATTR_POSITION,
        components: 3,
        kind: AttribKind::F32,
        offset: 0,
    },
    VertexAttribute {
        location: ATTR_NORMAL,
        components: 4,
        kind: AttribKind::I8Norm,
        offset: 12,
    },
    VertexAttribute {
        location: ATTR_COLOR,
        components: 4,
        kind: AttribKind::U8Norm,
        offset: 16,
    },
    VertexAttribute {
        location: ATTR_UV,
        components: 2,
        kind: AttribKind::F32,
        offset: 20,
    },
];

/// One vertex buffer with its draw count and batch origin.
#[derive(Debug)]
struct Batch {
    vbo: Buffer,
    vao: VertexArray,
    count: usize,
    origin: DVec3,
}

impl Batch {
    fn new(gl: &Gl) -> Result<Self, GlError> {
        let vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Static)?;
        let vao = gl.create_vertex_array(&vbo, None, STRIDE, &ATTRIBUTES)?;
        Ok(Self {
            vbo,
            vao,
            count: 0,
            origin: DVec3::ZERO,
        })
    }

    fn set(&mut self, bytes: &[u8], origin: DVec3) -> Result<(), GlError> {
        self.count = bytes.len() / STRIDE;
        self.origin = origin;
        if self.count > 0 {
            self.vbo.upload(bytes)?;
        }
        Ok(())
    }
}

/// Trees, ground clutter and airbase buildings for one map.
#[derive(Debug)]
pub struct SceneryLayer {
    ground: Arc<TreeGround>,
    ground_linear: [f32; 3],
    program: Program,
    atmo: AtmosphereUniforms,
    u_view_proj: Uniform,
    u_origin_rel_m: Uniform,
    u_mode: Uniform,
    u_fade_end_m: Uniform,
    u_base_rel_m: Uniform,
    u_rwy_dir: Uniform,
    u_base: Uniform,
    /// Direction of the first runway in x and z; zero without an airfield.
    rwy_dir: [f32; 2],
    /// `Layout::lamps_moved_m` of the field.
    base_moved_m: [f32; 4],
    buildings: Batch,
    /// Pieces of `buildings`, so that what is behind the camera is left out.
    building_cells: Vec<close::Cell>,
    shadows: Batch,
    footprints: Vec<Footprint>,
    /// The airbase's part of `buildings` and `footprints`; the rest is the
    /// bombing range.
    base_mesh: Vec<u8>,
    base_footprints: usize,
    range: Vec<RangeProp>,
    silhouettes: Vec<[DVec2; 3]>,
    shadow_sun: Option<[f32; 3]>,
    close: Option<close::CloseLayer>,
    forest: forest::Forest,
    clutter: clutter::ClutterLayer,
    /// Real buildings of a pack.
    houses: Option<houses::Houses>,
    /// Real buildings of the map itself.
    town: Option<town::TownLayer>,
    ramp: ramp::RampLayer,
    /// Whether the driver has finished `program`; see [`NOWHERE`].
    warm: Cell<bool>,
}

impl SceneryLayer {
    /// Builds the airbase and prepares the tree batch for `terrain`.
    pub fn new(
        gl: &Gl,
        terrain: &Terrain,
        surface: Arc<Surface>,
        pack: Option<&Pack>,
        tier: QualityTier,
    ) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label: "scenery",
            vertex: SCENERY_VERT,
            fragment: SCENERY_FRAG,
            attributes: &[
                (ATTR_POSITION, "a_position"),
                (ATTR_NORMAL, "a_normal"),
                (ATTR_COLOR, "a_color"),
                (ATTR_UV, "a_uv"),
            ],
            fragment_output: "frag_color",
        })?;
        let mut buildings = Batch::new(gl)?;
        let mut footprints = Vec::new();
        let mut silhouettes = Vec::new();
        let mut base_mesh = Vec::new();
        let mut close = None;
        let mut rwy_dir = [0.0; 2];
        let mut base_moved_m = [0.0; 4];
        if let Some(af) = terrain.desc.airfields.first() {
            let base = build_airbase(terrain, af, tier);
            buildings.origin = DVec3::new(af.center_x_m, af.elevation_m, af.center_z_m);
            let (s, c) = af.heading_deg.to_radians().sin_cos();
            rwy_dir = [s as f32, -c as f32];
            base_moved_m = af.layout.lamps_moved_m();
            base_mesh = base.mesh;
            close = Some(close::CloseLayer::new(
                gl,
                &base.close,
                buildings.origin,
                tier,
            )?);
            footprints = base.footprints;
            silhouettes = base.silhouettes;
        }
        let (bytes, building_cells) = close::far_cells(&base_mesh);
        let origin = buildings.origin;
        buildings.set(&bytes, origin)?;
        let dp = terrain.desc.palette.distant_plain;
        tracing::info!(
            "scenery: {} building triangles, {} footprints",
            buildings.count / 3,
            footprints.len()
        );
        let houses = match pack {
            Some(p) => {
                let north = terrain.desc.sky == SkyPreset::Nordic;
                houses::Houses::new(gl, p, &surface, north, tier)?
            }
            None => None,
        };
        // The lowest tier does not even read them.
        let homes = if tier == QualityTier::Potato {
            None
        } else {
            Town::load(&terrain.dir).unwrap_or_else(|e| {
                tracing::warn!("{e}");
                None
            })
        };
        let town = match homes {
            Some(t) => {
                let corner = terrain.heightfield.origin_m();
                town::TownLayer::new(gl, &t, &surface, corner, tier)?
            }
            None => None,
        };
        let ground = Arc::new(TreeGround::new(terrain, surface));
        let mut shadows = Batch::new(gl)?;
        shadows.origin = buildings.origin;
        Ok(Self {
            ground: ground.clone(),
            ground_linear: Srgb8::new(dp[0], dp[1], dp[2]).to_linear(),
            atmo: AtmosphereUniforms::new(&program),
            u_view_proj: program.uniform("u_view_proj"),
            u_origin_rel_m: program.uniform("u_origin_rel_m"),
            u_mode: program.uniform("u_mode"),
            u_fade_end_m: program.uniform("u_fade_end_m"),
            u_base_rel_m: program.uniform("u_base_rel_m"),
            u_rwy_dir: program.uniform("u_rwy_dir"),
            u_base: program.uniform("u_base"),
            rwy_dir,
            base_moved_m,
            program,
            buildings,
            building_cells,
            shadows,
            base_mesh,
            base_footprints: footprints.len(),
            range: Vec::new(),
            footprints,
            silhouettes,
            shadow_sun: None,
            close,
            forest: forest::Forest::new(gl, &ground, tier)?,
            clutter: clutter::ClutterLayer::new(gl, terrain, &ground, tier)?,
            houses,
            town,
            ramp: ramp::RampLayer::new(gl)?,
            warm: Cell::new(false),
        })
    }

    /// Plants what comes into range, within `limit`, and moves the building shadows when the
    /// sun has moved.
    pub fn prepare(&mut self, scene: &Scene, limit: &mut UploadLimit) -> Result<(), GlError> {
        let cam = scene.camera_pos_m;
        self.forest.prepare(cam, limit)?;
        self.clutter.prepare(&self.ground, cam, limit)?;
        self.ramp.prepare(scene)?;
        if scene.ordnance.range != self.range {
            self.range.clone_from(&scene.ordnance.range);
            self.footprints.truncate(self.base_footprints);
            let mut mesh = Mesh::new();
            mesh.bytes.clone_from(&self.base_mesh);
            let origin = self.buildings.origin;
            build_range(&self.range, origin, &mut mesh, &mut self.footprints);
            let (bytes, cells) = close::far_cells(&mesh.bytes);
            self.buildings.set(&bytes, origin)?;
            self.building_cells = cells;
            self.shadow_sun = None;
        }
        let sun = scene.view.sun_dir;
        let sun_moved = self.shadow_sun.is_none_or(|old| {
            (old[0] - sun[0]).abs() + (old[1] - sun[1]).abs() + (old[2] - sun[2]).abs() > 1e-3
        });
        if sun_moved && !self.footprints.is_empty() {
            let bytes =
                building_shadows(&self.footprints, &self.silhouettes, Vec3::from_array(sun));
            let origin = self.shadows.origin;
            self.shadows.set(&bytes, origin)?;
            self.shadow_sun = Some(sun);
        }
        Ok(())
    }

    /// Where the airbase with its lamps is, seen from `cam`.
    pub(crate) fn base_place(&self, cam: DVec3) -> Option<BasePlace> {
        (self.rwy_dir != [0.0; 2]).then(|| BasePlace {
            middle_rel_m: (self.buildings.origin - cam).as_vec3(),
            along: self.rwy_dir,
            moved_m: self.base_moved_m,
        })
    }

    /// Share of the ground round `at` (world metres) that no building or
    /// parked jet shades from the sun.
    pub(crate) fn open_to_sun(&self, at: DVec3, sun_dir: Vec3) -> f32 {
        let p = at - self.buildings.origin;
        open_to_sun(
            &self.footprints,
            &self.silhouettes,
            DVec2::new(p.x, p.z),
            sun_dir,
        )
    }

    /// Draws clutter, building shadows, the taxi line, buildings, the ground
    /// crew and trees. Call after the
    /// terrain.
    pub fn draw(
        &self,
        gl: &Gl,
        scene: &Scene,
        view_proj: Mat4,
        shade: Option<&GroundShade<'_>>,
    ) -> Result<(), GlError> {
        self.clutter
            .draw(gl, scene, view_proj, shade, self.ground_linear)?;
        self.draw_buildings(gl, scene, view_proj)?;
        if let Some(town) = &self.town {
            let base = self.buildings.origin;
            town.draw(
                gl,
                scene,
                view_proj,
                shade,
                self.ground_linear,
                base,
                self.rwy_dir,
            )?;
        }
        self.forest
            .draw(gl, scene, view_proj, shade, self.ground_linear)
    }

    fn draw_buildings(&self, gl: &Gl, scene: &Scene, view_proj: Mat4) -> Result<(), GlError> {
        if self.buildings.count == 0 {
            return Ok(());
        }
        let p = &self.program;
        p.bind();
        self.atmo
            .apply_to_land(p, &scene.view, &scene.palette, self.ground_linear);
        p.set_mat4(&self.u_view_proj, &view_proj.to_cols_array());
        gl.set_cull(CullMode::None);
        let cam = scene.camera_pos_m;
        let rel = |b: &Batch| (b.origin - cam).as_vec3().to_array();

        let eye = (cam - self.buildings.origin).as_vec3();
        p.set_vec3(&self.u_base_rel_m, rel(&self.buildings));
        p.set_vec2(&self.u_rwy_dir, self.rwy_dir);
        p.set_vec4(&self.u_base, self.base_moved_m);
        let range_m = self.close.as_ref().map_or(0.0, |c| c.range_m());
        let blended = |mode: BlendMode| {
            gl.set_blend(mode);
            gl.set_depth(DepthMode::TestOnly);
            p.set_f32(&self.u_mode, 2.0);
        };

        // On the ground: paint and contact shadows, then the sun's shadows on
        // top of the paint, then the guide line.
        blended(BlendMode::Alpha);
        if let Some(close) = &self.close {
            p.set_vec3(&self.u_origin_rel_m, rel(&self.buildings));
            p.set_f32(&self.u_fade_end_m, range_m);
            close.marks.draw(gl, eye, &view_proj, range_m)?;
            p.set_f32(&self.u_fade_end_m, 0.0);
        }
        for b in [&self.shadows, &self.ramp.marks] {
            if b.count == 0 {
                continue;
            }
            p.set_vec3(&self.u_origin_rel_m, rel(b));
            gl.draw_triangles(&b.vao, 0, b.count)?;
        }
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);
        p.set_f32(&self.u_mode, 0.0);
        p.set_vec3(&self.u_origin_rel_m, rel(&self.buildings));
        if !self.warm.replace(true) {
            p.set_mat4(&self.u_view_proj, &NOWHERE.to_cols_array());
            gl.draw_triangles(&self.buildings.vao, 0, 3)?;
            p.set_mat4(&self.u_view_proj, &view_proj.to_cols_array());
        }
        // Below zero, only the simple shapes make way for the close ones.
        p.set_f32(&self.u_fade_end_m, -range_m);
        for (first, count) in close::visible(&self.building_cells, eye, &view_proj, f32::MAX, 3) {
            gl.draw_triangles(&self.buildings.vao, first, count)?;
        }
        if let Some(close) = &self.close {
            p.set_f32(&self.u_fade_end_m, range_m);
            close.solid.draw(gl, eye, &view_proj, range_m)?;
            blended(BlendMode::Alpha);
            close.panes.draw(gl, eye, &view_proj, range_m)?;
            gl.set_blend(BlendMode::Opaque);
            gl.set_depth(DepthMode::TestAndWrite);
            p.set_f32(&self.u_mode, 0.0);
        }
        p.set_f32(&self.u_fade_end_m, 0.0);
        if let Some(h) = &self.houses {
            h.draw(gl, p, &self.u_origin_rel_m, cam, &view_proj)?;
        }
        if self.ramp.solid.count > 0 {
            p.set_vec3(&self.u_origin_rel_m, rel(&self.ramp.solid));
            gl.draw_triangles(&self.ramp.solid.vao, 0, self.ramp.solid.count)?;
        }
        gl.set_cull(CullMode::Back);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadow_hull_contains_footprint_and_falls_away_from_the_sun() {
        let f = Footprint {
            corners: [
                DVec2::new(0.0, 0.0),
                DVec2::new(10.0, 0.0),
                DVec2::new(10.0, 10.0),
                DVec2::new(0.0, 10.0),
            ],
            height_m: 10.0,
            ground_m: 0.0,
            shade: 1.0,
        };
        let bytes = building_shadows(&[f], &[], Vec3::new(1.0, 1.0, 0.0).normalize());
        let n = bytes.len() / STRIDE;
        assert!(n >= 6 && n.is_multiple_of(3));
        let xs: Vec<f32> = (0..n)
            .map(|k| {
                f32::from_ne_bytes(
                    bytes[k * STRIDE..k * STRIDE + 4]
                        .try_into()
                        .expect("4 bytes"),
                )
            })
            .collect();
        let min_x = xs.iter().copied().fold(f32::MAX, f32::min);
        // Sun from +X at 45 degrees: the shadow reaches 10 m towards -X.
        assert!((min_x + 10.0).abs() < 1e-3, "{min_x}");
        assert!(building_shadows(&[f], &[], Vec3::new(0.0, -1.0, 0.0)).is_empty());
    }

    #[test]
    fn behind_a_building_the_ground_is_shaded() {
        let square = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        let mut f = Footprint {
            corners: square.map(|(x, z)| DVec2::new(x, z)),
            height_m: 10.0,
            ground_m: 0.0,
            shade: 1.0,
        };
        let sun = Vec3::new(1.0, 1.0, 0.0).normalize();
        for _ in 0..2 {
            let open = |x: f64, z: f64| open_to_sun(&[f], &[], DVec2::new(x, z), sun);
            // The shadow of 10 m reaches from the wall at 0 to -10.
            assert_eq!(open(-5.0, 5.0), 0.0);
            assert_eq!(open(-12.0, 5.0), 1.0);
            assert_eq!(open(15.0, 5.0), 1.0);
            assert_eq!(open(-5.0, 15.0), 1.0);
            let edge = open(-10.0, 5.0);
            assert!(edge > 0.0 && edge < 1.0, "{edge}");
            // The corners may run either way round.
            f.corners.reverse();
        }
        let wing = [(0.0, 0.0), (4.0, 0.0), (0.0, 4.0)].map(|(x, z)| DVec2::new(x, z));
        let up = Vec3::Y;
        assert_eq!(open_to_sun(&[], &[wing], DVec2::new(1.2, 1.2), up), 0.0);
        assert_eq!(open_to_sun(&[], &[wing], DVec2::new(5.0, 5.0), up), 1.0);
    }

    #[test]
    fn hull_of_a_square_and_inner_point() {
        let pts = [
            DVec2::new(0.0, 0.0),
            DVec2::new(1.0, 0.0),
            DVec2::new(1.0, 1.0),
            DVec2::new(0.0, 1.0),
            DVec2::new(0.5, 0.5),
        ];
        assert_eq!(convex_hull(&pts).len(), 4);
    }
}
