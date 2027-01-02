//! Small plants and stones: things of a size the eye knows, close enough to
//! rush past. What grows depends on the land cover and the map.
//!
//! The ground around the camera is divided into tiles, each with its own
//! buffers, built on a worker thread as they come into range. Objects
//! in a tile are stored in the order they appear with approach, so a distant
//! tile draws only the first part of its buffer. Bushes and boulders reach
//! far in large tiles; grass is a second, denser and nearer layer.

use std::cell::Cell;
use std::sync::Arc;

use glam::{DVec2, DVec3, Mat4, Vec2, Vec3, Vec4Swizzles};
use sortie_gl::{
    BlendMode, Buffer, BufferKind, BufferUsage, CullMode, DepthMode, Filter, Gl, GlError,
    IndexType, Program, ProgramDesc, Texture2d, TextureDesc, TextureFormat, Uniform, VertexArray,
    Wrap,
};
use sortie_terrain::{SkyPreset, Terrain};

use crate::airbase::Frame;

use super::plants::{FROM_ABOVE, PLANTS, Plant, plant_atlas};
use super::{
    ATTR_COLOR, ATTR_NORMAL, ATTR_POSITION, ATTR_UV, ATTRIBUTES, Batch, Growth, PlantShade, Rng,
    STRIDE, TreeGround,
};
use crate::atmosphere::{AtmosphereUniforms, QualityTier};
use crate::clouds::GroundShade;
use crate::near_ground::{JUMP_M, drawn_cell_m};
use crate::renderer::NOWHERE;
use crate::scene::Scene;
use crate::uploads::UploadLimit;
use crate::weld::weld;
use crate::worker::Pool;

const CLUTTER_VERT: &str = concat!(
    include_str!("../../../../data/shaders/plant_shade.vert"),
    include_str!("../../../../data/shaders/clutter.vert"),
);
const CLUTTER_FRAG: &str = concat!(
    include_str!("../../../../data/shaders/common.frag"),
    include_str!("../../../../data/shaders/atmosphere.frag"),
    include_str!("../../../../data/shaders/near_lamps.frag"),
    include_str!("../../../../data/shaders/noise.frag"),
    include_str!("../../../../data/shaders/clutter.frag"),
);

/// Most tiles of a layer handed to the driver in one frame.
const TILES_PER_FRAME: usize = 3;
/// Most tiles on their way from the worker.
const MOST_WAITING: usize = 16;
/// Steepest ground that holds anything (rise over run).
const MAX_SLOPE: f64 = 1.0;
/// Bushes grow only below this altitude, metres; boulders lie anywhere.
const BUSH_LINE_M: f64 = 2700.0;
/// Tallest object, metres, with the slope it may stand on.
const TALLEST_M: f32 = 4.0;
/// Runway space kept clear around the airfield: across from and to, and the
/// length beyond each runway end, metres.
const AIRFIELD_CLEAR_M: (f64, f64, f64) = (-90.0, 620.0, 350.0);

/// Texels across one plant of the atlas, by tier.
fn atlas_side(tier: QualityTier) -> usize {
    match tier {
        QualityTier::Potato => 48,
        QualityTier::Medium => 96,
        QualityTier::High => 160,
    }
}

/// Range and density of one layer for a tier.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ClutterBudget {
    /// Only grass and other low plants, instead of bushes and boulders.
    grass: bool,
    /// Side of a tile, metres.
    tile_m: f64,
    /// Farthest object from the camera, metres.
    range_m: f64,
    /// Spacing of the jittered grid objects are placed on, metres.
    spacing_m: f64,
    /// Corners of a boulder seen from above.
    rock_sides: usize,
}

impl ClutterBudget {
    fn brush(tier: QualityTier) -> Self {
        let (range_m, spacing_m, rock_sides) = match tier {
            QualityTier::Potato => (450.0, 8.8, 4),
            QualityTier::Medium => (700.0, 5.0, 5),
            QualityTier::High => (900.0, 3.6, 7),
        };
        Self {
            grass: false,
            tile_m: 160.0,
            range_m,
            spacing_m,
            rock_sides,
        }
    }

    /// Potato has no grass.
    fn grass(tier: QualityTier) -> Option<Self> {
        let (range_m, spacing_m) = match tier {
            QualityTier::Potato => return None,
            QualityTier::Medium => (90.0, 1.5),
            QualityTier::High => (130.0, 0.9),
        };
        Some(Self {
            grass: true,
            tile_m: 40.0,
            range_m,
            spacing_m,
            rock_sides: 3,
        })
    }

    /// Tiles from the camera's own to the farthest in range.
    fn reach(&self) -> i64 {
        (self.range_m / self.tile_m).ceil() as i64
    }

    /// Distance in the plane from `at` to `tile`.
    fn distance_to(&self, at: DVec2, tile: (i64, i64)) -> f64 {
        let gap = |c: f64, i: i64| {
            ((c - (i as f64 + 0.5) * self.tile_m).abs() - self.tile_m * 0.5).max(0.0)
        };
        gap(at.x, tile.0).hypot(gap(at.y, tile.1))
    }
}

