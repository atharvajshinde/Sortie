//! The real buildings of a free pack (D-858): each a box with a roof, in
//! colours of its country. They are part of the picture only; jets fly
//! through them as they do through bushes, since the simulation is the same
//! with and without a pack (D-859).

use glam::{DVec2, DVec3, Mat4, Vec2, Vec3};
use sortie_gl::{Gl, GlError, Uniform};
use sortie_terrain::near::Surface;
use sortie_terrain::pack::{House, Kind, Pack};

use super::close::{self, Cell};
use super::{Batch, Finish, Mesh, Rng};
use crate::atmosphere::QualityTier;

/// Side of the squares of houses that are drawn at once, metres.
const CELL_M: f32 = 2560.0;

/// How far houses are drawn, metres, and in how many pieces.
fn reach(tier: QualityTier) -> (f32, usize) {
    match tier {
        QualityTier::Potato => (0.0, 1),
        QualityTier::Medium => (9_000.0, 6),
        QualityTier::High => (16_000.0, 10),
    }
}

/// Walls and roofs, sRGB.
struct Colours {
    walls: [[u8; 4]; 6],
    roofs: [[u8; 4]; 3],
}

/// Painted timber: red, white, ochre and grey under dark roofs.
const NORTH: Colours = Colours {
    walls: [
        [128, 52, 42, 255],
        [206, 204, 196, 255],
        [200, 198, 190, 255],
        [184, 148, 82, 255],
        [120, 126, 128, 255],
        [92, 104, 96, 255],
    ],
    roofs: [[58, 57, 58, 255], [84, 62, 54, 255], [72, 74, 76, 255]],
};

/// Stucco, siding and trailers under pale shingles.
const DESERT: Colours = Colours {
    walls: [
        [190, 176, 152, 255],
        [206, 200, 188, 255],
        [168, 150, 124, 255],
        [150, 142, 130, 255],
        [176, 158, 140, 255],
        [132, 116, 98, 255],
    ],
    roofs: [
        [122, 114, 106, 255],
        [104, 88, 76, 255],
        [150, 146, 140, 255],
    ],
};

/// The houses of a map on the graphics card.
#[derive(Debug)]
pub(super) struct Houses {
    batch: Batch,
    cells: Vec<Cell>,
    range_m: f32,
    most: usize,
}

impl Houses {
    /// Builds every house of `pack`, or `None` without any.
    pub(super) fn new(
        gl: &Gl,
        pack: &Pack,
        surface: &Surface,
        north: bool,
        tier: QualityTier,
    ) -> Result<Option<Self>, GlError> {
        let (range_m, most) = reach(tier);
        let corner = surface.origin_m();
        let origin = DVec3::new(
            corner.x + 0.5 * surface.extent_m(),
            0.0,
            corner.y + 0.5 * surface.extent_m(),
        );
        let mut mesh = Mesh::new();
        let mut count = 0usize;
        let mut keys: Vec<_> = pack.tiles(Kind::Houses).collect();
        keys.sort_unstable_by_key(|k| (k.iz, k.ix));
        for key in keys {
            let houses = pack.houses(key).unwrap_or_else(|e| {
                tracing::warn!("{e}");
                Vec::new()
            });
            for h in &houses {
                let at = corner + DVec2::from(h.from_corner_m.map(f64::from));
                // The game's own airfields stand where the real ones do.
                if surface.freedom_at(at.x, at.y) < 1.0 {
                    continue;
                }
                build(
                    &mut mesh,
                    h,
                    at,
                    origin,
                    surface,
                    if north { &NORTH } else { &DESERT },
                );
                count += 1;
            }
        }
        if count == 0 || range_m <= 0.0 {
            return Ok(None);
        }
        let (bytes, cells) = close::cells_of(&mesh.bytes, CELL_M);
        let mut batch = Batch::new(gl)?;
        batch.set(&bytes, origin)?;
        tracing::info!(
            "{count} houses of the pack, {} triangles in {} cells",
            batch.count / 3,
            cells.len()
        );
        Ok(Some(Self {
            batch,
            cells,
            range_m,
            most,
        }))
    }

