//! Power-cut-safe file swap, startup verification and automatic rollback.
//!
//! State lives in `<install_dir>/.sortie-update/journal.ron`, written via
//! write-to-temp + `sync_all` + rename. Old files are always moved to
//! `backup/` BEFORE new files are moved from `stage/` into `install_dir`, so a
//! crash or power loss at any point can be rolled back cleanly and
//! idempotently.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::UpdateError;
use crate::manifest::{INSTALLED_MANIFEST, STATE_DIR, safe_join};
use crate::stage::Plan;

const JOURNAL_FILE: &str = "journal.ron";

/// Phase of an in-flight update swap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    /// Staging is complete and verified; waiting for the helper to swap.
    Ready,
    /// Moving old files into backup/ and staged files into place.
    Swapping,
    /// New files are in place; waiting for the new game to reach the main menu.
    Verifying,
    /// Restoring old files from backup/ and removing newly added files.
    RollingBack,
}

/// Persistent swap journal on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Journal {
    pub phase: Phase,
    pub from_version: String,
    pub to_version: String,
    /// Relative paths to install from `stage/`.
    pub updated: Vec<String>,
    /// Relative paths that existed before the swap and are saved in `backup/`.
    pub backed_up: Vec<String>,
    /// Relative paths removed in this update (also in `backed_up`).
    pub removed: Vec<String>,
    /// Whether `.sortie-manifest` existed before the swap (saved in `backup/`).
    pub had_manifest: bool,
    /// Number of times the new version was launched without confirming.
    pub launch_attempts: u32,
}

/// Outcome of a recovery check on startup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recovery {
    /// Nothing to recover.
    Clean,
    /// An interrupted or failed update was rolled back to the previous version.
    RolledBack { from: String, to: String },
    /// A freshly swapped update is currently running its first launch; call
    /// [`confirm_launch`] once the main menu is up.
    PendingConfirm { version: String },
}

fn state_dir(install_dir: &Path) -> PathBuf {
    install_dir.join(STATE_DIR)
}

fn journal_path(install_dir: &Path) -> PathBuf {
    state_dir(install_dir).join(JOURNAL_FILE)
}

fn stage_dir(install_dir: &Path) -> PathBuf {
    state_dir(install_dir).join("stage")
}

fn backup_dir(install_dir: &Path) -> PathBuf {
    state_dir(install_dir).join("backup")
}

/// Reads the journal if one exists.
pub fn read_journal(install_dir: &Path) -> Result<Option<Journal>, UpdateError> {
    let path = journal_path(install_dir);
    if !path.exists() {
        return Ok(None);
    }
    let text = fs::read_to_string(&path).map_err(|source| UpdateError::Io {
        path: path.clone(),
        source,
    })?;
    let j: Journal = ron::from_str(&text).map_err(|e| UpdateError::BadManifest(e.to_string()))?;
    Ok(Some(j))
}

/// Atomically writes `journal.ron` (temp file + `sync_all` + rename).
pub fn write_journal(install_dir: &Path, journal: &Journal) -> Result<(), UpdateError> {
    let dir = state_dir(install_dir);
    fs::create_dir_all(&dir).map_err(|source| UpdateError::Io {
        path: dir.clone(),
        source,
    })?;
    let text =
        ron::ser::to_string_pretty(journal, ron::ser::PrettyConfig::new().struct_names(true))
            .map_err(|e| UpdateError::BadManifest(e.to_string()))?;
    let tmp = dir.join("journal.ron.tmp");
    let mut f = File::create(&tmp).map_err(|source| UpdateError::Io {
        path: tmp.clone(),
        source,
    })?;
    f.write_all(text.as_bytes())
        .map_err(|source| UpdateError::Io {
            path: tmp.clone(),
            source,
        })?;
    f.sync_all().map_err(|source| UpdateError::Io {
        path: tmp.clone(),
        source,
    })?;
    drop(f);
    let dest = journal_path(install_dir);
    move_with_retry(&tmp, &dest, Duration::from_secs(2))
}

/// Records a verified staged update as [`Phase::Ready`] for the swap helper.
pub fn prepare_swap(
    install_dir: &Path,
    from_version: &str,
    to_version: &str,
    plan: &Plan,
) -> Result<Journal, UpdateError> {
    let updated: Vec<String> = plan.download.iter().map(|e| e.path.clone()).collect();
    let removed = plan.remove.clone();
    let mut backed_up = Vec::new();
    for rel in updated.iter().chain(removed.iter()) {
        let live = safe_join(install_dir, rel)?;
        if live.exists() && !backed_up.contains(rel) {
            backed_up.push(rel.clone());
        }
    }
    let had_manifest = install_dir.join(INSTALLED_MANIFEST).exists();
    let journal = Journal {
        phase: Phase::Ready,
        from_version: from_version.to_owned(),
        to_version: to_version.to_owned(),
        updated,
        backed_up,
        removed,
        had_manifest,
        launch_attempts: 0,
    };
    write_journal(install_dir, &journal)?;
    Ok(journal)
}

