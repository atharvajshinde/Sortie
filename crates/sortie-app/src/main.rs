//! Sortie: a modern jet combat flight simulator.
//!
//! Launches directly into playable F-16C Block 50 flight over the real-world
//! Sierra Range (Owens Valley & Mt. Whitney) with 120 Hz 6-DOF + FLCS
//! fly-by-wire physics, modern fighter HUD, Chase & Cockpit views, and
//! keyboard/joystick controls. Pass `--scene sky|lit-mesh|terrain` for
//! deterministic renderer verification & benchmark modes.

#![forbid(unsafe_code)]

mod app_loop;
mod cameras;
mod cli;
mod effects_sim;
mod input;
mod menu_backdrop;
mod menu_pointer;
mod menu_ui;
mod music_ui;
mod rebind_ui;
mod session;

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
    #[error("data directory not found (set SORTIE_DATA or run from repo root)")]
    MissingDataDir,
}

fn main() -> ExitCode {
    let command = match cli::parse(std::env::args().skip(1)) {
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
        Command::Run(opts) => opts,
    };
    if let Err(e) = sortie_core::logging::init() {
        eprintln!("sortie: {e}");
    }
    match app_loop::run(&opts) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("{e}");
            ExitCode::FAILURE
        }
    }
}
