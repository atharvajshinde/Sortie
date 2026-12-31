//! Flights set up to show something: combat, ships, bombs, taxiing and ways to
//! crash.

use glam::DVec3;
use sortie_core::ships::{Ship, ShipKind};
use sortie_render::hud::HudMode;
use sortie_sim::ai::{AiPilot, AiSituation};
use sortie_sim::aircraft::{AircraftState, START_FUEL_FRACTION};
use sortie_sim::frames;
use sortie_sim::missile::SeekerStatus;
use sortie_sim::sensors::{GunTarget, solve_gun_lead};
use sortie_terrain::Terrain;
use sortie_terrain::landuse::LandUse;

use super::FlightSession;
use crate::range::cover_at;

/// A way to end a flight that can be watched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrashDemo {
    /// Lands on the runway without wheels.
    Belly,
    /// Hits the ground, seen from outside.
    Wreck,
    /// Comes down in the nearest lake.
    Water,
    /// Dives too low to pull out.
    Dive,
    /// Leaves a jet that flies well.
    Eject,
    /// The same, watched from outside from the first moment.
    Chute,
    /// The same over the nearest lake.
    Splash,
    /// Hits the ground among four others, and a fifth pilot gets out.
    Wrecks,
}

impl CrashDemo {
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "belly" => Self::Belly,
            "wreck" => Self::Wreck,
            "water" => Self::Water,
            "dive" => Self::Dive,
            "eject" => Self::Eject,
            "chute" => Self::Chute,
            "splash" => Self::Splash,
            "wrecks" => Self::Wrecks,
            _ => return None,
        })
    }

    /// It comes down gently.
    fn lands(self) -> bool {
        matches!(self, Self::Belly | Self::Water)
    }
}

impl FlightSession {
    /// Configures a close-range dogfight showcase with a bandit directly ahead for visual verification.
    /// The bandit spawns with 0 flares so the player's real AIM-9 achieves a genuine proximity-fuze kill.
    pub fn setup_combat_demo(&mut self) {
        self.film = None;
        let p = self.world.player().state;
        let fwd_ned = (p.att * DVec3::X).normalize();
        let right_ned = (p.att * DVec3::Y).normalize();
        let bandit_pos =
            p.pos_ned_m + fwd_ned * 620.0 + right_ned * 20.0 + DVec3::new(0.0, 0.0, -15.0);
        let bandit_state = AircraftState::airborne(
            &self.world.airframe.spec,
            bandit_pos,
            302f64.to_radians(),
            215.0,
            START_FUEL_FRACTION,
            1.0,
        );
        let id = self
            .world
            .spawn_ai("BANDIT 1", false, bandit_state, p.pos_ned_m);
        if let Some(b) = self.world.aircraft.get_mut(1) {
            b.flares_left = 0;
        }
        self.locked_target_id = Some(id);
        self.hud_mode = HudMode::Gun;
        self.master_arm = true;
    }

    /// An enemy without missiles crosses ahead and turns in; the computer flies
    /// the player's jet too.
    pub fn setup_dogfight_demo(&mut self) {
        self.film = None;
        let p = self.world.player().state;
        let (fwd, right) = (p.att * DVec3::X, p.att * DVec3::Y);
        let heading = fwd.y.atan2(fwd.x);
        let bandit = AircraftState::airborne(
            &self.world.airframe.spec,
            p.pos_ned_m + fwd * 2200.0 + right * 700.0 + DVec3::new(0.0, 0.0, -150.0),
            heading + 200f64.to_radians(),
            230.0,
            START_FUEL_FRACTION,
            1.0,
        );
        let id = self.world.spawn_ai("BANDIT 1", false, bandit, p.pos_ned_m);
        if let Some(b) = self.world.aircraft.iter_mut().find(|a| a.id == id) {
            b.aim9_count = 0;
        }
        self.locked_target_id = Some(id);
        self.demo_pilot = Some(AiPilot::new(p.pos_ned_m));
        self.hud_mode = HudMode::Gun;
    }

