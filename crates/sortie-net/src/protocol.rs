//! What client and server say to each other, apart from the fast state in
//! [`crate::command`] and [`crate::snapshot`].

use glam::DVec3;
use sortie_core::ships::{Harm, Sinking};
use sortie_core::sky_state::Weather;
use sortie_sim::aircraft::{AircraftSpec, AircraftState, START_FUEL_FRACTION};
use sortie_sim::frames;
use sortie_sim::wind::{Wind, WindLevel};

use crate::cockpit::Moves;
use crate::fleet::JET_BITS;
use crate::packet::MAX_NAME;
use crate::wire::WireError;
use crate::wire::bits::{BitReader, BitWriter};
use crate::wire::quant::Signed;

/// Changes with every change to the bytes on the wire or to how an aircraft
/// flies, because the client works out its own flight ahead of the server, or
/// to the height of the ground, or to what a radar sees, because the client
/// works out its own display.
pub const PROTOCOL_VERSION: u16 = 14;
/// Bits for a loadout index in an aircraft's `stores.ron`.
pub const LOADOUT_BITS: u32 = 4;
/// Port used when none is given.
pub const DEFAULT_PORT: u16 = 47_600;
/// Longest chat line, bytes.
pub const MAX_CHAT: u8 = 120;
/// Longest livery id, bytes.
pub const MAX_LIVERY: u8 = 16;
/// The livery of every pilot who asks for no other.
pub const STANDARD: &str = "standard";
/// Longest folder or file name of a map or sky, bytes.
const MAX_ID: u8 = 24;
/// Most human players in one game.
pub const MAX_PLAYERS: usize = 16;
/// Most entries on the score board: players and AI pilots.
pub const MAX_ROSTER: usize = 40;

/// World positions, 1/64 m over 131 km.
pub const POS: Signed = Signed {
    bits: 24,
    per_unit: 64.0,
};

/// Places on a ship, 1/8 m over 128 m.
const ON_SHIP: Signed = Signed {
    bits: 11,
    per_unit: 8.0,
};

/// Who fights whom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Everybody against everybody.
    FreeForAll,
    /// Blue against red.
    Teams,
    /// Two players, head to head.
    Duel,
}

impl Mode {
    /// Every mode, in menu order.
    pub const ALL: [Self; 3] = [Self::FreeForAll, Self::Teams, Self::Duel];

    /// Name on screen.
    pub fn label(self) -> &'static str {
        match self {
            Self::FreeForAll => "Free for all",
            Self::Teams => "Teams",
            Self::Duel => "Duel",
        }
    }

    fn write(self, w: &mut BitWriter) {
        let i = Self::ALL.iter().position(|m| *m == self).unwrap_or(0);
        w.uint(i as u64, 2);
    }

    fn read(r: &mut BitReader<'_>) -> Result<Self, WireError> {
        let i = usize::from(r.u8(2)?);
        Self::ALL.get(i).copied().ok_or(WireError::Invalid("mode"))
    }
}

/// Where players begin, and begin again after a loss. AI pilots always begin
/// in the air.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Start {
    /// In the air, near the fight.
    #[default]
    Air,
    /// On the runway with the engine running.
    Runway,
}

impl Start {
    /// Every start, in menu order.
    pub const ALL: [Self; 2] = [Self::Air, Self::Runway];

    /// Name on screen.
    pub fn label(self) -> &'static str {
        match self {
            Self::Air => "In the air",
            Self::Runway => "On the runway",
        }
    }
}

/// A side. In a free for all it only separates people from AI pilots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// Blue.
    Blue,
    /// Red.
    Red,
}

impl Side {
    /// The other one.
    pub fn other(self) -> Self {
        match self {
            Self::Blue => Self::Red,
            Self::Red => Self::Blue,
        }
    }
}

/// What a client needs in order to load the same world.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapInfo {
    /// Folder in `data/terrain`.
    pub theatre: String,
    /// File in `data/sky`, without its ending.
    pub sky: String,
    /// The low clouds, which hide jets.
    pub weather: Weather,
    /// Rules of the game.
    pub mode: Mode,
    /// Shots that end a round.
    pub score_limit: u16,
    /// Seed of the session.
    pub seed: u64,
    /// How much the air moves.
    pub wind: WindLevel,
    /// Where players begin.
    pub start: Start,
}

impl MapInfo {
    /// The moving air, the same for the server and every client.
    pub fn air(&self) -> Wind {
        Wind::new(self.wind, self.seed)
    }

