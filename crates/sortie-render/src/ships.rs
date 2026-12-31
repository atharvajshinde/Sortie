//! Ships on the sea: hulls in four levels of detail, one batch of wakes,
//! shadow and mirror image on the water near the camera, and lamps after dark.

use std::path::Path;

use glam::{DVec3, Mat3, Mat4, Vec3};
use sortie_assets::{SHIP_LEVELS, load_ships};
use sortie_core::ships::{Ship, ShipBox, ShipKind, ShipPose};
use sortie_gl::{
    AttribKind, BlendMode, Buffer, BufferKind, BufferUsage, CullMode, DepthMode, Gl, GlError,
    Program, ProgramDesc, Uniform, VertexArray, VertexAttribute,
};

use crate::atmosphere::{AtmosphereUniforms, QualityTier};
use crate::color::Rgba8;
use crate::effects::BillboardParticle;
use crate::jet_lights::OtherLamp;
use crate::mesh::{ATTRIBUTE_BINDINGS, GpuMesh, MeshData, Vertex};
use crate::renderer::NOWHERE;
use crate::scene::Scene;
use crate::sea::{Sea, WAVES_UNIT};
use crate::shaders;

/// The ships of a frame.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ShipScene {
    /// All of them, wherever they are.
    pub ships: Vec<Ship>,
    /// The clock by which they sail, seconds.
    pub time_s: f64,
}

/// Why the ships could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum ShipError {
    /// The models are missing or broken.
    #[error(transparent)]
    Asset(#[from] sortie_assets::AssetError),
    /// The graphics chip refused them.
    #[error(transparent)]
    Gl(#[from] GlError),
}

/// Solid boxes the shaders have room for.
const SOLIDS: usize = 8;
/// Shorter on the screen than this many heights of the picture, a ship is
/// not drawn (about one pixel of 1080).
const SMALLEST: f32 = 0.0009;
/// Wakes smaller than this are not drawn either.
const SMALLEST_WAKE: f32 = 0.004;
/// As far as the shadow and the mirror image reach, in lengths of the ship.
const WATER_LENGTHS: f32 = 14.0;
/// Bytes of one vertex of a wake: place, place on the strip, ship.
const WAKE_STRIDE: usize = 44;
/// Seconds of a wake that can be seen.
const WAKE_S: f64 = 240.0;
/// Seconds after which its feathers have died down.
const FEATHERS_S: f64 = 50.0;

/// What a kind of ship looks like, beside its model.
struct Look {
    node: &'static str,
    /// Mean colour, linear, for the mirror image.
    mean: [f32; 3],
    wear: f32,
    /// How far round a fire everything is black, metres.
    soot_m: f32,
    lamps: &'static [Lamp],
}

/// Where a lamp shines to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sector {
    /// Port side, from dead ahead to 22.5 degrees behind the beam.
    Port,
    Starboard,
    /// The rest.
    Stern,
    /// Both sides together.
    Masthead,
    /// Light to work by, seen from everywhere.
    Work,
}

#[derive(Debug, Clone, Copy)]
struct Lamp(Sector, [f32; 3]);

const CARGO: Look = Look {
    node: "cargo",
    mean: [0.10, 0.075, 0.07],
    wear: 0.75,
    soot_m: 24.0,
    lamps: &[
        Lamp(Sector::Masthead, [0.0, 17.2, 57.0]),
        Lamp(Sector::Masthead, [0.0, 29.0, -49.6]),
        Lamp(Sector::Port, [10.5, 21.6, -45.6]),
        Lamp(Sector::Starboard, [-10.5, 21.6, -45.6]),
        Lamp(Sector::Stern, [0.0, 9.5, -65.3]),
        Lamp(Sector::Work, [7.5, 18.6, -45.6]),
        Lamp(Sector::Work, [-7.5, 18.6, -45.6]),
    ],
};

const FISHING: Look = Look {
    node: "fishing",
    mean: [0.20, 0.22, 0.24],
    wear: 0.55,
    soot_m: 6.0,
    lamps: &[
        Lamp(Sector::Masthead, [0.0, 8.7, -0.2]),
        Lamp(Sector::Port, [1.6, 4.8, 2.0]),
        Lamp(Sector::Starboard, [-1.6, 4.8, 2.0]),
        Lamp(Sector::Stern, [0.0, 4.6, -6.8]),
        Lamp(Sector::Work, [0.0, 4.75, -1.3]),
    ],
};

const WARSHIP: Look = Look {
    node: "warship",
    mean: [0.16, 0.18, 0.19],
    wear: 0.22,
    soot_m: 20.0,
    lamps: &[
        Lamp(Sector::Masthead, [0.0, 15.5, 27.0]),
        Lamp(Sector::Masthead, [0.0, 28.1, 16.3]),
        Lamp(Sector::Port, [5.7, 13.2, 24.0]),
        Lamp(Sector::Starboard, [-5.7, 13.2, 24.0]),
        Lamp(Sector::Stern, [0.0, 6.4, -61.6]),
    ],
};

fn look(kind: ShipKind) -> &'static Look {
    match kind {
        ShipKind::Cargo => &CARGO,
        ShipKind::Fishing => &FISHING,
        ShipKind::Warship => &WARSHIP,
    }
}

