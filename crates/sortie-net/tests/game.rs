//! A server and several clients play over simulated networks. The clock is
//! simulated too, so minutes of play take seconds and give the same result
//! each time.

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use glam::{DVec2, DVec3};
use sortie_core::sky_state::Weather;
use sortie_net::browse::Browser;
use sortie_net::client::{Client, News, Phase};
use sortie_net::fleet::{Fleet, JETS};
use sortie_net::packet::Refusal;
use sortie_net::protocol::{MapInfo, Mode};
use sortie_net::server::{Server, ServerConfig};
use sortie_net::transport::{LinkProfile, SimEndpoint, SimNetwork};
use sortie_sim::SIM_DT_S;
use sortie_sim::aircraft::{AircraftState, ControlInputs};
use sortie_sim::clouds::Clouds;
use sortie_sim::combat::{CombatWorld, PlayerCombatCommands};
use sortie_sim::wind::WindLevel;

const GROUND_M: f64 = 1_000.0;

fn fleet() -> Fleet {
    Fleet::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data")).expect("aircraft")
}

fn address(i: u16) -> SocketAddr {
    SocketAddr::from(([10, 0, 0, 1], 1_000 + i))
}

fn config(mode: Mode, bots: u8) -> ServerConfig {
    ServerConfig {
        name: "Test".to_owned(),
        map: MapInfo {
            theatre: "sierra".to_owned(),
            sky: "noon".to_owned(),
            weather: Weather::default(),
            mode,
            score_limit: 0,
            seed: 9,
            wind: WindLevel::Strong,
        },
        places: 12,
        bots,
        content: 77,
        arena: (0.0, 0.0),
        bytes_per_s: 40_000.0,
        pavements: Vec::new(),
        clouds: Default::default(),
    }
}

/// Weaves at medium height, each pilot in another rhythm, and turns back when
/// the middle of the fight is far behind.
fn weave(s: &AircraftState, t: f64, i: usize) -> ControlInputs {
    let (heading, pitch, roll) = s.euler_rad();
    let p = s.pos_ned_m;
    let home = (-p.y).atan2(-p.x) - heading;
    let away = p.truncate().length() > 5_000.0 && home.cos() < 0.5;
    let bank = if away {
        0.9_f64.copysign(home.sin())
    } else {
        0.9 * (t * (0.25 + 0.05 * i as f64) + i as f64).sin()
    };
    let climb = ((GROUND_M + 1_900.0 - s.altitude_m()) * 0.0004).clamp(-0.12, 0.12);
    ControlInputs {
        roll: ((bank - roll) * 0.8).clamp(-0.6, 0.6),
        pitch: ((climb - pitch) * 1.5 + 0.12 * bank.abs()).clamp(-0.2, 0.5),
        throttle: 0.8,
        ..ControlInputs::default()
    }
}

struct Seat {
    client: Client<SimEndpoint>,
    world: CombatWorld,
    owed: f64,
    news: Vec<News>,
    /// How far off others within 10 km were shown, metres.
    errors: Vec<f64>,
}

struct Game {
    net: SimNetwork,
    server: Server<SimEndpoint>,
    seats: Vec<Seat>,
    now_s: f64,
    /// True positions by tick.
    truth: VecDeque<(u32, HashMap<u32, DVec3>)>,
}

impl Game {
    fn new(config: ServerConfig, links: &[LinkProfile]) -> Self {
        let net = SimNetwork::new(5);
        let end = net.endpoint(address(0), LinkProfile::LAN);
        let ground = Box::new(|_: f64, _: f64| GROUND_M);
        let mut game = Self {
            server: Server::new(config, fleet(), ground, end),
            net,
            seats: Vec::new(),
            now_s: 0.0,
            truth: VecDeque::new(),
        };
        for l in links {
            game.join(*l, 77);
        }
        game
    }

