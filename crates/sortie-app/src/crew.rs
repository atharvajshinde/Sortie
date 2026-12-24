//! The people of the airbase at work.
//!
//! Scenery on the player's own machine: nothing here reaches the simulation
//! or the network, and nothing is random, so the same flight always meets the
//! same people. The first four look after the player's jet and follow
//! [`CrewState`]; the others have rounds of their own ([`rounds`]). All of
//! them step out of the way of the player's jet.

mod guide;
mod rounds;
mod walker;

use glam::{DVec2, DVec3, Vec2, Vec3};
use sortie_core::ramp::CrewState;
use sortie_render::QualityTier;
use sortie_render::people::motion::{Act, KNEEL_S};
use sortie_render::people::{Look, PersonInstance, PersonPose};
use sortie_render::ramp::{Prop, PropKind};
use sortie_sim::airfield::{ParkingSpot, TaxiRoute};
use sortie_sim::gear::Pavement;

use self::guide::Seen;
use self::rounds::{ROUNDS, Round};
use self::walker::{Walker, forward, heading_of};

/// People move in steps of this length, whatever the frame rate, seconds.
const TICK_S: f32 = 1.0 / 120.0;
/// Nobody catches up on more than this after a pause, seconds.
const MOST_S: f32 = 0.25;
/// Room beside the wingtips that people keep, metres.
const ROOM_M: f32 = 1.8;
/// People look this far ahead of a rolling jet, seconds and at least metres.
const LOOK_AHEAD: (f32, f32) = (8.0, 14.0);
/// A rolling jet is worth a look within this distance, metres.
const WATCH_M: f32 = 110.0;
/// Slower than this a jet stands, m/s.
const STILL_MPS: f32 = 0.3;
/// Between the player's stand and its neighbours, metres from its middle.
const LANE_M: f32 = 11.0;
/// The jet is gone when it is this far from its stand, metres.
const GONE_M: f32 = 160.0;

/// The player's jet as the crew sees it.
#[derive(Debug, Clone, Copy)]
pub struct Jet<'a> {
    /// Its centre of gravity over the ground, `(x, z)` of the render world.
    pub at_m: DVec2,
    pub heading_rad: f64,
    pub speed_mps: f64,
    pub on_ground: bool,
    pub engine_runs: bool,
    /// The switch.
    pub chocks: bool,
    pub half_span_m: f64,
    /// Nosewheel and main wheels ahead of the centre of gravity, and the main
    /// wheels beside it.
    pub nose_m: f64,
    pub main_m: (f64, f64),
    /// The way it should go, and whether that ends on the stand.
    pub route: Option<&'a TaxiRoute>,
    pub comes_in: bool,
    /// Others are on the field: there is no crew for this jet.
    pub online: bool,
}

/// Where a pair of chocks is.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Chocks {
    Wheel,
    Hand,
}

/// What somebody was told to do last.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Order {
    goal: Vec2,
    act: Act,
    /// Out of the way of the jet; the real work goes on later.
    dodges: bool,
}

#[derive(Debug, Clone)]
struct Person {
    walker: Walker,
    order: Option<Order>,
    /// The round they are on, and the stop they are at or walk to.
    round: Option<(&'static Round, usize)>,
}

const CHIEF: usize = 0;
const MARSHALLER: usize = 1;
const HANDLERS: [usize; 2] = [2, 3];

/// Everybody on the base.
#[derive(Debug)]
pub struct Crew {
    centre: DVec2,
    people: Vec<Person>,
    state: CrewState,
    for_s: f32,
    /// The stand they work at.
    spot: ParkingSpot,
    chocks: [Chocks; 2],
    signal: (Act, f32),
    /// The chocks were put in after a flight, not before one.
    returned: bool,
    owed_s: f32,
}

impl Crew {
    /// Everybody at their places on a field whose stand for the player is
    /// `spot`.
    pub fn new(field: &Pavement, spot: ParkingSpot) -> Self {
        let centre = DVec2::from(field.centre_m);
        let looks = [
            Look::CrewChief,
            Look::Marshaller,
            Look::Mechanic,
            Look::Technician,
        ];
        let mut crew = Self {
            centre,
            people: Vec::new(),
            state: CrewState::Away,
            for_s: 0.0,
            spot,
            chocks: [Chocks::Hand; 2],
            signal: (Act::Idle, 0.0),
            returned: false,
            owed_s: 0.0,
        };
        let face = spot.heading_rad as f32;
        for (k, look) in looks.into_iter().enumerate() {
            let walker = Walker::new(look, crew.rest(k), face, rest_act(k), seed(k));
            crew.people.push(Person {
                walker,
                order: None,
                round: None,
            });
        }
        for (k, round) in ROUNDS.iter().enumerate() {
            let stop = round.stops[0];
            let at = place(field, centre, stop.at_m);
            let heading = field.heading_rad as f32 + stop.turn_deg.to_radians();
            crew.people.push(Person {
                walker: Walker::new(round.look, at, heading, stop.act, seed(k + 4)),
                order: None,
                round: Some((round, 0)),
            });
        }
        crew
    }

