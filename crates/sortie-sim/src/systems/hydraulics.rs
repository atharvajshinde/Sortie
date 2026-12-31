//! Hydraulic systems: who has pressure, and what still moves.
//!
//! `systems.ron` says which engine drives which system and what hangs on it.
//! A consumer on several systems keeps working, slower, until the last of
//! them is gone.

use super::electrics::Electrics;
use super::panel::{Panel, Switch};
use super::spec::{Consumer, HydraulicsSpec, SystemsSpec};
use crate::propulsion::EngineState;

/// Most systems a jet may have.
pub const MAX_HYDRAULICS: usize = 3;
/// Pressure below which nothing big moves any more.
pub const WORKING_PRESSURE: f64 = 0.3;
/// Core speed that gives full pressure (estimated).
const FULL_PRESSURE_N2: f64 = 0.40;
/// Seconds to build the pressure up, and to lose it (estimated).
const PRESSURE_UP_S: f64 = 3.0;
const PRESSURE_DOWN_S: f64 = 8.0;
/// Share of a surface's speed that its best system gives; the rest is the mean
/// of all of them (estimated).
const ALONE: f64 = 0.6;
/// Pressure that fills the brakes' accumulator again.
const REFILL_PRESSURE: f64 = 0.9;
/// Pedal that counts as a use of the brakes.
const PEDAL: f64 = 0.05;
/// Without anti-skid a wheel locks when braked harder than this above this
/// speed, m/s (estimated).
const LOCK_PEDAL: f64 = 0.6;
const LOCK_MPS: f64 = 10.0;
/// Grip left to a locked wheel, and to a burst tyre (estimated).
const LOCKED_GRIP: f64 = 0.7;
const BURST_GRIP: f64 = 0.5;
/// Seconds a locked tyre lasts (estimated).
const TYRE_S: f64 = 2.5;
/// Added rolling resistance of a burst tyre (estimated).
const BURST_ROLL: f64 = 0.08;
/// Seconds the launch bar takes.
const BAR_S: f64 = 2.0;

/// What a main wheel gets in one step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wheel {
    /// Brake, `0.0..=1.0`.
    pub brake: f64,
    /// Share of the tyre's grip that is left.
    pub grip: f64,
    /// Added rolling resistance.
    pub roll: f64,
}

impl Wheel {
    /// With a sound tyre.
    pub const fn braked(brake: f64) -> Self {
        Self {
            brake,
            grip: 1.0,
            roll: 0.0,
        }
    }
}

/// How fast the surfaces obey, `0.0..=1.0` each.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfacePower {
    /// Tail, for pitch.
    pub tail: f64,
    /// Ailerons or flaperons.
    pub roll: f64,
    /// Rudders.
    pub rudder: f64,
    /// Leading edge.
    pub leading: f64,
    /// Landing flaps.
    pub flaps: f64,
    /// Air brake.
    pub airbrake: f64,
    /// Foreplanes.
    pub canards: f64,
}

/// Live state of the hydraulics.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hydraulics {
    /// Pressure of each system, `0.0..=1.0` of normal.
    pub(super) pressure: [f64; MAX_HYDRAULICS],
    /// Systems whose fluid has run out.
    pub(super) empty: [bool; MAX_HYDRAULICS],
    /// Uses of the brakes taken out of the accumulator.
    pub(super) brakes_used: u8,
    /// The pedals hold the brakes on out of the accumulator.
    pub(super) braking: bool,
    /// Wear of the main tyres; 1 is a burst one.
    pub(super) tyres: [f64; 2],
    /// The wheels were let fall by the emergency release.
    pub(super) released: bool,
    /// The lever is down, but the wheels need the emergency release.
    pub needs_release: bool,
    /// Launch bar on the nose gear, 0 up to 1 down.
    pub launch_bar: f64,
}