/// Uniforms for `ship_solids.frag`.
#[derive(Debug)]
struct Solids {
    from: Uniform,
    to: Uniform,
    count: Uniform,
}

impl Solids {
    fn new(p: &Program) -> Self {
        Self {
            from: p.uniform("u_from"),
            to: p.uniform("u_to"),
            count: p.uniform("u_solids"),
        }
    }

    /// The boxes of `kind` that `cast` says cast a shadow.
    fn apply(&self, p: &Program, kind: ShipKind, cast: impl Fn(&ShipBox) -> bool) {
        let boxes: Vec<_> = kind.boxes().iter().filter(|b| cast(b)).collect();
        let (mut from, mut to) = ([[0.0; 4]; SOLIDS], [[0.0; 4]; SOLIDS]);
        for (k, b) in boxes.iter().take(SOLIDS).enumerate() {
            let v = |c: [f64; 3]| DVec3::from(c).as_vec3().extend(0.0).to_array();
            (from[k], to[k]) = (v(b.from_m), v(b.to_m));
            // The stem leans forward and the box does not: end it where the
            // stem meets the water.
            to[k][2] = to[k][2].min(0.92 * kind.half_length_m() as f32);
        }
        p.set_i32(&self.count, boxes.len().min(SOLIDS) as i32);
        if !boxes.is_empty() {
            p.set_vec4_array(&self.from, &from);
            p.set_vec4_array(&self.to, &to);
        }
    }
}

#[derive(Debug)]
struct HullProgram {
    program: Program,
    atmo: AtmosphereUniforms,
    solids: Solids,
    model: Uniform,
    normal_matrix: Uniform,
    view_proj: Uniform,
    water_y: Uniform,
    burnt: Uniform,
    state: Uniform,
    sun_on_ship: Uniform,
}

#[derive(Debug)]
struct WakeProgram {
    program: Program,
    atmo: AtmosphereUniforms,
    view_proj: Uniform,
    waves: Uniform,
    sea: Uniform,
    vbo: Buffer,
    vao: VertexArray,
    bytes: Vec<u8>,
}

#[derive(Debug)]
struct WaterProgram {
    program: Program,
    atmo: AtmosphereUniforms,
    solids: Solids,
    view_proj: Uniform,
    waves: Uniform,
    sea: Uniform,
    to_ship: Uniform,
    look: Uniform,
    vbo: Buffer,
    vao: VertexArray,
}

/// Draws ships.
#[derive(Debug)]
pub struct ShipPass {
    tier: QualityTier,
    /// By kind, then from near to far.
    models: Vec<[GpuMesh; SHIP_LEVELS]>,
    hull: HullProgram,
    wake: WakeProgram,
    water: WaterProgram,
    /// Whether the driver has finished the programs; see [`NOWHERE`].
    warm: bool,
}

/// A ship in the picture.
struct Seen<'a> {
    ship: &'a Ship,
    number: usize,
    pose: ShipPose,
    /// Camera-relative place of its middle on the waterline.
    rel: Vec3,
    dist_m: f32,
    /// Its length as a share of the height of the picture.
    size: f32,
}

impl ShipPass {
    /// Compiles the programs and loads the models.
    pub fn load(gl: &Gl, data: &Path, tier: QualityTier) -> Result<Self, ShipError> {
        let names = ShipKind::ALL.map(|k| look(k).node);
        let models = load_ships(&data.join("ships/ships.glb"), &names)?;
        let mut on_gpu = Vec::new();
        for levels in models {
            let mut meshes = Vec::new();
            for m in levels {
                let places = m.positions.iter().zip(&m.normals).zip(&m.colors);
                let vertices = places.map(|((p, n), c)| Vertex {
                    color: *c,
                    ..Vertex::new(*p, *n, [0.0; 3], 0.0)
                });
                let data = MeshData {
                    vertices: vertices.collect(),
                    indices: m.indices,
                };
                meshes.push(GpuMesh::upload(gl, &data)?);
            }
            on_gpu.extend(<[GpuMesh; SHIP_LEVELS]>::try_from(meshes));
        }
        Ok(Self {
            tier,
            models: on_gpu,
            hull: HullProgram::new(gl, tier)?,
            wake: WakeProgram::new(gl)?,
            water: WaterProgram::new(gl)?,
            warm: false,
        })
    }

    /// The tier it was made for.
    pub fn tier(&self) -> QualityTier {
        self.tier
    }

