//! Everything a jet sounds of on the ground before its engine drowns it:
//! starter, light-off, avionics and hydraulics.
//!
//! The engine itself is `jet.rs`; this voice adds what turns or lights it. It
//! runs live, so that all pitches follow the speeds they are given.
//!
//! ESTIMATED: pitches, gains and times, except the 400 Hz of aircraft
//! electrical power (MIL-STD-704).

use std::f32::consts::TAU;

use sortie_core::rng::SplitMix64;

use crate::jet::Filter;

/// Plain values behind the sounds. All zero is silence.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StartControls {
    /// Core speed of the engine, `0..=1`.
    pub core_rpm: f32,
    /// The starter turns the engine.
    pub starter: bool,
    /// Fuel burns in the engine. The change to true is the light-off.
    pub burning: bool,
    /// The avionics have power: fans and transformers run.
    pub avionics: bool,
    /// Pressure that the hydraulic pump holds, `0..=1`.
    pub hydraulics: f32,
    /// Speed of a small turbine on board, `0..=1`: auxiliary power unit, jet
    /// fuel starter or emergency power unit.
    pub unit: f32,
    /// The electric fuel pumps run.
    pub pumps: bool,
    /// Air blows into the cabin.
    pub cabin_air: bool,
    /// How hard the pump works beyond that, `0..=1`: controls that move.
    pub hydraulic_flow: f32,
}

/// Mesh tone of the starter's gears with the engine at rest, and what the
/// whole range of core speed adds, Hz.
const STARTER_HZ: (f32, f32) = (430.0, 3_400.0);
/// Core speed above which the starter lets go in any case.
const STARTER_OUT: f32 = 0.62;
/// Tone of the pump's pistons at full core speed, Hz: nine pistons at some
/// 5,200 rpm. At idle it keeps clear of the 400 Hz hum, with which it would
/// beat.
const PUMP_HZ: f32 = 780.0;
/// Mains hum: aircraft run on 400 Hz.
const MAINS_HZ: f32 = 400.0;
/// Blade tone of the cooling fans at full speed, Hz.
const FAN_HZ: f32 = 1_040.0;
/// Whine of the small turbine at full speed, Hz, and the pitch of the fuel
/// pumps.
const UNIT_HZ: f32 = 2_350.0;
const FUEL_PUMP_HZ: f32 = 187.0;
/// Samples between two changes of filters and pitches.
const CONTROL_SAMPLES: u32 = 32;

/// How much of each sound is left outside the cockpit.
const OUTSIDE_AVIONICS: f32 = 0.05;
const OUTSIDE_STARTER: f32 = 1.5;

/// Loudnesses that change every [`CONTROL_SAMPLES`].
#[derive(Debug, Clone, Copy, Default)]
struct Levels {
    starter: f32,
    starter_step: f32,
    air: f32,
    hum: f32,
    fans: f32,
    fan_step: f32,
    pump: f32,
    pump_step: f32,
    rumble: f32,
    unit: f32,
    unit_step: f32,
    fuel: f32,
    vents: f32,
}

/// The voice.
#[derive(Debug, Clone)]
pub struct StartVoice {
    rate: f32,
    rng: SplitMix64,
    target: StartControls,
    audible: f32,
    inside: f32,
    master: f32,
    cockpit: f32,
    until_control: u32,
    levels: Levels,
    /// Speeds and strengths that come and go in their own time.
    core: f32,
    starter: f32,
    fans: f32,
    mains: f32,
    pump: f32,
    flow: f32,
    was_burning: bool,
    /// What is left of the light-off's thump and of its rumble.
    thump: f32,
    rumble: f32,
    thump_phase: f32,
    starter_phase: f32,
    fan_phase: f32,
    pump_phase: f32,
    mains_phase: f32,
    /// Turbine, fuel pumps and cabin air, and how each stands.
    unit: f32,
    fuel: f32,
    vents: f32,
    unit_phase: f32,
    fuel_phase: f32,
    waver: f32,
    air: Filter,
    fan_air: Filter,
    low: Filter,
    vent_air: Filter,
}

