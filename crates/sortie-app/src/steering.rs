//! Flying with the mouse: an aim circle in the sky, or a stick that stays
//! where it is left.
//!
//! The mouse belongs to free look while that is on, and keys always win: a
//! held key flies its own axis, and the mouse starts afresh from the nose.

use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};
use sortie_input::{ActionFrame, AxisAction};
use sortie_sim::aim::{push_aim, steer};
use sortie_sim::aircraft::{AircraftSpec, AircraftState, ControlInputs};

/// Speed of the aim circle against that of the view in free look, at 100%.
const CIRCLE_SPEED: f64 = 0.4;
/// The jet and the view follow the circle this much later, s, so a shaking
/// hand does not shake them.
const SMOOTH_S: f64 = 0.14;
/// With the mouse at rest for this long the circle or stick goes back, s.
const REST_S: f64 = 0.2;
/// How fast the circle comes back to the nose and the stick to the centre, 1/s.
const CIRCLE_BACK_PER_S: f64 = 1.1;
const STICK_BACK_PER_S: f64 = 2.5;
/// The circle stops this near the nose: following it all the way would let
/// the jet drift.
const CIRCLE_BACK_TO_RAD: f64 = 1.5 * std::f64::consts::PI / 180.0;
/// Farthest the aim circle gets from the nose.
const REACH_RAD: f64 = 110.0 * std::f64::consts::PI / 180.0;
/// Mouse movement from the centre of the virtual stick to its stop, at 100%.
const STICK_TRAVEL_PX: f64 = 700.0;
/// Part of the virtual stick's travel round the centre that does nothing.
const STICK_DEAD: f64 = 0.03;
/// An axis moved this far by keys or a stick is in the player's hand.
const IN_HAND: f32 = 0.05;
/// Mouse movement that takes the jet back from a stick or gamepad.
const TAKE_BACK_PX: f32 = 12.0;

/// What the mouse does in flight, outside free look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MouseSteering {
    /// Moves a circle in the sky and the jet flies to it.
    #[default]
    Aim,
    /// Moves the stick, which stays where it is left.
    Stick,
    Off,
}

impl MouseSteering {
    pub const ALL: [Self; 3] = [Self::Aim, Self::Stick, Self::Off];

    pub fn label(self) -> &'static str {
        match self {
            Self::Aim => "Aim circle",
            Self::Stick => "Virtual stick",
            Self::Off => "Off",
        }
    }
}

/// Mouse steering of the player's jet.
#[derive(Debug, Clone, Default)]
pub struct Steering {
    pub mode: MouseSteering,
    /// Speed of the mouse sideways and up, 1 is normal; negative inverts.
    pub speed: [f32; 2],
    /// The circle or stick goes back to the middle while the mouse rests.
    pub self_centre: bool,
    /// Where the circle is, a direction in NED. `None` starts at the nose.
    aim: Option<DVec3>,
    /// Where the jet and the view go: the circle without the hand's shake.
    followed: Option<DVec3>,
    /// Seconds since the mouse moved.
    rest_s: f64,
    /// Virtual stick: right and pull, together at most 1.
    stick: [f64; 2],
    /// The mouse may steer in this view now.
    on: bool,
    /// A stick or gamepad flies, until the mouse moves again.
    yielded: bool,
    moved_px: f32,
    /// Pitch, roll and yaw flown by hand in this frame.
    by_hand: [bool; 3],
}

impl Steering {
    /// Starts afresh from the nose, for a new flight.
    pub fn reset(&mut self) {
        self.aim = None;
        self.followed = None;
        self.stick = [0.0; 2];
        self.by_hand = [false; 3];
        self.yielded = false;
        self.moved_px = 0.0;
    }

    /// Puts the circle at `dir`, a direction in NED.
    pub fn point(&mut self, dir: DVec3) {
        self.aim = Some(dir);
        self.followed = self.aim;
    }

