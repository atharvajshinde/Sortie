//! Platform-specific install paths, shortcuts, uninstall registration and cleanup.
//!
//! Never touches the player's settings, logbook, films or packs
//! (`~/.config/sortie` on Linux, `%APPDATA%\sortie` on Windows).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use sortie_update::{
    INSTALLED_MANIFEST, Manifest, STATE_DIR, game_binary_name, helper_binary_name, safe_join,
};

#[cfg(not(windows))]
const ICON_SVG: &[u8] = include_bytes!("../../../packaging/io.github.atharvajshinde.Sortie.svg");

/// Default per-user installation directory (no administrator rights needed).
pub fn default_install_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local).join("Sortie");
        }
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            return PathBuf::from(profile).join("Sortie");
        }
        PathBuf::from("Sortie")
    }
    #[cfg(not(windows))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME")
            && !xdg.is_empty()
        {
            return PathBuf::from(xdg).join("sortie");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".local/share/sortie");
        }
        PathBuf::from("sortie")
    }
}

/// Copies the currently running `sortie-setup` into `install_dir` if it isn't
/// already there, so uninstall and future in-game updates can invoke it.
pub fn ensure_helper_installed(install_dir: &Path) -> Result<(), String> {
    let target = install_dir.join(helper_binary_name());
    if target.is_file() {
        return Ok(());
    }
    let Ok(self_exe) = std::env::current_exe() else {
        return Ok(());
    };
    if fs::canonicalize(&self_exe).ok() == fs::canonicalize(&target).ok() {
        return Ok(());
    }
    fs::create_dir_all(install_dir).map_err(|e| format!("{}: {e}", install_dir.display()))?;
    fs::copy(&self_exe, &target).map_err(|e| format!("copy helper: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(&target) {
            let mut perms = meta.permissions();
            perms.set_mode(perms.mode() | 0o755);
            let _ = fs::set_permissions(&target, perms);
        }
    }
    Ok(())
}

/// Registers Start Menu / application menu entry, optional Desktop shortcut,
/// and per-user uninstall entry.
pub fn register_install(
    install_dir: &Path,
    version: &str,
    desktop_icon: bool,
    installed_bytes: u64,
) -> Result<(), String> {
    ensure_helper_installed(install_dir)?;

    #[cfg(windows)]
    {
        register_windows(install_dir, version, desktop_icon, installed_bytes)
    }
    #[cfg(not(windows))]
    {
        let _ = (version, installed_bytes);
        register_linux(install_dir, desktop_icon)
    }
}

/// Removes shortcuts, symlinks and uninstall registry entry.
pub fn unregister_install(install_dir: &Path) {
    #[cfg(windows)]
    {
        let _ = install_dir;
        unregister_windows();
    }
    #[cfg(not(windows))]
    {
        unregister_linux(install_dir);
    }
}

/// Removes all installed game files in `install_dir` without touching user
/// settings or packs.
pub fn uninstall_files(install_dir: &Path) -> Result<(), String> {
    unregister_install(install_dir);

    let manifest_path = install_dir.join(INSTALLED_MANIFEST);
    if let Ok(text) = fs::read_to_string(&manifest_path)
        && let Ok(manifest) = Manifest::parse(&text)
    {
        for entry in &manifest.files {
            if let Ok(path) = safe_join(install_dir, &entry.path)
                && path.is_file()
            {
                let _ = fs::remove_file(&path);
                prune_empty(path.parent(), install_dir);
            }
        }
    }
    let _ = fs::remove_file(&manifest_path);
    let _ = fs::remove_dir_all(install_dir.join(STATE_DIR));

    // Remove the game binaries if they weren't in a manifest.
    for extra in [game_binary_name(), "sortie-server", "sortie-server.exe"] {
        let p = install_dir.join(extra);
        if p.is_file() {
            let _ = fs::remove_file(p);
        }
    }

    // Try to remove sortie-setup itself (on Windows, schedule delayed deletion if running from there).
    let helper = install_dir.join(helper_binary_name());
    if helper.is_file() && fs::remove_file(&helper).is_err() {
        #[cfg(windows)]
        schedule_windows_self_delete(install_dir, &helper);
    }
    let _ = fs::remove_dir(install_dir);
    Ok(())
}

