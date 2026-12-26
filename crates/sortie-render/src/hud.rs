//! Modern tactical fighter Head-Up Display (HUD), drawn via [`Overlay`].
//!
//! Supports F-16C Block 50 style HUD modes (`NAV`, `EEGS` gunnery, `SRM` AIM-9,
//! `CCIP` bombs)
//! with pitch ladder, artificial horizon, flight-path marker, airspeed/Mach,
//! altitude/AGL, heading compass, AoA, G-load, throttle/afterburner bar,
//! target designator box, EEGS funnel + lead pipper, AIM-9 seeker & DLZ,
//! and advisory warnings in a single batched draw call.

use crate::avionics::PageText;
use crate::color::Rgba8;
use crate::font::Face;
use crate::overlay::Overlay;
use crate::sensor::Picture;
use crate::ui::{hud_scale, touch_dpi};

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
    /// Unlocked radar contacts, plain weapon names, rich cues and hit feedback.
    #[default]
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
    /// The jet flies to a circle in the sky.
    Circle {
        /// Middle of the circle.
        uv: [f32; 2],
        /// It is ahead of the camera, not behind.
        in_front: bool,
        /// Where the nose points, if that is ahead of the camera.
        nose_uv: Option<[f32; 2]>,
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
    /// HUD presentation style (`Tactical` or `Minimal`).
    pub style: HudStyle,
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

const HUD_GREEN: Rgba8 = Rgba8([92, 255, 132, 240]);
/// Mouse steering marks: white, because they are not part of the jet's HUD.
const STEER_MARK: Rgba8 = Rgba8([255, 255, 255, 230]);
const STEER_SHADE: Rgba8 = Rgba8([16, 22, 30, 110]);
/// The mission's marker: yellow, to stand apart from the HUD and the aim circle.
const GUIDE_MARK: Rgba8 = Rgba8([255, 214, 64, 250]);
const HUD_DIM: Rgba8 = Rgba8([78, 220, 112, 185]);
/// Dimmed funnel in Lead pipper mode so it does not compete with the lead circle.
const HUD_FAINT: Rgba8 = Rgba8([78, 220, 112, 95]);
/// Unlocked hostile radar contact marker in Tactical HUD mode.
const HUD_CONTACT: Rgba8 = Rgba8([92, 255, 132, 175]);
const HUD_AB: Rgba8 = Rgba8([255, 176, 64, 245]);
const HUD_WARN: Rgba8 = Rgba8([255, 84, 64, 250]);
const HUD_FRIEND: Rgba8 = Rgba8([110, 200, 255, 240]);
const HUD_FRIEND_DIM: Rgba8 = Rgba8([110, 200, 255, 175]);
/// Soft dark halo behind HUD symbols: keeps green legible on bright sky and
/// snow without the boxed look of a panel.
const HUD_HALO: Rgba8 = Rgba8([0, 18, 8, 150]);

/// Backing of the flight data panel: the world shows through it.
const PANEL_GLASS: Rgba8 = Rgba8([4, 14, 12, 105]);

/// HUD text: B612 Mono, so figures keep their place as they change.
fn hud_text(o: &mut Overlay, x: f32, y: f32, size: f32, color: Rgba8, text: &str) -> f32 {
    o.text_halo(x, y, Face::Mono, size, color, HUD_HALO, 1.2, text)
}

/// Right-aligned HUD text ending at `right`.
fn hud_text_right(o: &mut Overlay, right: f32, y: f32, size: f32, color: Rgba8, text: &str) {
    let w = o.text_width(Face::Mono, size, text);
    hud_text(o, right - w, y, size, color, text);
}

/// Centred HUD text.
fn hud_text_centre(o: &mut Overlay, cx: f32, y: f32, size: f32, color: Rgba8, text: &str) {
    let w = o.text_width(Face::Mono, size, text);
    hud_text(o, cx - w * 0.5, y, size, color, text);
}

/// Appends the fighter HUD to `overlay` for a `width` x `height` viewport.
/// Green is HUD symbology; the key help at the bottom corner is a printed
/// card, because it is not part of the HUD.
pub fn draw_hud(overlay: &mut Overlay, width: u32, height: u32, h: &HudState) {
    let w = width as f32;
    let ht = height as f32;
    let cx = w * 0.5;
    let cy = ht * 0.5;
    let px_per_rad = (ht * 0.5) / (h.vertical_fov_rad * 0.5).tan().max(0.1);
    // Continuous scale from 720p, so 1080p and 4K keep the same proportions.
    let s = hud_scale(ht, touch_dpi());
    let big = (19.0 * s).round();
    let body = (14.0 * s).round();
    let small = (12.0 * s).round();
    let lw = (2.0 * s).max(1.5);
    let bounds = [16.0, 16.0, w - 16.0, ht - 16.0];

    if !h.show_symbology {
        if h.crashed {
            overlay.set_opacity(1.0);
            draw_crash_notice(overlay, w, ht, h.night_cards);
            overlay.set_opacity(h.brightness);
        }
        overlay.set_opacity(1.0);
        draw_help_box(overlay, width, height, h);
        return;
    }

    overlay.set_opacity(h.brightness);

    // The chase view that follows the aim circle is level and does not look
    // along the nose, so these marks go to where the nose is.
    let (nx, ny, roll, tilt) = match h.steering {
        Some(HudSteering::Circle { nose_uv, .. }) if h.camera_label == "CHASE" => {
            // Far outside the picture when the nose is behind the camera.
            let [u, v] = nose_uv.unwrap_or([-9.0; 2]);
            (u * w, v * ht, 0.0, h.roll_rad)
        }
        _ => (cx, cy, h.roll_rad, 0.0),
    };

    // 1. Gun cross. The camera sits beside the gun line, so it is not at the
    // nose mark.
    let [gx, gy] = h.gun_cross_uv.map_or([nx, ny], |[u, v]| [u * w, v * ht]);
    draw_gun_cross(overlay, gx, gy, 3.0 * s, 10.0 * s);
    if h.style == HudStyle::Tactical && h.hit_marker > 0.0 {
        draw_hit_marker(overlay, gx, gy, s, h.hit_marker);
    }

    // 2. Flight path marker (velocity vector) shifted by +alpha down, +beta right.
    let (sj, cj) = tilt.sin_cos();
    let fpm_x = (nx + (h.beta_rad * cj - h.alpha_rad * sj) * px_per_rad)
        .clamp(nx - w * 0.28, nx + w * 0.28);
    let fpm_y = (ny + (h.beta_rad * sj + h.alpha_rad * cj) * px_per_rad)
        .clamp(ny - ht * 0.30, ny + ht * 0.30);
    draw_fpm(overlay, fpm_x, fpm_y, 6.0 * s, 10.0 * s);
    draw_landing(overlay, [fpm_x, fpm_y], 46.0 * s, lw, h);

    // 3. Horizon and pitch ladder (-30..+30 deg in 10 deg steps).
    let (sr, cr) = (-roll).sin_cos();
    let mut draw_rung = |deg: i32, half_span: f32, gap: f32, color: Rgba8| {
        let dy_local = (h.pitch_rad - (deg as f32).to_radians()) * px_per_rad;
        if dy_local.abs() > ht * 0.34 {
            return;
        }
        // Rungs are solid above the horizon and dashed below it, as on real
        // fighter HUDs, so attitude reads at a glance.
        let to_screen = |lx: f32| (nx + lx * cr - dy_local * sr, ny + lx * sr + dy_local * cr);
        let dashes = if deg < 0 { 3 } else { 1 };
        for side in [-1.0_f32, 1.0_f32] {
            for k in 0..dashes {
                let span = half_span - gap;
                let a = gap + span * k as f32 / dashes as f32;
                let b = a + span / dashes as f32 * if dashes > 1 { 0.6 } else { 1.0 };
                let (x0, y0) = to_screen(side * a);
                let (x1, y1) = to_screen(side * b);
                overlay.line(x0, y0, x1, y1, lw, color);
            }
            if deg != 0 {
                // Short end tick pointing towards the horizon.
                let (x0, y0) = to_screen(side * half_span);
                let tick = if deg > 0 { 7.0 * s } else { -7.0 * s };
                overlay.line(x0, y0, x0 - tick * sr, y0 + tick * cr, lw, color);
            }
        }
        if deg != 0 {
            let label = format!("{}", deg.abs());
            let lx = half_span + 8.0 * s;
            let sx = nx + lx * cr - dy_local * sr;
            let sy = ny + lx * sr + dy_local * cr;
            if (sx - nx).abs() < w * 0.28 && (sy - ny).abs() < ht * 0.34 {
                hud_text(overlay, sx, sy - small * 0.6, small, color, &label);
            }
        }
    };
    draw_rung(0, 145.0 * s, 26.0 * s, HUD_GREEN);
    for deg in [-30, -20, -10, 10, 20, 30] {
        draw_rung(deg, 78.0 * s, 26.0 * s, HUD_DIM);
    }

    // 4. Mode-specific weapons / nav symbology.
    draw_mode_symbology(overlay, w, ht, nx, ny, px_per_rad, small, bounds, h);

    // 5. Heading tape across the top, with the steerpoint caret below it.
    draw_heading_tape(overlay, cx, 22.0 * s, s, h);

    // 6. Airspeed box and the data block under it, left of the ladder.
    let speed_right = cx - 196.0 * s;
    let box_w = 76.0 * s;
    let box_h = big * 1.45;
    let box_y = cy - box_h * 0.5;
    overlay.rect_outline(
        speed_right - box_w,
        box_y,
        box_w,
        box_h,
        lw * 0.75,
        HUD_GREEN,
    );
    hud_text_right(
        overlay,
        speed_right - 6.0 * s,
        box_y + (box_h - big * 1.17) * 0.5,
        big,
        HUD_GREEN,
        &format!("{:.0}", h.cas_kt.max(0.0)),
    );
    hud_text_right(
        overlay,
        speed_right - box_w - 5.0 * s,
        box_y + (box_h - small * 1.17) * 0.5,
        small,
        HUD_DIM,
        "KT",
    );
    let aoa_deg = h.alpha_rad.to_degrees();
    let g_col = if h.nz_g > 7.5 || h.nz_g < -1.5 {
        HUD_WARN
    } else {
        HUD_GREEN
    };
    let aoa_col = if aoa_deg > 20.0 { HUD_AB } else { HUD_GREEN };
    let left_x = speed_right - box_w;
    let line = body * 1.4;
    let mut y = box_y + box_h + 8.0 * s;
    hud_text(
        overlay,
        left_x,
        y,
        body,
        HUD_GREEN,
        &format!("M {:.2}", h.mach),
    );
    y += line;
    hud_text(
        overlay,
        left_x,
        y,
        body,
        g_col,
        &format!("G {:+.1}", h.nz_g),
    );
    y += line;
    hud_text(
        overlay,
        left_x,
        y,
        body,
        aoa_col,
        &format!("AOA {aoa_deg:.1}"),
    );
    y += line * 1.5;
    let wpn = weapon_text(h);
    if h.armed {
        let (col, text) = arm_text(h);
        hud_text(overlay, left_x, y, body, col, text);
        y += line;
    }
    hud_text(overlay, left_x, y, body, HUD_GREEN, &wpn);
    y += line;
    if h.armed {
        hud_text(
            overlay,
            left_x,
            y,
            body,
            HUD_DIM,
            &format!("FLR {:02}", h.flares),
        );
    }

    // 7. Altitude box and the data block under it, right of the ladder.
    let alt_left = cx + 196.0 * s;
    let alt_w = 88.0 * s;
    overlay.rect_outline(alt_left, box_y, alt_w, box_h, lw * 0.75, HUD_GREEN);
    hud_text_right(
        overlay,
        alt_left + alt_w - 6.0 * s,
        box_y + (box_h - big * 1.17) * 0.5,
        big,
        HUD_GREEN,
        &format!("{:.0}", h.units.altitude(h.altitude_m).0),
    );
    hud_text(
        overlay,
        alt_left + alt_w + 5.0 * s,
        box_y + (box_h - small * 1.17) * 0.5,
        small,
        HUD_DIM,
        h.units.altitude(0.0).1,
    );
    let low = h.agl_m < 120.0 && h.gear_deploy < 0.5;
    let mut y = box_y + box_h + 8.0 * s;
    hud_text(
        overlay,
        alt_left,
        y,
        body,
        if low { HUD_WARN } else { HUD_GREEN },
        &format!("R {:.0}", h.units.altitude(h.agl_m).0),
    );
    y += line;
    hud_text(
        overlay,
        alt_left,
        y,
        body,
        HUD_GREEN,
        &format!("VS {:+.0}", h.units.climb(h.climb_mps)),
    );
    y += line * 1.5;
    if let Some(tgt) = &h.target {
        let col = if tgt.friendly { HUD_FRIEND } else { HUD_GREEN };
        hud_text(
            overlay,
            alt_left,
            y,
            body,
            col,
            &tgt.range_text(|m| format!("RNG {:.1}", h.units.distance(m).0)),
        );
        y += line;
        hud_text(
            overlay,
            alt_left,
            y,
            body,
            HUD_GREEN,
            &format!("VC {:+.0}", tgt.closure_mps * 1.943_844),
        );
    } else if let Some(sp) = &h.steerpoint {
        hud_text(overlay, alt_left, y, body, HUD_GREEN, sp.label.as_str());
        y += line;
        hud_text(
            overlay,
            alt_left,
            y,
            body,
            HUD_GREEN,
            &format!(
                "{:.1} {}",
                h.units.distance(sp.distance_m).0,
                h.units.distance(0.0).1
            ),
        );
    }

    // 8. Warnings under the boresight, most urgent first.
    let warn = (22.0 * s).round();
    let wy = cy + 84.0 * s;
    if h.crashed {
        overlay.set_opacity(1.0);
        draw_crash_notice(overlay, w, ht, h.night_cards);
        overlay.set_opacity(h.brightness);
    } else if h.agl_m < 140.0 && h.climb_mps < -12.0 && h.gear_deploy < 0.5 {
        hud_text_centre(overlay, cx, wy, warn, HUD_WARN, "PULL UP");
    } else if let Some((cue, col)) = weapon_cue(h) {
        hud_text_centre(overlay, cx, wy, warn, col, cue);
    } else if aoa_deg > 22.5 {
        hud_text_centre(overlay, cx, wy, warn, HUD_AB, "AOA LIMIT");
    }

    if let Some(r) = h.bomb.result {
        hud_text_centre(overlay, cx, ht * 0.16, body, HUD_GREEN, &r.text());
    }

    // 9. Key card, which is not part of the HUD.
    overlay.set_opacity(1.0);
    draw_help_box(overlay, width, height, h);
}

/// Launch zone of the selected missile: a bar on the right side of the HUD
/// with the target's range on it, and the time of the last AIM-120 below.
fn draw_launch_zone(
    overlay: &mut Overlay,
    text_px: f32,
    cx: f32,
    cy: f32,
    [bx0, by0, bx1, by1]: [f32; 4],
    h: &HudState,
) {
    // Dynamic Launch Zone (DLZ) vertical bar on the right side of the HUD.
    // In full-screen Chase view, place the bar cleanly to the right of the
    // altitude box; inside the narrow cockpit combiner glass, tuck it left of
    // the right-aligned altitude readout.
    let full_hud = (bx1 - bx0) > 600.0;
    let dlz_x = if full_hud {
        let s = hud_scale(by1 - by0 + 32.0, touch_dpi());
        (cx + 356.0 * s).min(bx1 - 18.0)
    } else {
        (bx1 - 38.0).min(cx + (bx1 - bx0) * 0.21)
    };
    let dlz_h = (by1 - by0).min(180.0) * 0.55;
    let dlz_y0 = cy - dlz_h * 0.5;
    if let Some((seeker_on, seconds)) = h.aim120_clock.filter(|_| h.mode == HudMode::Aim120) {
        let text = match h.style {
            HudStyle::Tactical => {
                if seeker_on {
                    format!("ACTIVE {seconds:.0}s")
                } else {
                    format!("GUIDE {seconds:.0}s")
                }
            }
            HudStyle::Minimal => {
                // A: until its own seeker is on. T: until it arrives.
                format!("{} {seconds:.0}", if seeker_on { "T" } else { "A" })
            }
        };
        let tw = overlay.text_width(Face::Mono, text_px, &text);
        let tx = dlz_x.clamp(bx0 + tw * 0.5 + 2.0, bx1 - tw * 0.5 - 2.0);
        hud_text_centre(overlay, tx, dlz_y0 + dlz_h + 6.0, text_px, HUD_GREEN, &text);
    }
    if let Some(tgt) = &h.target
        && h.missile.r_max_m > 100.0
    {
        let scale_max = (h.missile.r_max_m * 1.25).max(1000.0);
        let y_of = |r: f32| dlz_y0 + dlz_h * (1.0 - (r / scale_max).clamp(0.0, 1.0));
        let y_rmax = y_of(h.missile.r_max_m);
        let y_rne = y_of(h.missile.r_ne_m);
        let y_rmin = y_of(h.missile.r_min_m);
        let y_tgt = y_of(tgt.range_m);

        // Vertical range rail
        overlay.rect(dlz_x, dlz_y0, 2.0, dlz_h, HUD_DIM);
        // Rmax tick
        overlay.rect(dlz_x - 8.0, y_rmax, 10.0, 2.0, HUD_GREEN);
        // No-escape zone box (Rne..Rmin)
        let ne_h = (y_rmin - y_rne).max(2.0);
        overlay.rect(dlz_x - 8.0, y_rne, 8.0, 2.0, HUD_GREEN);
        overlay.rect(dlz_x - 8.0, y_rmin, 8.0, 2.0, HUD_GREEN);
        overlay.rect(dlz_x - 8.0, y_rne, 2.0, ne_h, HUD_GREEN);
        if h.style == HudStyle::Tactical {
            let label_px = (text_px * 0.72).clamp(8.0, 12.0).round();
            let max_w = overlay.text_width(Face::Mono, label_px, "MAX");
            if y_rmin - y_rmax > label_px * 1.4 && dlz_x - 16.0 - max_w > bx0 + 2.0 {
                hud_text_right(
                    overlay,
                    dlz_x - 16.0,
                    y_rmax - label_px * 0.55,
                    label_px,
                    HUD_DIM,
                    "MAX",
                );
                hud_text_right(
                    overlay,
                    dlz_x - 16.0,
                    y_rmin - label_px * 0.55,
                    label_px,
                    HUD_DIM,
                    "MIN",
                );
            }
        }
        // Live target range caret
        let in_range = h.missile.in_shoot_zone
            || (h.missile.r_min_m..=h.missile.r_max_m).contains(&tgt.range_m);
        let caret_col = if h.missile.in_shoot_zone || (h.style == HudStyle::Tactical && in_range) {
            HUD_AB
        } else {
            HUD_GREEN
        };
        if h.style == HudStyle::Tactical && in_range {
            overlay.rect(dlz_x - 15.0, y_tgt - 2.5, 12.0, 5.0, caret_col);
        } else {
            overlay.rect(dlz_x - 14.0, y_tgt - 2.0, 10.0, 4.0, caret_col);
        }
    }
}

/// What the HUD tells the pilot about firing now, and its colour.
pub(crate) fn weapon_cue(h: &HudState) -> Option<(&'static str, Rgba8)> {
    if !h.armed {
        return None;
    }
    if h.style == HudStyle::Minimal {
        let shoot = match h.mode {
            HudMode::Nav => false,
            HudMode::Gun => {
                h.master_arm && h.gun_rounds > 0 && h.target.is_some_and(|t| t.gun_hits)
            }
            HudMode::Aim9 => h.missile.in_shoot_zone && h.aim9_count > 0,
            HudMode::Aim120 if h.aim120_count > 0 && h.target.is_none() => {
                return Some(("NO LOCK", HUD_AB));
            }
            HudMode::Aim120 => h.missile.in_shoot_zone && h.aim120_count > 0,
            HudMode::Bomb => {
                let low = h.bomb.count > 0 && h.bomb.fall_s > 0.0 && !h.bomb.arms;
                return low.then_some(("TOO LOW", HUD_AB));
            }
        };
        return shoot.then_some(("SHOOT", HUD_AB));
    }

    if h.mode == HudMode::Nav {
        return (h.target.is_none() && h.radar_hostiles > 0).then_some((
            if touch_dpi().is_some() {
                "TARGET TO LOCK"
            } else {
                "TAB TO LOCK"
            },
            HUD_DIM,
        ));
    }
    if !h.master_arm {
        let how = if touch_dpi().is_some() {
            "SAFE — MORE, ARM"
        } else {
            "SAFE — PRESS N"
        };
        return Some((how, HUD_AB));
    }
    match h.mode {
        HudMode::Nav => None,
        HudMode::Gun => {
            if h.gun_rounds == 0 {
                return Some(("GUN EMPTY", HUD_WARN));
            }
            if let Some(tgt) = h.target {
                if tgt.gun_hits {
                    Some(("SHOOT", HUD_AB))
                } else if tgt.range_m > 1_000.0 {
                    Some(("GET CLOSER", HUD_GREEN))
                } else if tgt.off_boresight_deg > 25.0 || !tgt.in_front {
                    Some(("TURN TO TARGET", HUD_GREEN))
                } else {
                    Some(match h.gun_sight {
                        GunSightMode::Lead => ("AIM AT RING", HUD_GREEN),
                        GunSightMode::Lcos => ("RING ON TARGET", HUD_GREEN),
                    })
                }
            } else if h.radar_hostiles > 0 {
                Some(("TAB TO LOCK", HUD_GREEN))
            } else {
                None
            }
        }
        HudMode::Aim9 => {
            if h.aim9_count == 0 {
                return Some(("NO AIM-9", HUD_WARN));
            }
            if h.missile.in_shoot_zone {
                return Some(("SHOOT", HUD_AB));
            }
            if h.missile.locked {
                if h.target.is_some_and(|t| t.range_m < h.missile.r_min_m) {
                    return Some(("TOO CLOSE", HUD_WARN));
                }
                return Some(("TOO FAR", HUD_GREEN));
            }
            if let Some(tgt) = h.target {
                if tgt.off_boresight_deg > 30.0 || !tgt.in_front {
                    Some(("TURN TO TARGET", HUD_GREEN))
                } else if (h.missile.ir_max_range_m > 100.0
                    && tgt.range_m > h.missile.ir_max_range_m)
                    || (h.missile.r_max_m > 100.0 && tgt.range_m > h.missile.r_max_m)
                    || tgt.range_m > 9_500.0
                {
                    Some(("TOO FAR", HUD_GREEN))
                } else if h.missile.r_min_m > 0.0 && tgt.range_m < h.missile.r_min_m {
                    Some(("TOO CLOSE", HUD_WARN))
                } else {
                    Some(("TARGET IN CIRCLE", HUD_GREEN))
                }
            } else if h.radar_hostiles > 0 {
                Some(("TAB TO LOCK", HUD_GREEN))
            } else {
                Some(("TARGET IN CIRCLE", HUD_DIM))
            }
        }
        HudMode::Aim120 => {
            if h.aim120_count == 0 {
                return Some(("NO AIM-120", HUD_WARN));
            }
            let Some(tgt) = h.target else {
                return Some(("TAB TO LOCK", HUD_AB));
            };
            if tgt.jammed {
                Some(("GET CLOSER", HUD_GREEN))
            } else if h.missile.in_shoot_zone {
                Some(("SHOOT", HUD_AB))
            } else if tgt.range_m < h.missile.r_min_m {
                Some(("TOO CLOSE", HUD_WARN))
            } else if tgt.range_m > h.missile.r_max_m {
                Some(("TOO FAR", HUD_GREEN))
            } else {
                Some(("TURN TO TARGET", HUD_GREEN))
            }
        }
        HudMode::Bomb => {
            if h.bomb.count == 0 {
                Some(("NO BOMBS", HUD_WARN))
            } else if h.bomb.fall_s > 0.0 && !h.bomb.arms {
                Some(("TOO LOW", HUD_WARN))
            } else {
                None
            }
        }
    }
}

fn draw_crash_notice(overlay: &mut Overlay, w: f32, ht: f32, night: bool) {
    draw_notice(
        overlay,
        w,
        ht,
        night,
        "Crashed",
        if touch_dpi().is_some() {
            "Menu starts again."
        } else {
            "Press R to restart airborne or T for the runway."
        },
    );
}

/// Heading tape: ticks every 5 degrees across +-25 degrees, labels every 10
/// in tens of degrees (`30` = 300), the current heading boxed in the middle.
fn draw_heading_tape(overlay: &mut Overlay, cx: f32, y: f32, s: f32, h: &HudState) {
    let span_deg = 25.0;
    let half_w = 150.0 * s;
    let px_per_deg = half_w / span_deg;
    let hdg = h.heading_deg.rem_euclid(360.0);
    let lw = (1.5 * s).max(1.0);
    let small = (12.0 * s).round();
    let base = y + 22.0 * s;
    let first = ((hdg - span_deg) / 5.0).ceil() as i32;
    let last = ((hdg + span_deg) / 5.0).floor() as i32;
    for k in first..=last {
        let deg = k as f32 * 5.0;
        let x = cx + (deg - hdg) * px_per_deg;
        let major = k.rem_euclid(2) == 0;
        let len = if major { 8.0 * s } else { 4.0 * s };
        overlay.line(x, base, x, base - len, lw, HUD_GREEN);
        if major && (x - cx).abs() > 26.0 * s {
            let label = format!("{:02}", (deg.rem_euclid(360.0) / 10.0).round() as i32 % 36);
            hud_text_centre(
                overlay,
                x,
                base - 10.0 * s - small * 1.2,
                small,
                HUD_DIM,
                &label,
            );
        }
    }
    overlay.line(cx - half_w, base, cx + half_w, base, lw, HUD_DIM);
    let big = (16.0 * s).round();
    let bw = 46.0 * s;
    let bh = big * 1.4;
    let by = base - 10.0 * s - bh;
    overlay.rect_outline(cx - bw * 0.5, by, bw, bh, lw, HUD_GREEN);
    hud_text_centre(
        overlay,
        cx,
        by + (bh - big * 1.17) * 0.5,
        big,
        HUD_GREEN,
        &format!("{:03.0}", hdg.round() % 360.0),
    );
    if let Some(set) = h.heading_set_deg {
        // Two bars that stay at the end of the tape when it is further round.
        let rel = ((set - hdg + 540.0).rem_euclid(360.0) - 180.0).clamp(-span_deg, span_deg);
        let x = cx + rel * px_per_deg;
        for dx in [-3.0 * s, 3.0 * s] {
            overlay.polyline(&[[x + dx, base], [x + dx, base + 8.0 * s]], lw, HUD_GREEN);
        }
    }
    if let Some(sp) = &h.steerpoint {
        let rel =
            ((sp.bearing_deg - hdg + 540.0).rem_euclid(360.0) - 180.0).clamp(-span_deg, span_deg);
        let x = cx + rel * px_per_deg;
        let c = 5.0 * s;
        overlay.polyline(
            &[
                [x - c, base + 2.0 * c],
                [x, base + c * 0.4],
                [x + c, base + 2.0 * c],
            ],
            lw,
            HUD_GREEN,
        );
    }
}

/// The master arm switch.
fn arm_text(h: &HudState) -> (Rgba8, &'static str) {
    if h.master_arm {
        (HUD_GREEN, "ARM")
    } else {
        (HUD_AB, "SAFE")
    }
}

/// The selected weapon and how much of it is left.
pub(crate) fn weapon_text(h: &HudState) -> String {
    match (h.style, h.mode) {
        (_, HudMode::Nav) => "NAV".to_owned(),
        (_, HudMode::Gun) => format!("GUN {:03}", h.gun_rounds),
        (HudStyle::Tactical, HudMode::Aim9) => format!("AIM-9 ×{}", h.aim9_count),
        (HudStyle::Tactical, HudMode::Aim120) => format!("AIM-120 ×{}", h.aim120_count),
        (HudStyle::Tactical, HudMode::Bomb) => format!("BOMB ×{}", h.bomb.count),
        (HudStyle::Minimal, HudMode::Aim9) => format!("9M ×{}", h.aim9_count),
        (HudStyle::Minimal, HudMode::Aim120) => format!("120C ×{}", h.aim120_count),
        (HudStyle::Minimal, HudMode::Bomb) => format!("MK82 ×{}", h.bomb.count),
    }
}

/// Flight data at the top right of every view, on see-through dark glass. Its
/// text is drawn at the screen's own resolution, so it stays readable where
/// the cockpit's displays do not. Returns the height at which it ends.
pub fn draw_flight_panel(overlay: &mut Overlay, width: u32, height: u32, h: &HudState) -> f32 {
    if !h.show_panel {
        return 0.0;
    }
    let (w, ht) = (width as f32, height as f32);
    // By width too, to stay clear of the heading tape on narrow screens.
    let s = hud_scale(ht, touch_dpi()).min((w / 960.0).max(0.75));
    let (big, body, small) = ((25.0 * s).round(), (16.0 * s).round(), (13.0 * s).round());
    let (pad, col, line) = (9.0 * s, 98.0 * s, 20.0 * s);
    let pw = (3.0 * col + pad).round();
    let ph = (pad * 1.6 + small * 1.2 + big * 1.25 + 3.0 * line).round();
    let x0 = (w - 14.0 * s - pw).round();
    let y0 = (14.0 * s).round();
    overlay.set_opacity(1.0);
    overlay.rect(x0, y0, pw, ph, PANEL_GLASS);
    overlay.set_opacity(h.brightness);
    let left = |i: usize| x0 + pad + col * i as f32;

    let low = h.agl_m < 120.0 && h.gear_deploy < 0.5;
    let (altitude, unit) = h.units.altitude(h.altitude_m);
    let mut y = y0 + pad * 0.8;
    let heading = h.heading_deg.round().rem_euclid(360.0);
    for (i, (label, value)) in [
        ("SPD KT".to_owned(), format!("{:.0}", h.cas_kt.max(0.0))),
        (format!("ALT {unit}"), format!("{altitude:.0}")),
        ("HDG".to_owned(), format!("{heading:03.0}")),
    ]
    .iter()
    .enumerate()
    {
        hud_text(overlay, left(i), y, small, HUD_GREEN, label);
        hud_text(overlay, left(i), y + small * 1.2, big, HUD_GREEN, value);
    }
    y += small * 1.2 + big * 1.25;

    let g_col = if h.nz_g > 7.5 || h.nz_g < -1.5 {
        HUD_WARN
    } else {
        HUD_GREEN
    };
    let power = if h.afterburner > 0.05 {
        (format!("AB {:.0}%", h.afterburner * 100.0), HUD_AB)
    } else {
        (format!("THR {:.0}%", h.throttle * 100.0), HUD_GREEN)
    };
    let fuel_col = if h.fuel_kg < 480.0 {
        HUD_WARN
    } else {
        HUD_GREEN
    };
    let gear = if h.gear_deploy > 0.9 {
        ("GEAR DN", HUD_GREEN)
    } else if h.gear_deploy < 0.1 {
        ("GEAR UP", HUD_GREEN)
    } else {
        ("GEAR ..", HUD_AB)
    };
    // Last cell: what is out of the ordinary, or the flares.
    let last = if !h.fbw_normal {
        ("FLCS DIR".to_owned(), HUD_AB)
    } else if !h.autopilot.is_empty() {
        (h.autopilot.to_owned(), HUD_GREEN)
    } else if h.airbrake > 0.02 {
        (format!("BRK {:.0}%", h.airbrake * 100.0), HUD_AB)
    } else if h.armed {
        (format!("FLR {:02}", h.flares), HUD_GREEN)
    } else {
        (String::new(), HUD_GREEN)
    };
    let arm = if h.armed {
        let (col, text) = arm_text(h);
        (text.to_owned(), col)
    } else {
        (String::new(), HUD_GREEN)
    };
    let rows = [
        [
            (format!("M {:.2}", h.mach), HUD_GREEN),
            (
                format!("R {:.0}", h.units.altitude(h.agl_m).0),
                if low { HUD_WARN } else { HUD_GREEN },
            ),
            (format!("G {:+.1}", h.nz_g), g_col),
        ],
        [
            power,
            (h.units.fuel(h.fuel_kg).to_uppercase(), fuel_col),
            (gear.0.to_owned(), gear.1),
        ],
        [(weapon_text(h), HUD_GREEN), arm, last],
    ];
    for row in &rows {
        for (i, (text, color)) in row.iter().enumerate() {
            hud_text(overlay, left(i), y, body, *color, text);
        }
        y += line;
    }
    overlay.set_opacity(1.0);
    y0 + ph
}

/// A centred notice card (after a crash).
fn draw_notice(overlay: &mut Overlay, w: f32, ht: f32, night: bool, title: &str, detail: &str) {
    use crate::ui::{Painter, Rect};
    let mut p = Painter::new(overlay, w as u32, ht as u32, night);
    let (m, t, u) = (p.m, p.t, p.m.unit);
    let tw = p
        .overlay
        .text_width(Face::Ui, m.body, detail)
        .max(p.overlay.text_width(Face::UiMedium, m.heading, title))
        .ceil()
        + 1.0;
    let (head, line) = ((m.heading * 1.5).round(), (m.body * 1.5).round());
    let pw = tw + 8.0 * u;
    let r = Rect::new(
        ((w - pw) * 0.5).round(),
        (ht * 0.5 + 24.0 * u).round(),
        pw,
        head + line + 5.0 * u,
    );
    p.card(r);
    let x = r.x + 4.0 * u;
    p.label(
        Rect::new(x, r.y + 2.5 * u, tw, head),
        Face::UiMedium,
        m.heading,
        t.ink,
        title,
    );
    p.label(
        Rect::new(x, r.y + 2.5 * u + head, tw, line),
        Face::Ui,
        m.body,
        t.dim,
        detail,
    );
}

/// Brightness of the HUD with its switch at night, as a share of that by day.
const NIGHT_HUD: f32 = 0.45;

/// The picture of the camera that looks ahead, on the glass of the HUD.
/// `fov_rad` is that of the view and that of the picture; `tone` is brightness
/// and contrast.
pub(crate) fn draw_picture(
    overlay: &mut Overlay,
    height: u32,
    ([x0, y0, x1, y1], [cx, cy]): ([f32; 4], [f32; 2]),
    picture: &Picture,
    fov_rad: (f32, f32),
    [brightness, contrast]: [f32; 2],
) {
    /// Patches across the glass.
    const ACROSS: usize = 48;
    let step = (x1 - x0) / ACROSS as f32;
    if step < 1.0 {
        return;
    }
    let half = 0.5 * height as f32 * (0.5 * fov_rad.1).tan() / (0.5 * fov_rad.0).tan().max(0.05);
    for j in 0..((y1 - y0) / step) as usize {
        for i in 0..ACROSS {
            let (x, y) = (x0 + step * i as f32, y0 + step * j as f32);
            let at = [(x - cx) / half, (y - cy) / half].map(|v| 0.5 + 0.5 * v);
            if at.iter().any(|v| !(0.0..1.0).contains(v)) {
                continue;
            }
            let v = f32::from(picture.at(at[0], at[1])) / 255.0;
            let v = ((v - 0.5) * (0.5 + contrast) + 0.5).clamp(0.0, 1.0);
            let alpha = (150.0 * brightness * v) as u8;
            if alpha > 2 {
                overlay.rect(x, y, step, step, Rgba8([40, 255, 90, alpha]));
            }
        }
    }
}

/// Draws collimated cockpit HUD symbology aligned strictly inside the projected
/// 3D `hud_combiner` pixel rect `[min_x, min_y, max_x, max_y]`.
pub fn draw_cockpit_hud(
    overlay: &mut Overlay,
    width: u32,
    height: u32,
    h: &HudState,
    rect: [f32; 4],
    boresight_screen_xy: [f32; 2],
) {
    let [x0, y0, x1, y1] = rect;
    let pad = 6.0;
    let lx0 = x0 + pad;
    let ly0 = y0 + pad;
    let lx1 = x1 - pad;
    let ly1 = y1 - pad;
    if lx1 - lx0 < 40.0 || ly1 - ly0 < 40.0 {
        draw_hud(overlay, width, height, h);
        return;
    }

    let cx = boresight_screen_xy[0];
    let cy = boresight_screen_xy[1];
    let px_per_rad = (height as f32 * 0.5) / (h.vertical_fov_rad * 0.5).tan().max(0.1);
    let inside = |x: f32, y: f32| x >= lx0 && x <= lx1 && y >= ly0 && y <= ly1;

    let look = &h.look;
    if look.off {
        draw_help_box(overlay, width, height, h);
        return;
    }
    let bright = h.brightness * if look.night { NIGHT_HUD } else { 1.0 };
    overlay.set_opacity(bright);
    if look.test {
        // Lines from corner to corner show whether the picture is square.
        for (a, b) in [([lx0, ly0], [lx1, ly1]), ([lx0, ly1], [lx1, ly0])] {
            overlay.line(a[0], a[1], b[0], b[1], 1.5, HUD_GREEN);
        }
        overlay.rect_outline(lx0, ly0, lx1 - lx0, ly1 - ly0, 1.5, HUD_GREEN);
    }

    // 1. Boresight gun cross.
    if inside(cx, cy) {
        draw_gun_cross(overlay, cx, cy, 2.0, 7.0);
        if h.style == HudStyle::Tactical && h.hit_marker > 0.0 {
            let hm_s = ((ly1 - ly0) / 280.0).clamp(0.65, 1.6);
            draw_hit_marker(overlay, cx, cy, hm_s, h.hit_marker);
        }
    }

    // 2. Flight path marker (velocity vector).
    let fpm_x = (cx + h.beta_rad * px_per_rad).clamp(lx0 + 12.0, lx1 - 12.0);
    let fpm_y = (cy + h.alpha_rad * px_per_rad).clamp(ly0 + 12.0, ly1 - 12.0);
    if look.marker {
        draw_fpm(overlay, fpm_x, fpm_y, 5.0, 7.0);
    }
    if let Some(down) = look.reticle_rad {
        let y = cy + down * px_per_rad;
        if inside(cx, y) {
            overlay.circle(cx, y, 0.025 * px_per_rad, 1.5, HUD_GREEN);
            overlay.circle(cx, y, 1.0, 1.5, HUD_GREEN);
        }
    }
    draw_landing(overlay, [fpm_x, fpm_y], (lx1 - lx0) * 0.16, 1.4, h);

    // 3. Horizon line & pitch ladder inside the combiner glass.
    let (sr, cr) = (-h.roll_rad).sin_cos();
    let max_half = (lx1 - lx0) * 0.34;
    let rungs: &[i32] = if look.ladder {
        &[-20, -10, 0, 10, 20]
    } else {
        &[]
    };
    for &deg in rungs {
        let dy_local = (h.pitch_rad - (deg as f32).to_radians()) * px_per_rad;
        let span = if deg == 0 { max_half } else { max_half * 0.62 };
        let color = if deg == 0 { HUD_GREEN } else { HUD_DIM };
        let to_screen = |lx: f32| (cx + lx * cr - dy_local * sr, cy + lx * sr + dy_local * cr);
        for side in [-1.0_f32, 1.0_f32] {
            let (x0, y0) = to_screen(side * 16.0);
            let (x1, y1) = to_screen(side * span.max(16.0));
            if let Some((a, b)) = clip_segment([x0, y0], [x1, y1], [lx0, ly0, lx1, ly1]) {
                overlay.line(a[0], a[1], b[0], b[1], 1.5, color);
            }
        }
    }

    // Text scales with the combiner's size on screen, not the viewport.
    let t = ((ly1 - ly0) * 0.075).clamp(9.0, 40.0).round();

    // 4. Mode-specific weapon/target symbols clipped to the combiner glass.
    draw_mode_symbology(
        overlay,
        width as f32,
        height as f32,
        cx,
        cy,
        px_per_rad,
        t,
        [lx0, ly0, lx1, ly1],
        h,
    );

    // 5. Compact combiner readouts: heading top, airspeed left, altitude
    //    right, mode, Mach and G along the bottom.
    let mid_x = 0.5 * (lx0 + lx1);
    let mid_y = 0.5 * (ly0 + ly1);
    let lh = t * 1.25;
    if look.scales {
        let heading = format!("{:03.0}", h.heading_deg.rem_euclid(360.0));
        hud_text_centre(overlay, mid_x, ly0 + 2.0, t, HUD_GREEN, &heading);
        let speed = if look.ground_speed {
            format!("G{:.0}", (h.ground_mps * 1.943_844).clamp(0.0, 999.0))
        } else {
            format!("{:.0}", h.cas_kt.clamp(0.0, 999.0))
        };
        hud_text(overlay, lx0 + 2.0, mid_y - t * 0.6, t, HUD_GREEN, &speed);
        let height = if look.radar_height {
            format!("R{:.0}", h.units.altitude(h.agl_m).0.clamp(0.0, 99_999.0))
        } else {
            let above_sea = h.units.altitude(h.altitude_m).0;
            format!("{:.0}", above_sea.clamp(0.0, 99_999.0))
        };
        hud_text_right(overlay, lx1 - 2.0, mid_y - t * 0.6, t, HUD_GREEN, &height);
    }
    if let Some(page) = &look.data {
        let small = (0.7 * t).round();
        for (i, line) in page.lines().enumerate() {
            let y = mid_y + lh * 1.2 + small * 1.2 * i as f32;
            hud_text_centre(overlay, mid_x, y, small, HUD_GREEN, line);
        }
    }
    let mode_tag = weapon_text(h);
    let bottom = (ly1 - lh).max(ly0 + 2.0);
    hud_text(
        overlay,
        lx0 + 2.0,
        bottom - lh,
        t,
        if h.master_arm || !h.armed {
            HUD_GREEN
        } else {
            HUD_AB
        },
        &mode_tag,
    );
    hud_text(
        overlay,
        lx0 + 2.0,
        bottom,
        t,
        HUD_GREEN,
        &format!("M {:.2}", h.mach),
    );
    hud_text_right(
        overlay,
        lx1 - 2.0,
        bottom,
        t,
        if h.nz_g > 7.5 { HUD_WARN } else { HUD_GREEN },
        &format!("{:+.1}G", h.nz_g),
    );
    if let Some((cue, col)) = weapon_cue(h) {
        let max_w = (lx1 - lx0 - 8.0).max(20.0);
        let raw_w = overlay.text_width(Face::Mono, t, cue);
        let cue_t = if raw_w > max_w {
            (t * (max_w / raw_w)).max(8.0)
        } else {
            t
        };
        let cue_y = (bottom - 2.1 * lh).max(ly0 + 2.0 + lh);
        hud_text_centre(overlay, mid_x, cue_y, cue_t, col, cue);
    }
    if let Some(r) = h.bomb.result {
        hud_text_centre(overlay, mid_x, ly0 + 2.0 + lh, t, HUD_GREEN, &r.text());
    }

    draw_help_box(overlay, width, height, h);
}

/// Draws temporary status notes (e.g. weapon feedback, lock lost, kill notice)
/// across all views (cockpit, chase, padlock).
pub fn draw_note(overlay: &mut Overlay, width: u32, height: u32, h: &HudState) {
    if h.note.is_empty() || h.crashed {
        return;
    }
    let (w, ht) = (width as f32, height as f32);
    let t = (ht * 0.022).clamp(12.0, 40.0).round();
    let y = if h.bomb.result.is_some() {
        ht * 0.21
    } else {
        ht * 0.095
    };
    let col = if h.note_amber { HUD_AB } else { HUD_GREEN };
    overlay.set_opacity(h.brightness);
    hud_text_centre(overlay, w * 0.5, y, t, col, h.note);
    overlay.set_opacity(1.0);
}

/// Speed, height and horizon beside the view while the pilot looks away from
/// the HUD, with an arrow towards the nose and the name of the target.
pub fn draw_gaze(overlay: &mut Overlay, width: u32, height: u32, h: &HudState) {
    let Some(g) = h.gaze else {
        return;
    };
    let (w, ht) = (width as f32, height as f32);
    let t = (ht * 0.021).clamp(11.0, 40.0).round();
    let (cx, cy) = (0.5 * w, ht - t * 4.4);
    if !g.note.is_empty() {
        overlay.set_opacity(h.brightness);
        hud_text_centre(overlay, cx, ht * 0.16, t, HUD_GREEN, g.note);
    }
    let shown = ((g.off_nose_rad.to_degrees() - 32.0) / 14.0).clamp(0.0, 1.0);
    if shown <= 0.0 || h.crashed {
        return;
    }
    overlay.set_opacity(h.brightness * shown);
    let r = t * 1.7;
    overlay.circle(cx, cy, r, 1.5, HUD_DIM);
    // Horizon in the ring: bank turns it, pitch moves it up or down.
    let (s, c) = (-h.roll_rad).sin_cos();
    let down = (h.pitch_rad / 0.6).clamp(-0.85, 0.85) * r;
    let half = (r * r - down * down).max(0.0).sqrt();
    let at = |x: f32| (cx + x * c - down * s, cy + x * s + down * c);
    let (a, b) = (at(-half), at(half));
    overlay.line(a.0, a.1, b.0, b.1, 2.0, HUD_GREEN);
    overlay.line(cx - r * 0.35, cy, cx + r * 0.35, cy, 2.0, HUD_GREEN);

    let gap = r + t * 0.9;
    hud_text_right(
        overlay,
        cx - gap,
        cy - t * 0.6,
        t,
        HUD_GREEN,
        &format!("{:.0} KT", h.cas_kt.clamp(0.0, 999.0)),
    );
    let (alt, unit) = h.units.altitude(h.altitude_m);
    let altitude = format!("{:.0} {unit}", alt.clamp(0.0, 99_999.0));
    hud_text(overlay, cx + gap, cy - t * 0.6, t, HUD_GREEN, &altitude);
    if !g.label.is_empty() {
        hud_text_centre(overlay, cx, cy - r - t * 1.6, t, HUD_GREEN, g.label);
    }
    // The nose is on the other side from where the head has turned.
    let side = -g.yaw_rad.signum();
    let tip = cx + side * (gap + t * 7.0);
    for dy in [-0.45, 0.45] {
        overlay.line(tip, cy, tip - side * t * 0.6, cy + dy * t, 2.0, HUD_GREEN);
    }
}

/// Draws the aim circle and the nose, or the virtual stick, over any view.
pub fn draw_steering(overlay: &mut Overlay, width: u32, height: u32, h: &HudState) {
    let (w, ht) = (width as f32, height as f32);
    let s = hud_scale(ht, touch_dpi());
    let line = (1.8 * s).max(1.5);
    // Dark under light, to be seen on snow and at night.
    let ring = |o: &mut Overlay, x: f32, y: f32, r: f32| {
        o.circle(x, y, r, line + 2.0 * s, STEER_SHADE);
        o.circle(x, y, r, line, STEER_MARK);
    };
    overlay.set_opacity(h.brightness);
    match h.steering {
        None => {}
        Some(HudSteering::Circle {
            uv,
            in_front,
            nose_uv,
        }) => {
            let (mut x, mut y) = (uv[0] * w, uv[1] * ht);
            let edge = 26.0 * s;
            let outside = x < edge || y < edge || x > w - edge || y > ht - edge;
            if outside || !in_front {
                // At the edge, on the side where the circle is.
                let (dx, dy) = (x - 0.5 * w, y - 0.5 * ht);
                let far = (dx.abs() / (0.5 * w - edge)).max(dy.abs() / (0.5 * ht - edge));
                let k = 1.0 / far.max(1.0e-3);
                (x, y) = (0.5 * w + dx * k, 0.5 * ht + dy * k);
                ring(overlay, x, y, 6.0 * s);
            } else {
                ring(overlay, x, y, 15.0 * s);
            }
            if let Some([u, v]) = nose_uv {
                let (nx, ny) = (u * w, v * ht);
                for (color, extra) in [(STEER_SHADE, 2.0 * s), (STEER_MARK, 0.0)] {
                    let t = line + extra;
                    for (ax, ay) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                        let (a, b) = (3.0 * s, 8.0 * s);
                        let (x0, y0) = (nx + ax * a, ny + ay * a);
                        overlay.line(x0, y0, nx + ax * b, ny + ay * b, t, color);
                    }
                }
            }
        }
        Some(HudSteering::Stick { right, pull }) => {
            let r = 44.0 * s;
            let (cx, cy) = (0.5 * w, ht * 0.70);
            overlay.circle(cx, cy, r, line * 0.7, STEER_MARK);
            overlay.line(cx - 4.0 * s, cy, cx + 4.0 * s, cy, line * 0.7, STEER_MARK);
            overlay.line(cx, cy - 4.0 * s, cx, cy + 4.0 * s, line * 0.7, STEER_MARK);
            ring(overlay, cx + right * r, cy + pull * r, 5.0 * s);
        }
    }
    overlay.set_opacity(1.0);
}

