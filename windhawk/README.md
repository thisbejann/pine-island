# Windhawk settings for the Taskbar

The **Taskbar** is restyled by three Windhawk mods. Their settings live here, one file per mod in
`settings/`, and `apply.ps1` writes them into Windhawk. Mods without a file here are never touched.

| Mod | Setting |
| --- | --- |
| Windows 11 Taskbar Styler | App buttons as Rosé Pine pills (`#302d47`, radius 6, rose running indicator); the system tray frame (tray and clock) and the Start button collapsed; the taskbar's own fill transparent so the pills float. |
| Taskbar Background Helper | Solid `#191724`, fully opaque, only while a window is maximized on the monitor. This matches the **Solid strip** the Island app draws behind the **Bar**. |
| Taskbar Clock Customization | Disabled (the clock is hidden; the Bar shows the time). Its own settings are kept. |

The tray functions live on the **Bar**: Win+A (quick settings), Win+N (notifications and calendar) and
Win+D (show desktop) are Windows hotkeys and work without the tray.

## Apply

`setup.ps1` does all of this. To apply by hand:

1. In Windhawk, install **Windows 11 Taskbar Styler** and **Taskbar Background Helper** if they are not there
   yet (the script stops and says so). Taskbar Clock Customization is optional: its file only disables it, so
   the script skips it with a note when it isn't installed.
2. From an **elevated** PowerShell (Windhawk's store is under `HKLM\SOFTWARE\Windhawk`, see `RegistryKey` in
   `C:\Program Files\Windhawk\windhawk.ini`):

   ```powershell
   powershell -ExecutionPolicy Bypass -File windhawk\apply.ps1
   ```

It first exports every mod it is about to change to `%LOCALAPPDATA%\pine-island\windhawk-backup-<timestamp>\<mod>.reg`
and prints the restore command. Windhawk reloads the mods live; no restart is needed. A second run says
"already applied" and changes nothing.

## Restore the old settings

```powershell
powershell -ExecutionPolicy Bypass -File windhawk\apply.ps1 -Restore "$env:LOCALAPPDATA\pine-island\windhawk-backup-<timestamp>"
```

This deletes each backed-up mod's `Settings` key and re-imports the export, so stale entries of the new
settings are gone and the old enabled state returns. A mod that is no longer installed is skipped.

`setup.ps1 -Uninstall` restores each mod from the oldest backup that has it, which holds its settings from
before Pine Island. `apply.ps1 -Check` writes nothing and needs no elevation: exit code 0 means applying
would change nothing, 3 that it would, 4 that a required mod is missing.

## Settings file format

```json
{ "mod": "<mod-id>", "disabled": false, "settings": { "<name>": "<string>" or <integer> } }
```

`settings` keys are the names Windhawk stores (`controlStyles[3].styles[0]`, `color.red`, ...): strings become
`REG_SZ`, integers `REG_DWORD`. Leave `settings` out to change only the enabled state. A file without
`settings` and with `"disabled": true` doesn't need its mod to be installed; every other file does.

## Tests

`powershell -NoProfile -File windhawk\tests\apply.tests.ps1` runs the real script against a throw-away key under
HKCU (never Windhawk's own). It checks that apply writes exactly the files' settings, leaves other mods byte for
byte alone, is idempotent, aborts before writing when a mod with settings is missing, skips a
missing mod that would only be disabled, and restores a backup; plus regression
checks that pin the apps-only style (tray and clock collapsed, solid `#191724` only when maximized).
