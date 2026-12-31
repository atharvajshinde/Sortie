//! The hangar, the logbook and the saved films.

use glam::{DQuat, DVec3};
use sortie_sim::echo::Echo;
use sortie_sim::sensors::DEFAULT_RADAR_RANGE_M;

use super::super::{Act, Command, MenuData, Page, Row};
use super::{
    action, choice, fact, heading, jet_choice, link, link_with, livery_choice, load_rows, primary,
    sentence_case, standing, standing_in, text, warning,
};
use crate::films::SavedFilm;
use crate::hangar::Part;
use crate::logbook::{Entry, Outcome, date_label, duration_label};
use crate::settings::Units;
use crate::training::Rank;

pub(super) fn hangar(d: &MenuData<'_>) -> Vec<Row> {
    let mut rows = vec![
        link(
            "Overview",
            Page::HangarOverview,
            "Size, weight, thrust and limits.",
        ),
        link(
            "Loadout",
            Page::HangarLoadout,
            "Choose the weapons each flight starts with.",
        ),
        link(
            "Moving parts",
            Page::HangarParts,
            "Work the gear, canopy, flaps and nozzle.",
        ),
        action(
            "Reset view",
            Act::ResetJet,
            "Close everything and turn the jet back.",
        ),
    ];
    let all = &d.all_training.programmes;
    if let Some(i) = all.iter().position(|p| p.jet == d.spec.id) {
        rows.push(link_with(
            "Career",
            standing(d).to_owned(),
            Page::Career(i),
            "Your hours, landings and marks in this jet.",
        ));
    }
    // Not over a flight, which goes on with the jet it began with.
    if d.flight.is_none() {
        rows.insert(
            0,
            jet_choice(
                d,
                if d.spec.free_flight_only {
                    "A fictional jet, never built. For free flight only, without weapons."
                } else {
                    "The jet you fly, and your wingmen with you."
                },
            ),
        );
        rows.insert(
            1,
            livery_choice(d, "The paint of this jet. Your squadron matches it."),
        );
    }
    rows
}

pub(super) fn overview(d: &MenuData<'_>) -> Vec<Row> {
    let u = d.settings.units;
    let s = d.spec;
    let kn = |n: f64| format!("{:.0} kN", n / 1000.0);
    let echo = Echo::of(d.stores.radar_echo.as_ref(), DQuat::IDENTITY, 0.0);
    let seen = |from: DVec3| u.distance(echo.range_share(from) * DEFAULT_RADAR_RANGE_M);
    let about = if s.free_flight_only {
        "A fictional experimental F-15: no such jet was ever built. It has canards, two \
         stronger engines and nozzles that swivel every way, and nothing to fire. For free \
         flight only."
    } else {
        "Computers fly the control surfaces; the stick only asks for a turn."
    };
    vec![
        text(about),
        heading("Size"),
        fact(
            "Length, as modelled",
            format!("{:.2} m", d.hangar.size().length_m()),
        ),
        fact("Wing span", format!("{:.2} m", s.aero.wingspan_m)),
        fact("Wing area", format!("{:.1} m²", s.aero.wing_area_m2)),
        heading("Weight"),
        fact("Empty", u.mass(s.mass.empty_mass_kg)),
        fact("Internal fuel", u.mass(s.mass.max_internal_fuel_kg)),
        heading("Engine"),
        fact("Without afterburner", kn(s.engine.mil_thrust_sl_n)),
        fact(
            "With afterburner",
            if s.engine.ab_thrust_sl_n > s.engine.mil_thrust_sl_n {
                kn(s.engine.ab_thrust_sl_n)
            } else {
                "None".to_owned()
            },
        ),
        heading("Limits"),
        fact("Load", format!("{} g", s.limits.max_g_pos)),
        fact("Top speed", format!("Mach {:.2}", s.limits.mach_limit)),
        heading("Seen by radar (estimate)"),
        fact("From ahead", seen(DVec3::X)),
        fact("From the side", seen(DVec3::Y)),
        fact("From behind", seen(-DVec3::X)),
    ]
}

