//! A driver that taxis a jet along a route with the pilot's own controls.

use glam::DVec3;

use crate::aircraft::{AircraftSpec, AircraftState, ControlInputs};
use crate::airfield::TaxiRoute;

/// It aims for the point of the route that it reaches in this time, seconds,
/// but never nearer than [`AIM_NEAR_M`].
const AIM_AHEAD_S: f64 = 1.0;
const AIM_NEAR_M: f64 = 7.0;
/// Where the route's end makes it brake to a stop, metres.
const STOP_WITHIN_M: f64 = 3.0;
/// Throttle that holds a taxi speed, more for each m/s too slow, and most.
const THROTTLE: (f64, f64, f64) = (0.03, 0.10, 0.45);
/// Brake for each m/s too fast.
const BRAKE_PER_MPS: f64 = 0.25;

/// The controls that keep `state` on `route` now. At its end the jet stands
/// with the brakes on, lined up on the runway.
pub fn drive(spec: &AircraftSpec, state: &AircraftState, route: &TaxiRoute) -> ControlInputs {
    let stop = ControlInputs {
        gear_down: true,
        brake_l: 1.0,
        brake_r: 1.0,
        ..ControlInputs::default()
    };
    let (nose, main) = (
        spec.gear.nose.contact_body_m,
        spec.gear.main_l.contact_body_m,
    );
    // The main wheels follow the line, as a car's rear axle does.
    let axle = state.pos_ned_m + state.att * DVec3::new(main[0], 0.0, 0.0);
    let Some(place) = route.nearest(axle.y, -axle.x) else {
        return stop;
    };
    let left_m = route.length_m() - place.distance_m;
    if left_m < STOP_WITHIN_M {
        return stop;
    }
    let speed = state.vel_ned_mps.dot(state.att * DVec3::X);
    let ahead = (speed * AIM_AHEAD_S).max(AIM_NEAR_M);
    let Some(aim) = route.at(place.distance_m + ahead) else {
        return stop;
    };
    let to = DVec3::new(-aim.ground_m[1] - axle.x, aim.ground_m[0] - axle.y, 0.0);
    let to = state.att.conjugate() * to;
    // The circle that touches the jet's axis at the main wheels and meets
    // the aim (pure pursuit, Coulter 1992).
    let curve = 2.0 * to.y / (to.x * to.x + to.y * to.y).max(1.0);
    let angle = ((nose[0] - main[0]) * curve).atan();
    let yaw = angle / spec.gear.steer_limit_rad(speed.abs()).max(1e-3);

    let wanted = route
        .at(place.distance_m + speed.max(0.0))
        .map_or(0.0, |p| p.speed_mps);
    let short = wanted - speed;
    let (hold, per_mps, most) = THROTTLE;
    let brake = (-short * BRAKE_PER_MPS).clamp(0.0, 1.0);
    ControlInputs {
        yaw: yaw.clamp(-1.0, 1.0),
        throttle: if short > 0.0 {
            (hold + per_mps * short).min(most)
        } else {
            0.0
        },
        brake_l: brake,
        brake_r: brake,
        ..stop
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SIM_DT_S;
    use crate::aircraft::{step_aircraft, test_jets};
    use crate::airfield::{RunwayEnd, TAXI_LIMIT_MPS, parking_spot, taxi_route};
    use crate::gear::Pavement;

    /// Drives one jet to one end of the Sierra's runway.
    fn taxi(spec: &AircraftSpec, end: RunwayEnd) {
        let field = Pavement {
            centre_m: [9840.0, 7680.0],
            heading_rad: 340f64.to_radians(),
            half_length_m: 1500.0,
            half_width_m: 22.5,
        };
        let spot = parking_spot(&field, spec.aero.wingspan_m).expect("spot");
        let route = taxi_route(&field, &spot, end);
        let [x, z] = spot.ground_m;
        let mut st = AircraftState::on_runway(spec, x, z, 0.0, spot.heading_rad, 0.9);
        let (mut off, mut bank, mut fastest, mut slip) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
        let mut seconds = 0.0;
        loop {
            let inputs = drive(spec, &st, &route);
            step_aircraft(spec, &mut st, &inputs, DVec3::ZERO, &|_, _| 0.0, SIM_DT_S);
            seconds += SIM_DT_S;
            assert!(!st.gear.crashed, "{} {end:?}: crashed", spec.id);
            for strut in [&spec.gear.nose, &spec.gear.main_l, &spec.gear.main_r] {
                let wheel = st.pos_ned_m + st.att * DVec3::from(strut.contact_body_m);
                assert!(field.covers(wheel.y, -wheel.x), "{}: off", spec.id);
            }
            let main = st.att * DVec3::new(spec.gear.main_l.contact_body_m[0], 0.0, 0.0);
            let axle = st.pos_ned_m + main;
            let place = route.nearest(axle.y, -axle.x).expect("place");
            off = off.max(place.right_m.abs());
            bank = bank.max(st.euler_rad().2.abs().to_degrees());
            fastest = fastest.max(st.vel_ned_mps.length());
            slip = slip.max((st.att.conjugate() * st.vel_ned_mps).y.abs());
            if inputs.brake_l >= 1.0 && st.vel_ned_mps.length() < 0.05 && seconds > 30.0 {
                break;
            }
            assert!(seconds < 300.0, "{} {end:?}: {place:?}", spec.id);
        }
        println!(
            "{} {end:?}: {seconds:.0} s, {off:.2} m off, bank {bank:.1}, {fastest:.1} m/s, slip {slip:.2}",
            spec.id
        );
        assert!(off < 1.5, "{} {end:?}: {off:.2} m beside", spec.id);
        assert!(bank < 4.0 && fastest < TAXI_LIMIT_MPS, "{}", spec.id);
        // Lined up on the runway.
        let (across, _) = field.runway_space(st.pos_ned_m.y, -st.pos_ned_m.x);
        assert!(across.abs() < 0.5, "{} {end:?}: {across:.2}", spec.id);
        let heading = st.euler_rad().0 - end.heading_rad(&field);
        assert!(heading.sin().abs() < 0.02 && heading.cos() > 0.0);
    }

    #[test]
    fn every_jet_taxis_from_its_stand_to_the_near_end() {
        test_jets().iter().for_each(|j| taxi(j, RunwayEnd::Near));
    }

    #[test]
    fn every_jet_taxis_from_its_stand_to_the_far_end() {
        test_jets().iter().for_each(|j| taxi(j, RunwayEnd::Far));
    }
}
