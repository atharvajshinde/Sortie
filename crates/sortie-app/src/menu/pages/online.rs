//! The pages of online play: joining, hosting, scores and chat.

use sortie_net::fleet::JET_NAMES;
use sortie_net::protocol::{MAX_PLAYERS, Mode, RosterEntry, Side, Start};
use sortie_render::ui_overlay::UiItem;

use super::super::{Act, Command, HostField, Menu, MenuData, Page, Row, TextField};
use super::{
    action, choice, entry, fact, heading, jet_choice, link, livery_choice, loadout_choice, primary,
    row, text,
};
use crate::online::{OnlineSettings, cannot_join, team_scores};
use crate::updater::UpdateState;

pub(super) fn online(menu: &Menu, d: &MenuData<'_>) -> Vec<Row> {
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
    if d.spec.flies_alone() {
        rows.push(text(format!(
            "The {} is not for online games. Choose another jet above.",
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

pub(super) fn sky_label(sky: &str) -> &str {
    let known = OnlineSettings::SKIES.iter().find(|k| k.0 == sky);
    known.map_or(sky, |k| k.1)
}

pub(super) fn online_host(d: &MenuData<'_>) -> Vec<Row> {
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
pub(super) fn rules(d: &MenuData<'_>) -> String {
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
pub(in crate::menu) const YOU: &str = " (you)";

pub(super) fn scores(d: &MenuData<'_>) -> Vec<Row> {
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

pub(super) fn chat(menu: &Menu) -> Vec<Row> {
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
