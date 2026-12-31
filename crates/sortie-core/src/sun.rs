//! Where the sun stands for a place, a date and a time.
//!
//! The low-precision solar equations of Meeus, *Astronomical Algorithms*
//! (1998), ch. 25, as used by the NOAA Solar Calculator, with NOAA's
//! approximation for refraction. Good to about 0.01 degrees for 1950 to 2050.

use serde::{Deserialize, Serialize};

/// Seconds in a day.
pub const DAY_S: f64 = 86_400.0;

/// A calendar date (Gregorian).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Date {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

impl Date {
    /// Days from 2000-01-01 to this date.
    pub(crate) fn days_from_2000(self) -> i64 {
        // Counting years from March puts the leap day last.
        let (month, day) = (i64::from(self.month), i64::from(self.day));
        let year = i64::from(self.year) - i64::from(month <= 2);
        let from_march = (month + 9) % 12;
        let leap_days = year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
        365 * year + leap_days + (153 * from_march + 2) / 5 + day - 1 - 730_425
    }

    /// True for a date that exists.
    pub fn is_valid(self) -> bool {
        let leap = self.year % 4 == 0 && (self.year % 100 != 0 || self.year % 400 == 0);
        let days = match self.month {
            2 => 28 + u8::from(leap),
            4 | 6 | 9 | 11 => 30,
            1..=12 => 31,
            _ => return false,
        };
        (1..=days).contains(&self.day)
    }
}

/// A place on Earth and its clock.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// Degrees north.
    pub latitude_deg: f64,
    /// Degrees east.
    pub longitude_deg: f64,
    /// Hours that local standard time is ahead of UTC.
    pub utc_offset_h: f64,
}

/// Direction to the sun as seen from the ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SunPosition {
    /// Clockwise from true north, radians.
    pub azimuth_rad: f64,
    /// Above the horizon without the air's bending, radians.
    pub geometric_elevation_rad: f64,
    /// Above the horizon as it appears, raised by refraction, radians.
    pub elevation_rad: f64,
}

/// Sun position at `place`, `time_s` seconds after midnight local standard
/// time on `date`. Times before zero or beyond a day carry on into the
/// neighbouring days.
pub fn sun_position(place: &Place, date: Date, time_s: f64) -> SunPosition {
    let utc_days = date.days_from_2000() as f64 + time_s / DAY_S - place.utc_offset_h / 24.0;
    // Julian centuries since 2000-01-01 12:00.
    let t = (utc_days - 0.5) / 36_525.0;
    let deg = |a: f64| a.rem_euclid(360.0).to_radians();

    let mean_longitude = deg(280.46646 + t * (36_000.769_83 + t * 0.000_303_2));
    let mean_anomaly = deg(357.52911 + t * (35_999.050_29 - t * 0.000_153_7));
    let eccentricity = 0.016_708_634 - t * (0.000_042_037 + t * 0.000_000_126_7);
    let centre = (1.914_602 - t * (0.004_817 + t * 0.000_014)) * mean_anomaly.sin()
        + (0.019_993 - t * 0.000_101) * (2.0 * mean_anomaly).sin()
        + 0.000_289 * (3.0 * mean_anomaly).sin();
    // Aberration and nutation move the apparent sun a little.
    let node = deg(125.04 - 1_934.136 * t);
    let longitude = mean_longitude + (centre - 0.005_69 - 0.004_78 * node.sin()).to_radians();
    let obliquity = (23.439_291 - 0.013_004_2 * t + 0.002_56 * node.cos()).to_radians();
    let declination = (obliquity.sin() * longitude.sin()).asin();

    // Equation of time: sundial minus clock, in radians of rotation.
    let y = (obliquity / 2.0).tan().powi(2);
    let sundial = y * (2.0 * mean_longitude).sin() - 2.0 * eccentricity * mean_anomaly.sin()
        + 4.0 * eccentricity * y * mean_anomaly.sin() * (2.0 * mean_longitude).cos()
        - 0.5 * y * y * (4.0 * mean_longitude).sin()
        - 1.25 * eccentricity * eccentricity * (2.0 * mean_anomaly).sin();
    let hour_angle = deg(utc_days.rem_euclid(1.0) * 360.0 + place.longitude_deg - 180.0) + sundial;

    let (sin_lat, cos_lat) = place.latitude_deg.to_radians().sin_cos();
    let (sin_dec, cos_dec) = declination.sin_cos();
    let east = -cos_dec * hour_angle.sin();
    let north = sin_dec * cos_lat - cos_dec * hour_angle.cos() * sin_lat;
    let up = sin_dec * sin_lat + cos_dec * hour_angle.cos() * cos_lat;
    let geometric = up.atan2(east.hypot(north));
    SunPosition {
        azimuth_rad: east.atan2(north).rem_euclid(std::f64::consts::TAU),
        geometric_elevation_rad: geometric,
        elevation_rad: geometric + refraction_rad(geometric),
    }
}

