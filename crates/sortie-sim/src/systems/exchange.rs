//! The part of the systems' state that a server tells a pilot of their own jet.
//! Everything else follows from it, from the switches and from the flight.
//!
//! One list of values serves to send, to receive and to compare, so none of
//! the three can forget one.

use super::SystemsState;
use super::flight_control::{Lateral, Vertical};
use super::start::Crank;
use crate::propulsion::EngineState;

/// Carries values away, brings them, or compares them.
pub trait Courier {
    /// A number; `by` is the difference that matters to nobody.
    fn num(&mut self, v: &mut f64, by: f64);
    /// A whole number of up to `bits` bits.
    fn bits(&mut self, v: &mut u64, bits: u32);

    /// Yes or no.
    fn flag(&mut self, v: &mut bool) {
        let mut n = u64::from(*v);
        self.bits(&mut n, 1);
        *v = n != 0;
    }

    /// A small number.
    fn small(&mut self, v: &mut u8, bits: u32) {
        let mut n = u64::from(*v);
        self.bits(&mut n, bits);
        *v = n as u8;
    }

    /// A number that may be missing.
    fn maybe(&mut self, v: &mut Option<f64>, by: f64) {
        let mut there = v.is_some();
        self.flag(&mut there);
        if there {
            let mut n = v.unwrap_or(0.0);
            self.num(&mut n, by);
            *v = Some(n);
        } else {
            *v = None;
        }
    }
}

/// Most values that [`exchange`] hands over: numbers, and bits of the rest.
/// A test counts them.
pub const MOST_NUMBERS: usize = 80;
/// See [`MOST_NUMBERS`].
pub const MOST_BITS: usize = 160;

/// Seconds of a clock that both sides count alike.
const CLOCK: f64 = 0.2;

/// Hands over what `s` and the engines of a twin hold.
pub fn exchange(s: &mut SystemsState, twin: &mut Option<[EngineState; 2]>, c: &mut impl Courier) {
    electrics(s, c);
    start(s, c);
    fuel(s, c);
    hydraulics(s, c);
    air(s, c);
    care(s, c);
    flight(s, c);
    faults(s, c);
    let mut two = twin.is_some();
    c.flag(&mut two);
    if two {
        for e in twin.get_or_insert_with(Default::default) {
            engine(e, c);
        }
    }
}

fn engine(e: &mut EngineState, c: &mut impl Courier) {
    c.num(&mut e.n2, 0.01);
    c.num(&mut e.afterburner, 0.02);
    c.num(&mut e.nozzle_open, 0.05);
    c.num(&mut e.egt_c, 20.0);
    c.num(&mut e.health, 0.002);
    c.num(&mut e.starved, 0.05);
    c.flag(&mut e.running);
    c.flag(&mut e.hung);
}

fn electrics(s: &mut SystemsState, c: &mut impl Courier) {
    let e = &mut s.electrics;
    c.num(&mut e.battery_s, 1.0);
    c.num(&mut e.emergency_s, 1.0);
    c.num(&mut e.cart_s, 1.0);
    c.flag(&mut e.emergency);
    c.flag(&mut e.cart);
    c.flag(&mut e.cart_accepted);
    for (t, h) in e.tripped.iter_mut().zip(&mut e.health) {
        c.flag(t);
        c.num(h, 0.002);
    }
}

fn start(s: &mut SystemsState, c: &mut impl Courier) {
    let m = &mut s.starter;
    c.num(&mut m.speed, 0.05);
    c.num(&mut m.refill_s, 1.0);
    c.small(&mut m.bottles, 2);
    c.flag(&mut m.pulls);
    let mut right = m.crank.is_some_and(|k| k.side == 1);
    c.flag(&mut right);
    let mut age_s = m.crank.map(|k| k.age_s);
    c.maybe(&mut age_s, CLOCK);
    m.crank = age_s.map(|age_s| Crank {
        side: usize::from(right),
        age_s,
    });
    c.flag(&mut s.engines_run);
}

fn fuel(s: &mut SystemsState, c: &mut impl Courier) {
    let f = &mut s.fuel;
    for t in &mut f.tanks {
        c.num(t, 2.0);
    }
    for h in &mut f.holes {
        c.num(h, 0.05);
    }
    for t in &mut f.fitted {
        c.flag(t);
    }
    c.num(&mut f.door, 0.1);
}

fn hydraulics(s: &mut SystemsState, c: &mut impl Courier) {
    let h = &mut s.hydraulics;
    for (p, e) in h.pressure.iter_mut().zip(&mut h.empty) {
        c.num(p, 0.03);
        c.flag(e);
    }
    for t in &mut h.tyres {
        c.num(t, 0.01);
    }
    c.num(&mut h.launch_bar, 0.05);
    c.small(&mut h.brakes_used, 8);
    c.flag(&mut h.braking);
    c.flag(&mut h.released);
    c.num(&mut s.pressure, 0.03);
}

