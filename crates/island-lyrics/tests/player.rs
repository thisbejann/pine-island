//! Ticket #7 through the real lyrics adapter: LRCLIB (a local stub) and the disk cache
//! feed the Player, and a click on a lyric line reaches the core as a seek.

mod common;
use common::*;
use island_core::player::{self, PlayerLyrics};
use island_core::*;

fn json(synced: Option<&str>, plain: Option<&str>, duration: f64) -> String {
    serde_json::json!({
        "id": 1, "trackName": "Song", "artistName": "Artist", "albumName": "Album",
        "duration": duration, "instrumental": false,
        "plainLyrics": plain, "syncedLyrics": synced,
    })
    .to_string()
}

fn stub(exact: Option<String>, search: String) -> Stub {
    Stub::start(move |req| match req.path.as_str() {
        "/api/get" => exact.clone().map_or_else(not_found, ok),
        "/api/search" => ok(search.clone()),
        _ => not_found(),
    })
}

/// Plays "Song" by "Artist" (200 s) and waits for the lyrics answer.
fn play(rig: &mut Rig) {
    rig.start("Song", "Artist", None, 200.0, secs(25));
    rig.settle(secs(5));
}

/// Opens the Player and lets the morph finish.
fn open(rig: &mut Rig) {
    rig.island.handle(Event::Click { x: 100.0, y: 16.0 });
    while rig.island.animating() {
        rig.clock.advance(player::FRAME);
        rig.tick();
    }
}

fn lyrics(rig: &Rig) -> PlayerLyrics {
    rig.island.view().player.clone().unwrap().lyrics
}

#[test]
fn a_lyric_line_from_lrclib_seeks_when_clicked() {
    let s = stub(Some(json(Some(LRC), Some("words"), 200.0)), "[]".into());
    let cache = TempDir::new();
    let mut rig = Rig::new(&s.url, cache.0.clone());
    play(&mut rig);
    open(&mut rig);
    let PlayerLyrics::Synced(rows) = lyrics(&rig) else {
        panic!("{:?}", lyrics(&rig))
    };
    let slot = rows
        .iter()
        .position(|r| r.as_ref().is_some_and(|r| r.text == "Third line"))
        .expect("Third line on screen");
    let at = player::lyric_row(slot).centre();
    let commands = rig.island.handle(Event::Click { x: at.0, y: at.1 });
    assert!(commands.contains(&Command::Seek(secs(30))), "{commands:?}");
}

#[test]
fn plain_only_lyrics_from_lrclib_show_as_scrollable_text() {
    let plain = (1..=20)
        .map(|i| format!("plain line {i}\n"))
        .collect::<String>();
    let s = stub(Some(json(None, Some(&plain), 200.0)), "[]".into());
    let cache = TempDir::new();
    let mut rig = Rig::new(&s.url, cache.0.clone());
    play(&mut rig);
    assert_eq!(
        rig.text(),
        "Song — Artist",
        "no synced line to show on the Island"
    );
    open(&mut rig);
    let PlayerLyrics::Plain { rows, total, .. } = lyrics(&rig) else {
        panic!("{:?}", lyrics(&rig))
    };
    assert_eq!((rows[0].as_str(), total), ("plain line 1", 20));
}

#[test]
fn plain_lyrics_are_remembered_across_a_restart_but_synced_ones_win_when_they_appear() {
    let cache = TempDir::new();
    {
        let s = stub(
            Some(json(None, Some("la la\nla la la\n"), 200.0)),
            "[]".into(),
        );
        let mut rig = Rig::new(&s.url, cache.0.clone());
        play(&mut rig);
    }
    // Offline now: the cache answers.
    let dead = stub(None, "[]".into());
    let mut rig = Rig::new(&dead.url, cache.0.clone());
    play(&mut rig);
    open(&mut rig);
    assert!(
        matches!(lyrics(&rig), PlayerLyrics::Plain { total: 2, .. }),
        "{:?}",
        lyrics(&rig)
    );
    assert_eq!(dead.requests().len(), 0, "asked the cache, not the network");

    // A day later the plain answer expires, and synced lyrics that showed up are found.
    rig.wall
        .fetch_add(25 * 3600, std::sync::atomic::Ordering::SeqCst);
    let s = stub(Some(json(Some(LRC), Some("la la"), 200.0)), "[]".into());
    let mut rig2 = Rig::new(&s.url, cache.0.clone());
    rig2.wall
        .fetch_add(25 * 3600, std::sync::atomic::Ordering::SeqCst);
    play(&mut rig2);
    open(&mut rig2);
    assert!(
        matches!(lyrics(&rig2), PlayerLyrics::Synced(_)),
        "{:?}",
        lyrics(&rig2)
    );
}

#[test]
fn a_search_hit_with_synced_lyrics_beats_an_exact_hit_with_only_words() {
    let s = stub(
        Some(json(None, Some("words only"), 200.0)),
        format!("[{}]", json(Some(LRC), Some("words"), 201.0)),
    );
    let cache = TempDir::new();
    let mut rig = Rig::new(&s.url, cache.0.clone());
    play(&mut rig);
    open(&mut rig);
    assert!(
        matches!(lyrics(&rig), PlayerLyrics::Synced(_)),
        "{:?}",
        lyrics(&rig)
    );
}

#[test]
fn words_for_a_different_recording_are_not_shown() {
    let s = stub(
        Some(json(None, Some("a 7 minute live version"), 420.0)),
        format!("[{}]", json(None, Some("another cut"), 330.0)),
    );
    let cache = TempDir::new();
    let mut rig = Rig::new(&s.url, cache.0.clone());
    play(&mut rig);
    open(&mut rig);
    assert_eq!(lyrics(&rig), PlayerLyrics::None);
}
