//! Ticket #6 acceptance, end to end: the real Island core, the real LRCLIB client and
//! disk cache, a local stub in place of lrclib.net, a fake clock in place of time.

mod common;
use common::*;
use island_core::*;
use std::sync::atomic::Ordering;

const SONG: &str = "Never Gonna Give You Up";

/// A stub holding one song: `/api/get` answers `exact` (404 when `None`),
/// `/api/search` answers `search`.
fn stub_with(exact: Option<String>, search: String) -> Stub {
    Stub::start(move |req| match req.path.as_str() {
        "/api/get" => exact.clone().map_or_else(not_found, ok),
        "/api/search" => ok(search.clone()),
        _ => not_found(),
    })
}

fn count(stub: &Stub, path: &str) -> usize {
    stub.paths().iter().filter(|p| *p == path).count()
}

/// Lets `by` of song time pass and returns the line the Island shows then.
fn after(rig: &mut Rig, by: std::time::Duration) -> String {
    rig.clock.advance(by);
    rig.tick();
    rig.text().to_string()
}

fn lrc(first: &str) -> String {
    format!("[00:10.00]{first}\n[00:20.00]{first} 2\n")
}

#[test]
fn the_exact_match_wins_when_no_upload_outvotes_it_and_the_lyric_line_follows_the_song() {
    let stub = stub_with(
        Some(record(SONG, "Rick Astley", 213.0, Some(LRC))),
        // The search answers an upload that shares no timing with it: one vote each,
        // and a tie goes to the exact match.
        format!(
            "[{}]",
            record("Other", "Other", 213.0, Some("[00:01.00]wrong"))
        ),
    );
    let cache = TempDir::new();
    let mut rig = Rig::new(&stub.url, cache.0.clone());
    rig.start(
        "Never Gonna Give You Up (Official Video) [4K]",
        "Rick Astley - Topic",
        Some("Whenever You Need Somebody"),
        213.4,
        ms(0),
    );
    assert!(rig.pump().iter().any(|c| matches!(c, Command::Lookup(_))));
    assert_eq!(
        rig.text(),
        "Never Gonna Give You Up (Official Video) [4K] — Rick Astley - Topic"
    );
    rig.settle(secs(5));

    // The exact request (cleaned names, album, rounded duration, and who we are), then
    // one search for the other uploads of that length.
    let requests = stub.requests();
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert_eq!(requests[1].path, "/api/search");
    assert_eq!(requests[0].path, "/api/get");
    assert_eq!(requests[0].query["track_name"], SONG);
    assert_eq!(requests[0].query["artist_name"], "Rick Astley");
    assert_eq!(
        requests[0].query["album_name"],
        "Whenever You Need Somebody"
    );
    assert_eq!(requests[0].query["duration"], "213");
    assert_eq!(requests[0].user_agent, "pine-island/test");

    assert!(!rig.lyric(), "before the first line the title still shows");
    assert_eq!(after(&mut rig, secs(10)), "First line");
    assert!(rig.lyric());
    assert_eq!(after(&mut rig, secs(10)), "Second line");
    assert_eq!(after(&mut rig, secs(10)), "Third line");
}

#[test]
fn search_takes_the_closest_duration_within_two_seconds() {
    let hits = [
        record("Song", "Artist", 190.0, Some(&lrc("too far"))),
        record("Song", "Artist", 201.9, Some(&lrc("edge"))),
        record("Song", "Artist", 200.0, None),
        record("Song", "Artist", 200.4, Some(&lrc("closest"))),
        record("Song", "Artist", 203.0, Some(&lrc("just out"))),
    ];
    let stub = stub_with(None, format!("[{}]", hits.join(",")));
    let cache = TempDir::new();
    let mut rig = Rig::new(&stub.url, cache.0.clone());
    rig.start("Song", "Artist", None, 200.0, ms(0));
    rig.settle(secs(5));
    assert_eq!(
        count(&stub, "/api/get"),
        1,
        "the exact match was tried first"
    );
    assert!(count(&stub, "/api/search") >= 1);
    assert_eq!(after(&mut rig, secs(10)), "closest");
}

#[test]
fn nothing_within_two_seconds_means_title_and_artist() {
    let hits = [
        record("Song", "Artist", 197.9, Some(&lrc("short"))),
        record("Song", "Artist", 202.1, Some(&lrc("long"))),
    ];
    let stub = stub_with(None, format!("[{}]", hits.join(",")));
    let cache = TempDir::new();
    let mut rig = Rig::new(&stub.url, cache.0.clone());
    rig.start("Song", "Artist", None, 200.0, ms(0));
    rig.settle(secs(5));
    assert_eq!(after(&mut rig, secs(30)), "Song — Artist");
    assert!(!rig.lyric());
}