pub(super) fn loadout(d: &MenuData<'_>) -> Vec<Row> {
    if d.stores.unarmed {
        let mut rows = vec![
            text("This jet has no gun and nothing to hang weapons on."),
            heading("Aboard at start"),
        ];
        rows.extend(load_rows(d, &d.settings.loadout));
        return rows;
    }
    let mut rows = vec![choice(
        "Stores",
        sentence_case(&d.settings.loadout),
        Act::Loadout,
        "What the jet carries. More stores mean more weight, and more drag if they hang outside.",
    )];
    if d.spec.id == "f16c" {
        rows.push(text(
            "The drop tanks are only part of the model: they hold no fuel.",
        ));
    }
    rows.push(heading("Aboard at start"));
    rows.extend(load_rows(d, &d.settings.loadout));
    rows
}

pub(super) fn parts(d: &MenuData<'_>) -> Vec<Row> {
    let mut rows: Vec<Row> = Part::ALL
        .iter()
        .filter(|&&p| d.hangar.has(p))
        .map(|&p| {
            let position = p.positions()[usize::from(d.hangar.is_moved(p))];
            choice(p.label(), position, Act::Part(p), p.help())
        })
        .collect();
    rows.push(action(
        "Reset view",
        Act::ResetJet,
        "Close everything and turn the jet back.",
    ));
    rows
}

pub(super) fn result_label(e: &Entry) -> &'static str {
    if e.aircraft_lost && e.outcome != Outcome::Completed {
        "Aircraft lost"
    } else if e.free_flight {
        "Free flight"
    } else {
        e.outcome.label()
    }
}

pub(super) fn logbook(d: &MenuData<'_>) -> Vec<Row> {
    let t = &d.logbook.totals;
    let rank = Rank::of(d.record, d.all_training);
    let mut rows = vec![fact("Your rank", rank.title())];
    if let Some(next) = rank.next() {
        rows.push(text(format!("Next: {}. {}.", next.title(), next.takes())));
    }
    rows.push(heading("Your jets"));
    for (i, p) in d.all_training.programmes.iter().enumerate() {
        rows.push(link_with(
            crate::jets::short_name(&p.jet),
            standing_in(p, d).to_owned(),
            Page::Career(i),
            "Hours, landings and marks in this jet.",
        ));
    }
    if d.logbook.entries.is_empty() {
        rows.push(text(
            "No flights yet. Each one is written here when it ends.",
        ));
        return rows;
    }
    rows.extend([
        heading("Totals"),
        fact("Flights", format!("{}", t.flights)),
        fact("Flight time", duration_label(t.time_s)),
        fact("Missions completed", format!("{}", t.missions_completed)),
        fact("Kills", format!("{}", t.kills)),
        fact("Landings", format!("{}", t.landings)),
        fact("Aircraft lost", format!("{}", t.aircraft_lost)),
        heading("Flights, newest first"),
    ]);
    for (i, e) in d.logbook.entries.iter().enumerate() {
        rows.push(link_with(
            &e.title,
            format!("{}   {}", result_label(e), date_label(e.date_unix_s)),
            Page::LogEntry(i),
            "",
        ));
    }
    rows
}

/// What the pilot has done in one jet.
pub(super) fn career(i: usize, d: &MenuData<'_>) -> Vec<Row> {
    let Some(p) = d.all_training.programmes.get(i) else {
        return Vec::new();
    };
    let t = d.logbook.in_jet(&p.jet);
    let (passed, mean) = d.record.marks_in(p);
    let mut rows = vec![
        fact("Standing", standing_in(p, d)),
        fact(
            "Lessons passed",
            format!("{passed} of {}", p.lessons().count()),
        ),
    ];
    if let Some(mean) = mean {
        rows.push(fact("Average marks", format!("{mean} of 100")));
    }
    rows.extend([
        fact("Flights", format!("{}", t.flights)),
        fact("Flight time", duration_label(t.time_s)),
        fact("Landings", format!("{}", t.landings)),
        fact("Aircraft lost", format!("{}", t.aircraft_lost)),
    ]);
    if d.logbook.has_flights_without_jet() {
        rows.push(text(
            "Flights from before version 0.8.0 are missing here: the logbook did not note the jet.",
        ));
    }
    rows
}