/// Launches the installed `sortie` game binary.
pub fn launch_game(install_dir: &Path) -> Result<(), String> {
    let exe = install_dir.join(game_binary_name());
    Command::new(&exe)
        .current_dir(install_dir)
        .spawn()
        .map_err(|e| format!("could not launch {}: {e}", exe.display()))?;
    Ok(())
}

/// Waits briefly for a process id to finish exiting before replacing files.
pub fn wait_for_pid_exit(pid: u32, timeout: Duration) {
    if pid == 0 {
        return;
    }
    let start = Instant::now();
    while start.elapsed() < timeout {
        if !pid_alive(pid) {
            return;
        }
        std::thread::sleep(Duration::from_millis(80));
    }
}

#[cfg(target_os = "linux")]
fn pid_alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

#[cfg(windows)]
fn pid_alive(pid: u32) -> bool {
    let Ok(out) = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
        .output()
    else {
        return false;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    text.contains(&format!("\"{pid}\""))
}

#[cfg(not(any(target_os = "linux", windows)))]
fn pid_alive(_pid: u32) -> bool {
    false
}

fn prune_empty(mut dir: Option<&Path>, stop_at: &Path) {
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

#[cfg(not(windows))]
fn register_linux(install_dir: &Path, desktop_icon: bool) -> Result<(), String> {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let data_home = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
    let bin_home = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/bin"));

    // Symlink sortie and sortie-server into ~/.local/bin when HOME is set and
    // we're not in an isolated XDG_DATA_HOME test.
    if std::env::var_os("XDG_DATA_HOME").is_none()
        && let Some(bin_dir) = bin_home
        && fs::create_dir_all(&bin_dir).is_ok()
    {
        for bin in ["sortie", "sortie-server"] {
            let src = install_dir.join(bin);
            if src.is_file() {
                let dst = bin_dir.join(bin);
                let _ = fs::remove_file(&dst);
                let _ = symlink(&src, &dst);
            }
        }
    }

    if let Some(data_home) = data_home {
        let icons = data_home.join("icons/hicolor/scalable/apps");
        if fs::create_dir_all(&icons).is_ok() {
            let _ = fs::write(icons.join("io.github.atharvajshinde.Sortie.svg"), ICON_SVG);
        }
        let apps = data_home.join("applications");
        if fs::create_dir_all(&apps).is_ok() {
            let exe = install_dir.join("sortie");
            let desktop = format!(
                "[Desktop Entry]\nType=Application\nName=Sortie\nComment=Modern jet combat simulator\nExec=\"{}\"\nIcon=io.github.atharvajshinde.Sortie\nTerminal=false\nCategories=Game;Simulation;\n",
                exe.display()
            );
            let _ = fs::write(
                apps.join("io.github.atharvajshinde.Sortie.desktop"),
                &desktop,
            );
            if desktop_icon
                && std::env::var_os("XDG_DATA_HOME").is_none()
                && let Some(home) = std::env::var_os("HOME")
            {
                let desk_dir = PathBuf::from(home).join("Desktop");
                if desk_dir.is_dir() {
                    let shortcut = desk_dir.join("Sortie.desktop");
                    if fs::write(&shortcut, &desktop).is_ok()
                        && let Ok(meta) = fs::metadata(&shortcut)
                    {
                        let mut p = meta.permissions();
                        p.set_mode(p.mode() | 0o755);
                        let _ = fs::set_permissions(&shortcut, p);
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn unregister_linux(install_dir: &Path) {
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
    if let Some(data_home) = data_home {
        let _ =
            fs::remove_file(data_home.join("applications/io.github.atharvajshinde.Sortie.desktop"));
        let _ = fs::remove_file(
            data_home.join("icons/hicolor/scalable/apps/io.github.atharvajshinde.Sortie.svg"),
        );
    }
    if std::env::var_os("XDG_DATA_HOME").is_none()
        && let Some(home) = std::env::var_os("HOME")
    {
        let home = PathBuf::from(home);
        for bin in ["sortie", "sortie-server"] {
            let link = home.join(".local/bin").join(bin);
            if let Ok(target) = fs::read_link(&link)
                && target.starts_with(install_dir)
            {
                let _ = fs::remove_file(&link);
            }
        }
        let _ = fs::remove_file(home.join("Desktop/Sortie.desktop"));
    }
}

#[cfg(windows)]
fn register_windows(
    install_dir: &Path,
    version: &str,
    desktop_icon: bool,
    installed_bytes: u64,
) -> Result<(), String> {
    let exe = install_dir.join("sortie.exe");
    let setup = install_dir.join("sortie-setup.exe");

    if let Some(appdata) = std::env::var_os("APPDATA") {
        let lnk =
            PathBuf::from(appdata).join("Microsoft\\Windows\\Start Menu\\Programs\\Sortie.lnk");
        create_windows_shortcut(&lnk, &exe, install_dir);
    }
    if desktop_icon && let Some(profile) = std::env::var_os("USERPROFILE") {
        let lnk = PathBuf::from(profile).join("Desktop\\Sortie.lnk");
        create_windows_shortcut(&lnk, &exe, install_dir);
    }

    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Sortie";
    let uninstall_cmd = format!(
        "\"{}\" --uninstall --dir \"{}\"",
        setup.display(),
        install_dir.display()
    );
    let quiet_cmd = format!(
        "\"{}\" --uninstall --silent --dir \"{}\"",
        setup.display(),
        install_dir.display()
    );
    let kb = (installed_bytes / 1024).max(1).to_string();
    let entries: &[(&str, &str, &str)] = &[
        ("DisplayName", "REG_SZ", "Sortie"),
        ("DisplayVersion", "REG_SZ", version),
        ("Publisher", "REG_SZ", "The Sortie contributors"),
        (
            "URLInfoAbout",
            "REG_SZ",
            "https://github.com/atharvajshinde/Sortie",
        ),
        ("DisplayIcon", "REG_SZ", &exe.to_string_lossy()),
        ("InstallLocation", "REG_SZ", &install_dir.to_string_lossy()),
        ("UninstallString", "REG_SZ", &uninstall_cmd),
        ("QuietUninstallString", "REG_SZ", &quiet_cmd),
        ("EstimatedSize", "REG_DWORD", &kb),
        ("NoModify", "REG_DWORD", "1"),
        ("NoRepair", "REG_DWORD", "1"),
    ];
    for (name, ty, val) in entries {
        let _ = Command::new("reg")
            .args(["add", key, "/v", name, "/t", ty, "/d", val, "/f"])
            .output();
    }
    Ok(())
}

#[cfg(windows)]
fn unregister_windows() {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let _ = fs::remove_file(
            PathBuf::from(appdata).join("Microsoft\\Windows\\Start Menu\\Programs\\Sortie.lnk"),
        );
    }
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let _ = fs::remove_file(PathBuf::from(profile).join("Desktop\\Sortie.lnk"));
    }
    let _ = Command::new("reg")
        .args([
            "delete",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Sortie",
            "/f",
        ])
        .output();
}

#[cfg(windows)]
fn create_windows_shortcut(lnk: &Path, target: &Path, workdir: &Path) {
    let esc = |p: &Path| p.to_string_lossy().replace('\'', "''");
    let script = format!(
        "$s=(New-Object -COM WScript.Shell).CreateShortcut('{}');$s.TargetPath='{}';$s.WorkingDirectory='{}';$s.IconLocation='{},0';$s.Save()",
        esc(lnk),
        esc(target),
        esc(workdir),
        esc(target),
    );
    let _ = Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
        .output();
}

#[cfg(windows)]
fn schedule_windows_self_delete(install_dir: &Path, helper: &Path) {
    let cmd = format!(
        "ping 127.0.0.1 -n 3 >NUL & del /f /q \"{}\" & rmdir \"{}\"",
        helper.display(),
        install_dir.display()
    );
    let _ = Command::new("cmd").args(["/C", &cmd]).spawn();
}
