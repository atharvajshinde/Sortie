//! Movement of the pilot's head in the cockpit.
//!
//! The head is a spring that follows where the pilot wants to look: it starts
//! and stops smoothly, and its top speed makes large turns take longer. The
//! eyes sit ahead of and above the neck, so turning the head also moves them.
//! G, buffet and touchdown push it about.
//!
//! Angles are in the jet's frame: yaw `+` right, pitch `+` up, roll `+`
//! clockwise as the pilot sees it. Offsets are in cockpit space (`+X` left,
//! `+Y` up, `+Z` forward).
//!
//! ESTIMATED: every size, limit and strength here is set by eye, not taken from
//! a measurement of pilots.

use glam::{Quat, Vec3};

/// Resting head pitch: frames the HUD, glare shield and displays.
pub const REST_PITCH_RAD: f32 = -8.0 * std::f32::consts::PI / 180.0;
/// Farthest the head and eyes turn to either side.
pub const MAX_YAW_RAD: f32 = 155.0 * std::f32::consts::PI / 180.0;
/// Farthest they look down and up.
pub const PITCH_RANGE_RAD: (f32, f32) = (
    -60.0 * std::f32::consts::PI / 180.0,
    85.0 * std::f32::consts::PI / 180.0,
);

/// Eyes from the pivot of the neck.
const EYES_FROM_NECK_M: Vec3 = Vec3::new(0.0, 0.085, 0.095);
/// Room for the eyes round the design eye point: seat behind, canopy above and
/// to the sides, HUD ahead.
const ROOM_MIN_M: Vec3 = Vec3::new(-0.15, -0.09, -0.10);
const ROOM_MAX_M: Vec3 = Vec3::new(0.15, 0.05, 0.13);

/// Top speed of the head at 1 G and 100% turn speed, rad/s.
const TOP_SPEED_RAD_S: f32 = 5.2;
/// Stiffness of the head's spring when it follows a target, 1/s.
const FOLLOW_PER_S: f32 = 9.0;
/// The same while the player steers it: quick, but with the weight of a head.
const STEER_PER_S: f32 = 14.0;

/// The neck gets stiff past the first angle; at the second it stops.
const STIFF_YAW_RAD: (f32, f32) = (95.0 * std::f32::consts::PI / 180.0, MAX_YAW_RAD);
/// Least part of a push that still moves a stiff neck.
const STIFFEST: f32 = 0.12;

/// The head leans into a turn: seconds of turn rate, and its limit.
const TURN_LEAN_S: f32 = 0.014;
const TURN_LEAN_MAX_RAD: f32 = 2.5 * std::f32::consts::PI / 180.0;
/// The eyes rise and fall with the breath.
const BREATH_M: f32 = 0.0018;
const BREATH_HZ: f32 = 0.27;

/// Most the head tilts towards the horizon in a turn, radians.
const TILT_RAD: f32 = 12.0 * std::f32::consts::PI / 180.0;
/// Head lag in a roll, radians per rad/s of roll rate, and its limit.
const ROLL_LAG_S: f32 = 0.022;
const ROLL_LAG_MAX_RAD: f32 = 4.0 * std::f32::consts::PI / 180.0;

/// Head sinks this far per G above one, up to a limit.
const SINK_M_PER_G: f32 = 0.006;
const SINK_RANGE_M: (f32, f32) = (-0.02, 0.045);
/// Head moves back this far at [`FULL_PUSH_MPS2`] along the path.
const PUSH_BACK_M: f32 = 0.02;
const FULL_PUSH_MPS2: f32 = 10.0;
/// The head is thrown to the side this far per G there, up to a limit.
const SIDE_M_PER_G: f32 = 0.026;
const SIDE_MAX_M: f32 = 0.055;
/// The eyes sit this far above the axis the jet rolls about, so a roll that
/// starts or stops throws them sideways too.
const ABOVE_ROLL_AXIS_M: f32 = 0.9;
/// G that comes suddenly, faster than the neck braces in this time, seconds,
/// nods the head by so much per G, up to a limit.
const BRACE_S: f32 = 0.35;
const NOD_RAD_PER_G: f32 = 0.9 * std::f32::consts::PI / 180.0;
const NOD_MAX_RAD: f32 = 3.5 * std::f32::consts::PI / 180.0;
/// It also drives the head down, faster than steady G lets it sink.
const JOLT_M_PER_G: f32 = 0.007;
const JOLT_MAX_M: f32 = 0.03;
/// Rattle of the gun, and the knock of a store that leaves, m/s.
const GUN_M: f32 = 0.0011;
const GUN_RAD: f32 = 0.0016;
const RELEASE_MPS: f32 = 0.10;

