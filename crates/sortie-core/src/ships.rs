//! Ships on the sea: what kinds there are, the courses they sail, how they
//! lie in the water, and how they sink.
//!
//! Where a ship is follows from the time on the flight's clock alone, so a
//! film shows the same traffic again and everybody in an online game sees the
//! same ships. The only thing that has to be remembered, or sent to other
//! machines, is [`Harm`].
//!
//! Places are render world metres (`+X` east, `+Y` up, `+Z` south). A ship's
//! own axes are those of its model: `+X` port, `+Y` up, `+Z` bow, with the
//! origin amidships at the waterline.

use std::f64::consts::{PI, TAU};
use std::path::Path;
use std::sync::Arc;

use glam::{DQuat, DVec2, DVec3};
use serde::{Deserialize, Serialize};

/// Kind of ship. Sizes, strength and motion are our own estimates for ships
/// of these types; none is a real ship.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShipKind {
    /// Small container ship with two deck cranes, 136 m long.
    Cargo,
    /// Coastal fishing boat, 15 m long.
    Fishing,
    /// Warship of the size of a frigate, 124 m long.
    Warship,
}

/// A box of a ship that stops jets, shells and bombs, in the ship's axes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShipBox {
    /// Smallest corner, metres.
    pub from_m: [f64; 3],
    /// Largest corner, metres.
    pub to_m: [f64; 3],
}

/// Half as wide as `x`, from `y.0` to `y.1` and from `z.0` to `z.1`.
const fn block(x: f64, y: (f64, f64), z: (f64, f64)) -> ShipBox {
    ShipBox {
        from_m: [-x, y.0, z.0],
        to_m: [x, y.1, z.1],
    }
}

/// The same around `x`.
const fn beside(x: f64, half: f64, y: (f64, f64), z: (f64, f64)) -> ShipBox {
    ShipBox {
        from_m: [x - half, y.0, z.0],
        to_m: [x + half, y.1, z.1],
    }
}

const CARGO: [ShipBox; 8] = [
    block(10.3, (-6.0, 6.0), (-67.0, 46.0)),
    block(7.6, (-6.0, 8.4), (46.0, 58.0)),
    block(3.0, (-3.0, 8.8), (58.0, 67.0)),
    block(9.8, (6.0, 13.8), (-37.0, 45.0)),
    block(9.0, (6.0, 23.6), (-60.0, -46.0)),
    block(3.4, (6.0, 24.2), (-65.4, -59.6)),
    beside(9.2, 1.1, (6.0, 23.0), (-12.4, -10.2)),
    beside(9.2, 1.1, (6.0, 23.0), (19.0, 21.2)),
];

const FISHING: [ShipBox; 4] = [
    block(2.3, (-1.4, 1.4), (-7.3, 4.4)),
    block(1.3, (-1.0, 2.4), (4.4, 7.3)),
    block(1.5, (1.4, 4.7), (-1.0, 2.6)),
    block(0.25, (4.7, 8.6), (-0.6, 0.0)),
];

const WARSHIP: [ShipBox; 8] = [
    block(7.3, (-4.5, 5.2), (-61.5, 34.0)),
    block(5.2, (-4.5, 6.8), (34.0, 49.0)),
    block(2.2, (-2.0, 8.2), (49.0, 61.5)),
    block(6.2, (5.2, 10.6), (-37.0, 30.0)),
    block(5.6, (10.6, 15.0), (13.0, 29.0)),
    block(2.4, (10.6, 16.0), (-15.0, -5.0)),
    block(1.4, (15.0, 28.0), (13.5, 18.5)),
    block(1.2, (5.2, 8.6), (38.0, 44.0)),
];

/// How a kind of ship moves, floats and breaks. All of it is estimated.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Nature {
    half_length_m: f64,
    half_beam_m: f64,
    /// Highest point above the water.
    height_m: f64,
    roll_deg: f64,
    roll_s: f64,
    pitch_deg: f64,
    pitch_s: f64,
    /// Radius of its turns.
    turn_m: f64,
    /// Part of its strength that a bomb takes which strikes it.
    bomb: f64,
    /// Distance from the hull at which a bomb in the water does nothing.
    near_miss_m: f64,
    /// 20 mm hits that sink it.
    rounds: f64,
    /// Time from the last blow until it is gone.
    sink_s: f64,
    /// How far the bow comes up as it goes.
    trim_deg: f64,
}