fn air(s: &mut SystemsState, c: &mut impl Courier) {
    let a = &mut s.air;
    c.maybe(&mut a.cabin_pa, 400.0);
    for v in [
        &mut a.fog,
        &mut a.heat,
        &mut a.oxygen_used,
        &mut a.hypoxia,
        &mut a.probe_ice,
        &mut a.glass_ice,
    ] {
        c.num(v, 0.03);
    }
    for v in &mut a.engine_ice {
        c.num(v, 0.03);
    }
    c.num(&mut a.emergency_used_s, 1.0);
    c.flag(&mut a.hot);
}

fn care(s: &mut SystemsState, c: &mut impl Courier) {
    let e = &mut s.care;
    for i in 0..2 {
        c.flag(&mut e.backup[i]);
        c.num(&mut e.stall_s[i], CLOCK);
        c.flag(&mut e.burner_locked[i]);
        c.flag(&mut e.fuel_cut[i]);
    }
    c.flag(&mut e.bottle_used);
    for v in [&mut e.bottle_s, &mut e.fire_s, &mut e.starved_s] {
        c.num(v, CLOCK);
    }
}

fn flight(s: &mut SystemsState, c: &mut impl Courier) {
    let f = &mut s.flight;
    for v in [&mut f.takeoff_trim, &mut f.tested, &mut f.fault] {
        c.flag(v);
    }
    c.flag(&mut f.by_button);
    c.flag(&mut f.recovers);
    c.maybe(&mut f.test_s, CLOCK);
    // What the autopilot holds: nothing, or a kind and a value for each way.
    let (mut kind, mut up, mut side) = match f.holds {
        None => (0, 0.0, 0.0),
        Some((v, l)) => {
            let (a, up) = match v {
                Vertical::Altitude(m) => (0, m),
                Vertical::Pitch(rad) => (1, rad),
            };
            let (b, side) = match l {
                Lateral::Heading(rad) => (0, rad),
                Lateral::Steer(rad) => (1, rad),
                Lateral::Bank(rad) => (2, rad),
            };
            (1 + a + 2 * b, up, side)
        }
    };
    c.bits(&mut kind, 3);
    if kind == 0 {
        f.holds = None;
        return;
    }
    let by = if (kind - 1) % 2 == 0 { 2.0 } else { 0.01 };
    c.num(&mut up, by);
    c.num(&mut side, 0.01);
    let v = if (kind - 1) % 2 == 0 {
        Vertical::Altitude(up)
    } else {
        Vertical::Pitch(up)
    };
    let l = match (kind - 1) / 2 {
        0 => Lateral::Heading(side),
        1 => Lateral::Steer(side),
        _ => Lateral::Bank(side),
    };
    f.holds = Some((v, l));
}

fn faults(s: &mut SystemsState, c: &mut impl Courier) {
    let f = &mut s.faults;
    // Two halves, since a word on the wire has fewer bits than this one.
    let (mut low, mut high) = (f.broken & 0xffff_ffff, f.broken >> 32);
    c.bits(&mut low, 32);
    c.bits(&mut high, 32);
    f.broken = low | high << 32;
    for v in &mut f.dry_s {
        c.num(v, CLOCK);
    }
    c.num(&mut f.hung_s, CLOCK);
    c.num(&mut f.fast_s, CLOCK);
    c.num(&mut f.starter_heat, 0.05);
}

#[cfg(test)]
mod tests {
    use glam::DVec3;

    use super::*;
    use crate::aircraft::{AircraftState, test_jets};

    struct Count {
        numbers: usize,
        bits: usize,
    }

    impl Courier for Count {
        fn num(&mut self, _: &mut f64, _: f64) {
            self.numbers += 1;
        }

        fn bits(&mut self, v: &mut u64, bits: u32) {
            assert!(*v >> bits == 0, "{v} in {bits} bits");
            self.bits += bits as usize;
        }
    }

    #[test]
    fn a_message_never_grows_beyond_its_limit() {
        for spec in test_jets() {
            let mut s = AircraftState::airborne(&spec, DVec3::NEG_Z * 3e3, 0.0, 200.0, 0.5, 0.8);
            // Everything that may be missing is there.
            s.systems.flight.test_s = Some(1.0);
            s.systems.flight.holds = Some((Vertical::Pitch(0.1), Lateral::Bank(0.1)));
            s.systems.air.cabin_pa = Some(8e4);
            s.systems.starter.crank = Some(Crank {
                side: 1,
                age_s: 1.0,
            });
            let mut c = Count {
                numbers: 0,
                bits: 0,
            };
            exchange(&mut s.systems, &mut s.twin, &mut c);
            assert!(c.numbers <= MOST_NUMBERS, "{}", c.numbers);
            assert!(c.bits <= MOST_BITS, "{}", c.bits);
        }
    }
}
