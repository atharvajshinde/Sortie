//! What each page says. Rows are rebuilt every frame from live state.

use glam::{DQuat, DVec3};
use sortie_audio::{MusicSettings, PlayState, RepeatMode};
use sortie_core::ships::ShipKind;
use sortie_input::{AxisAction, ButtonAction, apply_bipolar, apply_unipolar};
use sortie_net::fleet::JET_NAMES;
use sortie_net::protocol::{MAX_PLAYERS, Mode, RosterEntry, Side, Start};
use sortie_render::QualityTier;
use sortie_render::ui_overlay::{Place, UiItem};
use sortie_script::{CampaignDesc, CampaignFlight, MissionKind, PlayerStart, desc::MissionDesc};
use sortie_sim::aircraft::START_FUEL_FRACTION;
use sortie_sim::combat::START_FLARES;
use sortie_sim::echo::Echo;
use sortie_sim::sensors::DEFAULT_RADAR_RANGE_M;
use sortie_sim::stores::{StoreKind, StoresState};
use sortie_sim::systems::{Failures, Handling};
use sortie_sim::wind::WindLevel;

use super::{
    Act, BindTarget, CURVE, Calibrate, Command, Field, HostField, MAX_DEADZONE, Menu, MenuData,
    MusicRow, Page, Row, TextField,
};
use sortie_core::sky_effects::SkyEffect;

use crate::campaign::{Progress, Standing};
use crate::films::SavedFilm;
use crate::hangar::Part;
use crate::installs::Stage;
use crate::logbook::{Entry, Fate, Outcome, date_label, duration_label};
use crate::online::{OnlineSettings, cannot_join, team_scores};
use sortie_terrain::pack::Pack;

use crate::packs::{self, Offer};
use crate::settings::{LastFlight, PilotSettings, Quality, Settings, Units, tier_label};
use crate::start_place::StartPlace;
use crate::updater::UpdateState;

/// A page's content before layout.
pub(super) struct Content {
    pub title: String,
    pub tag: String,
    pub place: Place,
    pub rows: Vec<Row>,
}

/// Name that gives a track its own row in the hangar.
pub const DANCE_TRACK: &str = "macarena";
/// What the name of the song for the race with the moon contains, best first.
/// It comes from the player's own music folder, like the other.
pub const ECLIPSE_TRACKS: [&str; 3] = ["on the floor", "dance floor", "hardtekk"];
/// Where the two songs can be heard. The game neither ships nor downloads
/// them (D-169).
const ECLIPSE_SONG_URL: &str = "https://www.youtube.com/watch?v=-WfYA7kxZZc";
const DANCE_SONG_URL: &str = "https://www.youtube.com/watch?v=OToBXEuYvmo";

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
        Page::NeedSong => "One song is missing",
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
        Page::Pause | Page::Debrief | Page::NeedSong | Page::Joining | Page::Scores => {
            Place::Centre
        }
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
        "need-song" => vec![P::NeedSong],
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
        Page::NeedSong => need_song(d),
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
            Some(f) => record_rows(&f.record, d.settings.units),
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

fn main(menu: &Menu, d: &MenuData<'_>) -> Vec<Row> {
    let mut rows = Vec::new();
    let last = d.settings.last_flight.as_ref().and_then(|l| match l {
        LastFlight::Mission(id) => d
            .missions
            .iter()
            .find(|m| m.desc.id == *id)
            .map(|m| m.desc.title.clone()),
        LastFlight::Free { map, .. } => d
            .maps
            .iter()
            .find(|m| m.id == *map)
            .map(|m| format!("Free flight, {}", m.name)),
    });
    let barred = d.spec.free_flight_only
        && matches!(&d.settings.last_flight, Some(LastFlight::Mission(id))
            if !d.missions.iter().any(|m| m.desc.id == *id && m.desc.aircraft.is_some()));
    if let Some(title) = last
        && !barred
    {
        rows.push(primary(
            &format!("Fly again: {title}"),
            Act::Do(Command::FlyAgain),
            "Start your last flight from the beginning.",
        ));
    }
    rows.push(link(
        "Fly",
        Page::Fly,
        "Choose a map, then a mission or free flight.",
    ));
    if let Some(c) = d.campaign {
        rows.push(link("Campaign", Page::Campaign, &c.intro));
    }
    rows.extend([
        link(
            "Online",
            Page::Online,
            "Fight other people on your network or over the internet.",
        ),
        link(
            "Hangar",
            Page::Hangar,
            "Choose your jet and look over its weapons and moving parts.",
        ),
        link("Logbook", Page::Logbook, "Your flights, hours and results."),
        link("Films", Page::Films, "Watch or delete saved flights."),
        link(
            "Settings",
            Page::Settings,
            "Graphics, sound, controls and units.",
        ),
        link("Quit", Page::Quit, "Close Sortie."),
    ]);
    rows.extend(update_hint(d));
    rows.extend(pack_hint(menu, d));
    rows
}

/// One line in the main menu when a newer version of Sortie is out.
fn update_hint(d: &MenuData<'_>) -> Option<Row> {
    if d.flight.is_some() {
        return None;
    }
    match d.updater.state() {
        UpdateState::Available {
            version,
            download_bytes,
            ..
        } => {
            let detail = if d.updater.kind().install_dir().is_some() {
                packs::size_label(download_bytes)
            } else {
                "New release".to_owned()
            };
            Some(link_with(
                &format!("Update to Sortie {version}"),
                detail,
                Page::Updates,
                "Only changed files are downloaded. Nothing happens without a click.",
            ))
        }
        UpdateState::Downloading {
            version,
            done_bytes,
            total_bytes,
            ..
        } => {
            let pct = done_bytes
                .saturating_mul(100)
                .checked_div(total_bytes)
                .map_or_else(|| "Downloading".to_owned(), |p| format!("{p}%"));
            Some(link_with(
                &format!("Updating to Sortie {version}"),
                pct,
                Page::Updates,
                "Downloading in the background. You can open Updates to check progress or cancel.",
            ))
        }
        UpdateState::ReadyToApply { version } => Some(link_with(
            &format!("Restart to apply Sortie {version}"),
            "Ready".to_owned(),
            Page::Updates,
            "All files are verified and ready to swap on restart.",
        )),
        _ => None,
    }
}

/// One line about the pack of the chosen map, while it is missing and would
/// show.
fn pack_hint(menu: &Menu, d: &MenuData<'_>) -> Option<Row> {
    let tier = d.settings.quality.tier().unwrap_or(d.tier);
    if d.flight.is_some() || !d.settings.pack_hint || tier == QualityTier::Potato {
        return None;
    }
    let map = d.maps.get(menu.map)?;
    let offer = packs::OFFERS.iter().find(|o| o.map == map.id)?;
    let here = d
        .packs
        .iter()
        .any(|i| i.pack.is_ok() && i.is_for(offer.map));
    if here || d.installs.stage(offer.map) != Stage::Idle {
        return None;
    }
    let what = match offer.map {
        "sierra" => "Aerial photographs, the shape of the ground and buildings.",
        _ => "The shape of the ground and buildings only, without photographs.",
    };
    Some(link_with(
        &format!("Finer ground for {}", map.name),
        format!("Free, {}", packs::size_label(offer.size_bytes)),
        Page::Packs,
        &format!("{what} Del hides this line for good."),
    ))
}

/// What stands in the place of the start of a mission or an online game while
/// the chosen jet is for free flight only.
fn free_flight_only(d: &MenuData<'_>) -> Option<Row> {
    d.spec.free_flight_only.then(|| {
        text(format!(
            "The {} is for free flight only. Choose another jet in the Hangar for this.",
            d.spec.name
        ))
    })
}

fn fly(menu: &Menu, d: &MenuData<'_>) -> Vec<Row> {
    let Some(map) = d.maps.get(menu.map) else {
        return vec![text(
            "No maps were found in data/terrain. Install Sortie again, or point SORTIE_DATA at its data folder.",
        )];
    };
    let mut rows = vec![choice(
        "Map",
        map.name.clone(),
        Act::Map,
        "Missions and free flight below are for this map.",
    )];
    rows.extend(pack_hint(menu, d));
    for (kind, title) in [
        (MissionKind::Training, "Training"),
        (MissionKind::Combat, "Missions"),
    ] {
        let mut listed = d
            .missions
            .iter()
            .enumerate()
            .filter(|(_, m)| m.desc.theatre == map.id && m.desc.kind == kind)
            .peekable();
        if listed.peek().is_some() {
            rows.push(heading(title));
        }
        for (i, m) in listed {
            rows.push(link(&m.desc.title, Page::Briefing(i), &m.desc.briefing));
        }
    }
    if d.missions.iter().all(|m| m.desc.theatre != map.id) {
        rows.push(heading("Missions"));
        rows.push(text("No missions on this map yet."));
    }
    rows.push(heading("No objectives"));
    rows.push(link(
        "Free flight",
        Page::FreeFlight,
        "Fly where you like, from the air or the runway.",
    ));
    rows
}

