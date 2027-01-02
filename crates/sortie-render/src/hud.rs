//! Modern tactical fighter Head-Up Display (HUD), drawn via [`crate::overlay::Overlay`].
//!
//! Supports F-16C Block 50 style HUD modes (`NAV`, `EEGS` gunnery, `SRM` AIM-9,
//! `CCIP` bombs)
//! with pitch ladder, artificial horizon, flight-path marker, airspeed/Mach,
//! altitude/AGL, heading compass, AoA, G-load, throttle/afterburner bar,
//! target designator box, EEGS funnel + lead pipper, AIM-9 seeker & DLZ,
//! and advisory warnings in a single batched draw call.

mod cockpit;
mod flight;
mod overlays;
mod primitives;
mod simple;
#[cfg(test)]
mod tests;
mod weapons;

use sortie_core::stores::MissileMake;

use crate::avionics::PageText;

pub use cockpit::draw_cockpit_hud;
pub(crate) use cockpit::draw_picture;
pub use flight::draw_hud;
pub use overlays::{
    draw_flight_panel, draw_gaze, draw_guide, draw_note, draw_steering, draw_taxi_hint,
};

/// Active F-16C HUD master/weapon mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HudMode {
    /// Navigation mode (clean flight symbology + steerpoint cue).
    #[default]
    Nav,
    /// Air-to-air M61A1 gunnery mode (EEGS funnel + LCOS lead pipper).
    Gun,
    /// Air-to-air short-range IR missile mode (AIM-9 seeker + DLZ).
    Aim9,
    /// Radar missile mode (AIM-120 launch zone).
    Aim120,
    /// Bombing mode (continuously computed impact point).
    Bomb,
}

impl HudMode {
    /// Cycles `Nav -> Gun -> Aim9 -> Aim120 -> Bomb -> Nav`, without the last
    /// two if the jet took off without them.
    pub fn next(self, aim120s: bool, bombs: bool) -> Self {
        match self {
            Self::Nav => Self::Gun,
            Self::Gun => Self::Aim9,
            Self::Aim9 if aim120s => Self::Aim120,
            Self::Aim9 | Self::Aim120 if bombs => Self::Bomb,
            Self::Aim9 | Self::Aim120 | Self::Bomb => Self::Nav,
        }
    }

    /// Standard F-16 HUD mode tag.
    pub fn label(self) -> &'static str {
        match self {
            Self::Nav => "NAV",
            Self::Gun => "EEGS",
            Self::Aim9 => "SRM",
            Self::Aim120 => "MRM",
            Self::Bomb => "CCIP",
        }
    }
}

/// Air-to-air gunsight projection mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GunSightMode {
    /// Lead aim circle projected ahead of the locked target.
    #[default]
    Lead,
    /// Real F-16 LCOS pipper and full EEGS funnel.
    Lcos,
}

/// Amount of tactical guidance shown on the HUD.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HudStyle {
    /// A few lines in a corner; on the picture only gun cross, lead mark,
    /// target box and missile warning.
    #[default]
    Simple,
    /// Unlocked radar contacts, plain weapon names, rich cues and hit feedback.
    Tactical,
    /// Authentic minimalist F-16 HUD.
    Minimal,
}

/// Maximum number of unlocked radar contacts shown on the HUD.
pub const MAX_HUD_CONTACTS: usize = 8;

/// Projected screen-space marker for an unlocked radar-detected aircraft.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudRadarContact {
    /// Normalized screen X (`0.0` left .. `1.0` right).
    pub screen_u: f32,
    /// Normalized screen Y (`0.0` top .. `1.0` bottom).
    pub screen_v: f32,
    /// Slant range in metres.
    pub range_m: f32,
    /// True if friendly.
    pub friendly: bool,
}

