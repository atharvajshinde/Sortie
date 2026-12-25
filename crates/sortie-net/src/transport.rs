//! Sending and receiving datagrams: a real UDP socket, and a simulated
//! network with delay, jitter, loss, repeats and reordering for tests.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{SocketAddr, UdpSocket};
use std::rc::Rc;
use std::time::{Duration, Instant};

use sortie_core::rng::SplitMix64;

use crate::packet::MAX_DATAGRAM;

/// Something datagrams can be sent through. Neither call waits.
pub trait Transport {
    /// Sends one datagram. It may get lost.
    fn send(&mut self, to: SocketAddr, data: &[u8]);
    /// The next datagram that has arrived.
    fn receive(&mut self) -> Option<(SocketAddr, Vec<u8>)>;
}

/// A UDP socket.
#[derive(Debug)]
pub struct Udp {
    socket: UdpSocket,
}

impl Udp {
    /// Opens a socket on `address`; port 0 picks a free one.
    pub fn bind(address: SocketAddr) -> std::io::Result<Self> {
        let socket = UdpSocket::bind(address)?;
        socket.set_nonblocking(true)?;
        // Needed to look for servers on the local network; not fatal.
        if address.is_ipv4()
            && let Err(e) = socket.set_broadcast(true)
        {
            tracing::warn!("no broadcast on this socket: {e}");
        }
        Ok(Self { socket })
    }

    /// The address the socket got.
    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.socket.local_addr()
    }
}

impl Transport for Udp {
    fn send(&mut self, to: SocketAddr, data: &[u8]) {
        // A full buffer or an unreachable host is one more lost packet.
        if let Err(e) = self.socket.send_to(data, to) {
            tracing::trace!("send to {to}: {e}");
        }
    }

    fn receive(&mut self) -> Option<(SocketAddr, Vec<u8>)> {
        let mut buf = [0u8; MAX_DATAGRAM + 1];
        // An earlier send to a closed port shows up here as an error, which
        // says nothing about the datagrams behind it.
        for _ in 0..16 {
            match self.socket.recv_from(&mut buf) {
                Ok((n, _)) if n > MAX_DATAGRAM => {}
                Ok((n, from)) => return Some((from, buf[..n].to_vec())),
                Err(e) if e.kind() == ErrorKind::WouldBlock => return None,
                Err(_) => {}
            }
        }
        None
    }
}

/// How bad a simulated link is, one way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinkProfile {
    /// Base delay, seconds.
    pub delay_s: f64,
    /// Standard deviation of the delay, seconds.
    pub jitter_s: f64,
    /// Share of packets lost, on average.
    pub loss: f64,
    /// Losses come in runs of several packets.
    pub bursty: bool,
    /// Share of packets that arrive twice.
    pub repeat: f64,
    /// Share of packets held back so that later ones overtake them.
    pub reorder: f64,
}

impl LinkProfile {
    /// Cable in one house.
    pub const LAN: Self = Self {
        delay_s: 0.001,
        jitter_s: 0.0,
        loss: 0.0,
        bursty: false,
        repeat: 0.0,
        reorder: 0.0,
    };
    /// A good home connection.
    pub const BROADBAND: Self = Self {
        delay_s: 0.020,
        jitter_s: 0.003,
        loss: 0.001,
        ..Self::LAN
    };
    /// A crowded wireless network.
    pub const BAD_WIFI: Self = Self {
        delay_s: 0.040,
        jitter_s: 0.015,
        loss: 0.02,
        bursty: true,
        repeat: 0.005,
        reorder: 0.01,
    };
    /// A phone, or another continent.
    pub const LONG_HAUL: Self = Self {
        delay_s: 0.150,
        jitter_s: 0.030,
        loss: 0.05,
        bursty: true,
        repeat: 0.01,
        reorder: 0.02,
    };
    /// Hardly usable.
    pub const HOSTILE: Self = Self {
        delay_s: 0.250,
        jitter_s: 0.060,
        loss: 0.20,
        bursty: true,
        repeat: 0.05,
        reorder: 0.05,
    };
}