impl ShipKind {
    /// Every kind.
    pub const ALL: [Self; 3] = [Self::Cargo, Self::Fishing, Self::Warship];

    fn nature(self) -> Nature {
        match self {
            Self::Cargo => Nature {
                half_length_m: 68.0,
                half_beam_m: 10.5,
                height_m: 29.0,
                roll_deg: 1.3,
                roll_s: 14.0,
                pitch_deg: 0.35,
                pitch_s: 7.5,
                turn_m: 420.0,
                bomb: 0.55,
                near_miss_m: 12.0,
                rounds: 1_500.0,
                sink_s: 260.0,
                trim_deg: 15.0,
            },
            Self::Fishing => Nature {
                half_length_m: 7.4,
                half_beam_m: 2.4,
                height_m: 8.6,
                roll_deg: 5.0,
                roll_s: 4.6,
                pitch_deg: 2.4,
                pitch_s: 3.3,
                turn_m: 60.0,
                bomb: 2.0,
                near_miss_m: 35.0,
                rounds: 40.0,
                sink_s: 45.0,
                trim_deg: 34.0,
            },
            Self::Warship => Nature {
                half_length_m: 62.0,
                half_beam_m: 7.4,
                height_m: 29.0,
                roll_deg: 2.0,
                roll_s: 9.0,
                pitch_deg: 0.6,
                pitch_s: 6.0,
                turn_m: 480.0,
                bomb: 0.55,
                near_miss_m: 14.0,
                rounds: 450.0,
                sink_s: 200.0,
                trim_deg: 21.0,
            },
        }
    }

    /// The kind called this in files and options.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "cargo" => Some(Self::Cargo),
            "fishing" => Some(Self::Fishing),
            "warship" => Some(Self::Warship),
            _ => None,
        }
    }

    /// Name for messages.
    pub fn name(self) -> &'static str {
        match self {
            Self::Cargo => "Cargo ship",
            Self::Fishing => "Fishing boat",
            Self::Warship => "Warship",
        }
    }

    /// Its solid parts.
    pub fn boxes(self) -> &'static [ShipBox] {
        match self {
            Self::Cargo => &CARGO,
            Self::Fishing => &FISHING,
            Self::Warship => &WARSHIP,
        }
    }

    /// Half its length at the waterline, metres.
    pub fn half_length_m(self) -> f64 {
        self.nature().half_length_m
    }

    /// Half its width at the waterline, metres.
    pub fn half_beam_m(self) -> f64 {
        self.nature().half_beam_m
    }

    /// Nothing of it is farther than this from its origin.
    pub fn reach_m(self) -> f64 {
        let n = self.nature();
        n.half_length_m.hypot(n.height_m).hypot(n.half_beam_m) + 1.0
    }

    /// Time from the blow that sinks it until it is gone, seconds.
    pub fn sink_s(self) -> f64 {
        self.nature().sink_s
    }
}

/// Whom a ship shoots at. Only a [`ShipKind::Warship`] has weapons.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Guard {
    /// Nobody.
    #[default]
    Peaceful,
    /// Every jet in reach, from the first hit it takes.
    WhenHit,
    /// The player's side.
    Enemy,
}

/// One ship as a map or a mission describes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShipPlan {
    /// What it is.
    pub kind: ShipKind,
    /// The corners of its course, render world `(x, z)` in metres. It rounds
    /// them off.
    pub route: Vec<(f64, f64)>,
    /// It sails round and round. Otherwise it stops at the last corner.
    #[serde(default)]
    pub closed: bool,
    /// Its speed, m/s.
    pub speed_mps: f64,
    /// How far along its course it is when the clock starts, metres.
    #[serde(default)]
    pub start_m: f64,
    /// Whom it shoots at.
    #[serde(default)]
    pub guard: Guard,
}