/// Projected screen-space cue for a real locked target aircraft.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudTargetCue {
    /// Normalized screen X (`0.0` left .. `1.0` right), may lie outside `0..1` if off-HUD.
    pub screen_u: f32,
    /// Normalized screen Y (`0.0` top .. `1.0` bottom).
    pub screen_v: f32,
    /// True if target is in front of the camera (`clip.w > 0`).
    pub in_front: bool,
    /// Slant range in metres.
    pub range_m: f32,
    /// Closing speed in m/s (`+` = closing).
    pub closure_mps: f32,
    /// Off-boresight angle in degrees.
    pub off_boresight_deg: f32,
    /// Where a round fired now passes the target, normalized screen `(u, v)`:
    /// it hits when this mark covers the target.
    pub gun_pipper_uv: Option<[f32; 2]>,
    /// A round fired now hits, and the target is in range.
    pub gun_hits: bool,
    /// True if this target is friendly.
    pub friendly: bool,
    /// Its noise hides how far it is.
    pub jammed: bool,
}

impl HudTargetCue {
    fn range_text(&self, text: impl FnOnce(f32) -> String) -> String {
        if self.jammed {
            "JAM".to_owned()
        } else {
            text(self.range_m)
        }
    }
}

/// Points along each rail of the gunsight funnel.
pub const FUNNEL_POINTS: usize = 16;

/// One pair of points of the gunsight funnel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudFunnelPoint {
    /// Where rounds fired a moment ago are now, normalized screen `(u, v)`.
    pub uv: [f32; 2],
    /// Half the angle that a fighter's wings span at that distance, radians.
    pub half_span_rad: f32,
}

/// How the last bomb did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudBombResult {
    /// Distance to the nearest target in metres, if any was near.
    pub miss_m: Option<f32>,
    /// Targets destroyed.
    pub destroyed: u8,
    /// False if it was dropped too low to arm.
    pub exploded: bool,
}

/// Bombing cue (CCIP mode).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HudBomb {
    /// Bombs left.
    pub count: u8,
    /// Where a bomb dropped now lands, normalized screen `(u, v)`.
    pub impact_uv: Option<[f32; 2]>,
    /// Its time of fall in seconds.
    pub fall_s: f32,
    /// False when it would land before its fuze arms.
    pub arms: bool,
    /// Result of the last bomb, for a few seconds.
    pub result: Option<HudBombResult>,
}

impl HudBombResult {
    fn text(self) -> String {
        match (self.exploded, self.destroyed, self.miss_m) {
            (false, ..) => "TOO LOW: DUD".to_owned(),
            (true, 0, Some(m)) => format!("MISS {m:.0} M"),
            (true, 0, None) => "NO TARGET NEAR".to_owned(),
            (true, n, Some(m)) => format!("HIT ×{n}  {m:.0} M"),
            (true, n, None) => format!("HIT ×{n}"),
        }
    }
}

/// Longest name of a steerpoint, bytes.
const STEER_NAME: usize = 10;

/// The short name of a steerpoint, kept in place so that [`HudState`] stays
/// cheap to copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SteerName {
    bytes: [u8; STEER_NAME],
    len: usize,
}

impl SteerName {
    /// Takes the first ten ASCII characters of `name`; others are left out.
    pub fn new(name: &str) -> Self {
        let mut bytes = [0; STEER_NAME];
        let mut len = 0;
        for (to, from) in bytes.iter_mut().zip(name.bytes().filter(u8::is_ascii)) {
            *to = from;
            len += 1;
        }
        Self { bytes, len }
    }

    /// The name.
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..self.len]).unwrap_or_default()
    }
}

/// Optional navigation steerpoint cue (NAV mode).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudSteerpoint {
    /// Normalized screen `(u, v)` when in front of camera.
    pub screen_uv: Option<[f32; 2]>,
    /// Bearing to steerpoint in degrees `0..360`.
    pub bearing_deg: f32,
    /// Slant distance in metres.
    pub distance_m: f32,
    /// Short waypoint identifier (e.g. `"RWY34"` or `"CAP 1"`).
    pub label: SteerName,
}

/// The way to the place a mission sends the player to. Drawn over the whole
/// picture, so it can be found when it is outside the HUD glass.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudGuide {
    /// Normalized screen `(u, v)`. Behind the camera it still lies on the side
    /// to turn to.
    pub uv: [f32; 2],
    /// Whether the place is in front of the camera.
    pub in_front: bool,
    /// Level distance in metres, as on the objective card.
    pub distance_m: f32,
    /// Name of the place.
    pub label: SteerName,
}

