//! Golden-image regression test (PLAN.md §9): renders every verification
//! scene on the reference software renderer, through both the desktop GL 3.1
//! and the GLES 3.0 paths, and compares them with `tests/golden/`.
//!
//! Needs Mesa (llvmpipe) with EGL, as in CI. Update the goldens after an
//! intentional visual change with `just golden-update`, and look at them.

use std::path::PathBuf;
use std::process::Command;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn run_golden(api: &str) {
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("golden-{api}"));
    let output = Command::new(env!("CARGO_BIN_EXE_sortie-tools"))
        .args(["golden", "--gl", api, "--out"])
        .arg(&out)
        .arg("--golden-dir")
        .arg(workspace_root().join("tests/golden"))
        .env("SDL_VIDEODRIVER", "offscreen")
        .env("LIBGL_ALWAYS_SOFTWARE", "1")
        .output()
        .expect("sortie-tools runs");
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "golden comparison failed on {api} (actual and diff images in {}):\n{log}",
        out.display()
    );
}

#[test]
fn golden_images_match_on_llvmpipe_desktop_gl() {
    run_golden("desktop");
}

#[test]
fn golden_images_match_on_llvmpipe_gles() {
    run_golden("es");
}
