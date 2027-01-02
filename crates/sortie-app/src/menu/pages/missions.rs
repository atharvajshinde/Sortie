//! Training, the campaign and the briefing.

use sortie_core::ships::ShipKind;
use sortie_render::ui_overlay::UiItem;
use sortie_script::{
    CampaignDesc, CampaignFlight, Lesson, PlayerStart, Programme, desc::MissionDesc,
};
use sortie_sim::aircraft::START_FUEL_FRACTION;
use sortie_sim::combat::START_FLARES;
use sortie_sim::stores::{StoreKind, StoresState};
use sortie_sim::systems::Handling;

use super::super::{Act, Command, MenuData, Page, Row};
use super::{
    NEW_TO_JET, action, fact, flies_alone, heading, is_barred, jet_choice, link, link_with,
    primary, row, text, warning,
};
use crate::campaign::{Progress, Standing};

/// Straight legs of a mission: name, heading in degrees, distance, altitude.
pub(super) fn legs(desc: &MissionDesc) -> Vec<(String, f64, f64, f64)> {
    desc.waypoints
        .windows(2)
        .map(|w| {
            let (dx, dz) = (
                w[1].render_x_m - w[0].render_x_m,
                w[1].render_z_m - w[0].render_z_m,
            );
            (
                w[1].label.clone(),
                dx.atan2(-dz).to_degrees().rem_euclid(360.0),
                dx.hypot(dz),
                w[1].altitude_m,
            )
        })
        .collect()
}

/// Name of the chosen jet without the long form: `F-16C`.
pub(super) fn jet_name<'a>(d: &'a MenuData<'_>) -> &'a str {
    let name = &d.spec.name;
    name.split(' ').next().unwrap_or(name)
}

/// What the player is called in the chosen jet.
pub(super) fn standing<'a>(d: &'a MenuData<'_>) -> &'a str {
    d.training.map_or(NEW_TO_JET, |p| standing_in(p, d))
}

pub(super) fn standing_in<'a>(p: &'a Programme, d: &MenuData<'_>) -> &'a str {
    d.record.standing(p).unwrap_or(NEW_TO_JET)
}

fn title_of<'a>(l: &'a Lesson, d: &'a MenuData<'_>) -> &'a str {
    let mission = d.missions.iter().find(|m| m.desc.id == l.mission);
    mission.map_or(&l.mission, |m| &m.desc.title)
}

pub(super) fn lesson_title<'a>(i: usize, d: &'a MenuData<'_>) -> &'a str {
    let lesson = d.training.and_then(|p| p.lessons().nth(i));
    lesson.map_or("Lesson", |l| title_of(l, d))
}

/// The lessons of the chosen jet, and which comes next.
pub(super) fn training(d: &MenuData<'_>) -> Vec<Row> {
    let mut rows = vec![jet_choice(
        d,
        "Each jet has a training of its own, and remembers how far you are.",
    )];
    let Some(p) = d.training else {
        rows.push(text("There is no training for this jet."));
        return rows;
    };
    rows.push(text(p.about.clone()));
    let next = d.record.next(p, 0);
    if let Some(i) = next {
        rows.push(row(
            UiItem::Action {
                label: format!("Next: {}", lesson_title(i, d)),
                primary: true,
            },
            Act::Open(Page::Lesson(i)),
            "Read what it is about, then fly.",
        ));
    } else {
        rows.extend(all_passed(d));
    }
    let mut number = 0;
    for phase in &p.phases {
        rows.push(heading(&phase.title));
        for l in &phase.lessons {
            let state = match d.record.pass(&p.jet, l) {
                Some(pass) => format!("{} of 100", pass.best),
                None if next == Some(number) => "Next".to_owned(),
                None => String::new(),
            };
            rows.push(link_with(
                title_of(l, d),
                state,
                Page::Lesson(number),
                &phase.about,
            ));
            number += 1;
        }
    }
    rows
}

/// What a pilot who has passed every lesson is told.
pub(super) fn all_passed(d: &MenuData<'_>) -> Vec<Row> {
    let mut rows = vec![text(format!(
        "You have passed every lesson in the {}, and can work its cockpit alone.",
        jet_name(d)
    ))];
    if d.settings.cockpit_systems == Handling::Assisted {
        rows.push(action(
            "Fly without the helper from now on",
            Act::FullCockpit,
            "Sets Cockpit systems to Full for every flight. You find it under Settings, Interface.",
        ));
    }
    rows
}

