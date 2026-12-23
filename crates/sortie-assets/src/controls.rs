//! Switches, knobs, buttons and levers of a cockpit that the pilot can move:
//! `data/aircraft/<id>/cockpit_controls.ron`, and where each one is in the
//! model.

use std::collections::HashSet;
use std::path::Path;

use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::error::AssetError;
use crate::types::ModelAsset;

/// File with the controls, beside the jet's other data.
pub const CONTROLS_FILE: &str = "cockpit_controls.ron";
/// The gear lever's node is older than the others and has its own name.
const GEAR_HANDLE: &str = "gear_handle";

/// How a control moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControlKind {
    /// Bat switch.
    Toggle,
    /// Hinged cover over a switch.
    Guard,
    /// Turning knob.
    Knob,
    /// Push button; its stops are metres along the axis.
    Button,
    /// Long lever.
    Lever,
}

/// One control.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Control {
    /// Name in the program; the model's node is [`Control::node`].
    pub id: String,
    /// Name on the panel.
    pub label: String,
    /// How it moves.
    pub kind: ControlKind,
    /// Axis in the node's own frame that it turns about or slides along.
    pub axis: [f32; 3],
    /// Name and place of each stop: radians, or metres for a button. The model
    /// is made at the first one.
    pub stops: Vec<(String, f32)>,
    /// It goes back to the first stop when let go.
    #[serde(default)]
    pub spring_back: bool,
    /// Id of the cover that must be open first.
    #[serde(default)]
    pub guard: Option<String>,
    /// Size of the sphere that catches the pointer, metres.
    pub radius_m: f32,
    /// False if the jet has no such system: it moves, but does nothing.
    #[serde(default)]
    pub simulated: bool,
}

impl Control {
    /// Node of the model that moves.
    pub fn node(&self) -> String {
        if self.id == GEAR_HANDLE {
            GEAR_HANDLE.to_owned()
        } else {
            format!("ctl_{}", self.id)
        }
    }

    /// Movement at `place`, away from the first stop, in the node's own frame.
    pub fn movement(&self, place: f32) -> Mat4 {
        let axis = Vec3::from_array(self.axis);
        let by = place - self.stops.first().map_or(0.0, |s| s.1);
        match self.kind {
            ControlKind::Button => Mat4::from_translation(axis * by),
            _ => Mat4::from_quat(Quat::from_axis_angle(axis, by)),
        }
    }

    fn check(&self) -> Result<(), String> {
        let long = Vec3::from_array(self.axis).length();
        if (long - 1.0).abs() > 1e-3 {
            return Err(format!("{}: axis must have length 1", self.id));
        }
        if self.stops.len() < 2 {
            return Err(format!("{}: needs two stops or more", self.id));
        }
        if !(0.002..=0.12).contains(&self.radius_m) {
            return Err(format!("{}: radius {} m", self.id, self.radius_m));
        }
        Ok(())
    }
}

/// Where a control is, in cockpit root space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControlSite {
    /// Middle of what one sees of it.
    pub centre_m: Vec3,
    /// Size of the sphere that catches the pointer.
    pub radius_m: f32,
}

/// All controls of one cockpit.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ControlSet {
    /// In the order of the file.
    pub controls: Vec<Control>,
}

impl ControlSet {
    /// Loads the controls in `aircraft_dir`. A cockpit without the file has
    /// nothing to click.
    pub fn load(aircraft_dir: &Path) -> Result<Self, AssetError> {
        let path = aircraft_dir.join(CONTROLS_FILE);
        if !path.is_file() {
            return Ok(Self::default());
        }
        let invalid = |detail: String| AssetError::Controls {
            path: path.clone(),
            detail,
        };
        let text = std::fs::read_to_string(&path).map_err(|source| AssetError::Io {
            path: path.clone(),
            source,
        })?;
        let set: Self = ron::from_str(&text).map_err(|e| invalid(e.to_string()))?;
        set.check().map_err(invalid)?;
        Ok(set)
    }

