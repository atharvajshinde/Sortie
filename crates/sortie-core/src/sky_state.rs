//! The day a flight takes place on: date, time and haze, read from
//! `data/sky/<name>.ron`. The same state over the same place always gives
//! the same sky.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::night::NightSky;
use crate::sun::{DAY_S, Date, Place, SunPosition, sun_position};

/// The sky used where nothing names one.
pub const DEFAULT_SKY: &str = "morning";

/// Errors from reading a sky file.
#[derive(Debug, thiserror::Error)]
pub enum SkyStateError {
    /// The file could not be read.
    #[error("cannot read sky {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// The file is not a valid sky.
    #[error("invalid sky {path}: {message}")]
    Invalid { path: PathBuf, message: String },
}

/// Which side of noon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HalfDay {
    Morning,
    Evening,
}

/// Time of day at the start of a flight.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum StartTime {
    /// Local standard time.
    Clock { hour: u8, minute: u8 },
    /// The moment the sun stands this high, so one preset looks alike on
    /// every map. A height the sun does not reach that day gives noon or
    /// midnight.
    SunAt { elevation_deg: f64, half: HalfDay },
    /// The sun at its highest.
    Noon,
}

/// Wind at the height of the low clouds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Wind {
    /// Compass direction it blows from, in degrees.
    pub from_deg: f64,
    pub speed_mps: f64,
}

impl Default for Wind {
    /// A light westerly.
    fn default() -> Self {
        Self {
            from_deg: 265.0,
            speed_mps: 9.0,
        }
    }
}

impl Wind {
    /// Unit vector it blows towards: x east, z south, as in the world.
    pub fn towards(&self) -> [f64; 2] {
        let from = self.from_deg.to_radians();
        [-from.sin(), from.cos()]
    }
}

/// The low clouds of a day, and the air that goes with them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Weather {
    /// Hardly a cloud, and far sight.
    Clear,
    /// Fair-weather cumulus with much blue between.
    #[default]
    Scattered,
    /// More cloud than sky, with towers.
    Broken,
    /// A closed grey deck.
    Overcast,
    /// Thunderclouds over a dark, ragged layer.
    Storm,
}

impl Weather {
    /// From the best to the worst.
    pub const ALL: [Self; 5] = [
        Self::Clear,
        Self::Scattered,
        Self::Broken,
        Self::Overcast,
        Self::Storm,
    ];

    /// Name on the command line and in menus.
    pub fn name(self) -> &'static str {
        match self {
            Self::Clear => "clear",
            Self::Scattered => "scattered",
            Self::Broken => "broken",
            Self::Overcast => "overcast",
            Self::Storm => "storm",
        }
    }

    /// The weather called `name`.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|w| w.name() == name)
    }

    /// Share of the daylight left below its clouds by what lies above them:
    /// under a thunderstorm the ice of the anvils and layers in between.
    pub fn light_below(self) -> f32 {
        match self {
            Self::Clear | Self::Scattered | Self::Broken => 1.0,
            Self::Overcast => 0.85,
            Self::Storm => 0.36,
        }
    }

    /// Extinction of the thick air under its clouds, per metre (estimated).
    pub fn murk_per_m(self) -> f64 {
        match self {
            Self::Clear | Self::Scattered | Self::Broken => 0.0,
            Self::Overcast => 1.0 / 32_000.0,
            Self::Storm => 1.0 / 13_000.0,
        }
    }

    /// How fast the billows of its clouds rise and roll, m/s (estimated).
    pub fn churn_mps(self) -> f64 {
        match self {
            Self::Clear => 0.8,
            Self::Scattered | Self::Overcast => 1.5,
            Self::Broken => 2.5,
            Self::Storm => 7.0,
        }
    }

    /// Wind at the height of its clouds.
    pub fn wind(self) -> Wind {
        let speed_mps = match self {
            Self::Clear => 6.0,
            Self::Scattered => 9.0,
            Self::Broken => 12.0,
            Self::Overcast => 11.0,
            Self::Storm => 18.0,
        };
        Wind {
            speed_mps,
            ..Wind::default()
        }
    }
}

/// A day and its air.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SkyState {
    pub date: Date,
    pub time: StartTime,
    /// Amount of haze against what is usual for the map.
    #[serde(default = "usual_haze")]
    pub haze: f64,
    #[serde(default)]
    pub wind: Wind,
    /// Share of the sky under cirrus, 0 to 1.
    #[serde(default = "usual_cirrus")]
    pub cirrus: f64,
    /// Share of the sky under the middle layer (altocumulus), 0 to 1.
    #[serde(default = "usual_middle")]
    pub middle: f64,
    /// The low clouds.
    #[serde(default)]
    pub weather: Weather,
}

fn usual_haze() -> f64 {
    1.0
}

fn usual_cirrus() -> f64 {
    0.45
}

fn usual_middle() -> f64 {
    0.25
}