impl LinkProfile {
    /// The profile with this name, as in `bad_wifi`.
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "lan" => Self::LAN,
            "broadband" => Self::BROADBAND,
            "bad_wifi" => Self::BAD_WIFI,
            "long_haul" => Self::LONG_HAUL,
            "hostile" => Self::HOSTILE,
            _ => return None,
        })
    }

    /// What happens to one packet: the delay of each copy that arrives,
    /// seconds; none if it is lost. `in_burst` is the memory of the link.
    fn ways(&self, in_burst: &mut bool, rng: &mut SplitMix64) -> Vec<f64> {
        let lost = if self.bursty {
            // Two states (Gilbert): everything is lost in the bad one.
            let leave = 1.0 / BURST_LEN;
            let enter = leave * self.loss / (1.0 - self.loss);
            let change = rng.next_f64() < if *in_burst { leave } else { enter };
            *in_burst ^= change;
            *in_burst
        } else {
            rng.next_f64() < self.loss
        };
        if lost {
            return Vec::new();
        }
        let copies = 1 + u32::from(rng.next_f64() < self.repeat);
        let mut delay = || {
            let u = rng.next_f64().max(1e-12);
            let v = rng.next_f64() * std::f64::consts::TAU;
            let normal = (-2.0 * u.ln()).sqrt() * v.cos();
            let mut delay = self.delay_s + self.jitter_s * normal.clamp(-2.5, 4.0);
            if rng.next_f64() < self.reorder {
                delay += 0.05;
            }
            delay.max(0.0005)
        };
        (0..copies).map(|_| delay()).collect()
    }
}

/// A real connection made worse, both ways, to try a bad network on one
/// computer. It keeps real time.
#[derive(Debug)]
pub struct Worse<T> {
    inner: T,
    profile: LinkProfile,
    rng: SplitMix64,
    /// Runs of losses on the way out and in.
    in_burst: [bool; 2],
    out: Vec<(Instant, SocketAddr, Vec<u8>)>,
    back: Vec<(Instant, SocketAddr, Vec<u8>)>,
}

impl<T: Transport> Worse<T> {
    /// Sends and receives through `inner` as if the link were like `profile`.
    pub fn new(inner: T, profile: LinkProfile, seed: u64) -> Self {
        Self {
            inner,
            profile,
            rng: SplitMix64::new(seed),
            in_burst: [false; 2],
            out: Vec::new(),
            back: Vec::new(),
        }
    }

    /// Sends what is due.
    fn flush(&mut self, now: Instant) {
        self.out.sort_by_key(|p| p.0);
        let due = self.out.partition_point(|p| p.0 <= now);
        for (_, to, data) in self.out.drain(..due) {
            self.inner.send(to, &data);
        }
    }
}

impl<T: Transport> Transport for Worse<T> {
    fn send(&mut self, to: SocketAddr, data: &[u8]) {
        let now = Instant::now();
        for delay in self.profile.ways(&mut self.in_burst[0], &mut self.rng) {
            let due = now + Duration::from_secs_f64(delay);
            self.out.push((due, to, data.to_vec()));
        }
        self.flush(now);
    }

    fn receive(&mut self) -> Option<(SocketAddr, Vec<u8>)> {
        let now = Instant::now();
        self.flush(now);
        while let Some((from, data)) = self.inner.receive() {
            for delay in self.profile.ways(&mut self.in_burst[1], &mut self.rng) {
                let due = now + Duration::from_secs_f64(delay);
                self.back.push((due, from, data.clone()));
            }
        }
        let next = (self.back.iter().enumerate())
            .filter(|(_, p)| p.0 <= now)
            .min_by_key(|(_, p)| p.0)
            .map(|(i, _)| i)?;
        let (_, from, data) = self.back.swap_remove(next);
        Some((from, data))
    }
}

#[derive(Debug)]
struct InFlight {
    due_s: f64,
    order: u64,
    from: SocketAddr,
    to: SocketAddr,
    data: Vec<u8>,
}

#[derive(Debug)]
struct Network {
    now_s: f64,
    rng: SplitMix64,
    links: HashMap<SocketAddr, LinkProfile>,
    in_burst: HashMap<(SocketAddr, SocketAddr), bool>,
    flying: Vec<InFlight>,
    order: u64,
    bytes_to: HashMap<SocketAddr, u64>,
}