/// Spring of the body in its straps: rate (1/s) and damping ratio.
const STRAPS_PER_S: f32 = 17.0;
const STRAPS_DAMPING: f32 = 0.62;

/// Longest step the springs take, seconds.
const MAX_STEP_S: f32 = 1.0 / 240.0;

/// How strongly the head reacts, from the settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadFeel {
    /// Movement of the eyes with the neck and lean of the torso, `0..=1`.
    pub movement: f32,
    /// Tilt towards the horizon and lag in rolls, `0..=1`.
    pub tilt: f32,
    /// Push from G, buffet and touchdown, `0..=1`.
    pub shake: f32,
    /// Speed of turns to a target, 1 is normal.
    pub turn_speed: f32,
}

impl Default for HeadFeel {
    fn default() -> Self {
        Self {
            movement: 1.0,
            tilt: 1.0,
            shake: 1.0,
            turn_speed: 1.0,
        }
    }
}

/// What the jet does to the pilot in one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    /// Load factor, G.
    pub nz_g: f32,
    /// Sideways load factor, G, `+` to the right.
    pub ny_g: f32,
    /// Acceleration along the path, m/s².
    pub accel_mps2: f32,
    /// Height above the ground, metres.
    pub agl_m: f32,
    /// The gun fires.
    pub firing: bool,
    /// A missile or bomb left the jet in this frame.
    pub released: bool,
    /// Bank, `+` right wing down.
    pub bank_rad: f32,
    /// Roll rate, `+` to the right.
    pub roll_rate_rad_s: f32,
    /// Buffet, `0` smooth to `1` at the stall.
    pub buffet: f32,
    /// Descent rate at the moment the wheels touched, m/s; zero otherwise.
    pub touchdown_mps: f32,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            nz_g: 1.0,
            ny_g: 0.0,
            accel_mps2: 0.0,
            agl_m: 3_000.0,
            firing: false,
            released: false,
            bank_rad: 0.0,
            roll_rate_rad_s: 0.0,
            buffet: 0.0,
            touchdown_mps: 0.0,
        }
    }
}

/// Where the pilot wants to look.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aim {
    pub yaw_rad: f32,
    pub pitch_rad: f32,
    /// The player steers the head, rather than the pilot following a target.
    pub steered: bool,
}

impl Aim {
    /// Straight ahead, over the instruments.
    pub const REST: Self = Self {
        yaw_rad: 0.0,
        pitch_rad: REST_PITCH_RAD,
        steered: false,
    };

    /// Turned further by the player's hand, `yaw` right and `pitch` up. The
    /// neck gives less the farther round it already is.
    pub fn pushed(self, yaw: f32, pitch: f32) -> Self {
        let outward = yaw * self.yaw_rad > 0.0;
        let (from, to) = STIFF_YAW_RAD;
        let t = ((self.yaw_rad.abs() - from) / (to - from)).clamp(0.0, 1.0);
        let gives = if outward {
            1.0 - (1.0 - STIFFEST) * t * t * (3.0 - 2.0 * t)
        } else {
            1.0
        };
        Self {
            yaw_rad: self.yaw_rad + yaw * gives,
            pitch_rad: self.pitch_rad + pitch,
            steered: true,
        }
        .clamped()
    }

    /// Kept to what the neck allows.
    pub fn clamped(self) -> Self {
        Self {
            yaw_rad: self.yaw_rad.clamp(-MAX_YAW_RAD, MAX_YAW_RAD),
            pitch_rad: self.pitch_rad.clamp(PITCH_RANGE_RAD.0, PITCH_RANGE_RAD.1),
            ..self
        }
    }
}

