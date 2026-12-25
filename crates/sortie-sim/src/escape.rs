//! An ejection as it is seen from outside: the canopy flies off, the seat
//! rises, seat and pilot part, the parachute opens, and the pilot drifts with
//! the wind to the ground or the sea.
//!
//! Who lives is decided in [`crate::ejection`]; this only shows it. The times
//! are those published for the ACES II (ejectionsite.com, "ACES II technical
//! data"): below 250 knots the parachute is fired after 0.20 s, the seat lets
//! go after 0.45 s and the parachute is full after 1.8 s; faster, a drogue
//! brakes the seat first and it is 1.17, 1.42 and 2.8 s; above 15,000 ft the
//! seat waits under its drogue. Sizes, masses and drag are estimates.

use glam::{DQuat, DVec3};
use sortie_core::breakup::{Breaks, Shape};

use crate::GRAVITY_MPS2;
use crate::aircraft::AircraftState;
use crate::atmosphere::AtmosphereSample;
use crate::ejection::{SEAT_FIRES_S, SEAT_MPS2, Verdict, equivalent_mps};
use crate::loose::{Loose, Surroundings};

/// Up to this equivalent airspeed no drogue is needed, m/s (250 knots).
const SLOW_MPS: f64 = 128.6;
/// The parachute stays shut above this height, metres (15,000 ft).
const HIGH_M: f64 = 4_572.0;
/// The parachute is fired, seconds after the seat: slow and fast.
const CHUTE_S: (f64, f64) = (0.20, 1.17);
/// The drogue is out, seconds after the seat.
const DROGUE_S: f64 = 0.17;
/// Coming down from above [`HIGH_M`], the seat waits this long.
const LOWER_S: f64 = 1.0;
/// Seat and pilot part, and the parachute is full, seconds after it was fired.
const PART_S: f64 = 0.25;
const FULL_S: f64 = 1.6;
/// The rocket burns this long, seconds (estimated: it carries a seat fired on
/// the ground to about 32 m, with the parachute opening on the way up).
const BURNS_S: f64 = 0.32;
/// The seat turns itself upright this quickly, 1/s (estimated).
const UPRIGHT_PER_S: f64 = 4.0;

/// Drag areas over mass, m²/kg: pilot in the seat, with the drogue, alone, and
/// under a parachute 8.5 m wide, which sinks at 6.4 m/s.
const SEATED: f64 = 0.8 / 230.0;
const DROGUE: f64 = 2.6 / 230.0;
const ALONE: f64 = 0.55 / 110.0;
const CHUTE: f64 = 43.0 / 110.0;
/// A parachute that did not have the time to open.
const STREAMER: f64 = 0.02;
/// Hardest pull of the lines, m/s².
const PULL_MPS2: f64 = 90.0;
/// Swinging under the parachute: rad/s, and how quickly it dies down, 1/s.
const SWINGS: f64 = 1.1;
const SWING_FADES: f64 = 0.35;

/// Hips above the soles, metres, and above the water when floating.
const HIPS_M: f64 = 1.0;
const FLOATS_M: f64 = -0.35;

/// The blown-off canopy as a flat body.
pub const CANOPY: Shape = Shape {
    middle_m: [0.0; 3],
    half_m: [1.25, 0.42, 0.28],
    points_m: &[
        [1.25, 0.0, 0.25],
        [-1.25, 0.42, 0.25],
        [-1.25, -0.42, 0.25],
        [0.2, 0.42, 0.25],
        [0.2, -0.42, 0.25],
        [0.0, 0.0, -0.28],
        [-1.0, 0.0, -0.22],
    ],
    stub_m: &[],
};
const CANOPY_KG_M2: f64 = 34.0;
/// The empty seat.
pub const SEAT: Shape = Shape {
    middle_m: [0.0; 3],
    half_m: [0.36, 0.26, 0.60],
    points_m: &[
        [0.36, 0.26, 0.60],
        [0.36, -0.26, 0.60],
        [-0.30, 0.26, 0.60],
        [-0.30, -0.26, 0.60],
        [-0.36, 0.22, -0.60],
        [-0.36, -0.22, -0.60],
        [0.36, 0.26, 0.10],
        [0.36, -0.26, 0.10],
    ],
    stub_m: &[],
};
const SEAT_KG_M2: f64 = 75.0;