    pub(crate) fn write(&self, w: &mut BitWriter) {
        w.text(&self.theatre, MAX_ID);
        w.text(&self.sky, MAX_ID);
        let i = Weather::ALL.iter().position(|k| *k == self.weather);
        w.uint(i.unwrap_or(0) as u64, 3);
        self.mode.write(w);
        w.uint(u64::from(self.score_limit), 16);
        w.uint(self.seed, 64);
        let i = WindLevel::ALL.iter().position(|l| *l == self.wind);
        w.uint(i.unwrap_or(0) as u64, 2);
        w.flag(self.start == Start::Runway);
    }

    pub(crate) fn read(r: &mut BitReader<'_>) -> Result<Self, WireError> {
        let id = |r: &mut BitReader<'_>| -> Result<String, WireError> {
            let s = r.text(MAX_ID)?;
            // These become file names on the client.
            let ok = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
            if s.is_empty() || !s.chars().all(ok) {
                return Err(WireError::Invalid("map name"));
            }
            Ok(s)
        };
        Ok(Self {
            theatre: id(r)?,
            sky: id(r)?,
            weather: *Weather::ALL
                .get(r.uint(3)? as usize)
                .ok_or(WireError::Invalid("weather"))?,
            mode: Mode::read(r)?,
            score_limit: r.u16(16)?,
            seed: r.uint(64)?,
            wind: *WindLevel::ALL
                .get(usize::from(r.u8(2)?))
                .ok_or(WireError::Invalid("wind"))?,
            start: if r.flag()? { Start::Runway } else { Start::Air },
        })
    }
}

/// Answer to a query, for a list of servers. Its bytes stay as they are in every
/// version, so that programs of other versions can say why they cannot join.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerInfo {
    /// Protocol the server speaks.
    pub version: u16,
    /// Name its owner gave it.
    pub name: String,
    /// Folder name of its map.
    pub theatre: String,
    /// Rules of the game.
    pub mode: Mode,
    /// People flying.
    pub players: u8,
    /// Places for people.
    pub places: u8,
    /// AI pilots.
    pub bots: u8,
}

impl ServerInfo {
    pub(crate) fn write(&self, w: &mut BitWriter) {
        w.uint(u64::from(self.version), 16);
        w.text(&self.name, MAX_NAME);
        w.text(&self.theatre, MAX_ID);
        self.mode.write(w);
        for n in [self.players, self.places, self.bots] {
            w.uint(u64::from(n), 8);
        }
    }

    pub(crate) fn read(r: &mut BitReader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            version: r.u16(16)?,
            name: clean(&r.text(MAX_NAME)?),
            theatre: clean(&r.text(MAX_ID)?),
            mode: Mode::read(r)?,
            players: r.u8(8)?,
            places: r.u8(8)?,
            bots: r.u8(8)?,
        })
    }
}

/// Takes control characters out of text that will be shown or logged.
pub fn clean(text: &str) -> String {
    let kept: String = text.chars().filter(|c| !c.is_control()).collect();
    kept.trim().to_owned()
}

/// A livery id as it may come from another machine: only the characters that
/// ids are made of.
fn livery_id(text: &str) -> String {
    let plain = |c: &char| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_');
    text.chars().filter(plain).collect()
}

/// The liveries in a roster, each written once: with the name in every line a
/// full roster would not fit into one message.
struct LiveryTable(Vec<String>);

impl LiveryTable {
    /// Bits of a place in the table. 0 is the standard paint.
    const BITS: u32 = 3;
    /// Most bytes of ids. A livery beyond them is shown as the standard one.
    const MAX_BYTES: usize = 64;

    fn of(list: &[RosterEntry]) -> Self {
        let mut ids: Vec<String> = Vec::new();
        let mut bytes = 0;
        for id in list.iter().map(|e| &e.livery) {
            let room = ids.len() + 1 < 1 << Self::BITS && bytes + id.len() < Self::MAX_BYTES;
            if room && id != STANDARD && !id.is_empty() && !ids.contains(id) {
                bytes += id.len() + 1;
                ids.push(id.clone());
            }
        }
        Self(ids)
    }

    fn write(&self, w: &mut BitWriter) {
        w.uint(self.0.len() as u64, Self::BITS);
        for id in &self.0 {
            w.text(id, MAX_LIVERY);
        }
    }

    fn read(r: &mut BitReader<'_>) -> Result<Self, WireError> {
        let n = r.u8(Self::BITS)?;
        let id = |_| Ok(livery_id(&r.text(MAX_LIVERY)?));
        (0..n).map(id).collect::<Result<_, _>>().map(Self)
    }

    fn place(&self, id: &str) -> u64 {
        let at = self.0.iter().position(|i| i == id);
        at.map_or(0, |i| i as u64 + 1)
    }