    pub fn state(&self) -> CrewState {
        self.state
    }

    /// The place `ahead` and `right` of the stand, metres.
    fn on_stand(&self, ahead: f32, right: f32) -> Vec2 {
        let h = self.spot.heading_rad as f32;
        let at = (DVec2::from(self.spot.ground_m) - self.centre).as_vec2();
        at + forward(h) * ahead + Vec2::new(h.cos(), h.sin()) * right
    }

    /// The other way round: `(ahead, right)`.
    fn seen_from_stand(&self, p: Vec2) -> Vec2 {
        let h = self.spot.heading_rad as f32;
        let d = p - self.on_stand(0.0, 0.0);
        Vec2::new(d.dot(forward(h)), d.dot(Vec2::new(h.cos(), h.sin())))
    }

    /// Where the crew waits when there is no jet to look after: behind the
    /// stand, and the marshaller in front beside it, soon in place. All of
    /// it is out of the way of a jet that comes in.
    fn rest(&self, who: usize) -> Vec2 {
        let (ahead, right) = [(-20.5, -5.4), (9.0, -LANE_M), (-21.9, -5.0), (-21.6, -3.6)][who];
        self.on_stand(ahead, right)
    }

    fn enter(&mut self, state: CrewState) {
        (self.state, self.for_s) = (state, 0.0);
    }

    /// Follows the jet for one frame.
    pub fn step(&mut self, field: &Pavement, jet: &Jet<'_>, dt_s: f64) {
        self.owed_s = (self.owed_s + dt_s as f32).min(MOST_S);
        while self.owed_s >= TICK_S {
            self.owed_s -= TICK_S;
            self.tick(field, jet);
        }
    }

    fn tick(&mut self, field: &Pavement, jet: &Jet<'_>) {
        self.for_s += TICK_S;
        self.signal.1 += TICK_S;
        self.follow(jet);
        let at = (jet.at_m - self.centre).as_vec2();
        let path = self.path(jet);
        let clear = jet.half_span_m as f32 + ROOM_M;
        let rolls = jet.on_ground && jet.speed_mps as f32 > STILL_MPS;
        let near = |p: Vec2| p.distance(at) < WATCH_M;
        for k in 0..self.people.len() {
            let p = self.people[k].walker.at;
            let blocked = rolls && beside(&path, p).0 < clear;
            if blocked {
                self.dodge(k, &path, clear);
            } else if k < 4 {
                self.work(k, jet);
            } else {
                self.walk_round(k, field);
            }
            let person = &mut self.people[k];
            let w = &mut person.walker;
            // Waits at the edge of the jet's way instead of crossing it.
            let soon = w.at + (w.goal() - w.at).clamp_length_max(3.0);
            w.halt = rolls && !blocked && w.walks() && beside(&path, soon).0 < clear;
            let cockpit = Vec3::new(at.x, 2.6, at.y);
            let looks = near(w.at) && (rolls || (k < 4 && self.state.present()));
            w.watch(looks.then_some(cockpit));
            // Room for the head under a wing.
            let h = jet.heading_rad as f32;
            let d = w.at - at;
            let (ahead, side) = (d.dot(forward(h)), d.dot(Vec2::new(h.cos(), h.sin())));
            w.bend_down =
                jet.on_ground && ahead.abs() < 8.0 && side.abs() < jet.half_span_m as f32 + 0.4;
            w.step(TICK_S);
        }
    }

