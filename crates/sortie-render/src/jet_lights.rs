//! Navigation, anti-collision and landing lights of external aircraft: one
//! additive draw of soft camera-facing glows for all aircraft together.

use glam::{Mat4, Vec3};
use sortie_assets::ModelAsset;
use sortie_core::ramp::LandingLight;
use sortie_gl::{
    AttribKind, BlendMode, Buffer, BufferKind, BufferUsage, CullMode, DepthMode, Gl, GlError,
    Program, ProgramDesc, Uniform, VertexArray, VertexAttribute,
};

use crate::aircraft::{AircraftGpu, AircraftInstance, JetLamps};
use crate::camera::CameraBasis;
use crate::effects::{EFFECTS_FRAG, EFFECTS_VERT};
use crate::lamp::GEAR_DOWN;

const STRIDE: usize = 24;

/// Smallest half-size of a glow as an angle, so a far jet keeps a visible
/// point of light (about 1.5 pixels at 1080 lines and a 60 degree view).
const MIN_ANGLE_RAD: f32 = 0.0015;
/// Time between flashes of the anti-collision light, seconds.
const BEACON_PERIOD_S: f32 = 1.2;
/// Length of one flash, seconds.
const BEACON_FLASH_S: f32 = 0.14;
/// Between two flashes of a pattern of several.
const BEACON_GAP_S: f32 = 0.24;
/// Flashing position lights are on for half of this.
const FLASH_PERIOD_S: f32 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Port,
    Starboard,
    Tail,
    Beacon,
    Landing,
    /// Strip on the left or right side.
    Strip(f32),
    /// Floodlight on the outside of a fin.
    Fin(f32),
    Refuel,
    Identification,
}

/// Lamp positions in the aircraft frame, read from the model's empties.
#[derive(Debug, Clone, Default)]
pub struct JetLights {
    lamps: Vec<(Kind, Vec3)>,
}

/// What one lamp shows an observer: colour, brightness 0..1, radius in metres.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Glow {
    rgb: [f32; 3],
    level: f32,
    radius_m: f32,
}

impl JetLights {
    /// Reads the lamps `model` carries.
    pub fn from_model(model: &ModelAsset) -> Self {
        let lamps = [
            ("nav_light_L", Kind::Port),
            ("nav_light_R", Kind::Starboard),
            ("nav_light_tail", Kind::Tail),
            ("beacon", Kind::Beacon),
            ("landing_light", Kind::Landing),
        ]
        .into_iter()
        .filter_map(|(name, kind)| {
            let node = model.find_node(name)?;
            Some((kind, model.rest_world_matrix(node).w_axis.truncate()))
        })
        .collect::<Vec<_>>();
        Self {
            lamps: lamps.into_iter().chain(from_skin(model)).collect(),
        }
    }

    /// Where the landing light is, if the model has one.
    pub(crate) fn landing_lamp_m(&self) -> Option<Vec3> {
        let lamp = self.lamps.iter().find(|(k, _)| *k == Kind::Landing);
        lamp.map(|(_, at)| *at)
    }
}

/// Lamps that the models have no node for: their places come from the shape of
/// the jet (estimated).
fn from_skin(model: &ModelAsset) -> Vec<(Kind, Vec3)> {
    let eye = model.empties.eye_point_cockpit;
    let node = |name| {
        let at = model.rest_world_matrix(model.find_node(name)?).w_axis;
        Some(at.truncate())
    };
    let (Some(tip), Some(tail)) = (node("nav_light_L"), node("nav_light_tail")) else {
        return Vec::new();
    };
    let skin = Skin::of(model);
    let mut lamps = Vec::new();
    for side in [1.0, -1.0] {
        let far = |y: f32, z: f32| Vec3::new(side * 9.0, y, z);
        let nose = skin.first(far(eye.y - 0.75, eye.z + 0.5), Vec3::X * -side);
        // High enough to pass over wings and tailplanes.
        let fin = [1.2, 2.0, 2.8, 3.6]
            .into_iter()
            .find_map(|ahead| skin.first(far(eye.y + 0.9, tail.z + ahead), Vec3::X * -side));
        lamps.extend(nose.map(|at| (Kind::Strip(side), at)));
        lamps.extend(fin.map(|at| (Kind::Strip(side), at)));
        lamps.extend(fin.map(|at| (Kind::Fin(side), at)));
        let inboard = Vec3::new(side * tip.x * 0.96, tip.y + 0.04, tip.z);
        lamps.push((Kind::Strip(side), inboard));
    }
    let door = skin.first(Vec3::new(0.0, 9.0, eye.z - 3.2), Vec3::NEG_Y);
    lamps.extend(door.map(|at| (Kind::Refuel, at)));
    let id = skin.first(Vec3::new(9.0, eye.y - 0.6, eye.z + 1.2), Vec3::NEG_X);
    lamps.extend(id.map(|at| (Kind::Identification, at)));
    lamps
}

