//! The F-16C's far models must keep the outline and colours of the full
//! one, so a jet does not change its look with distance.

use std::path::PathBuf;
use std::process::Command;

fn check(tier: &str) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = Command::new(env!("CARGO_BIN_EXE_sortie-tools"))
        .args([
            "jet-views",
            "--check-lods",
            "--size",
            "640x360",
            "--tier",
            tier,
        ])
        .current_dir(root)
        .env("SDL_VIDEODRIVER", "offscreen")
        .env("LIBGL_ALWAYS_SOFTWARE", "1")
        .output()
        .expect("sortie-tools runs");
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "a far model drifted on {tier}:\n{log}"
    );
}

#[test]
fn far_models_match_the_full_one_on_potato() {
    check("potato");
}

#[test]
fn far_models_match_the_full_one_on_high() {
    check("high");
}
