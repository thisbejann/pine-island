//! Attacks on the Player: clicks in the wrong place at the wrong time, tracks that change
//! under the user's finger, sessions that vanish, lyrics that are huge or absent.

mod common;
use common::*;
use island_core::player::{self, PlayerLyrics};
use island_core::*;

fn seeks(commands: &[Command]) -> Vec<Duration> {
    commands
        .iter()
        .filter_map(|c| match c {
            Command::Seek(d) => Some(*d),
            _ => None,
        })
        .collect()
}

fn presses(commands: &[Command]) -> usize {
    commands
        .iter()
        .filter(|c| {
            matches!(
                c,
                Command::PlayPause | Command::Next | Command::Previous | Command::Seek(_)
            )
        })
        .count()
}

use std::time::Duration;

#[test]
fn rapid_clicks_during_the_morph_open_once_and_press_nothing() {
    let mut h = Harness::new();
    h.play_with_lyrics(ms(0), LRC);
    // Triple click on the Island, with the points where the controls will be.
    let mut all = Vec::new();
    for at in [
        (100.0, 16.0),
        centre(player::PLAY_PAUSE),
        centre(player::NEXT),
    ] {
        all.extend(h.click(at));
        h.clock.advance(ms(40));
        h.island.tick();
    }
    assert_eq!(presses(&all), 0, "{all:?}");
    assert!(h.island.player_open());
    h.finish_morph();
    assert_eq!(h.island.view().morph, 1.0);
}

#[test]
fn clicks_while_closing_do_not_press_either() {
    let mut h = Harness::new();
    h.open_with_lyrics(secs(25), LRC);
    h.island.handle(Event::Escape);
    h.clock.advance(ms(60));
    h.island.tick();
    // The Player is on its way back; the play button is no longer a button.
    let commands = h.click(centre(player::PLAY_PAUSE));
    assert_eq!(presses(&commands), 0, "{commands:?}");
}

#[test]
fn escape_mid_morph_turns_around_without_a_jump() {
    let mut h = Harness::new();
    h.play_with_lyrics(ms(0), LRC);
    h.click_island();
    h.clock.advance(ms(100));
    h.island.tick();
    let before = h.island.view().morph;
    assert!(before > 0.0 && before < 1.0);
    h.island.handle(Event::Escape);
    let after = h.island.view().morph;
    assert!(
        (after - before).abs() < 0.05,
        "jumped from {before} to {after}"
    );
    h.finish_morph();
    assert_eq!(h.island.view().morph, 0.0);
    assert!(h.island.view().player.is_none());
}

#[test]
fn an_outside_click_mid_morph_and_a_click_to_reopen_mid_close() {
    let mut h = Harness::new();
    h.play_with_lyrics(ms(0), LRC);
    h.click_island();
    h.clock.advance(ms(80));
    h.island.tick();
    h.island.handle(Event::OutsideClick);
    assert!(!h.island.player_open());
    h.clock.advance(ms(40));
    h.island.tick();
    // The Island is still the window under the cursor: a click on it opens again.
    h.click_island();
    assert!(h.island.player_open());
    h.finish_morph();
    assert_eq!(h.island.view().morph, 1.0);
}

#[test]
fn escape_and_outside_clicks_when_closed_do_nothing() {
    let mut h = Harness::new();
    h.play_with_lyrics(ms(0), LRC);
    for e in [Event::Escape, Event::OutsideClick, Event::Escape] {
        let commands = h.island.handle(e);
        assert!(
            commands
                .iter()
                .all(|c| !matches!(c, Command::Redraw | Command::Show)),
            "{commands:?}"
        );
    }
    assert!(!h.island.animating());
    assert!(!h.island.player_open());
}

#[test]
fn a_lyric_click_while_the_track_changes_seeks_nowhere() {
    let mut h = Harness::new();
    h.open_with_lyrics(secs(25), LRC);
    let slot = h.slot_of("Third line");
    // The track changes in the same batch as the click that was aimed at the old one.
    h.media.props("app", Some("Other"), Some("Band"), None);
    h.media.timeline("app", secs(0), Some(secs(120)), 1.0);
    h.media.click(centre(player::lyric_row(slot)));
    let commands = h.pump();
    assert!(seeks(&commands).is_empty(), "{commands:?}");
    // Nothing broke: the new track's frame is what is shown, and its lookup goes out.
    assert_eq!(h.player().title, "Other");
    assert!(
        commands.iter().any(|c| matches!(c, Command::Lookup(_))),
        "{commands:?}"
    );
}