/// A row the player types into.
fn entry(menu: &Menu, label: &str, value: &str, e: TextField, help: &str) -> Row {
    let typing = menu.typing == Some(e);
    // The end matters while typing.
    const SHOWN: usize = 44;
    let skip = value.chars().count().saturating_sub(SHOWN);
    let mut value: String = value.chars().skip(skip).collect();
    if typing {
        value.push('_');
    }
    let item = UiItem::Binding {
        label: label.to_owned(),
        value,
        waiting: typing,
    };
    row(item, Act::Type(e), help)
}

fn jet_choice(d: &MenuData<'_>, help: &str) -> Row {
    let name = d.spec.name.split(" (").next().unwrap_or(&d.spec.name);
    choice("Jet", name.to_owned(), Act::Aircraft, help)
}

fn livery_choice(d: &MenuData<'_>, help: &str) -> Row {
    let now = d.settings.livery(&d.spec.id);
    let all = d.liveries;
    let worn = all.find(now).or_else(|| all.iter().next());
    let name = worn.map_or("Standard", |l| &l.name);
    choice("Livery", name, Act::Livery, help)
}

fn loadout_choice(d: &MenuData<'_>, help: &str) -> Row {
    choice(
        "Loadout",
        sentence_case(&d.settings.loadout),
        Act::Loadout,
        help,
    )
}

fn online(menu: &Menu, d: &MenuData<'_>) -> Vec<Row> {
    let s = &d.settings.online;
    let mut rows = Vec::new();
    if !d.online.message.is_empty() {
        rows.push(text(d.online.message.clone()));
        if d.online.message.contains("different version") {
            let label = match d.updater.state() {
                UpdateState::Available { version, .. } => {
                    format!("Update to Sortie {version}")
                }
                UpdateState::ReadyToApply { version } => {
                    format!("Restart to apply Sortie {version}")
                }
                _ => "Check for a Sortie update".to_owned(),
            };
            rows.push(link(
                &label,
                Page::Updates,
                "Online games require the same version of Sortie.",
            ));
        }
    }
    rows.push(entry(
        menu,
        "Your name",
        &s.name,
        TextField::Name,
        "What the other players see. Up to 10 letters.",
    ));
    rows.push(jet_choice(d, "The jet you join with."));
    if d.spec.free_flight_only {
        rows.push(text(format!(
            "The {} is for free flight only and cannot join or host a game. Choose another jet above.",
            d.spec.name
        )));
        return rows;
    }
    rows.extend([
        loadout_choice(
            d,
            "The weapons you carry online. Same choice as in the Hangar.",
        ),
        livery_choice(d, "The paint that the other players see."),
        link(
            "Host a game",
            Page::OnlineHost,
            "Start a server on this computer and play on it.",
        ),
        heading("Games on this network"),
    ]);
    if d.online.servers.is_empty() {
        rows.push(text("None found yet. A game shows up here by itself."));
    }
    for f in &d.online.servers {
        let i = &f.info;
        if let Some(why) = cannot_join(i) {
            rows.push(fact(&i.name, why));
            continue;
        }
        let map = d.maps.iter().find(|m| m.id == i.theatre);
        let detail = format!(
            "{}, {}, {} of {}, {} ms",
            i.mode.label(),
            map.map_or(i.theatre.as_str(), |m| m.name.as_str()),
            i.players,
            i.places,
            f.ping_ms
        );
        let act = Act::Do(Command::Join {
            address: f.address,
            theatre: i.theatre.clone(),
        });
        let help = format!("{}, {} AI pilots.", f.address, i.bots);
        rows.push(row(
            UiItem::Link {
                label: i.name.clone(),
                detail,
            },
            act,
            &help,
        ));
    }
    rows.extend([
        heading("Game somewhere else"),
        entry(
            menu,
            "Address",
            &s.address,
            TextField::Address,
            "Name or number of the computer that hosts, such as 203.0.113.5. Ctrl+V pastes.",
        ),
        action(
            "Join this address",
            Act::Do(Command::JoinAddress),
            "The host must let UDP port 47600 through its router.",
        ),
    ]);
    rows
}

fn sky_label(sky: &str) -> &str {
    let known = OnlineSettings::SKIES.iter().find(|k| k.0 == sky);
    known.map_or(sky, |k| k.1)
}

fn online_host(d: &MenuData<'_>) -> Vec<Row> {
    let s = &d.settings.online;
    let map = d.maps.iter().find(|m| m.id == s.map);
    let set = |f| Act::Host(f);
    let mut rows = vec![
        choice(
            "Map",
            map.map_or(s.map.as_str(), |m| m.name.as_str()),
            set(HostField::Map),
            "Every player needs the same map.",
        ),
        choice(
            "Time of day",
            sky_label(&s.sky),
            set(HostField::Sky),
            "The sun moves on from there while you play.",
        ),
        choice(
            "Clouds",
            OnlineSettings::weather_label(s.weather),
            set(HostField::Weather),
            "They hide jets from eyes and heat seekers, not from radar.",
        ),
        choice(
            "Rules",
            s.mode.label(),
            set(HostField::Mode),
            match s.mode {
                Mode::FreeForAll => "Everybody against everybody, up to 12 players.",
                Mode::Teams => "Blue against red, up to 12 players.",
                Mode::Duel => "Two players, head to head, without AI pilots.",
            },
        ),
    ];
    if map.is_none_or(|m| m.airfield.is_some()) {
        rows.push(choice(
            "Players begin",
            s.start.label(),
            set(HostField::Start),
            match s.start {
                Start::Air => "1,800 m above the ground, near the fight.",
                Start::Runway => {
                    "Lined up with the engine running. Each side has its own end. AI pilots begin in the air."
                }
            },
        ));
    } else {
        rows.push(text("Players begin in the air: this map has no airfield."));
    }
    if s.mode != Mode::Duel {
        rows.push(choice(
            "AI pilots",
            s.bots.to_string(),
            set(HostField::Bots),
            "They fill the sky while few people are there.",
        ));
    }
    rows.extend([
        choice(
            "Kills to win",
            match s.score {
                0 => "No end".to_owned(),
                n => n.to_string(),
            },
            set(HostField::Score),
            "The round ends at this score and a new one begins.",
        ),
        primary(
            "Start",
            Act::Do(Command::HostGame),
            "Others on your network see the game in their list. The wind is the one set under Pilot.",
        ),
    ]);
    rows
}

/// Rules of the running game, for the score board.
fn rules(d: &MenuData<'_>) -> String {
    d.online
        .map
        .as_ref()
        .map_or_else(String::new, |m| match m.score_limit {
            0 => m.mode.label().to_owned(),
            n => format!("{}, first to {n}", m.mode.label()),
        })
}

/// Short name of a jet on the score board.
fn jet_label(jet: u8) -> &'static str {
    JET_NAMES.get(usize::from(jet)).copied().unwrap_or("Jet")
}

/// Marks the player on the score board.
pub(super) const YOU: &str = " (you)";

fn scores(d: &MenuData<'_>) -> Vec<Row> {
    let o = &d.online;
    let line = |e: &RosterEntry| {
        let name = if e.player == o.me {
            format!("{}{YOU}", e.name)
        } else {
            e.name.clone()
        };
        let link = match e.ping_ms {
            _ if usize::from(e.player) >= MAX_PLAYERS => "AI".to_owned(),
            ms => format!("{ms} ms"),
        };
        let s = |n: u16| if n == 1 { "" } else { "s" };
        fact(
            &name,
            format!(
                "{}, {} kill{}, {} lost, {link}",
                jet_label(e.jet),
                e.kills,
                s(e.kills),
                e.deaths
            ),
        )
    };
    let mut list = o.roster.clone();
    list.sort_by_key(|e| (std::cmp::Reverse(e.kills), e.deaths, e.player));
    if o.map.as_ref().is_some_and(|m| m.mode != Mode::Teams) {
        return list.iter().map(line).collect();
    }
    let (blue, red) = team_scores(&list);
    let mut rows = Vec::new();
    for (side, name, sum) in [(Side::Blue, "Blue", blue), (Side::Red, "Red", red)] {
        rows.push(heading(&format!("{name}: {sum}")));
        rows.extend(list.iter().filter(|e| e.side == side).map(line));
    }
    rows
}

