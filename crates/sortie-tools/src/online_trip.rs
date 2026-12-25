//! `online-trip`: computer pilots take off, land and are rearmed over real
//! UDP sockets on this machine, on links as bad as asked for, and the log
//! says how far prediction and picture are from the server's truth.
//!
//! It runs the server itself, or joins one with `--connect`; then only the
//! corrections are known, not the errors.

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::DVec3;
use sortie_core::sky_state::Weather;
use sortie_net::client::{Client, News, Phase};
use sortie_net::fleet::{Fleet, ONLINE_JETS};
use sortie_net::host::{self, HostOptions};
use sortie_net::packet::Packet;
use sortie_net::protocol::{MapInfo, Mode, PROTOCOL_VERSION, Start};
use sortie_net::server::Server;
use sortie_net::transport::{LinkProfile, Transport, Udp, Worse};
use sortie_sim::SIM_DT_S;
use sortie_sim::aircraft::{AircraftSpec, AircraftState, ControlInputs};
use sortie_sim::airfield::RunwayEnd;
use sortie_sim::circuit::{Circuit, Leg};
use sortie_sim::combat::{CombatAircraft, CombatWorld, PlayerCombatCommands};
use sortie_sim::gear::Pavement;
use sortie_sim::stores::StoreKind;
use sortie_sim::wind::WindLevel;
use sortie_terrain::Terrain;

/// `online-trip` options.
#[derive(Debug, Clone, PartialEq)]
pub struct OnlineTripArgs {
    /// Folder in `data/terrain/`.
    pub map: String,
    pub link: LinkProfile,
    /// Kinds of jet, one pilot each. The first makes the whole trip; the
    /// others take off and circle.
    pub jets: Vec<String>,
    pub bots: u8,
    /// Join this server instead of running one.
    pub connect: Option<SocketAddr>,
    /// The first pilot begins this long after its jet stands there, seconds.
    pub wait_s: f64,
    /// The run fails if the trip takes longer than this, seconds.
    pub most_s: f64,
    /// Fly the trip again and again until `most_s`.
    pub repeat: bool,
    /// A line for each pilot ten times a second.
    pub csv: Option<PathBuf>,
}

impl Default for OnlineTripArgs {
    fn default() -> Self {
        Self {
            map: "sierra".to_owned(),
            link: LinkProfile::BAD_WIFI,
            jets: vec!["f16c".to_owned(), "f15c".to_owned()],
            bots: 0,
            connect: None,
            wait_s: 4.0,
            most_s: 420.0,
            repeat: false,
            csv: None,
        }
    }
}

/// The others begin this long after the one before, seconds.
const NEXT_S: f64 = 6.0;
/// Height at which they circle above the field, metres.
const ORBIT_M: f64 = 2_000.0;
/// Greatest errors that pass: own jet on its wheels at the 99th percentile,
/// and others on their wheels, metres.
const OWN_LIMIT_M: f64 = 0.05;
const OTHERS_LIMIT_M: f64 = 0.35;

type Failure = Box<dyn std::error::Error>;

/// Errors in metres, sorted when asked.
#[derive(Default)]
struct Errors(Vec<f64>);

impl Errors {
    fn line(&mut self) -> String {
        let v = &mut self.0;
        if v.is_empty() {
            return "no samples".to_owned();
        }
        v.sort_unstable_by(f64::total_cmp);
        let at = |p: f64| v[((v.len() - 1) as f64 * p) as usize] * 1_000.0;
        format!(
            "median {:.1} mm, 99% {:.1} mm, worst {:.1} mm, {} samples",
            at(0.5),
            at(0.99),
            at(1.0),
            v.len()
        )
    }

    fn at(&mut self, p: f64) -> f64 {
        self.0.sort_unstable_by(f64::total_cmp);
        let last = self.0.len().saturating_sub(1);
        self.0
            .get((last as f64 * p) as usize)
            .copied()
            .unwrap_or(0.0)
    }
}

/// How a jet moved, by what it was doing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Doing {
    Stands,
    Rolls,
    Flies,
}

