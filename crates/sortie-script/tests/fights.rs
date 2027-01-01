//! Flies the shorter missions start to finish without a person: the game's own
//! AI pilot sits in the player's seat, with the same jet, weapons and senses.
//! It is no proof that a mission is fun, but it is one that it can be won.

use std::path::PathBuf;

use glam::{DQuat, DVec3};
use sortie_core::ships::{Ship, ShipKind, load_traffic};
use sortie_script::desc::MissionEntry;
use sortie_script::{MissionOutcome, MissionRuntime, PlayerStart, discover_missions};
use sortie_sim::SIM_DT_S;
use sortie_sim::ai::{AiPilot, AiSituation, Skill};
use sortie_sim::aim;
use sortie_sim::aircraft::{AircraftSpec, ControlInputs};
use sortie_sim::bombs::predict_impact;
use sortie_sim::clouds::Clouds;
use sortie_sim::combat::{CombatWorld, PLAYER_ID, PlayerCombatCommands};
use sortie_sim::fbw::FbwMode;
use sortie_sim::frames;
use sortie_sim::missile::MissileTrack;
use sortie_sim::sensors::{GunTarget, solve_gun_lead};
use sortie_sim::stores::{StoreKind, StoresSpec, StoresState};
use sortie_sim::systems::Switch;
use sortie_sim::wind::{Wind, WindLevel};
use sortie_terrain::Terrain;

/// Where the bombs hang, body metres.
const RACK: DVec3 = DVec3::new(-0.1, 0.15, 1.2);

/// Where an AIM-120 hangs, body metres.
const PYLON: DVec3 = DVec3::new(-0.8, 3.3, 0.5);

/// Flights of each mission, unless `FLIGHTS` asks for more to balance one.
const TRIES: usize = 4;

type Ground<'a> = &'a dyn Fn(f64, f64) -> f64;

fn data() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data")
}

fn entry(id: &str) -> MissionEntry {
    discover_missions(&data())
        .expect("missions")
        .into_iter()
        .find(|m| m.desc.id == id)
        .expect("mission")
}

struct Flight {
    world: CombatWorld,
    rt: MissionRuntime,
    pilot: AiPilot,
    bombs: u8,
}