/// How far the air lifts the sun at `elevation_rad`, for average air.
pub(crate) fn refraction_rad(elevation_rad: f64) -> f64 {
    let e = elevation_rad.to_degrees();
    let tan = elevation_rad.tan();
    let arcsec = if e > 85.0 {
        0.0
    } else if e > 5.0 {
        58.1 / tan - 0.07 / tan.powi(3) + 0.000_086 / tan.powi(5)
    } else if e > -0.575 {
        1_735.0 + e * (-518.2 + e * (103.4 + e * (-12.79 + e * 0.711)))
    } else {
        -20.774 / tan
    };
    (arcsec / 3_600.0).to_radians()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Geometric altitude and azimuth of the sun from the US Naval
    /// Observatory's celestial navigation service (aa.usno.navy.mil/api),
    /// read on 2026-12-22: UTC date and hour, latitude, longitude, altitude,
    /// azimuth, all in degrees.
    #[allow(clippy::type_complexity)]
    const USNO: [((i32, u8, u8), f64, f64, f64, f64, f64); 6] = [
        ((2024, 6, 21), 16.0, 36.7, -118.2, 38.314_729, 87.521_121),
        ((2024, 12, 21), 20.0, 40.0, -105.0, 24.959_832, 195.575_213),
        ((2025, 3, 20), 17.5, 51.5, 0.0, 5.897_684, 262.765_195),
        ((2026, 9, 10), 1.0, -33.9, 151.2, 49.186_795, 20.188_056),
        ((2025, 6, 21), 21.0, 69.65, 18.95, 5.016_964, 335.703_038),
        ((2026, 1, 15), 5.0, 1.35, 103.8, 67.264_951, 171.471_598),
    ];

    #[test]
    fn matches_the_naval_observatory() {
        for ((year, month, day), hour, latitude_deg, longitude_deg, altitude, azimuth) in USNO {
            // The clock's offset must not matter.
            for utc_offset_h in [0.0, -8.0, 10.0] {
                let place = Place {
                    latitude_deg,
                    longitude_deg,
                    utc_offset_h,
                };
                let date = Date { year, month, day };
                let sun = sun_position(&place, date, (hour + utc_offset_h) * 3_600.0);
                let up = sun.geometric_elevation_rad.to_degrees() - altitude;
                let round = sun.azimuth_rad.to_degrees() - azimuth;
                assert!(up.abs() < 0.02, "{date:?}: elevation off by {up}");
                assert!(round.abs() < 0.02, "{date:?}: azimuth off by {round}");
            }
        }
    }

    #[test]
    fn refraction_is_continuous_and_half_a_degree_at_the_horizon() {
        let at = |deg: f64| refraction_rad(deg.to_radians()).to_degrees();
        assert!((at(0.0) - 0.48).abs() < 0.01);
        for i in -2000..8900 {
            let e = f64::from(i) * 0.01;
            // At its steepest it changes as fast as the height itself.
            assert!((at(e) - at(e + 0.01)).abs() < 0.011, "{e}");
        }
    }

    #[test]
    fn dates_count_and_validate() {
        let d = |year, month, day| Date { year, month, day };
        assert_eq!(d(2000, 1, 1).days_from_2000(), 0);
        assert_eq!(d(2000, 3, 1).days_from_2000(), 60);
        assert_eq!(d(2001, 1, 1).days_from_2000(), 366);
        assert_eq!(d(1999, 12, 31).days_from_2000(), -1);
        assert!(d(2024, 2, 29).is_valid() && !d(2025, 2, 29).is_valid());
        assert!(!d(2025, 13, 1).is_valid() && !d(2025, 4, 31).is_valid());
        assert!(!d(2025, 4, 0).is_valid());
    }
}
