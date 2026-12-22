//! Static scenery: conifers where the land-use map says forest, and the
//! airbase buildings beside the first airfield's apron with their ground
//! shadows.
//!
//! `sortie-gl` targets GL 3.1, which has no vertex attribute divisor, so
//! instead of instancing the trees are batched: every tree in range is
//! written into one vertex buffer around a batch origin, rebuilt only when
//! the camera has moved [`TREE_REBUILD_M`] from it. Trees are two crossed
//! alpha-tested cards (three within [`TREE_NEAR_M`] on Medium and High);
//! beyond the tier's range the forest is the terrain's macro texture.

mod clutter;

use glam::{DVec2, DVec3, Mat4, Vec2, Vec3};
use sortie_gl::{
    AttribKind, BlendMode, Buffer, BufferKind, BufferUsage, CullMode, DepthMode, Filter, Gl,
    GlError, Program, ProgramDesc, Texture2d, TextureDesc, TextureFormat, Uniform, VertexArray,
    VertexAttribute, Wrap,
};
use sortie_terrain::Terrain;
use sortie_terrain::desc::AirfieldDesc;
use sortie_terrain::heightfield::Heightfield;
use sortie_terrain::landuse::LandUse;

use crate::atmosphere::{AtmosphereUniforms, QualityTier};
use crate::color::Srgb8;
use crate::scene::Scene;

const SCENERY_VERT: &str = include_str!("../../../data/shaders/scenery.vert");
const SCENERY_FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/scenery.frag"),
);

const ATTR_POSITION: u32 = 0;
const ATTR_NORMAL: u32 = 1;
const ATTR_COLOR: u32 = 2;
const ATTR_UV: u32 = 3;
/// Bytes per vertex: position (3 x f32), normal (4 x i8), colour (4 x u8),
/// uv (2 x f32).
const STRIDE: usize = 28;

/// Camera travel that triggers a tree rebuild, in metres.
pub const TREE_REBUILD_M: f64 = 300.0;
/// Trees closer than this get a third card (Medium and High).
pub const TREE_NEAR_M: f64 = 350.0;
/// Spacing of the jittered grid trees are placed on, in metres.
const TREE_SPACING_M: f64 = 14.0;
/// Side of the coarse blocks used to skip treeless ground quickly.
const BLOCK_M: f64 = 280.0;
/// Steepest ground that holds trees (rise over run).
const MAX_TREE_SLOPE: f64 = 0.9;
/// Tree atlas: two silhouettes side by side, each this wide and twice as tall.
const TREE_TILE: u32 = 64;

/// Tree range and cap for a tier.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TreeBudget {
    /// Farthest tree from the batch origin, in metres.
    pub range_m: f64,
    /// Most trees in one batch (nearest kept).
    pub max_trees: usize,
    /// Whether near trees get a third card.
    pub near_cards: bool,
}

impl TreeBudget {
    /// Budget for `tier`: Potato keeps trees to about 10k triangles.
    pub fn for_tier(tier: QualityTier) -> Self {
        match tier {
            QualityTier::Potato => Self {
                range_m: 1500.0,
                max_trees: 2500,
                near_cards: false,
            },
            QualityTier::Medium => Self {
                range_m: 2500.0,
                max_trees: 9000,
                near_cards: true,
            },
            QualityTier::High => Self {
                range_m: 3500.0,
                max_trees: 22_000,
                near_cards: true,
            },
        }
    }
}

/// One placed tree.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tree {
    /// Foot of the trunk in world metres.
    pub base_m: DVec3,
    /// Height in metres.
    pub height_m: f32,
    /// Rotation about the vertical, radians.
    pub yaw: f32,
    /// Atlas silhouette, 0 or 1.
    pub variant: u8,
    /// Brightness tint, around 1.
    pub tint: f32,
}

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
    hf: Heightfield,
    cover: OpenCover,
    outer_cover: Option<OpenCover>,
    mask: Vec<u64>,
    size: u32,
    outer_hf: Option<Heightfield>,
    outer_mask: Vec<u64>,
    outer_size: u32,
    base_level_m: f64,
}

/// Ground that grows no trees, one bit per land-use texel: `open` is scrub
/// or rock, `rock` is rock.
#[derive(Debug, Clone)]
struct OpenCover {
    open: Vec<u64>,
    rock: Vec<u64>,
    size: u32,
}

impl OpenCover {
    fn new(lu: &sortie_terrain::LandUseMap) -> Self {
        Self {
            open: land_use_mask(lu, |c| matches!(c, LandUse::Scrub | LandUse::Rock)),
            rock: land_use_mask(lu, |c| c == LandUse::Rock),
            size: lu.size(),
        }
    }
}

fn build_woodland_mask(lu: &sortie_terrain::LandUseMap) -> Vec<u64> {
    land_use_mask(lu, |c| {
        matches!(
            c,
            LandUse::Conifer | LandUse::Deciduous | LandUse::Orchard | LandUse::Hedgerow
        )
    })
}

