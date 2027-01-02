//! The crew with real jets that are driven along the real routes.

use std::path::PathBuf;

use sortie_core::airfield::Layout;
use sortie_core::solids::{PARKED_TURN_RAD, Solid, base};
use sortie_render::people::motion::balls_m;
use sortie_sim::SIM_DT_S;
use sortie_sim::aircraft::{AircraftSpec, AircraftState, ControlInputs};
use sortie_sim::airfield::{Exit, RunwayEnd, arrival_route, parking_spot, taxi_route};
use sortie_sim::combat::{CombatWorld, PlayerCombatCommands};
use sortie_sim::solids::Hull;
use sortie_sim::taxi_driver::drive;

use super::*;

const JETS: [&str; 7] = ["f16c", "f15c", "fa18c", "f22a", "f35a", "tejas", "xf15"];

fn spec(id: &str) -> AircraftSpec {
    let dir: PathBuf = [env!("CARGO_MANIFEST_DIR"), "../../data/aircraft"]
        .iter()
        .collect();
    AircraftSpec::load(&dir.join(id).join("aircraft.ron")).expect("spec")
}

/// Sierra's runway.
fn field() -> Pavement {
    Pavement {
        centre_m: [9840.0, 7680.0],
        heading_rad: 340f64.to_radians(),
        half_length_m: 1500.0,
        half_width_m: 22.5,
        layout: Layout::Standard,
    }
}

/// Srinagar's, where the base is arranged in another way.
fn srinagar() -> Pavement {
    Pavement::new([-10_038.3, 5_000.7], 136.05, 3_685.0, 45.0).with_layout(Layout::Srinagar)
}

struct Trip {
    field: Pavement,
    spec: AircraftSpec,
    world: CombatWorld,
    route: TaxiRoute,
    comes_in: bool,
    chocks: bool,
    crew: Crew,
    /// What the marshaller did, in order, and when.
    signals: Vec<(f64, Act)>,
    states: Vec<CrewState>,
    time_s: f64,
}

impl Trip {
    fn new(id: &str, route: impl Fn(&Pavement, &ParkingSpot) -> TaxiRoute, comes_in: bool) -> Self {
        Self::at(field(), id, route, comes_in)
    }

    fn at(
        f: Pavement,
        id: &str,
        route: impl Fn(&Pavement, &ParkingSpot) -> TaxiRoute,
        comes_in: bool,
    ) -> Self {
        let spec = spec(id);
        let spot = parking_spot(&f, spec.aero.wingspan_m).expect("spot");
        let route = route(&f, &spot);
        let first = route.points[0];
        let [x, z] = first.ground_m;
        let state = AircraftState::on_runway(&spec, x, z, 0.0, first.heading_rad, 0.9);
        let mut world = CombatWorld::new(spec.clone(), state, 5);
        world.set_airfields(vec![f]);
        Self {
            field: f,
            spec,
            world,
            route,
            comes_in,
            chocks: !comes_in,
            crew: Crew::new(&f, spot),
            signals: Vec::new(),
            states: Vec::new(),
            time_s: 0.0,
        }
    }

    fn state(&self) -> &AircraftState {
        &self.world.player().state
    }

    /// One tick; nobody may be hit, and no foot may slide.
    fn tick(&mut self, inputs: &ControlInputs) {
        let none = PlayerCombatCommands::default();
        self.world.step_tick(inputs, &none, &|_, _| 0.0, SIM_DT_S);
        self.time_s += SIM_DT_S;
        let st = &self.world.player().state;
        let at = st.render_pos_m();
        let g = &self.spec.gear;
        let jet = Jet {
            at_m: DVec2::new(at.x, at.z),
            heading_rad: st.euler_rad().0,
            speed_mps: st.vel_ned_mps.truncate().length(),
            on_ground: true,
            engine_runs: true,
            chocks: self.chocks,
            half_span_m: 0.5 * self.spec.aero.wingspan_m,
            nose_m: g.nose.contact_body_m[0],
            main_m: (g.main_r.contact_body_m[0], g.main_r.contact_body_m[1]),
            route: Some(&self.route),
            comes_in: self.comes_in,
            online: false,
        };
        self.crew.step(&self.field, &jet, SIM_DT_S);
        self.keeps_clear(&jet);
        let act = self.crew.people[MARSHALLER].walker.act();
        if self.signals.last().map(|s| s.1) != Some(act) {
            self.signals.push((self.time_s, act));
        }
        if self.states.last() != Some(&self.crew.state()) {
            self.states.push(self.crew.state());
        }
    }