/// Part of a tile's objects shown at `dist_m`. `clutter.vert` repeats it.
fn shown_fraction(dist_m: f64, range_m: f64) -> f64 {
    let t = (1.0 - dist_m / range_m).clamp(0.0, 1.0);
    (1.6 * t * t).min(1.0)
}

/// Ground kept clear for the runway, taxiway, apron and buildings.
#[derive(Debug, Clone, Copy)]
struct ClearArea {
    frame: Frame,
    center: DVec2,
    half_length_m: f64,
    /// `Layout::clear_m` of the field.
    more_m: Option<(f64, f64, f64, f64)>,
}

impl ClearArea {
    fn contains(&self, x: f64, z: f64) -> bool {
        let d = DVec2::new(x, z) - self.center;
        let (from, to, beyond) = AIRFIELD_CLEAR_M;
        let (across, along) = (d.dot(self.frame.right), d.dot(self.frame.along));
        let more = (self.more_m).is_some_and(|(a0, a1, l0, l1)| {
            (a0..=a1).contains(&across) && (l0..=l1).contains(&along)
        });
        more || (from..=to).contains(&across) && along.abs() < self.half_length_m + beyond
    }
}

/// One tile's mesh around its origin.
#[derive(Debug, Default)]
struct TileMesh {
    bytes: Vec<u8>,
    /// Corners of the triangles, in the order of the objects.
    indices: Vec<u32>,
    /// Index count up to and including each object.
    ends: Vec<u32>,
    origin: DVec3,
    min_y_m: f64,
    max_y_m: f64,
}

/// Smooth noise in `0..1` with features of about `size_m`.
fn patches(x: f64, z: f64, size_m: f64) -> f64 {
    let (gx, gz) = (x / size_m, z / size_m);
    let (i, k) = (gx.floor(), gz.floor());
    let ease = |t: f64| t * t * (3.0 - 2.0 * t);
    let (u, v) = (ease(gx - i), ease(gz - k));
    let at = |a: i64, b: i64| Rng::new(0x5a6e, i as i64 + a, k as i64 + b).next();
    let near = at(0, 0) + (at(1, 0) - at(0, 0)) * u;
    let far = at(0, 1) + (at(1, 1) - at(0, 1)) * u;
    near + (far - near) * v
}

fn push_vertex(out: &mut Vec<u8>, p: Vec3, n: Vec3, rank: f32, color: [u8; 4], uv: Vec2) {
    for f in [p.x, p.y, p.z] {
        out.extend_from_slice(&f.to_ne_bytes());
    }
    let q = |c: f32| (c.clamp(-1.0, 1.0) * 127.0).round() as i8 as u8;
    out.extend_from_slice(&[q(n.x), q(n.y), q(n.z), q(rank)]);
    out.extend_from_slice(&color);
    for f in [uv.x, uv.y] {
        out.extend_from_slice(&f.to_ne_bytes());
    }
}

/// Colour of rock, 8-bit sRGB.
fn rock_tone(sky: SkyPreset) -> [f32; 3] {
    match sky {
        SkyPreset::Nordic => [108.0, 108.0, 103.0],
        SkyPreset::HighDesert | SkyPreset::Temperate | SkyPreset::HighMountain => {
            [130.0, 122.0, 110.0]
        }
    }
}

/// How a plant looks on a map: from fresh to dry, 8-bit sRGB, and its height
/// in metres from the usual to the largest. ESTIMATED by eye and from what
/// such plants commonly reach.
#[derive(Debug, Clone, Copy)]
struct Species {
    plant: Plant,
    fresh: [f32; 3],
    dry: [f32; 3],
    height_m: [f64; 2],
}

const fn species(plant: Plant, fresh: [f32; 3], dry: [f32; 3], height_m: [f64; 2]) -> Species {
    Species {
        plant,
        fresh,
        dry,
        height_m,
    }
}

const SAGE: Species = species(
    Plant::Sage,
    [134.0, 140.0, 118.0],
    [160.0, 152.0, 126.0],
    [0.7, 1.7],
);
const RABBITBRUSH: Species = species(
    Plant::Shrub,
    [122.0, 130.0, 86.0],
    [164.0, 150.0, 96.0],
    [0.6, 1.5],
);
const PINYON: Species = species(
    Plant::Sapling,
    [84.0, 98.0, 68.0],
    [104.0, 110.0, 80.0],
    [1.4, 3.6],
);
const BUNCH_GRASS: Species = species(
    Plant::Tuft,
    [158.0, 152.0, 104.0],
    [188.0, 172.0, 128.0],
    [0.35, 0.7],
);
const JUNIPER: Species = species(
    Plant::Mat,
    [70.0, 88.0, 58.0],
    [98.0, 104.0, 70.0],
    [0.5, 1.3],
);
const WILLOW: Species = species(
    Plant::Shrub,
    [96.0, 116.0, 62.0],
    [128.0, 130.0, 78.0],
    [0.8, 2.4],
);
const YOUNG_BIRCH: Species = species(
    Plant::Sapling,
    [98.0, 122.0, 58.0],
    [130.0, 136.0, 72.0],
    [1.2, 3.4],
);
const HEATHER: Species = species(
    Plant::Heather,
    [98.0, 88.0, 62.0],
    [122.0, 90.0, 80.0],
    [0.25, 0.5],
);
const FERN: Species = species(
    Plant::Fern,
    [92.0, 118.0, 52.0],
    [126.0, 124.0, 66.0],
    [0.4, 0.9],
);
const GREEN_GRASS: Species = species(
    Plant::Grass,
    [98.0, 120.0, 56.0],
    [142.0, 140.0, 84.0],
    [0.3, 0.65],
);
const STRAW: Species = species(
    Plant::Grass,
    [150.0, 144.0, 94.0],
    [182.0, 166.0, 120.0],
    [0.3, 0.6],
);

