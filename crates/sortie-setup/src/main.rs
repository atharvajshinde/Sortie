//! `sortie-setup`: Sortie's installer, uninstaller, release packer, and
//! crash-safe update swap helper.

#![forbid(unsafe_code)]

mod gui;
mod platform;
mod render;
mod swap_helper;

use std::path::PathBuf;
use std::process::ExitCode;

use sortie_update::{StageProgress, pack_directory};

use crate::gui::{install_from_remote, run_gui};
use crate::platform::{default_install_dir, launch_game, uninstall_files};
use crate::render::{Canvas, ScreenState, ViewModel};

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
  --demo-state <ready|progress|done>
                                 State to draw with --screenshot (default: ready)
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
        let target_dir = dir
            .unwrap_or_else(default_install_dir)
            .to_string_lossy()
            .into_owned();
        let state = match demo_state.as_str() {
            "ready" => ScreenState::Ready {
                version: Some(env!("CARGO_PKG_VERSION").to_owned()),
                size_label: Some("352 MB".to_owned()),
            },
            "progress" => ScreenState::Installing {
                version: env!("CARGO_PKG_VERSION").to_owned(),
                done_bytes: 148_000_000,
                total_bytes: 352_000_000,
                files_done: 64,
                files_total: 142,
                waiting: false,
            },
            "done" => ScreenState::Done {
                version: env!("CARGO_PKG_VERSION").to_owned(),
            },
            other => return Err(format!("unknown --demo-state `{other}`")),
        };
        let vm = ViewModel {
            install_dir: target_dir,
            editing_dir: false,
            desktop_icon: true,
            state,
            hover: (-1, -1),
        };
        let mut canvas = Canvas::new()?;
        canvas.draw(&vm);
        canvas.save_png(&shot_path)?;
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
        return run_gui(Some(target.clone()), Some(target));
    }

    if install_cli {
        let target = dir.unwrap_or_else(default_install_dir);
        let progress = StageProgress::default();
        let ver = install_from_remote(&target, desktop_icon, &progress)?;
        eprintln!("Installed Sortie {ver} into {}", target.display());
        if launch {
            launch_game(&target)?;
        }
        return Ok(());
    }

    run_gui(dir, None)
}
