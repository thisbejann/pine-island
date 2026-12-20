# The core asks the window how many lines a lyric line takes

A lyric line too long for the Player's 428 DIPs wraps onto a second line (an ellipsis only ends a line that needs a third), the row grows to fit, and a click lands on the wrapped row it was aimed at. The rows' heights decide where the current line sits and which row a click seeks to, and that is the core's job (ADR 0001: the core owns the view model and the hit-testing, the tests drive it). But how many lines a text takes depends on the font, which only DirectWrite knows.

The core takes a `Measure` (`player::Measure`, set with `Island::with_measure`): given a text and a style (current, other, plain) it says how many lines the text takes at the Player's width. The core then puts that count on each row (`LyricRow::lines`, `PlayerLyrics::Plain::lines`, clamped to two) and lays the rows out from it (`player::synced_layout`, `player::plain_fit`). The Island app's `Wrapper` is the real `Measure`: it lays the text out with DirectWrite at the Player's width, and the scene draws the two lines it found (the second without wrapping, so the renderer's own ellipsis ends it). The core's default is one line for everything, which is the layout from before; tests use a font with a fixed number of characters per line.

The synced list stays a window of 5 × 30 DIPs: the middle row is centred in it and the others stack outwards, so a current line of two lines pushes the others apart and a neighbour that no longer fits whole is left out (and takes no clicks) instead of being cut in half. Plain lyrics show as many whole lines as fit, and scroll until the last line is on screen.

Nothing is measured while the Player is closed, so the closed Island's memory and CPU are unchanged. The measurements are cached per text and style.

## Considered Options

- **Estimate the width in the core (characters × a constant).** No new seam, but the font is proportional in places and a wrong guess draws a click area that is not where the text is, or a missing second line.
- **Measure only in the renderer and tell the core back.** The view the core hands out would be wrong until the first draw, and the integration tests (which have no renderer) could not pin the rows.
- **Grow the Player's window with the text.** Resizes the window mid-song and fights the morph of ADR 0005.