/// The marker gives way to a locked target, which matters more.
fn guide_shown(h: &HudState) -> bool {
    h.guide.is_some() && h.show_symbology && h.target.is_none() && !h.crashed
}

/// Where the marker goes, and the way its arrow points when the place itself
/// is outside the part of the picture that is free of cards.
fn place_guide(g: &HudGuide, w: f32, ht: f32) -> ([f32; 2], Option<[f32; 2]>) {
    let (cx, cy) = (0.5 * w, 0.5 * ht);
    let (half_w, half_h) = (0.42 * w, 0.31 * ht);
    let (dx, dy) = (g.uv[0] * w - cx, g.uv[1] * ht - cy);
    let far = (dx.abs() / half_w).max(dy.abs() / half_h);
    if g.in_front && far <= 1.0 {
        return ([cx + dx, cy + dy], None);
    }
    let (x, y) = if g.in_front {
        (dx / far, dy / far)
    } else {
        // Behind, only the side to turn to matters.
        let slope = dy / dx.abs().max(1.0);
        (half_w.copysign(dx), (slope * half_w).clamp(-half_h, half_h))
    };
    let len = x.hypot(y).max(1.0);
    ([cx + x, cy + y], Some([x / len, y / len]))
}

/// Tells the pilot to taxi more slowly, in any view.
pub fn draw_taxi_hint(overlay: &mut Overlay, width: u32, height: u32, h: &HudState) {
    if !h.taxi_too_fast || h.crashed || !h.show_symbology {
        return;
    }
    let ht = height as f32;
    let size = (ht * 0.021).clamp(11.0, 40.0).round();
    let text = format!("SLOW DOWN  {:.0} KT", h.ground_mps * 1.943_844);
    overlay.set_opacity(h.brightness);
    hud_text_centre(
        overlay,
        0.5 * width as f32,
        ht * 0.20,
        size,
        HUD_GREEN,
        &text,
    );
    overlay.set_opacity(1.0);
}