impl Doing {
    const ALL: [(Self, &'static str); 3] = [
        (Self::Stands, "standing"),
        (Self::Rolls, "rolling"),
        (Self::Flies, "flying"),
    ];

    fn of(s: &AircraftState) -> Self {
        match (s.gear.weight_on_wheels, s.vel_ned_mps.length() < 0.5) {
            (true, true) => Self::Stands,
            (true, false) => Self::Rolls,
            _ => Self::Flies,
        }
    }
}

/// What the server had at the end of a tick.
#[derive(Clone, Copy)]
struct Truth {
    pos: DVec3,
    vel: DVec3,
    doing: Doing,
}

type Past = VecDeque<(u32, HashMap<u32, Truth>)>;

/// The scripted pilot.
struct Pilot {
    /// The first flies round and lands.
    whole_trip: bool,
    /// Its jet stands ready since.
    ready_s: Option<f64>,
    wait_s: f64,
    /// The field, moved sideways to the half it uses.
    lane: Option<(Pavement, RunwayEnd)>,
    circuit: Circuit,
    shot: bool,
    took_off: bool,
    landed: bool,
    serviced: u32,
    before: String,
}

struct Seat {
    name: String,
    client: Client<Worse<Udp>>,
    world: CombatWorld,
    pilot: Pilot,
    owed: f64,
    /// Own jet as it was flown ahead, by tick, until the server gets there.
    ahead: VecDeque<(u32, DVec3, Doing)>,
    own: [Errors; 3],
    others: [Errors; 3],
    /// How far others' jets jump against their own speed in a tick.
    jumps: [Errors; 3],
    /// How far others' wheels are above or below the ground while standing.
    wheels: Errors,
    last_seen: HashMap<u32, DVec3>,
}

/// Runs the trip. False if a pilot did not do its part or an error is too
/// large.
pub fn run(a: &OnlineTripArgs) -> Result<bool, Failure> {
    let data = sortie_core::paths::find_data_dir().ok_or("no data folder")?;
    let terrain = Terrain::load(&data.join("terrain").join(&a.map))?;
    let ground = |x: f64, z: f64| terrain.height_at(x, z);
    let fields = host::pavements(&terrain);
    let fleet = Fleet::load(&data)?;
    let mut server = match a.connect {
        Some(_) => None,
        None => Some(start_server(&data, a)?),
    };
    let to = (server.as_ref().map(|(_, at)| *at))
        .or(a.connect)
        .ok_or("no server")?;
    tracing::info!(
        "server {to}, protocol {PROTOCOL_VERSION}, map {}, link one way {:.0} ms +- {:.0} ms, {:.1}% lost{}",
        a.map,
        a.link.delay_s * 1_000.0,
        a.link.jitter_s * 1_000.0,
        a.link.loss * 100.0,
        if a.link.bursty { " in bursts" } else { "" },
    );
    let clock = Instant::now();
    let content = host::game_content(&data, &a.map)?;
    let mut seats = Vec::new();
    for (i, jet) in a.jets.iter().enumerate() {
        let kind = fleet
            .place_of(jet)
            .ok_or_else(|| format!("unknown jet `{jet}`: {}", ONLINE_JETS.join(", ")))?;
        let socket = Udp::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?;
        let name = format!("{} {}", if i == 0 { "Trip" } else { "Orbit" }, i + 1);
        let mut client = Client::join(
            Worse::new(socket, a.link, 40 + i as u64),
            to,
            &name,
            content,
            0.0,
        )
        .with_patience(30.0);
        client.carry(1);
        let airframe = Arc::clone(fleet.get(kind));
        let start =
            AircraftState::airborne(&airframe.spec, DVec3::NEG_Z * 9_000.0, 0.0, 200.0, 0.5, 0.8);
        let mut world = CombatWorld::new(airframe, start, 7 + i as u64);
        world.set_airfields(fields.clone());
        world.set_cover(Some(host::cover(&terrain)));
        seats.push(Seat {
            name,
            client,
            world,
            pilot: Pilot::new(i == 0, a.wait_s + NEXT_S * i as f64),
            owed: 0.0,
            ahead: VecDeque::new(),
            own: Default::default(),
            others: Default::default(),
            jumps: Default::default(),
            wheels: Errors::default(),
            last_seen: HashMap::new(),
        });
    }

    let mut csv = String::from("t_s,pilot,tick,doing,along_m,height_m,speed_mps,own_error_mm\n");
    let mut past: Past = VecDeque::new();
    let mut ticks = 0_u64;
    let mut done_s = None;
    loop {
        let now_s = clock.elapsed().as_secs_f64();
        if now_s > a.most_s || done_s.is_some_and(|t| now_s > t + 3.0) {
            break;
        }
        let due_s = ticks as f64 * SIM_DT_S;
        if now_s < due_s {
            std::thread::sleep(Duration::from_secs_f64(due_s - now_s));
            continue;
        }
        ticks += 1;
        if let Some((s, _)) = &mut server {
            s.step(now_s);
            let all = s.world().aircraft.iter().map(|ac| {
                let truth = Truth {
                    pos: ac.state.pos_ned_m,
                    vel: ac.state.vel_ned_mps,
                    doing: Doing::of(&ac.state),
                };
                (ac.id, truth)
            });
            past.push_back((s.tick(), all.collect()));
            if past.len() > 600 {
                past.pop_front();
            }
        }
        // One after the other, so that the first gets blue's end of the runway.
        let playing = |s: &Seat| *s.client.phase() == Phase::Playing;
        let joining = 1 + seats.iter().take_while(|s| playing(s)).count();
        for seat in seats.iter_mut().take(joining) {
            seat.client.poll(now_s);
            match seat.client.phase() {
                Phase::Loading(_) => {
                    seat.client.loaded(&mut seat.world, fleet.clone(), now_s);
                }
                Phase::Ended(why) => {
                    return Err(format!("{}: {}", seat.name, why.sentence()).into());
                }
                Phase::Joining | Phase::Playing => {}
            }
            if *seat.client.phase() != Phase::Playing {
                continue;
            }
            seat.owed += seat.client.time_scale();
            while seat.owed >= 1.0 {
                seat.owed -= 1.0;
                seat.tick(&fields, &ground, now_s);
                seat.compare_others(&past, &ground);
            }
            let own_error = seat.compare_own(&past);
            if ticks.is_multiple_of(12) && seat.client.flying() {
                csv_line(&mut csv, seat, &fields, &ground, now_s, own_error);
            }
            while let Some(n) = seat.client.next_news() {
                seat.hear(&n, now_s, a.repeat);
            }
        }
        let finished =
            seats[0].pilot.serviced > 0 && seats.iter().all(|s| s.pilot.took_off) && !a.repeat;
        if finished && done_s.is_none() {
            done_s = Some(now_s);
        }
    }
    for s in &mut seats {
        s.client.leave();
    }
    if let Some(path) = &a.csv {
        std::fs::write(path, csv)?;
        tracing::info!("log: {}", path.display());
    }
    let mut good = true;
    for s in &mut seats {
        good &= s.report(server.is_some());
    }
    if let Some((s, _)) = &server {
        let c = s.stats();
        let all = (c.commands_missing + c.commands_on_time).max(1);
        tracing::info!(
            "server: {:.2}% of commands late, {} bad packets, {} time-outs",
            c.commands_missing as f64 / all as f64 * 100.0,
            c.bad_packets,
            c.timeouts
        );
    }
    good &= a.repeat || (seats[0].pilot.serviced > 0 && seats.iter().all(|s| s.pilot.took_off));
    tracing::info!("{}", if good { "passed" } else { "FAILED" });
    Ok(good)
}

fn start_server(data: &Path, a: &OnlineTripArgs) -> Result<(Server<Udp>, SocketAddr), Failure> {
    let port = Udp::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?
        .local_addr()?
        .port();
    let options = HostOptions {
        name: "Trip".to_owned(),
        map: MapInfo {
            theatre: a.map.clone(),
            sky: "noon".to_owned(),
            weather: Weather::default(),
            mode: Mode::Teams,
            score_limit: 0,
            seed: 11,
            wind: WindLevel::Light,
            start: Start::Runway,
        },
        port,
        places: 12,
        bots: a.bots,
    };
    let at = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut server = host::open(data, &options)?;
    // A program of the version before must be told why it cannot join.
    let mut old = Udp::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?;
    let hello = Packet::Request {
        version: PROTOCOL_VERSION - 1,
        client_salt: 1,
    };
    old.send(at, &hello.encode());
    std::thread::sleep(Duration::from_millis(20));
    server.step(0.0);
    std::thread::sleep(Duration::from_millis(20));
    match old.receive().map(|(_, d)| Packet::decode(&d)) {
        Some(Ok(Packet::Refused { reason, .. })) => {
            tracing::info!(
                "a client of protocol {} is told: {}",
                PROTOCOL_VERSION - 1,
                reason.sentence()
            );
        }
        other => return Err(format!("an old client got {other:?}").into()),
    }
    Ok((server, at))
}

/// Hands off everything on the ground: idle, brakes on.
fn hold() -> ControlInputs {
    ControlInputs {
        throttle: 0.0,
        gear_down: true,
        brake_l: 1.0,
        brake_r: 1.0,
        ..ControlInputs::default()
    }
}

fn stores(ac: &CombatAircraft) -> String {
    format!(
        "fuel {:.0} kg, {} rounds, {} AIM-9, {} AIM-120, {} flares, airframe {:.0}%",
        ac.state.fuel_kg,
        ac.gun.rounds_left,
        ac.aim9_count,
        ac.stores.count(StoreKind::Aim120c),
        ac.flares_left,
        ac.damage.airframe_hp * 100.0
    )
}

impl Pilot {
    fn new(whole_trip: bool, wait_s: f64) -> Self {
        Self {
            whole_trip,
            ready_s: None,
            wait_s,
            lane: None,
            circuit: Circuit::new(RunwayEnd::Near),
            shot: false,
            took_off: false,
            landed: false,
            serviced: 0,
            before: String::new(),
        }
    }

