//! Command-line parsing for `sortie-tools`.

use std::path::PathBuf;

use sortie_core::sky_effects::SkyEffects;
use sortie_core::sky_state::Weather;
use sortie_gl::ApiRequest;
use sortie_net::transport::LinkProfile;
use sortie_render::QualityTier;
use sortie_render::hud_glass::HudGlass;
use sortie_render::people::Stance;

use crate::online_trip::OnlineTripArgs;

/// Options shared by the rendering commands.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderArgs {
    pub api: ApiRequest,
    pub width: u32,
    pub height: u32,
    pub time_s: f32,
    pub out_dir: PathBuf,
}

/// `people-views` options.
#[derive(Debug, Clone, PartialEq)]
pub struct PeopleViewsArgs {
    pub render: RenderArgs,
    /// Only this tier; otherwise Potato and High.
    pub tier: Option<QualityTier>,
    /// Only these people; otherwise all.
    pub looks: Vec<String>,
    /// Only these views; otherwise front, side and face.
    pub views: Vec<String>,
    /// Only this level of detail.
    pub level: Option<usize>,
    /// Pose on the sheet of looks.
    pub stance: Stance,
    pub looks_only: bool,
    pub poses_only: bool,
    /// Every motion as a row of moments, instead of the other sheets.
    pub motions: bool,
}

/// `escape-views` options.
#[derive(Debug, Clone, PartialEq)]
pub struct EscapeViewsArgs {
    pub render: RenderArgs,
    /// Only this tier; otherwise Potato and High.
    pub tier: Option<QualityTier>,
    /// Only these moments; otherwise all.
    pub shots: Vec<String>,
}

/// `cockpit-views` options.
#[derive(Debug, Clone, PartialEq)]
pub struct CockpitViewsArgs {
    pub render: RenderArgs,
    pub tier: QualityTier,
    /// Aircraft id, for example `f16c`.
    pub aircraft: String,
    /// Fill the displays with a made-up test picture instead of the scene's.
    pub test_picture: bool,
    /// Show what the pilot's body does instead of the seven directions.
    pub poses: bool,
    /// Look towards the sun and along the horizon through canopy glass of
    /// this strength instead.
    pub glass: Option<f32>,
    /// Look through this pane of the head-up display at noon, with a low sun
    /// and at night instead, the head in the middle, aside and turned.
    pub hud_glass: Option<HudGlass>,
    /// Look at the controls from close by instead, each at the stop with this
    /// number (or its last), without the pilot.
    pub controls: Option<usize>,
}

/// `jet-views` options.
#[derive(Debug, Clone, PartialEq)]
pub struct JetViewsArgs {
    pub render: RenderArgs,
    pub tier: QualityTier,
    /// Aircraft id, for example `f16c`.
    pub aircraft: String,
    pub lod: usize,
    /// Compare the far models with the full one instead of saving pictures.
    pub check_lods: bool,
    /// Bolt-on loadout id.
    pub loadout: Option<String>,
    /// How many of its stores have left, in release order.
    pub gone: u8,
    /// Liveries to draw, each in a folder of its own if there are several.
    pub liveries: Vec<String>,
    /// Sixteen jets instead, which wear the liveries in turn.
    pub formation: bool,
    /// Camera distance multiplier (1.0 for a fighter, more for a larger aircraft).
    pub scale: f32,
    /// Pose and view names.
    pub shots: Vec<(String, String)>,
}

/// `sky-views` and `sky-lapse` options.
#[derive(Debug, Clone, PartialEq)]
pub struct SkyViewsArgs {
    pub render: RenderArgs,
    pub tier: QualityTier,
    /// Draw only the views whose names contain one of these, without a sheet.
    pub only: Vec<String>,
    /// Cover of the cirrus and the middle layer, 0 to 1, if not the usual.
    pub cover: Option<[f32; 2]>,
    /// Low clouds; the usual ones if empty.
    pub weathers: Vec<Weather>,
    /// Files in `data/sky`, each a row instead of the usual sun heights.
    pub skies: Vec<String>,
    /// Altitudes in metres instead of those of the sheet.
    pub heights_m: Vec<f64>,
    /// Place to stand at, metres in x and z, instead of the usual one.
    pub at_m: Option<[f64; 2]>,
    pub effects: SkyEffects,
}

/// `map-views` options.
#[derive(Debug, Clone, PartialEq)]
pub struct MapViewsArgs {
    pub render: RenderArgs,
    pub tier: QualityTier,
    /// Folder in `data/terrain/`.
    pub map: String,
    /// Name, then x, altitude and z in metres, heading and pitch in degrees.
    pub poses: Vec<(String, [f64; 5])>,
    /// Compass direction and height of the sun, degrees.
    pub sun_deg: [f32; 2],
    /// File in `data/sky`; its hour replaces `sun_deg`.
    pub sky: Option<String>,
    pub weather: Option<Weather>,
    /// Place in the map's list of a ship. The poses are then in its axes: x
    /// to starboard, z astern, heading from its bow.
    pub ship: Option<usize>,
    /// This ship was sunk so many seconds ago.
    pub sunk_s: Option<f64>,
    /// Pack to draw the map with.
    pub pack: Option<PathBuf>,
}

