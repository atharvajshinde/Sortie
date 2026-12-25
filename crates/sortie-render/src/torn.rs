//! A jet in pieces. When a hinged model is loaded, a second copy of each of
//! its meshes is cut along the lines of [`sortie_core::breakup`]: one mesh
//! with the body, one with everything that can break off. A jet that is whole
//! is drawn from the first copy and costs what it always did; a broken one
//! takes two draws, however many pieces it is in.
//!
//! The cuts zigzag like torn metal and are closed with a dark face.

use std::collections::{BTreeMap, HashMap};

use glam::{Mat3, Mat4, Quat, Vec3};
use sortie_assets::{DecodedImage, MeshVertex, ModelAsset};
use sortie_core::breakup::{Breaks, Section, Sections};
use sortie_gl::{Gl, GlError};

use crate::aircraft::{AircraftAnim, RigMesh, upload_rig_mesh};
use crate::rig::{Rig, Skinned};

/// Width of one tooth of the torn edge, metres.
const TOOTH_M: f32 = 0.21;
/// Bones of the wingtip missiles in the mesh of the pieces, port first: they
/// may have been fired.
const TIP_BONES: [u8; 2] = [7, 8];
const PIECE_BONES: usize = 9;
/// The dark face follows the middle of the part in steps of this width, metres.
const MIDDLE_STEP_M: f32 = 0.12;

/// What has broken off a jet, and where it is.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LooseParts {
    /// Sections that are no longer on the jet.
    pub gone: Sections,
    /// Shift and turn that take a point of the whole jet, in its own axes, to
    /// where the piece has it now, by the number of the section.
    pub place: [(Vec3, Quat); Section::COUNT],
}

impl LooseParts {
    fn matrix(&self, s: Section) -> Mat4 {
        let (shift, turn) = self.place[s as usize];
        if self.gone.has(s) {
            Mat4::from_rotation_translation(turn, shift)
        } else {
            Mat4::IDENTITY
        }
    }

    /// Bone rows of the mesh of the pieces.
    pub(crate) fn rows(&self, missiles_fired: u8) -> Vec<[f32; 4]> {
        let mut bones: Vec<Mat4> = Section::ALL.map(|s| self.matrix(s)).to_vec();
        // The starboard missile leaves first.
        for (s, after) in [(Section::WingL, 2), (Section::WingR, 1)] {
            bones.push(if missiles_fired >= after {
                Mat4::ZERO
            } else {
                self.matrix(s)
            });
        }
        let row = |m: &Mat4| {
            let t = m.transpose();
            [t.x_axis, t.y_axis, t.z_axis].map(|r| r.to_array())
        };
        bones.iter().flat_map(row).collect()
    }

    /// Distance from the camera to the nearest part of a jet at `at` with
    /// this turn.
    pub(crate) fn nearest_m(&self, breaks: &Breaks, at: Vec3, turn: Quat) -> f32 {
        let far = |s: Section| {
            let [x, y, z] = breaks.shape(s).middle_m.map(|v| v as f32);
            let rest = Vec3::new(-y, -z, x);
            (at + turn * self.matrix(s).transform_point3(rest)).length()
        };
        self.gone.iter().map(far).fold(at.length(), f32::min)
    }
}

/// The cut meshes of one LOD: the body and the pieces.
#[derive(Debug)]
struct Cut {
    body: Option<RigMesh>,
    pieces: Option<RigMesh>,
}

/// The cut meshes of one kind of jet.
#[derive(Debug)]
pub(crate) struct TornGpu {
    pub(crate) breaks: &'static Breaks,
    lods: Vec<Cut>,
}

impl TornGpu {
    pub(crate) fn upload(
        gl: &Gl,
        id: &str,
        rig: &Rig,
        lods: &[ModelAsset],
    ) -> Result<Self, GlError> {
        let breaks = Breaks::of(id);
        let black = lods.first().map_or([0.0; 2], darkest);
        let mut out = Vec::with_capacity(lods.len());
        for model in lods {
            let (body, pieces) = cut(rig, model, breaks, black);
            out.push(Cut {
                body: upload_rig_mesh(gl, &body)?,
                pieces: upload_rig_mesh(gl, &pieces)?,
            });
        }
        Ok(Self { breaks, lods: out })
    }

    /// The meshes of a broken jet with the bones of each. `body` is the pose
    /// of the jet itself.
    pub(crate) fn meshes(
        &self,
        lod: usize,
        anim: &AircraftAnim,
        body: Vec<[f32; 4]>,
    ) -> impl Iterator<Item = (&RigMesh, Vec<[f32; 4]>)> {
        let cut = &self.lods[lod.min(self.lods.len() - 1)];
        let pieces = anim.loose.rows(anim.missiles_fired);
        [(cut.body.as_ref(), body), (cut.pieces.as_ref(), pieces)]
            .into_iter()
            .filter_map(|(mesh, rows)| Some((mesh?, rows)))
    }
}

