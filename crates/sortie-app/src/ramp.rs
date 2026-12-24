//! The player's jet on the ground: taxi line, lamp and ground crew.
//!
//! Lamp and chocks are switches of the pilot's inputs; the crew follows them.

use glam::DVec3;
use sortie_core::ramp::{CrewState, LandingLight};
use sortie_render::lamp::OwnLight;
use sortie_render::ramp::{CrewScene, RampScene, Stand};
use sortie_sim::aircraft::{AircraftSpec, AircraftState, ControlInputs};
use sortie_sim::airfield::{ParkingSpot, RunwayEnd, TaxiRoute, parking_spot, taxi_route};
use sortie_sim::frames;
use sortie_sim::gear::Pavement;
use sortie_sim::ground_crew::{GroundPlace, chock_places, crew_place, taxis_too_fast};
use sortie_sim::taxi_driver::drive;
use sortie_terrain::Terrain;

/// Farther beside the route than this the line would only confuse, metres.
const LOST_M: f64 = 30.0;
/// This much of the way is drawn.
const SHOWN_M: f64 = 500.0;
/// Distance between its points.
const STEP_M: f64 = 4.0;
/// Height of the line above the ground, metres.
const LIFT_M: f64 = 0.02;
/// The crew leaves the picture when the jet is this far away, metres.
const CREW_LEFT_M: f64 = 160.0;
/// This long after the chocks are out the crew waves the jet forward, seconds.
const CLEAR_AFTER_S: f64 = 7.0;
/// When the chocks go and when the jet rolls in the demo, seconds.
const DEMO_S: [f64; 2] = [7.0, 20.0];

/// The crew where it was called to, and since when.
#[derive(Debug, Clone, Copy)]
struct Crew {
    state: CrewState,
    for_s: f64,
    spot: ParkingSpot,
}

/// Taxiing as the session keeps it.
#[derive(Debug)]
pub struct Ramp {
    /// Draw the line to the runway: the player's setting.
    pub show_line: bool,
    /// The end of the runway that the line leads to.
    pub end: RunwayEnd,
    /// Tell the pilot to slow down.
    pub too_fast: bool,
    field: Option<Pavement>,
    route: Option<(f64, RunwayEnd, TaxiRoute)>,
    crew: Option<Crew>,
    /// Seconds of the taxi demo.
    demo_s: Option<f64>,
}

impl Ramp {
    pub fn new(fields: &[Pavement]) -> Self {
        Self {
            show_line: true,
            end: RunwayEnd::default(),
            too_fast: false,
            field: fields.first().copied(),
            route: None,
            crew: None,
            demo_s: None,
        }
    }

    /// Another flight begins.
    pub fn reset(&mut self) {
        (self.crew, self.demo_s) = (None, None);
        self.too_fast = false;
    }

    /// Has the crew do something at the jet, which must be standing.
    fn call_crew(&mut self, state: CrewState, jet: &AircraftState) {
        let spot = self.crew.map_or_else(|| standing(jet), |c| c.spot);
        self.crew = Some(Crew {
            state,
            for_s: 0.0,
            spot,
        });
    }

    /// Whether the demo drives the jet.
    pub fn demo(&self) -> bool {
        self.demo_s.is_some()
    }

    /// What the crew is doing.
    #[cfg(test)]
    fn crew(&self) -> CrewState {
        self.crew.map_or(CrewState::Away, |c| c.state)
    }

    /// Follows the jet and its chocks for one frame.
    pub fn step(
        &mut self,
        spec: &AircraftSpec,
        jet: &AircraftState,
        chocks: bool,
        online: bool,
        dt_s: f64,
    ) {
        let next = match self.crew.map(|c| (c.state, c.for_s)) {
            None if chocks => Some(CrewState::ChocksIn),
            Some((CrewState::ChocksIn, _)) if !chocks => Some(CrewState::ChocksOut),
            Some((CrewState::ChocksOut, s)) if s > CLEAR_AFTER_S => Some(CrewState::ClearToTaxi),
            _ => None,
        };
        if let Some(state) = next {
            self.call_crew(state, jet);
        }
        self.too_fast = taxis_too_fast(self.field.as_slice(), jet, self.too_fast);
        if let Some(c) = &mut self.crew {
            c.for_s += dt_s;
            let at = jet.render_pos_m();
            let [x, z] = c.spot.ground_m;
            let gone = (at.x - x).hypot(at.z - z) > CREW_LEFT_M;
            if gone || online {
                self.crew = None;
            }
        }
        self.plan(spec);
    }

    /// The route for this jet, unless it is there already.
    fn plan(&mut self, spec: &AircraftSpec) -> Option<&TaxiRoute> {
        let span = spec.aero.wingspan_m;
        if !matches!(&self.route, Some((s, e, _)) if *s == span && *e == self.end) {
            let field = self.field?;
            let spot = parking_spot(&field, span)?;
            self.route = Some((span, self.end, taxi_route(&field, &spot, self.end)));
        }
        self.route.as_ref().map(|(_, _, r)| r)
    }

