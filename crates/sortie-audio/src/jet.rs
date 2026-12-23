//! Live F-16C (F110-GE-129) engine and airflow synthesis.
//!
//! Independent layers follow the simulated engine, so pitch and loudness change
//! separately and nothing repeats. Rotor speeds and blade counts are estimates:
//! no public manufacturer figures were found (`docs/engine-sound-plan.md` §5).

use std::f32::consts::{PI, TAU};

use sortie_core::rng::SplitMix64;

/// Estimated full fan speed, revolutions per second (about 8,200 rpm).
const FAN_MAX_HZ: f32 = 137.0;
/// Estimated first-stage fan blade count.
const FAN_BLADES: f32 = 32.0;
/// Estimated full core speed, revolutions per second.
const CORE_MAX_HZ: f32 = 240.0;
/// Estimated blade count behind the audible core whine.
const CORE_BLADES: f32 = 38.0;
/// Core speed fraction at idle.
const N2_IDLE: f32 = 0.60;
/// Samples between filter and pitch updates.
const CONTROL_SAMPLES: u32 = 32;
/// Shaft orders in the fan buzz-saw.
const BUZZ_ORDERS: usize = 12;
const FIRST_BUZZ_ORDER: usize = 4;

/// Engine and flight values that shape the sound.
#[derive(Debug, Clone, Copy, Default)]
pub struct JetControls {
    pub audible: bool,
    pub in_cockpit: bool,
    pub running: bool,
    /// Core speed fraction, 0..=1.
    pub n2: f32,
    /// Afterburner level, 0..=1.
    pub afterburner: f32,
    pub cas_mps: f32,
    /// How much the air tears at the jet, 0..=1: near Mach 1, in hard
    /// turns and at the stall.
    pub rush: f32,
    /// Rumble of the wheels on the ground, 0..=1.
    pub wheels: f32,
    /// The wheels are off the pavement.
    pub soft_ground: bool,
    /// Loss of loudness on the way to the listener, 0..=1.
    pub faded: f32,
    /// Change of pitch as the jet comes or goes: 0 none, 0.5 half as high again.
    pub shift: f32,
}

/// Two-pole state-variable filter, stable while its frequency moves.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Filter {
    g: f32,
    k: f32,
    s1: f32,
    s2: f32,
}

impl Filter {
    pub(crate) fn tune(&mut self, hz: f32, q: f32, rate: f32) {
        self.g = (PI * (hz / rate).clamp(0.0002, 0.45)).tan();
        self.k = 1.0 / q;
    }

    /// Returns (low-pass, band-pass with unit peak gain).
    pub(crate) fn run(&mut self, x: f32) -> (f32, f32) {
        let band = (self.s1 + self.g * (x - self.s2)) / (1.0 + self.g * (self.g + self.k));
        let low = self.s2 + self.g * band;
        self.s1 = 2.0 * band - self.s1;
        self.s2 = 2.0 * low - self.s2;
        (low, band * self.k)
    }
}

/// Filters for one ear. Separate noise per ear gives the roar its width.
#[derive(Debug, Clone, Copy, Default)]
struct Ear {
    roar: Filter,
    roar_high: Filter,
    roar_top: Filter,
    combustion: Filter,
    core: Filter,
    cabin: Filter,
    airflow: Filter,
    vent: Filter,
    wheels: Filter,
}

/// Values recomputed every [`CONTROL_SAMPLES`].
#[derive(Debug, Clone, Copy, Default)]
struct Levels {
    fan_step: f32,
    core_step: f32,
    fan: f32,
    core_whine: f32,
    buzz: f32,
    roar: f32,
    core_noise: f32,
    combustion: f32,
    crackle: f32,
    crackle_chance: f32,
    airflow: f32,
    wheels: f32,
    /// Air conditioning, which lives on air from the engine or the wind.
    vent: f32,
    /// Unevenness of the airflow.
    gusty: f32,
}

/// One continuously running engine voice.
#[derive(Debug, Clone)]
pub struct JetVoice {
    rate: f32,
    rng: SplitMix64,
    target: JetControls,
    now: JetControls,
    master: f32,
    burn: f32,
    cockpit: f32,
    ears: [Ear; 2],
    levels: Levels,
    until_control: u32,
    fan_phase: f32,
    core_phase: f32,
    drift: f32,
    swell: f32,
    rough: Filter,
    shock: f32,
    shock_decay: f32,
    lit: bool,
    thump: f32,
    thump_phase: f32,
}