impl StartVoice {
    /// A silent voice for this output rate.
    pub fn new(rate_hz: f64) -> Self {
        let rate = rate_hz as f32;
        let mut v = Self {
            rate,
            rng: SplitMix64::new(0x57A2_7E20),
            target: StartControls::default(),
            audible: 0.0,
            inside: 0.0,
            master: 0.0,
            cockpit: 0.0,
            until_control: 0,
            levels: Levels::default(),
            core: 0.0,
            starter: 0.0,
            fans: 0.0,
            mains: 0.0,
            pump: 0.0,
            flow: 0.0,
            was_burning: false,
            thump: 0.0,
            rumble: 0.0,
            thump_phase: 0.0,
            starter_phase: 0.0,
            fan_phase: 0.0,
            pump_phase: 0.0,
            mains_phase: 0.0,
            unit: 0.0,
            fuel: 0.0,
            vents: 0.0,
            unit_phase: 0.0,
            fuel_phase: 0.0,
            waver: 0.0,
            air: Filter::default(),
            fan_air: Filter::default(),
            low: Filter::default(),
            vent_air: Filter::default(),
        };
        v.vent_air.tune(900.0, 0.5, rate);
        v.fan_air.tune(1_500.0, 0.6, rate);
        v.low.tune(70.0, 0.6, rate);
        v
    }

    /// New values, and whether they are heard, from inside the cockpit or not.
    pub fn set(&mut self, c: StartControls, audible: bool, in_cockpit: bool) {
        self.audible = f32::from(u8::from(audible));
        self.inside = f32::from(u8::from(in_cockpit));
        if self.master < 1e-4 {
            // What already runs does not start again when it is first heard.
            self.core = c.core_rpm;
            self.starter = f32::from(u8::from(c.starter));
            self.fans = f32::from(u8::from(c.avionics));
            self.mains = self.fans;
            self.pump = c.hydraulics;
            self.unit = c.unit;
            self.fuel = f32::from(u8::from(c.pumps));
            self.vents = f32::from(u8::from(c.cabin_air));
            self.was_burning = c.burning;
            self.cockpit = self.inside;
        }
        self.target = c;
    }

    fn noise(&mut self) -> f32 {
        self.rng.next_f32() * 2.0 - 1.0
    }

