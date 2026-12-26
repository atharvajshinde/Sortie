//! How strongly a jet echoes a radar, and chaff (`docs/radar-plan.md`).
//!
//! The echo is a radar cross section in square metres that depends on the side
//! the radar looks at. A radar sees a target from a range that grows with the
//! fourth root of its echo: the radar equation.
//!
//! ESTIMATED: every figure here and in the `radar_echo` of `stores.ron`. The
//! real ones are secret.

use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};
use sortie_core::rng::SplitMix64;

use crate::GRAVITY_MPS2;
use crate::missile::IrAircraftSource;

/// From this echo up, a radar sees a target as far as its display reaches.
/// Every jet without stealth is above it from all sides.
const FULL_RANGE_ECHO_M2: f64 = 1.0;
/// Echo of a jet whose data names none, from all sides.
const ORDINARY_ECHO_M2: f64 = 5.0;

/// Radar cross section of a kind of jet, square metres.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EchoSpec {
    /// From straight ahead.
    pub nose_m2: f64,
    /// From the side, above and below.
    pub side_m2: f64,
    /// From straight behind.
    pub tail_m2: f64,
    /// What all open bay doors together add, from every side.
    pub open_bays_m2: f64,
    /// Citation.
    pub source: String,
    /// True if any value is an estimate.
    pub estimated: bool,
}

impl EchoSpec {
    /// True if every value can be used.
    pub(crate) fn is_sane(&self) -> bool {
        [self.nose_m2, self.side_m2, self.tail_m2]
            .iter()
            .all(|m2| *m2 > 0.0 && m2.is_finite())
            && self.open_bays_m2 >= 0.0
            && self.open_bays_m2.is_finite()
    }
}

/// A radar sees through the noise of a jammer at full strength from here on
/// (estimated).
const BURN_THROUGH_M: f64 = 12_000.0;

/// Echo of one aircraft as it is now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Echo {
    nose_m2: f64,
    side_m2: f64,
    tail_m2: f64,
    /// Added from every side by what is open.
    pub(crate) extra_m2: f64,
    /// Strength of the noise with which its jammer covers it, `0.0..=1.0`.
    pub(crate) noise: f64,
    att: DQuat,
}

impl Default for Echo {
    fn default() -> Self {
        Self {
            nose_m2: ORDINARY_ECHO_M2,
            side_m2: ORDINARY_ECHO_M2,
            tail_m2: ORDINARY_ECHO_M2,
            extra_m2: 0.0,
            noise: 0.0,
            att: DQuat::IDENTITY,
        }
    }
}

impl Echo {
    /// Of a jet with this attitude and its bay doors this far open, 0 to 1.
    pub fn of(spec: Option<&EchoSpec>, att: DQuat, doors_open: f64) -> Self {
        spec.map_or_else(Self::default, |s| Self {
            nose_m2: s.nose_m2,
            side_m2: s.side_m2,
            tail_m2: s.tail_m2,
            extra_m2: s.open_bays_m2 * doors_open.clamp(0.0, 1.0),
            noise: 0.0,
            att,
        })
    }

    /// Radar cross section seen by a radar in direction `to_radar_ned`.
    pub fn m2(&self, to_radar_ned: DVec3) -> f64 {
        let d = self.att.conjugate() * to_radar_ned.normalize_or(DVec3::X);
        let end = if d.x >= 0.0 {
            self.nose_m2
        } else {
            self.tail_m2
        };
        // Blended by decibels, because the sides differ by powers of ten.
        let along = d.x * d.x;
        let body = (end.ln() * along + self.side_m2.ln() * (1.0 - along)).exp();
        body + self.extra_m2
    }

    /// Whether a radar this far away finds only the direction of it, because of
    /// its noise. Close in its echo is stronger.
    pub fn hides_range(&self, range_m: f64) -> bool {
        self.noise > 0.0 && range_m > BURN_THROUGH_M / self.noise.sqrt()
    }