/// Why the ships of a map could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum TrafficError {
    /// The file could not be read.
    #[error("{path}: {source}")]
    Io {
        /// Which file.
        path: String,
        /// The system's answer.
        source: std::io::Error,
    },
    /// The file is not valid.
    #[error("{path}: {message}")]
    Parse {
        /// Which file.
        path: String,
        /// What is wrong.
        message: String,
    },
}

/// File beside a map's `terrain.ron` that lists its ships.
pub const TRAFFIC_FILE: &str = "ships.ron";

/// The ships of the map in `dir`; none if it has no such file.
pub fn load_traffic(dir: &Path) -> Result<Vec<ShipPlan>, TrafficError> {
    let path = dir.join(TRAFFIC_FILE);
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let name = path.display().to_string();
    let text = std::fs::read_to_string(&path).map_err(|source| TrafficError::Io {
        path: name.clone(),
        source,
    })?;
    ron::from_str(&text).map_err(|e| TrafficError::Parse {
        path: name,
        message: e.to_string(),
    })
}

/// A straight or round part of a course.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Piece {
    /// From here in this direction.
    Line(DVec2, DVec2),
    /// Around this centre from this angle; positive turns to starboard.
    Arc(DVec2, f64, f64),
}

/// A course: legs with rounded corners.
#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    /// Each with the way at its beginning.
    pieces: Vec<(f64, Piece)>,
    length_m: f64,
    closed: bool,
}

/// `(sin, -cos)` of a heading: its direction on the map as x and z.
fn toward(heading_rad: f64) -> DVec2 {
    DVec2::new(heading_rad.sin(), -heading_rad.cos())
}

fn heading_of(dir: DVec2) -> f64 {
    dir.x.atan2(-dir.y)
}

impl Route {
    /// The course through `corners`, turning with this radius where the legs
    /// are long enough.
    pub fn new(corners: &[(f64, f64)], closed: bool, turn_m: f64) -> Self {
        let mut at: Vec<DVec2> = corners.iter().map(|c| DVec2::new(c.0, c.1)).collect();
        at.dedup_by(|a, b| a.distance(*b) < 1.0);
        let closed = closed && at.len() > 2;
        let n = at.len();
        let mut route = Self {
            pieces: Vec::new(),
            length_m: 0.0,
            closed,
        };
        if n < 2 {
            let place = at.first().copied().unwrap_or_default();
            route.pieces.push((0.0, Piece::Line(place, toward(0.0))));
            return route;
        }
        let corner = |i: usize| at[i % n];
        // Where the turn at a corner begins before it and ends behind it.
        let cut = |i: usize| -> f64 {
            if !closed && (i == 0 || i + 1 >= n) {
                return 0.0;
            }
            let (a, b, c) = (corner(i + n - 1), corner(i), corner(i + 1));
            let bend = (b - a).normalize().angle_to((c - b).normalize()).abs();
            let legs = a.distance(b).min(b.distance(c));
            (turn_m * (0.5 * bend).tan()).min(0.45 * legs)
        };
        let legs = if closed { n } else { n - 1 };
        for i in 0..legs {
            let (a, b) = (corner(i), corner(i + 1));
            let dir = (b - a).normalize();
            let (from, to) = (cut(i % n), cut((i + 1) % n));
            route.add(
                Piece::Line(a + dir * from, dir),
                (a.distance(b) - from - to).max(0.0),
            );
            if to <= 0.0 {
                continue;
            }
            let next = (corner(i + 2) - b).normalize();
            let bend = dir.angle_to(next);
            if bend.abs() < 1e-6 {
                route.add(Piece::Line(b - dir * to, dir), 2.0 * to);
                continue;
            }
            // Clockwise on the map, where z points down the page.
            let radius = to / (0.5 * bend.abs()).tan();
            let side = DVec2::new(-dir.y, dir.x) * bend.signum();
            let start = b - dir * to;
            let centre = start + side * radius;
            let angle = (start - centre).to_angle();
            route.add(
                Piece::Arc(centre, angle, radius * bend.signum()),
                radius * bend.abs(),
            );
        }
        route
    }