/// `golden` options.
#[derive(Debug, Clone, PartialEq)]
pub struct GoldenArgs {
    pub render: RenderArgs,
    pub golden_dir: PathBuf,
    pub update: bool,
}

/// `compare` options.
#[derive(Debug, Clone, PartialEq)]
pub struct CompareArgs {
    pub first: PathBuf,
    pub second: PathBuf,
    pub diff_out: Option<PathBuf>,
}

/// Quality tier for `bake` and `validate-model`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BakeTier {
    High,
    Potato,
}

/// `bake` options.
#[derive(Debug, Clone, PartialEq)]
pub struct BakeArgs {
    pub input: PathBuf,
    pub out_dir: PathBuf,
    pub id: String,
    pub tier: BakeTier,
    pub cockpit: bool,
    pub lod_targets: [usize; 4],
}

/// `validate-model` options.
#[derive(Debug, Clone, PartialEq)]
pub struct ValidateArgs {
    pub input: PathBuf,
    pub tier: BakeTier,
    pub cockpit: bool,
    pub max_tris: Option<usize>,
    pub expected_length_m: Option<f32>,
}

/// Options for `bake-font`.
#[derive(Debug, Clone, PartialEq)]
pub struct FontArgs {
    pub src_dir: PathBuf,
    pub out_dir: PathBuf,
}

impl Default for FontArgs {
    fn default() -> Self {
        Self {
            src_dir: PathBuf::from("data/fonts/src"),
            out_dir: PathBuf::from("data/fonts"),
        }
    }
}

/// A parsed command.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Shots(RenderArgs),
    Golden(GoldenArgs),
    CockpitViews(CockpitViewsArgs),
    PeopleViews(PeopleViewsArgs),
    EscapeViews(EscapeViewsArgs),
    JetViews(JetViewsArgs),
    SkyViews(SkyViewsArgs),
    SkyLapse(SkyViewsArgs),
    MapViews(MapViewsArgs),
    OnlineTrip(OnlineTripArgs),
    Compare(CompareArgs),
    Bake(BakeArgs),
    ValidateModel(ValidateArgs),
    BakeFont(FontArgs),
    /// Take the pictures out of the LOD1 to LOD3 files in this directory.
    StripFarModels(PathBuf),
    TitleCard(RenderArgs),
    Help,
}

/// Golden images are small so they stay cheap in the repository and fast on
/// llvmpipe, but large enough to show shading detail.
pub const DEFAULT_WIDTH: u32 = 640;
pub const DEFAULT_HEIGHT: u32 = 360;
/// Scene time for captures: mid-rotation, so the lit mesh shows its side.
pub const DEFAULT_TIME_S: f32 = 2.0;

