//! Water in the air: where it condenses around a jet and behind its engine.
//!
//! Air that a jet speeds up expands and cools within milliseconds, too fast to
//! take up heat. If that makes it hold less water than it carries, the rest
//! turns to mist. Exhaust is the other way round: its own water freezes when
//! the air it mixes with is cold enough.
//!
//! Sources: Alduchov and Eskridge (1996), J. Appl. Meteor. 35, 601 (saturation
//! pressure); Schumann (1996), Meteorol. Z. 5, 4 (contrails); isentropic flow
//! from any textbook, e.g. Anderson, *Modern Compressible Flow*.

use crate::atmosphere::{AtmosphereSample, GAMMA_AIR};

/// Pressure of water vapour in saturated air over water, Pa.
pub fn saturation_pa(temperature_k: f64) -> f64 {
    let c = temperature_k - 273.15;
    610.94 * (17.625 * c / (243.04 + c)).exp()
}

/// How moist the air of a region is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Climate {
    /// Relative humidity near the ground, `0..=1`.
    pub surface_humidity: f64,
    /// Height of the ground and of the cloud bases above the sea, metres.
    pub ground_m: f64,
    pub cloud_base_m: f64,
}

/// Relative humidity just under the clouds, and well above them (estimated).
const CLOUD_BASE_HUMIDITY: f64 = 0.88;
const HIGH_HUMIDITY: f64 = 0.35;
/// The clouds' layer dries out over this height, metres (estimated).
const DRYING_M: f64 = 3_000.0;

impl Climate {
    /// Relative humidity at a height above the sea. Air that rises from the
    /// ground cools and grows moister until clouds form; above them it is dry.
    pub fn humidity(&self, altitude_m: f64) -> f64 {
        let depth_m = (self.cloud_base_m - self.ground_m).max(1.0);
        let up = ((altitude_m - self.ground_m) / depth_m).clamp(0.0, 1.0);
        let over = ((altitude_m - self.cloud_base_m) / DRYING_M).clamp(0.0, 1.0);
        let below = self.surface_humidity + (CLOUD_BASE_HUMIDITY - self.surface_humidity) * up;
        below + (HIGH_HUMIDITY - below) * over
    }
}

/// How many times more water the air carries than it can hold, once its
/// pressure has dropped to `pressure_share` of what it was. Mist forms above 1.
pub fn saturation_after_expansion(
    air: &AtmosphereSample,
    humidity: f64,
    pressure_share: f64,
) -> f64 {
    let share = pressure_share.clamp(0.15, 1.0);
    let cooled_k = air.temperature_k * share.powf((GAMMA_AIR - 1.0) / GAMMA_AIR);
    humidity * share * saturation_pa(air.temperature_k) / saturation_pa(cooled_k)
}

/// Share of the free pressure that is left where the flow has sped up from
/// `mach` to `local_mach`.
pub fn pressure_share(mach: f64, local_mach: f64) -> f64 {
    let total = |m: f64| 1.0 + 0.5 * (GAMMA_AIR - 1.0) * m * m;
    (total(mach) / total(local_mach)).powf(GAMMA_AIR / (GAMMA_AIR - 1.0))
}

/// Water from a kilogram of kerosene, kg, its heat, J/kg, and the share of the
/// heat that a turbofan turns into thrust.
const WATER_PER_FUEL: f64 = 1.25;
const FUEL_HEAT_J_KG: f64 = 43.2e6;
const EFFICIENCY: f64 = 0.30;
/// Specific heat of air, J/(kg K), and the ratio of the masses of a water and
/// an air molecule.
const CP_J_KG_K: f64 = 1_004.0;
const WATER_TO_AIR: f64 = 0.622;

