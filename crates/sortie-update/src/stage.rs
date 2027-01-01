//! Delta planning and resumable HTTPS staging using [`sortie_fetch`].

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use flate2::read::ZlibDecoder;
use sortie_fetch::{Progress as FetchProgress, Request};

use crate::UpdateError;
use crate::manifest::{FileEntry, INSTALLED_MANIFEST, Manifest, STATE_DIR, safe_join};
use crate::pack::set_executable;
use crate::sha256::{Sha256, hash_file};

/// Coalesce adjacent entries separated by at most this gap into one range request.
const MAX_GAP_BYTES: u64 = 16 * 1024;
/// Maximum byte span of a single range request batch.
const MAX_BATCH_BYTES: u64 = 32 * 1024 * 1024;
/// Safety headroom left on disk after staging, bytes.
pub const DEFAULT_SPARE_BYTES: u64 = 100 * 1024 * 1024;

/// Progress and cancellation shared between the staging thread and UI.
#[derive(Debug, Clone, Default)]
pub struct StageProgress {
    inner: Arc<StageInner>,
}

#[derive(Debug, Default)]
struct StageInner {
    done_bytes: AtomicU64,
    total_bytes: AtomicU64,
    files_done: AtomicU64,
    files_total: AtomicU64,
    waiting: AtomicBool,
    cancelled: AtomicBool,
}

impl StageProgress {
    pub fn cancel(&self) {
        self.inner.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.inner.cancelled.load(Ordering::Relaxed)
    }

    pub fn done_bytes(&self) -> u64 {
        self.inner.done_bytes.load(Ordering::Relaxed)
    }

    pub fn total_bytes(&self) -> u64 {
        self.inner.total_bytes.load(Ordering::Acquire)
    }

    pub fn files_done(&self) -> u64 {
        self.inner.files_done.load(Ordering::Relaxed)
    }

    pub fn files_total(&self) -> u64 {
        self.inner.files_total.load(Ordering::Relaxed)
    }

    pub fn is_waiting(&self) -> bool {
        self.inner.waiting.load(Ordering::Relaxed)
    }
}

/// What differs between an installed directory and a target [`Manifest`].
#[derive(Debug, Clone)]
pub struct Plan {
    /// Files that must be downloaded and replaced or created.
    pub download: Vec<FileEntry>,
    /// Files already matching the target SHA-256 and size.
    pub kept: Vec<String>,
    /// Files present in the previously installed manifest but absent in the new one.
    pub remove: Vec<String>,
    /// Compressed bytes to download.
    pub download_bytes: u64,
    /// Uncompressed bytes to write to staging.
    pub stage_bytes: u64,
}

/// Computes the exact delta between `install_dir` and `manifest`.
pub fn plan(install_dir: &Path, manifest: &Manifest) -> Result<Plan, UpdateError> {
    manifest.validate()?;
    let mut download = Vec::new();
    let mut kept = Vec::new();
    let mut download_bytes = 0u64;
    let mut stage_bytes = 0u64;

    for entry in &manifest.files {
        let dest = safe_join(install_dir, &entry.path)?;
        if file_matches(&dest, entry) {
            kept.push(entry.path.clone());
        } else {
            download_bytes = download_bytes.saturating_add(entry.packed_size);
            stage_bytes = stage_bytes.saturating_add(entry.size);
            download.push(entry.clone());
        }
    }

    let wanted: HashSet<&str> = manifest.files.iter().map(|f| f.path.as_str()).collect();
    let mut remove = Vec::new();
    let old_manifest_path = install_dir.join(INSTALLED_MANIFEST);
    if let Ok(text) = fs::read_to_string(&old_manifest_path)
        && let Ok(old) = Manifest::parse(&text)
    {
        for old_entry in old.files {
            if !wanted.contains(old_entry.path.as_str()) {
                let path = safe_join(install_dir, &old_entry.path)?;
                if path.exists() {
                    remove.push(old_entry.path);
                }
            }
        }
    }

    Ok(Plan {
        download,
        kept,
        remove,
        download_bytes,
        stage_bytes,
    })
}

/// Fetches and validates a manifest from `url` via [`sortie_fetch`].
pub fn fetch_manifest(url: &str, temp_dir: &Path) -> Result<Manifest, UpdateError> {
    fs::create_dir_all(temp_dir).map_err(|source| UpdateError::Io {
        path: temp_dir.to_owned(),
        source,
    })?;
    let to = temp_dir.join(format!("manifest-{}.tmp", std::process::id()));
    let _ = sortie_fetch::forget(&to);
    let progress = FetchProgress::default();
    let req = Request {
        url: url.to_owned(),
        to: to.clone(),
        range: None,
        spare_bytes: 1_000_000,
    };
    let fetched = sortie_fetch::fetch(&req, &progress);
    let result = match fetched {
        Ok(_) => fs::read_to_string(&to)
            .map_err(|source| UpdateError::Io {
                path: to.clone(),
                source,
            })
            .and_then(|text| Manifest::parse(&text)),
        Err(e) => Err(UpdateError::Fetch(e)),
    };
    let _ = sortie_fetch::forget(&to);
    result
}

