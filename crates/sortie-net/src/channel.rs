//! One reliable, ordered message stream over unreliable packets.
//!
//! Messages carry a number. The sender remembers which messages went into
//! which packet; when a packet is acknowledged its messages are done, and a
//! message that is not acknowledged in time goes into a later packet again.

use std::collections::{BTreeMap, VecDeque};

use crate::packet::Header;
use crate::wire::WireError;
use crate::wire::bits::{BitReader, BitWriter};
use crate::wire::seq::Seq;

/// Longest reliable message, bytes.
pub const MAX_MESSAGE: usize = 700;
/// Most messages waiting for an acknowledgement.
const MAX_WAITING: usize = 256;
/// Packets remembered for acknowledgements.
const SENT_KEPT: usize = 256;
/// Most messages put into one packet.
const MAX_PER_PACKET: usize = 31;

#[derive(Debug)]
struct Outgoing {
    id: Seq,
    data: Vec<u8>,
    sent_s: Option<f64>,
}

#[derive(Debug)]
struct Sent {
    seq: Seq,
    at_s: f64,
    acked: bool,
    messages: Vec<Seq>,
}

/// Smoothed round trip and loss, measured from acknowledgements.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinkStats {
    /// Smoothed round trip, seconds.
    pub rtt_s: f64,
    /// Mean deviation of the round trip, seconds.
    pub rtt_var_s: f64,
    /// Share of packets sent that were never acknowledged, smoothed.
    pub loss: f64,
}

/// Both directions of the reliable stream, plus packet acknowledgements.
#[derive(Debug)]
pub struct Channel {
    tag: u32,
    next_packet: Seq,
    sent: VecDeque<Sent>,
    newest_in: Option<Seq>,
    in_bits: u32,
    next_out: Seq,
    waiting: VecDeque<Outgoing>,
    next_in: Seq,
    early: BTreeMap<u16, Vec<u8>>,
    stats: LinkStats,
    measured: bool,
    /// The other side has not confirmed for so long that the queue is full.
    pub overflowed: bool,
}

impl Channel {
    /// A channel for the session with this tag.
    pub fn new(tag: u32) -> Self {
        Self {
            tag,
            next_packet: Seq(1),
            sent: VecDeque::new(),
            newest_in: None,
            in_bits: 0,
            next_out: Seq(0),
            waiting: VecDeque::new(),
            next_in: Seq(0),
            early: BTreeMap::new(),
            stats: LinkStats {
                rtt_s: 0.1,
                rtt_var_s: 0.05,
                loss: 0.0,
            },
            measured: false,
            overflowed: false,
        }
    }

    /// The session's tag.
    pub fn tag(&self) -> u32 {
        self.tag
    }

    /// Round trip and loss.
    pub fn stats(&self) -> LinkStats {
        self.stats
    }

    /// Queues a message; it arrives once, and in order.
    pub fn send(&mut self, data: Vec<u8>) {
        if self.waiting.len() >= MAX_WAITING || data.len() > MAX_MESSAGE {
            self.overflowed = true;
            return;
        }
        self.waiting.push_back(Outgoing {
            id: self.next_out,
            data,
            sent_s: None,
        });
        self.next_out = self.next_out.next();
    }

    /// Messages not confirmed yet.
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    /// Starts the next packet: gives its header and writes the messages that
    /// are due, using at most `budget` bytes of the body.
    pub fn begin(&mut self, now_s: f64, budget: usize, w: &mut BitWriter) -> Header {
        let seq = self.next_packet;
        self.next_packet = seq.next();
        let resend_s = (self.stats.rtt_s + 4.0 * self.stats.rtt_var_s).clamp(0.04, 1.0);
        let mut due = Vec::new();
        let mut bytes = w.byte_len() + 2;
        for m in &mut self.waiting {
            if due.len() == MAX_PER_PACKET {
                break;
            }
            if m.sent_s.is_some_and(|t| now_s - t < resend_s) {
                continue;
            }
            bytes += m.data.len() + 4;
            if bytes > budget {
                break;
            }
            m.sent_s = Some(now_s);
            due.push((m.id, m.data.clone()));
        }
        w.uint(due.len() as u64, 5);
        for (id, data) in &due {
            w.uint(u64::from(id.0), 16);
            w.uint(data.len() as u64, 10);
            w.raw(data);
        }
        self.sent.push_back(Sent {
            seq,
            at_s: now_s,
            acked: false,
            messages: due.into_iter().map(|(id, _)| id).collect(),
        });
        if self.sent.len() > SENT_KEPT {
            self.sent.pop_front();
        }
        Header {
            tag: self.tag,
            seq,
            ack: self.newest_in.unwrap_or(Seq(0)),
            ack_bits: self.in_bits,
        }
    }

    /// Takes in a packet's header. `None` if the packet is a duplicate or too
    /// old to tell, and must be ignored; otherwise whether it is the newest.
    pub fn receive(&mut self, h: &Header, now_s: f64) -> Option<bool> {
        let newest = match self.newest_in {
            None => {
                self.newest_in = Some(h.seq);
                true
            }
            Some(last) => {
                let ahead = i32::from(h.seq.ahead_of(last));
                if ahead > 0 {
                    // The old newest becomes bit `ahead - 1`.
                    self.in_bits = self.in_bits.checked_shl(ahead as u32).unwrap_or(0);
                    if ahead <= 32 {
                        self.in_bits |= 1 << (ahead - 1);
                    }
                    self.newest_in = Some(h.seq);
                    true
                } else {
                    let back = -ahead;
                    if back == 0 || back > 32 {
                        return None;
                    }
                    let bit = 1u32 << (back - 1);
                    if self.in_bits & bit != 0 {
                        return None;
                    }
                    self.in_bits |= bit;
                    false
                }
            }
        };
        self.take_acks(h.ack, h.ack_bits, now_s);
        Some(newest)
    }

