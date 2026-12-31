//! What stands between the stick and the flight computer: trim, limits, the
//! switches of the control panel, its self-test and the autopilot.

use super::SystemsState;
use super::panel::{KNOB_FULL, Panel, Switch};
use super::spec::{Device, SystemsSpec};
use crate::GRAVITY_MPS2;
use crate::fbw::{FbwMode, FbwSpec};

/// Stick and pedals given by a full trim (estimated).
const TRIM_PITCH: f64 = 0.10;
const TRIM_ROLL: f64 = 0.03;
const TRIM_YAW: f64 = 0.15;
/// Stick back while the take-off trim is set (estimated).
const TAKEOFF_TRIM: f64 = 0.10;
/// Stick that takes the jet from the autopilot (estimated).
const STICK_OUT: f64 = 0.25;
/// It lets go beyond these angles, radians (estimated).
const MOST_BANK: f64 = 1.05;
const MOST_PITCH: f64 = 0.80;
const MOST_ALPHA: f64 = 0.35;
/// Bank with which it turns, radians.
const TURN_BANK: f64 = 0.52;
/// Turn rate asked for per radian of heading missing, 1/s.
const TURN_PER_S: f64 = 0.1;
/// Climb asked for per metre of height missing, 1/s, and at most, m/s.
const CLIMB_PER_M: f64 = 0.15;
const MOST_CLIMB_MPS: f64 = 15.0;
/// Seconds of flight to the ground at which the jet is pulled up, and the
/// climb angle of a recovery, radians (estimated).
const FLY_UP_S: f64 = 5.0;
const RECOVER_PITCH: f64 = 0.10;
/// Height below which the radar altimeter warns, m (estimated).
const LOW_M: f64 = 150.0;
/// A button that the pilot holds may drop out for this long, s: the panel lets
/// go of it after every step.
const HELD_S: f64 = 0.15;
/// Nearer than this to a steerpoint the jet flies straight on, m.
const AT_POINT_M: f64 = 500.0;
/// Seconds of the self-test.
const TEST_S: f64 = 8.0;
/// CAT III: less angle of attack, degrees, and share of the roll (estimated).
const HEAVY_ALPHA_DEG: f64 = 8.0;
const HEAVY_ROLL: f64 = 0.6;
/// Limits opened by the override: angle, degrees, and share of G (estimated).
const OVERRIDE_ALPHA_DEG: f64 = 5.0;
const OVERRIDE_G: f64 = 1.2;
/// Authority left when the ratio of stick to surface is fixed (estimated).
const RATIO_EMERGENCY: f64 = 0.5;
/// Stick lost to the hardest setting of its force (estimated).
const HARD_STICK: f64 = 0.4;
/// Load that a hand without its rest bears easily, and the share of the pull
/// that it loses 5 g above that (estimated).
const HAND_BEARS_G: f64 = 4.0;
const HEAVY_HAND: f64 = 0.25;

/// What the pilot asks of the controls.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Stick {
    pub pitch: f64,
    pub roll: f64,
    pub yaw: f64,
    pub throttle: f64,
}

/// How the jet flies, as the autopilot feels it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Attitude {
    pub north_m: f64,
    pub east_m: f64,
    pub heading_rad: f64,
    pub pitch_rad: f64,
    pub bank_rad: f64,
    pub alpha_rad: f64,
    pub altitude_m: f64,
    pub agl_m: f64,
    pub climb_mps: f64,
    pub tas_mps: f64,
    pub qbar_pa: f64,
    pub on_wheels: bool,
    pub gear_down: bool,
    pub mode: FbwMode,
    pub nz_g: f64,
}

/// What the switches change in the flight computer. The default changes
/// nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aids {
    /// Added to the largest angle of attack, degrees.
    pub alpha_more_deg: f64,
    /// Share of the largest G and roll rate.
    pub g_share: f64,
    /// Share of the roll rate.
    pub roll_share: f64,
    /// The landing flaps are out at low speed whatever the wheels do.
    pub flaps_out: bool,
    /// The leading edge stays where it is.
    pub leading_locked: bool,
    /// No help in pitch, roll and yaw: the stick is the surface.
    pub unaided: [bool; 3],
    /// Share of the self-test that is done.
    pub sweep: Option<f64>,
}

impl Default for Aids {
    fn default() -> Self {
        Self {
            alpha_more_deg: 0.0,
            g_share: 1.0,
            roll_share: 1.0,
            flaps_out: false,
            leading_locked: false,
            unaided: [false; 3],
            sweep: None,
        }
    }
}

/// What the autopilot holds up and down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Vertical {
    /// A height, m.
    Altitude(f64),
    /// An angle of the nose, radians.
    Pitch(f64),
}

