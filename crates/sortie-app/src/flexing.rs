//! How the airframe gives under load: wings, tailplanes and fins on damped
//! springs, and what is heard of joints that slip meanwhile
//! (`docs/airframe-flex-plan.md`).
//!
//! It follows the flight model and never acts back on it.
//!
//! ESTIMATED: every stiffness, rate and size here. Fighters' wings ring at
//! several hertz; how far the tips go is set to be seen from the chase view.

use glam::{DVec3, Vec3};
use sortie_audio::FrameControls;
use sortie_core::rng::SplitMix64;
use sortie_render::aircraft::CockpitWorking;
use sortie_render::flex::AirframeFlex;
use sortie_sim::GRAVITY_MPS2;
use sortie_sim::aircraft::{AircraftSpec, AircraftState};

/// Step of the springs, seconds.
const STEP_S: f32 = 1.0 / 240.0;

/// Share of the jet's weight that is wing, with fuel and missiles: it hangs
/// on the lift of its own wing and does not bend it.
const WING_RELIEF: f64 = 0.25;
/// Rise of a wingtip at the limit load, in half spans.
const WING_RISE: f32 = 0.062;
/// Twist of a wingtip at the limit load, and by a full aileron at high speed.
const WASHOUT_RAD: f32 = 0.030;
const AILERON_TWIST_RAD: f32 = 0.028;
/// Movement of the tips of tailplanes and fins at full load, metres.
const TAIL_RISE_M: f32 = 0.075;
const FIN_SHIFT_M: f32 = 0.085;

/// Rings of each part, Hz, and how fast they die away.
const WING_HZ: f32 = 6.5;
const TWIST_HZ: f32 = 11.0;
const TAIL_HZ: f32 = 12.0;
const FIN_HZ: f32 = 15.0;
const DAMPING: f32 = 0.08;

/// Bending from the start of a roll, in limit loads per rad/s².
const ROLL_BENDS: f64 = 0.022;
/// Air pressure at which control surfaces work at full strength, Pa.
const FULL_QBAR_PA: f64 = 45_000.0;
/// Calibrated airspeeds at which fast air starts to shake the parts, and
/// shakes them most, m/s.
const FAST_AIR_MPS: (f64, f64) = (230.0, 400.0);

/// A mass on a damped spring, about its resting place 0. A load of 1 holds
/// it at 1.
#[derive(Debug, Clone, Copy, Default)]
struct Spring {
    at: f32,
    speed: f32,
}

impl Spring {
    fn step(&mut self, load: f32, hz: f32) {
        let w = std::f32::consts::TAU * hz;
        self.speed += (w * w * (load - self.at) - 2.0 * DAMPING * w * self.speed) * STEP_S;
        self.at += self.speed * STEP_S;
    }
}

/// Steady loads on one side, 1 at the limit, and the shaking of the air.
#[derive(Debug, Clone, Copy, Default)]
struct Loads {
    wing: [f32; 2],
    twist: [f32; 2],
    tail: [f32; 2],
    fin: f32,
    /// Buffet, `0..=1`.
    buffet: f32,
    /// Roughness of fast air and of a hard pull, `0..=1`.
    rough: f32,
}