/// Draws the mission's marker over any view: a diamond on the place, or an
/// arrow at the side to turn to, with its name and distance.
pub fn draw_guide(overlay: &mut Overlay, width: u32, height: u32, h: &HudState) {
    let Some(g) = h.guide.filter(|_| guide_shown(h)) else {
        return;
    };
    let (w, ht) = (width as f32, height as f32);
    let s = hud_scale(ht, touch_dpi());
    let ([x, y], arrow) = place_guide(&g, w, ht);
    let line = (2.2 * s).max(1.5);
    overlay.set_opacity(h.brightness);
    if let Some([ax, ay]) = arrow {
        let head = |r: f32| {
            let (bx, by) = (x - ax * r * 0.7, y - ay * r * 0.7);
            [
                [x + ax * r, y + ay * r],
                [bx - ay * r * 0.8, by + ax * r * 0.8],
                [bx + ay * r * 0.8, by - ax * r * 0.8],
            ]
        };
        overlay.triangle(head(17.0 * s), STEER_SHADE);
        overlay.triangle(head(13.0 * s), GUIDE_MARK);
    } else {
        let r = 12.0 * s;
        let points = [[x, y - r], [x + r, y], [x, y + r], [x - r, y], [x, y - r]];
        overlay.polyline(&points, line + 2.0 * s, STEER_SHADE);
        overlay.polyline(&points, line, GUIDE_MARK);
    }
    let (distance, unit) = h.units.distance(g.distance_m);
    let text = format!("{} {distance:.1} {unit}", g.label.as_str());
    let size = (14.0 * s).round();
    hud_text_centre(overlay, x, y + 19.0 * s, size, GUIDE_MARK, &text);
    overlay.set_opacity(1.0);
}