/// The pilot's head.
#[derive(Debug, Clone)]
pub struct Head {
    pub feel: HeadFeel,
    yaw_rad: f32,
    pitch_rad: f32,
    /// Turn rates of the two, rad/s.
    rate: [f32; 2],
    /// Aim at the last frame, to follow a moving target without lag.
    last_aim: Option<Aim>,
    roll_rad: f32,
    /// Lean into a turn of the head.
    turn_lean_rad: f32,
    /// Push of G and bumps on the body, and its speed.
    push_m: Vec3,
    push_mps: Vec3,
    buffet: f32,
    /// Rattle of the gun, `0..=1`.
    rattle: f32,
    /// G the neck has braced for, `None` until the first step.
    braced_g: Option<f32>,
    /// Nod of the head under sudden G, `-` down.
    nod_rad: f32,
    /// Roll rate at the last step, and its smoothed change, rad/s².
    last_roll_rate: Option<f32>,
    roll_accel: f32,
    time_s: f32,
}

impl Default for Head {
    fn default() -> Self {
        Self {
            feel: HeadFeel::default(),
            yaw_rad: Aim::REST.yaw_rad,
            pitch_rad: Aim::REST.pitch_rad,
            rate: [0.0; 2],
            last_aim: None,
            roll_rad: 0.0,
            turn_lean_rad: 0.0,
            push_m: Vec3::ZERO,
            push_mps: Vec3::ZERO,
            buffet: 0.0,
            rattle: 0.0,
            braced_g: None,
            nod_rad: 0.0,
            last_roll_rate: None,
            roll_accel: 0.0,
            time_s: 0.0,
        }
    }
}

impl Head {
    pub fn yaw_rad(&self) -> f32 {
        self.yaw_rad
    }

    pub fn pitch_rad(&self) -> f32 {
        self.pitch_rad
    }

    /// Pitch of the view: where the head points, with its nod under sudden G
    /// and the rattle of the gun.
    pub fn view_pitch_rad(&self) -> f32 {
        self.pitch_rad + self.nod_rad * self.feel.shake + GUN_RAD * self.rattling(167.0, 0.4)
    }

    /// Head roll with buffet.
    pub fn roll_rad(&self) -> f32 {
        (self.roll_rad + self.turn_lean_rad) * self.feel.tilt + 0.004 * self.shiver(23.0, 1.7)
    }

    /// Angle between the view and straight ahead, radians.
    pub fn off_nose_rad(&self) -> f32 {
        (self.yaw_rad.cos() * self.pitch_rad.cos())
            .clamp(-1.0, 1.0)
            .acos()
    }

    /// Points it at once, for a new flight or a centred view.
    pub fn snap(&mut self, aim: Aim) {
        let aim = aim.clamped();
        (self.yaw_rad, self.pitch_rad) = (aim.yaw_rad, aim.pitch_rad);
        self.rate = [0.0; 2];
        self.last_aim = None;
    }

    /// Forgets bumps, for a teleport.
    pub fn settle(&mut self) {
        self.push_m = Vec3::ZERO;
        self.push_mps = Vec3::ZERO;
        self.buffet = 0.0;
        self.rattle = 0.0;
        self.braced_g = None;
        self.nod_rad = 0.0;
        self.last_roll_rate = None;
        self.roll_accel = 0.0;
        self.roll_rad = 0.0;
        self.turn_lean_rad = 0.0;
    }