/// What a place grows: share of boulders, then plants to choose from evenly.
fn community(sky: SkyPreset, growth: Growth, grass: bool) -> (f64, &'static [Species]) {
    if sky == SkyPreset::HighMountain {
        return match (growth, grass) {
            (Growth::Rock, false) => (0.45, &[JUNIPER]),
            (Growth::Scrub, false) => (0.05, &[JUNIPER, WILLOW, BUNCH_GRASS]),
            (Growth::Meadow, false) => (0.01, &[WILLOW, GREEN_GRASS, BUNCH_GRASS]),
            (Growth::Wood, false) => (0.05, &[JUNIPER, FERN, WILLOW]),
            (Growth::Meadow, true) => (0.0, &[GREEN_GRASS, GREEN_GRASS, STRAW]),
            (Growth::Wood, true) => (0.04, &[FERN, GREEN_GRASS]),
            (Growth::Scrub, true) => (0.10, &[BUNCH_GRASS, GREEN_GRASS, STRAW]),
            (Growth::Rock, true) => (0.50, &[BUNCH_GRASS]),
        };
    }
    let north = sky == SkyPreset::Nordic;
    match (north, growth, grass) {
        (false, Growth::Rock, false) => (0.45, &[SAGE, RABBITBRUSH, JUNIPER]),
        (false, Growth::Scrub, false) => (0.04, &[SAGE, SAGE, SAGE, RABBITBRUSH, BUNCH_GRASS]),
        (false, Growth::Meadow, false) => (0.02, &[RABBITBRUSH, WILLOW, BUNCH_GRASS]),
        (false, Growth::Wood, false) => (0.05, &[PINYON, SAGE, JUNIPER, RABBITBRUSH]),
        (false, Growth::Meadow | Growth::Wood, true) => (0.04, &[STRAW, BUNCH_GRASS]),
        (false, Growth::Scrub, true) => (0.16, &[BUNCH_GRASS, STRAW]),
        (false, Growth::Rock, true) => (0.55, &[BUNCH_GRASS]),
        (true, Growth::Rock, false) => (0.45, &[JUNIPER, WILLOW]),
        (true, Growth::Scrub, false) => (0.06, &[WILLOW, JUNIPER, YOUNG_BIRCH, WILLOW]),
        (true, Growth::Meadow, false) => (0.03, &[WILLOW, YOUNG_BIRCH]),
        (true, Growth::Wood, false) => (0.05, &[YOUNG_BIRCH, WILLOW, JUNIPER, FERN]),
        (true, Growth::Meadow, true) => (0.0, &[GREEN_GRASS]),
        (true, Growth::Wood, true) => (0.05, &[FERN, GREEN_GRASS, HEATHER]),
        (true, Growth::Scrub, true) => (0.08, &[HEATHER, GREEN_GRASS, HEATHER]),
        (true, Growth::Rock, true) => (0.45, &[HEATHER, GREEN_GRASS]),
    }
}

/// Two crossed cards; bushes also get a level one that fills the crown from
/// above.
fn push_plant(out: &mut Vec<u8>, foot: Vec3, height: f32, rank: f32, of: &Species, rng: &mut Rng) {
    let cell = 1.0 / PLANTS as f32;
    let low = of.plant as usize >= 4;
    // Pictures of low plants are as wide as they are high.
    let wide = if low { 0.55 } else { 0.68 };
    let half_w = height * (wide + 0.30 * rng.next() as f32);
    let yaw = (rng.next() * std::f64::consts::PI) as f32;
    let u0 = of.plant as usize as f32 * cell;
    let dry = rng.next().powi(2) as f32;
    let light = 0.95 + 0.34 * rng.next() as f32;
    let color = [0, 1, 2]
        .map(|k| ((of.fresh[k] + (of.dry[k] - of.fresh[k]) * dry) * light).clamp(0.0, 255.0) as u8);
    let color = [color[0], color[1], color[2], 255];
    for c in 0..2 {
        let a = yaw + std::f32::consts::FRAC_PI_2 * c as f32;
        let dir = Vec3::new(a.cos(), 0.0, a.sin()) * half_w;
        // Lit mostly from above, like the ground around it.
        let n = Vec3::new(-a.sin(), 1.3, a.cos()).normalize();
        let up = Vec3::Y * height;
        let quad = [
            (foot - dir, Vec2::new(u0, 0.0)),
            (foot + dir, Vec2::new(u0 + cell, 0.0)),
            (foot + dir + up, Vec2::new(u0 + cell, 1.0)),
            (foot - dir + up, Vec2::new(u0, 1.0)),
        ];
        for k in [0, 1, 2, 0, 2, 3] {
            push_vertex(out, quad[k].0, n, rank, color, quad[k].1);
        }
    }
    if low {
        return;
    }
    // Low and small enough to stay inside the outline seen from the side.
    let crown = half_w * 0.8;
    let (s, c) = yaw.sin_cos();
    let (a, b) = (Vec3::new(c, 0.0, s) * crown, Vec3::new(-s, 0.0, c) * crown);
    let mid = foot + Vec3::Y * height * 0.3;
    let u0 = u0 + FROM_ABOVE as f32 * cell;
    let quad = [
        (mid - a - b, Vec2::new(u0, 0.0)),
        (mid + a - b, Vec2::new(u0 + cell, 0.0)),
        (mid + a + b, Vec2::new(u0 + cell, 1.0)),
        (mid - a + b, Vec2::new(u0, 1.0)),
    ];
    for k in [0, 1, 2, 0, 2, 3] {
        push_vertex(out, quad[k].0, Vec3::Y, rank, color, quad[k].1);
    }
}