    /// Share of a radar's full range from which it sees this, 0 to 1.
    pub fn range_share(&self, to_radar_ned: DVec3) -> f64 {
        (self.m2(to_radar_ned) / FULL_RANGE_ECHO_M2)
            .powf(0.25)
            .min(1.0)
    }
}

/// Largest echo of one bundle of chaff, and how long it takes to spread.
const CHAFF_ECHO_M2: f64 = 25.0;
const CHAFF_BLOOM_S: f64 = 0.4;
/// How long a bundle is of use.
const CHAFF_LIFE_S: f64 = 6.0;
/// Time in which it loses most of its speed through the air.
const CHAFF_STOP_S: f64 = 0.25;
/// How fast it sinks.
const CHAFF_SINK_MPS: f64 = 0.6;

/// One cloud of chaff. It hangs almost still in the air.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Chaff {
    /// Unique id.
    pub id: u64,
    /// Position in NED metres.
    pub pos_ned_m: DVec3,
    /// Velocity in NED m/s.
    pub vel_ned_mps: DVec3,
    /// Time since it left the jet, seconds.
    pub age_s: f64,
}

impl Chaff {
    /// Echo now, square metres.
    pub fn echo_m2(&self) -> f64 {
        let spread = (self.age_s / CHAFF_BLOOM_S).clamp(0.0, 1.0);
        let left = (1.0 - self.age_s / CHAFF_LIFE_S).clamp(0.0, 1.0);
        CHAFF_ECHO_M2 * spread * left
    }
}

/// Lets every cloud drift for one tick and drops those that are spent.
pub fn step_chaff<W>(chaff: &mut Vec<Chaff>, wind_ned_mps: &W, dt_s: f64)
where
    W: Fn(DVec3) -> DVec3,
{
    let keep_speed = (-dt_s / CHAFF_STOP_S).exp();
    for c in chaff.iter_mut() {
        let rest = wind_ned_mps(c.pos_ned_m) + DVec3::Z * CHAFF_SINK_MPS;
        c.vel_ned_mps = rest + (c.vel_ned_mps - rest) * keep_speed;
        c.pos_ned_m += c.vel_ned_mps * dt_s;
        c.age_s += dt_s;
    }
    chaff.retain(|c| c.age_s < CHAFF_LIFE_S);
}

/// A radar tells a jet from chaff by speed, unless the jet comes towards it or
/// leaves it more slowly than this.
const CHAFF_GATE_MPS: f64 = 90.0;
/// A cloud farther than this from the jet is no longer beside it on the radar.
const CHAFF_REACH_M: f64 = 300.0;
/// Best chance of one look, ten a second, to jump to a cloud.
const CHAFF_CHANCE: f64 = 0.01;

/// The cloud a missile's seeker takes for the target in this look, if any.
/// `believed` points from the seeker to where it looks, and `search_rad` is
/// the half-width of what it sees there.
pub(crate) fn takes_chaff(
    from_ned_m: DVec3,
    believed: DVec3,
    search_rad: f64,
    target: &IrAircraftSource,
    chaff: &[Chaff],
    rng: &mut SplitMix64,
) -> Option<u64> {
    let to_target = target.pos_ned_m - from_ned_m;
    let los = to_target.normalize_or(DVec3::X);
    if target.vel_ned_mps.dot(los).abs() > CHAFF_GATE_MPS {
        return None;
    }
    let target_m2 = target.echo.m2(-los);
    let looks_at = believed.normalize_or(los);
    let in_sight = |c: &&Chaff| {
        let to = (c.pos_ned_m - from_ned_m).normalize_or(-looks_at);
        to.dot(looks_at) >= search_rad.cos()
            && c.pos_ned_m.distance(target.pos_ned_m) < CHAFF_REACH_M
    };
    let cloud =
        (chaff.iter().filter(in_sight)).max_by(|a, b| a.echo_m2().total_cmp(&b.echo_m2()))?;
    let m2 = cloud.echo_m2();
    let chance = CHAFF_CHANCE * m2 / (m2 + target_m2);
    (rng.next_f64() < chance).then_some(cloud.id)
}

