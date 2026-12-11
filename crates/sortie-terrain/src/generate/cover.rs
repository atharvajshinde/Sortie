//! Land cover: what grows or stands on every land-use texel.
//!
//! The landscape is lowland mixed farming of the kind seen across northern
//! France and southern England in the 1940s: small irregular fields bounded
//! by hedgerows, woods on the steeper valley sides and the poorer uplands,
//! damp meadows on the floodplain, nucleated villages with orchards around
//! them, and unmetalled roads between the villages.
//!
//! Fields are cells of a domain-warped Voronoi diagram over a jittered
//! lattice; every field takes one class from the conditions at its seed
//! point, so fields are uniform and their boundaries are crisp. Texel-level
//! rules then add what does not follow field boundaries: water, rock and
//! hanging woods on steep ground, tree lines along streams, villages and
//! roads.

use glam::DVec2;
use sortie_core::rng::{SplitMix64, hash2, hash2_unit};

use crate::landuse::{Cover, LandUse};
use crate::noise::Fractal;
use crate::par;

use super::relief::{River, smoothstep};
use super::{ValeParams, river_half_width_m, river_surface_m};

/// Everything the classifier reads.
pub(crate) struct CoverInputs<'a> {
    pub params: &'a ValeParams,
    /// Final heights on the heightfield grid, row-major.
    pub heights: &'a [f32],
    /// Flow accumulation on the heightfield grid, in cells.
    pub flow: &'a [f32],
    pub river: &'a River,
}

/// A raster on the heightfield grid with bilinear lookup by world X/Z.
struct Grid<'a> {
    data: &'a [f32],
    size: usize,
    spacing_m: f64,
    half_m: f64,
}

impl Grid<'_> {
    fn sample(&self, q: DVec2) -> f64 {
        let max = (self.size - 1) as f64;
        let gx = ((q.x + self.half_m) / self.spacing_m).clamp(0.0, max);
        let gz = ((q.y + self.half_m) / self.spacing_m).clamp(0.0, max);
        let ix = (gx.floor() as usize).min(self.size - 2);
        let iz = (gz.floor() as usize).min(self.size - 2);
        let (u, v) = (gx - ix as f64, gz - iz as f64);
        let at = |x: usize, z: usize| f64::from(self.data[z * self.size + x]);
        let top = at(ix, iz) + (at(ix + 1, iz) - at(ix, iz)) * u;
        let bottom = at(ix, iz + 1) + (at(ix + 1, iz + 1) - at(ix, iz + 1)) * u;
        top + (bottom - top) * v
    }

    fn nearest(&self, q: DVec2) -> f64 {
        let max = (self.size - 1) as f64;
        let ix = ((q.x + self.half_m) / self.spacing_m)
            .round()
            .clamp(0.0, max) as usize;
        let iz = ((q.y + self.half_m) / self.spacing_m)
            .round()
            .clamp(0.0, max) as usize;
        f64::from(self.data[iz * self.size + ix])
    }
}

/// Slope magnitude (rise over run) on the heightfield grid.
fn slope_grid(heights: &[f32], size: usize, spacing_m: f64) -> Vec<f32> {
    let s2 = (2.0 * spacing_m) as f32;
    par::map_raster(size, size, |x, z| {
        let at = |x: usize, z: usize| heights[z * size + x];
        let (x0, x1) = (x.saturating_sub(1), (x + 1).min(size - 1));
        let (z0, z1) = (z.saturating_sub(1), (z + 1).min(size - 1));
        let dx = (at(x1, z) - at(x0, z)) / s2;
        let dz = (at(x, z1) - at(x, z0)) / s2;
        (dx * dx + dz * dz).sqrt()
    })
}

/// One village: a centre and a radius.
#[derive(Debug, Clone, Copy)]
struct Village {
    centre: DVec2,
    radius_m: f64,
}

/// Seeds for the separate random streams.
const SEED_FIELDS: u64 = 0x4649_454C;
const SEED_WARP: u64 = 0x5741_5250;
const SEED_WOODS: u64 = 0x574F_4F44;
const SEED_HEDGE: u64 = 0x4845_4447;
const SEED_VILLAGE: u64 = 0x5649_4C4C;
const SEED_ROAD: u64 = 0x524F_4144;
const SEED_TEXEL: u64 = 0x5445_584C;

