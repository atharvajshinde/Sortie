//! The race with the moon's shadow in the XF-15, flown by simple autopilots
//! from the air to the runway.

use std::path::PathBuf;

use sortie_core::eclipse::MoonShadow;
use sortie_script::{MissionOutcome, MissionRuntime, discover_missions};
use sortie_sim::SIM_DT_S;
use sortie_sim::aircraft::{AircraftSpec, AircraftState, ControlInputs};
use sortie_sim::airfield::RunwayEnd;
use sortie_sim::circuit::Circuit;
use sortie_sim::combat::{CombatWorld, PlayerCombatCommands};
use sortie_sim::gear::Pavement;
use sortie_terrain::Terrain;

/// Flies on `heading_rad` at `alt_m`, climbing or sinking at up to `rate_mps`.
fn steer(
    st: &AircraftState,
    heading_rad: f64,
    alt_m: f64,
    rate_mps: f64,
    throttle: f64,
) -> ControlInputs {
    let (heading, _, roll) = st.euler_rad();
    let turn = heading_rad - heading;
    let turn = turn.sin().atan2(turn.cos());
    // Climbs only with speed in hand.
    let up = rate_mps * ((st.mach - 0.55) / 0.35).clamp(0.0, 1.0);
    let climb = ((alt_m - st.altitude_m()) * 0.1).clamp(-rate_mps, up) - st.climb_rate_mps();
    let hold = 0.25 * (1.0 / roll.cos().max(0.4) - 1.0);
    ControlInputs {
        pitch: (climb * 0.02 + hold - st.omega_body_rad_s.y * 0.3).clamp(-0.3, 0.6),
        roll: (((turn * 2.0).clamp(-1.1, 1.1) - roll) * 1.5 - st.omega_body_rad_s.x * 0.4)
            .clamp(-0.7, 0.7),
        throttle,
        gear_down: false,
        airbrake: if throttle <= 0.0 { 1.0 } else { 0.0 },
        ..ControlInputs::default()
    }
}

fn towards(st: &AircraftState, x: f64, z: f64) -> (f64, f64) {
    let at = st.render_pos_m();
    let (dx, dz) = (x - at.x, z - at.z);
    (dx.atan2(-dz), dx.hypot(dz))
}

struct Report {
    outcome: MissionOutcome,
    stages: u32,
}