    /// Finds out which runway end this is, for a jet that has just appeared.
    fn line_up(&mut self, s: &AircraftState, fields: &[Pavement]) {
        let at = s.render_pos_m();
        let Some(f) = fields.iter().find(|f| f.on_runway(at.x, at.z)) else {
            return;
        };
        let near = (s.euler_rad().0 - f.heading_rad).cos() > 0.0;
        let end = if near {
            RunwayEnd::Near
        } else {
            RunwayEnd::Far
        };
        let (across, _) = f.runway_space(at.x, at.z);
        self.lane = Some((shifted(f, across), end));
        self.circuit = Circuit::new(end);
        (self.shot, self.landed) = (false, false);
    }

    fn fly(
        &mut self,
        ac: &CombatAircraft,
        ground: &dyn Fn(f64, f64) -> f64,
        now_s: f64,
    ) -> (ControlInputs, PlayerCombatCommands) {
        let mut cmds = PlayerCombatCommands::default();
        let s = &ac.state;
        let Some((lane, end)) = self.lane else {
            return (hold(), cmds);
        };
        let ready_s = *self.ready_s.get_or_insert(now_s);
        if now_s - ready_s < self.wait_s {
            return (hold(), cmds);
        }
        let spec: &AircraftSpec = &ac.airframe.spec;
        let elevation = ground(lane.centre_m[0], lane.centre_m[1]);
        let above = s.altitude_m() - elevation;
        if !self.took_off && above > 40.0 {
            self.took_off = true;
        }
        if !self.whole_trip {
            if above < 300.0 && self.circuit.leg() == Leg::TakeOff {
                return (self.circuit.fly(spec, &lane, elevation, s), cmds);
            }
            return (orbit(s, elevation + ORBIT_M), cmds);
        }
        // It lands on the other half, past those who wait on theirs.
        let lands = matches!(self.circuit.leg(), Leg::Approach | Leg::Landed);
        let way = if lands {
            let own_half = 0.5 * lane.half_width_m;
            let side = if end == RunwayEnd::Near { -1.0 } else { 1.0 };
            shifted(&lane, side * 2.0 * own_half)
        } else {
            lane
        };
        let mut inputs = self.circuit.fly(spec, &way, elevation, s);
        if self.circuit.leg() == Leg::Downwind && !self.shot && above > 350.0 {
            // Something for the crew to replace: a burst, a missile, a flare.
            cmds.master_arm = true;
            cmds.fire_gun = ac.gun.rounds_left > 400;
            cmds.fire_missile = !cmds.fire_gun;
            cmds.deploy_flare = !cmds.fire_gun;
            self.shot = !cmds.fire_gun;
        }
        if self.circuit.leg() == Leg::Landed && s.vel_ned_mps.length() < 4.0 {
            inputs = hold();
        }
        (inputs, cmds)
    }
}

/// The same field with its centre line moved this far to the right.
fn shifted(f: &Pavement, right_m: f64) -> Pavement {
    Pavement {
        centre_m: f.world_xz(right_m, 0.0),
        ..*f
    }
}

/// Climbs and circles.
fn orbit(s: &AircraftState, altitude_m: f64) -> ControlInputs {
    let (_, pitch, roll) = s.euler_rad();
    let bank = if s.agl_m > 600.0 { 0.6 } else { 0.0 };
    let climb = ((altitude_m - s.altitude_m()) * 0.001).clamp(-0.12, 0.22);
    ControlInputs {
        roll: ((bank - roll) * 0.8).clamp(-0.5, 0.5),
        pitch: ((climb - pitch) * 1.5 + 0.12 * bank).clamp(-0.2, 0.5),
        throttle: (0.6 + (170.0 - s.tas_mps) * 0.01).clamp(0.2, 0.75),
        ..ControlInputs::default()
    }
}

impl Seat {
    /// Flies one tick.
    fn tick(&mut self, fields: &[Pavement], ground: &dyn Fn(f64, f64) -> f64, now_s: f64) {
        let was = (self.pilot.took_off, self.pilot.landed);
        let (inputs, cmds) = if self.client.flying() {
            self.pilot.fly(self.world.player(), ground, now_s)
        } else {
            (hold(), PlayerCombatCommands::default())
        };
        self.client.step(&mut self.world, &inputs, &cmds, ground);
        if let Some(start) = self.client.take_new_jet() {
            self.ahead.clear();
            self.pilot.ready_s = None;
            self.pilot.line_up(&self.world.player().state, fields);
            let at = self.world.player().state.render_pos_m();
            tracing::info!(
                "{now_s:7.2} s  {}: new jet {}, at x {:.1} z {:.1}",
                self.name,
                start.label().to_lowercase(),
                at.x,
                at.z
            );
        }
        let me = self.world.player();
        if self.pilot.took_off && !was.0 {
            tracing::info!("{now_s:7.2} s  {}: took off", self.name);
        }
        let legs = self.pilot.circuit.leg();
        if legs == Leg::Landed && !was.1 && me.is_alive() && me.state.vel_ned_mps.length() < 0.3 {
            self.pilot.landed = true;
            self.pilot.before = stores(me);
            tracing::info!(
                "{now_s:7.2} s  {}: landed and stopped; {}",
                self.name,
                self.pilot.before
            );
        }
        if self.client.flying() {
            let state = &self.world.player().state;
            let entry = (self.client.tick(), state.pos_ned_m, Doing::of(state));
            self.ahead.push_back(entry);
        }
    }

