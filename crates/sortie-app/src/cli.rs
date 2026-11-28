//! Command-line options.

use std::path::PathBuf;

/// Which GL API family to request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlRequest {
    /// Desktop GL first, then GLES.
    Auto,
    /// Desktop OpenGL only.
    Desktop,
    /// OpenGL ES only.
    Es,
}

/// Parsed command-line options.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub gl: GlRequest,
    pub width: u32,
    pub height: u32,
    pub fullscreen: bool,
    pub vsync: bool,
    /// Exit after this many frames.
    pub frames: Option<u64>,
    /// Write the last frame to this PNG file.
    pub screenshot: Option<PathBuf>,
    /// Print a timing summary to stdout on exit.
    pub bench: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            gl: GlRequest::Auto,
            width: 1280,
            height: 720,
            fullscreen: false,
            vsync: true,
            frames: None,
            screenshot: None,
            bench: false,
        }
    }
}

/// What the command line asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Run(Options),
    Help,
    Version,
}

/// Frames rendered before a screenshot when `--frames` is not given, so the
/// GPU timer and frame statistics have settled.
pub const DEFAULT_SCREENSHOT_FRAMES: u64 = 60;

pub const USAGE: &str = "\
Usage: sortie [OPTIONS]

Options:
  --gl <auto|desktop|es>  GL API to request (default: auto = desktop GL 3.1, then GLES 3.0)
  --size <WxH>            Window size in pixels (default: 1280x720)
  --fullscreen            Borderless fullscreen at desktop resolution
  --no-vsync              Do not wait for vertical sync
  --frames <N>            Exit after N frames
  --screenshot <PATH>     Save the last frame as PNG (implies --frames 60 unless given)
  --bench                 Print a timing summary on exit (use with --frames and --no-vsync)
  -h, --help              Show this help
  -V, --version           Show the version

Keys: Esc quits, F3 toggles the profiler.
Environment: RUST_LOG sets log filtering; LIBGL_ALWAYS_SOFTWARE=1 forces Mesa llvmpipe;
SDL_VIDEODRIVER=offscreen renders without a window (EGL).";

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
            "--gl" => {
                opts.gl = match value("--gl")?.as_str() {
                    "auto" => GlRequest::Auto,
                    "desktop" => GlRequest::Desktop,
                    "es" => GlRequest::Es,
                    other => return Err(format!("unknown --gl value `{other}`")),
                }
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
        ])
        .expect("valid");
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
    fn rejects_bad_input() {
        assert!(run(&["--gl", "vulkan"]).is_err());
        assert!(run(&["--size", "800"]).is_err());
        assert!(run(&["--size", "10x10"]).is_err());
        assert!(run(&["--frames", "0"]).is_err());
        assert!(run(&["--frames"]).is_err());
        assert!(run(&["--wat"]).is_err());
    }

    #[test]
    fn help_and_version() {
        assert_eq!(parse(["--help".to_owned()]), Ok(Command::Help));
        assert_eq!(parse(["-V".to_owned()]), Ok(Command::Version));
    }
}
