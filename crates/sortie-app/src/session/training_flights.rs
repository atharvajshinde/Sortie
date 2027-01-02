//! Flies every lesson of every programme in its jet, with the switches worked
//! as the lesson asks. A jet that cannot do a lesson must not have it in
//! `training.ron`.

use std::path::Path;

use glam::{DQuat, DVec3};
use sortie_input::ButtonAction;
use sortie_script::{Lesson, MissionOutcome, TrainingDesc};
use sortie_sim::ai::{AiPilot, AiSituation, AiTactic, Skill};
use sortie_sim::aim;
use sortie_sim::aircraft::{AircraftState, ControlInputs};
use sortie_sim::airfield::{RunwayEnd, TaxiRoute};
use sortie_sim::circuit::Circuit;
use sortie_sim::combat::PLAYER_ID;
use sortie_sim::fbw::FbwMode;
use sortie_sim::frames;
use sortie_sim::missile::MissileTrack;
use sortie_sim::sensors::{GunTarget, solve_gun_lead};
use sortie_sim::stores::StoreKind;
use sortie_sim::systems::Switch;
use sortie_sim::taxi_driver;
use sortie_sim::wind::{Wind, WindLevel};
use sortie_terrain::Terrain;

use super::FlightSession;
use super::panel::tests::{press, route};
use super::tests::mission_in;
use crate::cockpit::Role;
use crate::cockpit::tests::{click_role, real_cockpit};
use crate::marks::Marks;
use sortie_render::hud::HudMode;

const FRAME_S: f64 = 1.0 / 60.0;
/// Longest flight, seconds. The race with the moon and the
/// check flights have twice as long.
const LIMIT_S: f64 = 750.0;
/// Flights that the pilot has for each lesson.
const TRIES: usize = 4;
/// How long the pilot waits for the enemies to shoot, seconds.
const UNSEEN_S: f64 = 180.0;
/// Between two switches, seconds.
const HAND_S: f64 = 0.4;
const FLAT: DVec3 = DVec3::new(1.0, 1.0, 0.0);

/// How the test pilot stands with a flight.
struct Pilot {
    ai: AiPilot,
    /// Flights of this lesson before: what did not work is done otherwise.
    again: usize,
    /// Seconds until the hand is free for the next switch.
    busy_s: f64,
    taxi: Option<TaxiRoute>,
    /// Stopped on the runway, ready to go.
    lined_up: bool,
    landing: Option<Circuit>,
    /// South of the field, where the way to the runway begins.
    south: bool,
    /// On the way out for the next pass at the ground.
    away: bool,
    passes: u32,
    /// Stick that the gun needs beyond what its aim asks for.
    trim: f64,
}

impl Pilot {
    fn new(s: &FlightSession, again: usize) -> Self {
        let mut ai = AiPilot::new(s.world.player().state.pos_ned_m);
        ai.skill = Skill::Ace;
        Self {
            ai,
            again,
            busy_s: 0.0,
            taxi: None,
            lined_up: false,
            landing: None,
            south: false,
            away: false,
            passes: 0,
            trim: 0.0,
        }
    }

    /// Clicks a switch once if it does not stand at `to`. True when it does.
    fn put(&mut self, s: &mut FlightSession, switch: Switch, to: u8) -> bool {
        if s.inputs.panel.at(switch) == to {
            return true;
        }
        if self.busy_s <= 0.0 {
            self.busy_s = HAND_S;
            if s.cockpit.has_switch(switch) {
                click(s, Role::Panel(switch));
            } else {
                assert!(s.cockpit.has_key(switch), "no control for {switch:?}");
                s.inputs.panel.set(switch, to);
                s.helper.touch(switch);
            }
        }
        false
    }

    /// The same for a switch that only some jets have.
    fn put_if_there(&mut self, s: &mut FlightSession, switch: Switch, to: u8) -> bool {
        let there = s.cockpit.has_switch(switch) || s.cockpit.has_key(switch);
        !there || self.put(s, switch, to)
    }

    /// Does the next step of the start, or of the list on the card.
    fn follow_the_lists(&mut self, s: &mut FlightSession) {
        if self.busy_s > 0.0 {
            return;
        }
        if let Some(role) = s.due().and_then(|t| t.role()) {
            self.busy_s = FRAME_S;
            click(s, role);
        } else if s.mission.as_ref().is_some_and(|m| m.desc.exam) {
            // Nobody does it for the pilot, who knows the list by heart.
            if let Some(role) = s.due_step().and_then(|d| d.1.role()) {
                self.busy_s = HAND_S;
                click(s, role);
            }
        } else if s.do_step() {
            self.busy_s = HAND_S;
        }
    }

