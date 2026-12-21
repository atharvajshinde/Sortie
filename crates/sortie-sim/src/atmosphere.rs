//! International Standard Atmosphere (ISO 2533 / US Standard Atmosphere 1976)
//! covering 0 to 32 km for modern supersonic fighter operations, plus Mach,
//! dynamic pressure, EAS and subsonic/supersonic CAS (Rayleigh-Pitot).

use glam::DVec3;
use sortie_core::rng::SplitMix64;

use crate::GRAVITY_MPS2;

/// Deterministic wind + low-frequency gust generator backed by `SplitMix64`.
#[derive(Debug, Clone)]
pub struct WindField {
    /// Steady ambient wind vector in NED m/s.
    pub steady_ned_mps: DVec3,
    /// RMS gust intensity in m/s (`0.0` = calm air).
    pub gust_rms_mps: f64,
    gust_state: DVec3,
    rng: SplitMix64,
}

impl WindField {
    /// Calm air with zero wind and zero turbulence.
    pub fn calm() -> Self {
        Self::new(DVec3::ZERO, 0.0, 0)
    }

    /// Creates a deterministic wind and Dryden-like first-order gust field.
    pub fn new(steady_ned_mps: DVec3, gust_rms_mps: f64, seed: u64) -> Self {
        Self {
            steady_ned_mps,
            gust_rms_mps: gust_rms_mps.max(0.0),
            gust_state: DVec3::ZERO,
            rng: SplitMix64::new(seed),
        }
    }

    /// Advances the gust filter by `dt_s` and returns total wind in NED m/s.
    pub fn step(&mut self, dt_s: f64) -> DVec3 {
        if self.gust_rms_mps <= 0.0 {
            return self.steady_ned_mps;
        }
        let tau = 2.5_f64;
        let a = (-dt_s / tau).exp();
        let gain = self.gust_rms_mps * (1.0 - a * a).sqrt();
        let sample_unit = |r: &mut SplitMix64| (r.next_f64() + r.next_f64() - 1.0) * 1.732_05;
        let noise = DVec3::new(
            sample_unit(&mut self.rng),
            sample_unit(&mut self.rng),
            sample_unit(&mut self.rng) * 0.6,
        );
        self.gust_state = self.gust_state * a + noise * gain;
        self.steady_ned_mps + self.gust_state
    }
}

/// Sea-level standard temperature in Kelvin (15 °C).
pub const T0_K: f64 = 288.15;
/// Sea-level standard pressure in Pascals (1013.25 hPa).
pub const P0_PA: f64 = 101_325.0;
/// Sea-level standard density in kg/m^3.
pub const RHO0_KG_M3: f64 = 1.225;
/// Specific gas constant of dry air in J/(kg·K).
pub const R_AIR: f64 = 287.052_87;
/// Ratio of specific heats for dry air.
pub const GAMMA_AIR: f64 = 1.4;
/// Sea-level speed of sound in m/s (~340.29 m/s).
pub const A0_MPS: f64 = 340.294;

// Layer base altitudes (m), temperatures (K), lapse rates (K/m), pressures (Pa).
const H_TROPOPAUSE: f64 = 11_000.0;
const L_TROPO: f64 = -0.0065;
const T_11: f64 = 216.65;
const P_11: f64 = 22_632.063_973_462_91;

const H_STRATO1_TOP: f64 = 20_000.0;
const P_20: f64 = 5_474.888_669_677_775;

const H_STRATO2_TOP: f64 = 32_000.0;
const L_STRATO2: f64 = 0.001;

/// Atmospheric state at one altitude.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AtmosphereSample {
    /// Geometric/geopotential altitude used (clamped to `-500..=32_000 m`).
    pub altitude_m: f64,
    /// Static temperature in Kelvin.
    pub temperature_k: f64,
    /// Static pressure in Pascals.
    pub pressure_pa: f64,
    /// Air density in kg/m^3.
    pub density_kg_m3: f64,
    /// Local speed of sound in m/s.
    pub speed_of_sound_mps: f64,
}

impl AtmosphereSample {
    /// Evaluates the ISA atmosphere at `altitude_m` (clamped to `-500..=32_000 m`).
    pub fn at_altitude(altitude_m: f64) -> Self {
        let h = altitude_m.clamp(-500.0, H_STRATO2_TOP);
        let (t, p) = if h <= H_TROPOPAUSE {
            let t = T0_K + L_TROPO * h;
            let exp = -GRAVITY_MPS2 / (R_AIR * L_TROPO);
            let p = P0_PA * (t / T0_K).powf(exp);
            (t, p)
        } else if h <= H_STRATO1_TOP {
            let t = T_11;
            let p = P_11 * (-GRAVITY_MPS2 * (h - H_TROPOPAUSE) / (R_AIR * T_11)).exp();
            (t, p)
        } else {
            let t = T_11 + L_STRATO2 * (h - H_STRATO1_TOP);
            let exp = -GRAVITY_MPS2 / (R_AIR * L_STRATO2);
            let p = P_20 * (t / T_11).powf(exp);
            (t, p)
        };
        let rho = p / (R_AIR * t);
        let a = (GAMMA_AIR * R_AIR * t).sqrt();
        Self {
            altitude_m: h,
            temperature_k: t,
            pressure_pa: p,
            density_kg_m3: rho,
            speed_of_sound_mps: a,
        }
    }

