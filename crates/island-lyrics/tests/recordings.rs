//! Issue #19: LRCLIB holds several uploads for one song, and their timings can belong to
//! different recordings. The real Island core, the real LRCLIB client and cache, a stub
//! in place of lrclib.net, a fake clock.
//!
//! The pattern found live: YouTube Music's official video of a song runs 262 s, longer
//! than the 240 s album cut. LRCLIB's exact match for 262 s is an upload with the album's
//! timings and the video's length, so every line showed 5 to 17 s before it was sung.
//! The other 262 s uploads carry the video's timings.

mod common;
use common::*;
use std::time::Duration;

/// Song time of each line in the album cut, and in the video with its longer intro.
const ALBUM: [f64; 8] = [0.55, 6.41, 12.60, 15.73, 18.48, 24.45, 30.33, 38.32];
const VIDEO: [f64; 8] = [7.31, 11.14, 17.42, 20.41, 23.36, 29.06, 34.95, 43.41];
const WORDS: [&str; 8] = [
    "Line one",
    "Line two",
    "Line three",
    "Line four",
    "Line five",
    "Line six",
    "Line seven",
    "Line eight",
];

/// LRC with `WORDS` at `times`, each line's text passed through `spell`.
fn lrc_at(times: &[f64], spell: impl Fn(&str) -> String) -> String {
    times
        .iter()
        .zip(WORDS)
        .map(|(t, w)| format!("[{:02}:{:05.2}]{}\n", (*t as u64) / 60, t % 60.0, spell(w)))
        .collect()
}

fn as_is(w: &str) -> String {
    w.to_string()
}

/// A stub where `/api/get` answers `exact` (404 when `None`) and `/api/search` answers
/// `search`.
fn stub(exact: Option<String>, search: Vec<String>) -> Stub {
    let search = format!("[{}]", search.join(","));
    Stub::start(move |req| match req.path.as_str() {
        "/api/get" => exact.clone().map_or_else(not_found, ok),
        "/api/search" => ok(search.clone()),
        _ => not_found(),
    })
}

/// Plays the 262 s song from 0 and returns the line shown at each of `at` (song seconds).
fn lines_at(stub: &Stub, at: &[f64]) -> Vec<String> {
    let cache = TempDir::new();
    let mut rig = Rig::new(&stub.url, cache.0.clone());
    rig.start("Nautilus", "Yorushika", None, 262.021, ms(0));
    rig.settle(secs(5));
    let mut now = 0.0;
    at.iter()
        .map(|t| {
            rig.clock.advance(Duration::from_secs_f64(t - now));
            now = *t;
            rig.tick();
            rig.text().to_string()
        })
        .collect()
}

#[test]
fn an_exact_match_with_another_recordings_timing_loses_to_the_uploads_that_agree() {
    let album_timed = |id| {
        record_id(
            id,
            "Nautilus",
            "Yorushika",
            262.056,
            Some(&lrc_at(&ALBUM, as_is)),
        )
    };
    let stub = stub(
        Some(album_timed(21229721)),
        vec![
            album_timed(21229721),
            record_id(
                12320748,
                "ノーチラス - Nautilus",
                "Yorushika",
                262.0,
                Some(&lrc_at(&VIDEO, as_is)),
            ),
            // Another upload of the video's timing, spelled with other spacing and marks.
            record_id(
                37650422,
                "ノーチラス - Nautilus",
                "Yorushika",
                262.0,
                Some(&lrc_at(&VIDEO, |w| {
                    format!("{}!", w.replace(' ', "  ").to_uppercase())
                })),
            ),
        ],
    );
    let shown = lines_at(&stub, &[1.0, 6.9, 7.4, 11.0, 11.2, 43.0, 43.5]);
    assert_eq!(
        shown,
        [
            "Nautilus — Yorushika",
            "Nautilus — Yorushika",
            "Line one",
            "Line one",
            "Line two",
            "Line seven",
            "Line eight",
        ]
    );
}