    fn fly(&mut self, s: &mut FlightSession, terrain: &Terrain, id: &str) {
        self.busy_s -= FRAME_S;
        let ground = |x: f64, z: f64| terrain.height_at(x, z);
        let st = s.world.player().state;
        let stage = s.mission.as_ref().map_or(0, |m| m.latest.completed_stages);
        match (id, stage) {
            ("00_handling", _) => {
                let ahead =
                    |n: f64, e: f64, up: f64| st.pos_ned_m + DVec3::new(n, e, -up) * 5_000.0;
                match stage {
                    0 => point_at(s, ahead(0.0, 1.0, 0.0), 230.0),
                    1 => point_at(s, ahead(1.0, 0.0, 0.35), 230.0),
                    2 => point_at(s, ahead(1.0, 0.0, 0.0), 360.0),
                    3 => {
                        let by = ControlInputs {
                            roll: ((1.35 - st.euler_rad().2) * 1.5).clamp(-1.0, 1.0),
                            pitch: 0.85,
                            throttle: 1.0,
                            ..ControlInputs::default()
                        };
                        hands(s, by);
                    }
                    _ => {
                        let mut to = waypoint(s, 1);
                        to.z = -(highest_to(&st, to, &ground) + 400.0).max(2_600.0);
                        let near = ((to - st.pos_ned_m) * FLAT).clamp_length_max(5_000.0);
                        to = (st.pos_ned_m + near) * FLAT + DVec3::Z * to.z;
                        point_at(s, to, 250.0);
                    }
                }
            }
            ("01_training", 0) => {
                self.follow_the_lists(s);
                take_off(s);
            }
            ("01_training", 1) => point_at(s, waypoint(s, 0), 200.0),
            ("02_cold_start", 0) => self.follow_the_lists(s),
            ("02_cold_start", _) => self.taxi_out(s),
            ("24_power", _) => {
                (s.inputs.brake_l, s.inputs.brake_r, s.inputs.throttle) = (1.0, 1.0, 0.0);
                let all = |p: &mut Self, s: &mut FlightSession, pair: [Switch; 2], to| {
                    let engines = s.world.airframe.spec.systems.engines();
                    for switch in pair.into_iter().take(engines) {
                        p.put(s, switch, to);
                    }
                };
                match stage {
                    0 | 1 => all(self, s, [Switch::Generator, Switch::Generator2], 0),
                    2 => all(self, s, [Switch::Generator, Switch::Generator2], 1),
                    3 => all(self, s, [Switch::Fuel, Switch::Fuel2], 0),
                    _ => self.follow_the_lists(s),
                }
            }
            ("25_fuel", 0 | 1) => {
                let ahead =
                    st.pos_ned_m + DVec3::new(st.vel_ned_mps.x, st.vel_ned_mps.y, 0.0) * 20.0;
                let to = DVec3::new(ahead.x, ahead.y, -3_600.0);
                point_at(s, to, 200.0);
                if stage == 0 {
                    s.inputs.throttle = 1.0;
                }
            }
            ("26_navigation", 0) => {
                let on = st.systems.flight.holds.is_some();
                if s.world.sim_time_s < 2.0 {
                    level(s, waypoint(s, 0), 1_900.0, 200.0);
                } else {
                    (s.inputs.pitch, s.inputs.roll, s.inputs.yaw) = (0.0, 0.0, 0.0);
                    if !on && self.busy_s <= 0.0 {
                        self.busy_s = 1.0;
                        press(s, ButtonAction::Autopilot);
                    }
                }
            }
            ("26_navigation", 1) => level(s, waypoint(s, 0), 1_900.0, 200.0),
            ("26_navigation", 2) => {
                level(s, waypoint(s, 0), 1_850.0, 160.0);
                self.put(s, Switch::NavigationSource, 2);
            }
            ("26_navigation", _) => glide(s),
            ("27_radar", _) => {
                let near = enemy(s).expect("drone");
                let drone = s.world.aircraft_by_id(near).expect("drone").state;
                level(s, drone.pos_ned_m, drone.altitude_m(), 230.0);
                self.put(s, Switch::RadarMode, stage.min(2) as u8);
                if stage < 2 {
                    s.locked_target_id = Some(near);
                }
            }
            ("29_emergencies", 0) => level(s, st.pos_ned_m + st.vel_ned_mps * 30.0, 9_000.0, 210.0),
            ("29_emergencies", 1) => {
                self.follow_the_lists(s);
                let field = s.pavements[0];
                let to = before_the_runway(&field, 12_000.0, 3_000.0);
                sink(s, to, 2_900.0, 220.0, 70.0);
                s.inputs.airbrake = 1.0;
            }
            ("28_jammer", 0 | 1) => {
                cruise_on(s, &ground, true);
                let defence = &s.world.airframe.spec.systems.defence;
                if defence.jammer_warm_s.is_some() {
                    self.put_if_there(s, Switch::JammerPower, 1);
                    self.put_if_there(s, Switch::JammerMode, 2);
                }
                if stage == 1 {
                    self.put(s, Switch::DispenserMode, 4);
                }
            }
            ("05_defence" | "17_radar_defence" | "28_jammer", _) => {
                self.outlive(s, &ground, id);
            }
            ("03_gunnery" | "04_missiles" | "15_radar_missiles", _) => {
                self.fight(s, &ground, id != "03_gunnery");
            }
            ("06_bombing", _) => self.strike(s, &ground),
            ("21_moon_shadow", 0) => self.race(s),
            ("01_training" | "21_moon_shadow" | "25_fuel" | "29_emergencies", _) => {
                self.follow_the_lists(s);
                self.come_home(s, terrain);
            }
            (check, _) if check.contains("_check_") => self.check(s, terrain, check, stage),
            (meet, _) if meet.contains("_meet_") => self.meet(s, &ground, meet, stage),
            _ => panic!("nobody has learned to fly {id}"),
        }
    }