fn draw_landing(overlay: &mut Overlay, [x, y]: [f32; 2], full: f32, lw: f32, h: &HudState) {
    let Some([side, up]) = h.landing else {
        return;
    };
    if let Some(d) = side {
        let x = x + d * full;
        overlay.polyline(&[[x, y - full], [x, y + full]], lw, HUD_GREEN);
    }
    if let Some(d) = up {
        let y = y - d * full;
        overlay.polyline(&[[x - full, y], [x + full, y]], lw, HUD_GREEN);
    }
}

fn draw_fpm(overlay: &mut Overlay, x: f32, y: f32, r: f32, wing: f32) {
    overlay.circle(x, y, r, 2.0, HUD_GREEN);
    overlay.line(x - r - wing, y, x - r, y, 2.0, HUD_GREEN);
    overlay.line(x + r, y, x + r + wing, y, 2.0, HUD_GREEN);
    overlay.line(x, y - r, x, y - r - wing * 0.7, 2.0, HUD_GREEN);
}

fn draw_gun_cross(overlay: &mut Overlay, cx: f32, cy: f32, gap: f32, reach: f32) {
    overlay.line(cx - reach, cy, cx - gap, cy, 2.0, HUD_GREEN);
    overlay.line(cx + gap, cy, cx + reach, cy, 2.0, HUD_GREEN);
    overlay.line(cx, cy - reach, cx, cy - gap, 2.0, HUD_GREEN);
    overlay.line(cx, cy + gap, cx, cy + reach, 2.0, HUD_GREEN);
}

