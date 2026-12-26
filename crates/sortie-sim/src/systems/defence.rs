//! Warning receiver, missile warning, dispenser and jammer of the player's jet.
//!
//! ESTIMATED: every figure in this file.

use super::electrics::Electrics;
use super::panel::{Panel, Switch};
use super::spec::{DefenceSpec, Device};

/// Pause between the bundles of one program.
const BURST_PAUSE_S: f64 = 0.4;
/// Pause between programs that the dispenser starts by itself.
const PROGRAM_PAUSE_S: f64 = 3.0;
/// The missile warning sees the flame of a motor from so far, m.
pub(crate) const FLAME_SEEN_M: f64 = 8_000.0;

/// What the dispenser is asked to do, as [`Switch::DispenserMode`] says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DispenserMode {
    /// Off.
    Off,
    /// Ready, but releases nothing.
    Standby,
    /// One program for each press.
    #[default]
    Manual,
    /// One press, and it goes on while a missile comes.
    Semi,
    /// It starts by itself when a missile comes.
    Auto,
}

/// What the jammer does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum JammerState {
    /// Off, or the jet has none.
    #[default]
    Off,
    /// It warms up.
    Warming,
    /// Ready and silent.
    Standby,
    /// Ready, and answers when it is followed.
    Listening,
    /// It covers the jet with noise.
    Sending,
}

/// What leaves the dispenser in one step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Release {
    pub flare: bool,
    pub chaff: bool,
}

/// What is known of the danger in one step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Danger {
    /// A radar follows the jet.
    pub followed: bool,
    /// A missile comes that a sensor of the jet has noticed.
    pub missile: bool,
}

/// All that protects the player's jet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Defence {
    /// The warning receiver works.
    pub hears: bool,
    /// It tells of launches.
    pub tells_launch: bool,
    /// The sensor for the flames of missiles works.
    pub sees_flames: bool,
    /// It shows ships.
    pub shows_ships: bool,
    /// The worst that it hears: 0 nothing, 1 a search, 2 a radar that follows
    /// the jet, 3 a missile.
    pub heard: u8,
    /// It moves symbols apart that cover each other.
    pub apart: bool,
    /// The dispenser.
    pub dispenser: DispenserMode,
    /// The jammer.
    pub jammer: JammerState,
    /// Strength of its noise, `0.0..=1.0`.
    pub noise: f64,
    warm_s: f64,
    bundles_left: u8,
    pause_s: f64,
    consent: bool,
    pressed: [bool; 2],
}

impl Default for Defence {
    fn default() -> Self {
        Self {
            hears: true,
            tells_launch: true,
            sees_flames: false,
            shows_ships: true,
            heard: 0,
            apart: false,
            dispenser: DispenserMode::Manual,
            jammer: JammerState::Off,
            noise: 0.0,
            warm_s: 0.0,
            bundles_left: 0,
            pause_s: 0.0,
            consent: false,
            pressed: [false; 2],
        }
    }
}

impl Defence {
    /// One step. `press` asks for a program.
    pub(crate) fn step(
        &mut self,
        panel: &Panel,
        electrics: &Electrics,
        spec: &DefenceSpec,
        (press, danger, on_wheels): (bool, Danger, bool),
        dt_s: f64,
    ) -> Release {
        let powered = electrics.powers(Device::Defence);
        self.hears = powered && !panel.on(Switch::RwrPower);
        self.tells_launch = !panel.on(Switch::LaunchWarning);
        self.sees_flames = powered && spec.missile_warning && !panel.on(Switch::MissileWarning);
        for (i, s) in [Switch::RwrShip, Switch::RwrSeparate]
            .into_iter()
            .enumerate()
        {
            let now = panel.on(s);
            if now && !self.pressed[i] {
                let v = if i == 0 {
                    &mut self.shows_ships
                } else {
                    &mut self.apart
                };
                *v = !*v;
            }
            self.pressed[i] = now;
        }
        self.step_jammer(panel, spec, (powered, danger, on_wheels), dt_s);
        self.dispense(panel, (powered, press, danger, on_wheels), dt_s)
    }