/// Shared state for classifying texels.
struct Classifier<'a> {
    p: &'a ValeParams,
    seed: u64,
    height: Grid<'a>,
    slope: Grid<'a>,
    flow: Grid<'a>,
    river_dist: Grid<'a>,
    river: &'a River,
    villages: &'a [Village],
    /// Road segments within reach of each village, for ribbon building.
    village_roads: &'a [Vec<(DVec2, DVec2)>],
    /// Flow (in cells) above which a stream carries a tree line.
    stream_cells: f64,
}

/// The cover of one field, decided at its seed point.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Field {
    class: LandUse,
    variant: u8,
}

/// Lattice coordinates of a Voronoi cell.
type CellId = (i64, i64);

/// The two nearest cells of a jittered-lattice Voronoi diagram around a
/// point, the nearest cell's seed, and the distance from the point to the
/// boundary between the two.
#[derive(Debug, Clone, Copy)]
struct Nearest {
    a: CellId,
    b: CellId,
    seed_a: DVec2,
    edge_m: f64,
}

/// The seed of lattice cell `c` for a lattice of `cell_m` with `jitter`
/// (fraction of a cell).
fn cell_seed(seed: u64, c: CellId, cell_m: f64, jitter: f64) -> DVec2 {
    let jx = f64::from(hash2_unit(seed, c.0, c.1)) - 0.5;
    let jz = f64::from(hash2_unit(seed ^ 1, c.0, c.1)) - 0.5;
    DVec2::new(
        (c.0 as f64 + 0.5 + jitter * jx) * cell_m,
        (c.1 as f64 + 0.5 + jitter * jz) * cell_m,
    )
}

fn voronoi(seed: u64, q: DVec2, cell_m: f64, jitter: f64) -> Nearest {
    let (cx, cz) = ((q.x / cell_m).floor() as i64, (q.y / cell_m).floor() as i64);
    let mut best = [((0i64, 0i64), DVec2::ZERO, f64::INFINITY); 2];
    for dz in -1..=1 {
        for dx in -1..=1 {
            let c = (cx + dx, cz + dz);
            let s = cell_seed(seed, c, cell_m, jitter);
            let d = s.distance_squared(q);
            if d < best[0].2 {
                best[1] = best[0];
                best[0] = (c, s, d);
            } else if d < best[1].2 {
                best[1] = (c, s, d);
            }
        }
    }
    let (a, b) = (best[0].1, best[1].1);
    // Distance from q to the perpendicular bisector of a and b.
    let ab = b - a;
    let edge_m = ((a + b) * 0.5 - q).dot(ab).abs() / ab.length().max(1e-9);
    Nearest {
        a: best[0].0,
        b: best[1].0,
        seed_a: a,
        edge_m,
    }
}

/// A farm: a block of land whose fields share an orientation, an
/// elongation and a typical size, like the holdings of one farm or one
/// enclosure award.
#[derive(Debug, Clone, Copy)]
struct Farm {
    id: CellId,
    origin: DVec2,
    /// Unit vector along the fields' long axis.
    axis: DVec2,
    /// Square root of the length-to-width ratio.
    stretch: f64,
    field_m: f64,
}

impl Farm {
    /// World position to the farm's field-lattice space.
    fn to_local(self, q: DVec2) -> DVec2 {
        let r = q - self.origin;
        let along = r.dot(self.axis);
        let across = r.perp_dot(self.axis);
        DVec2::new(along / self.stretch, across * self.stretch)
    }

    /// Inverse of [`Self::to_local`].
    fn to_world(self, l: DVec2) -> DVec2 {
        let (along, across) = (l.x * self.stretch, l.y / self.stretch);
        self.origin + self.axis * along - self.axis.perp() * across
    }
}

/// Typical farm-block size.
const FARM_M: f64 = 1500.0;
/// Lattice jitter of the field seeds within a farm. Low values give the
/// near-rectangular strips of enclosed open fields; high values polygons.
const FIELD_JITTER: f64 = 0.45;

