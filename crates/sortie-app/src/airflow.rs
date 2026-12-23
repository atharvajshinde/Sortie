//! Air made visible: condensation where a jet expands it, contrails, and
//! streaks of dust that give a feeling of speed and wind.
//!
//! There are two kinds, chosen in the settings. The vivid one goes by Mach
//! number, G and height with limits set by eye. The realistic one works out
//! whether the moisture of the air condenses (`sortie_sim::moisture`).

use std::collections::{HashMap, VecDeque};

use glam::{DVec3, Quat, Vec3};
use sortie_render::vapor::{RibbonNode, ShockCone, TURBULENCE_PERIOD, Turbulence, VaporMesh};
use sortie_sim::GRAVITY_MPS2;
use sortie_sim::aircraft::AircraftState;
use sortie_sim::atmosphere::AtmosphereSample;
use sortie_sim::combat::{CombatAircraft, CombatWorld};
use sortie_sim::frames;
use sortie_sim::moisture::{
    Climate, contrail_margin_k, pressure_share, saturation_after_expansion,
};

use crate::drawn::Blend;

/// Half the F-16C's span, metres: sizes set by eye on it grow with the span.
const REFERENCE_HALF_SPAN_M: f32 = 4.72;
/// Vapour on a jet farther away than this is not drawn, metres.
const VAPOR_RANGE_M: f32 = 6_000.0;
/// Up to here the cone and wing clouds are drawn in detail, metres.
const DETAIL_RANGE_M: f32 = 250.0;
/// How long the ribbons behind tips and engines last, seconds.
const TIP_LIFE_S: f32 = 0.9;
const CONTRAIL_LIFE_S: f32 = 14.0;
/// Time between two points of a ribbon, seconds.
const TIP_STEP_S: f32 = 0.025;
const CONTRAIL_STEP_S: f32 = 0.28;
/// Edge of the cube of air around the camera that holds dust, metres.
const DUST_BOX_M: f64 = 64.0;
/// Streaks show where the dust moved in this time, seconds.
const STREAK_S: f32 = 0.011;

fn smooth(from: f64, to: f64, x: f64) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    (t * t * (3.0 - 2.0 * t)) as f32
}

/// Water in the air for vapour to form, `0..=1`: plenty low, little in the
/// cold high up.
fn humidity(altitude_m: f64) -> f32 {
    1.0 - smooth(3_500.0, 9_000.0, altitude_m)
}

/// Strength of the shock cone: it grows just below Mach 1 and is gone once
/// the shock sits at the nose.
fn cone_strength(mach: f64, altitude_m: f64) -> f32 {
    smooth(0.93, 0.985, mach) * (1.0 - smooth(1.02, 1.10, mach)) * humidity(altitude_m)
}

/// Strength of the clouds over the wings. The air above them expands with
/// the load they carry.
fn wing_strength(nz_g: f64, altitude_m: f64) -> f32 {
    smooth(4.2, 7.8, nz_g.abs()) * humidity(altitude_m)
}

/// Strength of the ribbons from the wing tips, where the pressure is lowest.
fn tip_strength(nz_g: f64, altitude_m: f64) -> f32 {
    smooth(3.0, 5.5, nz_g.abs()) * humidity(altitude_m)
}

/// Engine exhaust freezes into a trail in the cold air high up.
fn contrail_strength(altitude_m: f64) -> f32 {
    smooth(7_000.0, 7_900.0, altitude_m)
}

/// Strength of every kind of vapour on one jet, `0..=1`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Condensation {
    cone: f32,
    wing: f32,
    tip: f32,
    contrail: f32,
}

impl Condensation {
    /// Limits set by eye.
    fn vivid(ac: &CombatAircraft) -> Self {
        let st = &ac.state;
        let altitude_m = st.altitude_m();
        Self {
            cone: cone_strength(st.mach, altitude_m),
            wing: wing_strength(st.nz_g, altitude_m),
            tip: tip_strength(st.nz_g, altitude_m),
            contrail: contrail_strength(altitude_m),
        }
    }