    fn step_jammer(
        &mut self,
        panel: &Panel,
        spec: &DefenceSpec,
        (powered, danger, on_wheels): (bool, Danger, bool),
        dt_s: f64,
    ) {
        let mode = panel.at(Switch::JammerMode);
        let on = panel.on(Switch::JammerPower) || mode > 0;
        let Some(warm_up_s) = spec.jammer_warm_s.filter(|_| powered && on) else {
            (self.jammer, self.warm_s, self.noise) = (JammerState::Off, 0.0, 0.0);
            return;
        };
        self.warm_s += dt_s;
        if self.warm_s < warm_up_s {
            (self.jammer, self.noise) = (JammerState::Warming, 0.0);
            return;
        }
        let always = mode == 3 || panel.on(Switch::JammerEnable) || panel.on(Switch::JammerSet);
        // A set with a switch for its power alone answers by itself.
        let answers = mode == 2 || (panel.on(Switch::JammerPower) && mode == 0);
        // One that listens closely answers a radar that follows the jet; one
        // turned down waits for the missile.
        let hears = danger.missile || danger.followed && panel.knob(Switch::JammerReceive) >= 0.5;
        // On the ground it would harm the ground crew.
        let sends = !on_wheels && !panel.on(Switch::EmissionSilent) && (always || answers && hears);
        self.jammer = if sends {
            JammerState::Sending
        } else if answers || always {
            JammerState::Listening
        } else {
            JammerState::Standby
        };
        if !sends && panel.on(Switch::JammerStandby) {
            // Not kept warm, it needs a while again.
            self.warm_s = self.warm_s.min(warm_up_s + 60.0) - 2.0 * dt_s;
        }
        self.noise = if sends {
            f64::from(panel.knob(Switch::JammerTransmit))
        } else {
            0.0
        };
    }