    /// Draws the water the ships disturb, then the ships. Call after the
    /// ground and before the sky.
    pub(crate) fn draw(
        &mut self,
        gl: &Gl,
        scene: &Scene,
        view_proj: Mat4,
        sea: &Sea,
    ) -> Result<(), GlError> {
        self.warm_up(gl, scene, sea)?;
        let seen = in_sight(scene);
        let strips = self.wake.fill(scene);
        if seen.is_empty() && !strips {
            return Ok(());
        }
        sea.bind()?;
        let eye = [
            scene.camera_pos_m.x as f32,
            scene.camera_pos_m.z as f32,
            scene.time_s,
            0.0,
        ];
        gl.set_depth(DepthMode::TestOnly);
        gl.set_cull(CullMode::None);
        gl.set_blend(BlendMode::Alpha);
        for s in &seen {
            self.water.draw(gl, scene, view_proj, eye, s)?;
        }
        if strips {
            self.wake.draw(gl, scene, view_proj, eye)?;
        }
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);
        gl.set_cull(CullMode::Back);
        for s in &seen {
            let k = ShipKind::ALL.iter().position(|k| *k == s.ship.kind);
            let Some(levels) = k.and_then(|k| self.models.get(k)) else {
                continue;
            };
            self.hull.apply(scene, view_proj, s, self.tier);
            levels[level(s.size, self.tier)].draw(gl)?;
        }
        Ok(())
    }

    /// Draws one ship outside the picture, the first time.
    fn warm_up(&mut self, gl: &Gl, scene: &Scene, sea: &Sea) -> Result<(), GlError> {
        let Some(ship) = scene.ships.ships.first().filter(|_| !self.warm) else {
            return Ok(());
        };
        self.warm = true;
        let s = Seen {
            ship,
            number: 0,
            pose: ship.pose(scene.ships.time_s),
            rel: Vec3::ZERO,
            dist_m: 0.0,
            size: 1.0,
        };
        sea.bind()?;
        gl.set_depth(DepthMode::TestOnly);
        gl.set_cull(CullMode::None);
        gl.set_blend(BlendMode::Alpha);
        self.water.draw(gl, scene, NOWHERE, [0.0; 4], &s)?;
        self.wake.bytes.clear();
        self.wake.bytes.resize(3 * WAKE_STRIDE, 0);
        self.wake.draw(gl, scene, NOWHERE, [0.0; 4])?;
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);
        gl.set_cull(CullMode::Back);
        self.hull.apply(scene, NOWHERE, &s, self.tier);
        if let Some(levels) = self.models.first() {
            levels[SHIP_LEVELS - 1].draw(gl)?;
        }
        Ok(())
    }

    /// The lamps of all ships in the picture, for the pass that draws lamps.
    pub(crate) fn lamps(&self, scene: &Scene, out: &mut Vec<OtherLamp>) {
        for s in in_sight(scene) {
            let lit = lights(scene, s.ship);
            if lit <= 0.0 {
                continue;
            }
            let turn = s.pose.rotation.as_quat();
            let small = if s.ship.kind == ShipKind::Fishing {
                0.45
            } else {
                1.0
            };
            for Lamp(sector, at) in look(s.ship.kind).lamps {
                let at = s.rel + turn * Vec3::from(*at);
                // One under water is out.
                if at.y + scene.camera_pos_m.y as f32 <= 0.0 {
                    continue;
                }
                let to_eye = turn.inverse() * -at.normalize_or_zero();
                let (rgb, level, radius_m) = shine(*sector, to_eye);
                if level * lit > 0.01 {
                    out.push(OtherLamp {
                        at,
                        rgb,
                        level: level * lit,
                        radius_m: radius_m * small,
                    });
                }
            }
        }
    }
}

/// Adds the smoke and flames of burning ships and the white water where one
/// goes down. All of it follows from the clock, so it needs no memory.
pub(crate) fn add_smoke(scene: &mut Scene) {
    /// Farther away no smoke is drawn, metres.
    const SEEN_M: f64 = 60_000.0;
    let mut out = Vec::new();
    let now_s = scene.ships.time_s;
    // White water is only as bright as the light on it.
    let day = 0.12 + 0.88 * (scene.view.sun_dir[1] / 0.35).clamp(0.0, 1.0).sqrt();
    for (number, ship) in scene.ships.ships.iter().enumerate() {
        let at = ship.pose(now_s).pos_m;
        if at.distance(scene.camera_pos_m) > SEEN_M {
            continue;
        }
        smoke(ship, number, now_s, scene.camera_pos_m, &mut out);
        let from = out.len();
        foam(ship, number, now_s, scene.camera_pos_m, &mut out);
        spray(ship, number, now_s, scene.camera_pos_m, &mut out);
        for white in &mut out[from..] {
            for c in &mut white.color.0[..3] {
                *c = (f32::from(*c) * day) as u8;
            }
        }
    }
    scene.effects.particles.splice(0..0, out);
}

/// An even number from 0 to 1 for the `n`th puff.
fn chance(n: f64, salt: f64) -> f64 {
    ((n * 12.9898 + salt * 78.233).sin() * 43_758.547).rem_euclid(1.0)
}

