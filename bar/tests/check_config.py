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

def rules(selector_re):
    """(selector, {property: value}) for every stylesheet rule whose selector matches."""
    stripped = re.sub(r"/\*.*?\*/", "", css, flags=re.S)
    out = []
    for sel, body in re.findall(r"([^{}]+)\{([^}]*)\}", stripped):
        for one in (s.strip() for s in sel.split(",")):
            if re.search(selector_re, one):
                out.append((" ".join(one.split()), dict((p.strip(), v.strip()) for p, v in re.findall(r"([\w-]+)\s*:\s*([^;]+);", body))))
    return out


print("name chip dot (issue #18)")
label = widgets["name"]["options"]["label"]
check("<span class='dot'>" in label, "the dot is a span with class 'dot' (YASB makes that span its own widget)")
dot = [p for s, p in rules(r"^\.power-menu-widget \.dot$")]
check(len(dot) == 1, "a '.power-menu-widget .dot' rule styles it (a '.label .dot' rule never matches)")
if dot:
    # The dot is the label's rounded background, not the glyph: the Nerd Font circle's ink is
    # wider than its advance, so Qt clipped it. The glyph itself is hidden.
    check(dot[0].get("background-color", "").lower() == "#ebbcba", "the dot is a rose #ebbcba background")
    check(dot[0].get("color", "").lower() == "transparent", "the clipped glyph is hidden (color: transparent)")
    size = {dot[0].get(k) for k in ("min-width", "max-width", "min-height", "max-height")}
    check(len(size) == 1 and re.fullmatch(r"([4-9]|10)px", size.pop() or "") is not None,
          "the dot is a fixed small square (4-10px)")
    side = int(re.match(r"\d+", dot[0].get("min-width", "0")).group())
    check(dot[0].get("border-radius") == f"{side // 2}px", "its radius is half its side, so it is a circle")
check(not rules(r"\.label \.dot"), "no dead '.label .dot' rule")

print("vertical centring (issue #18)")
pills = r"^\.(power-menu-widget|systray|grouper|status|clock-widget|volume-widget|weather-widget|notification-widget)\b"
vertical = ("margin-top", "margin-bottom", "padding-top", "padding-bottom", "line-height", "vertical-align")
bad = [(s, k) for s, p in rules(pills) for k in p if k in vertical]
check(not bad, f"no pill rule sets a vertical margin, padding or line-height ({bad})")
# Shorthand is top right bottom left: with three or four values, top (1st) must equal bottom (3rd).
shorthand = [(s, k, v) for s, p in rules(pills) for k, v in p.items()
             if k in ("padding", "margin") and len(v.split()) >= 3 and v.split()[0] != v.split()[2]]
check(not shorthand, f"padding and margin shorthands are vertically symmetric ({shorthand})")

print("weather hides itself with no data (issue #18)")
wopts = widgets["weather"]["options"]
for key in ("label", "label_alt"):
    parts = [p for p in re.split(r"(<span.*?>.*?</span>)", wopts[key]) if p]
    check(all(p.startswith("<span") for p in parts), f"{key}: every part is a span, so none escapes the icon-class rule")
base = [p for s, p in rules(r"^\.weather-widget \.(icon|label)$")]
check(base and all(p.get("max-width") == "0" for p in base), "icon and label collapse to zero width by default (no data: nothing shows)")
shown = {s.rsplit(".", 1)[1]: p for s, p in rules(r"^\.weather-widget \.icon\.\w+$")}
check(set(shown) == set(wopts["icons"]), "every weather icon key has a rule that shows it again")
check(all(p.get("max-width", "0") != "0" for p in shown.values()), "those rules lift the zero width")

print("notifications popup (issue #20)")
nopts = widgets["notifications"]["options"]
check(nopts["icons"]["new"] == "\udb84\udd6b", "unread bell is the bell-with-dot glyph (md-bell_badge)")
check(nopts["icons"]["default"] == "\udb80\udc9a", "no unread: plain bell")
check(nopts["menu"]["blur"] is False, "popup blur off (blur makes it see-through)")
check(nopts["menu"].get("app_icon_size") == 16, "app icons are 16px")
OPAQUE = re.compile(r"^#[0-9a-fA-F]{6}$")
layers = [".notification-menu", ".notification-menu .header", ".notification-menu .contents",
          ".notification-menu .contents .section", ".notification-menu .contents .section-header",
          ".notification-menu .footer"]
for sel in layers:
    bg = [p.get("background-color", "") for s, p in rules(r"^" + re.escape(sel) + r"$")]
    check(len(bg) == 1 and OPAQUE.match(bg[0]) is not None, f"{sel} has an opaque hex background (the global transparent reset would show what is behind)")
menu = dict(rules(r"^\.notification-menu$"))[".notification-menu"]
check(menu["background-color"].lower() == "#191724" and "border-radius" in menu, "popup card is base #191724 with rounded corners")
item = dict(rules(r"^\.notification-menu \.contents \.item$"))[".notification-menu .contents .item"]
check(item["background-color"].lower() == "#302d47" and "padding" in item, "each row is a #302d47 pill with padding")
body = dict(rules(r"^\.notification-menu \.contents \.item \.body$"))[".notification-menu .contents .item .body"]
check(re.fullmatch(r"\d+px", body.get("max-height", "")) and int(body["max-height"][:-2]) <= 2 * 18, "body is cut to two lines (max-height)")
for sel in (".header .clear-all", ".header .title", ".footer .label", ".contents .item .time", ".contents .section-header .name"):
    check(bool(rules(r"^\.notification-menu " + re.escape(sel) + r"$")), f"styled: .notification-menu {sel}")

print("no secret in the repo")
raw = (BAR / "config.yaml").read_text(encoding="utf-8")
check(widgets["weather"]["options"]["api_key"] == "$env:YASB_WEATHER_API_KEY", "API key is read from .env")
check(not re.search(r"(?mi)^\s*(api_key|token|password|secret)\s*:\s*(?!\"\$env:)\S", raw), "no literal credential in config.yaml")

print("no personal value in the repo")
# Exact forms: any name or city written into the config fails one of these.
check(widgets["name"]["options"]["label"] == "<span class='dot'>\uf111</span> $env:PINE_ISLAND_NAME",
      "name chip reads $env:PINE_ISLAND_NAME and holds no name")
check(widgets["weather"]["options"]["location"] == "env", "weather location is \"env\" (YASB_WEATHER_LOCATION) and holds no city")

print("style")
for color in ("#302d47", "#ebbcba", "#e0def4"):
    check(color in css.lower(), f"stylesheet uses {color}")
check("JetBrainsMono NF" in css, "JetBrainsMono Nerd Font")

sys.exit(1 if failures else 0)