#[test]
fn a_video_title_with_the_artist_in_it_is_found_through_the_split() {
    // YouTube: the channel is not the artist, the title is "Artist - Song".
    let stub = Stub::start(|req| {
        let right = req.query.get("track_name").map(String::as_str) == Some(SONG)
            && req.query.get("artist_name").map(String::as_str) == Some("Rick Astley");
        match (req.path.as_str(), right) {
            ("/api/get", true) => ok(record(SONG, "Rick Astley", 213.0, Some(LRC))),
            _ => not_found(),
        }
    });
    let cache = TempDir::new();
    let mut rig = Rig::new(&stub.url, cache.0.clone());
    rig.start(
        "Rick Astley - Never Gonna Give You Up (Official Music Video)",
        "RickAstleyVEVO",
        None,
        213.0,
        ms(0),
    );
    rig.settle(secs(5));
    assert_eq!(after(&mut rig, secs(10)), "First line");
}

#[test]
fn a_cache_hit_skips_the_fetch_even_after_a_restart() {
    let stub = stub_with(
        Some(record("Song", "Artist", 200.0, Some(LRC))),
        "[]".into(),
    );
    let cache = TempDir::new();
    {
        let mut rig = Rig::new(&stub.url, cache.0.clone());
        rig.start("Song", "Artist", None, 200.0, ms(0));
        rig.settle(secs(5));
    }
    let fetched = stub.count();
    // A new app run, a year later: hits are kept indefinitely.
    let mut rig = Rig::new(&stub.url, cache.0.clone());
    rig.wall.fetch_add(365 * 24 * 3600, Ordering::SeqCst);
    rig.start("Song", "Artist", None, 200.0, ms(0));
    rig.settle(secs(5));
    assert_eq!(stub.count(), fetched, "answered from disk");
    assert_eq!(after(&mut rig, secs(10)), "First line");
}

#[test]
fn a_miss_is_remembered_for_24_hours_and_then_asked_again() {
    let stub = Stub::start(|_| not_found());
    let cache = TempDir::new();
    let mut rig = Rig::new(&stub.url, cache.0.clone());
    rig.start("Song", "Artist", None, 200.0, ms(0));
    rig.settle(secs(5));
    let first = stub.count();
    assert!(first >= 2, "exact and search were both asked");

    let again = |rig: &mut Rig| {
        rig.end_session();
        rig.pump();
        rig.start("Song", "Artist", None, 200.0, ms(0));
        rig.settle(secs(5));
    };
    rig.wall.fetch_add(24 * 3600 - 1, Ordering::SeqCst);
    again(&mut rig);
    assert_eq!(stub.count(), first, "still a remembered miss");
    rig.wall.fetch_add(1, Ordering::SeqCst);
    again(&mut rig);
    assert!(stub.count() > first, "a day later it is asked again");
}

#[test]
fn a_failed_lookup_shows_title_and_artist_and_is_not_remembered() {
    let up = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = up.clone();
    let stub = Stub::start(move |_| {
        if flag.load(Ordering::SeqCst) {
            ok(record("Song", "Artist", 200.0, Some(LRC)))
        } else {
            Reply::Json(503, "down".into())
        }
    });
    let cache = TempDir::new();
    let mut rig = Rig::new(&stub.url, cache.0.clone());
    rig.start("Song", "Artist", None, 200.0, ms(0));
    rig.settle(secs(5));
    assert_eq!(after(&mut rig, secs(15)), "Song — Artist");
    assert_eq!(stub.count(), 1, "a failure stops the lookup at once");

    // LRCLIB comes back; the next play of the track asks again.
    up.store(true, Ordering::SeqCst);
    rig.end_session();
    rig.pump();
    rig.start("Song", "Artist", None, 200.0, ms(0));
    rig.settle(secs(5));
    assert_eq!(after(&mut rig, secs(10)), "First line");
}

#[test]
fn without_a_track_length_there_is_no_lookup() {
    let stub = stub_with(
        Some(record("Song", "Artist", 200.0, Some(LRC))),
        "[]".into(),
    );
    let cache = TempDir::new();
    let mut rig = Rig::new(&stub.url, cache.0.clone());
    rig.start("Song", "Artist", None, 200.0, ms(0));
    rig.timeline(ms(0), None, 1.0);
    rig.settle(secs(1));
    assert_eq!(rig.text(), "Song — Artist");
    assert_eq!(stub.count(), 0);
}
