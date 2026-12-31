//! Pilot spawning, runway protection, ground service, and command application.

use std::sync::Arc;

use glam::DVec3;
use sortie_sim::aircraft::{AircraftState, ControlInputs, START_FUEL_FRACTION};
use sortie_sim::combat::PlayerCombatCommands;
use sortie_sim::frames;
use sortie_sim::remote::{Remote, RemotePilot};
use sortie_sim::stores::StoreKind;

use crate::airfield::{FirstMoments, Service, Work};
use crate::cockpit::{Seat, with_panel};
use crate::command::{Command, hold_still, life_of};
use crate::protocol::{MAX_PLAYERS, Mode, ServerMessage, Side, SpawnPlace, Start};
use crate::transport::Transport;

use super::{OVERHEAD_M, PLACE_WAIT_S, Pilot, REPEAT_TICKS, SPAWN_AGL_M, SPAWN_MPS, Server};

impl<T: Transport> Server<T> {
    pub(super) fn add_pilot(
        &mut self,
        player: u8,
        name: String,
        side: Side,
        jet: u8,
        livery: &str,
    ) {
        self.pilots.insert(
            player,
            Pilot {
                player,
                name,
                side,
                jet,
                loadout: 0,
                livery: livery.to_owned(),
                aircraft: None,
                kills: 0,
                deaths: 0,
                respawn_at_s: self.now_s,
                from_runway: false,
                first_moments: None,
                shoots: false,
                service: Service::default(),
                serviced: 0,
            },
        );
        self.roster_changed = true;
    }

    pub(super) fn spawn_due(&mut self) {
        if self.round_over_s.is_some() {
            return;
        }
        let due: Vec<u8> = self
            .pilots
            .values()
            .filter(|p| p.aircraft.is_none() && self.now_s >= p.respawn_at_s)
            .filter(|p| usize::from(p.player) >= MAX_PLAYERS || self.is_ready(p.player))
            .map(|p| p.player)
            .collect();
        for player in due {
            self.spawn(player);
        }
    }

    fn is_ready(&self, player: u8) -> bool {
        self.clients.get(&player).is_some_and(|c| c.ready)
    }

    fn spawn(&mut self, player: u8) {
        let Some((side, jet, loadout)) =
            self.pilots.get(&player).map(|p| (p.side, p.jet, p.loadout))
        else {
            return;
        };
        let human = usize::from(player) < MAX_PLAYERS;
        let place = if human && self.config.map.start == Start::Runway {
            match self.runway_place(side) {
                Some(p) => p,
                None if !self.waited_long(player) => return,
                None => self.air_place(side),
            }
        } else {
            self.air_place(side)
        };
        let on_runway = place.start == Start::Runway;
        let airframe = Arc::clone(self.fleet.get(jet));
        let mut state = place.aircraft(&airframe.spec);
        if !on_runway {
            state.agl_m = SPAWN_AGL_M;
        }
        let pos = state.pos_ned_m;
        let friendly = side == Side::Blue;
        let Some(pilot) = self.pilots.get_mut(&player) else {
            return;
        };
        let id = if human {
            let remote = Remote::Pilot(RemotePilot::default());
            self.world
                .spawn_remote(airframe, pilot.name.clone(), friendly, state, remote)
        } else {
            self.world
                .spawn_ai_in(airframe, pilot.name.clone(), friendly, state, pos)
        };
        if let Some(ac) = self.world.aircraft.iter_mut().find(|a| a.id == id) {
            ac.equip_loadout(usize::from(loadout));
            ac.safe = on_runway;
        }
        pilot.aircraft = Some(id);
        pilot.from_runway = on_runway;
        pilot.first_moments = on_runway.then(|| FirstMoments::new(pos, self.now_s));
        (pilot.service, pilot.serviced) = (Service::default(), 0);
        self.alive.insert(id, true);
        self.roster_changed = true;
        if let Some(c) = self.clients.get_mut(&player) {
            // Commands for the coming ticks stay: the client flies them too.
            c.done = None;
            c.seat = Seat::default();
            (c.systems_in, c.told_of) = (0, None);
            c.last = Command::default();
            c.starved = 0;
        }
        self.tell(
            player,
            &ServerMessage::Spawned {
                aircraft: id as u16,
                tick: self.tick,
                place,
            },
        );
    }

    fn waited_long(&self, player: u8) -> bool {
        let since_s = self.pilots.get(&player).map_or(0.0, |p| p.respawn_at_s);
        self.now_s - since_s > PLACE_WAIT_S
    }