    fn join(&mut self, link: LinkProfile, content: u64) {
        let i = self.seats.len();
        let end = self.net.endpoint(address(i as u16 + 1), link);
        // Everybody flies another kind of jet.
        let jet = Arc::clone(fleet().get(i as u8 % 3));
        let start =
            AircraftState::airborne(&jet.spec, DVec3::NEG_Z * 9_000.0, 0.0, 200.0, 0.5, 0.8);
        self.seats.push(Seat {
            client: Client::join(end, address(0), &format!("P{i}"), content, self.now_s),
            world: CombatWorld::new(jet, start, 3),
            owed: 0.0,
            news: Vec::new(),
            errors: Vec::new(),
        });
    }

    fn run(
        &mut self,
        seconds: f64,
        mut fly: impl FnMut(usize, &CombatWorld, f64) -> (ControlInputs, PlayerCombatCommands),
    ) {
        let ticks = (seconds / SIM_DT_S) as u32;
        for _ in 0..ticks {
            self.now_s += SIM_DT_S;
            self.net.advance(SIM_DT_S);
            self.server.step(self.now_s);
            let now: HashMap<u32, DVec3> = self
                .server
                .world()
                .aircraft
                .iter()
                .map(|a| (a.id, a.state.pos_ned_m))
                .collect();
            self.truth.push_back((self.server.tick(), now));
            if self.truth.len() > 600 {
                self.truth.pop_front();
            }
            for (i, seat) in self.seats.iter_mut().enumerate() {
                seat.client.poll(self.now_s);
                if matches!(seat.client.phase(), Phase::Loading(_)) {
                    seat.client.loaded(&mut seat.world, fleet(), self.now_s);
                }
                if *seat.client.phase() != Phase::Playing {
                    continue;
                }
                seat.owed += seat.client.time_scale();
                while seat.owed >= 1.0 {
                    seat.owed -= 1.0;
                    let (inputs, cmds) = fly(i, &seat.world, self.now_s);
                    let ground = |_: f64, _: f64| GROUND_M;
                    seat.client.step(&mut seat.world, &inputs, &cmds, &ground);
                    seat.compare(&self.truth);
                }
                while let Some(n) = seat.client.next_news() {
                    seat.news.push(n);
                }
            }
        }
    }

    fn weave(&mut self, seconds: f64) {
        self.run(seconds, |i, w, t| {
            (
                weave(&w.player().state, t, i),
                PlayerCombatCommands::default(),
            )
        });
    }
}

impl Seat {
    /// Checks what is shown against the server's past.
    fn compare(&mut self, truth: &VecDeque<(u32, HashMap<u32, DVec3>)>) {
        let Some(view) = self.client.view_tick() else {
            return;
        };
        let at = view + 1.0;
        let i = truth.partition_point(|(t, _)| f64::from(*t) <= at);
        let (Some((t0, a)), Some((_, b))) =
            (i.checked_sub(1).and_then(|i| truth.get(i)), truth.get(i))
        else {
            return;
        };
        for ac in self.world.aircraft.iter().skip(1) {
            let id = ac.id - 1_000;
            if let (Some(p), Some(q)) = (a.get(&id), b.get(&id)) {
                let real = p.lerp(*q, at - f64::from(*t0));
                let me = self.world.player().state.pos_ned_m;
                if (me - real).length() < 10_000.0 {
                    self.errors.push((real - ac.state.pos_ned_m).length());
                }
            }
        }
    }

    fn percentile(&mut self, p: f64) -> f64 {
        self.errors.sort_unstable_by(f64::total_cmp);
        let i = (self.errors.len() as f64 * p) as usize;
        self.errors.get(i).copied().unwrap_or(f64::INFINITY)
    }
}