fn land_use_mask(lu: &sortie_terrain::LandUseMap, wanted: impl Fn(LandUse) -> bool) -> Vec<u64> {
    let size = lu.size();
    let n = size as usize * size as usize;
    let mut mask = vec![0u64; n.div_ceil(64)];
    for (k, cover) in lu.texels().iter().enumerate() {
        if wanted(cover.class()) {
            mask[k / 64] |= 1 << (k % 64);
        }
    }
    mask
}

fn mask_at(hf: &Heightfield, mask: &[u64], size: u32, x: f64, z: f64) -> bool {
    let texel = hf.extent_m() / f64::from(size);
    let i = ((x - hf.origin_m().x) / texel).floor() as i64;
    let j = ((z - hf.origin_m().y) / texel).floor() as i64;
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
    pub fn new(terrain: &Terrain) -> Self {
        let mask = build_woodland_mask(&terrain.land_use);
        let size = terrain.land_use.size();
        let (outer_hf, outer_mask, outer_size) = match &terrain.outer {
            Some(o) => (
                Some(o.heightfield.clone()),
                build_woodland_mask(&o.land_use),
                o.land_use.size(),
            ),
            None => (None, Vec::new(), 0),
        };
        Self {
            hf: terrain.heightfield.clone(),
            cover: OpenCover::new(&terrain.land_use),
            outer_cover: terrain.outer.as_ref().map(|o| OpenCover::new(&o.land_use)),
            mask,
            size,
            outer_hf,
            outer_mask,
            outer_size,
            base_level_m: terrain.desc.base_level_m,
        }
    }

    /// True if world `(x, z)` lies within the map.
    pub fn contains(&self, x: f64, z: f64) -> bool {
        self.outer_hf.as_ref().unwrap_or(&self.hf).contains(x, z)
    }

    /// Ground height at world `(x, z)` (core inside its square, outer elsewhere).
    pub fn height_at(&self, x: f64, z: f64) -> f64 {
        if self.hf.contains(x, z) {
            self.hf.height_at(x, z)
        } else if let Some(outer) = &self.outer_hf {
            outer.height_at(x, z)
        } else {
            self.hf.height_at(x, z)
        }
    }

    /// What lies on open ground at world `(x, z)`: `Some(true)` for rock,
    /// `Some(false)` for scrub, `None` for anything else.
    fn open_rock(&self, x: f64, z: f64) -> Option<bool> {
        let (hf, c) = if self.hf.contains(x, z) {
            (&self.hf, &self.cover)
        } else {
            (self.outer_hf.as_ref()?, self.outer_cover.as_ref()?)
        };
        mask_at(hf, &c.open, c.size, x, z).then(|| mask_at(hf, &c.rock, c.size, x, z))
    }

    /// Height of the ground as drawn near the camera with terrain cells of
    /// `cell_m` metres, so that small things neither float nor sink on the
    /// coarser tiers.
    fn drawn_height_at(&self, x: f64, z: f64, cell_m: f64) -> f64 {
        let hf = match &self.outer_hf {
            Some(outer) if !self.hf.contains(x, z) => outer,
            _ => &self.hf,
        };
        let cell = cell_m.max(hf.spacing_m());
        let g = (DVec2::new(x, z) - hf.origin_m()) / cell;
        let c = g.floor();
        let (u, v) = (g.x - c.x, g.y - c.y);
        let h = |i: f64, j: f64| {
            let p = hf.origin_m() + (c + DVec2::new(i, j)) * cell;
            hf.height_at(p.x, p.y)
        };
        let (ha, hd) = (h(0.0, 0.0), h(1.0, 1.0));
        if u >= v {
            let hb = h(1.0, 0.0);
            ha + (hb - ha) * u + (hd - hb) * v
        } else {
            let hc = h(0.0, 1.0);
            ha + (hc - ha) * v + (hd - hc) * u
        }
    }

    /// Whether land use at world `(x, z)` grows trees.
    pub fn wooded(&self, x: f64, z: f64) -> bool {
        if self.hf.contains(x, z) {
            mask_at(&self.hf, &self.mask, self.size, x, z)
        } else if let Some(outer) = &self.outer_hf {
            mask_at(outer, &self.outer_mask, self.outer_size, x, z)
        } else {
            false
        }
    }
}