/// A lump: a widening skirt and a shallow cap, its edges worn a little round.
fn push_boulder(
    out: &mut Vec<u8>,
    foot: Vec3,
    radius: f32,
    sides: usize,
    rank: f32,
    rock: [f32; 3],
    rng: &mut Rng,
) {
    let yaw = rng.next() as f32 * std::f32::consts::TAU;
    let tone = 0.80 + 0.35 * rng.next() as f32;
    let [r, g, b] = rock.map(|c| (c * tone) as u8);
    let color = [r, g, b, 0];
    // Rings from the ground up: height, width, each corner pushed in or out.
    // The upper ones slide to one side, so that no two stones stand alike.
    let tall = radius * (0.45 + 0.55 * rng.next() as f32);
    let slide = Vec3::new(rng.next() as f32 - 0.5, 0.0, rng.next() as f32 - 0.5) * radius * 0.7;
    let long = 1.0 + 0.45 * rng.next() as f32;
    let turn = Vec3::new(yaw.cos(), 0.0, yaw.sin());
    let levels: &[(f32, f32)] = if sides > 4 {
        &[(-0.45, 1.0), (0.34, 0.98), (0.80, 0.62)]
    } else {
        &[(-0.45, 1.05), (0.72, 0.72)]
    };
    let rings: Vec<Vec<Vec3>> = levels
        .iter()
        .map(|&(up, wide)| {
            (0..sides)
                .map(|s| {
                    let step = std::f32::consts::TAU / sides as f32;
                    let a = yaw + step * (s as f32 + 0.6 * rng.next() as f32 + 0.5 * up);
                    let r = radius * wide * (0.76 + 0.40 * rng.next() as f32);
                    let flat = Vec3::new(a.cos(), 0.0, a.sin()) * r;
                    let flat = flat + turn * (flat.dot(turn) * (long - 1.0));
                    let lift = up + 0.22 * (rng.next() as f32 - 0.5) * up.max(0.0);
                    foot + flat + slide * up.max(0.0) + Vec3::Y * tall * lift
                })
                .collect()
        })
        .collect();
    let top = foot + slide + Vec3::Y * tall * (0.88 + 0.2 * rng.next() as f32);
    // Metres over the surface, for the grain.
    let seed = 40.0 * rng.next() as f32;
    let over = |p: Vec3| {
        let d = p - foot;
        Vec2::new(d.x + 0.6 * d.y + seed, d.z - 0.6 * d.y)
    };
    let mut face = |a: Vec3, b: Vec3, c: Vec3| {
        let n = (b - a).cross(c - a).normalize_or_zero();
        let n = if n.dot((a + b + c) / 3.0 - foot) < 0.0 {
            -n
        } else {
            n
        };
        for p in [a, b, c] {
            let round = (p - foot + Vec3::Y * radius * 0.3).normalize_or_zero();
            push_vertex(out, p, (n + round * 0.7).normalize(), rank, color, over(p));
        }
    };
    for pair in rings.windows(2) {
        for s in 0..sides {
            let next = (s + 1) % sides;
            face(pair[0][s], pair[0][next], pair[1][next]);
            face(pair[0][s], pair[1][next], pair[1][s]);
        }
    }
    if let Some(last) = rings.last() {
        for s in 0..sides {
            face(last[s], last[(s + 1) % sides], top);
        }
    }
}