fn smoke(ship: &Ship, number: usize, now_s: f64, eye: DVec3, out: &mut Vec<BillboardParticle>) {
    let Some(place) = ship.harm.fire_m else {
        return;
    };
    let place = DVec3::from(place.map(f64::from));
    // A small boat burns with less.
    let big = (ship.kind.half_length_m() / 62.0).powf(0.6).min(1.0);
    let fierce = if ship.is_sinking() { 1.0 } else { 0.62 };
    let salt = number as f64;
    let source = |t: f64| {
        let p = ship.pose(t).world(place);
        (t >= ship.harm.fire_s && p.y > 0.5).then_some(p)
    };
    const LIFE_S: f64 = 46.0;
    const EVERY_S: f64 = 0.6;
    let newest = (now_s / EVERY_S).floor();
    // From old to young, so that the thick part lies over the thin.
    for k in (0..(LIFE_S / EVERY_S) as i32).rev() {
        let n = newest - f64::from(k);
        let born_s = n * EVERY_S;
        let age = now_s - born_s;
        let Some(from) = source(born_s) else {
            continue;
        };
        let (a, b, c) = (
            chance(n, salt),
            chance(n, salt + 0.3),
            chance(n, salt + 0.7),
        );
        let rise = big * fierce * (74.0 * (1.0 - (-age / 15.0).exp()) + 0.7 * age);
        let drift = DVec3::new(5.4, 0.0, 2.6) * age * (1.0 - 0.5 * (-age / 8.0).exp());
        let spread = (0.10 * rise + 1.2 * big) * 1.6;
        let puff = DVec3::new((a - 0.5) * spread, rise, (b - 0.5) * spread);
        let radius = big * fierce * (4.2 + 1.15 * age.powf(0.9)) * (0.85 + 0.4 * c);
        let old = (age / LIFE_S).clamp(0.0, 1.0);
        let alpha = (age / 0.6).min(1.0) * (1.0 - old).powf(1.3) * (0.66 - 0.30 * old);
        let grey = 26.0 + 46.0 * old;
        out.push(BillboardParticle {
            pos_rel_m: (from + drift + puff - eye).as_vec3(),
            radius_m: radius as f32,
            color: Rgba8([
                grey as u8,
                (grey * 0.97) as u8,
                grey as u8,
                (alpha * 255.0) as u8,
            ]),
            additive: false,
        });
    }
    let Some(from) = source(now_s) else {
        return;
    };
    for k in 0..7 {
        let every = 0.62 + 0.05 * f64::from(k);
        let turn = now_s / every + chance(f64::from(k), salt);
        let (n, share) = (turn.floor() + 31.0 * f64::from(k), turn.fract());
        let (a, b, c) = (chance(n, 0.1), chance(n, 0.5), chance(n, 0.9));
        let wide = big * fierce * 7.0;
        let at = from
            + DVec3::new(
                (a - 0.5) * wide,
                big * fierce * (0.6 + (5.0 + 5.0 * c) * share),
                (b - 0.5) * wide,
            );
        let radius = big * fierce * (3.4 - 1.9 * share) * (0.8 + 0.5 * c);
        let alpha = (std::f64::consts::PI * share).sin() * 0.85;
        out.push(BillboardParticle {
            pos_rel_m: (at - eye).as_vec3(),
            radius_m: radius as f32,
            color: Rgba8([255, (96.0 + 70.0 * c) as u8, 26, (alpha * 255.0) as u8]),
            additive: true,
        });
    }
}

/// Air that comes out of the hull while the ship goes under.
fn foam(ship: &Ship, number: usize, now_s: f64, eye: DVec3, out: &mut Vec<BillboardParticle>) {
    let Some(sinking) = ship.harm.sinking else {
        return;
    };
    let share = (now_s - sinking.at_s) / ship.kind.sink_s();
    if !(0.45..1.25).contains(&share) {
        return;
    }
    let strength = ((share - 0.45) / 0.3).min(1.0) * ((1.25 - share) / 0.25).min(1.0);
    let half = ship.kind.half_length_m();
    let pose = ship.pose(now_s);
    let bow = pose.rotation * DVec3::Z;
    for k in 0..32 {
        let k_ = f64::from(k);
        let every = 1.7 + 0.11 * k_;
        let turn = now_s / every + k_ * 0.37;
        let (n, age) = (turn.floor() + 97.0 * k_, turn.fract());
        let (a, b, c) = (chance(n, number as f64), chance(n, 0.4), chance(n, 0.8));
        // The after part goes first.
        let along = half * (-0.95 + (0.5 + 0.9 * share) * a);
        let aside = 0.16 * half * (b - 0.5) * 2.0;
        let at = DVec3::new(
            pose.pos_m.x + bow.x * along - bow.z * aside,
            0.03 * half * age * c,
            pose.pos_m.z + bow.z * along + bow.x * aside,
        );
        let alpha = strength * (std::f64::consts::PI * age).sin() * 0.34;
        out.push(BillboardParticle {
            pos_rel_m: (at - eye).as_vec3(),
            radius_m: (half * (0.022 + 0.04 * age)) as f32,
            color: Rgba8([222, 228, 230, (alpha * 255.0) as u8]),
            additive: false,
        });
    }
}