    fn update_controls(&mut self) {
        let dt = CONTROL_SAMPLES as f32 / self.rate;
        let ease = |now: &mut f32, goal: f32, seconds: f32| {
            *now += (goal - *now) * (1.0 - (-dt / seconds).exp());
        };
        let c = self.target;
        let on = |b: bool| f32::from(u8::from(b));
        ease(&mut self.core, c.core_rpm.clamp(0.0, 1.05), 0.03);
        let turning = c.starter && self.core < STARTER_OUT;
        ease(
            &mut self.starter,
            on(turning),
            if turning { 0.5 } else { 0.9 },
        );
        // Fans take seconds to run up and longer to run down; the hum of the
        // transformers follows the power at once.
        ease(
            &mut self.fans,
            on(c.avionics),
            if c.avionics { 1.1 } else { 1.8 },
        );
        ease(
            &mut self.mains,
            on(c.avionics),
            if c.avionics { 0.12 } else { 0.05 },
        );
        ease(&mut self.pump, c.hydraulics.clamp(0.0, 1.0), 0.25);
        ease(&mut self.unit, c.unit.clamp(0.0, 1.0), 0.4);
        ease(&mut self.fuel, on(c.pumps), 0.15);
        ease(&mut self.vents, on(c.cabin_air), 0.8);
        ease(&mut self.flow, c.hydraulic_flow.clamp(0.0, 1.0), 0.06);
        ease(&mut self.cockpit, self.inside, 0.03);
        self.waver += (self.noise() - self.waver) * (dt * 5.0).min(1.0);

        if c.burning && !self.was_burning {
            self.thump = 1.0;
            self.rumble = 1.0;
            self.thump_phase = 0.0;
        }
        self.was_burning = c.burning;
        self.thump *= (-dt / 0.22).exp();
        // The flame settles; if it goes out the rumble goes with it.
        self.rumble *= (-dt / if c.burning { 2.6 } else { 0.2 }).exp();

        let mix = |outside: f32, inside: f32| outside + (inside - outside) * self.cockpit;
        let wobble = 1.0 + 0.006 * self.waver;
        // The starter's own turbine runs down after it lets go.
        let (rest, range) = STARTER_HZ;
        let spin = if turning {
            1.0
        } else {
            0.35 + 0.65 * self.starter
        };
        let starter_hz = (rest + range * self.core) * spin * wobble;
        let starter = self.starter.powi(2) * mix(OUTSIDE_STARTER, 1.0);
        let avionics = mix(OUTSIDE_AVIONICS, 1.0);
        let pump_turns = (self.core / 0.6).min(1.0);
        self.levels = Levels {
            starter: 0.055 * starter,
            starter_step: starter_hz / self.rate,
            air: 0.10 * starter,
            hum: 0.006 * self.mains * avionics,
            fans: self.fans.powi(2) * avionics,
            fan_step: FAN_HZ * self.fans * wobble / self.rate,
            pump: (0.010 + 0.035 * self.flow) * self.pump * pump_turns * mix(0.4, 1.0),
            pump_step: PUMP_HZ * self.core * (1.0 - 0.04 * self.flow) * wobble / self.rate,
            // The turbine sits in the back; of the pumps only the pilot hears.
            unit: 0.022 * self.unit.powi(2) * mix(2.0, 1.0),
            unit_step: UNIT_HZ * self.unit * wobble / self.rate,
            fuel: 0.0035 * self.fuel * avionics,
            vents: 0.022 * self.vents * avionics,
            rumble: 0.55 * self.rumble * mix(1.3, 1.0),
        };
        self.air.tune(700.0 + 2_600.0 * self.core, 0.7, self.rate);
    }