/// Plays and reports what a player would notice.
#[allow(clippy::print_stdout)]
fn measure(name: &str, players: usize, bots: u8, link: LinkProfile, seconds: f64) -> Game {
    let mut g = Game::new(config(Mode::FreeForAll, bots), &vec![link; players]);
    g.weave(5.0);
    let before: Vec<_> = g.seats.iter().map(|s| s.client.stats()).collect();
    let bytes: u64 = g.net.bytes_to(address(1));
    let up = g.net.bytes_to(address(0));
    for s in &mut g.seats {
        s.errors.clear();
    }
    g.weave(seconds);
    let down_kbit = (g.net.bytes_to(address(1)) - bytes) as f64 * 8.0 / seconds / 1_000.0;
    let up_kbit =
        (g.net.bytes_to(address(0)) - up) as f64 * 8.0 / seconds / 1_000.0 / players as f64;
    let s = g.server.stats();
    let missing =
        s.commands_missing as f64 / (s.commands_missing + s.commands_on_time).max(1) as f64;
    let (mut p99, mut guessed, mut fixed) = (0.0_f64, 0.0_f64, 0.0_f64);
    for (seat, b) in g.seats.iter_mut().zip(before) {
        let a = seat.client.stats();
        p99 = p99.max(seat.percentile(0.99));
        guessed = guessed.max((a.guessed - b.guessed) as f64 / (a.shown - b.shown).max(1) as f64);
        fixed = fixed.max(
            (a.corrections - b.corrections) as f64 / (a.snapshots - b.snapshots).max(1) as f64,
        );
    }
    println!(
        "{name}: {players} players, {bots} AI, {seconds} s: others p99 {p99:.3} m, guessed {:.2}%, \
         own corrections {:.2}% of snapshots, commands late {:.2}%, down {down_kbit:.0} kbit/s, \
         up {up_kbit:.0} kbit/s",
        guessed * 100.0,
        fixed * 100.0,
        missing * 100.0,
    );
    for seat in &g.seats {
        assert_eq!(*seat.client.phase(), Phase::Playing, "{name}");
        assert!(seat.client.flying(), "{name}");
        // Everybody else is in sight.
        assert_eq!(
            seat.world.aircraft.len(),
            players + usize::from(bots),
            "{name}"
        );
    }
    assert!(p99 < 0.2, "{name}: others are shown {p99} m off");
    // Losses come in runs of about four packets, longer than the view is
    // behind, so some guessing is unavoidable. The error above includes it.
    assert!(guessed < 0.04, "{name}: {guessed} guessed");
    assert!(fixed < 0.05, "{name}: {fixed} corrected");
    g
}

#[test]
fn two_players_on_good_links() {
    measure("lan", 2, 0, LinkProfile::LAN, 60.0);
    measure("broadband", 2, 0, LinkProfile::BROADBAND, 60.0);
}

#[test]
fn two_players_on_bad_wifi() {
    measure("bad wifi", 2, 0, LinkProfile::BAD_WIFI, 120.0);
}

#[test]
fn ten_players_on_bad_wifi() {
    measure("bad wifi", 10, 0, LinkProfile::BAD_WIFI, 60.0);
}

#[test]
fn a_hostile_link_stays_connected() {
    let links = [
        LinkProfile::HOSTILE,
        LinkProfile::LONG_HAUL,
        LinkProfile::LAN,
    ];
    let mut g = Game::new(config(Mode::FreeForAll, 0), &links);
    g.weave(60.0);
    for s in &g.seats {
        assert_eq!(*s.client.phase(), Phase::Playing);
        assert!(s.client.flying());
        assert_eq!(s.world.aircraft.len(), 3);
    }
    assert_eq!(g.server.stats().timeouts, 0);
}

#[test]
fn other_files_are_refused_and_so_is_one_player_too_many() {
    let mut c = config(Mode::Duel, 0);
    c.places = 8;
    let mut g = Game::new(c, &[LinkProfile::LAN]);
    g.join(LinkProfile::LAN, 78);
    g.weave(1.0);
    assert_eq!(*g.seats[1].client.phase(), Phase::Ended(Refusal::Content));
    g.join(LinkProfile::LAN, 77);
    g.join(LinkProfile::LAN, 77);
    g.weave(1.0);
    let full = g
        .seats
        .iter()
        .filter(|s| *s.client.phase() == Phase::Ended(Refusal::Full))
        .count();
    assert_eq!((g.server.players(), full), (2, 1));
}

