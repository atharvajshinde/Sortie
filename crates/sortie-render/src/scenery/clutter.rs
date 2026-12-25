//! Sagebrush and boulders on open ground: small things of a size the eye
//! knows, close enough to rush past.
//!
//! The ground around the camera is divided into [`TILE_M`] tiles, each with
//! its own vertex buffer, built a few per frame as they come into range.
//! Objects in a tile are stored in the order they appear with approach, so
//! a distant tile draws only the first part of its buffer.

use glam::{DVec2, DVec3, Mat4, Vec2, Vec3, Vec4Swizzles};
use sortie_gl::{
    BlendMode, CullMode, DepthMode, Filter, Gl, GlError, Program, ProgramDesc, Texture2d,
    TextureDesc, TextureFormat, Uniform, Wrap,
};
use sortie_terrain::{SkyPreset, Terrain};

use crate::airbase::Frame;

use super::{ATTR_COLOR, ATTR_NORMAL, ATTR_POSITION, ATTR_UV, Batch, Rng, STRIDE, TreeGround};
use crate::atmosphere::{AtmosphereUniforms, QualityTier};
use crate::scene::Scene;

const CLUTTER_VERT: &str = include_str!("../../../../data/shaders/clutter.vert");
const CLUTTER_FRAG: &str = concat!(
    include_str!("../../../../data/shaders/common.frag"),
    include_str!("../../../../data/shaders/atmosphere.frag"),
    include_str!("../../../../data/shaders/near_lamps.frag"),
    include_str!("../../../../data/shaders/clutter.frag"),
);

/// Side of a tile, metres.
const TILE_M: f64 = 160.0;
/// Most tiles built in one frame, except after a jump.
const TILES_PER_FRAME: usize = 3;
/// Steepest ground that holds anything (rise over run).
const MAX_SLOPE: f64 = 1.0;
/// Bushes grow only below this altitude, metres; boulders lie anywhere.
const BUSH_LINE_M: f64 = 2700.0;
/// Tallest object, metres, with the slope it may stand on.
const TALLEST_M: f32 = 4.0;
/// Runway space kept clear around the airfield: across from and to, and the
/// length beyond each runway end, metres.
const AIRFIELD_CLEAR_M: (f64, f64, f64) = (-90.0, 620.0, 350.0);
/// Bush atlas: this many square cells side by side, of this size.
const BUSH_CELLS: u32 = 4;
const BUSH_TILE: u32 = 64;

/// Clutter range and density for a tier.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ClutterBudget {
    /// Farthest object from the camera, metres.
    range_m: f64,
    /// Spacing of the jittered grid objects are placed on, metres.
    spacing_m: f64,
    /// Corners of a boulder seen from above.
    rock_sides: usize,
    /// Cell size of the terrain mesh drawn near the camera, metres.
    ground_cell_m: f64,
}

impl ClutterBudget {
    fn for_tier(tier: QualityTier) -> Self {
        match tier {
            QualityTier::Potato => Self {
                range_m: 450.0,
                spacing_m: 8.8,
                rock_sides: 4,
                ground_cell_m: 80.0,
            },
            QualityTier::Medium => Self {
                range_m: 700.0,
                spacing_m: 6.0,
                rock_sides: 5,
                ground_cell_m: 40.0,
            },
            QualityTier::High => Self {
                range_m: 900.0,
                spacing_m: 4.5,
                rock_sides: 6,
                ground_cell_m: 20.0,
            },
        }
    }

