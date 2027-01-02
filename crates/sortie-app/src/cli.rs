//! Command-line options.

use sortie_core::ships::ShipKind;
use sortie_core::sky_effects::SkyEffects;
use sortie_core::sky_state::Weather;
use std::path::PathBuf;

use sdl2::keyboard::Keycode;
use sortie_gl::ApiRequest as GlRequest;
use sortie_render::QualityTier;
use sortie_render::scene::TestScene;

use crate::menu::is_page_path;
use crate::session::{CrashDemo, EngineDemo};
use crate::settings::{AirEffects, CanopyGlass, HudPane, MotionBlur};
use crate::start_place::StartPlace;

/// Parsed command-line options.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub gl: GlRequest,
    pub width: u32,
    pub height: u32,
    /// Controls for the fingers, on a screen with this many dots per inch.
    pub touch: Option<f32>,
    pub fullscreen: bool,
    pub vsync: bool,
    /// Exit after this many frames.
    pub frames: Option<u64>,
    /// Write the last frame to this PNG file.
    pub screenshot: Option<PathBuf>,
    /// Print a timing summary to stdout on exit.
    pub bench: bool,
    /// Every frame moves the game on by 1/60 s, however long it took.
    pub fixed_step: bool,
    /// Explicit verification scene (`None` = playable F-16C flight mode!).
    pub scene: Option<TestScene>,
    /// Where the flight begins.
    pub start: StartPlace,
    /// Rendering quality tier; `None` picks one for the GPU.
    pub tier: Option<QualityTier>,
    /// Start with the profiler panel hidden.
    pub no_profiler: bool,
    pub profiler: bool,
    /// Freeze scene time at this many seconds (reproducible frames).
    pub time_s: Option<f32>,
    /// Start in free-fly camera mode over the terrain.
    pub free_fly: bool,
    /// Free-fly camera start: x, altitude, z (m), heading, pitch (deg).
    pub view: Option<[f64; 5]>,
    /// Sun azimuth and elevation in degrees, instead of the scene's own.
    pub sun: Option<[f32; 2]>,
    /// Sky to fly under, by file name in `data/sky/`, instead of the mission's.
    pub sky: Option<String>,
    /// Low clouds to fly under instead of the mission's.
    pub weather: Option<Weather>,
    /// Height at which free flight begins, metres, instead of the map's own.
    pub altitude_m: Option<f64>,
    /// How many times faster than real time the sun moves.
    pub sun_rate: f64,
    /// Initial camera view (`cockpit|chase|flyby|padlock|free`).
    pub camera: Option<String>,
    /// Menu page to open at launch, by path (`settings/graphics`).
    pub open_screen: Option<String>,
    /// Keys to press once the game is up, one per frame.
    pub keys: Vec<Option<Keycode>>,
    /// Ignore installed packs.
    pub no_packs: bool,
    /// Files to treat as dropped on the window.
    pub drops: Vec<PathBuf>,
    /// Map of the first free flight, a folder name in `data/terrain`.
    pub map: Option<String>,
    /// Load a specific Lua mission by id (e.g. `01_training` or `02_intercept`).
    pub mission: Option<String>,
    /// Host an online game with the saved rules, and play in it.
    pub host: bool,
    /// Address of an online game to join.
    pub join: Option<String>,
    /// Jet to fly, a folder name under `data/aircraft`.
    pub aircraft: Option<String>,
    /// Bolt-on loadout id from the jet's `stores.ron`.
    pub loadout: Option<String>,
    /// Livery id from the jet's `liveries.ron`.
    pub livery: Option<String>,
    /// Scripted combat showcase (live gun burst, AIM-9 launch, flares & explosion for screenshots).
    pub combat_demo: bool,
    /// The computer flies the player's jet against one enemy.
    pub dogfight_demo: bool,
    /// Mach number and height above the ground the flight starts at, metres.
    pub start_at: Option<[f64; 2]>,
    /// Bank and pull the turn ring starts with, degrees and `-1..=1`.
    pub turn: Option<[f64; 2]>,
    /// The jet dives at the bombing range and drops its bombs.
    pub bomb_demo: bool,
    /// Dive at the nearest ship of this kind instead.
    pub ship_demo: Option<ShipKind>,
    /// Shows one way to end a flight.
    pub crash_demo: Option<CrashDemo>,
    /// Shows the two engines of a twin one by one.
    pub engine_demo: Option<EngineDemo>,
    /// Metres along the taxi route.
    pub taxi_demo: Option<f64>,
    /// The taxi demo goes on: round the field and back to the stand.
    pub trip_demo: bool,
    /// Folder for a picture of every frame.
    pub record: Option<PathBuf>,
    /// The first of these pictures and of the sound, in seconds; what is
    /// before is flown but not drawn.
    pub record_from_s: f64,
    /// Pictures of `record` for each second of flight.
    pub record_fps: u32,
    /// Pictures without black bars, fades and words.
    pub plain: bool,
    /// Cameras and flight from this file.
    pub reel: Option<PathBuf>,
    /// Camera and hand in the cockpit from this file.
    pub tour: Option<PathBuf>,
    /// Go straight to this second of the mission's film.
    pub film_at: Option<f64>,
    /// 3D resolution scale: `Some(None)` is dynamic, `Some(Some(s))` pinned;
    /// `None` is dynamic in play and 1 for reproducible runs.
    pub render_scale: Option<Option<f32>>,
    /// Motion blur in place of the saved setting.
    pub motion_blur: Option<MotionBlur>,
    /// Cinema mode in place of the saved setting.
    pub cinema: Option<bool>,
    /// Vapour and booms, instead of the saved setting.
    pub air_effects: Option<AirEffects>,
    /// Bending and glare of the canopy; `None` follows the settings.
    pub canopy_glass: Option<CanopyGlass>,
    /// The pane of the head-up display; `None` follows the settings.
    pub hud_glass: Option<HudPane>,
    /// Finishing touches of the sky to draw instead of the saved ones.
    pub sky_effects: Option<SkyEffects>,
    /// Frame rate limit in place of the saved setting.
    pub fps_limit: Option<u16>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            gl: GlRequest::Auto,
            width: 1280,
            height: 720,
            touch: None,
            fullscreen: false,
            vsync: true,
            frames: None,
            screenshot: None,
            bench: false,
            fixed_step: false,
            scene: None,
            start: StartPlace::Air,
            tier: None,
            no_profiler: false,
            profiler: false,
            time_s: None,
            free_fly: false,
            no_packs: false,
            drops: Vec::new(),
            view: None,
            sun: None,
            sky: None,
            weather: None,
            altitude_m: None,
            sun_rate: 1.0,
            camera: None,
            open_screen: None,
            keys: Vec::new(),
            map: None,
            mission: None,
            host: false,
            join: None,
            aircraft: None,
            loadout: None,
            livery: None,
            combat_demo: false,
            dogfight_demo: false,
            start_at: None,
            turn: None,
            bomb_demo: false,
            ship_demo: None,
            crash_demo: None,
            engine_demo: None,
            taxi_demo: None,
            trip_demo: false,
            record: None,
            record_from_s: 0.0,
            record_fps: 30,
            plain: false,
            reel: None,
            tour: None,
            film_at: None,
            render_scale: None,
            motion_blur: None,
            cinema: None,
            air_effects: None,
            canopy_glass: None,
            hud_glass: None,
            sky_effects: None,
            fps_limit: None,
        }
    }
}

