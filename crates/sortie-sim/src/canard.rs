//! Canards: a pair of small all-moving wings ahead of the main one.
//!
//! Each is worked out by itself from the air that it meets, so what they do to
//! pitch, roll and yaw, and how they damp those, follows from where they sit.

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::aero::SurfaceShares;
use crate::table::Table1D;

/// Size, place and control of a pair of canards.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CanardSpec {
    /// Area of both, m².
    pub area_m2: f64,
    /// How far their centre of lift is ahead of the centre of gravity, metres.
    pub arm_m: f64,
    /// How far it is beside the middle, metres.
    pub lateral_m: f64,
    /// How far the tips are raised, degrees.
    pub dihedral_deg: f64,
    /// Lift coefficient on their own area over the angle to the air, degrees.
    pub cl_deg: Table1D,
    /// Drag due to lift: `CD = k CL²`. Drag without lift is in the jet's table.
    pub k_induced: f64,
    /// Farthest movement, leading edge up and leading edge down, degrees.
    pub max_up_deg: f64,
    /// See `max_up_deg`; a positive number.
    pub max_down_deg: f64,
    /// Fastest movement, deg/s.
    pub rate_deg_s: f64,
    /// Share of the angle of attack that they turn away from the wind: at 1.0
    /// they carry nothing until the flight computer wants something.
    pub follow_wind: f64,
    /// Deflection that goes with a full tail, degrees.
    pub pitch_deg: f64,
    /// Deflection of one against the other at full aileron, degrees.
    pub roll_deg: f64,
    /// The same at full rudder: raised tips turn lift into side force.
    pub yaw_deg: f64,
    /// Data source citation.
    pub source: String,
    /// True if any value is an estimate.
    pub estimated: bool,
}

impl CanardSpec {
    /// Checks that the numbers make sense.
    pub fn validate(&self) -> Result<(), String> {
        self.cl_deg.validate("canard cl_deg")?;
        let sane = self.area_m2 > 0.0
            && self.arm_m > 0.0
            && self.lateral_m > 0.0
            && self.max_up_deg > 0.0
            && self.max_down_deg > 0.0
            && self.rate_deg_s > 0.0;
        if sane {
            Ok(())
        } else {
            Err("invalid canards".to_owned())
        }
    }

    /// Where the flight computer wants the left and right one, radians: out of
    /// the wind's way, and from there on helping tail, ailerons and rudder.
    pub fn targets_rad(&self, shares: SurfaceShares, alpha_rad: f64) -> [f64; 2] {
        let both = -self.follow_wind * alpha_rad.to_degrees() - self.pitch_deg * shares.tail;
        // The left one up rolls the jet right and pulls the nose right.
        let apart = self.roll_deg * shares.roll - self.yaw_deg * shares.rudder;
        [both + apart, both - apart]
            .map(|d| d.clamp(-self.max_down_deg, self.max_up_deg).to_radians())
    }
}

/// Force and moment about the centre of gravity in body FRD axes, for the left
/// and right one at `deflection_rad`. `qbar_pa` is what still works at this
/// Mach number.
pub fn evaluate(
    spec: &CanardSpec,
    deflection_rad: [f64; 2],
    vel_air_body_mps: DVec3,
    omega_body_rad_s: DVec3,
    qbar_pa: f64,
) -> (DVec3, DVec3) {
    let (raised_sin, raised_cos) = spec.dihedral_deg.to_radians().sin_cos();
    let mut sum = (DVec3::ZERO, DVec3::ZERO);
    for (side, deflection) in [-1.0, 1.0].into_iter().zip(deflection_rad) {
        let at = DVec3::new(spec.arm_m, side * spec.lateral_m, 0.0);
        let air = vel_air_body_mps + omega_body_rad_s.cross(at);
        // Air from below the raised surface.
        let up = DVec3::new(0.0, -side * raised_sin, -raised_cos);
        let below = -air.dot(up);
        let flow = below.atan2(air.x);
        let cl = spec.cl_deg.eval((flow + deflection).to_degrees());
        let (s, c) = flow.sin_cos();
        let lift = DVec3::new(s, 0.0, 0.0) + up * c;
        let drag = DVec3::new(-c, 0.0, 0.0) + up * s;
        let force =
            (lift * cl + drag * (spec.k_induced * cl * cl)) * (0.5 * spec.area_m2 * qbar_pa);
        sum.0 += force;
        sum.1 += at.cross(force);
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> CanardSpec {
        CanardSpec {
            area_m2: 8.0,
            arm_m: 4.0,
            lateral_m: 2.0,
            dihedral_deg: 20.0,
            cl_deg: Table1D::new(vec![(-90.0, 0.0), (-20.0, -1.0), (20.0, 1.0), (90.0, 0.0)]),
            k_induced: 0.2,
            max_up_deg: 15.0,
            max_down_deg: 35.0,
            rate_deg_s: 60.0,
            follow_wind: 1.0,
            pitch_deg: 15.0,
            roll_deg: 5.0,
            yaw_deg: 10.0,
            source: "test".to_owned(),
            estimated: true,
        }
    }

    fn moment(shares: SurfaceShares, alpha_deg: f64, omega: DVec3) -> DVec3 {
        let (s, alpha) = (spec(), alpha_deg.to_radians());
        let air = DVec3::new(alpha.cos(), 0.0, alpha.sin()) * 100.0;
        evaluate(&s, s.targets_rad(shares, alpha), air, omega, 6_000.0).1
    }

    #[test]
    fn they_help_every_surface_the_right_way() {
        let share = |tail, roll, rudder| SurfaceShares { tail, roll, rudder };
        for alpha_deg in [0.0, 15.0] {
            let still = |s| moment(s, alpha_deg, DVec3::ZERO);
            assert!(still(share(-1.0, 0.0, 0.0)).y > 50_000.0, "nose up");
            assert!(still(share(1.0, 0.0, 0.0)).y < -50_000.0, "nose down");
            assert!(still(share(0.0, 1.0, 0.0)).x > 5_000.0, "right wing down");
            assert!(still(share(0.0, 0.0, -1.0)).z > 5_000.0, "nose right");
        }
    }

    #[test]
    fn at_rest_they_turn_with_the_wind_and_damp_the_swing() {
        let rest = SurfaceShares::default();
        for alpha_deg in [-5.0, 0.0, 10.0, 25.0] {
            let m = moment(rest, alpha_deg, DVec3::ZERO);
            // The raised tips meet a little less of it.
            assert!(m.length() < 12_000.0, "{alpha_deg}: {m}");
        }
        assert!(moment(rest, 0.0, DVec3::Y).y < moment(rest, 0.0, DVec3::ZERO).y);
        assert!(moment(rest, 0.0, DVec3::X).x < 0.0);
    }

    #[test]
    fn they_stop_at_their_travel() {
        let up = SurfaceShares {
            tail: -1.0,
            roll: 1.0,
            rudder: -1.0,
        };
        let s = spec();
        assert_eq!(s.targets_rad(up, 0.0)[0].to_degrees().round(), 15.0);
        let down = SurfaceShares {
            tail: 1.0,
            ..SurfaceShares::default()
        };
        assert_eq!(s.targets_rad(down, 0.6)[0].to_degrees().round(), -35.0);
    }
}
