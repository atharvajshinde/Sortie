//! What each control of a cockpit does.

use sortie_assets::displays::DisplayPage;
use sortie_assets::{Control, ControlKind};
use sortie_render::hud::HudMode;
use sortie_sim::systems::{KNOB_FULL, Panel, StarterOrder, Switch};

use super::screens::Rocker;

/// Everything the pilot can set with a control, as the flight has it now.
/// A click changes a copy; the flight then takes it over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Places {
    /// The switches and knobs of the systems.
    pub panel: Panel,
    /// The engine that the starter is turning, by its side.
    pub cranking: Option<usize>,
    pub gear_down: bool,
    pub hook_down: bool,
    pub canopy_open: bool,
    pub master_arm: bool,
    /// The flight computer passes the stick straight on.
    pub direct_law: bool,
    pub weapon: HudMode,
    /// The jet took off with AIM-120s, and with bombs.
    pub carries: [bool; 2],
    /// A flare was asked for.
    pub flare: bool,
    /// The jet can carry weapons.
    pub armed: bool,
    /// The server runs the jet's systems, always switched on.
    pub online: bool,
    /// Switches of the systems that stand wrong and that the pilot must see
    /// to, with the place where each belongs.
    pub astray: Astray,
}

/// The first switch that stands wrong, of two sorts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Astray {
    /// No engine starts without it.
    pub start: Option<(Switch, u8)>,
    /// It belongs to a jet that is ready.
    pub other: Option<(Switch, u8)>,
}

impl Places {
    /// A parked jet.
    pub fn parked() -> Self {
        Self {
            panel: Panel::parked(),
            cranking: None,
            gear_down: true,
            hook_down: false,
            canopy_open: true,
            master_arm: false,
            direct_law: false,
            weapon: HudMode::Nav,
            carries: [false; 2],
            flare: false,
            armed: true,
            online: false,
            astray: Astray::default(),
        }
    }

    /// Selects the next weapon the jet took off with, or the one before.
    pub fn step_weapon(&mut self, forward: bool) {
        let [aim120s, bombs] = self.carries;
        let next = |w: HudMode| w.next(aim120s, bombs);
        let mut to = next(self.weapon);
        while !forward && next(to) != self.weapon {
            to = next(to);
        }
        self.weapon = to;
    }

    /// Bombs, if there are any, and the radar's map of the ground; or back to
    /// where all that is off.
    pub fn look_at_ground(&mut self) {
        let mapping = self.panel.at(Switch::RadarMode) >= GROUND_MODE;
        let on = self.weapon != HudMode::Bomb && !mapping;
        self.weapon = match (on, self.carries[1]) {
            (true, true) => HudMode::Bomb,
            (true, false) => self.weapon,
            _ => HudMode::Nav,
        };
        let mode = if on { GROUND_MODE } else { 0 };
        self.panel.set(Switch::RadarMode, mode);
    }
}

/// Place of the ground map among the modes of the radar.
const GROUND_MODE: u8 = 5;

/// What a control is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Stands where the simulation has it.
    Panel(Switch),
    Gear,
    Hook,
    Canopy,
    MasterArm,
    /// Flight computer: normal or direct.
    FlightLaw,
    CautionReset,
    Weapon,
    Flare,
    /// Button beside a screen: left (0), right (1), threat (2) or lower (3),
    /// with its number from 1.
    Screen(usize, usize),
    /// Rocker at the corner of a screen.
    Tune(usize, Rocker),
    /// Key that shows a page on a screen.
    Page(usize, DisplayPage),
    /// Gain or level of the camera for targets.
    Camera(Rocker),
    /// Range of the left screen.
    Range,
    /// Weapons for the ground and the radar's map.
    Ground,
    /// Something about how the HUD or a small display looks.
    Look(Look),
    /// Hinged cover over another switch.
    Cover,
    /// Moves, but the game has nothing behind it.
    Inert,
}

/// Controls that change only what the pilot sees of the HUD and the small
/// displays. The cockpit itself keeps where they stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// Speed, height and heading: shown or not.
    Scales,
    /// Pitch ladder and flight path marker, the marker alone, or neither.
    Attitude,
    /// The lines of the display below the HUD on it too.
    Data,
    /// A ring that is lowered by hand.
    ReticleMode,
    /// How far it is lowered.
    Reticle,
    /// Speed through the air or over the ground.
    Airspeed,
    /// Height above the sea, the ground, or what fits.
    Altitude,
    /// By day or by night.
    Day,
    /// Test picture.
    Test,
    /// The helmet of the F-35A, which has no HUD.
    Helmet,
    /// Brightness of the threat display.
    Threats,
    /// Brightness of the fuel flow counter.
    FuelFlow,
    /// Picture of a camera on the HUD.
    PictureBrightness,
    PictureContrast,
    /// Camera of the helmet for the night.
    NightCamera,
    NightCameraBrightness,
}

