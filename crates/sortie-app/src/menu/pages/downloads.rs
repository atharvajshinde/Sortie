//! Terrain packs, updates and credits.

use sortie_render::ui_overlay::UiItem;
use sortie_terrain::pack::Pack;

use super::super::{Act, Command, Field, Menu, MenuData, Page, Row};
use super::{action, choice, fact, heading, link, on_off, primary, text, warning};
use crate::installs::Stage;
use crate::packs::{self, Offer};
use crate::updater::UpdateState;

/// Names of the two pictures of a place.
const PACK_TAGS: [&str; 2] = ["Without", "With the pack"];

pub(super) fn packs(d: &MenuData<'_>) -> Vec<Row> {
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

pub(super) fn packs_by_hand(d: &MenuData<'_>) -> Vec<Row> {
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
pub(super) fn pack_status(d: &MenuData<'_>, offer: &Offer) -> String {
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
pub(super) fn pack(menu: &Menu, d: &MenuData<'_>, offer: &Offer) -> Vec<Row> {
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

pub(super) fn progress(label: &str, value: String, permille: u64) -> Row {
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
pub(super) fn updates(d: &MenuData<'_>) -> Vec<Row> {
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
pub(super) fn credits() -> Vec<Row> {
    vec![
        text(
            "Sortie is free software under the MIT and Apache 2.0 licences. Links and licence texts are in assets/CREDITS.md.",
        ),
        heading("Models"),
        fact("F-16C airframe", "mgg8, CC0"),
        fact("F-16C cockpit", "Sortie contributors"),
        fact("Pilot's helmet", "Chenzoss, CC BY 4.0, changed"),
        fact("Ejection seat", "LM3D, CC BY 4.0, changed"),
        heading("Map data"),
        fact("Sierra Range", "U.S. Geological Survey, public domain"),
        fact("Sierra, roads", "U.S. Census Bureau, public domain"),
        fact("Nordland, heights, roads", "Kartverket, CC BY 4.0"),
        fact("Nordland, colours", "EOX and Copernicus, CC BY 4.0"),
        fact("Nordland, land cover", "ESA WorldCover, CC BY 4.0"),
        fact("Himalayas, heights", "Copernicus DEM, free licence"),
        fact("Himalayas, colours", "EOX and Copernicus, CC BY 4.0"),
        fact("Himalayas, land cover", "ESA WorldCover, CC BY 4.0"),
        fact("Ground close up", "Poly Haven, CC0"),
        text(
            "Nordland: heights, roads and streams (c) Kartverket. Colours: EOxCloudless https://cloudless.eox.at by EOX IT Services GmbH (Contains modified Copernicus Sentinel data 2016). Land cover (c) ESA WorldCover project 2021 / Contains modified Copernicus Sentinel data (2021) processed by ESA WorldCover consortium. All changed.",
        ),
        text(
            "Himalayas: produced using Copernicus WorldDEM-30 (c) DLR e.V. 2010-2014 and (c) Airbus Defence and Space GmbH 2014-2018 provided under COPERNICUS by the European Union and ESA; all rights reserved. The organisations in charge of the Copernicus programme by law or by delegation do not incur any liability for any use of the Copernicus WorldDEM-30. Colours and land cover as for Nordland. All changed. The buildings of the airfield are the game's own.",
        ),
        heading("Lettering"),
        fact("B612", "The B612 Project Authors, OFL 1.1"),
    ]
}
