//! Player settings, saved in `settings.ron` in the config folder.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sortie_assets::liveries::STANDARD;
use sortie_audio::AudioLevels;
use sortie_render::QualityTier;
use sortie_render::hud::{GunSightMode, HudStyle as RenderHudStyle, HudUnits};
use sortie_render::hud_glass::HudGlass;

use sortie_core::sky_effects::SkyEffects;
use sortie_core::sky_state::{DEFAULT_SKY, Weather};
use sortie_sim::systems::{Failures, Handling};
use sortie_sim::wind::WindLevel;

use crate::online::OnlineSettings;
use crate::pilot::{AutoLook, HeadFeel, LookSettings};
use crate::start_place::StartPlace;
use crate::steering::MouseSteering;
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

/// Vapour, booms and streaming air.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AirEffects {
    /// Easy to see and hear, whatever the weather.
    #[default]
    Vivid,
    /// Only what the moisture of the air and the speed of sound allow.
    Realistic,
}

impl AirEffects {
    pub fn next(self) -> Self {
        match self {
            Self::Vivid => Self::Realistic,
            Self::Realistic => Self::Vivid,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Vivid => "Vivid",
            Self::Realistic => "Realistic",
        }
    }
}

/// How strongly the canopy bends the view and glares in the sun.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CanopyGlass {
    Off,
    #[default]
    Natural,
    Strong,
}

impl CanopyGlass {
    pub const ALL: [Self; 3] = [Self::Off, Self::Natural, Self::Strong];

    /// Strength as the renderer takes it.
    pub fn strength(self) -> f32 {
        match self {
            Self::Off => 0.0,
            Self::Natural => 1.0,
            Self::Strong => 2.2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Natural => "Natural",
            Self::Strong => "Strong",
        }
    }
}

/// The pane of the head-up display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum HudPane {
    #[default]
    Real,
    Clear,
    Off,
}

impl HudPane {
    pub const ALL: [Self; 3] = [Self::Real, Self::Clear, Self::Off];

    pub fn look(self) -> HudGlass {
        match self {
            Self::Real => HudGlass::Real,
            Self::Clear => HudGlass::Clear,
            Self::Off => HudGlass::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Real => "Real",
            Self::Clear => "Clear",
            Self::Off => "Off",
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

/// Style of the air-to-air gunsight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GunSight {
    /// Lead aim circle ahead of the locked target.
    #[default]
    Lead,
    /// Real F-16 LCOS pipper and full EEGS funnel.
    Lcos,
}

impl GunSight {
    pub fn next(self) -> Self {
        match self {
            Self::Lead => Self::Lcos,
            Self::Lcos => Self::Lead,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Lead => "Lead pipper",
            Self::Lcos => "Real LCOS",
        }
    }

    /// The HUD's name for it.
    pub fn hud(self) -> GunSightMode {
        match self {
            Self::Lead => GunSightMode::Lead,
            Self::Lcos => GunSightMode::Lcos,
        }
    }
}

/// Amount of tactical guidance shown on the HUD.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum HudStyle {
    /// A few lines in a corner and the marks one aims with.
    #[default]
    Simple,
    /// Unlocked radar contacts, plain weapon names, cues and hit feedback.
    Tactical,
    /// Authentic minimalist F-16 HUD.
    Minimal,
}

impl HudStyle {
    pub fn next(self) -> Self {
        match self {
            Self::Simple => Self::Tactical,
            Self::Tactical => Self::Minimal,
            Self::Minimal => Self::Simple,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Simple => "Simple",
            Self::Tactical => "Tactical",
            Self::Minimal => "Minimal real",
        }
    }