#[test]
fn a_click_on_a_stale_frame_after_a_track_change_is_dropped() {
    let mut h = Harness::new();
    h.open_with_lyrics(secs(25), LRC);
    h.media.props("app", Some("Other"), Some("Band"), None);
    h.media.timeline("app", secs(0), Some(secs(120)), 1.0);
    // The track change is queued but the click comes through first, as events interleave.
    h.pump();
    let commands = h.click(seek_bar_at(0.5));
    assert_eq!(
        seeks(&commands),
        [secs(60)],
        "a click on the new frame is for the new track"
    );
}

#[test]
fn seeks_stay_inside_the_track() {
    let mut h = Harness::new();
    h.open_with_lyrics(secs(25), LRC);
    // Past either end of the bar and exactly on its ends.
    let left = h.click((player::SEEK_HIT.x + 1.0, player::SEEK_HIT.centre().1));
    assert_eq!(seeks(&left), [Duration::ZERO]);
    let right = h.click((
        player::SEEK_HIT.x + player::SEEK_HIT.w - 0.5,
        player::SEEK_HIT.centre().1,
    ));
    assert_eq!(seeks(&right), [secs(200)]);
    for x in [
        -50.0,
        0.0,
        10_000.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
    ] {
        for y in [-1.0, 0.0, f32::NAN, 1e9] {
            for c in h.click((x, y)) {
                if let Command::Seek(d) = c {
                    assert!(d <= secs(200), "({x},{y}) sought to {d:?}");
                }
            }
        }
    }
}

#[test]
fn a_lyric_stamped_past_the_end_clamps_to_the_end() {
    let mut h = Harness::new();
    // 200 s track; a line at 201 s survives parsing (2 s of slack) but is past the end.
    h.open_with_lyrics(secs(190), "[03:10.00]Late\n[03:21.00]Past the end\n");
    let slot = h.slot_of("Past the end");
    let commands = h.click(centre(player::lyric_row(slot)));
    assert_eq!(seeks(&commands), [secs(200)]);
}

#[test]
fn seek_bar_clicks_are_inert_when_the_duration_is_unknown() {
    let mut h = Harness::new();
    h.media.play("app", "Song", "Artist");
    h.media.timeline("app", secs(12), None, 1.0);
    h.pump();
    h.open_player();
    assert_eq!(h.player().duration, None);
    assert_eq!(h.player().progress(), 0.0);
    assert_eq!(
        h.player().lyrics,
        PlayerLyrics::None,
        "no length, no lookup"
    );
    for f in [0.0, 0.5, 1.0] {
        assert!(seeks(&h.click(seek_bar_at(f))).is_empty());
    }
    // The controls still work.
    assert_eq!(h.click(centre(player::PLAY_PAUSE)), [Command::PlayPause]);
}

#[test]
fn a_zero_length_or_absurd_timeline_does_not_break_the_bar() {
    let mut h = Harness::new();
    h.media.play("app", "Song", "Artist");
    h.media.timeline("app", secs(5), Some(Duration::ZERO), 1.0);
    h.pump();
    h.open_player();
    assert_eq!(h.player().duration, None);
    h.media.timeline("app", Duration::MAX, Some(secs(10)), 1.0);
    h.pump();
    assert_eq!(h.player().elapsed, secs(10));
    assert_eq!(h.player().progress(), 1.0);
}