/// Crisp X flash around the gun cross when the player lands a gun hit.
fn draw_hit_marker(overlay: &mut Overlay, cx: f32, cy: f32, scale: f32, intensity: f32) {
    let inner = 5.0 * scale;
    let outer = 13.0 * scale;
    let alpha = (245.0 * intensity).round().clamp(0.0, 255.0) as u8;
    let col = Rgba8([255, 205, 80, alpha]);
    let w = (2.2 * scale).max(1.6);
    for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        overlay.line(
            cx + dx * inner,
            cy + dy * inner,
            cx + dx * outer,
            cy + dy * outer,
            w,
            col,
        );
    }
}

/// Directional chevron + stem pointing toward an off-HUD locked target.
fn draw_target_arrow(
    overlay: &mut Overlay,
    cx: f32,
    cy: f32,
    ux: f32,
    uy: f32,
    r: f32,
    color: Rgba8,
) {
    let tip = [cx + ux * r, cy + uy * r];
    let left = [
        cx - ux * r * 0.65 - uy * r * 0.72,
        cy - uy * r * 0.65 + ux * r * 0.72,
    ];
    let right = [
        cx - ux * r * 0.65 + uy * r * 0.72,
        cy - uy * r * 0.65 - ux * r * 0.72,
    ];
    let tail = [cx - ux * r * 0.9, cy - uy * r * 0.9];
    overlay.polyline(&[left, tip, right], 2.2, color);
    overlay.line(tail[0], tail[1], tip[0], tip[1], 2.0, color);
}

