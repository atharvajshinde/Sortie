//! The controls of a cockpit that a hand can move: `cockpit_controls.ron`
//! beside the models of a jet, written by the scripts in `tools/blender`
//! together with the nodes it describes (D-620).

use std::fs;
use std::path::Path;

use glam::{Quat, Vec3};
use serde::Deserialize;

use crate::error::AssetError;

/// The file beside the models of a jet.
pub const FILE: &str = "cockpit_controls.ron";
/// The one control whose node has no `ctl_` in front of its id.
pub const GEAR_HANDLE: &str = "gear_handle";

/// How a control moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
pub enum ControlKind {
    /// Goes from stop to stop; bat switches, rockers and rotary switches.
    Toggle,
    /// Hinged cover over the switch that names it in [`Control::guard`].
    Guard,
    /// Turns about its shaft: freely between two stops, else from stop to stop.
    Knob,
    /// Goes in while pushed; its stops are metres along the axis.
    Button,
    /// Like a toggle, with a handle to grip.
    Lever,
}

/// One control of one cockpit.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Control {
    /// Short name, for example `battery`; `ns_<number>` has no function.
    pub id: String,
    /// The name printed on or beside it, or a plain description.
    pub label: String,
    /// How it moves.
    pub kind: ControlKind,
    /// Unit vector in the node's own frame: turn about it, or push along it.
    pub axis: [f32; 3],
    /// Name and value of each stop, in radians, or metres for a button. Values
    /// count from the pose in the model, which is the first stop.
    pub stops: Vec<(String, f32)>,
    /// Goes back to the first stop when let go.
    pub spring_back: bool,
    /// Id of the cover that must be open first.
    pub guard: Option<String>,
    /// Size of a comfortable click target round the middle of the node's mesh.
    pub radius_m: f32,
    /// False if it moves and nothing else happens.
    pub simulated: bool,
}

impl Control {
    /// Name of its node in the cockpit models.
    pub fn node_name(&self) -> String {
        if self.id == GEAR_HANDLE {
            self.id.clone()
        } else {
            format!("ctl_{}", self.id)
        }
    }

    /// Movement of the node at `value`, to apply in its own frame, after its
    /// rest translation and rotation.
    pub fn motion(&self, value: f32) -> (Vec3, Quat) {
        let axis = Vec3::from_array(self.axis);
        match self.kind {
            ControlKind::Button => (axis * value, Quat::IDENTITY),
            _ => (Vec3::ZERO, Quat::from_axis_angle(axis, value)),
        }
    }

    fn check(&self) -> Result<(), &'static str> {
        let axis = Vec3::from_array(self.axis);
        if (axis.length() - 1.0).abs() > 1e-3 {
            return Err("has an axis that is not a unit vector");
        }
        if self.label.is_empty() {
            return Err("has no label");
        }
        if self.stops.len() < 2 || self.stops.iter().any(|(_, v)| !v.is_finite()) {
            return Err("needs two or more stops");
        }
        if self.id != GEAR_HANDLE && self.stops[0].1 != 0.0 {
            return Err("has a first stop that is not the pose in the model");
        }
        // Consumers may take the ends of the list as the range of a knob.
        if self.kind == ControlKind::Knob && !self.stops.is_sorted_by(|a, b| a.1 < b.1) {
            return Err("is a knob with stops out of order");
        }
        if !(0.002..0.1).contains(&self.radius_m) {
            return Err("has an unlikely radius");
        }
        Ok(())
    }
}

/// Every control of one cockpit, the simulated ones first.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CockpitControls {
    controls: Vec<Control>,
}

impl CockpitControls {
    /// Reads `cockpit_controls.ron` in `aircraft_dir`.
    pub fn load(aircraft_dir: &Path) -> Result<Self, AssetError> {
        let path = aircraft_dir.join(FILE);
        let text = fs::read_to_string(&path).map_err(|source| AssetError::Io {
            path: path.clone(),
            source,
        })?;
        Self::parse(&text).map_err(|detail| AssetError::CockpitControls { path, detail })
    }

    fn parse(text: &str) -> Result<Self, String> {
        let all: Self = ron::from_str(text).map_err(|e| e.to_string())?;
        for (i, c) in all.controls.iter().enumerate() {
            c.check()
                .map_err(|what| format!("control `{}` {what}", c.id))?;
            if all.controls[..i].iter().any(|other| other.id == c.id) {
                return Err(format!("control `{}` is listed twice", c.id));
            }
            if let Some(guard) = &c.guard
                && all.find(guard).is_none_or(|g| g.kind != ControlKind::Guard)
            {
                return Err(format!("control `{}` names unknown guard `{guard}`", c.id));
            }
        }
        Ok(all)
    }

    /// All of them, in the order of the file.
    pub fn iter(&self) -> impl Iterator<Item = &Control> {
        self.controls.iter()
    }

    /// The control with this id, if the cockpit has it.
    pub fn find(&self, id: &str) -> Option<&Control> {
        self.iter().find(|c| c.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, kind: &str, stops: &str, guard: &str) -> String {
        format!(
            r#"(id:"{id}",label:"L",kind:{kind},axis:(1.0,0.0,0.0),stops:[{stops}],
            spring_back:false,guard:{guard},radius_m:0.01,simulated:true)"#
        )
    }

    fn parse(entries: &[String]) -> Result<CockpitControls, String> {
        CockpitControls::parse(&format!("(controls:[{}])", entries.join(",")))
    }

    #[test]
    fn faults_in_the_file_are_named() {
        let two = r#"("off",0.0),("on",0.5)"#;
        let good = entry("a", "Toggle", two, "None");
        assert!(parse(std::slice::from_ref(&good)).is_ok());
        let bad = |e: &[String]| parse(e).expect_err("must fail");
        assert!(bad(&[good.clone(), good]).contains("twice"));
        assert!(bad(&[entry("a", "Toggle", r#"("off",0.0)"#, "None")]).contains("two or more"));
        let late = r#"("off",0.1),("on",0.5)"#;
        assert!(bad(&[entry("a", "Toggle", late, "None")]).contains("first stop"));
        let mixed = r#"("a",0.0),("b",-1.0),("c",1.0)"#;
        assert!(bad(&[entry("a", "Knob", mixed, "None")]).contains("out of order"));
        assert!(bad(&[entry("a", "Toggle", two, r#"Some("b")"#)]).contains("unknown guard"));
    }

    #[test]
    fn a_button_slides_and_the_others_turn() {
        let two = r#"("off",0.0),("on",0.5)"#;
        let all = parse(&[
            entry("push", "Button", two, "None"),
            entry("turn", "Toggle", two, "None"),
        ])
        .expect("parses");
        let of = |id: &str| all.find(id).expect("control").motion(0.5);
        assert_eq!(of("push"), (Vec3::X * 0.5, Quat::IDENTITY));
        assert_eq!(of("turn"), (Vec3::ZERO, Quat::from_rotation_x(0.5)));
    }

    #[test]
    fn the_f16_has_its_list() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft");
        let all = CockpitControls::load(&data.join("f16c")).expect("cockpit_controls.ron");
        assert_eq!(all.find("starter").map(|c| c.spring_back), Some(true));
        let mode = all.find("fcs_mode").expect("fcs_mode");
        assert_eq!(mode.guard.as_deref(), Some("fcs_mode_guard"));
    }
}