    /// A whole flight without hints.
    fn check(&mut self, s: &mut FlightSession, terrain: &Terrain, id: &str, stage: u32) {
        let ground = |x: f64, z: f64| terrain.height_at(x, z);
        let st = s.world.player().state;
        let ahead = st.pos_ned_m + st.vel_ned_mps * FLAT * 30.0;
        let high = st.altitude_m() > 4_000.0 || self.away;
        match (id, stage) {
            (_, 0) => self.follow_the_lists(s),
            (_, 1) if st.agl_m > 200.0 => sink(s, ahead, 3_000.0, 230.0, 30.0),
            (_, 1) => self.taxi_out(s),
            ("36_check_f16c", 2) => self.meet(s, &ground, "30_meet_f16c", 0),
            ("38_check_fa18c", 2) => self.meet(s, &ground, "32_meet_fa18c", 3),
            ("37_check_f15c", 2) => {
                let near = enemy(s).expect("drone");
                let drone = s.world.aircraft_by_id(near).expect("drone").state;
                level(s, drone.pos_ned_m, 4_500.0, 230.0);
                s.locked_target_id = Some(near);
            }
            ("40_check_f35a" | "43_check_tejas", 2) => self.fight(s, &ground, true),
            (_, 2) if !high => sink(s, ahead, 5_000.0, 230.0, 40.0),
            (_, 2) => {
                self.away = true;
                self.meet(s, &ground, "35_meet_xf15", 0);
            }
            _ => {
                self.follow_the_lists(s);
                if id == "37_check_f15c" {
                    self.put(s, Switch::Fuel2, 0);
                }
                self.come_home(s, terrain);
            }
        }
    }

    /// What is special about one jet.
    fn meet(
        &mut self,
        s: &mut FlightSession,
        ground: &dyn Fn(f64, f64) -> f64,
        id: &str,
        stage: u32,
    ) {
        let st = s.world.player().state;
        let ahead = st.pos_ned_m + st.vel_ned_mps * FLAT * 30.0;
        let (alt, roll) = (st.altitude_m(), st.euler_rad().2);
        let twin = usize::from(s.world.airframe.spec.systems.engines() == 2);
        let bank = |s: &mut FlightSession, to: f64, pitch: f64| {
            let by = ControlInputs {
                roll: ((to - roll) * 1.5).clamp(-1.0, 1.0),
                pitch,
                throttle: 1.0,
                ..ControlInputs::default()
            };
            hands(s, by);
        };
        match (id, stage) {
            ("30_meet_f16c" | "32_meet_fa18c", 0) => {
                // First steeply over, then pull.
                bank(s, 1.4, if roll > 1.2 { 1.0 } else { 0.0 });
            }
            ("31_meet_f15c", 0) | ("30_meet_f16c" | "32_meet_fa18c", 1) => {
                level(s, ahead, alt, 230.0);
                self.put(s, Switch::fuel(twin), 0);
            }
            ("31_meet_f15c", 1) => level(s, ahead, alt.max(5_000.0), 210.0),
            ("30_meet_f16c", 2) => {
                sink(s, ahead, 2_000.0, 200.0, 25.0);
                self.follow_the_lists(s);
            }
            ("31_meet_f15c" | "32_meet_fa18c", 2) => {
                level(s, ahead, alt, 210.0);
                self.follow_the_lists(s);
            }
            ("31_meet_f15c", _) => {
                let drone = enemy(s).and_then(|id| s.world.aircraft_by_id(id));
                let drone = drone.expect("drone").state;
                let way = (drone.pos_ned_m - st.pos_ned_m).length();
                let to = drone.pos_ned_m + drone.vel_ned_mps * (way / 300.0);
                level(s, to, drone.altitude_m() + 60.0, 190.0 + way * 0.02);
            }
            ("32_meet_fa18c", _) => {
                level(s, ahead, alt, 150.0);
                self.put(s, Switch::AirRefuel, 1);
            }
            ("33_meet_f22a", 0 | 1) => {
                let near = enemy(s).expect("drone");
                let drone = s.world.aircraft_by_id(near).expect("drone").state;
                level(s, drone.pos_ned_m, 7_000.0, 280.0);
                s.locked_target_id = Some(near);
                s.master_arm = true;
                let far = (drone.pos_ned_m - st.pos_ned_m).length();
                if stage == 1 && far < 25_000.0 && self.busy_s <= 0.0 {
                    self.busy_s = 2.0;
                    s.hud_mode = HudMode::Aim120;
                    s.pending_fire_aim120 = true;
                }
            }
            ("33_meet_f22a", _) | ("35_meet_xf15", 0) | ("42_meet_tejas", 3) => {
                let slow = st.tas_mps < 125.0;
                let by = ControlInputs {
                    roll: (-roll * 1.5).clamp(-0.5, 0.5),
                    pitch: if slow { 1.0 } else { 0.25 },
                    throttle: if slow { 0.8 } else { 0.0 },
                    ..ControlInputs::default()
                };
                hands(s, by);
            }
            ("35_meet_xf15", _) => {
                sink(s, ahead, (alt - 800.0).max(6_500.0), 900.0, 60.0);
            }
            ("34_meet_f35a" | "42_meet_tejas", 0) => self.fight(s, ground, true),
            ("34_meet_f35a", 1) => level(s, ahead, alt, 220.0),
            ("34_meet_f35a", _) => bank(s, if stage == 2 { -1.2 } else { 1.2 }, 0.1),
            ("42_meet_tejas", _) => bank(s, if stage == 1 { -1.2 } else { 1.2 }, 0.1),
            _ => panic!("nobody has met {id}"),
        }
    }

