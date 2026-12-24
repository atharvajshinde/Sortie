//! The logbook: one entry per flight, saved in `logbook.ron`.

use std::path::Path;

use serde::{Deserialize, Serialize};
use sortie_sim::combat::CombatWorld;
use sortie_sim::ejection::{Ejection, Verdict};

use crate::store;

const FILE: &str = "logbook.ron";
/// Oldest entries are dropped beyond this many. Totals are kept separately.
const MAX_ENTRIES: usize = 500;

/// How a flight ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Outcome {
    Completed,
    Failed,
    /// Left before the mission ended, or free flight.
    #[default]
    Ended,
}

impl Outcome {
    pub fn label(self) -> &'static str {
        match self {
            Self::Completed => "Completed",
            Self::Failed => "Failed",
            Self::Ended => "Ended early",
        }
    }
}

/// What became of the pilot of a lost aircraft.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Fate {
    /// Stayed in the jet.
    #[default]
    Stayed,
    /// Ejected and lives.
    Lived,
    TooLow,
    TooFast,
}

impl Fate {
    fn of(e: Option<Ejection>) -> Self {
        match e.map(|e| e.verdict) {
            None => Self::Stayed,
            Some(Verdict::Lived) => Self::Lived,
            Some(Verdict::TooLow) => Self::TooLow,
            Some(Verdict::TooFast) => Self::TooFast,
        }
    }

    /// Why an ejection ended as it did.
    pub fn explained(self) -> Option<&'static str> {
        Some(match self {
            Self::Stayed => return None,
            Self::Lived => "The parachute opened in time.",
            Self::TooLow => {
                "The seat fired too late: too low for the sink rate, dive or bank. \
                 Eject earlier, wings level and climbing."
            }
            Self::TooFast => "The seat is made for 600 knots at most. Slow down before you eject.",
        })
    }
}

/// One flight.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    /// Seconds since 1970, UTC.
    pub date_unix_s: u64,
    /// Mission title, or "Free flight".
    pub title: String,
    pub free_flight: bool,
    pub map: String,
    pub outcome: Outcome,
    /// The mission's closing message.
    pub message: String,
    pub time_s: f64,
    pub kills: u32,
    pub hits: u32,
    pub landings: u32,
    pub rounds_fired: u32,
    pub missiles_fired: u32,
    pub fuel_left_kg: f64,
    pub aircraft_lost: bool,
    pub pilot: Fate,
    pub max_g: f64,
    pub max_mach: f64,
    pub max_altitude_m: f64,
}

/// Sums over every flight ever logged.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Totals {
    pub flights: u32,
    pub time_s: f64,
    pub kills: u32,
    pub landings: u32,
    pub aircraft_lost: u32,
    pub missions_completed: u32,
}

/// All logged flights, newest first.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Logbook {
    pub totals: Totals,
    pub entries: Vec<Entry>,
}

impl Logbook {
    pub fn load(config_dir: &Path) -> Self {
        store::load(&config_dir.join(FILE))
    }

    pub fn save(&self, config_dir: &Path) {
        store::save(&config_dir.join(FILE), self);
    }

    /// Adds a flight at the top.
    pub fn add(&mut self, e: Entry) {
        let t = &mut self.totals;
        t.flights += 1;
        t.time_s += e.time_s;
        t.kills += e.kills;
        t.landings += e.landings;
        t.aircraft_lost += u32::from(e.aircraft_lost);
        t.missions_completed += u32::from(e.outcome == Outcome::Completed);
        self.entries.insert(0, e);
        self.entries.truncate(MAX_ENTRIES);
    }
}

/// Watches a flight and fills in its logbook entry.
#[derive(Debug, Clone, Default)]
pub struct Recorder {
    entry: Entry,
    /// Seconds spent off the ground since the last landing.
    airborne_s: f64,
    last_time_s: f64,
    /// Rounds and missiles fired from aircraft lost before this one.
    fired_before: (u32, u32),
    lost_before: bool,
}

/// Off the ground for less than this is a bounce, not a flight.
const MIN_AIRBORNE_S: f64 = 5.0;
/// Flights shorter than this are not worth logging.
pub const MIN_LOGGED_S: f64 = 10.0;

impl Recorder {
    /// Starts recording a flight with this title over `map`.
    pub fn new(title: &str, free_flight: bool, map: &str) -> Self {
        Self {
            entry: Entry {
                title: title.to_owned(),
                free_flight,
                map: map.to_owned(),
                ..Entry::default()
            },
            ..Self::default()
        }
    }

    /// A fresh recording of the same kind of flight.
    pub fn restarted(&self) -> Self {
        Self::new(&self.entry.title, self.entry.free_flight, &self.entry.map)
    }