/// The bow wave where it breaks: low white puffs along both sides of the stem.
/// The foam on the water itself is in `ship_wake.frag`.
fn spray(ship: &Ship, number: usize, now_s: f64, eye: DVec3, out: &mut Vec<BillboardParticle>) {
    /// Farther away the foam on the water is enough, in lengths of the ship.
    const SEEN_LENGTHS: f64 = 9.0;
    let half = ship.kind.half_length_m();
    let pose = ship.pose(now_s);
    let far = pose.pos_m.distance(eye) / (2.0 * half * SEEN_LENGTHS);
    let speed = ship.speed_at(now_s);
    if far > 1.0 || speed < 2.0 || ship.is_sinking() {
        return;
    }
    let big = 0.045 * speed * speed.min(half) / 9.81 + 0.10;
    let (bow, port) = (pose.rotation * DVec3::Z, pose.rotation * DVec3::X);
    for k in 0..28 {
        let k_ = f64::from(k);
        let turn = now_s / (1.1 + 0.03 * k_) + k_ * 0.37;
        let (n, age) = (turn.floor() + 97.0 * k_, turn.fract());
        let (a, b) = (chance(n, number as f64 + 0.2), chance(n, 0.6));
        let side = if k % 2 == 0 { 1.0 } else { -1.0 };
        // From the stem at the waterline aft along the plates and outward.
        let aft = half * (0.09 + 0.26 * (0.6 * a + 0.4 * age));
        let share = (aft / half - 0.09) / 0.75;
        let aside = ship.kind.half_beam_m() * (1.0 - (1.0 - share).powf(1.9)) + big * (0.3 + age);
        let at = pose.pos_m + bow * (half - aft) + port * (side * aside);
        let alpha = (std::f64::consts::PI * age).sin() * (0.30 - 0.14 * a) * (1.0 - far * far);
        out.push(BillboardParticle {
            pos_rel_m: (DVec3::new(at.x, big * (0.1 + 0.7 * b * age), at.z) - eye).as_vec3(),
            radius_m: (big * (1.3 + 1.3 * age)) as f32,
            color: Rgba8([226, 232, 234, (alpha * 255.0) as u8]),
            additive: false,
        });
    }
}

/// Colour, strength and size of a lamp seen from the direction `to_eye` in
/// the ship's axes. The arcs are those of the rules of the road at sea.
fn shine(sector: Sector, to_eye: Vec3) -> ([f32; 3], f32, f32) {
    const WHITE: [f32; 3] = [1.0, 0.95, 0.84];
    let fade = |from: f32, to: f32, x: f32| ((x - from) / (to - from)).clamp(0.0, 1.0);
    let bearing = to_eye.x.atan2(to_eye.z).to_degrees();
    let side = |b: f32| fade(-3.0, 1.0, b) * (1.0 - fade(110.0, 116.0, b));
    match sector {
        Sector::Port => ([1.0, 0.10, 0.06], 0.8 * side(bearing), 0.35),
        Sector::Starboard => ([0.08, 1.0, 0.42], 0.8 * side(-bearing), 0.35),
        Sector::Stern => (WHITE, 0.75 * fade(110.0, 116.0, bearing.abs()), 0.35),
        Sector::Masthead => (WHITE, 0.95 * (1.0 - fade(110.0, 116.0, bearing.abs())), 0.4),
        Sector::Work => ([1.0, 0.74, 0.42], 0.65, 0.75),
    }
}

/// How brightly the lights of a ship burn: they come on as the sun gets low,
/// and go out when the engine room is under water.
fn lights(scene: &Scene, ship: &Ship) -> f32 {
    let sun_deg = scene.view.sun_dir[1].clamp(-1.0, 1.0).asin().to_degrees();
    let dark = ((7.0 - sun_deg) / 4.0).clamp(0.0, 1.0);
    let time_s = scene.ships.time_s;
    match ship.harm.sinking {
        Some(s) if time_s > s.at_s => {
            let left = (1.0 - (time_s - s.at_s) / 25.0).clamp(0.0, 1.0) as f32;
            // The generators stutter.
            let on = (time_s * 7.0).sin() + (time_s * 3.1).sin() > -0.4;
            if on { dark * left } else { 0.0 }
        }
        _ => dark,
    }
}

/// The ships in the picture that are larger than a pixel.
fn in_sight(scene: &Scene) -> Vec<Seen<'_>> {
    let view = &scene.view;
    let tan_y = (0.5 * view.vertical_fov_rad).tan();
    let forward = Vec3::from(view.camera.forward);
    let list = &scene.ships;
    let ships = list.ships.iter().enumerate();
    ships
        .filter(|(_, s)| !s.is_gone(list.time_s))
        .filter_map(|(number, ship)| {
            let pose = ship.pose(list.time_s);
            let rel = (pose.pos_m - scene.camera_pos_m).as_vec3();
            let dist_m = rel.length().max(1.0);
            let half = ship.kind.half_length_m() as f32;
            let size = half / (dist_m * tan_y);
            // Outside the cone round the picture.
            let corner = tan_y * (1.0 + view.aspect * view.aspect).sqrt();
            let ahead = rel.dot(forward);
            let aside = (dist_m * dist_m - ahead * ahead).max(0.0).sqrt();
            let round = 1.3 * half + 3.0;
            let out = aside > (ahead.max(0.0) * corner) + round * (1.0 + corner * corner).sqrt()
                || ahead < -round;
            (!out && size > SMALLEST).then_some(Seen {
                ship,
                number,
                pose,
                rel,
                dist_m,
                size,
            })
        })
        .collect()
}

/// Level of detail for a ship that is `size` heights of the picture long.
fn level(size: f32, tier: QualityTier) -> usize {
    let (steps, first) = match tier {
        QualityTier::High => ([0.45, 0.11, 0.030], 0),
        QualityTier::Medium => ([0.70, 0.15, 0.040], 0),
        QualityTier::Potato => ([9.0, 0.30, 0.070], 1),
    };
    steps.iter().filter(|s| size < **s).count().max(first)
}

