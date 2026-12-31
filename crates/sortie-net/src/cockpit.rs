//! What pilots do with the switches of their own jet, and what the server
//! answers about its systems.
//!
//! A client sends each move once, reliably, with the tick from which it
//! counts. Client and server run the same systems with it. A few times a
//! second, and at once when something breaks, the server sends how the systems
//! really are, so a move that came late leaves no lasting difference.

use std::collections::VecDeque;

use sortie_sim::aircraft::{AircraftState, ControlInputs};
use sortie_sim::systems::exchange::{Courier, MOST_BITS, MOST_NUMBERS, exchange};
use sortie_sim::systems::{Panel, Switch, SystemsState};

use crate::wire::WireError;
use crate::wire::bits::{BitReader, BitWriter};

/// Most moves in one message.
pub const MAX_MOVES: usize = 64;
/// Moves that a server keeps for later.
const MAX_WAITING: usize = 2_048;
/// A move for a tick farther ahead than this is carried out now.
const FAR_TICKS: u32 = 240;
const SWITCH_BITS: u32 = 9;
const _: () = assert!(Switch::ALL.len() <= 1 << SWITCH_BITS);

/// Where the autopilot may fly, which the pilot's own navigation says.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Aims {
    /// Steerpoint, metres north and east.
    pub steer_to_m: Option<(f64, f64)>,
    /// Heading that is set, radians.
    pub heading_rad: Option<f64>,
    /// Height above ground at which to warn, m.
    pub low_m: Option<f64>,
}

impl Aims {
    /// Those of a jet.
    pub fn of(s: &AircraftState) -> Self {
        let f = &s.systems.flight;
        Self {
            steer_to_m: f.steer_to,
            heading_rad: f.heading_set,
            low_m: f.low_set_m,
        }
    }

    /// Gives them to a jet.
    pub fn put(&self, s: &mut AircraftState) {
        let f = &mut s.systems.flight;
        (f.steer_to, f.heading_set, f.low_set_m) = (self.steer_to_m, self.heading_rad, self.low_m);
    }

    /// Whether an autopilot would fly the same with both.
    pub fn like(&self, other: &Self) -> bool {
        let near = |a: Option<f64>, b: Option<f64>, by: f64| match (a, b) {
            (Some(a), Some(b)) => (a - b).abs() <= by,
            (a, b) => a.is_none() && b.is_none(),
        };
        near(
            self.steer_to_m.map(|s| s.0),
            other.steer_to_m.map(|s| s.0),
            10.0,
        ) && near(
            self.steer_to_m.map(|s| s.1),
            other.steer_to_m.map(|s| s.1),
            10.0,
        ) && near(self.heading_rad, other.heading_rad, 1e-6)
            && near(self.low_m, other.low_m, 0.5)
    }

    pub(crate) fn write(&self, w: &mut BitWriter) {
        for v in [
            self.steer_to_m.map(|s| s.0),
            self.steer_to_m.map(|s| s.1),
            self.heading_rad,
            self.low_m,
        ] {
            w.flag(v.is_some());
            if let Some(v) = v {
                w.f64(v);
            }
        }
    }

    pub(crate) fn read(r: &mut BitReader<'_>) -> Result<Self, WireError> {
        let mut next = || Ok::<_, WireError>(if r.flag()? { Some(r.f64()?) } else { None });
        let (north, east) = (next()?, next()?);
        Ok(Self {
            steer_to_m: north.zip(east),
            heading_rad: next()?,
            low_m: next()?,
        })
    }
}

/// What a pilot did at one tick.
#[derive(Debug, Clone, PartialEq)]
pub struct Moves {
    /// The first command that these count for.
    pub tick: u32,
    /// Which aircraft they are for, see [`crate::command::life_of`].
    pub life: u8,
    /// Switches and where they stand now.
    pub switches: Vec<(Switch, u8)>,
    /// New aims, if they have changed.
    pub aims: Option<Aims>,
}

