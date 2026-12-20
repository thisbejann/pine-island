"""Regression checks for the Bar config: pins the acceptance behaviour of issue #3.

Run: python bar/tests/check_config.py   (needs PyYAML)
"""
import re
import sys
from pathlib import Path

import yaml

BAR = Path(__file__).resolve().parents[1]
cfg = yaml.safe_load((BAR / "config.yaml").read_text(encoding="utf-8"))
css = (BAR / "styles.css").read_text(encoding="utf-8")
bar = cfg["bars"]["primary-bar"]
widgets = cfg["widgets"]
failures = []


def check(cond, msg):
    print(("  ok   " if cond else "  FAIL ") + msg)
    if not cond:
        failures.append(msg)


def flatten(names):
    """Bar widget names plus every widget nested in a grouper."""
    out = []
    for n in names:
        out.append(n)
        w = widgets.get(n, {})
        if w.get("type", "").endswith("GrouperWidget"):
            out += flatten(w["options"]["widgets"])
    return out


slots = bar["widgets"]
shown = flatten(slots["left"] + slots["center"] + slots["right"])
types = [widgets[n]["type"] for n in shown]

print("structure")
check(set(slots) == {"left", "center", "right"}, "bar has left, center and right slots")
check(slots["center"] == [], "centre slot is empty (reserved for the Island)")
check(all(n in widgets for n in shown), "every widget the bar names is defined")
check(set(widgets) == set(shown), "no defined widget is left unused")

print("widgets present")
for label, t in {
    "name chip / power menu": "yasb.power_menu.PowerMenuWidget",
    "tray": "yasb.systray.SystrayWidget",
    "volume": "yasb.volume.VolumeWidget",
    "weather": "yasb.weather.WeatherWidget",
    "notifications": "yasb.notifications.NotificationsWidget",
    "clock": "yasb.clock.ClockWidget",
}.items():
    check(t in types, label)
check(slots["left"] == ["name"], "left holds only the name chip")

print("widgets absent")
banned = ("komorebi", "cpu", "memory", "traffic")
check(not any(b in t.lower() for t in types for b in banned), "no komorebi, CPU, memory or traffic widgets in the bar")
check(not any(b in n.lower() for n in widgets for b in banned), "none defined either")
check("komorebi" not in cfg, "no komorebi section")

print("behaviour")
opts = bar["window_flags"]
check(opts["windows_app_bar"] is True, "windows_app_bar on")
check(opts["hide_on_fullscreen"] is True, "hide_on_fullscreen on")
tray = widgets["tray"]["options"]
check(tray["show_in_popup"] is True and tray["show_unpinned"] is False, "tray collapsed into a popup grid")
check("\uf141" in tray["label_collapsed"], "tray button is the ellipsis")
vol = widgets["volume"]["options"]
check(vol["scroll_step"] == 2, "volume scrolls by 2")
check(vol["callbacks"]["on_left"] == "toggle_mute", "volume click mutes")
check(vol["callbacks"]["on_right"] == "toggle_volume_menu" and vol["audio_menu"]["show_apps"] is True, "volume right-click opens the per-app mixer")
check("{level}" in vol["label"], "volume shows the number")
check("{temp}" in widgets["weather"]["options"]["label"], "weather shows the temperature")
check(widgets["weather"]["options"]["tooltip"] is True, "weather has a hover tooltip")
clock = widgets["clock"]["options"]
check("%I:%M" in clock["label"] and "%p" not in clock["label"] and "%H" not in clock["label"], "clock is 12-hour hh:mm")
check("%a %d %b" in clock["label"], "date reads like 'Sun 20 Dec'")
check(clock["callbacks"]["on_left"] == "toggle_calendar", "clock click opens the calendar")
check(widgets["name"]["options"]["callbacks"]["on_left"] == "toggle_power_menu", "name chip opens the power menu")

print("no secret in the repo")
raw = (BAR / "config.yaml").read_text(encoding="utf-8")
check(widgets["weather"]["options"]["api_key"] == "$env:YASB_WEATHER_API_KEY", "API key is read from .env")
check(not re.search(r"(?mi)^\s*(api_key|token|password|secret)\s*:\s*(?!\"\$env:)\S", raw), "no literal credential in config.yaml")

print("style")
for color in ("#302d47", "#ebbcba", "#e0def4"):
    check(color in css.lower(), f"stylesheet uses {color}")
check("JetBrainsMono NF" in css, "JetBrainsMono Nerd Font")

sys.exit(1 if failures else 0)
