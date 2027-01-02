//! Avionics snapshot shown by the 3D cockpit (dials, MFDs, RWR, DED, lamps).
//!
//! This is the boundary between the game (which fills it from the simulation
//! and combat systems) and the cockpit renderer (which only reads it). Lists are
//! fixed-size so a snapshot is `Copy` and building one never allocates.

pub use sortie_assets::displays::{BUTTONS, DisplayPage, SCREENS};

use sortie_core::stores::{MissileMake, StoreKind};

use crate::camera::CameraBasis;

/// Most radar contacts shown at once.
pub const MAX_CONTACTS: usize = 12;
/// Most RWR threats shown at once.
pub const MAX_THREATS: usize = 8;

/// The most engines an aircraft has.
pub const MOST_ENGINES: usize = 8;

/// Engine readings for the right-hand gauges.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EngineReadout {
    /// Core rotor speed as a fraction of maximum (`1.0` = 100% RPM).
    pub rpm_frac: f32,
    /// Exhaust gas temperature in degrees Celsius.
    pub egt_c: f32,
    /// Exhaust nozzle opening `0.0..=1.0`.
    pub nozzle_open: f32,
    /// Fuel flow in kg/s.
    pub fuel_flow_kg_s: f32,
    /// Afterburner, `0.0..=1.0`.
    pub afterburner: f32,
    /// True while the engine is running.
    pub running: bool,
    /// It stands still or is badly hurt.
    pub failed: bool,
    /// It burns where it should not.
    pub on_fire: bool,
    /// The starter turns it.
    pub starting: bool,
    /// Its start hangs.
    pub hung: bool,
}

/// One aircraft seen by the player's radar.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RadarContact {
    /// Bearing from the nose in radians (`+` right).
    pub azimuth_rad: f32,
    /// Elevation from the nose in radians (`+` up).
    pub elevation_rad: f32,
    /// Slant range in metres.
    pub range_m: f32,
    /// Closing speed in m/s (`+` = getting closer).
    pub closure_mps: f32,
    /// True for the locked target.
    pub locked: bool,
    /// True if identified as friendly.
    pub friendly: bool,
    /// Its noise hides how far it is.
    pub jammed: bool,
    /// Out of sight, and shown where it should be.
    pub remembered: bool,
    /// Seen by another jet of the flight and not by the own radar.
    pub linked: bool,
}

/// How dangerous an RWR threat is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThreatLevel {
    /// Radar is searching.
    #[default]
    Search,
    /// Radar is tracking the player.
    Track,
    /// A missile is in the air.
    Launch,
}

/// One emitter heard by the radar warning receiver.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RwrThreat {
    /// Bearing from the nose in radians (`+` right).
    pub azimuth_rad: f32,
    /// Signal strength `0.0..=1.0`; stronger is drawn nearer the centre.
    pub strength: f32,
    /// Threat level.
    pub level: ThreatLevel,
    /// Two letters that say what it is.
    pub symbol: TextLine<2>,
}

/// Most ships and vehicles that a radar shows on the ground.
pub const MOST_MOVING: usize = 16;

/// What the radar does.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RadarReadout {
    /// Its mode, or why it sees nothing.
    pub state: TextLine<12>,
    /// It sends and sees.
    pub works: bool,
    /// It paints the ground.
    pub maps: bool,
    /// Half the width of its search, radians.
    pub half_width_rad: f32,
    /// How high it looks, degrees above the horizon.
    pub tilt_deg: f32,
    /// Where its beam is, `-1.0..=1.0` of its width; `None` without a moving
    /// antenna.
    pub beam: Option<f32>,
    /// What moves on the ground: bearing from the nose, radians, and distance,
    /// m.
    pub moving: [Option<[f32; 2]>; MOST_MOVING],
}

/// What protects the jet.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DefenceReadout {
    /// What the dispenser does, and how much leaves it at once.
    pub dispenser: TextLine<12>,
    /// What the jammer does; empty for a jet without one.
    pub jammer: TextLine<10>,
    /// Symbols that cover each other are moved apart.
    pub apart: bool,
}