    fn dispense(
        &mut self,
        panel: &Panel,
        (powered, press, danger, on_wheels): (bool, bool, Danger, bool),
        dt_s: f64,
    ) -> Release {
        self.dispenser = match panel.at(Switch::DispenserMode) {
            _ if !powered || panel.on(Switch::DispenserPower) => DispenserMode::Off,
            0 => DispenserMode::Off,
            1 => DispenserMode::Standby,
            2 => DispenserMode::Manual,
            3 => DispenserMode::Semi,
            _ => DispenserMode::Auto,
        };
        self.pause_s = (self.pause_s - dt_s).max(0.0);
        if matches!(self.dispenser, DispenserMode::Off | DispenserMode::Standby) || on_wheels {
            (self.bundles_left, self.consent) = (0, false);
            return Release::default();
        }
        self.consent = danger.missile && (self.consent || press);
        let alone = danger.missile
            && match self.dispenser {
                DispenserMode::Auto => true,
                DispenserMode::Semi => self.consent,
                _ => false,
            };
        let program = [1, 2, 4][usize::from(panel.at(Switch::DispenserProgram).min(2))];
        let mut now = false;
        if press {
            // The first bundle leaves at once.
            (self.bundles_left, now) = (program, true);
        } else if self.bundles_left > 0 {
            now = self.pause_s <= 0.0;
        } else if alone && self.pause_s <= 0.0 {
            (self.bundles_left, now) = (program, true);
        }
        if !now {
            return Release::default();
        }
        self.bundles_left -= 1;
        self.pause_s = if self.bundles_left > 0 {
            BURST_PAUSE_S
        } else {
            PROGRAM_PAUSE_S
        };
        let load = panel.at(Switch::DispenserLoad);
        Release {
            flare: load != 2,
            chaff: load != 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SIM_DT_S;
    use crate::systems::Panel;

    const QUIET: Danger = Danger {
        followed: false,
        missile: false,
    };
    const FOLLOWED: Danger = Danger {
        followed: true,
        missile: false,
    };
    const MISSILE: Danger = Danger {
        followed: true,
        missile: true,
    };

    struct Bench {
        panel: Panel,
        electrics: Electrics,
        spec: DefenceSpec,
        d: Defence,
    }

    impl Bench {
        fn new(set: &[(Switch, u8)]) -> Self {
            let mut panel = Panel::default();
            for (s, at) in set {
                panel.set(*s, *at);
            }
            Self {
                panel,
                electrics: Electrics::default(),
                spec: DefenceSpec {
                    jammer_warm_s: Some(2.0),
                    missile_warning: true,
                    origin: None,
                },
                d: Defence::default(),
            }
        }

        /// Flares and bundles of chaff that leave in this time. The first step
        /// presses the button or not.
        fn run(&mut self, press: bool, danger: Danger, wheels: bool, seconds: f64) -> [usize; 2] {
            let mut out = [0; 2];
            for i in 0..(seconds / SIM_DT_S) as usize {
                let now = (press && i == 0, danger, wheels);
                let r = (self.d).step(&self.panel, &self.electrics, &self.spec, now, SIM_DT_S);
                out[0] += usize::from(r.flare);
                out[1] += usize::from(r.chaff);
            }
            out
        }
    }

    #[test]
    fn the_program_the_load_and_the_power_decide_what_a_press_releases() {
        let press = |set: &[(Switch, u8)]| Bench::new(set).run(true, QUIET, false, 5.0);
        assert_eq!(press(&[]), [1, 1]);
        assert_eq!(press(&[(Switch::DispenserProgram, 1)]), [2, 2]);
        assert_eq!(press(&[(Switch::DispenserProgram, 2)]), [4, 4]);
        assert_eq!(press(&[(Switch::DispenserLoad, 1)]), [1, 0]);
        assert_eq!(press(&[(Switch::DispenserLoad, 2)]), [0, 1]);
        assert_eq!(press(&[(Switch::DispenserPower, 1)]), [0, 0]);
        assert_eq!(press(&[(Switch::DispenserMode, 0)]), [0, 0]);
        assert_eq!(press(&[(Switch::DispenserMode, 1)]), [0, 0]);
        assert_eq!(
            Bench::new(&[]).run(true, QUIET, true, 1.0),
            [0, 0],
            "wheels"
        );
    }

    #[test]
    fn it_answers_a_missile_by_itself_as_far_as_its_mode_allows() {
        let run = |mode, press| {
            let mut b = Bench::new(&[(Switch::DispenserMode, mode)]);
            assert_eq!(b.run(false, FOLLOWED, false, 5.0), [0, 0]);
            b.run(press, MISSILE, false, 7.0)[0]
        };
        assert_eq!((run(2, false), run(2, true)), (0, 1));
        assert_eq!((run(3, false), run(3, true)), (0, 3));
        assert_eq!(run(4, false), 3);
    }

    #[test]
    fn the_warning_receiver_has_a_switch_for_each_of_its_duties() {
        let mut b = Bench::new(&[]);
        b.run(false, QUIET, false, 0.1);
        assert!(b.d.hears && b.d.tells_launch && b.d.sees_flames);
        assert!(b.d.shows_ships && !b.d.apart);
        for s in [
            Switch::RwrPower,
            Switch::LaunchWarning,
            Switch::MissileWarning,
        ] {
            b.panel.set(s, 1);
        }
        b.panel.set(Switch::RwrShip, 1);
        b.panel.set(Switch::RwrSeparate, 1);
        // Held for a while, a button counts once.
        b.run(false, QUIET, false, 0.5);
        assert!(!b.d.hears && !b.d.tells_launch && !b.d.sees_flames);
        assert!(!b.d.shows_ships && b.d.apart);
        b.spec.missile_warning = false;
        b.panel.set(Switch::MissileWarning, 0);
        b.run(false, QUIET, false, 0.1);
        assert!(!b.d.sees_flames, "a jet without the sensor");
    }

    #[test]
    fn the_jammer_warms_up_and_answers_as_its_controls_say() {
        let after = |set: &[(Switch, u8)], danger, wheels| {
            let mut b = Bench::new(set);
            b.run(false, danger, wheels, 1.0);
            let early = b.d.jammer;
            b.run(false, danger, wheels, 1.5);
            (early, b.d.jammer)
        };
        use JammerState::{Listening, Off, Sending, Standby, Warming};
        let on = (Switch::JammerPower, 1);
        assert_eq!(after(&[], MISSILE, false), (Off, Off));
        assert_eq!(after(&[on], QUIET, false), (Warming, Listening));
        assert_eq!(after(&[on], FOLLOWED, false), (Warming, Sending));
        assert_eq!(after(&[on], MISSILE, true).1, Listening, "on the wheels");
        for always in [
            (Switch::JammerMode, 3),
            (Switch::JammerEnable, 1),
            (Switch::JammerSet, 1),
        ] {
            assert_eq!(after(&[on, always], QUIET, false).1, Sending, "{always:?}");
        }
        let mode = |m| (Switch::JammerMode, m);
        assert_eq!(after(&[mode(1)], MISSILE, false).1, Standby);
        assert_eq!(after(&[mode(2)], FOLLOWED, false).1, Sending);
        let silent = (Switch::EmissionSilent, 1);
        assert_eq!(after(&[on, silent], MISSILE, false).1, Listening);
        // Turned down, its receiver waits for the missile.
        let deaf = (Switch::JammerReceive, 0);
        assert_eq!(after(&[on, deaf], FOLLOWED, false).1, Listening);
        assert_eq!(after(&[on, deaf], MISSILE, false).1, Sending);
    }

    #[test]
    fn its_knobs_set_how_loud_it_is_and_whether_it_stays_warm() {
        let on = (Switch::JammerPower, 1);
        let mut b = Bench::new(&[on]);
        b.run(false, MISSILE, false, 3.0);
        assert!((b.d.noise - 1.0).abs() < 1e-6);
        b.panel.set(Switch::JammerTransmit, 0);
        b.run(false, MISSILE, false, 0.1);
        assert_eq!(b.d.noise, 0.0);
        b.panel.set(Switch::JammerStandby, 1);
        b.run(false, QUIET, false, 6.0);
        assert_eq!(b.d.jammer, JammerState::Warming);
        b.spec.jammer_warm_s = None;
        b.run(false, MISSILE, false, 3.0);
        assert_eq!(b.d.jammer, JammerState::Off, "a jet without one");
    }
}
