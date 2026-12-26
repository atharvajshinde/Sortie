//! Release manifest format, version comparison and strict path checks.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::UpdateError;

/// Manifest format version this code reads and writes.
pub const FORMAT: u32 = 1;
/// Where published releases live when `SORTIE_UPDATE_URL` is not set.
pub const GITHUB_LATEST: &str = "https://github.com/atharvajshinde/Sortie/releases/latest/download";
/// Base URL for a specific tagged release (`v<version>`).
pub const GITHUB_RELEASE_BASE: &str = "https://github.com/atharvajshinde/Sortie/releases/download";
/// Human-facing releases page for packages that cannot update themselves.
pub const RELEASES_PAGE: &str = "https://github.com/atharvajshinde/Sortie/releases/latest";
/// Environment override pointing at a local HTTP server (for tests and trials).
pub const UPDATE_URL_ENV: &str = "SORTIE_UPDATE_URL";
/// Installed manifest kept inside the game folder so future updates know which
/// obsolete files to remove.
pub const INSTALLED_MANIFEST: &str = ".sortie-manifest";
/// Staging and rollback folder inside the game folder.
pub const STATE_DIR: &str = ".sortie-update";

/// Platform identifier used in release asset names.
pub const fn current_platform() -> &'static str {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        "windows-x86_64"
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        "linux-x86_64"
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        "linux-aarch64"
    }
    #[cfg(not(any(
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
    )))]
    {
        "unknown"
    }
}

/// Name of the manifest asset for a platform.
pub fn manifest_asset_name(platform: &str) -> String {
    format!("sortie-{platform}.manifest")
}

/// Name of the concatenated compressed files asset for a platform.
pub fn files_asset_name(platform: &str) -> String {
    format!("sortie-{platform}.files")
}

/// URL to fetch the latest manifest from.
pub fn manifest_url(platform: &str) -> String {
    let base = std::env::var(UPDATE_URL_ENV).unwrap_or_else(|_| GITHUB_LATEST.to_owned());
    let base = base.trim_end_matches('/');
    format!("{base}/{}", manifest_asset_name(platform))
}

/// URL to fetch the `files` blob for a parsed manifest.
///
/// When using GitHub releases, pins to the exact tag `v<version>` so a release
/// published mid-download cannot cause byte ranges to shift.
pub fn files_url(manifest: &Manifest) -> String {
    if let Ok(base) = std::env::var(UPDATE_URL_ENV) {
        let base = base.trim_end_matches('/');
        return format!("{base}/{}", manifest.files_name);
    }
    format!(
        "{GITHUB_RELEASE_BASE}/v{}/{}",
        manifest.version, manifest.files_name
    )
}

/// Simple three-part version (`major.minor.patch`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    /// Parses `X.Y.Z` (with optional leading `v`).
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().strip_prefix('v').unwrap_or(s.trim());
        let mut parts = s.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
        })
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// One shipped file in a release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    /// Forward-slash relative path inside the install folder.
    pub path: String,
    /// Uncompressed length in bytes.
    pub size: u64,
    /// Lowercase hex SHA-256 of the uncompressed file.
    pub sha256: String,
    /// Byte offset inside the platform's `.files` blob.
    pub offset: u64,
    /// Compressed length inside `.files`, bytes.
    pub packed_size: u64,
    /// Executable bit on Unix.
    #[serde(default)]
    pub executable: bool,
}

/// Description of every file shipped in one release for one platform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub version: String,
    pub platform: String,
    pub files_name: String,
    pub files: Vec<FileEntry>,
}

impl Manifest {
    /// Parses and validates a RON manifest.
    pub fn parse(text: &str) -> Result<Self, UpdateError> {
        let m: Self = ron::from_str(text).map_err(|e| UpdateError::BadManifest(e.to_string()))?;
        m.validate()?;
        Ok(m)
    }

    /// Serializes to deterministic pretty RON.
    pub fn to_ron(&self) -> Result<String, UpdateError> {
        ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::new().struct_names(true))
            .map_err(|e| UpdateError::BadManifest(e.to_string()))
    }

    /// Parsed semantic version.
    pub fn parsed_version(&self) -> Option<Version> {
        Version::parse(&self.version)
    }

    /// Total uncompressed size of all files in bytes.
    pub fn total_size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    /// Total compressed size of all files in bytes.
    pub fn total_packed_size(&self) -> u64 {
        self.files.iter().map(|f| f.packed_size).sum()
    }

    /// Rejects unsupported formats, invalid versions, unsafe paths, bad hashes
    /// or duplicate entries.
    pub fn validate(&self) -> Result<(), UpdateError> {
        if self.format != FORMAT {
            return Err(UpdateError::BadManifest(format!(
                "unsupported format {} (expected {FORMAT})",
                self.format
            )));
        }
        if Version::parse(&self.version).is_none() {
            return Err(UpdateError::BadManifest(format!(
                "invalid version `{}`",
                self.version
            )));
        }
        if self.platform.is_empty()
            || !self
                .platform
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(UpdateError::BadManifest(format!(
                "invalid platform `{}`",
                self.platform
            )));
        }
        validate_rel_path(&self.files_name)?;
        if self.files_name.contains('/') {
            return Err(UpdateError::BadManifest(format!(
                "files_name must be a single file name, got `{}`",
                self.files_name
            )));
        }
        let mut seen = HashSet::with_capacity(self.files.len());
        for entry in &self.files {
            validate_rel_path(&entry.path)?;
            if !is_valid_sha256(&entry.sha256) {
                return Err(UpdateError::BadManifest(format!(
                    "invalid sha256 for `{}`",
                    entry.path
                )));
            }
            if entry.offset.checked_add(entry.packed_size).is_none() {
                return Err(UpdateError::BadManifest(format!(
                    "byte range overflow for `{}`",
                    entry.path
                )));
            }
            // Case-insensitive uniqueness protects Windows installs.
            let lower = entry.path.to_ascii_lowercase();
            if !seen.insert(lower) {
                return Err(UpdateError::BadManifest(format!(
                    "duplicate path `{}`",
                    entry.path
                )));
            }
        }
        Ok(())
    }
}