impl Classifier<'_> {
    fn farm(&self, id: CellId, origin: DVec2) -> Farm {
        let s = self.seed ^ SEED_FIELDS;
        let roll = |k: u64| f64::from(hash2_unit(s ^ (k << 12), id.0, id.1));
        let angle = roll(1) * std::f64::consts::PI;
        // Fields are smaller near villages (old closes and paddocks) and
        // larger on the open plateaux.
        let near_village = self
            .villages
            .iter()
            .map(|v| v.centre.distance(origin) / 2500.0)
            .fold(1.0f64, f64::min);
        let base = self.p.field_size_m * (0.6 + 0.9 * roll(2));
        Farm {
            id,
            origin,
            axis: DVec2::new(angle.cos(), angle.sin()),
            stretch: (1.0 + 1.3 * roll(3)).sqrt(),
            field_m: base * (0.55 + 0.45 * near_village),
        }
    }

    /// The farm block and field under a (warped) world position, with the
    /// distances to the field's and the farm's boundaries.
    fn locate(&self, q: DVec2) -> (Farm, Nearest, f64) {
        let block = voronoi(self.seed ^ SEED_FIELDS ^ 0xB10C, q, FARM_M, 0.9);
        let farm = self.farm(block.a, block.seed_a);
        let field = voronoi(
            self.seed ^ SEED_FIELDS ^ hash2(0, farm.id.0, farm.id.1),
            farm.to_local(q),
            farm.field_m,
            FIELD_JITTER,
        );
        (farm, field, block.edge_m)
    }

    /// The cover of field `c` of `farm`.
    fn field(&self, farm: &Farm, c: CellId, seed_local: DVec2) -> Field {
        let s = self.seed ^ hash2(SEED_FIELDS, farm.id.0, farm.id.1);
        let q = farm.to_world(seed_local);
        let h = self.height.sample(q);
        let slope = self.slope.sample(q);
        let roll = |k: u64| f64::from(hash2_unit(s ^ (k << 8), c.0, c.1));
        let variant = (hash2(s ^ 0xAA, c.0, c.1) >> 60) as u8;
        let field = |class| Field { class, variant };

        // Woods: a broad noise pattern, favouring steep and high ground.
        let woods = Fractal::fbm(4);
        let w = f64::from(woods.sample(self.seed ^ SEED_WOODS, q.x / 3800.0, q.y / 3800.0))
            + 1.6 * slope
            + 0.35 * smoothstep(120.0, 300.0, h);
        if w > 0.32 {
            let conifer = h > 150.0 && roll(1) < 0.4;
            return field(if conifer {
                LandUse::Conifer
            } else {
                LandUse::Deciduous
            });
        }
        if h > 250.0 && roll(2) < 0.55 {
            return field(LandUse::Scrub);
        }
        // Orchards cluster around the villages.
        if self
            .villages
            .iter()
            .any(|v| (0.9..2.6).contains(&(v.centre.distance(q) / v.radius_m)))
            && roll(3) < 0.35
        {
            return field(LandUse::Orchard);
        }
        // Floodplain: damp meadow and grazing, some crops.
        let (dist, along) = self.river.distance(q, 1200.0);
        if dist < 1200.0 && h - river_surface_m(self.p, along, q) < 5.0 {
            let r = roll(4);
            return field(if r < 0.45 {
                LandUse::Meadow
            } else if r < 0.8 {
                LandUse::Pasture
            } else if r < 0.9 {
                LandUse::Wheat
            } else {
                LandUse::RootCrop
            });
        }
        // Mixed farming; slopes stay under grass.
        if slope > 0.14 {
            return field(if roll(5) < 0.8 {
                LandUse::Pasture
            } else {
                LandUse::Fallow
            });
        }
        let r = roll(6);
        let class = [
            (0.20, LandUse::Wheat),
            (0.32, LandUse::Barley),
            (0.62, LandUse::Pasture),
            (0.66, LandUse::Ploughed),
            (0.73, LandUse::Fallow),
            (0.83, LandUse::RootCrop),
            (1.01, LandUse::Meadow),
        ]
        .into_iter()
        .find(|&(t, _)| r < t)
        .map_or(LandUse::Pasture, |(_, c)| c);
        field(class)
    }

    fn classify(&self, q: DVec2) -> Cover {
        let s = self.seed;
        let texel_hash = |k: u64| {
            hash2(
                s ^ SEED_TEXEL ^ k,
                (q.x * 0.1).floor() as i64,
                (q.y * 0.1).floor() as i64,
            )
        };
        let variant = (texel_hash(0) >> 60) as u8;
        let fine = Fractal::fbm(3);
        let n1 = f64::from(fine.sample(s ^ 0x11, q.x / 180.0, q.y / 180.0));
        let n2 = f64::from(fine.sample(s ^ 0x22, q.x / 60.0, q.y / 60.0));
        let n3 = f64::from(fine.sample(s ^ 0x33, q.x / 22.0, q.y / 22.0));

        // Water, and willows and alders lining the banks. Exact distance
        // near the river only.
        if self.river_dist.sample(q) < 80.0 {
            let (dist, along) = self.river.distance(q, 60.0);
            let half_w = river_half_width_m(self.p, along);
            if dist < half_w {
                return Cover::new(LandUse::Water, variant);
            }
            if dist < half_w + 16.0 && n2 + 0.5 * n3 > -0.15 {
                return Cover::new(LandUse::Deciduous, variant);
            }
        }

        for (v, roads) in self.villages.iter().zip(self.village_roads) {
            let d = v.centre.distance(q) / v.radius_m + 0.25 * n1;
            if d > 2.2 {
                continue;
            }
            // Houses crowd the centre and string out along the roads; the
            // rest is gardens, orchards and paddocks.
            let to_road = roads
                .iter()
                .map(|&(a, b)| segment_distance(q, a, b))
                .fold(f64::INFINITY, f64::min);
            let core = smoothstep(1.0, 0.25, d);
            let ribbon = smoothstep(55.0, 12.0, to_road) * smoothstep(2.2, 1.0, d);
            let built = core.max(ribbon);
            if built < 0.03 {
                continue;
            }
            let class = if 0.5 + 0.5 * (0.7 * n3 + 0.3 * n2) < built {
                LandUse::Village
            } else if d < 1.2 && n2 > -0.1 {
                LandUse::Orchard
            } else if d < 1.2 || to_road < 40.0 {
                LandUse::Pasture
            } else {
                continue;
            };
            return Cover::new(class, variant);
        }

        let slope = self.slope.sample(q);
        let h = self.height.sample(q);
        if slope > 0.75 + 0.2 * n1 {
            return Cover::new(LandUse::Rock, variant);
        }
        if slope > 0.4 + 0.12 * n1 {
            let class = if h > 260.0 {
                LandUse::Scrub
            } else {
                LandUse::Deciduous
            };
            return Cover::new(class, variant);
        }
        // Tree lines along streams (D8 flow lines are one grid cell wide).
        if self.flow.nearest(q) > self.stream_cells && self.river_dist.sample(q) > 60.0 {
            let class = if n2 > 0.35 {
                LandUse::Meadow
            } else {
                LandUse::Hedgerow
            };
            return Cover::new(class, variant);
        }

        // Fields, with a warped lookup so boundaries are not ruler-straight.
        let warp = Fractal::fbm(3);
        let wq = q + DVec2::new(
            25.0 * f64::from(warp.sample(s ^ SEED_WARP, q.x / 400.0, q.y / 400.0)),
            25.0 * f64::from(warp.sample(s ^ SEED_WARP ^ 1, q.x / 400.0, q.y / 400.0)),
        );
        let (farm, cells, farm_edge_m) = self.locate(wq);
        let fa = self.field(&farm, cells.a, cells.seed_a);
        let farmland = |c: LandUse| !matches!(c, LandUse::Deciduous | LandUse::Conifer);
        if !farmland(fa.class) {
            return Cover::new(fa.class, fa.variant);
        }
        // Farm boundaries are old, thick hedges with few gaps; hedges
        // between a farm's own fields are thinner and often missing.
        let gap = n2 + 0.4 * n3;
        if farm_edge_m < 6.5 && gap > -0.75 {
            return Cover::new(LandUse::Hedgerow, variant);
        }
        if cells.edge_m < 4.5 && gap > -0.45 {
            let key = (cells.a.min(cells.b), cells.a.max(cells.b));
            let hedged = hash2_unit(
                s ^ SEED_HEDGE ^ hash2(1, farm.id.0, farm.id.1),
                key.0.0 * 7919 + key.0.1,
                key.1.0 * 104_729 + key.1.1,
            );
            if hedged < 0.7 {
                // Seed the neighbour's lattice position from the farm too, so
                // a hedge only runs between two farmed fields.
                let seed_b = cell_seed(
                    self.seed ^ SEED_FIELDS ^ hash2(0, farm.id.0, farm.id.1),
                    cells.b,
                    farm.field_m,
                    FIELD_JITTER,
                );
                if farmland(self.field(&farm, cells.b, seed_b).class) {
                    return Cover::new(LandUse::Hedgerow, variant);
                }
            }
        }
        Cover::new(fa.class, fa.variant)
    }
}