    /// Draws those in view with the scenery program bound for solid things.
    pub(super) fn draw(
        &self,
        gl: &Gl,
        program: &sortie_gl::Program,
        u_origin_rel_m: &Uniform,
        camera_m: DVec3,
        view_proj: &Mat4,
    ) -> Result<(), GlError> {
        let rel = (self.batch.origin - camera_m).as_vec3();
        program.set_vec3(u_origin_rel_m, rel.to_array());
        for (first, count) in close::visible(&self.cells, -rel, view_proj, self.range_m, self.most)
        {
            gl.draw_triangles(&self.batch.vao, first, count)?;
        }
        Ok(())
    }
}

/// One house: four walls down into the slope and a gable or a flat roof.
fn build(
    mesh: &mut Mesh,
    h: &House,
    at: DVec2,
    origin: DVec3,
    surface: &Surface,
    colours: &Colours,
) {
    let mut rng = Rng::new(0x4855, at.x as i64, at.y as i64);
    let mut pick = |n: usize| (rng.next() * n as f64) as usize % n;
    let along = Vec2::from_angle(h.yaw);
    let across = along.perp();
    let half = Vec2::from(h.size_m) * 0.5;
    let corner = |a: f32, b: f32| along * (a * half.x) + across * (b * half.y);
    let grounds = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(a, b)| {
        let p = at + corner(a, b).as_dvec2();
        surface.height_at(p.x, p.y)
    });
    let high = grounds.iter().copied().fold(f64::MIN, f64::max);
    let low = grounds.iter().copied().fold(f64::MAX, f64::min) - 0.6;
    let mid = (DVec3::new(at.x, high, at.y) - origin).as_vec3();
    let down = (low - high) as f32;
    let up = h.height_m;
    let p = |a: f32, b: f32, y: f32| {
        let c = corner(a, b);
        mid + Vec3::new(c.x, y, c.y)
    };
    mesh.inside = mid + Vec3::new(0.0, 0.5 * up, 0.0);
    let area = h.size_m[0] * h.size_m[1];
    let hall = area > 420.0;
    let wall = colours.walls[pick(6)];
    let roof = colours.roofs[pick(3)];
    let finish = match (hall, up > 6.5) {
        (false, _) => Finish::Windows,
        (true, true) => Finish::Panels,
        (true, false) => Finish::Ribbed,
    };
    let mut side = |a: (f32, f32), b: (f32, f32), wide: f32| {
        mesh.face(
            [
                p(a.0, a.1, down),
                p(b.0, b.1, down),
                p(b.0, b.1, up),
                p(a.0, a.1, up),
            ],
            [
                Vec2::new(0.0, down),
                Vec2::new(wide, down),
                Vec2::new(wide, up),
                Vec2::new(0.0, up),
            ],
            wall,
            finish,
        );
    };
    side((-1.0, -1.0), (1.0, -1.0), h.size_m[0]);
    side((-1.0, 1.0), (1.0, 1.0), h.size_m[0]);
    side((-1.0, -1.0), (-1.0, 1.0), h.size_m[1]);
    side((1.0, -1.0), (1.0, 1.0), h.size_m[1]);
    // Halls are nearly flat; houses have a ridge along the long side.
    let rise = if hall {
        (0.04 * h.size_m[1]).min(1.2)
    } else {
        0.32 * h.size_m[1].min(12.0)
    };
    let (e, o) = (1.0 + 0.4 / half.x, 1.0 + 0.45 / half.y);
    let drop = 0.45 * rise / half.y;
    for s in [-1.0, 1.0] {
        mesh.quad(
            p(-e, s * o, up - drop),
            p(e, s * o, up - drop),
            p(e, 0.0, up + rise),
            p(-e, 0.0, up + rise),
            roof,
        );
        mesh.triangle(p(s, -1.0, up), p(s, 1.0, up), p(s, 0.0, up + rise), wall);
    }
}
