//! Where the stars and the moon stand for a place, a date and a time.
//!
//! Sidereal time, precession and the largest terms of the moon's motion from
//! Meeus, *Astronomical Algorithms* (1998), ch. 12, 21 and 47. The moon is
//! good to about 0.05 degrees, a tenth of its width.
//!
//! Directions are unit vectors in the world's axes: x east, y up, z south.

use glam::{DMat3, DVec3};

use crate::eclipse::{Eclipse, ShadowNear};
use crate::sun::{DAY_S, Date, Place, refraction_rad, sun_position};

/// Mean radius of the Earth, km.
const EARTH_RADIUS_KM: f64 = 6_371.0;
/// How far the even time of the planets' motion is ahead of the clock's,
/// seconds. It grows by less than a second a year.
const DYNAMICAL_AHEAD_S: f64 = 70.0;

/// The night side of the sky at one moment, and the moon before the sun.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NightSky {
    /// Turns directions of the star catalogue (equator and equinox of 2000)
    /// into directions in the world.
    pub from_catalogue: DMat3,
    /// Towards the moon as it appears.
    pub moon_dir: DVec3,
    /// Lit share of the moon's disc, 0 new to 1 full.
    pub moon_lit: f64,
    /// What the moon covers of the sun, where a mission has an eclipse.
    pub eclipse: Eclipse,
    /// The shadow that does it.
    pub shadow: Option<ShadowNear>,
}

impl Default for NightSky {
    /// No moon, and the stars as from the north pole.
    fn default() -> Self {
        Self {
            from_catalogue: DMat3::from_cols(DVec3::X, DVec3::NEG_Z, DVec3::Y),
            moon_dir: DVec3::NEG_Y,
            moon_lit: 0.0,
            eclipse: Eclipse::default(),
            shadow: None,
        }
    }
}

impl NightSky {
    /// The sky over `place`, `time_s` seconds after midnight local standard
    /// time on `date`.
    pub fn at(place: &Place, date: Date, time_s: f64) -> Self {
        let utc_days = date.days_from_2000() as f64 + time_s / DAY_S - place.utc_offset_h / 24.0;
        let to_world = horizon_from_equator(place, utc_days);
        let centuries = (utc_days - 0.5 + DYNAMICAL_AHEAD_S / DAY_S) / 36_525.0;
        let (from_centre, distance_km) = moon_from_earth(centuries);
        let from_centre = to_world * from_centre;
        // We stand on the surface, not at the centre of the Earth.
        let seen = (from_centre * distance_km - DVec3::Y * EARTH_RADIUS_KM).normalize();
        let sun = sun_position(place, date, time_s);
        let (sin, cos) = sun.geometric_elevation_rad.sin_cos();
        let (east, north) = sun.azimuth_rad.sin_cos();
        let sun = DVec3::new(cos * east, sin, -cos * north);
        Self {
            from_catalogue: to_world * precession(centuries),
            moon_dir: refracted(seen),
            moon_lit: 0.5 * (1.0 - from_centre.dot(sun)),
            eclipse: Eclipse::default(),
            shadow: None,
        }
    }
}

/// Raises a direction as the air does.
fn refracted(dir: DVec3) -> DVec3 {
    let elevation = dir.y.clamp(-1.0, 1.0).asin();
    let (sin, cos) = (elevation + refraction_rad(elevation)).sin_cos();
    let flat = DVec3::new(dir.x, 0.0, dir.z).normalize_or_zero();
    flat * cos + DVec3::Y * sin
}

/// Unit vector from two angles in radians: round the z axis, then up.
fn unit(round: f64, up: f64) -> DVec3 {
    let (sr, cr) = round.sin_cos();
    let (su, cu) = up.sin_cos();
    DVec3::new(cu * cr, cu * sr, su)
}

/// Turns the equator of the day into the world's axes at `place`. Equatorial
/// axes: x to the equinox, z to the north pole.
fn horizon_from_equator(place: &Place, utc_days: f64) -> DMat3 {
    let since_noon = utc_days - 0.5;
    let t = since_noon / 36_525.0;
    let greenwich_deg = 280.460_618_37 + 360.985_647_366_29 * since_noon + 0.000_387_933 * t * t;
    let sidereal = (greenwich_deg + place.longitude_deg).rem_euclid(360.0);
    let (st, ct) = sidereal.to_radians().sin_cos();
    let (sl, cl) = place.latitude_deg.to_radians().sin_cos();
    let east = DVec3::new(-st, ct, 0.0);
    let up = DVec3::new(cl * ct, cl * st, sl);
    let north = DVec3::new(-sl * ct, -sl * st, cl);
    DMat3::from_cols(east, up, -north).transpose()
}

