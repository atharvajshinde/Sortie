//! A server and several clients play over simulated networks. The clock is
//! simulated too, so minutes of play take seconds and give the same result
//! each time.

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use glam::{DVec2, DVec3};
use sortie_core::ships::{Guard, Ship, ShipKind, ShipPlan};
use sortie_core::sky_state::Weather;
use sortie_net::browse::Browser;
use sortie_net::client::{Client, News, Phase};
use sortie_net::fleet::{Fleet, ONLINE_JETS};
use sortie_net::packet::Refusal;
use sortie_net::protocol::{MapInfo, Mode, Start};
use sortie_net::server::{Server, ServerConfig};
use sortie_net::transport::{LinkProfile, SimEndpoint, SimNetwork};
use sortie_sim::SIM_DT_S;
use sortie_sim::aircraft::{AircraftState, ControlInputs};
use sortie_sim::airframe::Airframe;
use sortie_sim::bombs::predict_impact;
use sortie_sim::clouds::Clouds;
use sortie_sim::combat::{CombatAircraft, CombatWorld, ExplosionKind, PlayerCombatCommands};
use sortie_sim::damage::break_part;
use sortie_sim::ejection::Verdict;
use sortie_sim::gear::Pavement;
use sortie_sim::ship_defence::ship_id;
use sortie_sim::stores::StoreKind;
use sortie_sim::systems::spec::Device;
use sortie_sim::systems::{Panel, Part, Switch};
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
            start: Start::Air,
        },
        places: 12,
        bots,
        content: 77,
        arena: (0.0, 0.0),
        bytes_per_s: 40_000.0,
        pavements: Vec::new(),
        cover: None,
        clouds: Default::default(),
        ships: Vec::new(),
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
    /// Height of the flat ground everywhere, metres.
    ground_m: f64,
    /// True positions by tick.
    truth: VecDeque<(u32, HashMap<u32, DVec3>)>,
}

impl Game {
    fn new(config: ServerConfig, links: &[LinkProfile]) -> Self {
        Self::over(GROUND_M, config, links)
    }