/// Swaps a [`Phase::Ready`] staged update into `install_dir`.
///
/// Retries locked files for up to `lock_timeout` (e.g. while `sortie.exe` is
/// finishing exit on Windows). On any error, rolls back automatically so
/// `install_dir` is restored to its pre-update state.
pub fn apply_swap(install_dir: &Path, lock_timeout: Duration) -> Result<Journal, UpdateError> {
    let Some(mut journal) = read_journal(install_dir)? else {
        return Err(UpdateError::NoStagedUpdate);
    };
    if journal.phase != Phase::Ready {
        // Recover any partial previous attempt instead of corrupting backup/.
        rollback(install_dir)?;
        return Err(UpdateError::Interrupted);
    }

    let stage = stage_dir(install_dir);
    let backup = backup_dir(install_dir);
    fs::create_dir_all(&backup).map_err(|source| UpdateError::Io {
        path: backup.clone(),
        source,
    })?;

    // Validate all staged files exist before touching live files.
    for rel in &journal.updated {
        let src = safe_join(&stage, rel)?;
        if !src.is_file() {
            return Err(UpdateError::Damaged {
                path: rel.clone(),
                why: "staged file missing".to_owned(),
            });
        }
    }

    journal.phase = Phase::Swapping;
    write_journal(install_dir, &journal)?;

    if let Err(err) = swap_steps(install_dir, &stage, &backup, &journal, lock_timeout) {
        tracing::error!("update swap failed, rolling back: {err}");
        let _ = rollback(install_dir);
        return Err(err);
    }

    journal.phase = Phase::Verifying;
    journal.launch_attempts = 1;
    write_journal(install_dir, &journal)?;
    Ok(journal)
}

fn swap_steps(
    install_dir: &Path,
    stage: &Path,
    backup: &Path,
    journal: &Journal,
    lock_timeout: Duration,
) -> Result<(), UpdateError> {
    // 1. Move every existing file that will be overwritten or removed into backup/.
    for rel in &journal.backed_up {
        let live = safe_join(install_dir, rel)?;
        let saved = safe_join(backup, rel)?;
        if !saved.exists() && live.exists() {
            move_file(&live, &saved, lock_timeout)?;
        }
    }
    if journal.had_manifest {
        let live = install_dir.join(INSTALLED_MANIFEST);
        let saved = backup.join(INSTALLED_MANIFEST);
        if !saved.exists() && live.exists() {
            move_file(&live, &saved, lock_timeout)?;
        }
    }

    // 2. Move every staged new/changed file into install_dir.
    for rel in &journal.updated {
        let src = safe_join(stage, rel)?;
        let dst = safe_join(install_dir, rel)?;
        if src.exists() {
            move_file(&src, &dst, lock_timeout)?;
        }
    }
    let staged_manifest = stage.join(INSTALLED_MANIFEST);
    if staged_manifest.exists() {
        move_file(
            &staged_manifest,
            &install_dir.join(INSTALLED_MANIFEST),
            lock_timeout,
        )?;
    }

    // Clean empty directories left behind by removed files.
    for rel in &journal.removed {
        if let Ok(p) = safe_join(install_dir, rel) {
            prune_empty_parents(p.parent(), install_dir);
        }
    }
    Ok(())
}

/// Restores `install_dir` from `backup/` and deletes newly added files.
/// Safe to call repeatedly (idempotent after a power cut mid-rollback).
pub fn rollback(install_dir: &Path) -> Result<Option<(String, String)>, UpdateError> {
    let Some(mut journal) = read_journal(install_dir)? else {
        return Ok(None);
    };
    let versions = (journal.from_version.clone(), journal.to_version.clone());

    if journal.phase == Phase::Ready {
        // Nothing in install_dir was modified yet; just clean staging.
        cleanup_state_best_effort(install_dir);
        return Ok(Some(versions));
    }

    journal.phase = Phase::RollingBack;
    write_journal(install_dir, &journal)?;

    let backup = backup_dir(install_dir);
    let timeout = Duration::from_secs(5);
    let mut first_err: Option<UpdateError> = None;

    // 1. Restore every backed-up file first; never stop early on one error.
    for rel in &journal.backed_up {
        let saved = safe_join(&backup, rel)?;
        let live = safe_join(install_dir, rel)?;
        if saved.exists()
            && let Err(e) = move_file(&saved, &live, timeout)
            && first_err.is_none()
        {
            first_err = Some(e);
        }
    }

    // 2. Restore or remove .sortie-manifest.
    let live_manifest = install_dir.join(INSTALLED_MANIFEST);
    let saved_manifest = backup.join(INSTALLED_MANIFEST);
    if journal.had_manifest {
        if saved_manifest.exists()
            && let Err(e) = move_file(&saved_manifest, &live_manifest, timeout)
            && first_err.is_none()
        {
            first_err = Some(e);
        }
    } else if live_manifest.exists() {
        let _ = fs::remove_file(&live_manifest);
    }

    // 3. Remove regular files that were newly added (not in backed_up).
    for rel in &journal.updated {
        if !journal.backed_up.contains(rel) {
            let live = safe_join(install_dir, rel)?;
            if live.is_file() {
                if let Err(e) = remove_with_retry(&live, timeout)
                    && first_err.is_none()
                {
                    first_err = Some(e);
                }
                prune_empty_parents(live.parent(), install_dir);
            }
        }
    }

    if let Some(err) = first_err {
        return Err(err);
    }

    cleanup_state_best_effort(install_dir);
    Ok(Some(versions))
}