    /// Takes one frame of input. `may_steer` is false in free look and in
    /// views that do not look from the jet. `rad_per_px` is how far a pixel
    /// turns the view at the present zoom.
    pub fn take(
        &mut self,
        frame: &ActionFrame,
        may_steer: bool,
        nose: DVec3,
        rad_per_px: f32,
        dt_s: f64,
    ) {
        self.on = may_steer && self.mode != MouseSteering::Off;
        if !self.on {
            self.reset();
            return;
        }
        let was = self.by_hand;
        self.by_hand = [AxisAction::Pitch, AxisAction::Roll, AxisAction::Yaw]
            .map(|a| frame.axis(a).abs() > IN_HAND);
        let [pitch, roll, _] = self.by_hand;

        let px = frame.mouse_look_px;
        if frame.stick_moved {
            self.yielded = true;
            self.moved_px = 0.0;
        } else if self.yielded {
            self.moved_px += px[0].abs() + px[1].abs();
            if self.moved_px < TAKE_BACK_PX {
                return;
            }
            self.reset();
        }

        if pitch {
            self.stick[1] = 0.0;
        }
        if roll {
            self.stick[0] = 0.0;
        }
        let let_go = (was[0] || was[1]) && !(pitch || roll);
        if let_go || self.aim.is_none() {
            self.aim = Some(nose);
            self.followed = self.aim;
        }
        self.rest_s = if px == [0.0; 2] {
            self.rest_s + dt_s
        } else {
            0.0
        };
        let moved = [0, 1].map(|k| f64::from(px[k] * self.speed[k]));
        match self.mode {
            MouseSteering::Aim => {
                let [right, up] = moved.map(|m| m * f64::from(rad_per_px) * CIRCLE_SPEED);
                if (right, up) != (0.0, 0.0) {
                    self.aim = self.aim.map(|a| push_aim(a, right, up, nose, REACH_RAD));
                }
            }
            MouseSteering::Stick => {
                if !roll {
                    self.stick[0] += moved[0] / STICK_TRAVEL_PX;
                }
                if !pitch {
                    // Mouse back is stick back.
                    self.stick[1] -= moved[1] / STICK_TRAVEL_PX;
                }
                let far = self.stick[0].hypot(self.stick[1]).max(1.0);
                self.stick = self.stick.map(|s| s / far);
            }
            MouseSteering::Off => {}
        }
        if self.self_centre && self.rest_s > REST_S {
            self.go_back(nose, dt_s);
        }
        let ease = 1.0 - (-dt_s / SMOOTH_S).exp();
        self.followed = match (self.followed, self.aim) {
            (Some(f), Some(a)) => Some(f.lerp(a, ease).normalize_or(a)),
            (_, a) => a,
        };
    }

    fn go_back(&mut self, nose: DVec3, dt_s: f64) {
        let keep = (-STICK_BACK_PER_S * dt_s).exp();
        self.stick = self.stick.map(|s| s * keep);
        self.aim = self.aim.map(|a| {
            let off = nose.angle_between(a);
            if off <= CIRCLE_BACK_TO_RAD {
                return a;
            }
            let left = (off * (-CIRCLE_BACK_PER_S * dt_s).exp()).max(CIRCLE_BACK_TO_RAD);
            nose.cross(a).try_normalize().map_or(a, |axis| {
                (DQuat::from_axis_angle(axis, left) * nose).normalize()
            })
        });
    }

    /// Moves the jet's controls that the player has not in hand. Call before
    /// every tick of the simulation.
    pub fn fly(&self, spec: &AircraftSpec, own: &AircraftState, inputs: &mut ControlInputs) {
        if !self.steers() {
            return;
        }
        let [pitch, roll, yaw] = self.by_hand;
        match (self.mode, self.followed) {
            (MouseSteering::Aim, Some(aim)) => {
                let c = steer(own, &spec.fbw, inputs.fbw_mode, aim);
                if !pitch {
                    inputs.pitch = c.pitch;
                }
                if !roll {
                    inputs.roll = c.roll;
                }
                if !yaw {
                    inputs.yaw = c.yaw;
                }
            }
            (MouseSteering::Stick, _) => {
                let [right, pull] = self.stick.map(response);
                if !pitch {
                    inputs.pitch = pull;
                }
                if !roll {
                    inputs.roll = right;
                }
                // On its wheels the jet turns with the nosewheel.
                if !yaw && own.gear.weight_on_wheels {
                    inputs.yaw = right;
                }
            }
            _ => {}
        }
    }

    /// The mouse belongs to steering now.
    pub fn uses_mouse(&self) -> bool {
        self.on
    }

    fn steers(&self) -> bool {
        self.on && !self.yielded
    }

