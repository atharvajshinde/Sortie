//! The logbook: one entry per flight, saved in `logbook.ron`.

use std::collections::BTreeMap;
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
    /// Folder of the jet; empty for flights from before 0.8.0.
    pub jet: String,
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

/// Sums over every flight in one jet.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct JetTotals {
    pub flights: u32,
    pub time_s: f64,
    pub landings: u32,
    pub aircraft_lost: u32,
}

/// All logged flights, newest first.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Logbook {
    pub totals: Totals,
    /// By the folder of the jet.
    pub jets: BTreeMap<String, JetTotals>,
    pub entries: Vec<Entry>,
}

impl Logbook {
    pub fn load(config_dir: &Path) -> Self {
        store::load(&config_dir.join(FILE))
    }

    pub fn save(&self, config_dir: &Path) {
        store::save(&config_dir.join(FILE), self);
    }

    /// What was flown in this jet.
    pub fn in_jet(&self, jet: &str) -> JetTotals {
        self.jets.get(jet).copied().unwrap_or_default()
    }

    /// Whether some flights are older than the totals of each jet.
    pub fn has_flights_without_jet(&self) -> bool {
        let known: u32 = self.jets.values().map(|j| j.flights).sum();
        known < self.totals.flights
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
        let j = self.jets.entry(e.jet.clone()).or_default();
        j.flights += 1;
        j.time_s += e.time_s;
        j.landings += e.landings;
        j.aircraft_lost += u32::from(e.aircraft_lost);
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
    /// Starts recording a flight with this title over `map` in `jet`.
    pub fn new(title: &str, free_flight: bool, map: &str, jet: &str) -> Self {
        Self {
            entry: Entry {
                title: title.to_owned(),
                free_flight,
                map: map.to_owned(),
                jet: jet.to_owned(),
                ..Entry::default()
            },
            ..Self::default()
        }
    }

    /// A fresh recording of the same kind of flight.
    pub fn restarted(&self) -> Self {
        let e = &self.entry;
        Self::new(&e.title, e.free_flight, &e.map, &e.jet)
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
        e.rounds_fired =
            rounds + u32::from(p.gun.capacity_rounds.saturating_sub(p.gun.rounds_left));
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
    fn each_jet_has_its_own_totals_and_old_logbooks_load() {
        // As 0.7.0 wrote it.
        let old = r#"(totals: (flights: 2, time_s: 90.0, kills: 1, landings: 1,
            aircraft_lost: 0, missions_completed: 1), entries: [(date_unix_s: 5,
            title: "Fuel", free_flight: false, map: "Sierra Range", outcome: Completed,
            message: "", time_s: 60.0, kills: 0, hits: 0, landings: 1, rounds_fired: 0,
            missiles_fired: 0, fuel_left_kg: 900.0, aircraft_lost: false, pilot: Stayed,
            max_g: 4.0, max_mach: 0.8, max_altitude_m: 3000.0)])"#;
        let mut log: Logbook = ron::from_str(old).expect("an old logbook");
        assert_eq!((log.totals.flights, log.entries.len()), (2, 1));
        assert!(log.has_flights_without_jet());
        assert_eq!(log.in_jet("f16c"), JetTotals::default());
        for (jet, landings) in [("f16c", 1), ("f16c", 2), ("f22a", 0)] {
            log.add(Entry {
                jet: jet.to_owned(),
                time_s: 60.0,
                landings,
                aircraft_lost: landings == 0,
                ..Entry::default()
            });
        }
        let f16c = JetTotals {
            flights: 2,
            time_s: 120.0,
            landings: 3,
            aircraft_lost: 0,
        };
        assert_eq!(log.in_jet("f16c"), f16c);
        assert_eq!(log.in_jet("f22a").aircraft_lost, 1);
        assert_eq!(log.totals.flights, 5);
        let mut new = Logbook::default();
        new.add(Entry::default());
        assert!(!new.has_flights_without_jet());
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

    #[test]
    fn legacy_0_9_1_logbook_with_bomber_entries_loads_and_preserves_history() {
        let dir = std::env::temp_dir().join(format!("sortie-log-compat-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let saved = r#"(
            totals: (flights: 3, time_s: 1200.0, kills: 2, landings: 2, aircraft_lost: 1, missions_completed: 2),
            jets: {
                "b52h": (flights: 1, time_s: 600.0, landings: 1),
                "f16c": (flights: 2, time_s: 600.0, landings: 1, aircraft_lost: 1),
            },
            entries: [
                (
                    date_unix_s: 1767000000,
                    title: "Big Wings",
                    map: "sierra",
                    jet: "b52h",
                    outcome: Completed,
                    time_s: 600.0,
                    landings: 1,
                ),
                (
                    date_unix_s: 1766990000,
                    title: "Free flight",
                    free_flight: true,
                    map: "nordland",
                    jet: "f16c",
                    outcome: Ended,
                    time_s: 300.0,
                    pilot: Lived,
                    aircraft_lost: true,
                ),
            ],
            unknown_extra_field: "ignored",
        )"#;
        std::fs::write(dir.join(FILE), saved).expect("write");
        let log = Logbook::load(&dir);
        assert!(!dir.join("logbook.ron.bad").exists());
        assert_eq!(log.totals.flights, 3);
        assert_eq!(log.entries.len(), 2);
        assert_eq!(log.in_jet("b52h").flights, 1);
        assert_eq!(log.in_jet("f16c").aircraft_lost, 1);
        assert_eq!(crate::jets::short_name(&log.entries[0].jet), "B-52H");
        assert_eq!(crate::jets::short_name("b1b"), "B-1B");
        assert_eq!(crate::jets::short_name("b2a"), "B-2A");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
