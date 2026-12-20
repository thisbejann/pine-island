# Lyrics come from LRCLIB through an adapter, over Windows' own TLS

The Island core is pure: it never touches the network or the disk. When a track has a title and a length it emits `Command::Lookup`; the `island-lyrics` crate answers on a worker thread, and the answer comes back as `Event::Lyrics` keyed by the track, so a late answer for a track that is no longer current is dropped. The core also owns time: it reads a `Clock`, extrapolates the song position from the last timeline report × playback rate, and asks the window for one wake-up at the next line boundary (`Command::Wake`), and for none (`Command::Sleep`) while paused, hidden or without lyrics.

## Decisions

- **Source:** LRCLIB. Exact match (`/api/get`: title, artist, album, rounded duration) first; then `/api/search`, taking the closest duration within ±2 s. Browser noise ("(Official Video)", "- Topic", ...) is stripped first, and an "Artist - Title" video title is also tried split.
- **Cache:** one JSON file per track in `%LOCALAPPDATA%\pine-island\lyrics`. Found lyrics live forever, "no synced lyrics" answers for 24 h, failures are never stored. A corrupt, foreign or unwritable cache is a cache miss, never an error.
- **HTTP client:** `ureq` 3 with `native-tls`, i.e. Windows' schannel and the system certificate store. The release binary is 0.8 MB, no async runtime and no bundled crypto library are loaded, and each lookup is a short-lived thread, so nothing idles in memory. ureq's default is its own bundled root list, which fails here ("unable to find any user-specified roots"), so the client is told to use the platform's roots.
- **Plain lyrics:** when no recording within ±2 s has synced lyrics, the closest one's plain words are returned instead (`LyricsOutcome::Plain`). The Island never shows them (they have no timing); the Player shows them as static scrollable text. The cache keeps them with the 24 h expiry of a "not found", since synced lyrics may appear later.
- **Failure:** offline, 4xx/5xx, timeout (8 s for the whole request, so a slow drip cannot hold a thread), invalid JSON or an oversized body all end the lookup as "failed": the Island shows title — artist and asks again on the next track.

## Consequences

- The Island only looks up tracks whose length the player reports; a player without a timeline shows title — artist.
- Players that report their position rarely (Chrome sends it once per play/seek) are fine: the position is extrapolated. A player that drifts from its own report would drift here too until its next report.
- Measured while synced lyrics played in Chrome (cold cache, so including the TLS fetch): Chrome playing a track with synced lyrics, `tools/measure-island.ps1`, 60 s after a 10 s warm-up, cold cache so the TLS fetch is inside the warm-up: 4.5 MB average working set (11.7 MB peak, during the fetch), 0.009% CPU (0.011% by cycle count). Budget: 15 MB / 0.5%.