/// What a lesson is about, and the row that starts it.
pub(super) fn lesson(i: usize, d: &MenuData<'_>) -> Vec<Row> {
    let lesson = d.training.and_then(|p| p.lessons().nth(i));
    let mission = lesson.and_then(|l| d.missions.iter().position(|m| m.desc.id == l.mission));
    let Some((l, m)) = lesson.zip(mission) else {
        return vec![text("There is no such lesson for this jet.")];
    };
    let fly = primary("Fly this lesson", Act::Do(Command::FlyLesson(i)), "");
    let mut rows = briefing(m, fly, d);
    let mut own = Vec::new();
    if !l.note.is_empty() {
        own.push(text(format!("In the {}: {}", jet_name(d), l.note)));
    }
    own.push(match l.handling {
        Handling::Full => fact("Switches", "You, all of them"),
        Handling::Assisted if l.own.is_empty() => fact("Switches", "The helper, where you do not"),
        Handling::Assisted => text(who_works_them(l)),
    });
    rows.splice(1..1, own);
    rows
}

/// Which switches a helped pilot works, and which of them are new.
fn who_works_them(l: &Lesson) -> String {
    let known = l.own.beyond(l.new);
    let new = match (l.new.is_empty(), known.is_empty()) {
        (true, _) => format!("Your switches: {}.", known.names()),
        (_, true) => format!("Your switches from now on: {}.", l.new.names()),
        _ => format!(
            "New among your switches: {}. You keep {}.",
            l.new.names(),
            known.names()
        ),
    };
    format!("{new} The helper works the rest.")
}

/// The flight the campaign has come to, and its mission (index).
pub(super) fn next_flight<'a>(d: &MenuData<'a>) -> Option<(&'a CampaignFlight, usize)> {
    let c = d.campaign?;
    let Standing::Next(n) = d.progress.standing(c) else {
        return None;
    };
    let flight = c.flights.get(n)?;
    let mission = d
        .missions
        .iter()
        .position(|m| m.desc.id == flight.mission)?;
    Some((flight, mission))
}

pub(super) fn jets_left(c: &CampaignDesc, d: &MenuData<'_>) -> Row {
    let left = d.progress.jets_left(c);
    let value = format!("{left} of {}", c.jets);
    if left <= 1 {
        warning("Jets left", value)
    } else {
        fact("Jets left", value)
    }
}

pub(super) fn campaign(d: &MenuData<'_>) -> Vec<Row> {
    let Some(c) = d.campaign else {
        return vec![text("The campaign is not installed.")];
    };
    let fresh = *d.progress == Progress::default();
    let mut rows = Vec::new();
    match (d.progress.standing(c), next_flight(d)) {
        (Standing::Next(_), Some((flight, i))) => {
            if fresh {
                rows.push(text(c.intro.clone()));
            }
            rows.push(text(flight.story.clone()));
            rows.push(flies_alone(d).unwrap_or_else(|| {
                primary(
                    &format!("Fly: {}", d.missions[i].desc.title),
                    Act::Do(Command::FlyCampaign),
                    "",
                )
            }));
            rows.push(link(
                "Briefing",
                Page::CampaignBriefing,
                "The route, the enemy and what your jet carries.",
            ));
        }
        (standing, _) => {
            let words = if standing == Standing::Won {
                &c.won
            } else {
                &c.lost
            };
            rows.push(text(words.clone()));
            rows.push(primary("Start again", Act::Do(Command::NewCampaign), ""));
        }
    }
    rows.push(heading("So far"));
    rows.push(jets_left(c, d));
    rows.push(fact("Kills", d.progress.kills.to_string()));
    rows.push(heading("Flights"));
    for (n, f) in c.flights.iter().enumerate() {
        let title = d
            .missions
            .iter()
            .find(|m| m.desc.id == f.mission)
            .map_or(f.mission.as_str(), |m| &m.desc.title);
        let state = match d.progress.standing(c) {
            _ if n < d.progress.done => "Done",
            Standing::Next(next) if n == next => "Next",
            _ => "",
        };
        rows.push(fact(title, state));
    }
    if !fresh && next_flight(d).is_some() {
        rows.push(link(
            "Start again",
            Page::CampaignReset,
            "Go back to the first flight.",
        ));
    }
    rows
}