    /// The way from the jet's nosewheel to the runway, on the ground.
    fn line(&self, spec: &AircraftSpec, jet: &AircraftState, terrain: &Terrain) -> Vec<DVec3> {
        let (Some(field), Some((_, _, route))) = (&self.field, &self.route) else {
            return Vec::new();
        };
        let at = jet.render_pos_m();
        let hidden = !self.show_line
            || !jet.gear.weight_on_wheels
            || jet.gear.crashed
            || field.on_runway(at.x, at.z);
        let nose = jet.att * DVec3::X * spec.gear.nose.contact_body_m[0];
        let front = at + frames::ned_to_render_vec(nose);
        let place = route.nearest(front.x, front.z);
        let Some(place) = place.filter(|p| !hidden && p.right_m.abs() < LOST_M) else {
            return Vec::new();
        };
        let turned = |h: f64| (jet.euler_rad().0 - h).cos();
        if route
            .at(place.distance_m)
            .is_none_or(|p| turned(p.heading_rad) < -0.2)
        {
            return Vec::new();
        }
        let end = (place.distance_m + SHOWN_M).min(route.length_m());
        let steps = ((end - place.distance_m) / STEP_M).floor() as usize;
        // On whole steps of the route, so that the points stand still while
        // the jet passes them.
        let first = (place.distance_m / STEP_M).ceil() * STEP_M;
        std::iter::once(place.distance_m)
            .chain((0..steps).map(|i| first + STEP_M * i as f64))
            .filter_map(|d| route.at(d))
            .map(|p| {
                let [x, z] = p.ground_m;
                DVec3::new(x, terrain.height_at(x, z) + LIFT_M, z)
            })
            .collect()
    }

    /// What the renderer needs. `jet` is where it is drawn, `eye_m` the
    /// camera, `lamp` how the lamp burns.
    pub fn scene(
        &self,
        lamp: LandingLight,
        spec: &AircraftSpec,
        jet: &AircraftState,
        terrain: &Terrain,
        eye_m: DVec3,
    ) -> RampScene {
        let stand = |p: GroundPlace| {
            let [x, z] = p.ground_m;
            Stand {
                at_m: DVec3::new(x, terrain.height_at(x, z), z),
                heading_rad: p.heading_rad,
            }
        };
        RampScene {
            line: self.line(spec, jet, terrain),
            crew: self.crew.map(|c| CrewScene {
                state: c.state,
                for_s: c.for_s as f32,
                person: stand(crew_place(spec, &c.spot)),
                chocks: chock_places(spec, &c.spot).map(stand),
            }),
            light: Some(OwnLight {
                setting: lamp,
                position_rel_m: (jet.render_pos_m() - eye_m).as_vec3(),
                rotation: frames::sim_quat_to_render_gltf(jet.att),
                gear_down: jet.gear.deploy as f32,
            }),
        }
    }

    /// Begins the taxi demo `start_m` along the route, 0 with the crew on the
    /// stand. Returns the jet there, or nothing without an airfield.
    pub fn start_demo(
        &mut self,
        spec: &AircraftSpec,
        elevation_m: f64,
        start_m: f64,
        fuel: f64,
    ) -> Option<AircraftState> {
        let p = self.plan(spec)?.at(start_m)?;
        let [x, z] = p.ground_m;
        let jet = AircraftState::on_runway(spec, x, z, elevation_m, p.heading_rad, fuel);
        self.demo_s = Some(if start_m > 0.0 { DEMO_S[1] } else { 0.0 });
        Some(jet)
    }

    /// The controls of the demo's driver, who waits for the crew.
    pub fn demo_inputs(
        &mut self,
        spec: &AircraftSpec,
        jet: &AircraftState,
        dt_s: f64,
    ) -> Option<ControlInputs> {
        let t = self.demo_s? + dt_s;
        self.demo_s = Some(t);
        let (_, _, route) = self.route.as_ref()?;
        let mut inputs = if t < DEMO_S[1] {
            ControlInputs {
                throttle: 0.0,
                gear_down: true,
                brake_l: 1.0,
                brake_r: 1.0,
                ..ControlInputs::default()
            }
        } else {
            drive(spec, jet, route)
        };
        inputs.switches.chocks = t < DEMO_S[0];
        inputs.switches.landing_light = LandingLight::Taxi;
        Some(inputs)
    }
}

