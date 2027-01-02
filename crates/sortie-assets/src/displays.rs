//! What the buttons round the screens of a jet do: `displays.ron` beside its
//! models. The cockpit draws a label for each of them and does what it says, so
//! label and button cannot disagree.

use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::error::AssetError;

/// The file beside the models of a jet.
pub const FILE: &str = "displays.ron";
/// Buttons round a screen, clockwise from the left end of the top row. A jet
/// whose screens have only a strip below them uses 15 down to 11, from left to
/// right.
pub const BUTTONS: usize = 20;
/// Screens that have buttons: left, right, threats, lower.
pub const SCREENS: usize = 4;

/// What a screen can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Deserialize)]
pub enum DisplayPage {
    /// Radar.
    #[default]
    Radar,
    /// Weapons, or canards and nozzles of a jet without any.
    Stores,
    /// Engine and aircraft state.
    Engine,
    /// Electrical power, hydraulics, brakes and doors.
    Systems,
    /// Every tank.
    Fuel,
    /// Surfaces, trim and the flight computer.
    Controls,
    /// Compass, steerpoints and beacons round the jet.
    Situation,
    /// The ground round the jet.
    Map,
    /// What is broken.
    Faults,
    /// What to do next.
    Checklist,
    /// Radars that see the jet.
    Threats,
    /// Which devices work.
    SelfTest,
    /// Camera for targets.
    Sensor,
    /// Recorder of a test flight and its link to the ground.
    Recorder,
}

impl DisplayPage {
    /// All of them.
    pub const ALL: [Self; 14] = [
        Self::Radar,
        Self::Stores,
        Self::Engine,
        Self::Systems,
        Self::Fuel,
        Self::Controls,
        Self::Situation,
        Self::Map,
        Self::Faults,
        Self::Checklist,
        Self::Threats,
        Self::SelfTest,
        Self::Sensor,
        Self::Recorder,
    ];

    /// Its name in plain words.
    pub fn name(self) -> &'static str {
        match self {
            Self::Radar => "Radar",
            Self::Stores => "Weapons",
            Self::Engine => "Engine",
            Self::Systems => "Systems",
            Self::Fuel => "Fuel",
            Self::Controls => "Flight controls",
            Self::Situation => "Situation",
            Self::Map => "Map",
            Self::Faults => "Faults",
            Self::Checklist => "Checklist",
            Self::Threats => "Threats",
            Self::SelfTest => "Self-test",
            Self::Sensor => "Camera",
            Self::Recorder => "Recorder",
        }
    }
}

/// What a button does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum DisplayKey {
    /// Shows a page.
    Open(DisplayPage),
    /// Shows the page kept under this number, or the menu that changes it.
    Slot(usize),
    /// Shows a menu.
    Menu(usize),
    /// Exchanges the left and the right screen.
    Swap,
    /// Shows more of the world, or less.
    Wider,
    Nearer,
    /// Moves a list on, or back.
    Next,
    Back,
    /// Selects the next weapon.
    Weapon,
    /// Leaves out what is not needed.
    Declutter,
    /// Splits a screen into four, or makes it whole again.
    Divide,
    /// Goes on to the next of the four parts.
    Part,
    /// Next mode of the radar.
    RadarMode,
    /// Next width of its search.
    RadarWidth,
    /// It looks higher, or lower.
    AntennaUp,
    AntennaDown,
    /// Next mode of the dispenser of flares and chaff.
    DispenserMode,
    /// How much leaves it at once.
    DispenserProgram,
    /// Steers by the next of waypoint, TACAN and landing system.
    NavigationSource,
    /// Next target of the camera.
    SensorTarget,
    /// Shows bright things dark.
    SensorInvert,
    /// Bombs for one press, how far apart they fall, when their fuse is live,
    /// and whether the computer lets them go.
    BombCount,
    BombSpacing,
    BombFuse,
    BombRelease,
    /// What a jettison takes, and the jettison itself.
    JettisonLoad,
    Jettison,
}

impl DisplayKey {
    /// Whether it does anything on this page.
    pub fn works_on(self, page: DisplayPage) -> bool {
        use DisplayPage::{Checklist, Faults, Map, Radar, Sensor, Situation, Stores, Threats};
        match self {
            Self::Wider | Self::Nearer => matches!(page, Radar | Situation | Map | Sensor),
            Self::Declutter => matches!(page, Situation | Map),
            Self::Next | Self::Back => matches!(page, Faults | Checklist),
            Self::Weapon => page == Stores,
            Self::RadarMode | Self::RadarWidth | Self::AntennaUp | Self::AntennaDown => {
                page == Radar
            }
            Self::DispenserMode | Self::DispenserProgram => page == Threats,
            Self::NavigationSource => page == Situation,
            Self::SensorTarget | Self::SensorInvert => page == Sensor,
            Self::BombCount
            | Self::BombSpacing
            | Self::BombFuse
            | Self::BombRelease
            | Self::JettisonLoad
            | Self::Jettison => page == Stores,
            _ => true,
        }
    }
}