impl Loads {
    fn of(st: &AircraftState, spec: &AircraftSpec, buffet: f32) -> Self {
        let limit_g = spec.limits.max_g_pos.max(1.0);
        // On its wheels the jet does not hang on its wings.
        let lift_g = if st.gear.weight_on_wheels {
            -st.last_aero.force_body_n.z / (st.total_mass_kg(spec) * GRAVITY_MPS2)
        } else {
            st.nz_g
        };
        // Zero is the shape in level flight, which the models show.
        let level = 1.0 - WING_RELIEF;
        let both = (lift_g - WING_RELIEF * st.nz_g - level) / (level * limit_g);
        // Rolling right starts with more lift on the left.
        let roll = (st.angular_accel_rad_s2.x * ROLL_BENDS).clamp(-0.35, 0.35);
        let press = (0.5 * 1.225 * st.cas_mps * st.cas_mps / FULL_QBAR_PA).min(1.2);
        let anim = st.animation_state(spec);
        let share = |rad: f32, most: f64| f64::from(rad) / most.max(0.05) * press;
        let wing = [both + roll, both - roll].map(|l| l.clamp(-0.6, 1.3) as f32);
        // An aileron that goes down lifts the trailing edge of its wing.
        let twist = [
            (wing[0], anim.flaperon_l_rad),
            (wing[1], anim.flaperon_r_rad),
        ]
        .map(|(bent, flap)| {
            let flap = share(flap, spec.aero.max_flaperon_rad) as f32;
            -WASHOUT_RAD * bent - AILERON_TWIST_RAD * flap
        });
        let tail = [anim.stabilator_l_rad, anim.stabilator_r_rad]
            .map(|d| (share(d, spec.aero.max_stabilator_rad)).clamp(-1.0, 1.0) as f32);
        // Slipping right pushes the fins to port, a rudder to port pushes
        // them to starboard.
        let slip = st.beta_rad / 0.12 * press;
        let fin = (slip - share(anim.rudder_rad, 0.5)).clamp(-1.0, 1.0) as f32;
        let (from, to) = FAST_AIR_MPS;
        let flying = f64::from(u8::from(!st.gear.weight_on_wheels));
        let fast = ((st.cas_mps - from) / (to - from)).clamp(0.0, 1.0);
        let pull = ((st.nz_g.abs() - 3.0) / 6.0).clamp(0.0, 1.0);
        Self {
            wing,
            twist,
            tail,
            fin,
            buffet,
            rough: (fast.max(pull) * flying) as f32,
        }
    }
}

/// The give of one jet.
#[derive(Debug, Clone)]
pub struct Flexing {
    rng: SplitMix64,
    started: bool,
    left_s: f32,
    time_s: f32,
    half_span_m: f32,
    wing: [Spring; 2],
    twist: [Spring; 2],
    tail: [Spring; 2],
    fin: [Spring; 2],
    /// Load a moment ago on each wing, and how fast it changes, 1/s.
    was: [f32; 2],
    changes: [f32; 2],
    /// How hard the joints of each side work, 1/s.
    work: [f32; 2],
    buffet: f32,
    push: Vec3,
}

impl Flexing {
    pub fn new(id: u32) -> Self {
        Self {
            rng: SplitMix64::new(0xF1E8_0000 ^ u64::from(id)),
            started: false,
            left_s: 0.0,
            time_s: 0.0,
            half_span_m: 0.0,
            wing: [Spring::default(); 2],
            twist: [Spring::default(); 2],
            tail: [Spring::default(); 2],
            fin: [Spring::default(); 2],
            was: [0.0; 2],
            changes: [0.0; 2],
            work: [0.0; 2],
            buffet: 0.0,
            push: Vec3::ZERO,
        }
    }

    /// Moves on by `dt_s`. `buffet` is `0` in smooth air to `1` at the stall.
    pub fn step(&mut self, st: &AircraftState, spec: &AircraftSpec, buffet: f32, dt_s: f32) {
        self.half_span_m = 0.5 * spec.aero.wingspan_m as f32;
        let loads = Loads::of(st, spec, buffet);
        if !self.started {
            // A jet that appears is already bent, not struck.
            self.started = true;
            self.was = loads.wing;
            self.rest_at(&loads);
        }
        self.left_s += dt_s.clamp(0.0, 0.1);
        while self.left_s >= STEP_S {
            self.left_s -= STEP_S;
            self.tick(&loads);
        }
        // What the seat pushes up with, loose things push down with.
        let f = st.specific_force_mps2 / GRAVITY_MPS2;
        let felt = DVec3::new(f.y, f.z, -f.x) / spec.limits.max_g_pos.max(1.0);
        let ease = 1.0 - (-18.0 * dt_s).exp();
        self.push += (felt.as_vec3().clamp_length_max(1.0) - self.push) * ease;
    }

    fn rest_at(&mut self, l: &Loads) {
        let still = |at| Spring { at, speed: 0.0 };
        self.wing = l.wing.map(still);
        self.twist = l.twist.map(still);
        self.tail = l.tail.map(still);
        self.fin = [still(l.fin); 2];
    }