/// Trees within `budget.range_m` of `center` (nearest `max_trees` kept),
/// placed on a jittered grid that does not depend on the camera, so the
/// same tree stands in the same place in every batch.
pub fn place_trees(ground: &TreeGround, center: DVec3, budget: &TreeBudget) -> Vec<Tree> {
    let r = budget.range_m;
    let mut out: Vec<(f64, Tree)> = Vec::new();
    let b0 = ((center.x - r) / BLOCK_M).floor() as i64;
    let b1 = ((center.x + r) / BLOCK_M).ceil() as i64;
    let c0 = ((center.z - r) / BLOCK_M).floor() as i64;
    let c1 = ((center.z + r) / BLOCK_M).ceil() as i64;
    let per_block = (BLOCK_M / TREE_SPACING_M).round() as i64;
    for bz in c0..c1 {
        for bx in b0..b1 {
            let (x0, z0) = (bx as f64 * BLOCK_M, bz as f64 * BLOCK_M);
            // Nearest point of the block to the centre.
            let nx = center.x.clamp(x0, x0 + BLOCK_M);
            let nz = center.z.clamp(z0, z0 + BLOCK_M);
            if (nx - center.x).hypot(nz - center.z) > r {
                continue;
            }
            // Skip blocks with no woodland at their centre or corners.
            let probes = [
                (0.5, 0.5),
                (0.05, 0.05),
                (0.95, 0.05),
                (0.05, 0.95),
                (0.95, 0.95),
            ];
            if !probes
                .iter()
                .any(|&(u, v)| ground.wooded(x0 + u * BLOCK_M, z0 + v * BLOCK_M))
            {
                continue;
            }
            for k in 0..per_block {
                for i in 0..per_block {
                    let gx = bx * per_block + i;
                    let gz = bz * per_block + k;
                    let mut rng = Rng::new(0x7ee5, gx, gz);
                    // Open stands: not every grid point holds a tree.
                    if rng.next() > 0.7 {
                        continue;
                    }
                    let x = (gx as f64 + 0.1 + 0.8 * rng.next()) * TREE_SPACING_M;
                    let z = (gz as f64 + 0.1 + 0.8 * rng.next()) * TREE_SPACING_M;
                    let d = (x - center.x).hypot(z - center.z);
                    if d > r || !ground.contains(x, z) || !ground.wooded(x, z) {
                        continue;
                    }
                    let h = ground.height_at(x, z);
                    let sx = ground.height_at(x + 6.0, z) - ground.height_at(x - 6.0, z);
                    let sz = ground.height_at(x, z + 6.0) - ground.height_at(x, z - 6.0);
                    if (sx.hypot(sz) / 12.0) > MAX_TREE_SLOPE {
                        continue;
                    }
                    let height_m =
                        (11.0 + 17.0 * rng.next() * rng.next() + 4.0 * rng.next()) as f32;
                    out.push((
                        d,
                        Tree {
                            base_m: DVec3::new(x, h - 0.3, z),
                            height_m,
                            yaw: (rng.next() * std::f64::consts::PI) as f32,
                            variant: u8::from(rng.next() > 0.5),
                            tint: (0.82 + 0.3 * rng.next()) as f32,
                        },
                    ));
                }
            }
        }
    }
    if out.len() > budget.max_trees {
        out.select_nth_unstable_by(budget.max_trees, |a, b| a.0.total_cmp(&b.0));
        out.truncate(budget.max_trees);
    }
    out.into_iter().map(|(_, t)| t).collect()
}

/// Tree atlas (sRGB RGBA, `2 * tile` wide, `2 * tile` tall): two conifer
/// silhouettes with whorled, ragged crowns, darker inside, a short trunk.
pub fn tree_atlas(tile: u32) -> Vec<u8> {
    let (w, h) = (tile * 2, tile * 2);
    let mut out = vec![0u8; (w * h * 4) as usize];
    for v in 0..2u32 {
        let whorls = if v == 0 { 9.0 } else { 7.0 };
        let crown_base = if v == 0 { 0.10 } else { 0.16 };
        let mut rng = Rng::new(0x7ee5_a71a, i64::from(v), 0);
        let jag: Vec<f64> = (0..64).map(|_| rng.next()).collect();
        for j in 0..h {
            // Row 0 is the bottom of the tree (t = 0 at the uv origin).
            let y = (f64::from(j) + 0.5) / f64::from(h);
            for i in 0..tile {
                let x = (f64::from(i) + 0.5) / f64::from(tile) - 0.5;
                let mut a = 0.0;
                let mut shade = 0.0;
                let mut rgb = [0.0; 3];
                if y > crown_base {
                    let t = (y - crown_base) / (1.0 - crown_base);
                    let whorl = (t * whorls).fract();
                    let k = ((t * 63.0) as usize).min(63);
                    let half =
                        0.46 * (1.0 - t).powf(0.95) * (0.62 + 0.38 * whorl) * (0.85 + 0.3 * jag[k]);
                    if x.abs() < half {
                        let inner = 1.0 - x.abs() / half.max(1e-6);
                        // Gaps between branches let light through.
                        let hole = ((x * 97.0 + y * 61.0 + f64::from(v) * 13.0).sin() * 0.5 + 0.5)
                            > 0.86
                            && inner < 0.6;
                        if !hole {
                            a = 1.0;
                            shade = 0.72 + 0.28 * whorl - 0.18 * inner;
                            rgb = [0.25, 0.33, 0.22];
                        }
                    }
                }
                if a == 0.0 && y < crown_base + 0.12 && x.abs() < 0.035 {
                    a = 1.0;
                    shade = 0.8;
                    rgb = [0.33, 0.25, 0.19];
                }
                let o = ((j * w + v * tile + i) * 4) as usize;
                for c in 0..3 {
                    out[o + c] = ((rgb[c] * shade).clamp(0.0, 1.0) * 255.0).round() as u8;
                }
                out[o + 3] = (a * 255.0) as u8;
            }
        }
    }
    out
}

