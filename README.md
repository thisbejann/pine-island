# Pine Island

A Rosé Pine desktop theme for Windows 11: a top bar with a music island showing synced lyrics, and an
apps-only taskbar.

## Install

You need Windows 11 and winget ([App Installer](https://aka.ms/getwinget)). In PowerShell:

```powershell
irm https://github.com/thisbejann/pine-island/releases/latest/download/setup.ps1 | iex
```

It downloads the latest [Release](https://github.com/thisbejann/pine-island/releases) to a temporary
folder, runs Setup from it, and deletes the folder. Setup installs what is missing:

- [YASB](https://github.com/amnweb/yasb) 2.0.9, pinned so `winget upgrade --all` leaves it there.
  If YASB 3 is installed, Setup leaves it alone and skips the bar and the island app.
- [Windhawk](https://windhawk.net) and the JetBrainsMono Nerd Font.

Windhawk can't install its mods from a script, so Setup opens it and waits while you install
**Windows 11 Taskbar Styler** and **Taskbar Background Helper**. It then applies the
[taskbar settings](windhawk/README.md) and prints where the old ones are backed up.

It asks for your name, your city and a [weatherapi.com](https://www.weatherapi.com) key. Each can be
skipped.

**The administrator prompt.** You see one at most, for installing those programs with winget and for
writing the taskbar settings, which Windhawk keeps where only an administrator can write. The bar, the
island app and your answers are set up without administrator rights.

**Unsigned.** `island.exe` is not code-signed. The one-liner's files carry no "downloaded from the
internet" mark, so SmartScreen should not ask. Smart App Control, if it is on, may block `island.exe`,
and has no way to allow a single app.

### Options

Arguments need this longer form:

```powershell
& ([scriptblock]::Create((irm https://github.com/thisbejann/pine-island/releases/latest/download/setup.ps1))) -SkipTaskbar
```

`-SkipPrerequisites` installs nothing with winget, and `-SkipTaskbar` leaves the taskbar alone.

### A specific version

Each Release has its own `setup.ps1`, which installs that version:

```powershell
irm https://github.com/thisbejann/pine-island/releases/download/v0.1.0/setup.ps1 | iex
```

Or download the zip from the Releases page, extract all of it, and run this in that folder:

```powershell
powershell -ExecutionPolicy Bypass -File setup.ps1
```

## Update

Run the install line again. Bar files you edited are backed up before they are replaced.

## Uninstall

```powershell
& ([scriptblock]::Create((irm https://github.com/thisbejann/pine-island/releases/latest/download/setup.ps1))) -Uninstall
```

It removes the island app and puts back your earlier YASB config and Windhawk settings (the latter
needs the administrator prompt). Backups are kept: `yasb.backup-<timestamp>` next to the YASB config, and
`%LOCALAPPDATA%\pine-island\windhawk-backup-<timestamp>`. YASB, Windhawk and the font stay installed;
the commands to remove them are printed.

## From a clone

This also needs the [Rust toolchain](https://rustup.rs), to build the island app:

```powershell
powershell -ExecutionPolicy Bypass -File setup.ps1
```

The bar files are linked into the clone, so keep it where it is. To update, `git pull` and run it again.
To uninstall, add `-Uninstall`.

### Making a Release

Set `version` in `crates/island/Cargo.toml`, merge, then push the matching tag:

```powershell
git tag v0.1.0
git push origin v0.1.0
```

The Release workflow refuses a tag that doesn't match, runs every check, tests the zip, and publishes.