    /// Direction of the circle in NED, while the mouse flies by it.
    pub fn circle(&self) -> Option<DVec3> {
        self.aim
            .filter(|_| self.steers() && self.mode == MouseSteering::Aim)
    }

    /// Direction in NED that the view follows: the circle, smoothed.
    pub fn view_to(&self) -> Option<DVec3> {
        self.circle().and(self.followed)
    }

    /// Position of the virtual stick, right and pull, while the mouse holds it.
    pub fn stick(&self) -> Option<[f32; 2]> {
        (self.steers() && self.mode == MouseSteering::Stick).then(|| self.stick.map(|s| s as f32))
    }
}

/// Gentle near the centre, full at the stop.
fn response(s: f64) -> f64 {
    let past = ((s.abs() - STICK_DEAD) / (1.0 - STICK_DEAD)).max(0.0);
    s.signum() * past * (0.35 + 0.65 * past)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sortie_input::ButtonAction;

    const PER_PX: f32 = 0.002;
    const DT: f64 = 1.0 / 60.0;

    fn input(px: [f32; 2], pitch: f32, roll: f32) -> ActionFrame {
        let mut f = ActionFrame {
            axes: [0.0; AxisAction::COUNT],
            mouse_look_px: px,
            stick_moved: false,
            throttle: 0.7,
            held: [false; ButtonAction::COUNT],
            pressed: [false; ButtonAction::COUNT],
        };
        f.axes[AxisAction::Pitch.index()] = pitch;
        f.axes[AxisAction::Roll.index()] = roll;
        f
    }

    fn with(mode: MouseSteering) -> Steering {
        Steering {
            mode,
            speed: [1.0; 2],
            ..Steering::default()
        }
    }

    fn jet() -> (AircraftSpec, AircraftState) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../data/aircraft/f16c/aircraft.ron");
        let spec = AircraftSpec::load(&path).expect("f16c");
        let at = DVec3::new(0.0, 0.0, -3000.0);
        let state = AircraftState::airborne(&spec, at, 0.0, 250.0, 0.5, 0.8);
        (spec, state)
    }

    #[test]
    fn the_circle_moves_as_far_at_any_frame_rate() {
        let at = |frames: u32| {
            let mut s = with(MouseSteering::Aim);
            for _ in 0..frames {
                let px = [200.0 / frames as f32, 80.0 / frames as f32];
                s.take(
                    &input(px, 0.0, 0.0),
                    true,
                    DVec3::X,
                    PER_PX,
                    0.5 / f64::from(frames),
                );
            }
            s.circle().expect("circle")
        };
        assert!(at(30).angle_between(at(144)).to_degrees() < 0.3);
    }

    #[test]
    fn free_look_leaves_the_jet_to_the_keys_and_ends_without_a_jump() {
        let (spec, own) = jet();
        let mut s = with(MouseSteering::Aim);
        for _ in 0..20 {
            s.take(&input([15.0, 0.0], 0.0, 0.0), true, DVec3::X, PER_PX, DT);
        }
        let mut c = ControlInputs::default();
        s.fly(&spec, &own, &mut c);
        assert!(c.roll > 0.2, "turns right: {}", c.roll);

        // In free look the same movement does nothing, and keys pass through.
        for _ in 0..30 {
            s.take(
                &input([300.0, 90.0], 0.0, -0.5),
                false,
                DVec3::X,
                PER_PX,
                DT,
            );
            let mut c = ControlInputs {
                roll: -0.5,
                ..ControlInputs::default()
            };
            s.fly(&spec, &own, &mut c);
            assert_eq!((c.roll, c.pitch), (-0.5, 0.0));
            assert!(s.circle().is_none() && !s.uses_mouse());
        }

        // Afterwards the circle sits on the nose, wherever that is now.
        let nose = own.att * DVec3::X;
        s.take(&input([0.0; 2], 0.0, 0.0), true, nose, PER_PX, DT);
        assert!(s.circle().expect("circle").angle_between(nose) < 1e-6);
        let mut c = ControlInputs::default();
        s.fly(&spec, &own, &mut c);
        assert!(c.roll.abs() < 0.01 && c.pitch.abs() < 0.02, "{c:?}");
    }

    #[test]
    fn a_held_key_flies_its_axis_and_the_mouse_restarts_from_the_nose() {
        let (spec, own) = jet();
        let mut s = with(MouseSteering::Aim);
        for _ in 0..20 {
            s.take(&input([10.0, 5.0], 0.0, 0.0), true, DVec3::X, PER_PX, DT);
        }
        s.take(&input([0.0; 2], 0.0, -1.0), true, DVec3::X, PER_PX, DT);
        let mut c = ControlInputs {
            roll: -1.0,
            ..ControlInputs::default()
        };
        s.fly(&spec, &own, &mut c);
        assert_eq!(c.roll, -1.0, "the key has the roll at once");
        assert!(c.pitch != 0.0, "the mouse keeps the pitch");
        s.take(&input([0.0; 2], 0.0, 0.0), true, DVec3::Y, PER_PX, DT);
        assert!(s.circle().expect("circle").angle_between(DVec3::Y) < 1e-6);
    }

    #[test]
    fn a_joystick_keeps_the_jet_until_the_mouse_moves() {
        let mut s = with(MouseSteering::Aim);
        let mut f = input([0.0; 2], 0.0, 0.4);
        f.stick_moved = true;
        s.take(&f, true, DVec3::X, PER_PX, DT);
        for _ in 0..60 {
            s.take(&input([0.0; 2], 0.0, 0.0), true, DVec3::X, PER_PX, DT);
        }
        assert!(s.circle().is_none(), "a centred stick still flies");
        s.take(&input([30.0, 0.0], 0.0, 0.0), true, DVec3::X, PER_PX, DT);
        assert!(s.circle().is_some());
    }

    #[test]
    fn the_virtual_stick_stays_put_and_is_round() {
        let (spec, own) = jet();
        let mut s = with(MouseSteering::Stick);
        s.take(
            &input([350.0, -175.0], 0.0, 0.0),
            true,
            DVec3::X,
            PER_PX,
            DT,
        );
        for _ in 0..100 {
            s.take(&input([0.0; 2], 0.0, 0.0), true, DVec3::X, PER_PX, DT);
        }
        let [right, pull] = s.stick().expect("stick");
        assert!((right - 0.5).abs() < 0.01 && (pull - 0.25).abs() < 0.01);
        let mut c = ControlInputs::default();
        s.fly(&spec, &own, &mut c);
        assert!(c.roll > c.pitch && c.pitch > 0.0);
        s.take(
            &input([9000.0, -9000.0], 0.0, 0.0),
            true,
            DVec3::X,
            PER_PX,
            DT,
        );
        let [right, pull] = s.stick().expect("stick");
        assert!((right.hypot(pull) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn at_rest_the_circle_and_stick_go_back() {
        for (self_centre, circle_deg, stick) in [(true, 1.6, 0.01), (false, 13.0, 0.49)] {
            let mut aim = Steering {
                self_centre,
                ..with(MouseSteering::Aim)
            };
            let mut hand = Steering {
                self_centre,
                ..with(MouseSteering::Stick)
            };
            for k in 0..300 {
                let px = if k == 0 { [350.0, 0.0] } else { [0.0; 2] };
                for s in [&mut aim, &mut hand] {
                    s.take(&input(px, 0.0, 0.0), true, DVec3::X, PER_PX, DT);
                }
            }
            let off = aim.circle().expect("circle").angle_between(DVec3::X);
            let right = hand.stick().expect("stick")[0];
            let (off, limit) = (off.to_degrees(), circle_deg);
            assert_eq!(off < limit, self_centre, "{off} deg");
            assert_eq!(right < stick, self_centre, "{right}");
        }
    }

    #[test]
    fn a_shaking_hand_hardly_moves_the_jet() {
        let mut s = with(MouseSteering::Aim);
        let (mut circle, mut jet) = (0.0_f64, 0.0_f64);
        for k in 0..240 {
            // 30 px to and fro, six times a second.
            let px = if (k / 5) % 2 == 0 { 6.0 } else { -6.0 };
            s.take(&input([px, 0.0], 0.0, 0.0), true, DVec3::X, PER_PX, DT);
            if k > 60 {
                let from_middle = |d: DVec3| d.y.abs();
                circle = circle.max(from_middle(s.circle().expect("circle")));
                jet = jet.max(from_middle(s.view_to().expect("view")));
            }
        }
        assert!(jet < 0.75 * circle, "{jet} of {circle}");
    }
}