    /// Where the jet will be soon: along its line, or straight ahead if it
    /// is not on it.
    fn path(&self, jet: &Jet<'_>) -> Vec<Vec2> {
        let rel = |p: DVec2| (p - self.centre).as_vec2();
        let ahead_m = (jet.speed_mps as f32 * LOOK_AHEAD.0).max(LOOK_AHEAD.1);
        let mut out = vec![rel(jet.at_m)];
        let on_line = jet.route.and_then(|r| {
            let place = r.nearest(jet.at_m.x, jet.at_m.y)?;
            let along = (r.at(place.distance_m)?.heading_rad - jet.heading_rad).cos();
            (place.right_m.abs() < 5.0 && along > 0.7).then_some((r, place.distance_m))
        });
        let steps = (ahead_m / 4.0).ceil() as usize;
        for i in 1..=steps {
            let d = f64::from(ahead_m) * i as f64 / steps as f64;
            match on_line {
                Some((r, from)) => {
                    let d = (from + d).min(r.length_m());
                    out.extend(r.at(d).map(|p| rel(DVec2::from(p.ground_m))));
                }
                None => {
                    let (s, c) = jet.heading_rad.sin_cos();
                    out.push(rel(jet.at_m + DVec2::new(s, -c) * d));
                }
            }
        }
        out
    }

    /// Goes to the nearest place beside the jet's way.
    fn dodge(&mut self, who: usize, path: &[Vec2], clear: f32) {
        let p = &mut self.people[who];
        let runs = p.order.is_some_and(|o| o.dodges) && p.walker.walks();
        if runs && beside(path, p.walker.goal()).0 > clear {
            return;
        }
        let (_, nearest) = beside(path, p.walker.at);
        let way = (path.last().copied().unwrap_or(nearest) - path[0]).normalize_or(Vec2::X);
        let away = (p.walker.at - nearest).normalize_or(way.perp());
        // The nearer side first; the other one if the way turns towards it.
        let goal = [away, -away, way.perp(), -way.perp()]
            .into_iter()
            .map(|d| nearest + d * (clear + 1.2))
            .find(|g| beside(path, *g).0 > clear)
            .unwrap_or(nearest + away * (clear + 1.2));
        let act = p.walker.act_after();
        p.walker.go(&[goal], p.walker.heading, act);
        p.walker.hurry();
        p.order = Some(Order {
            goal,
            act,
            dodges: true,
        });
    }

    /// Has somebody of the jet's crew do something at a place.
    fn order(&mut self, who: usize, goal: Vec2, heading: f32, act: Act) {
        let was = self.people[who].order;
        let there = was.is_some_and(|o| !o.dodges && o.goal.distance(goal) < 0.05);
        if there && was.is_some_and(|o| o.act == act) {
            self.people[who].walker.face(heading);
            return;
        }
        let way = if there && !self.people[who].walker.walks() {
            Vec::new()
        } else {
            self.way(self.people[who].walker.at, goal)
        };
        let person = &mut self.people[who];
        person.order = Some(Order {
            goal,
            act,
            dodges: false,
        });
        if way.is_empty() {
            person.walker.act_facing(act, heading);
        } else {
            person.walker.go(&way, heading, act);
            if self.state == CrewState::Receiving {
                person.walker.hurry();
            }
        }
    }

    /// A way round the jets on the stands: between them if need be.
    fn way(&self, from: Vec2, to: Vec2) -> Vec<Vec2> {
        let (a, b) = (self.seen_from_stand(from), self.seen_from_stand(to));
        let row = |ahead: f32| -> i32 { i32::from(ahead > 11.0) - i32::from(ahead < -13.0) };
        let same_side = a.y.signum() == b.y.signum();
        if row(a.x) == row(b.x) && (row(a.x) != 0 || same_side) {
            return vec![to];
        }
        let side = if row(b.x) == 0 { b.y } else { a.y };
        let lane = LANE_M.copysign(side);
        let mut way = Vec::new();
        for ahead in [a.x, b.x] {
            let p = Vec2::new(ahead, lane);
            // Straight into the lane, unless a jet stands there.
            if p.distance(a) > 0.5 && p.distance(b) > 0.5 {
                way.push(self.on_stand(p.x, p.y));
            }
        }
        way.push(to);
        way
    }