    fn tick(&mut self, l: &Loads) {
        self.time_s = (self.time_s + STEP_S) % 3_600.0;
        self.buffet += (l.buffet - self.buffet) * 8.0 * STEP_S;
        let mut noise = || self.rng.next_f32() * 2.0 - 1.0;
        for i in 0..2 {
            let shake = 0.17 * l.buffet + 0.035 * l.rough;
            self.wing[i].step(l.wing[i] + shake * noise(), WING_HZ);
            let turn = WASHOUT_RAD * (0.5 * l.buffet + 0.1 * l.rough);
            self.twist[i].step(l.twist[i] + turn * noise(), TWIST_HZ);
            let shake = 0.5 * l.buffet + 0.10 * l.rough;
            self.tail[i].step(l.tail[i] + shake * noise(), TAIL_HZ);
            let shake = 0.8 * l.buffet + 0.12 * l.rough;
            self.fin[i].step(l.fin + shake * noise(), FIN_HZ);

            let change = (l.wing[i] - self.was[i]) * 9.0;
            self.was[i] += change * STEP_S;
            self.changes[i] = change;
            let work = self.wing[i].speed.abs();
            // Slipping joints settle a moment later than the wing.
            let per_s = if work > self.work[i] { 40.0 } else { 5.0 };
            self.work[i] += (work - self.work[i]) * per_s * STEP_S;
        }
    }

    /// The shape to draw.
    pub fn shape(&self) -> AirframeFlex {
        AirframeFlex {
            wing_m: self.wing.map(|s| s.at * WING_RISE * self.half_span_m),
            twist_rad: self.twist.map(|s| s.at),
            tail_m: self.tail.map(|s| s.at * TAIL_RISE_M),
            fin_m: self.fin.map(|s| s.at * FIN_SHIFT_M),
        }
    }

    /// What it does to the cockpit. `wheels` is the rumble of the ground,
    /// `0..=1`.
    pub fn cockpit(&self, wheels: f32) -> CockpitWorking {
        CockpitWorking {
            push: self.push,
            chatter: self.rattle(wheels),
            time_s: self.time_s,
        }
    }

    fn rattle(&self, wheels: f32) -> f32 {
        let work = 0.35 * (self.work[0].max(self.work[1]) - 0.3).clamp(0.0, 1.0);
        self.buffet.max(0.45 * wheels).max(work)
    }

    /// What is heard on board.
    pub fn heard(&self, wheels: f32) -> FrameControls {
        let ramp = |x: f32, from: f32, to: f32| ((x - from) / (to - from)).clamp(0.0, 1.0);
        let loaded = self.wing.map(|s| s.at.abs());
        FrameControls {
            work: std::array::from_fn(|i| {
                ramp(self.work[i], 0.24, 1.6) * (0.55 + 0.45 * loaded[i].min(1.0))
            }),
            groan: std::array::from_fn(|i| {
                ramp(self.changes[i].abs(), 0.10, 0.8) * ramp(loaded[i], 0.12, 0.55)
            }),
            rattle: self.rattle(wheels),
        }
    }
}

