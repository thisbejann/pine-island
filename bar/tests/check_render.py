"""Live render check for the Bar (issue #18): grabs the real screen, so YASB must be running with
this repo's config. Not run in CI (it needs the desktop).

Checks the name-chip dot, that pills and their text are vertically centred, and (with --weather)
whether the weather shows. Run: python bar/tests/check_render.py [--weather none|shown|any]
(needs Pillow, Windows).
"""
import argparse
import ctypes
import sys

from PIL import ImageGrab

ap = argparse.ArgumentParser()
ap.add_argument("--weather", choices=("none", "shown", "any"), default="any",
                help="none: no weather glyph or temperature may show (API over quota); shown: it must")
args = ap.parse_args()

TOP, HEIGHT = 5, 33  # crates/island-core/src/lib.rs, mod bar
PILL, HOVER, ROSE, GOLD, LAVENDER = (0x30, 0x2D, 0x47), (0x3A, 0x36, 0x55), (0xEB, 0xBC, 0xBA), (0xF6, 0xC1, 0x77), (0xE0, 0xDE, 0xF4)
failures = []


def check(cond, msg):
    print(("  ok   " if cond else "  FAIL ") + msg)
    if not cond:
        failures.append(msg)


def near(p, c, tol):
    return all(abs(a - b) <= tol for a, b in zip(p, c))


ctypes.windll.user32.SetProcessDPIAware()
shot = ImageGrab.grab(bbox=(0, 0, ctypes.windll.user32.GetSystemMetrics(0), TOP + HEIGHT + 4)).convert("RGB")
W, H = shot.size
px = shot.load()

# Pills are the runs of pill colour along a row just inside their top edge.
runs, start = [], None
for x in range(W):
    inside = near(px[x, TOP + 2], PILL, 6) or near(px[x, TOP + 2], HOVER, 6)
    if inside and start is None:
        start = x
    if not inside and start is not None:
        if x - start > 20:
            runs.append((start, x - 1))
        start = None
print(f"{len(runs)} pills found")
check(len(runs) == 4, "four pills: name chip, tray, status, clock")


def ink(x0, x1, color=None, tol=40):
    """Rows (y) of pill interior pixels that differ from the pill fill (or match `color`)."""
    ys = [y for y in range(TOP + 1, TOP + HEIGHT - 1) for x in range(x0, x1)
          if (near(px[x, y], color, tol) if color else not near(px[x, y], PILL, tol) and not near(px[x, y], HOVER, tol))]
    return (min(ys), max(ys)) if ys else None


names = ["name chip", "tray", "status", "clock"]
for (a, b), name in zip(runs, names):
    col = a + 8
    rows = [y for y in range(H) if near(px[col, y], PILL, 6) or near(px[col, y], HOVER, 6)]
    top, bottom = min(rows), max(rows)
    check(top == TOP and bottom - top + 1 == HEIGHT, f"{name}: pill is {bottom - top + 1} px high, {top} px from the top")
    # The name chip is measured on its dot: the j in "jann" has a descender that skews the text.
    span = ink(a + 4, a + 22) if name == "name chip" else ink(a + 6, b - 5)
    if span:
        pad_top, pad_bottom = span[0] - top, bottom - span[1]
        check(abs(pad_top - pad_bottom) <= 2, f"{name}: text/icons centred (space above {pad_top}, below {pad_bottom})")

if runs:
    a, b = runs[0]
    dot = ink(a + 4, a + 22, ROSE, 24)
    check(dot is not None, "name chip: the dot is rose")
    check(ink(a + 2, a + 30, LAVENDER, 12) is None, "name chip: no white-lavender blob before the name")
    if dot:
        check(dot[1] - dot[0] + 1 <= 10, f"name chip: the dot is small ({dot[1] - dot[0] + 1} px high)")
        xs = [x for x in range(a + 4, a + 22) for y in range(dot[0], dot[1] + 1) if near(px[x, y], ROSE, 24)]
        w, h = max(xs) - min(xs) + 1, dot[1] - dot[0] + 1
        check(w >= h, f"name chip: the dot is round, not clipped ({w} px wide, {h} px high)")
if len(runs) >= 3 and args.weather != "any":
    gold = ink(runs[2][0] + 4, runs[2][1] - 4, GOLD, 30) is not None
    check(gold == (args.weather == "shown"), f"status: weather is {'shown' if gold else 'hidden'}")

sys.exit(1 if failures else 0)
