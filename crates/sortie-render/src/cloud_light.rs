//! What lights or shades single places on the low clouds
//! (`cloud_light.frag`): lamps inside them, and the jet's shadow with the
//! coloured rings around it, the glory.

use glam::Vec3;
use sortie_gl::{Program, Uniform};

use crate::scene::Scene;

/// Most lamps at a time; the shader has the same number.
pub const MAX_LAMPS: usize = 4;
/// How strongly the rings colour the cloud. ESTIMATED: set by eye.
const GLORY: f32 = 0.55;
/// The camera belongs to a jet within this distance, metres.
const OWN_JET_M: f32 = 80.0;
/// From the pilot's eye to the middle of the jet, along it, metres.
const BEHIND_EYE_M: f32 = 4.0;

/// A glow inside or beside a cloud.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloudLamp {
    /// Its place, relative to the camera, metres.
    pub at_rel_m: Vec3,
    /// Distance at which about a third of its light is left, metres.
    pub radius_m: f32,
    /// Light on the cloud right beside it, linear, in the units of sunlight.
    pub color: [f32; 3],
}

/// A jet that throws its shadow on the clouds.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ShadingJet {
    at_rel_m: Vec3,
    ahead: Vec3,
    left: Vec3,
}

/// All of it in one frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CloudLight {
    /// The first [`MAX_LAMPS`] are drawn.
    pub lamps: Vec<CloudLamp>,
    glory: f32,
    jet: Option<ShadingJet>,
}

impl CloudLight {
    /// Lets the sun throw the shadow of the jet that the camera is on or
    /// beside, with its rings.
    pub fn add_glory(&mut self, scene: &Scene) {
        self.glory = GLORY * (1.0 - scene.palette.light.night);
        self.jet = match &scene.cockpit {
            Some(c) => {
                let ahead = c.rotation * Vec3::Z;
                Some(ShadingJet {
                    at_rel_m: -ahead * BEHIND_EYE_M,
                    ahead,
                    left: c.rotation * Vec3::X,
                })
            }
            None => scene
                .aircraft
                .iter()
                .filter(|a| a.position_rel_m.length() < OWN_JET_M)
                .min_by(|a, b| {
                    let far = |a: &Vec3| a.length_squared();
                    far(&a.position_rel_m).total_cmp(&far(&b.position_rel_m))
                })
                .map(|a| ShadingJet {
                    at_rel_m: a.position_rel_m,
                    ahead: a.rotation * Vec3::Z,
                    left: a.rotation * Vec3::X,
                }),
        };
    }
}

/// Uniform locations for `cloud_light.frag`.
#[derive(Debug)]
pub(crate) struct CloudLightUniforms {
    count: Uniform,
    lamps: [(Uniform, Uniform); MAX_LAMPS],
    glory: Uniform,
    jet_at: Uniform,
    jet_ahead: Uniform,
    jet_left: Uniform,
}

impl CloudLightUniforms {
    pub(crate) fn new(p: &Program) -> Self {
        Self {
            count: p.uniform("u_lamp_count"),
            lamps: std::array::from_fn(|i| {
                (
                    p.uniform(&format!("u_lamp_at[{i}]")),
                    p.uniform(&format!("u_lamp_color[{i}]")),
                )
            }),
            glory: p.uniform("u_glory"),
            jet_at: p.uniform("u_jet_at"),
            jet_ahead: p.uniform("u_jet_ahead"),
            jet_left: p.uniform("u_jet_left"),
        }
    }

    pub(crate) fn apply(&self, p: &Program, light: &CloudLight) {
        p.set_i32(&self.count, light.lamps.len().min(MAX_LAMPS) as i32);
        for ((at, color), lamp) in self.lamps.iter().zip(&light.lamps) {
            let place = lamp.at_rel_m.extend(1.0 / lamp.radius_m.max(1.0));
            p.set_vec4(at, place.to_array());
            p.set_vec3(color, lamp.color);
        }
        p.set_f32(&self.glory, light.glory);
        let Some(jet) = light.jet else {
            p.set_vec4(&self.jet_at, [0.0; 4]);
            return;
        };
        p.set_vec4(&self.jet_at, jet.at_rel_m.extend(1.0).to_array());
        p.set_vec3(&self.jet_ahead, jet.ahead.to_array());
        p.set_vec3(&self.jet_left, jet.left.to_array());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::TestScene;

    #[test]
    fn the_shader_has_room_for_as_many_lamps() {
        let shader = include_str!("../../../data/shaders/cloud_light.frag");
        assert!(shader.contains(&format!("const int MAX_LAMPS = {MAX_LAMPS};")));
    }

    #[test]
    fn the_shadow_is_that_of_the_jet_the_camera_belongs_to() {
        let jet = |scene: TestScene| {
            let mut light = CloudLight::default();
            light.add_glory(&scene.frame(0.0, 640, 360));
            light.jet
        };
        let inside = jet(TestScene::AircraftCockpit).expect("the pilot's own jet");
        assert!((inside.at_rel_m.length() - BEHIND_EYE_M).abs() < 1e-3);
        assert!(jet(TestScene::AircraftChase).is_some());
        assert!(jet(TestScene::Terrain).is_none());
    }
}