    /// Tiles from the camera's own to the farthest in range.
    fn reach(&self) -> i64 {
        (self.range_m / TILE_M).ceil() as i64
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
}

impl ClearArea {
    fn contains(&self, x: f64, z: f64) -> bool {
        let d = DVec2::new(x, z) - self.center;
        let (from, to, beyond) = AIRFIELD_CLEAR_M;
        (from..=to).contains(&d.dot(self.frame.right))
            && d.dot(self.frame.along).abs() < self.half_length_m + beyond
    }
}

/// One tile's mesh around its origin.
#[derive(Debug, Default)]
struct TileMesh {
    bytes: Vec<u8>,
    /// Vertex count up to and including each object.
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

/// Colours of small things on open ground, 8-bit sRGB.
#[derive(Debug, Clone, Copy)]
pub(super) struct ClutterTones {
    fresh: [f32; 3],
    dry: [f32; 3],
    rock: [f32; 3],
}

impl ClutterTones {
    pub(super) fn of(sky: SkyPreset) -> Self {
        match sky {
            // Grey-green sage, dry straw and warm granite.
            SkyPreset::HighDesert | SkyPreset::Temperate => Self {
                fresh: [146.0, 147.0, 130.0],
                dry: [172.0, 161.0, 134.0],
                rock: [142.0, 134.0, 122.0],
            },
            // Juniper, heather and grey gneiss. ESTIMATED by eye.
            SkyPreset::Nordic => Self {
                fresh: [84.0, 98.0, 62.0],
                dry: [116.0, 100.0, 76.0],
                rock: [122.0, 122.0, 117.0],
            },
        }
    }
}

/// Two crossed cards, and a level one that fills the crown from above.
fn push_bush(
    out: &mut Vec<u8>,
    foot: Vec3,
    height: f32,
    rank: f32,
    tones: &ClutterTones,
    rng: &mut Rng,
) {
    let half_w = height * (0.75 + 0.35 * rng.next() as f32);
    let yaw = (rng.next() * std::f64::consts::PI) as f32;
    let u0 = if rng.next() > 0.5 { 0.25 } else { 0.0 };
    let dry = rng.next().powi(2) as f32;
    let light = 0.80 + 0.35 * rng.next() as f32;
    let mix = |a: f32, b: f32| ((a + (b - a) * dry) * light).clamp(0.0, 255.0) as u8;
    let ([r0, g0, b0], [r1, g1, b1]) = (tones.fresh, tones.dry);
    let color = [mix(r0, r1), mix(g0, g1), mix(b0, b1), 255];
    for c in 0..2 {
        let a = yaw + std::f32::consts::FRAC_PI_2 * c as f32;
        let dir = Vec3::new(a.cos(), 0.0, a.sin()) * half_w;
        let n = Vec3::new(-a.sin(), 0.6, a.cos()).normalize();
        let up = Vec3::Y * height;
        let quad = [
            (foot - dir, Vec2::new(u0, 0.0)),
            (foot + dir, Vec2::new(u0 + 0.25, 0.0)),
            (foot + dir + up, Vec2::new(u0 + 0.25, 1.0)),
            (foot - dir + up, Vec2::new(u0, 1.0)),
        ];
        for k in [0, 1, 2, 0, 2, 3] {
            push_vertex(out, quad[k].0, n, rank, color, quad[k].1);
        }
    }
    // Low and small enough to stay inside the outline seen from the side.
    let crown = half_w * 0.8;
    let (s, c) = yaw.sin_cos();
    let (a, b) = (Vec3::new(c, 0.0, s) * crown, Vec3::new(-s, 0.0, c) * crown);
    let mid = foot + Vec3::Y * height * 0.3;
    let u0 = u0 + 0.5;
    let quad = [
        (mid - a - b, Vec2::new(u0, 0.0)),
        (mid + a - b, Vec2::new(u0 + 0.25, 0.0)),
        (mid + a + b, Vec2::new(u0 + 0.25, 1.0)),
        (mid - a + b, Vec2::new(u0, 1.0)),
    ];
    for k in [0, 1, 2, 0, 2, 3] {
        push_vertex(out, quad[k].0, Vec3::Y, rank, color, quad[k].1);
    }
}

/// A flat-shaded lump: a widening skirt and a shallow cap.
fn push_boulder(
    out: &mut Vec<u8>,
    foot: Vec3,
    radius: f32,
    sides: usize,
    rank: f32,
    tones: &ClutterTones,
    rng: &mut Rng,
) {
    let yaw = rng.next() as f32 * std::f32::consts::TAU;
    let tone = 0.80 + 0.35 * rng.next() as f32;
    let [r, g, b] = tones.rock.map(|c| (c * tone) as u8);
    let color = [r, g, b, 0];
    let shoulder = radius * (0.55 + 0.4 * rng.next() as f32);
    let ring: Vec<(Vec3, Vec3)> = (0..sides)
        .map(|s| {
            let a =
                yaw + std::f32::consts::TAU * (s as f32 + 0.5 * rng.next() as f32) / sides as f32;
            let r = radius * (0.75 + 0.45 * rng.next() as f32);
            let out_dir = Vec3::new(a.cos(), 0.0, a.sin());
            let low = foot + out_dir * r * 1.15 - Vec3::Y * 0.4;
            let high = foot + out_dir * r * 0.8 + Vec3::Y * shoulder;
            (low, high)
        })
        .collect();
    let top = foot + Vec3::Y * (shoulder + radius * 0.3);
    let mut face = |a: Vec3, b: Vec3, c: Vec3| {
        let n = (b - a).cross(c - a).normalize_or_zero();
        let n = if n.dot((a + b + c) / 3.0 - foot) < 0.0 {
            -n
        } else {
            n
        };
        for p in [a, b, c] {
            push_vertex(out, p, n, rank, color, Vec2::ZERO);
        }
    };
    for s in 0..sides {
        let (l0, h0) = ring[s];
        let (l1, h1) = ring[(s + 1) % sides];
        face(l0, l1, h1);
        face(l0, h1, h0);
        face(h0, h1, top);
    }
}

/// Builds tile `(ix, iz)`. The same tile is the same in every visit.
fn build_tile(
    ground: &TreeGround,
    clear: Option<&ClearArea>,
    budget: &ClutterBudget,
    ix: i64,
    iz: i64,
) -> TileMesh {
    struct Item {
        x: f64,
        z: f64,
        y: f64,
        order: f64,
        size_m: f64,
        rock: bool,
        rng: Rng,
    }
    let (x0, z0) = (ix as f64 * TILE_M, iz as f64 * TILE_M);
    let per_side = (TILE_M / budget.spacing_m).floor() as i64;
    let step = TILE_M / per_side as f64;
    let height = |x: f64, z: f64| ground.drawn_height_at(x, z, budget.ground_cell_m);
    let mut items: Vec<Item> = Vec::new();
    for k in 0..per_side {
        for i in 0..per_side {
            let mut rng = Rng::new(0xb054, ix * per_side + i, iz * per_side + k);
            let x = x0 + (i as f64 + rng.next()) * step;
            let z = z0 + (k as f64 + rng.next()) * step;
            // Thick stands and bare patches.
            let density = 0.15 + 1.1 * patches(x, z, 55.0);
            if rng.next() > density || !ground.contains(x, z) {
                continue;
            }
            let Some(rocky) = ground.open_rock(x, z) else {
                continue;
            };
            if clear.is_some_and(|c| c.contains(x, z)) {
                continue;
            }
            let y = height(x, z);
            let rock = rng.next() < if rocky { 0.6 } else { 0.08 } || y > BUSH_LINE_M;
            let slope = (height(x + 3.0, z) - height(x - 3.0, z))
                .hypot(height(x, z + 3.0) - height(x, z - 3.0))
                / 6.0;
            if slope > MAX_SLOPE {
                continue;
            }
            // Mostly small, a few large.
            let big = rng.next().powi(3);
            let size_m = if rock {
                0.45 + 1.4 * big
            } else {
                0.7 + 0.5 * rng.next() + 1.3 * big
            };
            items.push(Item {
                x,
                z,
                y: y - 0.12 - 0.5 * slope * size_m,
                // Large ones show from farther away.
                order: rng.next() * (1.0 - 0.6 * big),
                size_m,
                rock,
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
        origin: DVec3::new(x0 + TILE_M * 0.5, min_y_m, z0 + TILE_M * 0.5),
        min_y_m,
        max_y_m,
        ..TileMesh::default()
    };
    let n = items.len() as f32;
    for (i, mut item) in items.into_iter().enumerate() {
        let foot = (DVec3::new(item.x, item.y, item.z) - tile.origin).as_vec3();
        let rank = i as f32 / n;
        let size = item.size_m as f32;
        if item.rock {
            push_boulder(
                &mut tile.bytes,
                foot,
                size,
                budget.rock_sides,
                rank,
                &ground.tones,
                &mut item.rng,
            );
        } else {
            push_bush(
                &mut tile.bytes,
                foot,
                size,
                rank,
                &ground.tones,
                &mut item.rng,
            );
        }
        tile.ends.push((tile.bytes.len() / STRIDE) as u32);
    }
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
    /// Vertices to draw from `cam` with camera-relative side planes
    /// `planes`; zero when out of range or out of view.
    fn visible_vertices(&self, cam: DVec3, planes: &[glam::Vec4; 4], range_m: f64) -> usize {
        if self.ends.is_empty() {
            return 0;
        }
        let half = TILE_M * 0.5;
        let top = self.max_y_m + f64::from(TALLEST_M);
        let gap = DVec3::new(
            ((cam.x - self.origin.x).abs() - half).max(0.0),
            (cam.y - top).max(self.min_y_m - cam.y).max(0.0),
            ((cam.z - self.origin.z).abs() - half).max(0.0),
        );
        let n = self.ends.len();
        let shown = (shown_fraction(gap.length(), range_m) * n as f64).ceil() as usize;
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

#[derive(Debug)]
struct Slot {
    batch: Batch,
    tile: Option<(i64, i64)>,
    info: TileInfo,
}

/// Bushes and boulders around the camera.
#[derive(Debug)]
pub(super) struct ClutterLayer {
    budget: ClutterBudget,
    clear: Option<ClearArea>,
    program: Program,
    atmo: AtmosphereUniforms,
    u_view_proj: Uniform,
    u_origin_rel_m: Uniform,
    u_range_m: Uniform,
    u_bushes: Uniform,
    atlas: Texture2d,
    /// Square of slots; a tile's slot is its index modulo the side.
    slots: Vec<Slot>,
}

impl ClutterLayer {
    pub(super) fn new(gl: &Gl, terrain: &Terrain, tier: QualityTier) -> Result<Self, GlError> {
        let budget = ClutterBudget::for_tier(tier);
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
        let atlas = gl.create_texture_2d(&TextureDesc {
            width: BUSH_TILE * BUSH_CELLS,
            height: BUSH_TILE,
            format: TextureFormat::Srgba8,
            filter: Filter::Trilinear,
            wrap: Wrap::Clamp,
            anisotropy: 1.0,
            data: Some(&bush_atlas(BUSH_TILE)),
        })?;
        let side = 2 * budget.reach() + 1;
        let slots = (0..side * side)
            .map(|_| {
                Ok(Slot {
                    batch: Batch::new(gl)?,
                    tile: None,
                    info: TileInfo::default(),
                })
            })
            .collect::<Result<_, GlError>>()?;
        Ok(Self {
            budget,
            clear: clear_area(terrain),
            atmo: AtmosphereUniforms::new(&program),
            u_view_proj: program.uniform("u_view_proj"),
            u_origin_rel_m: program.uniform("u_origin_rel_m"),
            u_range_m: program.uniform("u_range_m"),
            u_bushes: program.uniform("u_bushes"),
            program,
            atlas,
            slots,
        })
    }

    /// Builds the nearest missing tiles.
    pub(super) fn prepare(&mut self, ground: &TreeGround, cam: DVec3) -> Result<(), GlError> {
        let range = self.budget.range_m;
        if cam.y - ground.height_at(cam.x, cam.z) > range {
            return Ok(());
        }
        let reach = self.budget.reach();
        let side = 2 * reach + 1;
        let (cx, cz) = (
            (cam.x / TILE_M).floor() as i64,
            (cam.z / TILE_M).floor() as i64,
        );
        let mut missing: Vec<(f64, (i64, i64), usize)> = Vec::new();
        for iz in cz - reach..=cz + reach {
            for ix in cx - reach..=cx + reach {
                let slot = (iz.rem_euclid(side) * side + ix.rem_euclid(side)) as usize;
                if self.slots[slot].tile == Some((ix, iz)) {
                    continue;
                }
                let gap = |c: f64, i: i64| {
                    ((c - (i as f64 + 0.5) * TILE_M).abs() - TILE_M * 0.5).max(0.0)
                };
                let d = gap(cam.x, ix).hypot(gap(cam.z, iz));
                if d < range {
                    missing.push((d, (ix, iz), slot));
                }
            }
        }
        // After a jump (or at the start) build everything at once.
        let jumped = missing.len() * 2 > self.slots.len();
        missing.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let count = if jumped {
            missing.len()
        } else {
            TILES_PER_FRAME
        };
        for (_, (ix, iz), slot) in missing.into_iter().take(count) {
            let mesh = build_tile(ground, self.clear.as_ref(), &self.budget, ix, iz);
            let slot = &mut self.slots[slot];
            slot.batch.set(&mesh.bytes, mesh.origin)?;
            slot.tile = Some((ix, iz));
            slot.info = TileInfo {
                ends: mesh.ends,
                origin: mesh.origin,
                min_y_m: mesh.min_y_m,
                max_y_m: mesh.max_y_m,
            };
        }
        Ok(())
    }

    /// Draws the tiles in view. Call after the terrain.
    pub(super) fn draw(
        &self,
        gl: &Gl,
        scene: &Scene,
        view_proj: Mat4,
        ground_linear: [f32; 3],
    ) -> Result<(), GlError> {
        let cam = scene.camera_pos_m;
        let planes = side_planes(view_proj);
        let mut bound = false;
        for slot in &self.slots {
            let count = slot
                .info
                .visible_vertices(cam, &planes, self.budget.range_m);
            if count == 0 {
                continue;
            }
            let p = &self.program;
            if !bound {
                bound = true;
                p.bind();
                self.atmo
                    .apply(p, &scene.view, &scene.palette, ground_linear);
                p.set_mat4(&self.u_view_proj, &view_proj.to_cols_array());
                p.set_f32(&self.u_range_m, self.budget.range_m as f32);
                self.atlas.bind(0)?;
                p.set_i32(&self.u_bushes, 0);
                gl.set_cull(CullMode::None);
                gl.set_blend(BlendMode::Opaque);
                gl.set_depth(DepthMode::TestAndWrite);
            }
            let origin = (slot.info.origin - cam).as_vec3().to_array();
            p.set_vec3(&self.u_origin_rel_m, origin);
            gl.draw_triangles(&slot.batch.vao, 0, count)?;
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
    })
}

/// Bush atlas (sRGB RGBA, [`BUSH_CELLS`] squares of `tile` side by side,
/// row 0 at the foot): two ragged domes seen from the side, then two crowns
/// seen from above.
fn bush_atlas(tile: u32) -> Vec<u8> {
    let w = tile * BUSH_CELLS;
    let mut out = vec![0u8; (w * tile * 4) as usize];
    for v in 0..BUSH_CELLS {
        let from_above = v >= 2;
        let mut rng = Rng::new(0xb054_a71a, i64::from(v), 0);
        // Overlapping leaf clumps make the outline and the shading.
        let clumps: Vec<[f64; 4]> = (0..60)
            .map(|_| {
                let r = rng.next().sqrt();
                let a = rng.next() * std::f64::consts::PI;
                let (x, y) = if from_above {
                    (
                        0.5 + 0.38 * r * (2.0 * a).cos(),
                        0.5 + 0.38 * r * (2.0 * a).sin(),
                    )
                } else {
                    (0.5 + 0.38 * r * a.cos(), 0.02 + 0.80 * r * a.sin())
                };
                [x, y, 0.06 + 0.05 * rng.next(), 0.78 + 0.34 * rng.next()]
            })
            .collect();
        for j in 0..tile {
            let y = (f64::from(j) + 0.5) / f64::from(tile);
            for i in 0..tile {
                let x = (f64::from(i) + 0.5) / f64::from(tile);
                let mut alpha = 0u8;
                let mut shade = 0.8;
                for &[cx, cy, r, tone] in &clumps {
                    let (dx, dy) = ((x - cx) / r, (y - cy) / r);
                    if dx * dx + dy * dy < 1.0 {
                        alpha = 255;
                        shade = tone * (0.90 + 0.14 * dy);
                    }
                }
                let o = ((j * w + v * tile + i) * 4) as usize;
                let c = (shade * 0.72_f64).clamp(0.0, 1.0) * 255.0;
                out[o..o + 3].fill(c as u8);
                out[o + 3] = alpha;
            }
        }
    }
    out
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
        let ground = TreeGround::new(&t);
        let budget = ClutterBudget::for_tier(QualityTier::Potato);
        let clear = clear_area(&t);
        let mut worst = (0, 0);
        // Valley desert, and the rockiest ground in the core map.
        for (x, z) in [(11800.0, 10600.0), (-9000.0, 2000.0), (4000.0, -9000.0)] {
            let cam = DVec3::new(x, ground.height_at(x, z) + 30.0, z);
            let (cx, cz) = ((x / TILE_M).floor() as i64, (z / TILE_M).floor() as i64);
            let r = budget.reach();
            let tiles: Vec<TileInfo> = (cz - r..=cz + r)
                .flat_map(|iz| (cx - r..=cx + r).map(move |ix| (ix, iz)))
                .map(|(ix, iz)| info(build_tile(&ground, clear.as_ref(), &budget, ix, iz)))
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
                    .map(|t| t.visible_vertices(cam, &planes, budget.range_m))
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
        let ground = TreeGround::new(&t);
        let clear = clear_area(&t).expect("airfield");
        let budget = ClutterBudget::for_tier(QualityTier::High);
        let af = &t.desc.airfields[0];
        // Every object of every tile that touches the runway or the apron.
        let (cx, cz) = (af.center_x_m / TILE_M, af.center_z_m / TILE_M);
        let mut seen = 0;
        for iz in -11..=11 {
            for ix in -11..=11 {
                let (ix, iz) = (cx.floor() as i64 + ix, cz.floor() as i64 + iz);
                let tile = build_tile(&ground, Some(&clear), &budget, ix, iz);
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

        // At the finest cell size the drawn ground is the real ground.
        for (x, z) in [(11803.0, 10611.0), (-9001.0, 2007.0)] {
            assert!((ground.drawn_height_at(x, z, 20.0) - t.height_at(x, z)).abs() < 1e-6);
        }
        let a = build_tile(&ground, Some(&clear), &budget, 73, 66);
        let b = build_tile(&ground, Some(&clear), &budget, 73, 66);
        assert!(!a.ends.is_empty());
        assert_eq!(a.bytes, b.bytes);
        assert_eq!(
            *a.ends.last().expect("objects") as usize * STRIDE,
            a.bytes.len()
        );
    }

    #[test]
    fn everything_shows_nearby_and_nothing_at_the_edge() {
        assert_eq!(shown_fraction(0.0, 450.0), 1.0);
        assert_eq!(shown_fraction(450.0, 450.0), 0.0);
        assert!(shown_fraction(200.0, 450.0) > shown_fraction(300.0, 450.0));
    }

    #[test]
    fn bush_atlas_has_domes_and_clear_corners() {
        let a = bush_atlas(32);
        let alpha = |i: usize, j: usize| a[(j * 32 * BUSH_CELLS as usize + i) * 4 + 3];
        for v in 0..2 {
            assert_eq!(alpha(v * 32, 31), 0);
            assert_eq!(alpha(v * 32 + 31, 31), 0);
            assert!((4..20).filter(|&j| alpha(v * 32 + 16, j) == 255).count() > 8);
        }
    }
}