    fn at(&self, place: u8) -> String {
        let id = usize::from(place)
            .checked_sub(1)
            .and_then(|i| self.0.get(i));
        id.map_or(STANDARD, String::as_str).to_owned()
    }
}

/// What brought an aircraft down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// 20 mm cannon.
    Gun,
    /// Air-to-air missile.
    Missile,
    /// The ground, without help.
    Crash,
    /// Free-fall bomb blast.
    Bomb,
}

/// One line of the score board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RosterEntry {
    /// Player number, or a number from [`MAX_PLAYERS`] up for an AI pilot.
    pub player: u8,
    /// Name.
    pub name: String,
    /// Side.
    pub side: Side,
    /// Entity of the aircraft flown now, 0 if none.
    pub aircraft: u16,
    /// Kind of jet, a place in [`crate::fleet::ONLINE_JETS`].
    pub jet: u8,
    /// Loadout index in the jet's `stores.ron`.
    pub loadout: u8,
    /// Livery id, which this copy of the game may not know.
    pub livery: String,
    /// Aircraft shot down.
    pub kills: u16,
    /// Aircraft lost.
    pub deaths: u16,
    /// Round trip, milliseconds.
    pub ping_ms: u16,
}

/// Where a new aircraft appears. Server and client make the same aircraft
/// from it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpawnPlace {
    /// Its centre in the air, or the ground under it on a runway, NED metres.
    pub pos_ned_m: DVec3,
    /// Heading, radians.
    pub heading_rad: f64,
    /// Speed, m/s.
    pub speed_mps: f64,
    /// Whether it stands on its wheels or flies.
    pub start: Start,
}

impl SpawnPlace {
    /// The new aircraft, before its loadout is hung on.
    pub fn aircraft(&self, spec: &AircraftSpec) -> AircraftState {
        match self.start {
            Start::Air => AircraftState::airborne(
                spec,
                self.pos_ned_m,
                self.heading_rad,
                self.speed_mps,
                START_FUEL_FRACTION,
                SPAWN_THROTTLE,
            ),
            Start::Runway => {
                let at = frames::ned_to_render_pos(self.pos_ned_m);
                AircraftState::on_runway(
                    spec,
                    at.x,
                    at.z,
                    at.y,
                    self.heading_rad,
                    START_FUEL_FRACTION,
                )
            }
        }
    }
}

/// Throttle of a jet that appears in the air.
const SPAWN_THROTTLE: f64 = 0.78;

/// Reliable messages from the server.
#[derive(Debug, Clone, PartialEq)]
pub enum ServerMessage {
    /// The whole score board.
    Roster(Vec<RosterEntry>),
    /// Your new aircraft. Your clock keeps running; fly it from this tick.
    Spawned {
        /// Entity of the aircraft.
        aircraft: u16,
        /// Server tick at which it appears.
        tick: u32,
        /// Where and how it appears.
        place: SpawnPlace,
    },
    /// You hit something.
    Hit {
        /// What was hit.
        target: u16,
        /// Rounds that struck since the last such message.
        rounds: u8,
        /// Where, NED metres.
        pos_ned_m: DVec3,
    },
    /// An aircraft was lost.
    Kill {
        /// Player number of the pilot who lost it.
        victim: u8,
        /// Player number of the pilot credited, if any.
        killer: Option<u8>,
        /// How.
        cause: Cause,
        /// Where, NED metres.
        pos_ned_m: DVec3,
    },
    /// Something exploded without bringing an aircraft down.
    Burst {
        /// Where, NED metres.
        pos_ned_m: DVec3,
        /// True for a bomb blast, false for a missile warhead.
        bomb: bool,
    },
    /// An aircraft dropped a flare.
    Flare {
        /// Which aircraft.
        aircraft: u16,
    },
    /// A line of chat.
    Chat {
        /// Who wrote it; `None` is the server.
        from: Option<u8>,
        /// The text.
        text: String,
    },
    /// A round is over, or a new one starts.
    Round {
        /// True while the round runs.
        running: bool,
        /// Player number or, with teams, 0 for blue and 1 for red.
        winner: Option<u8>,
    },
    /// What a ship has suffered. Where it is follows from the clock.
    Ship {
        /// Its place in the map's list.
        ship: u8,
        /// Everything that happened to it so far.
        harm: Harm,
    },
    /// The ground crew has filled, armed and repaired your aircraft.
    Serviced,
}