/// Four corner brackets around a locked AIM-9 seeker diamond.
fn draw_seeker_brackets(
    overlay: &mut Overlay,
    cx: f32,
    cy: f32,
    half: f32,
    arm: f32,
    color: Rgba8,
) {
    for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let x = cx + sx * half;
        let y = cy + sy * half;
        overlay.line(x, y, x - sx * arm, y, 2.0, color);
        overlay.line(x, y, x, y - sy * arm, 2.0, color);
    }
}

/// Clips segment `a`-`b` to the rectangle `[x0, y0, x1, y1]` (Liang-Barsky).
fn clip_segment(a: [f32; 2], b: [f32; 2], r: [f32; 4]) -> Option<([f32; 2], [f32; 2])> {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let (mut t0, mut t1) = (0.0_f32, 1.0_f32);
    for (p, q) in [
        (-dx, a[0] - r[0]),
        (dx, r[2] - a[0]),
        (-dy, a[1] - r[1]),
        (dy, r[3] - a[1]),
    ] {
        if p.abs() < 1.0e-6 {
            if q < 0.0 {
                return None;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
        }
    }
    (t0 < t1).then(|| {
        (
            [a[0] + dx * t0, a[1] + dy * t0],
            [a[0] + dx * t1, a[1] + dy * t1],
        )
    })
}

#[allow(clippy::too_many_arguments)]
fn draw_mode_symbology(
    overlay: &mut Overlay,
    w: f32,
    ht: f32,
    cx: f32,
    cy: f32,
    px_per_rad: f32,
    text_px: f32,
    bounds: [f32; 4],
    h: &HudState,
) {
    let [bx0, by0, bx1, by1] = bounds;
    let inside = |x: f32, y: f32| x >= bx0 && x <= bx1 && y >= by0 && y <= by1;

    // 0. Unlocked radar contacts in Tactical mode (drawn beneath the locked TD box).
    if h.style == HudStyle::Tactical {
        let small_c = (text_px * 0.85).max(9.0).round();
        for c in h.contacts.iter().flatten() {
            let cx_c = c.screen_u * w;
            let cy_c = c.screen_v * ht;
            if !inside(cx_c, cy_c) {
                continue;
            }
            if c.friendly {
                overlay.circle(cx_c, cy_c, 6.0, 1.5, HUD_FRIEND_DIM);
            } else {
                draw_box_outline(overlay, cx_c, cy_c, 8.0, 1.5, HUD_CONTACT);
                let (d, unit) = h.units.distance(c.range_m);
                let rng_txt = format!("{d:.1}{}", &unit[..1]);
                let tw = overlay.text_width(Face::Mono, small_c, &rng_txt);
                if inside(cx_c + 11.0 + tw, cy_c + small_c * 0.5) {
                    hud_text(
                        overlay,
                        cx_c + 11.0,
                        cy_c - small_c * 0.55,
                        small_c,
                        HUD_CONTACT,
                        &rng_txt,
                    );
                }
            }
        }
    }

    // 1. Target Designator (TD) box for any locked real aircraft.
    if let Some(tgt) = &h.target {
        let tx = tgt.screen_u * w;
        let ty = tgt.screen_v * ht;
        let col = if tgt.friendly { HUD_FRIEND } else { HUD_GREEN };
        if tgt.in_front && inside(tx, ty) {
            draw_box_outline(overlay, tx, ty, 14.0, 2.0, col);
            let rng_txt = tgt.range_text(|m| {
                let (d, unit) = h.units.distance(m);
                format!("{d:.1}{}", &unit[..1])
            });
            if inside(tx + 16.0, ty - 4.0) {
                hud_text(
                    overlay,
                    tx + 16.0,
                    ty - text_px * 0.6,
                    text_px,
                    col,
                    &rng_txt,
                );
            }
        } else {
            // Directional edge-clamped target arrow + off-boresight degrees.
            let dir_x = if tgt.in_front { tx - cx } else { cx - tx };
            let dir_y = if tgt.in_front { ty - cy } else { cy - ty };
            let len = dir_x.hypot(dir_y).max(1e-3);
            let ux = dir_x / len;
            let uy = dir_y / len;
            let r_x = (bx1 - bx0) * 0.42;
            let r_y = (by1 - by0) * 0.42;
            let margin = 18.0;
            let px = (cx + ux * r_x).clamp(bx0 + margin, bx1 - margin);
            let py = (cy + uy * r_y).clamp(by0 + margin, by1 - margin);
            draw_target_arrow(overlay, px, py, ux, uy, 9.0, col);
            let deg_txt = format!("{:.0}°", tgt.off_boresight_deg.clamp(0.0, 180.0));
            let tw = overlay.text_width(Face::Mono, text_px, &deg_txt);
            let lx = (px - ux * 18.0).clamp(bx0 + tw * 0.5 + 2.0, bx1 - tw * 0.5 - 2.0);
            let ly = (py - uy * 18.0 - text_px * 0.55).clamp(by0 + 2.0, by1 - text_px * 1.2);
            hud_text_centre(overlay, lx, ly, text_px, col, &deg_txt);
        }
    }

    match h.mode {
        HudMode::Nav => {
            // The mission's own marker is already there.
            if !guide_shown(h)
                && let Some(sp) = &h.steerpoint
                && let Some([u, v]) = sp.screen_uv
            {
                let sx = u * w;
                let sy = v * ht;
                if inside(sx, sy) {
                    draw_diamond(overlay, sx, sy, 8.0, HUD_GREEN);
                }
            }
        }
        HudMode::Gun => {
            draw_funnel(overlay, w, ht, px_per_rad, bounds, h);
            // Lead aim circle or real LCOS pipper on locked target.
            if let Some(tgt) = &h.target
                && let Some([pu, pv]) = tgt.gun_pipper_uv
            {
                let px = pu * w;
                let py = pv * ht;
                let col = if tgt.gun_hits { HUD_AB } else { HUD_GREEN };
                if h.gun_sight == GunSightMode::Lead && tgt.in_front {
                    let tx = tgt.screen_u * w;
                    let ty = tgt.screen_v * ht;
                    let dx = px - tx;
                    let dy = py - ty;
                    let dist = dx.hypot(dy);
                    if dist > 26.0 {
                        let ux = dx / dist;
                        let uy = dy / dist;
                        let start = [tx + ux * 15.0, ty + uy * 15.0];
                        let end = [px - ux * 12.0, py - uy * 12.0];
                        if let Some((a, b)) = clip_segment(start, end, bounds) {
                            overlay.line(a[0], a[1], b[0], b[1], 1.25, HUD_DIM);
                        }
                    }
                }
                if inside(px, py) {
                    let ring_r = 11.0;
                    draw_reticle_ring(overlay, px, py, ring_r, col);
                    overlay.rect(px - 1.5, py - 1.5, 3.0, 3.0, col);
                    if h.gun_sight == GunSightMode::Lead {
                        let tick = 4.0;
                        for (ax, ay) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                            overlay.line(
                                px + ax * ring_r,
                                py + ay * ring_r,
                                px + ax * (ring_r + tick),
                                py + ay * (ring_r + tick),
                                2.0,
                                col,
                            );
                        }
                    }
                }
            }
        }
        HudMode::Aim9 => {
            // Caged/uncaged AIM-9 IR seeker diamond + outer FOV circle (2.5 deg cone).
            let sx = cx + h.missile.seeker_az_rad * px_per_rad;
            let sy = cy - h.missile.seeker_el_rad * px_per_rad;
            let cone_r = (2.5f32.to_radians() * px_per_rad).clamp(14.0, 44.0);
            if inside(cx, cy) {
                draw_reticle_ring(overlay, cx, cy, cone_r, HUD_DIM);
            }
            if inside(sx, sy) {
                let col = if h.missile.locked { HUD_AB } else { HUD_GREEN };
                draw_diamond(
                    overlay,
                    sx,
                    sy,
                    if h.missile.locked { 10.0 } else { 6.0 },
                    col,
                );
                if h.missile.locked {
                    draw_seeker_brackets(overlay, sx, sy, 13.5, 4.5, col);
                }
                overlay.rect(sx - 1.5, sy - 1.5, 3.0, 3.0, col);
            }
            draw_launch_zone(overlay, text_px, cx, cy, bounds, h);
        }
        HudMode::Aim120 => {
            draw_launch_zone(overlay, text_px, cx, cy, bounds, h);
        }
        HudMode::Bomb => {
            let Some([u, v]) = h.bomb.impact_uv.filter(|_| h.bomb.count > 0) else {
                return;
            };
            // Bomb fall line from the flight path marker down to the mark.
            let from = [cx + h.beta_rad * px_per_rad, cy + h.alpha_rad * px_per_rad];
            let to = [u * w, v * ht];
            let col = if h.bomb.arms { HUD_GREEN } else { HUD_AB };
            let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
            let len = dx.hypot(dy).max(1.0);
            let ring = 11.0;
            if len > 16.0 + ring {
                let at = |d: f32| [from[0] + dx / len * d, from[1] + dy / len * d];
                if let Some((a, b)) = clip_segment(at(16.0), at(len - ring), bounds) {
                    overlay.line(a[0], a[1], b[0], b[1], 2.0, col);
                    if !inside(to[0], to[1]) {
                        // The mark is below the glass: a bar across the end.
                        let (px, py) = (-dy / len * 8.0, dx / len * 8.0);
                        overlay.line(b[0] - px, b[1] - py, b[0] + px, b[1] + py, 2.0, col);
                    }
                }
            }
            if inside(to[0], to[1]) {
                draw_reticle_ring(overlay, to[0], to[1], ring, col);
                overlay.rect(to[0] - 1.5, to[1] - 1.5, 3.0, 3.0, col);
                if inside(to[0] + 60.0, to[1] + text_px) {
                    let fall = format!("{:.0} S", h.bomb.fall_s);
                    hud_text(
                        overlay,
                        to[0] + 18.0,
                        to[1] - text_px * 0.6,
                        text_px,
                        col,
                        &fall,
                    );
                }
            }
        }
    }
}

