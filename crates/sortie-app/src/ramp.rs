//! The player's jet on the ground: taxi line, lamp and ground crew.
//!
//! Lamp and chocks are switches of the pilot's inputs; the crew follows them.

use glam::{DVec2, DVec3};
use sortie_core::ramp::LandingLight;
use sortie_render::QualityTier;
use sortie_render::lamp::OwnLight;
use sortie_render::people::PersonInstance;
use sortie_render::ramp::RampScene;
use sortie_sim::aircraft::{AircraftSpec, AircraftState, ControlInputs};
use sortie_sim::airfield::{Exit, RunwayEnd, TaxiRoute, arrival_route, parking_spot, taxi_route};
use sortie_sim::circuit::{Circuit, Leg};
use sortie_sim::frames;
use sortie_sim::gear::Pavement;
use sortie_sim::ground_crew::taxis_too_fast;
use sortie_sim::systems::Switch;
use sortie_sim::taxi_driver::drive;
use sortie_terrain::Terrain;

use crate::crew::{Crew, Jet};

/// Farther beside the route than this the line would only confuse, metres.
const LOST_M: f64 = 30.0;
/// This much of the way is drawn.
const SHOWN_M: f64 = 500.0;
/// Distance between its points.
const STEP_M: f64 = 4.0;
/// Height of the line above the ground, metres.
const LIFT_M: f64 = 0.02;
/// Farther than this from the field nobody sees the base's people, metres.
const FAR_M: f64 = 3_000.0;
/// After this long in the air a jet has flown, and its next way is back to
/// the stand, seconds.
const FLOWN_S: f64 = 4.0;
/// A landing jet leaves the runway where it can slow down to this speed, m/s,
/// with this braking, m/s² (estimated: easy braking).
const TURN_OFF_MPS: f64 = 8.0;
const EASY_BRAKING_MPS2: f64 = 1.8;
/// The way back is shown on the runway below this speed, m/s.
const ROLLED_OUT_MPS: f64 = 40.0;
/// When the chocks go and when the jet rolls in the demo, seconds.
const DEMO_S: [f64; 2] = [7.0, 20.0];
/// The demo's driver takes over from its pilot below this speed, m/s.
const TAKE_OVER_MPS: f64 = 14.0;
/// It calls for the chocks after standing this long, seconds.
const HOME_S: f64 = 6.0;

/// Where a route leads, and the wingspan that it is for.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Way {
    Out(RunwayEnd),
    /// Back after a landing.
    Back(RunwayEnd, Exit),
}

/// Taxiing as the session keeps it.
#[derive(Debug)]
pub struct Ramp {
    /// Draw the line to the runway: the player's setting.
    pub show_line: bool,
    /// The tier decides how many people are shown.
    pub tier: QualityTier,
    /// The end of the runway that the line leads to.
    pub end: RunwayEnd,
    /// Tell the pilot to slow down.
    pub too_fast: bool,
    field: Option<Pavement>,
    route: Option<(f64, Way, TaxiRoute)>,
    /// Everybody on the base, from the first frame of a flight on.
    crew: Option<Crew>,
    /// Seconds in the air, and the way back once it has landed.
    airborne_s: f64,
    back: Option<(RunwayEnd, Exit)>,
    /// Seconds of the taxi demo.
    demo_s: Option<f64>,
    /// The demo goes on into the air and back to the stand.
    trip: Option<Circuit>,
    /// Seconds that it has stood on the stand again.
    home_s: f64,
    lined_up: bool,
    /// Height of the field, for the demo, metres.
    elevation_m: f64,
}

impl Ramp {
    pub fn new(fields: &[Pavement]) -> Self {
        Self {
            show_line: true,
            tier: QualityTier::High,
            end: RunwayEnd::default(),
            too_fast: false,
            field: fields.first().copied(),
            route: None,
            crew: None,
            airborne_s: 0.0,
            back: None,
            demo_s: None,
            trip: None,
            home_s: 0.0,
            lined_up: false,
            elevation_m: 0.0,
        }
    }

    /// Another flight begins.
    pub fn reset(&mut self) {
        (self.crew, self.demo_s) = (None, None);
        (self.airborne_s, self.back) = (0.0, None);
        (self.trip, self.home_s, self.lined_up) = (None, 0.0, false);
        self.too_fast = false;
    }