/// Where a camera of the jet looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraLook {
    /// Its axes in the world.
    pub basis: CameraBasis,
    /// Angle from the top to the bottom of its picture, radians.
    pub fov_rad: f32,
    /// Frames from one picture to the next.
    pub every: u8,
}

/// Samples of the recorder that its page shows.
pub const RECORDED: usize = 80;

/// The recorder of a test flight and its link to the ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RecorderReadout {
    pub state: TextLine<10>,
    /// What is measured, and the ends of its scale.
    pub name: TextLine<10>,
    pub scale: [f32; 2],
    /// Oldest first; `None` where nothing was measured.
    pub trace: [Option<f32>; RECORDED],
    /// Marks that the pilot has set.
    pub marks: [bool; RECORDED],
    pub link: TextLine<16>,
    pub link_channel: u8,
}

/// Most marks on the picture of the camera for targets.
pub const MOST_MARKS: usize = 8;

/// The camera for targets.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SensorReadout {
    /// Why there is no picture; empty while there is one.
    pub state: TextLine<14>,
    /// What it looks at.
    pub name: TextLine<12>,
    /// It follows that.
    pub tracks: bool,
    /// Distance that the laser has measured, m.
    pub laser_m: Option<f32>,
    /// Direction from the nose, degrees right and up.
    pub off_deg: [f32; 2],
    /// Angle across the picture, degrees.
    pub fov_deg: f32,
    /// Difference between dark and bright, and brightness, `0.0..=1.0`.
    pub gain: f32,
    pub level: f32,
    /// Bright is shown dark.
    pub inverted: bool,
    /// Ships, vehicles and jets in the picture, `0.0..1.0` across and down.
    pub marks: [Option<[f32; 2]>; MOST_MARKS],
    /// It looks at the jet itself, without a laser.
    pub onboard: bool,
}

/// Weapon selected on the stick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SelectedWeapon {
    /// Nothing selected (navigation mode).
    #[default]
    None,
    /// M61A1 cannon.
    Gun,
    /// AIM-9 infrared missile.
    Aim9,
    /// AIM-120 radar missile.
    Aim120,
    /// Mk 82 bomb.
    Bomb,
}

/// Weapon state for the stores page.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StoresReadout {
    /// Master arm switch.
    pub master_arm: bool,
    /// Selected weapon.
    pub selected: SelectedWeapon,
    /// Cannon rounds left.
    pub gun_rounds: u16,
    /// Whose missiles the jet has, for their names.
    pub missiles: MissileMake,
    /// AIM-9 missiles left.
    pub aim9_count: u8,
    /// AIM-9s at the start of the sortie.
    pub aim9_carried: u8,
    /// AIM-120 missiles left.
    pub aim120_count: u8,
    /// AIM-120s at the start of the sortie.
    pub aim120_carried: u8,
    /// Mk 82 bombs left.
    pub bombs: u8,
    /// True when the selected missile has a target to go for.
    pub seeker_lock: bool,
    /// Flares left.
    pub flares: u16,
    /// Chaff bundles left.
    pub chaff: u16,
    /// What hangs where, in the order of the slots.
    pub stations: [Option<StationMark>; MOST_STATIONS],
    /// Stores and gun have power.
    pub powered: bool,
    /// How cold the seekers of the AIM-9s are and how ready the AIM-120s,
    /// `0.0..=1.0`.
    pub cooled: f32,
    pub warmed: f32,
    /// Which stores a jettison takes, besides chosen stations.
    pub jettison: TextLine<8>,
    /// Number, spacing, fuse and release of the bombs.
    pub bomb_lines: [TextLine<12>; 4],
    /// Doors of the bays are kept shut.
    pub doors_shut: bool,
}

/// Most stores on one jet that the page shows.
pub const MOST_STATIONS: usize = 12;

/// One store on the page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StationMark {
    /// Place to the right of the middle, m.
    pub lateral_m: f32,
    pub kind: StoreKind,
    pub loaded: bool,
    /// Its hook has not opened.
    pub hung: bool,
    /// A jettison takes it.
    pub chosen: bool,
}