impl Default for SkyState {
    /// A clear midsummer mid-morning, as in `data/sky/morning.ron`.
    fn default() -> Self {
        Self {
            date: Date {
                year: 2026,
                month: 6,
                day: 21,
            },
            time: StartTime::SunAt {
                elevation_deg: 30.0,
                half: HalfDay::Morning,
            },
            haze: usual_haze(),
            wind: Wind::default(),
            cirrus: usual_cirrus(),
            middle: usual_middle(),
            weather: Weather::default(),
        }
    }
}

impl SkyState {
    /// The same time of day in another weather. Sky files are written for
    /// [`Weather::Scattered`]; the others change haze and high clouds too.
    pub fn in_weather(self, weather: Weather) -> Self {
        let (haze, cirrus, middle) = match weather {
            Weather::Clear => (0.7, 0.4 * self.cirrus, 0.0),
            Weather::Scattered => (1.0, self.cirrus, self.middle),
            Weather::Broken => (1.2, self.cirrus, self.middle.max(0.35)),
            Weather::Overcast => (1.9, 0.6, 0.6),
            // The towers reach up to where the middle layer would be.
            Weather::Storm => (2.4, 0.7, 0.0),
        };
        Self {
            haze: (self.haze * haze).min(20.0),
            wind: weather.wind(),
            cirrus,
            middle,
            weather,
            ..self
        }
    }

    /// Loads the sky called `name` from `<data_dir>/sky/`.
    pub fn load(data_dir: &Path, name: &str) -> Result<Self, SkyStateError> {
        let path = data_dir.join("sky").join(format!("{name}.ron"));
        let invalid = |message: String| SkyStateError::Invalid {
            path: path.clone(),
            message,
        };
        let text = std::fs::read_to_string(&path).map_err(|source| SkyStateError::Io {
            path: path.clone(),
            source,
        })?;
        let state: Self = ron::from_str(&text).map_err(|e| invalid(e.to_string()))?;
        state.check().map_err(|e| invalid(e.to_owned()))?;
        Ok(state)
    }

    fn check(&self) -> Result<(), &'static str> {
        if !self.date.is_valid() {
            return Err("no such date");
        }
        if !(0.1..=20.0).contains(&self.haze) {
            return Err("haze must be from 0.1 to 20");
        }
        if !(0.0..=60.0).contains(&self.wind.speed_mps) || !self.wind.from_deg.is_finite() {
            return Err("wind must be from 0 to 60 m/s");
        }
        if ![self.cirrus, self.middle]
            .iter()
            .all(|c| (0.0..=1.0).contains(c))
        {
            return Err("cloud layers must cover from 0 to 1");
        }
        match self.time {
            StartTime::Clock { hour, minute } if hour > 23 || minute > 59 => Err("no such time"),
            StartTime::SunAt { elevation_deg, .. } if !(-90.0..=90.0).contains(&elevation_deg) => {
                Err("sun elevation must be from -90 to 90")
            }
            _ => Ok(()),
        }
    }

    /// Starts this day's clock at `place`.
    pub fn at(&self, place: Place) -> SkyClock {
        let height = |s: f64| sun_position(&place, self.date, s).elevation_rad;
        // The sun is highest within an hour of 12:00 local time, give or
        // take what the time zone is off by.
        let clock_noon = (12.0 + place.utc_offset_h - place.longitude_deg / 15.0) * 3_600.0;
        let noon = bisect(clock_noon - 3_600.0, clock_noon + 3_600.0, |s| {
            height(s + 30.0) > height(s - 30.0)
        });
        let start_s = match self.time {
            StartTime::Clock { hour, minute } => {
                f64::from(hour) * 3_600.0 + f64::from(minute) * 60.0
            }
            StartTime::Noon => noon,
            StartTime::SunAt {
                elevation_deg,
                half,
            } => {
                let want = elevation_deg.to_radians();
                match half {
                    HalfDay::Morning => bisect(noon - DAY_S / 2.0, noon, |s| height(s) < want),
                    HalfDay::Evening => bisect(noon, noon + DAY_S / 2.0, |s| height(s) > want),
                }
            }
        };
        SkyClock {
            place,
            date: self.date,
            start_s,
        }
    }
}

