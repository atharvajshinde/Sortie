//! Datagram framing: the kinds of packet, the handshake and the header of
//! connected traffic.
//!
//! Handshake: the client's request is answered with a token that only its
//! real address receives, and nothing is stored until the token comes back.
//! Requests are padded, so a reply is never larger than what caused it.

use crate::protocol::{MapInfo, ServerInfo};
use crate::wire::WireError;
use crate::wire::bits::{BitReader, BitWriter};
use crate::wire::seq::Seq;

/// Largest datagram sent or accepted, bytes. Fits the smallest IPv6 path.
pub const MAX_DATAGRAM: usize = 1_200;
/// Handshake packets from clients are at least this long, bytes.
pub const PADDED: usize = 1_000;
/// First four bytes of every packet outside a connection.
const MAGIC: u32 = 0x5452_4F53;
/// Longest player or server name, bytes.
pub const MAX_NAME: u8 = 24;

/// Why a server turned a client away or ended its session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The two sides speak different protocol versions.
    Version,
    /// Aircraft or terrain data differ.
    Content,
    /// Every place is taken.
    Full,
    /// The token was too old or not ours.
    Token,
    /// The server is closing.
    Closing,
    /// Nothing was heard from the other side.
    TimedOut,
    /// The player left.
    Left,
    /// The player was removed by the server's operator or its limits.
    Removed,
    /// The chosen aircraft or loadout is not allowed.
    Loadout,
}

impl Refusal {
    const ALL: [Self; 9] = [
        Self::Version,
        Self::Content,
        Self::Full,
        Self::Token,
        Self::Closing,
        Self::TimedOut,
        Self::Left,
        Self::Removed,
        Self::Loadout,
    ];

    fn write(self, w: &mut BitWriter) {
        let i = Self::ALL.iter().position(|r| *r == self).unwrap_or(0);
        w.uint(i as u64, 8);
    }

    fn read(r: &mut BitReader<'_>) -> Result<Self, WireError> {
        let i = usize::from(r.u8(8)?);
        Self::ALL
            .get(i)
            .copied()
            .ok_or(WireError::Invalid("reason"))
    }

    /// One sentence for the player.
    pub fn sentence(self) -> &'static str {
        match self {
            Self::Version => "The server runs a different version of Sortie.",
            Self::Content => "The server uses different aircraft or map files.",
            Self::Full => "The server is full.",
            Self::Token => "The server did not accept the connection. Try again.",
            Self::Closing => "The server has closed.",
            Self::TimedOut => "No answer from the server.",
            Self::Left => "You left the game.",
            Self::Removed => "The server ended your connection.",
            Self::Loadout => "The server does not allow that loadout.",
        }
    }
}

/// Header and reliability fields of connected traffic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    /// Shared value both sides know from the handshake.
    pub tag: u32,
    /// Number of this packet.
    pub seq: Seq,
    /// Newest packet received from the other side.
    pub ack: Seq,
    /// Bit `i` set: packet `ack - 1 - i` arrived too.
    pub ack_bits: u32,
}

/// Any datagram.
#[derive(Debug, Clone, PartialEq)]
pub enum Packet {
    /// Anyone to server: who are you? `stamp` comes back in the answer.
    Query {
        /// Sender's clock, so that the answer gives the round trip.
        stamp: u32,
    },
    /// Server to anyone.
    Info {
        /// Value from the query.
        stamp: u32,
        /// What the server is running.
        info: ServerInfo,
    },
    /// Client to server, first step.
    Request {
        /// Client's protocol version.
        version: u16,
        /// Client's random number.
        client_salt: u64,
    },
    /// Server to client.
    Challenge {
        /// Echo of the client's number.
        client_salt: u64,
        /// Proves that the client owns its address.
        token: u64,
        /// Server clock when the token was made, seconds.
        issued_s: u32,
    },
    /// Client to server, second step.
    Response {
        /// Client's random number again.
        client_salt: u64,
        /// Token from the challenge.
        token: u64,
        /// Time from the challenge.
        issued_s: u32,
        /// Hash of the flight and map data.
        content: u64,
        /// Player's name.
        name: String,
    },
    /// Server to client: welcome.
    Accepted {
        /// Echo of the client's number.
        client_salt: u64,
        /// Tag for the packets that follow.
        tag: u32,
        /// This player's number.
        player: u8,
        /// Server tick now.
        tick: u32,
        /// The map and light to load.
        map: MapInfo,
    },
    /// Server to client: no.
    Refused {
        /// Echo of the client's number.
        client_salt: u64,
        /// Why.
        reason: Refusal,
    },
    /// Traffic of an open session. The body follows the header.
    Connected(Header, Vec<u8>),
    /// Either side ends the session.
    Goodbye {
        /// The session's tag.
        tag: u32,
        /// Why.
        reason: Refusal,
    },
}

