//! Ground finer than the elevation data, around the camera: chunks of
//! [`sortie_terrain::near`] made on worker threads and drawn in place of
//! the finest quadrants of the terrain's quadtree.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{DVec2, DVec3};
use sortie_gl::{Buffer, BufferKind, BufferUsage, Gl, GlError};
use sortie_terrain::lod::{Aabb, CHUNK_CELLS, CHUNK_VERTS, ChunkDraw, LodTree, QUADRANTS};
use sortie_terrain::near::{Chunk, Grid, Key, Surface, around, chunk};

use crate::atmosphere::QualityTier;
use crate::uploads::UploadLimit;
use crate::worker::Pool;

/// Chunks are asked for this much before they come into range.
const AHEAD: f64 = 1.18;
/// Chunks are kept until they are this far out of range.
const KEEP: f64 = 1.45;
/// Camera travel after which the list of wanted chunks is made again, metres.
const RECOUNT_M: f64 = 15.0;
/// Most chunks waiting for the workers.
const MOST_WAITING: usize = 64;
/// Most chunks handed to the driver in one frame (10 kB each).
const UPLOADS_PER_FRAME: usize = 16;
const WORKERS: usize = 2;
/// A camera that moves this far in one step has left everything behind, metres:
/// what was ordered for the old place is dropped.
pub(crate) const JUMP_M: f64 = 2500.0;
/// Bytes per vertex: own height and morph target.
pub(crate) const STRIDE: usize = 8;

/// Cells of the finest chunks for a tier, metres, for a core of 20 m.
fn finest_level(tier: QualityTier) -> i32 {
    match tier {
        QualityTier::Potato => 0,  // 20 m
        QualityTier::Medium => -2, // 5 m
        QualityTier::High => -3,   // 2.5 m
    }
}

/// Cell size of the ground drawn right at the camera, metres. Small things
/// stand on triangles of this size.
pub(crate) fn drawn_cell_m(tier: QualityTier, spacing_m: f64) -> f64 {
    spacing_m * 2f64.powi(finest_level(tier))
}

#[derive(Debug)]
struct Slot {
    vbo: Buffer,
    base_m: f64,
    bounds: Aabb,
    /// Lowest and highest point of each quadrant.
    heights_m: [[f64; 2]; 4],
    max_morph_m: f32,
}

/// Lowest and highest point of the quadrant at `side`, of its own shape and
/// of the coarser one.
fn quadrant_heights(made: &Chunk, side: (u32, u32)) -> [f64; 2] {
    let half = CHUNK_CELLS / 2;
    let (mut low, mut high) = (f32::MAX, f32::MIN);
    for j in side.1 * half..=(side.1 + 1) * half {
        for i in side.0 * half..=(side.0 + 1) * half {
            for h in made.heights[(j * CHUNK_VERTS + i) as usize] {
                (low, high) = (low.min(h), high.max(h));
            }
        }
    }
    [low, high].map(|h| made.base_m + f64::from(h))
}

/// One chunk to draw, with the quadrants that finer ones leave to it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct NearDraw {
    pub(crate) key: Key,
    pub(crate) quadrants: u8,
}

impl NearDraw {
    /// Index ranges, see [`ChunkDraw::runs`].
    pub(crate) fn runs(&self) -> impl Iterator<Item = (usize, usize)> {
        let whole = ChunkDraw {
            level: 0,
            ix: 0,
            iz: 0,
            quadrants: self.quadrants,
        };
        whole.runs().collect::<Vec<_>>().into_iter()
    }
}

/// What drawing a chunk needs.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Placed<'a> {
    pub(crate) vbo: &'a Buffer,
    pub(crate) corner_m: DVec2,
    pub(crate) cell_m: f64,
    pub(crate) base_m: f64,
    pub(crate) morph_m: [f32; 2],
    pub(crate) skirt_m: f32,
}

/// The fine chunks around the camera.
#[derive(Debug)]
pub(crate) struct NearGround {
    surface: Arc<Surface>,
    grid: Grid,
    /// Finest level of the quadtree in the core and outside of it.
    tree_core: i32,
    tree_outer: i32,
    finest: i32,
    /// Range of level `tree_core`; each finer level has half.
    range_m: f64,
    morph_start_ratio: f64,
    slots: HashMap<Key, Slot>,
    spare: Vec<Buffer>,
    /// Wanted chunks that are not there, nearest and coarsest first.
    missing: Vec<Key>,
    counted_at: Option<DVec3>,
    pool: Pool<Key, Chunk>,
}

