# Pine Island

A personal Rosé Pine desktop theme for Windows 11: a top bar with a music island, and an apps-only taskbar at the bottom.

## Language

### Surfaces

**Bar**:
The top bar, made of floating pills over the wallpaper, with the **Island** in its centre.
_Avoid_: top bar, status bar, YASB (YASB is the tool, not the surface)

**Taskbar**:
The bottom Windows taskbar, restyled to show app buttons only, with no tray and no clock.
_Avoid_: dock, bottom bar

**Solid strip**:
The opaque base-coloured band behind the **Bar** and the **Taskbar** while a window is maximized, so no wallpaper shows through the gaps.
_Avoid_: background, backdrop

**Island app**:
The theme's own background program that draws the **Island**, the **Player** and the **Bar**'s **Solid strip**.
_Avoid_: companion, daemon, helper

### Music

**Island**:
The centre pill of the **Bar** that shows the cover and the current **Lyric line** of the **Current session**, or title — artist when there is no synced line.
_Avoid_: media widget, now playing

**Player**:
The **Island** in its expanded form, with cover, seek bar, controls and lyrics. The Island grows into the Player and shrinks back.
_Avoid_: popover, popup, panel

**Current session**:
The media session that Windows marks as current, whatever app owns it.
_Avoid_: active player, source

**Plain lyrics**:
Lyrics with no timing, shown by the **Player** as static scrollable text when no synced lyrics exist. The **Island** never shows them.
_Avoid_: unsynced lyrics, text lyrics

**Lyric line**:
The one line of synced lyrics that matches the playback position of the **Current session**.
_Avoid_: lyric, caption

### Distribution

**Setup**:
The one entry point that installs the whole theme on a PC: the **Prerequisites**, the **Bar**, the **Island app** and the **Taskbar** styling. Run again, it updates an installed theme.
_Avoid_: installer, bootstrap, install script

**Release**:
A numbered, downloadable bundle of the theme with a ready-built **Island app**, published for people who have no copy of the source.
_Avoid_: build, package, drop

**Prerequisites**:
The third-party tools the theme runs on: YASB, Windhawk with its two taskbar mods, and the JetBrainsMono Nerd Font.
_Avoid_: dependencies, requirements
