//! Things that fly, tumble, bounce, slide and come to rest by themselves:
//! pieces of a jet, a blown-off canopy, an empty ejection seat.
//!
//! Each is a flat body whose points meet the ground one after the other.
//! ESTIMATED: drag, bounce and friction are set so that it looks right.

use glam::{DQuat, DVec3};
use sortie_core::breakup::Shape;

use crate::GRAVITY_MPS2;
use crate::atmosphere::AtmosphereSample;
use crate::solids::{SUNK_M, Solids};

/// Drag of a plate across the flow.
const PLATE_CD: f64 = 1.2;
/// How far ahead of the middle the air pushes, as a share of the half size.
const PUSH_AHEAD: f64 = 0.12;
/// Fastest it turns, rad/s, and how quickly the air slows that, 1/s.
const MOST_SPIN: f64 = 22.0;
const SPIN_FADES: f64 = 0.35;
/// Bounce of a hard touch, and friction on the ground.
const BOUNCE: f64 = 0.28;
const RUB: f64 = 0.55;
/// Slower than this it does not bounce, m/s.
const NO_BOUNCE_MPS: f64 = 1.5;
/// Slower than this for so long it lies still, m/s, rad/s and seconds.
const REST_MPS: f64 = 0.35;
const REST_SPIN: f64 = 0.5;
const REST_S: f64 = 0.4;
/// On the ground for this long, it lies still whatever it does.
const LONGEST_S: f64 = 20.0;
/// In water it slows down this quickly, 1/s, and then sinks, m/s.
const WATER_SLOWS: f64 = 3.0;
const SINKS_MPS: f64 = 1.1;

/// What loose things fly through and fall on.
#[derive(Debug, Clone, Copy)]
pub struct Surroundings<'a, G, W> {
    /// Height of the ground at the render world's `(x, z)`.
    pub ground_m: &'a G,
    /// Wind at a place, NED m/s.
    pub wind_mps: &'a W,
    /// Buildings and water.
    pub solids: &'a Solids,
}

impl<G, W> Surroundings<'_, G, W>
where
    G: Fn(f64, f64) -> f64,
{
    /// How far a point lies in the ground, metres; negative above it.
    pub fn depth_m(&self, at: DVec3) -> f64 {
        (self.ground_m)(at.y, -at.x) + at.z
    }

    /// Up from the ground at a place.
    fn normal(&self, at: DVec3) -> DVec3 {
        const STEP_M: f64 = 2.0;
        let g = |d: DVec3| self.depth_m((at + d * STEP_M).with_z(0.0));
        let slope = |d: DVec3| (g(d) - g(-d)) / (2.0 * STEP_M);
        DVec3::new(-slope(DVec3::X), -slope(DVec3::Y), -1.0).normalize()
    }
}

/// One loose thing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Loose {
    /// Its middle, NED metres.
    pub pos_ned_m: DVec3,
    /// Velocity, NED m/s.
    pub vel_ned_mps: DVec3,
    /// Attitude, body to NED.
    pub att: DQuat,
    /// Turning in its own axes, rad/s.
    pub omega_body_rad_s: DVec3,
    /// It has come to rest and moves no more.
    pub still: bool,
    /// Seconds it has been slow, and on the ground.
    slow_s: f64,
    down_s: f64,
}

impl Loose {
    /// Something that has just come loose.
    pub fn new(pos_ned_m: DVec3, vel_ned_mps: DVec3, att: DQuat, omega_body_rad_s: DVec3) -> Self {
        Self {
            pos_ned_m,
            vel_ned_mps,
            att,
            omega_body_rad_s,
            still: false,
            slow_s: 0.0,
            down_s: 0.0,
        }
    }