/// Warning and caution lamps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WarningLamps {
    /// Red master warning / amber master caution on the glare shield.
    pub master_caution: bool,
    /// Engine fire.
    pub engine_fire: bool,
    /// Engine failure or flame-out.
    pub engine_fail: bool,
    /// Low fuel.
    pub fuel_low: bool,
    /// Flight-control fault or degraded law.
    pub flcs_fault: bool,
    /// Stall or high-AoA warning.
    pub stall: bool,
    /// Something inside the jet is broken: generators and battery, oil or a
    /// pump, a box of electronics, the main computer, radios, cabin air, what
    /// holds the stores, wheels or flaps, brakes.
    pub electrics: bool,
    pub oil: bool,
    pub avionics: bool,
    pub computer: bool,
    pub radios: bool,
    pub cabin: bool,
    pub hooks: bool,
    pub landing: bool,
    pub brakes: bool,
}

/// What has electrical power in the cockpit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PanelPower {
    /// Warning lamps and counters.
    pub lamps: bool,
    /// Gauges with needles.
    pub dials: bool,
    /// Data display and keys below the HUD.
    pub up_front: bool,
    /// The two large screens.
    pub screens: bool,
    /// Head-up display, with the computer that draws it.
    pub hud: bool,
    /// Threat warning.
    pub threats: bool,
    /// Every bus of the jet is fed.
    pub all: bool,
}

impl PanelPower {
    /// Nothing.
    pub const DARK: Self = Self {
        lamps: false,
        dials: false,
        up_front: false,
        screens: false,
        hud: false,
        threats: false,
        all: false,
    };
    /// Lamps, counters and engine gauges, but no screen and no HUD.
    pub const BATTERY: Self = Self {
        lamps: true,
        dials: true,
        ..Self::DARK
    };
    /// Everything.
    pub const FULL: Self = Self {
        lamps: true,
        dials: true,
        up_front: true,
        screens: true,
        hud: true,
        threats: true,
        all: true,
    };
}

impl Default for PanelPower {
    fn default() -> Self {
        Self::FULL
    }
}

/// How far the pilot has turned up what shines by itself, `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Brightness {
    /// The two large screens and the threat warning.
    pub screens: f32,
    /// Data display.
    pub data: f32,
    /// Warning lamps and counters; by day they stay at full.
    pub warnings: f32,
    /// Angle-of-attack lamps.
    pub indexer: f32,
    /// Threat display.
    pub threats: f32,
    /// Counter of the fuel flow.
    pub fuel_flow: f32,
}

impl Default for Brightness {
    fn default() -> Self {
        Self {
            screens: 1.0,
            data: 1.0,
            warnings: 1.0,
            indexer: 1.0,
            threats: 1.0,
            fuel_flow: 1.0,
        }
    }
}

/// What the screens of a jet show that has test gear in the place of radar and
/// weapons.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TestReadout {
    /// Left and right canard, degrees, leading edge up.
    pub canards_deg: [f32; 2],
    /// Left and right nozzle: thrust up or down (positive lifts the nose) and
    /// sideways (positive turns it right), degrees.
    pub nozzles_deg: [[f32; 2]; 2],
    /// Farthest that a nozzle turns, degrees.
    pub nozzle_most_deg: f32,
}

/// How the four rockers round a screen stand, `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tune {
    /// Of the whole screen.
    pub brightness: f32,
    /// Between symbols and background.
    pub contrast: f32,
    /// Brightness of the symbols alone.
    pub symbols: f32,
    /// Strength of the picture behind them.
    pub gain: f32,
}

impl Default for Tune {
    fn default() -> Self {
        Self {
            brightness: 1.0,
            contrast: 0.5,
            symbols: 1.0,
            gain: 0.5,
        }
    }
}

/// One screen with buttons, as the cockpit has it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ScreenView {
    /// What it shows.
    pub page: DisplayPage,
    /// A menu is open instead.
    pub menu: bool,
    /// What stands beside each button; empty where one does nothing.
    pub labels: [TextLine<5>; BUTTONS],
    /// The button whose label has a box.
    pub boxed: Option<u8>,
    /// Range chosen by the pilot, NM.
    pub range_nm: Option<f32>,
    /// Only what is needed.
    pub declutter: bool,
    /// First line of a list.
    pub from: u8,
    /// Its rockers.
    pub tune: Tune,
    /// The pages of a screen that is split into four, and which of them the
    /// buttons work.
    pub parts: Option<([DisplayPage; 4], u8)>,
}