fn chat(menu: &Menu) -> Vec<Row> {
    let mut row = entry(
        menu,
        "Say",
        &menu.chat,
        TextField::Chat,
        "Your jet flies on.",
    );
    row.act = Act::Do(Command::Say(menu.chat.clone()));
    vec![row]
}

fn free_flight(menu: &Menu, d: &MenuData<'_>) -> Vec<Row> {
    let u = d.settings.units;
    let Some(map) = d.maps.get(menu.map) else {
        return Vec::new();
    };
    let start = |start| {
        Act::Do(Command::StartFree {
            map: menu.map,
            start,
        })
    };
    let mut rows = vec![primary(
        "Start in the air",
        start(StartPlace::Air),
        "Already flying, gear up, engine at cruise power.",
    )];
    if map.airfield.is_some() {
        rows.push(primary(
            "Start on the runway",
            start(StartPlace::Runway),
            "At the end of the runway with the engine running.",
        ));
        rows.push(primary(
            "Start parked and cold",
            start(StartPlace::Parked),
            "On the apron with everything off. A checklist helps you start the jet and taxi.",
        ));
    }
    rows.push(heading("Sky"));
    rows.push(choice(
        "Time of day",
        sky_label(&d.settings.free_sky),
        Act::FreeSky,
        "The sun moves on from there while you fly.",
    ));
    rows.push(choice(
        "Clouds",
        OnlineSettings::weather_label(d.settings.free_weather),
        Act::FreeWeather,
        "They hide jets from eyes and heat seekers, not from radar.",
    ));
    rows.push(heading("This map"));
    rows.push(fact(
        "Airfield",
        map.airfield.clone().unwrap_or_else(|| "None".to_owned()),
    ));
    rows.push(fact("Lowest ground", u.altitude(map.height_range_m.0)));
    rows.push(fact("Highest ground", u.altitude(map.height_range_m.1)));
    rows
}

