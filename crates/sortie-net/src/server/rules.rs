//! Kill attribution, scoring, wreck cleanup, and round progression.

use glam::DVec3;
use sortie_sim::SIM_DT_S;

use crate::protocol::{Cause, Mode, ServerMessage, Side};
use crate::transport::Transport;

use super::{BREAK_S, CREDIT_S, RESPAWN_S, Server};

impl<T: Transport> Server<T> {
    fn pilot_of(&self, aircraft: u32) -> Option<u8> {
        self.pilots
            .values()
            .find(|p| p.aircraft == Some(aircraft))
            .map(|p| p.player)
    }

    /// Who gets the credit if this aircraft is lost now.
    pub(super) fn credit(&self, aircraft: u32) -> Option<(u8, Cause)> {
        let (shooter, at_s, cause) = self.blame.get(&aircraft).copied()?;
        if self.now_s - at_s > CREDIT_S || shooter == aircraft {
            return None;
        }
        Some((self.pilot_of(shooter)?, cause))
    }

    pub(super) fn score_kill(&mut self, killer: u8, victim_side: Side, victim: u8) {
        let mode = self.config.map.mode;
        if let Some(k) = self.pilots.get_mut(&killer)
            && killer != victim
            && (mode == Mode::FreeForAll || k.side != victim_side)
        {
            k.kills = k.kills.saturating_add(1);
        }
    }

    pub(super) fn judge(&mut self, events: &sortie_sim::combat::CombatTickEvents) {
        for a in self.world.aircraft.iter().filter(|a| a.gun.firing_now) {
            self.fired.insert(a.id, self.tick);
        }
        self.fired.retain(|_, t| *t + 4 > self.tick);
        for h in &events.gun_hits {
            self.blame
                .insert(h.target_id, (h.shooter_id, self.now_s, Cause::Gun));
            if let Some(p) = self.pilot_of(h.shooter_id)
                && let Some(c) = self.clients.get_mut(&p)
            {
                let e = c.hits.entry(h.target_id).or_insert((0, h.pos_ned_m));
                e.0 = e.0.saturating_add(1);
                e.1 = h.pos_ned_m;
            }
        }
        for d in &events.missile_detonations {
            if let Some((target, _)) = d.hit_target {
                self.blame
                    .insert(target, (d.shooter_id, self.now_s, Cause::Missile));
            }
            self.tell_all(&ServerMessage::Burst {
                pos_ned_m: d.pos_ned_m,
                bomb: false,
            });
        }
        for b in &events.bomb_results {
            if b.impact.armed {
                self.tell_all(&ServerMessage::Burst {
                    pos_ned_m: b.impact.pos_ned_m,
                    bomb: true,
                });
            }
        }
        for &(shooter_id, target_id, pos_ned_m) in &events.bomb_hits {
            self.blame
                .insert(target_id, (shooter_id, self.now_s, Cause::Bomb));
            if shooter_id != target_id
                && let Some(p) = self.pilot_of(shooter_id)
                && let Some(c) = self.clients.get_mut(&p)
            {
                let e = c.hits.entry(target_id).or_insert((0, pos_ned_m));
                e.0 = e.0.saturating_add(1);
                e.1 = pos_ned_m;
            }
        }
        let newest_flares: Vec<u16> = self
            .world
            .flares
            .iter()
            .filter(|f| f.age_s < 1.5 * SIM_DT_S)
            .map(|f| f.owner_id as u16)
            .collect();
        for aircraft in newest_flares {
            self.tell_all(&ServerMessage::Flare { aircraft });
        }

        let lost: Vec<(u32, DVec3)> = self
            .world
            .aircraft
            .iter()
            .filter(|a| !a.is_manned() && self.alive.get(&a.id) == Some(&true))
            .map(|a| (a.id, a.state.pos_ned_m))
            .collect();
        for (id, pos_ned_m) in lost {
            self.alive.insert(id, false);
            let Some(victim) = self.pilot_of(id) else {
                continue;
            };
            let (killer, cause) = match self.credit(id) {
                Some((k, cause)) => (Some(k), cause),
                None => (None, Cause::Crash),
            };
            let mut side = Side::Blue;
            if let Some(p) = self.pilots.get_mut(&victim) {
                p.deaths = p.deaths.saturating_add(1);
                p.respawn_at_s = self.now_s + RESPAWN_S;
                side = p.side;
            }
            if let Some(k) = killer {
                self.score_kill(k, side, victim);
            }
            self.tell_all(&ServerMessage::Kill {
                victim,
                killer,
                cause,
                pos_ned_m,
            });
            self.roster_changed = true;
        }
    }

    /// Takes a wreck away when its pilot is due for a new aircraft.
    pub(super) fn clear_wrecks(&mut self) {
        for p in self.pilots.values_mut() {
            let Some(id) = p.aircraft else { continue };
            if self.alive.get(&id) == Some(&false) && self.now_s >= p.respawn_at_s {
                p.aircraft = None;
                self.world.aircraft.retain(|a| a.id != id);
                self.alive.remove(&id);
                self.blame.remove(&id);
                self.roster_changed = true;
            }
        }
    }

    pub(super) fn run_round(&mut self) {
        if let Some(over_s) = self.round_over_s {
            if self.now_s - over_s < BREAK_S {
                return;
            }
            self.round_over_s = None;
            self.world.aircraft.clear();
            self.world.projectiles.clear();
            self.world.missiles.clear();
            self.world.bombs.clear();
            self.world.flares.clear();
            self.world.chaff.clear();
            self.world.renew_ships();
            self.alive.clear();
            self.blame.clear();
            for p in self.pilots.values_mut() {
                (p.kills, p.deaths, p.aircraft) = (0, 0, None);
                p.respawn_at_s = self.now_s;
            }
            self.roster_changed = true;
            self.tell_all(&ServerMessage::Round {
                running: true,
                winner: None,
            });
            return;
        }
        let limit = self.config.map.score_limit;
        if limit == 0 {
            return;
        }
        let winner = if self.config.map.mode == Mode::Teams {
            [(Side::Blue, 0), (Side::Red, 1)]
                .into_iter()
                .find(|(side, _)| {
                    let kills = self.pilots.values().filter(|p| p.side == *side);
                    kills.map(|p| u32::from(p.kills)).sum::<u32>() >= u32::from(limit)
                })
                .map(|(_, i)| i)
        } else {
            self.pilots
                .values()
                .find(|p| p.kills >= limit)
                .map(|p| p.player)
        };
        if winner.is_some() {
            self.round_over_s = Some(self.now_s);
            self.tell_all(&ServerMessage::Round {
                running: false,
                winner,
            });
        }
    }
}