/// Drops one bundle from a jet at this place, moving like this.
pub(crate) fn drop_chaff(id: u64, pos_ned_m: DVec3, vel_ned_mps: DVec3, att: DQuat) -> Chaff {
    Chaff {
        id,
        pos_ned_m: pos_ned_m + att * DVec3::new(-3.0, 0.0, 0.8),
        vel_ned_mps: vel_ned_mps + att * DVec3::new(-2.0, 0.0, GRAVITY_MPS2),
        age_s: 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SIM_DT_S;
    use crate::frames;
    use crate::sensors::DEFAULT_RADAR_RANGE_M;
    use crate::stores::StoresSpec;

    fn spec(id: &str) -> Option<EchoSpec> {
        let path = format!("../../data/aircraft/{id}/stores.ron");
        let stores = StoresSpec::load(std::path::Path::new(&path)).expect("stores");
        stores.radar_echo
    }

    /// Range in km at which a radar north, east or south of a jet that flies
    /// north sees it.
    fn seen_from_km(id: &str, doors_open: f64) -> [f64; 3] {
        let echo = Echo::of(spec(id).as_ref(), DQuat::IDENTITY, doors_open);
        [DVec3::X, DVec3::Y, -DVec3::X]
            .map(|d| echo.range_share(d) * DEFAULT_RADAR_RANGE_M / 1000.0)
    }

    #[test]
    fn jets_without_stealth_are_seen_as_far_as_the_radar_reaches() {
        for id in ["f16c", "f15c", "fa18c", "xf15"] {
            assert_eq!(seen_from_km(id, 0.0), [35.0; 3], "{id}");
        }
    }

    #[test]
    fn stealth_is_best_from_ahead_and_gone_with_the_doors_open() {
        let (f22, f35) = (seen_from_km("f22a", 0.0), seen_from_km("f35a", 0.0));
        assert!((f22[0] - 3.5).abs() < 0.1, "{f22:?}");
        assert!((f35[0] - 6.2).abs() < 0.1, "{f35:?}");
        for (jet, id) in [(f22, "f22a"), (f35, "f35a")] {
            assert!(
                jet[0] < jet[2] && jet[2] < jet[1] && jet[1] < 20.0,
                "{jet:?}"
            );
            assert!(seen_from_km(id, 1.0).iter().all(|km| *km > 25.0));
        }
    }

    #[test]
    fn the_echo_turns_with_the_jet_and_has_no_jumps() {
        let spec = spec("f22a");
        let radar = DVec3::X;
        let at = |deg: f64| {
            let att = frames::quat_from_euler_ned(deg.to_radians(), 0.0, 0.0);
            Echo::of(spec.as_ref(), att, 0.0).range_share(radar)
        };
        assert!(at(180.0) > at(0.0) && at(90.0) > at(180.0));
        for deg in 0..360 {
            let step = (at(f64::from(deg + 1)) / at(f64::from(deg)) - 1.0).abs();
            assert!(step < 0.05, "{deg} degrees: {step}");
        }
    }

    #[test]
    fn chaff_stops_in_the_wind_spreads_and_is_spent() {
        let wind = DVec3::new(0.0, 10.0, 0.0);
        let fast = DVec3::new(250.0, 0.0, 0.0);
        let mut chaff = vec![drop_chaff(1, DVec3::ZERO, fast, DQuat::IDENTITY)];
        assert_eq!(chaff[0].echo_m2(), 0.0);
        for _ in 0..120 {
            step_chaff(&mut chaff, &|_| wind, SIM_DT_S);
        }
        let c = chaff[0];
        assert!((c.vel_ned_mps - wind).length() < 6.0, "{c:?}");
        assert!(c.pos_ned_m.x < 80.0 && c.echo_m2() > 15.0, "{c:?}");
        for _ in 0..(6 * 120) {
            step_chaff(&mut chaff, &|_| wind, SIM_DT_S);
        }
        assert!(chaff.is_empty());
    }
}
