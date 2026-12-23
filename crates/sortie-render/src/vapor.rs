//! Condensation and air streaks: the shock cone near Mach 1, clouds over a hard-pulling wing, ribbons
//! behind wing tips and engines, and specks of dust that show the wind.
//!
//! Everything here becomes plain triangles for the alpha-blended batch of
//! [`crate::effects`], so it costs neither a draw call nor a texture.

use std::f32::consts::TAU;

use glam::{Quat, Vec3};

use crate::air::AirLight;
use crate::color::{Rgba8, linear_to_srgb};

/// One corner of a triangle of vapour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VaporVertex {
    /// Position relative to the camera, render Y-up metres.
    pub pos_rel_m: Vec3,
    /// Place in the soft disc that the shader fades to its rim, `-1..=1`.
    pub uv: [f32; 2],
    /// Opacity at the middle of the disc, `0..=1`.
    pub alpha: f32,
    /// How much of the sun reaches it, `0..=1`.
    pub sun: f32,
    /// Place in the turbulence, and how much that tears it, `0..=1`.
    pub flow: [f32; 4],
}

/// The turbulence repeats after this many cells.
pub const TURBULENCE_PERIOD: f64 = 32.0;

/// Lays turbulence over vapour. A place is taken from `origin`, turned,
/// scaled to cells and moved.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Turbulence {
    /// Relative to the camera, metres.
    pub origin_m: Vec3,
    pub turn: Quat,
    pub cells_per_m: Vec3,
    pub moved_cells: Vec3,
    /// `0` leaves the vapour smooth, `1` tears it to shreds.
    pub strength: f32,
}

impl Turbulence {
    fn at(&self, pos_rel_m: Vec3) -> [f32; 4] {
        let place = self.turn * (pos_rel_m - self.origin_m) * self.cells_per_m;
        (place + self.moved_cells).extend(self.strength).to_array()
    }
}

/// One point along a ribbon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RibbonNode {
    /// Position relative to the camera, metres.
    pub pos_rel_m: Vec3,
    pub half_width_m: f32,
    /// Opacity, `0..=1`.
    pub alpha: f32,
}

/// The cloud that a jet drags along near the speed of sound.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShockCone {
    /// Jet relative to the camera, metres, and its glTF orientation (`+Z` nose, `+Y` up).
    pub pos_rel_m: Vec3,
    pub rotation: Quat,
    /// Half the wing span, metres. The cone grows with it.
    pub half_span_m: f32,
    /// `0` none to `1` full.
    pub strength: f32,
    /// How far the shock has moved forwards from its usual place, in half
    /// wing spans.
    pub ahead: f32,
    /// Seconds, to make it boil.
    pub time_s: f32,
    /// Direction to the sun.
    pub sun_dir: Vec3,
    /// Sides of the cone.
    pub sides: u32,
}

/// Triangles of vapour, three vertices each.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VaporMesh {
    pub vertices: Vec<VaporVertex>,
    /// What the vapour added next is torn by. With any, the whole mesh is
    /// drawn by a shader of its own.
    pub turbulence: Option<Turbulence>,
    /// Some of the vapour is turbulent.
    pub turbulent: bool,
}

/// Cone from its front to its rim, then inwards along the flat back: distance
/// from front to rim, share of the rim's radius, and opacity. It thins out
/// before the rim, whose soft edge is made of puffs.
const PROFILE: [(f32, f32, f32); 8] = [
    (0.0, 0.17, 0.0),
    (0.22, 0.42, 0.07),
    (0.45, 0.64, 0.17),
    (0.70, 0.83, 0.24),
    (0.88, 0.94, 0.14),
    (0.97, 0.99, 0.0),
    (1.03, 0.72, 0.10),
    (1.04, 0.36, 0.0),
];
/// Rings of puffs: distance from front to rim, share of the radius, size of a
/// puff in half wing spans, opacity.
const PUFFS: [(f32, f32, f32, f32); 4] = [
    (0.50, 0.66, 0.17, 0.10),
    (0.74, 0.82, 0.20, 0.21),
    (0.92, 0.93, 0.21, 0.30),
    (1.02, 0.86, 0.24, 0.21),
];
/// Front and rim of the cone and its radius, in half wing spans. Set by eye
/// from photographs.
const CONE_FRONT: f32 = 0.55;
const CONE_RIM: f32 = -0.62;
const CONE_RADIUS: f32 = 1.12;

