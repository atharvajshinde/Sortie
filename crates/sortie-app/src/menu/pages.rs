//! What each page says. Rows are rebuilt every frame from live state.

use sortie_input::AxisAction;
use sortie_render::ui_overlay::{Place, UiItem};

use super::{Act, Command, Menu, MenuData, Page, Row};

use crate::logbook::{Outcome, date_label};
use crate::marks::Marks;

use crate::packs;

mod controls;
mod downloads;
mod fly;
mod hangar;
mod missions;
mod online;
mod pause;
mod settings;
use controls::FLIGHT_AXES;
use controls::FLIGHT_BUTTONS;
use controls::OTHER_BUTTONS;
use controls::VIEW_AXES;
use controls::VIEW_BUTTONS;
use controls::WEAPON_BUTTONS;
use controls::bindings;
use controls::calibration;
use controls::calibration_list;
use controls::controls;
use downloads::credits;
use downloads::pack;
use downloads::pack_status;
use downloads::packs;
use downloads::packs_by_hand;
use downloads::updates;
use fly::entry;
use fly::flies_alone;
use fly::fly;
use fly::free_flight;
use fly::is_barred;
use fly::jet_choice;
use fly::livery_choice;
use fly::loadout_choice;
use fly::main;
use hangar::career;
use hangar::film_entry;
use hangar::films_list;
use hangar::hangar;
use hangar::loadout;
use hangar::logbook;
use hangar::overview;
use hangar::parts;
use hangar::record_rows;
use hangar::result_label;
use missions::all_passed;
use missions::briefing;
use missions::campaign;
use missions::jet_name;
use missions::jets_left;
use missions::lesson;
use missions::lesson_title;
use missions::load_rows;
use missions::next_flight;
use missions::sentence_case;
use missions::standing;
use missions::standing_in;
use missions::training;
pub(in crate::menu) use online::YOU;
use online::chat;
use online::online;
use online::online_host;
use online::rules;
use online::scores;
use online::sky_label;
use pause::debrief;
use pause::objectives;
use pause::pause;
use pause::won_lesson;
use settings::graphics;
use settings::interface;
use settings::music;
use settings::pilot;
use settings::pilot_look;
use settings::settings;
use settings::sky_effects;
use settings::sound;
use settings::state_label;

/// Standing of a pilot who has not passed a phase yet.
const NEW_TO_JET: &str = "New to this jet";

/// A page's content before layout.
pub(super) struct Content {
    pub title: String,
    pub tag: String,
    pub place: Place,
    pub rows: Vec<Row>,
}

fn row(item: UiItem, act: Act, help: &str) -> Row {
    Row {
        item,
        act,
        help: help.to_owned(),
    }
}

fn link(label: &str, page: Page, help: &str) -> Row {
    row(UiItem::link(label), Act::Open(page), help)
}

fn link_with(label: &str, detail: String, page: Page, help: &str) -> Row {
    let item = UiItem::Link {
        label: label.to_owned(),
        detail,
    };
    row(item, Act::Open(page), help)
}

fn action(label: &str, act: Act, help: &str) -> Row {
    let item = UiItem::Action {
        label: label.to_owned(),
        primary: false,
    };
    row(item, act, help)
}

fn primary(label: &str, act: Act, help: &str) -> Row {
    let item = UiItem::Action {
        label: label.to_owned(),
        primary: true,
    };
    row(item, act, help)
}

fn heading(text: &str) -> Row {
    row(UiItem::Heading(text.to_owned()), Act::None, "")
}

fn fact(label: &str, value: impl Into<String>) -> Row {
    row(UiItem::fact(label, value), Act::None, "")
}

fn warning(label: &str, value: impl Into<String>) -> Row {
    let item = UiItem::Fact {
        label: label.to_owned(),
        value: value.into(),
        caution: true,
    };
    row(item, Act::None, "")
}

fn text(t: impl Into<String>) -> Row {
    row(UiItem::Text(t.into()), Act::None, "")
}

fn choice(label: &str, value: impl Into<String>, act: Act, help: &str) -> Row {
    let item = UiItem::Choice {
        label: label.to_owned(),
        value: value.into(),
    };
    row(item, act, help)
}

fn on_off(on: bool) -> &'static str {
    if on { "On" } else { "Off" }
}

fn percent_slider(label: &str, value: u8, lo: u8, hi: u8, act: Act, help: &str) -> Row {
    let span = u32::from(hi - lo).max(1);
    let item = UiItem::Slider {
        label: label.to_owned(),
        value: format!("{value}%"),
        permille: (u32::from(value.saturating_sub(lo)) * 1000 / span) as u16,
    };
    row(item, act, help)
}

