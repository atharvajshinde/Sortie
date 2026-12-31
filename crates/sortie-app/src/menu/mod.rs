//! The menus: a stack of pages with a cursor on each.
//!
//! A page is built fresh from the game's state whenever it is needed
//! ([`pages::build`]), as rows that carry both what to draw and what they do.
//! Keyboard, gamepad and mouse all end up here as the same few steps.

mod capture;
mod pages;

use std::net::SocketAddr;
use std::path::Path;

use sdl2::keyboard::Keycode;
use sortie_assets::Liveries;
use sortie_audio::{AudioEngine, MusicPlayer};
use sortie_core::sky_effects::{SkyEffect, SkyEffects};
use sortie_core::sky_state::Weather;
use sortie_input::{InputConfig, InputSnapshot};
use sortie_render::QualityTier;
use sortie_render::ui_overlay::{Place, UiItem, UiPage};
use sortie_script::{CampaignDesc, Programme, TrainingDesc, desc::MissionEntry};
use sortie_sim::aircraft::AircraftSpec;
use sortie_sim::stores::StoresSpec;
use sortie_sim::systems::{Failures, Handling};
use sortie_sim::wind::WindLevel;

use crate::campaign::Progress;
use crate::films::SavedFilm;
use crate::hangar::{Hangar, Part};
use crate::installs::Installs;
use crate::logbook::{Entry, Logbook};
use crate::maps::MapInfo;
use crate::marks::Flown;
use crate::online::{MAX_ADDRESS, MAX_NAME, OnlineSettings, OnlineView};
use crate::packs::Installed;
use crate::settings::Settings;
use crate::start_place::StartPlace;
use crate::training::Record;
use crate::updater::Updater;

pub use capture::BindTarget;
use capture::Capture;

/// Every page of the menus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Main,
    Fly,
    FreeFlight,
    /// The lessons of the chosen jet.
    Training,
    /// One of them, by its number.
    Lesson(usize),
    /// The missions in a row.
    Campaign,
    /// Briefing for its next flight.
    CampaignBriefing,
    /// Asks before starting it again.
    CampaignReset,
    /// Servers to join, and the way to host one.
    Online,
    OnlineHost,
    /// Waiting for a server.
    Joining,
    /// Score board of the online game.
    Scores,
    /// Writing to the other players.
    Chat,
    /// Briefing for a mission, by index.
    Briefing(usize),
    Hangar,
    HangarOverview,
    HangarLoadout,
    HangarParts,
    Logbook,
    /// One logged flight, by index.
    LogEntry(usize),
    /// Hours, landings and standing in a jet, by its place in the training.
    Career(usize),
    /// Saved flight films on disk.
    Films,
    /// One saved film, by index.
    FilmEntry(usize),
    Settings,
    Graphics,
    SkyEffects,
    Sound,
    Music,
    Controls,
    ControlsFlight,
    ControlsWeapons,
    ControlsViews,
    ControlsOther,
    Calibration,
    /// Response of one axis, by index into `AxisAction::ALL`.
    CalibrationAxis(usize),
    Interface,
    Pilot,
    PilotLook,
    Credits,
    /// Free downloads that add to a map.
    Packs,
    /// One of [`crate::packs::OFFERS`].
    Pack(usize),
    PacksByHand,
    /// Checking for, downloading and applying a newer version of Sortie.
    Updates,
    Quit,
    Loading,
    Pause,
    Objectives,
    Debrief,
    DebriefDetails,
}

/// What the game must do after a menu step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    StartMission(usize),
    /// A lesson of the chosen jet, by its number.
    FlyLesson(usize),
    /// Leave the flight for the training page, or for a lesson on it.
    ToTraining(Option<usize>),
    /// The next flight of the campaign.
    FlyCampaign,
    /// The campaign from its beginning.
    NewCampaign,
    /// Leave the flight for the campaign page.
    ToCampaign,
    /// Free flight over a map (index).
    StartFree {
        map: usize,
        start: StartPlace,
    },
    FlyAgain,
    /// Start a server here and join it.
    HostGame,
    /// Join the server at this address, which plays on this map.
    Join {
        address: SocketAddr,
        theatre: String,
    },
    /// Join the server at the typed address.
    JoinAddress,
    /// Send a line of chat.
    Say(String),
    /// The film of this flight.
    Watch,
    /// Save the current flight's film to disk.
    SaveFilm,
    /// Watch a saved film from disk, by index.
    WatchSavedFilm(usize),
    /// Delete a saved film from disk, by index.
    DeleteFilm(usize),
    /// Look for packs in their folders again.
    FindPacks,
    /// Download and install the pack of a map.
    Download(&'static str),
    CancelDownload(&'static str),
    DiscardDownload(&'static str),
    OpenPacksFolder,
    OpenDownloadPage,
    /// Open the GitHub releases page in the browser.
    OpenReleasePage,
    /// Check for a newer version of Sortie.
    CheckUpdate,
    /// Download changed files for the available update.
    DownloadUpdate,
    CancelUpdate,
    /// Write the swap journal, start the swap helper, and quit Sortie.
    ApplyUpdate,
    Resume,
    Restart,
    LeaveFlight,
    Quit,
}

/// What a row does.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Act {
    None,
    Open(Page),
    Back,
    Do(Command),
    /// Let nobody help in the cockpit from now on.
    FullCockpit,
    /// Change the map shown on the Fly pages.
    Map,
    /// Change the jet.
    Aircraft,
    Livery,
    /// Change what hangs on the jet.
    Loadout,
    Set(Field),
    /// Type text into this row.
    Type(TextField),
    Host(HostField),
    /// Change the time of day of free flight.
    FreeSky,
    /// Change the clouds of free flight.
    FreeWeather,
    Bind(BindTarget),
    Calibrate(usize, Calibrate),
    DefaultControls,
    Part(Part),
    ResetJet,
    /// Move the edge between the two pictures of a pack.
    Compare,
    /// Show another of this many places of a pack.
    PackView(usize),
    Music(MusicRow),
}

/// Text the player can type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextField {
    Name,
    Address,
    Chat,
}