pub const USAGE: &str = "\
Usage:
  sortie-tools shots   [RENDER OPTIONS]            Render every scene to PNG
  sortie-tools golden  [RENDER OPTIONS] [--update] Compare scenes with golden images
  sortie-tools cockpit-views [RENDER OPTIONS] [--tier potato|medium|high] [--aircraft <id>]
                             [--test-picture] [--poses] [--glass 0-3] [--hud-glass real|clear|off]  Render a cockpit (default f16c): forward,
                                                   down, left, right, panel, back and up
                             [--controls <n>]      Look at the controls instead, each at stop n (0 is at rest)
  sortie-tools people-views [RENDER OPTIONS] [--tier potato|medium|high] [--look <NAME>]...
                             [--view front|side|face|back|chest|hands|feet|far]... [--level 0-2]
                             [--stance <NAME>] [--looks-only] [--poses-only]
                                                   Contact sheets of the people of the airbase:
                                                   every look at every level, every pose, and
                                                   all together with their cost in the log
  sortie-tools escape-views [RENDER OPTIONS] [--tier potato|medium|high] [--shot <NAME>]...
                                                   Moments of an ejection side by side: seat,
                                                   drogue, streams, fills, hangs, risers, lies ...
  sortie-tools jet-views [RENDER OPTIONS] [--tier potato|medium|high] [--aircraft <id>]
                             [--lod 0-3] [--loadout <id>] [--gone <n>]
                             [--livery <id>]... [--formation] <POSE:VIEW>...
                                                   Render an aircraft in named poses, for example
                                                   gear-half:nose-gear (a wrong name lists them all)
  sortie-tools jet-views --check-lods [OPTIONS]    Fail if a far model's outline or colours
                                                   drift from the full one
  sortie-tools sky-views [RENDER OPTIONS] [--tier potato|medium|high] [--only <VIEW>]...
                             [--cover <CIRRUS,MIDDLE>] [--weather <NAME>]... [--height <M>]...
                             [--sky <NAME>]... [--at <X,Z>] [--sky-effects <all|none|LIST>]
                                                   Contact sheet of the sky. Rows: sun at 60, 30,
                                                   10, 2, -4 and -12 degrees. Columns: 0.5, 3, 9.5
                                                   and 15 km, each towards, across and away from it.
                                                   --only sun10-3000m-towards draws just that one,
                                                   --weather clear, scattered, broken, overcast,
                                                   storm or all; --height looks from elsewhere;
                                                   --sky shows a day of data/sky as it is, with
                                                   its moon if that gives the light
  sortie-tools sky-lapse [RENDER OPTIONS] [--tier potato|medium|high]
  sortie-tools map-views [RENDER OPTIONS] [--tier potato|medium|high] [--map ID] [--pack FILE]
                         --pose NAME:X,ALT,Z,HDG,PITCH ... [--sun AZ,EL] [--sky NAME] [--weather NAME]
                         [--ship N] [--sunk S]     Poses beside ship N of the map (x to starboard, z astern,
                                                   heading from its bow), sunk S seconds before --time
                                                   One view from 20 degrees of sun to night, a tenth
                                                   of a degree a frame; fails if the picture jumps
  sortie-tools title-card [RENDER OPTIONS]         The opening card at five moments
  sortie-tools online-trip [--map ID] [--jet <id>]... [--ai <n>] [--csv <FILE>]
                         [--link lan|broadband|bad_wifi|long_haul|hostile]
                         [--connect <IP:PORT>] [--wait <S>] [--most <S>] [--repeat]
                                                   Computer pilots play over UDP on this machine:
                                                   all take off from the runway, the first flies
                                                   round, lands and is rearmed. Prints how far own
                                                   and others' jets are from the server's
  sortie-tools compare <A.png> <B.png> [--diff <OUT.png>]
  sortie-tools bake <IN.glb> --id <ID> --out <DIR> [--tier high|potato] [--cockpit]
                                                   Run meshopt optimization & LOD baking
  sortie-tools bake --strip-far <DIR>              Take the pictures out of the LOD1 to LOD3 files
                                                   already in DIR; the game shares LOD0's
  sortie-tools validate-model <IN.glb> [--tier high|potato] [--cockpit] [--max-tris N] [--length-m L]
                                                   Validate a glTF 2.0 model against §6.1-6.3
  sortie-tools bake-font [--src <DIR>] [--out <DIR>]
                                                   Bake the UI fonts to a distance-field atlas
                                                   (default data/fonts/src -> data/fonts)

Render options:
  --gl <auto|desktop|es>  GL API (default: auto)
  --size <WxH>            Capture size (default: 640x360)
  --time <SECONDS>        Scene time (default: 2)
  --out <DIR>             Output directory (default: target/shots, or target/golden for golden)

Golden options:
  --golden-dir <DIR>      Golden images (default: tests/golden)
  --update                Overwrite the golden images instead of comparing

Exit status: 0 success, 1 images differ, 2 error.
Use SDL_VIDEODRIVER=offscreen LIBGL_ALWAYS_SOFTWARE=1 for the llvmpipe reference.";

