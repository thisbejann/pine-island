# The Island wakes on a high-resolution timer aimed at the display's refresh

The core asks for each frame of the Player's morph with `Wake`. The Island app used to turn every `Wake` into `SetTimer`, and `WM_TIMER` only fires on the system's 15.6 ms clock tick and only once the queue is otherwise empty. A 16 ms wait therefore took one to three ticks, and the ~280 ms morph drew about 12 frames, 1 to 32 ms apart: it looked like 15 fps on a 180 Hz display. Drawing was never the limit (about 1 ms a frame).

The Island app now waits on its messages and on a high-resolution waitable timer together (`MsgWaitForMultipleObjectsEx`), the timer first. While the morph runs, each `Wake` is aimed at just after the display's next vblank, read from `DwmGetCompositionTimingInfo`, so every refresh gets exactly one frame and DWM composes it at the next one. Other wake-ups (the next Lyric line, the Player's next second) use the same timer at the time the core asked for. When DWM cannot give the refresh timing, a frame waits the core's own 16 ms on the same timer. The software rendering of ADR 0002 is unchanged.

## Measurements

Same PC as ADR 0002 (2560×1440 at 180 Hz, 12 logical CPUs), release build with a scripted session, `--frame-log` and real clicks and Esc, 6 opens and 6 closes each:

| | Frames per morph | Gap between frames (median / p95 / max) | CPU per open or close | Player closed, lyrics every 3 s |
| --- | --- | --- | --- | --- |
| `WM_TIMER` | 11–14 | 26.2 / 32.0 / 32.8 ms | 26 ms | 0.63 MB working set, 0.009% CPU |
| Timer on the refresh | 50–51 | 5.5 / 6.0 / 17.5 ms | 89 ms | 0.62 MB working set, 0.009% CPU |

## Considered Options

- **`timeBeginPeriod(1)` around the morph and keep `SetTimer`.** Finer ticks, but `WM_TIMER` stays the lowest-priority message and its 10 ms floor caps it at 100 fps, still unrelated to the refresh, so frames would beat against the display.
- **`DwmFlush` or a compositor-clock wait on a pacing thread.** Also refresh-aligned, but a second thread, and `DwmFlush` blocks for as long as nothing else is being composed.
- **Cap the morph at 60 fps.** A third of the CPU per morph, but each frame would sit on screen for three refreshes of the user's 180 Hz display. The morph's cost is spent only while it runs.

## Consequences

- A morph costs about 3.4× the CPU it did (one frame per refresh rather than per 26 ms), still under 0.1 s and nothing between morphs. CPU and memory with the Player closed are unchanged.
- A release-binary test opens and closes the Player with `--frame-log` and fails at the old pacing (it requires at least 15 frames a morph and a median gap of 20 ms or less).
