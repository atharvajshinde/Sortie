//! Showing other aircraft smoothly: their records are kept for a moment and
//! drawn slightly in the past, between two that have arrived.

use std::collections::VecDeque;

use glam::{DQuat, DVec3};
use sortie_sim::SIM_DT_S;

use crate::snapshot::RemoteRecord;

/// Records kept for each aircraft (about 1 s).
const KEPT: usize = 32;
/// After this long without news an aircraft flies straight on, ticks.
const CURVE_TICKS: f64 = 30.0;
/// After this long it stops, ticks.
const HOLD_TICKS: f64 = 120.0;
/// Fastest change of speed taken from two records (12 g), m/s².
const MAX_ACC_MPS2: f64 = 118.0;
/// A jump larger than this is shown at once, metres.
const SNAP_M: f64 = 50.0;
/// Time in which a smaller jump fades, seconds.
const FADE_S: f64 = 0.15;

/// The recent past of one aircraft.
#[derive(Debug, Clone, Default)]
pub struct Track {
    records: VecDeque<(u32, RemoteRecord)>,
    /// What was shown last, and when.
    shown: Option<(f64, DVec3, bool)>,
    offset: DVec3,
}

impl Track {
    /// Adds a record. Late ones fill their place; repeats are dropped.
    pub fn push(&mut self, tick: u32, record: RemoteRecord) {
        let at = self.records.partition_point(|(t, _)| *t < tick);
        if self.records.get(at).is_some_and(|(t, _)| *t == tick) {
            return;
        }
        self.records.insert(at, (tick, record));
        if self.records.len() > KEPT {
            self.records.pop_front();
        }
    }

    /// Tick of the newest record.
    pub fn newest(&self) -> Option<u32> {
        self.records.back().map(|(t, _)| *t)
    }

    /// First tick known.
    pub fn oldest(&self) -> Option<u32> {
        self.records.front().map(|(t, _)| *t)
    }

    /// The aircraft at `tick`, and whether that had to be guessed.
    pub fn at(&self, tick: f64) -> Option<(RemoteRecord, bool)> {
        let i = self.records.partition_point(|(t, _)| f64::from(*t) <= tick);
        let Some((t1, b)) = self.records.get(i) else {
            let (t0, last) = self.records.back()?;
            let ahead = tick - f64::from(*t0);
            return Some((self.guess(last, ahead), ahead > 0.0));
        };
        let Some((t0, a)) = i.checked_sub(1).and_then(|i| self.records.get(i)) else {
            return Some((*b, false));
        };
        Some((between(a, b, f64::from(*t0), f64::from(*t1), tick), false))
    }

    /// Flies on from the newest record.
    fn guess(&self, last: &RemoteRecord, ticks: f64) -> RemoteRecord {
        let ticks = ticks.min(HOLD_TICKS);
        let n = self.records.len();
        let acc = match n.checked_sub(2).and_then(|i| self.records.get(i)) {
            Some((t, before)) => {
                let (newest, _) = self.records[n - 1];
                let dt = f64::from(newest - t) * SIM_DT_S;
                ((last.vel_ned_mps - before.vel_ned_mps) / dt).clamp_length_max(MAX_ACC_MPS2)
            }
            None => DVec3::ZERO,
        };
        let curve = ticks.min(CURVE_TICKS) * SIM_DT_S;
        let straight = (ticks - CURVE_TICKS).max(0.0) * SIM_DT_S;
        let vel = last.vel_ned_mps + acc * curve;
        let turn = last.omega_body_rad_s * curve;
        RemoteRecord {
            pos_ned_m: last.pos_ned_m
                + last.vel_ned_mps * curve
                + acc * (0.5 * curve * curve)
                + vel * straight,
            vel_ned_mps: vel,
            att: (last.att * DQuat::from_scaled_axis(turn)).normalize(),
            ..*last
        }
    }

    /// Like [`Track::at`], but news that contradicts a guess is faded in.
    /// Call once per step, with ticks that move forward.
    pub fn show(&mut self, tick: f64) -> Option<(RemoteRecord, bool)> {
        let (mut r, guessed) = self.at(tick)?;
        if let Some((t, pos, was_guess)) = self.shown {
            let dt = (tick - t) * SIM_DT_S;
            if was_guess {
                // Where it would have been by now, against where it is.
                let jump = pos + r.vel_ned_mps * dt - (r.pos_ned_m + self.offset);
                if jump.length() > 0.02 {
                    self.offset += jump;
                }
            }
            if self.offset.length() > SNAP_M {
                self.offset = DVec3::ZERO;
            }
            self.offset *= (-dt.max(0.0) / FADE_S).exp();
        }
        r.pos_ned_m += self.offset;
        self.shown = Some((tick, r.pos_ned_m, guessed));
        Some((r, guessed))
    }
}

