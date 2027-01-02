//! Flying with the mouse: the turn ring, or a stick that stays where it is
//! left.
//!
//! On the ring the mouse asks for a bank and a pull, and the jet holds them.
//! The mouse belongs to free look while that is on, and keys always win: a
//! held key flies its own axis, and the ring goes on from the bank it leaves.

use serde::{Deserialize, Serialize};
use sortie_input::{ActionFrame, AxisAction};
use sortie_sim::aircraft::{AircraftSpec, AircraftState, ControlInputs};
use sortie_sim::fbw::FbwSpec;
use sortie_sim::turn::{hold, steepest_rad};

/// Bank for each pixel of the mouse at 100%, radians: 80 degrees in 400 px.
const BANK_PER_PX: f64 = 0.2 * std::f64::consts::PI / 180.0;
/// Mouse movement from no pull to a full one, at 100%.
const PULL_TRAVEL_PX: f64 = 400.0;
/// The jet follows the ring this much later, s, so a shaking hand does not
/// shake it.
const SMOOTH_S: f64 = 0.10;
/// With the mouse at rest for this long the pull or stick goes back, s.
const REST_S: f64 = 0.2;
/// How fast they go back, 1/s.
const PULL_BACK_PER_S: f64 = 2.0;
const STICK_BACK_PER_S: f64 = 2.5;
/// A bank smaller than this goes back to level by itself: nobody means it.
const NEARLY_LEVEL_RAD: f64 = 3.0 * std::f64::consts::PI / 180.0;
/// A rolling jet cannot stop at once. The ring goes on from the bank it reaches
/// in this time, s, so that the wings do not spring back. With a free stick the
/// jets roll on for 0.11 to 0.43 s (measured in the simulation).
const ROLLS_ON_S: f64 = 0.10;
/// Steepest bank that the ring keeps from the ground into the air.
const ON_WHEELS_RAD: f64 = 15.0 * std::f64::consts::PI / 180.0;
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
    /// Sideways banks the jet, forward pulls. Settings of 1.0 call the first
    /// choice `Aim`.
    #[default]
    #[serde(alias = "Aim")]
    Turn,
    /// Moves the stick, which stays where it is left.
    Stick,
    Off,
}

impl MouseSteering {
    pub const ALL: [Self; 3] = [Self::Turn, Self::Stick, Self::Off];

    pub fn label(self) -> &'static str {
        match self {
            Self::Turn => "Turn ring",
            Self::Stick => "Virtual stick",
            Self::Off => "Off",
        }
    }
}

/// What the ring asks of the jet.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Turn {
    /// Right is positive.
    pub bank_rad: f64,
    /// More or less than a level turn needs, `-1..=1`.
    pub pull: f64,
}

/// Mouse steering of the player's jet.
#[derive(Debug, Clone, Default)]
pub struct Steering {
    pub mode: MouseSteering,
    /// Speed of the mouse sideways and up, 1 is normal; negative inverts.
    pub speed: [f32; 2],
    /// The pull or the stick goes back to the middle while the mouse rests.
    pub self_centre: bool,
    /// What the hand asks for. `None` starts at the jet's own bank.
    asked: Option<Turn>,
    /// What the jet flies: the same without the hand's shake.
    flown: Turn,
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
    /// Starts afresh from the bank the jet has, for a new flight.
    pub fn reset(&mut self) {
        self.asked = None;
        self.flown = Turn::default();
        self.stick = [0.0; 2];
        self.by_hand = [false; 3];
        self.yielded = false;
        self.moved_px = 0.0;
    }

    /// Puts the ring at this bank and pull.
    pub fn start_turn(&mut self, bank_rad: f64, pull: f64) {
        self.flown = Turn { bank_rad, pull };
        self.asked = Some(self.flown);
    }