    /// The pilot goes on in a new aircraft within the same flight.
    pub fn next_aircraft(&mut self) {
        let e = &self.entry;
        self.fired_before = (e.rounds_fired, e.missiles_fired);
        self.lost_before = e.aircraft_lost;
        self.airborne_s = 0.0;
    }

    /// Takes in the state after a simulation step.
    pub fn observe(&mut self, world: &CombatWorld) {
        let p = world.player();
        let dt = (world.sim_time_s - self.last_time_s).max(0.0);
        self.last_time_s = world.sim_time_s;
        self.track_ground(p.state.gear.weight_on_wheels, p.state.gear.crashed, dt);
        let e = &mut self.entry;
        e.time_s = world.sim_time_s;
        e.kills = world.player_kills;
        e.hits = world.player_hits;
        let (rounds, missiles) = self.fired_before;
        e.rounds_fired = rounds
            + u32::from(
                world
                    .gun_spec
                    .capacity_rounds
                    .saturating_sub(p.gun.rounds_left),
            );
        e.missiles_fired = missiles
            + u32::from(p.aim9_carried.saturating_sub(p.aim9_count))
            + u32::from(p.aim120_carried.saturating_sub(p.aim120_count));
        e.fuel_left_kg = p.state.fuel_kg;
        let lost = !p.is_manned() || p.state.gear.crashed;
        e.aircraft_lost = lost || self.lost_before;
        if lost {
            e.pilot = Fate::of(p.state.ejection);
        }
        // The simulation settles in the first second; its spikes are not flying.
        if world.sim_time_s > 1.0 && !lost {
            e.max_g = e.max_g.max(p.state.nz_g);
        }
        e.max_mach = e.max_mach.max(p.state.mach);
        e.max_altitude_m = e.max_altitude_m.max(p.state.altitude_m());
    }

    fn track_ground(&mut self, on_ground: bool, crashed: bool, dt_s: f64) {
        if !on_ground {
            self.airborne_s += dt_s;
        } else {
            if self.airborne_s >= MIN_AIRBORNE_S && !crashed {
                self.entry.landings += 1;
            }
            self.airborne_s = 0.0;
        }
    }

    /// The entry so far, stamped with the outcome and the time now.
    pub fn finish(&self, outcome: Outcome, message: &str) -> Entry {
        Entry {
            outcome,
            message: message.to_owned(),
            date_unix_s: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            ..self.entry.clone()
        }
    }
}

/// `22 Dec 2026` for a time in seconds since 1970 (UTC).
pub fn date_label(unix_s: u64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    // Days since 1 March 0000, so leap days fall at the end of a year
    // (H. Hinnant, "chrono-Compatible Low-Level Date Algorithms").
    let z = unix_s / 86_400 + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!("{day} {} {year}", MONTHS[(month - 1) as usize])
}

/// Flight time, e.g. `4 min 07 s` or `12 h 30 min`.
pub fn duration_label(seconds: f64) -> String {
    let t = seconds.max(0.0).round() as u64;
    match t {
        0..60 => format!("{t} s"),
        60..3600 => format!("{} min {:02} s", t / 60, t % 60),
        _ => format!("{} h {:02} min", t / 3600, t % 3600 / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_right_around_leap_days() {
        assert_eq!(date_label(0), "1 Jan 1970");
        assert_eq!(date_label(951_782_400), "29 Feb 2000");
        assert_eq!(date_label(951_868_800), "1 Mar 2000");
        assert_eq!(date_label(1_798_761_599), "31 Dec 2026");
    }

    #[test]
    fn durations_read_naturally() {
        assert_eq!(duration_label(42.4), "42 s");
        assert_eq!(duration_label(247.0), "4 min 07 s");
        assert_eq!(duration_label(45_000.0), "12 h 30 min");
    }

    #[test]
    fn a_bounce_is_not_a_landing() {
        let mut r = Recorder::default();
        r.track_ground(true, false, 1.0);
        r.track_ground(false, false, 0.4);
        r.track_ground(true, false, 0.1);
        assert_eq!(r.entry.landings, 0);
        r.track_ground(false, false, 60.0);
        r.track_ground(true, false, 0.1);
        r.track_ground(true, false, 0.1);
        assert_eq!(r.entry.landings, 1);
        r.track_ground(false, false, 60.0);
        r.track_ground(true, true, 0.1);
        assert_eq!(r.entry.landings, 1);
    }

    #[test]
    fn totals_outlive_dropped_entries_and_a_restart() {
        let dir = std::env::temp_dir().join(format!("sortie-log-{}", std::process::id()));
        let mut log = Logbook::default();
        for _ in 0..MAX_ENTRIES + 3 {
            log.add(Entry {
                kills: 1,
                time_s: 60.0,
                ..Entry::default()
            });
        }
        assert_eq!(log.entries.len(), MAX_ENTRIES);
        assert_eq!(log.totals.kills, 503);
        log.save(&dir);
        assert_eq!(Logbook::load(&dir), log);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