    /// What comes next for the crew of the player's jet.
    fn follow(&mut self, jet: &Jet<'_>) {
        use CrewState::{Away, ChocksIn, ChocksOut, ClearToTaxi, Receiving, Stopped};
        let gone = jet.at_m.distance(DVec2::from(self.spot.ground_m)) as f32 > GONE_M;
        let still = (jet.speed_mps as f32) < STILL_MPS;
        if jet.online {
            if self.state != Away {
                self.enter(Away);
            }
            return;
        }
        let held = jet.chocks && jet.on_ground && still;
        match self.state {
            Away if held => {
                // A flight begins: everybody is there and the chocks are in.
                self.start(jet);
            }
            Away if jet.comes_in && jet.on_ground => self.enter(Receiving),
            Receiving if !jet.on_ground || !jet.comes_in => self.enter(Away),
            Receiving if self.signal.0 == Act::Stop && still && !gone => {
                let left = jet.route.map_or(0.0, |r| left_m(r, jet));
                if left < 4.0 {
                    self.returned = true;
                    self.enter(Stopped);
                }
            }
            Stopped if held => self.enter(ChocksIn),
            ChocksIn if !jet.chocks => {
                self.returned = false;
                self.enter(ChocksOut);
            }
            ChocksOut if self.wheels_free(jet) || !still => {
                self.chocks = [Chocks::Hand; 2];
                self.enter(ClearToTaxi);
            }
            ChocksIn | ChocksOut | ClearToTaxi | Stopped if gone || !jet.on_ground => {
                self.returned = false;
                self.enter(Away);
            }
            _ => {}
        }
    }

    /// Puts the crew where it is when the pilot climbs in.
    fn start(&mut self, jet: &Jet<'_>) {
        self.spot = ParkingSpot {
            ground_m: jet.at_m.to_array(),
            heading_rad: jet.heading_rad,
            ..self.spot
        };
        self.chocks = [Chocks::Wheel; 2];
        self.returned = false;
        self.enter(CrewState::ChocksIn);
        for k in 0..4 {
            let (goal, heading, act) = self.task(k, jet);
            let w = &mut self.people[k].walker;
            *w = Walker::new(w.look, goal, heading, act, w.seed);
            self.people[k].order = None;
        }
    }

    /// Both pairs of chocks are off the wheels and nobody is near them.
    fn wheels_free(&self, jet: &Jet<'_>) -> bool {
        let out = jet.half_span_m as f32 + 0.8;
        self.for_s > 3.0
            && self.chocks == [Chocks::Hand; 2]
            && HANDLERS
                .iter()
                .all(|k| self.seen_from_stand(self.people[*k].walker.at).y.abs() > out)
    }

    fn work(&mut self, who: usize, jet: &Jet<'_>) {
        if let Some(pair) = HANDLERS.iter().position(|k| *k == who) {
            // Hands on the chocks for a moment before they move.
            let w = &self.people[who].walker;
            let knelt = w.act().kneels() && w.act_s() > KNEEL_S + 0.5;
            match self.state {
                CrewState::ChocksOut if knelt => self.chocks[pair] = Chocks::Hand,
                CrewState::ChocksIn if knelt && self.returned => self.chocks[pair] = Chocks::Wheel,
                _ => {}
            }
        }
        if who == MARSHALLER {
            self.guide(jet);
        }
        let (goal, heading, act) = self.task(who, jet);
        self.order(who, goal, heading, act);
    }

    /// The marshaller's signal for where the jet is now.
    fn guide(&mut self, jet: &Jet<'_>) {
        let guides = matches!(self.state, CrewState::ClearToTaxi | CrewState::Receiving);
        let seen = jet.route.filter(|_| guides).and_then(|r| Seen::of(r, jet));
        let next = match seen {
            Some(seen) => seen.signal(self.signal.0),
            None if self.state == CrewState::Receiving => Act::ThisBay,
            None => Act::Idle,
        };
        // Nobody changes signals faster than a pilot can read them.
        if next != self.signal.0 && (self.signal.1 > 0.9 || next == Act::Stop) {
            self.signal = (next, 0.0);
        }
    }