impl JetVoice {
    pub fn new(rate_hz: f64) -> Self {
        let rate = rate_hz as f32;
        let mut rough = Filter::default();
        rough.tune(38.0, 0.7, rate);
        Self {
            rate,
            rng: SplitMix64::new(0xF110_0129),
            target: JetControls::default(),
            now: JetControls::default(),
            master: 0.0,
            burn: 0.0,
            cockpit: 0.0,
            ears: [Ear::default(); 2],
            levels: Levels::default(),
            until_control: 0,
            fan_phase: 0.0,
            core_phase: 0.0,
            drift: 0.0,
            swell: 0.0,
            rough,
            shock: 0.0,
            shock_decay: (-1.0 / (0.0011 * rate)).exp(),
            lit: false,
            thump: 0.0,
            thump_phase: 0.0,
        }
    }

    pub fn set(&mut self, controls: JetControls) {
        // A voice that was silent starts at the current engine state.
        if self.master < 1e-4 {
            self.now = controls;
            self.burn = f32::from(u8::from(controls.running));
            self.cockpit = f32::from(u8::from(controls.in_cockpit));
            self.lit = controls.afterburner > 0.04;
        }
        self.target = controls;
    }

    fn noise(&mut self) -> f32 {
        self.rng.next_f32() * 2.0 - 1.0
    }

    fn update_controls(&mut self) {
        let dt = CONTROL_SAMPLES as f32 / self.rate;
        let a = 1.0 - (-dt / 0.03).exp();
        self.now.n2 += (self.target.n2.clamp(0.0, 1.05) - self.now.n2) * a;
        self.now.afterburner +=
            (self.target.afterburner.clamp(0.0, 1.0) - self.now.afterburner) * a;
        self.now.cas_mps += (self.target.cas_mps.max(0.0) - self.now.cas_mps) * a;
        self.now.rush += (self.target.rush.clamp(0.0, 1.0) - self.now.rush) * a * 0.3;
        self.now.wheels += (self.target.wheels.clamp(0.0, 1.0) - self.now.wheels) * a;
        self.now.faded += (self.target.faded.clamp(0.0, 1.0) - self.now.faded) * a;
        self.now.shift += (self.target.shift.clamp(-0.6, 1.5) - self.now.shift) * a;
        self.burn += (f32::from(u8::from(self.target.running)) - self.burn) * a * 0.2;
        self.cockpit += (f32::from(u8::from(self.target.in_cockpit)) - self.cockpit) * a;
        self.drift += (self.noise() - self.drift) * (dt * 6.0);
        self.swell += (self.noise() - self.swell) * (dt * 25.0);

        let n2 = self.now.n2;
        let ab = self.now.afterburner;
        if ab > 0.04 && !self.lit {
            self.lit = true;
            self.thump = 1.6;
            self.thump_phase = 0.0;
        } else if ab < 0.01 {
            self.lit = false;
        }

        let power = ((n2 - N2_IDLE) / (1.0 - N2_IDLE)).clamp(0.0, 1.0);
        let thrust = power.powf(2.6);
        // Below idle (after a flameout) the tones follow the rotor down.
        let windmill = (n2 / N2_IDLE).clamp(0.0, 1.0);
        let fan_speed = if n2 >= N2_IDLE {
            0.36 + 0.64 * power
        } else {
            0.36 * windmill
        };
        // An engine that has just lit is far from the roar of idle.
        let lighting = windmill.powi(2);
        let wobble = 1.0 + 0.02 * self.drift;
        let q = (self.now.cas_mps / 300.0).powi(2).min(1.6);
        let pitch = 1.0 + self.now.shift;
        // Slow wheels are heard over an idling engine too; at the speed of a
        // take-off this part is gone.
        let taxiing = {
            let w = self.now.wheels;
            0.36 * (1.0 - (-8.0 * w).exp()) * (1.0 - w).powi(2)
        };
        let fan_hz = FAN_MAX_HZ * fan_speed * wobble * pitch;
        self.levels = Levels {
            fan_step: fan_hz / self.rate,
            core_step: CORE_MAX_HZ * CORE_BLADES * n2 * wobble * pitch / self.rate,
            fan: (0.016 + 0.029 * power) * windmill.powi(2) * (1.0 - 0.45 * thrust),
            core_whine: 0.022 * windmill.powi(2),
            buzz: 0.10 * ((power - 0.55) / 0.45).clamp(0.0, 1.0),
            roar: self.burn * lighting * (0.16 + 0.95 * thrust + 0.80 * ab),
            core_noise: self.burn * lighting * (0.11 + 0.15 * power),
            combustion: self.burn * 2.3 * ab,
            crackle: self.burn * (0.10 * thrust.powi(3) + 0.95 * ab),
            crackle_chance: (25.0 + 110.0 * ab) / self.rate,
            airflow: q * (1.0 + 0.9 * self.now.rush),
            wheels: 0.9 * self.now.wheels + taxiing,
            vent: 0.055 * windmill.max(q.min(1.0)),
            gusty: 0.8 + 4.5 * self.now.rush,
        };

        // Jet mixing noise peaks near 0.2 x exhaust speed / nozzle diameter.
        let peak_hz = (85.0 + 150.0 * thrust - 70.0 * ab) * pitch;
        for ear in &mut self.ears {
            ear.roar.tune(peak_hz, 0.45, self.rate);
            ear.roar_high.tune(peak_hz * 5.0, 0.4, self.rate);
            ear.roar_top.tune(2600.0, 0.6, self.rate);
            ear.combustion.tune(62.0, 0.6, self.rate);
            ear.core.tune(420.0 + 900.0 * power, 0.6, self.rate);
            ear.cabin.tune(150.0, 0.6, self.rate);
            ear.airflow.tune(260.0 + 520.0 * q, 0.45, self.rate);
            ear.vent.tune(1900.0, 0.5, self.rate);
            // Tyres hum higher with speed; earth only rumbles.
            let wheels_hz = if self.target.soft_ground {
                48.0
            } else {
                60.0 + 65.0 * self.now.wheels
            };
            ear.wheels.tune(wheels_hz, 0.5, self.rate);
        }
    }