/// One ejection on its way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Escape {
    /// Seconds since the handle was pulled.
    pub age_s: f64,
    /// The canopy of the jet.
    pub canopy: Loose,
    /// The seat, with the pilot in it until [`Self::has_parted`].
    pub seat: Loose,
    /// The pilot's hips, NED metres.
    pub pilot_ned_m: DVec3,
    /// Velocity of the pilot, NED m/s.
    pub vel_ned_mps: DVec3,
    /// From the pilot to the middle of the parachute.
    pub up: DVec3,
    /// Where the pilot faces, radians from north.
    pub heading_rad: f64,
    /// How far the parachute is open, `0..=1`.
    pub open: f64,
    /// The way the wind blew when the pilot came down, for the fallen
    /// parachute.
    pub lee: DVec3,
    /// Seconds since the pilot came down.
    pub down_s: Option<f64>,
    /// The pilot is in the water.
    pub wet: bool,
    /// How it ends.
    pub verdict: Verdict,
    up_rate: DVec3,
    fast: bool,
    /// Age at which the parachute is fired, once that is known.
    fired_s: Option<f64>,
}

impl Escape {
    /// The seat of this jet is about to fire.
    pub fn from_jet(jet: &AircraftState, breaks: &Breaks, verdict: Verdict) -> Self {
        let eye = DVec3::from(breaks.eye_m);
        let at = |body: DVec3| jet.pos_ned_m + jet.att * body;
        let spin = jet.omega_body_rad_s;
        let canopy = eye + DVec3::new(-0.4, 0.0, -0.1);
        let seat = eye + DVec3::new(-0.1, 0.0, 0.62);
        let nose = jet.att * DVec3::X;
        let high = jet.altitude_m() >= HIGH_M;
        let fast = high || equivalent_mps(jet) > SLOW_MPS;
        let chute_s = if fast { CHUTE_S.1 } else { CHUTE_S.0 };
        let vel_at = |arm: DVec3| jet.vel_ned_mps + jet.att * spin.cross(arm);
        Self {
            age_s: 0.0,
            canopy: Loose::new(
                at(canopy),
                vel_at(canopy) + jet.att * DVec3::new(-3.0, 0.6, -13.0),
                jet.att,
                spin + DVec3::new(0.7, 5.5, 0.4),
            ),
            seat: Loose::new(at(seat), vel_at(seat), jet.att, spin),
            pilot_ned_m: at(seat),
            vel_ned_mps: vel_at(seat),
            up: jet.att * DVec3::NEG_Z,
            heading_rad: nose.y.atan2(nose.x),
            open: 0.0,
            lee: nose.with_z(0.0).normalize_or(DVec3::X),
            down_s: None,
            wet: false,
            verdict,
            up_rate: DVec3::ZERO,
            fast,
            fired_s: (!high).then_some(SEAT_FIRES_S + chute_s),
        }
    }

    /// Whether the seat has left the jet.
    pub fn has_left(&self) -> bool {
        self.age_s > SEAT_FIRES_S
    }

    /// The rocket under the seat burns.
    pub fn burns(&self) -> bool {
        (SEAT_FIRES_S..SEAT_FIRES_S + BURNS_S).contains(&self.age_s)
    }

    /// Seconds since the parachute was fired; negative before.
    fn fired_ago_s(&self) -> f64 {
        self.fired_s.map_or(-1.0, |s| self.age_s - s)
    }

    /// The small parachute that brakes the seat is out.
    pub fn has_drogue(&self) -> bool {
        self.fast && self.age_s > SEAT_FIRES_S + DROGUE_S && !self.has_parted()
    }

    /// The parachute has been fired.
    pub fn has_chute(&self) -> bool {
        self.fired_ago_s() > 0.0
    }

    /// The pilot is out of the seat.
    pub fn has_parted(&self) -> bool {
        self.fired_ago_s() > PART_S
    }