    /// Where somebody of the jet's crew belongs, which way they look, and
    /// what they do there.
    fn task(&self, who: usize, jet: &Jet<'_>) -> (Vec2, f32, Act) {
        use CrewState::{Away, ChocksIn, ChocksOut, ClearToTaxi, Receiving, Stopped};
        let half = jet.half_span_m as f32;
        let (nose, main) = (jet.nose_m as f32, jet.main_m.0 as f32);
        let at = (jet.at_m - self.centre).as_vec2();
        let to_jet = |p: Vec2| heading_of(at + forward(jet.heading_rad as f32) * nose - p);
        let t = self.for_s;
        if self.state == Away {
            let face = self.spot.heading_rad as f32;
            return (self.rest(who), face, rest_act(who));
        }
        let off = at.distance(self.on_stand(0.0, 0.0)) > 45.0;
        let done = who == MARSHALLER && self.signal.0 == Act::Salute && self.signal.1 > 3.5;
        if self.state == ClearToTaxi && (done || (who != MARSHALLER && off)) {
            let face = self.spot.heading_rad as f32;
            return (self.rest(who), face, rest_act(who));
        }
        match who {
            CHIEF => {
                // In sight of the pilot, outside the way of the wings.
                let p = self.on_stand(nose + 10.0, -half - 2.0);
                let act = match self.state {
                    ChocksIn if t < 4.5 => Act::ChocksIn,
                    ChocksIn if jet.engine_runs && !self.returned => Act::HandsOnHips,
                    ChocksOut if t < 5.0 => Act::ChocksOut,
                    ClearToTaxi if t < 3.0 => Act::ThumbUp,
                    ClearToTaxi if t < 6.0 => Act::Salute,
                    Stopped if t < 3.0 => Act::ThumbUp,
                    _ => Act::Idle,
                };
                (p, to_jet(p), act)
            }
            MARSHALLER => {
                let comes = matches!(self.state, Receiving | Stopped) || self.returned;
                let p = if comes {
                    self.on_stand(nose + 14.0, 0.0)
                } else {
                    // Beside the corner, on the outside of the turn.
                    let side = jet.route.map_or(1.0, guide::first_turn);
                    self.on_stand(48.0, -side * (half + 6.5))
                };
                let act = match self.state {
                    Receiving | ClearToTaxi => self.signal.0,
                    Stopped if t < 3.0 => Act::Stop,
                    Stopped if t < 6.0 => Act::Salute,
                    _ => Act::Idle,
                };
                (p, to_jet(p), act)
            }
            _ => {
                let k = who - HANDLERS[0];
                let side = if k == 0 { -1.0 } else { 1.0 };
                let wheel = self.on_stand(main, side * (jet.main_m.1 as f32 + 0.80));
                let inward = self.spot.heading_rad as f32 - side * std::f32::consts::FRAC_PI_2;
                let has = self.chocks[k] == Chocks::Hand;
                let waits = if has { Act::Carry } else { Act::Idle };
                let kneels = match self.state {
                    ChocksIn if self.returned => has,
                    // Ready at the wheels once the engine runs.
                    ChocksIn => jet.engine_runs,
                    ChocksOut => !has,
                    _ => false,
                };
                if kneels {
                    return (wheel, inward, Act::Kneel);
                }
                if self.state == Receiving {
                    // In front, where a jet that turns in does not come.
                    let p = self.on_stand(nose + 12.0, side * (half + 1.6));
                    return (p, to_jet(p), waits);
                }
                (self.on_stand(main, side * (half + 1.6)), inward, waits)
            }
        }
    }

    /// The next stop of somebody's round.
    fn walk_round(&mut self, who: usize, field: &Pavement) {
        let centre = self.centre;
        let person = &mut self.people[who];
        let Some((round, k)) = person.round else {
            return;
        };
        let stop = round.stops[k];
        let done = !person.walker.walks() && person.walker.act_s() > stop.for_s;
        let k = if done && person.order.is_some_and(|o| !o.dodges) && round.stops.len() > 1 {
            (k + 1) % round.stops.len()
        } else {
            k
        };
        let stop = round.stops[k];
        let goal = place(field, centre, stop.at_m);
        let order = Order {
            goal,
            act: stop.act,
            dodges: false,
        };
        if person.order != Some(order) {
            let heading = field.heading_rad as f32 + stop.turn_deg.to_radians();
            if person.walker.at.distance(goal) < 0.05 {
                person.walker.act_facing(stop.act, heading);
            } else {
                person.walker.go(&[goal], heading, stop.act);
            }
            person.order = Some(order);
        }
        person.round = Some((round, k));
    }