    /// Density ratio `sigma = rho / rho_0`.
    #[inline]
    pub fn density_ratio(&self) -> f64 {
        self.density_kg_m3 / RHO0_KG_M3
    }

    /// Pressure ratio `delta = p / p_0`.
    #[inline]
    pub fn pressure_ratio(&self) -> f64 {
        self.pressure_pa / P0_PA
    }

    /// Dynamic pressure `qbar = 0.5 * rho * V^2` in Pascals.
    #[inline]
    pub fn dynamic_pressure_pa(&self, tas_mps: f64) -> f64 {
        0.5 * self.density_kg_m3 * tas_mps * tas_mps
    }

    /// Mach number for true airspeed `tas_mps`.
    #[inline]
    pub fn mach(&self, tas_mps: f64) -> f64 {
        tas_mps / self.speed_of_sound_mps
    }

    /// Equivalent airspeed (EAS) in m/s.
    #[inline]
    pub fn eas_mps(&self, tas_mps: f64) -> f64 {
        tas_mps * self.density_ratio().sqrt()
    }

    /// Calibrated airspeed (CAS) in m/s using subsonic isentropic flow for
    /// `M <= 1` and the Rayleigh supersonic Pitot tube formula for `M > 1`.
    pub fn cas_mps(&self, tas_mps: f64) -> f64 {
        if tas_mps <= 0.0 {
            return 0.0;
        }
        let m = self.mach(tas_mps);
        // Impact pressure qc = p_t - p_s
        let qc = if m <= 1.0 {
            self.pressure_pa * ((1.0 + 0.2 * m * m).powf(3.5) - 1.0)
        } else {
            // Rayleigh Pitot formula for gamma = 1.4:
            // p_t2 / p_s = (6 M^2 / 5)^3.5 * (6 / (7 M^2 - 1))^2.5
            let pt_ratio = (1.2 * m * m).powf(3.5) * (6.0 / (7.0 * m * m - 1.0)).powf(2.5);
            self.pressure_pa * (pt_ratio - 1.0)
        };
        let term = (qc / P0_PA + 1.0).powf(2.0 / 7.0) - 1.0;
        A0_MPS * (5.0 * term.max(0.0)).sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isa_reference_values_match_standard_tables() {
        let sl = AtmosphereSample::at_altitude(0.0);
        assert!((sl.temperature_k - 288.15).abs() < 1e-6);
        assert!((sl.pressure_pa - 101_325.0).abs() < 1e-3);
        assert!((sl.density_kg_m3 - 1.225).abs() < 1e-4);
        assert!((sl.speed_of_sound_mps - 340.294).abs() < 0.02);

        // 11 km tropopause: 216.65 K, 22632 Pa, 0.3639 kg/m^3, a = 295.07 m/s
        let trop = AtmosphereSample::at_altitude(11_000.0);
        assert!((trop.temperature_k - 216.65).abs() < 1e-6);
        assert!((trop.pressure_pa - 22_632.06).abs() < 1.0);
        assert!((trop.density_kg_m3 - 0.3639).abs() < 0.001);
        assert!((trop.speed_of_sound_mps - 295.07).abs() < 0.05);

        // 20 km top of lower stratosphere: 216.65 K, 5474.9 Pa, 0.08803 kg/m^3
        let s20 = AtmosphereSample::at_altitude(20_000.0);
        assert!((s20.temperature_k - 216.65).abs() < 1e-6);
        assert!((s20.pressure_pa - 5_474.89).abs() < 1.0);
        assert!((s20.density_kg_m3 - 0.088_03).abs() < 0.0005);

        // 25 km upper stratosphere: temperature rises to 221.65 K
        let s25 = AtmosphereSample::at_altitude(25_000.0);
        assert!((s25.temperature_k - 221.65).abs() < 1e-6);
        assert!(s25.density_kg_m3 < s20.density_kg_m3);
    }

    #[test]
    fn cas_matches_tas_at_sea_level_and_is_continuous_across_mach_1() {
        let sl = AtmosphereSample::at_altitude(0.0);
        assert!((sl.cas_mps(200.0) - 200.0).abs() < 0.2);
        // Continuity at M = 1 at 12 km altitude
        let hi = AtmosphereSample::at_altitude(12_000.0);
        let below = hi.cas_mps(hi.speed_of_sound_mps * 0.9999);
        let above = hi.cas_mps(hi.speed_of_sound_mps * 1.0001);
        assert!(
            (below - above).abs() < 0.2,
            "CAS jump across M=1: {below} vs {above}"
        );
        // At Mach 2.0 at 12 km, CAS is much lower than TAS (~590 m/s)
        let cas_m2 = hi.cas_mps(hi.speed_of_sound_mps * 2.0);
        assert!(
            cas_m2 > 260.0 && cas_m2 < 360.0,
            "unexpected M2 12km CAS: {cas_m2}"
        );
    }
}