    /// A free place on the runway for a new aircraft of this side.
    fn runway_place(&self, side: Side) -> Option<SpawnPlace> {
        let low = |p: DVec3| -p.z - (self.ground)(p.y, -p.x) < OVERHEAD_M;
        let jets: Vec<(DVec3, DVec3)> = self
            .world
            .aircraft
            .iter()
            .map(|a| (a.state.pos_ned_m, a.state.vel_ned_mps))
            .filter(|(p, _)| low(*p))
            .collect();
        let side = (self.config.map.mode != Mode::FreeForAll).then_some(side);
        let place = self.places.free(side, &jets)?;
        let [x, z] = place.ground_m;
        Some(SpawnPlace {
            pos_ned_m: frames::render_to_ned_pos(DVec3::new(x, (self.ground)(x, z), z)),
            heading_rad: place.heading_rad,
            speed_mps: 0.0,
            start: Start::Runway,
        })
    }

    /// Where a new aircraft of this side appears in the air.
    fn air_place(&mut self, side: Side) -> SpawnPlace {
        let (x, z, heading_rad) = self.spawn_place(side);
        let altitude_m = (self.ground)(x, z) + SPAWN_AGL_M;
        SpawnPlace {
            pos_ned_m: frames::render_to_ned_pos(DVec3::new(x, altitude_m, z)),
            heading_rad,
            speed_mps: SPAWN_MPS,
            start: Start::Air,
        }
    }

    /// Ends the protection of jets that have left their place on the runway.
    pub(super) fn guard_starts(&mut self) {
        for p in self.pilots.values_mut() {
            let (Some(id), Some(first)) = (p.aircraft, p.first_moments) else {
                continue;
            };
            let others = self.world.aircraft.iter().filter(|a| a.id != id);
            let near = others.map(|a| a.state.pos_ned_m);
            let ac = self.world.aircraft_by_id(id);
            if ac.is_some_and(|a| first.go_on(a, p.shoots, near, self.now_s)) {
                continue;
            }
            p.first_moments = None;
            if let Some(ac) = self.world.aircraft.iter_mut().find(|a| a.id == id) {
                ac.safe = false;
            }
        }
    }

    /// Lets the ground crews work on the jets that have come back.
    pub(super) fn service_jets(&mut self) {
        let mut done = Vec::new();
        for p in self.pilots.values_mut() {
            if usize::from(p.player) >= MAX_PLAYERS {
                continue;
            }
            let Some(ac) = self
                .world
                .aircraft
                .iter_mut()
                .find(|a| Some(a.id) == p.aircraft)
            else {
                continue;
            };
            let fields = &self.world.pavements;
            let work = p.service.step(ac, fields, START_FUEL_FRACTION, self.now_s);
            p.serviced = match work {
                Work::UnderWay(part) => part,
                Work::None | Work::Done => 0,
            };
            if work == Work::Done {
                ac.refit(usize::from(p.loadout), START_FUEL_FRACTION);
                // Old hits no longer explain a later loss.
                self.blame.remove(&ac.id);
                done.push(p.player);
                tracing::info!("{} is filled, armed and repaired", p.name);
            }
        }
        for player in done {
            self.tell(player, &ServerMessage::Serviced);
        }
    }

    /// A place for a new aircraft and its heading towards the fight: the one
    /// of several tries that is farthest from every enemy.
    fn spawn_place(&mut self, side: Side) -> (f64, f64, f64) {
        let (ax, az) = self.config.arena;
        let mode = self.config.map.mode;
        let mut best = (ax, az, 0.0);
        let mut best_far = -1.0;
        for _ in 0..12 {
            // Teams and duels start from west and east.
            let (from, spread, radius) = match (mode, side) {
                (Mode::FreeForAll, _) => (0.0, std::f64::consts::PI, 7_000.0),
                (Mode::Teams, Side::Blue) => (-std::f64::consts::FRAC_PI_2, 0.4, 7_000.0),
                (Mode::Teams, Side::Red) => (std::f64::consts::FRAC_PI_2, 0.4, 7_000.0),
                (Mode::Duel, Side::Blue) => (-std::f64::consts::FRAC_PI_2, 0.0, 4_500.0),
                (Mode::Duel, Side::Red) => (std::f64::consts::FRAC_PI_2, 0.0, 4_500.0),
            };
            let bearing = from + self.rng.range_f64(-1.0, 1.0) * spread;
            let r = radius
                * if spread > 0.0 {
                    self.rng.range_f64(0.8, 1.2)
                } else {
                    1.0
                };
            let (x, z) = (ax + r * bearing.sin(), az - r * bearing.cos());
            let far = self
                .world
                .aircraft
                .iter()
                .filter(|a| a.is_alive())
                .filter(|a| mode == Mode::FreeForAll || a.friendly != (side == Side::Blue))
                .map(|a| {
                    let p = a.state.render_pos_m();
                    (p.x - x).hypot(p.z - z)
                })
                .fold(f64::INFINITY, f64::min);
            if far > best_far {
                best_far = far;
                best = (x, z, (ax - x).atan2(z - az));
            }
        }
        best
    }