impl Options {
    /// Whether the game skips the menu and opens in a flight.
    pub fn starts_in_flight(&self) -> bool {
        self.start != StartPlace::Air
            || self.free_fly
            || self.combat_demo
            || self.dogfight_demo
            || self.bomb_demo
            || self.ship_demo.is_some()
            || self.crash_demo.is_some()
            || self.engine_demo.is_some()
            || self.taxi_demo.is_some()
            || self.trip_demo
            || self.map.is_some()
            || self.mission.is_some()
            || self.camera.is_some()
            || self.frames.is_some()
            || self.bench
    }
}

/// What the command line asks for.
// Parsed once at startup, so the size of `Run` does not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Run(Options),
    Help,
    Version,
    /// Put a downloaded pack in its place and leave.
    InstallPack(PathBuf),
}

/// Frames rendered before a screenshot when `--frames` is not given, so the
/// GPU timer and frame statistics have settled.
pub const DEFAULT_SCREENSHOT_FRAMES: u64 = 60;

pub const USAGE: &str = "\
Usage: sortie [OPTIONS]

With no options, opens the main menu. Missions and free flight are chosen there.

Options:
  --map <ID>                   Map of the flight: sierra (default), nordland, himalayas
  --runway                     Start on the map's runway ready for takeoff
  --parked                     Start on a stand there with everything switched off
  --scene <NAME>               Run a verification scene: sky, lit-mesh, terrain, aircraft-chase, aircraft-cockpit, aircraft-formation
  --tier <potato|medium|high>  Quality tier (default: chosen for the GPU)
  --gl <auto|desktop|es>       GL API to request (default: auto = desktop GL 3.3, then GLES 3.0)
  --size <WxH>                 Window size in pixels (default: 1280x720)
  --touch <dpi>                Controls for the fingers, on a screen with this many dots per inch
  --fullscreen                 Borderless fullscreen at desktop resolution
  --no-vsync                   Do not wait for vertical sync
  --frames <N>                 Exit after N frames
  --screenshot <PATH>          Save the last frame as PNG (implies --frames 60 unless given)
  --free-fly                   Start with free-fly camera controls enabled
  --view <X,ALT,Z,HDG,PITCH>   Free-fly camera start pose in metres and degrees
  --sun <AZIMUTH,ELEVATION>    Sun position in degrees (default: the scene's own)
  --sky <NAME>                 Day and time: dawn, morning, noon, golden_hour, dusk, moonlight, starlight (default: the mission's own)
  --weather <NAME>             Low clouds: clear, scattered, broken, overcast, storm (default: the mission's own)
  --altitude <M>               Height at which free flight begins, 1000 to 15000 m (default: the map's own)
  --sun-rate <X>               Speed of the sun, 0 to 1000 times real time (default: 1)
  --camera <MODE>              Initial view: cockpit, chase, flyby, padlock, free
  --open-menu                  Open the main menu on launch
  --open-controls              Open the controls pages on launch
  --open-screen <PAGE>         Open a menu page on launch, e.g. hangar/parts, settings/sound or pause
  --keys <KEY,KEY...>          Press these keys after launch, one per frame (for screenshots).
                               +90 waits 90 frames, W*30 holds W for 30 frames
  --mission <ID>               Launch directly into a mission: a folder name in data/missions, e.g. 02_intercept
  --host                       Host an online game with the rules set in the menu, and play in it
  --join <ADDRESS>             Join the online game at this address
  --aircraft <ID>              Jet to fly: f16c (default), f15c, fa18c, f22a, f35a, tejas, and xf15,
                               a fictional jet for free flight only
  --loadout <ID>               What the jet carries: light, dogfight (default), intercept, strike,
                               long_range (with fuel tanks)
  --livery <ID>                Paint of the jet: standard, aggressor, display, leader, black; the xf15 has
                               standard, metal, test, black
  --combat-demo                Spawn bandit and fire gun/AIM-9/flares for combat verification
  --dogfight-demo              Watch the computer fly the jet against one enemy, without missiles
  --start-at <MACH,HEIGHT>     Start in the air at this Mach number and height above the ground in metres
  --turn <BANK,PULL>           Start with the turn ring at this bank in degrees and this pull, -1 to 1
  --bomb-demo                  Dive at the bombing range and drop two bombs (needs --loadout strike)
  --ship-demo <NAME>           The same at the nearest ship on the map: cargo, fishing or warship
  --crash-demo <NAME>          Watch a flight end: belly, wreck, wrecks, water, dive, eject, chute or splash
  --engine-demo <NAME>         Print what each engine of a twin does: start (a cold start, one after the other),
                               left-out or right-out (that engine stops in flight)
  --taxi-demo <M>              Watch the computer taxi to the runway, from M metres along the way; 0 starts on the
                               parking spot with the ground crew
  --trip-demo                  Watch it taxi out, fly once round the field, land and come back to the stand
  --record <DIR>               Save every frame as PNG, 30 for each second of flight (see --record-fps), and the sound as sound.wav;
                               online as many as the machine draws
  --record-from <SECONDS>      Fly this long before the first picture of --record, without drawing
  --record-fps <N>             Pictures of --record for each second of flight, 10 to 120 (default: 30)
  --plain                      No panel, cards, black bars or words in the pictures
  --reel <FILE>                Cameras, flight and shots from a file, for videos (see scripts/trailer.py)
  --tour <FILE>                Camera and hand in the cockpit from a file, for videos (see scripts/cockpit_videos.py)
  --film-at <SECONDS>          With --mission 21_moon_shadow: go straight to this second of its film; -3 is just before it
  --profiler                   Start with the profiler panel shown (F3 toggles it)
  --no-profiler                Keep the profiler hidden (the default)
  --time <SECONDS>             Freeze scene time (reproducible screenshots)
  --render-scale <0.4-1|auto>  3D resolution scale (default: the saved setting; 1 with --frames)
  --motion-blur <off|light|full>  Motion blur on Medium and High (default: the saved setting; off with --frames)
  --cinema <on|off>            Wide lens, glare, film colours and grain (default: the saved setting; off with --frames)
  --air-effects <vivid|realistic>  Vapour and booms (default: the saved setting)
  --canopy-glass <off|natural|strong>  Bending and glare of the canopy (default: the saved setting)
  --hud-glass <real|clear|off>  Pane of the head-up display (default: the saved setting)
  --sky-effects <all|none|LIST>  Any of shafts,glory,contrails,lightning,rain,drops (default: the saved setting)
  --fps-limit <N>              Most frames per second, 20 to 1000 (default: the saved setting)
  --bench                      Print a timing summary on exit (use with --frames and --no-vsync)
  --fixed-step                 Move the game on by 1/60 s each frame, so that two runs fly the same
  --install-pack <FILE>        Check a downloaded .sortiepack, copy it to its place and quit
  --no-packs                   Fly without the packs
  --drop <FILE>                Act as if this file was dropped on the window (for checks)
  -h, --help                   Show this help
  -V, --version                Show the version

Default flight keys (F2 in the game changes them):
  W/S or Up/Down   Pitch nose down / up       A/D or Left/Right   Roll left / right
  Q / E            Rudder / nosewheel steer   Shift / Ctrl (=/-)  Throttle up / down (AB > 75%)
  G                Landing gear               B                   Airbrake
  O                Canopy (on the ground)     J                   Tailhook
  K                Wheel brakes               F                   FLCS normal / direct law
  Left Alt         Free the pointer: click cockpit switches
  I                Start a cold jet by itself Z                   Parking brake
  0                Light: off, taxi, landing
  LMB / Space      Fire gun                   RMB / Enter         Launch missile / drop bomb
  M                Weapon / HUD mode          N                   Master arm
  X                Drop flare and chaff       Tab                 Next target
  V                Next view                  1 / 2 / 3 / 4       Cockpit / chase / flyby / padlock
  Mouse            Bank and pull the jet      (Settings, Pilot: turn ring, virtual stick or off)
  C + mouse        Look round; the view stays and the pointer clicks switches, a tap looks ahead
  [ / ]            Zoom out / in
  R / T            Restart airborne / runway  H                   Key hints
  F2               Controls screen            F3                  Profiler
  U / Y            Online: scores / chat
  F4               Music player               P / , / .           Music pause / previous / next
  Esc              Pause menu";

/// The key of each frame, from a list such as `Escape,+90,W*30`.
fn scripted_keys(list: &str) -> Result<Vec<Option<Keycode>>, String> {
    let mut frames = Vec::new();
    for item in list.split(',') {
        let bad = || format!("unknown key `{item}`");
        if let Some(n) = item.strip_prefix('+') {
            let n: u16 = n.parse().map_err(|_| bad())?;
            frames.extend(std::iter::repeat_n(None, n.into()));
            continue;
        }
        let (name, n) = match item.split_once('*') {
            Some((name, n)) if !name.is_empty() => (name, n.parse::<u16>().map_err(|_| bad())?),
            _ => (item, 1),
        };
        let key = Keycode::from_name(name).ok_or_else(bad)?;
        frames.extend(std::iter::repeat_n(Some(key), n.into()));
    }
    Ok(frames)
}

/// Parses arguments (without the program name).
pub fn parse<I>(args: I) -> Result<Command, String>
where
    I: IntoIterator<Item = String>,
{
    let mut opts = Options::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "-V" | "--version" => return Ok(Command::Version),
            "--install-pack" => {
                return Ok(Command::InstallPack(PathBuf::from(value(
                    "--install-pack",
                )?)));
            }
            "--drop" => {
                opts.drops.push(PathBuf::from(value("--drop")?));
            }
            "--no-packs" => opts.no_packs = true,
            "--gl" => {
                opts.gl = match value("--gl")?.as_str() {
                    "auto" => GlRequest::Auto,
                    "desktop" => GlRequest::Desktop,
                    "es" => GlRequest::Es,
                    other => return Err(format!("unknown --gl value `{other}`")),
                }
            }
            "--touch" => {
                let v = value("--touch")?;
                let dpi = v.parse().ok().filter(|d| (60.0..=1000.0).contains(d));
                opts.touch =
                    Some(dpi.ok_or_else(|| format!("--touch expects dots per inch, got `{v}`"))?);
            }
            "--size" => {
                let v = value("--size")?;
                let (w, h) = v
                    .split_once(['x', 'X'])
                    .ok_or_else(|| format!("--size expects WxH, got `{v}`"))?;
                opts.width = parse_dimension(w)?;
                opts.height = parse_dimension(h)?;
            }
            "--fullscreen" => opts.fullscreen = true,
            "--no-vsync" => opts.vsync = false,
            "--runway" => opts.start = StartPlace::Runway,
            "--parked" => opts.start = StartPlace::Parked,
            "--frames" => {
                let v = value("--frames")?;
                let n: u64 = v
                    .parse()
                    .map_err(|_| format!("--frames expects a number, got `{v}`"))?;
                if n == 0 {
                    return Err("--frames must be at least 1".to_owned());
                }
                opts.frames = Some(n);
            }
            "--screenshot" => opts.screenshot = Some(PathBuf::from(value("--screenshot")?)),
            "--bench" => opts.bench = true,
            "--fixed-step" => opts.fixed_step = true,
            "--render-scale" => {
                let v = value("--render-scale")?;
                opts.render_scale = Some(match v.as_str() {
                    "auto" => None,
                    _ => Some(
                        v.parse::<f32>()
                            .ok()
                            .filter(|s| (0.4..=1.0).contains(s))
                            .ok_or_else(|| {
                                format!("--render-scale expects 0.4-1 or auto, got `{v}`")
                            })?,
                    ),
                });
            }
            "--canopy-glass" => {
                opts.canopy_glass = Some(match value("--canopy-glass")?.as_str() {
                    "off" => CanopyGlass::Off,
                    "natural" => CanopyGlass::Natural,
                    "strong" => CanopyGlass::Strong,
                    v => {
                        return Err(format!(
                            "--canopy-glass expects off, natural or strong, got `{v}`"
                        ));
                    }
                });
            }
            "--hud-glass" => {
                opts.hud_glass = Some(match value("--hud-glass")?.as_str() {
                    "real" => HudPane::Real,
                    "clear" => HudPane::Clear,
                    "off" => HudPane::Off,
                    v => return Err(format!("--hud-glass expects real, clear or off, got `{v}`")),
                });
            }
            "--sky-effects" => {
                opts.sky_effects = Some(SkyEffects::parse(&value("--sky-effects")?)?);
            }
            "--motion-blur" => {
                opts.motion_blur = Some(match value("--motion-blur")?.as_str() {
                    "off" => MotionBlur::Off,
                    "light" => MotionBlur::Light,
                    "full" => MotionBlur::Full,
                    v => {
                        return Err(format!(
                            "--motion-blur expects off, light or full, got `{v}`"
                        ));
                    }
                });
            }
            "--cinema" => {
                opts.cinema = Some(match value("--cinema")?.as_str() {
                    "on" => true,
                    "off" => false,
                    v => return Err(format!("--cinema expects on or off, got `{v}`")),
                });
            }
            "--air-effects" => {
                opts.air_effects = Some(match value("--air-effects")?.as_str() {
                    "vivid" => AirEffects::Vivid,
                    "realistic" => AirEffects::Realistic,
                    v => {
                        return Err(format!(
                            "--air-effects expects vivid or realistic, got `{v}`"
                        ));
                    }
                });
            }
            "--fps-limit" => {
                let v = value("--fps-limit")?;
                opts.fps_limit = Some(
                    v.parse()
                        .ok()
                        .filter(|l| (20..=1000).contains(l))
                        .ok_or_else(|| format!("--fps-limit expects 20 to 1000, got `{v}`"))?,
                );
            }
            "--no-profiler" => opts.no_profiler = true,
            "--profiler" => opts.profiler = true,
            "--free-fly" => opts.free_fly = true,
            "--view" => {
                let v = value("--view")?;
                let parts: Vec<f64> = v.split(',').filter_map(|p| p.trim().parse().ok()).collect();
                let pose: [f64; 5] = parts
                    .try_into()
                    .map_err(|_| format!("--view expects x,alt,z,hdg,pitch, got `{v}`"))?;
                opts.view = Some(pose);
                opts.free_fly = true;
            }
            "--sun" => {
                let v = value("--sun")?;
                let parsed = v
                    .split_once(',')
                    .and_then(|(a, e)| {
                        Some([a.trim().parse::<f32>().ok()?, e.trim().parse::<f32>().ok()?])
                    })
                    .filter(|[a, e]| a.is_finite() && (-90.0..=90.0).contains(e))
                    .ok_or_else(|| {
                        format!("--sun expects azimuth,elevation in degrees, got `{v}`")
                    })?;
                opts.sun = Some(parsed);
            }
            "--sky" => opts.sky = Some(value("--sky")?),
            "--weather" => {
                let v = value("--weather")?;
                let w = Weather::named(&v).ok_or_else(|| format!("no weather `{v}`"))?;
                opts.weather = Some(w);
            }
            "--altitude" => {
                let v = value("--altitude")?;
                let height = v.parse().ok().filter(|h| (1e3..=15e3).contains(h));
                opts.altitude_m = Some(
                    height.ok_or_else(|| format!("--altitude expects 1000 to 15000, got `{v}`"))?,
                );
            }
            "--start-at" => {
                let v = value("--start-at")?;
                let parsed = v
                    .split_once(',')
                    .and_then(|(m, h)| Some([m.trim().parse().ok()?, h.trim().parse().ok()?]))
                    .filter(|[m, h]: &[f64; 2]| {
                        (0.3..=3.0).contains(m) && (5.0..=15_000.0).contains(h)
                    })
                    .ok_or_else(|| {
                        format!("--start-at expects Mach 0.3-3 and metres 5-15000, got `{v}`")
                    })?;
                opts.start_at = Some(parsed);
            }
            "--turn" => {
                let v = value("--turn")?;
                let parsed = v
                    .split_once(',')
                    .and_then(|(r, u)| Some([r.trim().parse().ok()?, u.trim().parse().ok()?]))
                    .filter(|a: &[f64; 2]| a[0].abs() <= 80.0 && a[1].abs() <= 1.0)
                    .ok_or_else(|| format!("--turn expects bank,pull such as 45,0.5, got `{v}`"))?;
                opts.turn = Some(parsed);
            }
            "--sun-rate" => {
                let v = value("--sun-rate")?;
                opts.sun_rate = v
                    .parse()
                    .ok()
                    .filter(|r| (0.0..=1000.0).contains(r))
                    .ok_or_else(|| format!("--sun-rate expects 0 to 1000, got `{v}`"))?;
            }
            "--camera" => {
                let v = value("--camera")?;
                match v.as_str() {
                    "cockpit" | "chase" | "flyby" | "padlock" | "free" => opts.camera = Some(v),
                    other => return Err(format!("unknown --camera value `{other}`")),
                }
            }
            "--open-controls" => opts.open_screen = Some("settings/controls".to_owned()),
            "--open-menu" => opts.open_screen = Some("main".to_owned()),
            "--keys" => {
                opts.keys = scripted_keys(&value("--keys")?)?;
            }
            "--open-screen" => {
                let v = value("--open-screen")?;
                if !is_page_path(&v) {
                    return Err(format!("unknown --open-screen page `{v}`"));
                }
                opts.open_screen = Some(v);
            }
            "--map" => opts.map = Some(value("--map")?),
            "--mission" => opts.mission = Some(value("--mission")?),
            "--host" => opts.host = true,
            "--join" => opts.join = Some(value("--join")?),
            "--aircraft" => opts.aircraft = Some(value("--aircraft")?),
            "--loadout" => opts.loadout = Some(value("--loadout")?),
            "--livery" => opts.livery = Some(value("--livery")?),
            "--combat-demo" => opts.combat_demo = true,
            "--dogfight-demo" => opts.dogfight_demo = true,
            "--bomb-demo" => opts.bomb_demo = true,
            "--ship-demo" => {
                let v = value("--ship-demo")?;
                let kind = ShipKind::from_name(&v);
                opts.ship_demo = Some(kind.ok_or_else(|| format!("unknown ship `{v}`"))?);
            }
            "--crash-demo" => {
                let v = value("--crash-demo")?;
                let demo = CrashDemo::from_name(&v);
                opts.crash_demo = Some(demo.ok_or_else(|| format!("unknown crash demo `{v}`"))?);
            }
            "--engine-demo" => {
                let v = value("--engine-demo")?;
                let demo = EngineDemo::from_name(&v);
                let demo = demo.ok_or_else(|| format!("unknown engine demo `{v}`"))?;
                if demo == EngineDemo::Start {
                    opts.start = StartPlace::Parked;
                }
                opts.engine_demo = Some(demo);
            }
            "--trip-demo" => opts.trip_demo = true,
            "--taxi-demo" => {
                let v = value("--taxi-demo")?;
                let m = v.parse::<f64>().ok();
                let m = m.filter(|m| (0.0..=10_000.0).contains(m));
                opts.taxi_demo =
                    Some(m.ok_or_else(|| {
                        format!("--taxi-demo expects 0 to 10000 metres, got `{v}`")
                    })?);
            }
            "--record" => opts.record = Some(PathBuf::from(value("--record")?)),
            "--record-from" => {
                let v = value("--record-from")?;
                let s = v.parse().ok();
                opts.record_from_s = s
                    .filter(|s| (0.0..=600.0).contains(s))
                    .ok_or_else(|| format!("--record-from expects 0 to 600 seconds, got `{v}`"))?;
            }
            "--record-fps" => {
                let v = value("--record-fps")?;
                opts.record_fps = (v.parse().ok())
                    .filter(|n| (10..=120).contains(n))
                    .ok_or_else(|| format!("--record-fps expects 10 to 120, got `{v}`"))?;
            }
            "--tour" => opts.tour = Some(PathBuf::from(value("--tour")?)),
            "--reel" => opts.reel = Some(PathBuf::from(value("--reel")?)),
            "--plain" => opts.plain = true,
            "--film-at" => {
                let v = value("--film-at")?;
                opts.film_at = Some(
                    v.parse()
                        .ok()
                        .filter(|s| (-3.0..=120.0).contains(s))
                        .ok_or_else(|| format!("--film-at expects -3 to 120 seconds, got `{v}`"))?,
                );
            }
            "--scene" => {
                let v = value("--scene")?;
                opts.scene =
                    Some(TestScene::from_name(&v).ok_or_else(|| format!("unknown scene `{v}`"))?);
            }
            "--tier" => {
                let v = value("--tier")?;
                opts.tier =
                    Some(QualityTier::from_name(&v).ok_or_else(|| format!("unknown tier `{v}`"))?);
            }
            "--time" => {
                let v = value("--time")?;
                let t: f32 = v
                    .parse()
                    .ok()
                    .filter(|t: &f32| t.is_finite())
                    .ok_or_else(|| format!("--time expects seconds, got `{v}`"))?;
                opts.time_s = Some(t);
            }
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    if opts.screenshot.is_some() && opts.frames.is_none() {
        opts.frames = Some(DEFAULT_SCREENSHOT_FRAMES);
    }
    Ok(Command::Run(opts))
}

fn parse_dimension(s: &str) -> Result<u32, String> {
    let v: u32 = s
        .trim()
        .parse()
        .map_err(|_| format!("invalid dimension `{s}`"))?;
    if !(64..=16384).contains(&v) {
        return Err(format!("dimension {v} out of range 64..=16384"));
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Result<Options, String> {
        match parse(args.iter().map(|s| (*s).to_owned()))? {
            Command::Run(o) => Ok(o),
            other => Err(format!("unexpected {other:?}")),
        }
    }

    #[test]
    fn picture_and_pace_options() {
        let o = run(&["--motion-blur", "full", "--fps-limit", "60"]).expect("valid");
        assert_eq!(o.motion_blur, Some(MotionBlur::Full));
        assert_eq!(o.fps_limit, Some(60));
        assert!(run(&["--fps-limit", "5"]).is_err());
        assert!(run(&["--motion-blur", "maybe"]).is_err());
        let o = run(&["--cinema", "on"]).expect("valid");
        assert_eq!(o.cinema, Some(true));
        assert!(run(&["--cinema", "maybe"]).is_err());
        let o = run(&["--canopy-glass", "strong"]).expect("valid");
        assert_eq!(o.canopy_glass, Some(CanopyGlass::Strong));
        assert!(run(&["--canopy-glass", "thick"]).is_err());
        let o = run(&["--hud-glass", "clear"]).expect("valid");
        assert_eq!(o.hud_glass, Some(HudPane::Clear));
        assert!(run(&["--hud-glass", "thick"]).is_err());
        let o = run(&["--sky-effects", "rain,drops"]).expect("valid");
        assert!(o.sky_effects.is_some_and(|e| e.rain && e.drops && !e.glory));
        assert!(run(&["--sky-effects", "snow"]).is_err());
        let o = run(&["--altitude", "10000"]).expect("valid");
        assert_eq!(o.altitude_m, Some(10_000.0));
        assert!(run(&["--altitude", "10"]).is_err());
        let o = run(&["--render-scale", "0.4"]).expect("valid");
        assert_eq!(o.render_scale, Some(Some(0.4)));
    }

    #[test]
    fn defaults() {
        assert_eq!(run(&[]), Ok(Options::default()));
    }

    #[test]
    fn full_option_set() {
        let o = run(&[
            "--gl",
            "es",
            "--size",
            "800x600",
            "--no-vsync",
            "--frames",
            "10",
            "--bench",
            "--fullscreen",
            "--scene",
            "sky",
            "--tier",
            "potato",
            "--free-fly",
            "--runway",
            "--time",
            "2.5",
            "--map",
            "nordland",
        ])
        .expect("valid");
        assert_eq!(o.scene, Some(TestScene::Sky));
        assert_eq!(o.map.as_deref(), Some("nordland"));
        assert_eq!(o.tier, Some(QualityTier::Potato));
        assert!(o.free_fly && o.start == StartPlace::Runway);
        assert_eq!(o.time_s, Some(2.5));
        assert_eq!(o.gl, GlRequest::Es);
        assert_eq!((o.width, o.height), (800, 600));
        assert!(!o.vsync && o.bench && o.fullscreen);
        assert_eq!(o.frames, Some(10));
    }

    #[test]
    fn screenshot_implies_frames() {
        let o = run(&["--screenshot", "a.png"]).expect("valid");
        assert_eq!(o.frames, Some(DEFAULT_SCREENSHOT_FRAMES));
        let o = run(&["--screenshot", "a.png", "--frames", "3"]).expect("valid");
        assert_eq!(o.frames, Some(3));
    }

    #[test]
    fn sun_position() {
        let o = run(&["--sun", "250,-4"]).expect("valid");
        assert_eq!(o.sun, Some([250.0, -4.0]));
        for bad in ["250", "250,91", "a,b", "NaN,4"] {
            assert!(run(&["--sun", bad]).is_err(), "{bad}");
        }
    }

    #[test]
    fn sky_and_sun_rate() {
        let o = run(&["--sky", "dusk", "--sun-rate", "60"]).expect("valid");
        assert_eq!((o.sky.as_deref(), o.sun_rate), (Some("dusk"), 60.0));
        assert_eq!(run(&[]).expect("valid").sun_rate, 1.0);
        let o = run(&["--weather", "storm"]).expect("valid");
        assert_eq!(o.weather, Some(Weather::Storm));
        assert!(run(&["--weather", "hail"]).is_err());
        for bad in ["-1", "fast", "NaN", "5000"] {
            assert!(run(&["--sun-rate", bad]).is_err(), "{bad}");
        }
    }

    #[test]
    fn rejects_bad_input() {
        assert!(run(&["--gl", "vulkan"]).is_err());
        assert!(run(&["--size", "800"]).is_err());
        assert!(run(&["--size", "10x10"]).is_err());
        assert!(run(&["--frames", "0"]).is_err());
        assert!(run(&["--frames"]).is_err());
        assert!(run(&["--wat"]).is_err());
        assert!(run(&["--scene", "moon"]).is_err());
        assert!(run(&["--tier", "ultra"]).is_err());
        assert!(run(&["--time", "NaN"]).is_err());
        assert!(run(&["--open-screen", "shop"]).is_err());
        assert!(run(&["--keys", "Down,Wat"]).is_err());
        assert!(run(&["--keys", "+x"]).is_err());
        assert!(run(&["--keys", "W*"]).is_err());
    }

    #[test]
    fn scripted_keys_wait_and_hold() {
        let (w, esc) = (Some(Keycode::W), Some(Keycode::Escape));
        assert_eq!(
            scripted_keys("Escape,+2,W*3"),
            Ok(vec![esc, None, None, w, w, w])
        );
    }

    #[test]
    fn help_and_version() {
        assert_eq!(parse(["--help".to_owned()]), Ok(Command::Help));
        assert_eq!(parse(["-V".to_owned()]), Ok(Command::Version));
        assert_eq!(
            parse(["--install-pack".to_owned(), "a.sortiepack".to_owned()]),
            Ok(Command::InstallPack(PathBuf::from("a.sortiepack")))
        );
        assert!(parse(["--install-pack".to_owned()]).is_err());
    }
}
