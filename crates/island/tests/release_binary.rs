//! Integration/regression: the release binary builds on Windows and runs cleanly.

use std::process::Command;

#[test]
fn release_binary_builds_and_exits_cleanly() {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let build = Command::new(&cargo)
        .args(["build", "--release", "-p", "island"])
        .current_dir(&root)
        .status()
        .expect("spawn cargo");
    assert!(build.success(), "release build failed");

    let exe = root.join("target/release/island.exe");
    let out = Command::new(&exe).output().expect("run island.exe");
    assert!(out.status.success(), "island exited with {}", out.status);
    assert!(
        out.stdout.is_empty() && out.stderr.is_empty(),
        "binary must be silent"
    );
}