#[test]
fn the_session_vanishing_while_open_closes_the_player_and_controls_go_nowhere() {
    let mut h = Harness::new();
    h.open_with_lyrics(secs(25), LRC);
    h.media.no_session();
    let commands = h.pump();
    assert_eq!(commands, [Command::Hide, Command::Sleep]);
    assert!(!h.island.player_open());
    assert!(!h.island.animating());
    assert!(h.island.view().player.is_none());
    for at in [
        centre(player::PLAY_PAUSE),
        centre(player::NEXT),
        seek_bar_at(0.5),
        (100.0, 16.0),
    ] {
        assert!(
            h.click(at).is_empty(),
            "a click on a hidden window does nothing"
        );
    }
    // A new session starts closed.
    h.media.play("app2", "New", "Band");
    h.pump();
    assert!(!h.island.player_open());
    assert_eq!(h.island.view().morph, 0.0);
}

#[test]
fn a_stopped_session_closes_the_player_too() {
    let mut h = Harness::new();
    h.open_with_lyrics(secs(25), LRC);
    h.media.state("app", Playback::Stopped);
    h.pump();
    assert!(!h.island.view().visible);
    assert!(!h.island.player_open());
    h.media.state("app", Playback::Playing);
    h.pump();
    assert_eq!(
        h.island.view().morph,
        0.0,
        "back as the Island, not as a Player"
    );
}

#[test]
fn a_fullscreen_app_closes_the_player_and_it_comes_back_as_the_island() {
    let mut h = Harness::new();
    h.open_with_lyrics(secs(25), LRC);
    h.media.fullscreen(true);
    let commands = h.pump();
    assert!(commands.contains(&Command::Hide), "{commands:?}");
    assert!(!h.island.player_open());
    assert!(!h.island.animating());
    h.media.fullscreen(false);
    let commands = h.pump();
    assert!(commands.contains(&Command::Show), "{commands:?}");
    assert_eq!(h.island.view().size(), (420.0, 24.0));
    assert!(h.island.view().player.is_none());
}

#[test]
fn hundreds_of_lines_and_very_long_ones_show_five_rows() {
    let mut h = Harness::new();
    let long = "la ".repeat(250);
    let lrc: String = (0..3000)
        .map(|i| {
            format!(
                "[{:02}:{:02}.{:02}]{}{}\n",
                i * 6 / 6000,
                i * 6 / 100 % 60,
                i * 6 % 100,
                if i % 7 == 0 { &long } else { "line " },
                i
            )
        })
        .collect();
    h.open_with_lyrics(secs(100), &lrc);
    let PlayerLyrics::Synced(rows) = &h.player().lyrics else {
        panic!("{:?}", h.player().lyrics)
    };
    assert_eq!(rows.len(), player::LYRIC_ROWS);
    for row in rows.iter().flatten() {
        assert!(
            row.text.chars().count() <= 161,
            "a line is capped: {}",
            row.text.len()
        );
    }
    // Clicking a row seeks within the track; walking the whole song stays cheap.
    let commands = h.click(centre(player::lyric_row(4)));
    assert!(seeks(&commands).iter().all(|d| *d <= secs(200)));
    for _ in 0..300 {
        h.clock.advance(secs(1));
        h.island.tick();
    }
}

#[test]
fn plain_lyrics_that_are_huge_empty_or_all_blank() {
    let mut h = Harness::new();
    h.media.play("app", "Song", "Artist");
    h.media.timeline("app", secs(0), Some(secs(200)), 1.0);
    h.pump();
    let k = key("Song", "Artist", 200);
    h.open_player();

    h.media
        .lyrics(&k, LyricsOutcome::Plain("   \n\n \t\n".into()));
    h.pump();
    assert_eq!(
        h.player().lyrics,
        PlayerLyrics::None,
        "blank plain lyrics are no lyrics"
    );

    // A fresh track so the lookup answers again.
    h.media.props("app", Some("Song 2"), Some("Artist"), None);
    h.pump();
    let k2 = key("Song 2", "Artist", 200);
    let huge: String = (0..50_000)
        .map(|i| format!("{i} {}\n", "x".repeat(500)))
        .collect();
    h.media.lyrics(&k2, LyricsOutcome::Plain(huge));
    h.pump();
    assert_eq!(
        h.player().lyrics,
        PlayerLyrics::None,
        "over the size cap: refused"
    );

    h.media.props("app", Some("Song 3"), Some("Artist"), None);
    h.pump();
    let words: String = (0..3000).map(|i| format!("line {i}\n")).collect();
    h.media
        .lyrics(&key("Song 3", "Artist", 200), LyricsOutcome::Plain(words));
    h.pump();
    let PlayerLyrics::Plain { total, .. } = &h.player().lyrics else {
        panic!("{:?}", h.player().lyrics)
    };
    assert!(*total <= 2000, "capped at 2000 lines: {total}");
    // Scrolling past either end clamps.
    for rows in [i32::MIN, -5, i32::MAX, 3, i32::MAX] {
        h.island.handle(Event::Scroll { rows });
        let PlayerLyrics::Plain {
            rows, first, total, ..
        } = &h.player().lyrics
        else {
            unreachable!()
        };
        assert!(*first + rows.len() <= *total && rows.len() == player::LYRIC_ROWS);
    }
}

