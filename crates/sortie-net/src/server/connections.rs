//! Client handshakes, packet handling, messaging, and disconnects.

use std::collections::{BTreeMap, HashMap};
use std::hash::BuildHasher;
use std::net::SocketAddr;

use glam::DVec3;
use sortie_core::ships::Harm;

use crate::channel::Channel;
use crate::cockpit::Seat;
use crate::command::{Command, read_commands};
use crate::packet::{Packet, Refusal};
use crate::protocol::{
    ClientMessage, MAX_PLAYERS, Mode, PROTOCOL_VERSION, STANDARD, ServerInfo, ServerMessage, Side,
    clean,
};
use crate::transport::Transport;
use crate::wire::bits::BitReader;
use crate::{TIMEOUT_S, random_u64};

use super::{Bucket, Client, LOADING_S, MAX_LEAD_TICKS, SHIP_NEWS, Server, TOKEN_S};

impl<T: Transport> Server<T> {
    pub(super) fn receive(&mut self) {
        // More than this in one tick is a flood; the rest waits or is lost.
        for _ in 0..512 {
            let Some((from, data)) = self.net.receive() else {
                return;
            };
            match Packet::decode(&data) {
                Ok(p) => self.handle(from, p),
                Err(_) => self.stats.bad_packets += 1,
            }
        }
    }

    fn handle(&mut self, from: SocketAddr, packet: Packet) {
        match packet {
            Packet::Connected(h, body) => {
                let Some((&player, c)) = self
                    .clients
                    .iter_mut()
                    .find(|(_, c)| c.address == from && c.channel.tag() == h.tag)
                else {
                    return;
                };
                if !c.packets.take(1.0, self.now_s) || c.channel.receive(&h, self.now_s).is_none() {
                    return;
                }
                c.heard_s = self.now_s;
                let r = &mut BitReader::new(&body);
                let messages = match c.channel.read_messages(r) {
                    Ok(m) => m,
                    Err(_) => {
                        self.stats.bad_packets += 1;
                        return;
                    }
                };
                match read_commands(r) {
                    Ok(list) => {
                        if let Some((last, _)) = list.last() {
                            let limit = self.tick + MAX_LEAD_TICKS;
                            c.too_early = (*last > limit).then_some(*last);
                        }
                        for (tick, cmd) in list {
                            if tick >= self.tick && tick <= self.tick + MAX_LEAD_TICKS {
                                c.commands.insert(tick, cmd);
                            }
                            if tick <= self.tick + MAX_LEAD_TICKS {
                                c.newest = c.newest.max(tick);
                            }
                        }
                    }
                    Err(_) => self.stats.bad_packets += 1,
                }
                for m in messages {
                    match ClientMessage::decode(&m) {
                        Ok(m) => self.message(player, m),
                        Err(_) => self.stats.bad_packets += 1,
                    }
                }
            }
            Packet::Goodbye { tag, reason: _ } => {
                let player = self
                    .clients
                    .iter()
                    .find(|(_, c)| c.address == from && c.channel.tag() == tag)
                    .map(|(p, _)| *p);
                if let Some(p) = player {
                    self.remove(p, Refusal::Left);
                }
            }
            Packet::Query { stamp } => {
                if self.hello.take(1.0, self.now_s) {
                    let info = ServerInfo {
                        version: PROTOCOL_VERSION,
                        name: self.config.name.clone(),
                        theatre: self.config.map.theatre.clone(),
                        mode: self.config.map.mode,
                        players: self.clients.len() as u8,
                        places: self.config.places,
                        bots: self.config.bots,
                    };
                    self.reply(from, &Packet::Info { stamp, info });
                }
            }
            Packet::Request {
                version,
                client_salt,
            } => {
                if !self.hello.take(1.0, self.now_s) {
                    return;
                }
                if version != PROTOCOL_VERSION {
                    self.refuse(from, client_salt, Refusal::Version);
                    return;
                }
                let issued_s = self.now_s as u32;
                self.reply(
                    from,
                    &Packet::Challenge {
                        client_salt,
                        token: self.token(from, client_salt, issued_s),
                        issued_s,
                    },
                );
            }
            Packet::Response {
                client_salt,
                token,
                issued_s,
                content,
                name,
            } => {
                if self.hello.take(1.0, self.now_s) {
                    self.admit(from, client_salt, token, issued_s, content, &name);
                }
            }
            // Only servers send these.
            Packet::Info { .. }
            | Packet::Challenge { .. }
            | Packet::Accepted { .. }
            | Packet::Refused { .. } => {}
        }
    }

    fn token(&self, from: SocketAddr, client_salt: u64, issued_s: u32) -> u64 {
        self.secret.hash_one((from, client_salt, issued_s))
    }

