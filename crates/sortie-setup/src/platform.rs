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

/// A system program, without the black console window that Windows would open
/// for each one.
fn quiet(program: &str) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Lets the player choose a folder in the system's own window, and waits for
/// it. `None` when they close it.
#[cfg(windows)]
pub fn pick_folder(start: Option<&Path>) -> Result<Option<PathBuf>, String> {
    let mut dialog = rfd::FileDialog::new().set_title("Choose a folder for Sortie");
    if let Some(start) = start {
        dialog = dialog.set_directory(start);
    }
    Ok(dialog.pick_folder())
}

/// Lets the player choose a folder in the desktop's own window, and waits for
/// it. `None` when they close it.
#[cfg(not(windows))]
pub fn pick_folder(start: Option<&Path>) -> Result<Option<PathBuf>, String> {
    use std::ffi::OsString;

    const TITLE: &str = "Choose a folder for Sortie";
    let start = start.unwrap_or(Path::new("/")).as_os_str().to_owned();
    let mut zenity_start = OsString::from("--filename=");
    zenity_start.push(&start);
    zenity_start.push("/");
    let zenity = ["--file-selection", "--directory", "--title", TITLE].map(OsString::from);
    let kdialog = ["--title", TITLE, "--getexistingdirectory"].map(OsString::from);
    for (program, args, last) in [
        ("zenity", zenity.as_slice(), zenity_start),
        ("kdialog", kdialog.as_slice(), start),
    ] {
        let Ok(out) = quiet(program).args(args).arg(last).output() else {
            continue;
        };
        let text = String::from_utf8_lossy(&out.stdout);
        let path = text.trim_end_matches('\n');
        return Ok((out.status.success() && !path.is_empty()).then(|| PathBuf::from(path)));
    }
    Err("No folder window on this system. Type the folder instead.".to_owned())
}

/// Where Sortie goes when the player chooses `folder`: into a folder of its
/// own, unless this already is one.
pub fn folder_for_game(folder: &Path) -> PathBuf {
    let named = folder
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("sortie"));
    if named || installed_version(folder).is_some() {
        return folder.to_owned();
    }
    let name = default_install_dir()
        .file_name()
        .map_or_else(|| "Sortie".into(), ToOwned::to_owned);
    folder.join(name)
}

/// The folder a player typed or pasted. Explorer copies paths in quotes.
pub fn typed_folder(text: &str) -> PathBuf {
    PathBuf::from(text.trim().trim_matches('"').trim())
}

/// Why Sortie cannot go into `dir`, when that is plain from its name.
pub fn refuse_folder(dir: &Path) -> Option<&'static str> {
    if dir.as_os_str().is_empty() {
        return Some("Choose a folder first.");
    }
    if !dir.is_absolute() {
        return Some(if cfg!(windows) {
            "Type the whole path, for example D:\\Games\\Sortie."
        } else {
            "Type the whole path, for example /home/you/games/sortie."
        });
    }
    dir.is_file().then_some("This is a file, not a folder.")
}

/// Version of the Sortie that is installed in `dir`.
pub fn installed_version(dir: &Path) -> Option<String> {
    let text = fs::read_to_string(dir.join(INSTALLED_MANIFEST)).ok()?;
    Manifest::parse(&text).ok().map(|m| m.version)
}

/// Free bytes on the disk that `dir` is or will be on.
pub fn free_bytes(dir: &Path) -> Option<u64> {
    let there = dir.ancestors().find(|a| a.is_dir())?;
    sortie_fetch::free_bytes(there).ok()
}

/// Whether `dir` holds things that are not Sortie's.
pub fn has_other_files(dir: &Path) -> bool {
    installed_version(dir).is_none()
        && fs::read_dir(dir).is_ok_and(|entries| {
            entries
                .flatten()
                .any(|e| e.file_name() != STATE_DIR && e.file_name() != helper_binary_name())
        })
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
    let Ok(out) = quiet("tasklist")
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

    create_windows_shortcut("Programs", &exe, install_dir);
    if desktop_icon {
        create_windows_shortcut("Desktop", &exe, install_dir);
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
        let _ = quiet("reg")
            .args(["add", key, "/v", name, "/t", ty, "/d", val, "/f"])
            .output();
    }
    Ok(())
}