/// Vertex writer for the shared layout. Faces are drawn double-sided, so
/// winding does not matter; each face's normal is turned away from
/// `inside`, the centre of the solid being built.
struct Mesh {
    bytes: Vec<u8>,
    inside: Vec3,
}

impl Mesh {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            inside: Vec3::ZERO,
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
        for f in [p.x, p.y, p.z] {
            self.bytes.extend_from_slice(&f.to_ne_bytes());
        }
        let q = |c: f32| (c.clamp(-1.0, 1.0) * 127.0).round() as i8 as u8;
        self.bytes.extend_from_slice(&[q(n.x), q(n.y), q(n.z), 0]);
        self.bytes.extend_from_slice(&color);
        for f in [uv.x, uv.y] {
            self.bytes.extend_from_slice(&f.to_ne_bytes());
        }
    }

    /// Flat-shaded quad `a b c d` (counter-clockwise seen from outside).
    fn quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3, color: [u8; 4]) {
        let n = self.outward(
            (b - a).cross(d - a).normalize_or_zero(),
            (a + b + c + d) * 0.25,
        );
        for p in [a, b, c, a, c, d] {
            self.vertex(p, n, color, Vec2::ZERO);
        }
    }

    fn triangle(&mut self, a: Vec3, b: Vec3, c: Vec3, color: [u8; 4]) {
        let n = self.outward((b - a).cross(c - a).normalize_or_zero(), (a + b + c) / 3.0);
        for p in [a, b, c] {
            self.vertex(p, n, color, Vec2::ZERO);
        }
    }
}

/// A building footprint in runway space and its height, for its shadow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Footprint {
    /// Corners in world x/z metres relative to the airfield centre.
    pub corners: [DVec2; 4],
    /// Effective shadow-casting height in metres.
    pub height_m: f64,
    /// Ground height relative to the airfield elevation.
    pub ground_m: f64,
}

/// Runway frame: across (right of the heading) and along the heading.
#[derive(Debug, Clone, Copy)]
struct Frame {
    right: DVec2,
    along: DVec2,
}

impl Frame {
    fn new(af: &AirfieldDesc) -> Self {
        let h = af.heading_deg.to_radians();
        Self {
            right: DVec2::new(h.cos(), h.sin()),
            along: DVec2::new(h.sin(), -h.cos()),
        }
    }

    /// World x/z offset of runway-space `(across, along)`.
    fn xz(&self, across: f64, along: f64) -> DVec2 {
        self.right * across + self.along * along
    }
}

/// Builder for airbase buildings in runway space.
struct Base<'a> {
    mesh: Mesh,
    frame: Frame,
    terrain: &'a Terrain,
    center: DVec3,
    footprints: Vec<Footprint>,
}

/// Building palette (sRGB).
const CONCRETE: [u8; 4] = [168, 164, 154, 255];
const CONCRETE_DARK: [u8; 4] = [120, 118, 112, 255];
const METAL: [u8; 4] = [150, 156, 150, 255];
const ROOF: [u8; 4] = [112, 114, 112, 255];
const DOOR: [u8; 4] = [88, 92, 90, 255];
const WALL_LIGHT: [u8; 4] = [196, 190, 176, 255];
const GLASS: [u8; 4] = [40, 52, 62, 255];
const TANK: [u8; 4] = [206, 206, 198, 255];

