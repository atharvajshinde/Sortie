//! Player settings, saved in `settings.ron` in the config folder.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sortie_audio::AudioLevels;
use sortie_render::QualityTier;
use sortie_render::hud::HudUnits;

use crate::store;

const FILE: &str = "settings.ron";

/// Which quality tier to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Quality {
    /// Chosen for the graphics card.
    #[default]
    Automatic,
    Low,
    Medium,
    High,
}

impl Quality {
    pub const ALL: [Self; 4] = [Self::Automatic, Self::Low, Self::Medium, Self::High];

    /// The tier it stands for, if it is not automatic.
    pub fn tier(self) -> Option<QualityTier> {
        match self {
            Self::Automatic => None,
            Self::Low => Some(QualityTier::Potato),
            Self::Medium => Some(QualityTier::Medium),
            Self::High => Some(QualityTier::High),
        }
    }
}

/// Name of a tier in the menus.
pub fn tier_label(tier: QualityTier) -> &'static str {
    match tier {
        QualityTier::Potato => "Low",
        QualityTier::Medium => "Medium",
        QualityTier::High => "High",
    }
}

/// How strong motion blur is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MotionBlur {
    Off,
    #[default]
    Light,
    Full,
}

impl MotionBlur {
    pub const ALL: [Self; 3] = [Self::Off, Self::Light, Self::Full];

    /// Part of each frame the shutter stays open.
    pub fn shutter(self) -> f32 {
        match self {
            Self::Off => 0.0,
            Self::Light => 0.25,
            Self::Full => 0.5,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Light => "Light",
            Self::Full => "Full",
        }
    }
}

/// Units shown in flight and in the menus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Units {
    #[default]
    Metric,
    Aviation,
}

impl Units {
    /// The HUD's name for them.
    pub fn hud(self) -> HudUnits {
        match self {
            Self::Metric => HudUnits::Metric,
            Self::Aviation => HudUnits::Aviation,
        }
    }

    /// Altitude or height, e.g. `2800 m` or `9190 ft`.
    pub fn altitude(self, m: f64) -> String {
        match self {
            Self::Metric => format!("{m:.0} m"),
            Self::Aviation => format!("{:.0} ft", (m / 0.3048 / 10.0).round() * 10.0),
        }
    }

    /// Distance over the ground.
    pub fn distance(self, m: f64) -> String {
        match self {
            Self::Metric => format!("{:.1} km", m / 1000.0),
            Self::Aviation => format!("{:.1} nm", m / 1852.0),
        }
    }

    /// Mass, mostly fuel.
    pub fn mass(self, kg: f64) -> String {
        match self {
            Self::Metric => format!("{kg:.0} kg"),
            Self::Aviation => format!("{:.0} lb", kg / 0.453_592_37),
        }
    }
}

/// The flight that "Fly again" repeats.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LastFlight {
    /// Mission id.
    Mission(String),
    /// Free flight over a map.
    Free { map: String, runway: bool },
}

/// Everything on the Settings pages except controls and music, which have
/// their own files.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub quality: Quality,
    /// 3D resolution in percent; `None` adapts it on Low quality and is full
    /// on the others.
    pub resolution_percent: Option<u8>,
    pub motion_blur: MotionBlur,
    /// Most frames per second; `None` for no limit.
    pub fps_limit: Option<u16>,
    pub fullscreen: bool,
    pub vsync: bool,
    pub show_fps: bool,
    pub master_percent: u8,
    pub engine_percent: u8,
    pub weapons_percent: u8,
    pub warnings_percent: u8,
    pub units: Units,
    pub hud_brightness_percent: u8,
    pub night_cards: bool,
    pub flight_hints: bool,
    /// How strongly the view reacts to speed and G, percent; 0 is rigid.
    pub camera_shake_percent: u8,
    pub last_flight: Option<LastFlight>,
    /// Loadout id from the aircraft's `stores.ron`.
    pub loadout: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            quality: Quality::Automatic,
            resolution_percent: None,
            motion_blur: MotionBlur::default(),
            fps_limit: None,
            fullscreen: false,
            vsync: true,
            show_fps: false,
            master_percent: 100,
            engine_percent: 100,
            weapons_percent: 100,
            warnings_percent: 100,
            units: Units::Metric,
            hud_brightness_percent: 100,
            night_cards: false,
            flight_hints: true,
            camera_shake_percent: 100,
            last_flight: None,
            loadout: "dogfight".to_owned(),
        }
    }
}

