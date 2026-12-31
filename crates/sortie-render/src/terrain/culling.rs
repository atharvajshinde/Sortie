//! Frustum culling and tier-calibrated CDLOD range selection.

use glam::{DVec3, Mat4, Vec3, Vec4};
use sortie_terrain::lod::{Aabb, LodSettings, LodTree};

use crate::atmosphere::QualityTier;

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