/// Every triangle of a model at rest.
struct Skin(Vec<[Vec3; 3]>);

impl Skin {
    fn of(model: &ModelAsset) -> Self {
        let mut all = Vec::with_capacity(model.total_triangles);
        for (i, node) in model.nodes.iter().enumerate() {
            let to_root = model.rest_world_matrix(i);
            for prim in &node.primitives {
                let at = |v: u32| {
                    let v = &prim.vertices[v as usize];
                    to_root.transform_point3(Vec3::from(v.position))
                };
                all.extend(prim.indices.as_chunks::<3>().0.iter().map(|t| t.map(at)));
            }
        }
        Self(all)
    }

    /// Where a ray first meets it.
    fn first(&self, from: Vec3, dir: Vec3) -> Option<Vec3> {
        let hits = self.0.iter().filter_map(|&[a, b, c]| {
            let (e1, e2) = (b - a, c - a);
            let p = dir.cross(e2);
            let det = e1.dot(p);
            if det.abs() < 1e-9 {
                return None;
            }
            let s = (from - a) / det;
            let u = s.dot(p);
            let q = s.cross(e1);
            let (v, t) = (dir.dot(q), e2.dot(q));
            (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 0.0).then_some(t)
        });
        hits.min_by(f32::total_cmp).map(|t| from + dir * t)
    }
}

/// `to_eye` is the unit direction from the lamp to the observer in the
/// aircraft frame (`+X` port, `+Y` up, `+Z` nose).
fn glow(
    kind: Kind,
    to_eye: Vec3,
    (gear_down, switch): (f32, LandingLight),
    lamps: &JetLamps,
    time_s: f32,
) -> Option<Glow> {
    let steady = !lamps.flashing || time_s.rem_euclid(FLASH_PERIOD_S) < 0.5 * FLASH_PERIOD_S;
    let position = if steady { lamps.position } else { 0.0 };
    let fade = |from: f32, to: f32, x: f32| ((x - from) / (to - from)).clamp(0.0, 1.0);
    // Wingtip lights cover dead ahead to 110 degrees on their own side, the
    // tail light the remaining 140 degrees aft; the edges are softened.
    let bearing = to_eye.x.atan2(to_eye.z).to_degrees();
    let side = |b: f32| fade(-8.0, 4.0, b) * (1.0 - fade(105.0, 120.0, b));
    let g = match kind {
        Kind::Port => Glow {
            rgb: [1.0, 0.10, 0.06],
            level: 0.85 * position * side(bearing),
            radius_m: 0.16,
        },
        Kind::Starboard => Glow {
            rgb: [0.08, 1.0, 0.42],
            level: 0.85 * position * side(-bearing),
            radius_m: 0.16,
        },
        Kind::Tail => Glow {
            rgb: [1.0, 0.96, 0.88],
            level: 0.75 * position * fade(100.0, 115.0, bearing.abs()),
            radius_m: 0.14,
        },
        Kind::Beacon => {
            let t = time_s.rem_euclid(BEACON_PERIOD_S);
            let nth = (t / BEACON_GAP_S).floor();
            let t = (t - nth * BEACON_GAP_S) / BEACON_FLASH_S;
            Glow {
                rgb: [1.0, 0.12, 0.08],
                level: if t < 1.0 && nth < f32::from(lamps.strobe) {
                    lamps.strobe_level * (t * std::f32::consts::PI).sin()
                } else {
                    0.0
                },
                radius_m: 0.38,
            }
        }
        Kind::Strip(side) => Glow {
            rgb: [0.62, 1.0, 0.40],
            level: 0.35 * lamps.formation * fade(-0.1, 0.3, side * to_eye.x),
            radius_m: 0.13,
        },
        Kind::Fin(side) => Glow {
            rgb: [1.0, 0.95, 0.85],
            level: 0.30 * lamps.tail * fade(0.0, 0.4, side * to_eye.x),
            radius_m: 0.9,
        },
        Kind::Refuel => Glow {
            rgb: [1.0, 0.97, 0.90],
            level: 0.45 * lamps.refuel * fade(0.0, 0.3, to_eye.y),
            radius_m: 0.30,
        },
        Kind::Identification => Glow {
            rgb: [1.0, 1.0, 0.96],
            level: 0.8 * lamps.identification * fade(0.0, 0.3, to_eye.x),
            radius_m: 0.18,
        },
        Kind::Landing => {
            // A forward beam aimed slightly down, with some stray light.
            let aim = to_eye.dot(Vec3::new(0.0, -0.07, 1.0).normalize());
            let beam = fade(0.82, 0.995, aim);
            Glow {
                rgb: [1.0, 0.97, 0.90],
                level: match switch {
                    _ if gear_down < GEAR_DOWN => 0.0,
                    LandingLight::Off => 0.0,
                    // Wider and weaker.
                    LandingLight::Taxi => 0.7 * fade(0.2, 0.9, aim),
                    LandingLight::Landing => 0.25 * fade(0.2, 0.8, aim) + 0.75 * beam,
                },
                radius_m: match switch {
                    LandingLight::Landing => 0.22 + 0.9 * beam * beam,
                    _ => 0.22 + 0.2 * beam,
                },
            }
        }
    };
    (g.level > 0.01).then_some(g)
}