/// What it holds to the sides.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lateral {
    /// A heading, radians.
    Heading(f64),
    /// The way to the steerpoint; the last heading, radians.
    Steer(f64),
    /// A bank, radians.
    Bank(f64),
}

/// Live state of the pilot's aids.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FlightControl {
    /// What the autopilot holds, while it flies.
    pub holds: Option<(Vertical, Lateral)>,
    /// Places of its switches for which `holds` was taken.
    asked: (u8, u8),
    /// Switched on by its button.
    pub(super) by_button: bool,
    /// Seconds for which its button, the override and the terrain warning
    /// still count as held.
    held_s: [f64; 3],
    /// Steerpoint, metres north and east.
    pub steer_to: Option<(f64, f64)>,
    /// Heading that the pilot has set, radians.
    pub heading_set: Option<f64>,
    /// Height above ground at which the pilot wants to be warned, m.
    pub low_set_m: Option<f64>,
    /// It has let go, so its switches fall back.
    pub dropped: bool,
    /// Speed that it holds in an approach, m/s, and the throttle for it.
    speed: Option<(f64, f64)>,
    /// The jet pulls itself away from the ground.
    pub recovers: bool,
    /// The take-off trim is set.
    pub takeoff_trim: bool,
    /// Seconds of the self-test that have passed.
    pub(super) test_s: Option<f64>,
    /// The self-test has gone through.
    pub tested: bool,
    /// The computer lost its power in flight and wants a reset.
    pub fault: bool,
    /// Lower than the radar altimeter was told to warn.
    pub low: bool,
}

/// Follows a button that is held. True when it goes in.
fn pressed(left_s: &mut f64, on: bool, dt_s: f64) -> bool {
    let first = on && *left_s <= 0.0;
    *left_s = if on {
        HELD_S
    } else {
        (*left_s - dt_s).max(0.0)
    };
    first
}

/// The angle from `a` to `b` by the shorter way.
fn turn(a: f64, b: f64) -> f64 {
    use std::f64::consts::{PI, TAU};
    (b - a + PI).rem_euclid(TAU) - PI
}

/// Stick for a load factor.
fn stick_for(fbw: &FbwSpec, g: f64, at: &Attitude) -> f64 {
    let (back_g, forward_g) = fbw.stick_g(at.qbar_pa);
    let rest = fbw.hands_off_g(at.pitch_rad.cos() * at.bank_rad.cos());
    let stick = if g >= rest {
        (g - rest) / (back_g - rest).max(0.1)
    } else {
        (g - rest) / (rest - forward_g).max(0.1)
    };
    stick.clamp(-0.5, 0.8)
}

/// Stick to the sides for a bank.
fn stick_to(fbw: &FbwSpec, bank_rad: f64, at: &Attitude) -> f64 {
    let rate = 1.2 * turn(at.bank_rad, bank_rad);
    (rate / fbw.max_roll_rate_deg_s.to_radians()).clamp(-0.4, 0.4)
}

/// Load factor that turns the path by `more_mps2` while the wings are banked.
fn load(more_mps2: f64, at: &Attitude) -> f64 {
    let level = at.pitch_rad.cos() + more_mps2 / GRAVITY_MPS2;
    (level / at.bank_rad.cos().max(0.5)).clamp(0.0, 2.5)
}

impl FlightControl {
    /// Takes up what the switches ask for, or lets go.
    fn engage(&mut self, panel: &Panel, stick: &Stick, at: &Attitude, able: bool, button: bool) {
        if button {
            // It takes the jet from its own switches too.
            self.by_button = self.holds.is_none();
            self.dropped |= !self.by_button;
        }
        let asked = (
            panel.at(Switch::AutopilotPitch),
            panel.at(Switch::AutopilotRoll),
        );
        let wanted = asked.0 != 0 || asked.1 != 0;
        let pushed = stick.pitch.abs() > STICK_OUT || stick.roll.abs() > STICK_OUT;
        let beyond = at.bank_rad.abs() > MOST_BANK
            || at.pitch_rad.abs() > MOST_PITCH
            || at.alpha_rad > MOST_ALPHA;
        let able = able && !pushed && !beyond && !at.on_wheels;
        if !able || self.dropped {
            self.dropped = wanted;
            (self.holds, self.by_button, self.speed) = (None, false, None);
            return;
        }
        if !wanted && !self.by_button {
            (self.holds, self.speed) = (None, None);
            return;
        }
        let asked = if self.by_button { (1, 1) } else { asked };
        if self.holds.is_none() || self.asked != asked {
            let vertical = match asked.0 {
                1 => Vertical::Altitude(at.altitude_m),
                _ => Vertical::Pitch(at.pitch_rad),
            };
            // Nearly level wings mean straight on.
            let lateral = if asked.1 == 2 && self.steer_to.is_some() {
                Lateral::Steer(at.heading_rad)
            } else if asked.1 != 0 || at.bank_rad.abs() < 0.1 {
                Lateral::Heading(at.heading_rad)
            } else {
                Lateral::Bank(at.bank_rad)
            };
            self.holds = Some((vertical, lateral));
            self.asked = asked;
        }
    }