/// What a mission holds, with the row that starts it.
pub(super) fn briefing(i: usize, fly: Row, d: &MenuData<'_>) -> Vec<Row> {
    let Some(m) = d.missions.get(i) else {
        return vec![text("This mission is no longer installed.")];
    };
    let u = d.settings.units;
    let desc = &m.desc;
    let mut rows = vec![
        text(desc.briefing.clone()),
        if is_barred(desc, d) {
            flies_alone(d).unwrap_or_else(|| text("Choose another jet in the Hangar for this."))
        } else {
            fly
        },
        heading("Route"),
        fact(
            "Start",
            match desc.player_start {
                PlayerStart::Runway => "On the runway".to_owned(),
                PlayerStart::Parked => "Parked, engine off".to_owned(),
                PlayerStart::Airborne { altitude_m, .. } => {
                    format!("In the air, {}", u.altitude(altitude_m))
                }
            },
        ),
    ];
    if let Some(first) = desc.waypoints.first() {
        rows.push(fact(&first.label, u.altitude(first.altitude_m)));
    }
    for (label, bearing, distance, altitude) in legs(desc) {
        rows.push(fact(
            &label,
            format!(
                "{bearing:03.0}°  {}  {}",
                u.distance(distance),
                u.altitude(altitude)
            ),
        ));
    }
    if let Some(e) = &desc.eclipse {
        rows.push(heading("Shadow"));
        rows.push(fact("Jet", "XF-15, whatever is in the Hangar"));
        rows.push(fact(
            "Its speed",
            format!("{:.0} m/s, Mach 2.05 up there", e.speed_mps),
        ));
        rows.push(fact("Its width", u.distance(2.0 * e.umbra_radius_m)));
    }
    rows.push(heading("Forces"));
    let hostile: Vec<_> = desc.enemies.iter().filter(|e| !e.friendly).collect();
    if hostile.is_empty() {
        rows.push(fact("Enemy aircraft", "None expected"));
    }
    for e in hostile {
        rows.push(fact(
            &sentence_case(&e.callsign),
            if e.drone {
                "Target drone, unarmed".to_owned()
            } else if e.escorted {
                "Raider, flies straight on".to_owned()
            } else {
                let gun = if e.rounds == Some(0) { "No gun" } else { "Gun" };
                let missiles = match e.aim9_count {
                    0 => String::new(),
                    n => format!("{n} × AIM-9, "),
                };
                format!("{gun}, {missiles}{} flares", e.flares)
            },
        ));
    }
    let escorted = desc
        .enemies
        .iter()
        .filter(|e| e.friendly && e.escorted)
        .count();
    if escorted > 0 {
        rows.push(fact("To protect", format!("{escorted} aircraft")));
    }
    let friends = desc.enemies.iter().filter(|e| e.friendly).count() - escorted;
    if friends > 0 {
        rows.push(fact("On your side", wingmen(friends)));
    }
    let on_ground = desc.ground_targets.len();
    if on_ground > 0 {
        rows.push(fact("On the ground", format!("{on_ground} targets")));
    }
    if desc.ships.iter().any(|s| s.kind == ShipKind::Warship) {
        rows.push(fact("At sea", "A warship".to_owned()));
    }
    rows.push(heading("Your jet"));
    let loadout = desc.loadout.as_deref().unwrap_or(&d.settings.loadout);
    rows.extend(load_rows(d, loadout));
    rows
}

pub(super) fn wingmen(n: usize) -> String {
    if n == 1 {
        "1 wingman".to_owned()
    } else {
        format!("{n} wingmen")
    }
}

/// `BANDIT 1` as `Bandit 1`.
pub(super) fn sentence_case(s: &str) -> String {
    let mut chars = s.chars();
    chars.next().map_or_else(String::new, |c| {
        c.to_uppercase()
            .chain(chars.as_str().to_lowercase().chars())
            .collect()
    })
}

/// Weapons and fuel every flight starts with.
pub(super) fn load_rows(d: &MenuData<'_>, loadout: &str) -> Vec<Row> {
    let u = d.settings.units;
    let usual = sortie_sim::gun::GunSpec::m61a1_f16c().capacity_rounds;
    let gun = d.stores.gun.as_ref();
    let (name, rounds) = gun.map_or(("M61A1", usual), |g| (g.name.as_str(), g.rounds));
    let inside = d.spec.mass.max_internal_fuel_kg;
    let hung = StoresState::new(d.stores, d.stores.find(loadout).unwrap_or(0));
    let outside = hung.tank_fuel_kg(&d.spec.systems.fuel);
    let fuel = fact(
        "Fuel",
        if outside > 0.0 {
            format!("{}, all tanks full", u.mass(inside + outside))
        } else {
            let share = START_FUEL_FRACTION;
            format!("{}, {:.0}%", u.mass(inside * share), share * 100.0)
        },
    );
    if d.stores.unarmed {
        return vec![
            fact("Weapons", "None: no gun, no missiles, no flares"),
            fuel,
        ];
    }
    let [infrared, guided] = d.stores.missiles.full();
    let mut rows = vec![
        fact("Gun", format!("{name}, {rounds} rounds")),
        fact(
            "Heat-seeking",
            format!("{} × {infrared}", hung.count(StoreKind::Aim9m)),
        ),
    ];
    let radar = hung.count(StoreKind::Aim120c);
    if radar > 0 {
        rows.push(fact("Radar-guided", format!("{radar} × {guided}")));
    }
    let bombs = hung.count(StoreKind::Mk82);
    if bombs > 0 {
        rows.push(fact("Bombs", format!("{bombs} × Mk 82")));
    }
    rows.extend([
        fact("Flares and chaff", format!("{START_FLARES} of each")),
        fuel,
    ]);
    rows
}