/// Draws the lights of every aircraft in one call.
#[derive(Debug)]
pub struct JetLightPass {
    program: Program,
    u_view_proj: Uniform,
    vbo: Buffer,
    vao: VertexArray,
    verts: Vec<u8>,
    /// Lamps of other things, for one frame.
    pub(crate) others: Vec<OtherLamp>,
}

/// A lamp that is not on a jet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct OtherLamp {
    /// Camera-relative place, metres.
    pub at: Vec3,
    pub rgb: [f32; 3],
    /// Brightness 0..1.
    pub level: f32,
    pub radius_m: f32,
}

impl JetLightPass {
    /// Compiles the glow program and its streaming buffer.
    pub fn new(gl: &Gl) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label: "jet-lights",
            vertex: EFFECTS_VERT,
            fragment: EFFECTS_FRAG,
            attributes: &[(0, "a_position"), (1, "a_uv"), (2, "a_color")],
            fragment_output: "frag_color",
        })?;
        let vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Stream)?;
        let attr = |location, components, kind, offset| VertexAttribute {
            location,
            components,
            kind,
            offset,
        };
        let vao = gl.create_vertex_array(
            &vbo,
            None,
            STRIDE,
            &[
                attr(0, 3, AttribKind::F32, 0),
                attr(1, 2, AttribKind::F32, 12),
                attr(2, 4, AttribKind::U8Norm, 20),
            ],
        )?;
        Ok(Self {
            u_view_proj: program.uniform("u_view_proj"),
            program,
            vbo,
            vao,
            verts: Vec::new(),
            others: Vec::new(),
        })
    }

    /// Adds the glows. Call after the sky, which they must cover.
    /// `transmittance(distance_m)` is how much light the haze lets through.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        gl: &Gl,
        fleet: &[AircraftGpu],
        instances: &[AircraftInstance],
        camera: &CameraBasis,
        view_proj: Mat4,
        time_s: f32,
        transmittance: impl Fn(Vec3) -> f32,
    ) -> Result<(), GlError> {
        self.verts.clear();
        let (right, up) = (Vec3::from(camera.right), Vec3::from(camera.up));
        for (i, inst) in instances.iter().enumerate() {
            if inst.anim.lights_off {
                continue;
            }
            let Some(aircraft) = fleet.get(usize::from(inst.model)) else {
                continue;
            };
            // Aircraft do not flash in step.
            let time_s = time_s + i as f32 * 0.37;
            for &(kind, at) in &aircraft.lights.lamps {
                let at = aircraft.flexed(&inst.anim, at);
                let pos = inst.position_rel_m + inst.rotation * at;
                let dist = pos.length().max(0.1);
                let to_eye = inst.rotation.inverse() * (-pos / dist);
                let Some(g) = glow(
                    kind,
                    to_eye,
                    (inst.anim.gear_nose_deploy, inst.anim.landing_light),
                    &inst.anim.lamps,
                    time_s,
                ) else {
                    continue;
                };
                // Pulled towards the eye so its own lens does not cut it.
                let centre = pos * (1.0 - (0.10 / dist).min(0.5));
                let radius = g.radius_m.max(MIN_ANGLE_RAD * dist);
                let alpha = g.level * transmittance(pos);
                push_glow(
                    &mut self.verts,
                    centre,
                    right * radius,
                    up * radius,
                    g.rgb,
                    alpha,
                );
            }
        }
        for lamp in self.others.drain(..) {
            let dist = lamp.at.length().max(0.1);
            let radius = lamp.radius_m.max(MIN_ANGLE_RAD * dist);
            push_glow(
                &mut self.verts,
                lamp.at * (1.0 - (0.4 / dist).min(0.5)),
                right * radius,
                up * radius,
                lamp.rgb,
                lamp.level * transmittance(lamp.at),
            );
        }
        if self.verts.is_empty() {
            return Ok(());
        }
        self.vbo.upload(&self.verts)?;
        self.program.bind();
        self.program
            .set_mat4(&self.u_view_proj, &view_proj.to_cols_array());
        gl.set_depth(DepthMode::TestOnly);
        gl.set_cull(CullMode::None);
        gl.set_blend(BlendMode::Additive);
        gl.draw_triangles(&self.vao, 0, self.verts.len() / STRIDE)
    }
}

