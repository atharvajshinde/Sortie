//! Per-client snapshot packing, prioritization, and rate-limited sending.

use std::collections::HashMap;

use glam::DVec3;
use sortie_sim::combat::CombatAircraft;

use crate::cockpit::SystemsRecord;
use crate::packet::{HEADER_BYTES, MAX_DATAGRAM, Packet};
use crate::protocol::ServerMessage;
use crate::snapshot::{BombRecord, MissileRecord, OwnerRecord, RemoteRecord, Snapshot};
use crate::transport::Transport;
use crate::wire::bits::BitWriter;

use super::Server;

/// Snapshots from one word about the systems to the next: twice a second.
const SYSTEMS_EVERY: u32 = 15;

impl<T: Transport> Server<T> {
    pub(super) fn send_all(&mut self) {
        self.tell_ship_news();
        let hits: Vec<(u8, ServerMessage)> = self
            .clients
            .iter_mut()
            .flat_map(|(p, c)| {
                c.hits.drain().map(|(target, (rounds, pos_ned_m))| {
                    let m = ServerMessage::Hit {
                        target: target as u16,
                        rounds,
                        pos_ned_m,
                    };
                    (*p, m)
                })
            })
            .collect();
        for (p, m) in hits {
            self.tell(p, &m);
        }
        // Round trips change all the time, so the board also goes out by the clock.
        if self.roster_changed || self.now_s - self.roster_sent_s > 3.0 {
            self.roster_changed = false;
            self.roster_sent_s = self.now_s;
            let m = ServerMessage::Roster(self.roster());
            self.tell_all(&m);
        }

        let records: Vec<(u32, RemoteRecord)> = self
            .world
            .aircraft
            .iter()
            .map(|a| (a.id, RemoteRecord::of(a, self.fired.contains_key(&a.id))))
            .collect();
        let missiles: Vec<MissileRecord> =
            self.world.missiles.iter().map(MissileRecord::of).collect();
        let bombs: Vec<BombRecord> = self.world.bombs.iter().map(BombRecord::of).collect();
        for (player, c) in &mut self.clients {
            let own_id = self.pilots.get(player).and_then(|p| p.aircraft);
            let own = own_id.and_then(|id| self.world.aircraft_by_id(id));
            let serviced = self.pilots.get(player).map_or(0, |p| p.serviced);
            let own_record = own
                .filter(|_| c.ready)
                .map(|a| OwnerRecord::of(a).with_service(serviced));
            // Its systems now and then, and at once when something breaks.
            let harm = own.map(harm_of);
            let due = c.systems_in == 0 || harm != c.told_of;
            let systems = own
                .filter(|_| c.ready && due)
                .map(|a| SystemsRecord::of(&a.state));
            if systems.is_some() {
                (c.systems_in, c.told_of) = (SYSTEMS_EVERY, harm);
            }
            c.systems_in = c.systems_in.saturating_sub(1);
            let mut w = BitWriter::new();
            let room = MAX_DATAGRAM - HEADER_BYTES;
            // Messages may take what the own aircraft does not need.
            let own_bits = own_record.map_or(0, |o| o.bits())
                + systems.as_ref().map_or(0, SystemsRecord::bits);
            let fixed = (Snapshot::FIXED_BITS + own_bits).div_ceil(8) + 1;
            let header = c.channel.begin(self.now_s, room - fixed, &mut w);
            let mut left = room * 8 - w.bit_len() - fixed * 8;
            // A client still loading gets only messages and the clock.
            let mut snap = Snapshot {
                tick: self.tick,
                lead: match c.too_early.unwrap_or(c.newest) {
                    // Nothing has come yet, so nothing is known.
                    0 => 0,
                    t => (i64::from(t) - i64::from(self.tick)).clamp(-3_000, 3_000) as i16,
                },
                ..Snapshot::default()
            };
            if c.ready {
                (snap.own, snap.systems) = (own_record, systems);
                let near_first = own.map_or(DVec3::ZERO, |a| a.state.pos_ned_m);
                let mut near = missiles.clone();
                near.sort_by(|a, b| {
                    let d = |m: &MissileRecord| (m.pos_ned_m - near_first).length_squared();
                    d(a).total_cmp(&d(b))
                });
                near.truncate((left / 2 / MissileRecord::BITS).min(Snapshot::MAX_MISSILES));
                left -= near.len() * MissileRecord::BITS;
                snap.missiles = near;
                let mut near_bombs = bombs.clone();
                near_bombs.sort_by(|a, b| {
                    let d = |m: &BombRecord| (m.pos_ned_m - near_first).length_squared();
                    d(a).total_cmp(&d(b))
                });
                near_bombs.truncate((left / 3 / BombRecord::BITS).min(Snapshot::MAX_BOMBS));
                left -= near_bombs.len() * BombRecord::BITS;
                snap.bombs = near_bombs;
                snap.others = choose(&records, own_id, near_first, &mut c.urgency, left);
            }
            snap.write(&mut w);
            let packet = Packet::Connected(header, w.finish()).encode();
            debug_assert!(packet.len() <= MAX_DATAGRAM);
            // A client over its share misses a snapshot, not a message: those
            // are sent again.
            if c.budget.take(packet.len() as f64 + 28.0, self.now_s) {
                self.net.send(c.address, &packet);
            }
        }
    }
}

/// What a pilot has to know at once: broken parts, engines and flames.
fn harm_of(ac: &CombatAircraft) -> [u64; 3] {
    let health = |side| (ac.state.engine_on(side).health * 200.0).round() as u64;
    let burns = u64::from(ac.damage.on_fire);
    [
        ac.state.systems.faults.bits(),
        health(0) << 16 | health(1),
        burns,
    ]
}

/// Picks the aircraft to describe in this snapshot. Each one waits at a rate
/// that depends on its distance, and those that waited longest go first.
fn choose(
    records: &[(u32, RemoteRecord)],
    own: Option<u32>,
    from: DVec3,
    urgency: &mut HashMap<u32, f64>,
    bits: usize,
) -> Vec<RemoteRecord> {
    let mut due = Vec::new();
    for (id, r) in records {
        if Some(*id) == own {
            continue;
        }
        let rate = match (r.pos_ned_m - from).length() {
            d if d < 10_000.0 => 1.0,
            d if d < 25_000.0 => 0.5,
            _ => 0.25,
        };
        // New aircraft go at once.
        let u = urgency.entry(*id).or_insert(1.0);
        *u += rate;
        if *u >= 0.999 {
            due.push((*u, *id, *r));
        }
    }
    urgency.retain(|id, _| records.iter().any(|(r, _)| r == id));
    due.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    due.truncate((bits / RemoteRecord::BITS).min(Snapshot::MAX_OTHERS));
    due.into_iter()
        .map(|(_, id, r)| {
            urgency.insert(id, 0.0);
            r
        })
        .collect()
}