/// Bytes the [`Header`] and packet kind take.
pub const HEADER_BYTES: usize = 13;

impl Packet {
    /// The datagram for this packet.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = BitWriter::new();
        let open = |w: &mut BitWriter, kind: u64| {
            w.uint(kind, 8);
            w.uint(u64::from(MAGIC), 32);
        };
        let mut pad = false;
        match self {
            Self::Connected(h, body) => {
                w.uint(0, 8);
                w.uint(u64::from(h.tag), 32);
                w.uint(u64::from(h.seq.0), 16);
                w.uint(u64::from(h.ack.0), 16);
                w.uint(u64::from(h.ack_bits), 32);
                let mut out = w.finish();
                out.extend_from_slice(body);
                return out;
            }
            Self::Goodbye { tag, reason } => {
                w.uint(1, 8);
                w.uint(u64::from(*tag), 32);
                reason.write(&mut w);
            }
            Self::Query { stamp } => {
                open(&mut w, 2);
                w.uint(u64::from(*stamp), 32);
                pad = true;
            }
            Self::Info { stamp, info } => {
                open(&mut w, 3);
                w.uint(u64::from(*stamp), 32);
                info.write(&mut w);
            }
            Self::Request {
                version,
                client_salt,
            } => {
                open(&mut w, 4);
                w.uint(u64::from(*version), 16);
                w.uint(*client_salt, 64);
                pad = true;
            }
            Self::Challenge {
                client_salt,
                token,
                issued_s,
            } => {
                open(&mut w, 5);
                w.uint(*client_salt, 64);
                w.uint(*token, 64);
                w.uint(u64::from(*issued_s), 32);
            }
            Self::Response {
                client_salt,
                token,
                issued_s,
                content,
                name,
            } => {
                open(&mut w, 6);
                w.uint(*client_salt, 64);
                w.uint(*token, 64);
                w.uint(u64::from(*issued_s), 32);
                w.uint(*content, 64);
                w.text(name, MAX_NAME);
                pad = true;
            }
            Self::Accepted {
                client_salt,
                tag,
                player,
                tick,
                map,
            } => {
                open(&mut w, 7);
                w.uint(*client_salt, 64);
                w.uint(u64::from(*tag), 32);
                w.uint(u64::from(*player), 8);
                w.uint(u64::from(*tick), 32);
                map.write(&mut w);
            }
            Self::Refused {
                client_salt,
                reason,
            } => {
                open(&mut w, 8);
                w.uint(*client_salt, 64);
                reason.write(&mut w);
            }
        }
        let mut out = w.finish();
        if pad {
            out.resize(PADDED, 0);
        }
        out
    }

    /// Reads a datagram.
    pub fn decode(data: &[u8]) -> Result<Self, WireError> {
        if data.len() > MAX_DATAGRAM {
            return Err(WireError::Invalid("size"));
        }
        let mut r = BitReader::new(data);
        let kind = r.u8(8)?;
        if kind == 0 {
            let header = Header {
                tag: r.u32(32)?,
                seq: Seq(r.u16(16)?),
                ack: Seq(r.u16(16)?),
                ack_bits: r.u32(32)?,
            };
            let body = data.get(HEADER_BYTES..).ok_or(WireError::Truncated)?;
            return Ok(Self::Connected(header, body.to_vec()));
        }
        if kind == 1 {
            return Ok(Self::Goodbye {
                tag: r.u32(32)?,
                reason: Refusal::read(&mut r)?,
            });
        }
        if r.u32(32)? != MAGIC {
            return Err(WireError::Invalid("magic"));
        }
        if matches!(kind, 2 | 4 | 6) && data.len() < PADDED {
            return Err(WireError::Invalid("padding"));
        }
        Ok(match kind {
            2 => Self::Query { stamp: r.u32(32)? },
            3 => Self::Info {
                stamp: r.u32(32)?,
                info: ServerInfo::read(&mut r)?,
            },
            4 => Self::Request {
                version: r.u16(16)?,
                client_salt: r.uint(64)?,
            },
            5 => Self::Challenge {
                client_salt: r.uint(64)?,
                token: r.uint(64)?,
                issued_s: r.u32(32)?,
            },
            6 => Self::Response {
                client_salt: r.uint(64)?,
                token: r.uint(64)?,
                issued_s: r.u32(32)?,
                content: r.uint(64)?,
                name: r.text(MAX_NAME)?,
            },
            7 => Self::Accepted {
                client_salt: r.uint(64)?,
                tag: r.u32(32)?,
                player: r.u8(8)?,
                tick: r.u32(32)?,
                map: MapInfo::read(&mut r)?,
            },
            8 => Self::Refused {
                client_salt: r.uint(64)?,
                reason: Refusal::read(&mut r)?,
            },
            _ => return Err(WireError::Invalid("kind")),
        })
    }
}