/// Reliable messages from a client.
#[derive(Debug, Clone, PartialEq)]
pub enum ClientMessage {
    /// Loading is done; put me into the game.
    Ready {
        /// Kind of jet, a place in [`crate::fleet::ONLINE_JETS`].
        jet: u8,
        /// Loadout index in the jet's `stores.ron`.
        loadout: u8,
        /// Livery id to show the others.
        livery: String,
    },
    /// Give up this aircraft and start again.
    Respawn,
    /// A line of chat.
    Chat(String),
    /// Something in the cockpit was moved.
    Moves(Moves),
}

fn write_player(w: &mut BitWriter, p: Option<u8>) {
    w.uint(u64::from(p.map_or(255, |p| p.min(254))), 8);
}

fn read_player(r: &mut BitReader<'_>) -> Result<Option<u8>, WireError> {
    Ok(Some(r.u8(8)?).filter(|p| *p != 255))
}

fn read_harm(r: &mut BitReader<'_>) -> Result<Harm, WireError> {
    let health = r.f64()?;
    let fire = r.flag()?;
    let (fire_m, fire_s) = if fire {
        let at = ON_SHIP.read3(r)?.as_vec3().to_array();
        (Some(at), r.f64()?)
    } else {
        (None, 0.0)
    };
    let sinking = if r.flag()? {
        Some(Sinking {
            at_s: r.f64()?,
            to_port: r.flag()?,
        })
    } else {
        None
    };
    let sane = (0.0..=1.0).contains(&health)
        && fire_s.is_finite()
        && sinking.is_none_or(|s| s.at_s.is_finite());
    let harm = Harm {
        health,
        fire_m,
        fire_s,
        sinking,
    };
    sane.then_some(harm).ok_or(WireError::Invalid("ship"))
}

impl ServerMessage {
    /// Bytes of the message.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = BitWriter::new();
        match self {
            Self::Roster(list) => {
                w.uint(0, 4);
                let n = list.len().min(MAX_ROSTER);
                w.uint(n as u64, 6);
                let worn = LiveryTable::of(&list[..n]);
                worn.write(&mut w);
                for e in &list[..n] {
                    w.uint(u64::from(e.player), 8);
                    w.text(&e.name, 12);
                    w.flag(e.side == Side::Red);
                    w.uint(u64::from(e.jet), JET_BITS);
                    w.uint(u64::from(e.loadout & 0x0f), LOADOUT_BITS);
                    w.uint(worn.place(&e.livery), LiveryTable::BITS);
                    for v in [e.aircraft, e.kills, e.deaths] {
                        w.uint(u64::from(v), 16);
                    }
                    w.uint(u64::from(e.ping_ms.min(1_023)), 10);
                }
            }
            Self::Spawned {
                aircraft,
                tick,
                place,
            } => {
                w.uint(1, 4);
                w.uint(u64::from(*aircraft), 16);
                w.uint(u64::from(*tick), 32);
                for v in place.pos_ned_m.to_array() {
                    w.f64(v);
                }
                w.f64(place.heading_rad);
                w.f64(place.speed_mps);
                w.flag(place.start == Start::Runway);
            }
            Self::Hit {
                target,
                rounds,
                pos_ned_m,
            } => {
                w.uint(2, 4);
                w.uint(u64::from(*target), 16);
                w.uint(u64::from(*rounds), 8);
                POS.write3(&mut w, *pos_ned_m);
            }
            Self::Kill {
                victim,
                killer,
                cause,
                pos_ned_m,
            } => {
                w.uint(3, 4);
                w.uint(u64::from(*victim), 8);
                write_player(&mut w, *killer);
                w.uint(*cause as u64, 2);
                POS.write3(&mut w, *pos_ned_m);
            }
            Self::Burst { pos_ned_m, bomb } => {
                w.uint(4, 4);
                POS.write3(&mut w, *pos_ned_m);
                w.flag(*bomb);
            }
            Self::Flare { aircraft } => {
                w.uint(5, 4);
                w.uint(u64::from(*aircraft), 16);
            }
            Self::Chat { from, text } => {
                w.uint(6, 4);
                write_player(&mut w, *from);
                w.text(text, MAX_CHAT);
            }
            Self::Round { running, winner } => {
                w.uint(7, 4);
                w.flag(*running);
                write_player(&mut w, *winner);
            }
            Self::Ship { ship, harm } => {
                w.uint(8, 4);
                w.uint(u64::from(*ship), 8);
                w.f64(harm.health);
                w.flag(harm.fire_m.is_some());
                if let Some(at) = harm.fire_m {
                    ON_SHIP.write3(&mut w, DVec3::from(at.map(f64::from)));
                    w.f64(harm.fire_s);
                }
                w.flag(harm.sinking.is_some());
                if let Some(s) = harm.sinking {
                    w.f64(s.at_s);
                    w.flag(s.to_port);
                }
            }
            Self::Serviced => w.uint(9, 4),
        }
        w.finish()
    }

    /// Reads a message.
    pub fn decode(data: &[u8]) -> Result<Self, WireError> {
        let r = &mut BitReader::new(data);
        Ok(match r.u8(4)? {
            0 => {
                let n = usize::from(r.u8(6)?);
                if n > MAX_ROSTER {
                    return Err(WireError::Invalid("roster length"));
                }
                let worn = LiveryTable::read(r)?;
                let mut list = Vec::with_capacity(n);
                for _ in 0..n {
                    list.push(RosterEntry {
                        player: r.u8(8)?,
                        name: clean(&r.text(12)?),
                        side: if r.flag()? { Side::Red } else { Side::Blue },
                        jet: r.u8(JET_BITS)?,
                        loadout: r.u8(LOADOUT_BITS)?,
                        livery: worn.at(r.u8(LiveryTable::BITS)?),
                        aircraft: r.u16(16)?,
                        kills: r.u16(16)?,
                        deaths: r.u16(16)?,
                        ping_ms: r.u16(10)?,
                    });
                }
                Self::Roster(list)
            }
            1 => Self::Spawned {
                aircraft: r.u16(16)?,
                tick: r.u32(32)?,
                place: SpawnPlace {
                    pos_ned_m: DVec3::new(r.f64()?, r.f64()?, r.f64()?),
                    heading_rad: r.f64()?,
                    speed_mps: r.f64()?,
                    start: if r.flag()? { Start::Runway } else { Start::Air },
                },
            },
            2 => Self::Hit {
                target: r.u16(16)?,
                rounds: r.u8(8)?,
                pos_ned_m: POS.read3(r)?,
            },
            3 => Self::Kill {
                victim: r.u8(8)?,
                killer: read_player(r)?,
                cause: match r.u8(2)? {
                    0 => Cause::Gun,
                    1 => Cause::Missile,
                    2 => Cause::Crash,
                    3 => Cause::Bomb,
                    _ => return Err(WireError::Invalid("cause")),
                },
                pos_ned_m: POS.read3(r)?,
            },
            4 => Self::Burst {
                pos_ned_m: POS.read3(r)?,
                bomb: r.flag()?,
            },
            5 => Self::Flare {
                aircraft: r.u16(16)?,
            },
            6 => Self::Chat {
                from: read_player(r)?,
                text: clean(&r.text(MAX_CHAT)?),
            },
            7 => Self::Round {
                running: r.flag()?,
                winner: read_player(r)?,
            },
            8 => Self::Ship {
                ship: r.u8(8)?,
                harm: read_harm(r)?,
            },
            9 => Self::Serviced,
            _ => return Err(WireError::Invalid("server message")),
        })
    }
}