/// Builds tile `(ix, iz)`. The same tile is the same in every visit.
fn build_tile(
    ground: &TreeGround,
    clear: Option<&ClearArea>,
    budget: &ClutterBudget,
    cell_m: f64,
    ix: i64,
    iz: i64,
) -> TileMesh {
    struct Item {
        x: f64,
        z: f64,
        y: f64,
        order: f64,
        size_m: f64,
        /// A boulder without one.
        plant: Option<Species>,
        rng: Rng,
    }
    let tile_m = budget.tile_m;
    let (x0, z0) = (ix as f64 * tile_m, iz as f64 * tile_m);
    let per_side = (tile_m / budget.spacing_m).floor() as i64;
    let step = tile_m / per_side as f64;
    let seed = if budget.grass { 0x6a55 } else { 0xb054 };
    let height = |x: f64, z: f64| ground.drawn_height_at(x, z, cell_m);
    let mut items: Vec<Item> = Vec::new();
    for k in 0..per_side {
        for i in 0..per_side {
            let mut rng = Rng::new(seed, ix * per_side + i, iz * per_side + k);
            let x = x0 + (i as f64 + rng.next()) * step;
            let z = z0 + (k as f64 + rng.next()) * step;
            // Thick stands and bare patches.
            let density = if budget.grass {
                0.05 + 1.3 * patches(x, z, 11.0)
            } else {
                0.15 + 1.1 * patches(x, z, 55.0)
            };
            if rng.next() > density || !ground.contains(x, z) {
                continue;
            }
            let Some(growth) = ground.growth(x, z) else {
                continue;
            };
            if clear.is_some_and(|c| c.contains(x, z)) {
                continue;
            }
            let y = height(x, z);
            let (stones, plants) = community(ground.sky, growth, budget.grass);
            let rock = rng.next() < stones || y > BUSH_LINE_M;
            let slope = (height(x + 1.5, z) - height(x - 1.5, z))
                .hypot(height(x, z + 1.5) - height(x, z - 1.5))
                / 3.0;
            if slope > MAX_SLOPE {
                continue;
            }
            // Mostly small, a few large.
            let big = rng.next().powi(3);
            // Kinds keep together.
            let kind = 0.6 * patches(x + 500.0, z, 23.0) + 0.4 * rng.next();
            let plant = (!rock)
                .then(|| plants[((kind * plants.len() as f64) as usize).min(plants.len() - 1)]);
            let size_m = match plant {
                Some(p) => {
                    let [usual, largest] = p.height_m;
                    usual * (0.75 + 0.4 * rng.next()) + (largest - usual) * big
                }
                None if budget.grass => 0.06 + 0.20 * big,
                None => 0.25 + 1.3 * big,
            };
            items.push(Item {
                x,
                z,
                y: y - (0.12_f64).min(size_m * 0.1) - 0.5 * slope * size_m,
                // Large ones show from farther away.
                order: rng.next() * (1.0 - 0.6 * big),
                size_m,
                plant,
                rng,
            });
        }
    }
    if items.is_empty() {
        return TileMesh::default();
    }
    items.sort_unstable_by(|a, b| a.order.total_cmp(&b.order));
    let (min_y_m, max_y_m) = items.iter().fold((f64::MAX, f64::MIN), |(lo, hi), i| {
        (lo.min(i.y), hi.max(i.y))
    });
    let mut tile = TileMesh {
        origin: DVec3::new(x0 + tile_m * 0.5, min_y_m, z0 + tile_m * 0.5),
        min_y_m,
        max_y_m,
        ..TileMesh::default()
    };
    let n = items.len() as f32;
    for (i, mut item) in items.into_iter().enumerate() {
        let foot = (DVec3::new(item.x, item.y, item.z) - tile.origin).as_vec3();
        let rank = i as f32 / n;
        let size = item.size_m as f32;
        match &item.plant {
            None => push_boulder(
                &mut tile.bytes,
                foot,
                size,
                budget.rock_sides,
                rank,
                rock_tone(ground.sky),
                &mut item.rng,
            ),
            Some(plant) => {
                push_plant(&mut tile.bytes, foot, size, rank, plant, &mut item.rng);
            }
        }
        tile.ends.push((tile.bytes.len() / STRIDE) as u32);
    }
    // The two triangles of a card share two corners.
    tile.indices = (0..(tile.bytes.len() / STRIDE) as u32).collect();
    tile.bytes = weld(&tile.bytes, STRIDE, &mut tile.indices);
    tile
}

/// What drawing needs to know about a tile.
#[derive(Debug, Default)]
struct TileInfo {
    ends: Vec<u32>,
    origin: DVec3,
    min_y_m: f64,
    max_y_m: f64,
}

impl TileInfo {
    /// Indices to draw from `cam` with camera-relative side planes
    /// `planes`; zero when out of range or out of view.
    fn visible_indices(&self, cam: DVec3, planes: &[glam::Vec4; 4], of: &ClutterBudget) -> usize {
        if self.ends.is_empty() {
            return 0;
        }
        let half = of.tile_m * 0.5;
        let top = self.max_y_m + f64::from(TALLEST_M);
        let gap = DVec3::new(
            ((cam.x - self.origin.x).abs() - half).max(0.0),
            (cam.y - top).max(self.min_y_m - cam.y).max(0.0),
            ((cam.z - self.origin.z).abs() - half).max(0.0),
        );
        let n = self.ends.len();
        let shown = (shown_fraction(gap.length(), of.range_m) * n as f64).ceil() as usize;
        if shown == 0 {
            return 0;
        }
        let mid = DVec3::new(self.origin.x, (self.min_y_m + top) * 0.5, self.origin.z);
        let c = (mid - cam).as_vec3();
        let r = Vec3::new(
            half as f32,
            ((top - self.min_y_m) * 0.5) as f32,
            half as f32,
        );
        for p in planes {
            if p.xyz().dot(c) + p.w + p.xyz().abs().dot(r) < 0.0 {
                return 0;
            }
        }
        self.ends[shown.min(n) - 1] as usize
    }
}