impl HullProgram {
    fn new(gl: &Gl, tier: QualityTier) -> Result<Self, GlError> {
        let mut fragment = String::new();
        if tier != QualityTier::Potato {
            fragment += "#define DETAIL 1\n";
        }
        fragment += shaders::SHIP_FRAG;
        let program = gl.create_program(&ProgramDesc {
            label: "ship",
            vertex: shaders::SHIP_VERT,
            fragment: &fragment,
            attributes: ATTRIBUTE_BINDINGS,
            fragment_output: "frag_color",
        })?;
        Ok(Self {
            atmo: AtmosphereUniforms::new(&program),
            solids: Solids::new(&program),
            model: program.uniform("u_model"),
            normal_matrix: program.uniform("u_normal_matrix"),
            view_proj: program.uniform("u_view_proj"),
            water_y: program.uniform("u_water_y"),
            burnt: program.uniform("u_burnt"),
            state: program.uniform("u_state"),
            sun_on_ship: program.uniform("u_sun_on_ship"),
            program,
        })
    }

    fn apply(&self, scene: &Scene, view_proj: Mat4, s: &Seen<'_>, tier: QualityTier) {
        let p = &self.program;
        p.bind();
        p.set_mat4(&self.view_proj, &view_proj.to_cols_array());
        self.atmo.apply(p, &scene.view, &scene.palette, [0.0; 3]);
        let turn = s.pose.rotation.as_quat();
        let model = Mat4::from_rotation_translation(turn, s.rel);
        p.set_mat4(&self.model, &model.to_cols_array());
        p.set_mat3(&self.normal_matrix, &Mat3::from_quat(turn).to_cols_array());
        p.set_f32(&self.water_y, -(scene.camera_pos_m.y as f32));
        let look = look(s.ship.kind);
        let burnt = s.ship.harm.fire_m.map_or([0.0; 4], |[x, y, z]| {
            let spread = 1.0 + 0.8 * s.ship.sunk_share(scene.ships.time_s) as f32;
            [x, y, z, look.soot_m * spread]
        });
        p.set_vec4(&self.burnt, burnt);
        let lit = lights(scene, s.ship);
        p.set_vec3(&self.state, [lit, look.wear, s.number as f32]);
        let sun = turn.inverse() * Vec3::from(scene.view.sun_dir);
        p.set_vec3(&self.sun_on_ship, sun.to_array());
        let near = tier != QualityTier::Potato && s.size > 0.03;
        // The hull is round where its boxes have corners, which would shade it.
        self.solids
            .apply(p, s.ship.kind, |b| near && b.from_m[1] >= 0.0);
    }
}

impl WaterProgram {
    fn new(gl: &Gl) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label: "ship-water",
            vertex: shaders::SHIP_WATER_VERT,
            fragment: shaders::SHIP_WATER_FRAG,
            attributes: &[(0, "a_position")],
            fragment_output: "frag_color",
        })?;
        let vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Stream)?;
        let place = VertexAttribute {
            location: 0,
            components: 3,
            kind: AttribKind::F32,
            offset: 0,
        };
        let vao = gl.create_vertex_array(&vbo, None, 12, &[place])?;
        Ok(Self {
            atmo: AtmosphereUniforms::new(&program),
            solids: Solids::new(&program),
            view_proj: program.uniform("u_view_proj"),
            waves: program.uniform("u_waves"),
            sea: program.uniform("u_sea"),
            to_ship: program.uniform("u_to_ship"),
            look: program.uniform("u_look"),
            program,
            vbo,
            vao,
        })
    }

    fn draw(
        &mut self,
        gl: &Gl,
        scene: &Scene,
        view_proj: Mat4,
        sea: [f32; 4],
        s: &Seen<'_>,
    ) -> Result<(), GlError> {
        let long = 2.0 * s.ship.kind.half_length_m() as f32;
        let reach = long * WATER_LENGTHS;
        if s.dist_m > reach {
            return Ok(());
        }
        // Wide enough for the shadow of a low sun and for the mirror image,
        // which lies between the ship and the eye.
        let half = 0.5 * long + 90.0_f32.min(1.1 * long);
        let y = -(scene.camera_pos_m.y as f32);
        let corner = |x: f32, z: f32| Vec3::new(s.rel.x + x * half, y, s.rel.z + z * half);
        let (a, b, c, d) = (
            corner(-1.0, -1.0),
            corner(1.0, -1.0),
            corner(1.0, 1.0),
            corner(-1.0, 1.0),
        );
        let bytes: Vec<u8> = [a, b, c, a, c, d]
            .iter()
            .flat_map(|p| p.to_array())
            .flat_map(f32::to_ne_bytes)
            .collect();
        self.vbo.upload(&bytes)?;
        let p = &self.program;
        p.bind();
        p.set_mat4(&self.view_proj, &view_proj.to_cols_array());
        self.atmo.apply(p, &scene.view, &scene.palette, [0.0; 3]);
        p.set_i32(&self.waves, WAVES_UNIT as i32);
        p.set_vec4(&self.sea, sea);
        let model = Mat4::from_rotation_translation(s.pose.rotation.as_quat(), s.rel);
        p.set_mat4(&self.to_ship, &model.inverse().to_cols_array());
        let [r, g, b] = look(s.ship.kind).mean;
        p.set_vec4(&self.look, [r, g, b, reach]);
        self.solids.apply(p, s.ship.kind, |_| true);
        gl.draw_triangles(&self.vao, 0, 6)
    }
}

