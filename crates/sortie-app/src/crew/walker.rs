//! Somebody who stands, turns and walks on the ground.
//!
//! The body follows its way and the feet follow the body: a foot stays where
//! it was put down until the body has left it behind, then steps to where the
//! body will need it. So no foot slides, at any speed and in any turn.

use std::collections::VecDeque;
use std::f32::consts::{PI, TAU};

use glam::{Vec2, Vec3};
use sortie_render::people::Look;
use sortie_render::people::motion::{Act, FootPlace, KNEEL_S, Motion};

/// Walking and hurrying, m/s (estimated).
const WALK_MPS: f32 = 1.25;
const HURRY_MPS: f32 = 1.9;
/// Setting off and stopping, m/s².
const EASY_MPS2: f32 = 1.5;
/// Fastest turn, rad/s, standing and at a walk.
const TURN_RAD_S: (f32, f32) = (2.4, 1.6);
/// Farther off its way than this, a body turns before it walks, radians.
const TURN_FIRST_RAD: f32 = 0.9;
/// A foot is in the air for this long at a stroll and when hurrying, seconds.
const SWING_S: (f32, f32) = (0.42, 0.28);
/// Both feet are down between two steps, at a stroll and when hurrying,
/// seconds.
const BOTH_DOWN_S: (f32, f32) = (0.08, 0.04);
/// Half the distance between the feet, metres.
const HALF_STANCE_M: f32 = 0.115;
/// A standing body moves a foot that is this far from its place.
const FIDGET: (f32, f32) = (0.045, 0.30);
/// Toes point outwards.
const TOES_OUT_RAD: f32 = 0.16;

/// One foot on the ground or on its way.
#[derive(Debug, Clone, Copy)]
struct Foot {
    at: Vec2,
    heading: f32,
    /// From where, to where, and how far on, while it is in the air.
    step: Option<(Vec2, f32, Vec2, f32, f32)>,
}

/// A person on the ground. Places are `(x, z)` of the render world relative
/// to the airfield's centre, headings 0 = north, clockwise.
#[derive(Debug, Clone)]
pub struct Walker {
    pub look: Look,
    pub at: Vec2,
    pub heading: f32,
    speed: f32,
    feet: [Foot; 2],
    /// The foot that moved last, and seconds since it came down.
    last: (usize, f32),
    /// Where to go next, and after that.
    way: VecDeque<Vec2>,
    /// What to do on arrival.
    then: Act,
    then_heading: f32,
    hurry: bool,
    act: Act,
    act_s: f32,
    was: Act,
    was_s: f32,
    /// Where to look: turn to the left and up from straight ahead.
    gaze: Vec2,
    /// What to look at, metres above the ground at a place.
    watch: Option<Vec3>,
    /// Bent under a wing, 0 to 1.
    stoop: f32,
    pub bend_down: bool,
    /// Stops where it is and goes on later.
    pub halt: bool,
    /// Differs between people, so that nobody moves in step.
    pub seed: f32,
}

/// Forward at a heading.
pub fn forward(heading: f32) -> Vec2 {
    Vec2::new(heading.sin(), -heading.cos())
}

/// To the left at a heading.
fn left(heading: f32) -> Vec2 {
    Vec2::new(-heading.cos(), -heading.sin())
}

/// The heading of a way.
pub fn heading_of(way: Vec2) -> f32 {
    way.x.atan2(-way.y)
}