    /// What the bomb demo aims at: the range, or a ship as it will be when
    /// the bombs come down.
    fn demo_mark(&self) -> Option<DVec3> {
        let Some(i) = self.ship_demo else {
            return self.range.center_m;
        };
        let ship = self.world.ships.get(i)?;
        let own = &self.world.player().state;
        let at = ship.pose(self.clock_s()).pos_m;
        // Before the dive is set up, the jet may be anywhere: the dive takes 15 s.
        let fall_s = (own.render_pos_m().distance(at) / own.tas_mps.max(150.0)).min(15.0);
        Some(ship.pose(self.clock_s() + fall_s).pos_m)
    }

    /// Puts the jet in a dive at the nearest ship of this kind, for
    /// `--ship-demo`.
    pub fn setup_ship_demo(&mut self, kind: ShipKind) {
        let here = self.world.player().state.render_pos_m();
        let away = |s: &Ship| s.pose(self.clock_s()).pos_m.distance(here);
        let ships = self.world.ships.iter().enumerate();
        self.ship_demo = ships
            .filter(|(_, s)| s.kind == kind)
            .min_by(|a, b| away(a.1).total_cmp(&away(b.1)))
            .map(|(i, _)| i);
        if self.ship_demo.is_some() {
            self.setup_bomb_demo();
        }
    }

    /// Puts the jet in a dive at the bombing range, for `--bomb-demo`.
    pub fn setup_bomb_demo(&mut self) {
        self.film = None;
        let Some(center) = self.demo_mark() else {
            return;
        };
        let target = frames::render_to_ned_pos(center);
        let p = &mut self.world.player_mut().state;
        let speed = 230.0;
        let dive = 25f64.to_radians();
        let heading = 340f64.to_radians();
        let away = DVec3::new(heading.cos(), heading.sin(), 0.0) * -2_900.0;
        p.pos_ned_m = target + away - DVec3::Z * 1_700.0;
        p.att = frames::quat_from_euler_ned(heading, -dive, 0.0);
        p.vel_ned_mps = p.att * DVec3::X * speed;
        self.hud_mode = HudMode::Bomb;
        self.bomb_demo = Some(0);
        self.snap_camera();
    }

    /// Has the computer taxi the jet to the runway from `start_m` along the
    /// route, for `--taxi-demo`, or `flies` on round the field and back.
    pub fn setup_taxi_demo(&mut self, terrain: &Terrain, start_m: f64, flies: bool) {
        self.film = None;
        let Some(af) = terrain.desc.airfields.first() else {
            return;
        };
        let spec = &self.world.airframe.spec;
        let jet = self
            .ramp
            .start_demo(spec, af.elevation_m, start_m, START_FUEL_FRACTION);
        if let Some(jet) = jet {
            self.world.player_mut().state = jet;
            if flies {
                self.ramp.fly_round();
            }
            self.snap_camera();
        }
    }

    /// Drops both bombs of the demo as the aiming mark reaches the centre.
    pub(super) fn fly_bomb_demo(&mut self, ground: &impl Fn(f64, f64) -> f64) {
        let (Some(dropped), Some(center)) = (self.bomb_demo, self.demo_mark()) else {
            return;
        };
        self.inputs.throttle = 0.6;
        // Hold the dive until the last bomb is gone, then climb away.
        self.inputs.pitch = if dropped < 2 { -0.02 } else { 0.55 };
        let target = frames::render_to_ned_pos(center);
        let st = &self.world.player().state;
        if let Some(hit) = self.bomb_impact(st, ground) {
            let ahead = (target - hit)
                .dot(st.vel_ned_mps.normalize_or(DVec3::X) * DVec3::new(1.0, 1.0, 0.0));
            // The second falls a little farther on.
            if dropped < 2 && ahead < -35.0 * f64::from(dropped) {
                self.pending_drop_bomb = true;
                self.bomb_demo = Some(dropped + 1);
            }
        }
    }