impl NearGround {
    pub(crate) fn new(
        surface: Arc<Surface>,
        tree: &LodTree,
        tier: QualityTier,
        tree_finest: u32,
        range_m: f64,
        morph_start_ratio: f64,
    ) -> Self {
        let grid = Grid {
            origin_m: surface.origin_m(),
            spacing_m: tree.cell_size_m(0),
        };
        let tree_core = tree_finest as i32;
        let tree_outer = tree_core.max(tree.outer_min_level() as i32);
        let ground = surface.clone();
        let pool = Pool::new("ground-worker", WORKERS, move |key| {
            make(&ground, &grid, key, tree_core, tree_outer)
        });
        Self {
            surface,
            grid,
            tree_core,
            tree_outer,
            finest: finest_level(tier),
            range_m,
            morph_start_ratio,
            slots: HashMap::new(),
            spare: Vec::new(),
            missing: Vec::new(),
            counted_at: None,
            pool,
        }
    }

    fn range_of(&self, level: i32) -> f64 {
        self.range_m * 2f64.powi(level - self.tree_core)
    }

    /// Height of the eye over the ground, so that nothing is made for a
    /// camera high up.
    fn above_ground_m(&self, eye: DVec3) -> f64 {
        (eye.y - self.surface.sampled_height_at(eye.x, eye.z)).max(0.0)
    }

    fn recount(&mut self, eye: DVec3) {
        let at = DVec2::new(eye.x, eye.z);
        let high = self.above_ground_m(eye);
        let extent = self.surface.extent_m();
        self.missing.clear();
        for level in (self.finest..self.tree_outer).rev() {
            let range = self.range_of(level);
            // Valley sides may come nearer than the ground below.
            let below = (high - 0.35 * range).max(0.0);
            if below > range * AHEAD {
                continue;
            }
            let reach = ((range * AHEAD).powi(2) - below * below).max(0.0).sqrt();
            for (_, key) in around(&self.grid, extent, level, at, reach) {
                let mid = self.grid.corner_m(key) + 0.5 * self.grid.size_m(level);
                let from_tree = level >= self.tree_core && self.surface.in_core(mid.x, mid.y);
                if !from_tree && !self.slots.contains_key(&key) && !self.pool.is_waiting(&key) {
                    self.missing.push(key);
                }
            }
        }
        let (grid, range, core) = (self.grid, self.range_m, self.tree_core);
        let out: Vec<Key> = self
            .slots
            .keys()
            .copied()
            .filter(|&k| {
                grid.distance_m(k, at) > KEEP * range * 2f64.powi(k.level - core)
                    || high > KEEP * range * 2f64.powi(k.level - core) + 400.0
            })
            .collect();
        for key in out {
            if let Some(s) = self.slots.remove(&key) {
                self.spare.push(s.vbo);
            }
        }
    }