/// A short text, kept in place so that [`AvionicsState`] stays cheap to copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextLine<const N: usize>([u8; N]);

impl<const N: usize> Default for TextLine<N> {
    fn default() -> Self {
        Self([b' '; N])
    }
}

impl<const N: usize> TextLine<N> {
    /// Takes as much of `text` as there is room for.
    pub fn new(text: &str) -> Self {
        let mut line = Self::default();
        for (to, from) in line.0.iter_mut().zip(text.bytes().filter(u8::is_ascii)) {
            *to = from;
        }
        line
    }

    /// The text, without the spaces behind it.
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).unwrap_or_default().trim_end()
    }
}

/// Letters in a line of a list or of the display below the HUD.
const PAGE_WIDTH: usize = 26;

/// Some lines of text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextBlock<const N: usize>([TextLine<PAGE_WIDTH>; N]);

impl<const N: usize> Default for TextBlock<N> {
    fn default() -> Self {
        Self([TextLine::default(); N])
    }
}

impl<const N: usize> TextBlock<N> {
    /// Takes the first `N` lines.
    pub fn new<T: AsRef<str>>(lines: impl IntoIterator<Item = T>) -> Self {
        let mut block = Self::default();
        for (to, from) in block.0.iter_mut().zip(lines) {
            *to = TextLine::new(from.as_ref());
        }
        block
    }

    /// The lines, without the spaces behind them.
    pub fn lines(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(TextLine::as_str)
    }
}

/// The five lines of the display below the HUD.
pub type PageText = TextBlock<5>;
/// What the page with the keys on its glass shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EntryReadout {
    /// What is being set, or all that is set while nothing is.
    pub lines: PageText,
    /// Keys of [`sortie_assets::displays::PAD`] that are lit, one bit each.
    pub lit: u32,
}

/// Most lines of a list on a screen.
pub const LIST: usize = 20;
/// Most tanks and steerpoints that a page shows.
pub const MOST_TANKS: usize = 10;
pub const MOST_POINTS: usize = 16;

/// One fuel tank.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TankReadout {
    /// Its name.
    pub name: TextLine<10>,
    /// Fuel in it, and when it is full.
    pub kg: f32,
    pub full_kg: f32,
}

/// Where the control surfaces stand, degrees.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SurfaceReadout {
    /// Leading edge, left and right flap, left and right tail.
    pub edges_deg: [f32; 5],
    /// Rudder, positive to the left.
    pub rudder_deg: f32,
    /// Speed brake.
    pub brake_deg: f32,
    /// Trim in pitch, roll and yaw, per cent.
    pub trim: [f32; 3],
}

/// A steerpoint near the jet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointReadout {
    /// Its name.
    pub label: TextLine<6>,
    /// Metres north and east of the jet.
    pub at_m: [f32; 2],
    /// The pilot steers to it.
    pub chosen: bool,
}

/// Navigation round the jet.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SituationReadout {
    /// Steerpoints.
    pub points: [Option<PointReadout>; MOST_POINTS],
    /// Heading and course that the pilot has set, degrees.
    pub heading_set_deg: Option<f32>,
    pub course_deg: Option<f32>,
    /// How far the course is to the right, `-1.0..=1.0`.
    pub deviation: f32,
    /// Way to the TACAN station, degrees, and distance, m.
    pub tacan: Option<(f32, f32)>,
}

/// Cells along each side of [`GroundReadout`].
pub const GROUND_CELLS: usize = 32;

/// Heights of the ground round the jet, with north up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroundReadout {
    /// In steps of 20 m, from the south-west corner north; 0 is water.
    pub cells: [[u16; GROUND_CELLS]; GROUND_CELLS],
    /// Half the width of the square, m.
    pub half_m: f32,
    /// The jet from its middle, metres north and east.
    pub off_m: [f32; 2],
}

/// Metres to one step of [`GroundReadout::cells`].
pub const GROUND_STEP_M: f32 = 20.0;