/// Seeker and launch zone of the selected missile.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HudMissileCue {
    /// Seeker azimuth offset from boresight in radians (`+` right).
    pub seeker_az_rad: f32,
    /// Seeker elevation offset from boresight in radians (`+` up).
    pub seeker_el_rad: f32,
    /// True when the IR seeker is locked onto a hot target.
    pub locked: bool,
    /// True when target is inside launch envelope and master arm is ON.
    pub in_shoot_zone: bool,
    /// Dynamic Launch Zone maximum range (m).
    pub r_max_m: f32,
    /// Dynamic Launch Zone no-escape range (m).
    pub r_ne_m: f32,
    /// Dynamic Launch Zone minimum range (m).
    pub r_min_m: f32,
    /// Effective IR seeker acquisition range for the locked target (m), `0` if none.
    pub ir_max_range_m: f32,
}

/// How the HUD looks, as the switches for it stand. By default it shows what
/// it can.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudLook {
    /// Speed, height and heading.
    pub scales: bool,
    /// Flight path marker.
    pub marker: bool,
    /// Pitch ladder.
    pub ladder: bool,
    /// Speed over the ground instead of that through the air.
    pub ground_speed: bool,
    /// Height above the ground instead of that above the sea.
    pub radar_height: bool,
    /// A ring this far below the nose, radians.
    pub reticle_rad: Option<f32>,
    /// Lines of the display below the HUD.
    pub data: Option<PageText>,
    /// Dim, for the night.
    pub night: bool,
    /// Test picture.
    pub test: bool,
    /// Switched off.
    pub off: bool,
}

impl Default for HudLook {
    fn default() -> Self {
        Self {
            scales: true,
            marker: true,
            ladder: true,
            ground_speed: false,
            radar_height: false,
            reticle_rad: None,
            data: None,
            night: false,
            test: false,
            off: false,
        }
    }
}

/// Where the pilot looks, for the readout beside the view.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HudGaze {
    /// Angle between the view and the jet's nose, radians.
    pub off_nose_rad: f32,
    /// Head turn, `+` right, radians.
    pub yaw_rad: f32,
    /// Name of what the pilot looks at by themselves; may be empty.
    pub label: &'static str,
    /// Short note shown for a moment, such as `AUTO LOOK OFF`; may be empty.
    pub note: &'static str,
}

/// Marks of flying with the mouse. Screen positions are `0..1` from the top left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HudSteering {
    /// The turn ring: what the mouse asks of the jet. A gauge, not a place.
    Turn {
        /// Bank asked for, radians, right is positive.
        bank_rad: f32,
        /// The steepest it goes.
        steepest_rad: f32,
        /// More or less pull than a level turn needs, `-1..=1`.
        pull: f32,
    },
    /// The mouse holds the stick; both `-1..=1`.
    Stick {
        /// Towards the right.
        right: f32,
        /// Back, towards the pilot.
        pull: f32,
    },
}