impl Base<'_> {
    /// Local ground height (relative to the airfield) under runway point.
    fn ground(&self, across: f64, along: f64) -> f64 {
        let p = self.frame.xz(across, along);
        let (x, z) = (self.center.x + p.x, self.center.z + p.y);
        if self.terrain.contains(x, z) {
            self.terrain.height_at(x, z) - self.center.y
        } else {
            0.0
        }
    }

    /// Point in batch space from runway space plus height above `ground`.
    fn p(&self, across: f64, along: f64, y: f64) -> Vec3 {
        let xz = self.frame.xz(across, along);
        Vec3::new(xz.x as f32, y as f32, xz.y as f32)
    }

    fn footprint(&mut self, a0: f64, a1: f64, l0: f64, l1: f64, height_m: f64, ground_m: f64) {
        let c = [(a0, l0), (a1, l0), (a1, l1), (a0, l1)].map(|(a, l)| self.frame.xz(a, l));
        self.footprints.push(Footprint {
            corners: c,
            height_m,
            ground_m,
        });
    }

    /// Box spanning across `a0..a1`, along `l0..l1`, from the ground up to
    /// `top` metres; walls and roof in two colours.
    #[allow(clippy::too_many_arguments)]
    fn block(
        &mut self,
        a0: f64,
        a1: f64,
        l0: f64,
        l1: f64,
        top: f64,
        wall: [u8; 4],
        roof: [u8; 4],
    ) {
        let g = self.ground((a0 + a1) * 0.5, (l0 + l1) * 0.5);
        let (y0, y1) = (g - 1.0, g + top);
        self.block_at(a0, a1, l0, l1, y0, y1, wall, roof);
        self.footprint(a0, a1, l0, l1, top, g);
    }

    #[allow(clippy::too_many_arguments)]
    fn block_at(
        &mut self,
        a0: f64,
        a1: f64,
        l0: f64,
        l1: f64,
        y0: f64,
        y1: f64,
        wall: [u8; 4],
        roof: [u8; 4],
    ) {
        self.mesh.inside = self.p((a0 + a1) * 0.5, (l0 + l1) * 0.5, (y0 + y1) * 0.5);
        let c = [(a0, l0), (a1, l0), (a1, l1), (a0, l1)];
        for k in 0..4 {
            let (pa, pb) = (c[k], c[(k + 1) % 4]);
            let (b0, b1) = (self.p(pa.0, pa.1, y0), self.p(pb.0, pb.1, y0));
            let (t0, t1) = (self.p(pa.0, pa.1, y1), self.p(pb.0, pb.1, y1));
            self.mesh.quad(b0, t0, t1, b1, wall);
        }
        let r = c.map(|(a, l)| self.p(a, l, y1));
        self.mesh.quad(r[0], r[3], r[2], r[1], roof);
    }

    /// Arched shell (hardened shelter or hangar): the arch spans across
    /// `a0..a1`, the shell runs along `l0..l1`; the door end faces the
    /// apron (low across).
    #[allow(clippy::too_many_arguments)]
    fn arch(
        &mut self,
        a0: f64,
        a1: f64,
        l0: f64,
        l1: f64,
        rise: f64,
        wall_h: f64,
        shell: [u8; 4],
        door: [u8; 4],
    ) {
        // Shell axis runs across (doors face the apron at a0); the arch
        // profile spans along.
        const SEG: usize = 10;
        let g = self.ground((a0 + a1) * 0.5, (l0 + l1) * 0.5);
        self.mesh.inside = self.p((a0 + a1) * 0.5, (l0 + l1) * 0.5, g + 0.5);
        let profile: Vec<(f64, f64)> = (0..=SEG)
            .map(|s| {
                let th = std::f64::consts::PI * s as f64 / SEG as f64;
                let l = (l0 + l1) * 0.5 - (l1 - l0) * 0.5 * th.cos();
                (l, g + wall_h + rise * th.sin())
            })
            .collect();
        for s in 0..SEG {
            let (la, ya) = profile[s];
            let (lb, yb) = profile[s + 1];
            self.mesh.quad(
                self.p(a1, la, ya),
                self.p(a1, lb, yb),
                self.p(a0, lb, yb),
                self.p(a0, la, ya),
                shell,
            );
        }
        if wall_h > 0.0 {
            // Low side walls under the arch springing.
            let (gl, gy) = (l0, g - 1.0);
            self.mesh.quad(
                self.p(a0, gl, gy),
                self.p(a0, gl, g + wall_h),
                self.p(a1, gl, g + wall_h),
                self.p(a1, gl, gy),
                shell,
            );
            self.mesh.quad(
                self.p(a1, l1, gy),
                self.p(a1, l1, g + wall_h),
                self.p(a0, l1, g + wall_h),
                self.p(a0, l1, gy),
                shell,
            );
        }
        // End walls: door end at a0, closed end at a1, as fans.
        let base = g - 1.0;
        for s in 0..SEG {
            let (la, ya) = profile[s];
            let (lb, yb) = profile[s + 1];
            self.mesh.quad(
                self.p(a0, la, base),
                self.p(a0, la, ya),
                self.p(a0, lb, yb),
                self.p(a0, lb, base),
                door,
            );
            self.mesh.quad(
                self.p(a1, lb, base),
                self.p(a1, lb, yb),
                self.p(a1, la, ya),
                self.p(a1, la, base),
                CONCRETE_DARK,
            );
        }
        self.footprint(a0, a1, l0, l1, (wall_h + rise) * 0.8, g);
    }

    /// Vertical cylinder (fuel tank) at runway point, 12 sides.
    fn tank(&mut self, across: f64, along: f64, radius: f64, height: f64) {
        const SIDES: usize = 12;
        let g = self.ground(across, along);
        self.mesh.inside = self.p(across, along, g + height * 0.5);
        let ring: Vec<(f64, f64)> = (0..SIDES)
            .map(|s| {
                let a = std::f64::consts::TAU * s as f64 / SIDES as f64;
                (across + radius * a.cos(), along + radius * a.sin())
            })
            .collect();
        let top = self.p(across, along, g + height + 0.6);
        for s in 0..SIDES {
            let (pa, pb) = (ring[s], ring[(s + 1) % SIDES]);
            let (b0, b1) = (self.p(pa.0, pa.1, g - 1.0), self.p(pb.0, pb.1, g - 1.0));
            let (t0, t1) = (
                self.p(pa.0, pa.1, g + height),
                self.p(pb.0, pb.1, g + height),
            );
            self.mesh.quad(b1, t1, t0, b0, TANK);
            self.mesh.triangle(t1, top, t0, TANK);
        }
        self.footprint(
            across - radius,
            across + radius,
            along - radius,
            along + radius,
            height * 0.9,
            g,
        );
    }
}