fn push_glow(buf: &mut Vec<u8>, centre: Vec3, x: Vec3, y: Vec3, rgb: [f32; 3], alpha: f32) {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    // A wide coloured halo, then a small white-hot core.
    let hot = rgb.map(|c| 0.45 + 0.55 * c);
    for (scale, colour, a) in [(1.0, rgb, alpha * 0.8), (0.35, hot, alpha)] {
        let colour = [byte(colour[0]), byte(colour[1]), byte(colour[2]), byte(a)];
        for (u, v) in [
            (-1.0, -1.0),
            (1.0, -1.0),
            (1.0, 1.0),
            (-1.0, -1.0),
            (1.0, 1.0),
            (-1.0, 1.0),
        ] {
            let p = centre + (x * u + y * v) * scale;
            for f in [p.x, p.y, p.z, u, v] {
                buf.extend_from_slice(&f.to_ne_bytes());
            }
            buf.extend_from_slice(&colour);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lit(kind: Kind, dir: [f32; 3], gear: f32, switch: LandingLight, t: f32) -> f32 {
        let dir = Vec3::from(dir).normalize();
        let g = glow(kind, dir, (gear, switch), &JetLamps::default(), t);
        g.map_or(0.0, |g| g.level)
    }

    #[test]
    fn the_switch_turns_the_landing_light_down_and_off() {
        let at = |dir, switch| lit(Kind::Landing, dir, 1.0, switch, 0.0);
        let (ahead, aside) = ([0.0, -0.07, 1.0], [0.7, 0.0, 1.0]);
        assert_eq!(at(ahead, LandingLight::Off), 0.0);
        assert!(at(ahead, LandingLight::Taxi) < at(ahead, LandingLight::Landing));
        assert!(at(aside, LandingLight::Taxi) > at(aside, LandingLight::Landing));
    }

    fn level(kind: Kind, dir: [f32; 3], gear: f32, t: f32) -> f32 {
        lit(kind, dir, gear, LandingLight::Landing, t)
    }

    #[test]
    fn every_jet_has_every_lamp_on_its_skin() {
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft");
        for jet in ["f16c", "f15c", "fa18c", "f22a", "f35a", "tejas", "xf15"] {
            let path = data.join(jet).join(format!("{jet}_high_lod0.glb"));
            let model = sortie_assets::load_glb(&path).expect("jet");
            let lamps = JetLights::from_model(&model).lamps;
            let count = |what: fn(&Kind) -> bool| lamps.iter().filter(|l| what(&l.0)).count();
            assert_eq!(count(|k| matches!(k, Kind::Strip(_))), 6, "{jet}");
            assert_eq!(count(|k| matches!(k, Kind::Fin(_))), 2, "{jet}");
            assert_eq!(count(|k| matches!(k, Kind::Refuel)), 1, "{jet}");
            assert_eq!(count(|k| matches!(k, Kind::Identification)), 1, "{jet}");
        }
    }

    #[test]
    fn each_lamp_obeys_its_own_switch() {
        let side = Vec3::new(1.0, 0.3, 0.2).normalize();
        let aloft = (0.0, LandingLight::Off);
        let seen = |kind, lamps: JetLamps, t| glow(kind, side, aloft, &lamps, t).is_some();
        let usual = JetLamps::default();
        for (kind, on) in [
            (
                Kind::Strip(1.0),
                JetLamps {
                    formation: 1.0,
                    ..usual
                },
            ),
            (Kind::Fin(1.0), JetLamps { tail: 1.0, ..usual }),
            (
                Kind::Refuel,
                JetLamps {
                    refuel: 1.0,
                    ..usual
                },
            ),
            (
                Kind::Identification,
                JetLamps {
                    identification: 1.0,
                    ..usual
                },
            ),
        ] {
            assert!(!seen(kind, usual, 0.0) && seen(kind, on, 0.0), "{kind:?}");
        }
        let flashing = JetLamps {
            flashing: true,
            ..usual
        };
        assert!(seen(Kind::Port, flashing, 0.2) && !seen(Kind::Port, flashing, 0.7));
        assert!(!seen(
            Kind::Port,
            JetLamps {
                position: 0.0,
                ..usual
            },
            0.0
        ));
        let flashes = |strobe| {
            let lamps = JetLamps { strobe, ..usual };
            let lit = |k: i32| seen(Kind::Beacon, lamps, k as f32 * 0.01);
            (0..120).filter(|&k| lit(k) && !lit(k - 1)).count()
        };
        assert_eq!([0, 1, 2, 3, 4].map(flashes), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn position_lights_cover_their_own_sectors() {
        let (port, starboard, aft) = ([1.0, 0.0, 0.5], [-1.0, 0.0, 0.5], [0.0, 0.0, -1.0]);
        assert!(level(Kind::Port, port, 0.0, 0.0) > 0.5);
        assert_eq!(level(Kind::Port, starboard, 0.0, 0.0), 0.0);
        assert!(level(Kind::Starboard, starboard, 0.0, 0.0) > 0.5);
        assert_eq!(level(Kind::Starboard, port, 0.0, 0.0), 0.0);
        assert!(level(Kind::Tail, aft, 0.0, 0.0) > 0.5);
        assert_eq!(level(Kind::Tail, [0.0, 0.0, 1.0], 0.0, 0.0), 0.0);
        assert_eq!(level(Kind::Port, aft, 0.0, 0.0), 0.0);
    }

    #[test]
    fn landing_light_needs_the_gear_down() {
        let ahead = [0.0, -0.07, 1.0];
        assert_eq!(level(Kind::Landing, ahead, 0.5, 0.0), 0.0);
        assert!(level(Kind::Landing, ahead, 1.0, 0.0) > 0.95);
        assert_eq!(level(Kind::Landing, [0.0, 0.0, -1.0], 1.0, 0.0), 0.0);
    }

    #[test]
    fn beacon_flashes_briefly_once_a_period() {
        let lit = (0..1200)
            .filter(|ms| level(Kind::Beacon, [0.0, 1.0, 0.0], 0.0, *ms as f32 * 1e-3) > 0.01)
            .count();
        assert!((100..160).contains(&lit), "lit for {lit} ms of 1200");
    }
}
