//! Finding servers: asks the local network, and lists who answers.

use std::net::{Ipv4Addr, SocketAddr, ToSocketAddrs};

use crate::packet::Packet;
use crate::protocol::{DEFAULT_PORT, ServerInfo};
use crate::random_u64;
use crate::transport::Transport;

/// Seconds between two questions.
const ASK_S: f64 = 1.0;
/// A server that has not answered for this long is taken off the list.
const FORGET_S: f64 = 4.0;
/// Longest list, against a flood of answers.
const MAX_FOUND: usize = 32;

/// A server that answered.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// Where it is.
    pub address: SocketAddr,
    /// What it runs.
    pub info: ServerInfo,
    /// Round trip, milliseconds. Includes the wait for the next frame.
    pub ping_ms: u16,
    heard_s: f64,
}

/// Looks for servers for as long as it is polled.
#[derive(Debug)]
pub struct Browser<T> {
    net: T,
    ask: Vec<SocketAddr>,
    stamp: u32,
    asked_s: f64,
    found: Vec<Found>,
}

/// Everybody on the local network, and this machine.
pub fn nearby() -> Vec<SocketAddr> {
    [Ipv4Addr::BROADCAST, Ipv4Addr::LOCALHOST]
        .map(|ip| SocketAddr::from((ip, DEFAULT_PORT)))
        .to_vec()
}

impl<T: Transport> Browser<T> {
    /// Asks the addresses in `ask`, which may be broadcast addresses.
    pub fn new(net: T, ask: Vec<SocketAddr>) -> Self {
        Self {
            net,
            ask,
            stamp: random_u64() as u32,
            asked_s: f64::NEG_INFINITY,
            found: Vec::new(),
        }
    }

    /// Servers that answer now, in a steady order.
    pub fn found(&self) -> &[Found] {
        &self.found
    }

    /// Asks when it is time to, and takes in the answers.
    pub fn poll(&mut self, now_s: f64) {
        while let Some((from, data)) = self.net.receive() {
            // The stamp shows that it answers this question.
            if let Ok(Packet::Info { stamp, info }) = Packet::decode(&data)
                && stamp == self.stamp
            {
                self.heard(from, info, now_s);
            }
        }
        self.found.retain(|f| now_s - f.heard_s < FORGET_S);
        if now_s - self.asked_s >= ASK_S {
            self.asked_s = now_s;
            self.stamp = self.stamp.wrapping_add(1);
            let question = Packet::Query { stamp: self.stamp }.encode();
            for to in &self.ask {
                self.net.send(*to, &question);
            }
        }
    }

    fn heard(&mut self, address: SocketAddr, info: ServerInfo, now_s: f64) {
        let new = Found {
            address,
            info,
            ping_ms: ((now_s - self.asked_s) * 1_000.0).round() as u16,
            heard_s: now_s,
        };
        if let Some(old) = self.found.iter_mut().find(|f| f.address == address) {
            *old = new;
            return;
        }
        // This machine answers twice: as itself and through the broadcast.
        let twin = |f: &Found| f.info == new.info && f.address.port() == address.port();
        let mine = |a: &SocketAddr| a.ip().is_loopback();
        if let Some(old) = self
            .found
            .iter_mut()
            .find(|f| twin(f) && (mine(&f.address) != mine(&address)) && f.heard_s >= self.asked_s)
        {
            old.heard_s = now_s;
            return;
        }
        if self.found.len() < MAX_FOUND {
            self.found.push(new);
            self.found
                .sort_by(|a, b| (&a.info.name, a.address).cmp(&(&b.info.name, b.address)));
        }
    }
}

/// Finds the address of `text`: a name or number, with or without a port.
/// This may wait for the network's name service, so call it on a thread.
pub fn resolve(text: &str) -> std::io::Result<SocketAddr> {
    let text = text.trim();
    let bare_v6 = text.matches(':').count() > 1 && !text.contains(']');
    let all: Vec<SocketAddr> = if text.contains(':') && !bare_v6 {
        text.to_socket_addrs()?.collect()
    } else {
        (text, DEFAULT_PORT).to_socket_addrs()?.collect()
    };
    // Servers listen on IPv4.
    all.iter()
        .find(|a| a.is_ipv4())
        .copied()
        .ok_or_else(|| std::io::Error::other("no IPv4 address"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_read_with_and_without_a_port() {
        let v4 = |port| SocketAddr::from((Ipv4Addr::new(192, 168, 1, 7), port));
        assert_eq!(resolve(" 192.168.1.7 ").ok(), Some(v4(DEFAULT_PORT)));
        assert_eq!(resolve("192.168.1.7:5000").ok(), Some(v4(5_000)));
        assert!(resolve("::1").is_err());
        assert!(resolve("192.168.1.7:x").is_err());
    }
}