    /// The HUD's name for it.
    pub fn hud(self) -> RenderHudStyle {
        match self {
            Self::Simple => RenderHudStyle::Simple,
            Self::Tactical => RenderHudStyle::Tactical,
            Self::Minimal => RenderHudStyle::Minimal,
        }
    }
}

/// The pilot in the cockpit: the Pilot page.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PilotSettings {
    pub auto_look: AutoLook,
    /// How far towards the target the head turns.
    pub strength_percent: u8,
    /// 100 is normal, up to 200.
    pub turn_speed_percent: u8,
    /// Farthest it turns to the side, degrees.
    pub widest_deg: u8,
    /// Tenths of a second after the player's own look.
    pub return_ds: u8,
    pub at_missiles: bool,
    pub at_bandits: bool,
    pub at_warnings: bool,
    pub at_turns: bool,
    pub at_runway: bool,
    pub at_instruments: bool,
    pub head_movement_percent: u8,
    pub horizon_tilt_percent: u8,
    /// Grey-out, blackout and red-out.
    pub g_vision: bool,
    /// The scene before a crash that cannot be prevented, and the dark after it.
    pub last_seconds: bool,
    pub show_body: bool,
    /// What the mouse does outside free look.
    pub mouse_steering: MouseSteering,
    /// Speed of the mouse when it steers, 100 is normal.
    pub mouse_steer_percent: u8,
    /// Mouse forward steers down, or pulls the virtual stick.
    pub mouse_steer_inverted: bool,
    /// The circle or stick goes back to the middle while the mouse rests.
    pub mouse_self_centre: bool,
    /// How much the air moves.
    pub wind: WindLevel,
    /// Speed of the mouse in free look, 100 is normal.
    pub mouse_look_percent: u8,
    /// Mouse forward looks down.
    pub mouse_look_inverted: bool,
}

impl Default for PilotSettings {
    fn default() -> Self {
        Self {
            auto_look: AutoLook::default(),
            strength_percent: 100,
            turn_speed_percent: 100,
            widest_deg: 150,
            return_ds: 20,
            at_missiles: true,
            at_bandits: true,
            at_warnings: true,
            at_turns: true,
            at_runway: true,
            at_instruments: true,
            head_movement_percent: 100,
            horizon_tilt_percent: 100,
            g_vision: true,
            last_seconds: true,
            show_body: true,
            mouse_steering: MouseSteering::default(),
            mouse_steer_percent: 100,
            mouse_steer_inverted: false,
            mouse_self_centre: true,
            wind: WindLevel::default(),
            mouse_look_percent: 100,
            mouse_look_inverted: false,
        }
    }
}

impl PilotSettings {
    pub const TURN_SPEED: (u8, u8) = (40, 200);
    pub const WIDEST_DEG: (u8, u8) = (40, 155);
    pub const RETURN_DS: (u8, u8) = (5, 100);
    pub const MOUSE_LOOK: (u8, u8) = (20, 250);

    fn clamped(self) -> Self {
        let within = |v: u8, (lo, hi): (u8, u8)| v.clamp(lo, hi);
        Self {
            strength_percent: self.strength_percent.min(100),
            turn_speed_percent: within(self.turn_speed_percent, Self::TURN_SPEED),
            widest_deg: within(self.widest_deg, Self::WIDEST_DEG),
            return_ds: within(self.return_ds, Self::RETURN_DS),
            mouse_steer_percent: within(self.mouse_steer_percent, Self::MOUSE_LOOK),
            mouse_look_percent: within(self.mouse_look_percent, Self::MOUSE_LOOK),
            head_movement_percent: self.head_movement_percent.min(100),
            horizon_tilt_percent: self.horizon_tilt_percent.min(100),
            ..self
        }
    }

    pub fn look(&self) -> LookSettings {
        LookSettings {
            mode: self.auto_look,
            strength: f32::from(self.strength_percent) / 100.0,
            widest_rad: f32::from(self.widest_deg).to_radians(),
            return_s: f32::from(self.return_ds) / 10.0,
            missiles: self.at_missiles,
            bandits: self.at_bandits,
            warnings: self.at_warnings,
            turns: self.at_turns,
            runway: self.at_runway,
            instruments: self.at_instruments,
        }
    }

    /// Speed of the mouse in free look, sideways and up.
    pub fn mouse(&self) -> [f32; 2] {
        both_ways(self.mouse_look_percent, self.mouse_look_inverted)
    }