    /// Takes one frame of input. `may_steer` is false in free look and in
    /// views that do not look from the jet.
    pub fn take(
        &mut self,
        frame: &ActionFrame,
        may_steer: bool,
        own: &AircraftState,
        fbw: &FbwSpec,
        dt_s: f64,
    ) {
        self.on = may_steer && self.mode != MouseSteering::Off;
        if !self.on {
            self.reset();
            return;
        }
        let rolled = self.by_hand[1];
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
        self.rest_s = if px == [0.0; 2] {
            self.rest_s + dt_s
        } else {
            0.0
        };
        let moved = [0, 1].map(|k| f64::from(px[k] * self.speed[k]));
        match self.mode {
            MouseSteering::Turn => self.move_ring(moved, rolled, own, fbw, dt_s),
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
                if self.self_centre && self.rest_s > REST_S {
                    let keep = (-STICK_BACK_PER_S * dt_s).exp();
                    self.stick = self.stick.map(|s| s * keep);
                }
            }
            MouseSteering::Off => {}
        }
    }

    fn move_ring(
        &mut self,
        [right, forward]: [f64; 2],
        rolled: bool,
        own: &AircraftState,
        fbw: &FbwSpec,
        dt_s: f64,
    ) {
        let [pitch, roll, _] = self.by_hand;
        let on_wheels = own.gear.weight_on_wheels;
        let steepest = steepest_rad(fbw);
        let own_bank = own.euler_rad().2 + own.omega_body_rad_s.x * ROLLS_ON_S;
        let own_bank = own_bank.clamp(-steepest, steepest);
        let start = Turn {
            bank_rad: if on_wheels { 0.0 } else { own_bank },
            pull: 0.0,
        };
        if self.asked.is_none() {
            self.flown = start;
        }
        let mut t = self.asked.unwrap_or(start);
        t.bank_rad += right * BANK_PER_PX;
        t.pull += forward / PULL_TRAVEL_PX;
        if roll || rolled {
            // The key has the wings; the ring goes on from where it leaves them.
            t.bank_rad = start.bank_rad;
            self.flown.bank_rad = start.bank_rad;
        }
        if pitch {
            t.pull = 0.0;
        }
        if self.rest_s > REST_S {
            let keep = (-PULL_BACK_PER_S * dt_s).exp();
            if self.self_centre {
                t.pull *= keep;
            }
            if on_wheels || t.bank_rad.abs() < NEARLY_LEVEL_RAD {
                t.bank_rad *= keep;
            }
        }
        // The jet must not roll over as it leaves the ground.
        let most = if on_wheels { ON_WHEELS_RAD } else { steepest };
        t.bank_rad = t.bank_rad.clamp(-most, most);
        t.pull = t.pull.clamp(-1.0, 1.0);
        self.asked = Some(t);

        let ease = 1.0 - (-dt_s / SMOOTH_S).exp();
        self.flown.bank_rad += (t.bank_rad - self.flown.bank_rad) * ease;
        self.flown.pull += (t.pull - self.flown.pull) * ease;
    }

    /// Moves the jet's controls that the player has not in hand. Call before
    /// every tick of the simulation.
    pub fn fly(&self, spec: &AircraftSpec, own: &AircraftState, inputs: &mut ControlInputs) {
        if !self.steers() {
            return;
        }
        let [pitch, roll, yaw] = self.by_hand;
        match self.mode {
            MouseSteering::Turn if self.asked.is_some() => {
                let Turn { mut bank_rad, pull } = self.flown;
                if own.gear.weight_on_wheels {
                    // The whole nosewheel for the small range on the ground.
                    bank_rad *= steepest_rad(&spec.fbw) / ON_WHEELS_RAD;
                }
                let c = hold(own, &spec.fbw, inputs.fbw_mode, bank_rad, pull);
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
            MouseSteering::Stick => {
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

    /// What the ring asks for, while the mouse flies by it.
    pub fn turn(&self) -> Option<Turn> {
        self.asked
            .filter(|_| self.steers() && self.mode == MouseSteering::Turn)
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
    use glam::DVec3;
    use sortie_input::ButtonAction;
    use sortie_sim::SIM_DT_S;
    use sortie_sim::aircraft::step_aircraft;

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
            self_centre: true,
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

    /// Flies `seconds` with this mouse and these keys in every frame.
    fn play(
        s: &mut Steering,
        (spec, own): (&AircraftSpec, &mut AircraftState),
        seconds: f64,
        frame: &ActionFrame,
        may_steer: bool,
    ) -> ControlInputs {
        let mut c = ControlInputs::default();
        for _ in 0..(seconds / DT).round() as usize {
            s.take(frame, may_steer, own, &spec.fbw, DT);
            for _ in 0..2 {
                c = ControlInputs {
                    pitch: f64::from(frame.axis(AxisAction::Pitch)),
                    roll: f64::from(frame.axis(AxisAction::Roll)),
                    throttle: 0.8,
                    ..ControlInputs::default()
                };
                s.fly(spec, own, &mut c);
                step_aircraft(spec, own, &c, DVec3::ZERO, &|_, _| -9000.0, SIM_DT_S);
            }
        }
        c
    }

    fn bank_deg(own: &AircraftState) -> f64 {
        own.euler_rad().2.to_degrees()
    }

    #[test]
    fn the_ring_moves_as_far_at_any_frame_rate() {
        let (spec, own) = jet();
        let at = |frames: u32| {
            let mut s = with(MouseSteering::Turn);
            let px = [200.0 / frames as f32, 80.0 / frames as f32];
            for _ in 0..frames {
                s.take(
                    &input(px, 0.0, 0.0),
                    true,
                    &own,
                    &spec.fbw,
                    0.5 / f64::from(frames),
                );
            }
            s.turn().expect("turn")
        };
        let (slow, quick) = (at(30), at(144));
        assert!((slow.bank_rad - quick.bank_rad).abs() < 1e-3);
        assert!((slow.pull - quick.pull).abs() < 1e-3 && slow.pull > 0.15);
    }

    #[test]
    fn the_jet_keeps_the_bank_and_ends_the_pull_when_the_mouse_rests() {
        let (spec, mut own) = jet();
        let mut s = with(MouseSteering::Turn);
        play(
            &mut s,
            (&spec, &mut own),
            0.5,
            &input([6.0, 8.0], 0.0, 0.0),
            true,
        );
        assert!(s.turn().expect("turn").pull > 0.5);
        play(
            &mut s,
            (&spec, &mut own),
            5.0,
            &input([0.0; 2], 0.0, 0.0),
            true,
        );
        let t = s.turn().expect("turn");
        assert!(t.pull < 0.01, "{t:?}");
        assert!((t.bank_rad.to_degrees() - 36.0).abs() < 0.1, "{t:?}");
        assert!((bank_deg(&own) - 36.0).abs() < 1.5, "{}", bank_deg(&own));

        // Without self-centring the pull stays too.
        s.self_centre = false;
        play(
            &mut s,
            (&spec, &mut own),
            0.25,
            &input([0.0, 8.0], 0.0, 0.0),
            true,
        );
        play(
            &mut s,
            (&spec, &mut own),
            2.0,
            &input([0.0; 2], 0.0, 0.0),
            true,
        );
        assert!(s.turn().expect("turn").pull > 0.25);
    }

    #[test]
    fn nearly_level_becomes_level() {
        let (spec, mut own) = jet();
        let mut s = with(MouseSteering::Turn);
        play(
            &mut s,
            (&spec, &mut own),
            DT,
            &input([10.0, 0.0], 0.0, 0.0),
            true,
        );
        play(
            &mut s,
            (&spec, &mut own),
            5.0,
            &input([0.0; 2], 0.0, 0.0),
            true,
        );
        assert!(s.turn().expect("turn").bank_rad.abs() < 1e-3);
    }

    #[test]
    fn free_look_leaves_the_jet_to_the_keys_and_ends_without_a_jump() {
        let (spec, mut own) = jet();
        let mut s = with(MouseSteering::Turn);
        play(
            &mut s,
            (&spec, &mut own),
            2.0,
            &input([2.0, 0.0], 0.0, 0.0),
            true,
        );
        assert!(bank_deg(&own) > 15.0);

        // In free look the same movement does nothing, and keys pass through.
        let c = play(
            &mut s,
            (&spec, &mut own),
            0.3,
            &input([300.0, 90.0], 0.0, -0.5),
            false,
        );
        assert_eq!((c.roll, c.pitch), (-0.5, 0.0));
        assert!(s.turn().is_none() && !s.uses_mouse());

        // Afterwards the ring has the bank that the jet is rolling to.
        let bank = own.euler_rad().2;
        s.take(&input([0.0; 2], 0.0, 0.0), true, &own, &spec.fbw, DT);
        let t = s.turn().expect("turn");
        let on = own.omega_body_rad_s.x * ROLLS_ON_S;
        assert!(
            on < 0.0 && (t.bank_rad - bank - on).abs() < 1e-6,
            "{t:?} {bank}"
        );
        assert_eq!(t.pull, 0.0);
    }

    #[test]
    fn a_held_key_rolls_and_the_ring_goes_on_from_there() {
        let (spec, mut own) = jet();
        let mut s = with(MouseSteering::Turn);
        let key = input([0.0, 4.0], 0.0, -1.0);
        let c = play(&mut s, (&spec, &mut own), 0.3, &key, true);
        assert_eq!(c.roll, -1.0, "the key has the roll at once");
        assert!(c.pitch > 0.05, "the mouse keeps the pitch: {}", c.pitch);
        let left = bank_deg(&own);
        assert!(left < -15.0, "{left}");
        s.take(&input([0.0; 2], 0.0, 0.0), true, &own, &spec.fbw, DT);
        let asked = s.turn().expect("turn").bank_rad.to_degrees();
        assert!(asked <= left && asked > left - 25.0, "{asked} after {left}");
        // The wings never spring back towards where the key was let go.
        let mut least = f64::MIN;
        for _ in 0..120 {
            play(
                &mut s,
                (&spec, &mut own),
                DT,
                &input([0.0; 2], 0.0, 0.0),
                true,
            );
            least = least.max(bank_deg(&own));
        }
        let end = bank_deg(&own);
        assert!(
            least <= left && (end - asked).abs() < 2.0,
            "{least} {end}, asked {asked}"
        );
    }

    #[test]
    fn a_joystick_keeps_the_jet_until_the_mouse_moves() {
        let (spec, own) = jet();
        let mut s = with(MouseSteering::Turn);
        let mut f = input([0.0; 2], 0.0, 0.4);
        f.stick_moved = true;
        s.take(&f, true, &own, &spec.fbw, DT);
        for _ in 0..60 {
            s.take(&input([0.0; 2], 0.0, 0.0), true, &own, &spec.fbw, DT);
        }
        assert!(s.turn().is_none(), "a centred stick still flies");
        s.take(&input([30.0, 0.0], 0.0, 0.0), true, &own, &spec.fbw, DT);
        assert!(s.turn().is_some());
    }

    #[test]
    fn on_its_wheels_the_mouse_turns_the_nosewheel_and_asks_for_little_bank() {
        let (spec, _) = jet();
        let mut own = AircraftState::on_runway(&spec, 0.0, 0.0, 0.0, 0.0, 0.5);
        own.gear.weight_on_wheels = true;
        let mut s = with(MouseSteering::Turn);
        for _ in 0..60 {
            s.take(&input([20.0, 0.0], 0.0, 0.0), true, &own, &spec.fbw, DT);
        }
        let mut c = ControlInputs::default();
        s.fly(&spec, &own, &mut c);
        assert!(c.yaw > 0.95 && c.roll == 0.0, "{c:?}");
        assert!(s.turn().expect("turn").bank_rad.to_degrees() < 15.1);
        for _ in 0..240 {
            s.take(&input([0.0; 2], 0.0, 0.0), true, &own, &spec.fbw, DT);
        }
        assert!(s.turn().expect("turn").bank_rad.abs() < 0.01);
    }

    #[test]
    fn the_virtual_stick_stays_put_and_is_round() {
        let (spec, own) = jet();
        let mut s = Steering {
            self_centre: false,
            ..with(MouseSteering::Stick)
        };
        let mouse = |s: &mut Steering, px| {
            s.take(&input(px, 0.0, 0.0), true, &own, &spec.fbw, DT);
            s.stick().expect("stick")
        };
        mouse(&mut s, [350.0, -175.0]);
        for _ in 0..100 {
            mouse(&mut s, [0.0; 2]);
        }
        let [right, pull] = s.stick().expect("stick");
        assert!((right - 0.5).abs() < 0.01 && (pull - 0.25).abs() < 0.01);
        let mut c = ControlInputs::default();
        s.fly(&spec, &own, &mut c);
        assert!(c.roll > c.pitch && c.pitch > 0.0);
        let [right, pull] = mouse(&mut s, [9000.0, -9000.0]);
        assert!((right.hypot(pull) - 1.0).abs() < 1e-3);

        s.self_centre = true;
        for _ in 0..300 {
            mouse(&mut s, [0.0; 2]);
        }
        assert!(s.stick().expect("stick")[0] < 0.01);
    }

    #[test]
    fn a_shaking_hand_hardly_moves_the_jet() {
        let (spec, own) = jet();
        let mut s = with(MouseSteering::Turn);
        let (mut hand, mut flown) = (0.0_f64, 0.0_f64);
        for k in 0..240 {
            // 30 px to and fro, six times a second.
            let px = if (k / 5) % 2 == 0 { 6.0 } else { -6.0 };
            s.take(&input([px, 0.0], 0.0, 0.0), true, &own, &spec.fbw, DT);
            if k > 60 {
                hand = hand.max(s.turn().expect("turn").bank_rad.abs());
                flown = flown.max(s.flown.bank_rad.abs());
            }
        }
        assert!(flown < 0.85 * hand, "{flown} of {hand}");
    }

    #[test]
    fn settings_of_1_0_still_load() {
        let old: MouseSteering = ron::from_str("Aim").expect("old name");
        assert_eq!(old, MouseSteering::Turn);
    }
}