/// Flies the mission. `chase` gets the way ahead of the shadow's middle and
/// the speed against it, and gives the throttle.
fn fly(name: &str, chase: impl Fn(f64, f64) -> f64) -> Report {
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let e = discover_missions(&data)
        .expect("missions")
        .into_iter()
        .find(|m| m.desc.id == "21_moon_shadow")
        .expect("mission");
    let shadow: MoonShadow = e.desc.eclipse.expect("eclipse");
    let jet = e.desc.aircraft.clone().expect("its own jet");
    let spec =
        AircraftSpec::load(&data.join("aircraft").join(jet).join("aircraft.ron")).expect("jet");
    let terrain = Terrain::load(&data.join("terrain/sierra")).expect("map");
    let af = terrain.desc.airfields[0].clone();
    let field = Pavement::new(
        [af.center_x_m, af.center_z_m],
        af.heading_deg,
        af.length_m,
        af.width_m,
    );
    let runway = glam::DVec3::new(af.center_x_m, af.elevation_m, af.center_z_m);
    let ground = |x: f64, z: f64| terrain.height_at(x, z);
    let mut rt = MissionRuntime::load(e.desc, &e.dir, Some(runway)).expect("script");
    let mut world: CombatWorld = rt.build_world(spec.clone(), &terrain);
    world.set_airfields(vec![field]);
    let mut circuit = Circuit::new(RunwayEnd::Near);
    let mut lined_up = false;
    let (mut stage, mut tick) = (0, 0_u32);
    let trace = std::env::var_os("TRACE").is_some();
    let bearing = af.heading_deg.to_radians();
    loop {
        let st = world.player().state;
        let at = st.render_pos_m();
        let inputs = match rt.latest.completed_stages {
            0 => {
                let (_, p) = rt.eclipse_at(world.sim_time_s, at).expect("shadow");
                let way = shadow.heading_deg.to_radians() - (p.right_m / 15_000.0).clamp(-0.4, 0.4);
                let faster = st.tas_mps - shadow.speed_mps;
                steer(&st, way, 14_500.0, 40.0, chase(p.ahead_m, faster))
            }
            _ if lined_up => circuit.fly(&spec, &field, af.elevation_m, &st),
            _ => {
                // Down to a point before the runway, then along it like after a take-off.
                let (x, z) = (
                    af.center_x_m - bearing.sin() * 9_000.0,
                    af.center_z_m + bearing.cos() * 9_000.0,
                );
                let (way, left_m) = towards(&st, x, z);
                let want = (150.0 + left_m * 0.008).min(420.0);
                if left_m < 2_500.0 && st.agl_m < 1_200.0 {
                    lined_up = true;
                    circuit = Circuit::new(RunwayEnd::Near);
                }
                let alt = af.elevation_m + 500.0 + (left_m - 8_000.0).max(0.0) * 0.28;
                // Over the mountains on the way.
                let ridge = (0..=12).map(|i| {
                    let d = (f64::from(i) * 1_000.0).min(left_m);
                    ground(at.x + way.sin() * d, at.z - way.cos() * d)
                });
                let alt = alt.max(ridge.fold(0.0, f64::max) + 500.0);
                steer(
                    &st,
                    way,
                    alt,
                    130.0,
                    ((want - st.tas_mps) * 0.03 + 0.4).clamp(0.0, 0.8),
                )
            }
        };
        world.step_tick(&inputs, &PlayerCombatCommands::default(), &ground, SIM_DT_S);
        tick += 1;
        if trace && tick.is_multiple_of(120 * 20) {
            let st = &world.player().state;
            let at = st.render_pos_m();
            eprintln!(
                "  {name} {:.0} s: {at:.0}, Mach {:.2}, {:.0} m/s up, fuel {:.0}",
                world.sim_time_s,
                st.mach,
                st.climb_rate_mps(),
                st.fuel_kg
            );
        }
        if tick.is_multiple_of(12) {
            let now = rt.evaluate(&mut world).expect("script").clone();
            let st = &world.player().state;
            if now.completed_stages != stage || now.outcome != MissionOutcome::Active {
                stage = now.completed_stages;
                eprintln!(
                    "{name}: stage {stage} at {:.0} s, {:.0} m, Mach {:.2}, fuel {:.0} kg: {} | {}",
                    world.sim_time_s,
                    st.altitude_m(),
                    st.mach,
                    st.fuel_kg,
                    now.objective,
                    now.message
                );
            }
            if now.outcome != MissionOutcome::Active {
                return Report {
                    outcome: now.outcome,
                    stages: stage,
                };
            }
        }
        assert!(
            world.sim_time_s < 1_500.0,
            "{name}: still at stage {stage}, {:?} at {at:.0}",
            rt.latest
        );
    }
}

#[test]
fn a_pilot_who_keeps_up_wins_and_lands() {
    // What the card says: Mach 1.6 until it is near, then its own speed.
    let r = fly("fast", |ahead_m, faster| {
        let want = if ahead_m > 10_000.0 {
            -133.0
        } else {
            -0.015 * ahead_m
        };
        (0.8 + (want - faster) * 0.05).clamp(0.0, 1.0)
    });
    assert_eq!(r.outcome, MissionOutcome::Won);
}

#[test]
fn a_pilot_who_does_not_hurry_loses_the_shadow() {
    let r = fly("slow", |_, _| 0.45);
    assert_eq!((r.outcome, r.stages), (MissionOutcome::Lost, 0));
}