#[test]
fn everybody_is_hidden_by_the_same_clouds() {
    let sky = || {
        let w = Weather::Storm;
        Clouds::over(DVec2::splat(-20_000.0), 40_000.0, 1_000.0, w, w.wind())
    };
    let mut set = config(Mode::FreeForAll, 0);
    set.map.weather = Weather::Storm;
    set.clouds = sky();
    let mut game = Game::new(set, &[LinkProfile::LAN]);
    // The server has been up for a while before the second player joins.
    game.run(20.0, |_, _, _| Default::default());
    game.join(LinkProfile::LAN, 77);
    for seat in &mut game.seats {
        seat.world.clouds = sky();
    }
    game.run(5.0, |_, _, _| Default::default());
    let there = game.server.world().clouds.drift_m();
    assert!(there.length() > 400.0, "{there}");
    for seat in &game.seats {
        let here = seat.world.clouds.drift_m();
        // A client is a few ticks ahead; the wind moves 18 m a second.
        assert!((here - there).length() < 6.0, "{here} {there}");
    }
}

#[test]
fn a_player_who_vanishes_or_leaves_is_removed() {
    let mut g = Game::new(config(Mode::FreeForAll, 0), &[LinkProfile::LAN; 3]);
    g.weave(3.0);
    assert_eq!(g.seats[0].world.aircraft.len(), 3);
    g.seats[1].client.leave();
    let dead = LinkProfile {
        loss: 1.0,
        ..LinkProfile::LAN
    };
    g.net.set_link(address(3), dead);
    // The rest of the link is judged by the slower side.
    g.net.set_link(
        address(3),
        LinkProfile {
            delay_s: 0.002,
            ..dead
        },
    );
    g.weave(8.0);
    assert_eq!(g.server.players(), 1);
    assert_eq!(g.seats[0].world.aircraft.len(), 1);
    assert_eq!(*g.seats[2].client.phase(), Phase::Ended(Refusal::TimedOut));
}

#[test]
fn a_slow_machine_may_take_long_to_load_the_map() {
    let mut g = Game::new(config(Mode::FreeForAll, 0), &[LinkProfile::BROADBAND]);
    for _ in 0..1_200 {
        g.now_s += SIM_DT_S;
        g.net.advance(SIM_DT_S);
        g.server.step(g.now_s);
        let client = &mut g.seats[0].client;
        if !matches!(client.phase(), Phase::Loading(_)) {
            client.poll(g.now_s);
        }
    }
    // Twenty seconds without a word, as a blocked program does.
    for _ in 0..2_400 {
        g.now_s += SIM_DT_S;
        g.net.advance(SIM_DT_S);
        g.server.step(g.now_s);
    }
    let seat = &mut g.seats[0];
    seat.client.loaded(&mut seat.world, fleet(), g.now_s);
    g.weave(3.0);
    assert_eq!(*g.seats[0].client.phase(), Phase::Playing);
    assert!(g.seats[0].client.flying());
}

#[test]
fn servers_are_found_and_forgotten() {
    let mut g = Game::new(config(Mode::Teams, 3), &[LinkProfile::LAN]);
    let end = g.net.endpoint(address(50), LinkProfile::LAN);
    let mut b = Browser::new(end, vec![address(0), address(40)]);
    for _ in 0..180 {
        g.weave(SIM_DT_S * 1.5);
        b.poll(g.now_s);
    }
    let [one] = b.found() else {
        panic!("{:?}", b.found());
    };
    assert_eq!(one.address, address(0));
    assert_eq!((one.info.players, one.info.bots), (1, 3));
    assert!(one.ping_ms < 30, "{}", one.ping_ms);
    b.poll(g.now_s + 10.0);
    assert!(b.found().is_empty());
}