/// Left, right, bottom and top planes of a camera-relative projection,
/// pointing inwards.
fn side_planes(view_proj: Mat4) -> [glam::Vec4; 4] {
    let (x, y, w) = (view_proj.row(0), view_proj.row(1), view_proj.row(3));
    [w + x, w - x, w + y, w - y]
}

/// The buffers of a tile.
#[derive(Debug)]
struct Plot {
    vao: VertexArray,
    vbo: Buffer,
    ibo: Buffer,
}

impl Plot {
    fn new(gl: &Gl) -> Result<Self, GlError> {
        let vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Static)?;
        let ibo = gl.create_buffer(BufferKind::Index, BufferUsage::Static)?;
        let index = Some((&ibo, IndexType::U32));
        let vao = gl.create_vertex_array(&vbo, index, STRIDE, &ATTRIBUTES)?;
        Ok(Self { vao, vbo, ibo })
    }

    fn set(&mut self, mesh: &TileMesh) -> Result<(), GlError> {
        if mesh.indices.is_empty() {
            return Ok(());
        }
        self.vbo.upload(&mesh.bytes)?;
        let indices: Vec<u8> = mesh.indices.iter().flat_map(|i| i.to_ne_bytes()).collect();
        self.ibo.upload(&indices)
    }
}

#[derive(Debug)]
struct Slot {
    plot: Plot,
    tile: Option<(i64, i64)>,
    info: TileInfo,
}

/// The tiles of one layer around the camera.
#[derive(Debug)]
struct Field {
    budget: ClutterBudget,
    pool: Pool<(i64, i64), TileMesh>,
    seen_from: Option<DVec2>,
    /// Square of slots; a tile's slot is its index modulo the side.
    slots: Vec<Slot>,
}

impl Field {
    fn new(
        gl: &Gl,
        budget: ClutterBudget,
        ground: &Arc<TreeGround>,
        clear: Option<ClearArea>,
        cell_m: f64,
    ) -> Result<Self, GlError> {
        let side = 2 * budget.reach() + 1;
        let slots = (0..side * side)
            .map(|_| {
                Ok(Slot {
                    plot: Plot::new(gl)?,
                    tile: None,
                    info: TileInfo::default(),
                })
            })
            .collect::<Result<_, GlError>>()?;
        let ground = ground.clone();
        let pool = Pool::new("plant-worker", 1, move |(ix, iz)| {
            build_tile(&ground, clear.as_ref(), &budget, cell_m, ix, iz)
        });
        Ok(Self {
            budget,
            pool,
            seen_from: None,
            slots,
        })
    }

    /// Orders the nearest missing tiles and takes those that are ready.
    fn prepare(
        &mut self,
        cam: DVec3,
        height_m: f64,
        limit: &mut UploadLimit,
    ) -> Result<(), GlError> {
        let range = self.budget.range_m;
        let at = DVec2::new(cam.x, cam.z);
        // As for the trees. A flight that starts high up has had its first
        // frame too: coming down later is no reason to wait.
        let before = self.seen_from.replace(at);
        let wait = limit.is_patient() || before.is_none();
        if height_m > range {
            return Ok(());
        }
        if before.is_some_and(|p| p.distance(at) > JUMP_M) {
            self.pool.forget();
        }
        let reach = self.budget.reach();
        let side = 2 * reach + 1;
        let slot_of =
            |(ix, iz): (i64, i64)| (iz.rem_euclid(side) * side + ix.rem_euclid(side)) as usize;
        let here = (at / self.budget.tile_m).floor();
        let (cx, cz) = (here.x as i64, here.y as i64);
        let mut missing: Vec<(f64, (i64, i64))> = Vec::new();
        for iz in cz - reach..=cz + reach {
            for ix in cx - reach..=cx + reach {
                let tile = (ix, iz);
                if self.slots[slot_of(tile)].tile == Some(tile) || self.pool.is_waiting(&tile) {
                    continue;
                }
                let d = self.budget.distance_to(at, tile);
                if d < range {
                    missing.push((d, tile));
                }
            }
        }
        missing.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let room = if wait {
            missing.len()
        } else {
            MOST_WAITING.saturating_sub(self.pool.waiting())
        };
        for (_, tile) in missing.into_iter().take(room) {
            self.pool.order(tile);
        }
        let mut taken = 0;
        while wait || (taken < TILES_PER_FRAME && limit.has_room()) {
            let Some((tile, mesh)) = self.pool.take(wait) else {
                break;
            };
            // Something that was left behind meanwhile.
            if self.budget.distance_to(at, tile) > range {
                continue;
            }
            let slot = &mut self.slots[slot_of(tile)];
            limit.spend(mesh.bytes.len() + mesh.indices.len() * 4);
            slot.plot.set(&mesh)?;
            slot.tile = Some(tile);
            slot.info = TileInfo {
                ends: mesh.ends,
                origin: mesh.origin,
                min_y_m: mesh.min_y_m,
                max_y_m: mesh.max_y_m,
            };
            taken += 1;
        }
        Ok(())
    }
}