    fn over(ground_m: f64, config: ServerConfig, links: &[LinkProfile]) -> Self {
        let net = SimNetwork::new(5);
        let end = net.endpoint(address(0), LinkProfile::LAN);
        let ground = Box::new(move |_: f64, _: f64| ground_m);
        let mut game = Self {
            server: Server::new(config, fleet(), ground, end),
            net,
            seats: Vec::new(),
            now_s: 0.0,
            ground_m,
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
                    let ground = |_: f64, _: f64| self.ground_m;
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
    // The computer's jets go through the kinds in pairs.
    let ai = 2 * ONLINE_JETS.len() as u8;
    let mut g = Game::new(config(Mode::FreeForAll, ai), &[LinkProfile::BROADBAND; 3]);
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
    assert_eq!(real.len(), 3 + usize::from(ai));
    for id in ONLINE_JETS {
        assert!(real.iter().any(|k| k == id), "no {id} in {real:?}");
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

/// Long ten-minute soak benchmark. Run it with
/// `cargo test -p sortie-net --release -- --ignored --nocapture`.
#[test]
#[ignore = "ten simulated minutes soak benchmark"]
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

#[test]
fn a_jet_for_free_flight_only_gets_no_place() {
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft/xf15");
    let xf15 = Airframe::load(&data).expect("xf15");
    // An honest client does not even ask.
    let mut g = Game::new(config(Mode::FreeForAll, 0), &[LinkProfile::LAN; 2]);
    let start = AircraftState::airborne(&xf15.spec, DVec3::NEG_Z * 9_000.0, 0.0, 200.0, 0.5, 0.8);
    g.seats[0].world = CombatWorld::new(xf15, start, 3);
    g.weave(2.0);
    assert_eq!(*g.seats[0].client.phase(), Phase::Ended(Refusal::Loadout));
    assert_eq!(*g.seats[1].client.phase(), Phase::Playing);
    assert_eq!(g.server.world().aircraft.len(), 1);
    assert!(
        g.server
            .world()
            .aircraft
            .iter()
            .all(|a| a.airframe.spec.id != "xf15")
    );
}

#[test]
fn the_server_itself_refuses_a_jet_for_free_flight_only() {
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft/xf15");
    let xf15 = Airframe::load(&data).expect("xf15");
    let mut g = Game::new(config(Mode::FreeForAll, 4), &[LinkProfile::LAN]);
    // A server whose first place is that jet, and a client that asks for it.
    let end = g.net.endpoint(address(0), LinkProfile::LAN);
    let ground = Box::new(|_: f64, _: f64| GROUND_M);
    let only = config(Mode::FreeForAll, 4);
    g.server = Server::new(only, Fleet::from(xf15), ground, end);
    g.weave(2.0);
    assert_eq!(*g.seats[0].client.phase(), Phase::Ended(Refusal::Loadout));
    assert_eq!(g.server.players(), 0);
    assert!(g.server.world().aircraft.is_empty(), "no AI pilot flies it");
}

#[test]
fn invalid_loadout_is_refused_and_unearned_shots_are_ignored() {
    let mut g = Game::new(config(Mode::FreeForAll, 0), &[LinkProfile::LAN; 2]);
    // Player 0 asks for a loadout index that does not exist on the F-16C.
    g.seats[0].client.carry(9);
    // Player 1 asks for the light loadout (2 AIM-9Ms, 0 AIM-120Cs, 0 Mk 82s).
    g.seats[1].client.carry(0);
    g.weave(2.0);
    assert_eq!(
        *g.seats[0].client.phase(),
        Phase::Ended(Refusal::Loadout),
        "invalid loadout must be refused"
    );
    assert_eq!(g.server.players(), 1);
    assert_eq!(g.server.world().aircraft.len(), 1);
    assert_eq!(*g.seats[1].client.phase(), Phase::Playing);

    // Player 1 tries to fire an AIM-120 and drop a bomb anyway.
    let mut tried = false;
    g.run(2.0, |i, w, t| {
        let mut cmds = PlayerCombatCommands {
            master_arm: true,
            ..PlayerCombatCommands::default()
        };
        if i == 1 && !tried && t > 2.5 {
            tried = true;
            cmds.fire_aim120 = Some(DVec3::new(-0.8, 3.3, 0.5));
            cmds.drop_bomb = Some(DVec3::new(-0.2, 0.15, 1.25));
            cmds.locked_target_id = w.aircraft.get(1).map(|a| a.id);
        }
        (weave(&w.player().state, t, i), cmds)
    });
    assert!(g.server.world().missiles.is_empty());
    assert!(g.server.world().bombs.is_empty());
}

#[test]
fn aim120_kill_between_two_clients() {
    let mut c = config(Mode::Duel, 0);
    c.map.wind = WindLevel::Calm;
    let mut g = Game::new(c, &[LinkProfile::BROADBAND; 2]);
    // Both fly the F-16C intercept loadout (index 2: 2 AIM-9M, 2 AIM-120C).
    g.seats[0].client.carry(2);
    g.seats[1].client.carry(0);
    g.run(1.5, |_, _, _| Default::default());
    assert_eq!(g.seats[0].world.player().aim120_count, 2);

    let mut fired = false;
    let mut saw_radar_missile = false;
    let level = |w: &CombatWorld| {
        let (_, pitch, roll) = w.player().state.euler_rad();
        ControlInputs {
            roll: (-roll * 1.2).clamp(-0.5, 0.5),
            pitch: ((0.03 - pitch) * 2.0).clamp(-0.3, 0.4),
            throttle: 0.85,
            ..ControlInputs::default()
        }
    };
    g.run(20.0, |i, w, t| {
        let mut cmds = PlayerCombatCommands {
            master_arm: true,
            ..PlayerCombatCommands::default()
        };
        if i == 0 {
            let target = w.aircraft.iter().find(|a| a.id != 1 && a.is_alive());
            cmds.locked_target_id = target.map(|a| a.id);
            if !fired && t > 2.0 && target.is_some() {
                fired = true;
                cmds.fire_aim120 = Some(DVec3::new(-0.8, 3.3, 0.5));
            }
            saw_radar_missile |= w.missiles.iter().any(|m| m.radar.is_some());
        }
        (level(w), cmds)
    });

    assert!(fired, "client 0 should have locked client 1 and fired");
    assert!(
        saw_radar_missile,
        "client 0 should see its AIM-120 in flight"
    );
    assert!(
        g.seats[0].world.player().aim120_count < 2,
        "server should decrement AIM-120 count"
    );
    let killed = g.seats[0].news.iter().any(|n| {
        matches!(
            n,
            News::Kill {
                victim,
                killer: Some(k),
                killer_is_me: true,
                ..
            } if victim == "P1" && k == "P0"
        )
    });
    assert!(killed, "expected AIM-120 kill news: {:?}", g.seats[0].news);
    let p0 = g.seats[0]
        .client
        .roster()
        .iter()
        .find(|e| e.name == "P0")
        .expect("P0 on roster");
    assert!(p0.kills >= 1, "{p0:?}");
}

#[test]
fn bomb_hit_between_two_clients() {
    let mut c = config(Mode::Duel, 0);
    c.map.wind = WindLevel::Calm;
    let mut g = Game::new(c, &[LinkProfile::LAN; 2]);
    // Player 0 carries F-16C strike loadout (index 3: 2 AIM-9M, 2 AIM-120C, 2 Mk 82).
    g.seats[0].client.carry(3);
    g.seats[1].client.carry(0);
    g.run(1.5, |_, _, _| Default::default());
    assert_eq!(g.seats[0].world.player().stores.count(StoreKind::Mk82), 2);

    // Player 1 descends smoothly to ~35 m AGL (inside Mk 82's 60 m blast radius)
    // along its spawn heading (west along x = 0). Player 0 descends to ~300 m AGL
    // (fall time ~7.8 s > 2 s fuze arm delay) along its spawn heading (east along
    // x = 0), tracks CCIP against Player 1's future point, and drops a Mk 82.
    let steer_to =
        |s: &AircraftState, target_xy: DVec2, target_alt_m: f64, throttle: f64, airbrake: f64| {
            let (hdg, pitch_rad, roll) = s.euler_rad();
            let to = target_xy - s.pos_ned_m.truncate();
            let want_hdg = to.y.atan2(to.x);
            let err = (want_hdg - hdg + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
                - std::f64::consts::PI;
            let bank = (err * 1.5).clamp(-0.5, 0.5);
            let alt_err = target_alt_m - s.altitude_m();
            let want_gamma = (alt_err * 0.0018).clamp(-0.68, 0.30);
            let horiz = s.vel_ned_mps.truncate().length().max(1.0);
            let gamma = (-s.vel_ned_mps.z).atan2(horiz);
            let pitch_cmd =
                ((want_gamma - gamma) * 3.0 + (want_gamma - pitch_rad) * 0.4 + 0.12 * bank.abs())
                    .clamp(-0.55, 0.85);
            ControlInputs {
                roll: ((bank - roll) * 1.0).clamp(-0.6, 0.6),
                pitch: pitch_cmd,
                throttle,
                airbrake,
                ..ControlInputs::default()
            }
        };
    let mut dropped = false;
    let mut saw_bomb = [false, false];
    let mut saw_bomb_explosion = [false, false];
    let mut min_blast_dist = f64::INFINITY;
    g.run(60.0, |i, w, t| {
        let s = &w.player().state;
        saw_bomb[i] |= !w.bombs.is_empty();
        if let Some(ex) = w.explosions.iter().find(|e| e.kind == ExplosionKind::Bomb) {
            saw_bomb_explosion[i] = true;
            if i == 1 {
                min_blast_dist = min_blast_dist.min(ex.pos_ned_m.distance(s.pos_ned_m));
            }
        }
        let mut cmds = PlayerCombatCommands {
            master_arm: true,
            ..PlayerCombatCommands::default()
        };
        if i == 1 {
            // Keep speed around 135 m/s so descent flares cleanly at 20 m AGL well before crossing.
            let fast = s.vel_ned_mps.length() > 135.0;
            let brake = if fast { 1.0 } else { 0.0 };
            let throttle = if fast { 0.05 } else { 0.35 };
            let inputs = steer_to(
                s,
                DVec2::new(0.0, -100_000.0),
                GROUND_M + 20.0,
                throttle,
                brake,
            );
            return (inputs, cmds);
        }
        let target = w.aircraft.iter().find(|a| a.id != 1 && a.is_alive());
        let brake = if s.vel_ned_mps.length() > 115.0 {
            1.0
        } else {
            0.0
        };
        let throttle = if s.vel_ned_mps.length() > 115.0 {
            0.05
        } else {
            0.35
        };
        if let Some(tgt) = target {
            let flat = |_: f64, _: f64| GROUND_M;
            let still = |_: DVec3| DVec3::ZERO;
            let impact = predict_impact(
                &w.bomb_spec,
                DVec3::new(-0.2, 0.15, 1.25),
                s.pos_ned_m,
                s.vel_ned_mps,
                s.att,
                &still,
                &flat,
            );
            let lead_s = impact.map_or(5.5, |p| p.fall_s);
            let future = tgt.state.pos_ned_m + tgt.state.vel_ned_mps * lead_s;
            if !dropped
                && t > 8.0
                && let Some(imp) = impact
                && imp.arms
                && imp.pos_ned_m.truncate().distance(future.truncate()) < 10.0
            {
                dropped = true;
                cmds.drop_bomb = Some(DVec3::new(-0.2, 0.15, 1.25));
            }
        }
        let inputs = steer_to(
            s,
            DVec2::new(0.0, 100_000.0),
            GROUND_M + 110.0,
            throttle,
            brake,
        );
        (inputs, cmds)
    });

    assert!(
        dropped,
        "client 0 should have lined up and dropped a Mk 82; p0={:?} p1={:?}",
        g.seats[0].world.player().state.pos_ned_m,
        g.seats[1].world.player().state.pos_ned_m
    );
    assert!(
        saw_bomb[0] && saw_bomb[1],
        "both clients should see the falling bomb: {saw_bomb:?}"
    );
    assert!(
        saw_bomb_explosion[0] && saw_bomb_explosion[1],
        "both clients should see the bomb blast: {saw_bomb_explosion:?}"
    );
    assert!(
        g.seats[0].world.player().stores.count(StoreKind::Mk82) < 2,
        "server should decrement Mk 82 count"
    );
    let hit_or_kill = g.seats[0].news.iter().any(|n| {
        matches!(
            n,
            News::Hit(_)
                | News::Kill {
                    killer_is_me: true,
                    ..
                }
        )
    });
    assert!(
        hit_or_kill,
        "expected bomb hit or kill news for P0 (min_blast_dist={min_blast_dist:.1} m): {:?}",
        g.seats[0].news
    );
}

#[test]
fn a_client_and_the_server_agree_on_a_jet_that_hits_a_parked_one() {
    let field = Pavement::new([0.0, 0.0], 30.0, 3_000.0, 45.0);
    for link in [LinkProfile::BROADBAND, LinkProfile::BAD_WIFI] {
        let mut c = config(Mode::FreeForAll, 0);
        c.map.wind = WindLevel::Calm;
        c.pavements = vec![field];
        let mut g = Game::new(c, &[link]);
        g.seats[0].world.set_airfields(vec![field]);
        g.run(2.0, |_, w, t| {
            (weave(&w.player().state, t, 0), Default::default())
        });

        // The server puts the jet beside the one on stand 1, rolling at it.
        let (across, along) = sortie_core::airfield::stand_m(1);
        let [x, z] = field.world_xz(across, along - 26.0);
        let ac = &mut g.server.world_mut().aircraft[0];
        let spec = ac.airframe.spec.clone();
        ac.state = AircraftState::on_runway(&spec, x, z, GROUND_M, field.heading_rad, 0.5);
        ac.state.vel_ned_mps = ac.state.att * DVec3::X * 8.0;
        let taxi = ControlInputs {
            gear_down: true,
            throttle: 0.0,
            ..ControlInputs::default()
        };
        g.run(0.6, |_, _, _| (taxi, Default::default()));
        let before = g.seats[0].client.stats().corrections;
        g.run(8.0, |_, _, _| (taxi, Default::default()));

        let (server, seat) = (&g.server.world().aircraft[0], &g.seats[0]);
        let mine = seat.world.player();
        assert!(server.damage.airframe_hp < 0.99, "it hit nothing");
        assert!((mine.damage.airframe_hp - server.damage.airframe_hp).abs() < 1e-3);
        let (a, b) = (&mine.state.health, &server.state.health);
        assert!((a.wing_l - b.wing_l).abs() < 1e-3 && (a.wing_r - b.wing_r).abs() < 1e-3);
        let gap = mine.state.pos_ned_m.distance(server.state.pos_ned_m);
        assert!(gap < 0.3, "{gap:.2} m apart");
        // It saw the crash coming by itself.
        let more = seat.client.stats().corrections - before;
        assert!(more <= 12, "{more} corrections");
    }
}

#[test]
fn an_ejection_is_one_loss_and_the_empty_jet_flies_on() {
    for link in [LinkProfile::BROADBAND, LinkProfile::BAD_WIFI] {
        let mut g = Game::new(config(Mode::FreeForAll, 0), &[link, LinkProfile::BROADBAND]);
        g.weave(3.0);
        let from_s = g.now_s;
        let leave = |i: usize, w: &CombatWorld, t: f64| {
            let mut c = weave(&w.player().state, t, i);
            c.eject = i == 0 && t < from_s + 1.0;
            (c, PlayerCombatCommands::default())
        };
        g.run(1.0, leave);
        // Both machines know who lives, and the jet has not come down.
        let mine = g.seats[0].world.player();
        let all = &g.server.world().aircraft;
        let mut empty = all.iter().filter(|a| !a.is_manned());
        let server = empty.next().expect("nobody left");
        assert!(empty.next().is_none());
        assert_eq!(
            server.state.ejection.map(|e| e.verdict),
            Some(Verdict::Lived)
        );
        assert_eq!(mine.state.ejection.map(|e| e.verdict), Some(Verdict::Lived));
        assert!(mine.is_alive() && server.is_alive());
        g.run(12.0, leave);
        assert!(g.seats[0].client.flying(), "no new jet");
        assert!(g.seats[0].world.player().is_manned());
        // Each player's machine flies the empty jet on, until it comes down.
        for seat in &g.seats {
            let left = &seat.world.wrecks;
            assert_eq!(left.len(), 1);
            assert!(!left[0].is_manned());
        }
        g.run(3.0, leave);
        let board = g.seats[0].client.roster();
        let me = board.iter().find(|e| e.name == "P0").expect("listed");
        assert_eq!((me.deaths, me.kills), (1, 0), "{me:?}");
    }
}

#[test]
fn a_client_and_the_server_agree_on_a_landing_without_wheels() {
    for link in [LinkProfile::BROADBAND, LinkProfile::BAD_WIFI] {
        let mut c = config(Mode::FreeForAll, 0);
        c.map.wind = WindLevel::Calm;
        let mut g = Game::new(c, &[link]);
        g.weave(2.0);
        let ac = &mut g.server.world_mut().aircraft[0];
        let spec = ac.airframe.spec.clone();
        let at = DVec3::new(0.0, 0.0, -GROUND_M - 2.4);
        let mut s = AircraftState::airborne(&spec, at, 0.0, 76.0, 0.2, 0.3);
        s.att = sortie_sim::frames::quat_from_euler_ned(0.0, 0.14, 0.0);
        s.vel_ned_mps = DVec3::new(76.0, 0.0, 0.8);
        ac.state = s;
        let hold = ControlInputs {
            throttle: 0.0,
            pitch: 0.05,
            ..ControlInputs::default()
        };
        g.run(25.0, |_, _, _| (hold, Default::default()));
        let (server, mine) = (&g.server.world().aircraft[0], g.seats[0].world.player());
        assert!(server.is_alive() && mine.is_alive());
        assert!(server.damage.airframe_hp < 0.95, "it did not touch");
        assert!((mine.damage.airframe_hp - server.damage.airframe_hp).abs() < 0.01);
        let gap = mine.state.pos_ned_m.distance(server.state.pos_ned_m);
        assert!(gap < 0.5, "{gap:.2} m apart");
        assert!(server.state.vel_ned_mps.length() < 0.5, "still slides");
    }
}

#[test]
fn everybody_sees_the_same_ships_and_those_who_join_later_see_what_was_sunk() {
    let plan = |kind, x: f64| ShipPlan {
        kind,
        route: vec![(x, 0.0), (x, 9_000.0), (x + 9_000.0, 9_000.0)],
        closed: true,
        speed_mps: 9.0,
        start_m: 400.0,
        guard: Default::default(),
    };
    let plans = [
        plan(ShipKind::Cargo, 0.0),
        plan(ShipKind::Warship, 30_000.0),
    ];
    let mut c = config(Mode::FreeForAll, 0);
    c.ships = Ship::fleet(&plans);
    let mut game = Game::new(c, &[LinkProfile::LAN]);
    game.seats[0].world.ships = Ship::fleet(&plans);
    game.weave(8.0);
    let time_s = game.server.world().sim_time_s;
    let warship = &mut game.server.world_mut().ships[1];
    let deck = warship.pose(time_s).pos_m + DVec3::Y * 9.0;
    assert!(!warship.hit_by_bomb(deck, time_s));
    assert!(warship.hit_by_bomb(deck, time_s));
    game.weave(1.0);
    game.join(LinkProfile::LAN, 77);
    game.seats[1].world.ships = Ship::fleet(&plans);
    game.weave(8.0);
    let server = game.server.world();
    for (i, seat) in game.seats.iter().enumerate() {
        assert!(seat.world.ships[1].is_sinking(), "player {i}");
        assert!(!seat.world.ships[0].is_sinking(), "player {i}");
        let own_s = seat.world.sim_time_s + seat.world.wind_ahead_s;
        for (a, b) in seat.world.ships.iter().zip(&server.ships) {
            // At the same moment they are in the same place.
            let gap_m = a.pose(own_s).pos_m.distance(b.pose(own_s).pos_m);
            assert!(gap_m < 1e-6, "player {i}: {gap_m} m");
        }
        assert!((own_s - server.sim_time_s).abs() < 1.0, "player {i}");
    }
}

/// The missile is the server's, and nobody takes it for that of a player.
#[test]
fn a_ship_that_was_hit_fires_at_a_player_who_sees_it_come() {
    let plan = ShipPlan {
        kind: ShipKind::Warship,
        route: vec![(0.0, 0.0), (4_000.0, 0.0)],
        closed: false,
        speed_mps: 1.0,
        start_m: 0.0,
        guard: Guard::WhenHit,
    };
    let mut c = config(Mode::FreeForAll, 0);
    c.ships = Ship::fleet(std::slice::from_ref(&plan));
    let mut game = Game::over(0.0, c, &[LinkProfile::BROADBAND]);
    game.seats[0].world.ships = Ship::fleet(&[plan]);
    game.weave(3.0);
    assert!(game.server.world().missiles.is_empty());
    // One round is enough.
    let time_s = game.server.world().sim_time_s;
    let ship = &mut game.server.world_mut().ships[0];
    let deck = ship.pose(time_s).pos_m + DVec3::Y * 9.0;
    ship.hit_by_round(deck, time_s);
    let mut seen = false;
    for _ in 0..90 {
        game.weave(0.5);
        let w = &game.seats[0].world;
        seen |= w.missiles.iter().any(|m| {
            m.shooter_id == ship_id(0) && m.radar.is_some_and(|g| g.needs_light && g.active)
        });
    }
    assert!(seen, "no missile of the ship");
    assert!(game.seats[0].world.ships[0].harm.health < 1.0);
}

fn runway_config(mode: Mode, bots: u8) -> ServerConfig {
    let mut c = config(mode, bots);
    c.map.start = Start::Runway;
    c.pavements = vec![Pavement::new([0.0, 0.0], 0.0, 3_000.0, 45.0)];
    c
}

fn brakes() -> ControlInputs {
    ControlInputs {
        throttle: 0.0,
        gear_down: true,
        brake_l: 1.0,
        brake_r: 1.0,
        ..ControlInputs::default()
    }
}

/// Own jets, as the players see them, that are farther than this from the
/// server's, metres. Nobody moves, so the delay does not matter.
fn off_by(game: &Game) -> f64 {
    let on_server = |i: usize| {
        let id = game.seats[i].client.own_id().map(u32::from);
        let all = &game.server.world().aircraft;
        all.iter().find(|a| Some(a.id) == id).expect("a jet")
    };
    (0..game.seats.len())
        .map(|i| {
            let mine = game.seats[i].world.player().state.pos_ned_m;
            mine.distance(on_server(i).state.pos_ned_m)
        })
        .fold(0.0, f64::max)
}

#[test]
fn players_stand_still_on_places_of_their_own() {
    let mut game = Game::new(runway_config(Mode::Teams, 2), &[LinkProfile::BAD_WIFI; 6]);
    game.run(12.0, |_, _, _| (brakes(), PlayerCombatCommands::default()));
    let flying = |s: &Seat| s.client.flying() && s.world.player().state.gear.weight_on_wheels;
    assert!(game.seats.iter().all(flying));
    assert!(off_by(&game) < 0.02, "{}", off_by(&game));
    let jets: Vec<_> = game.server.world().aircraft.iter().collect();
    let standing: Vec<_> = jets
        .iter()
        .filter(|a| a.state.gear.weight_on_wheels)
        .collect();
    assert_eq!(standing.len(), 6);
    assert_eq!(jets.len(), 8, "the two AI pilots began in the air");
    for (i, a) in standing.iter().enumerate() {
        assert!(a.safe && a.damage.hits_taken == 0);
        for b in &standing[i + 1..] {
            assert!(a.state.pos_ned_m.distance(b.state.pos_ned_m) > 22.0);
        }
    }
    // Others see them standing on their wheels, and know that they are safe.
    let seen = &game.seats[0].world.aircraft;
    let shown: Vec<_> = seen[1..].iter().filter(|a| a.safe).collect();
    assert_eq!(shown.len(), 5);
    assert!(shown.iter().all(|a| a.state.gear.compression_m[1] > 0.0));
    assert!(shown.iter().all(|a| (0.5..4.0).contains(&a.state.agl_m)));
    // The time runs out for those who stay.
    game.run(20.0, |_, _, _| (brakes(), PlayerCombatCommands::default()));
    assert!(game.server.world().aircraft.iter().all(|a| !a.safe));
}

#[test]
fn a_take_off_is_foretold_on_a_bad_link() {
    let mut game = Game::new(
        runway_config(Mode::FreeForAll, 0),
        &[LinkProfile::BAD_WIFI; 2],
    );
    let mut worst: f64 = 0.0;
    for _ in 0..30 {
        game.run(1.0, |_, w, t| {
            let s = &w.player().state;
            let inputs = if t < 6.0 {
                brakes()
            } else {
                let (_, pitch, roll) = s.euler_rad();
                let up = if s.tas_mps > 80.0 { 0.17 } else { 0.0 };
                ControlInputs {
                    throttle: 1.0,
                    gear_down: s.gear.weight_on_wheels,
                    pitch: ((up - pitch) * 2.0).clamp(-0.2, 0.5),
                    roll: (-roll).clamp(-0.4, 0.4),
                    ..ControlInputs::default()
                }
            };
            (inputs, PlayerCombatCommands::default())
        });
        for s in &game.seats {
            let c = s.client.stats();
            worst = worst.max(c.corrections as f64 / c.snapshots.max(1) as f64);
        }
    }
    for s in &game.seats {
        assert!(!s.world.player().state.gear.weight_on_wheels, "it flies");
        assert!(!s.world.player().safe);
        assert!(s.world.player().is_alive());
    }
    assert!(worst < 0.1, "{worst} of the snapshots corrected something");
}

#[test]
fn a_jet_that_stands_at_home_is_filled_and_armed() {
    let mut game = Game::new(
        runway_config(Mode::FreeForAll, 0),
        &[LinkProfile::BROADBAND],
    );
    let burst = PlayerCombatCommands {
        master_arm: true,
        fire_gun: true,
        ..PlayerCombatCommands::default()
    };
    game.run(6.0, |_, _, _| (brakes(), PlayerCombatCommands::default()));
    let full = game.seats[0].world.player().gun.rounds_left;
    game.run(1.0, |_, _, _| (brakes(), burst));
    game.run(3.0, |_, _, _| (brakes(), PlayerCombatCommands::default()));
    let seat = &game.seats[0];
    assert!(seat.world.player().gun.rounds_left < full);
    assert!(!seat.world.player().safe, "a shot ends the protection");
    assert!(seat.client.service().is_some_and(|p| p < 0.6));
    game.run(12.0, |_, _, _| (brakes(), PlayerCombatCommands::default()));
    let seat = &game.seats[0];
    assert_eq!(seat.world.player().gun.rounds_left, full);
    assert_eq!(seat.client.service(), None);
    let told = seat.news.iter().filter(|n| **n == News::Serviced).count();
    assert_eq!(told, 1);
}

#[test]
fn a_map_without_an_airfield_starts_everybody_in_the_air() {
    let mut c = runway_config(Mode::FreeForAll, 0);
    c.pavements.clear();
    let mut game = Game::new(c, &[LinkProfile::LAN]);
    game.weave(5.0);
    let s = &game.seats[0].world.player().state;
    assert!(game.seats[0].client.flying() && s.agl_m > 1_000.0);
}

/// A stall of the network makes the client set its clock. The jet must go on
/// from where it is, also at take-off speed.
#[test]
fn a_jump_of_the_clock_does_not_throw_the_jet_back() {
    let mut game = Game::new(
        runway_config(Mode::FreeForAll, 0),
        &[LinkProfile::LONG_HAUL],
    );
    let mut last: Option<DVec3> = None;
    let mut worst: f64 = 0.0;
    game.run(60.0, |_, w, t| {
        let s = &w.player().state;
        if t > 8.0 {
            // What is not explained by its own speed.
            let way = last.map_or(0.0, |p| (s.pos_ned_m - p).length());
            worst = worst.max((way - s.vel_ned_mps.length() * SIM_DT_S).abs());
        }
        last = Some(s.pos_ned_m);
        // Up and down the runway at a fast taxi.
        let on = s.vel_ned_mps.length() < 25.0 && t > 4.0 && s.pos_ned_m.x < 1_000.0;
        let inputs = if on {
            ControlInputs {
                throttle: 0.6,
                gear_down: true,
                ..ControlInputs::default()
            }
        } else {
            brakes()
        };
        (inputs, PlayerCombatCommands::default())
    });
    // At 25 m/s a clock that is wrong by the round trip would mean 7.5 m.
    assert!(worst < 4.0, "{worst} m in one tick");
}

/// A client that got too far ahead was once told that it was late, and ran
/// away for good.
#[test]
fn commands_find_their_time_on_a_hostile_link() {
    let mut g = Game::new(config(Mode::FreeForAll, 0), &[LinkProfile::HOSTILE; 2]);
    g.weave(60.0);
    let before = g.server.stats();
    g.weave(60.0);
    let now = g.server.stats();
    let on_time = now.commands_on_time - before.commands_on_time;
    let missing = now.commands_missing - before.commands_missing;
    assert!(
        on_time > 2 * missing,
        "{on_time} on time, {missing} missing"
    );
}

/// What the pilot of seat `i` has set `t` seconds into the game.
fn set_by(i: usize, t: f64) -> Panel {
    let mut p = Panel::default();
    let one: &[(f64, Switch, u8)] = &[
        (6.0, Switch::Generator, 0),
        (7.0, Switch::ProbeHeat, 1),
        (8.0, Switch::LightStrobe, 1),
        (8.0, Switch::LandingLight, 1),
        (9.0, Switch::IdentMaster, 1),
        (10.0, Switch::AirSource, 0),
        (12.0, Switch::JammerMode, 2),
        (13.0, Switch::Generator, 1),
        (14.0, Switch::AutopilotPitch, 1),
    ];
    let two: &[(f64, Switch, u8)] = &[
        (6.0, Switch::ExteriorLights, 0),
        (7.0, Switch::OxygenSupply, 1),
        (9.0, Switch::EngineControl, 1),
        (11.0, Switch::FuelTransfer, 2),
        (12.0, Switch::LightFormation, 200),
    ];
    for (at_s, s, to) in [one, two][i % 2] {
        if t >= *at_s {
            p.set(*s, *to);
        }
    }
    // A knob that is turned all the time, and a button pressed for one tick.
    p.set(Switch::PanelLight, (t * 20.0) as u8 % 200);
    let tick = (t / SIM_DT_S).round() as u64;
    p.turn(Switch::ElectricReset, tick.is_multiple_of(240));
    p
}

fn own(game: &Game, i: usize) -> &CombatAircraft {
    let id = u32::from(game.seats[i].client.own_id().expect("flies"));
    game.server.world().aircraft_by_id(id).expect("there")
}

/// Client and server have the same cockpit and the same systems.
fn same_jet(game: &Game, i: usize, link: &str) {
    let (server, client) = (own(game, i), game.seats[i].world.player());
    let differs: Vec<_> = (client.last_inputs.panel)
        .moved_since(&server.last_inputs.panel)
        .filter(|(s, _)| !s.springs() && !s.is_knob())
        .collect();
    assert!(differs.is_empty(), "{link}, seat {i}: {differs:?}");
    let (a, b) = (server.state.systems, client.state.systems);
    assert_eq!(a.faults.bits(), b.faults.bits(), "{link}, seat {i}");
    assert_eq!(a.electrics.tripped, b.electrics.tripped, "{link}, seat {i}");
    assert_eq!(a.power(), b.power(), "{link}, seat {i}");
    assert_eq!(a.care.backup, b.care.backup, "{link}, seat {i}");
    assert_eq!(a.air.supplied, b.air.supplied, "{link}, seat {i}");
    for (x, y) in a.fuel.tanks().iter().zip(b.fuel.tanks()) {
        assert!((x - y).abs() < 5.0, "{link}, seat {i}: {x} {y}");
    }
    let height = a.air.cabin_altitude_m() - b.air.cabin_altitude_m();
    assert!(height.abs() < 150.0, "{link}, seat {i}: {height}");
}

#[test]
fn two_jets_with_different_switches_agree_on_both_sides() {
    for (link, name) in [
        (LinkProfile::LAN, "good"),
        (LinkProfile::BAD_WIFI, "bad"),
        (LinkProfile::HOSTILE, "hostile"),
    ] {
        let mut game = Game::new(config(Mode::Teams, 0), &[link, link]);
        let play = |i: usize, w: &CombatWorld, t: f64| {
            let mut inputs = weave(&w.player().state, t, i);
            inputs.panel = set_by(i, t);
            (inputs, PlayerCombatCommands::default())
        };
        game.run(20.0, play);
        for i in 0..2 {
            same_jet(&game, i, name);
            let mine = &own(&game, i).last_inputs.panel;
            assert_eq!(mine.at(Switch::Generator), 1);
            // The other pilot sees the lamps and hears the answer.
            let other = &game.seats[1 - i].world;
            let id = own(&game, i).callsign.clone();
            let seen = (other.aircraft.iter()).find(|a| !a.is_player && a.callsign == id);
            let seen = seen.unwrap_or_else(|| panic!("{name}: {id} is not seen"));
            assert_eq!(seen.answers, i == 1, "{name}, seat {i}");
            for s in [
                Switch::ExteriorLights,
                Switch::LightStrobe,
                Switch::LandingLight,
            ] {
                assert_eq!(seen.last_inputs.panel.at(s), mine.at(s), "{name} {s:?}");
            }
        }
        // A hit is known to the pilot in the blink of an eye.
        let id = own(&game, 0).id;
        let hit = game.server.world_mut().aircraft.iter_mut();
        let hit = hit.into_iter().find(|a| a.id == id).expect("there");
        for part in [
            Part::Generator(0),
            Part::Pump(0),
            Part::Device(Device::Radar),
        ] {
            break_part(part, &mut hit.state, &mut hit.damage);
        }
        game.run(1.5, play);
        let known = game.seats[0].world.player().state.systems;
        assert!(known.faults.has(Part::Generator(0)), "{name}");
        assert!(!known.electrics.powers(Device::Radar), "{name}");
        same_jet(&game, 0, name);
        let healthy = game.seats[1].world.player().state.systems;
        assert!(!healthy.faults.any(), "{name}: only the one that was hit");
    }
}

/// A new jet begins with a cockpit that is ready to fly, whatever the pilot
/// had switched off in the last one.
#[test]
fn a_new_jet_has_a_new_cockpit() {
    let mut game = Game::new(config(Mode::Teams, 0), &[LinkProfile::BAD_WIFI]);
    game.run(6.0, |i, w, t| {
        let mut inputs = weave(&w.player().state, t, i);
        inputs.panel.set_fuel(t < 4.0);
        (inputs, PlayerCombatCommands::default())
    });
    assert!(!own(&game, 0).state.engines().iter().any(|e| e.running));
    game.seats[0].client.respawn();
    game.run(9.0, |i, w, t| {
        (
            weave(&w.player().state, t, i),
            PlayerCombatCommands::default(),
        )
    });
    assert!(own(&game, 0).is_alive());
    assert!(own(&game, 0).state.all_engines_run());
    same_jet(&game, 0, "new");
}

/// The emergency jettison and the jammer work on the server, and both sides
/// know what came of them.
#[test]
fn stores_are_thrown_off_and_a_jammer_is_seen_online() {
    let links = [LinkProfile::BAD_WIFI; 2];
    let mut game = Game::new(config(Mode::Teams, 0), &links);
    // The strike loadout.
    game.seats[0].client.carry(3);
    let play = |i: usize, w: &CombatWorld, t: f64| {
        let mut inputs = weave(&w.player().state, t, i);
        let tick = (t / SIM_DT_S).round() as u64;
        let p = &mut inputs.panel;
        p.turn(Switch::JettisonEmergency, i == 0 && tick == 960);
        p.set(Switch::JammerMode, if i == 0 { 3 } else { 0 });
        (inputs, PlayerCombatCommands::default())
    };
    let gone = |ac: &CombatAircraft| ac.stores.slots().iter().filter(|s| !s.loaded).count();
    game.run(7.0, play);
    assert_eq!(gone(own(&game, 0)), 0);
    game.run(8.0, play);
    let left = gone(own(&game, 0));
    assert!(left >= 2, "{left} are gone");
    assert_eq!(gone(game.seats[0].world.player()), left);
    // Its noise takes its time to warm up.
    game.run(100.0, play);
    let jams = own(&game, 0).defence.noise > 0.5;
    let other = game.seats[1].world.aircraft.iter().find(|a| !a.is_player);
    assert_eq!(other.map(|a| a.jams), Some(jams));
    assert!(jams);
}
