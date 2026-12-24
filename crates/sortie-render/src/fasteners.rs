//! Finds the screw and rivet heads in a cockpit mesh, so that they can move
//! on their own (`docs/airframe-flex-plan.md`).
//!
//! The cockpit is one mesh for speed. A fastener in it is a small round cap
//! that touches nothing else and is open underneath, which is how it is told
//! apart from knobs, keys and lettering.

use std::collections::HashMap;

use glam::Vec3;
use sortie_assets::MeshVertex;

/// Radius of the smallest and largest head, metres.
const RADIUS_M: (f32, f32) = (0.0014, 0.0046);
/// Highest head, metres.
const HEIGHT_M: f32 = 0.0026;

/// One number for each vertex: 0 if it is fixed, else 1 to 255, the same for
/// all vertices of one head.
pub(crate) fn tag(vertices: &[MeshVertex], indices: &[u32]) -> Vec<u8> {
    let mut parts = Parts::new(vertices.len());
    // Vertices are split where normals or texture differ, so join by place.
    let mut at: HashMap<[u32; 3], usize> = HashMap::new();
    for (i, v) in vertices.iter().enumerate() {
        let first = *at.entry(v.position.map(f32::to_bits)).or_insert(i);
        parts.join(first, i);
    }
    for t in indices.as_chunks::<3>().0 {
        parts.join(t[0] as usize, t[1] as usize);
        parts.join(t[0] as usize, t[2] as usize);
    }
    let place = |i: u32| Vec3::from_array(vertices[i as usize].position);
    let mut caps: HashMap<usize, Cap> = HashMap::new();
    for t in indices.as_chunks::<3>().0 {
        let cap = caps.entry(parts.root(t[0] as usize)).or_default();
        let (a, b, c) = (place(t[0]), place(t[1]), place(t[2]));
        let area = 0.5 * (b - a).cross(c - a);
        cap.normal += area;
        cap.area += area.length();
        for p in [a, b, c] {
            cap.lo = cap.lo.min(p);
            cap.hi = cap.hi.max(p);
        }
    }
    // Most of the mesh is ruled out by size before its points are gathered.
    caps.retain(|_, c| c.may_be_a_head());
    let mut points: HashMap<usize, Vec<Vec3>> = HashMap::new();
    for (i, v) in vertices.iter().enumerate() {
        let root = parts.root(i);
        if caps.contains_key(&root) {
            points
                .entry(root)
                .or_default()
                .push(Vec3::from_array(v.position));
        }
    }
    let mut heads: Vec<usize> = points
        .iter()
        .filter(|(root, p)| is_round(p, caps[root].normal.normalize_or_zero()))
        .map(|(root, _)| *root)
        .collect();
    heads.sort_unstable();
    let number: HashMap<usize, u8> = heads
        .iter()
        .enumerate()
        .map(|(k, root)| (*root, (k % 255) as u8 + 1))
        .collect();
    (0..vertices.len())
        .map(|i| number.get(&parts.root(i)).copied().unwrap_or(0))
        .collect()
}

#[derive(Debug, Clone, Copy)]
struct Cap {
    normal: Vec3,
    area: f32,
    lo: Vec3,
    hi: Vec3,
}

impl Default for Cap {
    fn default() -> Self {
        Self {
            normal: Vec3::ZERO,
            area: 0.0,
            lo: Vec3::INFINITY,
            hi: Vec3::NEG_INFINITY,
        }
    }
}

impl Cap {
    fn may_be_a_head(&self) -> bool {
        let size = (self.hi - self.lo).length();
        // The faces of a closed body cancel out; those of a cap do not.
        size < 2.0 * RADIUS_M.1 * 1.5 && self.normal.length() > 0.5 * self.area
    }
}