/// Airbase layout east of the apron (runway space, metres): hardened
/// shelters, two maintenance hangars, the tower, low support buildings and
/// a fuel farm. Returns the mesh bytes (batch origin = airfield centre at
/// its elevation) and footprints for shadows.
fn build_airbase(terrain: &Terrain, af: &AirfieldDesc) -> (Vec<u8>, Vec<Footprint>) {
    let mut b = Base {
        mesh: Mesh::new(),
        frame: Frame::new(af),
        terrain,
        center: DVec3::new(af.center_x_m, af.elevation_m, af.center_z_m),
        footprints: Vec::new(),
    };
    // Hardened aircraft shelters: 34 m deep, 24 m wide, doors to the apron.
    for along in [-290.0, -235.0, 235.0, 290.0] {
        b.arch(
            232.0,
            266.0,
            along - 12.0,
            along + 12.0,
            9.0,
            0.0,
            CONCRETE,
            DOOR,
        );
    }
    // Maintenance hangars: 50 m deep, 56 m wide, low walls under the arch.
    for along in [-120.0, 120.0] {
        b.arch(
            228.0,
            278.0,
            along - 28.0,
            along + 28.0,
            7.0,
            7.0,
            METAL,
            DOOR,
        );
    }
    // Tower: base block, shaft, glazed cab, roof.
    let g = b.ground(250.0, 0.0);
    b.block(240.0, 262.0, -16.0, 6.0, 8.0, WALL_LIGHT, ROOF);
    b.block_at(246.0, 252.0, 8.0, 14.0, g - 1.0, g + 22.0, WALL_LIGHT, ROOF);
    b.block_at(244.5, 253.5, 6.5, 15.5, g + 22.0, g + 26.0, GLASS, ROOF);
    b.block_at(244.0, 254.0, 6.0, 16.0, g + 26.0, g + 26.8, ROOF, ROOF);
    b.footprint(246.0, 252.0, 8.0, 14.0, 26.0, g);
    // Support buildings: operations, fire station, workshops, stores.
    let support = [
        (300.0, 336.0, -60.0, -20.0, 7.0),
        (300.0, 326.0, 20.0, 62.0, 6.0),
        (300.0, 340.0, 170.0, 200.0, 8.0),
        (300.0, 322.0, -200.0, -168.0, 5.0),
        (352.0, 380.0, -40.0, 30.0, 5.5),
        (290.0, 312.0, 360.0, 400.0, 4.5),
    ];
    for (a0, a1, l0, l1, h) in support {
        b.block(a0, a1, l0, l1, h, WALL_LIGHT, ROOF);
    }
    // Fuel farm north of the apron.
    for (k, along) in [430.0, 462.0, 494.0].into_iter().enumerate() {
        b.tank(330.0 + 6.0 * k as f64, along, 11.0, 9.0);
    }
    (b.mesh.bytes, b.footprints)
}

/// Ground shadows of `footprints` for a sun towards `sun_dir`: the convex
/// hull of each footprint and its copy shifted along the sunlight, drawn
/// 0.2 m above the ground. Empty when the sun is down.
fn building_shadows(footprints: &[Footprint], sun_dir: Vec3) -> Vec<u8> {
    let mut mesh = Mesh::new();
    if sun_dir.y < 0.05 {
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
        let y = (f.ground_m + 0.2) as f32;
        let v = |p: DVec2| Vec3::new(p.x as f32, y, p.y as f32);
        for k in 1..hull.len() - 1 {
            // Upward-facing (counter-clockwise seen from above).
            let (a, b, c) = (v(hull[0]), v(hull[k]), v(hull[k + 1]));
            for p in [a, c, b] {
                mesh.vertex(p, Vec3::Y, [0, 0, 0, 115], Vec2::ZERO);
            }
        }
    }
    mesh.bytes
}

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

