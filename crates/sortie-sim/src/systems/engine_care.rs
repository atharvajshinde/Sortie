//! What stands between throttle and engine: its digital control and the backup
//! for it, compressor stalls, anti-ice, and the fire in its bay.

use super::SystemsState;
use super::air::ANTI_ICE_OFF;
use super::panel::{Panel, Switch};
use super::spec::Device;

/// Thrust left on the backup control (estimated).
const BACKUP_SHARE: f64 = 0.90;
/// On the backup the compressor stalls above this angle of attack, below this
/// speed, when the throttle opens faster than this (estimated).
const STALL_ALPHA_RAD: f64 = 0.35;
const STALL_MPS: f64 = 150.0;
const STALL_PER_S: f64 = 0.4;
/// Seconds a stall lasts, and the thrust left meanwhile (estimated).
const STALL_S: f64 = 3.0;
const STALL_SHARE: f64 = 0.10;
/// Throttle that resets the afterburner after a stall.
const IDLE: f64 = 0.05;
/// Thrust that a fully iced inlet takes (estimated).
const ICE_TAKES: f64 = 0.45;
/// Thrust won by not bleeding hot air for the inlet (estimated).
const NO_BLEED: f64 = 1.01;
/// Thrust with the F-16C's MAX PWR switch, in full afterburner above this Mach
/// number (estimated).
const MAX_POWER: f64 = 1.03;
const MAX_POWER_MACH: f64 = 1.1;
/// Seconds after which a fire without fuel dies (estimated).
const STARVED_S: f64 = 15.0;
/// Seconds that the extinguisher blows (estimated).
const BOTTLE_S: f64 = 5.0;
/// Seconds after which a fire has eaten the hydraulic lines beside it
/// (estimated).
const LINES_S: f64 = 10.0;

/// Live state of what looks after the engines.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EngineCare {
    /// Runs on the backup of its digital control.
    pub backup: [bool; 2],
    /// Seconds that a compressor stall still lasts.
    pub(super) stall_s: [f64; 2],
    /// The afterburner stays off after a stall until it is reset.
    pub burner_locked: [bool; 2],
    /// Throttle of the step before.
    throttle: Option<f64>,
    /// The pilot has cut the fuel to this engine.
    pub(super) fuel_cut: [bool; 2],
    /// The extinguisher has been used.
    pub bottle_used: bool,
    /// Seconds that it still blows.
    pub(super) bottle_s: f64,
    /// Seconds that the fire burns, and burns without fuel.
    pub(super) fire_s: f64,
    pub(super) starved_s: f64,
}

/// What a fire does in one step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fire {
    /// It goes on.
    Burns,
    /// It has just eaten the lines nearby.
    CutsLines,
    /// It is out.
    Out,
}

/// How an engine is run in one step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Demand {
    /// The afterburner may light.
    pub burner: bool,
    /// Share of the thrust that comes out.
    pub share: f64,
}

impl EngineCare {
    /// Whether the compressor of this engine stalls.
    pub fn stalled(&self, side: usize) -> bool {
        self.stall_s[side.min(1)] > 0.0
    }

    /// Lets the fire beside the engine on `side` burn for one step. The bottle
    /// smothers it only once its fuel is cut.
    pub(crate) fn burn(&mut self, side: usize, dt_s: f64) -> Fire {
        let before_s = self.fire_s;
        self.fire_s += dt_s;
        if self.fuel_cut[side.min(1)] {
            self.starved_s += dt_s;
            if self.bottle_s > 0.0 || self.starved_s >= STARVED_S {
                (self.fire_s, self.starved_s) = (0.0, 0.0);
                return Fire::Out;
            }
        } else {
            self.starved_s = 0.0;
        }
        if before_s < LINES_S && self.fire_s >= LINES_S {
            return Fire::CutsLines;
        }
        Fire::Burns
    }
}

impl SystemsState {
    /// Follows the switches of the engines for one step.
    pub(crate) fn step_care(
        &mut self,
        panel: &Panel,
        throttle: f64,
        (alpha_rad, tas_mps): (f64, f64),
        dt_s: f64,
    ) {
        let controlled = self.electrics.powers(Device::EngineControl);
        let care = &mut self.care;
        let opens = throttle - care.throttle.unwrap_or(throttle) > STALL_PER_S * dt_s;
        care.throttle = Some(throttle);
        care.bottle_s = (care.bottle_s - dt_s).max(0.0);
        if panel.at(Switch::FireExtinguisher) == 1 && !care.bottle_used {
            (care.bottle_used, care.bottle_s) = (true, BOTTLE_S);
        }
        let upset = alpha_rad > STALL_ALPHA_RAD && tas_mps < STALL_MPS && opens;
        for side in 0..2 {
            care.fuel_cut[side] = !panel.fuel(side) || panel.on(Switch::EngineFuel);
            care.backup[side] = !controlled || panel.on(Switch::engine_control(side));
            care.stall_s[side] = (care.stall_s[side] - dt_s).max(0.0);
            if care.backup[side] && upset {
                care.stall_s[side] = STALL_S;
                care.burner_locked[side] = true;
            }
            // Idle does it too, for the jets without the switch.
            let reset = panel.on(Switch::AfterburnerReset) || throttle < IDLE;
            care.burner_locked[side] &= !reset || care.stall_s[side] > 0.0;
        }
    }

    /// What the engine on this side makes of the throttle.
    pub(crate) fn demand(&self, panel: &Panel, side: usize, throttle: f64, mach: f64) -> Demand {
        let care = &self.care;
        let mut share = 1.0 - ICE_TAKES * self.air.engine_ice[side];
        if care.backup[side] {
            share *= BACKUP_SHARE;
        }
        if care.stalled(side) {
            share *= STALL_SHARE;
        }
        if panel.at(Switch::anti_ice(side)) == ANTI_ICE_OFF {
            share *= NO_BLEED;
        }
        if panel.on(Switch::EngineMaxPower) && throttle > 0.99 && mach > MAX_POWER_MACH {
            share *= MAX_POWER;
        }
        Demand {
            burner: !care.backup[side] && !care.burner_locked[side],
            share,
        }
    }
}