/// Short name of a page, for the path line.
pub(super) fn name(page: Page, d: &MenuData<'_>) -> String {
    match page {
        Page::Main => "Sortie",
        Page::Fly => "Fly",
        Page::Training => "Training",
        Page::Lesson(i) => return lesson_title(i, d).to_owned(),
        Page::Campaign => "Campaign",
        Page::CampaignBriefing => "Briefing",
        Page::CampaignReset => "Start again",
        Page::Online => "Online",
        Page::OnlineHost => "Host a game",
        Page::Joining => "Joining",
        Page::Scores => "Scores",
        Page::Chat => "Chat",
        Page::FreeFlight => "Free flight",
        Page::Briefing(i) => {
            return d
                .missions
                .get(i)
                .map_or_else(|| "Briefing".to_owned(), |m| m.desc.title.clone());
        }
        Page::Hangar => "Hangar",
        Page::HangarOverview => "Overview",
        Page::HangarLoadout => "Loadout",
        Page::HangarParts => "Moving parts",
        Page::Logbook => "Logbook",
        Page::LogEntry(_) => "Flight",
        Page::Career(_) => "Career",
        Page::Films => "Films",
        Page::FilmEntry(_) => "Film",
        Page::Settings => "Settings",
        Page::Graphics => "Graphics",
        Page::SkyEffects => "Sky effects",
        Page::Sound => "Sound",
        Page::Music => "Music",
        Page::Controls => "Controls",
        Page::ControlsFlight => "Flight",
        Page::ControlsWeapons => "Weapons",
        Page::ControlsViews => "Views",
        Page::ControlsOther => "Menus and music",
        Page::Calibration => "Stick calibration",
        Page::CalibrationAxis(i) => AxisAction::ALL[i].label(),
        Page::Interface => "Interface",
        Page::Pilot => "Pilot",
        Page::PilotLook => "Looks at",
        Page::Credits => "Credits",
        Page::Packs => "Packs",
        Page::Pack(i) => packs::OFFERS[i].title,
        Page::PacksByHand => "Install by hand",
        Page::Updates => "Updates",
        Page::Quit => "Quit",
        Page::Loading => "Loading",
        // The others fly on.
        Page::Pause if d.online.active => "Game menu",
        Page::Pause => "Paused",
        Page::Objectives => "Objectives",
        Page::Debrief => "Debrief",
        Page::DebriefDetails => "Details",
    }
    .to_owned()
}

/// Card shape of a page.
pub(super) fn place(page: Page) -> Place {
    match page {
        Page::Pause | Page::Debrief | Page::Joining | Page::Scores => Place::Centre,
        Page::Online | Page::Chat => Place::Wide,
        Page::Graphics
        | Page::SkyEffects
        | Page::Sound
        | Page::Music
        | Page::ControlsFlight
        | Page::ControlsWeapons
        | Page::ControlsViews
        | Page::ControlsOther
        | Page::CalibrationAxis(_)
        | Page::Interface
        | Page::Pilot
        | Page::PilotLook
        | Page::Credits
        | Page::Packs
        | Page::Pack(_)
        | Page::PacksByHand
        | Page::Updates
        | Page::Logbook
        | Page::Films => Place::Wide,
        _ => Place::Left,
    }
}