    fn store(&mut self, gl: &Gl, key: Key, made: &Chunk) -> Result<(), GlError> {
        let mut vbo = match self.spare.pop() {
            Some(b) => b,
            None => gl.create_buffer(BufferKind::Vertex, BufferUsage::Dynamic)?,
        };
        let bytes: Vec<u8> = made
            .heights
            .iter()
            .flat_map(|[a, b]| {
                let (a, b) = (a.to_ne_bytes(), b.to_ne_bytes());
                [a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3]]
            })
            .collect();
        vbo.upload(&bytes)?;
        self.slots.insert(
            key,
            Slot {
                vbo,
                base_m: made.base_m,
                bounds: made.bounds,
                heights_m: QUADRANTS.map(|side| quadrant_heights(made, side)),
                max_morph_m: made.max_morph_m,
            },
        );
        Ok(())
    }

    /// Asks for what comes into range and takes what is ready, within
    /// `limit`.
    pub(crate) fn prepare(
        &mut self,
        gl: &Gl,
        eye: DVec3,
        limit: &mut UploadLimit,
    ) -> Result<(), GlError> {
        let far = |m: f64| {
            self.counted_at
                .is_none_or(|c| c.distance_squared(eye) > m * m)
        };
        // The first frame belongs to the loading of the map. After a jump the
        // coarse ground shows until the fine is there: waiting for it would
        // hold the picture for up to a second.
        let wait = limit.is_patient() || self.counted_at.is_none();
        if far(RECOUNT_M) {
            if far(JUMP_M) {
                self.pool.forget();
            }
            self.recount(eye);
            self.counted_at = Some(eye);
        }
        let mut taken = 0;
        loop {
            let room = MOST_WAITING.saturating_sub(self.pool.waiting());
            let next = room.min(self.missing.len());
            for key in self.missing.drain(..next) {
                self.pool.order(key);
            }
            if !wait && (taken >= UPLOADS_PER_FRAME || !limit.has_room()) {
                return Ok(());
            }
            let Some((key, made)) = self.pool.take(wait) else {
                return Ok(());
            };
            limit.spend(made.heights.len() * STRIDE);
            self.store(gl, key, &made)?;
            taken += 1;
        }
    }

    /// Takes the quadrants of `draw` that finer chunks cover out of it and
    /// adds those chunks to `out`.
    pub(crate) fn refine(
        &self,
        tree: &LodTree,
        draw: &mut ChunkDraw,
        eye: DVec3,
        visible: &mut dyn FnMut(&Aabb) -> bool,
        out: &mut Vec<NearDraw>,
    ) {
        let level = draw.level as i32;
        if level > self.tree_outer {
            return;
        }
        let key = Key {
            level,
            ix: draw.ix as i32,
            iz: draw.iz as i32,
        };
        for (q, &side) in QUADRANTS.iter().enumerate() {
            let child = key.child(side);
            // Chunks that the tree has itself were its own choice.
            let own = draw.level > self.tree_core as u32
                && tree.has_node(draw.level - 1, child.ix as u32, child.iz as u32);
            if draw.quadrants & (1 << q) != 0 && !own && self.select(child, eye, visible, out) {
                draw.quadrants &= !(1 << q);
            }
        }
    }

    /// As the quadtree selects its nodes; a chunk that is not there is left
    /// to the coarser one.
    fn select(
        &self,
        key: Key,
        eye: DVec3,
        visible: &mut dyn FnMut(&Aabb) -> bool,
        out: &mut Vec<NearDraw>,
    ) -> bool {
        let Some(slot) = self.slots.get(&key) else {
            return false;
        };
        let far = slot.bounds.distance_to(eye);
        if far > self.range_of(key.level) {
            return false;
        }
        if !visible(&slot.bounds) {
            return true;
        }
        let mut quadrants = ChunkDraw::ALL_QUADRANTS;
        if key.level > self.finest && far <= self.range_of(key.level - 1) {
            for (q, &side) in QUADRANTS.iter().enumerate() {
                if self.select(key.child(side), eye, visible, out) {
                    quadrants &= !(1 << q);
                }
            }
        }
        if quadrants != 0 {
            out.push(NearDraw { key, quadrants });
        }
        true
    }

    /// Leaves out the quadrants of `draw` that `visible` rejects.
    pub(crate) fn trim(&self, draw: &mut NearDraw, visible: &mut dyn FnMut(&Aabb) -> bool) {
        let Some(slot) = self.slots.get(&draw.key) else {
            return;
        };
        let half = 0.5 * self.grid.size_m(draw.key.level);
        for (q, &(qx, qz)) in QUADRANTS.iter().enumerate() {
            let [low, high] = slot.heights_m[q];
            let min = slot.bounds.min + DVec3::new(f64::from(qx), 0.0, f64::from(qz)) * half;
            let bounds = Aabb {
                min: min.with_y(low),
                max: (min + DVec3::new(half, 0.0, half)).with_y(high),
            };
            if draw.quadrants & (1 << q) != 0 && !visible(&bounds) {
                draw.quadrants &= !(1 << q);
            }
        }
    }

    /// Where and how to draw `key`.
    pub(crate) fn placed(&self, key: Key) -> Option<Placed<'_>> {
        let s = self.slots.get(&key)?;
        let range = self.range_of(key.level);
        let cell_m = self.grid.cell_m(key.level);
        Some(Placed {
            vbo: &s.vbo,
            corner_m: self.grid.corner_m(key),
            cell_m,
            base_m: s.base_m,
            morph_m: [
                (range * (0.5 + 0.5 * self.morph_start_ratio)) as f32,
                range as f32,
            ],
            skirt_m: ((cell_m * 0.35) as f32).max(s.max_morph_m + 0.3),
        })
    }

    /// Whether `key` lies on the finer part of the map.
    pub(crate) fn in_core(&self, key: Key) -> bool {
        let mid = self.grid.corner_m(key) + 0.5 * self.grid.size_m(key.level);
        self.surface.in_core(mid.x, mid.y)
    }
}

/// Makes `key` on a map whose quadtree starts at these levels.
fn make(surface: &Surface, grid: &Grid, key: Key, tree_core: i32, tree_outer: i32) -> Chunk {
    let mid = grid.corner_m(key) + 0.5 * grid.size_m(key.level);
    let tree_from = if surface.in_core(mid.x, mid.y) {
        tree_core
    } else {
        tree_outer
    };
    let ground = |x: f64, z: f64| surface.height_at(x, z);
    if key.level + 1 >= tree_from {
        chunk(grid, key, ground, |x, z| surface.sampled_height_at(x, z))
    } else {
        chunk(grid, key, ground, ground)
    }
}
