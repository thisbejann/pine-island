//! Adversarial: a hostile network, a hostile disk, and tracks that change mid-lookup.
//! Whatever happens the Island keeps showing title — artist (or the right lyrics),
//! and no lookup outlives its timeout.

mod common;
use common::*;
use island_core::*;
use island_lyrics::Limits;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

fn rig(stub: &Stub) -> (Rig, TempDir) {
    let cache = TempDir::new();
    (Rig::new(&stub.url, cache.0.clone()), cache)
}

fn shows_fallback_after(stub: &Stub, limit: Duration) {
    let (mut rig, _cache) = rig(stub);
    rig.start("Song", "Artist", None, 200.0, ms(0));
    let took = rig.settle(limit);
    rig.clock.advance(secs(15));
    rig.tick();
    assert_eq!(rig.text(), "Song — Artist");
    assert!(!rig.lyric());
    assert!(took < limit, "the lookup ended on its own: {took:?}");
}

#[test]
fn http_errors_fall_back_quickly() {
    for status in [400, 403, 429, 500, 502, 503] {
        let stub = Stub::start(move |_| Reply::Json(status, r#"{"message":"no"}"#.into()));
        shows_fallback_after(&stub, secs(5));
    }
}

#[test]
fn invalid_empty_and_wrong_shaped_json_fall_back() {
    for body in [
        "",
        "not json",
        "{\"truncated\":",
        "null",
        "[]",
        "42",
        "\"synced\"",
        "{\"syncedLyrics\":42,\"duration\":200}",
        "{\"syncedLyrics\":\"[00:10.00]x\",\"duration\":\"long\"}",
        "{\"syncedLyrics\":\"\",\"duration\":200}",
        "{\"syncedLyrics\":\"   \",\"duration\":200}",
        "{\"syncedLyrics\":null,\"instrumental\":true,\"duration\":200}",
        "\u{feff}{}",
    ] {
        let body = body.to_string();
        let stub = Stub::start(move |_| ok(body.clone()));
        shows_fallback_after(&stub, secs(5));
    }
}

#[test]
fn a_server_that_hangs_is_given_up_on_at_the_timeout() {
    let stub = Stub::start(|_| Reply::Hang);
    let (mut rig, _cache) = rig(&stub);
    rig.start("Song", "Artist", None, 200.0, ms(0));
    let took = rig.settle(secs(10));
    assert!(took >= ms(1000) && took < secs(5), "{took:?}");
    assert_eq!(rig.text(), "Song — Artist");
    assert_eq!(stub.count(), 1, "a timeout ends the lookup, no retry storm");
}

#[test]
fn a_slow_drip_cannot_hold_a_lookup_past_the_timeout() {
    let body = record("Song", "Artist", 200.0, Some(LRC));
    // Each chunk arrives in time; the whole thing never would.
    let stub = Stub::start(move |_| Reply::Drip(body.clone(), ms(100)));
    let (mut rig, _cache) = rig(&stub);
    rig.start("Song", "Artist", None, 200.0, ms(0));
    let took = rig.settle(secs(10));
    assert!(took < secs(5), "{took:?}");
    assert_eq!(rig.text(), "Song — Artist");
}

#[test]
fn connections_dropped_mid_answer_fall_back() {
    let stub = Stub::start(|_| Reply::Close);
    shows_fallback_after(&stub, secs(5));
}

#[test]
fn network_down_at_startup_falls_back_and_recovers_on_the_next_track() {
    // Nothing listens on this port.
    let dead = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", l.local_addr().unwrap())
    };
    let cache = TempDir::new();
    let mut rig = Rig::new(&dead, cache.0.clone());
    rig.start("Song", "Artist", None, 200.0, ms(0));
    let took = rig.settle(secs(10));
    assert!(took < secs(5), "{took:?}");
    assert_eq!(rig.text(), "Song — Artist");
    // Still alive and responsive afterwards.
    rig.state(Playback::Paused);
    rig.pump();
    assert!(rig.island.view().paused);
}

#[test]
fn an_unresolvable_host_falls_back() {
    let cache = TempDir::new();
    let mut rig = Rig::new("http://pine-island-no-such-host.invalid", cache.0.clone());
    rig.start("Song", "Artist", None, 200.0, ms(0));
    let took = rig.settle(secs(10));
    assert!(took < secs(8), "{took:?}");
    assert_eq!(rig.text(), "Song — Artist");
}

#[test]
fn huge_responses_and_huge_lyrics_are_refused() {
    // A body far over the cap.
    let big = format!(
        "[{}]",
        vec![record("Song", "Artist", 200.0, Some(LRC)); 1].join(",") + &" ".repeat(5 << 20)
    );
    let stub = Stub::start(move |_| ok(big.clone()));
    shows_fallback_after(&stub, secs(10));
    // Synced lyrics over the LRC cap, in an otherwise fine response.
    let lrc = "[00:10.00]line\n".repeat(200_000);
    let stub = Stub::start(move |_| ok(record("Song", "Artist", 200.0, Some(&lrc))));
    shows_fallback_after(&stub, secs(10));
}

#[test]
fn garbage_lyrics_from_the_server_show_the_fallback() {
    let stub = Stub::start(|_| {
        ok(record(
            "Song",
            "Artist",
            200.0,
            Some("la la la\nno timestamps"),
        ))
    });
    shows_fallback_after(&stub, secs(5));
}

#[test]
fn hostile_titles_go_out_as_data_not_as_url_syntax() {
    let stub = Stub::start(|_| not_found());
    let (mut rig, _cache) = rig(&stub);
    rig.start(
        "a&b=c#d?e%20f+g /../x",
        "ü ñ 日本語 😀 \" '",
        Some("&album=evil"),
        200.0,
        ms(0),
    );
    rig.settle(secs(5));
    let first = &stub.requests()[0];
    assert_eq!(first.path, "/api/get");
    assert_eq!(first.query["track_name"], "a&b=c#d?e%20f+g /../x");
    assert_eq!(first.query["artist_name"], "ü ñ 日本語 😀 \" '");
    assert_eq!(first.query["album_name"], "&album=evil");
    assert!(stub.paths().iter().all(|p| p.starts_with("/api/")));
}

#[test]
fn a_track_change_during_a_lookup_never_shows_the_old_answer() {
    let stub = Stub::start(|req| {
        match req.query.get("track_name").map(String::as_str) {
            // The first track's answer is slow, and it has lyrics.
            Some("Old") => Reply::After(
                ms(600),
                Box::new(ok(record("Old", "A", 200.0, Some("[00:10.00]OLD LINE\n")))),
            ),
            _ => ok(record("New", "B", 100.0, Some("[00:10.00]NEW LINE\n"))),
        }
    });
    let (mut rig, _cache) = rig(&stub);
    rig.start("Old", "A", None, 200.0, ms(0));
    rig.pump();
    // The user skips before the answer lands.
    rig.start("New", "B", None, 100.0, ms(0));
    rig.settle(secs(5));
    assert_eq!(rig.text(), "New — B");
    // Let the old, slow answer land too, then play on.
    std::thread::sleep(ms(900));
    rig.pump();
    rig.clock.advance(secs(12));
    rig.tick();
    assert_eq!(rig.text(), "NEW LINE");
    assert!(!rig.text().contains("OLD"));
}

#[test]
fn skipping_through_a_playlist_quickly_settles_on_the_last_track() {
    let stub = Stub::start(|req| {
        let name = req.query.get("track_name").cloned().unwrap_or_default();
        Reply::After(
            ms(50),
            Box::new(ok(record(
                &name,
                "A",
                200.0,
                Some(&format!("[00:10.00]lyrics of {name}\n")),
            ))),
        )
    });
    let (mut rig, _cache) = rig(&stub);
    for i in 0..30 {
        rig.start(&format!("t{i}"), "A", None, 200.0, ms(0));
        rig.pump();
    }
    rig.settle(secs(10));
    std::thread::sleep(ms(300));
    rig.pump();
    rig.clock.advance(secs(10));
    rig.tick();
    assert_eq!(rig.text(), "lyrics of t29");
}

#[test]
fn a_corrupt_or_truncated_cache_file_is_ignored_and_replaced() {
    let stub = Stub::start(|_| ok(record("Song", "Artist", 200.0, Some(LRC))));
    let cache = TempDir::new();
    {
        let mut rig = Rig::new(&stub.url, cache.0.clone());
        rig.start("Song", "Artist", None, 200.0, ms(0));
        rig.settle(secs(5));
    }
    let file = std::fs::read_dir(&cache.0)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "json"))
        .expect("a cache file was written");
    let good = std::fs::read(&file).unwrap();
    // Requests one lookup makes.
    let lookup = stub.count();
    let corruptions: Vec<Vec<u8>> = vec![
        good[..good.len() / 2].to_vec(),
        Vec::new(),
        vec![0; 4096],
        b"{\"key\":\"x\"}".to_vec(),
        b"{\"key\":\"Song\\nArtist\\n200\",\"at\":1,\"lrc\":42}".to_vec(),
        b"\xff\xfe\xfd".to_vec(),
        vec![b'{'; 3 << 20],
        b"[]".to_vec(),
    ];
    for (n, junk) in corruptions.iter().enumerate() {
        std::fs::write(&file, junk).unwrap();
        let mut rig = Rig::new(&stub.url, cache.0.clone());
        rig.start("Song", "Artist", None, 200.0, ms(0));
        rig.settle(secs(5));
        assert_eq!(
            stub.count(),
            lookup * (n + 2),
            "corruption {n} was refetched"
        );
        rig.clock.advance(secs(10));
        rig.tick();
        assert_eq!(rig.text(), "First line", "corruption {n}");
        // ... and healed: the file is valid again.
        assert!(std::fs::read(&file).unwrap().len() > 20);
    }
}