/// Pages from the outermost down to the one named by `path`.
pub(super) fn by_path(path: &str) -> Option<Vec<Page>> {
    use Page as P;
    let pages = match path {
        "main" => vec![P::Main],
        "quit" => vec![P::Main, P::Quit],
        "fly" => vec![P::Main, P::Fly],
        "training" => vec![P::Main, P::Training],
        "training/lesson" => vec![P::Main, P::Training, P::Lesson(2)],
        "campaign" => vec![P::Main, P::Campaign],
        "campaign/briefing" => vec![P::Main, P::Campaign, P::CampaignBriefing],
        "online" => vec![P::Main, P::Online],
        "online/host" => vec![P::Main, P::Online, P::OnlineHost],
        "online/joining" => vec![P::Main, P::Online, P::Joining],
        "fly/free" => vec![P::Main, P::Fly, P::FreeFlight],
        "fly/briefing" => vec![P::Main, P::Fly, P::Briefing(1)],
        "hangar" => vec![P::Main, P::Hangar],
        "hangar/overview" => vec![P::Main, P::Hangar, P::HangarOverview],
        "hangar/loadout" => vec![P::Main, P::Hangar, P::HangarLoadout],
        "hangar/parts" => vec![P::Main, P::Hangar, P::HangarParts],
        "logbook" => vec![P::Main, P::Logbook],
        "logbook/career" => vec![P::Main, P::Logbook, P::Career(0)],
        "logbook/entry" => vec![P::Main, P::Logbook, P::LogEntry(0)],
        "films" => vec![P::Main, P::Films],
        "films/entry" => vec![P::Main, P::Films, P::FilmEntry(0)],
        "settings" => vec![P::Main, P::Settings],
        "settings/graphics" => vec![P::Main, P::Settings, P::Graphics],
        "settings/graphics/sky" => vec![P::Main, P::Settings, P::Graphics, P::SkyEffects],
        "settings/sound" => vec![P::Main, P::Settings, P::Sound],
        "settings/sound/music" => vec![P::Main, P::Settings, P::Sound, P::Music],
        "settings/controls" => vec![P::Main, P::Settings, P::Controls],
        "settings/controls/flight" => {
            vec![P::Main, P::Settings, P::Controls, P::ControlsFlight]
        }
        "settings/controls/weapons" => {
            vec![P::Main, P::Settings, P::Controls, P::ControlsWeapons]
        }
        "settings/controls/views" => vec![P::Main, P::Settings, P::Controls, P::ControlsViews],
        "settings/controls/other" => vec![P::Main, P::Settings, P::Controls, P::ControlsOther],
        "settings/controls/calibration" => {
            vec![P::Main, P::Settings, P::Controls, P::Calibration]
        }
        "settings/controls/calibration/pitch" => vec![
            P::Main,
            P::Settings,
            P::Controls,
            P::Calibration,
            P::CalibrationAxis(0),
        ],
        "settings/interface" => vec![P::Main, P::Settings, P::Interface],
        "settings/pilot" => vec![P::Main, P::Settings, P::Pilot],
        "settings/pilot/looks" => vec![P::Main, P::Settings, P::Pilot, P::PilotLook],
        "settings/packs" => vec![P::Main, P::Settings, P::Packs],
        "settings/packs/nordland" => vec![P::Main, P::Settings, P::Packs, P::Pack(0)],
        "settings/packs/sierra" => vec![P::Main, P::Settings, P::Packs, P::Pack(1)],
        "settings/packs/by-hand" => vec![P::Main, P::Settings, P::Packs, P::PacksByHand],
        "settings/updates" => vec![P::Main, P::Settings, P::Updates],
        "settings/credits" => vec![P::Main, P::Settings, P::Credits],
        "pause" => vec![P::Pause],
        "pause/objectives" => vec![P::Pause, P::Objectives],
        "pause/scores" => vec![P::Pause, P::Scores],
        "chat" => vec![P::Chat],
        "debrief" => vec![P::Debrief],
        "debrief/details" => vec![P::Debrief, P::DebriefDetails],
        "loading" => vec![P::Loading],
        _ => return None,
    };
    Some(pages)
}

