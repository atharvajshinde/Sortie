//! An ejection as it is seen from outside: the canopy flies off, the seat
//! rises, seat and pilot part, the parachute opens, and the pilot drifts with
//! the wind to the ground or the sea.
//!
//! Who lives is decided in [`crate::ejection`]; this only shows it. The times
//! are those published for the ACES II (ejectionsite.com, "ACES II technical
//! data"): below 250 knots the parachute is fired after 0.20 s, the seat lets
//! go after 0.45 s and the parachute is full after 1.8 s; faster, a drogue
//! brakes the seat first and it is 1.17, 1.42 and 2.8 s; above 15,000 ft the
//! seat waits under its drogue. Sizes, masses and drag are estimates, and so
//! is how seat and pilot turn: the seat keeps the attitude of the jet on its
//! rails, tips back as it leaves them, and is swung round by its drogue or
//! held by its pitch rocket; the pilot is swung under the parachute.

use glam::{DMat3, DQuat, DVec3};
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
/// But not that near to the ground, metres: over mountains higher than that
/// it would never open. A concession of the game.
const LEFT_TO_FALL_M: f64 = 1_200.0;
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
/// Length of the rails on which the seat leaves the jet, metres.
const RAILS_M: f64 = 1.1;
/// How quickly the seat tips back when it leaves them, rad/s.
const TIPS_RAD_S: f64 = 2.2;
/// How the seat is turned by its pitch rocket, and by its drogue: rad/s, and
/// the share of critical damping.
const STEERS: (f64, f64) = (6.0, 0.55);
const TOWED: (f64, f64) = (7.5, 0.30);
/// The same for the pilot below the parachute, streaming and open.
const HANGS: ((f64, f64), (f64, f64)) = ((9.0, 0.35), (4.2, 0.16));
/// The pilot turns slowly under the lines, rad and rad/s.
const TWISTS: (f64, f64) = (0.45, 0.55);
/// The survival kit drops on its line this long after seat and pilot part,
/// seconds.
const KIT_S: f64 = 4.0;
/// Places kept of the trail of the rocket.
pub const TRAIL: usize = 12;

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
    /// Turn of the pilot's body, body to NED: ahead, right, down.
    pub body: DQuat,
    /// Where the rocket has burned, first to last, and when. Smoke stays there.
    pub trail: [(DVec3, f64); TRAIL],
    /// How many of these are filled.
    pub trail_len: usize,
    /// How the body and, before that, the seat turns, NED rad/s.
    pub turn_rate: DVec3,
    /// How far the seat has moved along its rails, metres.
    risen_m: f64,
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
        let canopy = Self::canopy_middle_m(breaks);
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
            body: jet.att,
            trail: [(DVec3::ZERO, 0.0); TRAIL],
            trail_len: 0,
            turn_rate: jet.att * spin,
            risen_m: 0.0,
            up_rate: DVec3::ZERO,
            fast,
            fired_s: (!high).then_some(SEAT_FIRES_S + chute_s),
        }
    }

    /// Middle of the canopy while it is shut, body metres.
    pub fn canopy_middle_m(breaks: &Breaks) -> DVec3 {
        DVec3::from(breaks.eye_m) + DVec3::new(-0.4, 0.0, -0.1)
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

    /// Seconds since seat and pilot parted, if they have.
    pub fn parted_ago_s(&self) -> Option<f64> {
        Some(self.fired_ago_s() - PART_S).filter(|s| *s > 0.0)
    }

    /// Seconds since the parachute was fired, if it was.
    pub fn chute_age_s(&self) -> Option<f64> {
        Some(self.fired_ago_s()).filter(|s| *s > 0.0)
    }

    /// Seconds since the drogue was fired.
    pub fn drogue_age_s(&self) -> f64 {
        self.age_s - SEAT_FIRES_S - DROGUE_S
    }

    /// Seconds since the survival kit dropped on its line. It stays on a
    /// pilot who never got a parachute, or who is down before.
    pub fn kit_age_s(&self) -> Option<f64> {
        let flew_s = self.parted_ago_s()? - self.down_s.unwrap_or(0.0);
        let hangs = self.verdict != Verdict::TooLow && flew_s > KIT_S;
        hangs.then(|| self.parted_ago_s().unwrap_or(0.0) - KIT_S)
    }

    /// The seat is still on its rails.
    pub fn on_rails(&self) -> bool {
        self.risen_m < RAILS_M
    }

    /// Moves everything on by one tick.
    pub fn step<G, W>(&mut self, around: &Surroundings<'_, G, W>, dt_s: f64)
    where
        G: Fn(f64, f64) -> f64,
        W: Fn(DVec3) -> DVec3,
    {
        self.age_s += dt_s;
        self.canopy.step(&CANOPY, CANOPY_KG_M2, around, dt_s);
        let low =
            -self.pilot_ned_m.z < HIGH_M || around.depth_m(self.pilot_ned_m) > -LEFT_TO_FALL_M;
        if self.fired_s.is_none() && low {
            self.fired_s = Some(self.age_s + LOWER_S);
        }
        if self.has_parted() {
            if self.fired_ago_s() - PART_S <= dt_s {
                // Empty, it is thrown back and tumbles.
                self.seat.omega_body_rad_s += DVec3::new(0.8, 2.6, 0.5);
            }
            self.seat.step(&SEAT, SEAT_KG_M2, around, dt_s);
        }
        if let Some(s) = &mut self.down_s {
            *s += dt_s;
            return;
        }
        self.fall(around, dt_s);
        self.swing(around, dt_s);
        if self.has_parted() {
            self.hang(dt_s);
        } else {
            self.ride(self.flow(around), dt_s);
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

    /// Turns the body towards `to` like a spring of `w` rad/s with this share
    /// of critical damping.
    fn turn_to(&mut self, to: DQuat, (w, damping): (f64, f64), dt_s: f64) {
        let mut off = to * self.body.inverse();
        if off.w < 0.0 {
            off = -off;
        }
        self.turn_rate +=
            (off.to_scaled_axis() * w * w - self.turn_rate * 2.0 * damping * w) * dt_s;
        self.spin(dt_s);
    }

    fn spin(&mut self, dt_s: f64) {
        self.body = (DQuat::from_scaled_axis(self.turn_rate * dt_s) * self.body).normalize();
    }

    /// Pilot and seat are one body: on the rails it turns with the jet, then
    /// its pitch rocket holds it upright, or the drogue pulls its back round.
    fn ride(&mut self, flow: DVec3, dt_s: f64) {
        if self.on_rails() {
            if self.has_left() {
                let burned_s = self.age_s - SEAT_FIRES_S;
                self.risen_m = 0.5 * SEAT_MPS2 * burned_s * burned_s;
            }
            self.spin(dt_s);
            if !self.on_rails() {
                self.turn_rate += self.body * DVec3::Y * TIPS_RAD_S;
            }
        } else if self.has_drogue() {
            let ahead = -flow.normalize_or(DVec3::X);
            self.turn_to(facing(ahead, DVec3::Z, self.heading_rad), TOWED, dt_s);
        } else {
            self.turn_to(DQuat::from_rotation_z(self.heading_rad), STEERS, dt_s);
        }
        self.seat.pos_ned_m = self.pilot_ned_m;
        self.seat.vel_ned_mps = self.vel_ned_mps;
        self.seat.att = self.body;
        self.seat.omega_body_rad_s = self.body.inverse() * self.turn_rate;
        self.leave_smoke();
    }

    fn leave_smoke(&mut self) {
        let share = (self.age_s - SEAT_FIRES_S) / BURNS_S;
        let due = self.trail_len as f64 / (TRAIL - 1) as f64;
        if self.trail_len < TRAIL && share >= due {
            let under = self.pilot_ned_m + self.body * DVec3::new(-0.2, 0.0, 0.7);
            self.trail[self.trail_len] = (under, self.age_s);
            self.trail_len += 1;
        }
    }

    /// The pilot swings below the lines, later than they do.
    fn hang(&mut self, dt_s: f64) {
        let (streams, open) = HANGS;
        let k = self.open * self.open;
        let how = (
            streams.0 + (open.0 - streams.0) * k,
            streams.1 + (open.1 - streams.1) * k,
        );
        let hung_s = self.parted_ago_s().unwrap_or(0.0);
        let twist = TWISTS.0 * (hung_s * TWISTS.1).sin();
        let (sin, cos) = (self.heading_rad + twist).sin_cos();
        // Upright below the lines; ahead is what is left of the heading.
        let down = -self.up;
        let ahead = DVec3::new(cos, sin, 0.0);
        let ahead = (ahead - down * ahead.dot(down)).normalize_or(self.body * DVec3::X);
        self.turn_to(facing(ahead, down, self.heading_rad), how, dt_s);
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

/// The turn that looks along `ahead` with its feet as near to `down` as they
/// can be; `heading_rad` helps out if both are the same.
fn facing(ahead: DVec3, down: DVec3, heading_rad: f64) -> DQuat {
    let level = DVec3::new(-heading_rad.sin(), heading_rad.cos(), 0.0);
    let right = down.cross(ahead).try_normalize().unwrap_or(level);
    let down = ahead.cross(right).normalize_or(DVec3::Z);
    DQuat::from_mat3(&DMat3::from_cols(right.cross(down), right, down)).normalize()
}

#[cfg(test)]
mod tests;
