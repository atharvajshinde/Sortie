//! Every packet survives its trip, and no datagram, however broken, can make
//! the server or a client panic.

use std::net::SocketAddr;
use std::path::PathBuf;

use glam::DVec3;
use sortie_core::rng::SplitMix64;
use sortie_core::sky_state::Weather;
use sortie_net::client::{Client, Phase};
use sortie_net::packet::{Header, MAX_DATAGRAM, PADDED, Packet, Refusal};
use sortie_net::protocol::{
    Cause, ClientMessage, MapInfo, Mode, RosterEntry, ServerInfo, ServerMessage, Side,
};
use sortie_net::server::{Server, ServerConfig};
use sortie_net::snapshot::Snapshot;
use sortie_net::transport::{LinkProfile, SimNetwork, Transport};
use sortie_net::wire::bits::BitReader;
use sortie_net::wire::seq::Seq;
use sortie_sim::aircraft::{AircraftSpec, AircraftState, ControlInputs};
use sortie_sim::combat::{CombatWorld, PlayerCombatCommands};
use sortie_sim::wind::WindLevel;

fn map() -> MapInfo {
    MapInfo {
        theatre: "sierra".to_owned(),
        sky: "golden_hour".to_owned(),
        weather: Weather::Storm,
        mode: Mode::Teams,
        score_limit: 10,
        seed: u64::MAX,
        wind: WindLevel::Strong,
    }
}

fn packets() -> Vec<Packet> {
    vec![
        Packet::Query { stamp: 7 },
        Packet::Info {
            stamp: 7,
            info: ServerInfo {
                version: 1,
                name: "Name with Ü".to_owned(),
                theatre: "vale".to_owned(),
                mode: Mode::Duel,
                players: 1,
                places: 2,
                bots: 0,
            },
        },
        Packet::Request {
            version: 1,
            client_salt: 0xDEAD_BEEF_0BAD_F00D,
        },
        Packet::Challenge {
            client_salt: 1,
            token: 2,
            issued_s: 3,
        },
        Packet::Response {
            client_salt: 1,
            token: 2,
            issued_s: 3,
            content: 4,
            name: "Ann".to_owned(),
        },
        Packet::Accepted {
            client_salt: 1,
            tag: 2,
            player: 3,
            tick: 4,
            map: map(),
        },
        Packet::Refused {
            client_salt: 1,
            reason: Refusal::Full,
        },
        Packet::Goodbye {
            tag: 5,
            reason: Refusal::Closing,
        },
        Packet::Connected(
            Header {
                tag: 9,
                seq: Seq(65_535),
                ack: Seq(1),
                ack_bits: 0x8000_0001,
            },
            vec![1, 2, 3],
        ),
    ]
}

#[test]
fn packets_and_messages_come_back_unchanged() {
    for p in packets() {
        let bytes = p.encode();
        assert!(bytes.len() <= MAX_DATAGRAM);
        assert_eq!(Packet::decode(&bytes), Ok(p));
    }
    let pos_ned_m = DVec3::new(1_024.5, -80_000.0, -3_000.25);
    let messages = [
        ServerMessage::Roster(vec![RosterEntry {
            player: 3,
            name: "Bo".to_owned(),
            side: Side::Red,
            aircraft: 900,
            jet: 2,
            livery: "black".to_owned(),
            kills: 2,
            deaths: 1,
            ping_ms: 88,
        }]),
        ServerMessage::Spawned {
            aircraft: 4,
            tick: 100_000,
            pos_ned_m,
            heading_rad: 1.25,
            speed_mps: 240.0,
        },
        ServerMessage::Hit {
            target: 4,
            rounds: 3,
            pos_ned_m,
        },
        ServerMessage::Kill {
            victim: 1,
            killer: None,
            cause: Cause::Crash,
            pos_ned_m,
        },
        ServerMessage::Burst { pos_ned_m },
        ServerMessage::Flare { aircraft: 65_535 },
        ServerMessage::Chat {
            from: Some(2),
            text: "hello".to_owned(),
        },
        ServerMessage::Round {
            running: false,
            winner: Some(16),
        },
    ];
    for m in messages {
        assert_eq!(ServerMessage::decode(&m.encode()), Ok(m));
    }
    for m in [
        ClientMessage::Ready {
            jet: 1,
            livery: "leader".to_owned(),
        },
        ClientMessage::Respawn,
        ClientMessage::Chat("hi".to_owned()),
    ] {
        assert_eq!(ClientMessage::decode(&m.encode()), Ok(m));
    }
}

#[test]
fn answers_to_strangers_are_smaller_than_their_requests() {
    for p in packets() {
        let len = p.encode().len();
        match p {
            Packet::Query { .. } | Packet::Request { .. } | Packet::Response { .. } => {
                assert_eq!(len, PADDED);
                // Without the padding it is not answered at all.
                assert!(Packet::decode(&p.encode()[..200]).is_err());
            }
            _ => assert!(len < PADDED),
        }
    }
}

#[test]
fn a_map_name_cannot_leave_the_data_folder() {
    let bad = MapInfo {
        theatre: "../../etc".to_owned(),
        ..map()
    };
    let p = Packet::Accepted {
        client_salt: 1,
        tag: 2,
        player: 3,
        tick: 4,
        map: bad,
    };
    assert!(Packet::decode(&p.encode()).is_err());
}