pub(super) fn build(menu: &Menu, page: Page, d: &MenuData<'_>) -> Content {
    let mut tag = String::new();
    let rows = match page {
        Page::Main => {
            tag = env!("CARGO_PKG_VERSION").to_owned();
            main(menu, d)
        }
        Page::Fly => fly(menu, d),
        Page::FreeFlight => {
            tag = map_name(menu, d).to_owned();
            free_flight(menu, d)
        }
        Page::Online => online(menu, d),
        Page::OnlineHost => online_host(d),
        Page::Joining => vec![
            text(d.online.message.clone()),
            action("Cancel", Act::Do(Command::LeaveFlight), ""),
        ],
        Page::Scores => {
            tag = rules(d);
            scores(d)
        }
        Page::Chat => chat(menu),
        Page::Briefing(i) => {
            let fly = primary("Fly this mission", Act::Do(Command::StartMission(i)), "");
            briefing(i, fly, d)
        }
        Page::Training => {
            tag = standing(d).to_owned();
            training(d)
        }
        Page::Lesson(i) => lesson(i, d),
        Page::Campaign => campaign(d),
        Page::CampaignBriefing => match next_flight(d) {
            Some((_, i)) => briefing(i, primary("Fly", Act::Do(Command::FlyCampaign), ""), d),
            None => vec![text("The campaign is over.")],
        },
        Page::CampaignReset => vec![
            action("Go on with this one", Act::Back, ""),
            action(
                "Start again",
                Act::Do(Command::NewCampaign),
                "The first flight comes next, with every jet back.",
            ),
        ],
        Page::Hangar => hangar(d),
        Page::HangarOverview => overview(d),
        Page::HangarLoadout => loadout(d),
        Page::HangarParts => parts(d),
        Page::Logbook => logbook(d),
        Page::Career(i) => career(i, d),
        Page::LogEntry(i) => match d.logbook.entries.get(i) {
            Some(e) => {
                tag = date_label(e.date_unix_s);
                let mut rows = vec![fact("Result", result_label(e))];
                if !e.message.is_empty() {
                    rows.push(text(e.message.clone()));
                }
                rows.extend(record_rows(e, d.settings.units));
                rows
            }
            None => vec![text("This flight is no longer in the logbook.")],
        },
        Page::Films => films_list(d),
        Page::FilmEntry(i) => match d.films.get(i) {
            Some(f) => {
                if let Some(h) = &f.header {
                    tag = date_label(h.date_unix_s);
                }
                film_entry(i, f, d)
            }
            None => vec![text("This film is no longer on disk.")],
        },
        Page::Settings => settings(),
        Page::Graphics => graphics(d),
        Page::SkyEffects => sky_effects(d),
        Page::Sound => sound(d),
        Page::Music => {
            tag = state_label(d.music.state()).to_owned();
            music(d)
        }
        Page::Controls => {
            tag = match d.devices {
                [] => "Keyboard and mouse".to_owned(),
                [one] => one.clone(),
                many => format!("{} devices", many.len()),
            };
            controls()
        }
        Page::ControlsFlight => bindings(menu, d, &FLIGHT_AXES, &FLIGHT_BUTTONS),
        Page::ControlsWeapons => bindings(menu, d, &[], &WEAPON_BUTTONS),
        Page::ControlsViews => bindings(menu, d, &VIEW_AXES, &VIEW_BUTTONS),
        Page::ControlsOther => bindings(menu, d, &[], &OTHER_BUTTONS),
        Page::Calibration => calibration_list(d),
        Page::CalibrationAxis(i) => calibration(i, d),
        Page::Interface => interface(d),
        Page::Pilot => pilot(d),
        Page::PilotLook => pilot_look(d),
        Page::Credits => credits(),
        Page::Packs => packs(d),
        Page::Pack(i) => {
            tag = pack_status(d, &packs::OFFERS[i]);
            pack(menu, d, &packs::OFFERS[i])
        }
        Page::PacksByHand => packs_by_hand(d),
        Page::Updates => updates(d),
        Page::Quit => vec![
            action("Stay", Act::Back, ""),
            action("Quit to desktop", Act::Do(Command::Quit), ""),
        ],
        Page::Loading => vec![text("Reading the map and building the ground.")],
        Page::Pause => {
            tag = d
                .flight
                .as_ref()
                .map_or_else(String::new, |f| f.title.clone());
            pause(d)
        }
        Page::Objectives => objectives(d),
        Page::Debrief => debrief(d),
        Page::DebriefDetails => match &d.flight {
            Some(f) => {
                let mut rows = record_rows(&f.record, d.settings.units);
                if let Some((l, _)) = won_lesson(f, d) {
                    rows.push(heading("Marks"));
                    let m = Marks::of(&f.flown, l.par_s);
                    rows.extend(m.parts.iter().map(|(part, got, of)| {
                        let value = format!("{}, {got:.0} of {of:.0}", m.reached(*part));
                        fact(part.label(), value)
                    }));
                }
                rows
            }
            None => Vec::new(),
        },
    };
    let title = match page {
        Page::Quit => "Quit Sortie?".to_owned(),
        Page::Campaign => d
            .campaign
            .map_or_else(|| name(page, d), |c| c.title.clone()),
        Page::CampaignBriefing => {
            next_flight(d).map_or_else(|| name(page, d), |(_, i)| d.missions[i].desc.title.clone())
        }
        Page::CampaignReset => "Start the campaign again?".to_owned(),
        Page::Loading => format!("Loading {}", map_name(menu, d)),
        Page::Career(i) => (d.all_training.programmes.get(i)).map_or_else(
            || name(page, d),
            |p| crate::jets::short_name(&p.jet).to_owned(),
        ),
        Page::LogEntry(i) => d
            .logbook
            .entries
            .get(i)
            .map_or_else(|| "Flight".to_owned(), |e| e.title.clone()),
        Page::FilmEntry(i) => d
            .films
            .get(i)
            .map_or_else(|| "Film".to_owned(), |f| f.title().to_owned()),
        Page::Debrief => match d.flight.as_ref().map(|f| f.record.outcome) {
            Some(Outcome::Completed) => "Mission completed".to_owned(),
            Some(Outcome::Failed) => "Mission failed".to_owned(),
            _ => "Flight ended".to_owned(),
        },
        _ => name(page, d),
    };
    Content {
        title,
        tag,
        place: place(page),
        rows,
    }
}

fn map_name<'a>(menu: &Menu, d: &'a MenuData<'_>) -> &'a str {
    d.maps.get(menu.map).map_or("the map", |m| m.name.as_str())
}