impl Look {
    const IDS: [(&'static str, Self); 16] = [
        ("hud_velocity", Self::Scales),
        ("hud_attitude", Self::Attitude),
        ("hud_data", Self::Data),
        ("hud_reticle_mode", Self::ReticleMode),
        ("hud_reticle", Self::Reticle),
        ("hud_airspeed", Self::Airspeed),
        ("hud_altitude", Self::Altitude),
        ("hud_day", Self::Day),
        ("hud_test", Self::Test),
        ("helmet_power", Self::Helmet),
        ("rwr_brightness", Self::Threats),
        ("fuel_flow_brightness", Self::FuelFlow),
        ("hud_raster_brightness", Self::PictureBrightness),
        ("hud_raster_contrast", Self::PictureContrast),
        ("helmet_camera", Self::NightCamera),
        ("helmet_camera_brightness", Self::NightCameraBrightness),
    ];

    /// Where a crew leaves it: the name of the stop, or how far a knob is
    /// turned up. The HUD then shows what it always has.
    pub fn usual(self, control: &Control, rests: usize) -> usize {
        let name = match self {
            Self::Attitude => "up",
            Self::Data => "down",
            Self::Threats | Self::FuelFlow | Self::NightCameraBrightness => return rests - 1,
            Self::PictureContrast => return rests / 2,
            _ => return 0,
        };
        named(control, &[name]).unwrap_or(0)
    }
}

/// Names of the stops at which something is on.
const ON: [&str; 7] = ["arm", "armed", "down", "open", "direct", "on", "start"];
/// And off.
const OFF: [&str; 7] = ["off", "safe", "up", "close", "closed", "normal", "norm"];

impl Role {
    /// Whether it is for weapons or flares.
    pub fn is_weapon(self) -> bool {
        matches!(self, Self::MasterArm | Self::Weapon | Self::Flare)
    }

    /// The role that a control's id asks for.
    pub fn of(control: &Control) -> Self {
        if control.kind == ControlKind::Guard {
            return Self::Cover;
        }
        if !control.simulated {
            return Self::Inert;
        }
        if let Some(switch) = Switch::by_id(&control.id) {
            return Self::Panel(switch);
        }
        match control.id.as_str() {
            "gear_handle" => Self::Gear,
            "hook" => Self::Hook,
            "canopy_switch" => Self::Canopy,
            "master_arm" => Self::MasterArm,
            "fcs_mode" => Self::FlightLaw,
            "caution_reset" => Self::CautionReset,
            "weapon_mode" => Self::Weapon,
            "flare" => Self::Flare,
            "radar_range" => Self::Range,
            "mode_ground" => Self::Ground,
            "sensor_gain" => Self::Camera(Rocker::Gain),
            "sensor_level" => Self::Camera(Rocker::Brightness),
            id => Self::of_screen(id).unwrap_or_else(|| {
                tracing::warn!("cockpit control `{id}` is unknown");
                Self::Inert
            }),
        }
    }

    fn of_screen(id: &str) -> Option<Self> {
        if let Some((_, look)) = Look::IDS.iter().find(|(of, _)| *of == id) {
            return Some(Self::Look(*look));
        }
        let of = |name: &str| match name {
            "L" => Some(0),
            "R" => Some(1),
            "threat" => Some(2),
            "lower" => Some(3),
            _ => None,
        };
        if let Some((screen, number)) = id.strip_prefix("osb_").and_then(|r| r.rsplit_once('_')) {
            return Some(Self::Screen(of(screen)?, number.parse().ok()?));
        }
        if let Some((screen, what)) = id.strip_prefix("screen_").and_then(|r| r.split_once('_')) {
            let rocker = match what {
                "brightness" => Rocker::Brightness,
                "contrast" => Rocker::Contrast,
                "symbols" => Rocker::Symbols,
                "gain" => Rocker::Gain,
                _ => return None,
            };
            return Some(Self::Tune(of(screen)?, rocker));
        }
        // The keys beside each half of the F-35A's screen work that half.
        Some(match id {
            "page_radar" => Self::Page(0, DisplayPage::Radar),
            "page_map" => Self::Page(0, DisplayPage::Situation),
            "page_stores" => Self::Page(0, DisplayPage::Stores),
            "page_ground" => Self::Page(1, DisplayPage::Map),
            "page_threats" => Self::Page(1, DisplayPage::Threats),
            "page_cameras" => Self::Page(0, DisplayPage::Sensor),
            _ => return None,
        })
    }