    /// Moves on by one frame.
    pub fn step(&mut self, aim: Aim, motion: &Motion, dt_s: f32) {
        if dt_s <= 0.0 {
            return;
        }
        let aim = aim.clamped();
        // A target that jumped is a new one: its jump is not a speed.
        let drift = self.last_aim.map_or([0.0; 2], |last| {
            [aim.yaw_rad - last.yaw_rad, aim.pitch_rad - last.pitch_rad].map(|d| {
                if aim.steered {
                    // Half the hand's speed is just enough for the spring to
                    // follow without swinging past where the hand stops.
                    0.5 * d / dt_s
                } else if d.abs() < 0.06 {
                    d / dt_s
                } else {
                    0.0
                }
            })
        });
        self.last_aim = Some(aim);

        // A helmet weighs nine times as much at 9 G.
        let load = 1.0 + 0.09 * (motion.nz_g.abs() - 1.0).max(0.0);
        let (follow, top) = if aim.steered {
            (STEER_PER_S, 3.0 * TOP_SPEED_RAD_S)
        } else {
            let speed = self.feel.turn_speed / load;
            (FOLLOW_PER_S * speed.min(1.6), TOP_SPEED_RAD_S * speed)
        };
        let roll_accel = self
            .last_roll_rate
            .replace(motion.roll_rate_rad_s)
            .map_or(0.0, |was| (motion.roll_rate_rad_s - was) / dt_s);
        self.roll_accel += (roll_accel - self.roll_accel) * (1.0 - (-dt_s / 0.05).exp());
        let steps = (dt_s / MAX_STEP_S).ceil().clamp(1.0, 60.0);
        let h = dt_s / steps;
        for _ in 0..steps as u32 {
            for (angle, rate, target, drift) in [
                (&mut self.yaw_rad, 0, aim.yaw_rad, drift[0]),
                (&mut self.pitch_rad, 1, aim.pitch_rad, drift[1]),
            ] {
                let v = &mut self.rate[rate];
                *v += follow * (follow * (target - *angle) + 2.0 * (drift - *v)) * h;
                *v = v.clamp(-top, top);
                *angle += *v * h;
            }
            self.step_body(motion, h);
        }
        self.push_mps.y -= 0.12 * motion.touchdown_mps.clamp(0.0, 4.0);
        if motion.released {
            self.push_mps.y += RELEASE_MPS;
        }
        self.time_s = (self.time_s + dt_s) % (270.0 / BREATH_HZ);
    }

    fn step_body(&mut self, m: &Motion, h: f32) {
        let ease = |per_s: f32| 1.0 - (-h * per_s).exp();
        let sink = ((m.nz_g - 1.0) * SINK_M_PER_G).clamp(SINK_RANGE_M.0, SINK_RANGE_M.1);
        let back = PUSH_BACK_M * (m.accel_mps2 / FULL_PUSH_MPS2).clamp(-1.0, 1.0);
        // Whatever comes faster than the neck braces, a pull or a gust, jolts.
        let braced = self.braced_g.get_or_insert(m.nz_g);
        let sudden = m.nz_g - *braced;
        *braced += sudden * ease(1.0 / BRACE_S);
        let jolt = (sudden * JOLT_M_PER_G).clamp(-JOLT_MAX_M, JOLT_MAX_M);
        let nod = (-sudden * NOD_RAD_PER_G).clamp(-NOD_MAX_RAD, NOD_MAX_RAD);
        self.nod_rad += (nod - self.nod_rad) * ease(12.0);
        // The jet goes one way and the head stays behind (`+X` is left).
        let side_g = m.ny_g + self.roll_accel * ABOVE_ROLL_AXIS_M / 9.81;
        let side = (side_g * SIDE_M_PER_G).clamp(-SIDE_MAX_M, SIDE_MAX_M);
        self.rattle += (f32::from(u8::from(m.firing)) - self.rattle) * ease(25.0);
        let rest = Vec3::new(side, -sink - jolt, -back);
        let k = STRAPS_PER_S;
        self.push_mps +=
            ((rest - self.push_m) * (k * k) - self.push_mps * (2.0 * STRAPS_DAMPING * k)) * h;
        self.push_m += self.push_mps * h;
        self.buffet += (m.buffet.clamp(0.0, 1.0) - self.buffet) * ease(6.0);

        // The pilot keeps the horizon part of the way level when looking
        // ahead. To the side, tilting would move the horizon up and down.
        let ahead = self.yaw_rad.cos().max(0.0) * self.pitch_rad.cos();
        let level = -TILT_RAD * m.bank_rad.sin();
        let lag = (-ROLL_LAG_S * m.roll_rate_rad_s).clamp(-ROLL_LAG_MAX_RAD, ROLL_LAG_MAX_RAD);
        self.roll_rad += ((level + lag) * ahead - self.roll_rad) * ease(5.0);
        let lean = (TURN_LEAN_S * self.rate[0]).clamp(-TURN_LEAN_MAX_RAD, TURN_LEAN_MAX_RAD);
        self.turn_lean_rad += (lean - self.turn_lean_rad) * ease(9.0);
    }

    /// Smooth noise of buffet, about `-1..=1`.
    fn shiver(&self, per_s: f32, phase: f32) -> f32 {
        let t = self.time_s * per_s;
        let wave = (t + phase).sin() * 0.6 + (t * 1.73 + phase * 2.3).sin() * 0.4;
        wave * self.buffet * self.feel.shake
    }