    fn add(&mut self, piece: Piece, length_m: f64) {
        if length_m > 1e-9 {
            self.pieces.push((self.length_m, piece));
            self.length_m += length_m;
        }
    }

    /// Length of the whole course, once round if it is closed.
    pub fn length_m(&self) -> f64 {
        self.length_m
    }

    /// The place `way_m` along the course as x and z, and the heading there.
    /// Before an open course and behind it the first and last leg go on.
    pub fn at(&self, way_m: f64) -> (DVec2, f64) {
        let way = if self.closed {
            way_m.rem_euclid(self.length_m)
        } else {
            way_m
        };
        let i = self.pieces.partition_point(|p| p.0 <= way).max(1) - 1;
        let Some(&(from, piece)) = self.pieces.get(i) else {
            return (DVec2::ZERO, 0.0);
        };
        let on = way - from;
        match piece {
            Piece::Line(start, dir) => (start + dir * on, heading_of(dir)),
            Piece::Arc(centre, angle, radius) => {
                let now = DVec2::from_angle(angle + on / radius);
                let ahead = DVec2::new(-now.y, now.x) * radius.signum();
                (centre + now * radius.abs(), heading_of(ahead))
            }
        }
    }
}

/// The blow that sank a ship.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sinking {
    /// When, seconds on the flight's clock.
    pub at_s: f64,
    /// It leans to port.
    pub to_port: bool,
}

/// What a ship has suffered: everything about it that does not follow from
/// the clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Harm {
    /// What is left of its strength, 1 when whole.
    pub health: f64,
    /// Where it burns, in its own axes, metres.
    pub fire_m: Option<[f32; 3]>,
    /// Since when, seconds.
    pub fire_s: f64,
    /// Set once it goes down.
    pub sinking: Option<Sinking>,
}

impl Default for Harm {
    fn default() -> Self {
        Self {
            health: 1.0,
            fire_m: None,
            fire_s: 0.0,
            sinking: None,
        }
    }
}

/// Where a ship is at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShipPose {
    /// Its origin, render world metres.
    pub pos_m: DVec3,
    /// Its axes in the render world.
    pub rotation: DQuat,
    /// Its speed over the sea, render world m/s.
    pub vel_mps: DVec3,
    /// Compass heading of the bow, radians.
    pub heading_rad: f64,
}

impl ShipPose {
    /// A place in the world as the ship sees it.
    pub fn local(&self, at_m: DVec3) -> DVec3 {
        self.rotation.conjugate() * (at_m - self.pos_m)
    }

    /// A place on the ship as the world sees it.
    pub fn world(&self, on_ship_m: DVec3) -> DVec3 {
        self.pos_m + self.rotation * on_ship_m
    }
}

/// A burning ship weaker than this keeps burning.
const BURNS_BELOW: f64 = 0.8;
/// Time in which a sinking ship loses two thirds of its speed, seconds.
const STOPS_S: f64 = 28.0;

/// One ship under way.
#[derive(Debug, Clone, PartialEq)]
pub struct Ship {
    /// What it is.
    pub kind: ShipKind,
    /// What it has suffered.
    pub harm: Harm,
    /// Whom it shoots at.
    pub guard: Guard,
    route: Arc<Route>,
    speed_mps: f64,
    start_m: f64,
    /// Ships do not roll in step.
    phase: f64,
}