/// A network inside the program with its own clock and seed, so a test gives
/// the same result every time.
#[derive(Debug, Clone)]
pub struct SimNetwork {
    inner: Rc<RefCell<Network>>,
}

impl SimNetwork {
    /// An empty network.
    pub fn new(seed: u64) -> Self {
        Self {
            inner: Rc::new(RefCell::new(Network {
                now_s: 0.0,
                rng: SplitMix64::new(seed),
                links: HashMap::new(),
                in_burst: HashMap::new(),
                flying: Vec::new(),
                order: 0,
                bytes_to: HashMap::new(),
            })),
        }
    }

    /// Adds a machine whose link behaves like `profile`, both ways.
    pub fn endpoint(&self, address: SocketAddr, profile: LinkProfile) -> SimEndpoint {
        self.set_link(address, profile);
        SimEndpoint {
            address,
            net: self.clone(),
        }
    }

    /// Changes a machine's link.
    pub fn set_link(&self, address: SocketAddr, profile: LinkProfile) {
        self.inner.borrow_mut().links.insert(address, profile);
    }

    /// Moves the network's clock on.
    pub fn advance(&self, dt_s: f64) {
        self.inner.borrow_mut().now_s += dt_s;
    }

    /// Bytes sent towards a machine, IPv4 and UDP headers included.
    pub fn bytes_to(&self, address: SocketAddr) -> u64 {
        let net = self.inner.borrow();
        net.bytes_to.get(&address).copied().unwrap_or(0)
    }
}

/// One machine on a [`SimNetwork`].
#[derive(Debug)]
pub struct SimEndpoint {
    address: SocketAddr,
    net: SimNetwork,
}

/// Average length of a run of losses, packets.
const BURST_LEN: f64 = 4.0;

impl Transport for SimEndpoint {
    fn send(&mut self, to: SocketAddr, data: &[u8]) {
        let mut net = self.net.inner.borrow_mut();
        let net = &mut *net;
        *net.bytes_to.entry(to).or_default() += data.len() as u64 + 28;
        // The machine at the end of the worse link sets the conditions.
        let link = |a| net.links.get(a).copied().unwrap_or(LinkProfile::LAN);
        let (a, b) = (link(&self.address), link(&to));
        let p = if a.delay_s >= b.delay_s { a } else { b };

        let bad = net.in_burst.entry((self.address, to)).or_default();
        let ways = p.ways(bad, &mut net.rng);
        if data.len() > MAX_DATAGRAM {
            return;
        }
        for delay in ways {
            net.order += 1;
            net.flying.push(InFlight {
                due_s: net.now_s + delay,
                order: net.order,
                from: self.address,
                to,
                data: data.to_vec(),
            });
        }
    }

    fn receive(&mut self) -> Option<(SocketAddr, Vec<u8>)> {
        let mut net = self.net.inner.borrow_mut();
        let now = net.now_s;
        let next = net
            .flying
            .iter()
            .enumerate()
            .filter(|(_, p)| p.to == self.address && p.due_s <= now)
            .min_by(|(_, a), (_, b)| a.due_s.total_cmp(&b.due_s).then(a.order.cmp(&b.order)))
            .map(|(i, _)| i)?;
        let p = net.flying.swap_remove(next);
        Some((p.from, p.data))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worse_link_delays_and_loses_about_as_much_as_it_says() {
        let p = LinkProfile::BAD_WIFI;
        let (mut bad, mut rng) = (false, SplitMix64::new(3));
        let (mut lost, mut sum, mut came) = (0, 0.0, 0);
        for _ in 0..50_000 {
            let ways = p.ways(&mut bad, &mut rng);
            lost += u32::from(ways.is_empty());
            came += ways.len();
            sum += ways.iter().sum::<f64>();
        }
        let share = f64::from(lost) / 50_000.0;
        assert!((share - p.loss).abs() < 0.006, "{share}");
        let mean = sum / came as f64;
        assert!((mean - p.delay_s).abs() < 0.003, "{mean}");
        assert_eq!(LinkProfile::named("bad_wifi"), Some(p));
        assert_eq!(LinkProfile::named("wire"), None);
    }
}