#[test]
fn plain_scroll_starts_over_on_a_new_track() {
    let mut h = Harness::new();
    h.media.play("app", "Song", "Artist");
    h.media.timeline("app", secs(0), Some(secs(200)), 1.0);
    h.pump();
    let words: String = (0..30).map(|i| format!("line {i}\n")).collect();
    h.media.lyrics(
        &key("Song", "Artist", 200),
        LyricsOutcome::Plain(words.clone()),
    );
    h.pump();
    h.open_player();
    h.island.handle(Event::Scroll { rows: 10 });
    h.media
        .props("app", Some("Next Song"), Some("Artist"), None);
    h.pump();
    h.media.lyrics(
        &key("Next Song", "Artist", 200),
        LyricsOutcome::Plain(words),
    );
    h.pump();
    let PlayerLyrics::Plain { first, .. } = &h.player().lyrics else {
        panic!("{:?}", h.player().lyrics)
    };
    assert_eq!(*first, 0);
}

#[test]
fn no_lyrics_and_failed_lookups_are_both_just_no_lyrics() {
    for outcome in [
        LyricsOutcome::NotFound,
        LyricsOutcome::Failed,
        LyricsOutcome::Found("garbage".into()),
    ] {
        let mut h = Harness::new();
        h.media.play("app", "Song", "Artist");
        h.media.timeline("app", secs(0), Some(secs(200)), 1.0);
        h.pump();
        h.media.lyrics(&key("Song", "Artist", 200), outcome.clone());
        h.pump();
        h.open_player();
        assert_eq!(h.player().lyrics, PlayerLyrics::None, "{outcome:?}");
        // Clicking where the lines would be seeks nowhere.
        for slot in 0..player::LYRIC_ROWS {
            assert!(seeks(&h.click(centre(player::lyric_row(slot)))).is_empty());
        }
    }
}

#[test]
fn a_clock_that_runs_backwards_does_not_wedge_the_morph() {
    let mut h = Harness::new();
    h.clock.advance(secs(10));
    h.play_with_lyrics(ms(0), LRC);
    h.click_island();
    h.clock.advance(ms(100));
    h.island.tick();
    h.clock.rewind(secs(5));
    h.island.tick();
    h.finish_morph();
    assert_eq!(h.island.view().morph, 1.0);
}

#[test]
fn clicks_during_the_morph_into_a_hidden_session_are_harmless() {
    let mut h = Harness::new();
    h.play_with_lyrics(ms(0), LRC);
    h.click_island();
    h.media.no_session();
    h.pump();
    for _ in 0..5 {
        assert!(h.click((100.0, 16.0)).is_empty());
        assert!(h.island.handle(Event::Escape).is_empty());
    }
    assert!(!h.island.animating());
}

#[test]
fn the_title_and_artist_are_cleaned_for_the_player_too() {
    let mut h = Harness::new();
    h.media
        .play("app", "Evil\u{202e}Song\n\twith breaks", &"A".repeat(500));
    h.media.timeline("app", secs(0), Some(secs(200)), 1.0);
    h.pump();
    h.open_player();
    assert_eq!(h.player().title, "Evil Song with breaks");
    assert!(h.player().artist.chars().count() <= 121);
    h.media.props("app", None, None, None);
    h.pump();
    assert_eq!(h.player().title, UNKNOWN_TRACK);
}
