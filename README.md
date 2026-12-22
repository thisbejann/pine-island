# Pine Island

A Rosé Pine desktop theme for Windows 11: a top bar with a music island showing synced lyrics, and an
apps-only taskbar.

## Before you start

`setup.ps1` installs the bar and the island app. It does not yet install these:

- [YASB](https://github.com/amnweb/yasb) 2.0.9 (`winget install AmN.yasb --version 2.0.9`, then
  `winget pin add AmN.yasb --version 2.0.9` so an upgrade doesn't replace it)
- [Windhawk](https://windhawk.net), with the mods **Windows 11 Taskbar Styler** and **Taskbar Background Helper**
- JetBrainsMono Nerd Font (`winget install DEVCOM.JetBrainsMonoNerdFont`)
- The [Rust toolchain](https://rustup.rs), to build the island app

## Install

From a clone of this repo:

```powershell
powershell -ExecutionPolicy Bypass -File setup.ps1
```

It asks for your name, your city and a [weatherapi.com](https://www.weatherapi.com) key. Each can be
skipped. The bar files are linked into the clone, so keep it where it is.

For the taskbar, run this once from an **elevated** PowerShell ([details](windhawk/README.md)):

```powershell
powershell -ExecutionPolicy Bypass -File windhawk\apply.ps1
```

## Update

```powershell
git pull
powershell -ExecutionPolicy Bypass -File setup.ps1
```

## Uninstall

```powershell
powershell -ExecutionPolicy Bypass -File setup.ps1 -Uninstall
```

It removes the island app, puts your earlier YASB config back (backups are kept as
`yasb.backup-<timestamp>` next to it), and prints how to restore the taskbar settings and remove the
tools above.