    fn reply(&mut self, to: SocketAddr, packet: &Packet) {
        self.net.send(to, &packet.encode());
    }

    fn refuse(&mut self, to: SocketAddr, client_salt: u64, reason: Refusal) {
        self.reply(
            to,
            &Packet::Refused {
                client_salt,
                reason,
            },
        );
    }

    fn admit(
        &mut self,
        from: SocketAddr,
        client_salt: u64,
        token: u64,
        issued_s: u32,
        content: u64,
        name: &str,
    ) {
        let known = self
            .clients
            .iter()
            .find(|(_, c)| c.address == from && c.client_salt == client_salt)
            .map(|(p, c)| (*p, c.channel.tag()));
        if let Some((player, tag)) = known {
            // Our answer was lost.
            self.welcome(from, client_salt, tag, player);
            return;
        }
        let fresh = (self.now_s as u32).saturating_sub(issued_s) <= TOKEN_S;
        if !fresh || token != self.token(from, client_salt, issued_s) {
            self.refuse(from, client_salt, Refusal::Token);
            return;
        }
        if content != self.config.content {
            self.refuse(from, client_salt, Refusal::Content);
            return;
        }
        // The same program that lost its session and came back.
        let stale: Vec<u8> = self
            .clients
            .iter()
            .filter(|(_, c)| c.address == from)
            .map(|(p, _)| *p)
            .collect();
        for p in stale {
            self.remove(p, Refusal::Left);
        }
        let Some(player) = (0..self.config.places).find(|p| !self.clients.contains_key(p)) else {
            self.refuse(from, client_salt, Refusal::Full);
            return;
        };
        let tag = random_u64() as u32;
        self.clients.insert(
            player,
            Client {
                address: from,
                client_salt,
                channel: Channel::new(tag),
                ready: false,
                joined_s: self.now_s,
                heard_s: self.now_s,
                commands: BTreeMap::new(),
                seat: Seat::default(),
                systems_in: 0,
                told_of: None,
                last: Command::default(),
                starved: 0,
                newest: 0,
                too_early: None,
                done: None,
                urgency: HashMap::new(),
                hits: HashMap::new(),
                chat: Bucket::new(1.0, 5.0),
                packets: Bucket::new(130.0, 130.0),
                budget: Bucket::new(self.config.bytes_per_s, self.config.bytes_per_s / 4.0),
            },
        );
        let name = self.free_name(name, player);
        tracing::info!("{name} joined from {from}");
        let side = self.side_for(player);
        self.add_pilot(player, name, side, 0, STANDARD);
        self.welcome(from, client_salt, tag, player);
    }

    fn welcome(&mut self, to: SocketAddr, client_salt: u64, tag: u32, player: u8) {
        let packet = Packet::Accepted {
            client_salt,
            tag,
            player,
            tick: self.tick,
            map: self.config.map.clone(),
        };
        self.reply(to, &packet);
    }

    /// The wished name, cut to fit the score board and made unique.
    fn free_name(&self, wish: &str, player: u8) -> String {
        let short: String = clean(wish).chars().take(10).collect();
        let base = if short.is_empty() {
            format!("Pilot {}", player + 1)
        } else {
            short
        };
        if self.pilots.values().any(|p| p.name == base) {
            let cut: String = base.chars().take(8).collect();
            format!("{cut} {}", player + 1)
        } else {
            base
        }
    }

    fn side_for(&self, player: u8) -> Side {
        match self.config.map.mode {
            Mode::FreeForAll => Side::Blue,
            Mode::Duel => {
                let taken = self.pilots.values().any(|p| p.side == Side::Blue);
                if taken { Side::Red } else { Side::Blue }
            }
            Mode::Teams => {
                let people = |side| {
                    self.pilots
                        .values()
                        .filter(|p| p.side == side && p.player != player)
                        .filter(|p| usize::from(p.player) < MAX_PLAYERS)
                        .count()
                };
                if people(Side::Blue) <= people(Side::Red) {
                    Side::Blue
                } else {
                    Side::Red
                }
            }
        }
    }

    pub(super) fn drop_silent(&mut self) {
        let now = self.now_s;
        let gone: Vec<(u8, Refusal)> = self
            .clients
            .iter()
            .filter_map(|(p, c)| {
                if c.channel.overflowed || (!c.ready && now - c.joined_s > LOADING_S) {
                    Some((*p, Refusal::Removed))
                } else if c.ready && now - c.heard_s > TIMEOUT_S {
                    Some((*p, Refusal::TimedOut))
                } else {
                    None
                }
            })
            .collect();
        for (p, reason) in gone {
            self.stats.timeouts += 1;
            self.remove(p, reason);
        }
    }