/// Parses arguments (without the program name).
pub fn parse<I>(args: I) -> Result<Command, String>
where
    I: IntoIterator<Item = String>,
{
    let mut args = args.into_iter();
    let Some(sub) = args.next() else {
        return Ok(Command::Help);
    };
    let rest: Vec<String> = args.collect();
    match sub.as_str() {
        "-h" | "--help" | "help" => Ok(Command::Help),
        "title-card" => {
            let (render, extra) = parse_render(&rest, "target/title-card")?;
            reject_extra(&extra)?;
            Ok(Command::TitleCard(render))
        }
        "shots" => {
            let (render, extra) = parse_render(&rest, "target/shots")?;
            reject_extra(&extra)?;
            Ok(Command::Shots(render))
        }
        "cockpit-views" => {
            let (render, extra) = parse_render(&rest, "target/cockpit")?;
            let mut tier = QualityTier::High;
            let mut test_picture = false;
            let mut poses = false;
            let mut glass = None;
            let mut hud_glass = None;
            let mut controls = None;
            let mut aircraft = "f16c".to_owned();
            let mut it = extra.into_iter();
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--tier" => {
                        let v = it.next().ok_or("--tier needs a value")?;
                        tier = QualityTier::from_name(&v)
                            .ok_or_else(|| format!("unknown --tier value `{v}`"))?;
                    }
                    "--test-picture" => test_picture = true,
                    "--poses" => poses = true,
                    "--hud-glass" => {
                        hud_glass = Some(match it.next().as_deref() {
                            Some("real") => HudGlass::Real,
                            Some("clear") => HudGlass::Clear,
                            Some("off") => HudGlass::Off,
                            _ => return Err("--hud-glass expects real, clear or off".to_owned()),
                        });
                    }
                    "--controls" => {
                        let v = it.next().ok_or("--controls needs a value")?;
                        controls = Some(v.parse().map_err(|_| {
                            format!("--controls expects the number of a stop, got `{v}`")
                        })?);
                    }
                    "--glass" => {
                        let v = it.next().ok_or("--glass needs a value")?;
                        glass = Some(
                            v.parse()
                                .ok()
                                .filter(|g| (0.0..=3.0).contains(g))
                                .ok_or_else(|| format!("--glass expects 0 to 3, got `{v}`"))?,
                        );
                    }
                    "--aircraft" => {
                        aircraft = it.next().ok_or("--aircraft needs a value")?;
                    }
                    other => return Err(format!("unknown argument `{other}`")),
                }
            }
            Ok(Command::CockpitViews(CockpitViewsArgs {
                render,
                tier,
                aircraft,
                test_picture,
                poses,
                glass,
                hud_glass,
                controls,
            }))
        }
        "people-views" => {
            let (mut render, extra) = parse_render(&rest, "target/people")?;
            if !rest.iter().any(|a| a == "--size") {
                (render.width, render.height) = (320, 480);
            }
            let mut out = PeopleViewsArgs {
                render,
                tier: None,
                looks: Vec::new(),
                views: Vec::new(),
                level: None,
                stance: Stance::Relaxed,
                looks_only: false,
                poses_only: false,
                motions: false,
            };
            let mut it = extra.into_iter();
            while let Some(a) = it.next() {
                let mut value = || it.next().ok_or_else(|| format!("{a} needs a value"));
                match a.as_str() {
                    "--tier" => {
                        let v = value()?;
                        let tier = QualityTier::from_name(&v);
                        out.tier = Some(tier.ok_or_else(|| format!("unknown tier `{v}`"))?);
                    }
                    "--look" => out.looks.push(value()?),
                    "--view" => out.views.push(value()?),
                    "--level" => {
                        let level = value()?.parse().ok().filter(|k| *k < 3);
                        out.level = Some(level.ok_or("--level expects 0 to 2")?);
                    }
                    "--stance" => {
                        let v = value()?;
                        let stance = Stance::ALL.into_iter().find(|s| s.name() == v);
                        out.stance = stance.ok_or_else(|| format!("unknown stance `{v}`"))?;
                    }
                    "--looks-only" => out.looks_only = true,
                    "--motions" => out.motions = true,
                    "--poses-only" => out.poses_only = true,
                    _ => return Err(format!("unknown argument `{a}`")),
                }
            }
            Ok(Command::PeopleViews(out))
        }
        "escape-views" => {
            let (render, extra) = parse_render(&rest, "target/escape")?;
            let mut out = EscapeViewsArgs {
                render,
                tier: None,
                shots: Vec::new(),
            };
            let mut it = extra.into_iter();
            while let Some(a) = it.next() {
                let mut value = || it.next().ok_or_else(|| format!("{a} needs a value"));
                match a.as_str() {
                    "--tier" => {
                        let v = value()?;
                        let tier = QualityTier::from_name(&v);
                        out.tier = Some(tier.ok_or_else(|| format!("unknown tier `{v}`"))?);
                    }
                    "--shot" => out.shots.push(value()?),
                    _ => return Err(format!("unknown argument `{a}`")),
                }
            }
            Ok(Command::EscapeViews(out))
        }
        "jet-views" => {
            let (render, extra) = parse_render(&rest, "target/jet")?;
            let mut out = JetViewsArgs {
                render,
                tier: QualityTier::High,
                aircraft: "f16c".to_owned(),
                lod: 0,
                check_lods: false,
                loadout: None,
                gone: 0,
                liveries: Vec::new(),
                formation: false,
                scale: 1.0,
                shots: Vec::new(),
            };
            let mut it = extra.into_iter();
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--loadout" => {
                        out.loadout = Some(it.next().ok_or("--loadout needs a value")?);
                    }
                    "--gone" => {
                        let v = it.next().ok_or("--gone needs a value")?;
                        out.gone = v
                            .parse()
                            .ok()
                            .filter(|n| *n <= 16)
                            .ok_or_else(|| format!("--gone expects 0-16, got `{v}`"))?;
                    }
                    "--tier" => {
                        let v = it.next().ok_or("--tier needs a value")?;
                        out.tier = QualityTier::from_name(&v)
                            .ok_or_else(|| format!("unknown --tier value `{v}`"))?;
                    }
                    "--aircraft" => {
                        out.aircraft = it.next().ok_or("--aircraft needs a value")?;
                    }
                    "--livery" => {
                        out.liveries
                            .push(it.next().ok_or("--livery needs a value")?);
                    }
                    "--formation" => out.formation = true,
                    "--scale" => {
                        let v = it.next().ok_or("--scale needs a value")?;
                        out.scale = v
                            .parse::<f32>()
                            .ok()
                            .filter(|s| s.is_finite() && *s > 0.1 && *s <= 20.0)
                            .ok_or_else(|| format!("--scale expects 0.1..=20.0, got `{v}`"))?;
                    }
                    "--check-lods" => out.check_lods = true,
                    "--lod" => {
                        let v = it.next().ok_or("--lod needs a value")?;
                        out.lod = v
                            .parse()
                            .ok()
                            .filter(|l| *l < 4)
                            .ok_or_else(|| format!("--lod expects 0 to 3, got `{v}`"))?;
                    }
                    shot => {
                        let (pose, view) = shot
                            .split_once(':')
                            .ok_or_else(|| format!("expected POSE:VIEW, got `{shot}`"))?;
                        out.shots.push((pose.to_owned(), view.to_owned()));
                    }
                }
            }
            Ok(Command::JetViews(out))
        }
        name @ ("sky-views" | "sky-lapse") => {
            let lapse = name == "sky-lapse";
            let (render, extra) = parse_render(&rest, "target/sky")?;
            let mut tier = QualityTier::High;
            let mut only = Vec::new();
            let mut cover = None;
            let mut weathers = Vec::new();
            let mut heights_m = Vec::new();
            let mut skies = Vec::new();
            let mut at_m = None;
            let mut effects = SkyEffects::default();
            let mut it = extra.into_iter();
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--tier" => {
                        let v = it.next().ok_or("--tier needs a value")?;
                        tier = QualityTier::from_name(&v)
                            .ok_or_else(|| format!("unknown --tier value `{v}`"))?;
                    }
                    "--at" if !lapse => {
                        let v = it.next().ok_or("--at needs a value")?;
                        let place = v.split_once(',').and_then(|(x, z)| {
                            Some([x.parse::<f64>().ok()?, z.parse::<f64>().ok()?])
                        });
                        at_m = Some(place.ok_or_else(|| format!("--at expects X,Z, got `{v}`"))?);
                    }
                    "--sky-effects" => {
                        let v = it.next().ok_or("--sky-effects needs a value")?;
                        effects = SkyEffects::parse(&v)?;
                    }
                    "--only" if !lapse => only.push(it.next().ok_or("--only needs a value")?),
                    "--weather" if !lapse => {
                        let v = it.next().ok_or("--weather needs a value")?;
                        match Weather::named(&v) {
                            Some(w) => weathers.push(w),
                            None if v == "all" => weathers.extend(Weather::ALL),
                            None => return Err(format!("no weather `{v}`")),
                        }
                    }
                    "--sky" if !lapse => skies.push(it.next().ok_or("--sky needs a value")?),
                    "--height" if !lapse => {
                        let v = it.next().ok_or("--height needs a value")?;
                        let h: Option<f64> = v.parse().ok();
                        let h = h.filter(|h| (0.0..=30_000.0).contains(h));
                        heights_m.push(h.ok_or_else(|| format!("no height `{v}`"))?);
                    }
                    "--cover" if !lapse => {
                        let v = it.next().ok_or("--cover needs a value")?;
                        let parts: Vec<f32> = v.split(',').filter_map(|x| x.parse().ok()).collect();
                        cover = match parts[..] {
                            [c, m] if (0.0..=1.0).contains(&c) && (0.0..=1.0).contains(&m) => {
                                Some([c, m])
                            }
                            _ => return Err(format!("--cover expects two shares, got `{v}`")),
                        };
                    }
                    other => return Err(format!("unknown argument `{other}`")),
                }
            }
            let args = SkyViewsArgs {
                render,
                tier,
                only,
                cover,
                weathers,
                skies,
                heights_m,
                at_m,
                effects,
            };
            Ok(if lapse {
                Command::SkyLapse(args)
            } else {
                Command::SkyViews(args)
            })
        }
        "map-views" => {
            let (render, extra) = parse_render(&rest, "target/map-views")?;
            let mut a = MapViewsArgs {
                render,
                tier: QualityTier::High,
                map: "nordland".to_owned(),
                poses: Vec::new(),
                sun_deg: [200.0, 20.0],
                sky: None,
                weather: None,
                ship: None,
                sunk_s: None,
                pack: None,
            };
            let mut it = extra.into_iter();
            while let Some(flag) = it.next() {
                let v = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
                let bad = || format!("unknown {flag} value `{v}`");
                match flag.as_str() {
                    "--tier" => a.tier = QualityTier::from_name(&v).ok_or_else(bad)?,
                    "--map" => a.map = v,
                    "--sky" => a.sky = Some(v),
                    "--ship" => a.ship = Some(v.parse().map_err(|_| bad())?),
                    "--sunk" => a.sunk_s = Some(v.parse().map_err(|_| bad())?),
                    "--pack" => a.pack = Some(PathBuf::from(v)),
                    "--weather" => a.weather = Some(Weather::named(&v).ok_or_else(bad)?),
                    "--sun" => a.sun_deg = numbers(&v).ok_or_else(bad)?.map(|n| n as f32),
                    "--pose" => {
                        let (name, at) = v.split_once(':').ok_or_else(bad)?;
                        a.poses
                            .push((name.to_owned(), numbers(at).ok_or_else(bad)?));
                    }
                    other => return Err(format!("unknown argument `{other}`")),
                }
            }
            Ok(Command::MapViews(a))
        }
        "golden" => {
            let (render, extra) = parse_render(&rest, "target/golden")?;
            let mut golden_dir = PathBuf::from("tests/golden");
            let mut update = false;
            let mut it = extra.into_iter();
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--update" => update = true,
                    "--golden-dir" => {
                        golden_dir = PathBuf::from(it.next().ok_or("--golden-dir needs a value")?);
                    }
                    other => return Err(format!("unknown argument `{other}`")),
                }
            }
            Ok(Command::Golden(GoldenArgs {
                render,
                golden_dir,
                update,
            }))
        }
        "online-trip" => {
            let mut a = OnlineTripArgs::default();
            let mut jets = Vec::new();
            let mut it = rest.into_iter();
            while let Some(flag) = it.next() {
                if flag == "--repeat" {
                    a.repeat = true;
                    continue;
                }
                let v = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
                let bad = || format!("bad value `{v}` for {flag}");
                let seconds = || {
                    v.parse::<f64>()
                        .ok()
                        .filter(|s| (0.0..=7_200.0).contains(s))
                };
                match flag.as_str() {
                    "--link" => a.link = LinkProfile::named(&v).ok_or_else(bad)?,
                    "--ai" => a.bots = v.parse().map_err(|_| bad())?,
                    "--connect" => a.connect = Some(v.parse().map_err(|_| bad())?),
                    "--wait" => a.wait_s = seconds().ok_or_else(bad)?,
                    "--most" => a.most_s = seconds().ok_or_else(bad)?,
                    "--csv" => a.csv = Some(PathBuf::from(v)),
                    "--jet" => jets.push(v),
                    "--map" => a.map = v,
                    _ => return Err(format!("unknown option `{flag}`")),
                }
            }
            if !jets.is_empty() {
                a.jets = jets;
            }
            Ok(Command::OnlineTrip(a))
        }
        "compare" => {
            let mut positional = Vec::new();
            let mut diff_out = None;
            let mut it = rest.into_iter();
            while let Some(a) = it.next() {
                if a == "--diff" {
                    diff_out = Some(PathBuf::from(it.next().ok_or("--diff needs a value")?));
                } else if a.starts_with("--") {
                    return Err(format!("unknown argument `{a}`"));
                } else {
                    positional.push(PathBuf::from(a));
                }
            }
            let [first, second] = <[PathBuf; 2]>::try_from(positional)
                .map_err(|_| "compare needs exactly two images".to_owned())?;
            Ok(Command::Compare(CompareArgs {
                first,
                second,
                diff_out,
            }))
        }
        "bake" => parse_bake(&rest),
        "validate-model" => parse_validate(&rest),
        "bake-font" => {
            let mut a = FontArgs::default();
            let mut it = rest.iter();
            while let Some(arg) = it.next() {
                match arg.as_str() {
                    "--src" => a.src_dir = PathBuf::from(it.next().ok_or("--src needs a value")?),
                    "--out" => a.out_dir = PathBuf::from(it.next().ok_or("--out needs a value")?),
                    other => return Err(format!("unknown argument `{other}`")),
                }
            }
            Ok(Command::BakeFont(a))
        }
        other => Err(format!("unknown command `{other}`")),
    }
}