    /// Shows one way to end a flight, for pictures and films.
    pub fn setup_crash_demo(&mut self, demo: CrashDemo, terrain: &Terrain) {
        self.crash_demo = Some((demo, 0.0));
        let runway = terrain.desc.airfields.first();
        let center = runway.map_or(DVec3::ZERO, |a| {
            DVec3::new(a.center_x_m, a.elevation_m, a.center_z_m)
        });
        let along = runway.map_or(0.0, |a| a.heading_deg.to_radians());
        let way = |heading: f64| DVec3::new(heading.sin(), 0.0, -heading.cos());
        let ground = |p: DVec3| terrain.height_at(p.x, p.z);
        // The water nearest to the runway with room to come down and to slide.
        let lake = || {
            let water = |p: DVec3| cover_at(terrain, p.x, p.z) == Some(LandUse::Water);
            let grid = (-220..=220).flat_map(|x| (-220..=220).map(move |z| (x, z)));
            grid.map(|(x, z)| center + DVec3::new(f64::from(x), 0.0, f64::from(z)) * 100.0)
                .filter(|p| (0..8).all(|k| water(*p + way(0.0) * f64::from(k) * 50.0)))
                .min_by(|a, b| a.distance(center).total_cmp(&b.distance(center)))
        };
        // Place, heading, height above the ground, speed, pitch and bank in
        // degrees.
        let (at, heading, high_m, mps, pitch, bank): (DVec3, f64, f64, f64, f64, f64) = match demo {
            CrashDemo::Belly => (center - way(along) * 1_100.0, along, 2.4, 78.0, 8.0, 0.0),
            CrashDemo::Wreck | CrashDemo::Wrecks => {
                (center + DVec3::X * 500.0, 0.0, 60.0, 130.0, -18.0, 35.0)
            }
            CrashDemo::Water => (lake().unwrap_or(center), 0.0, 2.6, 74.0, 8.0, 0.0),
            CrashDemo::Dive => (
                center + DVec3::new(2_600.0, 0.0, 900.0),
                0.0,
                1_150.0,
                215.0,
                -62.0,
                24.0,
            ),
            CrashDemo::Eject => (center + DVec3::X * 1_500.0, 0.0, 420.0, 190.0, 0.0, 0.0),
            // Low enough to see the landing too.
            CrashDemo::Chute => (center + DVec3::X * 1_500.0, 0.0, 70.0, 190.0, 0.0, 0.0),
            CrashDemo::Splash => (
                lake().unwrap_or(center) - way(0.0) * 350.0,
                0.0,
                70.0,
                190.0,
                0.0,
                0.0,
            ),
        };
        let st = &mut self.world.player_mut().state;
        let height_m = ground(at) + high_m;
        st.att = frames::quat_from_euler_ned(heading, pitch.to_radians(), bank.to_radians());
        let slope = if demo.lands() {
            -0.8 / mps
        } else {
            pitch.to_radians().sin()
        };
        let level = (1.0 - slope * slope).sqrt();
        st.vel_ned_mps = DVec3::new(level * heading.cos(), level * heading.sin(), -slope) * mps;
        st.pos_ned_m = frames::render_to_ned_pos(DVec3::new(at.x, height_m, at.z));
        st.omega_body_rad_s = DVec3::ZERO;
        self.inputs.gear_down = false;
        st.gear.deploy = 0.0;
        self.inputs.throttle = if demo.lands() { 0.0 } else { 0.6 };
        self.ending.on = !matches!(demo, CrashDemo::Wreck | CrashDemo::Wrecks);
        if demo == CrashDemo::Wrecks {
            self.drop_others();
        }
        self.film = None;
        self.snap_camera();
    }