    pub(super) fn remove(&mut self, player: u8, reason: Refusal) {
        let Some(c) = self.clients.remove(&player) else {
            return;
        };
        let bye = Packet::Goodbye {
            tag: c.channel.tag(),
            reason,
        };
        // It cannot be confirmed, so it is said three times.
        for _ in 0..3 {
            self.reply(c.address, &bye);
        }
        if let Some(p) = self.pilots.remove(&player) {
            tracing::info!("{} left: {}", p.name, reason.sentence());
            if let Some(id) = p.aircraft {
                // Leaving with a fresh hit counts for the shooter.
                if self.world.aircraft_by_id(id).is_some_and(|a| a.is_manned())
                    && let Some((killer, cause)) = self.credit(id)
                {
                    self.score_kill(killer, p.side, p.player);
                    let pos_ned_m = self
                        .world
                        .aircraft_by_id(id)
                        .map_or(DVec3::ZERO, |a| a.state.pos_ned_m);
                    self.tell_all(&ServerMessage::Kill {
                        victim: p.player,
                        killer: Some(killer),
                        cause,
                        pos_ned_m,
                    });
                }
                self.world.aircraft.retain(|a| a.id != id);
                self.alive.remove(&id);
            }
        }
        self.roster_changed = true;
    }

    fn message(&mut self, player: u8, m: ClientMessage) {
        match m {
            ClientMessage::Ready {
                jet,
                loadout,
                livery,
            } => {
                if self.clients.get(&player).is_some_and(|c| !c.ready) {
                    if !self.fleet.allows(jet, loadout) {
                        tracing::warn!(
                            "player {player} asked for invalid jet/loadout ({jet}, {loadout})"
                        );
                        self.remove(player, Refusal::Loadout);
                        return;
                    }
                    if let Some(c) = self.clients.get_mut(&player) {
                        c.ready = true;
                    }
                    if let Some(p) = self.pilots.get_mut(&player) {
                        p.jet = jet;
                        p.loadout = loadout;
                        p.livery = livery;
                        // The wait for a place on the runway begins now.
                        p.respawn_at_s = self.now_s;
                    }
                    self.roster_changed = true;
                    self.tell_of_ships(player);
                }
            }
            ClientMessage::Respawn => {
                let id = self.pilots.get(&player).and_then(|p| p.aircraft);
                if let Some(ac) = self.world.aircraft.iter_mut().find(|a| Some(a.id) == id)
                    && ac.is_alive()
                {
                    ac.damage.airframe_hp = 0.0;
                    ac.damage.destroyed = true;
                }
            }
            ClientMessage::Moves(m) => {
                let c = self.clients.get_mut(&player);
                if c.is_some_and(|c| !c.seat.hear(m)) {
                    tracing::warn!("player {player} moves far too many switches");
                    self.remove(player, Refusal::Removed);
                }
            }
            ClientMessage::Chat(text) => {
                let now = self.now_s;
                let allowed = self
                    .clients
                    .get_mut(&player)
                    .is_some_and(|c| c.chat.take(1.0, now));
                if allowed && !text.is_empty() {
                    self.tell_all(&ServerMessage::Chat {
                        from: Some(player),
                        text,
                    });
                }
            }
        }
    }

    pub(super) fn tell_all(&mut self, m: &ServerMessage) {
        let data = m.encode();
        for c in self.clients.values_mut().filter(|c| c.ready) {
            c.channel.send(data.clone());
        }
    }

    pub(super) fn tell(&mut self, player: u8, m: &ServerMessage) {
        if let Some(c) = self.clients.get_mut(&player).filter(|c| c.ready) {
            c.channel.send(m.encode());
        }
    }

    /// What a new player has to know about the ships.
    fn tell_of_ships(&mut self, player: u8) {
        let hurt = (0..=u8::MAX).zip(&self.ships_told);
        let hurt = hurt.filter(|(_, h)| **h != Harm::default());
        let news: Vec<_> = hurt
            .map(|(ship, h)| ServerMessage::Ship { ship, harm: *h })
            .collect();
        for m in &news {
            self.tell(player, m);
        }
    }

    /// Tells everybody about ships that were hit, or that are whole again.
    pub(super) fn tell_ship_news(&mut self) {
        let mut news = Vec::new();
        let ships = (0..=u8::MAX).zip(&self.world.ships);
        for ((ship, s), told) in ships.zip(&mut self.ships_told) {
            let same = s.harm.sinking == told.sinking
                && s.harm.fire_m == told.fire_m
                // From the first hit on it may shoot, which everybody shows.
                && (s.harm.health < 1.0) == (told.health < 1.0)
                && (s.harm.health - told.health).abs() < SHIP_NEWS;
            if !same {
                *told = s.harm;
                news.push(ServerMessage::Ship { ship, harm: s.harm });
            }
        }
        for m in &news {
            self.tell_all(m);
        }
    }
}