impl VaporMesh {
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty()
    }

    fn quad(&mut self, mut corners: [VaporVertex; 4]) {
        if let Some(t) = &self.turbulence {
            self.turbulent = true;
            for v in &mut corners {
                v.flow = t.at(v.pos_rel_m);
            }
        }
        let [a, b, c, d] = corners;
        self.vertices.extend([a, b, c, a, c, d]);
    }

    /// A round soft puff that faces the camera.
    pub fn puff(&mut self, at: Vec3, radius_m: f32, alpha: f32, sun: f32) {
        let Some(view) = at.try_normalize() else {
            return;
        };
        let right = view.any_orthonormal_pair().0 * radius_m;
        let up = right.cross(view);
        let corner = |x: f32, y: f32| VaporVertex {
            pos_rel_m: at + right * x + up * y,
            uv: [x, y],
            alpha,
            sun,
            flow: [0.0; 4],
        };
        self.quad([
            corner(-1.0, -1.0),
            corner(1.0, -1.0),
            corner(1.0, 1.0),
            corner(-1.0, 1.0),
        ]);
    }

    /// A soft ribbon through `nodes`, turned to the camera. Parts that cannot
    /// be seen cost nothing.
    pub fn ribbon(&mut self, nodes: &[RibbonNode], sun: f32) {
        let side_at = |k: usize| {
            let before = nodes[k.saturating_sub(1)].pos_rel_m;
            let after = nodes[(k + 1).min(nodes.len() - 1)].pos_rel_m;
            (after - before)
                .cross(nodes[k].pos_rel_m)
                .normalize_or_zero()
        };
        for k in 1..nodes.len() {
            let (a, b) = (nodes[k - 1], nodes[k]);
            if a.alpha.max(b.alpha) < 0.004 {
                continue;
            }
            let edge = |n: RibbonNode, side: Vec3, across: f32| VaporVertex {
                pos_rel_m: n.pos_rel_m + side * (n.half_width_m * across),
                uv: [across, 0.0],
                alpha: n.alpha,
                sun,
                flow: [0.0; 4],
            };
            let (sa, sb) = (side_at(k - 1), side_at(k));
            self.quad([
                edge(a, sa, -1.0),
                edge(a, sa, 1.0),
                edge(b, sb, 1.0),
                edge(b, sb, -1.0),
            ]);
        }
    }

    /// The cone of a jet near Mach 1.
    pub fn shock_cone(&mut self, c: &ShockCone) {
        if c.strength <= 0.004 {
            return;
        }
        let b = c.half_span_m;
        let ring = |k: usize| {
            let (along, share, _) = PROFILE[k];
            let z = CONE_FRONT + (CONE_RIM - CONE_FRONT) * along;
            ((z + c.ahead) * b, share * CONE_RADIUS * b)
        };
        let vertex = |k: usize, side: u32| {
            let turn = TAU * (side % c.sides) as f32 / c.sides as f32;
            let (sin, cos) = turn.sin_cos();
            let (z, r) = ring(k);
            // Outward normal, from the slope between the neighbouring rings.
            let (z0, r0) = ring(k.saturating_sub(1));
            let (z1, r1) = ring((k + 1).min(PROFILE.len() - 1));
            let normal = Vec3::new(cos * (z0 - z1), sin * (z0 - z1), r1 - r0);
            let normal = c.rotation * normal.normalize_or(Vec3::Z);
            // The rim frays and boils.
            let boil = (3.0 * turn - 6.0 * c.time_s).sin() * (5.0 * turn + 9.0 * c.time_s).sin();
            let wisps = (7.0 * turn + 4.0 * PROFILE[k].0 - 13.0 * c.time_s).sin();
            let radius = r * (1.0 + 0.035 * boil);
            let pos = c.pos_rel_m + c.rotation * Vec3::new(cos * radius, sin * radius, z);
            // A thin shell looks denser where it is seen edge on.
            let facing = normal.dot(pos.normalize_or_zero()).abs();
            let depth = 1.0 / facing.max(0.45);
            let alpha = PROFILE[k].2 * c.strength * (0.80 + 0.16 * boil + 0.10 * wisps);
            VaporVertex {
                pos_rel_m: pos,
                uv: [0.0; 2],
                alpha: 1.0 - (1.0 - alpha.clamp(0.0, 0.95)).powf(depth),
                sun: 0.55 + 0.45 * normal.dot(c.sun_dir),
                flow: [0.0; 4],
            }
        };
        for k in 1..PROFILE.len() {
            for side in 0..c.sides {
                self.quad([
                    vertex(k - 1, side),
                    vertex(k - 1, side + 1),
                    vertex(k, side + 1),
                    vertex(k, side),
                ]);
            }
        }
        for (n, (along, share, size, dense)) in PUFFS.into_iter().enumerate() {
            let z = CONE_FRONT + (CONE_RIM - CONE_FRONT) * along;
            for side in 0..c.sides {
                // Uneven steps and sizes, so that no beads show.
                let seed = side as f32 * 2.4 + n as f32 * 1.9;
                let turn = TAU * (side as f32 + 0.5 * n as f32 + 0.3 * (seed * 3.1).sin())
                    / c.sides as f32;
                let boil = (seed + 23.0 * c.time_s).sin() * (seed * 1.7 - 11.0 * c.time_s).sin();
                let (sin, cos) = turn.sin_cos();
                let r = share * CONE_RADIUS * b * (1.0 + 0.05 * boil);
                let place = Vec3::new(
                    cos * r,
                    sin * r,
                    (z + c.ahead + 0.05 * (seed * 5.3).sin()) * b,
                );
                let outward = c.rotation * Vec3::new(cos, sin, 0.0);
                // Fewer sides need larger and denser puffs to close the ring.
                let wide = (36.0 / c.sides as f32).sqrt();
                self.puff(
                    c.pos_rel_m + c.rotation * place,
                    size * b * wide * (1.0 + 0.30 * (seed * 7.7).sin()),
                    (dense * wide * c.strength * (0.95 + 0.6 * boil)).clamp(0.0, 1.0),
                    0.60 + 0.40 * outward.dot(c.sun_dir),
                );
            }
        }
    }
}