    /// From the stand to the runway and into the air.
    fn taxi_out(&mut self, s: &mut FlightSession) {
        self.follow_the_lists(s);
        let st = s.world.player().state;
        if self.lined_up {
            take_off(s);
            return;
        }
        let way = self.taxi.get_or_insert_with(|| route(s));
        let by = taxi_driver::drive(&s.world.airframe.spec, &st, way);
        (s.inputs.yaw, s.inputs.throttle) = (by.yaw, by.throttle);
        (s.inputs.brake_l, s.inputs.brake_r) = (by.brake_l, by.brake_r);
        let points = &s.mission.as_ref().expect("a mission").desc.waypoints;
        let runway = points.iter().position(|w| w.label == "RWY34").unwrap_or(0);
        let there = ((waypoint(s, runway) - st.pos_ned_m) * FLAT).length() < 40.0;
        self.lined_up = there && by.brake_l >= 1.0 && st.vel_ned_mps.length() < 0.1;
    }

    /// Round the field to its south, down the valley and onto the runway.
    fn come_home(&mut self, s: &mut FlightSession, terrain: &Terrain) {
        let field = s.pavements[0];
        let elevation_m = terrain.desc.airfields[0].elevation_m;
        let st = s.world.player().state;
        let at = st.render_pos_m();
        let (right, along) = field.runway_space(at.x, at.z);
        let missed = along > -1_500.0 && right.abs() > 60.0 || along > 1_000.0;
        if missed && !st.gear.weight_on_wheels {
            // Not on the line in time: round again.
            (self.landing, self.south) = (None, false);
        }
        if let Some(circuit) = &mut self.landing {
            let by = circuit.fly(&s.world.airframe.spec, &field, elevation_m, &st);
            hands(s, by);
            return;
        }
        self.south |= along < -8_000.0;
        self.south &= along < -5_000.0;
        // Beside the line first, so that the turn onto it has room.
        let (before_m, right_m) = if self.south {
            (9_000.0, 0.0)
        } else {
            (9_500.0, 4_000.0)
        };
        let to = before_the_runway(&field, before_m, right_m);
        let left_m = ((to - st.pos_ned_m) * FLAT).length();
        let ridge = highest_to(&st, to, &|x, z| terrain.height_at(x, z));
        let alt = (elevation_m + 500.0 + (left_m - 6_000.0).max(0.0) * 0.2).max(ridge + 450.0);
        let want = (150.0 + (left_m - 10_000.0).max(0.0) * 0.008).min(420.0);
        sink(s, to, alt, want, 60.0);
        let off = (st.euler_rad().0 - field.heading_rad).cos();
        if self.south && left_m < 2_500.0 && off > 0.3 && st.tas_mps < 190.0 {
            self.landing = Some(Circuit::landing(RunwayEnd::Near));
        }
    }

    /// Mach 1.6 until the shadow is near, then its own speed.
    fn race(&mut self, s: &mut FlightSession) {
        let st = s.world.player().state;
        let rt = s.mission.as_ref().expect("a mission");
        let shadow = rt.desc.eclipse.expect("eclipse");
        let at = st.render_pos_m();
        let (_, p) = rt.eclipse_at(s.world.sim_time_s, at).expect("shadow");
        let way = shadow.heading_deg.to_radians() - (p.right_m / 15_000.0).clamp(-0.4, 0.4);
        let want = if p.ahead_m > 10_000.0 {
            -133.0
        } else {
            -0.015 * p.ahead_m
        };
        let to = st.pos_ned_m + DVec3::new(way.cos(), way.sin(), 0.0) * 20_000.0;
        sink(s, to, 14_500.0, 0.0, 40.0);
        let faster = st.tas_mps - shadow.speed_mps;
        s.inputs.throttle = (0.8 + (want - faster) * 0.05).clamp(0.0, 1.0);
        s.inputs.airbrake = f64::from(u8::from(s.inputs.throttle <= 0.0));
    }