    /// Part of the jet's systems, which only a flight without a server can
    /// switch off.
    pub fn is_system(self) -> bool {
        matches!(self, Self::Panel(s) if !s.is_own_affair())
    }

    /// The engine whose starter it works.
    pub fn starts(self) -> Option<usize> {
        (0..2).find(|&side| self == Self::Panel(Switch::starter(side)))
    }

    /// Whether it is on; `None` if it is not that kind of control.
    pub fn is_on(self, p: &Places) -> Option<bool> {
        if let Some(side) = self.starts() {
            // It is held in place until the engine runs by itself.
            return Some(p.cranking == Some(side));
        }
        Some(match self {
            Self::Panel(s) if s.is_on_off() => p.panel.on(s),
            Self::Gear => p.gear_down,
            Self::Hook => p.hook_down,
            Self::Canopy => p.canopy_open,
            Self::MasterArm => p.master_arm,
            Self::FlightLaw => p.direct_law,
            _ => return None,
        })
    }

    /// Switches it on or off, if it is that kind of control.
    pub fn switch(self, p: &mut Places, on: bool) {
        if let Some(side) = self.starts() {
            let order = if on {
                StarterOrder::Start
            } else {
                StarterOrder::Stop
            };
            p.panel.set_starter(side, order);
            return;
        }
        match self {
            Self::Panel(s) if s.is_on_off() => p.panel.turn(s, on),
            Self::Gear => p.gear_down = on,
            Self::Hook => p.hook_down = on,
            Self::Canopy => p.canopy_open = on,
            Self::MasterArm => p.master_arm = on,
            Self::FlightLaw => p.direct_law = on,
            _ => {}
        }
    }

    /// The rest at which `control` stands, of `rests`. `None` if the flight
    /// does not say, so that the cockpit itself remembers it.
    pub fn stop(self, control: &Control, rests: usize, p: &Places) -> Option<usize> {
        let last = rests - 1;
        match self {
            Self::Panel(s) if s.is_knob() => {
                let share = f32::from(p.panel.at(s)) / f32::from(KNOB_FULL);
                return Some((share * last as f32).round() as usize);
            }
            Self::Panel(s) if rests != control.stops.len() => {
                return Some(usize::from(p.panel.at(s)).min(last));
            }
            Self::Panel(s) if self.starts().is_none() => {
                let at = Some(p.panel.at(s));
                let stop = control.stops.iter().position(|(n, _)| s.at_stop(n) == at);
                return Some(stop.unwrap_or(0));
            }
            _ => {}
        }
        if let Some(on) = self.is_on(p) {
            let names: &[&str] = if on { &ON } else { &OFF };
            return Some(named(control, names).unwrap_or(if on { last } else { 0 }));
        }
        let (names, order): (&[&str], usize) = match self {
            Self::Weapon if !control.spring_back => match p.weapon {
                HudMode::Nav => (&["nav", "off"], 0),
                HudMode::Gun => (&["gun"], 1),
                HudMode::Aim9 => (&["aim9", "aim-9", "srm"], 2),
                HudMode::Aim120 => (&["aim120", "aim-120", "mrm"], 3),
                HudMode::Bomb => (&["bomb", "ccip"], 4),
            },
            _ => return None,
        };
        Some(named(control, names).unwrap_or(order.min(last)))
    }
}

/// Moves a switch of the simulation to a rest of its control, of `rests`.
pub fn set_rest(s: Switch, control: &Control, (rest, rests): (usize, usize), panel: &mut Panel) {
    if s.is_knob() {
        let share = rest as f32 / (rests - 1) as f32;
        panel.set(s, (share * f32::from(KNOB_FULL)).round() as u8);
    } else if rests != control.stops.len() {
        panel.set(s, rest as u8);
    } else if let Some(at) = s.at_stop(&control.stops[rest].0) {
        panel.set(s, at);
    }
}

/// The first stop of `control` with one of these names.
fn named(control: &Control, names: &[&str]) -> Option<usize> {
    control
        .stops
        .iter()
        .position(|(name, _)| names.iter().any(|n| name.eq_ignore_ascii_case(n)))
}