impl Settings {
    /// Lowest 3D resolution offered, percent.
    pub const MIN_RESOLUTION: u8 = 40;
    /// Frame rate limits offered. The file may hold any other from 20 up.
    pub const FPS_LIMITS: [u16; 11] = [30, 40, 50, 60, 75, 90, 100, 120, 144, 165, 240];
    /// Lowest HUD brightness offered, percent: still readable by day.
    pub const MIN_HUD: u8 = 40;

    /// Loads the settings saved in `config_dir`.
    pub fn load(config_dir: &Path) -> Self {
        store::load::<Self>(&Self::path(config_dir)).clamped()
    }

    /// Saves them there.
    pub fn save(&self, config_dir: &Path) {
        store::save(&Self::path(config_dir), self);
    }

    fn path(config_dir: &Path) -> PathBuf {
        config_dir.join(FILE)
    }

    fn clamped(mut self) -> Self {
        self.resolution_percent = self
            .resolution_percent
            .map(|p| p.clamp(Self::MIN_RESOLUTION, 100));
        self.fps_limit = self.fps_limit.map(|l| l.clamp(20, 1000));
        self.hud_brightness_percent = self.hud_brightness_percent.clamp(Self::MIN_HUD, 100);
        for v in [
            &mut self.master_percent,
            &mut self.engine_percent,
            &mut self.weapons_percent,
            &mut self.warnings_percent,
            &mut self.camera_shake_percent,
        ] {
            *v = (*v).min(100);
        }
        self
    }

    /// Puts the Graphics page back to its defaults.
    pub fn reset_graphics(&mut self) {
        let d = Self::default();
        self.quality = d.quality;
        self.resolution_percent = d.resolution_percent;
        self.motion_blur = d.motion_blur;
        self.fps_limit = d.fps_limit;
        self.fullscreen = d.fullscreen;
        self.vsync = d.vsync;
        self.show_fps = d.show_fps;
    }

    /// Volumes as the mixer takes them.
    pub fn audio_levels(&self) -> AudioLevels {
        let f = |p: u8| f32::from(p) / 100.0;
        AudioLevels {
            master: f(self.master_percent),
            engine: f(self.engine_percent),
            weapons: f(self.weapons_percent),
            warnings: f(self.warnings_percent),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sortie-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn settings_survive_a_restart() {
        let dir = temp("settings");
        let s = Settings {
            quality: Quality::High,
            units: Units::Aviation,
            engine_percent: 35,
            last_flight: Some(LastFlight::Free {
                map: "vale".to_owned(),
                runway: false,
            }),
            ..Settings::default()
        };
        s.save(&dir);
        assert_eq!(Settings::load(&dir), s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_file_gives_defaults_and_is_kept() {
        let dir = temp("damaged");
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join(FILE), "(quality: Hi").expect("write");
        assert_eq!(Settings::load(&dir), Settings::default());
        assert!(dir.join("settings.ron.bad").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_and_out_of_range_fields_are_repaired() {
        let dir = temp("partial");
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(
            dir.join(FILE),
            "(engine_percent: 180, hud_brightness_percent: 3, resolution_percent: Some(10), fps_limit: Some(3))",
        )
        .expect("write");
        let s = Settings::load(&dir);
        assert_eq!(s.engine_percent, 100);
        assert_eq!(s.hud_brightness_percent, Settings::MIN_HUD);
        assert_eq!(s.resolution_percent, Some(Settings::MIN_RESOLUTION));
        assert_eq!(s.fps_limit, Some(20));
        assert!(s.vsync);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
