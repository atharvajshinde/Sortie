//! Background version check, delta download and restart-to-apply for Sortie.
//!
//! Runs network and disk work on worker threads so no frame waits. Checks at
//! most once at startup (when enabled in settings) or on an explicit click;
//! never downloads without a click and never sends personal data.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use sortie_update::{
    DEFAULT_SPARE_BYTES, InstallKind, Manifest, Plan, Recovery, StageProgress, Version,
    confirm_launch, current_platform, fetch_manifest, files_url, manifest_url, plan, prepare_swap,
    recover_on_start, spawn_swap_helper, stage_update,
};

/// Current state of the in-game updater, read by the menus.
#[derive(Debug, Clone)]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available {
        version: String,
        download_bytes: u64,
        changed_files: usize,
        full_bytes: u64,
    },
    Downloading {
        version: String,
        done_bytes: u64,
        total_bytes: u64,
        files_done: u64,
        files_total: u64,
        waiting: bool,
    },
    ReadyToApply {
        version: String,
    },
    Failed(String),
}

enum CheckMsg {
    UpToDate,
    Available {
        manifest: Manifest,
        plan: Option<Plan>,
    },
    Failed(String),
}

enum StageMsg {
    Done { manifest: Manifest, plan: Plan },
    Cancelled,
    Failed(String),
}

/// Manages update checks, delta staging and launch confirmation.
pub struct Updater {
    kind: InstallKind,
    current: String,
    temp_dir: PathBuf,
    state: UpdateState,
    available: Option<(Manifest, Option<Plan>)>,
    staged: Option<(Manifest, Plan)>,
    check_rx: Option<Receiver<CheckMsg>>,
    stage_rx: Option<Receiver<StageMsg>>,
    stage_progress: Option<StageProgress>,
    rolled_back_notice: Option<String>,
    confirmed: bool,
}

impl std::fmt::Debug for Updater {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Updater")
            .field("kind", &self.kind)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl Default for Updater {
    fn default() -> Self {
        Self {
            kind: InstallKind::External("this installation"),
            current: env!("CARGO_PKG_VERSION").to_owned(),
            temp_dir: std::env::temp_dir().join("sortie-update-check"),
            state: UpdateState::Idle,
            available: None,
            staged: None,
            check_rx: None,
            stage_rx: None,
            stage_progress: None,
            rolled_back_notice: None,
            confirmed: false,
        }
    }
}

impl Updater {
    /// Detects the installation kind, runs crash/rollback recovery if needed,
    /// and optionally starts one background check for a newer version.
    pub fn start(config_dir: &Path, auto_check: bool) -> Self {
        let kind = InstallKind::detect();
        let current = env!("CARGO_PKG_VERSION").to_owned();
        let temp_dir = config_dir.join("update-cache");
        let mut rolled_back_notice = None;

        if let InstallKind::SelfUpdating(dir) = &kind {
            match recover_on_start(dir) {
                Ok(Recovery::RolledBack { from, to }) => {
                    tracing::warn!("update to {to} did not start; rolled back to {from}");
                    rolled_back_notice = Some(format!(
                        "The update to Sortie {to} did not start cleanly and was rolled back to {from}."
                    ));
                }
                Ok(Recovery::PendingConfirm { version }) => {
                    tracing::info!("verifying freshly swapped Sortie {version}");
                }
                Ok(Recovery::Clean) => {}
                Err(e) => {
                    tracing::warn!("update recovery check failed: {e}");
                }
            }
        }

        let mut updater = Self {
            kind,
            current,
            temp_dir,
            state: UpdateState::Idle,
            available: None,
            staged: None,
            check_rx: None,
            stage_rx: None,
            stage_progress: None,
            rolled_back_notice,
            confirmed: false,
        };
        if auto_check {
            updater.check_now(true);
        }
        updater
    }

    /// Takes any one-time rollback notice from startup to display as a banner.
    pub fn take_startup_notice(&mut self) -> Option<String> {
        self.rolled_back_notice.take()
    }

    /// Called once the game has cleanly reached the main menu.
    pub fn confirm_main_menu_reached(&mut self) {
        if self.confirmed {
            return;
        }
        self.confirmed = true;
        if let InstallKind::SelfUpdating(dir) = &self.kind {
            match confirm_launch(dir) {
                Ok(true) => tracing::info!("update confirmed at main menu; backup cleaned"),
                Ok(false) => {}
                Err(e) => tracing::warn!("could not confirm update launch: {e}"),
            }
        }
    }

    pub fn kind(&self) -> &InstallKind {
        &self.kind
    }

    pub fn current_version(&self) -> &str {
        &self.current
    }

    pub fn state(&self) -> UpdateState {
        if let Some(p) = &self.stage_progress
            && let Some((m, _)) = &self.available
        {
            return UpdateState::Downloading {
                version: m.version.clone(),
                done_bytes: p.done_bytes(),
                total_bytes: p.total_bytes(),
                files_done: p.files_done(),
                files_total: p.files_total(),
                waiting: p.is_waiting(),
            };
        }
        self.state.clone()
    }