/// HUD telemetry snapshot provided by the simulation for one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudState {
    /// True heading in degrees `0..360`.
    pub heading_deg: f32,
    /// Pitch angle in radians (`+` nose up).
    pub pitch_rad: f32,
    /// Bank/roll angle in radians (`+` right wing down).
    pub roll_rad: f32,
    /// Angle of attack in radians.
    pub alpha_rad: f32,
    /// Sideslip angle in radians.
    pub beta_rad: f32,
    /// Calibrated airspeed in knots.
    pub cas_kt: f32,
    /// Mach number.
    pub mach: f32,
    /// Altitude MSL in metres.
    pub altitude_m: f32,
    /// Height above terrain in metres.
    pub agl_m: f32,
    /// Vertical climb rate in m/s.
    pub climb_mps: f32,
    /// Normal load factor in G.
    pub nz_g: f32,
    /// Throttle command `0.0..=1.0`.
    pub throttle: f32,
    /// Afterburner stage `0.0..=1.0`.
    pub afterburner: f32,
    /// Remaining fuel in kg.
    pub fuel_kg: f32,
    /// Fuel runs out soon for this jet, as its warning lamp says.
    pub fuel_low: bool,
    /// What the needle of the fuel gauge shows, if not all of it.
    pub fuel_gauge_kg: Option<f32>,
    /// Landing gear deployed fraction `0.0..=1.0`.
    pub gear_deploy: f32,
    /// Airbrake deployed fraction `0.0..=1.0`.
    pub airbrake: f32,
    /// True if FLCS Normal Law is active (`false` = Direct Law).
    pub fbw_normal: bool,
    /// Heading that the pilot has set, degrees.
    pub heading_set_deg: Option<f32>,
    /// Needles of the landing system, right and up, `-1.0..=1.0`.
    pub landing: Option<[Option<f32>; 2]>,
    /// What the autopilot does, or nothing.
    pub autopilot: &'static str,
    /// True if aircraft has impacted ground.
    pub crashed: bool,
    /// Vertical field of view of the camera in radians (for pitch-ladder scaling).
    pub vertical_fov_rad: f32,
    /// Active camera mode label (e.g. `"COCKPIT"`, `"CHASE"`, `"FLYBY"`).
    pub camera_label: &'static str,
    /// Draw the flight symbology. Off for cameras that do not look along the
    /// jet's nose, where the pitch ladder and boresight would be meaningless.
    pub show_symbology: bool,
    /// Show compact flight-controls legend at bottom right.
    pub show_help: bool,
    /// Active F-16 HUD mode (`NAV`, `EEGS`, `SRM`, `MRM`, `CCIP`).
    pub mode: HudMode,
    /// Master Arm switch (`true` = ARM, `false` = SAFE).
    pub master_arm: bool,
    /// The jet can carry weapons; without them nothing about them is shown.
    pub armed: bool,
    /// M61A1 cannon rounds remaining.
    pub gun_rounds: u16,
    /// The jet has a gun at all.
    pub has_gun: bool,
    /// Whose missiles the jet has, for their names.
    pub missiles: MissileMake,
    /// AIM-9 missiles remaining.
    pub aim9_count: u8,
    /// AIM-120 missiles remaining.
    pub aim120_count: u8,
    /// Last AIM-120 on its way: whether its own seeker is on, and the seconds
    /// until then, or until it arrives.
    pub aim120_clock: Option<(bool, f32)>,
    /// Flares remaining.
    pub flares: u16,
    /// Locked real target cue (`None` if no target locked).
    pub target: Option<HudTargetCue>,
    /// Unlocked radar-detected contacts projected onto the screen (Tactical style).
    pub contacts: [Option<HudRadarContact>; MAX_HUD_CONTACTS],
    /// Number of hostile aircraft currently detected by radar.
    pub radar_hostiles: u8,
    /// Navigation steerpoint cue (`None` if none active).
    pub steerpoint: Option<HudSteerpoint>,
    /// The way to the mission's current place (`None` if it has none).
    pub guide: Option<HudGuide>,
    /// Seeker and launch zone of the selected missile.
    pub missile: HudMissileCue,
    /// Where the gun points in views from outside, normalized screen `(u, v)`.
    pub gun_cross_uv: Option<[f32; 2]>,
    /// Gunsight funnel, near end first.
    pub funnel: [Option<HudFunnelPoint>; FUNNEL_POINTS],
    /// Bombing cue.
    pub bomb: HudBomb,
    /// Where the pilot looks, in views from the cockpit.
    pub gaze: Option<HudGaze>,
    /// Short status note shown across all views (`""` when none).
    pub note: &'static str,
    /// True to highlight the status note in amber (warnings / kill confirmation).
    pub note_amber: bool,
    /// Brief hit-marker flash intensity (`0.0..=1.0`) around the gun cross.
    pub hit_marker: f32,
    /// Air-to-air gunsight mode (`Lead` or `Lcos`).
    pub gun_sight: GunSightMode,
    /// HUD presentation style.
    pub style: HudStyle,
    /// Bearing of a missile on its way to this jet, radians from the nose,
    /// `+` right. Only the simple style shows it; the others leave it to the
    /// radar warning display.
    pub missile_from_rad: Option<f32>,
    /// Where the card at the top left of the screen ends, pixels; 0 without one.
    pub card_bottom_px: f32,
    /// Marks of mouse steering, while the mouse flies.
    pub steering: Option<HudSteering>,
    /// Units for figures.
    pub units: HudUnits,
    /// What its own switches ask for. Only the HUD of the cockpit obeys.
    pub look: HudLook,
    /// Symbol brightness, 0.4 to 1.
    pub brightness: f32,
    /// Show the flight data at the top right.
    pub show_panel: bool,
    /// Dark cards instead of light ones.
    pub night_cards: bool,
    /// Whether the corner says which key shows the flight keys.
    pub show_hints: bool,
    /// The jet taxis too fast, and its speed over the ground.
    pub taxi_too_fast: bool,
    pub ground_mps: f32,
}