/// Display colours of vapour in the shade and in full sun.
#[derive(Debug, Clone, Copy)]
pub(crate) struct VaporLight {
    shade: [f32; 3],
    lit: [f32; 3],
}

impl VaporLight {
    /// The same light as the clouds have.
    pub fn new(light: &AirLight) -> Self {
        let ambient =
            |k: usize| 0.82 * (0.9 * light.sky_ambient[k] + 0.3 * light.ground_ambient[k]);
        // Rolls off below white, so thick vapour keeps its shape.
        let show = |c: f32| linear_to_srgb((1.0 - (-1.35 * c.max(0.0)).exp()).min(0.93));
        Self {
            shade: std::array::from_fn(|k| show(ambient(k))),
            lit: std::array::from_fn(|k| show(ambient(k) + 0.82 * light.sun[k])),
        }
    }

    /// Extra light of vapour with the sun right behind it.
    pub fn glow(&self) -> [f32; 3] {
        std::array::from_fn(|k| 0.6 * (self.lit[k] - self.shade[k]).max(0.0))
    }

    pub fn color(&self, v: &VaporVertex) -> Rgba8 {
        let t = v.sun.clamp(0.0, 1.0);
        let byte = |x: f32| (x * 255.0 + 0.5) as u8;
        let mix = |k: usize| byte(self.shade[k] + (self.lit[k] - self.shade[k]) * t);
        Rgba8([mix(0), mix(1), mix(2), byte(v.alpha.clamp(0.0, 1.0))])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cone(strength: f32) -> VaporMesh {
        let mut mesh = VaporMesh::default();
        mesh.shock_cone(&ShockCone {
            pos_rel_m: Vec3::new(0.0, -3.0, -19.0),
            rotation: Quat::from_rotation_y(std::f32::consts::PI),
            half_span_m: 4.7,
            strength,
            ahead: 0.0,
            time_s: 1.3,
            sun_dir: Vec3::Y,
            sides: 28,
        });
        mesh
    }

    #[test]
    fn the_cone_surrounds_the_jet_behind_the_cockpit() {
        let mesh = cone(1.0);
        assert_eq!(mesh.vertices.len(), (7 + 4) * 28 * 6);
        for v in &mesh.vertices {
            let rel = v.pos_rel_m - Vec3::new(0.0, -3.0, -19.0);
            // The nose points along -Z here.
            assert!((-5.0..6.0).contains(&rel.z), "{rel}");
            assert!(rel.truncate().length() < 8.0);
            assert!((0.0..=1.0).contains(&v.alpha) && v.pos_rel_m.is_finite());
        }
        assert!(mesh.vertices.iter().any(|v| v.alpha > 0.2));
        assert!(cone(0.0).is_empty());
    }

    #[test]
    fn a_ribbon_skips_what_cannot_be_seen_and_faces_the_camera() {
        let node = |x: f32, alpha: f32| RibbonNode {
            pos_rel_m: Vec3::new(x, 0.0, -50.0),
            half_width_m: 2.0,
            alpha,
        };
        let mut mesh = VaporMesh::default();
        mesh.ribbon(&[], 1.0);
        mesh.ribbon(&[node(0.0, 1.0)], 1.0);
        assert!(mesh.is_empty());
        let nodes = [
            node(0.0, 0.0),
            node(9.0, 0.0),
            node(18.0, 0.5),
            node(27.0, 0.2),
        ];
        mesh.ribbon(&nodes, 1.0);
        assert_eq!(mesh.vertices.len(), 2 * 6);
        // Seen from the side its full width is up and down.
        assert!(
            mesh.vertices
                .iter()
                .all(|v| (v.pos_rel_m.y.abs() - 2.0).abs() < 1e-3)
        );
    }

    #[test]
    fn turbulence_sticks_to_what_it_is_laid_over() {
        let torn = |shift: Vec3| {
            let mut mesh = VaporMesh {
                turbulence: Some(Turbulence {
                    origin_m: shift,
                    turn: Quat::IDENTITY,
                    cells_per_m: Vec3::splat(2.0),
                    moved_cells: Vec3::X,
                    strength: 0.7,
                }),
                ..VaporMesh::default()
            };
            mesh.puff(shift + Vec3::new(0.0, 0.0, -9.0), 1.0, 0.5, 1.0);
            assert!(mesh.turbulent);
            mesh.vertices[0].flow
        };
        assert_eq!(torn(Vec3::ZERO)[3], 0.7);
        // The jet moves away along the view: its cloud keeps its pattern.
        for (a, b) in torn(Vec3::ZERO).iter().zip(torn(Vec3::NEG_Z * 4.0)) {
            assert!((a - b).abs() < 1e-4);
        }
        assert!(!cone(1.0).turbulent);
    }

    #[test]
    fn vapour_darkens_with_the_light() {
        let light = |sun: f32, sky: f32| {
            VaporLight::new(&AirLight {
                sun: [sun; 3],
                sky_ambient: [sky; 3],
                ground_ambient: [0.0; 3],
                ..AirLight::default()
            })
        };
        let v = |sun| VaporVertex {
            pos_rel_m: Vec3::NEG_Z,
            uv: [0.0; 2],
            alpha: 0.5,
            sun,
            flow: [0.0; 4],
        };
        let day = light(1.0, 0.3);
        assert!(day.color(&v(1.0)).0[0] > day.color(&v(0.0)).0[0] + 20);
        assert!(light(0.02, 0.02).color(&v(1.0)).0[0] < 80);
    }
}
