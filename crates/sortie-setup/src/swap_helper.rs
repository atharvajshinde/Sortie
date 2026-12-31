//! Swap-helper mode (`--apply-update`): waits for the game to exit, applies
//! the staged update safely, launches the new version, and rolls back if the
//! new version fails to reach the main menu.

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use sortie_update::{apply_swap, game_binary_name, is_awaiting_confirm, rollback};

use crate::platform::wait_for_pid_exit;

/// Runs the swap helper. Returns exit code 0 on success (including successful
/// rollback recovery when the new version fails), non-zero on hard failure.
pub fn run(install_dir: &Path, wait_pid: u32, launch: bool) -> Result<(), String> {
    wait_for_pid_exit(wait_pid, Duration::from_secs(15));

    let swap_res = apply_swap(install_dir, Duration::from_secs(10));
    if let Err(err) = swap_res {
        tracing::error!("swap failed (rolled back): {err}");
        if launch {
            let _ = crate::platform::launch_game(install_dir);
        }
        return Err(err.to_string());
    }

    if !launch {
        return Ok(());
    }

    let exe = install_dir.join(game_binary_name());
    let mut child = match Command::new(&exe).current_dir(install_dir).spawn() {
        Ok(c) => c,
        Err(err) => {
            tracing::error!("new version failed to start ({err}); rolling back");
            let _ = rollback(install_dir);
            let _ = crate::platform::launch_game(install_dir);
            return Err(format!("could not start new version: {err}"));
        }
    };

    // Wait up to 20 seconds for the game to confirm reaching the main menu.
    // If it exits before confirming, roll back and launch the previous version.
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if !is_awaiting_confirm(install_dir) {
            tracing::info!("new version confirmed reaching the main menu");
            return Ok(());
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if is_awaiting_confirm(install_dir) {
                    tracing::error!(
                        "new version exited early ({status}) before reaching main menu; rolling back"
                    );
                    let _ = rollback(install_dir);
                    let _ = crate::platform::launch_game(install_dir);
                    return Err(format!(
                        "new version exited early ({status}) and was rolled back"
                    ));
                }
                return Ok(());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(150)),
            Err(_) => break,
        }
    }
    Ok(())
}
