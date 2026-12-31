//! Detects whether this Sortie installation can patch itself file-by-file.

use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};

/// Environment override forcing a specific self-updating install directory (tests).
pub const UPDATE_DIR_ENV: &str = "SORTIE_UPDATE_DIR";

/// How this copy of Sortie was installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallKind {
    /// User-writable install (Windows setup, Linux `~/.local`, or `.tar.zst`).
    SelfUpdating(PathBuf),
    /// Managed package or read-only location: notify and open the release page.
    External(&'static str),
}

impl InstallKind {
    /// Detects the install kind of the currently running executable.
    pub fn detect() -> Self {
        if let Some(dir) = std::env::var_os(UPDATE_DIR_ENV) {
            let p = PathBuf::from(dir);
            if !p.as_os_str().is_empty() {
                return Self::SelfUpdating(p);
            }
        }
        if std::env::var_os("APPIMAGE").is_some() {
            return Self::External("AppImage");
        }
        if Path::new("/.flatpak-info").exists() {
            return Self::External("Flatpak");
        }
        let Ok(exe) = std::env::current_exe() else {
            return Self::External("this installation");
        };
        let exe = fs::canonicalize(&exe).unwrap_or(exe);
        let Some(dir) = exe.parent() else {
            return Self::External("this installation");
        };
        detect_for_dir(dir)
    }

    pub fn install_dir(&self) -> Option<&Path> {
        match self {
            Self::SelfUpdating(dir) => Some(dir.as_path()),
            Self::External(_) => None,
        }
    }
}

/// Classifies an executable's directory.
pub fn detect_for_dir(dir: &Path) -> InstallKind {
    // Source checkout build (`target/debug` or `target/release`): don't mutate a git tree.
    if dir
        .ancestors()
        .take(4)
        .any(|a| a.join("Cargo.toml").is_file() && a.join("crates").is_dir())
    {
        return InstallKind::External("a source build");
    }

    // System package directories on Unix (`/usr/bin`, `/usr/local/bin`).
    #[cfg(unix)]
    if dir == Path::new("/usr/bin") || dir == Path::new("/usr/local/bin") {
        return InstallKind::External("a system package");
    }

    // Check that `dir` has Sortie's data beside it and is writable by the user.
    if !dir.join("data").is_dir() {
        return InstallKind::External("a system package");
    }
    if is_dir_writable(dir) {
        InstallKind::SelfUpdating(dir.to_owned())
    } else {
        InstallKind::External("a read-only folder")
    }
}

fn is_dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".sortie-write-test-{}", std::process::id()));
    let ok = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .is_ok();
    if ok {
        let _ = fs::remove_file(probe);
    }
    ok
}

/// Name of the setup/swap helper binary on the current platform.
pub const fn helper_binary_name() -> &'static str {
    #[cfg(windows)]
    {
        "sortie-setup.exe"
    }
    #[cfg(not(windows))]
    {
        "sortie-setup"
    }
}

/// Name of the main game binary on the current platform.
pub const fn game_binary_name() -> &'static str {
    #[cfg(windows)]
    {
        "sortie.exe"
    }
    #[cfg(not(windows))]
    {
        "sortie"
    }
}