/// Result of staging an update into `<install_dir>/.sortie-update/stage`.
#[derive(Debug, Clone)]
pub struct Staged {
    pub plan: Plan,
    pub bytes_downloaded: u64,
    pub stage_dir: PathBuf,
}

/// Downloads, decompresses, and SHA-256-verifies every needed file in `plan`
/// into `<install_dir>/.sortie-update/stage`, then writes the new manifest
/// there. Does not touch any live file in `install_dir`.
pub fn stage_update(
    install_dir: &Path,
    manifest: &Manifest,
    files_url: &str,
    progress: &StageProgress,
    spare_bytes: u64,
) -> Result<Staged, UpdateError> {
    let plan = plan(install_dir, manifest)?;
    let state_dir = install_dir.join(STATE_DIR);
    let stage_dir = state_dir.join("stage");
    fs::create_dir_all(&stage_dir).map_err(|source| UpdateError::Io {
        path: stage_dir.clone(),
        source,
    })?;

    // Skip entries already verified in stage/ from an interrupted download.
    let mut todo: Vec<&FileEntry> = Vec::new();
    let mut already_done_bytes = 0u64;
    let mut already_done_files = 0u64;
    for entry in &plan.download {
        let staged_file = safe_join(&stage_dir, &entry.path)?;
        if file_matches(&staged_file, entry) {
            already_done_bytes += entry.packed_size;
            already_done_files += 1;
        } else {
            todo.push(entry);
        }
    }

    let total_packed: u64 = plan.download.iter().map(|e| e.packed_size).sum();
    progress
        .inner
        .done_bytes
        .store(already_done_bytes, Ordering::Relaxed);
    progress
        .inner
        .total_bytes
        .store(total_packed, Ordering::Release);
    progress
        .inner
        .files_total
        .store(plan.download.len() as u64, Ordering::Relaxed);
    progress
        .inner
        .files_done
        .store(already_done_files, Ordering::Relaxed);

    // Check free space before starting any downloads.
    let need_unpacked: u64 = todo.iter().map(|e| e.size).sum();
    let max_batch: u64 = todo
        .iter()
        .map(|e| e.packed_size)
        .max()
        .unwrap_or(0)
        .min(MAX_BATCH_BYTES);
    let need_total = need_unpacked
        .saturating_add(max_batch)
        .saturating_add(spare_bytes);
    if let Ok(free) = sortie_fetch::free_bytes(&stage_dir)
        && free < need_total
    {
        return Err(UpdateError::DiskFull {
            need_bytes: need_total,
            free_bytes: free,
        });
    }

    todo.sort_by_key(|e| e.offset);
    let batches = build_batches(&todo);
    let batch_part = state_dir.join("batch.part");
    let mut bytes_downloaded = 0u64;
    let mut completed_packed = already_done_bytes;

    for batch in batches {
        if progress.is_cancelled() {
            return Err(UpdateError::Cancelled);
        }
        let range = batch.start..batch.end;
        let fetch_progress = FetchProgress::default();
        let req = Request {
            url: files_url.to_owned(),
            to: batch_part.clone(),
            range: Some(range.clone()),
            spare_bytes,
        };

        // Relay progress and cancel flag from a lightweight monitor while fetch blocks.
        let stop_monitor = Arc::new(AtomicBool::new(false));
        let mon_stop = stop_monitor.clone();
        let mon_outer = progress.clone();
        let mon_fetch = fetch_progress.clone();
        let base_bytes = completed_packed;
        let batch_len = batch.end - batch.start;
        // Files that are already here may lie between those of the batch; the
        // total leaves them out.
        let batch_packed: u64 = batch.entries.iter().map(|e| e.packed_size).sum();
        let monitor = std::thread::spawn(move || {
            while !mon_stop.load(Ordering::Relaxed) {
                if mon_outer.is_cancelled() {
                    mon_fetch.cancel();
                }
                let got = mon_fetch.done_bytes().min(batch_packed);
                mon_outer
                    .inner
                    .done_bytes
                    .store(base_bytes.saturating_add(got), Ordering::Relaxed);
                mon_outer
                    .inner
                    .waiting
                    .store(mon_fetch.is_waiting(), Ordering::Relaxed);
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        });

        let fetch_res = sortie_fetch::fetch(&req, &fetch_progress);
        stop_monitor.store(true, Ordering::Relaxed);
        let _ = monitor.join();
        progress.inner.waiting.store(false, Ordering::Relaxed);

        match fetch_res {
            Ok(_) => {
                bytes_downloaded += batch_len;
                // All of it counts now and not file by file below: the number
                // would fall back first.
                completed_packed = completed_packed.saturating_add(batch_packed);
                progress
                    .inner
                    .done_bytes
                    .store(completed_packed, Ordering::Relaxed);
            }
            Err(sortie_fetch::FetchError::Cancelled) => return Err(UpdateError::Cancelled),
            Err(e) => return Err(UpdateError::Fetch(e)),
        }

        // Unpack and verify every file in this batch.
        let mut blob = File::open(&batch_part).map_err(|source| UpdateError::Io {
            path: batch_part.clone(),
            source,
        })?;
        for entry in batch.entries {
            if progress.is_cancelled() {
                return Err(UpdateError::Cancelled);
            }
            let rel_off = entry.offset - batch.start;
            unpack_and_verify(&mut blob, rel_off, entry, &stage_dir)?;
            progress.inner.files_done.fetch_add(1, Ordering::Relaxed);
        }
        drop(blob);
        let _ = sortie_fetch::forget(&batch_part);
    }

    // Write the target manifest into stage so swap installs it atomically too.
    let manifest_ron = manifest.to_ron()?;
    let staged_manifest = stage_dir.join(INSTALLED_MANIFEST);
    fs::write(&staged_manifest, manifest_ron).map_err(|source| UpdateError::Io {
        path: staged_manifest,
        source,
    })?;

    Ok(Staged {
        plan,
        bytes_downloaded,
        stage_dir,
    })
}

/// Checks whether a file on disk is a regular file matching `entry`'s size and SHA-256.
pub fn file_matches(path: &Path, entry: &FileEntry) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if !meta.file_type().is_file() || meta.len() != entry.size {
        return false;
    }
    match hash_file(path) {
        Ok((hash, len)) => len == entry.size && hash == entry.sha256,
        Err(_) => false,
    }
}

