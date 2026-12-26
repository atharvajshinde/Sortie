//! Delta release manifests, resumable staging, and crash-safe swap/rollback
//! shared by the in-game updater and the Sortie setup program.

pub mod install_kind;
pub mod manifest;
pub mod pack;
pub mod sha256;
pub mod stage;
pub mod swap;

use std::io;
use std::path::{Path, PathBuf};

pub use install_kind::{InstallKind, game_binary_name, helper_binary_name};
pub use manifest::{
    FORMAT, FileEntry, INSTALLED_MANIFEST, Manifest, RELEASES_PAGE, STATE_DIR, Version,
    current_platform, files_asset_name, files_url, manifest_asset_name, manifest_url, safe_join,
    validate_rel_path,
};
pub use pack::{PackSummary, pack_directory};
pub use stage::{
    DEFAULT_SPARE_BYTES, Plan, StageProgress, Staged, clear_stage, fetch_manifest, plan,
    stage_update,
};
pub use swap::{
    Journal, Phase, Recovery, apply_swap, confirm_launch, is_awaiting_confirm, prepare_swap,
    read_journal, recover_on_start, rollback, write_journal,
};

/// Errors produced by packing, staging, swapping or rolling back an update.
#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("Invalid release manifest: {0}")]
    BadManifest(String),

    #[error("Unsafe path `{path}` in manifest: {why}")]
    UnsafePath { path: String, why: String },

    #[error(transparent)]
    Fetch(#[from] sortie_fetch::FetchError),

    #[error("Not enough space on disk: {} MB needed, {} MB free.", mb(*.need_bytes), mb(*.free_bytes))]
    DiskFull { need_bytes: u64, free_bytes: u64 },

    #[error("{path} is damaged ({why}). Try the update again.")]
    Damaged { path: String, why: String },

    #[error("{path} is in use and could not be replaced: {source}")]
    FileInUse { path: PathBuf, source: io::Error },

    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },

    #[error("No staged update is ready to apply.")]
    NoStagedUpdate,

    #[error("A previous update did not finish and was rolled back.")]
    Interrupted,

    #[error("Cancelled.")]
    Cancelled,
}

fn mb(bytes: u64) -> u64 {
    bytes.div_ceil(1_000_000)
}

/// Copies the swap helper binary to `<install_dir>/.sortie-update/helper[.exe]`
/// so it can replace `sortie` and `sortie-setup` while running.
pub fn spawn_swap_helper(
    install_dir: &Path,
    wait_pid: u32,
    launch_game: bool,
) -> Result<(), UpdateError> {
    let state = install_dir.join(STATE_DIR);
    std::fs::create_dir_all(&state).map_err(|source| UpdateError::Io {
        path: state.clone(),
        source,
    })?;
    let helper_name = helper_binary_name();
    // Prefer the newly staged helper if present, else the installed one.
    let staged_helper = state.join("stage").join(helper_name);
    let installed_helper = install_dir.join(helper_name);
    let source_helper = if staged_helper.is_file() {
        staged_helper
    } else if installed_helper.is_file() {
        installed_helper
    } else {
        return Err(UpdateError::Io {
            path: installed_helper,
            source: io::Error::new(io::ErrorKind::NotFound, "sortie-setup helper not found"),
        });
    };

    #[cfg(windows)]
    let temp_helper = state.join("helper.exe");
    #[cfg(not(windows))]
    let temp_helper = state.join("helper");

    std::fs::copy(&source_helper, &temp_helper).map_err(|source| UpdateError::Io {
        path: temp_helper.clone(),
        source,
    })?;
    #[cfg(unix)]
    let _ = pack::set_executable(&temp_helper, true);

    let mut cmd = std::process::Command::new(&temp_helper);
    cmd.arg("--apply-update")
        .arg("--dir")
        .arg(install_dir)
        .arg("--wait-pid")
        .arg(wait_pid.to_string());
    if launch_game {
        cmd.arg("--launch");
    }
    cmd.spawn().map_err(|source| UpdateError::Io {
        path: temp_helper,
        source,
    })?;
    Ok(())
}