    /// Fan, core and buzz-saw tones.
    fn tones(&mut self) -> f32 {
        let l = self.levels;
        self.fan_phase = (self.fan_phase + l.fan_step).fract();
        self.core_phase = (self.core_phase + l.core_step).fract();
        let shaft = TAU * self.fan_phase;
        let mut out = 0.0;
        if l.fan_step * FAN_BLADES * 2.0 < 0.5 {
            let blade = shaft * FAN_BLADES;
            out += l.fan * (blade.sin() + 0.35 * (2.0 * blade).sin());
        }
        if l.core_step < 0.5 {
            out += l.core_whine * (TAU * self.core_phase).sin();
        }
        if l.buzz > 1e-4 {
            let mut buzz = 0.0;
            for i in 0..BUZZ_ORDERS {
                // Uneven levels: real blades differ slightly from one another.
                let level = 0.35 + 0.65 * (i as f32 * 2.4).sin().abs();
                buzz += level * (shaft * (i + FIRST_BUZZ_ORDER) as f32 + i as f32).sin();
            }
            out += l.buzz * buzz / BUZZ_ORDERS as f32;
        }
        out
    }

    /// Next stereo sample pair.
    pub fn next_frame(&mut self) -> [f32; 2] {
        let goal = f32::from(u8::from(self.target.audible));
        self.master += (goal - self.master) / (0.02 * self.rate);
        if goal == 0.0 && self.master < 1e-4 {
            self.master = 0.0;
            return [0.0; 2];
        }
        if self.until_control == 0 {
            self.update_controls();
            self.until_control = CONTROL_SAMPLES;
        }
        self.until_control -= 1;

        let l = self.levels;
        let tones = self.tones();
        let rough_in = self.noise();
        let rough = self.rough.run(rough_in).1;
        let turbulence = 1.0 + 0.9 * self.swell + 5.0 * self.now.afterburner * rough;

        let gust = (1.0 + 0.35 * self.swell + l.gusty * rough).max(0.1);

        // Crackle: sudden compressions with a slower recovery.
        self.shock *= self.shock_decay;
        if self.rng.next_f32() < l.crackle_chance {
            let size = self.rng.next_f32();
            self.shock += l.crackle * (0.25 + 1.25 * size * size * size);
        }

        self.thump *= 1.0 - 1.0 / (0.16 * self.rate);
        self.thump_phase = (self.thump_phase + (26.0 + 30.0 * self.thump) / self.rate).fract();
        let thump = 0.75 * self.thump * (TAU * self.thump_phase).sin();

        let mut out = [0.0; 2];
        for (i, sample) in out.iter_mut().enumerate() {
            let white = self.noise();
            let ear = &mut self.ears[i];
            let roar = l.roar
                * turbulence
                * (1.9 * ear.roar.run(white).1 + 0.42 * ear.roar_high.run(white).1);
            let combustion = l.combustion * turbulence * ear.combustion.run(white).1;
            let core = l.core_noise * ear.core.run(white).1;
            let jet = ear.roar_top.run(roar + combustion).0 + self.shock + thump;
            let air = l.airflow * gust * ear.airflow.run(white).1;

            let wheels = l.wheels * gust * ear.wheels.run(white).1;

            let outside = 0.62 * (jet + core + tones) + 0.25 * air + 0.35 * wheels;
            // Inside, the airframe passes the lows; air and vents mask the rest.
            let cabin = 0.68 * ear.cabin.run(jet).0
                + wheels
                + 0.10 * tones
                + 0.85 * air
                + l.vent * ear.vent.run(white).1;
            *sample =
                self.master * (1.0 - self.now.faded) * (outside + (cabin - outside) * self.cockpit);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 44_100.0;

    fn render(c: JetControls, seconds: f32) -> Vec<f32> {
        let mut v = JetVoice::new(RATE);
        v.set(c);
        (0..(seconds * RATE as f32) as usize)
            .map(|_| v.next_frame()[0])
            .skip(8_000)
            .collect()
    }

    fn moment(s: &[f32], power: i32) -> f32 {
        s.iter().map(|x| x.powi(power)).sum::<f32>() / s.len() as f32
    }

    fn flying(n2: f32, afterburner: f32) -> JetControls {
        JetControls {
            audible: true,
            running: true,
            n2,
            afterburner,
            ..JetControls::default()
        }
    }

    #[test]
    fn loudness_rises_from_idle_to_afterburner() {
        let level = |c| moment(&render(c, 3.0), 2).sqrt();
        let (idle, mil, ab) = (
            level(flying(0.6, 0.0)),
            level(flying(1.0, 0.0)),
            level(flying(1.0, 1.0)),
        );
        assert!(
            idle > 0.005 && mil > 2.0 * idle && ab > 1.2 * mil,
            "{idle} {mil} {ab}"
        );
    }

    #[test]
    fn afterburner_crackle_skews_the_pressure() {
        let s = render(flying(1.0, 1.0), 4.0);
        let mean = moment(&s, 1);
        let centred: Vec<f32> = s.iter().map(|x| x - mean).collect();
        // Crackle is judged on pressure jumps: fast rises, slow falls.
        let steps: Vec<f32> = centred.windows(2).map(|w| w[1] - w[0]).collect();
        let skew = moment(&steps, 3) / moment(&steps, 2).powf(1.5);
        assert!(skew > 1.0, "derivative skewness {skew}");
    }

    #[test]
    fn sound_does_not_repeat_every_two_seconds() {
        let s = render(flying(0.9, 0.0), 5.0);
        let n = RATE as usize * 2;
        let same: f32 = (0..n).map(|i| s[i] * s[i + n]).sum::<f32>() / n as f32;
        assert!(same.abs() < 0.3 * moment(&s, 2));
    }

    #[test]
    fn torn_air_is_louder_and_less_even() {
        let gliding = |rush| JetControls {
            audible: true,
            in_cockpit: true,
            cas_mps: 280.0,
            rush,
            ..JetControls::default()
        };
        let (calm, torn) = (render(gliding(0.0), 4.0), render(gliding(1.0), 4.0));
        let level = |s: &[f32]| moment(s, 2).sqrt();
        assert!(level(&torn) > 1.5 * level(&calm));
        // Loudness of each 10 ms against the mean: how much it flutters.
        let flutter = |s: &[f32]| {
            let parts: Vec<f32> = s.chunks(441).map(level).collect();
            let mean = moment(&parts, 1);
            (moment(&parts, 2) - mean * mean).max(0.0).sqrt() / mean
        };
        assert!(flutter(&torn) > 1.2 * flutter(&calm));
    }

    #[test]
    fn wheels_rumble_in_the_cockpit() {
        let taxi = |wheels| JetControls {
            in_cockpit: true,
            wheels,
            ..flying(0.7, 0.0)
        };
        let level = |c| moment(&render(c, 3.0), 2).sqrt();
        assert!(level(taxi(1.0)) > 1.5 * level(taxi(0.0)));
    }

    #[test]
    fn stopped_engine_falls_silent() {
        let c = JetControls {
            audible: true,
            ..JetControls::default()
        };
        assert!(moment(&render(c, 1.0), 2).sqrt() < 0.002);
    }
}
