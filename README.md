# Pine Island

A Rosé Pine desktop theme for Windows 11: a top bar with a music island showing synced lyrics, and an
apps-only taskbar.

## Install

You need Windows 11, winget ([App Installer](https://aka.ms/getwinget)) and, to build the island app,
the [Rust toolchain](https://rustup.rs). From a clone of this repo:

```powershell
powershell -ExecutionPolicy Bypass -File setup.ps1
```

Setup installs what is missing, with one administrator prompt:

- [YASB](https://github.com/amnweb/yasb) 2.0.9, pinned so `winget upgrade --all` leaves it there.
  If YASB 3 is installed, Setup leaves it alone and skips the bar and the island app.
- [Windhawk](https://windhawk.net) and the JetBrainsMono Nerd Font.

Windhawk can't install its mods from a script, so Setup opens it and waits while you install
**Windows 11 Taskbar Styler** and **Taskbar Background Helper**. It then applies the
[taskbar settings](windhawk/README.md) and prints where the old ones are backed up.

It asks for your name, your city and a [weatherapi.com](https://www.weatherapi.com) key. Each can be
skipped. The bar files are linked into the clone, so keep it where it is.

`-SkipPrerequisites` installs nothing with winget, and `-SkipTaskbar` leaves the taskbar alone.

## Update

```powershell
git pull
powershell -ExecutionPolicy Bypass -File setup.ps1
```

## Uninstall

```powershell
powershell -ExecutionPolicy Bypass -File setup.ps1 -Uninstall
```

It removes the island app and puts back your earlier YASB config and Windhawk settings (the latter
needs the administrator prompt). Backups are kept: `yasb.backup-<timestamp>` next to the YASB config, and
`%LOCALAPPDATA%\pine-island\windhawk-backup-<timestamp>`. YASB, Windhawk and the font stay installed;
the commands to remove them are printed.
