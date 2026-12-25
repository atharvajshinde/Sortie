//! The real thing on this machine: a hosted server on its own thread, real
//! sockets, the real map and the real clock.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use glam::DVec3;
use sortie_core::sky_state::Weather;
use sortie_net::client::{Client, Phase};
use sortie_net::host::{HostOptions, Hosted, game_content};
use sortie_net::protocol::{MapInfo, Mode, Start};
use sortie_net::transport::Udp;
use sortie_sim::SIM_DT_S;
use sortie_sim::aircraft::{AircraftSpec, AircraftState, ControlInputs};
use sortie_sim::combat::{CombatWorld, PlayerCombatCommands};
use sortie_sim::wind::WindLevel;
use sortie_terrain::Terrain;

#[test]
fn two_players_meet_on_a_hosted_server() {
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let spec = AircraftSpec::load(&data.join("aircraft/f16c/aircraft.ron")).expect("aircraft");
    let terrain = Terrain::load(&data.join("terrain/nordland")).expect("map");
    let ground = |x: f64, z: f64| terrain.height_at(x, z);
    // A free port, found by asking for one.
    let any = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    let port = Udp::bind(any)
        .and_then(|s| s.local_addr())
        .expect("a port")
        .port();
    let options = HostOptions {
        name: "Test".to_owned(),
        map: MapInfo {
            theatre: "nordland".to_owned(),
            sky: "noon".to_owned(),
            weather: Weather::default(),
            mode: Mode::FreeForAll,
            score_limit: 0,
            seed: 1,
            wind: WindLevel::Light,
            start: Start::Air,
        },
        port,
        places: 4,
        bots: 2,
    };
    let host = Hosted::start(data.clone(), options).expect("thread");
    let content = game_content(&data, "nordland").expect("files");
    let server = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let start = Instant::now();
    let now = || start.elapsed().as_secs_f64();
    let mut seats: Vec<_> = ["Ann", "Bo"]
        .iter()
        .map(|name| {
            let client = Client::join(
                Udp::bind(any).expect("socket"),
                server,
                name,
                content,
                now(),
            );
            let s = AircraftState::airborne(&spec, DVec3::NEG_Z * 9_000.0, 0.0, 200.0, 0.5, 0.8);
            (client, CombatWorld::new(spec.clone(), s, 1), 0.0)
        })
        .collect();
    let mut last = now();
    let done = |seats: &[(Client<Udp>, CombatWorld, f64)]| {
        seats.iter().all(|(c, w, _)| {
            c.flying() && c.roster().len() == 4 && w.aircraft.len() == 4 && c.stats().snapshots > 60
        })
    };
    while !done(&seats) && now() < 20.0 {
        std::thread::sleep(Duration::from_millis(5));
        let t = now();
        for (client, world, owed) in &mut seats {
            client.poll(t);
            if matches!(client.phase(), Phase::Loading(_)) {
                client.loaded(world, spec.clone(), t);
            }
            if *client.phase() != Phase::Playing {
                continue;
            }
            *owed += (t - last) / SIM_DT_S * client.time_scale();
            while *owed >= 1.0 {
                *owed -= 1.0;
                let hands_off = ControlInputs::default();
                client.step(world, &hands_off, &PlayerCombatCommands::default(), &ground);
            }
        }
        last = t;
    }
    assert!(done(&seats), "{:?} {:?}", seats[0].0, seats[1].0);
    let names: Vec<&str> = seats[0]
        .0
        .roster()
        .iter()
        .map(|e| e.name.as_str())
        .collect();
    assert!(names.contains(&"Ann") && names.contains(&"Bo"), "{names:?}");
    // The host stops: the players are told, and need not wait for a timeout.
    drop(host);
    std::thread::sleep(Duration::from_millis(100));
    for (client, _, _) in &mut seats {
        client.poll(now());
        assert!(matches!(client.phase(), Phase::Ended(_)));
    }
}