/// Distance from `q` to the segment `a`-`b`.
fn segment_distance(q: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let t = ((q - a).dot(ab) / ab.length_squared().max(1e-12)).clamp(0.0, 1.0);
    (a + ab * t).distance(q)
}

/// Picks village sites: gentle, dry ground near (not on) the river, well
/// apart from each other and from the map edge.
fn place_villages(
    p: &ValeParams,
    height: &Grid<'_>,
    slope: &Grid<'_>,
    river: &River,
) -> Vec<Village> {
    let mut rng = SplitMix64::new(p.seed ^ SEED_VILLAGE);
    let half = p.extent_m() * 0.5;
    let margin = p.edge_falloff_m + 1500.0;
    let min_gap = p.extent_m() / (f64::from(p.villages).sqrt() * 1.6);
    let mut out: Vec<Village> = Vec::new();
    for _ in 0..20_000 {
        if out.len() >= p.villages as usize {
            break;
        }
        let q = DVec2::new(
            rng.range_f64(-half + margin, half - margin),
            rng.range_f64(-half + margin, half - margin),
        );
        let (dist, along) = river.distance(q, 4000.0);
        let above_water = height.sample(q) - river_surface_m(p, along, q);
        // Most villages sit on the valley terraces, a few on the uplands.
        let near_river = (250.0..3500.0).contains(&dist) && above_water > 4.0;
        let upland = dist >= 3500.0 && rng.next_f64() < 0.35;
        if slope.sample(q) > 0.06 || !(near_river || upland) {
            continue;
        }
        if out.iter().any(|v| v.centre.distance(q) < min_gap) {
            continue;
        }
        out.push(Village {
            centre: q,
            radius_m: rng.range_f64(220.0, 420.0),
        });
    }
    out
}