    fn take_acks(&mut self, ack: Seq, bits: u32, now_s: f64) {
        for s in &mut self.sent {
            if s.acked {
                continue;
            }
            let back = i32::from(ack.ahead_of(s.seq));
            let hit = back == 0 || ((1..=32).contains(&back) && bits & (1 << (back - 1)) != 0);
            if hit {
                s.acked = true;
                self.waiting.retain(|m| !s.messages.contains(&m.id));
                if back == 0 {
                    let rtt = (now_s - s.at_s).max(0.0);
                    if self.measured {
                        let err = rtt - self.stats.rtt_s;
                        self.stats.rtt_s += err / 8.0;
                        self.stats.rtt_var_s += (err.abs() - self.stats.rtt_var_s) / 4.0;
                    } else {
                        self.measured = true;
                        self.stats.rtt_s = rtt;
                        self.stats.rtt_var_s = rtt / 2.0;
                    }
                }
            }
        }
        // Packets out of the window have had their chance.
        while let Some(s) = self.sent.front() {
            if i32::from(ack.ahead_of(s.seq)) <= 32 {
                break;
            }
            let lost = if s.acked { 0.0 } else { 1.0 };
            self.stats.loss += (lost - self.stats.loss) / 100.0;
            self.sent.pop_front();
        }
    }

    /// Reads the messages at the start of a packet body and returns those
    /// that are next in order.
    pub fn read_messages(&mut self, r: &mut BitReader<'_>) -> Result<Vec<Vec<u8>>, WireError> {
        let count = r.u8(5)?;
        for _ in 0..count {
            let id = Seq(r.u16(16)?);
            let len = usize::from(r.u16(10)?);
            if len > MAX_MESSAGE {
                return Err(WireError::Invalid("message length"));
            }
            let data = r.raw(len)?;
            let ahead = id.ahead_of(self.next_in);
            if (0..MAX_WAITING as i16).contains(&ahead) {
                self.early.insert(id.0, data);
            }
        }
        let mut ready = Vec::new();
        while let Some(data) = self.early.remove(&self.next_in.0) {
            ready.push(data);
            self.next_in = self.next_in.next();
        }
        Ok(ready)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sortie_core::rng::SplitMix64;

    fn packet(c: &mut Channel, now_s: f64) -> (Header, Vec<u8>) {
        let mut w = BitWriter::new();
        let h = c.begin(now_s, 1_100, &mut w);
        (h, w.finish())
    }

    /// Two channels over a link that loses, repeats and reorders packets.
    fn run(seed: u64, loss: f64) {
        let mut rng = SplitMix64::new(seed);
        let (mut a, mut b) = (Channel::new(1), Channel::new(1));
        let mut wire: Vec<(f64, bool, Header, Vec<u8>)> = Vec::new();
        let mut got = [Vec::new(), Vec::new()];
        let mut queued = 0u32;
        let mut now = 0.0;
        for step in 0..12_000 {
            now += 1.0 / 60.0;
            if step < 9_000 && step % 3 == 0 {
                a.send(queued.to_le_bytes().to_vec());
                b.send(queued.to_le_bytes().to_vec());
                queued += 1;
            }
            for to_b in [true, false] {
                let (h, body) = packet(if to_b { &mut a } else { &mut b }, now);
                for _ in 0..1 + u32::from(rng.next_f64() < 0.05) {
                    if rng.next_f64() >= loss {
                        let late = now + rng.range_f64(0.02, 0.12);
                        wire.push((late, to_b, h, body.clone()));
                    }
                }
            }
            let (due, rest) = wire.into_iter().partition(|p| p.0 <= now);
            wire = rest;
            for (_, to_b, h, body) in due {
                let c = if to_b { &mut b } else { &mut a };
                if c.receive(&h, now).is_some() {
                    let msgs = c.read_messages(&mut BitReader::new(&body)).expect("valid");
                    for m in msgs {
                        let n = u32::from_le_bytes(m.try_into().expect("four bytes"));
                        got[usize::from(to_b)].push(n);
                    }
                }
            }
        }
        let want: Vec<u32> = (0..queued).collect();
        assert_eq!(got[0], want, "to a, loss {loss}");
        assert_eq!(got[1], want, "to b, loss {loss}");
        assert_eq!(a.waiting(), 0);
        assert!((a.stats().loss - loss).abs() < 0.25);
        assert!((0.03..0.3).contains(&a.stats().rtt_s), "{:?}", a.stats());
    }

    #[test]
    fn messages_arrive_once_and_in_order() {
        for (seed, loss) in [(1, 0.0), (2, 0.05), (3, 0.2), (4, 0.4)] {
            run(seed, loss);
        }
    }

    #[test]
    fn a_peer_that_never_answers_overflows() {
        let mut c = Channel::new(1);
        for _ in 0..300 {
            c.send(vec![0; 8]);
        }
        assert!(c.overflowed);
    }

    #[test]
    fn repeated_packets_are_ignored() {
        let mut a = Channel::new(1);
        let mut b = Channel::new(1);
        let (h, _) = packet(&mut a, 0.0);
        assert_eq!(b.receive(&h, 0.0), Some(true));
        assert_eq!(b.receive(&h, 0.0), None);
        let (h2, _) = packet(&mut a, 0.0);
        let (h3, _) = packet(&mut a, 0.0);
        assert_eq!(b.receive(&h3, 0.0), Some(true));
        assert_eq!(b.receive(&h2, 0.0), Some(false));
        assert_eq!(b.receive(&h2, 0.0), None);
        assert_eq!(b.receive(&h, 0.0), None);
    }
}
