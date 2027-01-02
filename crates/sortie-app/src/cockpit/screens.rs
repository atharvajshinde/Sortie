//! What the screens of the cockpit show, and what their buttons do.
//!
//! All of this is between the pilot's eyes and the glass: the simulation has no
//! part in it, and a film shows what fits the moment.

use sortie_assets::displays::{BUTTONS, DisplayKey, DisplayPage, Displays, SCREENS, part_place};
use sortie_render::avionics::{ScreenView, TextLine, Tune};
use sortie_render::hud::HudMode;
use sortie_sim::systems::Switch;

/// Ranges of radar, situation and map, NM.
pub(super) const RANGES_NM: [f32; 6] = [5.0, 10.0, 20.0, 40.0, 80.0, 160.0];
/// Place in it from which the pilot starts.
const FIRST_RANGE: usize = 2;
/// Angle across the picture of the camera for each of these places, degrees.
const ZOOMS_DEG: [f32; 6] = [0.8, 1.6, 3.2, 6.4, 13.0, 26.0];
/// Lines that one push moves a list by.
const LIST_STEP: u8 = 4;
const LIST_END: u8 = 16;

/// How far one push moves a rocker.
const TUNE_STEP: f32 = 0.1;

/// One of the four rockers round a screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rocker {
    Brightness,
    Contrast,
    Symbols,
    Gain,
}

/// What a button asks of the flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// The next weapon.
    Weapon,
    /// The next place of a switch.
    Next(Switch),
    /// The antenna of the radar higher, or lower.
    Tilt(bool),
}

/// How the camera for targets is set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// 0 follows the lock or the steerpoint; above it counts targets on the
    /// ground.
    pub target: usize,
    /// How many of those it can see now.
    pub count: usize,
    pub inverted: bool,
    pub gain: f32,
    pub level: f32,
    pub fov_deg: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            target: 0,
            count: 0,
            inverted: false,
            gain: 0.5,
            level: 0.5,
            fov_deg: ZOOMS_DEG[FIRST_RANGE],
        }
    }
}

impl Camera {
    pub(super) fn turn(&mut self, rocker: Rocker, up: bool) {
        let v = match rocker {
            Rocker::Gain => &mut self.gain,
            _ => &mut self.level,
        };
        *v = (*v + if up { TUNE_STEP } else { -TUNE_STEP }).clamp(0.0, 1.0);
    }

    pub(super) fn tuned(&self, rocker: Rocker) -> f32 {
        match rocker {
            Rocker::Gain => self.gain,
            _ => self.level,
        }
    }

    pub(super) fn zoomed(self, place: usize) -> Self {
        Self {
            fov_deg: ZOOMS_DEG[place],
            ..self
        }
    }
}