    /// Lets the pilot of the enemies fly for the player.
    fn fight(&mut self, s: &mut FlightSession, ground: &dyn Fn(f64, f64) -> f64, missiles: bool) {
        let ground = |x: f64, z: f64| ground(x, z);
        let lock = enemy(s);
        // The key that locks works only with a radar that sees.
        s.locked_target_id = lock;
        s.master_arm = true;
        let w = &s.world;
        let me = w.player();
        let at = me.state.pos_ned_m;
        let foe = lock.and_then(|id| w.aircraft_by_id(id));
        let threat = w.missiles.iter().find(|m| {
            m.track == MissileTrack::Aircraft(PLAYER_ID)
                && !m.is_heard_by(PLAYER_ID)
                && (m.pos_ned_m - at).length() < 4_500.0
        });
        let sit = AiSituation {
            target_pos_ned: foe.map(|e| e.state.pos_ned_m),
            target_vel_ned: foe.map(|e| e.state.vel_ned_mps),
            incoming_missile_pos_ned: threat.map(|m| m.pos_ned_m),
            radar_missile_pos_ned: w.heard_missile(PLAYER_ID),
            aim120_ready: missiles && foe.is_some_and(|e| w.good_aim120_shot(me, e, &ground)),
            seeker: w.player_seeker(lock, true, &ground),
            gun_aim_ned: foe.and_then(|e| {
                let target = GunTarget {
                    acc_ned_mps2: DVec3::ZERO,
                    ..e.gun_target()
                };
                let wind = w.known_wind(at, &ground);
                solve_gun_lead(&w.gun_spec, &me.pose(), &target, wind).map(|(aim, _)| aim)
            }),
            gun_rounds: me.gun.rounds_left,
            aim9_count: if missiles { me.aim9_count } else { 0 },
            flares: me.flares_left,
        };
        let st = me.state;
        let order = self.ai.step(&st, &sit, &ground, FRAME_S);
        hands(s, order.controls);
        // The enemies' pilot knows only the stick of an F-16C. In another jet
        // the nose would trail the aim for ever, so what is missing adds up.
        let off = sit
            .gun_aim_ned
            .map(|aim| st.att.conjugate() * (aim - at).normalize_or_zero());
        let off = off.filter(|o| order.tactic == AiTactic::Attack && o.x > 0.9);
        let most_g = s.world.airframe.spec.fbw.max_g_pos;
        self.trim = off.map_or(0.0, |o| (self.trim - o.z * 2.0 * FRAME_S).clamp(-0.3, 0.6));
        if off.is_some() {
            let pull = s.inputs.pitch * 8.0 / (most_g - 1.0) + self.trim;
            s.inputs.pitch = pull.clamp(-0.3, 1.0);
        }
        let fire = order.weapons;
        s.hud_mode = match () {
            () if fire.fire_aim120 => HudMode::Aim120,
            () if fire.fire_missile => HudMode::Aim9,
            () => HudMode::Gun,
        };
        // A small drum is for close shots.
        let near_m = [1_000.0, 700.0, 550.0, 400.0][self.again];
        let range_m = sit.target_pos_ned.map_or(0.0, |p| p.distance(at));
        s.pending_fire_gun = fire.fire_gun && range_m < near_m;
        s.pending_fire_missile = fire.fire_missile;
        s.pending_fire_aim120 = fire.fire_aim120;
        s.pending_deploy_flare = fire.deploy_flare;
    }

    /// Evades with flares, chaff and turns, and never shoots back.
    fn outlive(&mut self, s: &mut FlightSession, ground: &dyn Fn(f64, f64) -> f64, id: &str) {
        let (automatic, radar) = (id == "28_jammer", id != "05_defence");
        // More chaff at a time than last time.
        self.put_if_there(s, Switch::DispenserProgram, self.again.min(2) as u8);
        // Whom nobody finds goes and gets them, which the lesson allows.
        let unseen = s.world.sim_time_s > UNSEEN_S && s.world.missiles.is_empty();
        self.fight(s, ground, unseen);
        if unseen {
            return;
        }
        s.pending_fire_gun = false;
        let heard = s.world.heard_missile(PLAYER_ID).is_some();
        let seen = s.world.missiles.iter().any(|m| m.radar.is_none());
        if !s.pending_deploy_flare && !heard && !seen {
            cruise_on(s, ground, radar);
        }
        s.pending_deploy_flare &= !automatic;
        // Across the path of a radar missile sooner than last time.
        let st = s.world.player().state;
        let theirs = s
            .world
            .missiles
            .iter()
            .filter(|m| m.radar.is_some() && m.track == MissileTrack::Aircraft(PLAYER_ID));
        let away = |p: DVec3| p.distance(st.pos_ned_m);
        let near = theirs.map(|m| m.pos_ned_m);
        let near = near.min_by(|a, b| away(*a).total_cmp(&away(*b)));
        if let Some(from) = near.filter(|p| self.again > 0 && away(*p) < 20_000.0) {
            let to = (from - st.pos_ned_m).normalize_or(DVec3::X);
            let across = to.cross(DVec3::Z).normalize_or(DVec3::Y);
            let across = across * across.dot(st.vel_ned_mps).signum();
            let mut aim = st.pos_ned_m + across * 5_000.0;
            aim.z = -(highest_to(&st, aim, ground) + 700.0).max(st.altitude_m() - 500.0);
            point_at(s, aim, 240.0);
            let crosses = to.dot(st.vel_ned_mps).abs() < 90.0;
            s.pending_deploy_flare =
                !automatic && crosses && away(from) < 14_000.0 && self.busy_s <= 0.0;
            if s.pending_deploy_flare {
                self.busy_s = 1.0;
            }
        }
    }

