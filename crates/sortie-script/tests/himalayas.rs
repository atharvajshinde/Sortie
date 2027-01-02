//! Srinagar airport, 1,655 m above the sea: every jet can use it from both ends
//! of the runway in the thin air, and computer pilots live among the summits.

use std::path::PathBuf;

use glam::DVec3;
use sortie_script::start;
use sortie_sim::SIM_DT_S;
use sortie_sim::ai::{AiPilot, AiSituation};
use sortie_sim::aircraft::{AircraftSpec, AircraftState, JETS, START_FUEL_FRACTION};
use sortie_sim::airfield::RunwayEnd;
use sortie_sim::atmosphere::AtmosphereSample;
use sortie_sim::circuit::{Circuit, Leg};
use sortie_sim::combat::{CombatWorld, PlayerCombatCommands};
use sortie_sim::gear::Pavement;
use sortie_sim::missile::SeekerStatus;
use sortie_terrain::Terrain;

fn data() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data")
}

fn himalayas() -> Terrain {
    Terrain::load(&data().join("terrain/himalayas")).expect("himalayas")
}

fn jet(id: &str) -> AircraftSpec {
    let file = data().join("aircraft").join(id).join("aircraft.ron");
    AircraftSpec::load(&file).expect("aircraft")
}

/// Takes off, flies once round the field and lands to a stop.
fn circuit(terrain: &Terrain, id: &str, end: RunwayEnd) {
    let spec = jet(id);
    let af = terrain.desc.airfields.first().expect("airfield");
    let field = Pavement::new(
        [af.center_x_m, af.center_z_m],
        af.heading_deg,
        af.length_m,
        af.width_m,
    )
    .with_layout(af.layout);
    let ground = |x: f64, z: f64| terrain.height_at(x, z);
    let heading = end.heading_rad(&field);
    let back_m = af.length_m * 0.42;
    let jet = AircraftState::on_runway(
        &spec,
        af.center_x_m - heading.sin() * back_m,
        af.center_z_m + heading.cos() * back_m,
        af.elevation_m,
        heading,
        START_FUEL_FRACTION,
    );
    let mut world = CombatWorld::new(spec.clone(), jet, 18);
    world.set_airfields(vec![field]);
    let mut pilot = Circuit::new(end);
    let mut lowest_m = f64::MAX;
    let from = world.player().state.render_pos_m();
    let mut run_m = 0.0;
    for _ in 0..(600.0 / SIM_DT_S) as usize {
        let st = world.player().state;
        let inputs = pilot.fly(&spec, &field, af.elevation_m, &st);
        world.step_tick(&inputs, &PlayerCombatCommands::default(), &ground, SIM_DT_S);
        let st = &world.player().state;
        let at = st.render_pos_m();
        if run_m == 0.0 && st.agl_m > 15.0 {
            run_m = (at - from).length();
        }
        assert!(
            world.player().is_alive(),
            "{id} {end:?} is lost at {at:.0}, {:?}",
            pilot.leg()
        );
        if pilot.leg() == Leg::Downwind {
            lowest_m = lowest_m.min(st.agl_m);
        }
        if pilot.leg() == Leg::Landed && st.vel_ned_mps.length() < 1.0 {
            assert!(field.covers(at.x, at.z), "{id} {end:?} stands at {at:.0}");
            let left_m = field.half_length_m - field.runway_space(at.x, at.z).1.abs();
            eprintln!("{id} {end:?}: off after {run_m:.0} m, stops {left_m:.0} m from an end");
            assert!(run_m < 0.7 * af.length_m, "{id} {end:?} needs {run_m:.0} m");
            assert!(lowest_m > 60.0, "{id} {end:?} was {lowest_m:.0} m up");
            return;
        }
    }
    panic!("{id} {end:?} never landed: {:?}", pilot.leg());
}

#[test]
fn every_jet_takes_off_and_lands_there() {
    let terrain = himalayas();
    std::thread::scope(|s| {
        for id in JETS {
            for end in [RunwayEnd::Near, RunwayEnd::Far] {
                let terrain = &terrain;
                s.spawn(move || circuit(terrain, id, end));
            }
        }
    });
}

#[test]
fn every_jet_has_all_three_starts_there() {
    let terrain = himalayas();
    for id in JETS {
        let spec = jet(id);
        assert!(start::on_runway(&spec, &terrain).is_some(), "{id}");
        assert!(start::parked(&spec, &terrain).is_some(), "{id}");
        let start = start::in_the_air(&spec, &terrain);
        let sky = AtmosphereSample::at_altitude(start.altitude_m());
        let limits = &spec.limits;
        assert!(
            sky.cas_mps(start.tas_mps) < 0.95 * limits.vne_cas_mps,
            "{id}"
        );
        assert!(start.tas_mps < 0.95 * limits.mach_limit * sky.speed_of_sound_mps);
        let wanted = terrain.desc.free_flight.speed_mps;
        eprintln!("{id} starts at {:.1} of {wanted} m/s", start.tas_mps);
        assert_eq!(start.tas_mps, wanted, "{id}");
        let air = start.render_pos_m();
        assert!(air.y > terrain.height_at(air.x, air.z) + 300.0, "{id}");
    }
}

#[test]
fn computer_pilots_live_among_the_summits() {
    let terrain = himalayas();
    let ground = |x: f64, z: f64| terrain.height_at(x, z);
    // Round Nun, over Kolahoi, and out of the valley towards the range.
    let places = [
        (100_000.0, 9_000.0),
        (42_000.0, -12_000.0),
        (9_000.0, -9_000.0),
    ];
    std::thread::scope(|s| {
        for id in JETS {
            for (x, z) in places {
                let ground = &ground;
                s.spawn(move || {
                    let spec = jet(id);
                    let alt = ground(x, z) + 900.0;
                    let at = |x: f64, z: f64| DVec3::new(-z, x, -alt);
                    let st = AircraftState::airborne(&spec, at(x, z), 1.2, 240.0, 0.6, 0.8);
                    let mut world = CombatWorld::new(spec, st, 7);
                    let mut pilot = AiPilot::new(at(x + 6_000.0, z));
                    for tick in 0..(180.0 / SIM_DT_S) as usize {
                        let own = world.player().state;
                        let alone = AiSituation {
                            target_pos_ned: None,
                            target_vel_ned: None,
                            incoming_missile_pos_ned: None,
                            radar_missile_pos_ned: None,
                            aim120_ready: false,
                            seeker: SeekerStatus::default(),
                            gun_aim_ned: None,
                            gun_rounds: 0,
                            aim9_count: 0,
                            flares: 0,
                        };
                        let order = pilot.step(&own, &alone, ground, SIM_DT_S);
                        let none = PlayerCombatCommands::default();
                        world.step_tick(&order.controls, &none, ground, SIM_DT_S);
                        assert!(
                            world.player().is_alive(),
                            "{id} from {x}, {z} is lost after {:.0} s",
                            tick as f64 * SIM_DT_S
                        );
                    }
                });
            }
        }
    });
}