/// The switch that a key moves to its next place.
fn switch_of(key: DisplayKey) -> Option<Switch> {
    Some(match key {
        DisplayKey::RadarMode => Switch::RadarMode,
        DisplayKey::RadarWidth => Switch::RadarWidth,
        DisplayKey::AntennaUp | DisplayKey::AntennaDown => Switch::RadarElevation,
        DisplayKey::DispenserMode => Switch::DispenserMode,
        DisplayKey::DispenserProgram => Switch::DispenserProgram,
        DisplayKey::NavigationSource => Switch::NavigationSource,
        DisplayKey::BombCount => Switch::BombCount,
        DisplayKey::BombSpacing => Switch::BombSpacing,
        DisplayKey::BombFuse => Switch::BombFuse,
        DisplayKey::BombRelease => Switch::BombRelease,
        DisplayKey::JettisonLoad => Switch::JettisonLoad,
        DisplayKey::Jettison => Switch::JettisonSelect,
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Screen {
    /// `None` shows what fits the moment.
    page: Option<DisplayPage>,
    menu: Option<usize>,
    /// The number under which the page of the menu is kept.
    slot: Option<usize>,
    range: Option<usize>,
    declutter: bool,
    from: u8,
    tune: Tune,
    parts: Option<([DisplayPage; 4], usize)>,
}

impl Screen {
    fn open(&mut self, page: DisplayPage) {
        self.menu = None;
        (self.range, self.from) = (None, 0);
        match &mut self.parts {
            Some((pages, chosen)) => pages[*chosen] = page,
            None => self.page = Some(page),
        }
    }
}

/// The screens of a jet.
#[derive(Debug, Clone, Default)]
pub struct Screens {
    all: [Screen; SCREENS],
    /// Pages kept under numbers on the left and the right screen.
    slots: [Vec<DisplayPage>; 2],
    pub camera: Camera,
}

impl Screens {
    pub fn new(displays: &Displays) -> Self {
        let mut all: [Screen; SCREENS] = Default::default();
        all[SCREENS - 1].page = displays.knees;
        Self {
            all,
            slots: displays.slots.clone(),
            camera: Camera::default(),
        }
    }

    /// The page of a weapon matters more than the one chosen before.
    pub fn weapon_changed(&mut self) {
        self.all[1] = Screen {
            tune: self.all[1].tune,
            ..Screen::default()
        };
    }

    /// The page on a screen. A jet that is not `armed` has no radar either and
    /// begins with its nozzles, which take the page of the weapons.
    pub fn page(&self, side: usize, weapon: HudMode, armed: bool) -> DisplayPage {
        let s = &self.all[side];
        if let Some((pages, chosen)) = s.parts {
            return pages[chosen];
        }
        s.page.unwrap_or(match side {
            0 if armed => DisplayPage::Radar,
            0 => DisplayPage::Stores,
            1 if weapon == HudMode::Nav => DisplayPage::Engine,
            1 => DisplayPage::Stores,
            2 => DisplayPage::Threats,
            _ => DisplayPage::Situation,
        })
    }

    /// Whether any screen that the jet `has` shows this page.
    pub fn shows(&self, page: DisplayPage, weapon: HudMode, armed: bool) -> bool {
        (0..SCREENS).any(|side| match self.all[side].parts {
            Some((pages, _)) => pages.contains(&page),
            None => self.page(side, weapon, armed) == page,
        })
    }

    /// Where a screen shows the page with the keys: its corner and its size, as
    /// shares of the screen.
    pub fn entry_place(&self, side: usize) -> Option<([f32; 2], f32)> {
        let s = &self.all[side];
        if s.menu.is_some() {
            return None;
        }
        match s.parts {
            Some((pages, chosen)) => {
                let mut parts = std::iter::once(chosen).chain(0..pages.len());
                parts
                    .find(|i| pages[*i] == DisplayPage::Entry)
                    .map(part_place)
            }
            None => (s.page == Some(DisplayPage::Entry)).then_some(([0.0; 2], 1.0)),
        }
    }

    /// What button `number` of a screen does now.
    pub fn key(
        &self,
        displays: &Displays,
        side: usize,
        number: usize,
        (weapon, armed): (HudMode, bool),
    ) -> Option<DisplayKey> {
        let s = &self.all[side];
        let key = displays.key(number, self.page(side, weapon, armed), s.menu)?;
        match key {
            // Only a screen that is split has parts.
            DisplayKey::Part if s.parts.is_none() => None,
            DisplayKey::Slot(_) | DisplayKey::Swap if side > 1 => None,
            DisplayKey::Weapon if !armed => None,
            key => Some(key),
        }
    }

    /// The switches that buttons of the screens work.
    pub fn keys<'a>(&self, displays: &'a Displays) -> impl Iterator<Item = Switch> + 'a {
        let menus = displays.menus.iter().flatten();
        (displays.tools.iter().chain(menus)).filter_map(|k| switch_of(k.1))
    }

    /// Place of the range of a screen, and a new one.
    pub fn range(&self, side: usize) -> usize {
        self.all[side].range.unwrap_or(FIRST_RANGE)
    }

    pub fn set_range(&mut self, side: usize, to: usize) {
        self.all[side].range = Some(to.min(RANGES_NM.len() - 1));
    }

    /// Place of the range of the first screen that was opened at this page.
    pub fn range_of(&self, page: DisplayPage) -> usize {
        let shows = |s: &&Screen| match s.parts {
            Some((pages, _)) => pages.contains(&page),
            None => s.page == Some(page),
        };
        let found = self.all.iter().find(shows).and_then(|s| s.range);
        found.unwrap_or(FIRST_RANGE)
    }

    /// Pushes button `number`. Says what the flight must do for it.
    pub fn press(
        &mut self,
        displays: &Displays,
        side: usize,
        number: usize,
        now: (HudMode, bool),
    ) -> Option<Ask> {
        let key = self.key(displays, side, number, now)?;
        let page = self.page(side, now.0, now.1);
        let s = &mut self.all[side];
        match key {
            DisplayKey::Open(page) => {
                if let Some(slot) = s.slot.take() {
                    self.slots[side][slot] = page;
                }
                s.open(page);
            }
            DisplayKey::Slot(i) => {
                let kept = self.slots[side][i];
                if s.menu.is_some() || kept != page {
                    s.slot = None;
                    s.open(kept);
                } else {
                    (s.menu, s.slot) = (Some(0), Some(i));
                }
            }
            DisplayKey::Menu(first) => {
                let next = s.menu.map_or(first, |m| m + 1);
                s.menu = (next < displays.menus.len()).then_some(next);
            }
            DisplayKey::Swap => {
                let pages = [0, 1].map(|i| self.page(i, now.0, now.1));
                for (s, page) in self.all.iter_mut().zip([pages[1], pages[0]]) {
                    s.open(page);
                }
            }
            DisplayKey::Wider | DisplayKey::Nearer => {
                let at = s.range.unwrap_or(FIRST_RANGE);
                let to = if key == DisplayKey::Wider {
                    at + 1
                } else {
                    at.saturating_sub(1)
                };
                s.range = Some(to.min(RANGES_NM.len() - 1));
            }
            DisplayKey::Next => s.from = (s.from + LIST_STEP).min(LIST_END),
            DisplayKey::Back => s.from = s.from.saturating_sub(LIST_STEP),
            DisplayKey::Weapon => return Some(Ask::Weapon),
            DisplayKey::AntennaUp => return Some(Ask::Tilt(true)),
            DisplayKey::AntennaDown => return Some(Ask::Tilt(false)),
            DisplayKey::RadarMode
            | DisplayKey::RadarWidth
            | DisplayKey::DispenserMode
            | DisplayKey::DispenserProgram
            | DisplayKey::NavigationSource
            | DisplayKey::BombCount
            | DisplayKey::BombSpacing
            | DisplayKey::BombFuse
            | DisplayKey::BombRelease
            | DisplayKey::JettisonLoad
            | DisplayKey::Jettison => return switch_of(key).map(Ask::Next),
            DisplayKey::SensorTarget => {
                self.camera.target = (self.camera.target + 1) % (self.camera.count + 1);
            }
            DisplayKey::SensorInvert => self.camera.inverted = !self.camera.inverted,
            DisplayKey::Declutter => s.declutter = !s.declutter,
            DisplayKey::Divide => {
                s.parts = match s.parts {
                    None => Some((
                        [
                            page,
                            DisplayPage::Engine,
                            DisplayPage::Fuel,
                            DisplayPage::Situation,
                        ],
                        0,
                    )),
                    Some(_) => {
                        s.page = Some(page);
                        None
                    }
                };
            }
            DisplayKey::Part => {
                if let Some((_, chosen)) = &mut s.parts {
                    *chosen = (*chosen + 1) % 4;
                }
            }
        }
        None
    }

    /// Shows a page on a screen, for a key that does only that.
    pub fn open(&mut self, side: usize, page: DisplayPage) {
        self.all[side].slot = None;
        self.all[side].open(page);
    }

    /// Moves a rocker one step.
    pub fn turn(&mut self, side: usize, rocker: Rocker, up: bool) {
        let v = self.rocker(side, rocker);
        *v = (*v + if up { TUNE_STEP } else { -TUNE_STEP }).clamp(0.0, 1.0);
    }

    fn rocker(&mut self, side: usize, rocker: Rocker) -> &mut f32 {
        let t = &mut self.all[side].tune;
        match rocker {
            Rocker::Brightness => &mut t.brightness,
            Rocker::Contrast => &mut t.contrast,
            Rocker::Symbols => &mut t.symbols,
            Rocker::Gain => &mut t.gain,
        }
    }

    /// Where a rocker has brought it, `0.0..=1.0`.
    pub fn tuned(&self, side: usize, rocker: Rocker) -> f32 {
        *self.clone().rocker(side, rocker)
    }

    /// Everything that is drawn of a screen.
    pub fn view(&self, displays: &Displays, side: usize, now: (HudMode, bool)) -> ScreenView {
        let s = &self.all[side];
        let page = self.page(side, now.0, now.1);
        let mut view = ScreenView {
            page,
            menu: s.menu.is_some(),
            range_nm: s.range.map(|i| RANGES_NM[i]),
            declutter: s.declutter,
            from: s.from,
            tune: s.tune,
            parts: s.parts.map(|(pages, chosen)| (pages, chosen as u8)),
            ..ScreenView::default()
        };
        for i in 0..BUTTONS {
            let Some(key) = self.key(displays, side, i + 1, now) else {
                continue;
            };
            let (label, shows) = match key {
                DisplayKey::Open(p) => (displays.name(p), p == page),
                DisplayKey::Slot(k) => {
                    let kept = self.slots[side][k];
                    (displays.name(kept), kept == page)
                }
                DisplayKey::Menu(_) => (displays.menu.as_str(), false),
                DisplayKey::Swap => ("SWAP", false),
                DisplayKey::Wider => ("+", false),
                DisplayKey::Nearer => ("-", false),
                DisplayKey::Next => (">", false),
                DisplayKey::Back => ("<", false),
                DisplayKey::Weapon => ("WPN", false),
                DisplayKey::Declutter => ("DCLT", s.declutter),
                DisplayKey::Divide => ("DIV", s.parts.is_some()),
                DisplayKey::Part => ("PART", false),
                DisplayKey::RadarMode | DisplayKey::DispenserMode => ("MODE", false),
                DisplayKey::RadarWidth => ("WIDE", false),
                DisplayKey::AntennaUp => ("ANT+", false),
                DisplayKey::AntennaDown => ("ANT-", false),
                DisplayKey::DispenserProgram => ("PROG", false),
                DisplayKey::NavigationSource => ("STEER", false),
                DisplayKey::BombCount => ("QTY", false),
                DisplayKey::BombSpacing => ("SPC", false),
                DisplayKey::BombFuse => ("FUSE", false),
                DisplayKey::BombRelease => ("REL", false),
                DisplayKey::JettisonLoad => ("JLD", false),
                DisplayKey::Jettison => ("JETT", false),
                DisplayKey::SensorTarget => ("TGT", self.camera.target > 0),
                DisplayKey::SensorInvert => ("POL", self.camera.inverted),
            };
            view.labels[i] = TextLine::new(label);
            if shows {
                view.boxed = Some(i as u8);
            }
        }
        view
    }
}

/// What a button does, in plain words.
pub fn in_words(key: DisplayKey, screens: &Screens, side: usize) -> String {
    match key {
        DisplayKey::Open(p) => format!("{} page", p.name()),
        DisplayKey::Slot(i) => format!("{} page, or its menu", screens.slots[side][i].name()),
        DisplayKey::Menu(_) => "Menu".to_owned(),
        DisplayKey::Swap => "Swaps the screens".to_owned(),
        DisplayKey::Wider => "Shows more of the world".to_owned(),
        DisplayKey::Nearer => "Shows less of the world".to_owned(),
        DisplayKey::Next => "Moves the list on".to_owned(),
        DisplayKey::Back => "Moves the list back".to_owned(),
        DisplayKey::Weapon => "Next weapon".to_owned(),
        DisplayKey::Declutter => "Leaves out the details".to_owned(),
        DisplayKey::Divide => "Splits the screen, or joins it".to_owned(),
        DisplayKey::Part => "Next part of the screen".to_owned(),
        DisplayKey::RadarMode => "Next mode of the radar".to_owned(),
        DisplayKey::RadarWidth => "Searches wide, less wide, narrow".to_owned(),
        DisplayKey::AntennaUp => "The radar looks higher".to_owned(),
        DisplayKey::AntennaDown => "The radar looks lower".to_owned(),
        DisplayKey::DispenserMode => "Next mode of the dispenser".to_owned(),
        DisplayKey::DispenserProgram => "Bundles for one press: 1, 2 or 4".to_owned(),
        DisplayKey::NavigationSource => "Steers by waypoint, TACAN or landing system".to_owned(),
        DisplayKey::BombCount => "Bombs for one press".to_owned(),
        DisplayKey::BombSpacing => "Bombs fall 10, 25 or 50 m apart".to_owned(),
        DisplayKey::BombFuse => "Fuse is live after 2 s, 5 s or never".to_owned(),
        DisplayKey::BombRelease => "Drops by hand, or by computer at the target".to_owned(),
        DisplayKey::JettisonLoad => "Next kind of store to jettison".to_owned(),
        DisplayKey::Jettison => "Jettisons what is selected".to_owned(),
        DisplayKey::SensorTarget => "Next target on the ground".to_owned(),
        DisplayKey::SensorInvert => "Shows bright things dark".to_owned(),
    }
}
