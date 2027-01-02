//! When a taxiing jet is too fast for the ground crew's liking.

use glam::DVec3;

use crate::aircraft::AircraftState;
use crate::gear::Pavement;

/// Taxiing faster than this is too fast.
pub const HINT_ABOVE_MPS: f64 = 15.0;
/// The hint goes only below this, so that it does not flicker.
const HINT_BELOW_MPS: f64 = 14.0;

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

    fn field() -> Pavement {
        Pavement {
            centre_m: [9840.0, 7680.0],
            heading_rad: 340f64.to_radians(),
            half_length_m: 1500.0,
            half_width_m: 22.5,
            layout: Default::default(),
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