impl Moves {
    pub(crate) fn write(&self, w: &mut BitWriter) {
        w.uint(u64::from(self.tick), 32);
        w.uint(u64::from(self.life), 5);
        let list = &self.switches[..self.switches.len().min(MAX_MOVES)];
        w.uint(list.len() as u64, 7);
        for (s, at) in list {
            w.uint(s.index() as u64, SWITCH_BITS);
            w.uint(u64::from(*at), 8);
        }
        w.flag(self.aims.is_some());
        if let Some(a) = &self.aims {
            a.write(w);
        }
    }

    pub(crate) fn read(r: &mut BitReader<'_>) -> Result<Self, WireError> {
        let tick = r.u32(32)?;
        let life = r.u8(5)?;
        let n = r.u8(7)?;
        if usize::from(n) > MAX_MOVES {
            return Err(WireError::Invalid("moves"));
        }
        let mut switches = Vec::with_capacity(usize::from(n));
        for _ in 0..n {
            let i = usize::from(r.u16(SWITCH_BITS)?);
            let s = *Switch::ALL.get(i).ok_or(WireError::Invalid("switch"))?;
            let at = r.u8(8)?;
            if !s.can_be(at) {
                return Err(WireError::Invalid("place of a switch"));
            }
            switches.push((s, at));
        }
        let aims = if r.flag()? {
            Some(Aims::read(r)?)
        } else {
            None
        };
        Ok(Self {
            tick,
            life,
            switches,
            aims,
        })
    }
}

/// The controls of a tick with the whole cockpit behind them. The parking
/// brake comes with the command itself, which says how a new jet stands.
pub fn with_panel(inputs: ControlInputs, panel: &Panel) -> ControlInputs {
    let held = inputs.panel.on(Switch::ParkingBrake);
    let mut panel = *panel;
    panel.turn(Switch::ParkingBrake, held);
    ControlInputs { panel, ..inputs }
}

/// The client's side: what the server has been told.
#[derive(Debug, Clone, Default)]
pub struct Told {
    panel: Panel,
    aims: Aims,
}

impl Told {
    /// What to send so that the server knows this cockpit.
    pub fn news(&mut self, tick: u32, life: u8, panel: &Panel, aims: &Aims) -> Vec<Moves> {
        let mut all: Vec<(Switch, u8)> = panel.moved_since(&self.panel).collect();
        // It goes with every command.
        all.retain(|m| m.0 != Switch::ParkingBrake);
        let mut aims = (!aims.like(&self.aims)).then_some(*aims);
        self.panel = *panel;
        self.aims = aims.unwrap_or(self.aims);
        let mut out = Vec::new();
        while !all.is_empty() || aims.is_some() {
            let rest = all.split_off(all.len().min(MAX_MOVES));
            out.push(Moves {
                tick,
                life,
                switches: std::mem::replace(&mut all, rest),
                aims: aims.take(),
            });
        }
        out
    }

    /// The aims that both sides fly with.
    pub fn aims(&self) -> Aims {
        self.aims
    }
}

/// The server's side: the cockpit of a pilot, as far as it is known.
#[derive(Debug, Default)]
pub struct Seat {
    /// Where the switches stand.
    pub panel: Panel,
    /// Where the autopilot may fly.
    pub aims: Aims,
    waiting: VecDeque<Moves>,
}

impl Seat {
    /// Takes what a client has sent. False if it sends far too much.
    pub fn hear(&mut self, m: Moves) -> bool {
        self.waiting.push_back(m);
        self.waiting.len() <= MAX_WAITING
    }

    /// Carries out what counts from this tick or before. A switch that moved
    /// twice moves again only in the next tick, so that no press gets lost
    /// when both parts of it come late.
    pub fn step(&mut self, tick: u32, life: u8) {
        let mut moved: Vec<Switch> = Vec::new();
        while let Some(m) = self.waiting.front() {
            if m.life == life {
                if m.tick > tick && m.tick - tick < FAR_TICKS {
                    return;
                }
                if m.switches.iter().any(|(s, _)| moved.contains(s)) {
                    return;
                }
                self.aims = m.aims.unwrap_or(self.aims);
                for (s, at) in &m.switches {
                    self.panel.set(*s, *at);
                    moved.push(*s);
                }
            }
            self.waiting.pop_front();
        }
    }
}

