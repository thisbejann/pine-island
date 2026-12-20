# The Player closes through low-level hooks that exist only while it is open

The Island window is non-activating (`WS_EX_NOACTIVATE`): the app the user was in keeps the keyboard focus, so a click on the Island never moves it. That also means the Island never hears Esc, and never hears a click somewhere else. The Player has to close on both, so while it is open (and only then) the Island app installs a `WH_KEYBOARD_LL` and a `WH_MOUSE_LL` hook on its UI thread. The keyboard hook posts Esc to the window and swallows it, so the app underneath does not also react to it; the mouse hook posts any button press outside the window's rectangle and lets the click through, so the click that closes the Player also does its job in the app it landed on. The hooks are removed as soon as the core says the Player is closing, so an Island at rest has no hook and sees no input.

The window never takes focus, so there is nothing to give back: the app that had it still has it after the Player opens and after it closes (a release-binary test checks `GetForegroundWindow` at both points).

## Considered Options

- **Take focus while the Player is open** (drop `WS_EX_NOACTIVATE`, close on `WM_KILLFOCUS`, Esc as an ordinary key). The least code, but the previous app loses its focus, then has to be given it back, and a game or video player can minimise or pause when it loses it. Rejected.
- **A global hotkey for Esc** (`RegisterHotKey`). Registered only while open, it would swallow Esc the same way, but hotkeys cannot be made "only when" something holds, and it gives no outside click. Rejected for the click half, so the keyboard half would still need a second mechanism.

## Consequences

- The core owns the Player's state. The window turns what it sees into events (`Click`, `OutsideClick`, `Escape`, `Scroll`) and carries out the commands the core returns (`Seek`, `PlayPause`, `Next`, `Previous`, plus the morph's frames as `Wake`). Hit-testing is the core's: it is a pure function of the point and the Player's layout, so a click cannot land on a control that is not there yet. While the morph runs, clicks inside the window are ignored, so a double click cannot press whatever the growing Player puts under it.
- A bare Esc is lost to other apps for the time the Player is open, by design; Ctrl/Alt/Shift/Win+Esc (Task Manager, Start) pass through. Fullscreen apps, a vanished session or a stopped player close the Player at once.
- A low-level hook runs on the UI thread and Windows drops it if the thread stalls for about 300 ms. The thread only ever does short work (a frame of the morph, a redraw), so this has not been seen.