#[cfg(windows)]
fn unregister_windows() {
    // Earlier versions always used these two places.
    for (root, path) in [
        (
            "APPDATA",
            r"Microsoft\Windows\Start Menu\Programs\Sortie.lnk",
        ),
        ("USERPROFILE", r"Desktop\Sortie.lnk"),
    ] {
        if let Some(root) = std::env::var_os(root) {
            let _ = fs::remove_file(PathBuf::from(root).join(path));
        }
    }
    powershell(
        "foreach($f in 'Programs','Desktop'){Remove-Item -ErrorAction SilentlyContinue -LiteralPath ([IO.Path]::Combine([Environment]::GetFolderPath($f),'Sortie.lnk'))}",
    );
    let _ = quiet("reg")
        .args([
            "delete",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Sortie",
            "/f",
        ])
        .output();
}

/// Puts a shortcut into one of the player's special folders. Windows is asked
/// where it is, because OneDrive moves the desktop.
#[cfg(windows)]
fn create_windows_shortcut(special: &str, target: &Path, workdir: &Path) {
    let esc = |p: &Path| p.to_string_lossy().replace('\'', "''");
    powershell(&format!(
        "$s=(New-Object -COM WScript.Shell).CreateShortcut([IO.Path]::Combine([Environment]::GetFolderPath('{special}'),'Sortie.lnk'));$s.TargetPath='{}';$s.WorkingDirectory='{}';$s.IconLocation='{},0';$s.Save()",
        esc(target),
        esc(workdir),
        esc(target),
    ));
}

#[cfg(windows)]
fn powershell(script: &str) {
    let _ = quiet("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output();
}

/// Removes this program once its window is closed: Windows keeps the file of a
/// running program. The paths go along as variables, so any letter is safe.
#[cfg(windows)]
fn schedule_windows_self_delete(install_dir: &Path, helper: &Path) {
    const SCRIPT: &str = "@echo off\r\n\
        set /a tries=0\r\n\
        :again\r\n\
        ping 127.0.0.1 -n 2 >nul\r\n\
        del /f /q \"%SORTIE_SETUP%\" 2>nul\r\n\
        set /a tries+=1\r\n\
        if exist \"%SORTIE_SETUP%\" if %tries% lss 900 goto again\r\n\
        rmdir \"%SORTIE_FOLDER%\" 2>nul\r\n\
        del \"%~f0\"\r\n";

    let temp = std::env::temp_dir();
    let script = temp.join("sortie-remove.cmd");
    if fs::write(&script, SCRIPT).is_ok() {
        let _ = quiet("cmd")
            .args(["/D", "/C"])
            .arg(&script)
            .env("SORTIE_SETUP", helper)
            .env("SORTIE_FOLDER", install_dir)
            // A folder that a program is in cannot be removed.
            .current_dir(temp)
            .spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sortie-setup-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("folder");
        dir
    }

    #[test]
    fn a_chosen_folder_gets_one_of_its_own_inside() {
        let dir = scratch("choose");
        let own = folder_for_game(&dir);
        assert_eq!(own.parent(), Some(dir.as_path()));
        assert!(own.ends_with("Sortie") || own.ends_with("sortie"));
        assert_eq!(folder_for_game(&own), own);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn odd_folders_are_refused() {
        assert!(refuse_folder(&typed_folder("  ")).is_some());
        assert!(refuse_folder(&typed_folder("Games")).is_some());
        let dir = scratch("odd");
        let file = dir.join("a.txt");
        fs::write(&file, "x").expect("file");
        assert!(refuse_folder(&file).is_some());
        let quoted = format!(" \"{}\" ", dir.join("new").display());
        assert_eq!(refuse_folder(&typed_folder(&quoted)), None);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn other_files_are_noticed_but_not_an_interrupted_install() {
        let dir = scratch("other");
        fs::create_dir(dir.join(STATE_DIR)).expect("state");
        assert!(!has_other_files(&dir));
        fs::write(dir.join("holiday.jpg"), "x").expect("file");
        assert!(has_other_files(&dir));
        assert!(free_bytes(&dir.join("not/yet/there")).is_some());
        let _ = fs::remove_dir_all(dir);
    }
}