/// The gunsight funnel: two rails a fighter's wingspan apart, along the rounds
/// that a steady burst would have in the air. Wings that fill it are at the
/// distance where those rounds are.
fn draw_funnel(
    overlay: &mut Overlay,
    w: f32,
    ht: f32,
    px_per_rad: f32,
    bounds: [f32; 4],
    h: &HudState,
) {
    let mut points = [([0.0_f32; 2], 0.0_f32); FUNNEL_POINTS];
    let mut n = 0;
    for p in h.funnel.iter().flatten() {
        points[n] = ([p.uv[0] * w, p.uv[1] * ht], p.half_span_rad * px_per_rad);
        n += 1;
    }
    if n < 2 {
        return;
    }
    // One direction for the whole funnel, across the line from its near to its
    // far end, so the rails never cross when a turn reverses. In straight
    // flight, where the rounds bunch up, it hangs down.
    const HANG_PX: f32 = 20.0;
    let (near, far) = (points[0].0, points[n - 1].0);
    let (dx, dy) = (far[0] - near[0], far[1] - near[1]);
    // Just after a turn reverses the line folds back on itself and shows
    // nothing a pilot could use.
    let step = |w: &[([f32; 2], f32)]| (w[1].0[0] - w[0].0[0]).hypot(w[1].0[1] - w[0].0[1]);
    let path: f32 = points[..n].windows(2).map(step).sum();
    if path > 1.4 * dx.hypot(dy) + 12.0 {
        return;
    }
    let dy = dy + if dy < 0.0 { -HANG_PX } else { HANG_PX };
    let len = dx.hypot(dy);
    let side = [dy / len, -dx / len];
    let (rail_w, rail_col) = if h.gun_sight == GunSightMode::Lead {
        (1.4, HUD_FAINT)
    } else {
        (2.0, HUD_GREEN)
    };
    let mut last: Option<[[f32; 2]; 2]> = None;
    for &(at, half) in &points[..n] {
        let rails = [-half, half].map(|d| [at[0] + side[0] * d, at[1] + side[1] * d]);
        if let Some(prev) = last {
            for (from, to) in prev.into_iter().zip(rails) {
                if let Some((a, b)) = clip_segment(from, to, bounds) {
                    overlay.line(a[0], a[1], b[0], b[1], rail_w, rail_col);
                }
            }
        }
        last = Some(rails);
    }
}

fn draw_box_outline(overlay: &mut Overlay, cx: f32, cy: f32, half: f32, t: f32, color: Rgba8) {
    let full = half * 2.0;
    overlay.rect(cx - half, cy - half, full, t, color);
    overlay.rect(cx - half, cy + half - t, full, t, color);
    overlay.rect(cx - half, cy - half, t, full, color);
    overlay.rect(cx + half - t, cy - half, t, full, color);
}

fn draw_diamond(overlay: &mut Overlay, cx: f32, cy: f32, r: f32, color: Rgba8) {
    let pts = [
        [cx, cy - r],
        [cx + r, cy],
        [cx, cy + r],
        [cx - r, cy],
        [cx, cy - r],
    ];
    overlay.polyline(&pts, 2.0, color);
}

fn draw_reticle_ring(overlay: &mut Overlay, cx: f32, cy: f32, r: f32, color: Rgba8) {
    overlay.circle(cx, cy, r, 2.0, color);
}