/// Plants and stones around the camera.
#[derive(Debug)]
pub(super) struct ClutterLayer {
    program: Program,
    atmo: AtmosphereUniforms,
    shade: PlantShade,
    u_view_proj: Uniform,
    u_origin_rel_m: Uniform,
    u_range_m: Uniform,
    u_bushes: Uniform,
    atlas: Texture2d,
    fields: Vec<Field>,
    /// For the first draw; see [`NOWHERE`].
    spare: Batch,
    warm: Cell<bool>,
}

impl ClutterLayer {
    pub(super) fn new(
        gl: &Gl,
        terrain: &Terrain,
        ground: &Arc<TreeGround>,
        tier: QualityTier,
    ) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label: "clutter",
            vertex: CLUTTER_VERT,
            fragment: CLUTTER_FRAG,
            attributes: &[
                (ATTR_POSITION, "a_position"),
                (ATTR_NORMAL, "a_normal"),
                (ATTR_COLOR, "a_color"),
                (ATTR_UV, "a_uv"),
            ],
            fragment_output: "frag_color",
        })?;
        let side = atlas_side(tier);
        let atlas = gl.create_texture_2d(&TextureDesc {
            width: (side * PLANTS) as u32,
            height: side as u32,
            format: TextureFormat::Srgba8,
            filter: Filter::Trilinear,
            wrap: Wrap::Clamp,
            anisotropy: 1.0,
            data: Some(&plant_atlas(side)),
        })?;
        let cell_m = drawn_cell_m(tier, terrain.heightfield.spacing_m());
        let clear = clear_area(terrain);
        let fields = std::iter::once(ClutterBudget::brush(tier))
            .chain(ClutterBudget::grass(tier))
            .map(|budget| Field::new(gl, budget, ground, clear, cell_m))
            .collect::<Result<_, _>>()?;
        let mut spare = Batch::new(gl)?;
        spare.set(&[0; 3 * STRIDE], DVec3::ZERO)?;
        Ok(Self {
            spare,
            warm: Cell::new(false),
            atmo: AtmosphereUniforms::new(&program),
            shade: PlantShade::new(&program),
            u_view_proj: program.uniform("u_view_proj"),
            u_origin_rel_m: program.uniform("u_origin_rel_m"),
            u_range_m: program.uniform("u_range_m"),
            u_bushes: program.uniform("u_bushes"),
            program,
            atlas,
            fields,
        })
    }

    /// Builds the nearest missing tiles.
    pub(super) fn prepare(
        &mut self,
        ground: &TreeGround,
        cam: DVec3,
        limit: &mut UploadLimit,
    ) -> Result<(), GlError> {
        let height_m = cam.y - ground.height_at(cam.x, cam.z);
        for field in &mut self.fields {
            field.prepare(cam, height_m, limit)?;
        }
        Ok(())
    }

    /// Draws the tiles in view. Call after the terrain.
    pub(super) fn draw(
        &self,
        gl: &Gl,
        scene: &Scene,
        view_proj: Mat4,
        shade: Option<&GroundShade<'_>>,
        ground_linear: [f32; 3],
    ) -> Result<(), GlError> {
        let cam = scene.camera_pos_m;
        let planes = side_planes(view_proj);
        let bind = |view_proj: Mat4| -> Result<(), GlError> {
            let p = &self.program;
            p.bind();
            self.atmo
                .apply_to_land(p, &scene.view, &scene.palette, ground_linear);
            self.shade.apply(p, cam, shade)?;
            p.set_mat4(&self.u_view_proj, &view_proj.to_cols_array());
            self.atlas.bind(0)?;
            p.set_i32(&self.u_bushes, 0);
            gl.set_cull(CullMode::None);
            gl.set_blend(BlendMode::Opaque);
            gl.set_depth(DepthMode::TestAndWrite);
            Ok(())
        };
        if !self.warm.replace(true) {
            bind(NOWHERE)?;
            gl.draw_triangles(&self.spare.vao, 0, 3)?;
            gl.set_cull(CullMode::Back);
        }
        let mut bound = false;
        for field in &self.fields {
            let mut ranged = false;
            for slot in &field.slots {
                let count = slot.info.visible_indices(cam, &planes, &field.budget);
                if count == 0 {
                    continue;
                }
                let p = &self.program;
                if !bound {
                    bound = true;
                    bind(view_proj)?;
                }
                if !ranged {
                    ranged = true;
                    p.set_f32(&self.u_range_m, field.budget.range_m as f32);
                }
                let origin = (slot.info.origin - cam).as_vec3().to_array();
                p.set_vec3(&self.u_origin_rel_m, origin);
                gl.draw_indexed_triangles(&slot.plot.vao, 0, count)?;
            }
        }
        if bound {
            gl.set_cull(CullMode::Back);
        }
        Ok(())
    }
}