/// How far the air is below the temperature at which exhaust leaves a trail,
/// kelvin. Negative where it is too warm (Schmidt-Appleman criterion).
pub fn contrail_margin_k(air: &AtmosphereSample, humidity: f64) -> f64 {
    // Rise of vapour pressure with temperature as exhaust mixes with air, Pa/K.
    let g = WATER_PER_FUEL * CP_J_KG_K * air.pressure_pa
        / (WATER_TO_AIR * FUEL_HEAT_J_KG * (1.0 - EFFICIENCY));
    let ln = (g - 0.053).max(1e-3).ln();
    // Warmest air for a trail if the air were saturated, by Schumann's fit.
    let at_most_k = 273.15 - 46.46 + 9.43 * ln + 0.720 * ln * ln;
    // Drier air has to be colder. The mixing line touches saturation at
    // `at_most_k`; follow it down to the vapour that the air has.
    let excess =
        |t: f64| humidity * saturation_pa(t) - (saturation_pa(at_most_k) - g * (at_most_k - t));
    let (mut cold, mut warm) = (at_most_k - 40.0, at_most_k);
    for _ in 0..24 {
        let mid = 0.5 * (cold + warm);
        if excess(mid) > 0.0 {
            cold = mid;
        } else {
            warm = mid;
        }
    }
    0.5 * (cold + warm) - air.temperature_k
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saturation_matches_steam_tables() {
        for (c, pa) in [(0.0, 611.0), (20.0, 2_339.0), (30.0, 4_247.0)] {
            let got = saturation_pa(273.15 + c);
            assert!((got / pa - 1.0).abs() < 0.005, "{c} C: {got} Pa");
        }
    }

    #[test]
    fn humidity_grows_to_the_clouds_and_falls_above_them() {
        let c = Climate {
            surface_humidity: 0.3,
            ground_m: 1_100.0,
            cloud_base_m: 4_790.0,
        };
        assert!((c.humidity(1_100.0) - 0.3).abs() < 1e-9);
        assert!((c.humidity(4_790.0) - CLOUD_BASE_HUMIDITY).abs() < 1e-9);
        assert!((c.humidity(9_000.0) - HIGH_HUMIDITY).abs() < 1e-9);
    }

    #[test]
    fn mist_needs_expansion_and_moist_air() {
        let low = AtmosphereSample::at_altitude(500.0);
        assert!((saturation_after_expansion(&low, 0.7, 1.0) - 0.7).abs() < 1e-9);
        assert!((pressure_share(0.8, 0.8) - 1.0).abs() < 1e-9);
        let near_sound = pressure_share(0.98, 1.2);
        assert!((0.7..0.8).contains(&near_sound), "{near_sound}");
        assert!(saturation_after_expansion(&low, 0.7, near_sound) > 2.0);
        assert!(saturation_after_expansion(&low, 0.2, near_sound) < 1.0);
    }

    #[test]
    fn contrails_start_where_airliners_leave_them() {
        let margin = |m, u| contrail_margin_k(&AtmosphereSample::at_altitude(m), u);
        assert!(margin(5_000.0, 0.4) < 0.0);
        assert!(margin(11_000.0, 0.4) > 0.0);
        // Moist air lets them form lower.
        assert!(margin(8_500.0, 1.0) > margin(8_500.0, 0.0) + 3.0);
        // Dry air, worked out without the fit: exhaust cools along a straight
        // line that starts from no vapour and just touches saturation.
        for m in [8_000.0, 10_000.0, 12_000.0] {
            let air = AtmosphereSample::at_altitude(m);
            let g = WATER_PER_FUEL * CP_J_KG_K * air.pressure_pa
                / (WATER_TO_AIR * FUEL_HEAT_J_KG * (1.0 - EFFICIENCY));
            let touching_k = (0..800)
                .map(|k| 200.0 + 0.1 * f64::from(k))
                .map(|t| t - saturation_pa(t) / g)
                .fold(f64::MIN, f64::max);
            let got = margin(m, 0.0) + air.temperature_k;
            assert!((got - touching_k).abs() < 0.6, "{m} m: {got} {touching_k}");
        }
        let lowest = (0..150)
            .map(|k| 100.0 * f64::from(k))
            .find(|m| margin(*m, 0.35) > 0.0)
            .expect("somewhere");
        assert!((9_000.0..10_300.0).contains(&lowest), "{lowest} m");
    }
}