    /// Shallow dives with bombs, then with the gun.
    fn strike(&mut self, s: &mut FlightSession, ground: &dyn Fn(f64, f64) -> f64) {
        let ground = |x: f64, z: f64| ground(x, z);
        s.master_arm = true;
        s.pending_fire_gun = false;
        let st = s.world.player().state;
        let left = s.world.ground_targets.iter().find(|t| !t.destroyed());
        let Some(target) = left.map(|t| t.pos_ned_m) else {
            return point_at(s, st.pos_ned_m + st.vel_ned_mps, 230.0);
        };
        let dist = ((target - st.pos_ned_m) * FLAT).length();
        // Who cannot hit with bombs takes the gun.
        let bombs = s.stores().count(StoreKind::Mk82) > 0 && self.passes < 8;
        s.hud_mode = if bombs { HudMode::Bomb } else { HudMode::Gun };
        if self.away {
            self.away = dist <= 5_500.0;
            if st.agl_m < 900.0 {
                let ahead = (st.vel_ned_mps * FLAT).normalize_or(DVec3::X);
                let up = st.pos_ned_m + (ahead - DVec3::Z * 0.35) * 4_000.0;
                return point_at(s, up, 260.0);
            }
            let out = ((st.pos_ned_m - target) * FLAT).normalize_or(DVec3::X);
            let out = DQuat::from_rotation_z(0.6 * f64::from(self.passes % 3)) * out;
            let mut p = st.pos_ned_m + out * 4_000.0;
            p.z = target.z - 1_500.0;
            return point_at(s, p, 240.0);
        }
        let floor_m = if bombs { 300.0 } else { 150.0 };
        let mut over = st.agl_m < floor_m || (dist < 550.0 && !bombs);
        if bombs {
            let mut aim = target;
            if dist > 3_200.0 {
                aim.z = target.z - 1_500.0;
            } else if let Some(hit) = s.bomb_impact(&st, &ground) {
                let short = (target - hit) * FLAT;
                aim += short.clamp_length_max(900.0) * 1.6;
                let along = (st.vel_ned_mps * FLAT).normalize_or(DVec3::X);
                if short.dot(along) <= 0.0 {
                    s.pending_drop_bomb = short.reject_from(along).length() < 15.0;
                    over = true;
                } else if st.agl_m < 520.0 {
                    over = true;
                }
            }
            point_at(s, aim, 220.0);
        } else {
            let still = GunTarget {
                pos_ned_m: target - DVec3::Z,
                vel_ned_mps: DVec3::ZERO,
                acc_ned_mps2: DVec3::ZERO,
            };
            let w = &s.world;
            let wind = w.known_wind(st.pos_ned_m, &ground);
            let lead = solve_gun_lead(&w.gun_spec, &w.player().pose(), &still, wind);
            let aim = lead.map_or(target, |(a, _)| a);
            let nose = st.att * DVec3::X;
            let to = (aim - st.pos_ned_m).normalize_or(nose);
            s.pending_fire_gun = lead.is_some() && dist < 1_400.0 && nose.angle_between(to) < 0.008;
            let past = to + (to - nose).clamp_length_max(0.05) * 2.0;
            point_at(s, st.pos_ned_m + past * 1_000.0, 190.0);
        }
        if over {
            self.passes += 1;
            self.away = true;
        }
    }
}

/// Clicks a control as a player would.
fn click(s: &mut FlightSession, role: Role) {
    let mut places = s.places();
    click_role(&mut s.cockpit, role, &mut places);
    s.put(&places);
    s.cockpit.let_go();
    if let Role::Panel(switch) = role {
        s.helper.touch(switch);
    }
}

/// Stick, throttle and wheels as `by` says; the switches stay.
fn hands(s: &mut FlightSession, by: ControlInputs) {
    s.inputs = ControlInputs {
        panel: s.inputs.panel,
        rules: s.inputs.rules,
        ..by
    };
}

/// Towards the next enemy if so wanted, or straight on, not far above the mountains: a
/// missile that has to come down there arrives with less in hand.
fn cruise_on(s: &mut FlightSession, ground: &dyn Fn(f64, f64) -> f64, to_them: bool) {
    let st = s.world.player().state;
    let foe = enemy(s).filter(|_| to_them);
    let foe = foe.and_then(|id| s.world.aircraft_by_id(id));
    let to = foe.map_or(st.vel_ned_mps, |e| e.state.pos_ned_m - st.pos_ned_m);
    let mut to = st.pos_ned_m + (to * FLAT).normalize_or(DVec3::X) * 5_000.0;
    to.z = -(highest_to(&st, to, ground) + 1_200.0).max(3_000.0);
    point_at(s, to, 230.0);
}

/// The highest ground on the way to a place, and where the jet goes now.
fn highest_to(st: &AircraftState, to: DVec3, ground: &dyn Fn(f64, f64) -> f64) -> f64 {
    let way = (to - st.pos_ned_m) * FLAT;
    let step = way.clamp_length_max(12_000.0) / 12.0;
    let height = |p: DVec3| ground(p.y, -p.x);
    let there = |i: f64| height(st.pos_ned_m + step * i);
    let ahead = |i: f64| height(st.pos_ned_m + st.vel_ned_mps * i);
    let all = (0..=12).map(f64::from).map(|i| there(i).max(ahead(i)));
    all.fold(0.0, f64::max)
}