impl GroundReadout {
    /// Row and column of a place, metres north and east of the middle.
    pub fn cell_at(&self, at_m: [f32; 2]) -> Option<(usize, usize)> {
        let cell = |m: f32| {
            let i = (m + self.half_m) / (2.0 * self.half_m) * GROUND_CELLS as f32;
            (i >= 0.0 && i < GROUND_CELLS as f32).then_some(i as usize)
        };
        Some((cell(at_m[0])?, cell(at_m[1])?))
    }
}

/// The jet's own systems, for their page and their lamps.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SystemsReadout {
    /// Battery switch.
    pub battery: bool,
    /// Charge of the battery, `0.0..=1.0`.
    pub charge: f32,
    /// A generator feeds the jet.
    pub generator: bool,
    /// The emergency power unit runs.
    pub emergency: bool,
    /// Hydraulic pressure, `0.0..=1.0` of normal.
    pub pressure: f32,
    /// Pressure of each system; `None` for those that the jet has not got.
    pub each_pressure: [Option<f32>; 3],
    /// Uses of the brakes left in the accumulator, once it is all they have.
    pub brake_uses: Option<u8>,
    /// A main tyre has burst.
    pub tyre_burst: bool,
    /// The anti-skid is switched off.
    pub anti_skid_off: bool,
    /// The launch bar is out.
    pub launch_bar: bool,
    /// The approach lamps flash and are dark at this moment.
    pub indexer_dark: bool,
    /// Height that the cabin's air is like.
    pub cabin_altitude_m: f32,
    /// Oxygen.
    pub oxygen: OxygenReadout,
    /// Radar and screens shut down in the heat.
    pub too_hot: bool,
    /// Ice at the inlet of an engine.
    pub engine_ice: bool,
    /// The probes are not heated, or iced.
    pub probes_cold: bool,
    /// An engine runs on the backup of its control.
    pub engine_backup: bool,
    /// The compressor of an engine stalls.
    pub engine_stalls: bool,
    /// The fire warning is being tried.
    pub fire_test: bool,
    /// What the flight computer or the autopilot does out of the ordinary, and
    /// whether that is a warning.
    pub controls: Option<(&'static str, bool)>,
    /// The radar altimeter is switched off.
    pub radar_altimeter_off: bool,
    /// The limits for heavy stores are set, and there are none.
    pub wrong_category: bool,
    /// Parking brake set.
    pub parking_brake: bool,
    /// Canopy opening, `0.0..=1.0`.
    pub canopy_open: f32,
    /// The tailhook is down.
    pub hook_down: bool,
    /// Fuel in tanks outside, kg; `None` if there are none.
    pub external_fuel_kg: Option<f32>,
    /// Fuel leaves through the dump pipe.
    pub dumping: bool,
    /// Refuelling door or probe, `0.0` shut to `1.0` open.
    pub refuel_door: f32,
}

impl SystemsReadout {
    /// Pressure of the hydraulic system that is worst off.
    pub fn lowest_pressure(&self) -> f32 {
        (self.each_pressure.into_iter().flatten()).fold(self.pressure, f32::min)
    }

    /// The pressure in per cent, for each system where they differ.
    pub(crate) fn pressure_text(&self) -> String {
        if self.lowest_pressure() == self.pressure {
            return format!("{:.0} PCT", self.pressure * 100.0);
        }
        let each = self.each_pressure.iter().flatten();
        let each: Vec<_> = each.map(|p| format!("{:.0}", p * 100.0)).collect();
        each.join("/")
    }
}

/// The pilot's oxygen.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum OxygenReadout {
    /// All is well.
    #[default]
    Normal,
    /// The pilot asks how much is left, `0.0..=1.0`.
    Left(f32),
    /// Only the emergency bottle gives any.
    Emergency,
    /// There is none.
    Failed,
}

