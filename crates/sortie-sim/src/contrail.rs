//! Where jets leave contrails, and how long these last.
//!
//! A contrail forms where the mixture of exhaust and air passes through
//! saturation with respect to water: the Schmidt-Appleman criterion, in the
//! form of U. Schumann, "On conditions for contrail formation from aircraft
//! exhausts", Meteorologische Zeitschrift 5 (1996), 4-23. It lasts where the
//! air is saturated with respect to ice; elsewhere it dries up.
//!
//! Vapour pressures follow the Magnus formula with the coefficients of
//! Sonntag (1990). Temperature is that of the standard atmosphere. How humid
//! it is at each height is ESTIMATED: dry above the tropopause, and moist
//! where the day has cirrus.

use crate::atmosphere::AtmosphereSample;

/// Water made by burning a kilogram of kerosene, kg (Schumann 1996).
const WATER_PER_FUEL: f64 = 1.25;
/// Heat in a kilogram of kerosene, J/kg (Schumann 1996).
const HEAT_PER_FUEL_J: f64 = 43.0e6;
/// Heat capacity of air, J/(kg K).
const HEAT_CAPACITY_J: f64 = 1_004.0;
/// Molar mass of water over that of air.
const WATER_OVER_AIR: f64 = 0.622;
/// Share of the fuel's heat that becomes thrust power. ESTIMATED for a
/// low-bypass turbofan at Mach 0.8; airliners reach 0.35.
const EFFICIENCY: f64 = 0.25;
/// Height of the moist layer that has the cirrus, and its half depth, metres.
const MOIST_M: (f64, f64) = (10_000.0, 1_500.0);
/// Longest a contrail is followed, seconds. In nature some last for hours.
pub const LONGEST_S: f64 = 150.0;

/// A contrail at the place where it forms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Contrail {
    /// How dense it is, 0 to 1: less near the limit of forming at all.
    pub strength: f64,
    /// Seconds until it has gone.
    pub lifetime_s: f64,
}

/// Saturation pressure over water, Pa, at `t_c` degrees Celsius.
fn saturation_water_pa(t_c: f64) -> f64 {
    611.2 * (17.62 * t_c / (243.12 + t_c)).exp()
}

/// The same over ice.
fn saturation_ice_pa(t_c: f64) -> f64 {
    611.2 * (22.46 * t_c / (272.62 + t_c)).exp()
}

/// Humidity against saturation over ice, on a day with this share of the sky
/// under cirrus.
pub fn humidity_over_ice(altitude_m: f64, cirrus: f64) -> f64 {
    let off = (altitude_m - MOIST_M.0) / MOIST_M.1;
    let moist = 0.35 + (0.30 + 0.90 * cirrus.clamp(0.0, 1.0)) * (-off * off).exp();
    // The stratosphere is dry.
    let above = ((altitude_m - 11_500.0) / 1_500.0).clamp(0.0, 1.0);
    (moist + (0.05 - moist) * above).min(1.25)
}

/// Air must be colder than this for a contrail to form, degrees Celsius.
/// `humidity` is relative to saturation over water.
fn threshold_c(pressure_pa: f64, humidity: f64) -> f64 {
    // Slope of the mixing line, Pa/K.
    let g = WATER_PER_FUEL * HEAT_CAPACITY_J * pressure_pa
        / (WATER_OVER_AIR * HEAT_PER_FUEL_J * (1.0 - EFFICIENCY));
    let l = (g - 0.053).max(1e-3).ln();
    // Where that line touches the saturation curve (Schumann's fit).
    let touch = -46.46 + 9.43 * l + 0.720 * l * l;
    let e_touch = saturation_water_pa(touch);
    // The air it comes from is colder, by the vapour it lacks. That vapour
    // depends on the answer, so close in on it.
    let (mut lo, mut hi) = (touch - 40.0, touch);
    for _ in 0..30 {
        let t = 0.5 * (lo + hi);
        if t < touch - (e_touch - humidity * saturation_water_pa(t)) / g {
            lo = t;
        } else {
            hi = t;
        }
    }
    0.5 * (lo + hi)
}

/// The contrail of a running engine at this height, if one forms.
pub fn contrail_at(altitude_m: f64, cirrus: f64) -> Option<Contrail> {
    let air = AtmosphereSample::at_altitude(altitude_m);
    let t_c = air.temperature_k - 273.15;
    let over_ice = humidity_over_ice(altitude_m, cirrus);
    let over_water = (over_ice * saturation_ice_pa(t_c) / saturation_water_pa(t_c)).min(1.0);
    let colder = threshold_c(air.pressure_pa, over_water) - t_c;
    if colder <= 0.0 {
        return None;
    }
    // Ice in dry air goes within seconds; near saturation it lingers.
    let lingers = over_ice.min(1.0).powi(6);
    Some(Contrail {
        strength: (colder / 1.5).min(1.0),
        lifetime_s: 5.0 + (LONGEST_S - 5.0) * lingers,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lowest height at which one forms, metres.
    fn floor_m(cirrus: f64) -> f64 {
        (0..200)
            .map(|k| f64::from(k) * 100.0)
            .find(|h| contrail_at(*h, cirrus).is_some())
            .unwrap_or(f64::INFINITY)
    }

    #[test]
    fn saturation_pressures_match_the_tables() {
        // Sonntag's values at -40 C: 19.0 Pa over water, 12.8 Pa over ice.
        assert!((saturation_water_pa(-40.0) - 19.0).abs() < 0.3);
        assert!((saturation_ice_pa(-40.0) - 12.8).abs() < 0.2);
    }

    #[test]
    fn the_threshold_is_that_of_the_appleman_chart() {
        // At 250 hPa and an efficiency of 0.3, contrails need about -52 C in
        // dry air and -41 C in saturated air; 0.25 lowers that by a degree.
        let (dry, wet) = (threshold_c(25_000.0, 0.0), threshold_c(25_000.0, 1.0));
        assert!((-54.5..-50.0).contains(&dry), "{dry}");
        assert!((-44.0..-40.0).contains(&wet), "{wet}");
        assert!(threshold_c(15_000.0, 0.5) < threshold_c(25_000.0, 0.5));
    }

    #[test]
    fn contrails_begin_high_up_and_lower_in_moist_air() {
        let (dry, usual, moist) = (floor_m(0.0), floor_m(0.45), floor_m(1.0));
        assert!(moist <= usual && usual <= dry);
        assert!((8_500.0..10_500.0).contains(&usual), "{usual}");
        assert_eq!(contrail_at(7_000.0, 1.0), None);
    }

    #[test]
    fn they_last_in_the_cirrus_and_not_above_it() {
        let life = |h: f64, c: f64| contrail_at(h, c).map_or(0.0, |t| t.lifetime_s);
        assert!(life(10_000.0, 0.45) > 100.0, "{}", life(10_000.0, 0.45));
        assert!(life(10_000.0, 0.1) < 60.0);
        assert!(life(12_500.0, 0.45) < 10.0 && life(12_500.0, 0.45) > 0.0);
    }

    #[test]
    fn nothing_jumps_with_height() {
        let at = |h: f64| contrail_at(h, 0.5).map_or(0.0, |c| c.strength * c.lifetime_s);
        for h in (10_000..14_000).step_by(10) {
            let h = f64::from(h);
            assert!((at(h + 10.0) - at(h)).abs() < 3.0, "{h}");
        }
    }
}