/// Checks that `rel` is a safe relative path strictly inside an install folder.
pub fn validate_rel_path(rel: &str) -> Result<(), UpdateError> {
    let bad = |why: &str| UpdateError::UnsafePath {
        path: rel.to_owned(),
        why: why.to_owned(),
    };
    if rel.is_empty() {
        return Err(bad("empty path"));
    }
    if rel.starts_with('/') || rel.ends_with('/') {
        return Err(bad("leading or trailing slash"));
    }
    if rel.contains('\\') {
        return Err(bad("backslash not allowed"));
    }
    if rel.contains(':') {
        return Err(bad("colon not allowed"));
    }
    if rel.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(bad("control character not allowed"));
    }
    for (idx, part) in rel.split('/').enumerate() {
        if part.is_empty() || part == "." || part == ".." {
            return Err(bad("empty or traversal component"));
        }
        if part.ends_with(' ') || part.ends_with('.') {
            return Err(bad("trailing space or dot"));
        }
        if idx == 0 && (part == STATE_DIR || part == INSTALLED_MANIFEST) {
            return Err(bad("reserved updater path"));
        }
        let stem = part.split('.').next().unwrap_or(part).to_ascii_uppercase();
        if is_windows_reserved(&stem) {
            return Err(bad("reserved device name"));
        }
    }
    Ok(())
}

/// Joins a validated relative path onto `base`.
pub fn safe_join(base: &Path, rel: &str) -> Result<PathBuf, UpdateError> {
    validate_rel_path(rel)?;
    let mut out = base.to_path_buf();
    for part in rel.split('/') {
        out.push(part);
    }
    Ok(out)
}

fn is_windows_reserved(upper_stem: &str) -> bool {
    matches!(
        upper_stem,
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub fn is_valid_sha256(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_ordering_handles_multi_digit_parts() {
        let v = |s| Version::parse(s).expect("version");
        assert!(v("0.5.0") > v("0.4.0"));
        assert!(v("0.10.0") > v("0.9.9"));
        assert_eq!(v("v0.5.0"), v("0.5.0"));
        assert!(Version::parse("0.5").is_none());
        assert!(Version::parse("0.5.0.1").is_none());
        assert!(Version::parse("0.5.x").is_none());
    }

    #[test]
    fn rejects_unsafe_manifest_paths() {
        for bad in [
            "",
            "/etc/passwd",
            "../outside",
            "data/../../outside",
            "data/./file",
            "data//file",
            "data\\file",
            "C:foo",
            "data/foo:bar",
            "CON",
            "data/nul.txt",
            "data/file ",
            "data/file.",
            ".sortie-update/journal.ron",
            ".sortie-manifest",
            "data/a\0b",
        ] {
            assert!(validate_rel_path(bad).is_err(), "should reject `{bad}`");
        }
        for good in [
            "sortie",
            "sortie.exe",
            "data/shaders/sky.frag",
            "README.txt",
        ] {
            assert!(validate_rel_path(good).is_ok(), "should accept `{good}`");
        }
    }

    #[test]
    fn manifest_round_trip_and_duplicate_rejection() {
        let mut m = Manifest {
            format: FORMAT,
            version: "0.5.0".to_owned(),
            platform: "linux-x86_64".to_owned(),
            files_name: "sortie-linux-x86_64.files".to_owned(),
            files: vec![FileEntry {
                path: "data/a.txt".to_owned(),
                size: 5,
                sha256: "a".repeat(64),
                offset: 0,
                packed_size: 10,
                executable: false,
            }],
        };
        let ron = m.to_ron().expect("serialize");
        let parsed = Manifest::parse(&ron).expect("parse");
        assert_eq!(parsed, m);

        // Case-insensitive duplicate is refused.
        m.files.push(FileEntry {
            path: "data/A.txt".to_owned(),
            size: 5,
            sha256: "b".repeat(64),
            offset: 10,
            packed_size: 10,
            executable: false,
        });
        assert!(m.validate().is_err());
    }
}