    /// What the autopilot does with the stick.
    fn fly(&mut self, fbw: &FbwSpec, stick: &mut Stick, at: &Attitude, dt_s: f64) {
        let Some((vertical, lateral)) = self.holds else {
            return;
        };
        let lateral = match (lateral, self.steer_to) {
            (Lateral::Steer(last), Some((north, east))) => {
                let (n, e) = (north - at.north_m, east - at.east_m);
                let near = n.hypot(e) < AT_POINT_M;
                Lateral::Steer(if near { last } else { e.atan2(n) })
            }
            (Lateral::Heading(_), _) if self.asked.1 == 1 && !self.by_button => {
                // The knob leads it on.
                let (Lateral::Heading(now) | Lateral::Steer(now) | Lateral::Bank(now)) = lateral;
                Lateral::Heading(self.heading_set.unwrap_or(now))
            }
            (as_it_is, _) => as_it_is,
        };
        self.holds = Some((vertical, lateral));
        let bank = match lateral {
            Lateral::Heading(h) | Lateral::Steer(h) => {
                let rate = TURN_PER_S * turn(at.heading_rad, h);
                (rate * at.tas_mps / GRAVITY_MPS2).clamp(-TURN_BANK, TURN_BANK)
            }
            Lateral::Bank(b) => b,
        };
        let more_mps2 = match vertical {
            Vertical::Altitude(m) => {
                let climb =
                    (CLIMB_PER_M * (m - at.altitude_m)).clamp(-MOST_CLIMB_MPS, MOST_CLIMB_MPS);
                0.6 * (climb - at.climb_mps)
            }
            Vertical::Pitch(p) => 0.4 * (p - at.pitch_rad) * at.tas_mps,
        };
        stick.roll = stick_to(fbw, bank, at);
        stick.pitch = stick_for(fbw, load(more_mps2, at), at);
        // With the wheels down the button holds the speed too.
        if self.by_button && at.gear_down {
            let (speed, throttle) = self.speed.unwrap_or((at.tas_mps, stick.throttle));
            let off = speed - at.tas_mps;
            let throttle = (throttle + 0.02 * off * dt_s).clamp(0.0, 0.8);
            self.speed = Some((speed, throttle));
            stick.throttle = (throttle + 0.05 * off).clamp(0.0, 0.8);
        } else {
            self.speed = None;
        }
    }

    /// Pulls the jet away from the ground: on the button, or by itself when the
    /// autopilot would fly into it.
    fn recover(
        &mut self,
        fbw: &FbwSpec,
        panel: &Panel,
        stick: &mut Stick,
        at: &Attitude,
        able: bool,
    ) {
        let sinks = at.agl_m < -at.climb_mps * FLY_UP_S;
        let guards = self.holds.is_some()
            && !panel.on(Switch::FlyUp)
            && !panel.on(Switch::RadarAltimeter)
            && !at.gear_down;
        self.recovers |= panel.on(Switch::AutoRecover) || (guards && sinks);
        let pushed = stick.pitch.abs() > STICK_OUT || stick.roll.abs() > STICK_OUT;
        let done = at.climb_mps > 5.0 && at.bank_rad.abs() < 0.1 && at.pitch_rad > 0.0;
        // The autopilot's own stick is no push of the pilot's.
        let pushed = pushed && self.holds.is_none();
        if !able || at.on_wheels || pushed || (done && !panel.on(Switch::AutoRecover)) {
            self.recovers = false;
        }
        if !self.recovers {
            return;
        }
        if self.holds.take().is_some() {
            (self.dropped, self.by_button) = (true, false);
        }
        stick.roll = (2.5 * stick_to(fbw, 0.0, at)).clamp(-1.0, 1.0);
        // First upright, then up.
        stick.pitch = if at.bank_rad.abs() > 1.2 {
            0.0
        } else {
            let more = 0.8 * (RECOVER_PITCH - at.pitch_rad) * at.tas_mps;
            let g = (at.pitch_rad.cos() + more / GRAVITY_MPS2) / at.bank_rad.cos();
            stick_for(fbw, g.clamp(0.0, 6.0), at)
        };
    }

    /// The self-test runs.
    pub fn testing(&self) -> bool {
        self.test_s.is_some()
    }