    /// Quick rattle of the gun, about `-1..=1`: two tones that beat.
    fn rattling(&self, per_s: f32, phase: f32) -> f32 {
        let t = self.time_s;
        let wave = (t * per_s + phase).sin() * (0.7 + 0.3 * (t * 41.0).sin());
        wave * self.rattle * self.feel.shake
    }

    /// Eyes away from the design eye point.
    pub fn eye_offset_m(&self) -> Vec3 {
        let turn =
            |yaw: f32, pitch: f32| Quat::from_rotation_y(-yaw) * Quat::from_rotation_x(-pitch);
        let neck = turn(self.yaw_rad, self.pitch_rad) * EYES_FROM_NECK_M
            - turn(Aim::REST.yaw_rad, Aim::REST.pitch_rad) * EYES_FROM_NECK_M;
        let lean = self.look_back();
        // Looking behind, the pilot comes forward out of the seat and leans to
        // the side they look past.
        let torso = Vec3::new(-0.075 * lean, 0.015 * lean.abs(), 0.085 * lean.abs());
        let shiver = Vec3::new(self.shiver(41.0, 0.0), self.shiver(47.0, 2.0), 0.0) * 0.0025
            + Vec3::new(self.rattling(149.0, 0.0), self.rattling(173.0, 1.1), 0.0) * GUN_M;
        let breath = (std::f32::consts::TAU * BREATH_HZ * self.time_s).sin() * BREATH_M;
        let moved = (neck + torso) * self.feel.movement
            + (self.push_m + Vec3::Y * breath) * self.feel.shake
            + shiver;
        moved.clamp(ROOM_MIN_M, ROOM_MAX_M)
    }

    /// Push of G and bumps on the upper body, metres in cockpit space.
    pub fn body_push_m(&self) -> Vec3 {
        // The straps hold the chest better than the neck holds the head.
        self.push_m * (0.5 * self.feel.shake)
    }

    /// Turn of the shoulders, radians, `+` right.
    pub fn torso_yaw_rad(&self) -> f32 {
        0.42 * self.look_back() * self.feel.movement
    }

    /// How far the pilot looks behind: `-1` over the left shoulder to `1`.
    fn look_back(&self) -> f32 {
        let t = ((self.yaw_rad.abs() - 0.9) / 1.5).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t) * self.yaw_rad.signum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    fn aim(yaw_deg: f32, pitch_deg: f32) -> Aim {
        Aim {
            yaw_rad: yaw_deg.to_radians(),
            pitch_rad: pitch_deg.to_radians(),
            steered: false,
        }
    }

    /// Seconds to come within 2 degrees of `yaw_deg`, and the largest overshoot.
    fn turn(yaw_deg: f32, motion: &Motion, dt: f32) -> (f32, f32) {
        let mut head = Head::default();
        let (mut arrived, mut over) = (None, 0.0_f32);
        for k in 1..(6.0 / dt) as u32 {
            head.step(aim(yaw_deg, 0.0), motion, dt);
            over = over.max(head.yaw_rad().to_degrees() - yaw_deg);
            if arrived.is_none() && (head.yaw_rad().to_degrees() - yaw_deg).abs() < 2.0 {
                arrived = Some(k as f32 * dt);
            }
        }
        (arrived.expect("arrives"), over)
    }

    /// The eyes are at the design eye point, give or take the breath.
    fn still_but_for_breath(head: &Head, within_m: f32) -> bool {
        let off = head.eye_offset_m();
        off.x.abs() < within_m && off.z.abs() < within_m && off.y.abs() < BREATH_M + within_m
    }

    #[test]
    fn large_turns_take_longer_and_none_overshoots() {
        let calm = Motion::default();
        let (small, over_small) = turn(20.0, &calm, DT);
        let (large, over_large) = turn(140.0, &calm, DT);
        assert!((0.1..0.6).contains(&small), "{small}");
        assert!(large > small + 0.2 && large < 1.3, "{large}");
        assert!(
            over_small < 1.0 && over_large < 3.0,
            "{over_small} {over_large}"
        );
    }

