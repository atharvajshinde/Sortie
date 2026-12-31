//! Where moving things are drawn, between two physics ticks.
//!
//! Physics advances in fixed 120 Hz ticks, and frames rarely fall exactly on
//! one. Drawing the latest tick makes the world stand still for one frame
//! and jump two ticks in the next, which at 230 m/s is a 3.8 m stutter.
//! Everything is therefore drawn up to one tick (8.3 ms) in the past, at the
//! exact time the frame stands for. The simulation itself is not touched.

use glam::{DQuat, DVec3};
use sortie_sim::SIM_DT_S;
use sortie_sim::aircraft::AircraftState;
use sortie_sim::bombs::Bomb;
use sortie_sim::combat::CombatAircraft;
use sortie_sim::gun::Projectile;
use sortie_sim::loose::Loose;
use sortie_sim::missile::{ActiveMissile, Flare};

/// How far the drawn moment lies from the previous tick (`0`) to the latest
/// one (`1`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blend(f64);

impl Blend {
    /// From the time left over after the last whole tick.
    pub fn from_remainder(accumulator_s: f64) -> Self {
        Self((accumulator_s / SIM_DT_S).clamp(0.0, 1.0))
    }

    /// The aircraft's state with position, velocity and attitude blended.
    pub fn aircraft(self, ac: &CombatAircraft) -> AircraftState {
        let mut st = ac.state;
        let prev = &ac.prev_pose;
        st.pos_ned_m = prev.pos_ned_m.lerp(st.pos_ned_m, self.0);
        st.vel_ned_mps = prev.vel_ned_mps.lerp(st.vel_ned_mps, self.0);
        st.att = prev.att.slerp(st.att, self.0);
        st
    }

    /// Missile position, NED metres.
    pub fn missile(self, m: &ActiveMissile) -> DVec3 {
        m.prev_pos_ned_m.lerp(m.pos_ned_m, self.0)
    }

    /// Cannon round position, NED metres.
    pub fn projectile(self, p: &Projectile) -> DVec3 {
        p.prev_pos_ned_m.lerp(p.pos_ned_m, self.0)
    }

    /// Age at the drawn moment of something `age_s` old at the latest tick.
    pub fn age_s(self, age_s: f64) -> f64 {
        (age_s - (1.0 - self.0) * SIM_DT_S).max(0.0)
    }

    /// Something that moved at `vel` in the latest tick, NED metres.
    pub fn moved(self, pos: DVec3, vel: DVec3) -> DVec3 {
        pos - vel * ((1.0 - self.0) * SIM_DT_S)
    }

    /// Place and turn of something that has come off a jet.
    pub fn loose(self, l: &Loose) -> (DVec3, DQuat) {
        if l.still {
            return (l.pos_ned_m, l.att);
        }
        let turned = l.omega_body_rad_s * ((self.0 - 1.0) * SIM_DT_S);
        let att = l.att * DQuat::from_scaled_axis(turned);
        (self.moved(l.pos_ned_m, l.vel_ned_mps), att)
    }

    /// Something that turned at `rate` (NED rad/s) in the latest tick.
    pub fn turned(self, att: DQuat, rate: DVec3) -> DQuat {
        DQuat::from_scaled_axis(rate * ((self.0 - 1.0) * SIM_DT_S)) * att
    }

    /// Falling bomb's position, NED metres. Like flares, it barely turns
    /// within a tick.
    pub fn bomb(self, b: &Bomb) -> DVec3 {
        b.pos_ned_m - b.vel_ned_mps * ((1.0 - self.0) * SIM_DT_S)
    }

    /// Flare position, NED metres. Flares keep no previous position, but
    /// they barely turn within a tick.
    pub fn flare(self, f: &Flare) -> DVec3 {
        f.pos_ned_m - f.vel_ned_mps * ((1.0 - self.0) * SIM_DT_S)
    }
}
