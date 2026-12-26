//! The Sortie program: starts the game with the options of the command line.

#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    sortie_app::run(std::env::args().skip(1))
}