#[test]
fn a_cache_entry_for_another_track_with_the_same_file_name_is_not_trusted() {
    let stub = Stub::start(|_| ok(record("Song", "Artist", 200.0, Some(LRC))));
    let cache = TempDir::new();
    {
        let mut rig = Rig::new(&stub.url, cache.0.clone());
        rig.start("Song", "Artist", None, 200.0, ms(0));
        rig.settle(secs(5));
    }
    let file = std::fs::read_dir(&cache.0)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let text = std::fs::read_to_string(&file)
        .unwrap()
        .replace("Song\\nArtist", "Other\\nArtist");
    std::fs::write(&file, text).unwrap();
    let lookup = stub.count();
    let mut rig = Rig::new(&stub.url, cache.0.clone());
    rig.start("Song", "Artist", None, 200.0, ms(0));
    rig.settle(secs(5));
    assert_eq!(stub.count(), 2 * lookup, "looked up again");
}

#[test]
fn a_cache_that_cannot_be_written_still_shows_lyrics() {
    let stub = Stub::start(|_| ok(record("Song", "Artist", 200.0, Some(LRC))));
    let holder = TempDir::new();
    std::fs::create_dir_all(&holder.0).unwrap();
    // The "directory" is a file, so nothing can be created under it.
    let blocked = holder.0.join("not-a-dir");
    std::fs::write(&blocked, b"file").unwrap();
    let mut rig = Rig::new(&stub.url, blocked.join("lyrics"));
    rig.start("Song", "Artist", None, 200.0, ms(0));
    rig.settle(secs(5));
    rig.clock.advance(secs(10));
    rig.tick();
    assert_eq!(rig.text(), "First line");
    assert_eq!(std::fs::read(&blocked).unwrap(), b"file");
}

