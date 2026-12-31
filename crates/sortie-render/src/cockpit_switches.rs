//! Every switch, knob and button of the cockpit in one draw call.
//!
//! A cockpit has about a hundred of them and they rest nearly all the time.
//! Their vertices lie together in one buffer, already moved to where they
//! stand, and are worked out again only when one moves.

use glam::{Mat3, Mat4, Vec3};
use sortie_assets::{Control, MeshVertex, ModelAsset};
use sortie_gl::{Buffer, BufferKind, BufferUsage, Gl, GlError, IndexType, VertexArray};

use crate::aircraft::MESH_ATTRIBUTES;

/// The part of a control's shape that uses one material.
#[derive(Debug)]
struct Piece {
    /// Place of the control in the list.
    control: usize,
    /// Vertices as modelled, in the node's own frame.
    vertices: Vec<MeshVertex>,
    /// First of its vertices in the batch.
    first: usize,
}

/// All pieces with the same material.
#[derive(Debug)]
pub(crate) struct Batch {
    pub(crate) vao: VertexArray,
    pub(crate) index_count: usize,
    pub(crate) material: Option<usize>,
    vbo: Buffer,
    _ibo: Buffer,
    /// What the vertex buffer holds.
    bytes: Vec<u8>,
    pieces: Vec<Piece>,
}

/// The controls of one cockpit on the GPU.
#[derive(Debug, Default)]
pub(crate) struct Switches {
    pub(crate) batches: Vec<Batch>,
    controls: Vec<Control>,
    /// Node frames in cockpit root space.
    frames: Vec<Mat4>,
    /// Place of each control as drawn, radians or metres from its pose in
    /// the model.
    places: Vec<f32>,
}

impl Switches {
    /// Takes the nodes of `controls` out of `model`. The gear lever is not one of
    /// them: the pilot's hand holds it, so it moves with the other controls.
    pub(crate) fn upload(
        gl: &Gl,
        model: &ModelAsset,
        controls: &[Control],
    ) -> Result<Self, GlError> {
        let mut shapes: Vec<Shape> = Vec::new();
        let mut frames = Vec::with_capacity(controls.len());
        for (control, c) in controls.iter().enumerate() {
            let node = model
                .find_node(&c.node_name())
                .filter(|&n| is_switch(&model.nodes[n].name));
            frames.push(node.map_or(Mat4::IDENTITY, |n| model.rest_world_matrix(n)));
            for prim in node.iter().flat_map(|&n| &model.nodes[n].primitives) {
                let at = match shapes.iter().position(|s| s.material == prim.material) {
                    Some(i) => i,
                    None => {
                        shapes.push(Shape::new(prim.material));
                        shapes.len() - 1
                    }
                };
                shapes[at].add(control, &prim.vertices, &prim.indices);
            }
        }
        let places: Vec<f32> = vec![0.0; controls.len()];
        let batches = shapes
            .into_iter()
            .map(|s| s.upload(gl, &frames))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            batches,
            controls: controls.to_vec(),
            frames,
            places,
        })
    }

    /// Moves the controls to `places`, in the order of the list. Those that
    /// stay cost nothing.
    pub(crate) fn pose(&mut self, places: &[f32]) -> Result<(), GlError> {
        let moved: Vec<bool> = self
            .places
            .iter()
            .zip(places)
            .map(|(now, to)| now != to)
            .collect();
        if !moved.contains(&true) {
            return Ok(());
        }
        for (now, to) in self.places.iter_mut().zip(places) {
            *now = *to;
        }
        for b in &mut self.batches {
            let mut changed = false;
            for p in &b.pieces {
                if moved.get(p.control) == Some(&true) {
                    let c = &self.controls[p.control];
                    let (slide, turn) = c.motion(self.places[p.control]);
                    let to_root =
                        self.frames[p.control] * Mat4::from_rotation_translation(turn, slide);
                    p.write(to_root, &mut b.bytes);
                    changed = true;
                }
            }
            if changed {
                b.vbo.upload(&b.bytes)?;
            }
        }
        Ok(())
    }
}

/// Whether a node belongs to the batch, not to the fixed cockpit.
pub(crate) fn is_switch(node: &str) -> bool {
    node.starts_with("ctl_")
}

