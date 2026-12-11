//! Command-line parsing for `sortie-tools`.

use std::path::PathBuf;

use sortie_gl::ApiRequest;

/// Options shared by the rendering commands.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderArgs {
    pub api: ApiRequest,
    pub width: u32,
    pub height: u32,
    pub time_s: f32,
    pub out_dir: PathBuf,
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

/// `terrain` options.
#[derive(Debug, Clone, PartialEq)]
pub struct TerrainArgs {
    /// Terrain directory to write.
    pub out_dir: PathBuf,
    /// Where to write the top-down preview, if anywhere.
    pub preview: Option<PathBuf>,
    /// Generate the small test map instead of the full Vale.
    pub test_map: bool,
}

/// A parsed command.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Shots(RenderArgs),
    Terrain(TerrainArgs),
    Golden(GoldenArgs),
    Compare(CompareArgs),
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
  sortie-tools compare <A.png> <B.png> [--diff <OUT.png>]
  sortie-tools terrain [--out <DIR>] [--preview <PNG>] [--test-map]
                                                   Generate the Vale terrain

Render options:
  --gl <auto|desktop|es>  GL API (default: auto)
  --size <WxH>            Capture size (default: 640x360)
  --time <SECONDS>        Scene time (default: 2)
  --out <DIR>             Output directory (default: target/shots, or target/golden for golden)

Terrain options:
  --out <DIR>             Terrain directory (default: data/terrain/vale)
  --preview <PNG>         Also write a shaded top-down preview
  --test-map              Generate the small, fast test map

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
        "shots" => {
            let (render, extra) = parse_render(&rest, "target/shots")?;
            reject_extra(&extra)?;
            Ok(Command::Shots(render))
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
        "terrain" => {
            let mut t = TerrainArgs {
                out_dir: PathBuf::from("data/terrain/vale"),
                preview: None,
                test_map: false,
            };
            let mut it = rest.into_iter();
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--out" => t.out_dir = PathBuf::from(it.next().ok_or("--out needs a value")?),
                    "--preview" => {
                        t.preview =
                            Some(PathBuf::from(it.next().ok_or("--preview needs a value")?));
                    }
                    "--test-map" => t.test_map = true,
                    other => return Err(format!("unknown argument `{other}`")),
                }
            }
            Ok(Command::Terrain(t))
        }
        other => Err(format!("unknown command `{other}`")),
    }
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
    fn compare_needs_two_images() {
        assert!(p(&["compare", "a.png"]).is_err());
        let Ok(Command::Compare(c)) = p(&["compare", "a.png", "b.png", "--diff", "d.png"]) else {
            panic!("compare should parse");
        };
        assert_eq!(c.diff_out, Some(PathBuf::from("d.png")));
    }

    #[test]
    fn terrain_options() {
        let Ok(Command::Terrain(t)) = p(&["terrain", "--preview", "p.png", "--test-map"]) else {
            panic!("terrain should parse");
        };
        assert_eq!(t.out_dir, PathBuf::from("data/terrain/vale"));
        assert_eq!(t.preview, Some(PathBuf::from("p.png")));
        assert!(t.test_map);
        assert!(p(&["terrain", "--bogus"]).is_err());
    }

    #[test]
    fn rejects_bad_input() {
        assert!(p(&["shots", "--update"]).is_err());
        assert!(p(&["shots", "--size", "1x1"]).is_err());
        assert!(p(&["shots", "--time", "inf"]).is_err());
        assert!(p(&["bake"]).is_err());
    }
}