impl Default for Hydraulics {
    fn default() -> Self {
        Self {
            pressure: [1.0; MAX_HYDRAULICS],
            empty: [false; MAX_HYDRAULICS],
            brakes_used: 0,
            braking: false,
            tyres: [0.0; 2],
            released: false,
            needs_release: false,
            launch_bar: 0.0,
        }
    }
}

impl Hydraulics {
    /// Without pressure.
    pub fn cold() -> Self {
        Self {
            pressure: [0.0; MAX_HYDRAULICS],
            ..Self::default()
        }
    }

    /// Follows the engines for one step. `emergency` runs the emergency pump.
    pub fn step(
        &mut self,
        spec: &HydraulicsSpec,
        engines: &[EngineState],
        emergency: bool,
        dt_s: f64,
    ) {
        for (i, s) in spec.systems.iter().enumerate().take(MAX_HYDRAULICS) {
            let turning = |e: &u8| engines.get(usize::from(*e).min(engines.len().max(1) - 1));
            let fastest = (s.engines.iter().filter_map(turning)).fold(0.0, |n: f64, e| n.max(e.n2));
            let target = if self.empty[i] {
                0.0
            } else if emergency && s.emergency_pump {
                1.0
            } else {
                (fastest / FULL_PRESSURE_N2).min(1.0)
            };
            let most = if target > self.pressure[i] {
                dt_s / PRESSURE_UP_S
            } else {
                dt_s / PRESSURE_DOWN_S
            };
            self.pressure[i] += (target - self.pressure[i]).clamp(-most, most);
        }
        if self.power(spec, Consumer::Brakes) >= REFILL_PRESSURE {
            self.brakes_used = 0;
        }
    }

    /// Pressure of each system that this jet has.
    pub fn pressures(&self, spec: &HydraulicsSpec) -> impl Iterator<Item = f64> {
        let count = spec.systems.len();
        self.pressure.into_iter().take(count)
    }

    /// The best pressure there is.
    pub fn best(&self, spec: &HydraulicsSpec) -> f64 {
        self.pressures(spec).fold(0.0, f64::max)
    }

    /// Lets the fluid of one system out at once, as a cut line does.
    pub fn drain(&mut self, system: usize) {
        if let Some(e) = self.empty.get_mut(system) {
            *e = true;
        }
    }

    /// The ground crew fills the systems and changes the tyres.
    pub fn repair(&mut self) {
        self.empty = [false; MAX_HYDRAULICS];
        self.brakes_used = 0;
        self.tyres = [0.0; 2];
    }

    /// How well something that hangs on the systems works. What none of them
    /// moves needs no pressure.
    pub fn power(&self, spec: &HydraulicsSpec, of: Consumer) -> f64 {
        let (mut best, mut sum, mut count) = (0.0, 0.0, 0.0);
        for (s, p) in spec.systems.iter().zip(self.pressure) {
            if s.consumers.contains(&of) {
                best = p.max(best);
                sum += p;
                count += 1.0;
            }
        }
        if count == 0.0 {
            1.0
        } else {
            ALONE * best + (1.0 - ALONE) * (sum / count)
        }
    }

    /// Whether it still moves something heavy.
    pub fn moves(&self, spec: &HydraulicsSpec, of: Consumer) -> bool {
        self.power(spec, of) >= WORKING_PRESSURE
    }

    /// How fast the surfaces obey while the flight computer lives. `motors`
    /// says how well the electric ones are fed.
    pub fn surfaces(&self, spec: &HydraulicsSpec, motors: f64) -> SurfacePower {
        let of = |c: Consumer| {
            if spec.electric.contains(&c) {
                motors
            } else {
                self.power(spec, c)
            }
        };
        let has = |c: Consumer| {
            spec.electric.contains(&c) || spec.systems.iter().any(|s| s.consumers.contains(&c))
        };
        // Where nothing moves flaps or air brake, the ailerons do their work.
        let or_roll = |c: Consumer| of(if has(c) { c } else { Consumer::Ailerons });
        SurfacePower {
            tail: of(Consumer::Stabilators),
            roll: of(Consumer::Ailerons),
            rudder: of(Consumer::Rudders),
            leading: or_roll(Consumer::LeadingEdge),
            flaps: or_roll(Consumer::Flaps),
            airbrake: or_roll(Consumer::SpeedBrake),
            canards: or_roll(Consumer::Canards),
        }
    }

