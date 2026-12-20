//! Regression tests pinning ticket #7's acceptance behaviour: a click grows the Island
//! into the Player, Esc or an outside click shrinks it back, and what the Player shows and
//! sends is right. Time is a fake clock; the test pushes what the adapters would push.

mod common;
use common::*;
use island_core::player::{self, PlayerLyrics, RowState};
use island_core::*;

#[test]
fn a_click_grows_the_island_into_the_player_over_280_ms() {
    let mut h = Harness::new();
    h.play_with_lyrics(ms(0), LRC);
    assert_eq!(h.island.view().size(), (420.0, 33.0));
    assert!(
        h.island.view().player.is_none(),
        "closed: no Player content"
    );

    let commands = h.click_island();
    assert!(
        commands.contains(&Command::Wake(player::FRAME)),
        "{commands:?}"
    );
    assert!(h.island.player_open());
    assert!(h.island.animating());

    // Halfway through the time the ease is well past halfway: it starts fast.
    h.clock.advance(ms(140));
    h.island.tick();
    let mid = h.island.view().morph;
    assert!((0.85..1.0).contains(&mid), "eased progress {mid}");
    assert!(h.island.view().player.is_some());

    h.finish_morph();
    assert_eq!(h.island.view().morph, 1.0);
    assert_eq!(h.island.view().size(), (460.0, 320.0));
    assert!(!h.island.animating());
}

#[test]
fn the_morph_asks_for_a_frame_only_while_it_runs() {
    let mut h = Harness::new();
    h.play_with_lyrics(ms(0), LRC);
    let commands = h.click_island();
    assert!(
        commands.contains(&Command::Wake(player::FRAME)),
        "{commands:?}"
    );
    h.finish_morph();
    // Open and fully grown: the only thing that moves is the elapsed time, once a second.
    let commands = h.island.tick();
    assert!(
        !commands.contains(&Command::Wake(player::FRAME)),
        "no frames at rest: {commands:?}"
    );
    // Closed again and settled: nothing wakes the window but the lyric lines.
    h.island.handle(Event::Escape);
    h.finish_morph();
    h.media.state("app", Playback::Paused);
    let commands = h.pump();
    assert!(commands.contains(&Command::Sleep), "{commands:?}");
}

#[test]
fn escape_and_an_outside_click_shrink_it_back() {
    for close in [Event::Escape, Event::OutsideClick] {
        let mut h = Harness::new();
        h.open_with_lyrics(ms(0), LRC);
        assert!(h.island.player_open());
        let commands = h.island.handle(close.clone());
        // The first frame of the way back is the window's next timer, not this call.
        assert!(
            commands.contains(&Command::Wake(player::FRAME)),
            "{close:?}: {commands:?}"
        );
        assert!(!h.island.player_open(), "{close:?}");
        h.finish_morph();
        assert_eq!(h.island.view().size(), (420.0, 33.0), "{close:?}");
        assert!(h.island.view().player.is_none(), "{close:?}");
    }
}

#[test]
fn the_player_shows_the_track_and_the_lyrics_around_the_current_line() {
    let mut h = Harness::new();
    h.media.props("app", Some("Song"), Some("Artist"), None);
    h.open_with_lyrics(secs(25), LRC);
    let p = h.player();
    assert_eq!((p.title.as_str(), p.artist.as_str()), ("Song", "Artist"));
    assert_eq!((p.elapsed, p.duration), (secs(25), Some(secs(200))));
    assert!(p.playing);
    let PlayerLyrics::Synced(rows) = &p.lyrics else {
        panic!("{:?}", p.lyrics)
    };
    // The current line (20.5 s: "Second line") sits in the middle row, in rose.
    let current = rows[player::CURRENT_ROW].as_ref().unwrap();
    assert_eq!(
        (current.text.as_str(), current.state),
        ("Second line", RowState::Current)
    );
    assert_eq!(
        rows[player::CURRENT_ROW - 1].as_ref().unwrap().state,
        RowState::Past
    );
    assert_eq!(
        rows[player::CURRENT_ROW + 1].as_ref().unwrap().text,
        "Third line"
    );
    assert_eq!(
        rows[player::CURRENT_ROW + 1].as_ref().unwrap().state,
        RowState::Next
    );
}

