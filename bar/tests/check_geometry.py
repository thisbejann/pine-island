"""Drift check: the Bar geometry in the YASB config must match the Island app's constants.

The Rust constants (crates/island-core/src/lib.rs, `mod bar`) are the source of truth: the
top offset, the pill height, the bottom gap and the reserved height the Solid strip covers. This fails when
bar/config.yaml or bar/styles.css says otherwise.

Run: python bar/tests/check_geometry.py [--config FILE] [--css FILE] [--rust FILE]   (needs PyYAML)
"""
import argparse
import re
import sys
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[2]
ap = argparse.ArgumentParser()
ap.add_argument("--config", default=str(ROOT / "bar/config.yaml"))
ap.add_argument("--css", default=str(ROOT / "bar/styles.css"))
ap.add_argument("--rust", default=str(ROOT / "crates/island-core/src/lib.rs"))
args = ap.parse_args()

failures = []


def check(cond, msg):
    print(("  ok   " if cond else "  FAIL ") + msg)
    if not cond:
        failures.append(msg)


def rust_const(src, name):
    m = re.search(r"pub mod bar \{(.*?)\n\}", src, re.S)
    if not m:
        sys.exit("no `pub mod bar` in the Rust source")
    c = re.search(rf"pub const {name}: f32 = ([^;]+);", m.group(1))
    if not c:
        sys.exit(f"no constant {name} in `mod bar`")
    expr = c.group(1).strip()
    values = {n: float(v) for n, v in re.findall(r"pub const (\w+): f32 = ([\d.]+);", m.group(1))}
    # `A + B` of earlier constants is the one expression the module uses.
    return sum(values[t.strip()] if t.strip() in values else float(t) for t in expr.split("+"))


rust = Path(args.rust).read_text(encoding="utf-8")
TOP, HEIGHT, BOTTOM, RESERVED = (rust_const(rust, n) for n in ("TOP", "HEIGHT", "BOTTOM", "RESERVED_HEIGHT"))
cfg = yaml.safe_load(Path(args.config).read_text(encoding="utf-8"))
css = Path(args.css).read_text(encoding="utf-8")
bar = cfg["bars"]["primary-bar"]
pad = bar["padding"]

print(f"Island app: top {TOP:g}, height {HEIGHT:g}, bottom {BOTTOM:g}, reserved {RESERVED:g}")
check(RESERVED == TOP + HEIGHT + BOTTOM, "reserved height is the top offset plus the height plus the bottom gap")
print("config")
check(pad["top"] == TOP, f"padding.top is the top offset ({pad['top']} vs {TOP:g})")
check(bar["dimensions"]["height"] == HEIGHT, f"dimensions.height is the pill height ({bar['dimensions']['height']} vs {HEIGHT:g})")
check(pad.get("bottom", 0) == BOTTOM, f"padding.bottom is the bottom gap ({pad.get('bottom', 0)} vs {BOTTOM:g})")
check(pad["top"] + bar["dimensions"]["height"] + pad.get("bottom", 0) == RESERVED,
      f"the Bar reserves {RESERVED:g} px at the top ({pad['top']} + {bar['dimensions']['height']} + {pad.get('bottom', 0)})")
check(bar["window_flags"]["windows_app_bar"] is True, "windows_app_bar reserves the area (a maximized window starts below it)")

print("stylesheet")
# A pill that sets its own height or a vertical margin moves the pills off the Island's line.
for sel, body in re.findall(r"([^{}]+)\{([^}]*)\}", re.sub(r"/\*.*?\*/", "", css, flags=re.S)):
    for prop, val in re.findall(r"(?<![-\w])((?:min-|max-)?height|margin-top|margin-bottom|padding-top|padding-bottom)\s*:\s*([^;]+);", body):
        sel1 = " ".join(sel.split())
        if prop.endswith("height") and re.search(r"\.yasb-bar|\.widget\b|-widget\b", sel1) and "popup" not in sel1 and "menu" not in sel1 and "calendar" not in sel1:
            px = re.fullmatch(r"(\d+(?:\.\d+)?)px", val.strip())
            check(bool(px) and float(px.group(1)) == HEIGHT, f"{sel1}: {prop} {val.strip()} is the pill height")
check(not re.search(r"\.yasb-bar\s*\{[^}]*(margin|padding)[^}]*\}", css), "the .yasb-bar rule adds no margin or padding of its own")

sys.exit(1 if failures else 0)
