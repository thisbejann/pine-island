# The Island is a Rust companion app, not a YASB widget

YASB 2.0.9 ships as a frozen build with no QML, and its `custom` widget starts a new process on every poll, so it can't drive a lyric line every ~250 ms or a Player that grows out of the Island. The Island is therefore drawn by the Island app, a separate native Rust process (plain Win32 + Direct2D, no UI framework; ADR 0002 settles the rendering path) that draws itself in the empty centre of the Bar. We chose it for the lowest RAM and CPU that still leaves YASB stock.

## Considered Options

- **A widget inside a YASB source checkout**: the fewest extra MB (no second process), but it means carrying a YASB fork through every upgrade, and YASB popups limit the morph.
- **A C# (WPF/WinUI) companion**: much easier UI and animation work, but about 50–90 MB against Rust's ~8–20 MB.
- **A custom widget polling a helper**: a process spawn every tick, and no Player.

## Consequences

- The Island app also draws the Bar's Solid strip, because YASB has no maximized style state (only `hide_on_maximized`, which hides the bar).
- Budget: under 15 MB working set and under 0.5% average CPU while synced lyrics play, measured on the user's PC.