    /// Lets four more jets, already lost, come down around the player's, and
    /// one high enough for its pilot to leave it.
    fn drop_others(&mut self) {
        let mine = self.world.player().state;
        // North, east and below the player, pitch and bank in degrees, speed.
        let others = [
            (40.0, -34.0, 20.0, -9.0, 80.0, 95.0),
            (-30.0, 36.0, 20.0, -26.0, -30.0, 120.0),
            (75.0, 26.0, 20.0, -6.0, 4.0, 100.0),
            (-65.0, -30.0, 20.0, -14.0, 170.0, 110.0),
            (120.0, 60.0, -110.0, 3.0, 5.0, 90.0),
        ];
        for (north, east, down, pitch, bank, mps) in others {
            let mut st = mine;
            st.pos_ned_m += DVec3::new(north, east, down);
            st.att =
                frames::quat_from_euler_ned(0.0, f64::to_radians(pitch), f64::to_radians(bank));
            st.vel_ned_mps =
                frames::quat_from_euler_ned(0.0, f64::to_radians(pitch), 0.0) * DVec3::X * mps;
            let id = self.world.spawn_ai("BANDIT", false, st, st.pos_ned_m);
            if let Some(ac) = self.world.aircraft.iter_mut().find(|a| a.id == id) {
                ac.damage.destroyed = true;
            }
        }
    }

    /// The crash demo runs, for pictures without writing on them.
    pub fn shows_crash(&self) -> bool {
        self.crash_demo.is_some()
    }

    /// Hands of the crash demo's pilot.
    pub(super) fn fly_crash_demo(&mut self, dt_s: f64) {
        let Some((demo, flown_s)) = &mut self.crash_demo else {
            return;
        };
        *flown_s += dt_s;
        self.inputs.pitch = match demo {
            CrashDemo::Belly | CrashDemo::Water => 0.05,
            CrashDemo::Dive if self.ending.is_falling() => 1.0,
            _ => 0.0,
        };
        if matches!(
            demo,
            CrashDemo::Eject | CrashDemo::Chute | CrashDemo::Splash
        ) && *flown_s > 1.0
        {
            self.inputs.eject = true;
        }
    }

    /// Stick, throttle and flares of the demo's pilot for this frame.
    pub(super) fn fly_demo(&mut self, ground: &impl Fn(f64, f64) -> f64, dt_s: f64) {
        let Some(pilot) = &mut self.demo_pilot else {
            return;
        };
        let me = self.world.player();
        let enemy = self
            .world
            .aircraft
            .iter()
            .find(|a| !a.friendly && a.is_alive());
        let sit = AiSituation {
            target_pos_ned: enemy.map(|a| a.state.pos_ned_m),
            target_vel_ned: enemy.map(|a| a.state.vel_ned_mps),
            incoming_missile_pos_ned: None,
            radar_missile_pos_ned: None,
            aim120_ready: false,
            seeker: SeekerStatus::default(),
            gun_aim_ned: enemy.and_then(|a| {
                let target = GunTarget {
                    acc_ned_mps2: DVec3::ZERO,
                    ..a.gun_target()
                };
                solve_gun_lead(
                    &self.world.gun_spec,
                    &me.pose(),
                    &target,
                    self.world.known_wind(me.state.pos_ned_m, ground),
                )
                .map(|(aim, _)| aim)
            }),
            gun_rounds: me.gun.rounds_left,
            aim9_count: 0,
            flares: 0,
        };
        let order = pilot.step(&me.state, &sit, ground, dt_s);
        self.inputs = order.controls;
        self.master_arm = true;
        self.pending_fire_gun = order.weapons.fire_gun;
    }

    /// Drives live weapon inputs during `--combat-demo` (real gun burst, real AIM-9 launch & kill, flares).
    pub fn drive_combat_demo_frame(&mut self, frame: u64) {
        self.inputs.throttle = 0.92;
        self.pending_fire_gun = (2..=55).contains(&frame);
        if frame == 4 {
            self.pending_fire_missile = true;
        }
        if frame == 10 || frame == 18 {
            self.pending_deploy_flare = true;
        }
        if frame == 24 {
            self.hud_mode = HudMode::Aim9;
        }
    }
}
