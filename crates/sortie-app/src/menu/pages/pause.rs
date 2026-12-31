//! The pause page and the debrief.

use sortie_render::ui_overlay::UiItem;
use sortie_script::{Lesson, Programme};

use super::super::{Act, Command, FlightInfo, MenuData, Page, Row};
use super::{
    action, all_passed, fact, heading, jet_name, jets_left, lesson_title, link, primary, row,
    standing, text, warning,
};
use crate::logbook::{Fate, Outcome, duration_label};
use crate::marks::{Flown, Marks};

pub(super) fn pause(d: &MenuData<'_>) -> Vec<Row> {
    let mut rows = vec![primary("Resume", Act::Do(Command::Resume), "")];
    if d.online.active {
        rows.extend([
            link("Scores", Page::Scores, ""),
            link("Chat", Page::Chat, ""),
            link("Settings", Page::Settings, ""),
            action(
                "New aircraft",
                Act::Do(Command::Restart),
                "Counts as a loss.",
            ),
            action(
                "Leave game",
                Act::Do(Command::LeaveFlight),
                if d.online.hosting {
                    "Your server closes, and the others are sent home."
                } else {
                    ""
                },
            ),
        ]);
        return rows;
    }
    if d.flight.as_ref().is_some_and(|f| !f.objective.is_empty()) {
        rows.push(link("Objectives", Page::Objectives, ""));
    }
    rows.extend([
        link("Settings", Page::Settings, ""),
        action("Restart", Act::Do(Command::Restart), ""),
    ]);
    if d.flight.as_ref().is_some_and(|f| f.film) {
        rows.push(action(
            "Watch the flight so far",
            Act::Do(Command::Watch),
            "The flight waits here meanwhile.",
        ));
    }
    rows.extend([action("Leave flight", Act::Do(Command::LeaveFlight), "")]);
    rows
}

pub(super) fn objectives(d: &MenuData<'_>) -> Vec<Row> {
    let Some(f) = &d.flight else {
        return Vec::new();
    };
    let mut rows = vec![heading("Now"), text(f.objective.clone())];
    if !f.hint.is_empty() {
        rows.push(text(f.hint.clone()));
    }
    if let Some(m) = d.missions.iter().find(|m| m.desc.title == f.title) {
        rows.push(heading("Whole mission"));
        rows.push(text(m.desc.briefing.clone()));
    }
    rows
}

/// The lesson that this flight has won, and its programme.
pub(super) fn won_lesson<'a>(
    f: &FlightInfo,
    d: &MenuData<'a>,
) -> Option<(&'a Lesson, &'a Programme)> {
    let p = d.training?;
    let l = p.lessons().nth(f.lesson?)?;
    (f.record.outcome == Outcome::Completed).then_some((l, p))
}

/// How well a lesson was flown, and what would make it better.
pub(super) fn marks(flown: &Flown, l: &Lesson, jet: &str, d: &MenuData<'_>) -> Vec<Row> {
    let m = Marks::of(flown, l.par_s);
    let total = m.total();
    let mut rows = vec![fact("Marks", format!("{total} of 100"))];
    if let Some(best) = d.record.pass(jet, l).map(|p| p.best).filter(|b| *b > total) {
        rows.push(fact("Your best", format!("{best} of 100")));
    }
    rows.extend(m.advice().map(text));
    rows
}

pub(super) fn debrief(d: &MenuData<'_>) -> Vec<Row> {
    let Some(f) = &d.flight else {
        return Vec::new();
    };
    let e = &f.record;
    let mut rows = Vec::new();
    if !e.message.is_empty() {
        rows.push(text(e.message.clone()));
    }
    rows.extend([
        fact("Flight time", duration_label(e.time_s)),
        fact("Kills", format!("{}", e.kills)),
        if e.aircraft_lost {
            warning("Aircraft", "Lost")
        } else {
            fact("Aircraft", "Safe")
        },
    ]);
    if e.aircraft_lost {
        rows.push(match e.pilot {
            Fate::Lived => fact("Pilot", "Ejected and alive"),
            _ => warning("Pilot", "Did not survive"),
        });
        if let Some(why) = e.pilot.explained() {
            rows.push(text(why.to_owned()));
        }
    }
    if let Some((l, p)) = won_lesson(f, d) {
        rows.extend(marks(&f.flown, l, &p.jet, d));
    }
    if let (true, Some(c)) = (f.campaign, d.campaign) {
        rows.push(jets_left(c, d));
        rows.push(primary(
            "Go on with the campaign",
            Act::Do(Command::ToCampaign),
            "",
        ));
    } else if let (Some(i), Some(p)) = (f.lesson, d.training) {
        rows.push(fact(
            &format!("Standing in the {}", jet_name(d)),
            standing(d),
        ));
        let again = |primary| {
            let label = "Fly again".to_owned();
            row(
                UiItem::Action { label, primary },
                Act::Do(Command::Restart),
                "",
            )
        };
        let next = d.record.next(p, i + 1);
        match next.filter(|_| e.outcome == Outcome::Completed) {
            Some(n) => rows.extend([
                primary(
                    &format!("Next lesson: {}", lesson_title(n, d)),
                    Act::Do(Command::ToTraining(Some(n))),
                    "",
                ),
                again(false),
            ]),
            None => {
                if next.is_none() {
                    rows.extend(all_passed(d));
                }
                rows.push(again(true));
            }
        }
        rows.push(action(
            "Back to training",
            Act::Do(Command::ToTraining(None)),
            "",
        ));
    } else {
        rows.push(primary("Fly again", Act::Do(Command::Restart), ""));
    }
    if f.film {
        rows.push(action("Watch the flight", Act::Do(Command::Watch), ""));
        if f.film_saved {
            rows.push(fact("Film", "Saved"));
        } else {
            rows.push(action(
                "Save film",
                Act::Do(Command::SaveFilm),
                "Keep this flight on disk so you can watch it later under Films.",
            ));
        }
    }
    if let Some(msg) = d.film_message {
        rows.push(text(msg.to_owned()));
    }
    rows.extend([
        link("Details", Page::DebriefDetails, ""),
        action("Main menu", Act::Do(Command::LeaveFlight), ""),
    ]);
    rows
}