/// Exactly `N` numbers with commas between them.
fn numbers<const N: usize>(v: &str) -> Option<[f64; N]> {
    let parts: Result<Vec<f64>, _> = v.split(',').map(|p| p.trim().parse()).collect();
    parts.ok()?.try_into().ok()
}

fn parse_tier(v: &str) -> Result<BakeTier, String> {
    match v {
        "high" => Ok(BakeTier::High),
        "potato" => Ok(BakeTier::Potato),
        other => Err(format!(
            "unknown --tier value `{other}` (expected high|potato)"
        )),
    }
}

fn parse_bake(rest: &[String]) -> Result<Command, String> {
    if let [flag, dir] = rest
        && flag == "--strip-far"
    {
        return Ok(Command::StripFarModels(PathBuf::from(dir)));
    }
    let mut input: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut id: Option<String> = None;
    let mut tier = BakeTier::High;
    let mut cockpit = false;
    let mut lod_targets = [32_000usize, 8_000, 2_000, 400];

    let mut it = rest.iter();
    while let Some(a) = it.next() {
        let mut value = |name: &str| {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match a.as_str() {
            "--out" => out_dir = Some(PathBuf::from(value("--out")?)),
            "--id" => id = Some(value("--id")?),
            "--tier" => tier = parse_tier(&value("--tier")?)?,
            "--cockpit" => cockpit = true,
            "--lod0" => {
                lod_targets[0] = value("--lod0")?
                    .parse()
                    .map_err(|_| "--lod0 expects a positive integer")?;
            }
            "--lod1" => {
                lod_targets[1] = value("--lod1")?
                    .parse()
                    .map_err(|_| "--lod1 expects a positive integer")?;
            }
            "--lod2" => {
                lod_targets[2] = value("--lod2")?
                    .parse()
                    .map_err(|_| "--lod2 expects a positive integer")?;
            }
            "--lod3" => {
                lod_targets[3] = value("--lod3")?
                    .parse()
                    .map_err(|_| "--lod3 expects a positive integer")?;
            }
            other if other.starts_with("--") => return Err(format!("unknown argument `{other}`")),
            pos if input.is_none() => input = Some(PathBuf::from(pos)),
            other => return Err(format!("unexpected positional argument `{other}`")),
        }
    }

    let input = input.ok_or("bake needs an input .glb path")?;
    let id = id.ok_or("bake requires --id <AIRCRAFT_ID>")?;
    let out_dir = out_dir.ok_or("bake requires --out <DIR>")?;
    if cockpit && lod_targets[0] == 32_000 {
        lod_targets[0] = 55_000;
    }
    Ok(Command::Bake(BakeArgs {
        input,
        out_dir,
        id,
        tier,
        cockpit,
        lod_targets,
    }))
}

fn parse_validate(rest: &[String]) -> Result<Command, String> {
    let mut input: Option<PathBuf> = None;
    let mut tier = BakeTier::Potato;
    let mut cockpit = false;
    let mut max_tris = None;
    let mut expected_length_m = None;

    let mut it = rest.iter();
    while let Some(a) = it.next() {
        let mut value = |name: &str| {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match a.as_str() {
            "--tier" => tier = parse_tier(&value("--tier")?)?,
            "--cockpit" => cockpit = true,
            "--max-tris" => {
                max_tris = Some(
                    value("--max-tris")?
                        .parse()
                        .map_err(|_| "--max-tris expects an integer")?,
                );
            }
            "--length-m" => {
                expected_length_m = Some(
                    value("--length-m")?
                        .parse()
                        .map_err(|_| "--length-m expects a number in metres")?,
                );
            }
            other if other.starts_with("--") => return Err(format!("unknown argument `{other}`")),
            pos if input.is_none() => input = Some(PathBuf::from(pos)),
            other => return Err(format!("unexpected positional argument `{other}`")),
        }
    }

    let input = input.ok_or("validate-model needs an input .glb path")?;
    Ok(Command::ValidateModel(ValidateArgs {
        input,
        tier,
        cockpit,
        max_tris,
        expected_length_m,
    }))
}

fn reject_extra(extra: &[String]) -> Result<(), String> {
    match extra.first() {
        Some(a) => Err(format!("unknown argument `{a}`")),
        None => Ok(()),
    }
}

/// Parses the render options and returns the arguments it did not consume.
fn parse_render(args: &[String], default_out: &str) -> Result<(RenderArgs, Vec<String>), String> {
    let mut r = RenderArgs {
        api: ApiRequest::Auto,
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        time_s: DEFAULT_TIME_S,
        out_dir: PathBuf::from(default_out),
    };
    let mut extra = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = |name: &str| {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match a.as_str() {
            "--gl" => {
                r.api = match value("--gl")?.as_str() {
                    "auto" => ApiRequest::Auto,
                    "desktop" => ApiRequest::Desktop,
                    "es" => ApiRequest::Es,
                    other => return Err(format!("unknown --gl value `{other}`")),
                }
            }
            "--size" => {
                let v = value("--size")?;
                let parsed = v
                    .split_once(['x', 'X'])
                    .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)))
                    .filter(|&(w, h)| (16..=8192).contains(&w) && (16..=8192).contains(&h));
                (r.width, r.height) = parsed
                    .ok_or_else(|| format!("--size expects WxH within 16..=8192, got `{v}`"))?;
            }
            "--time" => {
                let v = value("--time")?;
                r.time_s = v
                    .parse()
                    .ok()
                    .filter(|t: &f32| t.is_finite())
                    .ok_or_else(|| format!("--time expects seconds, got `{v}`"))?;
            }
            "--out" => r.out_dir = PathBuf::from(value("--out")?),
            _ => extra.push(a.clone()),
        }
    }
    Ok((r, extra))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<Command, String> {
        parse(args.iter().map(|s| (*s).to_owned()))
    }

    #[test]
    fn defaults() {
        let Ok(Command::Shots(r)) = p(&["shots"]) else {
            panic!("shots should parse");
        };
        assert_eq!((r.width, r.height), (DEFAULT_WIDTH, DEFAULT_HEIGHT));
        assert_eq!(r.out_dir, PathBuf::from("target/shots"));
        assert_eq!(p(&[]), Ok(Command::Help));
    }

    #[test]
    fn map_view_options() {
        let c = p(&["map-views", "--pose", "low:1,2,-3,40,-5", "--sun", "200,8"]);
        let Ok(Command::MapViews(a)) = c else {
            panic!("map-views should parse");
        };
        assert_eq!(a.poses, [("low".to_owned(), [1.0, 2.0, -3.0, 40.0, -5.0])]);
        assert_eq!((a.sun_deg, a.map.as_str()), ([200.0, 8.0], "nordland"));
        assert!(p(&["map-views", "--pose", "low:1,2"]).is_err());
    }

    #[test]
    fn golden_options() {
        let Ok(Command::Golden(g)) = p(&[
            "golden",
            "--gl",
            "es",
            "--update",
            "--golden-dir",
            "g",
            "--size",
            "320x200",
        ]) else {
            panic!("golden should parse");
        };
        assert_eq!(g.render.api, ApiRequest::Es);
        assert!(g.update);
        assert_eq!(g.golden_dir, PathBuf::from("g"));
        assert_eq!((g.render.width, g.render.height), (320, 200));
        assert_eq!(g.render.out_dir, PathBuf::from("target/golden"));
    }

    #[test]
    fn sky_views_options() {
        let Ok(Command::SkyViews(s)) = p(&["sky-views", "--tier", "potato"]) else {
            panic!("sky-views should parse");
        };
        assert_eq!(s.tier, QualityTier::Potato);
        assert_eq!(s.render.out_dir, PathBuf::from("target/sky"));
        assert!(p(&["sky-views", "--tier", "ultra"]).is_err());
        assert!(matches!(p(&["sky-lapse"]), Ok(Command::SkyLapse(_))));
        assert!(p(&["sky-views", "--only", "sun10"]).is_ok());
        assert!(p(&["sky-lapse", "--only", "sun10"]).is_err());
        assert!(p(&["sky-views", "--cover", "0.5,1"]).is_ok());
        assert!(p(&["sky-views", "--cover", "0.5,2"]).is_err());
        assert!(p(&["sky-views", "--weather", "all", "--height", "5200"]).is_ok());
        assert!(p(&["sky-views", "--weather", "hail"]).is_err());
    }

    #[test]
    fn compare_needs_two_images() {
        assert!(p(&["compare", "a.png"]).is_err());
        let Ok(Command::Compare(c)) = p(&["compare", "a.png", "b.png", "--diff", "d.png"]) else {
            panic!("compare should parse");
        };
        assert_eq!(c.diff_out, Some(PathBuf::from("d.png")));
    }

    #[test]
    fn bake_and_validate_options() {
        let Ok(Command::Bake(b)) = p(&[
            "bake", "in.glb", "--id", "f16c", "--out", "out", "--tier", "potato", "--lod1", "7500",
        ]) else {
            panic!("bake should parse");
        };
        assert_eq!(b.id, "f16c");
        assert_eq!(b.tier, BakeTier::Potato);
        assert_eq!(b.lod_targets[1], 7500);

        let Ok(Command::ValidateModel(v)) = p(&[
            "validate-model",
            "f16c.glb",
            "--tier",
            "high",
            "--length-m",
            "15.06",
        ]) else {
            panic!("validate-model should parse");
        };
        assert_eq!(v.tier, BakeTier::High);
        assert_eq!(v.expected_length_m, Some(15.06));
    }

    #[test]
    fn rejects_bad_input() {
        assert!(p(&["shots", "--update"]).is_err());
        assert!(p(&["shots", "--size", "1x1"]).is_err());
        assert!(p(&["shots", "--time", "inf"]).is_err());
        assert!(p(&["bake"]).is_err());
        assert!(p(&["bogus"]).is_err());
    }
}
