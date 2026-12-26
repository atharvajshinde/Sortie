//! Builds a release's `.files` blob and `.manifest` from a staged directory.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::write::ZlibEncoder;

use crate::UpdateError;
use crate::manifest::{
    FORMAT, FileEntry, INSTALLED_MANIFEST, Manifest, STATE_DIR, files_asset_name,
    manifest_asset_name, validate_rel_path,
};
use crate::sha256::Sha256;

/// Summary of a packed release.
#[derive(Debug, Clone)]
pub struct PackSummary {
    pub manifest_path: PathBuf,
    pub files_path: PathBuf,
    pub file_count: usize,
    pub raw_bytes: u64,
    pub packed_bytes: u64,
}

/// Packs every regular file in `source_dir` into `out_dir/sortie-<platform>.files`
/// and `out_dir/sortie-<platform>.manifest`.
///
/// Entries are sorted by relative path so the output is reproducible.
pub fn pack_directory(
    source_dir: &Path,
    out_dir: &Path,
    version: &str,
    platform: &str,
) -> Result<PackSummary, UpdateError> {
    let mut rels = Vec::new();
    collect_files(source_dir, Path::new(""), &mut rels)?;
    rels.sort();

    fs::create_dir_all(out_dir).map_err(|source| UpdateError::Io {
        path: out_dir.to_owned(),
        source,
    })?;

    let files_name = files_asset_name(platform);
    let manifest_name = manifest_asset_name(platform);
    let files_path = out_dir.join(&files_name);
    let manifest_path = out_dir.join(&manifest_name);

    let mut out_files = File::create(&files_path).map_err(|source| UpdateError::Io {
        path: files_path.clone(),
        source,
    })?;

    let mut entries = Vec::with_capacity(rels.len());
    let mut offset = 0u64;
    let mut raw_bytes = 0u64;
    let mut buf = [0u8; 65_536];

    for rel in rels {
        validate_rel_path(&rel)?;
        let abs = source_dir.join(&rel);
        let meta = fs::metadata(&abs).map_err(|source| UpdateError::Io {
            path: abs.clone(),
            source,
        })?;
        let executable = is_executable(&meta);

        let mut input = File::open(&abs).map_err(|source| UpdateError::Io {
            path: abs.clone(),
            source,
        })?;
        let mut hasher = Sha256::new();
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::new(6));
        let mut size = 0u64;
        loop {
            let n = input.read(&mut buf).map_err(|source| UpdateError::Io {
                path: abs.clone(),
                source,
            })?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            encoder
                .write_all(&buf[..n])
                .map_err(|source| UpdateError::Io {
                    path: files_path.clone(),
                    source,
                })?;
            size += n as u64;
        }
        let packed = encoder.finish().map_err(|source| UpdateError::Io {
            path: files_path.clone(),
            source,
        })?;
        out_files
            .write_all(&packed)
            .map_err(|source| UpdateError::Io {
                path: files_path.clone(),
                source,
            })?;

        let packed_size = packed.len() as u64;
        entries.push(FileEntry {
            path: rel,
            size,
            sha256: hasher.finalize_hex(),
            offset,
            packed_size,
            executable,
        });
        offset += packed_size;
        raw_bytes += size;
    }

    out_files.flush().map_err(|source| UpdateError::Io {
        path: files_path.clone(),
        source,
    })?;

    let manifest = Manifest {
        format: FORMAT,
        version: version.to_owned(),
        platform: platform.to_owned(),
        files_name,
        files: entries,
    };
    manifest.validate()?;
    let ron = manifest.to_ron()?;
    fs::write(&manifest_path, ron).map_err(|source| UpdateError::Io {
        path: manifest_path.clone(),
        source,
    })?;

    Ok(PackSummary {
        manifest_path,
        files_path,
        file_count: manifest.files.len(),
        raw_bytes,
        packed_bytes: offset,
    })
}

fn collect_files(root: &Path, rel: &Path, out: &mut Vec<String>) -> Result<(), UpdateError> {
    let dir = if rel.as_os_str().is_empty() {
        root.to_owned()
    } else {
        root.join(rel)
    };
    let rd = fs::read_dir(&dir).map_err(|source| UpdateError::Io {
        path: dir.clone(),
        source,
    })?;
    for entry in rd {
        let entry = entry.map_err(|source| UpdateError::Io {
            path: dir.clone(),
            source,
        })?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if rel.as_os_str().is_empty() && (name_str == STATE_DIR || name_str == INSTALLED_MANIFEST) {
            continue;
        }
        let child_rel = rel.join(&name);
        let ft = entry.file_type().map_err(|source| UpdateError::Io {
            path: entry.path(),
            source,
        })?;
        if ft.is_dir() {
            collect_files(root, &child_rel, out)?;
        } else if ft.is_file() {
            let mut s = String::new();
            for (i, comp) in child_rel.components().enumerate() {
                if i > 0 {
                    s.push('/');
                }
                s.push_str(&comp.as_os_str().to_string_lossy());
            }
            out.push(s);
        }
    }
    Ok(())
}

#[cfg(unix)]
fn is_executable(meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_meta: &fs::Metadata) -> bool {
    false
}

/// Applies the executable bit on Unix when requested.
#[cfg(unix)]
pub(crate) fn set_executable(path: &Path, executable: bool) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if !executable {
        return Ok(());
    }
    let mut perms = fs::metadata(path)?.permissions();
    perms.set_mode(perms.mode() | 0o755);
    fs::set_permissions(path, perms)
}

#[cfg(not(unix))]
pub(crate) fn set_executable(_path: &Path, _executable: bool) -> io::Result<()> {
    Ok(())
}
