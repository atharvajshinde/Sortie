//! Keys that are only drawn on a screen, for a jet that has none beside it.
//!
//! They are controls like all others, so the pointer, their sound and what the
//! flight does with them need nothing of their own. Only their place is not
//! fixed: they are there while the page with them is.

use glam::Vec3;
use sortie_assets::displays::{PAD, PAD_STEP, pad_middle};
use sortie_assets::{Control, ControlKind, ControlSite, ModelAsset};
use sortie_sim::systems::Switch;

/// Nodes of the two screens that can show the page.
const SCREENS: [&str; 2] = ["mfd_L", "mfd_R"];

/// The glass of one screen and its keys.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glass {
    pub side: usize,
    /// Its first key in the list of the jet's controls.
    first: usize,
    /// Top left corner, and the ways across and down, from the design eye
    /// point.
    corner_m: Vec3,
    across_m: Vec3,
    down_m: Vec3,
}

impl Glass {
    /// The screens of `model` whose keys are to follow `first` other controls.
    pub fn of(model: &ModelAsset, first: usize) -> Vec<Self> {
        let glass = |(side, name): (usize, &str)| {
            let node = model.find_node(name)?;
            let to_root = model.rest_world_matrix(node);
            let vertices = model.nodes[node]
                .primitives
                .iter()
                .flat_map(|p| &p.vertices);
            // The corners by the picture that is drawn on them.
            let corner = |uv: [f32; 2]| {
                let mut all = vertices.clone();
                let found = all.find(|v| [0, 1].iter().all(|&i| (v.uv[i] - uv[i]).abs() < 0.01))?;
                let at = to_root.transform_point3(Vec3::from_array(found.position));
                Some(at - model.empties.eye_point_cockpit)
            };
            let corner_m = corner([0.0, 0.0])?;
            Some((side, corner_m, corner([1.0, 0.0])?, corner([0.0, 1.0])?))
        };
        (SCREENS.into_iter().enumerate())
            .filter_map(glass)
            .enumerate()
            .map(|(i, (side, corner_m, right, below))| Self {
                side,
                first: first + i * PAD.len(),
                corner_m,
                across_m: right - corner_m,
                down_m: below - corner_m,
            })
            .collect()
    }

    /// Which of its keys control `i` is.
    pub fn key(&self, i: usize) -> Option<usize> {
        i.checked_sub(self.first).filter(|k| *k < PAD.len())
    }

    /// Where a key is while the page begins at `from` and has this `size`, both
    /// as shares of the screen.
    pub fn site(&self, key: usize, (from, size): ([f32; 2], f32)) -> ControlSite {
        let [x, y] = pad_middle(key);
        let wide_m = PAD_STEP[0] * self.across_m.length();
        ControlSite {
            centre_m: self.corner_m
                + self.across_m * (from[0] + size * x)
                + self.down_m * (from[1] + size * y),
            radius_m: 0.5 * size * wide_m,
        }
    }
}

/// The keys of one screen as controls.
pub fn controls() -> impl Iterator<Item = Control> {
    PAD.iter().map(|k| {
        // The one that other jets have as a switch goes up for the next line.
        let stops = match Switch::by_id(k.id) {
            Some(Switch::DataControl) => ["middle", "up"],
            _ => ["out", "in"],
        };
        Control {
            id: k.id.to_owned(),
            label: k.label.to_owned(),
            kind: ControlKind::Button,
            axis: [0.0, 1.0, 0.0],
            stops: vec![(stops[0].to_owned(), 0.0), (stops[1].to_owned(), 0.0003)],
            spring_back: true,
            guard: None,
            radius_m: 0.01,
            simulated: true,
        }
    })
}