/// Straight legs of a mission: name, heading in degrees, distance, altitude.
fn legs(desc: &MissionDesc) -> Vec<(String, f64, f64, f64)> {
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

/// The flight the campaign has come to, and its mission (index).
fn next_flight<'a>(d: &MenuData<'a>) -> Option<(&'a CampaignFlight, usize)> {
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

fn jets_left(c: &CampaignDesc, d: &MenuData<'_>) -> Row {
    let left = d.progress.jets_left(c);
    let value = format!("{left} of {}", c.jets);
    if left <= 1 {
        warning("Jets left", value)
    } else {
        fact("Jets left", value)
    }
}

fn campaign(d: &MenuData<'_>) -> Vec<Row> {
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
            rows.push(free_flight_only(d).unwrap_or_else(|| {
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
fn briefing(i: usize, fly: Row, d: &MenuData<'_>) -> Vec<Row> {
    let Some(m) = d.missions.get(i) else {
        return vec![text("This mission is no longer installed.")];
    };
    let u = d.settings.units;
    let desc = &m.desc;
    let mut rows = vec![
        text(desc.briefing.clone()),
        match &desc.aircraft {
            // It brings the jet that it needs.
            Some(_) => fly,
            None => free_flight_only(d).unwrap_or(fly),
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
        let song = ECLIPSE_TRACKS.iter().find_map(|name| d.music.find(name));
        match song.and_then(|i| d.music.tracks().get(i)) {
            Some(track) => rows.push(fact("Music", track.name.clone())),
            None => rows.extend([
                text(format!(
                    "For its music, drop a song with \"on the floor\" in its name on the window, or put it into {}",
                    d.music.dir().display()
                )),
                action(
                    "Hear that song on YouTube",
                    Act::Do(Command::OpenLink(ECLIPSE_SONG_URL)),
                    "Opens your browser. Sortie does not download songs.",
                ),
            ]),
        }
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

fn wingmen(n: usize) -> String {
    if n == 1 {
        "1 wingman".to_owned()
    } else {
        format!("{n} wingmen")
    }
}

/// `BANDIT 1` as `Bandit 1`.
fn sentence_case(s: &str) -> String {
    let mut chars = s.chars();
    chars.next().map_or_else(String::new, |c| {
        c.to_uppercase()
            .chain(chars.as_str().to_lowercase().chars())
            .collect()
    })
}

/// Weapons and fuel every flight starts with.
fn load_rows(d: &MenuData<'_>, loadout: &str) -> Vec<Row> {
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
    let mut rows = vec![
        fact("Gun", format!("{name}, {rounds} rounds")),
        fact(
            "Heat-seeking",
            format!("{} × AIM-9M", hung.count(StoreKind::Aim9m)),
        ),
    ];
    let radar = hung.count(StoreKind::Aim120c);
    if radar > 0 {
        rows.push(fact("Radar-guided", format!("{radar} × AIM-120C")));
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

fn need_song(d: &MenuData<'_>) -> Vec<Row> {
    vec![
        text("Sortie opens with an airshow flown to \"Macarena\"."),
        text(
            "The song is not included, because the recording is not ours to give away. Put your \
             own copy, MP3 or WAV, in the folder below. Its file name must contain the title. \
             A slowed and reverb version fits the scene best.",
        ),
        text(d.music.dir().display().to_string()),
        text("The game goes on by itself once the file is there."),
        primary(
            "Play without the song",
            Act::Do(Command::SkipSong),
            "Leaves out the opening airshow. Add the song at any time to see it.",
        ),
        action("Look again", Act::Music(MusicRow::Rescan), ""),
        action(
            "Hear the song on YouTube",
            Act::Do(Command::OpenLink(DANCE_SONG_URL)),
            "Opens your browser. Sortie does not download songs.",
        ),
        action("Quit to desktop", Act::Do(Command::Quit), ""),
    ]
}

fn hangar(d: &MenuData<'_>) -> Vec<Row> {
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
    // Not over a flight, whose map it could unload.
    if let Some(track) = d.music.find(DANCE_TRACK)
        && d.flight.is_none()
    {
        rows.push(action(
            "Airshow",
            Act::Do(Command::Show(track)),
            "Watch the opening again.",
        ));
    }
    rows
}

fn overview(d: &MenuData<'_>) -> Vec<Row> {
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
        fact("With afterburner", kn(s.engine.ab_thrust_sl_n)),
        heading("Limits"),
        fact("Load", format!("{} g", s.limits.max_g_pos)),
        fact("Top speed", format!("Mach {:.2}", s.limits.mach_limit)),
        heading("Seen by radar (estimate)"),
        fact("From ahead", seen(DVec3::X)),
        fact("From the side", seen(DVec3::Y)),
        fact("From behind", seen(-DVec3::X)),
    ]
}

fn loadout(d: &MenuData<'_>) -> Vec<Row> {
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

fn parts(d: &MenuData<'_>) -> Vec<Row> {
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

fn result_label(e: &Entry) -> &'static str {
    if e.aircraft_lost && e.outcome != Outcome::Completed {
        "Aircraft lost"
    } else if e.free_flight {
        "Free flight"
    } else {
        e.outcome.label()
    }
}

fn logbook(d: &MenuData<'_>) -> Vec<Row> {
    let t = &d.logbook.totals;
    if d.logbook.entries.is_empty() {
        return vec![text(
            "No flights yet. Each one is written here when it ends.",
        )];
    }
    let mut rows = vec![
        heading("Totals"),
        fact("Flights", format!("{}", t.flights)),
        fact("Flight time", duration_label(t.time_s)),
        fact("Missions completed", format!("{}", t.missions_completed)),
        fact("Kills", format!("{}", t.kills)),
        fact("Landings", format!("{}", t.landings)),
        fact("Aircraft lost", format!("{}", t.aircraft_lost)),
        heading("Flights, newest first"),
    ];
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

fn films_list(d: &MenuData<'_>) -> Vec<Row> {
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

fn film_entry(i: usize, f: &SavedFilm, d: &MenuData<'_>) -> Vec<Row> {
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
fn record_rows(e: &Entry, u: Units) -> Vec<Row> {
    let aircraft = if e.aircraft_lost {
        warning("Aircraft", "Lost")
    } else {
        fact("Aircraft", "Undamaged or repairable")
    };
    vec![
        heading("Flight"),
        fact("Map", e.map.clone()),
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

fn settings() -> Vec<Row> {
    vec![
        link(
            "Graphics",
            Page::Graphics,
            "Quality, resolution, fullscreen and frame rate.",
        ),
        link("Sound", Page::Sound, "Volumes, and your own music."),
        link(
            "Controls",
            Page::Controls,
            "Keys, gamepad, stick and throttle.",
        ),
        link(
            "Interface",
            Page::Interface,
            "Units, HUD brightness, night cards and hints.",
        ),
        link(
            "Pilot",
            Page::Pilot,
            "Auto look, head movement, G effects and body.",
        ),
        link(
            "Packs",
            Page::Packs,
            "Finer ground for the maps. Free, and the game is complete without.",
        ),
        link(
            "Updates",
            Page::Updates,
            "Check for newer versions of Sortie and download only changed files.",
        ),
        link("Credits", Page::Credits, "Who made the parts of Sortie."),
    ]
}

fn graphics(d: &MenuData<'_>) -> Vec<Row> {
    let s = &*d.settings;
    let quality = match s.quality {
        Quality::Automatic => "Automatic",
        Quality::Low => "Low",
        Quality::Medium => "Medium",
        Quality::High => "High",
    };
    let resolution = s
        .resolution_percent
        .map_or_else(|| "Automatic".to_owned(), |p| format!("{p}%"));
    let mut rows = vec![
        choice(
            "Quality",
            quality,
            Act::Set(Field::Quality),
            "Detail of the world and the jet. Takes effect the next time Sortie starts.",
        ),
        fact("Quality in use now", tier_label(d.tier)),
        choice(
            "3D resolution",
            resolution,
            Act::Set(Field::Resolution),
            "Lower is faster and softer; FSR 1 keeps edges clean. Automatic is full, but adapts on Low quality.",
        ),
        choice(
            "Motion blur",
            s.motion_blur.label(),
            Act::Set(Field::MotionBlur),
            "Streaks the ground at speed; your jet stays sharp. Medium and High quality only.",
        ),
        choice(
            "Air effects",
            s.air_effects.label(),
            Act::Set(Field::AirEffects),
            "Vapour, booms and wind. Realistic follows the moisture of the air and the speed of sound.",
        ),
        choice(
            "Canopy glass",
            s.canopy_glass.label(),
            Act::Set(Field::CanopyGlass),
            "The curved glass bends the world and glares in the sun. On Low quality it only glares.",
        ),
        link(
            "Sky effects",
            Page::SkyEffects,
            "Lightning, rain, contrails and other touches, each on its own.",
        ),
        choice(
            "Fullscreen",
            on_off(s.fullscreen),
            Act::Set(Field::Fullscreen),
            "Fill the screen without a window border.",
        ),
        choice(
            "Wait for the display",
            on_off(s.vsync),
            Act::Set(Field::Vsync),
            "Vsync: stops the picture tearing. Turn it off for the lowest delay.",
        ),
        choice(
            "Frame rate limit",
            s.fps_limit
                .map_or_else(|| "None".to_owned(), |l| format!("{l} per second")),
            Act::Set(Field::FpsLimit),
            "Saves power and heat, and evens out the pace. Above the display's own rate it has no effect while waiting for the display.",
        ),
        choice(
            "Show frame rate",
            on_off(s.show_fps),
            Act::Set(Field::ShowFps),
            "Frames per second at the bottom of the screen.",
        ),
    ];
    if s.quality.tier().is_some_and(|t| t != d.tier) {
        rows.insert(2, warning("Restart needed", "To change quality"));
    }
    rows.push(defaults(Field::DefaultGraphics));
    rows
}

fn sky_effects(d: &MenuData<'_>) -> Vec<Row> {
    let on = &d.settings.sky_effects;
    let entry = |e: SkyEffect| {
        let (label, help) = match e {
            SkyEffect::Shafts => (
                "Shafts of light",
                "Sunbeams under broken cloud. High quality only.",
            ),
            SkyEffect::Glory => (
                "Glory",
                "Your jet's shadow on a cloud below, ringed with colour. Medium and High quality only.",
            ),
            SkyEffect::Contrails => (
                "Contrails",
                "White trails in cold air, longest near ice clouds.",
            ),
            SkyEffect::Lightning => (
                "Lightning and thunder",
                "Flashes in storm clouds. Turn it off if flashing light troubles you.",
            ),
            SkyEffect::Rain => ("Rain", "Grey curtains of rain under storm clouds."),
            SkyEffect::Drops => (
                "Drops on the canopy",
                "Water on the glass in rain and cloud. Medium and High quality only.",
            ),
        };
        choice(
            label,
            on_off(on.has(e)),
            Act::Set(Field::SkyEffect(e)),
            help,
        )
    };
    let mut rows: Vec<Row> = SkyEffect::ALL.into_iter().map(entry).collect();
    rows.push(defaults(Field::DefaultSkyEffects));
    rows
}

fn defaults(field: Field) -> Row {
    action(
        "Restore defaults",
        Act::Set(field),
        "Put everything on this page back as it was.",
    )
}

fn sound(d: &MenuData<'_>) -> Vec<Row> {
    let s = &*d.settings;
    let volume = |label, v, f, help| percent_slider(label, v, 0, 100, Act::Set(f), help);
    vec![
        volume(
            "Everything",
            s.master_percent,
            Field::Master,
            "All sound, including music.",
        ),
        volume(
            "Engine and air",
            s.engine_percent,
            Field::Engine,
            "The jet and the wind.",
        ),
        volume(
            "Weapons",
            s.weapons_percent,
            Field::Weapons,
            "Gun, missiles, flares and explosions.",
        ),
        volume(
            "Warnings",
            s.warnings_percent,
            Field::Warnings,
            "Cockpit alarms and the missile's seeker tone.",
        ),
        volume(
            "Pilot",
            s.pilot_percent,
            Field::PilotSounds,
            "Your breath, heartbeat and G-suit, heard in the cockpit.",
        ),
        choice(
            "Radio calls",
            on_off(s.radio_calls),
            Act::Set(Field::RadioCalls),
            "Your wingman, the controller and the instructor speak to you.",
        ),
        volume(
            "Radio volume",
            s.radio_percent,
            Field::RadioVolume,
            "How loud the calls are. At 0% you still read them.",
        ),
        link_with(
            "Music",
            d.music
                .current_name()
                .unwrap_or("Your own tracks")
                .to_owned(),
            Page::Music,
            "Play WAV and MP3 files from your music folder.",
        ),
        defaults(Field::DefaultSound),
    ]
}

fn state_label(state: PlayState) -> &'static str {
    match state {
        PlayState::Stopped => "Stopped",
        PlayState::Loading => "Loading",
        PlayState::Playing => "Playing",
        PlayState::Paused => "Paused",
    }
}

fn clock(s: f64) -> String {
    let t = s.max(0.0) as u64;
    format!("{}:{:02}", t / 60, t % 60)
}

fn music(d: &MenuData<'_>) -> Vec<Row> {
    let p = &*d.music;
    let s = &p.settings;
    let act = |r| Act::Music(r);
    let mut rows = Vec::new();
    if p.tracks().is_empty() {
        rows.push(text(format!(
            "No tracks yet. Drop WAV or MP3 files on the window, or put them in {}.",
            p.dir().display()
        )));
    } else {
        let status = p.status();
        let time = if status.duration_s > 0.0 {
            format!(
                "{} of {}",
                clock(status.position_s),
                clock(status.duration_s)
            )
        } else {
            String::new()
        };
        rows.push(fact(p.current_name().unwrap_or("Nothing playing"), time));
        let playing = p.state() == PlayState::Playing;
        rows.push(action(
            if playing { "Pause" } else { "Play" },
            act(MusicRow::PlayPause),
            "Also P on this page.",
        ));
        rows.push(action(
            "Next track",
            act(MusicRow::Next),
            "Also . on this page.",
        ));
        rows.push(action(
            "Previous track",
            act(MusicRow::Previous),
            "Also , on this page.",
        ));
    }
    let (lo, hi) = MusicSettings::SPEED_RANGE;
    rows.extend([
        percent_slider(
            "Volume",
            s.volume_percent,
            0,
            100,
            act(MusicRow::Volume),
            "Music only.",
        ),
        percent_slider(
            "Speed",
            s.speed_percent,
            lo,
            hi,
            act(MusicRow::Speed),
            "Changes the pitch too, like a tape.",
        ),
        choice(
            "Shuffle",
            on_off(s.shuffle),
            act(MusicRow::Shuffle),
            "Play tracks in a random order.",
        ),
        choice(
            "Repeat",
            match s.repeat {
                RepeatMode::Off => "Off",
                RepeatMode::All => "All tracks",
                RepeatMode::One => "This track",
            },
            act(MusicRow::Repeat),
            "What happens when a track ends.",
        ),
        choice(
            "Play when Sortie starts",
            on_off(s.play_at_launch),
            act(MusicRow::PlayAtLaunch),
            "",
        ),
        action(
            "Look for new files",
            act(MusicRow::Rescan),
            "Read the music folder again.",
        ),
        action(
            "Song of mission 21, on YouTube",
            Act::Do(Command::OpenLink(ECLIPSE_SONG_URL)),
            "On the Floor x Hardtekk (ultra slowed), floorage. Opens your browser.",
        ),
        action(
            "Song of the opening, on YouTube",
            Act::Do(Command::OpenLink(DANCE_SONG_URL)),
            "Macarena (slowed + reverb), LegoGuy Productions. Opens your browser.",
        ),
    ]);
    if !p.tracks().is_empty() {
        rows.push(heading("Tracks"));
    }
    for (i, t) in p.tracks().iter().enumerate() {
        let item = UiItem::Action {
            label: match p.failure(i) {
                Some(_) => format!("{} (cannot be played)", t.name),
                None => t.name.clone(),
            },
            primary: false,
        };
        rows.push(row(
            item,
            act(MusicRow::Track(i)),
            p.failure(i).unwrap_or("Play this track."),
        ));
    }
    rows
}

fn controls() -> Vec<Row> {
    vec![
        link(
            "Flight",
            Page::ControlsFlight,
            "Stick, rudder, throttle, gear and brakes.",
        ),
        link(
            "Weapons",
            Page::ControlsWeapons,
            "Gun, missiles, flares and targets.",
        ),
        link("Views", Page::ControlsViews, "Cameras and looking around."),
        link(
            "Menus and music",
            Page::ControlsOther,
            "Pause, help and the music player.",
        ),
        link(
            "Stick calibration",
            Page::Calibration,
            "Dead zone and response of each axis, with live readings.",
        ),
        action(
            "Restore defaults",
            Act::DefaultControls,
            "Put every binding and calibration back as it was.",
        ),
    ]
}

const FLIGHT_AXES: [AxisAction; 5] = [
    AxisAction::Pitch,
    AxisAction::Roll,
    AxisAction::Yaw,
    AxisAction::Throttle,
    AxisAction::WheelBrake,
];
const VIEW_AXES: [AxisAction; 3] = [AxisAction::LookYaw, AxisAction::LookPitch, AxisAction::Zoom];
const FLIGHT_BUTTONS: [ButtonAction; 12] = [
    ButtonAction::ToggleGear,
    ButtonAction::ToggleAirbrake,
    ButtonAction::ToggleCanopy,
    ButtonAction::ToggleHook,
    ButtonAction::ToggleFbw,
    ButtonAction::Autopilot,
    ButtonAction::ParkingBrake,
    ButtonAction::LandingLight,
    ButtonAction::AutoStart,
    ButtonAction::Eject,
    ButtonAction::ResetAirborne,
    ButtonAction::ResetRunway,
];
const WEAPON_BUTTONS: [ButtonAction; 6] = [
    ButtonAction::FireGun,
    ButtonAction::FireMissile,
    ButtonAction::CycleWeapon,
    ButtonAction::CycleTarget,
    ButtonAction::DeployFlare,
    ButtonAction::ToggleMasterArm,
];
const VIEW_BUTTONS: [ButtonAction; 9] = [
    ButtonAction::CycleCamera,
    ButtonAction::CameraCockpit,
    ButtonAction::CameraChase,
    ButtonAction::CameraFlyby,
    ButtonAction::CameraPadlock,
    ButtonAction::Pointer,
    ButtonAction::FreeLook,
    ButtonAction::CenterView,
    ButtonAction::ToggleAutoLook,
];
const OTHER_BUTTONS: [ButtonAction; 9] = [
    ButtonAction::Pause,
    ButtonAction::ToggleHelp,
    ButtonAction::OpenControls,
    ButtonAction::OpenMusic,
    ButtonAction::MusicPlayPause,
    ButtonAction::MusicNext,
    ButtonAction::MusicPrevious,
    ButtonAction::ShowScores,
    ButtonAction::Chat,
];

/// What pushing an axis each way does: positive, then negative.
fn axis_ends(a: AxisAction) -> (&'static str, Option<&'static str>) {
    match a {
        AxisAction::Pitch => ("Nose up", Some("Nose down")),
        AxisAction::Roll => ("Roll right", Some("Roll left")),
        AxisAction::Yaw => ("Rudder right", Some("Rudder left")),
        AxisAction::Throttle => ("More throttle", Some("Less throttle")),
        AxisAction::WheelBrake => ("Wheel brakes", None),
        AxisAction::LookYaw => ("Look right", Some("Look left")),
        AxisAction::LookPitch => ("Look up", Some("Look down")),
        AxisAction::Zoom => ("Zoom in", Some("Zoom out")),
    }
}

fn axis_name(a: AxisAction) -> &'static str {
    match a {
        AxisAction::Pitch => "Pitch axis",
        AxisAction::Roll => "Roll axis",
        AxisAction::Yaw => "Rudder axis",
        AxisAction::Throttle => "Throttle axis",
        AxisAction::WheelBrake => "Wheel brake axis",
        AxisAction::LookYaw => "Look left and right axis",
        AxisAction::LookPitch => "Look up and down axis",
        AxisAction::Zoom => "Zoom axis",
    }
}

fn button_name(b: ButtonAction) -> &'static str {
    match b {
        ButtonAction::ToggleFbw => "Flight computer: normal or direct",
        ButtonAction::ResetAirborne => "Start again in the air",
        ButtonAction::ResetRunway => "Start again on the runway",
        ButtonAction::CycleWeapon => "Next weapon",
        ButtonAction::CycleTarget => "Next target",
        ButtonAction::DeployFlare => "Release a flare and chaff",
        ButtonAction::CycleCamera => "Next view",
        ButtonAction::CameraCockpit => "Cockpit",
        ButtonAction::CameraChase => "Chase",
        ButtonAction::CameraFlyby => "Flyby",
        ButtonAction::CameraPadlock => "Watch the target",
        ButtonAction::Pointer => "Free the pointer for the cockpit",
        ButtonAction::AutoStart => "Start a cold jet by itself",
        ButtonAction::Autopilot => "Autopilot: hold height and heading",
        ButtonAction::LandingLight => "Taxi and landing light",
        ButtonAction::Eject => "Eject, held for half a second",
        ButtonAction::FreeLook => "Look around with the mouse",
        ButtonAction::CenterView => "Look ahead again",
        ButtonAction::ToggleHelp => "Show flight keys",
        ButtonAction::OpenControls => "Controls",
        ButtonAction::Pause => "Pause",
        ButtonAction::ShowScores => "Online: scores, while held",
        ButtonAction::Chat => "Online: write to the others",
        other => other.label(),
    }
}

fn bindings(
    menu: &Menu,
    d: &MenuData<'_>,
    axes: &[AxisAction],
    buttons: &[ButtonAction],
) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut bind = |label: &str, target: BindTarget| {
        let waiting = menu.capture.target() == Some(target);
        let axis = matches!(target, BindTarget::Axis(_));
        let value = match (waiting, axis) {
            (true, true) => "Move the stick or axis".to_owned(),
            (true, false) => "Press a key or button".to_owned(),
            _ => target
                .current(d.config)
                .unwrap_or_else(|| "Not set".to_owned()),
        };
        let item = UiItem::Binding {
            label: label.to_owned(),
            value,
            waiting,
        };
        let help = if axis {
            "For a stick, throttle, pedal or gamepad axis."
        } else {
            "For a key, mouse button, gamepad button or stick button."
        };
        rows.push(row(item, Act::Bind(target), help));
    };
    for &a in axes {
        let (plus, minus) = axis_ends(a);
        bind(plus, BindTarget::Plus(a));
        if let Some(minus) = minus {
            bind(minus, BindTarget::Minus(a));
        }
    }
    for &b in buttons {
        bind(button_name(b), BindTarget::Button(b));
    }
    for &a in axes {
        bind(axis_name(a), BindTarget::Axis(a));
    }
    if axes.is_empty() {
        return rows;
    }
    // Keys first, since most players start with them; sticks below.
    let keys = rows.len() - axes.len();
    rows.insert(keys, heading("Stick, throttle and gamepad"));
    rows.insert(0, heading("Keys and buttons"));
    rows
}

/// Raw and calibrated reading of an axis, if a device drives it.
fn reading(a: AxisAction, d: &MenuData<'_>) -> Option<(f32, f32)> {
    let b = d.config.axes.get(&a)?;
    let raw = b.analog.iter().find_map(|s| d.snap.read_analog_raw(s))?;
    let out = if a.is_unipolar() {
        apply_unipolar(raw, &b.calibration)
    } else {
        apply_bipolar(raw, &b.calibration)
    };
    Some((raw, out))
}

fn calibration_list(d: &MenuData<'_>) -> Vec<Row> {
    AxisAction::ALL
        .iter()
        .enumerate()
        .map(|(i, &a)| {
            let detail = match reading(a, d) {
                Some((_, out)) => format!("{:+.0}%", out * 100.0),
                None => "No axis".to_owned(),
            };
            link_with(
                a.label(),
                detail,
                Page::CalibrationAxis(i),
                "Move the axis to see its reading change.",
            )
        })
        .collect()
}

fn calibration(i: usize, d: &MenuData<'_>) -> Vec<Row> {
    let a = AxisAction::ALL[i];
    let Some(b) = d.config.axes.get(&a) else {
        return vec![text("This axis has no settings.")];
    };
    let c = &b.calibration;
    let permille = |v: f32| (v.clamp(0.0, 1.0) * 1000.0).round() as u16;
    let mut rows = vec![heading("Reading now")];
    match reading(a, d) {
        Some((raw, out)) => {
            rows.push(fact("From the device", format!("{:+.0}%", raw * 100.0)));
            rows.push(fact("To the jet", format!("{:+.0}%", out * 100.0)));
        }
        None => rows.push(text(
            "No stick or gamepad axis is moving this. Set one under Controls first.",
        )),
    }
    rows.extend([
        heading("Response"),
        row(
            UiItem::Slider {
                label: "Dead zone".to_owned(),
                value: format!("{:.0}%", c.deadzone * 100.0),
                permille: permille(c.deadzone / MAX_DEADZONE),
            },
            Act::Calibrate(i, Calibrate::Deadzone),
            "Movement near the centre that is ignored. Raise it if the jet drifts.",
        ),
        row(
            UiItem::Slider {
                label: "Curve".to_owned(),
                value: format!("{:.1}", c.curve),
                permille: permille((c.curve - CURVE.0) / (CURVE.1 - CURVE.0)),
            },
            Act::Calibrate(i, Calibrate::Curve),
            "1.0 is even. Higher is gentler near the centre.",
        ),
        choice(
            "Reversed",
            on_off(c.invert),
            Act::Calibrate(i, Calibrate::Invert),
            "Swap the two directions.",
        ),
        action(
            "Restore defaults",
            Act::Calibrate(i, Calibrate::Default),
            "Put this axis back as it was.",
        ),
    ]);
    rows
}

fn interface(d: &MenuData<'_>) -> Vec<Row> {
    let s = &*d.settings;
    vec![
        choice(
            "Units",
            match s.units {
                Units::Metric => "Metres, km, kg",
                Units::Aviation => "Feet, nm, lb",
            },
            Act::Set(Field::Units),
            "For the HUD and these pages. Airspeed is always in knots.",
        ),
        percent_slider(
            "HUD brightness",
            s.hud_brightness_percent,
            Settings::MIN_HUD,
            100,
            Act::Set(Field::HudBrightness),
            "The green symbols in flight.",
        ),
        choice(
            "Gun sight",
            s.gun_sight.label(),
            Act::Set(Field::GunSight),
            "Lead pipper shows where to aim ahead of the target. Real LCOS places the ring on the target.",
        ),
        choice(
            "HUD style",
            s.hud_style.label(),
            Act::Set(Field::HudStyle),
            "Tactical adds unlocked radar contacts, plain weapon names, cues and hit feedback. Minimal real matches an F-16 HUD.",
        ),
        choice(
            "Require missile lock",
            on_off(s.require_missile_lock),
            Act::Set(Field::RequireMissileLock),
            "Stops an AIM-9 from launching without an IR lock and says why.",
        ),
        choice(
            "Cards",
            if s.night_cards { "Night" } else { "Day" },
            Act::Set(Field::NightCards),
            "Night cards are dark, for playing in a dark room.",
        ),
        choice(
            "Flight hints",
            on_off(s.flight_hints),
            Act::Set(Field::FlightHints),
            "Which key to press, under the objective and in the corner.",
        ),
        choice(
            "Taxi line",
            on_off(s.taxi_line),
            Act::Set(Field::TaxiLine),
            "A line on the ground from your jet to the runway.",
        ),
        choice(
            "Cockpit systems",
            match s.cockpit_systems {
                Handling::Assisted => "Assisted",
                Handling::Full => "Full",
            },
            Act::Set(Field::CockpitSystems),
            "Assisted works the switches that you leave alone. Full leaves them all to you, and wrong handling breaks parts.",
        ),
        choice(
            "Random failures",
            match s.random_failures {
                Failures::Off => "Off",
                Failures::Rare => "Rare",
                Failures::Often => "Often",
            },
            Act::Set(Field::RandomFailures),
            "Parts of your jet break by themselves. Rare is about every 20 minutes, Often every 3.",
        ),
        percent_slider(
            "Camera shake",
            s.camera_shake_percent,
            0,
            100,
            Act::Set(Field::CameraShake),
            "How much the view reacts to speed and G. At 0% it is rigid.",
        ),
        defaults(Field::DefaultInterface),
    ]
}

fn pilot(d: &MenuData<'_>) -> Vec<Row> {
    let p = &d.settings.pilot;
    let slider = |label: &str, value: String, v: u8, (lo, hi): (u8, u8), f, help: &str| {
        let part = u32::from(v.saturating_sub(lo)) * 1000 / u32::from(hi - lo);
        let item = UiItem::Slider {
            label: label.to_owned(),
            value,
            permille: part as u16,
        };
        row(item, Act::Set(f), help)
    };
    vec![
        heading("Mouse steering"),
        choice(
            "The mouse moves",
            p.mouse_steering.label(),
            Act::Set(Field::MouseSteering),
            "A circle the jet flies to, or the stick. Keys fly the jet in free look.",
        ),
        slider(
            "Steering speed",
            format!("{}%", p.mouse_steer_percent),
            p.mouse_steer_percent,
            PilotSettings::MOUSE_LOOK,
            Field::MouseSteer,
            "How far the circle or stick goes when you move the mouse.",
        ),
        choice(
            "Self-centring",
            on_off(p.mouse_self_centre),
            Act::Set(Field::MouseSelfCentre),
            "The circle or stick goes back to the middle when the mouse rests.",
        ),
        choice(
            "Invert steering",
            on_off(p.mouse_steer_inverted),
            Act::Set(Field::MouseSteerInverted),
            "Swap up and down when the mouse steers.",
        ),
        heading("Weather"),
        choice(
            "Wind",
            match p.wind {
                WindLevel::Calm => "Calm",
                WindLevel::Light => "Light, 8 knots",
                WindLevel::Strong => "Strong, 23 knots",
            },
            Act::Set(Field::Wind),
            "Moves jets, shells and missiles. Gusts are roughest near the ground.",
        ),
        heading("Auto look"),
        choice(
            "Look round by itself",
            p.auto_look.label(),
            Act::Set(Field::AutoLook),
            "The pilot looks at what matters. Your own look always comes first.",
        ),
        link_with(
            "Looks at",
            looks_at(p),
            Page::PilotLook,
            "Choose what is worth a look.",
        ),
        percent_slider(
            "Strength",
            p.strength_percent,
            0,
            100,
            Act::Set(Field::LookStrength),
            "At 100% the target comes to the middle. Lower turns only part of the way.",
        ),
        slider(
            "Turn speed",
            format!("{}%", p.turn_speed_percent),
            p.turn_speed_percent,
            PilotSettings::TURN_SPEED,
            Field::TurnSpeed,
            "How fast the head turns to a target.",
        ),
        slider(
            "Widest angle",
            format!("{} deg", p.widest_deg),
            p.widest_deg,
            PilotSettings::WIDEST_DEG,
            Field::WidestLook,
            "Farthest auto look turns to either side.",
        ),
        slider(
            "Return delay",
            format!("{:.1} s", f32::from(p.return_ds) / 10.0),
            p.return_ds,
            PilotSettings::RETURN_DS,
            Field::LookReturn,
            "Time after a look with the numpad or stick before auto look goes on.",
        ),
        heading("Free look"),
        slider(
            "Mouse speed",
            format!("{}%", p.mouse_look_percent),
            p.mouse_look_percent,
            PilotSettings::MOUSE_LOOK,
            Field::MouseLook,
            "How far the view turns when you move the mouse.",
        ),
        choice(
            "Invert up and down",
            on_off(p.mouse_look_inverted),
            Act::Set(Field::MouseLookInverted),
            "Mouse forward looks down.",
        ),
        heading("Head and body"),
        percent_slider(
            "Head movement",
            p.head_movement_percent,
            0,
            100,
            Act::Set(Field::HeadMovement),
            "How much the eyes move with the neck, and the lean when looking behind.",
        ),
        percent_slider(
            "Horizon tilt",
            p.horizon_tilt_percent,
            0,
            100,
            Act::Set(Field::HorizonTilt),
            "The head tilts towards the horizon in turns.",
        ),
        choice(
            "G vision",
            on_off(p.g_vision),
            Act::Set(Field::GVision),
            "Grey-out and blackout in hard turns, red-out in hard pushes.",
        ),
        choice(
            "Last seconds",
            on_off(p.last_seconds),
            Act::Set(Field::LastSeconds),
            "Before a crash nobody can prevent you are in the cockpit. Then all goes dark.",
        ),
        choice(
            "Body",
            on_off(p.show_body),
            Act::Set(Field::ShowBody),
            "Your own arms, legs and chest in the cockpit.",
        ),
        defaults(Field::DefaultPilot),
    ]
}

/// Sum of the switches on the "Looks at" page.
fn looks_at(p: &PilotSettings) -> String {
    let on = [
        p.at_missiles,
        p.at_bandits,
        p.at_warnings,
        p.at_turns,
        p.at_runway,
        p.at_instruments,
    ];
    format!("{} of {}", on.iter().filter(|b| **b).count(), on.len())
}

fn pilot_look(d: &MenuData<'_>) -> Vec<Row> {
    let p = &d.settings.pilot;
    let switch = |label: &str, on, f, help: &str| choice(label, on_off(on), Act::Set(f), help);
    vec![
        heading("In a fight"),
        switch(
            "Missiles",
            p.at_missiles,
            Field::AtMissiles,
            "Missiles that home on you, if you could see them.",
        ),
        switch(
            "Bandits",
            p.at_bandits,
            Field::AtBandits,
            "Attackers first, then your locked target, then the nearest.",
        ),
        switch(
            "Radar warnings",
            p.at_warnings,
            Field::AtWarnings,
            "A short look towards a radar that tracks you.",
        ),
        heading("Only with auto look set to Always"),
        switch(
            "Turns",
            p.at_turns,
            Field::AtTurns,
            "Up and into a hard turn.",
        ),
        switch(
            "Runway",
            p.at_runway,
            Field::AtRunway,
            "The touchdown point, with the gear down.",
        ),
        switch(
            "Instruments",
            p.at_instruments,
            Field::AtInstruments,
            "A short look down now and then.",
        ),
    ]
}

/// Names of the two pictures of a place.
const PACK_TAGS: [&str; 2] = ["Without", "With the pack"];

fn packs(d: &MenuData<'_>) -> Vec<Row> {
    let mut rows: Vec<Row> = packs::OFFERS
        .iter()
        .enumerate()
        .map(|(i, offer)| Row {
            item: UiItem::Cover {
                pair: offer.views[0].pair(),
                tags: PACK_TAGS.map(str::to_owned),
                label: offer.title.to_owned(),
                detail: pack_status(d, offer),
            },
            act: Act::Open(Page::Pack(i)),
            help: "Packs add detail to a map on Medium and High quality. Missions and online games stay the same.".to_owned(),
        })
        .collect();
    rows.extend([
        link(
            "Install by hand",
            Page::PacksByHand,
            "For a file that you have already.",
        ),
        choice(
            "Mention packs in the menu",
            on_off(d.settings.pack_hint),
            Act::Set(Field::PackHint),
            "One line in the main menu and above the missions.",
        ),
    ]);
    rows
}

fn packs_by_hand(d: &MenuData<'_>) -> Vec<Row> {
    vec![
        text(format!(
            "Download a file from the download page, then drop it on this window, or put it in {}.",
            d.packs_dir.display()
        )),
        action(
            "Open the download page",
            Act::Do(Command::OpenDownloadPage),
            "Opens your browser.",
        ),
        action(
            "Open the packs folder",
            Act::Do(Command::OpenPacksFolder),
            "Opens your file manager.",
        ),
        action(
            "Look again",
            Act::Do(Command::FindPacks),
            "Reads the folder for packs again.",
        ),
    ]
}

/// The usable pack of a map, if it is installed.
fn usable_pack<'a>(d: &'a MenuData<'_>, map: &str) -> Option<&'a Pack> {
    d.packs
        .iter()
        .find_map(|i| i.pack.as_deref().ok().filter(|p| p.info().map == map))
}

/// Where a pack stands, in a few words.
fn pack_status(d: &MenuData<'_>, offer: &Offer) -> String {
    let percent = |done: u64, total: u64| done * 100 / total.max(1);
    match d.installs.stage(offer.map) {
        Stage::Downloading { waiting: true, .. } => "Waiting for the connection".to_owned(),
        Stage::Downloading {
            done_bytes,
            total_bytes,
            ..
        } => format!("Downloading, {}%", percent(done_bytes, total_bytes)),
        Stage::Checking(share) => format!("Checking, {:.0}%", share * 100.0),
        _ if usable_pack(d, offer.map).is_some() => {
            if d.settings.packs_off.iter().any(|m| m == offer.map) {
                "Installed, switched off".to_owned()
            } else {
                "Installed".to_owned()
            }
        }
        Stage::Failed(_) => "Download failed".to_owned(),
        Stage::Unfinished {
            done_bytes,
            total_bytes,
        } => format!("Paused at {}%", percent(done_bytes, total_bytes)),
        Stage::Idle => format!("Free, {}", packs::size_label(offer.size_bytes)),
    }
}

/// One pack: what it changes, to look at, and what can be done with it.
fn pack(menu: &Menu, d: &MenuData<'_>, offer: &Offer) -> Vec<Row> {
    let at = menu.pack_view % offer.views.len();
    let view = &offer.views[at];
    let mut rows = vec![Row {
        item: UiItem::Compare {
            pair: view.pair(),
            tags: PACK_TAGS.map(str::to_owned),
            label: "Move the edge".to_owned(),
            permille: menu.compare,
        },
        act: Act::Compare,
        help: "Drag it, or use left and right. Both pictures are from the game on High.".to_owned(),
    }];
    if offer.views.len() > 1 {
        rows.push(choice(
            "Place",
            view.title,
            Act::PackView(offer.views.len()),
            "Shows another place on the map.",
        ));
    }
    pack_rows(d, offer, &mut rows);
    rows.push(text(offer.about));
    if let Some(p) = usable_pack(d, offer.map) {
        rows.extend(p.info().credits.iter().map(text));
    }
    rows
}

fn progress(label: &str, value: String, permille: u64) -> Row {
    Row {
        item: UiItem::Progress {
            label: label.to_owned(),
            value,
            permille: permille.min(1000) as u16,
        },
        act: Act::None,
        help: String::new(),
    }
}

/// Where the pack of one map stands, and what can be done.
fn pack_rows(d: &MenuData<'_>, offer: &Offer, rows: &mut Vec<Row>) {
    let map = offer.map;
    let size = packs::size_label(offer.size_bytes);
    let share = |done: u64, total: u64| {
        if total == 0 {
            return "Connecting".to_owned();
        }
        let percent = done * 100 / total;
        let (done, total) = (packs::size_label(done), packs::size_label(total));
        format!("{percent}%, {done} of {total}")
    };
    let download = |label: &str| {
        primary(
            label,
            Act::Do(Command::Download(map)),
            "Goes on in the background. You can fly meanwhile.",
        )
    };
    let stage = d.installs.stage(map);
    match &stage {
        Stage::Downloading {
            done_bytes,
            total_bytes,
            waiting,
        } => {
            let now = share(*done_bytes, *total_bytes);
            if *waiting {
                rows.push(warning("Waiting for the connection", now));
            } else {
                let part = done_bytes * 1000 / (*total_bytes).max(1);
                rows.push(progress("Downloading", now, part));
            }
            rows.push(action(
                "Cancel download",
                Act::Do(Command::CancelDownload(map)),
                "What has arrived is kept.",
            ));
            return;
        }
        Stage::Checking(share) => {
            rows.push(progress(
                "Checking",
                format!("{:.0}%", share * 100.0),
                (share * 1000.0) as u64,
            ));
            return;
        }
        _ => {}
    }
    if let Stage::Failed(why) = &stage {
        rows.push(warning("Download", "Failed"));
        rows.push(text(why.clone()));
    }
    if let Some(p) = usable_pack(d, map) {
        let off = d.settings.packs_off.iter().any(|m| m == map);
        let size = packs::size_label(p.size_bytes());
        rows.push(fact(
            "Installed",
            format!("Edition {}, {size}", p.info().edition),
        ));
        rows.push(choice(
            "In use",
            on_off(!off),
            Act::Set(Field::Pack(map)),
            "Takes effect with the next flight.",
        ));
        return;
    }
    if let Some(e) = d
        .packs
        .iter()
        .find(|i| i.is_for(map))
        .and_then(|i| i.pack.as_ref().err())
    {
        rows.push(warning("Installed", "Cannot be used"));
        rows.push(text(e));
    }
    if let Stage::Unfinished {
        done_bytes,
        total_bytes,
    } = stage
    {
        let part = done_bytes * 1000 / total_bytes.max(1);
        rows.push(progress(
            "Downloaded so far",
            share(done_bytes, total_bytes),
            part,
        ));
        rows.push(download("Go on with the download"));
        rows.push(action(
            "Delete what has arrived",
            Act::Do(Command::DiscardDownload(map)),
            "Frees the space. A new download starts from the beginning.",
        ));
    } else {
        rows.push(download(&format!("Download, {size}")));
    }
}

/// Updates page: check version, download delta, or open the release page for
/// managed packages (AppImage, Flatpak, deb).
fn updates(d: &MenuData<'_>) -> Vec<Row> {
    use sortie_update::InstallKind;

    let mut rows = vec![
        fact("Installed version", d.updater.current_version()),
        choice(
            "Check at startup",
            on_off(d.settings.check_updates),
            Act::Set(Field::CheckUpdates),
            "Asks once when Sortie starts. Never during a flight, no personal data sent.",
        ),
    ];

    match d.updater.state() {
        UpdateState::Idle => {
            rows.push(action(
                "Check for updates",
                Act::Do(Command::CheckUpdate),
                "Checks GitHub Releases for a newer version.",
            ));
        }
        UpdateState::Checking => {
            rows.push(fact("Status", "Checking for updates..."));
        }
        UpdateState::UpToDate => {
            rows.push(fact("Status", "Sortie is up to date."));
            rows.push(action(
                "Check again",
                Act::Do(Command::CheckUpdate),
                "Checks GitHub Releases again.",
            ));
        }
        UpdateState::Available {
            version,
            download_bytes,
            changed_files,
            full_bytes,
        } => {
            rows.push(heading(&format!("Sortie {version} is available")));
            match d.updater.kind() {
                InstallKind::SelfUpdating(_) => {
                    rows.push(fact(
                        "Download size",
                        format!(
                            "{} ({changed_files} changed files; full release is {})",
                            packs::size_label(download_bytes),
                            packs::size_label(full_bytes),
                        ),
                    ));
                    rows.push(primary(
                        &format!(
                            "Download update, {}",
                            packs::size_label(download_bytes)
                        ),
                        Act::Do(Command::DownloadUpdate),
                        "Fetches only changed files into a staging folder. Settings and packs are untouched.",
                    ));
                }
                InstallKind::External(kind) => {
                    rows.push(text(format!(
                        "This copy runs from {kind}, which cannot be patched file by file. Download Sortie {version} from the release page."
                    )));
                    rows.push(primary(
                        "Open the release page",
                        Act::Do(Command::OpenReleasePage),
                        "Opens your browser.",
                    ));
                }
            }
        }
        UpdateState::Downloading {
            version,
            done_bytes,
            total_bytes,
            files_done,
            files_total,
            waiting,
        } => {
            rows.push(heading(&format!("Downloading Sortie {version}")));
            let now = match done_bytes.saturating_mul(100).checked_div(total_bytes) {
                None => "Connecting".to_owned(),
                Some(pct) => format!(
                    "{pct}%, {} of {} ({files_done}/{files_total} files)",
                    packs::size_label(done_bytes),
                    packs::size_label(total_bytes),
                ),
            };
            if waiting {
                rows.push(warning("Waiting for connection", now));
            } else {
                rows.push(fact("Progress", now));
            }
            rows.push(action(
                "Cancel download",
                Act::Do(Command::CancelUpdate),
                "Stops the download. What has arrived is kept for later.",
            ));
        }
        UpdateState::ReadyToApply { version } => {
            rows.push(heading(&format!("Sortie {version} is ready")));
            rows.push(text(
                "Every file has been checked. Sortie will close, swap the files safely, and start the new version. If anything goes wrong, the old version is restored automatically.",
            ));
            rows.push(primary(
                "Restart and apply update",
                Act::Do(Command::ApplyUpdate),
                "Closes Sortie, applies the update, and relaunches.",
            ));
        }
        UpdateState::Failed(why) => {
            rows.push(warning("Update", "Failed"));
            rows.push(text(why));
            rows.push(action(
                "Check again",
                Act::Do(Command::CheckUpdate),
                "Try checking for updates again.",
            ));
            rows.push(action(
                "Open the release page",
                Act::Do(Command::OpenReleasePage),
                "Opens GitHub Releases in your browser.",
            ));
        }
    }

    rows
}

/// The people whose work ships in the game. Details and links are in
/// `assets/CREDITS.md`.
fn credits() -> Vec<Row> {
    vec![
        text(
            "Sortie is free software under the MIT and Apache 2.0 licences. Links and licence texts are in assets/CREDITS.md.",
        ),
        heading("Models"),
        fact("F-16C airframe", "mgg8, CC0"),
        fact("F-16C cockpit", "Sortie contributors"),
        heading("Map data"),
        fact("Sierra Range", "U.S. Geological Survey, public domain"),
        fact("Sierra, roads", "U.S. Census Bureau, public domain"),
        fact("Nordland, heights, roads", "Kartverket, CC BY 4.0"),
        fact("Nordland, colours", "EOX and Copernicus, CC BY 4.0"),
        fact("Nordland, land cover", "ESA WorldCover, CC BY 4.0"),
        fact("Ground close up", "Poly Haven, CC0"),
        text(
            "Nordland: heights, roads and streams (c) Kartverket. Colours: EOxCloudless https://cloudless.eox.at by EOX IT Services GmbH (Contains modified Copernicus Sentinel data 2016). Land cover (c) ESA WorldCover project 2021 / Contains modified Copernicus Sentinel data (2021) processed by ESA WorldCover consortium. All changed.",
        ),
        heading("Lettering"),
        fact("B612", "The B612 Project Authors, OFL 1.1"),
    ]
}

fn pause(d: &MenuData<'_>) -> Vec<Row> {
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

fn objectives(d: &MenuData<'_>) -> Vec<Row> {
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

fn debrief(d: &MenuData<'_>) -> Vec<Row> {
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
    if let (true, Some(c)) = (f.campaign, d.campaign) {
        rows.push(jets_left(c, d));
        rows.push(primary(
            "Go on with the campaign",
            Act::Do(Command::ToCampaign),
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