    /// Nobody touches a jet that rolls, with a hand's width to spare.
    fn keeps_clear(&self, jet: &Jet<'_>) {
        if jet.speed_mps < 0.5 {
            return;
        }
        let at = (jet.at_m - self.crew.centre).as_vec2();
        let h = jet.heading_rad as f32;
        for (k, p) in self.crew.people.iter().enumerate() {
            let d = p.walker.at - at;
            if d.length() > 14.0 {
                continue;
            }
            let (ahead, side) = (d.dot(forward(h)), d.dot(Vec2::new(h.cos(), h.sin())));
            for b in Hull::of(&self.spec).boxes {
                let (c, half) = (b.centre_m, b.half_m);
                let out = Vec2::new(
                    (ahead - c[0] as f32).abs() - half[0] as f32,
                    (side - c[1] as f32).abs() - half[1] as f32,
                );
                assert!(
                    out.max_element() > 0.5,
                    "{}: person {k} is {out} m from the jet at {:.1} s in {:?}",
                    self.spec.id,
                    self.time_s,
                    self.crew.state()
                );
            }
        }
    }

    fn wait(&mut self, seconds: f64) {
        let brakes = ControlInputs {
            throttle: 0.0,
            gear_down: true,
            brake_l: 1.0,
            brake_r: 1.0,
            ..ControlInputs::default()
        };
        for _ in 0..(seconds / SIM_DT_S) as usize {
            self.tick(&brakes);
        }
    }

    fn drive_until(&mut self, most_s: f64, done: impl Fn(&Self) -> bool) {
        let from = self.time_s;
        while !done(self) {
            let inputs = drive(&self.spec, self.state(), &self.route);
            self.tick(&inputs);
            assert!(
                self.time_s - from < most_s,
                "{}: {:?}",
                self.spec.id,
                self.signals
            );
        }
    }

    fn acts(&self) -> Vec<Act> {
        self.signals.iter().map(|s| s.1).collect()
    }
}

