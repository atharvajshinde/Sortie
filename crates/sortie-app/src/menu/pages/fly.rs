//! The pages before a flight: the front page, quick flights and what to fly.

use sortie_render::QualityTier;
use sortie_render::ui_overlay::UiItem;
use sortie_script::{MissionKind, desc::MissionDesc};

use super::super::{Act, Command, Menu, MenuData, Page, Row, TextField};
use super::{
    choice, fact, heading, link, link_with, primary, row, sentence_case, sky_label, standing, text,
};
use crate::installs::Stage;
use crate::online::OnlineSettings;
use crate::packs;
use crate::settings::LastFlight;
use crate::start_place::StartPlace;
use crate::updater::UpdateState;

pub(super) fn main(menu: &Menu, d: &MenuData<'_>) -> Vec<Row> {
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
    let barred = matches!(&d.settings.last_flight, Some(LastFlight::Mission(id))
        if d.missions.iter().any(|m| m.desc.id == *id && is_barred(&m.desc, d)));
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
    if d.training.is_some() {
        rows.push(link_with(
            "Training",
            standing(d).to_owned(),
            Page::Training,
            "Lessons for your jet. At first the helper works the switches, at the end you work them all.",
        ));
    }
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
pub(super) fn pack_hint(menu: &Menu, d: &MenuData<'_>) -> Option<Row> {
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

/// Whether the chosen jet may not fly this mission.
pub(super) fn is_barred(desc: &MissionDesc, d: &MenuData<'_>) -> bool {
    !desc.is_open_to(d.spec, d.training)
}

/// What stands in the place of the start of the campaign or a mission while the
/// chosen jet flies neither.
pub(super) fn flies_alone(d: &MenuData<'_>) -> Option<Row> {
    d.spec.flies_alone().then(|| {
        text(format!(
            "The {} is for free flight only. Choose another jet in the Hangar for this.",
            d.spec.name
        ))
    })
}

pub(super) fn fly(menu: &Menu, d: &MenuData<'_>) -> Vec<Row> {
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
pub(super) fn entry(menu: &Menu, label: &str, value: &str, e: TextField, help: &str) -> Row {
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

pub(super) fn jet_choice(d: &MenuData<'_>, help: &str) -> Row {
    let name = d.spec.name.split(" (").next().unwrap_or(&d.spec.name);
    choice("Jet", name.to_owned(), Act::Aircraft, help)
}

pub(super) fn livery_choice(d: &MenuData<'_>, help: &str) -> Row {
    let now = d.settings.livery(&d.spec.id);
    let all = d.liveries;
    let worn = all.find(now).or_else(|| all.iter().next());
    let name = worn.map_or("Standard", |l| &l.name);
    choice("Livery", name, Act::Livery, help)
}

pub(super) fn loadout_choice(d: &MenuData<'_>, help: &str) -> Row {
    choice(
        "Loadout",
        sentence_case(&d.settings.loadout),
        Act::Loadout,
        help,
    )
}

pub(super) fn free_flight(menu: &Menu, d: &MenuData<'_>) -> Vec<Row> {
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
