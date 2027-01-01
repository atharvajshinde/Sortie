//! End-to-end tests for delta manifests, resumable staging, failure handling
//! (cut connection, damaged file, disk full, file in use), and rollback at
//! every phase of the swap.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use sortie_update::{
    Manifest, Phase, Recovery, StageProgress, UpdateError, apply_swap, confirm_launch,
    fetch_manifest, pack_directory, plan, prepare_swap, read_journal, recover_on_start, rollback,
    sha256::hash_file, stage_update, write_journal,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "sortie-update-test-{tag}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Tiny local HTTP/1.1 range server with optional fault injection (cut connection
/// mid-transfer or corrupt one byte).
struct TestServer {
    base_url: String,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl TestServer {
    fn start(dir: &Path, cut_after_bytes: Option<usize>, corrupt_files: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        listener.set_nonblocking(true).expect("nonblocking");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let root = dir.to_owned();
        let cuts_left = Arc::new(AtomicUsize::new(usize::from(cut_after_bytes.is_some())));

        let handle = thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut req_buf = [0u8; 4096];
                        let n = stream.read(&mut req_buf).unwrap_or(0);
                        if n == 0 {
                            continue;
                        }
                        let req = String::from_utf8_lossy(&req_buf[..n]);
                        let mut lines = req.lines();
                        let first = lines.next().unwrap_or("");
                        let mut parts = first.split_whitespace();
                        let method = parts.next().unwrap_or("");
                        let path = parts.next().unwrap_or("/").trim_start_matches('/');
                        let mut range_hdr: Option<(u64, u64)> = None;
                        for line in lines {
                            if let Some((k, v)) = line.split_once(':')
                                && k.eq_ignore_ascii_case("range")
                                && let Some(spec) = v.trim().strip_prefix("bytes=")
                                && let Some((a, b)) = spec.split_once('-')
                                && let (Ok(s), Ok(e)) = (a.parse::<u64>(), b.parse::<u64>())
                            {
                                range_hdr = Some((s, e));
                            }
                        }

                        let file_path = root.join(path);
                        let Ok(mut body) = fs::read(&file_path) else {
                            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                            continue;
                        };
                        if corrupt_files && path.ends_with(".files") && !body.is_empty() {
                            let mid = body.len() / 2;
                            body[mid] ^= 0xff;
                        }
                        let total = body.len() as u64;
                        let (status, slice, extra) = if let Some((s, e)) = range_hdr {
                            let end = e.min(total.saturating_sub(1));
                            let slice = if s <= end && (end as usize) < body.len() {
                                &body[s as usize..=end as usize]
                            } else {
                                &[]
                            };
                            (
                                "206 Partial Content",
                                slice,
                                format!("Content-Range: bytes {s}-{end}/{total}\r\n"),
                            )
                        } else {
                            ("200 OK", body.as_slice(), String::new())
                        };
                        let headers = format!(
                            "HTTP/1.1 {status}\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nETag: \"v1\"\r\n{extra}Connection: close\r\n\r\n",
                            slice.len()
                        );
                        let _ = stream.write_all(headers.as_bytes());
                        if method != "HEAD" {
                            if let Some(limit) = cut_after_bytes
                                && path.ends_with(".files")
                                && cuts_left.fetch_sub(1, Ordering::Relaxed) > 0
                            {
                                let cut = limit.min(slice.len());
                                let _ = stream.write_all(&slice[..cut]);
                                let _ = stream.flush();
                                // Drop stream abruptly to simulate a cut connection.
                                continue;
                            }
                            let _ = stream.write_all(slice);
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            base_url: format!("http://127.0.0.1:{port}"),
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn write_tree(root: &Path, files: &[(&str, &[u8])]) {
    for (rel, data) in files {
        let p = root.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).expect("parent");
        }
        fs::write(&p, data).expect("write");
    }
}

fn snapshot_tree(root: &Path) -> BTreeMap<String, String> {
    fn walk(root: &Path, rel: &Path, out: &mut BTreeMap<String, String>) {
        let dir = if rel.as_os_str().is_empty() {
            root.to_owned()
        } else {
            root.join(rel)
        };
        for entry in fs::read_dir(&dir).expect("read_dir") {
            let entry = entry.expect("entry");
            let name = entry.file_name();
            let s = name.to_string_lossy();
            if rel.as_os_str().is_empty() && (s == ".sortie-update" || s == ".sortie-manifest") {
                continue;
            }
            let child = rel.join(&name);
            let ft = entry.file_type().expect("ft");
            if ft.is_dir() {
                walk(root, &child, out);
            } else if ft.is_file() {
                let (hash, _) = hash_file(&entry.path()).expect("hash");
                out.insert(child.to_string_lossy().replace('\\', "/"), hash);
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, Path::new(""), &mut out);
    out
}

#[test]
fn delta_update_downloads_only_changed_files_and_matches_fresh_install() {
    let tmp = TempDir::new("delta");
    let v4_src = tmp.path().join("v4");
    let v5_src = tmp.path().join("v5");
    let dist = tmp.path().join("dist");
    let install = tmp.path().join("install");
    let fresh = tmp.path().join("fresh");

    let big_unchanged = vec![0x55u8; 200_000];
    let old_bin = b"sortie-0.4.0-binary-contents";
    let new_bin = b"sortie-0.5.0-binary-contents-updated";
    let removed_file = b"obsolete shader from 0.4.0";
    let added_file = b"new 0.5.0 terrain material";

    write_tree(
        &v4_src,
        &[
            ("sortie", old_bin),
            ("data/big.bin", &big_unchanged),
            ("data/old.frag", removed_file),
        ],
    );
    write_tree(
        &v5_src,
        &[
            ("sortie", new_bin),
            ("data/big.bin", &big_unchanged),
            ("data/new.frag", added_file),
        ],
    );

    // Pack v0.4.0 and v0.5.0.
    let p4 = pack_directory(&v4_src, &dist.join("v4"), "0.4.0", "linux-x86_64").expect("pack v4");
    let p5 = pack_directory(&v5_src, &dist.join("v5"), "0.5.0", "linux-x86_64").expect("pack v5");

    // Install v0.4.0 into `install` (including its .sortie-manifest).
    write_tree(
        &install,
        &[
            ("sortie", old_bin),
            ("data/big.bin", &big_unchanged),
            ("data/old.frag", removed_file),
        ],
    );
    fs::copy(&p4.manifest_path, install.join(".sortie-manifest")).expect("copy v4 manifest");

    let srv = TestServer::start(&dist.join("v5"), None, false);
    let m5_url = format!("{}/sortie-linux-x86_64.manifest", srv.base_url);
    let f5_url = format!("{}/sortie-linux-x86_64.files", srv.base_url);

    let manifest = fetch_manifest(&m5_url, &tmp.path().join("tmp")).expect("fetch manifest");
    assert_eq!(manifest.version, "0.5.0");

    let p = plan(&install, &manifest).expect("plan");
    assert_eq!(p.kept, vec!["data/big.bin"]);
    assert_eq!(p.remove, vec!["data/old.frag"]);
    assert_eq!(p.download.len(), 2);

    let progress = StageProgress::default();
    let staged = stage_update(&install, &manifest, &f5_url, &progress, 1_000_000).expect("stage");
    assert!(
        staged.bytes_downloaded < 500,
        "only changed files should be downloaded, got {} bytes (full packed {})",
        staged.bytes_downloaded,
        p5.packed_bytes
    );

    prepare_swap(&install, "0.4.0", "0.5.0", &staged.plan).expect("prepare");
    apply_swap(&install, Duration::from_secs(2)).expect("swap");
    assert!(confirm_launch(&install).expect("confirm"));

    // Fresh install from the same server must match byte-for-byte.
    let fp = StageProgress::default();
    let fresh_staged = stage_update(&fresh, &manifest, &f5_url, &fp, 1_000_000).expect("fresh");
    prepare_swap(&fresh, "0.0.0", "0.5.0", &fresh_staged.plan).expect("prepare fresh");
    apply_swap(&fresh, Duration::from_secs(2)).expect("swap fresh");
    assert!(confirm_launch(&fresh).expect("confirm fresh"));

    assert_eq!(snapshot_tree(&install), snapshot_tree(&fresh));
    assert_eq!(snapshot_tree(&install), snapshot_tree(&v5_src));
}

#[test]
fn cut_connection_resumes_and_completes() {
    let tmp = TempDir::new("cut");
    let src = tmp.path().join("src");
    let dist = tmp.path().join("dist");
    let install = tmp.path().join("install");

    let payload: Vec<u8> = (0..120_000u32)
        .map(|i| (i.wrapping_mul(31) % 251) as u8)
        .collect();
    write_tree(&src, &[("data/payload.bin", &payload)]);
    pack_directory(&src, &dist, "0.5.0", "linux-x86_64").expect("pack");

    // Cut the first transfer after 2048 bytes; sortie-fetch resumes automatically.
    let srv = TestServer::start(&dist, Some(2048), false);
    let m = fetch_manifest(
        &format!("{}/sortie-linux-x86_64.manifest", srv.base_url),
        &tmp.path().join("tmp"),
    )
    .expect("manifest");
    let progress = StageProgress::default();
    let staged = stage_update(
        &install,
        &m,
        &format!("{}/sortie-linux-x86_64.files", srv.base_url),
        &progress,
        1_000_000,
    )
    .expect("resumed stage");
    prepare_swap(&install, "0.4.0", "0.5.0", &staged.plan).expect("prepare");
    apply_swap(&install, Duration::from_secs(2)).expect("swap");
    confirm_launch(&install).expect("confirm");
    assert_eq!(
        fs::read(install.join("data/payload.bin")).expect("read"),
        payload
    );
}

#[test]
fn progress_never_goes_back() {
    let source = TempDir::new("steady-src");
    let out = TempDir::new("steady-out");
    let install = TempDir::new("steady-install");
    // Noise, so that it stays this large when packed.
    let mut state = 1u32;
    let noise: Vec<Vec<u8>> = (0..8)
        .map(|_| {
            (0..1_000_000)
                .map(|_| {
                    state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (state >> 24) as u8
                })
                .collect()
        })
        .collect();
    let names: Vec<String> = (0..noise.len()).map(|k| format!("data/{k}.bin")).collect();
    let files: Vec<(&str, &[u8])> = names
        .iter()
        .map(String::as_str)
        .zip(noise.iter().map(Vec::as_slice))
        .collect();
    write_tree(source.path(), &files);
    pack_directory(source.path(), out.path(), "1.0.0", "linux-x86_64").expect("pack");
    // The pause after the cut leaves time to see most of it loaded.
    let server = TestServer::start(out.path(), Some(6_000_000), false);
    let manifest = fetch_manifest(
        &format!("{}/sortie-linux-x86_64.manifest", server.base_url),
        &install.path().join("tmp"),
    )
    .expect("manifest");

    let progress = StageProgress::default();
    let done = Arc::new(AtomicBool::new(false));
    let (seen, stop) = (progress.clone(), done.clone());
    let watcher = thread::spawn(move || {
        let mut most = 0;
        while !stop.load(Ordering::Relaxed) {
            let now = seen.done_bytes();
            assert!(now >= most, "{most} bytes, then {now}");
            most = now;
            thread::sleep(Duration::from_micros(200));
        }
    });
    stage_update(
        install.path(),
        &manifest,
        &format!("{}/sortie-linux-x86_64.files", server.base_url),
        &progress,
        0,
    )
    .expect("stage");
    done.store(true, Ordering::Relaxed);
    watcher.join().expect("progress went back");
    assert_eq!(progress.done_bytes(), progress.total_bytes());
    assert_eq!(progress.files_done(), progress.files_total());
}

#[test]
fn damaged_file_is_refused_without_touching_install() {
    let tmp = TempDir::new("damaged");
    let src = tmp.path().join("src");
    let dist = tmp.path().join("dist");
    let install = tmp.path().join("install");

    write_tree(&install, &[("sortie", b"good-v4")]);
    write_tree(
        &src,
        &[("sortie", b"good-v5-longer-payload-for-zlib-corruption")],
    );
    pack_directory(&src, &dist, "0.5.0", "linux-x86_64").expect("pack");

    let srv = TestServer::start(&dist, None, true);
    let m = fetch_manifest(
        &format!("{}/sortie-linux-x86_64.manifest", srv.base_url),
        &tmp.path().join("tmp"),
    )
    .expect("manifest");
    let progress = StageProgress::default();
    let err = stage_update(
        &install,
        &m,
        &format!("{}/sortie-linux-x86_64.files", srv.base_url),
        &progress,
        1_000_000,
    )
    .expect_err("must reject damaged blob");
    assert!(matches!(err, UpdateError::Damaged { .. }), "got {err:?}");
    assert_eq!(fs::read(install.join("sortie")).expect("read"), b"good-v4");
}

#[test]
fn disk_full_is_refused_before_downloading() {
    let tmp = TempDir::new("diskfull");
    let src = tmp.path().join("src");
    let dist = tmp.path().join("dist");
    let install = tmp.path().join("install");
    write_tree(&src, &[("sortie", b"hello")]);
    pack_directory(&src, &dist, "0.5.0", "linux-x86_64").expect("pack");
    let m_text = fs::read_to_string(dist.join("sortie-linux-x86_64.manifest")).expect("m");
    let m = Manifest::parse(&m_text).expect("parse");

    let progress = StageProgress::default();
    // Ask for impossibly huge free spare bytes.
    let err = stage_update(
        &install,
        &m,
        "http://127.0.0.1:1/never-called",
        &progress,
        u64::MAX / 2,
    )
    .expect_err("disk full");
    assert!(matches!(err, UpdateError::DiskFull { .. }), "got {err:?}");
}

#[test]
fn rollback_recovers_from_power_cut_at_every_phase() {
    // Test rollback from: Ready, Swapping (partial backup + partial move),
    // Verifying (new binary crashed before main menu), and RollingBack (power cut mid-rollback).
    for phase in [
        Phase::Ready,
        Phase::Swapping,
        Phase::Verifying,
        Phase::RollingBack,
    ] {
        let tmp = TempDir::new(&format!("rollback-{phase:?}"));
        let install = tmp.path().join("install");
        let v4_files: &[(&str, &[u8])] = &[
            ("sortie", b"v4-bin"),
            ("data/keep.txt", b"same"),
            ("data/old.txt", b"old-only"),
        ];
        write_tree(&install, v4_files);
        let before = snapshot_tree(&install);

        let v5_src = tmp.path().join("v5");
        write_tree(
            &v5_src,
            &[
                ("sortie", b"v5-bin"),
                ("data/keep.txt", b"same"),
                ("data/new.txt", b"new-only"),
            ],
        );
        let dist = tmp.path().join("dist");
        pack_directory(&v5_src, &dist, "0.5.0", "linux-x86_64").expect("pack");
        let srv = TestServer::start(&dist, None, false);
        let m = fetch_manifest(
            &format!("{}/sortie-linux-x86_64.manifest", srv.base_url),
            &tmp.path().join("tmp"),
        )
        .expect("m");
        let staged = stage_update(
            &install,
            &m,
            &format!("{}/sortie-linux-x86_64.files", srv.base_url),
            &StageProgress::default(),
            1_000_000,
        )
        .expect("stage");
        let mut journal = prepare_swap(&install, "0.4.0", "0.5.0", &staged.plan).expect("prepare");

        match phase {
            Phase::Ready => {
                rollback(&install).expect("rollback ready");
            }
            Phase::Swapping => {
                // Simulate power cut after backing up `sortie` and half-writing new files.
                let backup = install.join(".sortie-update/backup");
                fs::create_dir_all(&backup).expect("backup");
                fs::rename(install.join("sortie"), backup.join("sortie")).expect("move");
                fs::write(install.join("sortie"), b"half-v5").expect("partial");
                fs::write(install.join("data/new.txt"), b"new-only").expect("added");
                journal.phase = Phase::Swapping;
                write_journal(&install, &journal).expect("write journal");

                let rec = recover_on_start(&install).expect("recover");
                assert!(matches!(rec, Recovery::RolledBack { .. }), "got {rec:?}");
            }
            Phase::Verifying => {
                // Complete swap, then simulate new binary crashing before confirm_launch.
                apply_swap(&install, Duration::from_secs(2)).expect("swap");
                // First start enters PendingConfirm (launch_attempts becomes 2).
                let first = recover_on_start(&install).expect("first start");
                assert!(matches!(first, Recovery::PendingConfirm { .. }));
                // Crashes without calling confirm_launch! Next start rolls back.
                let second = recover_on_start(&install).expect("second start");
                assert!(matches!(second, Recovery::RolledBack { .. }));
            }
            Phase::RollingBack => {
                apply_swap(&install, Duration::from_secs(2)).expect("swap");
                // Simulate a crash midway through rollback (some files still new, some in backup).
                let mut j = read_journal(&install).expect("read").expect("journal");
                j.phase = Phase::RollingBack;
                write_journal(&install, &j).expect("write");
                let rec = recover_on_start(&install).expect("recover");
                assert!(matches!(rec, Recovery::RolledBack { .. }));
            }
        }

        assert_eq!(snapshot_tree(&install), before, "phase {phase:?}");
        assert!(read_journal(&install).expect("read").is_none());
    }
}

#[test]
fn file_in_use_during_swap_rolls_back_cleanly() {
    let tmp = TempDir::new("inuse");
    let install = tmp.path().join("install");
    write_tree(&install, &[("sortie", b"v4-bin"), ("data/a.txt", b"v4-a")]);
    let before = snapshot_tree(&install);

    let v5 = tmp.path().join("v5");
    write_tree(&v5, &[("sortie", b"v5-bin"), ("data/a.txt", b"v5-a")]);
    let dist = tmp.path().join("dist");
    pack_directory(&v5, &dist, "0.5.0", "linux-x86_64").expect("pack");
    let srv = TestServer::start(&dist, None, false);
    let m = fetch_manifest(
        &format!("{}/sortie-linux-x86_64.manifest", srv.base_url),
        &tmp.path().join("tmp"),
    )
    .expect("m");
    let staged = stage_update(
        &install,
        &m,
        &format!("{}/sortie-linux-x86_64.files", srv.base_url),
        &StageProgress::default(),
        1_000_000,
    )
    .expect("stage");
    prepare_swap(&install, "0.4.0", "0.5.0", &staged.plan).expect("prepare");

    // Simulate a missing staged file (or unmovable file) causing swap failure mid-way.
    // Force `data/a.txt` destination to be a non-empty directory so rename fails.
    fs::remove_file(install.join("data/a.txt")).expect("rm");
    fs::create_dir_all(install.join("data/a.txt/blocker")).expect("dir");
    // Update backed_up so backup step succeeds for `sortie` then step 2 fails on `data/a.txt`.
    let mut j = read_journal(&install).expect("j").expect("some");
    j.backed_up.retain(|p| p != "data/a.txt");
    write_journal(&install, &j).expect("write");

    let err = apply_swap(&install, Duration::from_millis(60)).expect_err("must fail");
    assert!(matches!(err, UpdateError::FileInUse { .. }), "got {err:?}");
    // `sortie` (which had already been moved to backup) must have been restored!
    assert_eq!(fs::read(install.join("sortie")).expect("read"), b"v4-bin");
    // Clean up our synthetic blocker and verify remaining files match.
    fs::remove_dir_all(install.join("data/a.txt")).expect("clean");
    fs::write(install.join("data/a.txt"), b"v4-a").expect("restore synthetic");
    assert_eq!(snapshot_tree(&install), before);
}