    /// Compares the own jet, as it was drawn, with where the server had it at
    /// the same tick. Returns the newest error, metres.
    fn compare_own(&mut self, past: &Past) -> Option<f64> {
        let id = u32::from(self.client.own_id()?);
        let (mut newest, (first, last)) = (None, (past.front()?.0, past.back()?.0));
        while let Some(&(tick, pos, _)) = self.ahead.front() {
            if tick > last {
                break;
            }
            self.ahead.pop_front();
            if tick < first {
                continue;
            }
            if let Some(t) = past[(tick - first) as usize].1.get(&id) {
                let error = pos.distance(t.pos);
                self.own[t.doing as usize].0.push(error);
                newest = Some(error);
            }
        }
        newest
    }

    /// Compares the other jets, as they are drawn, with where they were.
    fn compare_others(&mut self, past: &Past, ground: &dyn Fn(f64, f64) -> f64) {
        let Some(view) = self.client.view_tick() else {
            return;
        };
        let at = view + 1.0;
        let i = past.partition_point(|(t, _)| f64::from(*t) <= at);
        let (Some((t0, a)), Some((_, b))) =
            (i.checked_sub(1).and_then(|i| past.get(i)), past.get(i))
        else {
            return;
        };
        for ac in self.world.aircraft.iter().skip(1) {
            let id = ac.id - 1_000;
            let (Some(p), Some(q)) = (a.get(&id), b.get(&id)) else {
                continue;
            };
            let k = p.doing as usize;
            let real = p.pos.lerp(q.pos, at - f64::from(*t0));
            let shown = ac.state.pos_ned_m;
            self.others[k].0.push(shown.distance(real));
            if let Some(last) = self.last_seen.insert(ac.id, shown) {
                let jump = (shown - last - p.vel * SIM_DT_S).length();
                // A new jet is not a jump.
                if jump < 100.0 {
                    self.jumps[k].0.push(jump);
                }
            }
            if p.doing == Doing::Stands {
                let gear = &ac.airframe.spec.gear;
                for (leg, pressed) in [&gear.main_l, &gear.main_r]
                    .into_iter()
                    .zip(&ac.state.gear.compression_m[1..])
                {
                    let wheel = shown + ac.state.att * DVec3::from_array(leg.contact_body_m);
                    let above = -wheel.z + pressed - ground(wheel.y, -wheel.x);
                    self.wheels.0.push(above.abs());
                }
            }
        }
    }