    /// Moves it on by one tick. `kg_m2` is its mass for each square metre of
    /// its largest side.
    pub fn step<G, W>(
        &mut self,
        shape: &Shape,
        kg_m2: f64,
        around: &Surroundings<'_, G, W>,
        dt_s: f64,
    ) where
        G: Fn(f64, f64) -> f64,
        W: Fn(DVec3) -> DVec3,
    {
        if self.still {
            return;
        }
        let half = DVec3::from(shape.half_m);
        // Areas and moments of inertia for each kilogram.
        let sides = DVec3::new(half.y * half.z, half.x * half.z, half.x * half.y) * 4.0;
        let mass_kg = kg_m2 * sides.max_element();
        let sq = half * half;
        let inertia = DVec3::new(sq.y + sq.z, sq.x + sq.z, sq.x + sq.y) / 3.0;

        let depth_m = around.depth_m(self.pos_ned_m);
        if depth_m > 0.0 && around.solids.over_water(self.pos_ned_m) {
            let fade = (-WATER_SLOWS * dt_s).exp();
            self.vel_ned_mps =
                DVec3::Z * SINKS_MPS + (self.vel_ned_mps - DVec3::Z * SINKS_MPS) * fade;
            self.omega_body_rad_s *= fade;
            self.still = depth_m > SUNK_M;
            self.fly(dt_s);
            return;
        }

        let air = AtmosphereSample::at_altitude(-self.pos_ned_m.z).density_kg_m3;
        let flow = self.att.inverse() * ((around.wind_mps)(self.pos_ned_m) - self.vel_ned_mps);
        let speed = flow.length();
        // Never more than half the flow in one tick.
        let most = 0.5 / dt_s;
        let k = (sides * (0.5 * air * PLATE_CD * speed / mass_kg)).min(DVec3::splat(most));
        let push = flow * k;
        self.vel_ned_mps += (self.att * push + DVec3::Z * GRAVITY_MPS2) * dt_s;
        if speed > 1.0 {
            let ahead = -flow / speed * half * PUSH_AHEAD;
            self.omega_body_rad_s += ahead.cross(push) / inertia * dt_s;
        }
        self.omega_body_rad_s *= 1.0 - SPIN_FADES * dt_s;
        self.omega_body_rad_s = self.omega_body_rad_s.clamp_length_max(MOST_SPIN);
        self.fly(dt_s);
        self.land(shape, half.length(), inertia, around, dt_s);
    }

    fn fly(&mut self, dt_s: f64) {
        self.pos_ned_m += self.vel_ned_mps * dt_s;
        let turn = DQuat::from_scaled_axis(self.omega_body_rad_s * dt_s);
        self.att = (self.att * turn).normalize();
    }

    fn land<G, W>(
        &mut self,
        shape: &Shape,
        reach_m: f64,
        inertia: DVec3,
        around: &Surroundings<'_, G, W>,
        dt_s: f64,
    ) where
        G: Fn(f64, f64) -> f64,
    {
        let near_ground = around.depth_m(self.pos_ned_m) > -2.0 * reach_m;
        let middle = DVec3::from(shape.middle_m);
        let (mut deepest, mut out) = (0.0_f64, DVec3::NEG_Z);
        let mut touches = false;
        for p in shape.points_m {
            let arm = self.att * (DVec3::from(*p) - middle);
            let at = self.pos_ned_m + arm;
            let depth = if near_ground {
                around.depth_m(at)
            } else {
                -1.0
            };
            let met = if depth > 0.0 {
                Some((around.normal(at), depth))
            } else {
                around.solids.way_out(at, around.ground_m)
            };
            let Some((normal, depth)) = met else { continue };
            touches = true;
            if depth > deepest {
                (deepest, out) = (depth, normal);
            }
            self.bounce(arm, normal, inertia);
        }
        self.pos_ned_m += out * (deepest - 0.01).max(0.0) * 0.5;
        if !touches {
            self.slow_s = 0.0;
            return;
        }
        self.down_s += dt_s;
        // Bending metal and torn earth take the spin out of it.
        self.omega_body_rad_s *= 1.0 - (2.0 * dt_s);
        let slow =
            self.vel_ned_mps.length() < REST_MPS && self.omega_body_rad_s.length() < REST_SPIN;
        self.slow_s = if slow { self.slow_s + dt_s } else { 0.0 };
        if self.slow_s > REST_S || self.down_s > LONGEST_S {
            self.vel_ned_mps = DVec3::ZERO;
            self.omega_body_rad_s = DVec3::ZERO;
            self.still = true;
        }
    }

    /// Stops the point at `arm` from going on against `normal`. Everything is
    /// for one kilogram.
    fn bounce(&mut self, arm: DVec3, normal: DVec3, inertia: DVec3) {
        let speed_at = |s: &Self| s.vel_ned_mps + (s.att * s.omega_body_rad_s).cross(arm);
        let turn = |s: &Self, dir: DVec3| (s.att.inverse() * arm.cross(dir)) / inertia;
        let give = |s: &Self, dir: DVec3| 1.0 + (s.att * turn(s, dir)).cross(arm).dot(dir);
        let into = -speed_at(self).dot(normal);
        if into <= 0.0 {
            return;
        }
        let back = if into > NO_BOUNCE_MPS { BOUNCE } else { 0.0 };
        let hard = (1.0 + back) * into / give(self, normal);
        self.vel_ned_mps += normal * hard;
        self.omega_body_rad_s += turn(self, normal) * hard;
        let v = speed_at(self);
        let along = v - normal * v.dot(normal);
        let slip = along.length();
        if slip > 1e-6 {
            let dir = -along / slip;
            let brake = (RUB * hard).min(slip / give(self, dir));
            self.vel_ned_mps += dir * brake;
            self.omega_body_rad_s += turn(self, dir) * brake;
        }
    }
}
