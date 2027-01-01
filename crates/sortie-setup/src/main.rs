//! `sortie-setup`: Sortie's installer, uninstaller, release packer, and
//! crash-safe update swap helper.

#![forbid(unsafe_code)]

mod canvas;
mod field;
mod gui;
mod platform;
mod render;
mod swap_helper;

use std::path::PathBuf;
use std::process::ExitCode;

use sortie_update::{StageProgress, pack_directory};

use crate::gui::{demo_view, install_from_remote, run_gui};
use crate::platform::{default_install_dir, launch_game, uninstall_files};
use crate::render::Painter;

const USAGE: &str = "\
Usage: sortie-setup [OPTIONS]

With no options, opens the Sortie Setup window.

Options:
  --install                      Install silently without a window
  --uninstall                    Remove Sortie (keeps settings, logbook, films and packs)
  --silent                       Do not open a window during --uninstall
  --dir <PATH>                   Installation folder
  --desktop-icon                 Create a desktop shortcut (silent install)
  --launch                       Launch Sortie when finished
  --apply-update                 Apply a staged update in --dir and verify startup
  --wait-pid <PID>               Wait for this process to exit before swapping files
  --pack-release <SRC> <OUT> <VERSION> <PLATFORM>
                                 Build sortie-<platform>.files and .manifest from SRC into OUT
  --screenshot <PATH>            Render the setup window to a PNG and exit
  --demo-state <ready|update|error|progress|done|uninstall|removed>
                                 State to draw with --screenshot (default: ready)
  --scale <NUMBER>               Size of the window against normal (default: the screen's)
  -h, --help                     Show this help
  -V, --version                  Show the version";

fn main() -> ExitCode {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .try_init();

    match run(std::env::args().skip(1)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("sortie-setup: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn run<I: IntoIterator<Item = String>>(args: I) -> Result<(), String> {
    let mut args = args.into_iter();
    let mut install_cli = false;
    let mut uninstall = false;
    let mut silent = false;
    let mut apply_update = false;
    let mut launch = false;
    let mut desktop_icon = false;
    let mut dir: Option<PathBuf> = None;
    let mut wait_pid: u32 = 0;
    let mut screenshot: Option<PathBuf> = None;
    let mut demo_state = String::from("ready");
    let mut scale: Option<f32> = None;

    while let Some(arg) = args.next() {
        let mut next_val = |flag: &str| {
            args.next()
                .ok_or_else(|| format!("{flag} requires a value"))
        };
        match arg.as_str() {
            "-h" | "--help" => {
                eprintln!("{USAGE}");
                return Ok(());
            }
            "-V" | "--version" => {
                eprintln!("sortie-setup {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "--install" => install_cli = true,
            "--uninstall" => uninstall = true,
            "--silent" => silent = true,
            "--apply-update" => apply_update = true,
            "--launch" => launch = true,
            "--desktop-icon" => desktop_icon = true,
            "--dir" => dir = Some(PathBuf::from(next_val("--dir")?)),
            "--wait-pid" => {
                let s = next_val("--wait-pid")?;
                wait_pid = s.parse().map_err(|_| format!("invalid --wait-pid `{s}`"))?;
            }
            "--screenshot" => screenshot = Some(PathBuf::from(next_val("--screenshot")?)),
            "--demo-state" => demo_state = next_val("--demo-state")?,
            "--scale" => {
                let s = next_val("--scale")?;
                scale = Some(
                    s.parse()
                        .ok()
                        .filter(|v| (0.5..=4.0).contains(v))
                        .ok_or_else(|| format!("invalid --scale `{s}`"))?,
                );
            }
            "--pack-release" => {
                let src = PathBuf::from(next_val("--pack-release <SRC>")?);
                let out = PathBuf::from(next_val("--pack-release <OUT>")?);
                let version = next_val("--pack-release <VERSION>")?;
                let platform = next_val("--pack-release <PLATFORM>")?;
                let summary =
                    pack_directory(&src, &out, &version, &platform).map_err(|e| e.to_string())?;
                eprintln!(
                    "Packed {} files ({} MB raw -> {} MB compressed) into {}",
                    summary.file_count,
                    summary.raw_bytes.div_ceil(1_000_000),
                    summary.packed_bytes.div_ceil(1_000_000),
                    summary.manifest_path.display()
                );
                return Ok(());
            }
            other => return Err(format!("unknown argument `{other}`\n\n{USAGE}")),
        }
    }

    if let Some(shot_path) = screenshot {
        let target = dir.unwrap_or_else(default_install_dir);
        let view = demo_view(&demo_state, &target)?;
        let mut painter = Painter::new(scale.unwrap_or(1.0))?;
        painter.draw(&view);
        painter.canvas.save_png(&shot_path)?;
        return Ok(());
    }

    if apply_update {
        let target = dir.ok_or_else(|| "--apply-update requires --dir".to_owned())?;
        return swap_helper::run(&target, wait_pid, launch);
    }

    if uninstall {
        let target = dir.unwrap_or_else(default_install_dir);
        if silent {
            return uninstall_files(&target);
        }
        return run_gui(target, true, scale);
    }

    if install_cli {
        let target = dir.unwrap_or_else(default_install_dir);
        let progress = StageProgress::default();
        let ver = install_from_remote(&target, desktop_icon, &progress, &|_| {})?;
        eprintln!("Installed Sortie {ver} into {}", target.display());
        if launch {
            launch_game(&target)?;
        }
        return Ok(());
    }

    run_gui(dir.unwrap_or_else(default_install_dir), false, scale)
}