    /// Everybody whom this tier shows, seen from `eye_m`.
    pub fn people<F>(&self, tier: QualityTier, eye_m: DVec3, ground_m: F) -> Vec<PersonInstance>
    where
        F: Fn(f64, f64) -> f64,
    {
        let far = f64::from(sortie_render::people::fade_end_m(tier) + 2.0);
        (self.people.iter().take(shown(tier)))
            .map(|p| {
                let w = &p.walker;
                let at = self.centre + w.at.as_dvec2();
                let position = DVec3::new(at.x, ground_m(at.x, at.y), at.y) - eye_m;
                // Those too far away are only named, so that the renderer has
                // everybody loaded before anybody comes into sight.
                let pose = if position.length() < far {
                    w.motion().pose(w.look)
                } else {
                    PersonPose::default()
                };
                PersonInstance {
                    look: w.look,
                    position_rel_m: position.as_vec3(),
                    heading_rad: w.heading,
                    pose,
                }
            })
            .collect()
    }

    /// Chocks at the wheels and what people carry.
    pub fn props<F>(&self, tier: QualityTier, jet: &Jet<'_>, ground_m: F) -> Vec<Prop>
    where
        F: Fn(f64, f64) -> f64,
    {
        let prop = |kind, p: Vec2, up: f32, heading: f32| {
            let at = self.centre + p.as_dvec2();
            Prop {
                kind,
                at_m: DVec3::new(at.x, ground_m(at.x, at.y) + f64::from(up), at.y),
                heading_rad: f64::from(heading),
            }
        };
        let in_hand = |w: &Walker, kind| {
            let (s, c) = w.heading.sin_cos();
            let (right, up) = sortie_render::people::motion::hangs_from_m(w.look);
            prop(kind, w.at + Vec2::new(c, s) * right, up, w.heading)
        };
        let mut out = Vec::new();
        for (k, who) in HANDLERS.into_iter().enumerate() {
            if self.chocks[k] == Chocks::Hand {
                out.push(in_hand(&self.people[who].walker, PropKind::ChocksInHand));
            } else if self.state.present() {
                let side = if k == 0 { -1.0 } else { 1.0 };
                let wheel = self.on_stand(jet.main_m.0 as f32, side * jet.main_m.1 as f32);
                out.push(prop(
                    PropKind::Chocks,
                    wheel,
                    0.0,
                    self.spot.heading_rad as f32,
                ));
            }
        }
        for p in self.people.iter().take(shown(tier)).skip(4) {
            if p.walker.act().carries() {
                out.push(in_hand(&p.walker, PropKind::Toolbox));
            }
        }
        out
    }
}

/// How many people a tier shows.
pub fn shown(tier: QualityTier) -> usize {
    match tier {
        QualityTier::Potato => 6,
        QualityTier::Medium => 12,
        QualityTier::High => 20,
    }
}

/// What the crew does while there is no jet.
fn rest_act(who: usize) -> Act {
    match who {
        CHIEF => Act::HandsOnHips,
        MARSHALLER => Act::Idle,
        _ => Act::Carry,
    }
}

/// A different number between 0 and 1 for everybody.
fn seed(k: usize) -> f32 {
    (k as f32 * 0.618).fract()
}

/// Runway space to `(x, z)` from the field's centre.
fn place(field: &Pavement, centre: DVec2, (across, along): (f32, f32)) -> Vec2 {
    let at = DVec2::from(field.world_xz(f64::from(across), f64::from(along)));
    (at - centre).as_vec2()
}

/// Distance from a line of points, and the nearest point on it.
fn beside(path: &[Vec2], p: Vec2) -> (f32, Vec2) {
    let mut best = (f32::INFINITY, p);
    for w in path.windows(2) {
        let d = w[1] - w[0];
        let t = ((p - w[0]).dot(d) / d.length_squared().max(1e-6)).clamp(0.0, 1.0);
        let q = w[0] + d * t;
        if q.distance(p) < best.0 {
            best = (q.distance(p), q);
        }
    }
    best
}

/// Way that is left to the end of the route.
fn left_m(route: &TaxiRoute, jet: &Jet<'_>) -> f32 {
    let place = route.nearest(jet.at_m.x, jet.at_m.y);
    place.map_or(f64::INFINITY, |p| route.length_m() - p.distance_m) as f32
}

#[cfg(test)]
mod tests;