impl Piece {
    /// Writes the vertices as seen from the cockpit's root.
    fn write(&self, to_root: Mat4, bytes: &mut [u8]) {
        let turn = Mat3::from_mat4(to_root);
        let mut row = Vec::with_capacity(MeshVertex::STRIDE);
        for (i, v) in self.vertices.iter().enumerate() {
            let at = to_root.transform_point3(Vec3::from_array(v.position));
            let normal = turn * Vec3::from_array(v.normal.map(f32::from));
            row.clear();
            MeshVertex::new(at.to_array(), normal.to_array(), v.uv).write_le(&mut row);
            let from = (self.first + i) * MeshVertex::STRIDE;
            bytes[from..from + MeshVertex::STRIDE].copy_from_slice(&row);
        }
    }
}

/// A batch while it is gathered.
struct Shape {
    material: Option<usize>,
    pieces: Vec<Piece>,
    indices: Vec<u32>,
    vertices: usize,
}

impl Shape {
    fn new(material: Option<usize>) -> Self {
        Self {
            material,
            pieces: Vec::new(),
            indices: Vec::new(),
            vertices: 0,
        }
    }

    fn add(&mut self, control: usize, vertices: &[MeshVertex], indices: &[u32]) {
        let first = self.vertices;
        self.indices
            .extend(indices.iter().map(|&i| i + first as u32));
        self.vertices += vertices.len();
        self.pieces.push(Piece {
            control,
            vertices: vertices.to_vec(),
            first,
        });
    }

    fn upload(self, gl: &Gl, frames: &[Mat4]) -> Result<Batch, GlError> {
        let mut bytes = vec![0; self.vertices * MeshVertex::STRIDE];
        for p in &self.pieces {
            p.write(frames[p.control], &mut bytes);
        }
        let mut vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Dynamic)?;
        vbo.upload(&bytes)?;
        let mut ibo = gl.create_buffer(BufferKind::Index, BufferUsage::Static)?;
        let indices: Vec<u8> = self.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        ibo.upload(&indices)?;
        let vao = gl.create_vertex_array(
            &vbo,
            Some((&ibo, IndexType::U32)),
            MeshVertex::STRIDE,
            &MESH_ATTRIBUTES,
        )?;
        Ok(Batch {
            vao,
            index_count: self.indices.len(),
            material: self.material,
            vbo,
            _ibo: ibo,
            bytes,
            pieces: self.pieces,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moved_piece_leaves_its_neighbours_alone() {
        let corner = |x: f32| MeshVertex::new([x, 0.0, 0.0], [0.0, 1.0, 0.0], [0.5, 0.5]);
        let mut shape = Shape::new(None);
        shape.add(0, &[corner(0.0), corner(1.0)], &[0, 1, 0]);
        shape.add(1, &[corner(2.0), corner(3.0)], &[0, 1, 1]);
        assert_eq!(shape.indices, [0, 1, 0, 2, 3, 3]);
        let mut bytes = vec![0; 4 * MeshVertex::STRIDE];
        for p in &shape.pieces {
            p.write(Mat4::IDENTITY, &mut bytes);
        }
        let before = bytes.clone();
        shape.pieces[1].write(Mat4::from_translation(Vec3::Y), &mut bytes);
        let half = 2 * MeshVertex::STRIDE;
        assert_eq!(bytes[..half], before[..half]);
        let height = |b: &[u8]| f32::from_le_bytes([b[4], b[5], b[6], b[7]]);
        assert_eq!(height(&bytes[half..]), 1.0);
        assert_eq!(height(&before[half..]), 0.0);
    }

    #[test]
    fn normals_turn_with_a_switch() {
        let up = MeshVertex::new([0.0; 3], [0.0, 1.0, 0.0], [0.0; 2]);
        let piece = Piece {
            control: 0,
            vertices: vec![up],
            first: 0,
        };
        let mut bytes = vec![0; MeshVertex::STRIDE];
        piece.write(
            Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2),
            &mut bytes,
        );
        assert_eq!(
            bytes[12..15].iter().map(|b| *b as i8).collect::<Vec<_>>(),
            [0, 0, 127]
        );
    }

    #[test]
    fn only_new_nodes_are_switches() {
        assert!(is_switch("ctl_battery") && is_switch("ctl_fuel_transfer"));
        assert!(!is_switch("gear_handle") && !is_switch("cockpit_tub"));
    }
}