/// The road network: a minimum spanning tree over the villages plus two
/// roads leaving the map along the valley, each a gently wandering line.
fn road_lines(p: &ValeParams, villages: &[Village], river: &River) -> Vec<Vec<DVec2>> {
    let half = p.extent_m() * 0.5;
    let mut nodes: Vec<DVec2> = villages.iter().map(|v| v.centre).collect();
    // Exits at the west and east edges, north of the river's entry/exit.
    for x in [-half, half] {
        let z = river
            .points
            .iter()
            .min_by(|a, b| (a.x - x).abs().total_cmp(&(b.x - x).abs()))
            .map_or(0.0, |pt| pt.y)
            - 1800.0;
        nodes.push(DVec2::new(x * 1.02, z));
    }
    // And to the north and south, off-centre.
    nodes.push(DVec2::new(-0.3 * half, -half * 1.02));
    nodes.push(DVec2::new(0.25 * half, half * 1.02));
    if nodes.len() < 2 {
        return Vec::new();
    }
    // Prim's algorithm.
    let n = nodes.len();
    let mut in_tree = vec![false; n];
    let mut best = vec![(f64::INFINITY, 0usize); n];
    in_tree[0] = true;
    for j in 1..n {
        best[j] = (nodes[0].distance(nodes[j]), 0);
    }
    let mut edges = Vec::new();
    for _ in 1..n {
        let Some(j) = (0..n)
            .filter(|&j| !in_tree[j])
            .min_by(|&a, &b| best[a].0.total_cmp(&best[b].0))
        else {
            break;
        };
        in_tree[j] = true;
        edges.push((best[j].1, j));
        for k in 0..n {
            let d = nodes[j].distance(nodes[k]);
            if !in_tree[k] && d < best[k].0 {
                best[k] = (d, j);
            }
        }
    }
    // A tree has no loops; real road networks do. Link every village to
    // its second-nearest neighbour as well.
    for a in 0..villages.len() {
        let mut by_dist: Vec<usize> = (0..villages.len()).filter(|&b| b != a).collect();
        by_dist.sort_by(|&x, &y| {
            nodes[a]
                .distance(nodes[x])
                .total_cmp(&nodes[a].distance(nodes[y]))
        });
        if let Some(&b) = by_dist.get(1) {
            let e = (a.min(b), a.max(b));
            if !edges.iter().any(|&(x, y)| (x.min(y), x.max(y)) == e) {
                edges.push(e);
            }
        }
    }
    let wander = Fractal::fbm(3);
    edges
        .into_iter()
        .enumerate()
        .map(|(e, (a, b))| {
            let (pa, pb) = (nodes[a], nodes[b]);
            let len = pa.distance(pb);
            let dir = (pb - pa) / len.max(1e-9);
            let side = DVec2::new(-dir.y, dir.x);
            let steps = (len / 4.0).ceil().max(1.0) as usize;
            (0..=steps)
                .map(|k| {
                    let t = k as f64 / steps as f64;
                    let amp = 0.08 * len * (std::f64::consts::PI * t).sin();
                    let off = f64::from(wander.sample(
                        p.seed ^ SEED_ROAD ^ e as u64,
                        t * len / 1600.0,
                        0.5,
                    ));
                    pa + (pb - pa) * t + side * (amp * off)
                })
                .collect()
        })
        .collect()
}