    /// Starts a background check for a newer release.
    ///
    /// When `silent_errors` is true (automatic startup check), offline/error
    /// failures leave the state `Idle` rather than nagging the player.
    pub fn check_now(&mut self, silent_errors: bool) {
        if self.check_rx.is_some() || self.stage_rx.is_some() {
            return;
        }
        let platform = current_platform();
        if platform == "unknown" {
            if !silent_errors {
                self.state = UpdateState::Failed(
                    "Automatic updates are not available for this system.".to_owned(),
                );
            }
            return;
        }
        self.state = UpdateState::Checking;
        let url = manifest_url(platform);
        let temp = self.temp_dir.clone();
        let current = self.current.clone();
        let install_dir = self.kind.install_dir().map(Path::to_owned);
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let msg = match fetch_manifest(&url, &temp) {
                Ok(manifest) => {
                    let newer = match (Version::parse(&manifest.version), Version::parse(&current))
                    {
                        (Some(new), Some(cur)) => new > cur,
                        _ => false,
                    };
                    if newer {
                        let planned = install_dir
                            .as_deref()
                            .and_then(|dir| plan(dir, &manifest).ok());
                        CheckMsg::Available {
                            manifest,
                            plan: planned,
                        }
                    } else {
                        CheckMsg::UpToDate
                    }
                }
                Err(e) => {
                    if silent_errors {
                        tracing::debug!("background update check skipped: {e}");
                        CheckMsg::Failed(String::new())
                    } else {
                        CheckMsg::Failed(e.to_string())
                    }
                }
            };
            let _ = tx.send(msg);
        });
        self.check_rx = Some(rx);
    }

    /// Starts downloading only the changed files into staging.
    pub fn start_download(&mut self) {
        if self.stage_rx.is_some() {
            return;
        }
        let Some(install_dir) = self.kind.install_dir().map(Path::to_owned) else {
            return;
        };
        let Some((manifest, _)) = self.available.clone() else {
            return;
        };
        let progress = StageProgress::default();
        let worker_progress = progress.clone();
        let url = files_url(&manifest);
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let msg = match stage_update(
                &install_dir,
                &manifest,
                &url,
                &worker_progress,
                DEFAULT_SPARE_BYTES,
            ) {
                Ok(staged) => StageMsg::Done {
                    manifest,
                    plan: staged.plan,
                },
                Err(sortie_update::UpdateError::Cancelled) => StageMsg::Cancelled,
                Err(e) => StageMsg::Failed(e.to_string()),
            };
            let _ = tx.send(msg);
        });
        self.stage_progress = Some(progress);
        self.stage_rx = Some(rx);
    }

    pub fn cancel_download(&mut self) {
        if let Some(p) = &self.stage_progress {
            p.cancel();
        }
    }

    /// Writes the swap journal and launches the swap helper so the game can
    /// exit and restart into the new version.
    pub fn apply_and_restart(&mut self) -> Result<(), String> {
        let Some(install_dir) = self.kind.install_dir().map(Path::to_owned) else {
            return Err("This installation cannot update itself.".to_owned());
        };
        let Some((manifest, plan)) = self.staged.clone() else {
            return Err("No downloaded update is ready.".to_owned());
        };
        prepare_swap(&install_dir, &self.current, &manifest.version, &plan)
            .map_err(|e| e.to_string())?;
        spawn_swap_helper(&install_dir, std::process::id(), true).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Polls background worker threads. Call every frame; returns a notice
    /// text when a notable state change occurs.
    pub fn poll(&mut self) -> Option<String> {
        if let Some(rx) = &self.check_rx {
            match rx.try_recv() {
                Ok(msg) => {
                    self.check_rx = None;
                    match msg {
                        CheckMsg::UpToDate => {
                            self.available = None;
                            self.state = UpdateState::UpToDate;
                        }
                        CheckMsg::Available { manifest, plan } => {
                            let full_bytes = manifest.total_packed_size();
                            let (download_bytes, changed_files) = match &plan {
                                Some(p) => (p.download_bytes, p.download.len()),
                                None => (full_bytes, manifest.files.len()),
                            };
                            let version = manifest.version.clone();
                            self.available = Some((manifest, plan));
                            self.state = UpdateState::Available {
                                version,
                                download_bytes,
                                changed_files,
                                full_bytes,
                            };
                        }
                        CheckMsg::Failed(why) => {
                            self.state = if why.is_empty() {
                                UpdateState::Idle
                            } else {
                                UpdateState::Failed(why)
                            };
                        }
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.check_rx = None;
                    self.state = UpdateState::Idle;
                }
            }
        }

        if let Some(rx) = &self.stage_rx {
            match rx.try_recv() {
                Ok(msg) => {
                    self.stage_rx = None;
                    self.stage_progress = None;
                    match msg {
                        StageMsg::Done { manifest, plan } => {
                            let version = manifest.version.clone();
                            self.staged = Some((manifest, plan));
                            self.state = UpdateState::ReadyToApply {
                                version: version.clone(),
                            };
                            return Some(format!(
                                "Sortie {version} is ready. Open Settings > Updates to restart and apply."
                            ));
                        }
                        StageMsg::Cancelled => {
                            if let Some((manifest, plan)) = &self.available {
                                let full_bytes = manifest.total_packed_size();
                                let (download_bytes, changed_files) = match plan {
                                    Some(p) => (p.download_bytes, p.download.len()),
                                    None => (full_bytes, manifest.files.len()),
                                };
                                self.state = UpdateState::Available {
                                    version: manifest.version.clone(),
                                    download_bytes,
                                    changed_files,
                                    full_bytes,
                                };
                            } else {
                                self.state = UpdateState::Idle;
                            }
                            return Some("Update download cancelled.".to_owned());
                        }
                        StageMsg::Failed(why) => {
                            self.state = UpdateState::Failed(why.clone());
                            return Some(format!("Update failed: {why}"));
                        }
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.stage_rx = None;
                    self.stage_progress = None;
                    self.state = UpdateState::Failed("Update worker stopped.".to_owned());
                }
            }
        }
        None
    }

    /// Test helper: injects a synthetic state for menu tests.
    #[cfg(test)]
    pub fn set_test_state(&mut self, kind: InstallKind, state: UpdateState) {
        self.kind = kind;
        self.state = state;
    }
}