    /// Checks what the program relies on.
    pub fn check(&self) -> Result<(), String> {
        let mut seen = HashSet::new();
        for c in &self.controls {
            c.check()?;
            if !seen.insert(&c.id) {
                return Err(format!("{} is there twice", c.id));
            }
            if let Some(g) = &c.guard {
                match self.find(g) {
                    Some(i) if self.controls[i].kind == ControlKind::Guard => {}
                    _ => return Err(format!("{}: no guard `{g}`", c.id)),
                }
            }
        }
        Ok(())
    }

    /// Place of the control `id` in the list.
    pub fn find(&self, id: &str) -> Option<usize> {
        self.controls.iter().position(|c| c.id == id)
    }

    /// Where each control is in `model`; `None` if the model has no such part.
    pub fn sites(&self, model: &ModelAsset) -> Vec<Option<ControlSite>> {
        let site = |c: &Control| {
            let node = model.find_node(&c.node())?;
            let to_root = model.rest_world_matrix(node);
            let points = || {
                let parts = model.nodes[node].primitives.iter();
                parts
                    .flat_map(|p| &p.vertices)
                    .map(|v| to_root.transform_point3(Vec3::from_array(v.position)))
            };
            let first = points().next()?;
            let (lo, hi) = points().fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p)));
            Some(ControlSite {
                centre_m: 0.5 * (lo + hi),
                radius_m: c.radius_m,
            })
        };
        self.controls.iter().map(site).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r#"[
        (id: "battery", label: "Battery", kind: Toggle, axis: (1.0, 0.0, 0.0),
         stops: [("off", 0.0), ("on", 0.8)], radius_m: 0.012, simulated: true),
        (id: "fcs_mode_guard", label: "Cover", kind: Guard, axis: (1.0, 0.0, 0.0),
         stops: [("closed", 0.0), ("open", 1.6)], radius_m: 0.012, simulated: true),
        (id: "fcs_mode", label: "Flight computer", kind: Toggle, axis: (1.0, 0.0, 0.0),
         stops: [("normal", -0.4), ("direct", 0.4)], guard: Some("fcs_mode_guard"),
         radius_m: 0.012, simulated: true),
        (id: "caution_reset", label: "Caution reset", kind: Button, axis: (0.0, 1.0, 0.0),
         stops: [("out", 0.0), ("in", -0.002)], spring_back: true, radius_m: 0.01),
    ]"#;

    fn list() -> ControlSet {
        ron::from_str(LIST).expect("list")
    }

    #[test]
    fn a_list_loads_and_controls_move_from_their_first_stop() {
        let set = list();
        assert_eq!(set.check(), Ok(()));
        let c = &set.controls;
        assert_eq!(c[0].node(), "ctl_battery");
        assert!(c[3].spring_back && !c[3].simulated && c[2].guard.is_some());
        // At the first stop the model is right as it is.
        assert!(c[2].movement(-0.4).abs_diff_eq(Mat4::IDENTITY, 1e-6));
        let up = c[2].movement(0.4).transform_vector3(Vec3::Y);
        assert!((up.angle_between(Vec3::Y) - 0.8).abs() < 1e-4);
        let pressed = c[3].movement(-0.002).transform_point3(Vec3::ZERO);
        assert!((pressed.y + 0.002).abs() < 1e-6);
    }

    #[test]
    fn faults_in_a_list_are_named() {
        let broken = |change: fn(&mut ControlSet)| {
            let mut set = list();
            change(&mut set);
            set.check().expect_err("must fail")
        };
        assert!(broken(|s| s.controls[0].axis = [1.0, 1.0, 0.0]).contains("axis"));
        assert!(broken(|s| s.controls[0].id = "fcs_mode".to_owned()).contains("twice"));
        assert!(broken(|s| s.controls[2].guard = Some("battery".to_owned())).contains("guard"));
        assert!(broken(|s| s.controls[1].stops.truncate(1)).contains("stops"));
        assert!(broken(|s| s.controls[1].radius_m = 0.0).contains("radius"));
    }
}