/// The place of the darkest patch in the colour picture, for torn edges.
fn darkest(model: &ModelAsset) -> [f32; 2] {
    const PATCH: usize = 16;
    let colour = (model.materials.iter())
        .find_map(|m| m.base_color_tex)
        .and_then(|i| model.images.get(i));
    let Some(DecodedImage {
        width,
        height,
        rgba,
        ..
    }) = colour
    else {
        return [0.0; 2];
    };
    let (w, h) = (*width as usize, *height as usize);
    let bright = |(x, y): &(usize, usize)| {
        let rows = (0..PATCH).step_by(3).map(|dy| (y + dy) * w + x);
        rows.flat_map(|r| (0..PATCH).step_by(3).map(move |dx| 4 * (r + dx)))
            .map(|i| {
                rgba[i..i + 3]
                    .iter()
                    .map(|c| u32::from(*c))
                    .max()
                    .unwrap_or(0)
            })
            .max()
            .unwrap_or(0)
    };
    // Nothing is painted at the very edge of an atlas, so it stays inside.
    let spots = (PATCH..h.saturating_sub(2 * PATCH))
        .step_by(PATCH)
        .flat_map(|y| {
            (PATCH..w.saturating_sub(2 * PATCH))
                .step_by(PATCH)
                .map(move |x| (x, y))
        });
    let (x, y) = spots.min_by_key(bright).unwrap_or((0, 0));
    let middle = |v: usize, size: usize| (v + PATCH / 2) as f32 / size as f32;
    [middle(x, w), middle(y, h)]
}

/// One corner of a triangle that is being cut.
#[derive(Debug, Clone, Copy)]
struct Corner {
    /// In the axes of the jet.
    p: Vec3,
    n: Vec3,
    /// In the axes of its bone.
    local: Vec3,
    local_n: Vec3,
    uv: [f32; 2],
}

impl Corner {
    fn towards(&self, o: &Self, t: f32) -> Self {
        Self {
            p: self.p.lerp(o.p, t),
            n: self.n.lerp(o.n, t),
            local: self.local.lerp(o.local, t),
            local_n: self.local_n.lerp(o.local_n, t),
            uv: [0, 1].map(|k| self.uv[k] + (o.uv[k] - self.uv[k]) * t),
        }
    }
}

/// One jagged cut. `out` leads away from the jet, `along` runs along the edge
/// and `thick` through the part.
#[derive(Debug, Clone, Copy)]
struct Line {
    section: Section,
    out: Vec3,
    along: Vec3,
    thick: Vec3,
    at_m: f32,
    /// How far the teeth reach to either side.
    teeth_m: f32,
}

impl Line {
    fn tooth(&self, k: i32) -> f32 {
        // Uneven, but the same in every LOD.
        let x = (k as f32 * 12.989 + self.section as u8 as f32 * 4.1).sin() * 437.58;
        let up = if k % 2 == 0 { 1.0 } else { -1.0 };
        self.at_m + self.teeth_m * up * (0.35 + 0.65 * (x - x.floor()))
    }

    /// How far outside the cut a point is, on the strip `k` of the edge.
    fn outside(&self, p: Vec3, k: i32) -> f32 {
        let t = p.dot(self.along) / TOOTH_M - k as f32;
        let edge = self.tooth(k) * (1.0 - t) + self.tooth(k + 1) * t;
        p.dot(self.out) - edge
    }

    fn lines(breaks: &Breaks) -> Vec<Self> {
        let (x, y, z) = (Vec3::X, Vec3::Y, Vec3::Z);
        let mut out = vec![Self {
            section: Section::Nose,
            out: z,
            along: x,
            thick: y,
            at_m: breaks.nose_from_m as f32,
            teeth_m: 0.06,
        }];
        for (section, side) in [(Section::WingL, x), (Section::WingR, -x)] {
            out.push(Self {
                section,
                out: side,
                along: z,
                thick: y,
                at_m: breaks.wing_from_m as f32,
                teeth_m: 0.17,
            });
        }
        out.push(Self {
            // The side decides which of two fins it is.
            section: Section::FinL,
            out: y,
            along: z,
            thick: x,
            at_m: breaks.fin_from_m as f32,
            teeth_m: 0.12,
        });
        out
    }