/// Called by the game once it has cleanly reached the main menu.
/// Clears the verification marker, backup, and staging directory.
pub fn confirm_launch(install_dir: &Path) -> Result<bool, UpdateError> {
    let Some(journal) = read_journal(install_dir)? else {
        // Still tidy leftover helper binaries if any.
        let _ = remove_leftover_helper(install_dir);
        return Ok(false);
    };
    if journal.phase != Phase::Verifying {
        return Ok(false);
    }
    cleanup_state_best_effort(install_dir);
    Ok(true)
}

/// Inspects `<install_dir>/.sortie-update/journal.ron` on startup or helper
/// launch and rolls back any interrupted swap or failed verification.
pub fn recover_on_start(install_dir: &Path) -> Result<Recovery, UpdateError> {
    let Some(mut journal) = read_journal(install_dir)? else {
        return Ok(Recovery::Clean);
    };
    match journal.phase {
        Phase::Ready => Ok(Recovery::Clean),
        Phase::Swapping | Phase::RollingBack => {
            let (from, to) = rollback(install_dir)?.unwrap_or_default();
            Ok(Recovery::RolledBack { from, to })
        }
        Phase::Verifying => {
            if journal.launch_attempts >= 2 {
                // Previous launch never reached the main menu; roll back!
                let (from, to) = rollback(install_dir)?.unwrap_or_default();
                Ok(Recovery::RolledBack { from, to })
            } else {
                // Mark that a launch is now underway; if this process dies
                // before `confirm_launch`, the next launch sees >= 2 and rolls back.
                journal.launch_attempts += 1;
                write_journal(install_dir, &journal)?;
                Ok(Recovery::PendingConfirm {
                    version: journal.to_version,
                })
            }
        }
    }
}

/// Checks whether a [`Phase::Verifying`] journal is still present (meaning the
/// newly launched game has not yet confirmed reaching the main menu).
pub fn is_awaiting_confirm(install_dir: &Path) -> bool {
    matches!(
        read_journal(install_dir),
        Ok(Some(Journal {
            phase: Phase::Verifying,
            ..
        }))
    )
}

fn cleanup_state_best_effort(install_dir: &Path) {
    let state = state_dir(install_dir);
    let _ = fs::remove_file(journal_path(install_dir));
    let _ = fs::remove_dir_all(stage_dir(install_dir));
    let _ = fs::remove_dir_all(backup_dir(install_dir));
    let _ = fs::remove_file(state.join("batch.part"));
    let _ = fs::remove_file(state.join("batch.part.from"));
    let _ = remove_leftover_helper(install_dir);
    let _ = fs::remove_dir(&state);
}

fn remove_leftover_helper(install_dir: &Path) -> std::io::Result<()> {
    let state = state_dir(install_dir);
    for name in ["helper", "helper.exe"] {
        let p = state.join(name);
        if p.exists() {
            let _ = fs::remove_file(p);
        }
    }
    Ok(())
}

fn move_file(from: &Path, to: &Path, timeout: Duration) -> Result<(), UpdateError> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|source| UpdateError::Io {
            path: parent.to_owned(),
            source,
        })?;
    }
    move_with_retry(from, to, timeout)
}

fn move_with_retry(from: &Path, to: &Path, timeout: Duration) -> Result<(), UpdateError> {
    let start = Instant::now();
    let mut wait = Duration::from_millis(25);
    loop {
        if to.exists() {
            let _ = fs::remove_file(to);
        }
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(err) => {
                // Retry transient sharing violations / busy executable errors.
                if start.elapsed() < timeout {
                    std::thread::sleep(wait);
                    wait = (wait * 2).min(Duration::from_millis(250));
                    continue;
                }
                return Err(UpdateError::FileInUse {
                    path: to.to_owned(),
                    source: err,
                });
            }
        }
    }
}

fn remove_with_retry(path: &Path, timeout: Duration) -> Result<(), UpdateError> {
    let start = Instant::now();
    let mut wait = Duration::from_millis(25);
    loop {
        match fs::remove_file(path) {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => {
                if start.elapsed() < timeout {
                    std::thread::sleep(wait);
                    wait = (wait * 2).min(Duration::from_millis(250));
                    continue;
                }
                return Err(UpdateError::FileInUse {
                    path: path.to_owned(),
                    source: err,
                });
            }
        }
    }
}

fn prune_empty_parents(mut dir: Option<&Path>, stop_at: &Path) {
    while let Some(d) = dir {
        if d == stop_at || !d.starts_with(stop_at) {
            break;
        }
        if fs::remove_dir(d).is_err() {
            break;
        }
        dir = d.parent();
    }
}