/// One cross-section of a wake.
struct Rib {
    at: DVec3,
    /// To port, unit length.
    port: DVec3,
    half_m: f64,
    aft_m: f64,
    age_s: f64,
    fade: f64,
}

/// The cross-sections of the wake of `ship` from before its bow.
fn ribs(ship: &Ship, time_s: f64) -> Vec<Rib> {
    let half_length = ship.kind.half_length_m();
    let beam = ship.kind.half_beam_m();
    let v = ship.speed_at(0.0);
    let long = 2.0 * half_length;
    // Close together where the bow wave bends, then farther and farther.
    const RIBS: i32 = 44;
    let end = half_length + 0.999 * v * WAKE_S;
    let moving = ship.speed_at(time_s) / v.max(0.01);
    let mut out = Vec::new();
    for k in 0..=RIBS {
        let share = f64::from(k) / f64::from(RIBS);
        let aft_m = -0.04 * long + (end + 0.04 * long) * share.powf(2.2);
        let behind_m = aft_m - half_length;
        let (at, heading, passed_s) = ship.track(time_s, behind_m);
        // Beside the ship the foam belongs to its present speed.
        let age_s = if behind_m < half_length {
            0.0
        } else {
            passed_s
        };
        if age_s > WAKE_S {
            break;
        }
        let feathers = 1.0 - ((age_s - 0.6 * FEATHERS_S) / (0.4 * FEATHERS_S)).clamp(0.0, 1.0);
        let lane = 1.6 * beam + 0.02 * aft_m.max(0.0);
        let spread = 2.0 * beam + 0.52 * aft_m.max(0.0);
        let old = 1.0 - ((age_s - 0.6 * WAKE_S) / (0.4 * WAKE_S)).clamp(0.0, 1.0);
        let alongside = 1.0 - ((behind_m - half_length) / long).clamp(0.0, 1.0);
        out.push(Rib {
            at: DVec3::new(at.x, 0.0, at.y),
            port: DVec3::new(-heading.cos(), 0.0, -heading.sin()),
            half_m: lane + (spread - lane).max(0.0) * feathers,
            aft_m,
            age_s,
            fade: old * (1.0 - alongside * (1.0 - moving)),
        });
    }
    out
}