/// The nearest enemy that flies.
fn enemy(s: &FlightSession) -> Option<u32> {
    let at = s.world.player().state.pos_ned_m;
    let foes = s.world.aircraft.iter();
    foes.filter(|a| !a.friendly && a.is_alive())
        .min_by(|a, b| {
            let d = |p: DVec3| (p - at).length_squared();
            d(a.state.pos_ned_m).total_cmp(&d(b.state.pos_ned_m))
        })
        .map(|a| a.id)
}

/// A waypoint of the mission, NED metres.
fn waypoint(s: &FlightSession, i: usize) -> DVec3 {
    let w = &s.mission.as_ref().expect("a mission").desc.waypoints[i];
    frames::render_to_ned_pos(DVec3::new(w.render_x_m, w.altitude_m, w.render_z_m))
}

/// A place before runway 34 and to the right of its line, NED metres.
fn before_the_runway(field: &sortie_sim::gear::Pavement, before_m: f64, right_m: f64) -> DVec3 {
    let (sin, cos) = field.heading_rad.sin_cos();
    let [x, z] = field.centre_m;
    let east = x - sin * before_m + cos * right_m;
    let south = z + cos * before_m + sin * right_m;
    DVec3::new(-south, east, 0.0)
}

/// Brings the nose to `aim`, at about `mps`.
fn point_at(s: &mut FlightSession, aim: DVec3, mps: f64) {
    let st = s.world.player().state;
    let fbw = &s.world.airframe.spec.fbw;
    let steer = aim::steer(&st, fbw, FbwMode::Normal, aim - st.pos_ned_m);
    let by = ControlInputs {
        pitch: steer.pitch,
        roll: steer.roll,
        yaw: steer.yaw,
        throttle: (0.6 + (mps - st.tas_mps) * 0.02).clamp(0.0, 1.0),
        airbrake: f64::from(u8::from(st.tas_mps > mps + 25.0)),
        ..ControlInputs::default()
    };
    hands(s, by);
}

/// Towards a place, wings nearly level, climbing or sinking slowly.
fn level(s: &mut FlightSession, to: DVec3, alt_m: f64, mps: f64) {
    sink(s, to, alt_m, mps, 12.0);
}

/// The same with this rate at most, m/s.
fn sink(s: &mut FlightSession, to: DVec3, alt_m: f64, mps: f64, rate_mps: f64) {
    let st = s.world.player().state;
    let (heading, _, roll) = st.euler_rad();
    let way = to - st.pos_ned_m;
    let turn = way.y.atan2(way.x) - heading;
    let turn = turn.sin().atan2(turn.cos());
    let climb = ((alt_m - st.altitude_m()) * 0.2).clamp(-rate_mps, rate_mps.min(40.0));
    let hold = 0.2 * (1.0 / roll.cos().max(0.4) - 1.0);
    let by = ControlInputs {
        pitch: ((climb - st.climb_rate_mps()) * 0.04 + hold - st.omega_body_rad_s.y * 0.3)
            .clamp(-0.35, 0.65),
        roll: (((turn * 1.8).clamp(-1.0, 1.0) - roll) * 1.5 - st.omega_body_rad_s.x * 0.4)
            .clamp(-0.7, 0.7),
        throttle: (0.55 + (mps - st.tas_mps) * 0.03).clamp(0.0, 1.0),
        airbrake: f64::from(u8::from(st.tas_mps > mps + 15.0)),
        ..ControlInputs::default()
    };
    hands(s, by);
}

/// Down the needles of the landing system.
fn glide(s: &mut FlightSession) {
    let field = s.pavements[0];
    let at = s.world.player().state.render_pos_m();
    let (_, along) = field.runway_space(at.x, at.z);
    let to_go = -along;
    let to = before_the_runway(&field, to_go - 3_000.0, 0.0);
    let threshold = field.half_length_m;
    let alt = 1_124.0 + (to_go - threshold + 300.0).max(0.0) * 3_f64.to_radians().tan();
    level(s, to, alt.min(1_850.0), 130.0);
}

/// Full throttle, and up at the speed of the jet.
fn take_off(s: &mut FlightSession) {
    let field = s.pavements[0];
    let st = s.world.player().state;
    let mut circuit = Circuit::new(RunwayEnd::Near);
    let elevation_m = st.altitude_m() - st.agl_m;
    let by = circuit.fly(&s.world.airframe.spec, &field, elevation_m, &st);
    hands(s, by);
}

/// A lesson that is about to begin. `again` counts the flights before: each
/// begins a little differently.
fn begin(jet: &str, lesson: &Lesson, again: usize) -> (Terrain, FlightSession) {
    let (terrain, mut s) = mission_in(jet, &lesson.mission);
    if !s.world.player().state.gear.weight_on_wheels {
        let turn = DQuat::from_rotation_z([0.0_f64, 3.0, -3.0, 6.0][again].to_radians());
        let st = &mut s.world.player_mut().state;
        (st.att, st.vel_ned_mps) = (turn * st.att, turn * st.vel_ned_mps);
    }
    s.cockpit = real_cockpit(jet, &s.places());
    (s.handling, s.own) = (lesson.handling, lesson.own);
    (terrain, s)
}