/// Flies mission `id` in the F-16C until it ends or `limit_s` is over.
fn play(
    id: &str,
    limit_s: f64,
    gusts: u64,
    fly: impl FnMut(&mut Flight, Ground<'_>) -> (ControlInputs, PlayerCombatCommands),
) -> (MissionOutcome, Flight) {
    play_in("f16c", id, limit_s, gusts, fly)
}

/// Flies mission `id` in `jet` until it ends or `limit_s` is over. `fly` gives the
/// controls for each tick. `gusts` chooses the wind, the luck of the guns and
/// a slightly different start, so that every try differs: high up the wind is
/// too steady to do that alone.
fn play_in(
    jet: &str,
    id: &str,
    limit_s: f64,
    gusts: u64,
    mut fly: impl FnMut(&mut Flight, Ground<'_>) -> (ControlInputs, PlayerCombatCommands),
) -> (MissionOutcome, Flight) {
    let mut e = entry(id);
    e.desc.seed += gusts;
    // Some flights bring their own jet.
    let own = e.desc.aircraft.clone();
    let jet = own.as_deref().unwrap_or(jet);
    if let PlayerStart::Airborne {
        heading_deg,
        speed_mps,
        ..
    } = &mut e.desc.player_start
    {
        *heading_deg += [0.0, 3.0, -3.0, 6.0][gusts as usize % 4];
        *speed_mps += 2.0 * gusts as f64;
    }
    let map = data().join("terrain").join(&e.desc.theatre);
    let terrain = Terrain::load(&map).expect("map");
    let hangar = data().join("aircraft").join(jet);
    let spec = AircraftSpec::load(&hangar.join("aircraft.ron")).expect("aircraft");
    let ground = |x: f64, z: f64| terrain.height_at(x, z);
    let mut rt = MissionRuntime::load(e.desc.clone(), &e.dir, None).expect("script");
    let mut world = rt.build_world(spec, &terrain);
    // What the game uses unless the player changes it.
    world.wind = Wind::new(WindLevel::Light, gusts);
    let weather = e.desc.weather.unwrap_or_default();
    world.clouds = Clouds::over(
        terrain.origin_m(),
        terrain.extent_m(),
        terrain.clouds_over_m(),
        weather,
        weather.wind(),
    );
    // The missiles of the loadout, as the game hangs them.
    let stores = StoresSpec::load(&hangar.join("stores.ron")).expect("stores");
    let loadout = e.desc.loadout.as_deref().unwrap_or("dogfight");
    let hung = StoresState::new(&stores, stores.find(loadout).unwrap_or(0));
    world.player_mut().aim9_count = hung.count(StoreKind::Aim9m);
    world.player_mut().aim120_count = hung.count(StoreKind::Aim120c);
    let mut pilot = AiPilot::new(world.player().state.pos_ned_m);
    pilot.skill = Skill::Ace;
    let mut f = Flight {
        world,
        rt,
        pilot,
        bombs: hung.count(StoreKind::Mk82),
    };
    for tick in 0..(limit_s / SIM_DT_S) as u32 {
        let (inputs, cmds) = fly(&mut f, &ground);
        f.world.step_tick(&inputs, &cmds, &ground, SIM_DT_S);
        if tick.is_multiple_of(12) {
            let now = f.rt.evaluate(&mut f.world).expect("step").outcome;
            if now != MissionOutcome::Active {
                return (now, f);
            }
        }
    }
    (MissionOutcome::Active, f)
}

/// Lets the AI pilot fight for the player; without an enemy it flies to `goal`.
fn fight(
    f: &mut Flight,
    ground: Ground<'_>,
    goal: Option<DVec3>,
    missiles: bool,
) -> (ControlInputs, PlayerCombatCommands) {
    let me = f.world.player();
    let at = me.state.pos_ned_m;
    let enemy = f
        .world
        .aircraft
        .iter()
        .filter(|a| !a.friendly && a.is_alive())
        .min_by(|a, b| {
            let d = |p: DVec3| (p - at).length_squared();
            d(a.state.pos_ned_m).total_cmp(&d(b.state.pos_ned_m))
        });
    let threat = f.world.missiles.iter().find(|m| {
        m.track == MissileTrack::Aircraft(PLAYER_ID)
            && !m.is_heard_by(PLAYER_ID)
            && (m.pos_ned_m - at).length() < 4_500.0
    });
    let lock = enemy.map(|e| e.id);
    let sit = AiSituation {
        target_pos_ned: enemy.map(|e| e.state.pos_ned_m),
        target_vel_ned: enemy.map(|e| e.state.vel_ned_mps),
        incoming_missile_pos_ned: threat.map(|m| m.pos_ned_m),
        radar_missile_pos_ned: f.world.heard_missile(PLAYER_ID),
        aim120_ready: missiles && enemy.is_some_and(|e| f.world.good_aim120_shot(me, e, &ground)),
        seeker: f.world.player_seeker(lock, true, &ground),
        gun_aim_ned: enemy.and_then(|e| {
            let target = GunTarget {
                acc_ned_mps2: DVec3::ZERO,
                ..e.gun_target()
            };
            let wind = f.world.known_wind(at, &ground);
            solve_gun_lead(&f.world.gun_spec, &me.pose(), &target, wind).map(|(aim, _)| aim)
        }),
        gun_rounds: me.gun.rounds_left,
        aim9_count: if missiles { me.aim9_count } else { 0 },
        flares: me.flares_left,
    };
    let own = me.state;
    if let Some(goal) = goal {
        f.pilot.patrol_anchor_ned = goal;
    }
    let order = f.pilot.step(&own, &sit, &ground, SIM_DT_S);
    let cmds = PlayerCombatCommands {
        master_arm: true,
        fire_gun: order.weapons.fire_gun,
        fire_missile: order.weapons.fire_missile,
        fire_aim120: order.weapons.fire_aim120.then_some(PYLON),
        deploy_flare: order.weapons.deploy_flare,
        locked_target_id: lock,
        ..PlayerCombatCommands::default()
    };
    (order.controls, cmds)
}

/// Controls that bring the nose to `aim`, at about `mps`.
fn point_at(f: &Flight, aim: DVec3, mps: f64) -> ControlInputs {
    let s = &f.world.player().state;
    let steer = aim::steer(
        s,
        &f.world.airframe.spec.fbw,
        FbwMode::Normal,
        aim - s.pos_ned_m,
    );
    ControlInputs {
        pitch: steer.pitch,
        roll: steer.roll,
        yaw: steer.yaw,
        throttle: (0.6 + (mps - s.tas_mps) * 0.02).clamp(0.0, 1.0),
        airbrake: f64::from(u8::from(s.tas_mps > mps + 25.0)),
        ..ControlInputs::default()
    }
}

/// A ground attack under way.
#[derive(Default)]
struct Passes {
    /// On the way out for the next one.
    away: bool,
    flown: u32,
}

impl Passes {
    fn over(&mut self) {
        self.flown += u32::from(!self.away);
        self.away = true;
    }
}

/// Attacks the ground targets: shallow dives with bombs, then the gun, with a
/// climb away after every pass. Each pass comes from another side, or one that
/// failed would be flown again just the same. Where the target lies in a
/// valley with this heading, radians, passes follow it and are longer.
fn strike(
    f: &mut Flight,
    ground: Ground<'_>,
    passes: &mut Passes,
    valley_rad: Option<f64>,
) -> (ControlInputs, PlayerCombatCommands) {
    let s = f.world.player().state;
    let live = f.world.ground_targets.iter().filter(|t| !t.destroyed());
    let standing = live
        .min_by_key(|t| u8::from(t.kind == sortie_sim::ground::GroundTargetKind::Armour))
        .map(|t| (t.pos_ned_m, DVec3::ZERO));
    let Some((now, moves)) = standing.or_else(|| warship(&f.world)) else {
        return (
            point_at(f, s.pos_ned_m + s.vel_ned_mps, 230.0),
            PlayerCombatCommands::default(),
        );
    };
    let flat = DVec3::new(1.0, 1.0, 0.0);
    // Where it is when a bomb gets there.
    let target = now + moves * (now.distance(s.pos_ned_m) / s.tas_mps.max(150.0)).min(20.0);
    let dist = ((target - s.pos_ned_m) * flat).length();
    let mut cmds = PlayerCombatCommands {
        master_arm: true,
        ..PlayerCombatCommands::default()
    };
    if passes.away {
        // Out and up, then round again.
        if dist > valley_rad.map_or(5_500.0, |_| 9_000.0) {
            passes.away = false;
        }
        if s.agl_m < 900.0 {
            // Out of the dive first, straight ahead.
            let ahead = (s.vel_ned_mps * flat).normalize_or(DVec3::X);
            let up = s.pos_ned_m + (ahead - DVec3::Z * 0.35) * 4_000.0;
            return (point_at(f, up, 260.0), cmds);
        }
        let out = ((s.pos_ned_m - target) * flat).normalize_or(DVec3::X);
        let out = DQuat::from_rotation_z(0.6 * f64::from(passes.flown % 3)) * out;
        let mut p = s.pos_ned_m + out * 4_000.0;
        if let Some(valley) = valley_rad {
            let turn = 0.08 * (f64::from(passes.flown % 3) - 1.0);
            let along = DVec3::new((valley + turn).cos(), (valley + turn).sin(), 0.0);
            p = target + along * 12_000.0 * along.dot(s.vel_ned_mps).signum();
        }
        p.z = target.z - 1_500.0;
        return (point_at(f, p, 240.0), cmds);
    }
    let floor_m = if f.bombs > 0 { 300.0 } else { 150.0 };
    if s.agl_m < floor_m || (dist < 550.0 && f.bombs == 0) {
        passes.over();
    }
    let wind = |p: DVec3| f.world.known_wind(p, &ground);
    if f.bombs > 0 {
        let (p, v) = (s.pos_ned_m, s.vel_ned_mps);
        let hit = predict_impact(&f.world.bomb_spec, RACK, p, v, s.att, &wind, &ground);
        // Before the dive stay level; in it steer the impact point onto the target.
        let level = dist > 3_200.0;
        let mut aim = target;
        if level {
            aim = s.pos_ned_m + (target - s.pos_ned_m) * flat;
            aim.z = target.z - 1_500.0;
        } else if let Some(h) = hit {
            let short = (target - h.pos_ned_m) * flat;
            aim += short.clamp_length_max(900.0) * 1.6;
            // Passes along one line meet the same crosswind every time.
            let near_m = valley_rad.map_or(9.0, |_| 18.0);
            if short.length() < near_m && f.world.bombs.is_empty() {
                cmds.drop_bomb = Some(RACK);
                f.bombs -= 1;
                passes.over();
            } else if s.agl_m < 520.0 {
                passes.over();
            }
        }
        return (point_at(f, aim, 220.0), cmds);
    }
    let still = GunTarget {
        pos_ned_m: now - DVec3::Z,
        vel_ned_mps: moves,
        acc_ned_mps2: DVec3::ZERO,
    };
    let pose = f.world.player().pose();
    let lead = solve_gun_lead(&f.world.gun_spec, &pose, &still, wind(s.pos_ned_m));
    let aim = lead.map_or(target, |(a, _)| a);
    let nose = s.att * DVec3::X;
    let to = (aim - s.pos_ned_m).normalize_or(nose);
    cmds.fire_gun = lead.is_some() && dist < 1_400.0 && nose.angle_between(to) < 0.008;
    // The steering trails a moving mark a little, so it aims past it.
    let past = s.pos_ned_m + (to + (to - nose).clamp_length_max(0.05) * 2.0) * 1_000.0;
    (point_at(f, past, 190.0), cmds)
}

/// Flies a mission several times and wants it won at least `wins` times.
fn tries(id: &str, wins: usize, mut flight: impl FnMut(u64) -> (MissionOutcome, Flight)) {
    let mut won = 0;
    let mut told = String::new();
    let asked = std::env::var("FLIGHTS").ok().and_then(|n| n.parse().ok());
    let flights = asked.unwrap_or(TRIES);
    for gusts in 0..flights as u64 {
        let (outcome, f) = flight(gusts);
        won += usize::from(outcome == MissionOutcome::Won);
        let p = f.world.player();
        told += &format!(
            "\n  {outcome:?} after {:.0} s, kills {}, stage {}, crashed {}, rounds {}: {} / {}",
            f.world.sim_time_s,
            f.world.player_kills,
            f.rt.latest.completed_stages,
            p.state.gear.crashed,
            p.gun.rounds_left,
            f.rt.latest.objective,
            f.rt.latest.message,
        );
    }
    eprintln!("{id}: won {won} of {flights}{told}");
    assert!(won >= wins, "{id}: won {won} of {flights}{told}");
}

fn dogfight(id: &str, limit_s: f64, missiles: bool, wins: usize) {
    tries(id, wins, |gusts| {
        play(id, limit_s, gusts, |f, ground| {
            let wp = f.rt.latest.active_waypoint.unwrap_or(0);
            let goal = f.rt.desc.waypoints.get(wp).map(|w| {
                frames::render_to_ned_pos(DVec3::new(w.render_x_m, w.altitude_m, w.render_z_m))
            });
            fight(f, ground, goal, missiles)
        })
    });
}

#[test]
fn first_flight() {
    let id = "00_handling";
    tries(id, TRIES, |gusts| {
        play(id, 300.0, gusts, |f, _| {
            let s = f.world.player().state;
            let p = s.pos_ned_m;
            let ahead = |north: f64, east: f64, up: f64| p + DVec3::new(north, east, -up) * 5_000.0;
            let inputs = match f.rt.latest.completed_stages {
                0 => point_at(f, ahead(0.0, 1.0, 0.0), 230.0),
                1 => point_at(f, ahead(1.0, 0.0, 0.35), 230.0),
                2 => point_at(f, ahead(1.0, 0.0, 0.0), 360.0),
                3 => {
                    let (_, _, roll) = s.euler_rad();
                    ControlInputs {
                        roll: ((1.35 - roll) * 1.5).clamp(-1.0, 1.0),
                        pitch: 0.85,
                        throttle: 1.0,
                        ..ControlInputs::default()
                    }
                }
                _ => {
                    let w = &f.rt.desc.waypoints[1];
                    let at = DVec3::new(w.render_x_m, w.altitude_m, w.render_z_m);
                    point_at(f, frames::render_to_ned_pos(at), 250.0)
                }
            };
            (inputs, PlayerCombatCommands::default())
        })
    });
}

#[test]
fn gunnery() {
    dogfight("03_gunnery", 420.0, false, TRIES);
}

#[test]
fn heat_seekers() {
    dogfight("04_missiles", 420.0, true, TRIES);
}

#[test]
fn missile_defence() {
    survive("05_defence", TRIES);
}

#[test]
fn radar_missile_defence() {
    survive("17_radar_defence", 3);
}

/// With the jammer on, and the dispenser left to itself.
#[test]
fn a_jammer_and_an_automatic_dispenser_help() {
    survive("28_jammer", 3);
}

/// Evades with flares, chaff and turns, and never shoots back.
fn survive(id: &str, wins: usize) {
    tries(id, wins, |gusts| {
        play(id, 420.0, gusts, |f, ground| {
            let (mut inputs, cmds) = fight(f, ground, None, false);
            let heard = f.world.heard_missile(PLAYER_ID).is_some();
            let seen = f.world.missiles.iter().any(|m| m.radar.is_none());
            if !cmds.deploy_flare && !heard && !seen {
                // Nothing in the air: fly on, a fair target.
                let s = &f.world.player().state;
                let mut to = s.pos_ned_m + s.vel_ned_mps * 20.0;
                // Some peaks are higher than that.
                let highest = (0..=8).map(|k| s.pos_ned_m + s.vel_ned_mps * f64::from(k) * 3.0);
                let highest = highest.map(|p| ground(p.y, -p.x)).fold(0.0, f64::max);
                to.z = -(highest + 1_200.0).max(3_000.0);
                inputs = point_at(f, to, 230.0);
            }
            let alone = id == "28_jammer";
            if alone {
                inputs.panel.set(Switch::JammerMode, 2);
                inputs.panel.set(Switch::DispenserMode, 4);
            }
            let only_flares = PlayerCombatCommands {
                deploy_flare: cmds.deploy_flare && !alone,
                ..PlayerCombatCommands::default()
            };
            (inputs, only_flares)
        })
    });
}

/// A ground attack; the AI pilot first deals with any fighters.
fn attack(id: &str, limit_s: f64) {
    tries(id, 1, |gusts| {
        let mut passes = Passes::default();
        play(id, limit_s, gusts, |f, ground| {
            let fighters = f.world.aircraft.iter().any(|a| !a.friendly && a.is_alive());
            if fighters {
                return fight(f, ground, None, true);
            }
            if f.rt.latest.active_waypoint == Some(1) {
                let w = &f.rt.desc.waypoints[1];
                let at = DVec3::new(w.render_x_m, w.altitude_m + 1_200.0, w.render_z_m);
                let to = frames::render_to_ned_pos(at);
                return (point_at(f, to, 240.0), PlayerCombatCommands::default());
            }
            strike(f, ground, &mut passes, None)
        })
    });
}

#[test]
fn dive_bombing() {
    attack("06_bombing", 600.0);
}

#[test]
fn pair() {
    dogfight("07_pair", 600.0, true, 1);
}

#[test]
fn base() {
    dogfight("08_base", 900.0, true, 1);
}

#[test]
fn convoy() {
    attack("09_convoy", 900.0);
}

#[test]
fn ace() {
    dogfight("10_ace", 600.0, true, 1);
}

#[test]
fn outnumbered() {
    dogfight("11_outnumbered", 600.0, true, 1);
}

#[test]
fn escort() {
    dogfight("14_escort", 600.0, true, 1);
}

#[test]
fn radar_missiles() {
    dogfight("15_radar_missiles", 600.0, true, TRIES);
}

#[test]
fn long_range() {
    dogfight("16_long_range", 600.0, true, 1);
}

#[test]
fn vestfjord_sweep() {
    dogfight("12_vestfjord_sweep", 900.0, true, 1);
}

#[test]
fn coast_depot() {
    attack("13_coast_depot", 900.0);
}

/// Follows the fjord low down, then attacks and leaves by the other one.
#[test]
fn below_the_ridges() {
    // Along the middle of the water, render `(x, z)`.
    const FJORD: [(f64, f64); 8] = [
        (30_000.0, -27_500.0),
        (37_500.0, -21_500.0),
        (43_000.0, -16_800.0),
        (50_000.0, -14_900.0),
        (51_500.0, -10_500.0),
        (53_800.0, -3_000.0),
        (54_500.0, 1_500.0),
        (51_000.0, 6_100.0),
    ];
    let id = "18_below_the_ridges";
    tries(id, 1, |gusts| {
        let (mut next, mut passes) = (0, Passes::default());
        let mut highest_m = 0.0_f64;
        let flown = play(id, 900.0, gusts, |f, ground| {
            let s = f.world.player().state;
            let at = s.render_pos_m();
            let to = |x: f64, z: f64, up: f64| frames::render_to_ned_pos(DVec3::new(x, up, z));
            // Up the fjord it only follows the water.
            if next < FJORD.len() {
                let (x, z) = FJORD[next];
                let left = (x - at.x).hypot(z - at.z);
                if left < if next == 7 { 4_500.0 } else { 1_500.0 } {
                    next += 1;
                }
                highest_m = highest_m.max(at.y);
                return (point_at(f, to(x, z, 430.0), 230.0), Default::default());
            }
            if f.rt.latest.completed_stages >= 3 {
                let w = &f.rt.desc.waypoints[3];
                let out = to(w.render_x_m, w.render_z_m, 1_100.0);
                return (point_at(f, out, 250.0), Default::default());
            }
            let near = f.world.aircraft.iter().any(|a| {
                !a.friendly && a.is_alive() && a.state.pos_ned_m.distance(s.pos_ned_m) < 9_000.0
            });
            if near {
                return fight(f, ground, None, true);
            }
            strike(f, ground, &mut passes, Some(35f64.to_radians()))
        });
        assert!(highest_m < 700.0, "{highest_m:.0} m, over the walls");
        flown
    });
}

/// Takes off from Nordland Air Base first.
#[test]
fn from_the_sea() {
    let id = "19_from_the_sea";
    tries(id, 1, |gusts| {
        let mut up = false;
        play(id, 700.0, gusts, |f, ground| {
            let s = f.world.player().state;
            up |= s.agl_m > 350.0;
            if up {
                return fight(f, ground, None, true);
            }
            let (_, pitch, roll) = s.euler_rad();
            let rotate = s.tas_mps > 80.0;
            let inputs = ControlInputs {
                pitch: if rotate {
                    ((0.24 - pitch) * 3.0).clamp(-0.2, 0.55)
                } else {
                    0.0
                },
                roll: if s.gear.weight_on_wheels {
                    0.0
                } else {
                    (-roll * 1.5).clamp(-0.5, 0.5)
                },
                throttle: 1.0,
                gear_down: s.agl_m < 20.0,
                ..ControlInputs::default()
            };
            (inputs, PlayerCombatCommands::default())
        })
    });
}

#[test]
fn lofoten_wall() {
    dogfight("20_lofoten_wall", 600.0, true, 1);
}

/// Place and velocity of the first warship that is not going down.
fn warship(world: &CombatWorld) -> Option<(DVec3, DVec3)> {
    let grey = |s: &&Ship| s.kind == ShipKind::Warship && !s.is_sinking();
    let ship = world.ships.iter().find(grey)?;
    let pose = ship.pose(world.sim_time_s + world.wind_ahead_s);
    let deck = pose.world(DVec3::Y * 8.0);
    Some((
        frames::render_to_ned_pos(deck),
        frames::render_to_ned_vec(pose.vel_mps),
    ))
}

/// Two bombs and the gun sink the warship before it reaches the fjord.
#[test]
fn before_the_fjord() {
    attack("22_before_the_fjord", 780.0);
}

/// Comes in below the radar of a warship that shoots back, too fast for its
/// missile, drops both bombs from 140 m and leaves low.
#[test]
fn under_the_radar() {
    tries("23_under_the_radar", 1, |gusts| {
        let mut passes = Passes::default();
        play("23_under_the_radar", 720.0, gusts, |f, ground| {
            if f.world.heard_missile(PLAYER_ID).is_some() {
                return fight(f, ground, None, false);
            }
            if f.bombs == 0 && passes.flown > 1 {
                return strike(f, ground, &mut passes, None);
            }
            low_pass(f, ground, &mut passes)
        })
    });
}

/// The same ship from above, as one that does not shoot is attacked.
#[test]
fn over_the_radar() {
    let id = "23_under_the_radar";
    let mut passes = Passes::default();
    let (outcome, f) = play(id, 720.0, 0, |f, ground| {
        strike(f, ground, &mut passes, None)
    });
    assert_eq!(outcome, MissionOutcome::Lost, "{:?}", f.rt.latest);
}

/// One run at the warship over the waves.
fn low_pass(
    f: &mut Flight,
    ground: Ground<'_>,
    passes: &mut Passes,
) -> (ControlInputs, PlayerCombatCommands) {
    let s = f.world.player().state;
    let mut cmds = PlayerCombatCommands {
        master_arm: true,
        ..PlayerCombatCommands::default()
    };
    let Some((now, moves)) = warship(&f.world) else {
        return (point_at(f, s.pos_ned_m + s.vel_ned_mps, 230.0), cmds);
    };
    let flat = DVec3::new(1.0, 1.0, 0.0);
    let dist = ((now - s.pos_ned_m) * flat).length();
    let mut to = now + moves * (dist / s.tas_mps.max(150.0)).min(30.0);
    let mut height_m = 32.0;
    if passes.away {
        passes.away = dist < 7_000.0;
        let out = ((s.pos_ned_m - now) * flat).normalize_or(DVec3::X);
        to = s.pos_ned_m + DQuat::from_rotation_z(0.5) * out * 4_000.0;
    } else if dist < 2_800.0 {
        height_m = 140.0;
        let wind = |p: DVec3| f.world.known_wind(p, &ground);
        let (p, v) = (s.pos_ned_m, s.vel_ned_mps);
        let hit = predict_impact(&f.world.bomb_spec, RACK, p, v, s.att, &wind, &ground);
        if let Some(h) = hit {
            let there = now + moves * h.fall_s;
            let short = (there - h.pos_ned_m) * flat;
            let along = short.dot((v * flat).normalize_or(DVec3::X));
            to = there + (short - along * (v * flat).normalize_or(DVec3::X)) * 2.0;
            if along < 15.0 && f.bombs > 0 {
                cmds.drop_bomb = Some(RACK);
                f.bombs -= 1;
            }
        }
        if f.bombs == 0 || dist < 600.0 {
            passes.over();
        }
    }
    let mut ahead = s.pos_ned_m + ((to - s.pos_ned_m) * flat).normalize_or(DVec3::X) * 1_200.0;
    ahead.z = -height_m;
    (point_at(f, ahead, 290.0), cmds)
}

/// Ships of the maps and of the missions stay where the water is deep enough
/// for them and have room to turn.
#[test]
fn no_course_leads_over_land() {
    let maps = data().join("terrain");
    let mut lists = Vec::new();
    for dir in std::fs::read_dir(&maps).expect("maps").flatten() {
        let name = dir.file_name().to_string_lossy().into_owned();
        let plans = load_traffic(&dir.path()).expect("ships");
        lists.push((name.clone(), name, plans));
    }
    for m in discover_missions(&data()).expect("missions") {
        lists.push((m.desc.id, m.desc.theatre, m.desc.ships));
    }
    lists.retain(|(_, _, plans)| !plans.is_empty());
    assert!(lists.len() >= 2);
    for (name, map, plans) in lists {
        let terrain = Terrain::load(&maps.join(map)).expect("map");
        let sea = terrain.desc.sea_level_m.expect("a sea");
        for ship in Ship::fleet(&plans) {
            let clear_m = 4.0 * ship.kind.half_length_m();
            let route = ship.route();
            for k in 0..(route.length_m() / 40.0) as u32 {
                let (at, _) = route.at(f64::from(k) * 40.0);
                for a in 0..12 {
                    let a = f64::from(a) * std::f64::consts::FRAC_PI_6;
                    let (x, z) = (at.x + a.cos() * clear_m, at.y + a.sin() * clear_m);
                    let up_m = terrain.height_at(x, z) - sea;
                    assert!(
                        up_m < 0.5,
                        "{name}: {:?} near {at:.0}, {up_m:.1} m",
                        ship.kind
                    );
                }
            }
        }
    }
}

/// Somebody who only holds the jet where it is loses, without a shot.
#[test]
fn nordland_is_lost_if_nothing_is_done() {
    for id in [
        "18_below_the_ridges",
        "19_from_the_sea",
        "20_lofoten_wall",
        "22_before_the_fjord",
        "23_under_the_radar",
    ] {
        let (outcome, f) = play(id, 900.0, 0, |f, _| {
            let s = f.world.player().state;
            if s.gear.weight_on_wheels {
                // Stands on the runway with the engine at idle.
                let parked = ControlInputs {
                    throttle: 0.0,
                    gear_down: true,
                    brake_l: 1.0,
                    brake_r: 1.0,
                    ..ControlInputs::default()
                };
                return (parked, PlayerCombatCommands::default());
            }
            // Circles over open water.
            let start = &f.rt.desc.player_start;
            let PlayerStart::Airborne {
                render_x_m,
                render_z_m,
                ..
            } = *start
            else {
                return Default::default();
            };
            let turn = f.world.sim_time_s * 0.033;
            let at = DVec3::new(
                render_x_m - 6_000.0 + 6_000.0 * turn.cos(),
                600.0,
                render_z_m + 6_000.0 * turn.sin(),
            );
            let inputs = point_at(f, frames::render_to_ned_pos(at), 200.0);
            (inputs, PlayerCombatCommands::default())
        });
        let told = &f.rt.latest;
        eprintln!("{id}: {:.0} s, {}", f.world.sim_time_s, told.objective);
        assert_eq!(outcome, MissionOutcome::Lost, "{id}: {told:?}");
        assert!(!f.world.player().state.gear.crashed, "{id}: {told:?}");
    }
}

#[test]
fn every_mission_is_lost_with_the_aircraft() {
    let ids: Vec<String> = discover_missions(&data())
        .expect("missions")
        .into_iter()
        .map(|m| m.desc.id)
        .collect();
    for id in ids {
        let (outcome, f) = play(&id, 1.0, 0, |f, _| {
            f.world.player_mut().damage.destroyed = true;
            Default::default()
        });
        assert_eq!(outcome, MissionOutcome::Lost, "{id}");
        assert!(!f.rt.latest.message.is_empty(), "{id} says why");
    }
}

#[test]
fn nothing_starts_inside_a_hill() {
    for e in discover_missions(&data()).expect("missions") {
        let map = data().join("terrain").join(&e.desc.theatre);
        let terrain = Terrain::load(&map).expect("map");
        for t in &e.desc.ground_targets {
            let ground = terrain.height_at(t.render_x_m, t.render_z_m);
            let sea = terrain.desc.sea_level_m.unwrap_or(f64::MIN);
            assert!(ground > sea + 0.5, "{}: {t:?} stands in the sea", e.desc.id);
        }
        for a in &e.desc.enemies {
            // The first seconds of flight, and the circle it goes to.
            let hdg = a.heading_deg.to_radians();
            for t in 0..12 {
                let d = a.speed_mps * f64::from(t);
                let ground =
                    terrain.height_at(a.render_x_m + hdg.sin() * d, a.render_z_m - hdg.cos() * d);
                assert!(
                    a.altitude_m > ground + 250.0,
                    "{}: {} at {t} s, ground {ground:.0} m",
                    e.desc.id,
                    a.callsign
                );
            }
        }
    }
}