impl WakeProgram {
    fn new(gl: &Gl) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label: "ship-wake",
            vertex: shaders::SHIP_WAKE_VERT,
            fragment: shaders::SHIP_WAKE_FRAG,
            attributes: &[(0, "a_position"), (1, "a_place"), (2, "a_ship")],
            fragment_output: "frag_color",
        })?;
        let vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Stream)?;
        let attr = |location, components, offset| VertexAttribute {
            location,
            components,
            kind: AttribKind::F32,
            offset,
        };
        let vao = gl.create_vertex_array(
            &vbo,
            None,
            WAKE_STRIDE,
            &[attr(0, 3, 0), attr(1, 4, 12), attr(2, 4, 28)],
        )?;
        Ok(Self {
            atmo: AtmosphereUniforms::new(&program),
            view_proj: program.uniform("u_view_proj"),
            waves: program.uniform("u_waves"),
            sea: program.uniform("u_sea"),
            program,
            vbo,
            vao,
            bytes: Vec::new(),
        })
    }

    /// Lays the strips of all wakes; false if there is none to draw.
    fn fill(&mut self, scene: &Scene) -> bool {
        self.bytes.clear();
        let list = &scene.ships;
        let eye = scene.camera_pos_m;
        let tan_y = f64::from((0.5 * scene.view.vertical_fov_rad).tan());
        for (number, ship) in list.ships.iter().enumerate() {
            let sunk_s = ship.harm.sinking.map_or(0.0, |s| list.time_s - s.at_s);
            if sunk_s > WAKE_S || ship.speed_at(0.0) < 0.5 {
                continue;
            }
            let at = ship.pose(list.time_s).pos_m;
            let size = ship.kind.half_length_m() / (at.distance(eye).max(1.0) * tan_y);
            // The camera may be over the wake with the ship out of sight, so
            // only the distance counts.
            if size < f64::from(SMALLEST_WAKE) {
                continue;
            }
            let of_ship = [
                ship.speed_at(0.0) as f32,
                ship.kind.half_beam_m() as f32,
                2.0 * ship.kind.half_length_m() as f32,
                number as f32,
            ];
            let mut vertex = |r: &Rib, side: f64| {
                let at = (r.at + r.port * (side * r.half_m) - eye).as_vec3();
                let place = [side * r.half_m, r.aft_m, r.age_s, r.fade].map(|v| v as f32);
                let all = at.to_array().into_iter().chain(place).chain(of_ship);
                self.bytes.extend(all.flat_map(f32::to_ne_bytes));
            };
            let ribs = ribs(ship, list.time_s);
            for (a, b) in ribs.iter().zip(ribs.iter().skip(1)) {
                for (from, to) in [(-1.0, 0.0), (0.0, 1.0)] {
                    for (r, side) in [(a, from), (a, to), (b, to), (a, from), (b, to), (b, from)] {
                        vertex(r, side);
                    }
                }
            }
        }
        !self.bytes.is_empty()
    }

    fn draw(
        &mut self,
        gl: &Gl,
        scene: &Scene,
        view_proj: Mat4,
        sea: [f32; 4],
    ) -> Result<(), GlError> {
        self.vbo.upload(&self.bytes)?;
        let p = &self.program;
        p.bind();
        p.set_mat4(&self.view_proj, &view_proj.to_cols_array());
        self.atmo.apply(p, &scene.view, &scene.palette, [0.0; 3]);
        p.set_i32(&self.waves, WAVES_UNIT as i32);
        p.set_vec4(&self.sea, sea);
        gl.draw_triangles(&self.vao, 0, self.bytes.len() / WAKE_STRIDE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sortie_core::ships::ShipPlan;

    fn data() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
    }

    #[test]
    fn the_models_fit_their_solid_boxes() {
        let names = ShipKind::ALL.map(|k| look(k).node);
        let models = load_ships(&data().join("ships/ships.glb"), &names).expect("ships");
        for (kind, levels) in ShipKind::ALL.iter().zip(&models) {
            for (k, m) in levels.iter().enumerate() {
                let inside = |p: &&[f32; 3]| {
                    kind.boxes().iter().any(|b| {
                        (0..3).all(|c| {
                            let v = f64::from(p[c]);
                            v > b.from_m[c] - 1.6 && v < b.to_m[c] + 1.6
                        })
                    })
                };
                // Masts, aerials and booms stick out; on the coarse levels
                // they are a larger share of the corners.
                let share =
                    m.positions.iter().filter(inside).count() as f32 / m.positions.len() as f32;
                assert!(
                    share > [0.8, 0.8, 0.75, 0.75][k],
                    "{kind:?} level {k}: {share}"
                );
                let far = m.positions.iter().map(|p| p[2]).fold(0.0, f32::max);
                let half = kind.half_length_m() as f32;
                assert!((far - half).abs() < 0.06 * half, "{kind:?} {k}: {far}");
            }
        }
    }

    #[test]
    fn far_ships_have_few_triangles_and_potato_never_takes_the_finest() {
        let names = ShipKind::ALL.map(|k| look(k).node);
        let models = load_ships(&data().join("ships/ships.glb"), &names).expect("ships");
        for levels in &models {
            let count = |k: usize| levels[k].indices.len() / 3;
            assert!(count(0) < 30_000 && count(1) < 7_000);
            assert!(count(2) < 1_600 && count(3) < 700);
        }
        assert_eq!(level(5.0, QualityTier::High), 0);
        assert_eq!(level(5.0, QualityTier::Potato), 1);
        assert_eq!(level(0.002, QualityTier::High), 3);
    }

    #[test]
    fn a_wake_begins_at_the_bow_and_follows_the_track() {
        let plan = ShipPlan {
            kind: ShipKind::Warship,
            route: vec![(0.0, 0.0), (9_000.0, 0.0)],
            closed: false,
            speed_mps: 10.0,
            start_m: 4_000.0,
            guard: Default::default(),
        };
        let ship = Ship::new(&plan, 0);
        let r = ribs(&ship, 0.0);
        let bow_x = 4_000.0 + ship.kind.half_length_m();
        assert!(r[0].at.x > bow_x && r[0].at.x < bow_x + 10.0);
        assert!(r.iter().zip(&r[1..]).all(|(a, b)| b.at.x < a.at.x));
        // Eastbound, port is north.
        assert!(r[5].port.z < -0.99);
        assert!(r.last().is_some_and(|l| l.fade < 0.05));
    }

    #[test]
    fn only_a_ship_on_fire_smokes_and_the_smoke_starts_with_the_fire() {
        let plan = ShipPlan {
            kind: ShipKind::Cargo,
            route: vec![(0.0, 0.0), (9_000.0, 0.0)],
            closed: false,
            speed_mps: 8.0,
            start_m: 100.0,
            guard: Default::default(),
        };
        let mut ship = Ship::new(&plan, 0);
        let puffs = |ship: &Ship, t: f64| {
            let mut out = Vec::new();
            smoke(ship, 0, t, DVec3::ZERO, &mut out);
            out.iter().filter(|p| !p.additive).count()
        };
        assert_eq!(puffs(&ship, 50.0), 0);
        ship.hit_by_bomb(ship.pose(60.0).world(DVec3::Y * 10.0), 60.0);
        assert!(puffs(&ship, 60.5) < 3);
        assert!(puffs(&ship, 200.0) > 40);
        assert!(puffs(&ship, 200.0) < 80);
    }

    #[test]
    fn side_lights_show_which_way_a_ship_goes() {
        let level = |s, x: f32, z: f32| shine(s, Vec3::new(x, 0.0, z).normalize()).1;
        assert!(level(Sector::Port, 1.0, 1.0) > 0.7);
        assert_eq!(level(Sector::Starboard, 1.0, 1.0), 0.0);
        assert_eq!(level(Sector::Port, 0.2, -1.0), 0.0);
        assert!(level(Sector::Stern, 0.2, -1.0) > 0.7);
    }
}
