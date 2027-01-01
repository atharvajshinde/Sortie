//! Sortie: a modern jet combat flight simulator.
//!
//! Opens the main menu; missions and free flight in the F-16C start from
//! there, with 120 Hz 6-DOF and fly-by-wire physics. Pass `--scene sky|lit-mesh|terrain` for
//! deterministic renderer verification & benchmark modes.

#![forbid(unsafe_code)]

mod aftermath;
mod airflow;
mod app_loop;
mod bench;
mod boom;
mod cameras;
mod campaign;
mod cli;
mod cockpit;
mod contrails;
mod crash;
mod crew;
mod drawn;
mod effects_sim;
mod film;
mod films;
mod flexing;
mod game;
mod hangar;
mod input;
mod installs;
mod jets;
mod logbook;
mod map_edge;
mod maps;
mod marks;
mod menu;
mod menu_pointer;
mod mounted;
mod night_film;
mod online;
mod opening_card;
mod others_fire;
mod pacer;
mod packs;
mod pilot;
mod radio;
mod ramp;
mod range;
mod recorder;
mod reel;
mod safe_start;
mod session;
mod settings;
mod sound_reserve;
mod start_place;
mod steering;
mod store;
mod tap_hold;
mod thunder;
mod touch;
mod tour;
mod training;
mod tremor;
mod updater;
mod wardrobe;

use std::process::ExitCode;

use sortie_gl::WindowError;
use sortie_render::capture;

use crate::cli::Command;

#[derive(Debug, thiserror::Error)]
pub(crate) enum AppError {
    #[error("SDL initialisation failed: {0}")]
    Sdl(String),
    #[error(transparent)]
    Window(#[from] WindowError),
    #[error(transparent)]
    Render(#[from] sortie_render::RenderError),
    #[error(transparent)]
    Gl(#[from] sortie_gl::GlError),
    #[error(transparent)]
    Capture(#[from] capture::CaptureError),
    #[error(transparent)]
    Terrain(#[from] sortie_terrain::TerrainError),
    #[error(transparent)]
    Sim(#[from] sortie_sim::SimError),
    #[error(transparent)]
    Asset(#[from] sortie_assets::AssetError),
    #[error(transparent)]
    Script(#[from] sortie_script::ScriptError),
    #[error(transparent)]
    Sky(#[from] sortie_core::sky_state::SkyStateError),
    #[error("the game's data folder was not found; keep it beside the program, or set SORTIE_DATA")]
    MissingDataDir,
}

/// Puts a downloaded pack in its place and says how that went.
fn install_pack(file: &std::path::Path) -> ExitCode {
    eprintln!("Installing {}", file.display());
    let mut said = 0;
    let done = packs::install(file, &app_loop::user_config_dir(), |share| {
        let tenth = (share * 10.0) as u32;
        if tenth > said {
            said = tenth;
            eprintln!("  checked {}%", tenth * 10);
        }
    });
    match done {
        Ok(i) => {
            let title = i.pack.map_or_else(|e| e, |p| p.info().title.clone());
            eprintln!("Installed \"{title}\" as {}", i.path.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("sortie: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Runs the game with these command line options (without the program's name).
pub fn run(args: impl IntoIterator<Item = String>) -> ExitCode {
    let command = match cli::parse(args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("sortie: {e}\n\n{}", cli::USAGE);
            return ExitCode::from(2);
        }
    };
    let opts = match command {
        Command::Help => {
            eprintln!("{}", cli::USAGE);
            return ExitCode::SUCCESS;
        }
        Command::Version => {
            eprintln!("sortie {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Command::InstallPack(file) => return install_pack(&file),
        Command::Run(opts) => opts,
    };
    if let Err(e) = sortie_core::logging::init() {
        eprintln!("sortie: {e}");
    }
    // Runs of a fixed length are silent.
    if opts.frames.is_none() {
        sound_reserve::ensure();
    }
    let Err(failure) = crash::guard(|| app_loop::run(&opts)) else {
        return ExitCode::SUCCESS;
    };
    tracing::error!("{}", failure.reason);
    // Runs of a fixed length are checks, with nobody there to close a window.
    if opts.frames.is_none() {
        let report = failure.write(&app_loop::user_config_dir());
        failure.show(report.as_deref());
    }
    ExitCode::FAILURE
}