    /// Whether the cut can meet this triangle at all.
    fn applies(&self, tri: &[Corner; 3], breaks: &Breaks) -> bool {
        let far = tri
            .iter()
            .map(|c| c.p.dot(self.out))
            .fold(f32::MIN, f32::max);
        far > self.at_m - self.teeth_m
            && (self.section != Section::FinL
                || tri.iter().all(|c| c.p.z < breaks.fin_front_m as f32 + 0.3))
    }
}

/// Splits a polygon where `side` changes its sign: outside, then inside.
fn split(poly: &[Corner], side: impl Fn(Vec3) -> f32) -> [Vec<Corner>; 2] {
    let mut out = [Vec::new(), Vec::new()];
    for (i, a) in poly.iter().enumerate() {
        let b = &poly[(i + 1) % poly.len()];
        let (da, db) = (side(a.p), side(b.p));
        if da >= 0.0 {
            out[0].push(*a);
        }
        if da <= 0.0 {
            out[1].push(*a);
        }
        if da * db < 0.0 {
            let c = a.towards(b, da / (da - db));
            out[0].push(c);
            out[1].push(c);
        }
    }
    out.map(|p| if p.len() < 3 { Vec::new() } else { p })
}

/// Builds a mesh from corners, sharing those of the model it can share.
#[derive(Default)]
struct Builder {
    mesh: Skinned,
    known: HashMap<(u32, u8), u32>,
}

impl Builder {
    fn add(&mut self, p: Vec3, n: Vec3, uv: [f32; 2], bone: u8) -> u32 {
        let v = MeshVertex::new(p.to_array(), n.to_array(), uv);
        self.mesh.vertices.push((v, bone));
        self.mesh.vertices.len() as u32 - 1
    }

    fn fan(&mut self, corners: &[u32]) {
        for k in 1..corners.len().saturating_sub(1) {
            let tri = [corners[0], corners[k], corners[k + 1]];
            self.mesh.indices.extend(tri);
        }
    }
}

/// The two meshes with the bookkeeping that both need.
struct Cutter<'a> {
    breaks: &'a Breaks,
    body: Builder,
    pieces: Builder,
    /// Edges that a cut has left, for the dark faces.
    torn: Vec<(Line, Section, Vec3, Vec3)>,
}

/// Where a triangle goes.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Goes {
    Body(u8),
    Piece(u8),
}

impl Cutter<'_> {
    fn put(&mut self, goes: Goes, poly: &[Corner], shared: Option<[u32; 3]>) {
        let (to, bone) = match goes {
            Goes::Body(b) => (&mut self.body, b),
            Goes::Piece(b) => (&mut self.pieces, b),
        };
        let mut at = Vec::with_capacity(poly.len());
        for (k, c) in poly.iter().enumerate() {
            let old = shared.map(|s| (s[k], bone));
            if let Some(i) = old.and_then(|o| to.known.get(&o)) {
                at.push(*i);
                continue;
            }
            let i = match goes {
                Goes::Body(_) => to.add(c.local, c.local_n, c.uv, bone),
                Goes::Piece(_) => to.add(c.p, c.n, c.uv, bone),
            };
            if let Some(o) = old {
                to.known.insert(o, i);
            }
            at.push(i);
        }
        to.fan(&at);
    }

    fn section(&self, line: &Line, poly: &[Corner]) -> Section {
        if line.section == Section::FinL {
            let x: f32 = poly.iter().map(|c| c.p.x).sum();
            self.breaks.fin(f64::from(-x))
        } else {
            line.section
        }
    }

    fn cut(&mut self, line: &Line, bone: u8, tri: [Corner; 3], shared: [u32; 3]) {
        let outs = tri.map(|c| c.p.dot(line.out));
        if outs.iter().all(|o| *o > line.at_m + line.teeth_m) {
            let s = self.section(line, &tri);
            self.put(Goes::Piece(s as u8), &tri, Some(shared));
            return;
        }
        let along = tri.map(|c| c.p.dot(line.along) / TOOTH_M);
        let first = along.iter().copied().fold(f32::MAX, f32::min).floor() as i32;
        let last = along.iter().copied().fold(f32::MIN, f32::max).floor() as i32;
        let mut rest = tri.to_vec();
        for k in first..=last {
            let end = (k + 1) as f32;
            let [beyond, strip] = split(&rest, |p| p.dot(line.along) / TOOTH_M - end);
            rest = beyond;
            if strip.is_empty() {
                continue;
            }
            let [out, inside] = split(&strip, |p| line.outside(p, k));
            if !out.is_empty() {
                let s = self.section(line, &out);
                self.put(Goes::Piece(s as u8), &out, None);
                let on: Vec<Vec3> = (out.iter().map(|c| c.p))
                    .filter(|p| line.outside(*p, k).abs() < 1e-4)
                    .collect();
                if let [a, b] = on[..] {
                    self.torn.push((*line, s, a, b));
                }
            }
            if !inside.is_empty() {
                self.put(Goes::Body(bone), &inside, None);
            }
        }
    }

    /// Closes both sides of every cut. The face runs from the skin to the
    /// middle of the part.
    fn close(&mut self, fuselage: (u8, Mat4), black: [f32; 2]) {
        let step = |line: &Line, p: Vec3| (p.dot(line.along) / MIDDLE_STEP_M).floor() as i32;
        let mut spans: BTreeMap<(u8, i32), (f32, f32)> = BTreeMap::new();
        for (line, s, a, b) in &self.torn {
            for p in [*a, *b, a.midpoint(*b)] {
                let t = p.dot(line.thick);
                let span = spans.entry((*s as u8, step(line, p))).or_insert((t, t));
                *span = (span.0.min(t), span.1.max(t));
            }
        }
        let to_bone = fuselage.1.inverse();
        for (line, s, a, b) in std::mem::take(&mut self.torn) {
            let inner = |p: Vec3| {
                let t = p.dot(line.thick);
                let (lo, hi) = spans
                    .get(&(s as u8, step(&line, p)))
                    .copied()
                    .unwrap_or((t, t));
                p + line.thick * (0.5 * (lo + hi) - t)
            };
            let quad = [a, b, inner(b), inner(a)];
            let n = (quad[2] - quad[0])
                .cross(quad[3] - quad[1])
                .normalize_or_zero();
            let outward = n.dot(line.out) >= 0.0;
            // The jet's face looks out, that of the piece back at the jet.
            for (body, looks) in [(true, line.out), (false, -line.out)] {
                let mut q = quad;
                if outward != body {
                    q.reverse();
                }
                let to = if body {
                    &mut self.body
                } else {
                    &mut self.pieces
                };
                let at = q.map(|p| {
                    if body {
                        let n = to_bone.transform_vector3(looks);
                        to.add(to_bone.transform_point3(p), n, black, fuselage.0)
                    } else {
                        to.add(p, looks, black, s as u8)
                    }
                });
                to.fan(&at);
            }
        }
    }
}