/// Every kind of jet at once, each on its own thread.
fn every_jet(check: impl Fn(&'static str) + Sync) {
    std::thread::scope(|s| {
        for id in JETS {
            let check = &check;
            s.spawn(move || check(id));
        }
    });
}

fn departure(field: Pavement, end: RunwayEnd, turn: Act) {
    every_jet(|id| {
        let mut t = Trip::at(field, id, |f, s| taxi_route(f, s, end), false);
        t.wait(8.0);
        assert_eq!(t.crew.state(), ChocksIn);
        assert_eq!(t.crew.chocks, [Chocks::Wheel; 2]);
        t.chocks = false;
        t.wait(14.0);
        assert_eq!(t.crew.state(), ClearToTaxi, "{id}");
        assert_eq!(t.crew.chocks, [Chocks::Hand; 2]);
        t.drive_until(90.0, |t| t.crew.state() == Away);
        t.wait(45.0);
        let acts = t.acts();
        let find = |a: Act| acts.iter().position(|b| *b == a);
        let (come, turns, salute) = (find(Act::ComeAhead), find(turn), find(Act::Salute));
        assert!(
            come.is_some() && come < turns && turns < salute,
            "{id}: {acts:?}"
        );
        assert!(
            find(Act::Stop).is_none(),
            "{id} keeps to its line: {acts:?}"
        );
        use CrewState::{Away, ChocksIn, ChocksOut, ClearToTaxi};
        assert_eq!(t.states, [ChocksIn, ChocksOut, ClearToTaxi, Away]);
        for k in 0..4 {
            let w = &t.crew.people[k].walker;
            assert!(w.at.distance(t.crew.rest(k)) < 0.1, "{id}: {k} is not back");
        }
    });
}

#[test]
fn a_departure_to_the_near_end() {
    departure(field(), RunwayEnd::Near, Act::TurnLeft);
}

#[test]
fn a_departure_from_srinagar() {
    departure(srinagar(), RunwayEnd::Near, Act::TurnLeft);
}

#[test]
fn a_departure_to_the_far_end() {
    departure(field(), RunwayEnd::Far, Act::TurnRight);
}

fn arrival(field: Pavement, run: RunwayEnd, exit: Exit) {
    every_jet(|id| {
        let mut t = Trip::at(field, id, |f, s| arrival_route(f, s, run, exit), true);
        t.drive_until(420.0, |t| t.crew.state() == CrewState::Stopped);
        let end = t.route.points[t.route.points.len() - 1];
        let at = t.state().render_pos_m();
        let off = DVec2::new(at.x, at.z).distance(DVec2::from(end.ground_m));
        assert!(off < 4.5, "{id} stands {off:.1} m from its place");
        t.wait(7.0);
        let acts = t.acts();
        for a in [Act::ThisBay, Act::ComeAhead, Act::Stop, Act::Salute] {
            assert!(acts.contains(&a), "{id}: no {a:?} in {acts:?}");
        }
        t.chocks = true;
        t.wait(22.0);
        assert_eq!(t.crew.state(), CrewState::ChocksIn);
        assert_eq!(t.crew.chocks, [Chocks::Wheel; 2], "{id}");
        // And off again without another flight.
        t.chocks = false;
        t.wait(22.0);
        assert_eq!(t.crew.state(), CrewState::ClearToTaxi, "{id}");
    });
}

#[test]
fn an_arrival_by_the_middle() {
    arrival(field(), RunwayEnd::Near, Exit::Middle);
}

#[test]
fn an_arrival_by_the_middle_from_the_other_side() {
    arrival(field(), RunwayEnd::Far, Exit::Middle);
}

#[test]
fn an_arrival_at_srinagar() {
    arrival(srinagar(), RunwayEnd::Near, Exit::Middle);
}

#[test]
fn an_arrival_by_the_last_link() {
    arrival(field(), RunwayEnd::Near, Exit::Last);
}

#[test]
fn an_arrival_by_the_last_link_from_the_other_side() {
    arrival(field(), RunwayEnd::Far, Exit::Last);
}

#[test]
fn a_jet_that_is_too_fast_or_lost_is_told_so() {
    let mut t = Trip::new("f16c", |f, s| taxi_route(f, s, RunwayEnd::Near), false);
    t.wait(6.0);
    t.chocks = false;
    t.wait(14.0);
    // Full power straight ahead, then across the taxiway.
    let go = ControlInputs {
        throttle: 0.8,
        gear_down: true,
        ..ControlInputs::default()
    };
    for _ in 0..(9.0 / SIM_DT_S) as usize {
        t.tick(&go);
    }
    let acts = t.acts();
    assert!(acts.contains(&Act::SlowDown), "{acts:?}");
    assert!(
        acts.contains(&Act::Stop) || acts.contains(&Act::TurnLeft),
        "{acts:?}"
    );
}

#[test]
fn people_run_from_a_jet_that_comes_at_them() {
    // Across the apron, over the place of everybody near the stands.
    for (across, along, turn) in [
        (195.0, -95.0, 0.0),
        (172.0, 95.0, 180.0),
        (150.0, 2.0, 95.0),
    ] {
        let mut t = Trip::new("f15c", |f, s| taxi_route(f, s, RunwayEnd::Near), false);
        let f = field();
        let [x, z] = f.world_xz(across, along);
        let heading = f.heading_rad + f64::to_radians(turn);
        let mut st = AircraftState::on_runway(&t.spec, x, z, 0.0, heading, 0.9);
        st.vel_ned_mps = st.att * DVec3::new(5.0, 0.0, 0.0);
        t.world.player_mut().state = st;
        t.world.set_airfields(Vec::new());
        t.chocks = false;
        for _ in 0..(16.0 / SIM_DT_S) as usize {
            let speed = t.state().vel_ned_mps.length();
            let hold = ControlInputs {
                throttle: if speed < 5.0 { 0.25 } else { 0.0 },
                brake_l: ((speed - 5.2) * 0.3).clamp(0.0, 1.0),
                brake_r: ((speed - 5.2) * 0.3).clamp(0.0, 1.0),
                gear_down: true,
                ..ControlInputs::default()
            };
            t.tick(&hold);
        }
    }
}

/// Inside something solid that is not high above the head.
fn inside(s: &Solid, (across, along): (f32, f32), room: f64) -> bool {
    let d = DVec2::new(
        f64::from(across) - s.centre_m.0,
        f64::from(along) - s.centre_m.1,
    );
    let (sin, cos) = s.turn_rad.sin_cos();
    let (x, y) = (d.x * cos + d.y * sin, d.y * cos - d.x * sin);
    let turned = x.abs() < s.half_m.0 + room && y.abs() < s.half_m.1 + room;
    turned && s.height_m.0 < 1.9 && s.height_m.1 > 0.15
}

#[test]
fn nobody_walks_through_anything() {
    nobody_walks_through_anything_at(field());
}

#[test]
fn nobody_walks_through_anything_at_srinagar() {
    nobody_walks_through_anything_at(srinagar());
}

/// In runway space, where the layout has put both people and things.
fn nobody_walks_through_anything_at(f: Pavement) {
    let solids: Vec<Solid> = (base().into_iter())
        .map(|s| Solid {
            centre_m: f.layout.placed(s.centre_m),
            ..s
        })
        .collect();
    let placed = |(across, along): (f32, f32)| {
        let (a, l) = f.layout.placed((f64::from(across), f64::from(along)));
        (a as f32, l as f32)
    };
    let centre = DVec2::from(f.centre_m);
    let near = |s: &&Solid, p: (f32, f32)| {
        (s.centre_m.0 - f64::from(p.0)).hypot(s.centre_m.1 - f64::from(p.1)) < 60.0
    };
    let mut hits = Vec::new();
    for (who, r) in ROUNDS.iter().enumerate() {
        for (k, a) in r.stops.iter().enumerate() {
            let b = r.stops[(k + 1) % r.stops.len()];
            let (from, to) = (placed(a.at_m), placed(b.at_m));
            for i in 0..=40 {
                let t = i as f32 / 40.0;
                let p = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
                if let Some(s) = (solids.iter().filter(|s| near(s, p))).find(|s| inside(s, p, 0.28))
                {
                    hits.push(format!("{who} from stop {k} at {p:?}: {:?}", s.centre_m));
                    break;
                }
                // The parked jets are of the player's kind.
                let [x, z] = f.world_xz(f64::from(p.0), f64::from(p.1));
                for stand in sortie_core::airfield::PARKED_STANDS {
                    let (sa, sl) = sortie_core::airfield::stand_m(stand);
                    let heading = f.heading_rad + PARKED_TURN_RAD;
                    let d = DVec2::new(x, z) - DVec2::from(f.base_xz(sa, sl));
                    let (sin, cos) = heading.sin_cos();
                    let (ahead, side) = (d.x * sin - d.y * cos, d.x * cos + d.y * sin);
                    for id in JETS {
                        let jet = spec(id);
                        let ground = jet.gear.main_l.contact_body_m[2];
                        for b in Hull::of(&jet).boxes {
                            // Down is positive: how high its underside is.
                            let under = ground - b.centre_m[2] - b.half_m[2];
                            if under < 1.5
                                && (ahead - b.centre_m[0]).abs() < b.half_m[0] + 0.15
                                && (side - b.centre_m[1]).abs() < b.half_m[1] + 0.15
                            {
                                hits.push(format!("{who} from stop {k} at {p:?}: {id} on {stand}"));
                            }
                        }
                    }
                }
            }
        }
    }
    hits.dedup();
    assert!(hits.is_empty(), "{}", hits.join("\n"));
    let crew = Crew::new(&f, parking_spot(&f, 13.0).expect("spot"));
    for k in 0..4 {
        let at = centre + crew.rest(k).as_dvec2();
        let (across, along) = f.runway_space(at.x, at.y);
        let p = (across as f32, along as f32);
        let hit = solids.iter().find(|s| inside(s, p, 0.3));
        assert!(hit.is_none(), "{k} rests at {p:?} in {hit:?}");
    }
}

#[test]
fn rounds_go_on_and_no_foot_slides() {
    let mut t = Trip::new("f16c", |f, s| taxi_route(f, s, RunwayEnd::Near), false);
    let f = field();
    let far = Jet {
        at_m: DVec2::ZERO,
        heading_rad: 0.0,
        speed_mps: 0.0,
        on_ground: true,
        engine_runs: false,
        chocks: false,
        half_span_m: 5.0,
        nose_m: 4.0,
        main_m: (-0.5, 1.2),
        route: None,
        comes_in: false,
        online: false,
    };
    let mut seen = vec![0_usize; ROUNDS.len()];
    let mut before: Vec<Option<[(Vec2, bool); 2]>> = vec![None; t.crew.people.len()];
    let mut worst = 0.0_f32;
    for i in 0..(150.0 / TICK_S) as usize {
        t.crew.step(&f, &far, f64::from(TICK_S) + 1e-9);
        for (k, p) in t.crew.people.iter().enumerate() {
            if let Some((_, stop)) = p.round {
                seen[k - 4] = seen[k - 4].max(stop);
            }
            // Poses of a few people in every fourth tick are plenty.
            if (i + k) % 4 != 0 || k % 3 != 0 || p.walker.act_s() < 1.4 && !p.walker.walks() {
                before[k] = None;
                continue;
            }
            let w = &p.walker;
            let balls = balls_m(w.look, &w.motion().pose(w.look));
            let left = Vec2::new(-w.heading.cos(), -w.heading.sin());
            let now = [0, 1].map(|n| {
                let at = w.at + left * balls[n].x + forward(w.heading) * balls[n].z;
                (at, w.soles()[n].1 && !w.act().kneels())
            });
            if let Some(was) = before[k] {
                for (a, b) in was.iter().zip(now) {
                    if a.1 && b.1 {
                        worst = worst.max(a.0.distance(b.0));
                    }
                }
            }
            before[k] = Some(now);
        }
    }
    for (k, r) in ROUNDS.iter().enumerate() {
        assert_eq!(seen[k], r.stops.len() - 1, "{k} got stuck");
    }
    assert!(worst < 0.006, "a foot slides {worst} m in 1/30 s");
}

#[test]
fn the_same_flight_meets_the_same_people() {
    let run = |frame_s: f64| {
        let mut t = Trip::new("f16c", |f, s| taxi_route(f, s, RunwayEnd::Near), false);
        t.wait(0.1);
        let st = *t.state();
        let at = st.render_pos_m();
        let jet = Jet {
            at_m: DVec2::new(at.x, at.z),
            heading_rad: st.euler_rad().0,
            speed_mps: 0.0,
            on_ground: true,
            engine_runs: true,
            chocks: true,
            half_span_m: 5.0,
            nose_m: 4.0,
            main_m: (-0.5, 1.2),
            route: Some(&t.route),
            comes_in: false,
            online: false,
        };
        for _ in 0..(20.0 / frame_s).round() as usize {
            t.crew.step(&field(), &jet, frame_s);
        }
        t.crew
            .people
            .iter()
            .map(|p| p.walker.at)
            .collect::<Vec<_>>()
    };
    for (a, b) in run(1.0 / 60.0).into_iter().zip(run(1.0 / 144.0)) {
        assert!(a.distance(b) < 0.03, "{a} {b}");
    }
}