/// Units the HUD shows. Airspeed is in knots in both, as in every F-16.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HudUnits {
    /// Metres, kilometres, metres per second and kilograms.
    #[default]
    Metric,
    /// Feet, nautical miles, feet per minute and pounds.
    Aviation,
}

impl HudUnits {
    /// Altitude figure and its unit.
    fn altitude(self, m: f32) -> (f32, &'static str) {
        match self {
            Self::Metric => (m, "M"),
            Self::Aviation => (m / 0.3048, "FT"),
        }
    }

    /// Distance figure and its unit.
    fn distance(self, m: f32) -> (f32, &'static str) {
        match self {
            Self::Metric => (m / 1000.0, "KM"),
            Self::Aviation => (m / 1852.0, "NM"),
        }
    }

    /// Climb rate in the unit pilots read: m/s, or ft/min to the nearest 100.
    fn climb(self, mps: f32) -> f32 {
        match self {
            Self::Metric => mps,
            Self::Aviation => (mps / 0.3048 * 60.0 / 100.0).round() * 100.0,
        }
    }

    /// Fuel mass text.
    fn fuel(self, kg: f32) -> String {
        match self {
            Self::Metric => format!("{kg:.0} kg"),
            Self::Aviation => format!("{:.0} lb", kg / 0.453_592_37),
        }
    }
}

impl Default for HudState {
    fn default() -> Self {
        Self {
            heading_deg: 0.0,
            pitch_rad: 0.0,
            roll_rad: 0.0,
            alpha_rad: 0.0,
            beta_rad: 0.0,
            cas_kt: 0.0,
            mach: 0.0,
            altitude_m: 0.0,
            agl_m: 0.0,
            climb_mps: 0.0,
            nz_g: 1.0,
            throttle: 0.0,
            afterburner: 0.0,
            fuel_kg: 0.0,
            fuel_low: false,
            fuel_gauge_kg: None,
            gear_deploy: 0.0,
            airbrake: 0.0,
            fbw_normal: true,
            autopilot: "",
            heading_set_deg: None,
            landing: None,
            crashed: false,
            vertical_fov_rad: 60f32.to_radians(),
            camera_label: "CHASE",
            show_symbology: true,
            show_help: false,
            mode: HudMode::Nav,
            master_arm: true,
            armed: true,
            gun_rounds: 511,
            has_gun: true,
            missiles: MissileMake::American,
            aim9_count: 2,
            aim120_count: 0,
            aim120_clock: None,
            flares: 30,
            target: None,
            contacts: [None; MAX_HUD_CONTACTS],
            radar_hostiles: 0,
            steerpoint: None,
            guide: None,
            missile: HudMissileCue::default(),
            gun_cross_uv: None,
            funnel: [None; FUNNEL_POINTS],
            bomb: HudBomb::default(),
            units: HudUnits::Metric,
            gaze: None,
            note: "",
            note_amber: false,
            hit_marker: 0.0,
            gun_sight: GunSightMode::Lead,
            style: HudStyle::Tactical,
            missile_from_rad: None,
            card_bottom_px: 0.0,
            steering: None,
            look: HudLook::default(),
            brightness: 1.0,
            show_panel: true,
            night_cards: false,
            show_hints: true,
            taxi_too_fast: false,
            ground_mps: 0.0,
        }
    }
}