/// Turns the equator of 2000 into that of the day.
fn precession(centuries: f64) -> DMat3 {
    let deg = |per_century: f64| (per_century * centuries).to_radians();
    let (zeta, z, theta) = (deg(0.640_616), deg(0.640_616), deg(0.556_753));
    DMat3::from_rotation_z(z) * DMat3::from_rotation_y(-theta) * DMat3::from_rotation_z(zeta)
}

/// Direction to the moon from the centre of the Earth in the equatorial axes
/// of the day, and its distance in km.
fn moon_from_earth(t: f64) -> (DVec3, f64) {
    let deg = |a: f64| a.rem_euclid(360.0).to_radians();
    let longitude = 218.316_447_7 + 481_267.881_234 * t;
    // From the sun; the sun's and the moon's from their nearest points; the
    // moon's from where it crosses the ecliptic.
    let d = deg(297.850_192_1 + 445_267.111_403 * t);
    let m = deg(357.529_109_2 + 35_999.050_291 * t);
    let n = deg(134.963_396_4 + 477_198.867_506 * t);
    let f = deg(93.272_095 + 483_202.017_523 * t);
    // The Earth's orbit gets rounder.
    let e = 1.0 - 0.002_516 * t;

    // Multiples of the four angles, then millionths of a degree.
    const LONGITUDE: [([i8; 4], f64); 18] = [
        ([0, 0, 1, 0], 6_288_774.0),
        ([2, 0, -1, 0], 1_274_027.0),
        ([2, 0, 0, 0], 658_314.0),
        ([0, 0, 2, 0], 213_618.0),
        ([0, 1, 0, 0], -185_116.0),
        ([0, 0, 0, 2], -114_332.0),
        ([2, 0, -2, 0], 58_793.0),
        ([2, -1, -1, 0], 57_066.0),
        ([2, 0, 1, 0], 53_322.0),
        ([2, -1, 0, 0], 45_758.0),
        ([0, 1, -1, 0], -40_923.0),
        ([1, 0, 0, 0], -34_720.0),
        ([0, 1, 1, 0], -30_383.0),
        ([2, 0, 0, -2], 15_327.0),
        ([0, 0, 1, 2], -12_528.0),
        ([0, 0, 1, -2], 10_980.0),
        ([4, 0, -1, 0], 10_675.0),
        ([0, 0, 3, 0], 10_034.0),
    ];
    const LATITUDE: [([i8; 4], f64); 8] = [
        ([0, 0, 0, 1], 5_128_122.0),
        ([0, 0, 1, 1], 280_602.0),
        ([0, 0, 1, -1], 277_693.0),
        ([2, 0, 0, -1], 173_237.0),
        ([2, 0, -1, 1], 55_413.0),
        ([2, 0, -1, -1], 46_271.0),
        ([2, 0, 0, 1], 32_573.0),
        ([0, 0, 2, 1], 17_198.0),
    ];
    // Kilometres.
    const DISTANCE: [([i8; 4], f64); 4] = [
        ([0, 0, 1, 0], -20_905.0),
        ([2, 0, -1, 0], -3_699.0),
        ([2, 0, 0, 0], -2_956.0),
        ([0, 0, 2, 0], -570.0),
    ];
    let angle = |k: &[i8; 4]| {
        let [kd, km, kn, kf] = k.map(f64::from);
        kd * d + km * m + kn * n + kf * f
    };
    let weight = |k: &[i8; 4]| if k[1] == 0 { 1.0 } else { e };
    let sines = |terms: &[([i8; 4], f64)]| -> f64 {
        let sum: f64 = terms
            .iter()
            .map(|(k, a)| a * weight(k) * angle(k).sin())
            .sum();
        sum * 1e-6
    };
    let cosines: f64 = DISTANCE.iter().map(|(k, a)| a * angle(k).cos()).sum();
    let ecliptic = unit(
        deg(longitude + sines(&LONGITUDE)),
        sines(&LATITUDE).to_radians(),
    );
    let tilt = (23.439_291 - 0.013_004_2 * t).to_radians();
    (DMat3::from_rotation_x(tilt) * ecliptic, 385_001.0 + cosines)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Degrees between two unit vectors.
    fn apart(a: DVec3, b: DVec3) -> f64 {
        a.cross(b).length().atan2(a.dot(b)).to_degrees()
    }

    /// World direction from altitude and azimuth in degrees.
    fn horizontal(altitude: f64, azimuth: f64) -> DVec3 {
        let v = unit(azimuth.to_radians(), altitude.to_radians());
        DVec3::new(v.y, v.z, -v.x)
    }

    type Moment = ((i32, u8, u8), f64, f64, f64);
    // UTC date and hour, latitude, longitude.
    const SIERRA: Moment = ((2024, 6, 21), 5.0, 36.7, -118.2);
    const GREECE: Moment = ((2024, 12, 15), 20.0, 40.0, 20.0);
    const LONDON: Moment = ((2025, 3, 14), 6.5, 51.5, 0.0);
    const SYDNEY: Moment = ((2026, 9, 10), 20.0, -33.9, 151.2);
    const OWENS: Moment = ((2026, 6, 22), 5.5, 36.72, -118.16);

    fn moment(m: Moment) -> (Place, Date, f64) {
        let ((year, month, day), hour, latitude_deg, longitude_deg) = m;
        let place = Place {
            latitude_deg,
            longitude_deg,
            utc_offset_h: 0.0,
        };
        (place, Date { year, month, day }, hour * 3_600.0)
    }

    /// Altitudes and azimuths below are from the US Naval Observatory's
    /// celestial navigation service (aa.usno.navy.mil/api), read on
    /// 2026-12-23: from the centre of the Earth, without refraction.
    #[test]
    fn the_moon_matches_the_naval_observatory() {
        for (m, altitude, azimuth) in [
            (SIERRA, 18.993_482, 150.361_72),
            (GREECE, 51.124_843, 92.882_602),
            (LONDON, -1.071_232, 275.849_59),
            (SYDNEY, 2.284_376, 82.387_19),
            (OWENS, 26.777_265, 241.179_494),
        ] {
            let (place, date, time_s) = moment(m);
            let utc_days = date.days_from_2000() as f64 + time_s / DAY_S;
            let t = (utc_days - 0.5 + DYNAMICAL_AHEAD_S / DAY_S) / 36_525.0;
            let (dir, km) = moon_from_earth(t);
            let off = apart(
                horizon_from_equator(&place, utc_days) * dir,
                horizontal(altitude, azimuth),
            );
            assert!(off < 0.08, "{date:?}: {off} degrees off");
            assert!((356_000.0..407_000.0).contains(&km));
            // Seen from the ground it stands up to a degree lower.
            let seen = NightSky::at(&place, date, time_s).moon_dir;
            let drop = apart(seen, horizontal(altitude, azimuth));
            assert!((0.2..1.1).contains(&drop), "{date:?}: {drop}");
        }
    }

    #[test]
    fn the_moon_has_its_phase() {
        // Meeus, examples 47.a and 48.a: 1992-04-12, 0h dynamical time.
        let t = -0.077_221_081_451;
        let (dir, km) = moon_from_earth(t);
        let want = unit(134.688_47_f64.to_radians(), 13.768_368_f64.to_radians());
        assert!(apart(dir, want) < 0.03);
        assert!((km - 368_410.0).abs() < 800.0, "{km}");
        // Lit shares from the Naval Observatory for the day, to a percent.
        for (m, lit) in [(SIERRA, 0.99), (GREECE, 1.0), (LONDON, 1.0), (SYDNEY, 0.01)] {
            let (place, date, time_s) = moment(m);
            let got = NightSky::at(&place, date, time_s).moon_lit;
            assert!((got - lit).abs() < 0.03, "{date:?}: {got}");
        }
    }

    #[test]
    fn stars_match_the_naval_observatory() {
        // Catalogue places in degrees: right ascension and declination.
        let vega = (279.234_735, 38.783_689);
        let arcturus = (213.915_3, 19.182_409);
        let sirius = (101.287_155, -16.716_116);
        let canopus = (95.987_958, -52.695_661);
        let polaris = (37.954_561, 89.264_109);
        for (m, (ra, dec), altitude, azimuth) in [
            (SIERRA, vega, 48.818_172, 70.424_355),
            (SIERRA, arcturus, 69.231_978, 215.206_848),
            (GREECE, sirius, 12.622_854, 124.989_495),
            (LONDON, polaris, 51.047_327, 0.689_719),
            (SYDNEY, canopus, 68.332_163, 154.748_68),
            (OWENS, vega, 54.948_907, 72.655_84),
        ] {
            let (place, date, time_s) = moment(m);
            let sky = NightSky::at(&place, date, time_s);
            let dir = sky.from_catalogue * unit(f64::to_radians(ra), f64::to_radians(dec));
            let off = apart(dir, horizontal(altitude, azimuth));
            assert!(off < 0.03, "{date:?} {ra}: {off} degrees off");
        }
    }

    #[test]
    fn the_sky_turns_rigidly() {
        let (place, date, time_s) = moment(OWENS);
        for k in 0..24 {
            let sky = NightSky::at(&place, date, time_s + f64::from(k) * 3_600.0);
            assert!((sky.from_catalogue.determinant() - 1.0).abs() < 1e-9);
            assert!((sky.moon_dir.length() - 1.0).abs() < 1e-9);
        }
        assert!((NightSky::default().from_catalogue.determinant() - 1.0).abs() < 1e-9);
    }
}