#[test]
fn random_bytes_never_panic_a_decoder() {
    let mut rng = SplitMix64::new(12);
    let good: Vec<Vec<u8>> = packets().iter().map(Packet::encode).collect();
    for i in 0..60_000 {
        let mut data = if i % 2 == 0 {
            let n = rng.below(400) as usize;
            (0..n).map(|_| rng.next_u64() as u8).collect()
        } else {
            good[rng.below(good.len() as u32) as usize].clone()
        };
        if !data.is_empty() {
            for _ in 0..1 + rng.below(6) {
                let at = rng.below(data.len() as u32) as usize;
                data[at] = rng.next_u64() as u8;
            }
        }
        // The results do not matter, only that there are some.
        let _ = Packet::decode(&data);
        let _ = ServerMessage::decode(&data);
        let _ = ClientMessage::decode(&data);
        let _ = Snapshot::read(&mut BitReader::new(&data));
        let _ = sortie_net::command::read_commands(&mut BitReader::new(&data));
    }
}

/// Someone on the network path damages packets of a running game.
#[test]
fn a_game_survives_damaged_packets() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let spec =
        AircraftSpec::load(&dir.join("../../data/aircraft/f16c/aircraft.ron")).expect("aircraft");
    let at = |i: u16| SocketAddr::from(([10, 0, 0, 1], i));
    // The attacker sits between both: client -> 2 -> server and back.
    let net = SimNetwork::new(1);
    let config = ServerConfig {
        name: "Test".to_owned(),
        map: map(),
        places: 4,
        bots: 2,
        content: 0,
        arena: (0.0, 0.0),
        bytes_per_s: 40_000.0,
        pavements: Vec::new(),
        clouds: Default::default(),
    };
    let end = |i| net.endpoint(at(i), LinkProfile::LAN);
    let mut server = Server::new(config, spec.clone(), Box::new(|_, _| 0.0), end(1));
    let mut client = Client::join(end(3), at(2), "Ann", 0, 0.0);
    let mut middle = end(2);
    let start = AircraftState::airborne(&spec, DVec3::NEG_Z * 3_000.0, 0.0, 200.0, 0.5, 0.8);
    let mut world = CombatWorld::new(spec.clone(), start, 1);
    let mut rng = SplitMix64::new(8);
    for tick in 1..6_000 {
        let now = f64::from(tick) / 120.0;
        net.advance(1.0 / 120.0);
        while let Some((from, mut data)) = middle.receive() {
            // Damage starts once the game runs. Most of it is in the body.
            if tick > 600 && rng.next_f64() < 0.3 {
                let skip = if rng.next_f64() < 0.8 { 13 } else { 0 };
                let span = (data.len() as u32).saturating_sub(skip).max(1);
                let at = (skip + rng.below(span)) as usize;
                if let Some(b) = data.get_mut(at) {
                    *b ^= 1 << rng.below(8);
                }
            }
            let to = if from == at(3) { at(1) } else { at(3) };
            middle.send(to, &data);
        }
        server.step(now);
        client.poll(now);
        if matches!(client.phase(), Phase::Loading(_)) {
            client.loaded(&mut world, spec.clone(), now);
        }
        if *client.phase() == Phase::Playing {
            let hands_off = ControlInputs::default();
            let none = PlayerCombatCommands::default();
            client.step(&mut world, &hands_off, &none, &|_, _| 0.0);
            assert!(world.player().state.pos_ned_m.is_finite());
        }
    }
    assert!(client.stats().snapshots > 500, "{:?}", client.stats());
    assert!(server.stats().bad_packets > 0);
}

#[test]
fn a_full_roster_with_every_livery_fits_one_message() {
    let ids = ["standard", "aggressor", "display", "leader", "black"];
    let entry = |i: usize, livery: &str| RosterEntry {
        player: i as u8,
        name: "Ten_letter".to_owned(),
        side: Side::Red,
        aircraft: 900 + i as u16,
        jet: (i % 3) as u8,
        livery: livery.to_owned(),
        kills: 2,
        deaths: 1,
        ping_ms: 88,
    };
    // The most a game started from the menus can hold.
    let list: Vec<_> = (0..28).map(|i| entry(i, ids[i % 5])).collect();
    let sent = ServerMessage::Roster(list);
    let bytes = sent.encode();
    assert!(bytes.len() <= sortie_net::channel::MAX_MESSAGE);
    assert_eq!(ServerMessage::decode(&bytes), Ok(sent));

    // Made-up names do not push it over the limit; the last ones are lost.
    let list = (0..28).map(|i| entry(i, &format!("made-up-name-{i:03}")));
    let bytes = ServerMessage::Roster(list.collect()).encode();
    assert!(bytes.len() <= sortie_net::channel::MAX_MESSAGE);
    let Ok(ServerMessage::Roster(got)) = ServerMessage::decode(&bytes) else {
        panic!("no roster");
    };
    assert_eq!(got[0].livery, "made-up-name-000");
    assert_eq!(got[27].livery, "standard");
}