#[test]
fn the_current_line_stays_in_view_as_the_song_plays() {
    let mut h = Harness::new();
    h.open_with_lyrics(secs(0), LRC);
    for (at, expect) in [(11, "First line"), (21, "Second line"), (31, "Third line")] {
        h.clock.advance(secs(at) - h.player().elapsed.min(secs(at)));
        h.island.tick();
        let row = h.slot_of(expect);
        assert_eq!(h.island.view().text, expect);
        let PlayerLyrics::Synced(rows) = &h.player().lyrics else {
            unreachable!()
        };
        assert_eq!(
            rows[row].as_ref().unwrap().state,
            RowState::Current,
            "{expect}"
        );
    }
}

#[test]
fn elapsed_time_ticks_once_a_second_while_open_and_playing() {
    let mut h = Harness::new();
    h.open_with_lyrics(secs(30), LRC);
    assert_eq!(h.player().elapsed, secs(30));
    let commands = h.island.tick();
    // The lyrics wake (next line at 40 s) is later than the next whole second.
    assert!(
        commands
            .iter()
            .any(|c| matches!(c, Command::Wake(d) if *d <= secs(1))),
        "{commands:?}"
    );
    h.clock.advance(secs(1));
    let commands = h.island.tick();
    assert_eq!(h.player().elapsed, secs(31));
    assert!(commands.contains(&Command::Redraw), "{commands:?}");
}

#[test]
fn a_seek_bar_click_seeks_to_that_point() {
    let mut h = Harness::new();
    h.open_with_lyrics(secs(30), LRC);
    let commands = h.click(seek_bar_at(0.5));
    assert!(commands.contains(&Command::Seek(secs(100))), "{commands:?}");
    assert!(
        commands.contains(&Command::Redraw),
        "the bar moves: {commands:?}"
    );
    // The bar moves at once, without waiting for the player's report.
    assert_eq!(h.player().elapsed, secs(100));
    assert!((h.player().progress() - 0.5).abs() < 0.01);
}

#[test]
fn a_lyric_line_click_seeks_to_its_time() {
    let mut h = Harness::new();
    h.open_with_lyrics(secs(25), LRC);
    let slot = h.slot_of("Third line");
    let commands = h.click(centre(player::lyric_row(slot)));
    assert!(commands.contains(&Command::Seek(secs(30))), "{commands:?}");
    assert_eq!(
        h.text(),
        "Third line",
        "the line is current the moment it is clicked"
    );
    let slot = h.slot_of("First line");
    let commands = h.click(centre(player::lyric_row(slot)));
    assert!(commands.contains(&Command::Seek(secs(10))), "{commands:?}");
    assert_eq!(h.text(), "First line");
}

#[test]
fn the_controls_send_play_pause_next_and_previous() {
    let mut h = Harness::new();
    h.open_with_lyrics(secs(25), LRC);
    assert_eq!(h.click(centre(player::PLAY_PAUSE)), [Command::PlayPause]);
    assert_eq!(h.click(centre(player::NEXT)), [Command::Next]);
    assert_eq!(h.click(centre(player::PREVIOUS)), [Command::Previous]);
}

#[test]
fn the_play_button_follows_the_sessions_state() {
    let mut h = Harness::new();
    h.open_with_lyrics(secs(25), LRC);
    assert!(h.player().playing);
    h.media.state("app", Playback::Paused);
    h.pump();
    assert!(!h.player().playing);
    assert!(h.island.player_open(), "pausing does not close the Player");
}

#[test]
fn plain_only_lyrics_are_static_scrollable_text() {
    let mut h = Harness::new();
    h.media.play("app", "Song", "Artist");
    h.media.timeline("app", secs(0), Some(secs(200)), 1.0);
    h.pump();
    let words: String = (1..=12).map(|i| format!("word line {i}\n")).collect();
    h.media
        .lyrics(&key("Song", "Artist", 200), LyricsOutcome::Plain(words));
    h.pump();
    assert_eq!(
        h.text(),
        "Song — Artist",
        "plain lyrics never take the Island's line"
    );
    h.open_player();
    let PlayerLyrics::Plain {
        rows, first, total, ..
    } = &h.player().lyrics
    else {
        panic!("{:?}", h.player().lyrics)
    };
    assert_eq!((rows.len(), *first, *total), (player::LYRIC_ROWS, 0, 12));
    assert_eq!(rows[0], "word line 1");

    h.island.handle(Event::Scroll { rows: 4 });
    let PlayerLyrics::Plain { rows, first, .. } = &h.player().lyrics else {
        unreachable!()
    };
    assert_eq!((*first, rows[0].as_str()), (4, "word line 5"));
    // A click on plain text is not a seek.
    let slot = h.click(centre(player::lyric_row(1)));
    assert!(
        slot.iter().all(|c| !matches!(c, Command::Seek(_))),
        "{slot:?}"
    );
}