    /// What condenses in the air of `climate`.
    fn realistic(ac: &CombatAircraft, climate: &Climate) -> Self {
        let st = &ac.state;
        let altitude_m = st.altitude_m();
        let air = AtmosphereSample::at_altitude(altitude_m);
        let humidity =
            (climate.humidity(altitude_m) * f64::from(damp_patch(st.render_pos_m()))).min(0.98);
        let mist = |share: f64| {
            let carried = saturation_after_expansion(&air, humidity, share);
            // Droplets this short-lived show only well above saturation.
            smooth(1.25, 2.7, carried)
        };
        // Suction over the wings, as a share of the pressure around the jet.
        let spec = &ac.airframe.spec;
        let load_pa =
            st.nz_g.abs() * st.total_mass_kg(spec) * GRAVITY_MPS2 / spec.aero.wing_area_m2;
        let suction = load_pa / air.pressure_pa;
        let flying = if st.gear.weight_on_wheels { 0.0 } else { 1.0 };
        // Near Mach 1 the air around the thickest part runs faster still.
        let near_sound =
            f64::from(smooth(0.90, 0.97, st.mach) * (1.0 - smooth(1.0, 1.09, st.mach)));
        Self {
            cone: mist(pressure_share(
                st.mach,
                st.mach + LOCAL_MACH_GAIN * near_sound,
            )),
            wing: flying * mist(1.0 - WING_SUCTION * suction),
            tip: flying * mist(1.0 - TIP_SUCTION * suction),
            contrail: smooth(0.0, 3.0, contrail_margin_k(&air, humidity)),
        }
    }
}

/// Suction where it is strongest over the wing and in the core of the tip
/// vortex, against the mean load of the wing, and how much faster than the jet
/// the air around it runs near Mach 1 (all estimated).
const WING_SUCTION: f64 = 0.95;
const TIP_SUCTION: f64 = 1.45;
const LOCAL_MACH_GAIN: f64 = 0.22;

/// Moist and dry patches of air, some hundred metres wide, about 1. They make
/// vapour come and go along the way.
fn damp_patch(p: DVec3) -> f32 {
    let large = (p.x / 310.0 + 0.6).sin() * (p.z / 270.0 + 1.1).sin();
    let small = (p.x / 83.0 + p.y / 60.0).sin() * (p.z / 97.0).sin();
    (1.0 + 0.24 * large + 0.12 * small) as f32
}

/// Where the ribbon of an aircraft comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Source {
    LeftTip,
    RightTip,
    Engine,
}

impl Source {
    const ALL: [Self; 3] = [Self::LeftTip, Self::RightTip, Self::Engine];

    /// Place on the jet in glTF axes (`+X` left, `+Z` nose), metres.
    /// `rise_m` is how far the left and right tip are bent up.
    fn place(self, half_span_m: f32, rise_m: [f32; 2]) -> Vec3 {
        let k = half_span_m / REFERENCE_HALF_SPAN_M;
        match self {
            Self::LeftTip => Vec3::new(half_span_m, rise_m[0] - 0.05, -2.3 * k),
            Self::RightTip => Vec3::new(-half_span_m, rise_m[1] - 0.05, -2.3 * k),
            Self::Engine => Vec3::new(0.0, 0.0, -7.0),
        }
    }

    fn life_and_step_s(self) -> (f32, f32) {
        match self {
            Self::Engine => (CONTRAIL_LIFE_S, CONTRAIL_STEP_S),
            _ => (TIP_LIFE_S, TIP_STEP_S),
        }
    }

    fn strength(self, st: &AircraftState, vapor: &Condensation) -> f32 {
        match self {
            Self::Engine if st.engine.running => vapor.contrail,
            Self::Engine => 0.0,
            _ => vapor.tip,
        }
    }

    /// Cells of turbulence per metre, and how much they tear the ribbon.
    fn turbulence(self) -> (f32, f32) {
        match self {
            Self::Engine => (0.40, 0.38),
            _ => (1.4, 0.5),
        }
    }

