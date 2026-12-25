//! Places on the runway for new aircraft, the protection of those that have
//! just appeared there, and the work on those that have come back.

use glam::DVec3;
use sortie_sim::airfield::RunwayEnd;
use sortie_sim::combat::CombatAircraft;
use sortie_sim::frames;
use sortie_sim::gear::Pavement;
use sortie_sim::gun::GunSpec;

use crate::protocol::Side;

/// From the end of the runway to the last place, metres.
const FROM_END_M: f64 = 30.0;
/// Between two places, metres. The longest jet, the F-15C, measures 19.4 m.
const BETWEEN_M: f64 = 50.0;
/// Most places at one end: a whole side, and two to spare.
const MOST_PLACES: usize = 10;
/// Runway that everybody has ahead, metres (estimated: room for every jet
/// with its heaviest loadout).
const RUN_M: f64 = 1_500.0;
/// Room around a place that must stay empty, metres.
const CLEAR_M: f64 = 35.0;
/// A place is taken if somebody will be there within this time, seconds.
const COMING_S: f64 = 8.0;

/// Protection ends this long after the start at the latest, seconds.
const SAFE_S: f64 = 20.0;
/// Or after this way, metres, or at this speed, m/s.
const SAFE_WAY_M: f64 = 6.0;
const SAFE_MPS: f64 = 5.0;
/// It lasts longer while another jet is this near, metres, so that two that
/// overlap do not blow up. But never longer than `SAFE_NEAR_S`, seconds.
const APART_M: f64 = 25.0;
const SAFE_NEAR_S: f64 = 40.0;

/// A jet stands below this speed, m/s.
const STANDS_MPS: f64 = 0.5;
/// How long the crew works on it, seconds (a choice for play; in reality it
/// takes a good part of an hour).
pub const SERVICE_S: f64 = 12.0;

/// One place on a runway.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// x (east) and z (south) of the render world, metres.
    pub ground_m: [f64; 2],
    /// Heading of the take-off run, radians.
    pub heading_rad: f64,
}

/// The places of blue and of red, the foremost first.
///
/// With two airfields each side has its own. With one, blue has the end where
/// the run follows the airfield's heading, and red the other end. Everybody
/// lines up right of the centre line, so that two who take off towards each
/// other pass, and the left half is free to roll past somebody who waits.
#[derive(Debug, Clone, Default)]
pub struct Places([Vec<Place>; 2]);

impl Places {
    /// The places of a map with these airfields.
    pub fn new(fields: &[Pavement]) -> Self {
        match fields {
            [] => Self::default(),
            [one] => Self([line(one, RunwayEnd::Near), line(one, RunwayEnd::Far)]),
            [a, b, ..] => Self([line(a, RunwayEnd::Near), line(b, RunwayEnd::Near)]),
        }
    }

    /// True for a map without an airfield.
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(Vec::is_empty)
    }

    /// The places of one side.
    pub fn of(&self, side: Side) -> &[Place] {
        &self.0[side as usize]
    }

    /// The foremost free place of `side`; without a side, one at the end where
    /// fewer jets stand. `jets` are the position and velocity of every other
    /// aircraft and wreck near the ground, NED.
    pub fn free(&self, side: Option<Side>, jets: &[(DVec3, DVec3)]) -> Option<Place> {
        let first = |s: Side| self.of(s).iter().find(|p| is_free(p, jets)).copied();
        if let Some(side) = side {
            return first(side);
        }
        let taken = |s: Side| self.of(s).iter().filter(|p| !is_free(p, jets)).count();
        let mut ends = [Side::Blue, Side::Red];
        ends.sort_by_key(|s| taken(*s));
        ends.into_iter().find_map(first)
    }
}

fn line(field: &Pavement, end: RunwayEnd) -> Vec<Place> {
    let sign = match end {
        RunwayEnd::Near => 1.0,
        RunwayEnd::Far => -1.0,
    };
    let last = FROM_END_M - field.half_length_m;
    let front = (field.half_length_m - RUN_M).min(-0.5 * BETWEEN_M);
    let count = (((front - last) / BETWEEN_M).floor().max(0.0) as usize + 1).min(MOST_PLACES);
    (0..count)
        .rev()
        .map(|i| {
            let along = last + BETWEEN_M * i as f64;
            Place {
                ground_m: field.world_xz(sign * 0.5 * field.half_width_m, sign * along),
                heading_rad: end.heading_rad(field),
            }
        })
        .collect()
}

