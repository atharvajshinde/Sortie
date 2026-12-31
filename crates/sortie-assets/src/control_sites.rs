//! Where the controls of a cockpit are in its model, for the pointer.

use glam::Vec3;

use crate::cockpit_controls::Control;
use crate::types::ModelAsset;

/// Where a control is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControlSite {
    /// Middle of what one sees of it.
    pub centre_m: Vec3,
    /// Size of the sphere that catches the pointer.
    pub radius_m: f32,
}

impl ControlSite {
    /// The site of `control` in cockpit root space; `None` if `model` has no
    /// such part.
    pub fn find(control: &Control, model: &ModelAsset) -> Option<Self> {
        let node = model.find_node(&control.node_name())?;
        let to_root = model.rest_world_matrix(node);
        let points = || {
            let parts = model.nodes[node].primitives.iter();
            parts
                .flat_map(|p| &p.vertices)
                .map(|v| to_root.transform_point3(Vec3::from_array(v.position)))
        };
        let first = points().next()?;
        let (lo, hi) = points().fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p)));
        Some(Self {
            centre_m: 0.5 * (lo + hi),
            radius_m: control.radius_m,
        })
    }
}