/// True for a low cap whose rim is a circle about `axis`.
fn is_round(points: &[Vec3], axis: Vec3) -> bool {
    let along = |p: &Vec3| p.dot(axis);
    let low = points.iter().map(along).fold(f32::INFINITY, f32::min);
    let high = points.iter().map(along).fold(f32::NEG_INFINITY, f32::max);
    if !(0.0002..HEIGHT_M).contains(&(high - low)) {
        return false;
    }
    let mut rim: Vec<Vec3> = Vec::new();
    for p in points.iter().filter(|p| along(p) < low + 0.0001) {
        if rim.iter().all(|r| r.distance(*p) > 1e-5) {
            rim.push(*p);
        }
    }
    if rim.len() < 5 {
        return false;
    }
    let middle = rim.iter().sum::<Vec3>() / rim.len() as f32;
    let radii = rim.iter().map(|p| p.distance(middle));
    let least = radii.clone().fold(f32::INFINITY, f32::min);
    let most = radii.fold(0.0, f32::max);
    least > RADIUS_M.0 && most < RADIUS_M.1 && most < 1.08 * least
}

/// Disjoint sets of vertices.
struct Parts(Vec<usize>);

impl Parts {
    fn new(n: usize) -> Self {
        Self((0..n).collect())
    }

    fn root(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a.max(b)] = a.min(b);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::PathBuf;

    use sortie_assets::load_glb_without_images;

    use super::*;

    /// Number of heads in a cockpit, and the share of its vertices in them.
    fn heads(id: &str, tier: &str) -> (usize, f32) {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../data/aircraft/{id}/{id}_cockpit_{tier}.glb"));
        let model = load_glb_without_images(&path).expect("cockpit");
        let (mut found, mut loose, mut all) = (0, 0, 0);
        for node in &model.nodes {
            for p in &node.primitives {
                let tags = tag(&p.vertices, &p.indices);
                // More than 255 heads share numbers, so count places.
                let mut centres = HashSet::new();
                for (v, t) in p.vertices.iter().zip(&tags) {
                    if *t > 0 {
                        centres.insert((*t, v.position.map(|c| (c * 25.0).round() as i32)));
                    }
                }
                found += centres.len();
                loose += tags.iter().filter(|t| **t > 0).count();
                all += tags.len();
            }
        }
        (found, loose as f32 / all as f32)
    }

    #[test]
    fn every_detailed_cockpit_has_loose_heads_and_little_else_moves() {
        for id in ["f16c", "f15c", "fa18c", "f22a", "f35a", "xf15"] {
            let (found, share) = heads(id, "high");
            eprintln!(
                "{id}: about {found} heads, {:.1}% of vertices",
                share * 100.0
            );
            assert!(found > 60, "{id}: {found}");
            // The F-35A has the fewest heads, and little else on its panel.
            assert!(share < 0.21, "{id}: {share}");
        }
    }

    #[test]
    fn a_closed_box_and_a_large_cap_are_no_fasteners() {
        let cap = |r: f32| {
            let mut v = vec![MeshVertex::new(
                [0.0, 0.3 * r, 0.0],
                [0.0, 1.0, 0.0],
                [0.0; 2],
            )];
            let mut idx = Vec::new();
            for k in 0..8_u32 {
                let a = k as f32 / 8.0 * std::f32::consts::TAU;
                let p = [r * a.sin(), 0.0, r * a.cos()];
                v.push(MeshVertex::new(p, [0.0, 1.0, 0.0], [0.0; 2]));
                idx.extend([0, k + 1, (k + 1) % 8 + 1]);
            }
            tag(&v, &idx)
        };
        assert_eq!(cap(0.003), [1; 9]);
        assert_eq!(cap(0.012), [0; 9]);
        let corner = |k: u32| {
            let c = |bit: u32| if k & bit != 0 { 0.002 } else { -0.002 };
            MeshVertex::new([c(1), 0.4 * c(2), c(4)], [0.0, 1.0, 0.0], [0.0; 2])
        };
        let faces = [
            [0, 1, 3, 2],
            [4, 6, 7, 5],
            [0, 4, 5, 1],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 5, 7, 3],
        ];
        let idx: Vec<u32> = faces
            .iter()
            .flat_map(|f| [f[0], f[1], f[2], f[0], f[2], f[3]])
            .collect();
        assert_eq!(tag(&(0..8).map(corner).collect::<Vec<_>>(), &idx), [0; 8]);
    }
}
