# Setup pins YASB 2.0.9 and guides the Windhawk mod install

**Setup** installs the **Prerequisites** with winget. Two of them can't simply be installed at their latest version without a person stepping in.

## Decisions

- **YASB is pinned to 2.0.9** (`winget install AmN.yasb --version 2.0.9`, then `winget pin add AmN.yasb --version 2.0.9`). YASB's `main` branch has moved to a QML front end. It drops `styles.css` and can't read a 2.x `config.yaml`, so the **Bar** would break on the next `winget upgrade --all`. If YASB 3 or later is already installed, Setup stops the Bar step and says why, rather than downgrading someone's YASB.
- **Windhawk mods are installed by the user, guided by Setup.** Windhawk 1.7.3, the version on winget, has no supported way to install a catalogue mod from a script (the maintainer says so in ramensoftware/windhawk#311). Setup opens Windhawk, names **Windows 11 Taskbar Styler** and **Taskbar Background Helper**, waits, checks again, and only then applies the settings. Rejected alternatives:
  - Ship the Windhawk 2.0 beta, whose `windhawk-cli mod install` would script this. It is still a beta and isn't on winget.
  - Copy the mod DLLs and registry keys in by hand. The maintainer has never tested this.

## Consequences

- Moving the Bar to the QML YASB is a rewrite of `bar/`, not an upgrade. When that happens, the pin moves with it.
- When Windhawk 2.0 is stable on winget, the guided pause should give way to `windhawk-cli mod install` (follow-up issue).
- Setup can't run unattended from start to finish while the pause exists.