/// Writes tree cards around `origin` (batch space = world minus origin).
fn tree_mesh(trees: &[Tree], origin: DVec3, budget: &TreeBudget) -> Vec<u8> {
    let mut mesh = Mesh::new();
    for t in trees {
        let base = (t.base_m - origin).as_vec3();
        let near = budget.near_cards && (t.base_m - origin).length() < TREE_NEAR_M;
        let cards = if near { 3 } else { 2 };
        let half_w = t.height_m * 0.34;
        let u0 = f32::from(t.variant) * 0.5;
        let tint = (186.0 * t.tint).clamp(0.0, 255.0) as u8;
        let color = [tint, tint, tint, 255];
        for c in 0..cards {
            let a = t.yaw + std::f32::consts::PI * c as f32 / cards as f32;
            let dir = Vec3::new(a.cos(), 0.0, a.sin());
            let n = Vec3::new(-dir.z, 0.35, dir.x).normalize();
            let (l, r) = (base - dir * half_w, base + dir * half_w);
            let up = Vec3::Y * t.height_m;
            let quad = [
                (l, Vec2::new(u0, 0.0)),
                (r, Vec2::new(u0 + 0.5, 0.0)),
                (r + up, Vec2::new(u0 + 0.5, 1.0)),
                (l + up, Vec2::new(u0, 1.0)),
            ];
            for k in [0, 1, 2, 0, 2, 3] {
                mesh.vertex(quad[k].0, n, color, quad[k].1);
            }
        }
    }
    mesh.bytes
}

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
        let vao = gl.create_vertex_array(
            &vbo,
            None,
            STRIDE,
            &[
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
            ],
        )?;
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
    ground: TreeGround,
    budget: TreeBudget,
    ground_linear: [f32; 3],
    program: Program,
    atmo: AtmosphereUniforms,
    u_view_proj: Uniform,
    u_origin_rel_m: Uniform,
    u_trees: Uniform,
    u_mode: Uniform,
    atlas: Texture2d,
    trees: Batch,
    buildings: Batch,
    shadows: Batch,
    footprints: Vec<Footprint>,
    shadow_sun: Option<[f32; 3]>,
    tree_center: Option<DVec3>,
    tree_count: usize,
    clutter: clutter::ClutterLayer,
}

impl SceneryLayer {
    /// Builds the airbase and prepares the tree batch for `terrain`.
    pub fn new(gl: &Gl, terrain: &Terrain, tier: QualityTier) -> Result<Self, GlError> {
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
        let atlas_bytes = tree_atlas(TREE_TILE);
        let atlas = gl.create_texture_2d(&TextureDesc {
            width: TREE_TILE * 2,
            height: TREE_TILE * 2,
            format: TextureFormat::Srgba8,
            filter: Filter::Trilinear,
            wrap: Wrap::Clamp,
            anisotropy: 1.0,
            data: Some(&atlas_bytes),
        })?;
        let mut buildings = Batch::new(gl)?;
        let mut footprints = Vec::new();
        if let Some(af) = terrain.desc.airfields.first() {
            let (bytes, fp) = build_airbase(terrain, af);
            buildings.set(
                &bytes,
                DVec3::new(af.center_x_m, af.elevation_m, af.center_z_m),
            )?;
            footprints = fp;
        }
        let dp = terrain.desc.palette.distant_plain;
        tracing::info!(
            "scenery: {} building triangles, {} footprints",
            buildings.count / 3,
            footprints.len()
        );
        let mut shadows = Batch::new(gl)?;
        shadows.origin = buildings.origin;
        Ok(Self {
            ground: TreeGround::new(terrain),
            budget: TreeBudget::for_tier(tier),
            ground_linear: Srgb8::new(dp[0], dp[1], dp[2]).to_linear(),
            atmo: AtmosphereUniforms::new(&program),
            u_view_proj: program.uniform("u_view_proj"),
            u_origin_rel_m: program.uniform("u_origin_rel_m"),
            u_trees: program.uniform("u_trees"),
            u_mode: program.uniform("u_mode"),
            program,
            atlas,
            trees: Batch::new(gl)?,
            buildings,
            shadows,
            footprints,
            shadow_sun: None,
            tree_center: None,
            tree_count: 0,
            clutter: clutter::ClutterLayer::new(gl, terrain, tier)?,
        })
    }

    /// Trees in the current batch.
    pub fn tree_count(&self) -> usize {
        self.tree_count
    }

    /// Rebuilds the tree batch when the camera has moved far enough and the
    /// building shadows when the sun has moved.
    pub fn prepare(&mut self, scene: &Scene) -> Result<(), GlError> {
        let cam = scene.camera_pos_m;
        let moved = self.tree_center.is_none_or(|c| {
            (DVec2::new(c.x, c.z) - DVec2::new(cam.x, cam.z)).length() > TREE_REBUILD_M
        });
        if moved {
            let trees = place_trees(&self.ground, cam, &self.budget);
            let origin = DVec3::new(cam.x, self.ground.base_level_m, cam.z);
            let bytes = tree_mesh(&trees, origin, &self.budget);
            self.trees.set(&bytes, origin)?;
            self.tree_center = Some(cam);
            self.tree_count = trees.len();
        }
        self.clutter.prepare(&self.ground, cam)?;
        let sun = scene.view.sun_dir;
        let sun_moved = self.shadow_sun.is_none_or(|old| {
            (old[0] - sun[0]).abs() + (old[1] - sun[1]).abs() + (old[2] - sun[2]).abs() > 1e-3
        });
        if sun_moved && !self.footprints.is_empty() {
            let bytes = building_shadows(&self.footprints, Vec3::from_array(sun));
            let origin = self.shadows.origin;
            self.shadows.set(&bytes, origin)?;
            self.shadow_sun = Some(sun);
        }
        Ok(())
    }