/// The point in `lo..hi` where `before` stops being true.
fn bisect(mut lo: f64, mut hi: f64, before: impl Fn(f64) -> bool) -> f64 {
    for _ in 0..40 {
        let mid = 0.5 * (lo + hi);
        if before(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

/// A running day at one place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkyClock {
    place: Place,
    date: Date,
    start_s: f64,
}

impl SkyClock {
    /// Sun position `elapsed_s` seconds into the flight.
    pub fn sun(&self, elapsed_s: f64) -> SunPosition {
        sun_position(&self.place, self.date, self.start_s + elapsed_s)
    }

    /// Stars and moon `elapsed_s` seconds into the flight.
    pub fn night(&self, elapsed_s: f64) -> NightSky {
        NightSky::at(&self.place, self.date, self.start_s + elapsed_s)
    }

    /// Local standard time `elapsed_s` seconds into the flight, in seconds
    /// after midnight.
    pub fn local_time_s(&self, elapsed_s: f64) -> f64 {
        (self.start_s + elapsed_s).rem_euclid(DAY_S)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWENS_VALLEY: Place = Place {
        latitude_deg: 36.72,
        longitude_deg: -118.16,
        utc_offset_h: -8.0,
    };

    fn sun_at(elevation_deg: f64, half: HalfDay) -> SkyState {
        SkyState {
            time: StartTime::SunAt {
                elevation_deg,
                half,
            },
            ..SkyState::default()
        }
    }

    #[test]
    fn sun_height_picks_the_right_side_of_noon() {
        for deg in [-6.0, 0.5, 8.0, 30.0, 60.0] {
            for (half, east) in [(HalfDay::Morning, true), (HalfDay::Evening, false)] {
                let sun = sun_at(deg, half).at(OWENS_VALLEY).sun(0.0);
                assert!((sun.elevation_rad.to_degrees() - deg).abs() < 0.01);
                assert_eq!(
                    sun.azimuth_rad < std::f64::consts::PI,
                    east,
                    "{deg} {half:?}"
                );
            }
        }
    }

    #[test]
    fn wind_blows_away_from_where_it_comes_from() {
        let towards = |from_deg| {
            Wind {
                from_deg,
                speed_mps: 1.0,
            }
            .towards()
            .map(|v| v.round())
        };
        // From the west: to the east. From the north: to the south.
        assert_eq!(towards(270.0), [1.0, 0.0]);
        assert_eq!(towards(0.0), [0.0, 1.0]);
    }

    #[test]
    fn noon_is_the_top_of_the_day() {
        let noon = SkyState {
            time: StartTime::Noon,
            ..SkyState::default()
        }
        .at(OWENS_VALLEY);
        let top = noon.sun(0.0);
        // 90 - 36.72 + 23.44 at midsummer.
        assert!((top.elevation_rad.to_degrees() - 76.72).abs() < 0.02);
        for s in [-1_200.0, 1_200.0] {
            assert!(noon.sun(s).elevation_rad < top.elevation_rad);
        }
        // A height that is never reached falls back to noon.
        let high = sun_at(89.0, HalfDay::Evening).at(OWENS_VALLEY);
        assert!((high.local_time_s(0.0) - noon.local_time_s(0.0)).abs() < 60.0);
    }

    #[test]
    fn clock_times_and_elapsed_time_add_up() {
        let state = SkyState {
            time: StartTime::Clock {
                hour: 23,
                minute: 30,
            },
            ..SkyState::default()
        };
        let clock = state.at(OWENS_VALLEY);
        assert_eq!(clock.local_time_s(0.0), 84_600.0);
        assert_eq!(clock.local_time_s(3_600.0), 1_800.0);
        // The sun moves smoothly through midnight.
        let before = clock.sun(1_799.0).elevation_rad;
        let after = clock.sun(1_801.0).elevation_rad;
        assert!((before - after).abs() < 1e-3);
    }

    #[test]
    fn every_shipped_sky_loads_and_the_default_matches_its_file() {
        let data = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../data"));
        for name in ["dawn", "morning", "noon", "golden_hour", "dusk"] {
            SkyState::load(data, name).unwrap_or_else(|e| panic!("{e}"));
        }
        for (name, lit, up) in [
            ("moonlight", 0.97..1.01, 40.0..70.0),
            ("starlight", 0.0..0.05, -90.0..0.0),
        ] {
            let sky = SkyState::load(data, name).unwrap_or_else(|e| panic!("{e}"));
            let clock = sky.at(OWENS_VALLEY);
            let night = clock.night(0.0);
            let height = night.moon_dir.y.asin().to_degrees();
            assert!(lit.contains(&night.moon_lit), "{name}: {}", night.moon_lit);
            assert!(up.contains(&height), "{name}: {height}");
            assert!(clock.sun(0.0).elevation_rad.to_degrees() < -18.0, "{name}");
        }
        assert_eq!(
            SkyState::load(data, DEFAULT_SKY).expect("default sky"),
            SkyState::default()
        );
        assert!(SkyState::load(data, "no_such_sky").is_err());
    }

    #[test]
    fn weather_keeps_the_time_and_has_a_name() {
        let day = SkyState::default();
        for w in Weather::ALL {
            let s = day.in_weather(w);
            assert_eq!((s.time, s.date, s.weather), (day.time, day.date, w));
            assert!(s.check().is_ok());
            assert_eq!(Weather::named(w.name()), Some(w));
        }
        assert_eq!(day.in_weather(Weather::Scattered), day);
        assert_eq!(Weather::named("hail"), None);
    }

    #[test]
    fn nonsense_is_refused() {
        let ok = SkyState::default();
        assert!(ok.check().is_ok());
        let clock = StartTime::Clock {
            hour: 24,
            minute: 0,
        };
        let date = Date {
            month: 0,
            ..ok.date
        };
        for bad in [
            SkyState { haze: 0.0, ..ok },
            SkyState { cirrus: 1.1, ..ok },
            SkyState { middle: -0.1, ..ok },
            SkyState {
                wind: Wind {
                    speed_mps: 90.0,
                    ..ok.wind
                },
                ..ok
            },
            SkyState {
                haze: f64::NAN,
                ..ok
            },
            SkyState { time: clock, ..ok },
            SkyState { date, ..ok },
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
    }
}