    fn hear(&mut self, news: &News, now_s: f64, again: bool) {
        match news {
            News::Serviced => {
                self.pilot.serviced += 1;
                tracing::info!(
                    "{now_s:7.2} s  {}: rearmed; {}",
                    self.name,
                    stores(self.world.player())
                );
                if again {
                    // A new jet is at the right end of the runway.
                    self.client.respawn();
                }
            }
            News::Kill { victim, killer, .. } => {
                tracing::info!("{now_s:7.2} s  {}: {victim} lost, by {killer:?}", self.name);
            }
            News::Spawned
            | News::Hit(_)
            | News::Chat(..)
            | News::RoundOver(_)
            | News::RoundStart => {}
        }
    }

    /// Prints what was measured, and says whether it is good enough.
    fn report(&mut self, measured: bool) -> bool {
        let (c, link) = (self.client.stats(), self.client.link());
        tracing::info!(
            "{}: {} snapshots, {} corrected the own flight ({:.2}%), round trip {:.0} ms",
            self.name,
            c.snapshots,
            c.corrections,
            c.corrections as f64 / c.snapshots.max(1) as f64 * 100.0,
            link.rtt_s * 1_000.0
        );
        if !measured {
            return true;
        }
        for (k, (_, name)) in Doing::ALL.iter().enumerate() {
            tracing::info!("  own jet {name}: {}", self.own[k].line());
        }
        for (k, (_, name)) in Doing::ALL.iter().enumerate() {
            tracing::info!("  others {name}: {}", self.others[k].line());
            tracing::info!("    jump in a tick: {}", self.jumps[k].line());
        }
        tracing::info!("  others' wheels off the ground: {}", self.wheels.line());
        self.own[0].at(0.99) < OWN_LIMIT_M
            && self.own[1].at(0.99) < OWN_LIMIT_M
            && self.others[0].at(0.99) < OTHERS_LIMIT_M
            && self.others[1].at(0.99) < OTHERS_LIMIT_M
    }
}

fn csv_line(
    out: &mut String,
    seat: &Seat,
    fields: &[Pavement],
    ground: &dyn Fn(f64, f64) -> f64,
    now_s: f64,
    error: Option<f64>,
) {
    let s = &seat.world.player().state;
    let at = s.render_pos_m();
    let along = fields.first().map_or(0.0, |f| f.runway_space(at.x, at.z).1);
    let doing = Doing::ALL[Doing::of(s) as usize].1;
    let error = error.map_or_else(String::new, |e| format!("{:.2}", e * 1_000.0));
    // Writing to a string cannot fail.
    let _ = writeln!(
        out,
        "{now_s:.2},{},{},{doing},{along:.1},{:.2},{:.2},{error}",
        seat.name,
        seat.client.tick(),
        at.y - ground(at.x, at.z),
        s.vel_ned_mps.length()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_are_sorted_before_they_are_read() {
        let mut e = Errors(vec![0.3, 0.1, 0.2]);
        assert_eq!((e.at(0.0), e.at(0.5), e.at(1.0)), (0.1, 0.2, 0.3));
        assert_eq!(Errors::default().at(0.99), 0.0);
        assert!(e.line().contains("worst 300.0 mm"));
    }

    #[test]
    fn a_lane_lies_beside_the_centre_line() {
        let f = Pavement::new([100.0, 50.0], 73.0, 3_000.0, 45.0);
        let lane = shifted(&f, 11.0);
        let (across, along) = f.runway_space(lane.centre_m[0], lane.centre_m[1]);
        assert!((across - 11.0).abs() < 1e-9 && along.abs() < 1e-9);
    }
}