/// Whether nobody is at a place, or will be soon if they go straight on.
/// `jets` holds only those near the ground.
fn is_free(place: &Place, jets: &[(DVec3, DVec3)]) -> bool {
    let [x, z] = place.ground_m;
    jets.iter().all(|(pos, vel)| {
        let at = frames::ned_to_render_pos(*pos);
        let v = frames::ned_to_render_pos(*vel);
        let (dx, dz) = (at.x - x, at.z - z);
        let fast = v.x * v.x + v.z * v.z;
        let t = (-(dx * v.x + dz * v.z) / fast.max(1e-6)).clamp(0.0, COMING_S);
        (dx + v.x * t).hypot(dz + v.z * t) > CLEAR_M
    })
}

/// The first moments of an aircraft on the runway.
#[derive(Debug, Clone, Copy)]
pub struct FirstMoments {
    from: DVec3,
    since_s: f64,
}

impl FirstMoments {
    /// The aircraft appears here now.
    pub fn new(at_ned_m: DVec3, now_s: f64) -> Self {
        Self {
            from: at_ned_m,
            since_s: now_s,
        }
    }

    /// Whether the protection goes on. `shoots` says that its pilot used a
    /// weapon, `others` where the other jets are.
    pub fn go_on(
        &self,
        ac: &CombatAircraft,
        shoots: bool,
        mut others: impl Iterator<Item = DVec3>,
        now_s: f64,
    ) -> bool {
        let s = &ac.state;
        let waited = now_s - self.since_s;
        let flies = waited > 1.0 && !s.gear.weight_on_wheels;
        if shoots || flies || !ac.is_manned() || waited > SAFE_NEAR_S {
            return false;
        }
        let away = (s.pos_ned_m - self.from).truncate().length() > SAFE_WAY_M;
        let over = away || s.vel_ned_mps.length() > SAFE_MPS || waited > SAFE_S;
        !over || others.any(|p| p.distance(s.pos_ned_m) < APART_M)
    }
}

/// The ground crew's work on one aircraft.
#[derive(Debug, Clone, Copy, Default)]
pub struct Service {
    /// Since when it stands there, and the hits it had taken then.
    begun: Option<(f64, u32)>,
}

/// What [`Service::step`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    /// Nothing to do, or not possible here.
    None,
    /// Under way, 1 to 15 of 15.
    UnderWay(u8),
    /// Done now.
    Done,
}

impl Service {
    /// Follows an aircraft for one tick.
    pub fn step(
        &mut self,
        ac: &CombatAircraft,
        fields: &[Pavement],
        gun: &GunSpec,
        fuel_fraction: f64,
        now_s: f64,
    ) -> Work {
        let can = stands_at_home(ac, fields)
            && (self.begun.is_some() || ac.wants_service(gun, fuel_fraction));
        if !can {
            self.begun = None;
            return Work::None;
        }
        let hits = ac.damage.hits_taken;
        // Nobody works under fire: a hit starts it again.
        let (since_s, _) = *match &mut self.begun {
            Some(b) if b.1 == hits => b,
            b => b.insert((now_s, hits)),
        };
        let part = (now_s - since_s) / SERVICE_S;
        if part >= 1.0 {
            self.begun = None;
            return Work::Done;
        }
        Work::UnderWay((part * 15.0).ceil().clamp(1.0, 15.0) as u8)
    }
}