    /// Where the wheels are sent: without pressure they fall out but do not
    /// come up. From fully up they only fall when the emergency release lets
    /// them: a button where the jet has one, else the lever itself.
    pub fn gear_down(
        &mut self,
        spec: &HydraulicsSpec,
        panel: &Panel,
        (lever_down, broken): (bool, bool),
        deployed: f64,
    ) -> bool {
        let works = !broken && self.moves(spec, Consumer::Gear);
        self.needs_release = lever_down && !works && deployed <= 0.0 && spec.gear_release;
        if works {
            self.released = false;
            // A launch bar that is down keeps the nose gear out.
            return lever_down || self.launch_bar > 0.0 && deployed > 0.0;
        }
        self.released |= lever_down && (!spec.gear_release || panel.on(Switch::GearRelease));
        deployed > 0.0 || self.released
    }

    /// Moves the launch bar. It only comes down with the wheels on the ground.
    pub fn step_launch_bar(&mut self, panel: &Panel, on_wheels: bool, dt_s: f64) {
        let down = panel.on(Switch::LaunchBar) && (on_wheels || self.launch_bar > 0.0);
        let way = if down { dt_s } else { -dt_s };
        self.launch_bar = (self.launch_bar + way / BAR_S).clamp(0.0, 1.0);
    }

    /// Whether the brake pedals reach the brakes: each channel of the jets
    /// that have two hangs on its own bus.
    pub fn brakes_obey(spec: &HydraulicsSpec, panel: &Panel, electrics: &Electrics) -> bool {
        spec.brake_channels.is_none_or(|(first, second)| {
            electrics.live(if panel.on(Switch::BrakeChannel) {
                second
            } else {
                first
            })
        })
    }

    /// Uses of the brakes that the accumulator still holds.
    pub fn brake_uses_left(&self, spec: &HydraulicsSpec) -> u8 {
        spec.brake_uses.saturating_sub(self.brakes_used)
    }

    /// Whether this main tyre has burst.
    pub fn tyre_burst(&self, side: usize) -> bool {
        self.tyres.get(side).is_some_and(|w| *w >= 1.0)
    }

    /// What the main wheels get while the pedals stand at `pedals`.
    pub fn brake(
        &mut self,
        spec: &SystemsSpec,
        (panel, electrics): (&Panel, &Electrics),
        pedals: [f64; 2],
        (speed_mps, on_wheels): (f64, bool),
        dt_s: f64,
    ) -> [Wheel; 2] {
        let hydraulics = &spec.hydraulics;
        let obey = Self::brakes_obey(hydraulics, panel, electrics);
        let pressed = obey && pedals.iter().any(|p| *p > PEDAL);
        let works = if self.moves(hydraulics, Consumer::Brakes) {
            self.braking = pressed;
            obey
        } else {
            if pressed && !self.braking && self.brake_uses_left(hydraulics) > 0 {
                self.brakes_used += 1;
                self.braking = true;
            }
            self.braking &= pressed;
            self.braking
        };
        let mut wheels = pedals.map(|p| Wheel::braked(if works { p } else { 0.0 }));
        let skids = panel.on(Switch::AntiSkid) && on_wheels && speed_mps > LOCK_MPS;
        for (wheel, wear) in wheels.iter_mut().zip(&mut self.tyres) {
            if skids && wheel.brake > LOCK_PEDAL {
                *wear = (*wear + dt_s / TYRE_S).min(1.0);
                wheel.grip = LOCKED_GRIP;
            }
            if *wear >= 1.0 {
                wheel.grip = BURST_GRIP;
                wheel.roll = BURST_ROLL;
            }
        }
        wheels
    }
}