/// The shorter way round, `-PI..PI`.
pub fn turn_between(from: f32, to: f32) -> f32 {
    (to - from + PI).rem_euclid(TAU) - PI
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Walker {
    pub fn new(look: Look, at: Vec2, heading: f32, act: Act, seed: f32) -> Self {
        let foot = |side: f32| Foot {
            at: at + left(heading) * (side * HALF_STANCE_M),
            heading: heading - side * TOES_OUT_RAD,
            step: None,
        };
        Self {
            look,
            at,
            heading,
            speed: 0.0,
            feet: [foot(1.0), foot(-1.0)],
            last: (0, 1.0),
            way: VecDeque::new(),
            then: act,
            then_heading: heading,
            hurry: false,
            act,
            act_s: 10.0 + seed,
            was: act,
            was_s: 10.0,
            gaze: Vec2::ZERO,
            watch: None,
            stoop: 0.0,
            bend_down: false,
            halt: false,
            seed,
        }
    }

    /// Walks along `way`, then turns to `heading` and does `then`.
    pub fn go(&mut self, way: &[Vec2], heading: f32, then: Act) {
        self.way = way.iter().copied().collect();
        (self.then, self.then_heading) = (then, heading);
        self.hurry = false;
    }

    /// Does something here and now, facing `heading`.
    pub fn act_facing(&mut self, act: Act, heading: f32) {
        self.way.clear();
        (self.then, self.then_heading) = (act, heading);
    }

    /// Turns to a heading on arrival, or now.
    pub fn face(&mut self, heading: f32) {
        self.then_heading = heading;
    }

    /// What it goes back to after stepping aside: things stay in the hand.
    pub fn act_after(&self) -> Act {
        if self.act.carries() || self.then.carries() {
            Act::Carry
        } else {
            Act::Idle
        }
    }

    pub fn hurry(&mut self) {
        self.hurry = true;
    }

    /// Looks at a point, or straight ahead.
    pub fn watch(&mut self, point: Option<Vec3>) {
        self.watch = point;
    }

    /// Whether it still has to walk somewhere.
    pub fn walks(&self) -> bool {
        !self.way.is_empty()
    }

    /// Where it is going in the end, or where it stands.
    pub fn goal(&self) -> Vec2 {
        self.way.back().copied().unwrap_or(self.at)
    }

    pub fn act(&self) -> Act {
        self.act
    }

    /// Seconds since it began what it does.
    pub fn act_s(&self) -> f32 {
        self.act_s
    }

    /// Where the feet are, for tests: place, and whether it is down.
    #[cfg(test)]
    pub fn soles(&self) -> [(Vec2, bool); 2] {
        self.feet.map(|f| (f.at, f.step.is_none()))
    }

    fn begin(&mut self, act: Act) {
        if self.act != act {
            (self.was, self.was_s) = (self.act, self.act_s);
            (self.act, self.act_s) = (act, 0.0);
        }
    }

    /// Way left until it must stand still.
    fn way_left(&self) -> f32 {
        let mut from = self.at;
        self.way.iter().fold(0.0, |sum, p| {
            let step = from.distance(*p);
            from = *p;
            sum + step
        })
    }

    pub fn step(&mut self, dt_s: f32) {
        self.act_s += dt_s;
        self.was_s += dt_s;
        while self.way.len() > 1 && self.way[0].distance(self.at) < 0.35 {
            self.way.pop_front();
        }
        let to_goal = self.way_left();
        let mut want_heading = self.then_heading;
        let mut want_speed = 0.0;
        if let Some(&next) = self.way.front() {
            // Nobody gets up in the middle of kneeling down.
            let rises = self.act.kneels() || (self.was.kneels() && self.act_s < KNEEL_S);
            want_heading = heading_of(next - self.at);
            let off = turn_between(self.heading, want_heading).abs();
            if !rises && !self.halt && off < TURN_FIRST_RAD {
                let top = if self.hurry { HURRY_MPS } else { WALK_MPS };
                want_speed = top.min((2.0 * EASY_MPS2 * to_goal).sqrt()) * off.cos().max(0.2);
            }
            let act = if self.then.carries() || self.act.carries() {
                Act::Carry
            } else {
                Act::Walk
            };
            self.begin(act);
            if to_goal < 0.02 {
                self.way.clear();
            }
        }
        let change = EASY_MPS2 * dt_s;
        self.speed += (want_speed - self.speed).clamp(-2.0 * change, change);
        if self.way.is_empty() {
            self.speed = 0.0;
        }
        let off = turn_between(self.heading, want_heading);
        let quick = TURN_RAD_S.0 + (TURN_RAD_S.1 - TURN_RAD_S.0) * (self.speed / WALK_MPS).min(1.0);
        // Slower towards the end of a turn.
        let most = quick * (off.abs() / 0.5).clamp(0.12, 1.0) * dt_s;
        self.heading = (self.heading + off.clamp(-most, most)).rem_euclid(TAU);
        if let Some(&next) = self.way.front() {
            let way = next - self.at;
            let on = (self.speed * dt_s).min(way.length());
            // The last steps go straight to the place.
            let dir = if to_goal < 0.6 {
                way.normalize_or_zero()
            } else {
                forward(self.heading)
            };
            self.at += dir * on;
        } else if off.abs() < 0.35 {
            let then = self.then;
            self.begin(then);
        } else if !self.act.stands() {
            self.begin(Act::Idle);
        }
        let stoops = f32::from(u8::from(self.bend_down));
        self.stoop += (stoops - self.stoop).clamp(-1.6 * dt_s, 1.6 * dt_s);
        self.step_feet(dt_s, want_heading);
        self.step_gaze(dt_s);
    }

    /// Where a foot belongs `ahead_s` from now.
    fn foot_home(&self, side: usize, ahead_s: f32, lead_s: f32, want: f32) -> (Vec2, f32) {
        let s = if side == 0 { 1.0 } else { -1.0 };
        let turn = turn_between(self.heading, want);
        let most = TURN_RAD_S.0 * ahead_s * 0.8;
        let heading = self.heading + turn.clamp(-most, most);
        let way = (self.speed * (ahead_s + lead_s)).min(self.way_left());
        let at = self.at + forward(self.heading) * way + left(heading) * (s * HALF_STANCE_M);
        (at, heading - s * TOES_OUT_RAD)
    }

    fn step_feet(&mut self, dt_s: f32, want: f32) {
        let hurry = ((self.speed - WALK_MPS) / (HURRY_MPS - WALK_MPS)).clamp(0.0, 1.0);
        let swing_s = SWING_S.0 + (SWING_S.1 - SWING_S.0) * hurry;
        let both_s = BOTH_DOWN_S.0 + (BOTH_DOWN_S.1 - BOTH_DOWN_S.0) * hurry;
        if let Some(k) = self.feet.iter().position(|f| f.step.is_some()) {
            // A foot lands a little ahead and leaves far behind.
            let lead = 0.5 * swing_s;
            let left_s = self.feet[k].step.map_or(0.0, |s| (1.0 - s.4) * swing_s);
            let (home, home_heading) = self.foot_home(k, left_s, lead, want);
            let foot = &mut self.feet[k];
            if let Some((from, from_h, _, _, t)) = foot.step {
                let t = t + dt_s / swing_s;
                if t >= 1.0 {
                    (foot.at, foot.heading) = (home, home_heading);
                    foot.step = None;
                    self.last = (k, 0.0);
                } else {
                    let e = smooth(t);
                    foot.at = from.lerp(home, e);
                    foot.heading = from_h + turn_between(from_h, home_heading) * e;
                    foot.step = Some((from, from_h, home, home_heading, t));
                }
            }
            return;
        }
        self.last.1 += dt_s;
        if self.last.1 < both_s || self.act.kneels() {
            return;
        }
        let moving = self.speed > 0.08;
        // The other foot goes next, unless only one of them is out of place.
        let next = 1 - self.last.0;
        for k in [next, 1 - next] {
            let (home, heading) = self.foot_home(k, 0.0, 0.0, want);
            let f = self.feet[k];
            let away =
                home.distance(f.at) > FIDGET.0 || turn_between(f.heading, heading).abs() > FIDGET.1;
            if (moving && k == next) || (!moving && away) {
                self.feet[k].step = Some((f.at, f.heading, home, heading, 0.0));
                return;
            }
        }
    }

    fn step_gaze(&mut self, dt_s: f32) {
        let want = match self.watch {
            Some(p) => {
                let way = Vec2::new(p.x, p.z) - self.at;
                let turn = -turn_between(self.heading, heading_of(way));
                let up = (p.y - 1.6).atan2(way.length().max(0.5));
                if turn.abs() < 1.9 {
                    Vec2::new(turn.clamp(-1.25, 1.25), up.clamp(-0.6, 0.6))
                } else {
                    Vec2::ZERO
                }
            }
            None => {
                // A glance to one side now and then.
                let t = (self.was_s + self.act_s) * 0.13 + self.seed * 7.0;
                let glance = (t.sin() * 3.0 + (t * 2.3).sin() * 2.0).clamp(-1.0, 1.0);
                let still = f32::from(u8::from(self.act.stands()));
                Vec2::new(0.45 * glance * still, -0.04)
            }
        };
        self.gaze += (want - self.gaze) * (1.0 - (-5.0 * dt_s).exp());
    }

    /// What the renderer needs to pose it.
    pub fn motion(&self) -> Motion {
        let feet = self.feet.map(|f| {
            let d = f.at - self.at;
            FootPlace {
                at_m: Vec2::new(d.dot(left(self.heading)), d.dot(forward(self.heading))),
                turn_rad: -turn_between(self.heading, f.heading),
                air: f.step.map(|s| s.4),
            }
        });
        Motion {
            act: self.act,
            act_s: self.act_s,
            was: self.was,
            was_s: self.was_s,
            feet,
            gaze_rad: self.gaze,
            stoop: smooth(self.stoop),
            speed_mps: self.speed,
            seed: self.seed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 120.0;

    /// Walks through a course with sharp and gentle turns.
    fn course(hurry: bool) -> Walker {
        let mut w = Walker::new(Look::Mechanic, Vec2::ZERO, 0.0, Act::Idle, 0.3);
        let v = Vec2::new;
        w.go(
            &[v(0.0, -6.0), v(5.0, -8.0), v(5.0, 2.0), v(-3.0, 2.5)],
            1.0,
            Act::Idle,
        );
        if hurry {
            w.hurry();
        }
        w
    }

    #[test]
    fn planted_feet_do_not_move_and_the_body_stays_over_them() {
        for hurry in [false, true] {
            let mut w = course(hurry);
            let mut steps = 0;
            let mut before = w.soles();
            let mut seconds = 0.0;
            while w.walks() || seconds < 2.0 {
                w.step(DT);
                seconds += DT;
                assert!(seconds < 60.0, "never arrives");
                let now = w.soles();
                assert!(now[0].1 || now[1].1, "flies");
                for (a, b) in before.iter().zip(now) {
                    if a.1 && b.1 {
                        assert_eq!(a.0, b.0, "a planted foot slid");
                    }
                    steps += usize::from(!a.1 && b.1);
                    let reach = b.0.distance(w.at);
                    assert!(reach < 0.72, "hurry {hurry}: a foot is {reach:.2} m away");
                }
                before = now;
            }
            // 26 m on foot, and round 270 degrees.
            assert!((24..70).contains(&steps), "{steps} steps");
            for _ in 0..240 {
                w.step(DT);
            }
            assert!(w.at.distance(Vec2::new(-3.0, 2.5)) < 0.03);
            assert!(turn_between(w.heading, 1.0).abs() < 0.03);
            assert_eq!(w.act(), Act::Idle);
            for (k, s) in w.soles().iter().enumerate() {
                let side = if k == 0 { 1.0 } else { -1.0 };
                let home = w.at + left(w.heading) * (side * HALF_STANCE_M);
                assert!(s.1 && s.0.distance(home) < 0.06, "{k} stands badly");
            }
        }
    }

    #[test]
    fn it_neither_jumps_nor_spins() {
        let mut w = course(false);
        for _ in 0..3_000 {
            let (at, heading) = (w.at, w.heading);
            w.step(DT);
            assert!(w.at.distance(at) <= WALK_MPS * DT + 1e-4);
            assert!(turn_between(heading, w.heading).abs() <= TURN_RAD_S.0 * DT + 1e-4);
        }
    }

    #[test]
    fn eyes_follow_what_passes() {
        let mut w = Walker::new(Look::Guard, Vec2::ZERO, 0.0, Act::Ease, 0.1);
        w.watch(Some(Vec3::new(10.0, 2.0, -10.0)));
        (0..240).for_each(|_| w.step(DT));
        // To the right is a negative turn to the left.
        assert!((w.motion().gaze_rad.x + std::f32::consts::FRAC_PI_4).abs() < 0.02);
        w.watch(Some(Vec3::new(0.0, 2.0, 30.0)));
        (0..240).for_each(|_| w.step(DT));
        assert!(w.motion().gaze_rad.x.abs() < 0.02, "not behind its back");
    }
}