    /// Next sample, the same for both ears.
    pub fn next_sample(&mut self) -> f32 {
        self.master += (self.audible - self.master) / (0.02 * self.rate);
        if self.audible == 0.0 && self.master < 1e-4 {
            self.master = 0.0;
            return 0.0;
        }
        if self.until_control == 0 {
            self.update_controls();
            self.until_control = CONTROL_SAMPLES;
        }
        self.until_control -= 1;
        let l = self.levels;
        let wave = |phase: &mut f32, step: f32| {
            *phase = (*phase + step).fract();
            TAU * *phase
        };
        let mut out = 0.0;
        if l.starter > 1e-5 {
            let p = wave(&mut self.starter_phase, l.starter_step);
            // Gears: a tone, its octave and a side tone from the shaft.
            out += l.starter * (p.sin() + 0.45 * (2.0 * p).sin() + 0.25 * (3.0 * p).sin());
            let white = self.noise();
            out += l.air * self.air.run(white).1;
        }
        if l.hum > 1e-5 {
            let p = wave(&mut self.mains_phase, MAINS_HZ / self.rate);
            out += l.hum * (p.sin() + 0.5 * (2.0 * p).sin() + 0.2 * (3.0 * p).sin());
        }
        if l.fans > 1e-5 {
            let p = wave(&mut self.fan_phase, l.fan_step);
            let white = self.noise();
            out += l.fans * (0.006 * p.sin() + 0.050 * self.fan_air.run(white).1);
        }
        if l.unit > 1e-5 {
            let p = wave(&mut self.unit_phase, l.unit_step);
            out += l.unit * (p.sin() + 0.3 * (2.0 * p).sin() + 0.2 * (0.5 * p).sin());
        }
        if l.fuel > 1e-5 {
            let p = wave(&mut self.fuel_phase, FUEL_PUMP_HZ / self.rate);
            out += l.fuel * (p.sin() + 0.6 * (3.0 * p).sin());
        }
        if l.vents > 1e-5 {
            let white = self.noise();
            out += l.vents * self.vent_air.run(white).1;
        }
        if l.pump > 1e-5 {
            let p = wave(&mut self.pump_phase, l.pump_step);
            out += l.pump * (p.sin() + 0.6 * (2.0 * p).sin() + 0.35 * (4.0 * p).sin());
        }
        if l.rumble > 1e-4 {
            let white = self.noise();
            out += l.rumble * (0.7 + 0.6 * self.waver.abs()) * self.low.run(white).1;
            let p = wave(
                &mut self.thump_phase,
                (34.0 + 22.0 * self.thump) / self.rate,
            );
            // It swells within a tenth of a second instead of banging.
            out += 0.34 * self.thump * (1.0 - self.thump).powf(0.5) * p.sin();
        }
        out * self.master
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 44_100.0;

    fn hear(v: &mut StartVoice, c: StartControls, seconds: f32) -> Vec<f32> {
        v.set(c, true, true);
        (0..(seconds * RATE) as usize)
            .map(|_| v.next_sample())
            .collect()
    }

    fn rms(s: &[f32]) -> f32 {
        (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt()
    }

    /// Strength of one pitch.
    fn tone(s: &[f32], hz: f32) -> f32 {
        let (mut re, mut im) = (0.0_f64, 0.0_f64);
        for (i, x) in s.iter().enumerate() {
            let a = std::f64::consts::TAU * f64::from(hz) * i as f64 / f64::from(RATE);
            re += f64::from(*x) * a.cos();
            im += f64::from(*x) * a.sin();
        }
        (2.0 * re.hypot(im) / s.len() as f64) as f32
    }

    /// The loudest pitch between two, in steps of 10 Hz.
    fn loudest_hz(s: &[f32], from: usize, to: usize) -> f32 {
        (from / 10..=to / 10)
            .map(|k| 10.0 * k as f32)
            .max_by(|a, b| tone(s, *a).total_cmp(&tone(s, *b)))
            .unwrap_or(0.0)
    }

    /// Awake but with nothing running.
    fn quiet() -> StartVoice {
        let mut v = StartVoice::new(f64::from(RATE));
        hear(&mut v, StartControls::default(), 0.2);
        v
    }

    #[test]
    fn nothing_runs_nothing_sounds() {
        let mut v = quiet();
        let s = hear(&mut v, StartControls::default(), 0.5);
        assert!(s.iter().all(|x| x.abs() < 1e-6));
    }

    #[test]
    fn the_starter_whines_higher_as_the_core_speeds_up() {
        let mut v = quiet();
        let turning = |core_rpm| StartControls {
            starter: true,
            core_rpm,
            ..StartControls::default()
        };
        hear(&mut v, turning(0.05), 2.0);
        let slow = hear(&mut v, turning(0.05), 0.5);
        hear(&mut v, turning(0.25), 0.5);
        let fast = hear(&mut v, turning(0.25), 0.5);
        let (a, b) = (loudest_hz(&slow, 300, 2_500), loudest_hz(&fast, 300, 2_500));
        assert!((a - 600.0).abs() < 25.0, "{a}");
        assert!((b - 1_280.0).abs() < 40.0, "{b}");
        // It fades once it is switched off.
        hear(&mut v, StartControls::default(), 3.0);
        let after = hear(&mut v, StartControls::default(), 0.5);
        assert!(rms(&after) < 0.02 * rms(&fast));
    }

    #[test]
    fn the_flame_lights_once_with_a_low_swell() {
        let mut v = quiet();
        let lit = StartControls {
            core_rpm: 0.2,
            burning: true,
            ..StartControls::default()
        };
        let first = hear(&mut v, lit, 0.6);
        assert!(rms(&first) > 0.03, "{}", rms(&first));
        let low: f32 = (3..9).map(|k| tone(&first, 10.0 * k as f32)).sum();
        let high: f32 = (30..36).map(|k| tone(&first, 10.0 * k as f32)).sum();
        assert!(low > 5.0 * high, "{low} {high}");
        // No pop at the first instant.
        assert!(first[..40].iter().all(|x| x.abs() < 0.03));
        hear(&mut v, lit, 12.0);
        assert!(rms(&hear(&mut v, lit, 0.5)) < 0.05 * rms(&first));
        // An engine that already burns when it is first heard stays calm.
        let mut later = StartVoice::new(f64::from(RATE));
        assert!(rms(&hear(&mut later, lit, 0.5)) < 1e-4);
    }

    #[test]
    fn avionics_hum_at_400_hz_and_their_fans_run_up_and_down() {
        let mut v = quiet();
        let on = StartControls {
            avionics: true,
            ..StartControls::default()
        };
        let early = hear(&mut v, on, 0.5);
        hear(&mut v, on, 4.0);
        let steady = hear(&mut v, on, 0.5);
        assert!(tone(&steady, 400.0) > 8.0 * tone(&steady, 460.0));
        assert!(rms(&steady) > 1.3 * rms(&early));
        assert!((0.005..0.05).contains(&rms(&steady)), "{}", rms(&steady));
        // The hum goes at once, the fans wind down.
        let off = hear(&mut v, StartControls::default(), 0.5);
        assert!(tone(&off[11_000..], 400.0) < 0.1 * tone(&steady, 400.0));
        assert!(rms(&off[11_000..]) > 0.2 * rms(&steady));
        hear(&mut v, StartControls::default(), 9.0);
        assert!(rms(&hear(&mut v, StartControls::default(), 0.3)) < 1e-3);
    }

    #[test]
    fn the_pump_follows_the_core_and_works_harder_when_controls_move() {
        let mut v = quiet();
        let pumping = |flow| StartControls {
            core_rpm: 0.65,
            hydraulics: 1.0,
            hydraulic_flow: flow,
            ..StartControls::default()
        };
        hear(&mut v, pumping(0.0), 1.5);
        let idle = hear(&mut v, pumping(0.0), 0.5);
        assert!((loudest_hz(&idle, 200, 700) - 507.0).abs() < 15.0);
        hear(&mut v, pumping(1.0), 0.5);
        assert!(rms(&hear(&mut v, pumping(1.0), 0.5)) > 2.5 * rms(&idle));
        // Without a turning engine there is no pump to hear.
        let still = StartControls {
            hydraulics: 1.0,
            ..StartControls::default()
        };
        hear(&mut v, still, 1.0);
        assert!(rms(&hear(&mut v, still, 0.3)) < 1e-3);
    }

    #[test]
    fn sudden_changes_do_not_click() {
        let mut v = quiet();
        let all = StartControls {
            core_rpm: 0.3,
            starter: true,
            avionics: true,
            hydraulics: 1.0,
            hydraulic_flow: 1.0,
            burning: false,
            unit: 1.0,
            pumps: true,
            cabin_air: true,
        };
        let mut s = hear(&mut v, all, 1.0);
        s.extend(hear(&mut v, StartControls::default(), 1.0));
        s.extend(hear(&mut v, all, 1.0));
        let step = s
            .windows(2)
            .fold(0.0_f32, |m, w| m.max((w[1] - w[0]).abs()));
        assert!(step < 0.06, "{step}");
    }

    #[test]
    fn turbine_pumps_and_cabin_air_are_heard_and_stay_quiet() {
        let level = |c: StartControls| {
            let mut v = quiet();
            hear(&mut v, c, 4.0);
            rms(&hear(&mut v, c, 0.5))
        };
        let none = StartControls::default();
        let unit = level(StartControls { unit: 1.0, ..none });
        assert!((0.008..0.04).contains(&unit), "{unit}");
        assert!(level(StartControls { unit: 0.3, ..none }) < 0.2 * unit);
        let pumps = level(StartControls {
            pumps: true,
            ..none
        });
        assert!((0.001..0.006).contains(&pumps), "{pumps}");
        let vents = level(StartControls {
            cabin_air: true,
            ..none
        });
        assert!((0.002..0.02).contains(&vents), "{vents}");
    }
}