fn smooth(from: f64, to: f64, x: f64) -> f64 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Ship {
    /// A whole ship; `number` is its place in the list.
    pub fn new(plan: &ShipPlan, number: usize) -> Self {
        let turn_m = plan.kind.nature().turn_m;
        Self {
            kind: plan.kind,
            harm: Harm::default(),
            guard: plan.guard,
            route: Arc::new(Route::new(&plan.route, plan.closed, turn_m)),
            speed_mps: plan.speed_mps.max(0.0),
            start_m: plan.start_m,
            phase: number as f64 * 2.399_963,
        }
    }

    /// The ships of these plans.
    pub fn fleet(plans: &[ShipPlan]) -> Vec<Self> {
        (0..).zip(plans).map(|(i, p)| Self::new(p, i)).collect()
    }

    /// Its course.
    pub fn route(&self) -> &Route {
        &self.route
    }

    /// How far it has sailed along its course at `time_s`, metres.
    fn way_m(&self, time_s: f64) -> f64 {
        let v = self.speed_mps;
        let way = match self.harm.sinking {
            Some(s) if time_s > s.at_s => {
                let gone = 1.0 - (-(time_s - s.at_s) / STOPS_S).exp();
                self.start_m + v * (s.at_s + STOPS_S * gone)
            }
            _ => self.start_m + v * time_s,
        };
        self.end_m().map_or(way, |end| way.min(end))
    }

    /// Where an open course ends.
    fn end_m(&self) -> Option<f64> {
        (!self.route.closed).then_some(self.route.length_m)
    }

    /// Metres it still has to sail; `None` if it goes round and round.
    pub fn to_go_m(&self, time_s: f64) -> Option<f64> {
        self.end_m().map(|end| end - self.way_m(time_s))
    }

    /// Its speed at `time_s`, m/s.
    pub fn speed_at(&self, time_s: f64) -> f64 {
        let there = self.end_m().is_some_and(|e| self.way_m(time_s) >= e);
        match self.harm.sinking {
            _ if there => 0.0,
            Some(s) if time_s > s.at_s => self.speed_mps * (-(time_s - s.at_s) / STOPS_S).exp(),
            _ => self.speed_mps,
        }
    }

    /// Where the ship was `behind_m` before the place it is now, as x and z,
    /// the heading there, and how long ago that was.
    pub fn track(&self, time_s: f64, behind_m: f64) -> (DVec2, f64, f64) {
        let way = self.way_m(time_s) - behind_m;
        let (at, heading) = self.route.at(way);
        let v = self.speed_mps.max(0.01);
        let sailed_s = (way - self.start_m) / v;
        let passed_s = match self.harm.sinking {
            Some(s) if sailed_s > s.at_s => {
                let gone = ((sailed_s - s.at_s) / STOPS_S).min(0.999);
                s.at_s - STOPS_S * (1.0 - gone).ln()
            }
            _ => sailed_s,
        };
        (at, heading, (time_s - passed_s).max(0.0))
    }

    /// How far it has gone down, 0 afloat to 1 gone.
    pub fn sunk_share(&self, time_s: f64) -> f64 {
        self.harm.sinking.map_or(0.0, |s| {
            ((time_s - s.at_s) / self.kind.sink_s()).clamp(0.0, 1.0)
        })
    }

    /// Whether it is on its way down.
    pub fn is_sinking(&self) -> bool {
        self.harm.sinking.is_some()
    }

    /// Nothing of it is left above the water.
    pub fn is_gone(&self, time_s: f64) -> bool {
        self.sunk_share(time_s) >= 1.0
    }

    /// Where it is at `time_s` and how it lies in the water.
    pub fn pose(&self, time_s: f64) -> ShipPose {
        let n = self.kind.nature();
        let (at, heading_rad) = self.route.at(self.way_m(time_s));
        let wave = |period_s: f64, phase: f64| (TAU * time_s / period_s + phase).sin();
        let p = self.phase;
        let gone = self.sunk_share(time_s);
        // A ship full of water hardly moves any more.
        let lively = 1.0 - smooth(0.0, 0.3, gone);
        let mut roll_deg =
            lively * n.roll_deg * (0.7 * wave(n.roll_s, p) + 0.3 * wave(1.37 * n.roll_s, 2.0 * p));
        let mut trim_deg = lively * n.pitch_deg * wave(n.pitch_s, 1.7 * p);
        let mut up_m = lively * 0.012 * n.half_length_m * wave(1.21 * n.pitch_s, 0.6 * p);
        if let Some(s) = self.harm.sinking {
            let side = if s.to_port { -1.0 } else { 1.0 };
            roll_deg += side * (19.0 * smooth(0.0, 0.35, gone) + 24.0 * smooth(0.55, 1.0, gone));
            let trim = n.trim_deg * smooth(0.2, 0.95, gone);
            trim_deg += trim;
            let down_m = n.half_length_m * trim.to_radians().sin() + n.height_m;
            up_m -= down_m * smooth(0.3, 1.0, gone).powf(1.4);
        }
        ShipPose {
            pos_m: DVec3::new(at.x, up_m, at.y),
            rotation: DQuat::from_rotation_y(PI - heading_rad)
                * DQuat::from_rotation_x(-trim_deg.to_radians())
                * DQuat::from_rotation_z(roll_deg.to_radians()),
            vel_mps: {
                let v = toward(heading_rad) * self.speed_at(time_s);
                DVec3::new(v.x, 0.0, v.y)
            },
            heading_rad,
        }
    }

    /// Where the way `from -> to` (render world) enters the ship, as a part
    /// of it.
    pub fn crossed_by(&self, from: DVec3, to: DVec3, time_s: f64) -> Option<f64> {
        let reach = self.kind.reach_m() + from.distance(to);
        let pose = self.pose(time_s);
        if self.is_gone(time_s) || pose.pos_m.distance(from) > reach {
            return None;
        }
        let (a, b) = (pose.local(from), pose.local(to));
        let boxes = self.kind.boxes().iter();
        boxes.filter_map(|s| enters(a, b, s)).min_by(f64::total_cmp)
    }

    /// Height of its highest solid part above render world `(x, z)`, for a
    /// ship that lies as in `pose`.
    pub fn top_at(&self, x: f64, z: f64, pose: &ShipPose) -> Option<f64> {
        const ABOVE_M: f64 = 60.0;
        const BELOW_M: f64 = -1.0;
        let away = (x - pose.pos_m.x).hypot(z - pose.pos_m.z);
        if away > self.kind.reach_m() {
            return None;
        }
        let from = pose.local(DVec3::new(x, ABOVE_M, z));
        let to = pose.local(DVec3::new(x, BELOW_M, z));
        let boxes = self.kind.boxes().iter();
        let first = boxes
            .filter_map(|s| enters(from, to, s))
            .min_by(f64::total_cmp)?;
        Some(ABOVE_M + (BELOW_M - ABOVE_M) * first)
    }

    /// Distance from `at_m` (render world) to the nearest solid part, 0 inside.
    pub fn distance_m(&self, at_m: DVec3, time_s: f64) -> f64 {
        let p = self.pose(time_s).local(at_m);
        let gap = |b: &ShipBox| {
            let near = p.clamp(DVec3::from(b.from_m), DVec3::from(b.to_m));
            p.distance(near)
        };
        let boxes = self.kind.boxes().iter();
        boxes.map(gap).fold(f64::INFINITY, f64::min)
    }

    /// Takes the blast of a bomb that went off at `at_m` (render world); true
    /// if that sinks it.
    pub fn hit_by_bomb(&mut self, at_m: DVec3, time_s: f64) -> bool {
        // As good as a hit: the fuze stands for a small delay.
        const CONTACT_M: f64 = 1.5;
        let n = self.kind.nature();
        let gap = self.distance_m(at_m, time_s);
        let near = (n.near_miss_m - gap) / (n.near_miss_m - CONTACT_M);
        let share = if gap <= CONTACT_M {
            1.0
        } else {
            0.7 * near.clamp(0.0, 1.0)
        };
        self.weaken(share * n.bomb, at_m, time_s)
    }

    /// Takes one 20 mm round that struck at `at_m`; true if that sinks it.
    pub fn hit_by_round(&mut self, at_m: DVec3, time_s: f64) -> bool {
        self.weaken(1.0 / self.kind.nature().rounds, at_m, time_s)
    }

    fn weaken(&mut self, by: f64, at_m: DVec3, time_s: f64) -> bool {
        if by <= 0.0 || self.is_sinking() {
            return false;
        }
        let on_ship = self.pose(time_s).local(at_m);
        self.harm.health = (self.harm.health - by).max(0.0);
        if self.harm.health < 1e-6 {
            self.harm.health = 0.0;
        }
        if self.harm.health < BURNS_BELOW && (by > 0.05 || self.harm.fire_m.is_none()) {
            if self.harm.fire_m.is_none() {
                self.harm.fire_s = time_s;
            }
            self.harm.fire_m = Some(self.on_deck(on_ship).as_vec3().to_array());
        }
        if self.harm.health > 0.0 {
            return false;
        }
        self.harm.sinking = Some(Sinking {
            at_s: time_s,
            to_port: on_ship.x >= 0.0,
        });
        true
    }

    /// The top of what stands nearest to a place on the ship.
    fn on_deck(&self, on_ship: DVec3) -> DVec3 {
        let boxes = self.kind.boxes();
        let near = |b: &ShipBox| {
            let on = on_ship.clamp(DVec3::from(b.from_m), DVec3::from(b.to_m));
            (
                on.distance(on_ship),
                DVec3::new(on.x * 0.8, b.to_m[1], on.z),
            )
        };
        let best = boxes.iter().map(near).min_by(|a, b| a.0.total_cmp(&b.0));
        best.map_or(on_ship, |b| b.1)
    }
}