impl ClientMessage {
    /// Bytes of the message.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = BitWriter::new();
        match self {
            Self::Ready {
                jet,
                loadout,
                livery,
            } => {
                w.uint(0, 4);
                w.uint(u64::from(*jet), JET_BITS);
                w.uint(u64::from(*loadout & 0x0f), LOADOUT_BITS);
                w.text(livery, MAX_LIVERY);
            }
            Self::Respawn => w.uint(1, 4),
            Self::Chat(text) => {
                w.uint(2, 4);
                w.text(text, MAX_CHAT);
            }
            Self::Moves(m) => {
                w.uint(3, 4);
                m.write(&mut w);
            }
        }
        w.finish()
    }

    /// Reads a message.
    pub fn decode(data: &[u8]) -> Result<Self, WireError> {
        let r = &mut BitReader::new(data);
        Ok(match r.u8(4)? {
            0 => Self::Ready {
                jet: r.u8(JET_BITS)?,
                loadout: r.u8(LOADOUT_BITS)?,
                livery: livery_id(&r.text(MAX_LIVERY)?),
            },
            1 => Self::Respawn,
            2 => Self::Chat(clean(&r.text(MAX_CHAT)?)),
            3 => Self::Moves(Moves::read(r)?),
            _ => return Err(WireError::Invalid("client message")),
        })
    }
}

/// FNV-1a over the contents of `files`, so that two machines can tell whether
/// they fly the same aircraft over the same ground.
pub fn content_hash(files: &[std::path::PathBuf]) -> std::io::Result<u64> {
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    for f in files {
        for b in std::fs::read(f)? {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        h = (h ^ 0xff).wrapping_mul(0x0100_0000_01b3);
    }
    Ok(h)
}
