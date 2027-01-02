//! The towns of a map that has them in its own files: every house where a real
//! one stands. Jets fly through them as they do through the houses of a pack.
//!
//! All of them lie in one buffer of 16 bytes a house, cell by cell, the
//! largest of a cell first; `town.vert` builds their walls and roofs. Near
//! cells are drawn whole and far ones only in part.

use std::cell::Cell as Flag;

use glam::{DVec2, DVec3, Mat4, Vec2};
use sortie_gl::{
    AttribKind, BlendMode, Buffer, BufferKind, BufferUsage, CullMode, DepthMode, Gl, GlError,
    Program, ProgramDesc, Uniform, VertexArray, VertexAttribute,
};
use sortie_terrain::lod::Aabb;
use sortie_terrain::near::Surface;
use sortie_terrain::town::{DECK, Home, PIER, Town};

use super::PlantShade;
use crate::atmosphere::{AtmosphereUniforms, QualityTier};
use crate::clouds::GroundShade;
use crate::renderer::NOWHERE;
use crate::scene::Scene;
use crate::terrain::Frustum;

const TOWN_VERT: &str = concat!(
    include_str!("../../../../data/shaders/plant_shade.vert"),
    include_str!("../../../../data/shaders/town.vert"),
);
const TOWN_FRAG: &str = concat!(
    "#define TOWN 1\n",
    include_str!("../../../../data/shaders/common.frag"),
    include_str!("../../../../data/shaders/atmosphere.frag"),
    include_str!("../../../../data/shaders/near_lamps.frag"),
    include_str!("../../../../data/shaders/base_lights.frag"),
    include_str!("../../../../data/shaders/scenery.frag"),
);

/// Bytes of a house: place (2 x u16), ground (f32), shape (4 x u8), look and
/// depth of the walls (2 x u8), two spare.
const STRIDE: usize = 16;
/// Corners of a house in `town.vert`.
const CORNERS: usize = 42;
/// The tallest thing in the file, with its roof, metres.
const TALLEST_M: f64 = 30.0;

const fn at(location: u32, components: u8, kind: AttribKind, offset: usize) -> VertexAttribute {
    VertexAttribute {
        location,
        components,
        kind,
        offset,
    }
}

const ATTRIBUTES: [VertexAttribute; 4] = [
    at(0, 2, AttribKind::U16, 0),
    at(1, 1, AttribKind::F32, 4),
    at(2, 4, AttribKind::U8, 8),
    at(3, 2, AttribKind::U8, 12),
];

/// Up to where every house is drawn, and where the last one is gone, metres.
const fn reach_m(tier: QualityTier) -> Option<[f32; 2]> {
    match tier {
        QualityTier::Potato => None,
        QualityTier::Medium => Some([1_000.0, 7_000.0]),
        QualityTier::High => Some([1_400.0, 10_000.0]),
    }
}

/// Part of a cell that is drawn when its nearest point is this far away.
fn share(away_m: f32, full_m: f32) -> f32 {
    if away_m <= full_m {
        1.0
    } else {
        (full_m / away_m).powf(1.5)
    }
}

#[derive(Debug)]
struct Cell {
    corner_m: DVec2,
    bounds: Aabb,
    first: usize,
    count: usize,
    /// Pieces of bridges at its beginning: never left out.
    bridges: usize,
}

/// The houses of a map on the graphics card.
#[derive(Debug)]
pub(super) struct TownLayer {
    program: Program,
    atmo: AtmosphereUniforms,
    shade: PlantShade,
    u_view_proj: Uniform,
    u_origin_rel_m: Uniform,
    u_cell_m: Uniform,
    u_thin_m: Uniform,
    u_count: Uniform,
    u_mode: Uniform,
    u_fade_end_m: Uniform,
    u_base_rel_m: Uniform,
    u_rwy_dir: Uniform,
    vbo: Buffer,
    vao: VertexArray,
    cells: Vec<Cell>,
    cell_m: f64,
    reach_m: [f32; 2],
    /// Whether the driver has finished the program; see [`NOWHERE`].
    warm: Flag<bool>,
}

/// The highest ground at the corners of a house, and how far below it the
/// lowest lies.
fn ground(h: &Home, at: DVec2, surface: &Surface) -> (f64, f64) {
    let along = Vec2::from_angle(f32::from(h.turn) * std::f32::consts::PI / 256.0);
    let (a, b) = (along * h.size_m[0] * 0.5, along.perp() * h.size_m[1] * 0.5);
    let ys = [a + b, a - b, b - a, -a - b].map(|c| {
        let p = at + c.as_dvec2();
        surface.height_at(p.x, p.y)
    });
    let high = ys.iter().copied().fold(f64::MIN, f64::max);
    let low = ys.iter().copied().fold(f64::MAX, f64::min);
    (high, high - low)
}