/// Part of the way `a -> b` at which it enters the box.
fn enters(a: DVec3, b: DVec3, s: &ShipBox) -> Option<f64> {
    let (mut enter, mut leave) = (0.0_f64, 1.0_f64);
    let way = b - a;
    for k in 0..3 {
        if way[k].abs() < 1e-12 {
            if a[k] < s.from_m[k] || a[k] > s.to_m[k] {
                return None;
            }
            continue;
        }
        let (t0, t1) = ((s.from_m[k] - a[k]) / way[k], (s.to_m[k] - a[k]) / way[k]);
        enter = enter.max(t0.min(t1));
        leave = leave.min(t0.max(t1));
    }
    (enter <= leave).then_some(enter)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(kind: ShipKind, closed: bool) -> ShipPlan {
        ShipPlan {
            kind,
            route: vec![(0.0, 0.0), (8_000.0, 0.0), (8_000.0, 6_000.0)],
            closed,
            speed_mps: 10.0,
            start_m: 500.0,
            guard: Guard::default(),
        }
    }

    #[test]
    fn a_course_has_no_jumps_and_turns_no_tighter_than_the_ship_can() {
        for closed in [false, true] {
            let ship = Ship::new(&plan(ShipKind::Warship, closed), 0);
            let mut was = ship.route.at(0.0);
            for m in 1..(ship.route.length_m() as usize) {
                let now = ship.route.at(m as f64);
                assert!((now.0.distance(was.0) - 1.0).abs() < 0.01, "{closed} {m}");
                let turn = (now.1 - was.1 + PI).rem_euclid(TAU) - PI;
                assert!(turn.abs() < 1.0 / 470.0, "{closed} {m}: {turn}");
                was = now;
            }
        }
    }

    #[test]
    fn a_closed_course_comes_back_and_an_open_one_ends() {
        let round = Ship::new(&plan(ShipKind::Cargo, true), 0);
        let lap_s = round.route.length_m() / 10.0;
        let (a, b) = (round.pose(7.0), round.pose(7.0 + lap_s));
        let gap = a.pos_m - b.pos_m;
        assert!(gap.x.hypot(gap.z) < 1.0);
        let open = Ship::new(&plan(ShipKind::Cargo, false), 0);
        let end = open.pose(1e6);
        assert!(end.pos_m.distance(DVec3::new(8_000.0, 0.0, 6_000.0)) < 3.0);
        assert_eq!((open.speed_at(1e6), open.to_go_m(1e6)), (0.0, Some(0.0)));
    }

    #[test]
    fn the_bow_points_along_the_course() {
        let ship = Ship::new(&plan(ShipKind::Fishing, false), 0);
        let (a, b) = (ship.pose(100.0), ship.pose(101.0));
        let bow = a.rotation * DVec3::Z;
        // It pitches a little.
        assert!(bow.dot((b.pos_m - a.pos_m).normalize()) > 0.99);
        // Eastbound, port is north.
        assert!((a.rotation * DVec3::X).z < -0.9);
        assert!(a.vel_mps.distance(DVec3::X * 10.0) < 1e-9);
    }

    #[test]
    fn a_bomb_on_the_deck_counts_more_than_one_beside_the_ship() {
        let t = 60.0;
        let harm = |on_ship: DVec3| {
            let mut s = Ship::new(&plan(ShipKind::Warship, false), 0);
            let at = s.pose(t).world(on_ship);
            s.hit_by_bomb(at, t);
            1.0 - s.harm.health
        };
        let (deck, beside, far) = (
            harm(DVec3::new(0.0, 10.6, -10.0)),
            harm(DVec3::new(13.0, 0.0, -10.0)),
            harm(DVec3::new(60.0, 0.0, -10.0)),
        );
        assert!(deck > beside && beside > 0.05, "{deck} {beside}");
        assert_eq!(far, 0.0);
    }

    #[test]
    fn two_bombs_sink_a_warship_which_leans_stops_and_is_gone() {
        let mut s = Ship::new(&plan(ShipKind::Warship, false), 0);
        let hit = s.pose(60.0).world(DVec3::new(2.0, 9.0, 0.0));
        assert!(!s.hit_by_bomb(hit, 60.0));
        assert!(s.harm.fire_m.is_some());
        assert!(s.hit_by_bomb(s.pose(61.0).world(DVec3::new(2.0, 9.0, 0.0)), 61.0));
        let up = |t: f64| (s.pose(t).rotation * DVec3::Y).y;
        assert!(up(60.0) > 0.99 && up(200.0) < 0.95);
        assert!(s.speed_at(200.0) < 0.1);
        // No jump at the blow.
        assert!(s.pose(61.0).pos_m.distance(s.pose(61.1).pos_m) < 1.2);
        // Not even the mast is left above the water at the end.
        let gone_s = 61.0 + ShipKind::Warship.sink_s();
        assert!(s.is_gone(gone_s) && !s.is_gone(gone_s - 5.0));
        for b in ShipKind::Warship.boxes() {
            for (x, z) in [(b.from_m[0], b.from_m[2]), (b.to_m[0], b.to_m[2])] {
                let top = s.pose(gone_s).world(DVec3::new(x, b.to_m[1], z));
                assert!(top.y < 0.0, "{top}");
            }
        }
        assert!(!s.hit_by_bomb(hit, 70.0));
    }

    #[test]
    fn a_way_through_the_hull_is_found_and_one_above_it_is_not() {
        let s = Ship::new(&plan(ShipKind::Cargo, false), 0);
        let p = s.pose(5.0);
        let across = |y: f64| {
            let (a, b) = (DVec3::new(60.0, y, 0.0), DVec3::new(-60.0, y, 0.0));
            s.crossed_by(p.world(a), p.world(b), 5.0)
        };
        let at = across(3.0).expect("a hit");
        assert!((at - (60.0 - 10.3) / 120.0).abs() < 1e-6, "{at}");
        assert_eq!(across(40.0), None);
        let deck = p.world(DVec3::new(0.0, 13.8, 5.0));
        let top = s.top_at(deck.x, deck.z, &p).expect("a deck");
        assert!((top - deck.y).abs() < 0.1, "{top}");
        assert_eq!(s.top_at(deck.x + 400.0, deck.z, &p), None);
        assert_eq!(s.distance_m(p.world(DVec3::ZERO), 5.0), 0.0);
    }

    #[test]
    fn the_track_behind_a_ship_ages_also_when_it_has_stopped() {
        let mut s = Ship::new(&plan(ShipKind::Warship, false), 0);
        let (at, _, age) = s.track(100.0, 200.0);
        assert!((age - 20.0).abs() < 1e-6);
        assert!((at.x - 1_300.0).abs() < 1e-6);
        s.harm.sinking = Some(Sinking {
            at_s: 100.0,
            to_port: true,
        });
        assert!(s.track(200.0, 0.0).2 < 100.0);
        let old = s.track(200.0, 400.0).2;
        assert!(old > 100.0, "{old}");
    }
}