fn clear_area(terrain: &Terrain) -> Option<ClearArea> {
    terrain.desc.airfields.first().map(|af| ClearArea {
        frame: Frame::new(af),
        center: DVec2::new(af.center_x_m, af.center_z_m),
        half_length_m: af.length_m * 0.5,
        more_m: af.layout.clear_m(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::CameraBasis;
    use crate::lit::view_projection;
    use crate::sky::SkyView;

    fn sierra() -> Terrain {
        Terrain::load(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../data/terrain/sierra"
        )))
        .expect("sierra terrain")
    }

    /// Side of the brush tiles.
    const TILE_M: f64 = 160.0;

    fn ground_of(t: &Terrain) -> TreeGround {
        TreeGround::new(t, Arc::new(sortie_terrain::near::Surface::new(t)))
    }

    fn info(m: TileMesh) -> TileInfo {
        TileInfo {
            ends: m.ends,
            origin: m.origin,
            min_y_m: m.min_y_m,
            max_y_m: m.max_y_m,
        }
    }

    #[test]
    fn low_tier_clutter_fits_its_triangle_and_draw_budget() {
        let t = sierra();
        let ground = ground_of(&t);
        let budget = ClutterBudget::brush(QualityTier::Potato);
        let clear = clear_area(&t);
        let mut worst = (0, 0);
        // Valley desert, and the rockiest ground in the core map.
        for (x, z) in [(11800.0, 10600.0), (-9000.0, 2000.0), (4000.0, -9000.0)] {
            let cam = DVec3::new(x, ground.height_at(x, z) + 30.0, z);
            let (cx, cz) = ((x / TILE_M).floor() as i64, (z / TILE_M).floor() as i64);
            let r = budget.reach();
            let tiles: Vec<TileInfo> = (cz - r..=cz + r)
                .flat_map(|iz| (cx - r..=cx + r).map(move |ix| (ix, iz)))
                .map(|(ix, iz)| info(build_tile(&ground, clear.as_ref(), &budget, 20.0, ix, iz)))
                .collect();
            for h in 0..12 {
                // The widest view the game offers.
                let view = SkyView {
                    camera: CameraBasis::from_heading_pitch(
                        h as f32 * std::f32::consts::FRAC_PI_6,
                        -0.15,
                    ),
                    vertical_fov_rad: 87f32.to_radians(),
                    aspect: 16.0 / 9.0,
                    camera_altitude_m: cam.y as f32,
                    sun_dir: [0.0, 1.0, 0.0],
                };
                let planes = side_planes(view_projection(&view));
                let counts: Vec<usize> = tiles
                    .iter()
                    .map(|t| t.visible_indices(cam, &planes, &budget))
                    .filter(|&n| n > 0)
                    .collect();
                let tris = counts.iter().sum::<usize>() / 3;
                worst = (worst.0.max(tris), worst.1.max(counts.len()));
            }
        }
        eprintln!("worst view: {} triangles, {} draws", worst.0, worst.1);
        assert!(worst.0 > 1000, "no clutter: {worst:?}");
        assert!(worst.0 <= 15_000 && worst.1 <= 40, "{worst:?}");
    }

    #[test]
    fn clutter_stands_on_the_drawn_ground_and_off_the_airfield() {
        let t = sierra();
        let ground = ground_of(&t);
        let clear = clear_area(&t).expect("airfield");
        let budget = ClutterBudget::brush(QualityTier::High);
        let af = &t.desc.airfields[0];
        // Every object of every tile that touches the runway or the apron.
        let (cx, cz) = (af.center_x_m / TILE_M, af.center_z_m / TILE_M);
        let mut seen = 0;
        for iz in -11..=11 {
            for ix in -11..=11 {
                let (ix, iz) = (cx.floor() as i64 + ix, cz.floor() as i64 + iz);
                let tile = build_tile(&ground, Some(&clear), &budget, 2.5, ix, iz);
                for v in tile.bytes.as_chunks::<STRIDE>().0 {
                    let f = |o: usize| f32::from_ne_bytes([v[o], v[o + 1], v[o + 2], v[o + 3]]);
                    let x = tile.origin.x + f64::from(f(0)) - af.center_x_m;
                    let z = tile.origin.z + f64::from(f(8)) - af.center_z_m;
                    let p = DVec2::new(x, z);
                    let (across, along) = (p.dot(clear.frame.right), p.dot(clear.frame.along));
                    let paved = (-60.0..400.0).contains(&across) && along.abs() < 1560.0;
                    assert!(!paved, "object at across {across:.0}, along {along:.0}");
                    seen += 1;
                }
            }
        }
        assert!(seen > 0);

        // At the points of the drawn mesh it is the real ground.
        for (x, z) in [(11_802.5, 10_610.0), (-9_000.0, 2_007.5)] {
            let drawn = ground.drawn_height_at(x, z, 2.5);
            assert!((drawn - t.height_at(x, z)).abs() < 0.02, "{x}, {z}");
        }
        let a = build_tile(&ground, Some(&clear), &budget, 2.5, 73, 66);
        let b = build_tile(&ground, Some(&clear), &budget, 2.5, 73, 66);
        assert!(!a.ends.is_empty());
        assert_eq!(a.bytes, b.bytes);
        assert_eq!(*a.ends.last().expect("objects") as usize, a.indices.len());
        // A card of two triangles has four vertices, not six.
        assert_eq!(a.indices, b.indices);
        assert!(a.bytes.len() / STRIDE < a.indices.len() * 4 / 5);
    }

    #[test]
    fn everything_shows_nearby_and_nothing_at_the_edge() {
        assert_eq!(shown_fraction(0.0, 450.0), 1.0);
        assert_eq!(shown_fraction(450.0, 450.0), 0.0);
        assert!(shown_fraction(200.0, 450.0) > shown_fraction(300.0, 450.0));
    }
}