    /// Half width and opacity of a piece of ribbon of this age.
    fn look(self, age_s: f32, strength: f32) -> (f32, f32) {
        let left = (1.0 - age_s / self.life_and_step_s().0).max(0.0);
        match self {
            // The exhaust has to cool before it shows.
            Self::Engine => (
                0.8 + 0.7 * age_s,
                0.62 * strength * left * (age_s / 0.12).min(1.0),
            ),
            _ => (0.07 + 0.42 * age_s, 0.72 * strength * left * left),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct TrailPoint {
    pos_m: DVec3,
    age_s: f32,
    strength: f32,
}

/// Points of one ribbon, the newest last.
#[derive(Debug)]
struct Trail {
    points: VecDeque<TrailPoint>,
    since_s: f32,
}

impl Trail {
    /// An empty trail whose first point is due at once.
    fn ready() -> Self {
        Self {
            points: VecDeque::new(),
            since_s: f32::MAX,
        }
    }
}

/// Where the picture is taken from.
#[derive(Debug, Clone, Copy)]
pub struct Viewer {
    pub pos_m: DVec3,
    pub forward: Vec3,
    /// Speed of the camera through the air, m/s. Zero for one that stands.
    pub airspeed_mps: Vec3,
    pub sun_dir: Vec3,
}

/// Vapour of every jet, and dust in the air.
#[derive(Debug)]
pub struct Airflow {
    /// Specks of dust around the camera.
    pub dust: u32,
    /// More triangles for vapour close by.
    pub fine: bool,
    /// Vapour as the air allows, and torn by turbulence.
    pub realistic: bool,
    pub climate: Climate,
    trails: HashMap<(u32, Source), Trail>,
    time_s: f32,
    /// How far the left and right wingtips are bent up, per aircraft id,
    /// metres; their vortices start there.
    pub tip_rise_m: HashMap<u32, [f32; 2]>,
    /// How far the wind has carried the dust, metres.
    drift_m: DVec3,
}

impl Default for Airflow {
    fn default() -> Self {
        Self {
            dust: 220,
            fine: true,
            realistic: false,
            climate: Climate {
                surface_humidity: 0.72,
                ground_m: 0.0,
                cloud_base_m: 3_500.0,
            },
            trails: HashMap::new(),
            tip_rise_m: HashMap::new(),
            time_s: 0.0,
            drift_m: DVec3::ZERO,
        }
    }
}

impl Airflow {
    /// Settings for the slowest computers.
    pub fn simple() -> Self {
        Self {
            dust: 90,
            fine: false,
            ..Self::default()
        }
    }

    /// The same in the air of `climate`.
    pub fn over(self, climate: Climate) -> Self {
        Self { climate, ..self }
    }

    fn condensation(&self, ac: &CombatAircraft) -> Condensation {
        if self.realistic {
            Condensation::realistic(ac, &self.climate)
        } else {
            Condensation::vivid(ac)
        }
    }

    fn rise_of(&self, id: u32) -> [f32; 2] {
        self.tip_rise_m.get(&id).copied().unwrap_or_default()
    }

    pub fn clear(&mut self) {
        self.trails.clear();
    }

    /// Moves on by `dt_s`. `wind_mps` is the wind at the player, render axes.
    pub fn update(&mut self, world: &CombatWorld, blend: Blend, wind_mps: DVec3, dt_s: f32) {
        if dt_s <= 0.0 {
            return;
        }
        self.time_s = (self.time_s + dt_s) % 3_600.0;
        self.drift_m = (self.drift_m + wind_mps * f64::from(dt_s)) % DUST_BOX_M;
        for ((_, source), t) in &mut self.trails {
            let life_s = source.life_and_step_s().0;
            for p in &mut t.points {
                p.age_s += dt_s;
            }
            while t.points.front().is_some_and(|p| p.age_s > life_s) {
                t.points.pop_front();
            }
            t.since_s += dt_s;
        }
        for ac in world.aircraft.iter().filter(|a| a.is_alive()) {
            let drawn = blend.aircraft(ac);
            let half_span_m = 0.5 * ac.airframe.spec.aero.wingspan_m as f32;
            let vapor = self.condensation(ac);
            for source in Source::ALL {
                let strength = source.strength(&ac.state, &vapor);
                let key = (ac.id, source);
                if strength <= 0.0 && !self.trails.contains_key(&key) {
                    continue;
                }
                let pos_m = on_jet(&drawn, source.place(half_span_m, self.rise_of(ac.id)));
                let t = self.trails.entry(key).or_insert_with(Trail::ready);
                // A jet that was put elsewhere leaves no line across the sky.
                if let Some(last) = t.points.back()
                    && last.pos_m.distance(pos_m) > 60.0 + 1_200.0 * f64::from(last.age_s)
                {
                    t.points.clear();
                }
                let ended = t.points.back().is_none_or(|p| p.strength <= 0.0);
                if t.since_s < source.life_and_step_s().1 || (strength <= 0.0 && ended) {
                    continue;
                }
                t.since_s = 0.0;
                t.points.push_back(TrailPoint {
                    pos_m,
                    age_s: 0.0,
                    strength,
                });
            }
        }
        self.trails.retain(|_, t| !t.points.is_empty());
    }

    /// Adds everything to `mesh`. `own` is the player's jet as it is drawn.
    pub fn build(
        &self,
        world: &CombatWorld,
        blend: Blend,
        own: &AircraftState,
        eye: &Viewer,
        mesh: &mut VaporMesh,
    ) {
        for ac in world.aircraft.iter().filter(|a| a.is_alive()) {
            let drawn = if ac.is_player {
                *own
            } else {
                blend.aircraft(ac)
            };
            let half_span_m = 0.5 * ac.airframe.spec.aero.wingspan_m as f32;
            let vapor = self.condensation(ac);
            for source in Source::ALL {
                if let Some(t) = self.trails.get(&(ac.id, source)) {
                    let at = on_jet(&drawn, source.place(half_span_m, self.rise_of(ac.id)));
                    let now = source.strength(&ac.state, &vapor);
                    self.lay_ribbon_turbulence(source, eye, mesh);
                    ribbon(source, t, Some((at, now)), eye, mesh);
                }
            }
            let rel = (drawn.render_pos_m() - eye.pos_m).as_vec3();
            let distance_m = rel.length();
            let rotation = frames::sim_quat_to_render_gltf(drawn.att);
            // From the cockpit, looking ahead, all of it lies behind.
            if distance_m > VAPOR_RANGE_M || !reaches_ahead(rel, rotation, half_span_m, eye) {
                continue;
            }
            let k = half_span_m / REFERENCE_HALF_SPAN_M;
            // Long shreds that stream backwards.
            mesh.turbulence = self.realistic.then(|| Turbulence {
                origin_m: rel,
                turn: rotation.inverse(),
                cells_per_m: Vec3::new(1.1, 1.1, 0.3) / k,
                moved_cells: Vec3::Z * ((self.time_s * 26.0) % TURBULENCE_PERIOD as f32),
                strength: 0.32,
            });
            // The shock wanders back over the wing as the jet gets faster.
            let ahead = if self.realistic {
                0.16 - 0.55 * smooth(0.92, 1.05, ac.state.mach)
            } else {
                0.0
            };
            let detailed = self.fine && distance_m < DETAIL_RANGE_M;
            mesh.shock_cone(&ShockCone {
                pos_rel_m: rel,
                rotation,
                half_span_m,
                strength: vapor.cone,
                ahead,
                time_s: self.time_s,
                sun_dir: eye.sun_dir,
                sides: if detailed { 36 } else { 14 },
            });
            if vapor.wing > 0.0 {
                self.wing_clouds(rel, rotation, half_span_m, vapor.wing, detailed, mesh);
            }
        }
        // Trails of jets that are gone fade by themselves.
        for ((id, source), t) in &self.trails {
            if !world.aircraft.iter().any(|a| a.id == *id && a.is_alive()) {
                self.lay_ribbon_turbulence(*source, eye, mesh);
                ribbon(*source, t, None, eye, mesh);
            }
        }
        mesh.turbulence = None;
        self.dust_streaks(own, eye, mesh);
    }

    /// Shreds for a ribbon. They stay where they are in the world.
    fn lay_ribbon_turbulence(&self, source: Source, eye: &Viewer, mesh: &mut VaporMesh) {
        mesh.turbulence = self.realistic.then(|| {
            let (cells_per_m, strength) = source.turbulence();
            let camera = eye.pos_m * f64::from(cells_per_m);
            Turbulence {
                origin_m: Vec3::ZERO,
                turn: Quat::IDENTITY,
                cells_per_m: Vec3::splat(cells_per_m),
                moved_cells: camera.rem_euclid(DVec3::splat(TURBULENCE_PERIOD)).as_vec3(),
                strength,
            }
        });
    }

    /// Clouds on top of the wings and the swirls from their roots.
    fn wing_clouds(
        &self,
        rel: Vec3,
        rotation: Quat,
        half_span_m: f32,
        strength: f32,
        detailed: bool,
        mesh: &mut VaporMesh,
    ) {
        let k = half_span_m / REFERENCE_HALF_SPAN_M;
        let (across, along) = if detailed { (6, 5) } else { (3, 3) };
        let size = if detailed { 1.0 } else { 1.5 };
        let at = |p: Vec3| rel + rotation * (p * k);
        for side in [-1.0_f32, 1.0] {
            for i in 0..across {
                let out = i as f32 / (across - 1) as f32;
                // Leading and trailing edge of the wing at this place.
                let (front, back) = (1.7 - 2.1 * out, -2.5);
                for j in 0..along {
                    let aft = j as f32 / (along - 1) as f32;
                    let phase = (i * 7 + j * 3) as f32 * 1.7 + side;
                    let boil = (self.time_s * 31.0 + phase).sin() * (self.time_s * 19.0).cos();
                    // It hangs on a little behind the wing.
                    let z = front + (back - 1.1 - front) * aft + 0.15 * boil;
                    let radius = (0.72 + 0.25 * aft + 0.12 * boil) * size;
                    let p = Vec3::new(side * (1.15 + 3.0 * out), 0.30 + 0.34 * radius, z);
                    let dense = (1.0 - 0.45 * out) * (0.45 + 0.9 * aft * (1.6 - 1.2 * aft));
                    let alpha = 0.40 * strength * dense * (0.85 + 0.3 * boil);
                    mesh.puff(at(p), radius * k, alpha, 0.7);
                }
            }
            let swirl: [RibbonNode; 6] = std::array::from_fn(|n| {
                let t = n as f32 / 5.0;
                RibbonNode {
                    pos_rel_m: at(Vec3::new(
                        side * (0.75 + 0.55 * t),
                        0.35 + 0.95 * t,
                        2.7 - 7.5 * t,
                    )),
                    half_width_m: (0.12 + 0.5 * t) * k,
                    alpha: 0.75 * strength * (t * 6.0).min(1.0) * (1.0 - t),
                }
            });
            mesh.ribbon(&swirl, 0.8);
        }
    }

    /// Dust that stands in the air and streams past a camera that moves.
    fn dust_streaks(&self, own: &AircraftState, eye: &Viewer, mesh: &mut VaporMesh) {
        let speed = f64::from(eye.airspeed_mps.length());
        // Clean air has nothing to see in it; near the ground there is dust.
        let haze = if self.realistic {
            0.55 * (1.0 - smooth(60.0, 700.0, own.agl_m))
        } else {
            1.0
        };
        let strength = 0.45 * haze * smooth(70.0, 260.0, speed);
        if strength < 0.01 {
            return;
        }
        let to_jet = frames::sim_quat_to_render_gltf(own.att).inverse();
        let jet = (own.render_pos_m() - eye.pos_m).as_vec3();
        let half = (0.5 * DUST_BOX_M) as f32;
        let streak = eye.airspeed_mps * STREAK_S;
        for i in 0..self.dust {
            // Low-discrepancy points: even, but without a pattern.
            let n = f64::from(i) + 0.5;
            let seat = DVec3::new(n * 0.819_172_5, n * 0.671_043_6, n * 0.549_700_5);
            let at = (seat.fract() * DUST_BOX_M + self.drift_m - eye.pos_m)
                .rem_euclid(DVec3::splat(DUST_BOX_M))
                .as_vec3()
                - Vec3::splat(half);
            let distance_m = at.length();
            if at.dot(eye.forward) < (0.35 * distance_m).max(1.5) || distance_m > half {
                continue;
            }
            // None inside the cockpit or the fuselage.
            let in_jet = (to_jet * (at - jet)).abs();
            if in_jet.x < 2.2 && in_jet.y < 2.4 && in_jet.z < 11.0 {
                continue;
            }
            let fade = ((distance_m - 3.0) / 6.0).clamp(0.0, 1.0)
                * ((half - distance_m) / 10.0).clamp(0.0, 1.0);
            let half_width_m = 0.006 + 0.000_75 * distance_m;
            let node = |pos_rel_m, share| RibbonNode {
                pos_rel_m,
                half_width_m,
                alpha: strength * fade * share,
            };
            mesh.ribbon(&[node(at - streak, 0.0), node(at + streak, 1.0)], 0.8);
        }
    }
}

/// Whether some of the vapour around a jet lies ahead of the camera.
fn reaches_ahead(rel: Vec3, rotation: Quat, half_span_m: f32, eye: &Viewer) -> bool {
    let k = half_span_m / REFERENCE_HALF_SPAN_M;
    let to = |axis: Vec3| (rotation * axis).dot(eye.forward);
    // A box from the front of the cone and swirls to behind the wings.
    let along = to(Vec3::Z);
    let nearest_z = if along > 0.0 { 3.6 * k } else { -5.5 * k };
    let aside = 1.4 * half_span_m * (to(Vec3::X).abs() + to(Vec3::Y).abs());
    rel.dot(eye.forward) + along * nearest_z + aside > 0.1
}

/// A place on the jet in the render world.
fn on_jet(st: &AircraftState, place: Vec3) -> DVec3 {
    st.render_pos_m() + (frames::sim_quat_to_render_gltf(st.att) * place).as_dvec3()
}

/// Draws a trail up to `head`, where its jet is now.
fn ribbon(
    source: Source,
    trail: &Trail,
    head: Option<(DVec3, f32)>,
    eye: &Viewer,
    mesh: &mut VaporMesh,
) {
    let head = head.map(|(pos_m, strength)| TrailPoint {
        pos_m,
        age_s: 0.0,
        strength,
    });
    let nodes: Vec<RibbonNode> = trail
        .points
        .iter()
        .copied()
        .chain(head)
        .map(|p| {
            let pos_rel_m = (p.pos_m - eye.pos_m).as_vec3();
            let (width, alpha) = source.look(p.age_s, p.strength);
            // Never thinner than the picture can show; paler instead.
            let least = 0.000_7 * pos_rel_m.length();
            let half_width_m = width.max(least);
            RibbonNode {
                pos_rel_m,
                half_width_m,
                alpha: alpha * (width / half_width_m).sqrt(),
            }
        })
        .collect();
    mesh.ribbon(&nodes, 0.75);
}

#[cfg(test)]
mod tests {
    use super::*;
    use sortie_sim::aircraft::AircraftSpec;
    use sortie_sim::airframe::Airframe;
    use sortie_sim::stores::StoresSpec;
    use std::path::Path;

    fn combat_world() -> CombatWorld {
        let jet = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft/f16c");
        let spec = AircraftSpec::load(&jet.join("aircraft.ron")).expect("f16c");
        let stores = StoresSpec::load(&jet.join("stores.ron")).expect("stores");
        let at = DVec3::new(0.0, 0.0, -1_500.0);
        let st = AircraftState::airborne(&spec, at, 0.0, 250.0, 0.65, 0.8);
        CombatWorld::new(Airframe::new(spec, &stores), st, 1)
    }

    fn eye(pos_m: DVec3, airspeed_mps: Vec3) -> Viewer {
        Viewer {
            pos_m,
            forward: Vec3::NEG_Z,
            airspeed_mps,
            sun_dir: Vec3::Y,
        }
    }

    #[test]
    fn the_cone_shows_only_around_mach_one_and_low() {
        for (mach, altitude_m, shows) in [
            (0.85, 1_000.0, false),
            (0.99, 1_000.0, true),
            (1.02, 1_000.0, true),
            (1.3, 1_000.0, false),
            (1.0, 11_000.0, false),
        ] {
            let s = cone_strength(mach, altitude_m);
            assert_eq!(s > 0.9, shows, "Mach {mach} at {altitude_m} m: {s}");
            assert!(shows || s == 0.0);
        }
    }

    #[test]
    fn vapour_needs_a_hard_pull_and_contrails_need_height() {
        assert_eq!(wing_strength(2.0, 500.0), 0.0);
        assert!(wing_strength(8.0, 500.0) > 0.9);
        assert!(tip_strength(4.5, 500.0) > wing_strength(4.5, 500.0));
        assert_eq!(contrail_strength(5_000.0), 0.0);
        assert_eq!(contrail_strength(9_000.0), 1.0);
    }

    #[test]
    fn realistic_vapour_depends_on_the_moisture_of_the_air() {
        let mut world = combat_world();
        let mut vapor = |mach: f64, nz_g: f64, altitude_m: f64, surface_humidity: f64| {
            let st = &mut world.aircraft[0].state;
            (st.mach, st.nz_g, st.pos_ned_m.z) = (mach, nz_g, -altitude_m);
            let climate = Climate {
                surface_humidity,
                ground_m: 0.0,
                cloud_base_m: 3_500.0,
            };
            Condensation::realistic(&world.aircraft[0], &climate)
        };
        let (dry, moist) = (vapor(0.98, 6.0, 400.0, 0.1), vapor(0.98, 6.0, 400.0, 0.8));
        assert!(dry.cone < 0.05 && moist.cone > 0.6, "{dry:?} {moist:?}");
        assert!(dry.wing < moist.wing && moist.tip >= moist.wing);
        let cruise = vapor(0.7, 1.0, 400.0, 0.6);
        assert_eq!((cruise.cone, cruise.wing, cruise.contrail), (0.0, 0.0, 0.0));
        assert!(vapor(1.3, 1.0, 400.0, 0.8).cone == 0.0);
        assert!(vapor(0.8, 1.0, 11_000.0, 0.7).contrail > 0.9);
    }

    #[test]
    fn a_ribbon_grows_behind_a_pulling_jet_and_dies_after_it() {
        let mut world = combat_world();
        let blend = Blend::from_remainder(1.0);
        let mut air = Airflow::default();
        world.aircraft[0].state.nz_g = 7.0;
        for _ in 0..30 {
            let st = &mut world.aircraft[0].state;
            st.pos_ned_m += st.vel_ned_mps / 60.0;
            world.aircraft[0].prev_pose.pos_ned_m = world.aircraft[0].state.pos_ned_m;
            air.update(&world, blend, DVec3::ZERO, 1.0 / 60.0);
        }
        let tip = &air.trails[&(world.aircraft[0].id, Source::LeftTip)];
        assert!(tip.points.len() > 10, "{}", tip.points.len());
        world.aircraft[0].state.nz_g = 1.0;
        for _ in 0..80 {
            air.update(&world, blend, DVec3::ZERO, 1.0 / 60.0);
        }
        assert!(air.trails.is_empty());
    }

    #[test]
    fn a_jet_that_is_moved_draws_no_line() {
        let mut world = combat_world();
        let blend = Blend::from_remainder(1.0);
        let mut air = Airflow::default();
        world.aircraft[0].state.nz_g = 7.0;
        for _ in 0..10 {
            air.update(&world, blend, DVec3::ZERO, 0.03);
        }
        world.aircraft[0].state.pos_ned_m.x += 9_000.0;
        world.aircraft[0].prev_pose.pos_ned_m = world.aircraft[0].state.pos_ned_m;
        air.update(&world, blend, DVec3::ZERO, 0.03);
        let tip = &air.trails[&(world.aircraft[0].id, Source::LeftTip)];
        assert_eq!(tip.points.len(), 1);
    }

    #[test]
    fn a_look_ahead_from_the_cockpit_costs_no_cone() {
        let mut world = combat_world();
        world.aircraft[0].state.mach = 1.0;
        let own = world.player().state;
        let air = Airflow::default();
        let nose = frames::ned_to_render_vec(own.att * DVec3::X);
        let count = |forward: DVec3| {
            let mut viewer = eye(own.render_pos_m() + nose * 4.0, Vec3::ZERO);
            viewer.forward = forward.as_vec3();
            let mut mesh = VaporMesh::default();
            air.build(&world, Blend::from_remainder(1.0), &own, &viewer, &mut mesh);
            mesh.vertices.len()
        };
        assert_eq!(count(nose), 0);
        assert!(count(-nose) > 1_000);
    }

    #[test]
    fn dust_streams_past_only_when_moving_and_stays_in_place() {
        let world = combat_world();
        let own = world.player().state;
        let air = Airflow::default();
        let at = own.render_pos_m() + DVec3::new(0.0, 4.0, 20.0);
        let streaks = |pos, v| {
            let mut mesh = VaporMesh::default();
            air.dust_streaks(&own, &eye(pos, v), &mut mesh);
            mesh.vertices
        };
        assert!(streaks(at, Vec3::ZERO).is_empty());
        let v = Vec3::new(0.0, 0.0, -250.0);
        let here = streaks(at, v);
        assert!(here.len() > 50, "{}", here.len());
        // A small step of the camera leaves nearly all of it where it was.
        let step = DVec3::new(0.0, 0.0, -0.5);
        let next = streaks(at + step, v);
        let stayed = |a: &sortie_render::vapor::VaporVertex| {
            next.iter()
                .any(|b| (b.pos_rel_m + step.as_vec3() - a.pos_rel_m).length() < 0.05)
        };
        assert!(here.iter().filter(|a| stayed(a)).count() * 10 > here.len() * 8);
    }
}
