# The Island draws in software to a layered window

The Island app draws with Direct2D's software rasterizer into a 32-bit DIB and hands it to DWM with `UpdateLayeredWindow`. No Direct3D device is created. Both candidate paths drew the same Island (one shared Direct2D + DirectWrite scene) and cost the same CPU, about 0.02%, but a GPU device makes the graphics driver map memory into the process: the GPU path's private commit was 5× the software path's, and its working set was 17 MB higher. After start-up the Island app trims its working set once, which leaves it at 8.1 MB working set while it redraws every 250 ms, under the 15 MB / 0.5% budget.

## Measurements

Spike commit `bb9b844` (both paths, `island --render gpu|soft [--redraw-ms N]`), measured on the user's PC (2560×1440 at 96 DPI, 12 logical CPUs, YASB Bar running) with `tools/measure-island.ps1`: 10 s warm-up, then 60 s sampled every second. CPU is the share of all logical CPUs, from process cycle counts divided by the rated clock, so it is approximate; tick-based `TotalProcessorTime` read 0.000–0.006% for every row, because it misses sub-millisecond draws.

| Path | Load | Working set | Private working set | Private commit | CPU |
| --- | --- | --- | --- | --- | --- |
| GPU (D3D11 + DirectComposition) | static | 39.4 MB | 16.1 MB | 37.5 MB | ~0% |
| GPU | redraw every 250 ms | 40.1 MB | 16.1 MB | 39.4 MB | 0.021% |
| Software layered window | static | 22.0 MB | 4.0 MB | 6.9 MB | ~0% |
| Software layered window | redraw every 250 ms | 22.5 MB | 4.6 MB | 7.6 MB | 0.022% |
| **Kept: software + one trim after start-up** | static | 1.6 MB | 0.6 MB | 6.9 MB | 0.0001% |
| **Kept: software + one trim after start-up** | redraw every 250 ms | 8.1 MB | 2.7 MB | 7.4 MB | 0.023% |

A 250 ms redraw is a worst case for synced lyrics, whose lines change every few seconds.

Without the trim, 18 MB of the software path's 22 MB working set are shared pages (`d2d1.dll`, `dwrite.dll`, the font file, the DirectWrite font cache) that only start-up touches. Windows drops them only under memory pressure, so the Island app drops them itself, once, after its first draw. The same trim on the GPU path left 7.8 MB after 40 s of redraws, still rising, and its 37 MB of driver commit stays.

## Considered Options

- **GPU: Direct2D on a D3D11 composition swap chain, shown by DirectComposition.** The path Windows recommends for animated UI, and the natural fit for the Player's morph. Rejected: same CPU as software at this size, but 37 MB of private commit and a 39 MB working set from the driver, over the 15 MB budget before any lyrics or media code.
- **GDI only.** Fewer DLLs than Direct2D, but GDI neither antialiases the rounded pill nor writes the alpha a per-pixel-alpha layered window needs, so the text and corners would look worse than the prototype.

## Consequences

- The ~280 ms Island-to-Player morph is drawn frame by frame in software, only while it runs: a frame every ~16 ms from the core's own `Wake` until ADR 0005 put one on every display refresh (the figures below predate that). Measured when the Player landed (ticket #7, same PC, `tools/measure-island.ps1` and `tools/measure-morph.ps1`): with the Player closed and synced lyrics changing every 3 s, 0.004% CPU (0.009% by cycle count) and a working set under 1 MB (trimmed after every redraw; private commit 7.6 MB). One open or close costs about 28 ms of CPU, 55 ms for a pair, which is ~0.01% of a second on 12 CPUs and zero between morphs. The DIB grows to the Player's size only while the Player is open or moving and is swapped back afterwards; private commit with the Player cycling is 13 MB, flat over 70 open/close pairs. The software path stays, so no revisit is needed.
- Rendering stays one module behind the window: `scene.rs` draws onto any Direct2D render target, so a later GPU path would only replace `layered.rs`.