fn packed(h: &Home, corner: DVec2, cell_m: f64, surface: &Surface) -> ([u8; STRIDE], f64) {
    let at = corner + DVec2::from(h.at.map(f64::from)) / 65_536.0 * cell_m;
    // The height of a bridge counts from the ground under its middle.
    let (y, down) = if h.look == DECK || h.look == PIER {
        (surface.height_at(at.x, at.y), 3.0)
    } else {
        let (high, down) = ground(h, at, surface);
        (high, down + 0.6)
    };
    let byte = |v: f32, step: f32| (v / step).round().clamp(0.0, 255.0) as u8;
    let mut out = [0; STRIDE];
    out[0..2].copy_from_slice(&h.at[0].to_ne_bytes());
    out[2..4].copy_from_slice(&h.at[1].to_ne_bytes());
    out[4..8].copy_from_slice(&(y as f32).to_ne_bytes());
    out[8] = byte(h.size_m[0], 0.3);
    out[9] = byte(h.size_m[1], 0.3);
    out[10] = h.turn;
    out[11] = byte(h.height_m, 0.1);
    out[12] = h.look;
    out[13] = byte(down as f32, 0.1);
    (out, y)
}

impl TownLayer {
    /// Sets every house of `town` on the ground; `None` on the lowest tier.
    pub(super) fn new(
        gl: &Gl,
        town: &Town,
        surface: &Surface,
        core_corner_m: DVec2,
        tier: QualityTier,
    ) -> Result<Option<Self>, GlError> {
        let Some(reach_m) = reach_m(tier).filter(|_| !town.is_empty()) else {
            return Ok(None);
        };
        let t0 = std::time::Instant::now();
        // Each row of cells on its own: the ground is looked up millions of times.
        let rows: Vec<usize> = (0..town.side).collect();
        let workers = std::thread::available_parallelism().map_or(4, |n| n.get());
        let corner_of =
            |ix: usize, iz: usize| core_corner_m + DVec2::new(ix as f64, iz as f64) * town.cell_m;
        let build_row = |iz: usize| -> (Vec<u8>, Vec<Cell>) {
            let (mut bytes, mut cells) = (Vec::new(), Vec::new());
            for ix in 0..town.side {
                let homes = town.cell(ix, iz);
                if homes.is_empty() {
                    continue;
                }
                let corner = corner_of(ix, iz);
                let first = bytes.len() / STRIDE;
                let (mut low, mut high) = (f64::MAX, f64::MIN);
                for h in homes {
                    let (b, y) = packed(h, corner, town.cell_m, surface);
                    bytes.extend_from_slice(&b);
                    low = low.min(y);
                    high = high.max(y);
                }
                // A house may stand over the side of its cell.
                let lean = DVec3::new(40.0, 26.0, 40.0);
                let far = corner + DVec2::splat(town.cell_m);
                cells.push(Cell {
                    corner_m: corner,
                    bounds: Aabb {
                        min: DVec3::new(corner.x, low, corner.y) - lean,
                        max: DVec3::new(far.x, high + TALLEST_M, far.y) + lean.with_y(0.0),
                    },
                    first,
                    count: homes.len(),
                    bridges: homes
                        .iter()
                        .take_while(|h| h.look == DECK || h.look == PIER)
                        .count(),
                });
            }
            (bytes, cells)
        };
        let made: Vec<(Vec<u8>, Vec<Cell>)> = std::thread::scope(|s| {
            let bands: Vec<_> = rows
                .chunks(rows.len().div_ceil(workers))
                .map(|band| {
                    let build_row = &build_row;
                    s.spawn(move || band.iter().map(|&iz| build_row(iz)).collect::<Vec<_>>())
                })
                .collect();
            bands
                .into_iter()
                .flat_map(|b| b.join().unwrap_or_default())
                .collect()
        });
        let (mut bytes, mut cells) = (Vec::with_capacity(town.len() * STRIDE), Vec::new());
        for (b, row) in made {
            let base = bytes.len() / STRIDE;
            bytes.extend_from_slice(&b);
            cells.extend(row.into_iter().map(|c| Cell {
                first: c.first + base,
                ..c
            }));
        }
        if bytes.is_empty() {
            return Ok(None);
        }
        let mut vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Static)?;
        vbo.upload(&bytes)?;
        let vao = gl.create_instance_array(&vbo, STRIDE, &ATTRIBUTES)?;
        let program = gl.create_program(&ProgramDesc {
            label: "town",
            vertex: TOWN_VERT,
            fragment: TOWN_FRAG,
            attributes: &[
                (0, "a_place"),
                (1, "a_base_y"),
                (2, "a_shape"),
                (3, "a_look"),
            ],
            fragment_output: "frag_color",
        })?;
        tracing::info!(
            "{} houses in {} cells, {:.1} MB, in {:.0} ms",
            bytes.len() / STRIDE,
            cells.len(),
            bytes.len() as f64 / (1024.0 * 1024.0),
            t0.elapsed().as_secs_f64() * 1000.0,
        );
        Ok(Some(Self {
            atmo: AtmosphereUniforms::new(&program),
            shade: PlantShade::new(&program),
            u_view_proj: program.uniform("u_view_proj"),
            u_origin_rel_m: program.uniform("u_origin_rel_m"),
            u_cell_m: program.uniform("u_cell_m"),
            u_thin_m: program.uniform("u_thin_m"),
            u_count: program.uniform("u_count"),
            u_mode: program.uniform("u_mode"),
            u_fade_end_m: program.uniform("u_fade_end_m"),
            u_base_rel_m: program.uniform("u_base_rel_m"),
            u_rwy_dir: program.uniform("u_rwy_dir"),
            program,
            vbo,
            vao,
            cells,
            cell_m: town.cell_m,
            reach_m,
            warm: Flag::new(false),
        }))
    }

    /// Draws the cells in view, nearest first. `base_m` and `rwy_dir` are the
    /// middle and the direction of the first runway, for its lamps.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        &self,
        gl: &Gl,
        scene: &Scene,
        view_proj: Mat4,
        shade: Option<&GroundShade<'_>>,
        ground_linear: [f32; 3],
        base_m: DVec3,
        rwy_dir: [f32; 2],
    ) -> Result<(), GlError> {
        let cam = scene.camera_pos_m;
        let frustum = Frustum::from_view_proj(view_proj);
        let [full_m, end_m] = self.reach_m;
        let mut seen: Vec<(f32, &Cell)> = self
            .cells
            .iter()
            .map(|c| {
                (
                    cam.distance(cam.clamp(c.bounds.min, c.bounds.max)) as f32,
                    c,
                )
            })
            .filter(|(d, c)| *d < end_m && frustum.intersects_world_aabb(&c.bounds, cam))
            .collect();
        if seen.is_empty() && self.warm.get() {
            return Ok(());
        }
        seen.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let p = &self.program;
        p.bind();
        self.atmo
            .apply_to_land(p, &scene.view, &scene.palette, ground_linear);
        self.shade.apply(p, cam, shade)?;
        p.set_f32(&self.u_mode, 0.0);
        p.set_f32(&self.u_fade_end_m, 0.0);
        p.set_vec3(&self.u_base_rel_m, (base_m - cam).as_vec3().to_array());
        p.set_vec2(&self.u_rwy_dir, rwy_dir);
        p.set_f32(&self.u_cell_m, self.cell_m as f32);
        p.set_vec2(&self.u_thin_m, self.reach_m);
        gl.set_cull(CullMode::None);
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);
        if !self.warm.replace(true) {
            p.set_mat4(&self.u_view_proj, &NOWHERE.to_cols_array());
            gl.draw_triangle_instances(&self.vao, 3, 1)?;
        }
        p.set_mat4(&self.u_view_proj, &view_proj.to_cols_array());
        for (away_m, c) in seen {
            let part = (share(away_m, full_m) * c.count as f32).ceil() as usize;
            let count = part.max(c.bridges).min(c.count);
            for a in &ATTRIBUTES {
                gl.set_vertex_attribute_source(&self.vao, &self.vbo, a, STRIDE, c.first * STRIDE)?;
            }
            let corner = DVec3::new(c.corner_m.x, 0.0, c.corner_m.y);
            p.set_vec3(&self.u_origin_rel_m, (corner - cam).as_vec3().to_array());
            p.set_f32(&self.u_count, c.count as f32);
            gl.draw_triangle_instances(&self.vao, CORNERS, count)?;
        }
        gl.set_cull(CullMode::Back);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sortie_terrain::Terrain;

    fn himalayas() -> Terrain {
        Terrain::load(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../data/terrain/himalayas"
        )))
        .expect("himalayas terrain")
    }

    #[test]
    fn houses_stand_in_the_ground_and_far_cells_are_thin() {
        let t = himalayas();
        let town = Town::load(&t.dir).expect("good file").expect("a town");
        assert!(town.len() > 400_000);
        let surface = Surface::new(&t);
        let corner = t.heightfield.origin_m();
        let (ix, iz) = (0..town.side * town.side)
            .map(|k| (k % town.side, k / town.side))
            .max_by_key(|&(x, z)| town.cell(x, z).len())
            .expect("cells");
        let c = corner + DVec2::new(ix as f64, iz as f64) * town.cell_m;
        for h in town.cell(ix, iz).iter().filter(|h| h.look < PIER) {
            let at = c + DVec2::from(h.at.map(f64::from)) / 65_536.0 * town.cell_m;
            let (high, down) = ground(h, at, &surface);
            let middle = surface.height_at(at.x, at.y);
            assert!(down >= 0.0 && (middle - high).abs() < 30.0);
        }
        assert_eq!(share(100.0, 2_000.0), 1.0);
        assert!(share(8_000.0, 2_000.0) < 0.13);
    }
}