/// Classifies every land-use texel.
pub(crate) fn classify(inputs: &CoverInputs<'_>) -> Vec<Cover> {
    let p = inputs.params;
    let size = p.size as usize;
    let half = p.extent_m() * 0.5;
    let slope_data = slope_grid(inputs.heights, size, p.spacing_m);
    let grid = |data| Grid {
        data,
        size,
        spacing_m: p.spacing_m,
        half_m: half,
    };
    let river_window = 1500.0;
    let river_dist_data = par::map_raster(size, size, |ix, iz| {
        let q = DVec2::new(
            -half + ix as f64 * p.spacing_m,
            -half + iz as f64 * p.spacing_m,
        );
        inputs.river.distance(q, river_window).0.min(river_window) as f32
    });
    let height = grid(inputs.heights);
    let slope = grid(&slope_data);
    let villages = place_villages(p, &height, &slope, inputs.river);
    let roads = road_lines(p, &villages, inputs.river);
    let village_roads: Vec<Vec<(DVec2, DVec2)>> = villages
        .iter()
        .map(|v| {
            roads
                .iter()
                .flat_map(|line| {
                    // 32 m segments: road points are 4 m apart.
                    let last = line.len().saturating_sub(1);
                    (0..last)
                        .step_by(8)
                        .map(move |k| (line[k], line[(k + 8).min(last)]))
                })
                .filter(|&(a, _)| a.distance(v.centre) < v.radius_m * 2.6)
                .collect()
        })
        .collect();
    tracing::info!("{} villages", villages.len());
    let classifier = Classifier {
        p,
        seed: p.seed,
        height,
        slope,
        flow: grid(inputs.flow),
        river_dist: grid(&river_dist_data),
        river: inputs.river,
        villages: &villages,
        village_roads: &village_roads,
        // Streams draining more than about 0.3 km^2 get a tree line.
        stream_cells: 0.3e6 / (p.spacing_m * p.spacing_m),
    };
    let lu = p.land_use_size() as usize;
    let texel_m = p.spacing_m / f64::from(p.land_use_per_cell);
    let mut covers = par::map_raster(lu, lu, |i, j| {
        let q = DVec2::new(
            -half + (i as f64 + 0.5) * texel_m,
            -half + (j as f64 + 0.5) * texel_m,
        );
        classifier.classify(q)
    });

    // Roads last: they cross everything, bridges included.
    for line in roads {
        for q in line {
            let (i, j) = ((q.x + half) / texel_m, (q.y + half) / texel_m);
            if i < 0.0 || j < 0.0 || i >= lu as f64 || j >= lu as f64 {
                continue;
            }
            let k = j as usize * lu + i as usize;
            let variant = covers[k].variant();
            covers[k] = Cover::new(LandUse::Road, variant);
        }
    }
    covers
}