/// Shape of a jet of the title show under a steady `share` of its limit load.
pub fn steady(share: f32) -> AirframeFlex {
    /// Half the span of the F-16C.
    const HALF_SPAN_M: f32 = 4.72;
    AirframeFlex {
        wing_m: [share * WING_RISE * HALF_SPAN_M; 2],
        twist_rad: [-WASHOUT_RAD * share; 2],
        ..AirframeFlex::default()
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn jet(id: &str) -> AircraftSpec {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft");
        AircraftSpec::load(&data.join(id).join("aircraft.ron")).expect("spec")
    }

    fn level(spec: &AircraftSpec) -> AircraftState {
        AircraftState::airborne(spec, DVec3::new(0.0, 0.0, -3000.0), 0.0, 220.0, 0.5, 0.5)
    }

    fn run(f: &mut Flexing, st: &AircraftState, spec: &AircraftSpec, buffet: f32, s: f32) -> f32 {
        let mut highest = f32::MIN;
        for _ in 0..(s * 60.0) as u32 {
            f.step(st, spec, buffet, 1.0 / 60.0);
            highest = highest.max(f.shape().wing_m[0]);
        }
        highest
    }

    #[test]
    fn a_pull_bends_both_wings_up_past_their_rest_and_a_push_down() {
        for id in ["f16c", "f15c", "fa18c", "f22a", "f35a", "xf15"] {
            let spec = jet(id);
            let mut st = level(&spec);
            let mut f = Flexing::new(1);
            run(&mut f, &st, &spec, 0.0, 1.0);
            assert!(
                f.shape().wing_m[0].abs() < 0.01,
                "{id}: straight when level"
            );
            st.nz_g = spec.limits.max_g_pos;
            let highest = run(&mut f, &st, &spec, 0.0, 0.5);
            run(&mut f, &st, &spec, 0.0, 3.0);
            let rest = f.shape();
            assert!((0.18..0.5).contains(&rest.wing_m[0]), "{id}: {rest:?}");
            assert!((rest.wing_m[0] - rest.wing_m[1]).abs() < 0.03, "{id}");
            assert!(rest.twist_rad[0] < 0.0, "{id}: swept wings wash out");
            assert!(highest > 1.2 * rest.wing_m[0], "{id}: it swings past");
            st.nz_g = -2.0;
            run(&mut f, &st, &spec, 0.0, 3.0);
            assert!(f.shape().wing_m[0] < -0.05, "{id}");
        }
    }

    #[test]
    fn the_start_of_a_roll_bends_the_rising_wing_up() {
        let spec = jet("f16c");
        let mut st = level(&spec);
        let mut f = Flexing::new(1);
        st.angular_accel_rad_s2.x = 8.0;
        run(&mut f, &st, &spec, 0.0, 1.5);
        let wings = f.shape().wing_m;
        assert!(wings[0] > 0.03 && wings[1] < -0.03, "{wings:?}");
    }

    #[test]
    fn wings_hang_on_the_ground() {
        let spec = jet("f16c");
        let mut st = level(&spec);
        st.gear.weight_on_wheels = true;
        st.cas_mps = 0.0;
        let mut f = Flexing::new(1);
        run(&mut f, &st, &spec, 0.0, 1.0);
        assert!((-0.08..-0.01).contains(&f.shape().wing_m[0]));
    }

    #[test]
    fn level_flight_is_silent_a_hard_pull_and_buffet_are_not() {
        let spec = jet("f16c");
        let mut st = level(&spec);
        let mut f = Flexing::new(1);
        run(&mut f, &st, &spec, 0.0, 2.0);
        assert_eq!(f.heard(0.0), FrameControls::default());
        // A gentle turn: to 2 G within two seconds.
        for k in 0..120 {
            st.nz_g = 1.0 + f64::from(k) / 120.0;
            f.step(&st, &spec, 0.0, 1.0 / 60.0);
            assert!(f.heard(0.0).work[0] < 0.05, "{:?}", f.heard(0.0));
        }
        // To 8 G within a second.
        let (mut work, mut groan) = (0.0_f32, 0.0_f32);
        for k in 0..60 {
            st.nz_g = 2.0 + 6.0 * f64::from(k) / 60.0;
            f.step(&st, &spec, 0.0, 1.0 / 60.0);
            work = work.max(f.heard(0.0).work[0]);
            groan = groan.max(f.heard(0.0).groan[0]);
        }
        assert!(work > 0.25 && groan > 0.4, "{work} {groan}");
        run(&mut f, &st, &spec, 1.0, 1.0);
        assert!(f.heard(0.0).rattle > 0.9);
    }

    #[test]
    fn buffet_shakes_but_never_breaks_the_springs() {
        let spec = jet("fa18c");
        let st = level(&spec);
        let mut f = Flexing::new(7);
        let mut widest = 0.0_f32;
        for _ in 0..1200 {
            f.step(&st, &spec, 1.0, 1.0 / 60.0);
            let s = f.shape();
            widest = widest.max(s.fin_m[0].abs());
            assert!(s.wing_m[0].abs() < 0.25 && s.fin_m[0].abs() < 0.30, "{s:?}");
        }
        assert!(widest > 0.05, "{widest}");
    }

    #[test]
    fn loose_things_are_pushed_away_from_the_pull() {
        let spec = jet("f16c");
        let mut st = level(&spec);
        st.specific_force_mps2 = DVec3::new(0.0, 0.0, -9.0 * GRAVITY_MPS2);
        let mut f = Flexing::new(1);
        run(&mut f, &st, &spec, 0.0, 1.0);
        assert!(f.cockpit(0.0).push.y < -0.9, "{:?}", f.cockpit(0.0));
        // Pushed to starboard by the seat, they slide to port.
        st.specific_force_mps2 = DVec3::new(0.0, 4.0 * GRAVITY_MPS2, 0.0);
        run(&mut f, &st, &spec, 0.0, 1.0);
        assert!(f.cockpit(0.0).push.x > 0.3);
    }
}
