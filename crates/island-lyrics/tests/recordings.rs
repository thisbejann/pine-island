//! Issue #19: LRCLIB holds several uploads for one song, and their timings can belong to
//! different recordings. The real Island core, the real LRCLIB client and cache, a stub
//! in place of lrclib.net, a fake clock.
//!
//! The pattern found live: YouTube Music's official video of a song runs 262 s, longer
//! than the 240 s album cut. LRCLIB's exact match for 262 s is an upload with the album's
//! timings and the video's length, so every line showed about 5 s before it was sung.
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
    lines_with(stub, &TempDir::new().0, at)
}

/// [`lines_at`], with the lyrics cache in `cache`.
fn lines_with(stub: &Stub, cache: &std::path::Path, at: &[f64]) -> Vec<String> {
    let mut rig = Rig::new(&stub.url, cache.to_path_buf());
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

/// An upload of the song with the album cut's timing.
fn album(id: u64, duration: f64) -> String {
    record_id(
        id,
        "Nautilus",
        "Yorushika",
        duration,
        Some(&lrc_at(&ALBUM, as_is)),
    )
}

/// An upload of the song with the video's timing.
fn video(id: u64, duration: f64) -> String {
    record_id(
        id,
        "Nautilus",
        "Yorushika",
        duration,
        Some(&lrc_at(&VIDEO, as_is)),
    )
}

/// What shows at 1 s and at 7.4 s: "Line one" at 1 s means the album timing won,
/// "Line one" only at 7.4 s means the video timing won.
fn winner(stub: &Stub) -> &'static str {
    winner_with(stub, &TempDir::new().0)
}

/// [`winner`], with the lyrics cache in `cache`.
fn winner_with(stub: &Stub, cache: &std::path::Path) -> &'static str {
    match lines_with(stub, cache, &[1.0, 7.4]).as_slice() {
        [a, b] if a == "Line one" && b == "Line two" => "album",
        [a, b] if a == "Nautilus — Yorushika" && b == "Line one" => "video",
        other => panic!("neither timing: {other:?}"),
    }
}

#[test]
fn without_an_exact_match_the_closest_length_is_outvoted_too() {
    let stub = stub(
        None,
        vec![album(1, 262.0), video(2, 261.0), video(3, 263.5)],
    );
    assert_eq!(winner(&stub), "video");
}

#[test]
fn a_tie_keeps_the_exact_match() {
    let stub = stub(
        Some(album(1, 262.0)),
        vec![album(1, 262.0), video(2, 262.0)],
    );
    assert_eq!(winner(&stub), "album");
}

#[test]
fn uploads_in_other_words_or_another_script_never_outvote_the_exact_match() {
    // Two romanised uploads agree with each other on another timing, but share no
    // line with the exact match: they cannot contradict it.
    let romaji = |id| {
        record_id(
            id,
            "Nautilus",
            "Yorushika",
            262.0,
            Some(&lrc_at(&VIDEO, |w| w.replace("Line", "Rōmaji"))),
        )
    };
    let stub = stub(Some(album(1, 262.0)), vec![romaji(2), romaji(3)]);
    assert_eq!(winner(&stub), "album");
}

#[test]
fn uploads_more_than_two_seconds_off_do_not_vote() {
    let stub = stub(
        Some(album(1, 262.0)),
        vec![video(2, 264.6), video(3, 259.0), video(4, 300.0)],
    );
    assert_eq!(winner(&stub), "album");
}

#[test]
fn uploads_sharing_too_few_lines_cannot_contradict() {
    let two_lines = |id| {
        record_id(
            id,
            "Nautilus",
            "Yorushika",
            262.0,
            Some(&lrc_at(&VIDEO[..2], as_is)),
        )
    };
    let stub = stub(Some(album(1, 262.0)), vec![two_lines(2), two_lines(3)]);
    assert_eq!(winner(&stub), "album");
}

#[test]
fn a_search_that_fails_keeps_the_exact_match() {
    let exact = album(1, 262.0);
    let stub = Stub::start(move |req| match req.path.as_str() {
        "/api/get" => ok(exact.clone()),
        _ => Reply::Json(503, "down".into()),
    });
    assert_eq!(winner(&stub), "album");
}

#[test]
fn a_shifted_majority_wins_even_when_the_offset_is_under_a_line() {
    // The video's intro is only 2 s longer: still a different recording, still found.
    let late = |id| {
        let times: Vec<f64> = ALBUM.iter().map(|t| t + 2.0).collect();
        record_id(
            id,
            "Nautilus",
            "Yorushika",
            262.0,
            Some(&lrc_at(&times, as_is)),
        )
    };
    let stub = stub(Some(album(1, 262.0)), vec![late(2), late(3)]);
    assert_eq!(
        lines_at(&stub, &[0.7, 2.6]),
        ["Nautilus — Yorushika", "Line one"]
    );
}

/// What the previous release left on disk for the song: the album-timed lyrics, in a
/// file with no record of how they were picked.
fn old_pick_cache() -> TempDir {
    let stub = stub(Some(album(1, 262.0)), vec![]);
    let cache = TempDir::new();
    {
        let mut rig = Rig::new(&stub.url, cache.0.clone());
        rig.start("Nautilus", "Yorushika", None, 262.021, ms(0));
        rig.settle(secs(5));
    }
    let file = std::fs::read_dir(&cache.0)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "json"))
        .unwrap();
    let mut entry: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    entry["lrc"] = lrc_at(&ALBUM, as_is).into();
    entry.as_object_mut().unwrap().remove("pick");
    std::fs::write(&file, entry.to_string()).unwrap();
    cache
}

#[test]
fn lyrics_cached_by_the_old_pick_are_looked_up_again_once() {
    let cache = old_pick_cache();
    let stub = stub(
        Some(album(1, 262.0)),
        vec![album(1, 262.0), video(2, 262.0), video(3, 262.0)],
    );

    let before = stub.count();
    assert_eq!(
        winner_with(&stub, &cache.0),
        "video",
        "looked up again and picked anew"
    );
    let lookup = stub.count() - before;
    assert!(lookup > 0);
    assert_eq!(winner_with(&stub, &cache.0), "video");
    assert_eq!(stub.count() - before, lookup, "then answered from disk");
}

#[test]
fn offline_the_old_pick_still_shows_and_is_redone_once_back_online() {
    let cache = old_pick_cache();
    let down = Stub::start(|_| Reply::Json(503, "down".into()));
    assert_eq!(
        winner_with(&down, &cache.0),
        "album",
        "old lyrics beat none"
    );
    let up = stub(
        Some(album(1, 262.0)),
        vec![album(1, 262.0), video(2, 262.0), video(3, 262.0)],
    );
    assert_eq!(
        winner_with(&up, &cache.0),
        "video",
        "picked anew once online"
    );
}

#[test]
fn uploads_that_all_disagree_keep_the_exact_match() {
    // Three timings, none backed by a second upload: nothing outvotes the exact match.
    let late = |id| {
        let times: Vec<f64> = ALBUM.iter().map(|t| t + 20.0).collect();
        record_id(
            id,
            "Nautilus",
            "Yorushika",
            262.0,
            Some(&lrc_at(&times, as_is)),
        )
    };
    let stub = stub(Some(album(1, 262.0)), vec![video(2, 262.0), late(3)]);
    assert_eq!(winner(&stub), "album");
}