/// Bottom-right flight key card (toggle with H). When hidden, a small card
/// says how to show it, unless the player turned hints off.
fn draw_help_box(overlay: &mut Overlay, width: u32, height: u32, h: &HudState) {
    use crate::ui::{Painter, Rect};
    let mut p = Painter::new(overlay, width, height, h.night_cards);
    let u = p.m.unit;
    let line_h = (p.m.small * 1.6).round();
    let place = |pw: f32, ph: f32| {
        Rect::new(
            (width as f32 - 5.0 * u - pw).round(),
            (height as f32 - 5.0 * u - ph).round(),
            pw.round(),
            ph.round(),
        )
    };
    if !h.show_help {
        if h.show_hints {
            let hint = [("H".to_owned(), "Flight keys".to_owned())];
            let tw = p.overlay.text_width(Face::UiMedium, p.m.small, "H")
                + p.overlay.text_width(Face::Ui, p.m.small, "Flight keys")
                + 1.5 * u;
            let r = place(tw + 5.0 * u, line_h + 2.0 * u);
            p.card(r);
            p.key_hints(r.x + 2.5 * u, r.y + u, tw + 2.0, &hint);
        }
        return;
    }
    let flight: [(&str, &str); 10] = [
        ("Mouse", "Steer"),
        ("C + mouse", "Look"),
        ("W/S", "Pitch"),
        ("A/D", "Roll"),
        ("Q/E", "Yaw"),
        ("Shift/Ctrl", "Throttle"),
        ("G", "Gear"),
        ("B", "Airbrake"),
        ("O/J", "Canopy / tailhook"),
        ("F", "FLCS"),
    ];
    let combat: [(&str, &str); 10] = [
        ("LMB / Space", "Fire gun"),
        ("RMB / Enter", "Missile / bomb"),
        ("M", "Switch weapon"),
        ("Tab", "Lock target"),
        ("N", "Master arm"),
        ("X", "Flares & chaff"),
        ("1-4 / V", "View"),
        ("R / T", "Restart"),
        ("F2 / F4", "Controls / music"),
        ("H", "Hide"),
    ];
    let col_width = |items: &[(&str, &str)]| -> f32 {
        let mut widest = 0.0_f32;
        for &(k, a) in items {
            let w = p.overlay.text_width(Face::UiMedium, p.m.small, k)
                + 1.25 * u
                + p.overlay.text_width(Face::Ui, p.m.small, a);
            widest = widest.max(w);
        }
        ((widest + 4.0 * u) / u).ceil() * u
    };
    let col_l = col_width(&flight).max(40.0 * u);
    let col_r = col_width(&combat).max(44.0 * u);
    let gap = 4.0 * u;
    let rows = flight.len().max(combat.len());
    let head_h = line_h + u;
    let r = place(
        col_l + gap + col_r + 6.0 * u,
        head_h + rows as f32 * line_h + 4.0 * u,
    );
    p.card(r);
    let left_x = r.x + 3.0 * u;
    let right_x = left_x + col_l + gap;
    let head_y = r.y + 2.0 * u;
    let ink = p.t.ink;
    p.label(
        Rect::new(left_x, head_y, col_l, line_h),
        Face::UiMedium,
        p.m.small,
        ink,
        "Flight",
    );
    p.label(
        Rect::new(right_x, head_y, col_r, line_h),
        Face::UiMedium,
        p.m.small,
        ink,
        "Combat",
    );
    p.rule(left_x, head_y + line_h, col_l);
    p.rule(right_x, head_y + line_h, col_r);
    let body_y = head_y + head_h;
    for (col_x, col_w, items) in [(left_x, col_l, &flight[..]), (right_x, col_r, &combat[..])] {
        for (i, &(k, a)) in items.iter().enumerate() {
            let y = body_y + i as f32 * line_h;
            let pair = [(k.to_owned(), a.to_owned())];
            p.key_hints(col_x, y, col_w + u, &pair);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_weapon_key_skips_what_a_jet_does_not_have() {
        let run = |aim120s, bombs| {
            let mut mode = HudMode::Nav;
            let mut seen = vec![mode];
            loop {
                mode = mode.next(aim120s, bombs);
                if mode == HudMode::Nav {
                    return seen;
                }
                seen.push(mode);
            }
        };
        let always = [HudMode::Nav, HudMode::Gun, HudMode::Aim9];
        assert_eq!(run(false, false), always);
        assert_eq!(run(false, true).last(), Some(&HudMode::Bomb));
        assert_eq!(run(true, false).last(), Some(&HudMode::Aim120));
        assert_eq!(run(true, true).len(), 5);
    }

    #[test]
    fn the_guide_marks_the_place_or_points_to_it() {
        let place = |uv, in_front| {
            let g = HudGuide {
                uv,
                in_front,
                distance_m: 5_000.0,
                label: SteerName::new("GATE"),
            };
            place_guide(&g, 1280.0, 720.0)
        };
        // Far outside the cockpit's HUD glass, but in the picture.
        assert_eq!(place([0.75, 0.5], true), ([960.0, 360.0], None));
        for (uv, in_front, right) in [
            ([3.0, 0.4], true, true),
            ([-2.0, 0.9], true, false),
            ([0.6, 0.5], false, true),
            ([0.4, 0.5], false, false),
            ([0.5, 0.5], false, true),
            ([0.501, 9.0], false, true),
        ] {
            let ([x, y], arrow) = place(uv, in_front);
            let [ax, _] = arrow.expect("an arrow");
            assert_eq!((x > 640.0, ax > 0.0), (right, right), "{uv:?}");
            assert!((100.0..=1180.0).contains(&x), "{uv:?}: {x}");
            assert!((130.0..=590.0).contains(&y), "{uv:?}: {y}");
        }
    }

    #[test]
    fn the_guide_gives_way_to_a_locked_target() {
        let mut h = HudState::default();
        assert!(!guide_shown(&h));
        h.guide = Some(HudGuide {
            uv: [0.5; 2],
            in_front: true,
            distance_m: 1.0,
            label: SteerName::new("GATE"),
        });
        assert!(guide_shown(&h));
        h.target = Some(HudTargetCue {
            screen_u: 0.5,
            screen_v: 0.5,
            in_front: true,
            range_m: 1.0,
            closure_mps: 0.0,
            off_boresight_deg: 0.0,
            gun_pipper_uv: None,
            gun_hits: false,
            friendly: false,
            jammed: false,
        });
        assert!(!guide_shown(&h));
    }

    #[test]
    fn aviation_units_convert() {
        let a = HudUnits::Aviation;
        assert!((a.altitude(304.8).0 - 1000.0).abs() < 0.01);
        assert!((a.distance(18_520.0).0 - 10.0).abs() < 1e-3);
        assert_eq!(a.climb(10.0), 2000.0);
        assert_eq!(a.fuel(1000.0), "2205 lb");
    }

    #[test]
    fn weapon_text_matches_tactical_and_minimal_styles() {
        let mut h = HudState {
            gun_rounds: 511,
            aim9_count: 2,
            aim120_count: 4,
            bomb: HudBomb {
                count: 2,
                ..HudBomb::default()
            },
            ..HudState::default()
        };
        let check = |h: &mut HudState, style, mode, expected| {
            h.style = style;
            h.mode = mode;
            assert_eq!(weapon_text(h), expected);
        };
        check(&mut h, HudStyle::Tactical, HudMode::Nav, "NAV");
        check(&mut h, HudStyle::Tactical, HudMode::Gun, "GUN 511");
        check(&mut h, HudStyle::Tactical, HudMode::Aim9, "AIM-9 ×2");
        check(&mut h, HudStyle::Tactical, HudMode::Aim120, "AIM-120 ×4");
        check(&mut h, HudStyle::Tactical, HudMode::Bomb, "BOMB ×2");
        check(&mut h, HudStyle::Minimal, HudMode::Nav, "NAV");
        check(&mut h, HudStyle::Minimal, HudMode::Gun, "GUN 511");
        check(&mut h, HudStyle::Minimal, HudMode::Aim9, "9M ×2");
        check(&mut h, HudStyle::Minimal, HudMode::Aim120, "120C ×4");
        check(&mut h, HudStyle::Minimal, HudMode::Bomb, "MK82 ×2");
    }

    #[test]
    fn weapon_cue_covers_tactical_and_minimal_states() {
        let cue = |h: &HudState| weapon_cue(h).map(|(txt, _)| txt);
        let locked_target = |range_m, off_deg, gun_hits| {
            Some(HudTargetCue {
                screen_u: 0.5,
                screen_v: 0.5,
                in_front: true,
                range_m,
                closure_mps: 0.0,
                off_boresight_deg: off_deg,
                gun_pipper_uv: None,
                gun_hits,
                friendly: false,
                jammed: false,
            })
        };

        // Tactical mode
        let mut h = HudState {
            style: HudStyle::Tactical,
            mode: HudMode::Nav,
            radar_hostiles: 1,
            ..HudState::default()
        };
        assert_eq!(cue(&h), Some("TAB TO LOCK"));

        h.mode = HudMode::Gun;
        h.master_arm = false;
        assert_eq!(cue(&h), Some("SAFE — PRESS N"));
        h.master_arm = true;
        h.gun_rounds = 0;
        assert_eq!(cue(&h), Some("GUN EMPTY"));
        h.gun_rounds = 300;
        h.target = locked_target(1_500.0, 5.0, false);
        assert_eq!(cue(&h), Some("GET CLOSER"));
        h.target = locked_target(600.0, 35.0, false);
        assert_eq!(cue(&h), Some("TURN TO TARGET"));
        h.target = locked_target(600.0, 5.0, false);
        h.gun_sight = GunSightMode::Lead;
        assert_eq!(cue(&h), Some("AIM AT RING"));
        h.gun_sight = GunSightMode::Lcos;
        assert_eq!(cue(&h), Some("RING ON TARGET"));
        h.target = locked_target(600.0, 2.0, true);
        assert_eq!(cue(&h), Some("SHOOT"));

        h.mode = HudMode::Aim9;
        h.aim9_count = 0;
        assert_eq!(cue(&h), Some("NO AIM-9"));
        h.aim9_count = 2;
        h.missile = HudMissileCue {
            r_max_m: 6_000.0,
            r_ne_m: 3_000.0,
            r_min_m: 450.0,
            locked: false,
            in_shoot_zone: false,
            ..HudMissileCue::default()
        };
        h.target = locked_target(8_000.0, 5.0, false);
        assert_eq!(cue(&h), Some("TOO FAR"));
        h.target = locked_target(300.0, 5.0, false);
        assert_eq!(cue(&h), Some("TOO CLOSE"));
        h.target = locked_target(2_500.0, 40.0, false);
        assert_eq!(cue(&h), Some("TURN TO TARGET"));
        h.target = locked_target(2_500.0, 10.0, false);
        assert_eq!(cue(&h), Some("TARGET IN CIRCLE"));
        h.missile.locked = true;
        h.missile.in_shoot_zone = true;
        assert_eq!(cue(&h), Some("SHOOT"));

        h.mode = HudMode::Aim120;
        h.aim120_count = 0;
        assert_eq!(cue(&h), Some("NO AIM-120"));
        h.aim120_count = 2;
        h.target = None;
        assert_eq!(cue(&h), Some("TAB TO LOCK"));
        h.target = locked_target(25_000.0, 5.0, false);
        h.missile.r_max_m = 20_000.0;
        h.missile.in_shoot_zone = false;
        assert_eq!(cue(&h), Some("TOO FAR"));
        h.missile.in_shoot_zone = true;
        assert_eq!(cue(&h), Some("SHOOT"));

        h.mode = HudMode::Bomb;
        h.bomb = HudBomb {
            count: 0,
            ..HudBomb::default()
        };
        assert_eq!(cue(&h), Some("NO BOMBS"));
        h.bomb = HudBomb {
            count: 2,
            fall_s: 1.5,
            arms: false,
            ..HudBomb::default()
        };
        assert_eq!(cue(&h), Some("TOO LOW"));

        // Minimal mode preserves classic F-16 cues.
        h.style = HudStyle::Minimal;
        assert_eq!(cue(&h), Some("TOO LOW"));
        h.mode = HudMode::Aim120;
        h.target = None;
        assert_eq!(cue(&h), Some("NO LOCK"));
        h.mode = HudMode::Gun;
        h.target = locked_target(600.0, 5.0, false);
        assert_eq!(cue(&h), None);
        h.target = locked_target(600.0, 5.0, true);
        assert_eq!(cue(&h), Some("SHOOT"));
    }
}
