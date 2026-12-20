"""Regression for the drift check: it passes on the repo and fails when any side moves.

Run: python bar/tests/check_geometry_tests.py   (needs PyYAML)
"""
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CHECK = ROOT / "bar/tests/check_geometry.py"
CONFIG = (ROOT / "bar/config.yaml").read_text(encoding="utf-8")
CSS = (ROOT / "bar/styles.css").read_text(encoding="utf-8")
RUST = (ROOT / "crates/island-core/src/lib.rs").read_text(encoding="utf-8")
failures = 0


def run(config=CONFIG, css=CSS, rust=RUST):
    with tempfile.TemporaryDirectory() as d:
        d = Path(d)
        (d / "config.yaml").write_text(config, encoding="utf-8")
        (d / "styles.css").write_text(css, encoding="utf-8")
        (d / "lib.rs").write_text(rust, encoding="utf-8")
        return subprocess.run(
            [sys.executable, str(CHECK), "--config", str(d / "config.yaml"), "--css", str(d / "styles.css"), "--rust", str(d / "lib.rs")],
            capture_output=True, text=True,
        )


def expect(name, result, passes):
    global failures
    ok = (result.returncode == 0) == passes
    print(("  ok   " if ok else "  FAIL ") + name)
    if not ok:
        failures += 1
        print(result.stdout + result.stderr)


def swap(text, old, new):
    assert old in text, f"test setup: {old!r} not found"
    return text.replace(old, new, 1)


expect("the repo as it is passes", run(), True)
expect("config top offset changed", run(config=swap(CONFIG, "top: 10", "top: 5")), False)
expect("config height changed", run(config=swap(CONFIG, "height: 33", "height: 40")), False)
expect("config bottom padding added", run(config=swap(CONFIG, "bottom: 0", "bottom: 4")), False)
expect("app bar reservation turned off", run(config=swap(CONFIG, "windows_app_bar: true", "windows_app_bar: false")), False)
expect("Rust top offset changed", run(rust=swap(RUST, "pub const TOP: f32 = 10.0;", "pub const TOP: f32 = 11.0;\n    //")), False)
expect("Rust height changed", run(rust=swap(RUST, "pub const HEIGHT: f32 = 33.0;\n    /// Everything", "pub const HEIGHT: f32 = 34.0;\n    /// Everything")), False)
expect("Rust reserved height decoupled", run(rust=swap(RUST, "RESERVED_HEIGHT: f32 = TOP + HEIGHT;", "RESERVED_HEIGHT: f32 = 50.0;")), False)
expect("stylesheet pins another pill height", run(css=CSS + "\n.yasb-bar .widget {\n  height: 40px;\n}\n"), False)
expect("stylesheet gives the bar a margin", run(css=swap(CSS, ".yasb-bar {\n  background-color: transparent;", ".yasb-bar {\n  margin-top: 5px;\n  background-color: transparent;")), False)
expect("stylesheet pins the right pill height", run(css=CSS + "\n.yasb-bar .widget {\n  height: 33px;\n}\n"), True)
sys.exit(1 if failures else 0)