/// Cuts one LOD into the body and the pieces.
fn cut(rig: &Rig, model: &ModelAsset, breaks: &Breaks, black: [f32; 2]) -> (Skinned, Skinned) {
    let [whole, _] = rig.skin(model);
    let bones = rig.rest_bones(model);
    let turns: Vec<Mat3> = bones.iter().map(|(_, m)| Mat3::from_mat4(*m)).collect();
    let lines = Line::lines(breaks);
    let mut c = Cutter {
        breaks,
        body: Builder::default(),
        pieces: Builder::default(),
        torn: Vec::new(),
    };
    for shared in whole.indices.as_chunks::<3>().0 {
        let bone = whole.vertices[shared[0] as usize].1;
        let (name, rest) = &bones[usize::from(bone)];
        let tri = shared.map(|i| {
            let v = &whole.vertices[i as usize].0;
            let local = Vec3::from(v.position);
            let local_n = Vec3::from(v.normal.map(|n| f32::from(n) / 127.0));
            Corner {
                p: rest.transform_point3(local),
                n: turns[usize::from(bone)] * local_n,
                local,
                local_n,
                uv: v.uv,
            }
        });
        let goes = match name.as_str() {
            "stabilator_L" => Some(Goes::Piece(Section::TailL as u8)),
            "stabilator_R" => Some(Goes::Piece(Section::TailR as u8)),
            "missile_tip_L" => Some(Goes::Piece(TIP_BONES[0])),
            "missile_tip_R" => Some(Goes::Piece(TIP_BONES[1])),
            "fuselage" => None,
            n if ["lef", "flap", "flaperon", "rudder"]
                .iter()
                .any(|s| n.starts_with(s)) =>
            {
                None
            }
            _ => Some(Goes::Body(bone)),
        };
        if let Some(goes) = goes {
            c.put(goes, &tri, Some(*shared));
            continue;
        }
        match lines.iter().find(|l| l.applies(&tri, breaks)) {
            Some(line) => c.cut(line, bone, tri, *shared),
            None => c.put(Goes::Body(bone), &tri, Some(*shared)),
        }
    }
    let fuselage = (bones.iter().position(|(n, _)| n == "fuselage")).unwrap_or(0);
    c.close((fuselage as u8, bones[fuselage].1), black);
    let done = |b: Builder| Skinned {
        material: whole.material,
        ..b.mesh
    };
    debug_assert!(
        c.pieces
            .mesh
            .vertices
            .iter()
            .all(|v| usize::from(v.1) < PIECE_BONES)
    );
    (done(c.body), done(c.pieces))
}

#[cfg(test)]
mod tests;
