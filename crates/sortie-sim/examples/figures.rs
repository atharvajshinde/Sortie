//! Prints how every jet flies and what a tick of the world costs, to compare
//! two versions: `cargo run --release -p sortie-sim --example figures`.

#![allow(clippy::print_stdout)] // The table is its whole purpose.

use std::path::Path;
use std::time::Instant;

use glam::DVec3;
use sortie_sim::SIM_DT_S;
use sortie_sim::aircraft::{AircraftSpec, AircraftState, ControlInputs, JETS};
use sortie_sim::combat::{CombatWorld, PlayerCombatCommands};
use sortie_sim::flight_test::{FlightTestReport, run_flight_tests, verify_targets};
use sortie_sim::last_seconds::{LastSeconds, doomed};
use sortie_sim::systems::{Panel, Place};

/// Rolling ground, so that looking a height up costs what it does in the game.
fn hills(x: f64, z: f64) -> f64 {
    40.0 * (x / 900.0).sin() * (z / 700.0).cos()
}

/// Microseconds of one tick with `others` computer pilots, the median of
/// several stretches of flight.
fn tick_us(spec: &AircraftSpec, others: u32, agl_m: f64) -> f64 {
    let at = |n: f64, e: f64| {
        let pos = DVec3::new(n, e, -(hills(e, -n) + agl_m));
        AircraftState::airborne(spec, pos, 0.0, 230.0, 0.6, 0.8)
    };
    let mut world = CombatWorld::new(spec.clone(), at(0.0, 0.0), 7);
    for i in 0..others {
        let state = at(3_000.0 + 400.0 * f64::from(i), 1_500.0 * f64::from(i % 3));
        world.spawn_ai(format!("AI {i}"), i % 2 == 0, state, state.pos_ned_m);
    }
    let level = PlayerCombatCommands::default();
    let mut spans: Vec<f64> = (0..15)
        .map(|_| {
            let begin = Instant::now();
            for _ in 0..120 {
                let s = world.player().state;
                let inputs = ControlInputs {
                    pitch: ((agl_m - s.agl_m) * 0.004 + s.vel_ned_mps.z * 0.02).clamp(-0.3, 0.5),
                    ..ControlInputs::default()
                };
                world.step_tick(&inputs, &level, &hills, SIM_DT_S);
            }
            begin.elapsed().as_secs_f64() * 1e6 / 120.0
        })
        .collect();
    spans.sort_by(f64::total_cmp);
    spans[spans.len() / 2]
}

/// Microseconds that the systems of 16 jets take of a drawn frame, which is two
/// ticks at 60 frames per second. The plan of 0.7.0 allows 100.
fn systems_us(spec: &AircraftSpec) -> f64 {
    const JETS: usize = 16;
    let at = DVec3::NEG_Z * 3_000.0;
    let mut jets = [AircraftState::airborne(spec, at, 0.0, 230.0, 0.6, 0.8); JETS];
    let panel = Panel::default();
    let place = Place {
        altitude_m: 3_000.0,
        airborne: true,
        airspeed_mps: 200.0,
        standing: false,
    };
    let mut spans: Vec<f64> = (0..101)
        .map(|_| {
            let begin = Instant::now();
            for _ in 0..200 {
                for jet in &mut jets {
                    let engines = std::slice::from_ref(&jet.engine);
                    let start = &spec.engine.start;
                    let panel = std::hint::black_box(&panel);
                    (jet.systems).step(
                        (&spec.systems, start),
                        panel,
                        engines,
                        &place,
                        &mut jet.fuel_kg,
                        SIM_DT_S,
                    );
                }
            }
            std::hint::black_box(&jets);
            begin.elapsed().as_secs_f64() * 1e6 / 100.0
        })
        .collect();
    spans.sort_by(f64::total_cmp);
    spans[spans.len() / 2]
}

/// Microseconds of the jobs that only the end of a flight needs: a tick of a
/// jet that slides on its belly, one look for a way out, and the look at all
/// of them that starts the last seconds.
fn ending_us(spec: &AircraftSpec) -> [f64; 3] {
    let flat = |_: f64, _: f64| 0.0;
    let world = |high_m: f64, vel: DVec3| {
        let at = DVec3::new(0.0, 0.0, -high_m);
        let mut s = AircraftState::airborne(spec, at, 0.0, vel.length(), 0.2, 0.5);
        s.vel_ned_mps = vel;
        CombatWorld::new(spec.clone(), s, 7)
    };
    let mean = |times: u32, job: &mut dyn FnMut()| {
        let begin = Instant::now();
        for _ in 0..times {
            job();
        }
        begin.elapsed().as_secs_f64() * 1e6 / f64::from(times)
    };
    let mut slides = world(1.6, DVec3::new(75.0, 0.0, 0.5));
    let hands = ControlInputs::default();
    let none = PlayerCombatCommands::default();
    let slide = mean(480, &mut || {
        slides.step_tick(&hands, &none, &flat, SIM_DT_S);
    });
    let falls = world(400.0, DVec3::new(100.0, 0.0, 200.0));
    let mut watch = LastSeconds::default();
    let look = mean(8, &mut || {
        watch.watch(&falls, &flat);
    });
    let all = mean(20, &mut || {
        std::hint::black_box(doomed(&falls, &flat));
    });
    [slide, look, all]
}

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft");
    let jets: Vec<AircraftSpec> = JETS
        .iter()
        .filter_map(|id| AircraftSpec::load(&dir.join(id).join("aircraft.ron")).ok())
        .collect();
    let reports: Vec<FlightTestReport> = std::thread::scope(|s| {
        let runs: Vec<_> = jets
            .iter()
            .map(|j| s.spawn(move || run_flight_tests(j)))
            .collect();
        runs.into_iter().filter_map(|r| r.join().ok()).collect()
    });
    println!(
        "jet | sea level m/s | 12 km m/s | climb m/s | stall m/s | take-off m | turn deg/s | within limits"
    );
    for (jet, r) in jets.iter().zip(&reports) {
        println!(
            "{} | {:.1} | {:.1} | {:.1} | {:.2} | {:.0} | {:.2} | {}",
            r.aircraft_id,
            r.max_speed_sl_mps,
            r.max_speed_12km_mps,
            r.climb_rate_sl_mps,
            r.stall_speed_clean_sl_mps,
            r.takeoff_roll_sl_m,
            r.sustained_turn_sl_deg_s,
            verify_targets(jet, r).is_ok(),
        );
    }
    let f16 = &jets[0];
    for (what, others, agl_m) in [
        ("one jet at 3,000 m", 0, 3_000.0),
        ("one jet at 60 m", 0, 60.0),
        ("eight jets at 3,000 m", 7, 3_000.0),
    ] {
        println!("{what}: {:.1} us per tick", tick_us(f16, others, agl_m));
    }
    println!("systems of 16 jets: {:.2} us per frame", systems_us(f16));
    let [slide, look, all] = ending_us(f16);
    println!("sliding on the belly: {slide:.1} us per tick");
    println!("one look for a way out: {look:.0} us, all of them: {all:.0} us");
}