#[test]
fn everybody_sees_which_jet_the_others_fly() {
    let mut g = Game::new(config(Mode::FreeForAll, 6), &[LinkProfile::BROADBAND; 3]);
    g.weave(5.0);
    let kinds = |w: &CombatWorld| {
        let mut all: Vec<_> = w
            .aircraft
            .iter()
            .map(|a| a.airframe.spec.id.clone())
            .collect();
        all.sort_unstable();
        all
    };
    let real = kinds(g.server.world());
    assert_eq!(real.len(), 9);
    for id in JETS {
        assert_eq!(real.iter().filter(|k| *k == id).count(), 3, "{real:?}");
    }
    for seat in &g.seats {
        assert_eq!(kinds(&seat.world), real);
    }
}

#[test]
fn a_crash_is_scored_and_followed_by_a_new_aircraft() {
    let mut g = Game::new(config(Mode::FreeForAll, 0), &[LinkProfile::BROADBAND; 2]);
    // Player 0 dives into the ground.
    let dive = |i: usize, w: &CombatWorld, t: f64| {
        let mut c = weave(&w.player().state, t, i);
        if i == 0 && t < 20.0 {
            let (_, pitch, roll) = w.player().state.euler_rad();
            c.roll = (-roll).clamp(-0.5, 0.5);
            c.pitch = ((-0.9 - pitch) * 2.0).clamp(-1.0, 1.0);
        }
        (c, PlayerCombatCommands::default())
    };
    g.run(35.0, dive);
    let board = g.seats[0].client.roster();
    let me = board.iter().find(|e| e.name == "P0").expect("listed");
    assert!(me.deaths >= 1, "{me:?}");
    assert_eq!(me.kills, 0);
    assert!(g.seats[0].client.flying());
    let spawns = g.seats[0].news.iter().filter(|n| **n == News::Spawned);
    assert!(spawns.count() >= 2);
    let seen = |n: &News| matches!(n, News::Kill { victim, killer: None, .. } if victim == "P0");
    assert!(g.seats[1].news.iter().any(seen));
}

#[test]
fn ai_pilots_fight_and_the_round_ends() {
    let mut c = config(Mode::Teams, 6);
    c.map.score_limit = 1;
    let mut g = Game::new(c, &[LinkProfile::BROADBAND]);
    g.weave(180.0);
    let over = |n: &News| matches!(n, News::RoundOver(Some(_)));
    let news = &g.seats[0].news;
    assert!(news.iter().any(over), "{news:?}");
    assert!(news.contains(&News::RoundStart));
}

/// The long check of the plan: ten minutes each. Run it with
/// `cargo test -p sortie-net --release -- --ignored --nocapture`.
#[test]
#[ignore = "ten simulated minutes, for docs/perf-log.md"]
fn ten_minutes_with_ten_players_and_ai() {
    measure("bad wifi, long", 10, 22, LinkProfile::BAD_WIFI, 600.0);
}

#[test]
fn everybody_sees_the_livery_that_each_pilot_chose() {
    let mut g = Game::new(config(Mode::FreeForAll, 1), &[LinkProfile::LAN; 3]);
    // The last one comes from a game with a livery that this one lacks.
    for (seat, livery) in g.seats.iter_mut().zip(["black", "leader", "zebra-2030"]) {
        seat.client.wear(livery);
    }
    g.weave(4.0);
    let seen = |g: &Game, i: usize| {
        let mut worn: Vec<String> = g.seats[i]
            .client
            .liveries()
            .map(|(_, _, livery)| livery.to_owned())
            .collect();
        worn.sort();
        worn
    };
    assert_eq!(seen(&g, 0), ["aggressor", "leader", "zebra-2030"]);
    assert_eq!(seen(&g, 1), ["aggressor", "black", "zebra-2030"]);
    // The numbers are those of the aircraft in the world.
    let shown: Vec<u32> = g.seats[0].world.aircraft.iter().map(|a| a.id).collect();
    for (id, _, _) in g.seats[0].client.liveries() {
        assert!(shown.contains(&id), "{id} is not in {shown:?}");
    }
}