    /// Whether the demo drives the jet.
    pub fn demo(&self) -> bool {
        self.demo_s.is_some()
    }

    /// What the crew is doing.
    #[cfg(test)]
    fn crew(&self) -> sortie_core::ramp::CrewState {
        self.crew.as_ref().map(Crew::state).unwrap_or_default()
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
        self.too_fast = taxis_too_fast(self.field.as_slice(), jet, self.too_fast);
        self.see_landing(jet, dt_s);
        self.plan(spec);
        let Some(field) = self.field else { return };
        let mut crew = match self.crew.take() {
            Some(c) => c,
            None => match parking_spot(&field, spec.aero.wingspan_m) {
                Some(spot) => Crew::new(&field, spot),
                None => return,
            },
        };
        let seen = self.jet(spec, jet, chocks, online);
        let far = seen.at_m.distance(DVec2::from(field.centre_m)) > FAR_M;
        if !far {
            crew.step(&field, &seen, dt_s);
        }
        if crew.state() == sortie_core::ramp::CrewState::ClearToTaxi {
            // Off again: the next way is out.
            (self.back, self.airborne_s) = (None, 0.0);
        }
        self.crew = Some(crew);
    }

    /// The jet as the crew sees it.
    fn jet(&self, spec: &AircraftSpec, jet: &AircraftState, chocks: bool, online: bool) -> Jet<'_> {
        let at = jet.render_pos_m();
        let [main, side, _] = spec.gear.main_r.contact_body_m;
        Jet {
            at_m: DVec2::new(at.x, at.z),
            heading_rad: jet.euler_rad().0,
            speed_mps: jet.vel_ned_mps.truncate().length(),
            on_ground: jet.gear.weight_on_wheels && !jet.gear.crashed,
            engine_runs: jet.engines().iter().any(|e| e.n2 > 0.4),
            chocks,
            half_span_m: 0.5 * spec.aero.wingspan_m,
            nose_m: spec.gear.nose.contact_body_m[0],
            main_m: (main, side),
            route: self.route.as_ref().map(|(_, _, r)| r),
            comes_in: self.back.is_some(),
            online,
        }
    }

    /// Notices a flight and its end, and chooses where to leave the runway.
    fn see_landing(&mut self, jet: &AircraftState, dt_s: f64) {
        if !jet.gear.weight_on_wheels {
            self.airborne_s += dt_s;
            self.back = None;
            return;
        }
        let Some(field) = self.field.filter(|_| self.airborne_s > FLOWN_S) else {
            if self.back.is_none() {
                self.airborne_s = 0.0;
            }
            return;
        };
        let at = jet.render_pos_m();
        if !field.on_runway(at.x, at.z) {
            return;
        }
        let heading = jet.euler_rad().0;
        let ahead = |e: RunwayEnd| (e.heading_rad(&field) - heading).cos();
        let run = if ahead(RunwayEnd::Near) > ahead(RunwayEnd::Far) {
            RunwayEnd::Near
        } else {
            RunwayEnd::Far
        };
        // Way to the middle, where the first link leaves the runway.
        let (_, along) = field.runway_space(at.x, at.z);
        let forward = (heading - field.heading_rad).cos().signum();
        let v = jet.vel_ned_mps.truncate().length();
        let needs = (v * v - TURN_OFF_MPS * TURN_OFF_MPS).max(0.0) / (2.0 * EASY_BRAKING_MPS2);
        let exit = if -along * forward > needs + 25.0 {
            Exit::Middle
        } else {
            Exit::Last
        };
        self.back = Some((run, exit));
    }

    /// The route for this jet, unless it is there already.
    fn plan(&mut self, spec: &AircraftSpec) -> Option<&TaxiRoute> {
        let span = spec.aero.wingspan_m;
        let way = self
            .back
            .map_or(Way::Out(self.end), |(r, e)| Way::Back(r, e));
        if !matches!(&self.route, Some((s, w, _)) if *s == span && *w == way) {
            let field = self.field?;
            let spot = parking_spot(&field, span)?;
            let route = match way {
                Way::Out(end) => taxi_route(&field, &spot, end),
                Way::Back(run, exit) => arrival_route(&field, &spot, run, exit),
            };
            self.route = Some((span, way, route));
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
            || (field.on_runway(at.x, at.z)
                && (self.back.is_none() || jet.vel_ned_mps.truncate().length() > ROLLED_OUT_MPS));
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
        let props = self.crew.as_ref().map(|c| {
            let seen = self.jet(spec, jet, false, false);
            c.props(self.tier, &seen, |x, z| terrain.height_at(x, z))
        });
        RampScene {
            line: self.line(spec, jet, terrain),
            props: props.unwrap_or_default(),
            light: Some(OwnLight {
                setting: lamp,
                position_rel_m: (jet.render_pos_m() - eye_m).as_vec3(),
                rotation: frames::sim_quat_to_render_gltf(jet.att),
                gear_down: jet.gear.deploy as f32,
                reheat: jet.engine.afterburner as f32,
                agl_m: jet.agl_m as f32,
            }),
        }
    }

    /// The people of the base, seen from `eye_m`.
    pub fn people(&self, terrain: &Terrain, eye_m: DVec3) -> Vec<PersonInstance> {
        let crew = self.crew.as_ref();
        crew.map_or_else(Vec::new, |c| {
            c.people(self.tier, eye_m, |x, z| terrain.height_at(x, z))
        })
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
        self.elevation_m = elevation_m;
        self.demo_s = Some(if start_m > 0.0 { DEMO_S[1] } else { 0.0 });
        Some(jet)
    }

    /// Lets the demo take off, fly round the field and come back.
    pub fn fly_round(&mut self) {
        self.trip = Some(Circuit::new(self.end));
    }

    /// The demo's driver has the controls, and the mouse has not.
    pub fn drives(&self) -> bool {
        self.demo_s.is_some()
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
        if let (Some(pilot), Some(field), true) = (&mut self.trip, &self.field, t > DEMO_S[1]) {
            let at = jet.render_pos_m();
            let speed = jet.vel_ned_mps.length();
            let on_runway = field.on_runway(at.x, at.z);
            let mut inputs = if self.back.is_some() && (speed < TAKE_OVER_MPS || !on_runway) {
                drive(spec, jet, route)
            } else if on_runway || !jet.gear.weight_on_wheels {
                let lines_up = self.back.is_none()
                    && jet.gear.weight_on_wheels
                    && speed < TAKE_OVER_MPS
                    && pilot.leg() == Leg::TakeOff
                    && !self.lined_up;
                if lines_up {
                    let c = drive(spec, jet, route);
                    self.lined_up = c.brake_l >= 1.0 && speed < 0.05;
                    c
                } else {
                    pilot.fly(spec, field, self.elevation_m, jet)
                }
            } else {
                drive(spec, jet, route)
            };
            if self.back.is_some() && !on_runway && speed < 0.05 && inputs.brake_l >= 1.0 {
                self.home_s += dt_s;
            }
            // The brakes hold it until the crew has put the chocks in.
            inputs.panel.turn(Switch::Chocks, self.home_s > HOME_S);
            inputs
                .panel
                .set_landing_light(if jet.gear.weight_on_wheels {
                    LandingLight::Taxi
                } else {
                    LandingLight::Landing
                });
            return Some(inputs);
        }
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
        inputs.panel.turn(Switch::Chocks, t < DEMO_S[0]);
        inputs.panel.set_landing_light(LandingLight::Taxi);
        Some(inputs)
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
    fn the_demo_waits_for_the_crew_and_then_drives() {
        let (_, spec, mut ramp) = sierra();
        let jet = at(&mut ramp, &spec, 0.0);
        let mut seen = Vec::new();
        for i in 0..230 {
            let c = ramp.demo_inputs(&spec, &jet, 0.1).expect("demo");
            assert_eq!(c.brake_l >= 1.0, i < 200 - 1, "{i}");
            ramp.step(&spec, &jet, c.panel.on(Switch::Chocks), false, 0.1);
            if seen.last() != Some(&ramp.crew()) {
                seen.push(ramp.crew());
            }
        }
        use sortie_core::ramp::CrewState::{ChocksIn, ChocksOut, ClearToTaxi};
        assert_eq!(seen, [ChocksIn, ChocksOut, ClearToTaxi]);
    }
}