#[test]
fn a_track_without_lyrics_says_no_lyrics_and_a_lookup_in_flight_says_searching() {
    let mut h = Harness::new();
    h.media.play("app", "Song", "Artist");
    h.media.timeline("app", secs(0), Some(secs(200)), 1.0);
    h.pump();
    h.open_player();
    assert_eq!(h.player().lyrics, PlayerLyrics::Searching);
    h.media
        .lyrics(&key("Song", "Artist", 200), LyricsOutcome::NotFound);
    h.pump();
    assert_eq!(h.player().lyrics, PlayerLyrics::None);
}

#[test]
fn a_track_change_while_open_updates_the_player() {
    let mut h = Harness::new();
    h.open_with_lyrics(secs(25), LRC);
    h.media
        .props("app", Some("Other Song"), Some("Someone Else"), None);
    h.media.timeline("app", secs(3), Some(secs(100)), 1.0);
    let commands = h.pump();
    assert!(h.island.player_open(), "the Player stays open");
    assert_eq!(h.player().title, "Other Song");
    assert_eq!(h.player().artist, "Someone Else");
    assert_eq!(
        (h.player().elapsed, h.player().duration),
        (secs(3), Some(secs(100)))
    );
    assert_eq!(
        h.player().lyrics,
        PlayerLyrics::Searching,
        "the old lyrics are gone"
    );
    assert!(
        commands
            .iter()
            .any(|c| matches!(c, Command::Lookup(r) if r.key.title == "Other Song")),
        "{commands:?}"
    );
}

#[test]
fn hit_testing_matches_the_layout() {
    assert_eq!(hit(centre(player::PLAY_PAUSE)), player::Hit::PlayPause);
    assert_eq!(hit(centre(player::PREVIOUS)), player::Hit::Previous);
    assert_eq!(hit(centre(player::NEXT)), player::Hit::Next);
    assert!(matches!(hit(seek_bar_at(0.25)), player::Hit::SeekBar(f) if (f - 0.25).abs() < 0.01));
    assert_eq!(hit(centre(player::lyric_row(3))), player::Hit::Lyric(3));
    assert_eq!(
        hit((player::WIDTH / 2.0, player::TITLE.y)),
        player::Hit::Nothing
    );
}

#[test]
fn scrolling_the_synced_list_reaches_any_line_and_it_follows_the_song_again() {
    let mut h = Harness::new();
    // 40 lines, one every 5 s.
    let lrc: String = (0..40)
        .map(|i| format!("[{:02}:{:02}.00]Line {i}\n", i * 5 / 60, i * 5 % 60))
        .collect();
    h.open_with_lyrics(secs(0), &lrc);
    // Scroll 12 lines down: the middle row is now line 12, and clicking it seeks there.
    h.island.handle(Event::Scroll { rows: 12 });
    let slot = h.slot_of("Line 12");
    assert_eq!(slot, player::CURRENT_ROW);
    let commands = h.click(centre(player::lyric_row(slot)));
    assert!(commands.contains(&Command::Seek(secs(60))), "{commands:?}");
    // Scrolling past either end stops at the first and last line.
    for rows in [-1000, 1000] {
        h.island.handle(Event::Scroll { rows });
    }
    h.slot_of("Line 39");
    // The song is at 60 s now (we sought): scroll back up, and when the next line starts
    // the list is on the current line again.
    h.island.handle(Event::Scroll { rows: -30 });
    h.clock.advance(secs(5));
    h.island.tick();
    assert_eq!(h.slot_of("Line 13"), player::CURRENT_ROW);
}