/// Rules of a game to host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostField {
    Map,
    Sky,
    Weather,
    Mode,
    Start,
    Bots,
    Score,
}

/// Longest chat line, letters.
const MAX_CHAT: usize = 100;

/// Adjustable entries of [`Settings`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Quality,
    Resolution,
    MotionBlur,
    Cinema,
    AirEffects,
    CanopyGlass,
    HudGlass,
    SkyEffect(SkyEffect),
    Fullscreen,
    Vsync,
    /// Mention packs in the menu.
    PackHint,
    /// Check for updates once at startup.
    CheckUpdates,
    /// The pack of this map.
    Pack(&'static str),
    FpsLimit,
    ShowFps,
    Master,
    Engine,
    Weapons,
    Warnings,
    PilotSounds,
    RadioCalls,
    RadioVolume,
    Units,
    HudBrightness,
    GunSight,
    HudStyle,
    RequireMissileLock,
    NightCards,
    FlightHints,
    MissionFilm,
    TaxiLine,
    CockpitSystems,
    RandomFailures,
    CameraShake,
    AutoLook,
    LookStrength,
    TurnSpeed,
    WidestLook,
    LookReturn,
    AtMissiles,
    AtBandits,
    AtWarnings,
    AtTurns,
    AtRunway,
    AtInstruments,
    HeadMovement,
    HorizonTilt,
    MouseSteering,
    MouseSteer,
    MouseSteerInverted,
    MouseSelfCentre,
    Wind,
    MouseLook,
    MouseLookInverted,
    GVision,
    LastSeconds,
    ShowBody,
    DefaultPilot,
    DefaultGraphics,
    DefaultSkyEffects,
    DefaultSound,
    DefaultInterface,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Calibrate {
    Deadzone,
    Curve,
    Invert,
    Default,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MusicRow {
    PlayPause,
    Next,
    Previous,
    Volume,
    Speed,
    Shuffle,
    Repeat,
    PlayAtLaunch,
    Rescan,
    Track(usize),
}

/// One row of a page.
struct Row {
    item: UiItem,
    act: Act,
    help: String,
}

/// The flight behind the menus, if there is one.
#[derive(Debug, Clone, PartialEq)]
pub struct FlightInfo {
    pub title: String,
    /// Current objective and its hint; empty in free flight.
    pub objective: String,
    pub hint: String,
    /// The flight so far, as the logbook will record it.
    pub record: Entry,
    /// It counts for the campaign.
    pub campaign: bool,
    /// It is this lesson of the jet's training.
    pub lesson: Option<usize>,
    /// What its marks rest on.
    pub flown: Flown,
    /// There is a film of it to watch.
    pub film: bool,
    /// This flight's film has already been saved to disk.
    pub film_saved: bool,
}

/// Everything the pages read and change.
pub struct MenuData<'a> {
    pub settings: &'a mut Settings,
    pub config: &'a mut InputConfig,
    pub music: &'a mut MusicPlayer,
    pub audio: &'a mut AudioEngine,
    pub hangar: &'a mut Hangar,
    pub missions: &'a [MissionEntry],
    pub maps: &'a [MapInfo],
    pub packs: &'a [Installed],
    /// Where the player's packs belong.
    pub packs_dir: &'a Path,
    pub installs: &'a Installs,
    pub updater: &'a Updater,
    pub logbook: &'a Logbook,
    pub films: &'a [SavedFilm],
    pub film_message: Option<&'a str>,
    pub campaign: Option<&'a CampaignDesc>,
    pub progress: &'a Progress,
    /// Training in the chosen jet, and what has been passed.
    pub training: Option<&'a Programme>,
    /// The training of every jet.
    pub all_training: &'a TrainingDesc,
    pub record: &'a Record,
    pub spec: &'a AircraftSpec,
    pub stores: &'a StoresSpec,
    /// Liveries of the jet.
    pub liveries: &'a Liveries,
    pub devices: &'a [String],
    pub snap: &'a InputSnapshot,
    pub tier: QualityTier,
    pub flight: Option<FlightInfo>,
    pub online: OnlineView,
    /// Write changed controls and music settings to disk.
    pub persist: bool,
}

#[derive(Debug, Clone, Copy)]
struct Level {
    page: Page,
    focus: usize,
}

/// The open pages, outermost first. Empty while flying.
#[derive(Debug)]
pub struct Menu {
    stack: Vec<Level>,
    /// Where the cursor was on pages that have been closed.
    remembered: Vec<Level>,
    /// Map chosen on the Fly pages.
    map: usize,
    capture: Capture,
    /// Where letters go, while the player types.
    typing: Option<TextField>,
    /// The chat line being written.
    chat: String,
    /// Share of a pack's pictures that shows the map without it, permille.
    compare: u16,
    /// Which place of a pack is shown.
    pack_view: usize,
}

impl Default for Menu {
    fn default() -> Self {
        Self {
            stack: Vec::new(),
            remembered: Vec::new(),
            map: 0,
            capture: Capture::default(),
            typing: None,
            chat: String::new(),
            compare: 500,
            pack_view: 0,
        }
    }
}

/// Step of the volume and similar sliders, percent.
const STEP: i16 = 5;

impl Menu {
    /// True while any page is showing.
    pub fn is_open(&self) -> bool {
        !self.stack.is_empty()
    }

    /// The page on top.
    pub fn page(&self) -> Option<Page> {
        self.stack.last().map(|l| l.page)
    }

    /// Whether `page` is open, on top or below.
    pub fn contains(&self, page: Page) -> bool {
        self.stack.iter().any(|l| l.page == page)
    }

    /// Closes every page: flying.
    pub fn close(&mut self) {
        while let Some(l) = self.stack.pop() {
            self.remember(l);
        }
        self.capture.cancel();
        self.typing = None;
    }

    /// Shows `page` with nothing above it.
    pub fn show(&mut self, page: Page) {
        self.close();
        self.open(page);
    }

    /// Opens `page` on top of the current one.
    pub fn open(&mut self, page: Page) {
        let focus = self
            .remembered
            .iter()
            .find(|l| l.page == page)
            .map_or(0, |l| l.focus);
        self.stack.push(Level { page, focus });
        self.typing = None;
        if page == Page::Chat {
            self.chat.clear();
            self.typing = Some(TextField::Chat);
        }
    }

    /// Opens the page called `path`, such as `settings/graphics`, with its
    /// parents above it. Returns false if there is no such page.
    pub fn open_path(&mut self, path: &str) -> bool {
        let Some(pages) = pages::by_path(path) else {
            return false;
        };
        self.close();
        for p in pages {
            self.open(p);
        }
        true
    }

    /// Selects the map with this id on the Fly pages.
    pub fn select_map(&mut self, maps: &[MapInfo], id: &str) {
        if let Some(i) = maps.iter().position(|m| m.id == id) {
            self.map = i;
        }
    }

    /// True while waiting for an input to bind, when keys are not commands.
    pub fn is_capturing(&self) -> bool {
        self.capture.is_active()
    }

    /// The chat line being written.
    pub fn chat_line(&self) -> &str {
        &self.chat
    }

    /// True while letters go into a row, when keys are not commands.
    pub fn is_typing(&self) -> bool {
        self.typing.is_some()
    }

    /// Takes typed or pasted text.
    pub fn text(&mut self, text: &str, d: &mut MenuData<'_>) {
        let (target, longest) = match self.typing {
            None => return,
            Some(TextField::Name) => (&mut d.settings.online.name, MAX_NAME),
            Some(TextField::Address) => (&mut d.settings.online.address, MAX_ADDRESS),
            Some(TextField::Chat) => (&mut self.chat, MAX_CHAT),
        };
        // The game's lettering has no other signs.
        for c in text.chars().filter(|c| (' '..='~').contains(c)) {
            if target.len() < longest {
                target.push(c);
            }
        }
    }

    /// A key while typing. Returns false if the key means what it always does.
    fn typing_key(&mut self, key: Keycode, d: &mut MenuData<'_>) -> bool {
        let Some(field) = self.typing else {
            return false;
        };
        match key {
            Keycode::Backspace => {
                match field {
                    TextField::Name => d.settings.online.name.pop(),
                    TextField::Address => d.settings.online.address.pop(),
                    TextField::Chat => self.chat.pop(),
                };
            }
            // The chat page sends or closes.
            Keycode::Return | Keycode::KpEnter | Keycode::Escape if field == TextField::Chat => {
                return false;
            }
            Keycode::Return | Keycode::KpEnter | Keycode::Escape => self.typing = None,
            Keycode::Up | Keycode::Down if field != TextField::Chat => {
                self.typing = None;
                return false;
            }
            _ => {}
        }
        true
    }

    fn remember(&mut self, l: Level) {
        match self.remembered.iter_mut().find(|r| r.page == l.page) {
            Some(r) => r.focus = l.focus,
            None => self.remembered.push(l),
        }
    }

    /// Closes the top page. The outermost page of the main menu asks before
    /// quitting; the pause page goes back to flying.
    fn back(&mut self, d: &mut MenuData<'_>) -> Option<Command> {
        match self.page()? {
            Page::Main => {
                self.open(Page::Quit);
                None
            }
            Page::Loading => None,
            Page::Pause => Some(Command::Resume),
            Page::Joining => Some(Command::LeaveFlight),
            Page::Debrief => Some(Command::LeaveFlight),
            page => {
                if page == Page::Music && d.persist {
                    d.music.save_settings();
                }
                let level = self.stack.pop()?;
                self.remember(level);
                self.typing = None;
                // Opened from the air with F2 or F4: closing it flies on.
                self.stack.is_empty().then_some(Command::Resume)
            }
        }
    }

    /// The top page as it should be drawn.
    pub fn build(&self, d: &MenuData<'_>) -> Option<UiPage> {
        let level = *self.stack.last()?;
        let mut page = pages::build(self, level.page, d);
        let focus = clamp_focus(&page.rows, level.focus);
        let help_room = page
            .rows
            .iter()
            .any(|r| r.item.selectable() && !r.help.is_empty());
        let help = page
            .rows
            .get_mut(focus)
            .filter(|r| r.item.selectable())
            .map(|r| std::mem::take(&mut r.help))
            .unwrap_or_default();
        // Every page has a way back on its path line; the first page of the
        // stack says where that leads.
        let path: Vec<String> = if self.stack.len() > 1 {
            self.stack[..self.stack.len() - 1]
                .iter()
                .map(|l| pages::name(l.page, d))
                .collect()
        } else {
            Vec::new()
        };
        let path = match (level.page, path.len()) {
            (Page::Main | Page::Pause | Page::Joining | Page::Loading | Page::Debrief, _) => {
                Vec::new()
            }
            (_, 0) => vec!["Back to flight".to_owned()],
            _ => path,
        };
        let keys = self.keys(&page.rows, focus, level.page);
        Some(UiPage {
            scroll: None,
            path,
            title: page.title,
            tag: page.tag,
            items: page.rows.into_iter().map(|r| r.item).collect(),
            focus,
            help,
            help_room,
            keys,
            place: page.place,
            // Whoever writes still has to see the sky.
            dim: d.flight.is_some() && level.page != Page::Chat,
        })
    }

    /// The score board on its own, for while a key is held in flight.
    pub fn score_board(&self, d: &MenuData<'_>) -> UiPage {
        let page = pages::build(self, Page::Scores, d);
        // A long board shows the part with the player.
        let mine =
            |r: &Row| matches!(&r.item, UiItem::Fact { label, .. } if label.ends_with(pages::YOU));
        let focus = page.rows.iter().position(mine).unwrap_or(0);
        UiPage {
            focus,
            title: page.title,
            tag: page.tag,
            items: page.rows.into_iter().map(|r| r.item).collect(),
            place: page.place,
            ..UiPage::default()
        }
    }

    fn keys(&self, rows: &[Row], focus: usize, page: Page) -> Vec<(String, String)> {
        let pair = |k: &str, a: &str| (k.to_owned(), a.to_owned());
        if self.capture.is_active() {
            return vec![pair("Esc", "Cancel")];
        }
        match self.typing {
            Some(TextField::Chat) => return vec![pair("Enter", "Send"), pair("Esc", "Cancel")],
            Some(_) => return vec![pair("Enter", "Done")],
            None => {}
        }
        let mut keys = Vec::new();
        match rows.get(focus).map(|r| (&r.item, &r.act)) {
            Some((UiItem::Slider { .. } | UiItem::Choice { .. } | UiItem::Compare { .. }, _)) => {
                keys.push(pair("Left/Right", "Change"));
            }
            Some((UiItem::Binding { .. }, Act::Type(_))) => keys.push(pair("Enter", "Type")),
            Some((UiItem::Link { .. }, Act::Do(_))) => keys.push(pair("Enter", "Join")),
            Some((UiItem::Binding { .. }, _)) => {
                keys.push(pair("Enter", "Rebind"));
                keys.push(pair("Del", "Clear"));
            }
            Some((UiItem::Link { .. } | UiItem::Cover { .. }, _)) => {
                keys.push(pair("Enter", "Open"))
            }
            Some((UiItem::Action { .. }, _)) => keys.push(pair("Enter", "Choose")),
            _ => {}
        }
        if is_hangar(page) {
            keys.push(pair("A/D", "Turn"));
            keys.push(pair("W/S", "Tilt"));
            keys.push(pair("+/-", "Zoom"));
        }
        match page {
            Page::Main | Page::Loading => {}
            Page::Joining => keys.push(pair("Esc", "Cancel")),
            Page::Pause => keys.push(pair("Esc", "Resume")),
            Page::Debrief => keys.push(pair("Esc", "Main menu")),
            _ => keys.push(pair("Esc", "Back")),
        }
        keys
    }

    /// Puts the cursor on item `index` (mouse hover or pager).
    pub fn focus(&mut self, index: usize) {
        if !self.capture.is_active()
            && let Some(l) = self.stack.last_mut()
        {
            if l.focus != index && self.typing != Some(TextField::Chat) {
                self.typing = None;
            }
            l.focus = index;
        }
    }

    /// Handles one key press.
    pub fn key(&mut self, key: Keycode, d: &mut MenuData<'_>) -> Option<Command> {
        if self.capture.is_active() {
            if key == Keycode::Escape {
                self.capture.cancel();
            }
            return None;
        }
        if self.typing_key(key, d) {
            return None;
        }
        let level = *self.stack.last()?;
        let page = pages::build(self, level.page, d);
        let focus = clamp_focus(&page.rows, level.focus);
        self.focus(focus);
        match key {
            Keycode::Up => self.focus(step_focus(&page.rows, focus, -1)),
            Keycode::Down => self.focus(step_focus(&page.rows, focus, 1)),
            Keycode::Home => self.focus(clamp_focus(&page.rows, 0)),
            Keycode::End => self.focus(clamp_focus(&page.rows, usize::MAX)),
            Keycode::Escape => return self.back(d),
            Keycode::Return | Keycode::KpEnter | Keycode::Space => {
                let act = page.rows.get(focus).map(|r| r.act.clone())?;
                return self.activate(&act, d);
            }
            Keycode::Left | Keycode::Right => {
                let step = if key == Keycode::Right { 1 } else { -1 };
                if let Some(r) = page.rows.get(focus) {
                    self.adjust(&r.act.clone(), step, d);
                }
            }
            Keycode::Delete | Keycode::Backspace => {
                // The line about packs goes for good.
                if matches!(level.page, Page::Main | Page::Fly)
                    && page
                        .rows
                        .get(focus)
                        .is_some_and(|r| r.act == Act::Open(Page::Packs))
                {
                    d.settings.pack_hint = false;
                }
                if let Some(Act::Bind(t)) = page.rows.get(focus).map(|r| &r.act) {
                    t.clear(d.config);
                    save_config(d);
                }
            }
            _ if level.page == Page::Music => match key {
                Keycode::P => d.music.toggle(d.audio),
                Keycode::Period => d.music.next(d.audio),
                Keycode::Comma => d.music.previous(d.audio),
                _ => {}
            },
            _ if is_hangar(level.page) => {
                let turn = 15f32.to_radians();
                match key {
                    Keycode::A => d.hangar.turn(-turn, 0.0),
                    Keycode::D => d.hangar.turn(turn, 0.0),
                    Keycode::W => d.hangar.turn(0.0, turn),
                    Keycode::S => d.hangar.turn(0.0, -turn),
                    Keycode::Plus | Keycode::Equals | Keycode::KpPlus => d.hangar.zoom_by(1.2),
                    Keycode::Minus | Keycode::KpMinus => d.hangar.zoom_by(1.0 / 1.2),
                    _ => {}
                }
            }
            _ => {}
        }
        None
    }

    /// Sets the slider in row `index` to a position along its track.
    pub fn slide(&mut self, index: usize, fraction: f32, d: &mut MenuData<'_>) {
        if self.capture.is_active() {
            return;
        }
        let Some(level) = self.stack.last().copied() else {
            return;
        };
        self.focus(index);
        let page = pages::build(self, level.page, d);
        let Some(act) = page.rows.get(index).map(|r| r.act.clone()) else {
            return;
        };
        let percent = |lo: u8, hi: u8| {
            let v = f32::from(lo) + fraction.clamp(0.0, 1.0) * f32::from(hi - lo);
            ((v / f32::from(STEP as u8)).round() * f32::from(STEP as u8)) as u8
        };
        match act {
            Act::Compare => self.compare = (fraction * 1000.0).round() as u16,
            Act::Set(field) => {
                if let Some((value, lo)) = percent_field(d.settings, field) {
                    *value = percent(lo, 100);
                }
            }
            Act::Music(MusicRow::Volume) => d.music.settings.volume_percent = percent(0, 100),
            Act::Music(MusicRow::Speed) => {
                let (lo, hi) = sortie_audio::MusicSettings::SPEED_RANGE;
                d.music.settings.speed_percent = percent(lo, hi);
            }
            Act::Calibrate(axis, what) => {
                if let Some(c) = calibration(d.config, axis) {
                    match what {
                        Calibrate::Deadzone => {
                            c.deadzone = (fraction * MAX_DEADZONE * 100.0).round() / 100.0;
                        }
                        Calibrate::Curve => {
                            let v = CURVE.0 + fraction * (CURVE.1 - CURVE.0);
                            c.curve = (v * 10.0).round() / 10.0;
                        }
                        Calibrate::Invert | Calibrate::Default => {}
                    }
                }
                save_config(d);
            }
            _ => {}
        }
    }

    /// Takes the next input while waiting for one to bind.
    pub fn poll_capture(&mut self, d: &mut MenuData<'_>) {
        if self.capture.poll(d.config, d.snap) {
            save_config(d);
        }
    }

    fn activate(&mut self, act: &Act, d: &mut MenuData<'_>) -> Option<Command> {
        match act {
            Act::None => None,
            Act::Open(page) => {
                if *page == Page::Music {
                    if d.persist {
                        d.music.create_dir();
                    }
                    d.music.rescan();
                }
                self.open(*page);
                None
            }
            Act::Back => self.back(d),
            Act::Do(c) => Some(c.clone()),
            Act::FullCockpit => {
                d.settings.cockpit_systems = Handling::Full;
                None
            }
            Act::Type(e) => {
                self.typing = Some(*e);
                None
            }
            Act::Bind(t) => {
                self.capture.start(*t, d.snap);
                None
            }
            Act::DefaultControls => {
                *d.config = InputConfig::default_profile();
                save_config(d);
                None
            }
            Act::ResetJet => {
                d.hangar.reset();
                None
            }
            // Enter steps a value up and wraps, so a mouse or a pad with one
            // button can reach every setting.
            _ => {
                self.step(act, 1, true, d);
                None
            }
        }
    }

    fn adjust(&mut self, act: &Act, step: i16, d: &mut MenuData<'_>) {
        let one_shot = matches!(
            act,
            Act::Set(
                Field::DefaultGraphics
                    | Field::DefaultSkyEffects
                    | Field::DefaultSound
                    | Field::DefaultInterface
            ) | Act::Calibrate(_, Calibrate::Default)
                | Act::Music(
                    MusicRow::PlayPause
                        | MusicRow::Next
                        | MusicRow::Previous
                        | MusicRow::Rescan
                        | MusicRow::Track(_)
                )
        );
        if !one_shot {
            self.step(act, step, false, d);
        }
    }

    fn step(&mut self, act: &Act, step: i16, wrap: bool, d: &mut MenuData<'_>) {
        match act {
            Act::Map if !d.maps.is_empty() => {
                let n = d.maps.len() as i16;
                self.map = (self.map as i16 + step).rem_euclid(n) as usize;
            }
            Act::Aircraft => {
                let all = crate::jets::JETS;
                let now = &d.settings.aircraft;
                let i = all.iter().position(|j| j == now).unwrap_or(0) as i16;
                let next = (i + step).rem_euclid(all.len() as i16) as usize;
                d.settings.aircraft = all[next].to_owned();
            }
            Act::Livery => {
                let all: Vec<&str> = d.liveries.iter().map(|l| l.id.as_str()).collect();
                let now = d.settings.livery(&d.spec.id);
                let i = all.iter().position(|l| *l == now).unwrap_or(0) as i16;
                let next = (i + step).rem_euclid(all.len() as i16) as usize;
                d.settings
                    .liveries
                    .insert(d.spec.id.clone(), all[next].to_owned());
            }
            // The one entry of an unarmed jet must not replace the choice for
            // the others.
            Act::Loadout if !d.stores.unarmed => {
                let all = &d.stores.loadouts;
                let i = d.stores.find(&d.settings.loadout).unwrap_or(0) as i16;
                let next = (i + step).rem_euclid(all.len().max(1) as i16) as usize;
                if let Some(l) = all.get(next) {
                    d.settings.loadout.clone_from(&l.id);
                }
            }
            Act::Set(f) => step_field(d.settings, *f, step, wrap),
            Act::Host(f) => step_host(*f, step, d),
            Act::FreeSky => step_sky(&mut d.settings.free_sky, step),
            Act::FreeWeather => step_weather(&mut d.settings.free_weather, step),
            Act::Calibrate(axis, what) => {
                let default = sortie_input::AxisAction::ALL[*axis].default_calibration();
                if let Some(c) = calibration(d.config, *axis) {
                    let s = f32::from(step);
                    match what {
                        Calibrate::Deadzone => {
                            c.deadzone = (c.deadzone + 0.01 * s).clamp(0.0, MAX_DEADZONE);
                        }
                        Calibrate::Curve => {
                            c.curve = (c.curve + 0.1 * s).clamp(CURVE.0, CURVE.1);
                        }
                        Calibrate::Invert => c.invert = !c.invert,
                        Calibrate::Default => *c = default,
                    }
                }
                save_config(d);
            }
            // Enter jumps from end to end.
            Act::Compare if wrap => self.compare = if self.compare == 0 { 1000 } else { 0 },
            Act::Compare => {
                self.compare = self.compare.saturating_add_signed(step * 50).min(1000);
            }
            Act::PackView(count) => {
                let n = (*count).max(1);
                // Packs have different numbers of places.
                let now = (self.pack_view % n) as i16;
                self.pack_view = (now + step).rem_euclid(n as i16) as usize;
            }
            Act::Part(p) => d.hangar.toggle(*p),
            Act::Music(row) => step_music(*row, step, wrap, d),
            _ => {}
        }
    }
}

/// Index of the choice `step` places from `now`, going round.
fn next<T: PartialEq>(all: &[T], now: &T, step: i16) -> Option<usize> {
    let i = all.iter().position(|a| a == now).unwrap_or(0) as i16;
    (!all.is_empty()).then(|| (i + step).rem_euclid(all.len() as i16) as usize)
}

fn step_sky(sky: &mut String, step: i16) {
    let ids = OnlineSettings::SKIES.map(|s| s.0);
    if let Some(i) = next(&ids, &sky.as_str(), step) {
        *sky = ids[i].to_owned();
    }
}

fn step_weather(weather: &mut Weather, step: i16) {
    if let Some(i) = next(&Weather::ALL, weather, step) {
        *weather = Weather::ALL[i];
    }
}

fn step_host(field: HostField, step: i16, d: &mut MenuData<'_>) {
    use sortie_net::protocol::{Mode, Start};
    let s = &mut d.settings.online;
    match field {
        HostField::Map => {
            let ids: Vec<&String> = d.maps.iter().map(|m| &m.id).collect();
            if let Some(i) = next(&ids, &&s.map, step) {
                s.map = ids[i].clone();
            }
        }
        HostField::Sky => step_sky(&mut s.sky, step),
        HostField::Weather => step_weather(&mut s.weather, step),
        HostField::Mode => {
            if let Some(i) = next(&Mode::ALL, &s.mode, step) {
                s.mode = Mode::ALL[i];
            }
        }
        HostField::Start => {
            if let Some(i) = next(&Start::ALL, &s.start, step) {
                s.start = Start::ALL[i];
            }
        }
        HostField::Bots => {
            let n = i16::from(OnlineSettings::MAX_BOTS) + 1;
            s.bots = (i16::from(s.bots) + step).rem_euclid(n) as u8;
        }
        HostField::Score => {
            if let Some(i) = next(&OnlineSettings::SCORES, &s.score, step) {
                s.score = OnlineSettings::SCORES[i];
            }
        }
    }
}

/// Largest dead zone offered, as a fraction of the travel.
const MAX_DEADZONE: f32 = 0.45;
/// Range of the response exponent.
const CURVE: (f32, f32) = (0.5, 4.0);

fn is_hangar(page: Page) -> bool {
    matches!(
        page,
        Page::Hangar | Page::HangarOverview | Page::HangarLoadout | Page::HangarParts
    )
}

/// Fraction of the screen a page's card takes from the left, for framing the
/// jet beside it.
pub fn card_share(page: Page) -> f32 {
    match pages::place(page) {
        // Margin and card width of `sortie_render::ui`, over 1280 px.
        Place::Left => 384.0 / 1280.0,
        Place::Wide => 664.0 / 1280.0,
        Place::Centre => 0.0,
    }
}

/// Whether `path` names a page for [`Menu::open_path`].
pub fn is_page_path(path: &str) -> bool {
    pages::by_path(path).is_some()
}

/// Whether the jet preview shows its dimensions on this page.
pub fn shows_dimensions(page: Page) -> bool {
    page == Page::HangarOverview
}

fn save_config(d: &MenuData<'_>) {
    if !d.persist {
        return;
    }
    let path = InputConfig::user_config_path();
    if let Err(e) = d.config.save_to_path(&path) {
        tracing::warn!("cannot save the controls: {e}");
    }
}

fn calibration(
    config: &mut InputConfig,
    axis: usize,
) -> Option<&mut sortie_input::AxisCalibration> {
    config
        .axes
        .get_mut(&sortie_input::AxisAction::ALL[axis])
        .map(|b| &mut b.calibration)
}

/// The nearest row the cursor may rest on: at or after `focus`, else before.
fn clamp_focus(rows: &[Row], focus: usize) -> usize {
    let focus = focus.min(rows.len().saturating_sub(1));
    if !rows.iter().any(|r| r.item.selectable()) {
        return focus;
    }
    let ok = |i: &usize| rows[*i].item.selectable();
    (focus..rows.len())
        .find(ok)
        .or_else(|| (0..focus).rev().find(ok))
        .unwrap_or(0)
}

/// Moves the cursor one step, skipping read-only rows. On a page with
/// nothing to select it scrolls.
fn step_focus(rows: &[Row], focus: usize, step: i32) -> usize {
    let any = rows.iter().any(|r| r.item.selectable());
    let mut i = focus as i32;
    loop {
        i += step;
        if i < 0 || i >= rows.len() as i32 {
            return focus;
        }
        if !any || rows[i as usize].item.selectable() {
            return i as usize;
        }
    }
}

/// The percentage behind a slider setting, and its lowest value.
fn percent_field(s: &mut Settings, f: Field) -> Option<(&mut u8, u8)> {
    Some(match f {
        Field::Master => (&mut s.master_percent, 0),
        Field::Engine => (&mut s.engine_percent, 0),
        Field::Weapons => (&mut s.weapons_percent, 0),
        Field::Warnings => (&mut s.warnings_percent, 0),
        Field::PilotSounds => (&mut s.pilot_percent, 0),
        Field::RadioVolume => (&mut s.radio_percent, 0),
        Field::HudBrightness => (&mut s.hud_brightness_percent, Settings::MIN_HUD),
        Field::CameraShake => (&mut s.camera_shake_percent, 0),
        Field::LookStrength => (&mut s.pilot.strength_percent, 0),
        Field::HeadMovement => (&mut s.pilot.head_movement_percent, 0),
        Field::HorizonTilt => (&mut s.pilot.horizon_tilt_percent, 0),
        _ => return None,
    })
}

fn step_percent(v: &mut u8, step: i16, lo: u8, hi: u8, wrap: bool) {
    let next = i16::from(*v) + step * STEP;
    *v = if wrap && next > i16::from(hi) {
        lo
    } else {
        next.clamp(i16::from(lo), i16::from(hi)) as u8
    };
}

fn step_field(s: &mut Settings, f: Field, step: i16, wrap: bool) {
    use crate::pilot::AutoLook;
    use crate::settings::{CanopyGlass, HudPane, MotionBlur, PilotSettings, Quality, Units};
    use crate::steering::MouseSteering;
    if let Some((v, lo)) = percent_field(s, f) {
        step_percent(v, step, lo, 100, wrap);
        return;
    }
    let d = Settings::default();
    let p = &mut s.pilot;
    match f {
        Field::AutoLook => {
            let n = AutoLook::ALL.len() as i16;
            let i = AutoLook::ALL.iter().position(|a| *a == p.auto_look);
            p.auto_look = AutoLook::ALL[(i.unwrap_or(0) as i16 + step).rem_euclid(n) as usize];
        }
        Field::TurnSpeed => {
            let (lo, hi) = PilotSettings::TURN_SPEED;
            step_percent(&mut p.turn_speed_percent, 2 * step, lo, hi, wrap);
        }
        Field::WidestLook => {
            let (lo, hi) = PilotSettings::WIDEST_DEG;
            step_percent(&mut p.widest_deg, step, lo, hi, wrap);
        }
        Field::LookReturn => {
            let (lo, hi) = PilotSettings::RETURN_DS;
            step_percent(&mut p.return_ds, step, lo, hi, wrap);
        }
        Field::AtMissiles => p.at_missiles = !p.at_missiles,
        Field::AtBandits => p.at_bandits = !p.at_bandits,
        Field::AtWarnings => p.at_warnings = !p.at_warnings,
        Field::AtTurns => p.at_turns = !p.at_turns,
        Field::AtRunway => p.at_runway = !p.at_runway,
        Field::AtInstruments => p.at_instruments = !p.at_instruments,
        Field::GVision => p.g_vision = !p.g_vision,
        Field::LastSeconds => p.last_seconds = !p.last_seconds,
        Field::ShowBody => p.show_body = !p.show_body,
        Field::MouseSteering => {
            let n = MouseSteering::ALL.len() as i16;
            let i = MouseSteering::ALL
                .iter()
                .position(|m| *m == p.mouse_steering);
            let next = (i.unwrap_or(0) as i16 + step).rem_euclid(n);
            p.mouse_steering = MouseSteering::ALL[next as usize];
        }
        Field::MouseSteer => {
            let (lo, hi) = PilotSettings::MOUSE_LOOK;
            step_percent(&mut p.mouse_steer_percent, 2 * step, lo, hi, wrap);
        }
        Field::Wind => {
            let n = WindLevel::ALL.len() as i16;
            let i = WindLevel::ALL.iter().position(|w| *w == p.wind);
            let next = (i.unwrap_or(0) as i16 + step).rem_euclid(n);
            p.wind = WindLevel::ALL[next as usize];
        }
        Field::MouseSelfCentre => p.mouse_self_centre = !p.mouse_self_centre,
        Field::MouseSteerInverted => p.mouse_steer_inverted = !p.mouse_steer_inverted,
        Field::MouseLookInverted => p.mouse_look_inverted = !p.mouse_look_inverted,
        Field::MouseLook => {
            let (lo, hi) = PilotSettings::MOUSE_LOOK;
            step_percent(&mut p.mouse_look_percent, 2 * step, lo, hi, wrap);
        }
        Field::DefaultPilot => *p = d.pilot,
        Field::Quality => {
            let n = Quality::ALL.len() as i16;
            let i = Quality::ALL.iter().position(|q| *q == s.quality);
            let next = (i.unwrap_or(0) as i16 + step).rem_euclid(n);
            s.quality = Quality::ALL[next as usize];
        }
        Field::Resolution => {
            // Automatic, then 40 to 100% in tens.
            let i = s
                .resolution_percent
                .map_or(0, |p| i16::from((p - Settings::MIN_RESOLUTION) / 10) + 1);
            let next = (i + step).rem_euclid(8);
            s.resolution_percent =
                (next > 0).then(|| Settings::MIN_RESOLUTION + 10 * (next as u8 - 1));
        }
        Field::MotionBlur => {
            let n = MotionBlur::ALL.len() as i16;
            let i = MotionBlur::ALL.iter().position(|m| *m == s.motion_blur);
            let next = (i.unwrap_or(0) as i16 + step).rem_euclid(n);
            s.motion_blur = MotionBlur::ALL[next as usize];
        }
        Field::Cinema => s.cinema = !s.cinema,
        // There are two, so back is the same as on.
        Field::AirEffects => s.air_effects = s.air_effects.next(),
        Field::CanopyGlass => {
            let n = CanopyGlass::ALL.len() as i16;
            let i = CanopyGlass::ALL.iter().position(|g| *g == s.canopy_glass);
            let next = (i.unwrap_or(0) as i16 + step).rem_euclid(n);
            s.canopy_glass = CanopyGlass::ALL[next as usize];
        }
        Field::HudGlass => {
            let n = HudPane::ALL.len() as i16;
            let i = HudPane::ALL.iter().position(|g| *g == s.hud_glass);
            let next = (i.unwrap_or(0) as i16 + step).rem_euclid(n);
            s.hud_glass = HudPane::ALL[next as usize];
        }
        Field::SkyEffect(e) => s.sky_effects.set(e, !s.sky_effects.has(e)),
        Field::FpsLimit => {
            // No limit, then the list. A limit typed into the file counts as
            // the next one up.
            let limits = Settings::FPS_LIMITS;
            let i = s.fps_limit.map_or(0, |l| {
                1 + limits
                    .iter()
                    .position(|x| *x >= l)
                    .unwrap_or(limits.len() - 1)
            });
            let next = (i as i16 + step).rem_euclid(limits.len() as i16 + 1);
            s.fps_limit = (next > 0).then(|| limits[next as usize - 1]);
        }
        Field::Fullscreen => s.fullscreen = !s.fullscreen,
        Field::Vsync => s.vsync = !s.vsync,
        Field::PackHint => s.pack_hint = !s.pack_hint,
        Field::CheckUpdates => s.check_updates = !s.check_updates,
        Field::Pack(map) => match s.packs_off.iter().position(|m| m == map) {
            Some(i) => {
                s.packs_off.remove(i);
            }
            None => s.packs_off.push(map.to_owned()),
        },
        Field::ShowFps => s.show_fps = !s.show_fps,
        Field::Units => {
            s.units = match s.units {
                Units::Metric => Units::Aviation,
                Units::Aviation => Units::Metric,
            }
        }
        Field::GunSight => s.gun_sight = s.gun_sight.next(),
        Field::HudStyle => s.hud_style = s.hud_style.next(),
        Field::RequireMissileLock => s.require_missile_lock = !s.require_missile_lock,
        Field::NightCards => s.night_cards = !s.night_cards,
        Field::FlightHints => s.flight_hints = !s.flight_hints,
        Field::MissionFilm => s.mission_film = !s.mission_film,
        Field::TaxiLine => s.taxi_line = !s.taxi_line,
        Field::CockpitSystems => {
            s.cockpit_systems = match s.cockpit_systems {
                Handling::Assisted => Handling::Full,
                Handling::Full => Handling::Assisted,
            }
        }
        Field::RandomFailures => {
            s.random_failures = match s.random_failures {
                Failures::Off => Failures::Rare,
                Failures::Rare => Failures::Often,
                Failures::Often => Failures::Off,
            }
        }
        Field::RadioCalls => s.radio_calls = !s.radio_calls,
        Field::DefaultGraphics => s.reset_graphics(),
        Field::DefaultSkyEffects => s.sky_effects = SkyEffects::default(),
        Field::DefaultSound => {
            s.master_percent = d.master_percent;
            s.engine_percent = d.engine_percent;
            s.weapons_percent = d.weapons_percent;
            s.warnings_percent = d.warnings_percent;
            s.pilot_percent = d.pilot_percent;
            s.radio_calls = d.radio_calls;
            s.radio_percent = d.radio_percent;
        }
        Field::DefaultInterface => {
            s.units = d.units;
            s.hud_brightness_percent = d.hud_brightness_percent;
            s.gun_sight = d.gun_sight;
            s.hud_style = d.hud_style;
            s.require_missile_lock = d.require_missile_lock;
            s.night_cards = d.night_cards;
            s.flight_hints = d.flight_hints;
            s.mission_film = d.mission_film;
            s.taxi_line = d.taxi_line;
            s.cockpit_systems = d.cockpit_systems;
            s.random_failures = d.random_failures;
            s.camera_shake_percent = d.camera_shake_percent;
        }
        Field::Master
        | Field::Engine
        | Field::Weapons
        | Field::Warnings
        | Field::PilotSounds
        | Field::HudBrightness
        | Field::CameraShake
        | Field::LookStrength
        | Field::HeadMovement
        | Field::HorizonTilt
        | Field::RadioVolume => {}
    }
}

fn step_music(row: MusicRow, step: i16, wrap: bool, d: &mut MenuData<'_>) {
    let (lo, hi) = sortie_audio::MusicSettings::SPEED_RANGE;
    let s = &mut d.music.settings;
    match row {
        MusicRow::Volume => step_percent(&mut s.volume_percent, step, 0, 100, wrap),
        MusicRow::Speed => step_percent(&mut s.speed_percent, step, lo, hi, wrap),
        MusicRow::Repeat => s.repeat = s.repeat.next(),
        MusicRow::PlayAtLaunch => s.play_at_launch = !s.play_at_launch,
        MusicRow::Shuffle => d.music.toggle_shuffle(),
        MusicRow::PlayPause => d.music.toggle(d.audio),
        MusicRow::Next => d.music.next(d.audio),
        MusicRow::Previous => d.music.previous(d.audio),
        MusicRow::Rescan => d.music.rescan(),
        MusicRow::Track(i) => d.music.play(i, d.audio),
    }
}

#[cfg(test)]
mod tests;