/// Its film gives the same marks, at another frame rate too.
fn film_agrees(jet: &str, lesson: &Lesson, again: usize, flown: &mut FlightSession) {
    let (terrain, mut s) = begin(jet, lesson, again);
    s.show_film(flown.take_film().expect("a film"));
    while s.projector.as_ref().is_some_and(|p| !p.is_over()) {
        s.step_sim(&terrain, 1.0 / 37.0, None);
    }
    assert_eq!(s.mission_outcome(), MissionOutcome::Won);
    assert_eq!(s.examiner.flown, flown.examiner.flown, "{jet} {lesson:?}");
}

/// Flies one lesson to its end. Says how it went if it was not won.
fn attempt(jet: &str, lesson: &Lesson, again: usize) -> Result<Marks, String> {
    attempt_with(jet, lesson, again, true)
}

/// The same, with or without the film that a mission has.
fn attempt_with(jet: &str, lesson: &Lesson, again: usize, film: bool) -> Result<Marks, String> {
    let (id, handling) = (lesson.mission.as_str(), lesson.handling);
    let (terrain, mut s) = begin(jet, lesson, again);
    s.wants_film = film;
    let mut filmed_s = 0.0;
    // What the game uses unless the player changes it.
    s.world.wind = Wind::new(WindLevel::Light, again as u64);
    let mut pilot = Pilot::new(&s, again);
    let mut seconds = 0.0;
    let races = id == "21_moon_shadow" || id.contains("_check_");
    while seconds < if races { 2.0 * LIMIT_S } else { LIMIT_S } {
        pilot.fly(&mut s, &terrain, id);
        s.step_sim(&terrain, FRAME_S, None);
        seconds += FRAME_S;
        filmed_s += if s.is_filmed() { FRAME_S } else { 0.0 };
        match s.mission_outcome() {
            MissionOutcome::Active => {}
            MissionOutcome::Won => {
                if id == "21_moon_shadow" {
                    let once = if film { 30.0..34.0 } else { 0.0..0.01 };
                    assert!(once.contains(&filmed_s), "{filmed_s} s of film");
                }
                eprintln!("{jet} {id} {handling:?}: {:?}", s.examiner.flown);
                let marks = Marks::of(&s.examiner.flown, lesson.par_s);
                if id == "01_training" || id == "29_emergencies" {
                    film_agrees(jet, lesson, again, &mut s);
                }
                return Ok(marks);
            }
            MissionOutcome::Lost => break,
        }
    }
    let st = &s.world.player().state;
    let latest = &s.mission.as_ref().expect("a mission").latest;
    Err(format!(
        "{jet} {id} {handling:?}: {:?} after {seconds:.0} s, stage {}, {} / {}, at {:.0?}, {:.0} m/s, \
         fuel {:.0} kg, faults {:?}, step {:?}, due {:?}",
        s.mission_outcome(),
        latest.completed_stages,
        latest.objective,
        latest.message,
        st.render_pos_m(),
        st.tas_mps,
        st.fuel_kg,
        s.faults(),
        s.due_step().map(|d| d.1.title),
        s.due(),
    ))
}

fn programme_is_won(jet: &str) {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let missions = sortie_script::discover_missions(&data).expect("missions");
    let training = TrainingDesc::load(&data, &missions).expect("training");
    // `LESSON=06_bombing` flies one alone.
    let only = std::env::var("LESSON").ok();
    let mut failed = Vec::new();
    for lesson in training.of(jet).expect("a programme").lessons() {
        let id = lesson.mission.as_str();
        if only.as_ref().is_some_and(|o| !id.contains(o.as_str())) {
            continue;
        }
        let won = (0..TRIES).find_map(|again| {
            let flown = attempt(jet, lesson, again);
            flown.inspect_err(|why| eprintln!("again: {why}")).ok()
        });
        match won {
            Some(m) => eprintln!(
                "{jet} {id} {:?}: {} of 100, {:?}",
                lesson.handling,
                m.total(),
                m.advice()
            ),
            None => failed.push(format!("{id} {:?}", lesson.handling)),
        }
    }
    assert!(failed.is_empty(), "{jet}: {failed:?}");
}

#[test]
fn the_race_with_the_moon_is_won_with_and_without_its_film() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let missions = sortie_script::discover_missions(&data).expect("missions");
    let training = TrainingDesc::load(&data, &missions).expect("training");
    let race = |l: &&Lesson| l.mission == "21_moon_shadow";
    let lesson = training
        .of("xf15")
        .expect("a programme")
        .lessons()
        .find(race);
    let lesson = lesson.expect("the race");
    for film in [true, false] {
        attempt_with("xf15", lesson, 0, film).expect("won at the first attempt");
    }
}

#[test]
fn every_lesson_of_the_f16c_is_won() {
    programme_is_won("f16c");
}

#[test]
fn every_lesson_of_the_f15c_is_won() {
    programme_is_won("f15c");
}

#[test]
fn every_lesson_of_the_fa18c_is_won() {
    programme_is_won("fa18c");
}

#[test]
fn every_lesson_of_the_f22a_is_won() {
    programme_is_won("f22a");
}

#[test]
fn every_lesson_of_the_f35a_is_won() {
    programme_is_won("f35a");
}

#[test]
fn every_lesson_of_the_tejas_is_won() {
    programme_is_won("tejas");
}

#[test]
fn every_lesson_of_the_xf15_is_won() {
    programme_is_won("xf15");
}