    /// Draws building shadows, buildings and trees. Call after the terrain.
    pub fn draw(&self, gl: &Gl, scene: &Scene, view_proj: Mat4) -> Result<(), GlError> {
        self.clutter
            .draw(gl, scene, view_proj, self.ground_linear)?;
        if self.trees.count == 0 && self.buildings.count == 0 {
            return Ok(());
        }
        let p = &self.program;
        p.bind();
        self.atmo
            .apply(p, &scene.view, &scene.palette, self.ground_linear);
        p.set_mat4(&self.u_view_proj, &view_proj.to_cols_array());
        gl.set_cull(CullMode::None);
        self.atlas.bind(0)?;
        p.set_i32(&self.u_trees, 0);
        let cam = scene.camera_pos_m;
        let rel = |b: &Batch| (b.origin - cam).as_vec3().to_array();

        if self.shadows.count > 0 {
            gl.set_blend(BlendMode::Alpha);
            gl.set_depth(DepthMode::TestOnly);
            p.set_f32(&self.u_mode, 2.0);
            p.set_vec3(&self.u_origin_rel_m, rel(&self.shadows));
            gl.draw_triangles(&self.shadows.vao, 0, self.shadows.count)?;
        }
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);
        if self.buildings.count > 0 {
            p.set_f32(&self.u_mode, 0.0);
            p.set_vec3(&self.u_origin_rel_m, rel(&self.buildings));
            gl.draw_triangles(&self.buildings.vao, 0, self.buildings.count)?;
        }
        if self.trees.count > 0 {
            p.set_f32(&self.u_mode, 1.0);
            p.set_vec3(&self.u_origin_rel_m, rel(&self.trees));
            gl.draw_triangles(&self.trees.vao, 0, self.trees.count)?;
        }
        gl.set_cull(CullMode::Back);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sierra() -> Terrain {
        Terrain::load(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../data/terrain/sierra"
        )))
        .expect("sierra terrain")
    }

    #[test]
    fn trees_grow_only_on_wooded_gentle_ground_and_respect_the_cap() {
        let t = sierra();
        let g = TreeGround::new(&t);
        // A valley-floor stand of trees found in the land-use map.
        let center = DVec3::new(-1600.0, 1300.0, -9280.0);
        let budget = TreeBudget::for_tier(QualityTier::Potato);
        let trees = place_trees(&g, center, &budget);
        assert!(!trees.is_empty());
        assert!(trees.len() <= budget.max_trees);
        for tr in &trees {
            assert!(g.wooded(tr.base_m.x, tr.base_m.z));
            let ground = t.height_at(tr.base_m.x, tr.base_m.z);
            assert!((tr.base_m.y - ground).abs() < 1.0);
            assert!((9.0..=33.0).contains(&tr.height_m));
            let d = (tr.base_m.x - center.x).hypot(tr.base_m.z - center.z);
            assert!(d <= budget.range_m + 1e-6);
        }
        // The same grid point gives the same tree whatever the batch centre.
        let moved = place_trees(&g, center + DVec3::new(150.0, 0.0, 0.0), &budget);
        let shared = trees.iter().filter(|a| moved.contains(a)).count();
        assert!(shared > trees.len() / 3, "{shared} of {}", trees.len());
    }

    #[test]
    fn no_trees_on_the_desert_airfield() {
        let t = sierra();
        let af = t.desc.airfields.first().expect("airfield");
        let trees = place_trees(
            &TreeGround::new(&t),
            DVec3::new(af.center_x_m, af.elevation_m, af.center_z_m),
            &TreeBudget {
                range_m: 600.0,
                max_trees: 10_000,
                near_cards: true,
            },
        );
        assert!(trees.is_empty(), "{} trees on the airfield", trees.len());
    }

    #[test]
    fn potato_tree_triangles_fit_the_budget() {
        let b = TreeBudget::for_tier(QualityTier::Potato);
        // Two cards of two triangles each.
        assert!(b.max_trees * 4 <= 10_000);
    }

    #[test]
    fn airbase_is_small_and_clear_of_runway_and_apron() {
        let t = sierra();
        let af = t.desc.airfields.first().expect("airfield");
        let (bytes, fp) = build_airbase(&t, af);
        let tris = bytes.len() / STRIDE / 3;
        assert!(tris > 300 && tris < 2500, "{tris} triangles");
        let frame = Frame::new(af);
        for f in &fp {
            for c in f.corners {
                // Back into runway space: across must be beyond the apron.
                let across = c.dot(frame.right);
                assert!(across > 215.0, "building at across {across:.0} m");
            }
        }
    }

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
        };
        let bytes = building_shadows(&[f], Vec3::new(1.0, 1.0, 0.0).normalize());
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
        assert!(building_shadows(&[f], Vec3::new(0.0, -1.0, 0.0)).is_empty());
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

    #[test]
    fn tree_atlas_has_crowns_and_clear_sky() {
        let a = tree_atlas(32);
        let w = 64usize;
        let alpha = |i: usize, j: usize| a[(j * w + i) * 4 + 3];
        for v in 0..2usize {
            // Middle of the crown is solid, top corners are clear.
            assert_eq!(alpha(v * 32 + 16, 24), 255);
            assert_eq!(alpha(v * 32 + 1, 62), 0);
            assert_eq!(alpha(v * 32 + 30, 62), 0);
        }
    }
}