/// Whether a jet stands on its three legs on the hard ground of an airfield,
/// with its pilot aboard.
fn stands_at_home(ac: &CombatAircraft, fields: &[Pavement]) -> bool {
    let s = &ac.state;
    let at = s.render_pos_m();
    ac.is_manned()
        && s.gear.weight_on_wheels
        && s.gear.broken == [false; 3]
        && !s.gear.crashed
        && s.vel_ned_mps.length() < STANDS_MPS
        && fields.iter().any(|f| f.covers(at.x, at.z))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use sortie_sim::aircraft::AircraftState;
    use sortie_sim::airframe::Airframe;
    use sortie_sim::combat::{CombatWorld, PLAYER_ID};

    use super::*;

    fn field(x: f64) -> Pavement {
        Pavement::new([x, 7_680.0], 340.0, 3_000.0, 45.0)
    }

    fn still(p: &Place) -> (DVec3, DVec3) {
        let at = DVec3::new(p.ground_m[0], 0.0, p.ground_m[1]);
        (frames::render_to_ned_pos(at), DVec3::ZERO)
    }

    #[test]
    fn a_full_server_fits_on_the_runway_without_touching() {
        for places in [
            Places::new(&[field(0.0)]),
            Places::new(&[field(0.0), field(9_000.0)]),
        ] {
            let mut jets = Vec::new();
            for i in 0..16 {
                let side = if i % 2 == 0 { Side::Blue } else { Side::Red };
                let p = places.free(Some(side), &jets).expect("a place");
                for (q, _) in &jets {
                    // The largest jet is 19.4 m long and 13.6 m wide.
                    assert!(q.distance(still(&p).0) > 25.0);
                }
                let on = [field(0.0), field(9_000.0)];
                let [x, z] = p.ground_m;
                assert!(on.iter().any(|f| f.on_runway(x, z)));
                jets.push(still(&p));
            }
        }
    }

    #[test]
    fn each_side_has_its_own_end_and_the_lanes_pass_each_other() {
        let f = field(0.0);
        let p = Places::new(&[f]);
        let at = |s: Side| {
            let first = p.of(s)[0];
            f.runway_space(first.ground_m[0], first.ground_m[1])
        };
        let ((blue, near), (red, far)) = (at(Side::Blue), at(Side::Red));
        assert!(near < 0.0 && far > 0.0);
        assert!((blue - red).abs() > 20.0, "{blue} {red}");
        let (a, b) = (p.of(Side::Blue)[0], p.of(Side::Red)[0]);
        assert!((a.heading_rad - b.heading_rad).cos() < -0.999);
        // The foremost comes first, so nobody has to wait for one behind.
        let along = |q: &Place| f.runway_space(q.ground_m[0], q.ground_m[1]).1;
        assert!(
            p.of(Side::Blue)
                .windows(2)
                .all(|w| along(&w[0]) > along(&w[1]))
        );
    }

    #[test]
    fn nobody_is_put_in_front_of_a_landing_jet() {
        let p = Places::new(&[field(0.0)]);
        let first = p.of(Side::Blue)[0];
        let (at, _) = still(&first);
        let run = DVec3::new(first.heading_rad.cos(), first.heading_rad.sin(), 0.0);
        let lands = (at - run * 500.0, run * 75.0);
        assert_eq!(p.free(Some(Side::Blue), &[lands]), None);
        let has_passed = (at + run * 60.0, run * 75.0);
        assert_eq!(p.free(Some(Side::Blue), &[has_passed]), Some(first));
        // Without sides the other end is used.
        let other = p.free(None, &[lands]).expect("the far end");
        assert!(p.of(Side::Red).contains(&other));
        assert!(Places::new(&[]).is_empty());
    }

    fn world(at: DVec3) -> CombatWorld {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft/f16c");
        let jet = Airframe::load(&dir).expect("jet");
        let mut s = AircraftState::on_runway(&jet.spec, at.x, at.z, 0.0, 0.0, 0.6);
        s.gear.weight_on_wheels = true;
        CombatWorld::new(jet, s, 1)
    }

    #[test]
    fn protection_ends_with_the_first_metres_a_shot_or_the_time() {
        let mut w = world(DVec3::ZERO);
        let begin = FirstMoments::new(w.player().state.pos_ned_m, 10.0);
        let on = |w: &CombatWorld, shoots, near: &[DVec3], t| {
            begin.go_on(w.player(), shoots, near.iter().copied(), t)
        };
        let near = [w.player().state.pos_ned_m + DVec3::X * 15.0];
        assert!(on(&w, false, &[], 12.0));
        assert!(!on(&w, true, &[], 12.0));
        assert!(!on(&w, false, &[], 31.0));
        // Not while somebody else stands in the same place, but not for ever.
        assert!(on(&w, false, &near, 31.0));
        assert!(!on(&w, false, &near, 51.0));
        w.player_mut().state.pos_ned_m.x += 7.0;
        assert!(!on(&w, false, &[], 12.0));
    }

    #[test]
    fn the_crew_works_only_on_a_jet_that_stands_at_home() {
        let home = [field(0.0)];
        let mut w = world(DVec3::new(0.0, 0.0, 7_680.0));
        let gun = w.gun_spec.clone();
        let mut s = Service::default();
        let mut step = |w: &CombatWorld, t: f64| s.step(w.player(), &home, &gun, 0.6, t);
        assert_eq!(step(&w, 0.0), Work::None, "nothing to do");
        w.player_mut().gun.rounds_left = 1;
        assert_eq!(step(&w, 1.0), Work::UnderWay(1));
        assert!(matches!(step(&w, 10.0), Work::UnderWay(n) if n > 10));
        // A hit starts the work again.
        w.player_mut().damage.hits_taken = 1;
        assert_eq!(step(&w, 12.0), Work::UnderWay(1));
        assert_eq!(step(&w, 14.0 + SERVICE_S), Work::Done);
        w.player_mut().state.vel_ned_mps.x = 3.0;
        assert_eq!(step(&w, 40.0), Work::None, "it rolls");
        w.player_mut().state.vel_ned_mps.x = 0.0;
        w.player_mut().state.gear.broken[1] = true;
        assert_eq!(step(&w, 41.0), Work::None, "a leg is folded");
        assert_eq!(w.player().id, PLAYER_ID);
    }
}