    #[test]
    fn the_head_is_slower_under_g() {
        let pull = Motion {
            nz_g: 8.0,
            ..Motion::default()
        };
        assert!(turn(90.0, &pull, DT).0 > 1.25 * turn(90.0, &Motion::default(), DT).0);
    }

    #[test]
    fn a_turn_does_not_depend_on_the_frame_rate() {
        let calm = Motion::default();
        let (slow, fast) = (
            turn(100.0, &calm, 1.0 / 30.0).0,
            turn(100.0, &calm, 1.0 / 240.0).0,
        );
        assert!((slow - fast).abs() < 0.05, "{slow} {fast}");
    }

    #[test]
    fn a_moving_target_is_followed_without_lag() {
        let mut head = Head::default();
        let mut yaw = -40.0;
        for _ in 0..240 {
            yaw += 25.0 * DT;
            head.step(aim(yaw, 10.0), &Motion::default(), DT);
        }
        assert!((head.yaw_rad().to_degrees() - yaw).abs() < 0.6);
    }

    /// Runs the head for `seconds` in `motion`.
    fn run(head: &mut Head, motion: &Motion, seconds: f32, dt: f32) {
        for _ in 0..(seconds / dt).round() as u32 {
            head.step(Aim::REST, motion, dt);
        }
    }

    #[test]
    fn sudden_g_nods_the_head_and_steady_g_does_not() {
        let mut head = Head::default();
        run(&mut head, &Motion::default(), 0.5, DT);
        let level = head.view_pitch_rad();
        let pull = Motion {
            nz_g: 7.0,
            ..Motion::default()
        };
        run(&mut head, &pull, 0.15, DT);
        let nodded = (level - head.view_pitch_rad()).to_degrees();
        let down = head.eye_offset_m().y;
        assert!((1.0..3.6).contains(&nodded), "{nodded}");
        run(&mut head, &pull, 3.0, DT);
        assert!((level - head.view_pitch_rad()).to_degrees() < 0.05);
        assert!(down < -0.03, "{down}");
        run(&mut head, &Motion::default(), 0.15, DT);
        assert!(head.view_pitch_rad() > level, "it rebounds");
    }

    #[test]
    fn the_head_stays_behind_when_the_jet_goes_sideways() {
        let mut head = Head::default();
        run(&mut head, &Motion::default(), 0.2, DT);
        let slip = Motion {
            ny_g: 1.0,
            ..Motion::default()
        };
        run(&mut head, &slip, 1.0, DT);
        let left = head.eye_offset_m().x;
        assert!((0.02..0.03).contains(&left), "{left}");
        // A roll to the right that begins throws it left as well.
        let mut head = Head::default();
        let mut most = 0.0_f32;
        for k in 0..30 {
            let rolling = Motion {
                roll_rate_rad_s: (k as f32 * 0.25).min(4.0),
                ..Motion::default()
            };
            head.step(Aim::REST, &rolling, DT);
            most = most.max(head.eye_offset_m().x);
        }
        assert!(most > 0.012, "{most}");
    }

    #[test]
    fn the_gun_rattles_only_while_it_fires() {
        let mut head = Head::default();
        let firing = Motion {
            firing: true,
            ..Motion::default()
        };
        let mut spread = 0.0_f32;
        for _ in 0..60 {
            head.step(Aim::REST, &firing, DT);
            spread = spread.max(head.eye_offset_m().x.abs());
        }
        assert!((0.0005..0.0015).contains(&spread), "{spread}");
        run(&mut head, &Motion::default(), 1.0, DT);
        assert!(still_but_for_breath(&head, 1e-5));
    }

    #[test]
    fn jolts_do_not_depend_on_the_frame_rate() {
        let after = |dt: f32| {
            let mut head = Head::default();
            run(&mut head, &Motion::default(), 0.5, dt);
            let pull = Motion {
                nz_g: 6.0,
                ny_g: 0.5,
                ..Motion::default()
            };
            run(&mut head, &pull, 0.2, dt);
            (head.eye_offset_m(), head.view_pitch_rad())
        };
        let (slow, fast) = (after(1.0 / 30.0), after(1.0 / 240.0));
        assert!((slow.0 - fast.0).length() < 0.002, "{slow:?} {fast:?}");
        assert!((slow.1 - fast.1).abs() < 0.002, "{slow:?} {fast:?}");
    }