#[test]
fn a_read_only_cache_directory_still_shows_lyrics() {
    let stub = Stub::start(|_| ok(record("Song", "Artist", 200.0, Some(LRC))));
    let cache = TempDir::new();
    std::fs::create_dir_all(&cache.0).unwrap();
    let mut perms = std::fs::metadata(&cache.0).unwrap().permissions();
    perms.set_readonly(true);
    let _ = std::fs::set_permissions(&cache.0, perms.clone());
    let mut rig = Rig::new(&stub.url, cache.0.clone());
    rig.start("Song", "Artist", None, 200.0, ms(0));
    rig.settle(secs(5));
    rig.clock.advance(secs(10));
    rig.tick();
    assert_eq!(rig.text(), "First line");
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    let _ = std::fs::set_permissions(&cache.0, perms);
}

#[test]
fn a_cache_timestamp_from_the_future_is_not_a_24_hour_miss() {
    let hits = Arc::new(AtomicUsize::new(0));
    let h = hits.clone();
    let stub = Stub::start(move |_| {
        h.fetch_add(1, Ordering::SeqCst);
        not_found()
    });
    let cache = TempDir::new();
    let mut rig = Rig::new(&stub.url, cache.0.clone());
    rig.start("Song", "Artist", None, 200.0, ms(0));
    rig.settle(secs(5));
    let after_first = hits.load(Ordering::SeqCst);
    // The wall clock is set back a week (or the entry came from a clock gone wrong).
    rig.wall.fetch_sub(7 * 24 * 3600, Ordering::SeqCst);
    rig.end_session();
    rig.pump();
    rig.start("Song", "Artist", None, 200.0, ms(0));
    rig.settle(secs(5));
    assert!(hits.load(Ordering::SeqCst) > after_first);
}

#[test]
fn the_lookup_thread_cap_answers_the_overflow_instead_of_piling_up() {
    // Eight tracks whose lookups all hang: only some may run, all must be answered.
    let stub = Stub::start(|_| Reply::Hang);
    let cache = TempDir::new();
    let limits = Limits {
        request_timeout: ms(1500),
        connect_timeout: ms(800),
        ..Limits::default()
    };
    let mut rig = Rig::with_limits(&stub.url, cache.0.clone(), limits);
    for i in 0..8 {
        rig.start(&format!("t{i}"), "A", None, 200.0, ms(0));
        rig.pump();
    }
    let took = rig.settle(secs(10));
    assert!(took < secs(6), "{took:?}");
    assert!(stub.count() <= 5, "{}", stub.count());
    assert_eq!(rig.text(), "t7 — A");
}

#[test]
fn a_track_asked_for_again_after_a_detour_still_gets_its_lyrics() {
    // A (slow), then B, then A again: A's first, superseded lookup must not end A's wait.
    let stub = Stub::start(|req| {
        let name = req.query.get("track_name").cloned().unwrap_or_default();
        Reply::After(
            ms(300),
            Box::new(ok(record(
                &name,
                "x",
                200.0,
                Some(&format!("[00:10.00]lyrics of {name}\n")),
            ))),
        )
    });
    let (mut rig, _cache) = rig(&stub);
    for name in ["A", "B", "A"] {
        rig.start(name, "x", None, 200.0, ms(0));
        rig.pump();
    }
    rig.settle(secs(5));
    std::thread::sleep(ms(500));
    rig.pump();
    rig.clock.advance(secs(10));
    rig.tick();
    assert_eq!(rig.text(), "lyrics of A");
}