    pub(super) fn apply_commands(&mut self) {
        for (player, c) in &mut self.clients {
            let Some(pilot) = self.pilots.get_mut(player) else {
                continue;
            };
            let Some(id) = pilot.aircraft else {
                continue;
            };
            // What came for earlier ticks is of no use any more.
            c.commands = c.commands.split_off(&self.tick);
            let Some(ac) = self.world.aircraft.iter_mut().find(|a| a.id == id) else {
                continue;
            };
            let fresh = c.commands.remove(&self.tick);
            if let Some(cmd) = fresh {
                c.last = cmd;
                c.starved = 0;
                self.stats.commands_on_time += 1;
            } else {
                c.starved += 1;
                self.stats.commands_missing += 1;
            }
            let cmd = if pilot.from_runway {
                c.last.on_runway(id)
            } else {
                c.last
            };
            c.seat.step(self.tick, life_of(id));
            c.seat.aims.put(&mut ac.state);
            let mut inputs = with_panel(cmd.inputs(), &c.seat.panel);
            let mut gun = cmd.gun();
            if c.starved > REPEAT_TICKS {
                if ac.state.gear.weight_on_wheels {
                    inputs = with_panel(hold_still(), &c.seat.panel);
                } else {
                    level_out(&ac.state, &mut inputs);
                }
                gun = false;
            }
            // Each press is carried out once, however often it was sent.
            let step = |done: &mut u8, asked: u8| {
                let diff = asked.wrapping_sub(*done) & 0x0f;
                let due = (1..=7).contains(&diff);
                if due {
                    *done = (*done + 1) & 0x0f;
                }
                due
            };
            let done = c
                .done
                .get_or_insert([cmd.missiles, cmd.aim120s, cmd.bombs, cmd.flares]);
            let missile = fresh.is_some() && step(&mut done[0], cmd.missiles);
            let want_aim120 = fresh.is_some() && step(&mut done[1], cmd.aim120s);
            let want_bomb = fresh.is_some() && step(&mut done[2], cmd.bombs);
            let flare = fresh.is_some() && step(&mut done[3], cmd.flares);
            let next_slot = |kind: StoreKind| {
                ac.stores
                    .slots()
                    .iter()
                    .find(|s| s.loaded && s.kind == kind)
                    .map(|s| s.pos_body_m)
            };
            let fire_aim120 = want_aim120.then(|| next_slot(StoreKind::Aim120c)).flatten();
            let drop_bomb = want_bomb.then(|| next_slot(StoreKind::Mk82)).flatten();
            pilot.shoots = missile
                || (cmd.master_arm() && (gun || fire_aim120.is_some() || drop_bomb.is_some()));
            ac.remote = Remote::Pilot(RemotePilot {
                inputs,
                cmds: PlayerCombatCommands {
                    master_arm: cmd.master_arm(),
                    fire_gun: gun,
                    fire_missile: missile,
                    fire_aim120,
                    deploy_flare: flare,
                    drop_bomb,
                    locked_target_id: Some(u32::from(cmd.lock)).filter(|id| *id != 0),
                },
                view_lag_ticks: cmd.view_lag_ticks(),
            });
        }
    }
}

/// Holds an aircraft level while its pilot cannot be heard.
fn level_out(s: &AircraftState, inputs: &mut ControlInputs) {
    let (_, pitch, roll) = s.euler_rad();
    inputs.roll = (-roll * 1.2).clamp(-0.5, 0.5);
    inputs.pitch = ((0.04 - pitch) * 2.0).clamp(-0.3, 0.5);
    inputs.yaw = 0.0;
    inputs.throttle = 0.75;
    inputs.airbrake = 0.0;
}