    /// Moves everything on by one tick.
    pub fn step<G, W>(&mut self, around: &Surroundings<'_, G, W>, dt_s: f64)
    where
        G: Fn(f64, f64) -> f64,
        W: Fn(DVec3) -> DVec3,
    {
        self.age_s += dt_s;
        self.canopy.step(&CANOPY, CANOPY_KG_M2, around, dt_s);
        if self.fired_s.is_none() && -self.pilot_ned_m.z < HIGH_M {
            self.fired_s = Some(self.age_s + LOWER_S);
        }
        if self.has_parted() {
            self.seat.step(&SEAT, SEAT_KG_M2, around, dt_s);
        }
        if let Some(s) = &mut self.down_s {
            *s += dt_s;
            return;
        }
        self.fall(around, dt_s);
        self.swing(around, dt_s);
        if !self.has_parted() {
            self.ride(dt_s);
        }
        self.come_down(around);
    }

    /// Drag over mass now, m²/kg.
    fn drag(&self) -> f64 {
        let open = if self.verdict == Verdict::TooLow {
            STREAMER
        } else {
            self.open * self.open
        };
        let body = if self.has_parted() {
            ALONE
        } else if self.has_drogue() {
            DROGUE
        } else {
            SEATED
        };
        body + CHUTE * open
    }

    fn flow<G, W>(&self, around: &Surroundings<'_, G, W>) -> DVec3
    where
        W: Fn(DVec3) -> DVec3,
    {
        (around.wind_mps)(self.pilot_ned_m) - self.vel_ned_mps
    }

    fn fall<G, W>(&mut self, around: &Surroundings<'_, G, W>, dt_s: f64)
    where
        W: Fn(DVec3) -> DVec3,
    {
        self.open = (self.fired_ago_s() / FULL_S).clamp(0.0, 1.0);
        let air = AtmosphereSample::at_altitude(-self.pilot_ned_m.z).density_kg_m3;
        let flow = self.flow(around);
        let speed = flow.length();
        let pull = flow * (0.5 * air * self.drag() * speed).min(0.5 / dt_s);
        let mut push = pull.clamp_length_max(PULL_MPS2) + DVec3::Z * GRAVITY_MPS2;
        if self.burns() {
            push += self.seat.att * DVec3::NEG_Z * SEAT_MPS2;
        }
        if self.has_left() {
            self.vel_ned_mps += push * dt_s;
        }
        self.pilot_ned_m += self.vel_ned_mps * dt_s;
    }

    /// The parachute streams with the air, and swings once it is open.
    fn swing<G, W>(&mut self, around: &Surroundings<'_, G, W>, dt_s: f64)
    where
        W: Fn(DVec3) -> DVec3,
    {
        let to = self.flow(around).normalize_or(DVec3::NEG_Z);
        let w = SWINGS + 7.0 * (1.0 - self.open);
        let damping = SWING_FADES + 9.0 * (1.0 - self.open);
        self.up_rate += ((to - self.up) * w * w - self.up_rate * damping) * dt_s;
        self.up = (self.up + self.up_rate * dt_s).normalize_or(DVec3::NEG_Z);
    }

    /// The seat stays under the pilot, and steers itself upright.
    fn ride(&mut self, dt_s: f64) {
        self.seat.pos_ned_m = self.pilot_ned_m;
        self.seat.vel_ned_mps = self.vel_ned_mps;
        if self.has_left() {
            let upright = DQuat::from_rotation_z(self.heading_rad);
            self.seat.att = self
                .seat
                .att
                .slerp(upright, (UPRIGHT_PER_S * dt_s).min(1.0));
            // It is thrown back and tumbles once it is empty.
            self.seat.omega_body_rad_s = DVec3::new(0.8, 2.6, 0.5);
        }
    }

    fn come_down<G, W>(&mut self, around: &Surroundings<'_, G, W>)
    where
        G: Fn(f64, f64) -> f64,
        W: Fn(DVec3) -> DVec3,
    {
        if !self.has_left() {
            return;
        }
        let wet = around.solids.over_water(self.pilot_ned_m);
        let stands_m = if wet { FLOATS_M } else { HIPS_M };
        let depth_m = around.depth_m(self.pilot_ned_m) + stands_m;
        if depth_m <= 0.0 {
            return;
        }
        let wind = (around.wind_mps)(self.pilot_ned_m).with_z(0.0);
        self.lee = wind.try_normalize().unwrap_or(self.lee);
        self.pilot_ned_m.z -= depth_m;
        self.vel_ned_mps = DVec3::ZERO;
        self.wet = wet;
        self.down_s = Some(0.0);
    }
}

#[cfg(test)]
mod tests;