/// How the systems of a jet are, at one tick.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SystemsRecord {
    /// Numbers and words in the order of [`exchange`].
    values: Vec<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Value {
    Number(f32),
    Bits(u64, u32),
}

/// Notes everything.
struct Take(Vec<Value>);

impl Courier for Take {
    fn num(&mut self, v: &mut f64, _: f64) {
        self.0.push(Value::Number(*v as f32));
    }

    fn bits(&mut self, v: &mut u64, bits: u32) {
        self.0.push(Value::Bits(*v, bits));
    }
}

/// Puts everything into a state again.
struct Give<'a>(std::slice::Iter<'a, Value>);

impl Courier for Give<'_> {
    fn num(&mut self, v: &mut f64, _: f64) {
        if let Some(Value::Number(n)) = self.0.next() {
            *v = f64::from(*n);
        }
    }

    fn bits(&mut self, v: &mut u64, _: u32) {
        if let Some(Value::Bits(n, _)) = self.0.next() {
            *v = *n;
        }
    }
}

/// Looks for a difference.
struct Compare<'a> {
    values: std::slice::Iter<'a, Value>,
    same: bool,
}

impl Courier for Compare<'_> {
    fn num(&mut self, v: &mut f64, by: f64) {
        self.same &= matches!(self.values.next(),
            Some(Value::Number(n)) if (f64::from(*n) - *v).abs() <= by);
    }

    fn bits(&mut self, v: &mut u64, _: u32) {
        self.same &= matches!(self.values.next(), Some(Value::Bits(n, _)) if n == v);
    }
}

/// Reads from the wire: which value comes next follows from those before.
struct Read<'a, 'b> {
    r: &'a mut BitReader<'b>,
    values: Vec<Value>,
    error: Option<WireError>,
}

impl Courier for Read<'_, '_> {
    fn num(&mut self, v: &mut f64, _: f64) {
        match self.r.f32() {
            Ok(n) => {
                *v = f64::from(n);
                self.values.push(Value::Number(n));
            }
            Err(e) => self.error = self.error.take().or(Some(e)),
        }
    }

    fn bits(&mut self, v: &mut u64, bits: u32) {
        match self.r.uint(bits) {
            Ok(n) => {
                *v = n;
                self.values.push(Value::Bits(n, bits));
            }
            Err(e) => self.error = self.error.take().or(Some(e)),
        }
    }
}

impl SystemsRecord {
    /// Most bits of one record.
    pub const BITS: usize = MOST_NUMBERS * 32 + MOST_BITS;

    /// Describes a jet.
    pub fn of(s: &AircraftState) -> Self {
        let mut take = Take(Vec::with_capacity(MOST_NUMBERS + MOST_BITS));
        exchange(&mut { s.systems }, &mut { s.twin }, &mut take);
        Self { values: take.0 }
    }

    /// Bits of this record.
    pub fn bits(&self) -> usize {
        let of = |v: &Value| match v {
            Value::Number(_) => 32,
            Value::Bits(_, n) => *n as usize,
        };
        self.values.iter().map(of).sum()
    }

    /// Whether a client that worked out `s` for the same tick was right.
    pub fn agrees_with(&self, s: &AircraftState) -> bool {
        let mut c = Compare {
            values: self.values.iter(),
            same: true,
        };
        exchange(&mut { s.systems }, &mut { s.twin }, &mut c);
        c.same && c.values.next().is_none()
    }

    /// Overwrites the systems of `s` with the server's truth.
    pub fn apply(&self, s: &mut AircraftState) {
        exchange(&mut s.systems, &mut s.twin, &mut Give(self.values.iter()));
    }

    pub(crate) fn write(&self, w: &mut BitWriter) {
        for v in &self.values {
            match v {
                Value::Number(n) => w.f32(*n),
                Value::Bits(n, bits) => w.uint(*n, *bits),
            }
        }
    }

    pub(crate) fn read(r: &mut BitReader<'_>) -> Result<Self, WireError> {
        let mut c = Read {
            r,
            values: Vec::new(),
            error: None,
        };
        exchange(&mut SystemsState::default(), &mut None, &mut c);
        match c.error {
            Some(e) => Err(e),
            None => Ok(Self { values: c.values }),
        }
    }
}