/// The screens of one jet.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Displays {
    /// The pages it has, and what they are called on its screens.
    pub names: Vec<(DisplayPage, String)>,
    /// What the button of the menu is called.
    pub menu: String,
    /// Buttons that do the same whatever is shown, by their number from 1.
    pub frame: Vec<(usize, DisplayKey)>,
    /// Buttons that do something on some pages only.
    pub tools: Vec<(usize, DisplayKey)>,
    /// Buttons of each menu, besides those of the frame.
    pub menus: Vec<Vec<(usize, DisplayKey)>>,
    /// Pages kept under numbers on the left and the right screen.
    #[serde(default)]
    pub slots: [Vec<DisplayPage>; 2],
    /// What the screen between the knees begins with, if not the compass.
    #[serde(default)]
    pub knees: Option<DisplayPage>,
}

impl Displays {
    /// Reads the file in the folder of a jet.
    pub fn load(dir: &Path) -> Result<Self, AssetError> {
        let path = dir.join(FILE);
        let text = fs::read_to_string(&path).map_err(|source| AssetError::Io {
            path: path.clone(),
            source,
        })?;
        ron::from_str(&text).map_err(|e| AssetError::Displays {
            path,
            detail: e.to_string(),
        })
    }

    /// What a page is called; empty if the jet has not got it.
    pub fn name(&self, page: DisplayPage) -> &str {
        let found = self.names.iter().find(|n| n.0 == page);
        found.map_or("", |n| n.1.as_str())
    }

    /// What button `number` does while `page` is shown, or menu `menu`.
    pub fn key(&self, number: usize, page: DisplayPage, menu: Option<usize>) -> Option<DisplayKey> {
        let of = |keys: &[(usize, DisplayKey)]| {
            let found = keys.iter().filter(|k| k.0 == number);
            found.map(|k| k.1).find(|k| k.works_on(page))
        };
        match menu {
            // There such a key works whatever the page behind it is.
            Some(m) => (self.menus.get(m)?.iter().find(|k| k.0 == number)).map(|k| k.1),
            None => of(&self.tools),
        }
        .or_else(|| of(&self.frame).filter(|k| menu.is_none() || *k != DisplayKey::Declutter))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_of_every_jet_can_be_reached_and_no_button_is_taken_twice() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft");
        for jet in ["f16c", "f15c", "fa18c", "f22a", "f35a", "tejas", "xf15"] {
            let d = Displays::load(&data.join(jet)).expect("displays.ron");
            let menus = d.menus.iter().flatten();
            let opened: Vec<_> = (menus.chain(&d.frame))
                .filter_map(|k| match k.1 {
                    DisplayKey::Open(p) => Some(p),
                    _ => None,
                })
                .collect();
            for (page, name) in &d.names {
                assert!(opened.contains(page), "{jet}: no way to {name}");
                assert!((1..=5).contains(&name.len()), "{jet}: {name}");
            }
            for page in &opened {
                assert!(!d.name(*page).is_empty(), "{jet}: {page:?} has no name");
            }
            for keys in d.menus.iter().map(|m| [&m[..], &d.frame].concat()) {
                let mut numbers: Vec<_> = keys.iter().map(|k| k.0).collect();
                numbers.sort_unstable();
                let count = numbers.len();
                numbers.dedup();
                assert_eq!(count, numbers.len(), "{jet}: {keys:?}");
                assert!(numbers.iter().all(|n| (1..=BUTTONS).contains(n)));
            }
            for page in DisplayPage::ALL {
                let busy: Vec<_> = d.tools.iter().filter(|k| k.1.works_on(page)).collect();
                for (n, _) in &busy {
                    assert_eq!(busy.iter().filter(|k| k.0 == *n).count(), 1, "{jet}");
                    assert!(d.frame.iter().all(|f| f.0 != *n), "{jet}: button {n}");
                }
            }
            let numbered = d.frame.iter().filter_map(|k| match k.1 {
                DisplayKey::Slot(i) => Some(i),
                _ => None,
            });
            for i in numbered {
                assert!(d.slots.iter().all(|s| i < s.len()), "{jet}: slot {i}");
            }
        }
    }
}