    #[test]
    fn at_no_strength_nothing_pushes_the_head() {
        let mut head = Head::default();
        head.feel.shake = 0.0;
        let wild = Motion {
            nz_g: 9.0,
            ny_g: 1.0,
            firing: true,
            released: true,
            ..Motion::default()
        };
        run(&mut head, &wild, 0.3, DT);
        assert!(head.eye_offset_m().length() < 1e-5);
        assert_eq!(head.view_pitch_rad(), head.pitch_rad());
    }

    #[test]
    fn the_eyes_stay_clear_of_seat_and_canopy() {
        let rough = Motion {
            nz_g: 9.0,
            ny_g: -2.0,
            firing: true,
            released: true,
            accel_mps2: -30.0,
            buffet: 1.0,
            touchdown_mps: 4.0,
            ..Motion::default()
        };
        for yaw in (-180..=180).step_by(20) {
            for pitch in (-90..=90).step_by(15) {
                let mut head = Head::default();
                for _ in 0..120 {
                    head.step(aim(yaw as f32, pitch as f32), &rough, DT);
                    let e = head.eye_offset_m();
                    assert!(
                        e.cmpge(ROOM_MIN_M).all() && e.cmple(ROOM_MAX_M).all(),
                        "{e}"
                    );
                }
            }
        }
    }

    #[test]
    fn at_rest_the_eyes_are_at_the_design_eye_point() {
        let mut head = Head::default();
        for _ in 0..60 {
            head.step(Aim::REST, &Motion::default(), DT);
        }
        assert!(still_but_for_breath(&head, 1e-5));
        assert_eq!(head.roll_rad(), 0.0);
    }

    #[test]
    fn the_head_tilts_towards_the_horizon_but_not_to_the_side() {
        let turning = Motion {
            bank_rad: 1.2,
            ..Motion::default()
        };
        let roll = |yaw| {
            let mut head = Head::default();
            for _ in 0..180 {
                head.step(aim(yaw, -8.0), &turning, DT);
            }
            head.roll_rad().to_degrees()
        };
        assert!((-12.0..-8.0).contains(&roll(0.0)), "{}", roll(0.0));
        assert!(roll(95.0).abs() < 0.5);
    }

    #[test]
    fn a_hard_landing_bumps_the_head_and_it_settles() {
        let mut head = Head::default();
        head.step(
            Aim::REST,
            &Motion {
                touchdown_mps: 3.0,
                ..Motion::default()
            },
            DT,
        );
        let mut low = 0.0_f32;
        for _ in 0..120 {
            head.step(Aim::REST, &Motion::default(), DT);
            low = low.min(head.eye_offset_m().y);
        }
        assert!((-0.03..-0.004).contains(&low), "{low}");
        assert!(still_but_for_breath(&head, 1e-4));
    }

    #[test]
    fn a_steered_head_follows_soon_and_never_swings_past() {
        for fps in [30.0_f32, 60.0, 144.0] {
            let mut head = Head::default();
            let mut want = Aim::REST;
            let mut late = 0.0;
            for k in 0..(1.5 * fps) as u32 {
                let t = k as f32 / fps;
                if t < 0.4 {
                    want = want.pushed(3.5 / fps, 0.0);
                }
                head.step(want, &Motion::default(), 1.0 / fps);
                let over = head.yaw_rad() - want.yaw_rad;
                assert!(over < 0.01, "{fps} fps: {over} past the hand");
                if t > 0.4 && head.yaw_rad() < 0.95 * want.yaw_rad {
                    late = t - 0.4;
                }
            }
            assert!(late < 0.2, "{fps} fps: {late} s behind");
        }
    }

    #[test]
    fn the_neck_stiffens_far_round_but_turns_back_freely() {
        let far = Aim {
            yaw_rad: 2.5,
            ..Aim::REST
        };
        assert!(far.pushed(0.1, 0.0).yaw_rad - 2.5 < 0.05);
        assert!((far.pushed(-0.1, 0.0).yaw_rad - 2.4).abs() < 1e-5);
        let near = Aim::REST.pushed(0.1, 0.0);
        assert!((near.yaw_rad - 0.1).abs() < 1e-5);
    }
}