    /// Speed of the mouse when it steers, sideways and up.
    pub fn steer_speed(&self) -> [f32; 2] {
        both_ways(self.mouse_steer_percent, self.mouse_steer_inverted)
    }

    /// How the head moves; `shake` comes from the Interface page.
    pub fn feel(&self, shake: f32) -> HeadFeel {
        HeadFeel {
            movement: f32::from(self.head_movement_percent) / 100.0,
            tilt: f32::from(self.horizon_tilt_percent) / 100.0,
            shake,
            turn_speed: f32::from(self.turn_speed_percent) / 100.0,
            still: self.auto_look == AutoLook::Off,
        }
    }
}

/// Mouse speed sideways and up; inverted turns the second round.
fn both_ways(percent: u8, inverted: bool) -> [f32; 2] {
    let speed = f32::from(percent) / 100.0;
    [speed, if inverted { -speed } else { speed }]
}

/// The flight that "Fly again" repeats.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LastFlight {
    /// Mission id.
    Mission(String),
    /// Free flight over a map.
    Free {
        map: String,
        /// Older files do not have it.
        #[serde(default)]
        start: StartPlace,
    },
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
    /// Show flights as a film camera would see them.
    pub cinema: bool,
    /// Maps whose pack is switched off.
    pub packs_off: Vec<String>,
    /// Say in the menu that a map has a pack to download.
    pub pack_hint: bool,
    /// Ask once at startup whether a newer version of Sortie is out.
    pub check_updates: bool,
    pub air_effects: AirEffects,
    pub canopy_glass: CanopyGlass,
    pub hud_glass: HudPane,
    pub sky_effects: SkyEffects,
    /// Most frames per second; `None` for no limit.
    pub fps_limit: Option<u16>,
    pub fullscreen: bool,
    pub vsync: bool,
    pub show_fps: bool,
    pub master_percent: u8,
    pub engine_percent: u8,
    pub weapons_percent: u8,
    pub warnings_percent: u8,
    /// The pilot's own breath, heart and G-suit.
    pub pilot_percent: u8,
    /// Spoken radio calls and their subtitles.
    pub radio_calls: bool,
    pub radio_percent: u8,
    pub units: Units,
    pub hud_brightness_percent: u8,
    pub gun_sight: GunSight,
    pub hud_style: HudStyle,
    /// Block AIM-9 launch unless the IR seeker has a real lock.
    pub require_missile_lock: bool,
    pub night_cards: bool,
    pub flight_hints: bool,
    /// Show the film that a mission has, once in each flight.
    pub mission_film: bool,
    /// Line on the ground from the jet to the runway.
    pub taxi_line: bool,
    /// Who works the switches that the pilot leaves alone.
    pub cockpit_systems: Handling,
    /// How often parts of the jet break by themselves.
    pub random_failures: Failures,
    /// How strongly the view reacts to speed and G, percent; 0 is rigid.
    pub camera_shake_percent: u8,
    pub pilot: PilotSettings,
    pub online: OnlineSettings,
    /// Day of free flight: a file name in `data/sky/`, without its ending.
    pub free_sky: String,
    pub free_weather: Weather,
    pub last_flight: Option<LastFlight>,
    /// Folder name of the jet, one of [`crate::jets::JETS`].
    pub aircraft: String,
    /// Loadout id from the aircraft's `stores.ron`.
    pub loadout: String,
    /// Livery id by jet, from its `liveries.ron`. A jet that is not here wears
    /// the standard paint.
    pub liveries: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            quality: Quality::Automatic,
            resolution_percent: None,
            motion_blur: MotionBlur::default(),
            cinema: false,
            packs_off: Vec::new(),
            pack_hint: true,
            check_updates: true,
            air_effects: AirEffects::default(),
            canopy_glass: CanopyGlass::default(),
            hud_glass: HudPane::default(),
            sky_effects: SkyEffects::default(),
            fps_limit: None,
            fullscreen: false,
            vsync: true,
            show_fps: cfg!(target_os = "android"),
            master_percent: 100,
            engine_percent: 100,
            weapons_percent: 100,
            warnings_percent: 100,
            pilot_percent: 70,
            radio_calls: true,
            radio_percent: 100,
            units: Units::Metric,
            hud_brightness_percent: 100,
            gun_sight: GunSight::default(),
            hud_style: HudStyle::default(),
            require_missile_lock: true,
            night_cards: false,
            flight_hints: true,
            mission_film: true,
            taxi_line: true,
            cockpit_systems: Handling::default(),
            random_failures: Failures::default(),
            camera_shake_percent: 100,
            pilot: PilotSettings::default(),
            online: OnlineSettings::default(),
            free_sky: DEFAULT_SKY.to_owned(),
            free_weather: Weather::default(),
            last_flight: None,
            aircraft: crate::jets::DEFAULT_JET.to_owned(),
            loadout: "dogfight".to_owned(),
            liveries: BTreeMap::new(),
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

    /// The livery chosen for a jet.
    pub fn livery(&self, jet: &str) -> &str {
        self.liveries.get(jet).map_or(STANDARD, String::as_str)
    }

    fn clamped(mut self) -> Self {
        self.resolution_percent = self
            .resolution_percent
            .map(|p| p.clamp(Self::MIN_RESOLUTION, 100));
        self.fps_limit = self.fps_limit.map(|l| l.clamp(20, 1000));
        self.pilot = self.pilot.clamped();
        self.hud_brightness_percent = self.hud_brightness_percent.clamp(Self::MIN_HUD, 100);
        for v in [
            &mut self.master_percent,
            &mut self.engine_percent,
            &mut self.weapons_percent,
            &mut self.warnings_percent,
            &mut self.pilot_percent,
            &mut self.radio_percent,
            &mut self.camera_shake_percent,
        ] {
            *v = (*v).min(100);
        }
        if !crate::jets::JETS.contains(&self.aircraft.as_str()) {
            self.aircraft = crate::jets::DEFAULT_JET.to_owned();
        }
        self
    }

    /// Puts the Graphics page back to its defaults.
    pub fn reset_graphics(&mut self) {
        let d = Self::default();
        self.quality = d.quality;
        self.resolution_percent = d.resolution_percent;
        self.motion_blur = d.motion_blur;
        self.cinema = d.cinema;
        self.air_effects = d.air_effects;
        self.canopy_glass = d.canopy_glass;
        self.hud_glass = d.hud_glass;
        self.sky_effects = d.sky_effects;
        self.fps_limit = d.fps_limit;
        self.fullscreen = d.fullscreen;
        self.vsync = d.vsync;
        self.show_fps = d.show_fps;
    }

    /// Volumes as the mixer takes them.
    pub fn audio_levels(&self) -> AudioLevels {
        let f = |p: u8| {
            let s = f32::from(p.min(100)) / 100.0;
            s * s
        };
        AudioLevels {
            master: f(self.master_percent),
            engine: f(self.engine_percent),
            weapons: f(self.weapons_percent),
            warnings: f(self.warnings_percent),
            pilot: f(self.pilot_percent),
            radio: f(self.radio_percent),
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
                map: "nordland".to_owned(),
                start: StartPlace::Parked,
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
            "(pilot: (auto_look: Always, turn_speed_percent: 5), engine_percent: 180, hud_brightness_percent: 3, resolution_percent: Some(10), fps_limit: Some(3))",
        )
        .expect("write");
        let s = Settings::load(&dir);
        assert_eq!(s.engine_percent, 100);
        assert_eq!(s.hud_brightness_percent, Settings::MIN_HUD);
        assert_eq!(s.resolution_percent, Some(Settings::MIN_RESOLUTION));
        assert_eq!(s.fps_limit, Some(20));
        assert!(s.vsync);
        assert_eq!(s.pilot.auto_look, AutoLook::Always);
        assert_eq!(s.pilot.turn_speed_percent, PilotSettings::TURN_SPEED.0);
        assert!(s.pilot.show_body, "fields that are not in the file");
        assert_eq!(s.gun_sight, GunSight::Lead);
        assert_eq!(s.hud_style, HudStyle::Simple);
        assert!(s.require_missile_lock);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn combat_interface_settings_round_trip() {
        let dir = temp("combat-interface");
        let s = Settings {
            gun_sight: GunSight::Lcos,
            hud_style: HudStyle::Minimal,
            require_missile_lock: false,
            ..Settings::default()
        };
        s.save(&dir);
        assert_eq!(Settings::load(&dir), s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn audio_levels_use_quadratic_taper() {
        let s = Settings {
            master_percent: 0,
            engine_percent: 50,
            weapons_percent: 100,
            warnings_percent: 50,
            pilot_percent: 0,
            radio_percent: 100,
            ..Settings::default()
        };
        let l = s.audio_levels();
        assert_eq!(l.master, 0.0);
        assert!((l.engine - 0.25).abs() < 1e-6);
        assert_eq!(l.weapons, 1.0);
        assert!((l.warnings - 0.25).abs() < 1e-6);
        assert_eq!(l.pilot, 0.0);
        assert_eq!(l.radio, 1.0);
    }

    #[test]
    fn hidden_or_unknown_aircraft_in_saved_settings_falls_back_to_f16c() {
        let dir = temp("hidden-aircraft");
        std::fs::create_dir_all(&dir).expect("dir");
        for id in ["b52h", "b1b", "b2a", "f99"] {
            std::fs::write(
                dir.join(FILE),
                format!(r#"(aircraft: "{id}", units: Aviation)"#),
            )
            .expect("write");
            let s = Settings::load(&dir);
            assert_eq!(s.aircraft, crate::jets::DEFAULT_JET, "{id}");
            assert_eq!(s.units, Units::Aviation, "{id} keeps other settings");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_0_9_1_and_minimal_settings_load_without_reset() {
        let dir = temp("legacy-091");
        std::fs::create_dir_all(&dir).expect("dir");

        // Pre-0.9.1 / 0.9.1-style file: omits newer fields (radio_calls,
        // cockpit_systems, random_failures), omits `start` on LastFlight::Free,
        // references a retired bomber aircraft, and includes an unknown future field.
        let legacy = r#"(
            quality: High,
            units: Aviation,
            engine_percent: 65,
            sky_effects: (shafts: false),
            pilot: (auto_look: Always, wind: Strong),
            online: (name: "Maverick", map: "nordland", mode: Teams),
            last_flight: Some(Free(map: "sierra")),
            aircraft: "b52h",
            loadout: "bomb_run",
            liveries: {
                "b52h": "sac",
                "f16c": "aggressor",
            },
            skip_song: true,
            unknown_legacy_option: 42,
        )"#;
        std::fs::write(dir.join(FILE), legacy).expect("write");

        let s = Settings::load(&dir);
        assert!(!dir.join("settings.ron.bad").exists());
        assert_eq!(s.quality, Quality::High);
        assert_eq!(s.units, Units::Aviation);
        assert_eq!(s.engine_percent, 65);
        assert!(!s.sky_effects.shafts);
        assert!(s.sky_effects.contrails);
        assert_eq!(s.pilot.auto_look, AutoLook::Always);
        assert_eq!(s.pilot.wind, WindLevel::Strong);
        assert_eq!(s.online.name, "Maverick");
        assert_eq!(s.online.map, "nordland");
        assert_eq!(
            s.last_flight,
            Some(LastFlight::Free {
                map: "sierra".to_owned(),
                start: StartPlace::Air,
            })
        );
        assert_eq!(s.aircraft, crate::jets::DEFAULT_JET);
        assert_eq!(s.livery("f16c"), "aggressor");
        assert!(s.radio_calls);
        assert_eq!(s.cockpit_systems, Handling::default());
        assert_eq!(s.random_failures, Failures::default());

        // Minimal empty RON file loads cleanly with all defaults.
        std::fs::write(dir.join(FILE), "()").expect("write empty");
        assert_eq!(Settings::load(&dir), Settings::default());
        assert!(!dir.join("settings.ron.bad").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