pub(super) fn films_list(d: &MenuData<'_>) -> Vec<Row> {
    let mut rows = Vec::new();
    if let Some(msg) = d.film_message {
        rows.push(text(msg.to_owned()));
    }
    if d.films.is_empty() {
        rows.push(text(
            "No saved films yet. Save a flight from its debrief to watch it later.",
        ));
        return rows;
    }
    rows.push(heading("Saved films, newest first"));
    for (i, f) in d.films.iter().enumerate() {
        let detail = match (&f.header, &f.problem) {
            (Some(h), None) => format!(
                "{}   {}",
                duration_label(h.duration_s),
                date_label(h.date_unix_s)
            ),
            (Some(h), Some(_)) => format!("Cannot play   {}", date_label(h.date_unix_s)),
            (None, _) => "Damaged file".to_owned(),
        };
        let help = f
            .problem
            .as_deref()
            .unwrap_or("Open to watch or delete this film.");
        rows.push(link_with(f.title(), detail, Page::FilmEntry(i), help));
    }
    rows
}

pub(super) fn film_entry(i: usize, f: &SavedFilm, d: &MenuData<'_>) -> Vec<Row> {
    let mut rows = Vec::new();
    if let Some(msg) = d.film_message {
        rows.push(text(msg.to_owned()));
    }
    if let Some(why) = &f.problem {
        rows.push(warning("Status", "Cannot play"));
        rows.push(text(why.clone()));
    }
    if let Some(h) = &f.header {
        rows.extend([
            fact("Map", &h.map_name),
            fact("Jet", h.aircraft_id.to_uppercase()),
            fact("Loadout", sentence_case(&h.loadout_id)),
            fact("Length", duration_label(h.duration_s)),
            fact("Result", h.outcome.label()),
            fact("Kills", format!("{}", h.kills)),
        ]);
        if f.is_playable() {
            rows.push(primary(
                "Watch film",
                Act::Do(Command::WatchSavedFilm(i)),
                "Replay this flight from the beginning.",
            ));
        }
    }
    rows.push(action(
        "Delete film",
        Act::Do(Command::DeleteFilm(i)),
        "Remove this saved film from disk.",
    ));
    rows
}

/// The figures of one flight.
pub(super) fn record_rows(e: &Entry, u: Units) -> Vec<Row> {
    let aircraft = if e.aircraft_lost {
        warning("Aircraft", "Lost")
    } else {
        fact("Aircraft", "Undamaged or repairable")
    };
    let jet = match e.jet.as_str() {
        "" => "Not noted",
        id => crate::jets::short_name(id),
    };
    vec![
        heading("Flight"),
        fact("Map", e.map.clone()),
        fact("Jet", jet),
        fact("Time", duration_label(e.time_s)),
        fact("Landings", format!("{}", e.landings)),
        fact("Highest", u.altitude(e.max_altitude_m)),
        fact("Fastest", format!("Mach {:.2}", e.max_mach)),
        fact("Hardest turn", format!("{:.1} g", e.max_g)),
        heading("Combat"),
        fact("Kills", format!("{}", e.kills)),
        fact("Gun", format!("{} rounds, {} hits", e.rounds_fired, e.hits)),
        fact("Missiles fired", format!("{}", e.missiles_fired)),
        heading("On return"),
        fact("Fuel left", u.mass(e.fuel_left_kg)),
        aircraft,
    ]
}
