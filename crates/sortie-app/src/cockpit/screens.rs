//! What the screens of the cockpit show, and what their buttons do.
//!
//! All of this is between the pilot's eyes and the glass: the simulation has no
//! part in it, and a film shows what fits the moment.

use sortie_assets::displays::{BUTTONS, DisplayKey, DisplayPage, Displays, SCREENS};
use sortie_render::avionics::{ScreenView, TextLine, Tune};
use sortie_render::hud::HudMode;

/// Ranges of radar, situation and map, NM.
const RANGES_NM: [f32; 6] = [5.0, 10.0, 20.0, 40.0, 80.0, 160.0];
/// Place in it from which the pilot starts.
const FIRST_RANGE: usize = 2;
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
}

impl Screens {
    pub fn new(displays: &Displays) -> Self {
        Self {
            all: Default::default(),
            slots: displays.slots.clone(),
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

    /// Pushes button `number`. True if it asks for the next weapon, which the
    /// flight must do.
    pub fn press(
        &mut self,
        displays: &Displays,
        side: usize,
        number: usize,
        now: (HudMode, bool),
    ) -> bool {
        let Some(key) = self.key(displays, side, number, now) else {
            return false;
        };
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
            DisplayKey::Weapon => return true,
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
        false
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
    }
}