/// Everything the cockpit shows beyond [`crate::hud::HudState`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AvionicsState {
    /// Gauges of the only engine, or of a twin's left one.
    pub engine: EngineReadout,
    /// Gauges of the right engine of a twin.
    pub right_engine: Option<EngineReadout>,
    /// Every single engine of an aircraft with more than two, from left to
    /// right. `engine` and `right_engine` are then all those of a wing.
    pub each_engine: [Option<EngineReadout>; MOST_ENGINES],
    /// Radar contacts; empty slots are `None`.
    pub contacts: [Option<RadarContact>; MAX_CONTACTS],
    /// RWR threats; empty slots are `None`.
    pub threats: [Option<RwrThreat>; MAX_THREATS],
    /// Weapons.
    pub stores: StoresReadout,
    /// Warning lamps.
    pub lamps: WarningLamps,
    /// Time since the flight began, in seconds (elapsed-time clock).
    pub elapsed_s: f32,
    /// What has electrical power.
    pub power: PanelPower,
    /// Dimmers.
    pub brightness: Brightness,
    /// How far the screens are with their start-up test, `0.0..1.0`; `None`
    /// once they work.
    pub booting: Option<f32>,
    /// Left, right, threat and lower screen.
    pub screens: [ScreenView; SCREENS],
    /// Fuel tanks.
    pub tanks: [Option<TankReadout>; MOST_TANKS],
    /// Control surfaces.
    pub surfaces: SurfaceReadout,
    /// Steerpoints and beacons.
    pub situation: SituationReadout,
    /// The ground, while a screen shows it.
    pub ground: Option<GroundReadout>,
    /// What is broken. A `!` in front makes a line amber, `>` white, `-` dim.
    pub faults: TextBlock<LIST>,
    /// What to do next, marked in the same way.
    pub checklist: TextBlock<LIST>,
    /// Which devices work, marked in the same way.
    pub self_test: TextBlock<LIST>,
    /// The radar.
    pub radar: RadarReadout,
    /// Dispenser and jammer.
    pub defence: DefenceReadout,
    /// The camera for targets.
    pub sensor: SensorReadout,
    /// The cameras that have to draw a picture now: for targets, and the one
    /// that looks ahead for the HUD.
    pub cameras: [Option<CameraLook>; 2],
    /// Brightness and contrast of the picture on the HUD, `0.0..=1.0`.
    pub hud_picture: [f32; 2],
    /// How far the camera of the helmet brightens the night, `0.0..=1.0`.
    pub night_camera: f32,
    /// Every lamp is lit, to find dead ones.
    pub lamp_test: bool,
    /// Battery, hydraulics, starter and brakes.
    pub systems: SystemsReadout,
    /// The page that the up-front keys have opened.
    pub page: Option<PageText>,
    /// The same for a jet that has its keys on a screen.
    pub entry: EntryReadout,
    /// What the altimeter shows on top of the true height, m.
    pub altimeter_off_m: f32,
    /// How far the knob has moved the ball of the attitude indicator, radians.
    pub ball_off_rad: f32,
    /// Set on a jet without radar and weapons: canards and nozzles take the
    /// page of the weapons.
    pub test: Option<TestReadout>,
    /// Its recorder.
    pub recorder: Option<RecorderReadout>,
}

/// Share of the start-up test after which the HUD comes on.
const HUD_ON: f32 = 0.6;

impl AvionicsState {
    /// The HUD has power and is ready.
    pub fn hud_on(&self) -> bool {
        self.power.hud && self.booting.is_none_or(|b| b >= HUD_ON)
    }
}

impl AvionicsState {
    /// Every engine of the jet, the left one first.
    pub fn engines(&self) -> impl Iterator<Item = &EngineReadout> + Clone {
        std::iter::once(&self.engine).chain(&self.right_engine)
    }

    /// The readings behind the gauges of engine `number`, counted from 1 on the
    /// left.
    pub fn gauges(&self, number: usize) -> &EngineReadout {
        let single = self.each_engine.get(number.saturating_sub(1));
        match (single.and_then(Option::as_ref), &self.right_engine) {
            (Some(e), _) => e,
            (None, Some(right)) if number > 1 => right,
            _ => &self.engine,
        }
    }

    /// `text` after an `L` or an `R` if only one of a twin's engines is meant.
    pub(crate) fn engine_label(&self, text: &str, of: fn(&EngineReadout) -> bool) -> String {
        match self
            .right_engine
            .as_ref()
            .map(|r| (of(&self.engine), of(r)))
        {
            Some((true, false)) => format!("L {text}"),
            Some((false, true)) => format!("R {text}"),
            _ => text.to_owned(),
        }
    }
}