    fn step_test(&mut self, panel: &Panel, able: bool, still: bool, dt_s: f64) {
        if panel.on(Switch::ControlTest) && still && able {
            self.test_s.get_or_insert(0.0);
            self.tested = false;
        }
        if !still || !able {
            self.test_s = None;
        }
        if let Some(s) = &mut self.test_s {
            *s += dt_s;
            if *s >= TEST_S {
                (self.test_s, self.tested) = (None, true);
            }
        }
    }
}

impl SystemsState {
    /// Passes the stick on to the flight computer, or the autopilot's.
    pub(crate) fn step_controls(
        &mut self,
        spec: &SystemsSpec,
        fbw: &FbwSpec,
        panel: &Panel,
        mut stick: Stick,
        at: &Attitude,
        dt_s: f64,
    ) -> (Stick, Aids) {
        let gone = self.faults.channels_gone();
        let alive = self.electrics.powers(Device::FlightControls) && gone < 4;
        let moves = self.surface_power(spec).tail > 0.0;
        let joined = !panel.on(Switch::TrimDisconnect);
        let whole = alive && gone == 0 && moves && at.mode == FbwMode::Normal;
        let f = &mut self.flight;
        f.fault |= !alive && !at.on_wheels;
        let reset = panel.at(Switch::ControlReset) == 1
            || [Switch::CasPitch, Switch::CasRoll, Switch::CasYaw].map(|s| panel.on(s))
                != [false; 3];
        let [button_s, override_s, terrain_s] = &mut f.held_s;
        let button = pressed(button_s, panel.on(Switch::Autopilot), dt_s);
        pressed(override_s, panel.on(Switch::LimiterOverride), dt_s);
        pressed(terrain_s, panel.on(Switch::TerrainAdvanced), dt_s);
        let (overrides, warns) = (*override_s > 0.0, *terrain_s > 0.0);
        if reset && alive {
            f.fault = false;
        }
        f.step_test(
            panel,
            alive && moves,
            at.on_wheels && at.tas_mps < 5.0,
            dt_s,
        );
        f.low = !at.on_wheels
            && !panel.on(Switch::RadarAltimeter)
            && (at.agl_m < LOW_M && (panel.on(Switch::TerrainFollow) || warns)
                || !at.gear_down && f.low_set_m.is_some_and(|m| at.agl_m < m));
        f.engage(panel, &stick, at, whole && joined, button);

        // Without its rest the hand grows heavy in a turn.
        let loose = 1.0 - f64::from(panel.knob(Switch::HandRest));
        if loose > 0.0 {
            let heavy = ((at.nz_g - HAND_BEARS_G) / 5.0).clamp(0.0, 1.0);
            stick.pitch *= 1.0 - HEAVY_HAND * loose * heavy;
        }
        let softer = 1.0 - HARD_STICK * f64::from(panel.knob(Switch::StickForce));
        if softer < 1.0 {
            stick.pitch *= softer;
            stick.roll *= softer;
        }
        f.fly(fbw, &mut stick, at, dt_s);
        f.recover(fbw, panel, &mut stick, at, whole);

        // Trim adds to a stick that the pilot holds.
        f.takeoff_trim |= panel.on(Switch::TrimTakeoff) && at.on_wheels;
        f.takeoff_trim &= at.on_wheels || at.gear_down;
        if f.holds.is_none() && !f.recovers && joined {
            let to_side = |s: Switch| match panel.at(s) {
                1 => -1.0,
                2 => 1.0,
                _ => 0.0,
            };
            let middle = f64::from(KNOB_FULL / 2);
            let nose = (f64::from(panel.at(Switch::TrimPitch)) - middle) / middle;
            let takeoff = if f.takeoff_trim { TAKEOFF_TRIM } else { 0.0 };
            stick.pitch += TRIM_PITCH * nose + takeoff;
            stick.roll += TRIM_ROLL * to_side(Switch::TrimRoll);
            stick.yaw += TRIM_YAW * to_side(Switch::TrimYaw);
        }
        if panel.on(Switch::RatioPitch) {
            stick.pitch *= RATIO_EMERGENCY;
        }
        if panel.on(Switch::RatioRoll) {
            stick.roll *= RATIO_EMERGENCY;
        }

        let mut aids = Aids {
            flaps_out: panel.on(Switch::Flaps),
            leading_locked: panel.on(Switch::FlapsLeadingEdge),
            unaided: [Switch::CasPitch, Switch::CasRoll, Switch::CasYaw].map(|s| panel.on(s)),
            sweep: self.flight.test_s.map(|s| s / TEST_S),
            ..Aids::default()
        };
        if panel.on(Switch::StoresCategory) {
            aids.alpha_more_deg = -HEAVY_ALPHA_DEG;
            aids.roll_share = HEAVY_ROLL;
        }
        if overrides {
            aids.alpha_more_deg += OVERRIDE_ALPHA_DEG;
            aids.g_share = OVERRIDE_G;
        }
        (stick, aids)
    }
}
