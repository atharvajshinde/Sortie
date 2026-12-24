//! Where the ground crew and the chocks belong beside a jet, and when a
//! taxiing jet is too fast, as plain numbers.

use glam::DVec3;

use crate::aircraft::{AircraftSpec, AircraftState};
use crate::airfield::ParkingSpot;
use crate::gear::Pavement;

/// The crew member stands this far ahead of the nosewheel (estimated: far
/// enough to be seen over the nose from the cockpit).
const AHEAD_M: f64 = 10.0;
/// And this far outside the wingtip's path.
const OUTSIDE_M: f64 = 2.0;

/// Taxiing faster than this is too fast.
pub const HINT_ABOVE_MPS: f64 = 15.0;
/// The hint goes only below this, so that it does not flicker.
const HINT_BELOW_MPS: f64 = 14.0;

/// A place on the ground and a direction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroundPlace {
    /// x (east) and z (south) of the render world, metres.
    pub ground_m: [f64; 2],
    /// 0 = north, clockwise.
    pub heading_rad: f64,
}

/// Point `ahead` and `right` of a place, metres.
fn beside(at: [f64; 2], heading_rad: f64, ahead: f64, right: f64) -> [f64; 2] {
    let (s, c) = heading_rad.sin_cos();
    [at[0] + s * ahead + c * right, at[1] - c * ahead + s * right]
}

/// Where the crew member stands for a jet on `spot`: ahead and to the left,
/// outside the path of the wings, facing the cockpit.
pub fn crew_place(spec: &AircraftSpec, spot: &ParkingSpot) -> GroundPlace {
    let nose = spec.gear.nose.contact_body_m[0];
    let left = 0.5 * spec.aero.wingspan_m + OUTSIDE_M;
    let ground_m = beside(spot.ground_m, spot.heading_rad, nose + AHEAD_M, -left);
    let pilot = beside(spot.ground_m, spot.heading_rad, nose, 0.0);
    GroundPlace {
        ground_m,
        heading_rad: (pilot[0] - ground_m[0]).atan2(ground_m[1] - pilot[1]),
    }
}

/// Where the left and the right main wheel touch the ground, for the chocks.
pub fn chock_places(spec: &AircraftSpec, spot: &ParkingSpot) -> [GroundPlace; 2] {
    [&spec.gear.main_l, &spec.gear.main_r].map(|strut| {
        let [ahead, right, _] = strut.contact_body_m;
        GroundPlace {
            ground_m: beside(spot.ground_m, spot.heading_rad, ahead, right),
            heading_rad: spot.heading_rad,
        }
    })
}

/// Whether to tell the pilot to slow down; `shown` is the answer of the last
/// frame. A take-off or landing run on the runway is never too fast.
pub fn taxis_too_fast(fields: &[Pavement], state: &AircraftState, shown: bool) -> bool {
    let p: DVec3 = state.pos_ned_m;
    let speed = state.vel_ned_mps.truncate().length();
    let limit = if shown {
        HINT_BELOW_MPS
    } else {
        HINT_ABOVE_MPS
    };
    state.gear.weight_on_wheels
        && !state.gear.crashed
        && speed > limit
        && !fields.iter().any(|f| f.on_runway(p.y, -p.x))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aircraft::test_jets;
    use crate::airfield::{RunwayEnd, WIDEST_JET_M, parking_spot, taxi_route};
    use glam::DVec2;

    fn field() -> Pavement {
        Pavement {
            centre_m: [9840.0, 7680.0],
            heading_rad: 340f64.to_radians(),
            half_length_m: 1500.0,
            half_width_m: 22.5,
        }
    }

    #[test]
    fn the_crew_stands_on_the_apron_clear_of_the_wings_all_the_way() {
        let f = field();
        for jet in test_jets() {
            let half_span = 0.5 * jet.aero.wingspan_m;
            let spot = parking_spot(&f, jet.aero.wingspan_m).expect("spot");
            let crew = crew_place(&jet, &spot);
            let [x, z] = crew.ground_m;
            assert!(f.covers(x, z), "{}", jet.id);
            for end in [RunwayEnd::Near, RunwayEnd::Far] {
                let route = taxi_route(&f, &spot, end);
                let nearest = (route.points.iter())
                    .map(|p| DVec2::from(p.ground_m).distance(DVec2::new(x, z)))
                    .fold(f64::INFINITY, f64::min);
                assert!(
                    nearest > half_span + 1.0,
                    "{} {end:?}: {nearest:.1} m",
                    jet.id
                );
            }
            // Between this jet and the next stand's.
            let (_, along) = f.runway_space(x, z);
            for taken in sortie_core::airfield::PARKED_STANDS {
                let middle = f64::from(taken) * sortie_core::airfield::STAND_M;
                assert!((along - middle).abs() > 0.5 * WIDEST_JET_M, "{}", jet.id);
            }
        }
    }

    #[test]
    fn the_crew_looks_at_the_cockpit_and_chocks_lie_at_the_main_wheels() {
        let f = field();
        for jet in test_jets() {
            let spot = parking_spot(&f, jet.aero.wingspan_m).expect("spot");
            let crew = crew_place(&jet, &spot);
            let nose = beside(
                spot.ground_m,
                spot.heading_rad,
                jet.gear.nose.contact_body_m[0],
                0.0,
            );
            let to = DVec2::from(nose) - DVec2::from(crew.ground_m);
            let looks = DVec2::new(crew.heading_rad.sin(), -crew.heading_rad.cos());
            assert!(to.normalize().dot(looks) > 0.999);
            let [l, r] = chock_places(&jet, &spot).map(|c| DVec2::from(c.ground_m));
            let track = 2.0 * jet.gear.main_r.contact_body_m[1];
            assert!((l.distance(r) - track).abs() < 1e-6);
        }
    }

    #[test]
    fn the_hint_is_for_taxiing_only() {
        let f = field();
        let jet = &test_jets()[0];
        let at = |across: f64, speed: f64, shown: bool| {
            let [x, z] = f.world_xz(across, 200.0);
            let mut st = AircraftState::on_runway(jet, x, z, 0.0, f.heading_rad, 0.9);
            st.vel_ned_mps = st.att * DVec3::new(speed, 0.0, 0.0);
            st.gear.weight_on_wheels = speed < 90.0;
            taxis_too_fast(&[f], &st, shown)
        };
        assert!(!at(125.0, 14.5, false), "a normal taxi speed");
        assert!(at(125.0, 15.5, false) && at(125.0, 14.5, true));
        assert!(!at(125.0, 13.0, true));
        assert!(!at(0.0, 60.0, false), "a take-off run");
        assert!(!at(125.0, 100.0, false), "in the air");
    }
}