struct Batch<'a> {
    start: u64,
    end: u64,
    entries: Vec<&'a FileEntry>,
}

fn build_batches<'a>(sorted: &[&'a FileEntry]) -> Vec<Batch<'a>> {
    let mut batches: Vec<Batch<'a>> = Vec::new();
    for &entry in sorted {
        let entry_end = entry.offset + entry.packed_size;
        if let Some(last) = batches.last_mut() {
            let gap = entry.offset.saturating_sub(last.end);
            let new_end = last.end.max(entry_end);
            if gap <= MAX_GAP_BYTES && new_end - last.start <= MAX_BATCH_BYTES {
                last.end = new_end;
                last.entries.push(entry);
                continue;
            }
        }
        batches.push(Batch {
            start: entry.offset,
            end: entry_end,
            entries: vec![entry],
        });
    }
    batches
}

fn unpack_and_verify(
    blob: &mut File,
    rel_offset: u64,
    entry: &FileEntry,
    stage_dir: &Path,
) -> Result<(), UpdateError> {
    blob.seek(SeekFrom::Start(rel_offset))
        .map_err(|source| UpdateError::Io {
            path: stage_dir.to_owned(),
            source,
        })?;
    let limited = blob.take(entry.packed_size);
    let mut decoder = ZlibDecoder::new(limited);

    let dest = safe_join(stage_dir, &entry.path)?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|source| UpdateError::Io {
            path: parent.to_owned(),
            source,
        })?;
    }
    let tmp = dest.with_extension("sortietmp");
    let mut out = File::create(&tmp).map_err(|source| UpdateError::Io {
        path: tmp.clone(),
        source,
    })?;

    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65_536];
    let mut written = 0u64;
    let res: Result<(), UpdateError> = (|| {
        loop {
            let n = decoder.read(&mut buf).map_err(|e| UpdateError::Damaged {
                path: entry.path.clone(),
                why: format!("decompression failed: {e}"),
            })?;
            if n == 0 {
                break;
            }
            written += n as u64;
            if written > entry.size {
                return Err(UpdateError::Damaged {
                    path: entry.path.clone(),
                    why: format!("decompressed past expected {} bytes", entry.size),
                });
            }
            hasher.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(|source| UpdateError::Io {
                path: tmp.clone(),
                source,
            })?;
        }
        out.sync_all().map_err(|source| UpdateError::Io {
            path: tmp.clone(),
            source,
        })?;
        Ok(())
    })();
    drop(out);

    if let Err(e) = res {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }

    if written != entry.size {
        let _ = fs::remove_file(&tmp);
        return Err(UpdateError::Damaged {
            path: entry.path.clone(),
            why: format!("expected {} bytes, got {written}", entry.size),
        });
    }

    let actual_hash = hasher.finalize_hex();
    if actual_hash != entry.sha256 {
        let _ = fs::remove_file(&tmp);
        return Err(UpdateError::Damaged {
            path: entry.path.clone(),
            why: format!(
                "SHA-256 mismatch (expected {}, got {actual_hash})",
                entry.sha256
            ),
        });
    }

    set_executable(&tmp, entry.executable).map_err(|source| UpdateError::Io {
        path: tmp.clone(),
        source,
    })?;
    if dest.exists() {
        let _ = fs::remove_file(&dest);
    }
    fs::rename(&tmp, &dest).map_err(|source| UpdateError::Io {
        path: dest.clone(),
        source,
    })?;
    Ok(())
}

/// Removes any staged files left behind after a cancelled or failed update.
pub fn clear_stage(install_dir: &Path) -> io::Result<()> {
    let state = install_dir.join(STATE_DIR);
    if state.exists() {
        fs::remove_dir_all(state)?;
    }
    Ok(())
}