/// The state between two records. Position follows a cubic through both
/// positions and velocities, so turns stay round.
fn between(a: &RemoteRecord, b: &RemoteRecord, t0: f64, t1: f64, t: f64) -> RemoteRecord {
    let span_s = (t1 - t0) * SIM_DT_S;
    let u = ((t - t0) / (t1 - t0)).clamp(0.0, 1.0);
    let (u2, u3) = (u * u, u * u * u);
    let pos = a.pos_ned_m * (2.0 * u3 - 3.0 * u2 + 1.0)
        + a.vel_ned_mps * (span_s * (u3 - 2.0 * u2 + u))
        + b.pos_ned_m * (3.0 * u2 - 2.0 * u3)
        + b.vel_ned_mps * (span_s * (u3 - u2));
    let mix = |x: f64, y: f64| x + (y - x) * u;
    let mut parts = a.parts;
    for (p, q) in parts.iter_mut().zip(b.parts) {
        *p = mix(*p, q);
    }
    let late = if u < 0.5 { a } else { b };
    RemoteRecord {
        id: b.id,
        pos_ned_m: pos,
        vel_ned_mps: a.vel_ned_mps.lerp(b.vel_ned_mps, u),
        att: a.att.slerp(b.att, u),
        omega_body_rad_s: a.omega_body_rad_s.lerp(b.omega_body_rad_s, u),
        surfaces_rad: a.surfaces_rad.lerp(b.surfaces_rad, u),
        parts,
        steer_rad: mix(a.steer_rad, b.steer_rad),
        n2: mix(a.n2, b.n2),
        afterburner: mix(a.afterburner, b.afterburner),
        hp: late.hp,
        firing: late.firing,
        smoking: late.smoking,
        on_fire: late.on_fire,
        destroyed: late.destroyed,
        on_ground: late.on_ground,
        stores_gone: late.stores_gone,
        broken: late.broken,
        empty: late.empty,
        torn: late.torn,
        safe: late.safe,
        answers: late.answers,
        jams: late.jams,
        lamps: late.lamps,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 6 g turn at 250 m/s.
    fn turning(tick: f64) -> RemoteRecord {
        let (v, a) = (250.0, 58.8);
        let w = a / v;
        let t = tick * SIM_DT_S;
        let r = v / w;
        RemoteRecord {
            id: 5,
            pos_ned_m: DVec3::new(r * (w * t).sin(), r * (1.0 - (w * t).cos()), -3_000.0),
            vel_ned_mps: DVec3::new(v * (w * t).cos(), v * (w * t).sin(), 0.0),
            att: DQuat::from_rotation_z(w * t),
            omega_body_rad_s: DVec3::new(0.0, 0.0, w),
            surfaces_rad: DVec3::ZERO,
            parts: [0.0; 7],
            steer_rad: 0.0,
            n2: 1.0,
            afterburner: 1.0,
            hp: 1.0,
            firing: false,
            smoking: false,
            on_fire: false,
            destroyed: false,
            on_ground: false,
            stores_gone: 0,
            broken: [false; 3],
            empty: false,
            torn: Default::default(),
            safe: false,
            answers: true,
            jams: false,
            lamps: Default::default(),
        }
    }

    #[test]
    fn between_records_a_turn_stays_exact() {
        let mut t = Track::default();
        for i in 0..10 {
            t.push(i * 4, turning(f64::from(i * 4)));
        }
        for i in 0..140 {
            let tick = f64::from(i) * 0.25;
            let (r, guessed) = t.at(tick).expect("known");
            assert!(!guessed);
            let truth = turning(tick);
            assert!((r.pos_ned_m - truth.pos_ned_m).length() < 1e-3);
            assert!(r.att.angle_between(truth.att) < 1e-3);
        }
    }

    #[test]
    fn a_quarter_second_without_news_is_a_small_error() {
        let mut t = Track::default();
        for i in 0..10 {
            t.push(i * 4, turning(f64::from(i * 4)));
        }
        let (r, guessed) = t.at(36.0 + 30.0).expect("known");
        assert!(guessed);
        let err = (r.pos_ned_m - turning(66.0).pos_ned_m).length();
        assert!(err < 0.5, "{err}");
        // It does not fly away for ever.
        let far = t.at(1_000.0).expect("known").0.pos_ned_m;
        assert_eq!(far, t.at(2_000.0).expect("known").0.pos_ned_m);
    }

    #[test]
    fn news_after_a_gap_does_not_jump() {
        let mut t = Track::default();
        for i in 0..5 {
            t.push(i * 4, turning(f64::from(i * 4)));
        }
        let mut last: Option<DVec3> = None;
        for i in 0..240 {
            let tick = f64::from(i);
            if i == 70 {
                for k in 5..20 {
                    t.push(k * 4, turning(f64::from(k * 4)));
                }
            }
            if i > 70 && i % 4 == 0 {
                t.push(i as u32 + 8, turning(tick + 8.0));
            }
            let (r, _) = t.show(tick).expect("known");
            if let Some(l) = last {
                let step = (r.pos_ned_m - l).length();
                assert!((step - 250.0 * SIM_DT_S).abs() < 0.4, "tick {i}: {step}");
            }
            last = Some(r.pos_ned_m);
        }
        let end = t.show(240.0).expect("known").0.pos_ned_m;
        assert!((end - turning(240.0).pos_ned_m).length() < 0.05);
    }

    #[test]
    fn late_and_repeated_records_find_their_place() {
        let mut t = Track::default();
        for tick in [8, 0, 4, 4, 12] {
            t.push(tick, turning(f64::from(tick)));
        }
        assert_eq!((t.oldest(), t.newest()), (Some(0), Some(12)));
        let (r, _) = t.at(6.0).expect("known");
        assert!((r.pos_ned_m - turning(6.0).pos_ned_m).length() < 1e-3);
    }
}