/// The place under a standing jet.
fn standing(jet: &AircraftState) -> ParkingSpot {
    let at = jet.render_pos_m();
    ParkingSpot {
        ground_m: [at.x, at.z],
        heading_rad: jet.euler_rad().0,
        stand: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn data(path: &str) -> PathBuf {
        [env!("CARGO_MANIFEST_DIR"), "../../data", path]
            .iter()
            .collect()
    }

    fn sierra() -> (Terrain, AircraftSpec, Ramp) {
        let terrain = Terrain::load(&data("terrain/sierra")).expect("terrain");
        let spec = AircraftSpec::load(&data("aircraft/f16c/aircraft.ron")).expect("spec");
        let ramp = Ramp::new(&sortie_net::host::pavements(&terrain));
        (terrain, spec, ramp)
    }

    fn at(ramp: &mut Ramp, spec: &AircraftSpec, way_m: f64) -> AircraftState {
        let mut jet = ramp.start_demo(spec, 1123.4, way_m, 0.5).expect("airfield");
        // As after the first tick.
        jet.gear.weight_on_wheels = true;
        jet
    }

    #[test]
    fn the_line_runs_from_the_nose_to_the_runway_and_vanishes_behind() {
        let (terrain, spec, mut ramp) = sierra();
        let line = |ramp: &Ramp, jet: &AircraftState| {
            ramp.scene(LandingLight::Off, &spec, jet, &terrain, jet.render_pos_m())
                .line
        };
        for way_m in [0.0, 31.0, 300.0, 1_200.0] {
            let jet = at(&mut ramp, &spec, way_m);
            let points = line(&ramp, &jet);
            assert!(points.len() > 30, "{way_m}: {}", points.len());
            let ahead =
                (points[2] - jet.render_pos_m()).dot(frames::ned_to_render_vec(jet.att * DVec3::X));
            assert!((3.0..12.0).contains(&ahead), "{way_m}: {ahead}");
            for w in points.windows(2) {
                assert!(w[0].distance(w[1]) < STEP_M + 0.1);
            }
        }
        let jet = at(&mut ramp, &spec, 300.0);
        ramp.show_line = false;
        assert!(line(&ramp, &jet).is_empty(), "switched off");
        ramp.show_line = true;
        let mut flying = jet;
        flying.gear.weight_on_wheels = false;
        assert!(line(&ramp, &flying).is_empty(), "in the air");
        let mut lost = jet;
        lost.pos_ned_m.y += 60.0;
        assert!(line(&ramp, &lost).is_empty(), "far from the route");
        let mut back = jet;
        back.att = frames::quat_from_euler_ned(back.euler_rad().0 + 3.1, 0.0, 0.0);
        assert!(line(&ramp, &back).is_empty(), "going the other way");
        let end = ramp.plan(&spec).expect("route").length_m();
        let jet = at(&mut ramp, &spec, end);
        assert!(line(&ramp, &jet).is_empty(), "on the runway");
    }

    #[test]
    fn the_crew_follows_the_chocks_and_stays_until_the_jet_is_gone() {
        let (terrain, spec, mut ramp) = sierra();
        let jet = at(&mut ramp, &spec, 0.0);
        ramp.reset();
        ramp.step(&spec, &jet, false, false, 1.0);
        assert_eq!(ramp.crew(), CrewState::Away, "no chocks, nobody");
        let place = |ramp: &Ramp, jet: &AircraftState| {
            ramp.scene(LandingLight::Off, &spec, jet, &terrain, DVec3::ZERO)
                .crew
        };
        ramp.step(&spec, &jet, true, false, 1.0);
        assert_eq!(ramp.crew(), CrewState::ChocksIn);
        let first = place(&ramp, &jet).expect("crew").person;
        let mut rolling = jet;
        rolling.pos_ned_m.x += 40.0;
        ramp.step(&spec, &rolling, false, false, 0.5);
        assert_eq!(ramp.crew(), CrewState::ChocksOut);
        let now = place(&ramp, &rolling).expect("crew");
        assert_eq!((now.person, now.for_s), (first, 0.5));
        for _ in 0..8 {
            ramp.step(&spec, &rolling, false, false, 1.0);
        }
        assert_eq!(ramp.crew(), CrewState::ClearToTaxi);
        rolling.pos_ned_m.x += 200.0;
        ramp.step(&spec, &rolling, false, false, 0.5);
        assert_eq!(ramp.crew(), CrewState::Away);
        ramp.step(&spec, &jet, true, true, 0.5);
        assert_eq!(ramp.crew(), CrewState::Away, "never online");
    }

    #[test]
    fn the_demo_waits_for_the_crew_and_then_drives() {
        let (_, spec, mut ramp) = sierra();
        let jet = at(&mut ramp, &spec, 0.0);
        let mut seen = Vec::new();
        for i in 0..230 {
            let c = ramp.demo_inputs(&spec, &jet, 0.1).expect("demo");
            assert_eq!(c.brake_l >= 1.0, i < 200 - 1, "{i}");
            ramp.step(&spec, &jet, c.switches.chocks, false, 0.1);
            if seen.last() != Some(&ramp.crew()) {
                seen.push(ramp.crew());
            }
        }
        use CrewState::{ChocksIn, ChocksOut, ClearToTaxi};
        assert_eq!(seen, [ChocksIn, ChocksOut, ClearToTaxi]);
    }
}
