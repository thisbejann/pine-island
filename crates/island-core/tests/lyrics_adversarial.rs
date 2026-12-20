//! Adversarial: hostile LRC, hostile timelines, hostile clocks. The Island must stay
//! coherent: no panic, no stale line, no timer that spins or runs for nothing.

mod common;
use common::*;
use island_core::*;
use std::time::Duration;

fn play(lrc: &str) -> Harness {
    let mut h = Harness::new();
    h.play_with_lyrics(ms(0), lrc);
    h
}

fn at(h: &mut Harness, pos: u64) -> String {
    h.media.timeline("app", secs(pos), Some(secs(200)), 1.0);
    h.pump();
    h.text().to_string()
}

#[test]
fn unsorted_and_duplicate_timestamps_play_in_order_one_line_each() {
    let mut h = play("[00:30.00]c\n[00:10.00]a\n[00:20.00]b\n[00:10.00]a again\n[00:20.00]\n");
    assert_eq!(at(&mut h, 5), "Song — Artist");
    assert_eq!(at(&mut h, 10), "a", "the first line stamped there wins");
    assert_eq!(at(&mut h, 25), "b");
    assert_eq!(at(&mut h, 31), "c");
}

#[test]
fn a_line_with_several_timestamps_repeats() {
    let mut h = play("[00:10.00][00:50.00]chorus\n[00:20.00]verse\n");
    assert_eq!(at(&mut h, 11), "chorus");
    assert_eq!(at(&mut h, 21), "verse");
    assert_eq!(at(&mut h, 60), "chorus");
}

#[test]
fn timestamps_beyond_the_track_are_dropped_and_set_no_timer() {
    let mut h = play("[00:10.00]in\n[05:00.00]way out\n[99:59.99]absurd\n");
    assert_eq!(at(&mut h, 12), "in");
    assert_eq!(at(&mut h, 199), "in");
    h.clock.advance(secs(1000));
    assert_eq!(h.island.tick(), [], "no timer when no boundary is left");
}

#[test]
fn whitespace_only_lines_are_gaps_not_text() {
    let mut h = play("[00:10.00]   \t \n[00:20.00]real\n[00:30.00]\u{200e}\u{202e} \n");
    assert_eq!(at(&mut h, 15), "Song — Artist");
    assert_eq!(at(&mut h, 25), "real");
    assert_eq!(at(&mut h, 35), "Song — Artist");
}

#[test]
fn garbage_lrc_is_no_lyrics_and_never_a_panic() {
    let long = "[00:10.00]x".repeat(100_000);
    let many_tags = format!("{}text", "[00:01.00]".repeat(100_000));
    let nasty: Vec<String> = vec![
        String::new(),
        "\0\0\0".into(),
        "[".into(),
        "[00:".into(),
        "[00:10.00".into(),
        "[xx:yy.zz]nope".into(),
        "[99999999999999999999:00.00]overflow".into(),
        "[00:99999999999999999999]overflow".into(),
        "[-1:00.00]neg".into(),
        "[00:10.00]<".into(),
        "[offset:99999999999999999999]\n[00:10.00]x".into(),
        "[00:10.00]\n[00:20.00]\n".into(),
        "just prose\nno stamps\n".into(),
        "\u{feff}[00:10.00]bom\n".repeat(10),
        long,
        many_tags,
        "[00:10.00]é\u{0301}\u{1f600}\u{200d}".repeat(50_000),
    ];
    for lrc in nasty {
        let mut h = Harness::new();
        h.media.play("app", "Song", "Artist");
        h.media.timeline("app", ms(0), Some(secs(200)), 1.0);
        h.pump();
        h.media.lyrics(
            &key("Song", "Artist", 200),
            LyricsOutcome::Found(lrc.clone()),
        );
        h.pump();
        for pos in [0, 11, 21, 199] {
            at(&mut h, pos);
            assert!(
                h.text().chars().count() <= 200,
                "line is capped: {}",
                h.text().len()
            );
        }
    }
}

#[test]
fn a_huge_lrc_is_refused_outright() {
    let huge = "[00:10.00]line\n".repeat(200_000);
    assert!(huge.len() > MAX_LRC_BYTES);
    let mut h = play(&huge);
    assert_eq!(at(&mut h, 11), "Song — Artist");
}

#[test]
fn a_very_long_line_is_capped_and_a_flood_of_lines_is_bounded() {
    let mut lrc = format!("[00:10.00]{}\n", "word ".repeat(10_000));
    for i in 0..50_000 {
        lrc.push_str(&format!("[{:02}:{:02}.00]l{i}\n", (i / 60) % 60, i % 60));
    }
    let mut h = play(&lrc);
    assert!(at(&mut h, 11).chars().count() <= 161);
}

#[test]
fn the_offset_tag_shifts_every_line() {
    // Positive offset: lyrics come earlier, as the LRC convention says.
    let mut h = play("[offset:2000]\n[00:12.00]shifted\n");
    assert_eq!(at(&mut h, 9), "Song — Artist");
    assert_eq!(at(&mut h, 10), "shifted");
}

#[test]
fn seeking_back_and_forth_always_shows_the_line_for_that_spot() {
    let mut h = play(LRC);
    for pos in [45, 5, 25, 25, 199, 0, 31, 10, 10, 9] {
        let want = match pos {
            0..=9 => "Song — Artist",
            10..=19 => "First line",
            20..=29 => "Second line",
            30..=39 => "Third line",
            _ => "Song — Artist", // the gap line at 40 s
        };
        assert_eq!(at(&mut h, pos), want, "at {pos}");
    }
}

#[test]
fn an_odd_playback_rate_never_breaks_extrapolation() {
    for rate in [
        0.0,
        -1.0,
        0.25,
        1.0,
        4.0,
        16.0,
        1e9,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ] {
        let mut h = play(LRC);
        h.media.timeline("app", ms(0), Some(secs(200)), rate);
        let commands = h.pump();
        for c in &commands {
            if let Command::Wake(d) = c {
                assert!(*d >= ms(1), "rate {rate}: {d:?}");
            }
        }
        h.clock.advance(secs(3));
        h.island.tick();
        h.clock.advance(secs(100_000));
        h.island.tick();
        assert!(h.island.view().visible, "rate {rate}");
    }
    // Rate 0 is a stopped clock: no wake, the line stays where it was.
    let mut h = play(LRC);
    h.media.timeline("app", secs(15), Some(secs(200)), 0.0);
    assert_eq!(h.pump(), [Command::Redraw, Command::Sleep]);
    h.clock.advance(secs(500));
    assert_eq!(h.island.tick(), []);
    assert_eq!(h.text(), "First line");
}

#[test]
fn a_pause_landing_exactly_on_a_boundary_holds_that_line() {
    let mut h = play(LRC);
    h.clock.advance(secs(10)); // the line boundary, the timer has not fired yet
    h.media.state("app", Playback::Paused);
    h.pump();
    assert_eq!(h.text(), "First line");
    h.clock.advance(secs(60));
    assert_eq!(h.island.tick(), []);
    assert_eq!(h.text(), "First line");
    // The late timer firing after a pause changes nothing and arms nothing.
    h.media.state("app", Playback::Playing);
    h.pump();
    h.clock.advance(ms(10_500));
    h.island.tick();
    assert_eq!(h.text(), "Second line");
}

#[test]
fn a_clock_that_jumps_forward_or_back_stays_sane() {
    let mut h = play(LRC);
    // Sleep/resume: an hour passes between two ticks.
    h.clock.advance(secs(3600));
    let _ = h.island.tick();
    assert!(h.island.view().visible);
    assert_eq!(
        h.text(),
        "Song — Artist",
        "past the track's end: the last gap line"
    );
    // Resync from the player and carry on.
    assert_eq!(at(&mut h, 25), "Second line");
    // The clock goes backwards (a reading older than the report).
    h.clock.rewind(secs(3000));
    let commands = h.island.tick();
    assert!(commands.len() <= 2, "{commands:?}");
    assert_eq!(h.text(), "Second line");
    h.clock.advance(secs(5));
    h.island.tick();
    assert_eq!(h.text(), "Third line");
}

#[test]
fn absurd_positions_and_durations_do_not_panic() {
    let mut h = Harness::new();
    h.media.play("app", "Song", "Artist");
    for (pos, dur) in [
        (Duration::MAX, Some(Duration::MAX)),
        (Duration::MAX, None),
        (Duration::ZERO, Some(Duration::ZERO)),
        (secs(10), Some(Duration::from_nanos(1))),
        (Duration::from_secs(u64::MAX / 2), Some(secs(200))),
    ] {
        h.media.timeline("app", pos, dur, 1.0);
        h.pump();
        h.clock.advance(secs(100));
        h.island.tick();
    }
    assert!(h.island.view().visible);
}

#[test]
fn a_late_answer_for_a_track_that_was_replaced_twice_is_dropped() {
    let mut h = Harness::new();
    for (title, len) in [("A", 100), ("B", 120), ("C", 140)] {
        h.media.play("app", title, "x");
        h.media.timeline("app", ms(0), Some(secs(len)), 1.0);
        h.pump();
    }
    for (title, len) in [("B", 120), ("A", 100)] {
        h.media
            .lyrics(&key(title, "x", len), LyricsOutcome::Found(LRC.into()));
    }
    h.pump();
    h.clock.advance(secs(15));
    h.island.tick();
    assert_eq!(h.text(), "C — x");
    h.media
        .lyrics(&key("C", "x", 140), LyricsOutcome::Found(LRC.into()));
    h.pump();
    assert_eq!(h.text(), "First line", "15 s in, C's own answer shows");
}

#[test]
fn an_answer_that_arrives_twice_changes_nothing() {
    let mut h = play(LRC);
    h.clock.advance(secs(12));
    h.island.tick();
    h.media.lyrics(
        &key("Song", "Artist", 200),
        LyricsOutcome::Found("[00:00.00]replacement".into()),
    );
    assert_eq!(h.pump(), []);
    assert_eq!(h.text(), "First line");
}

#[test]
fn the_same_song_reported_a_second_off_keeps_its_lyrics_and_its_lookup() {
    let mut h = play(LRC);
    h.clock.advance(secs(12));
    h.island.tick();
    h.media.timeline("app", secs(12), Some(ms(201_400)), 1.0);
    let commands = h.pump();
    assert!(
        !commands.iter().any(|c| matches!(c, Command::Lookup(_))),
        "{commands:?}"
    );
    assert_eq!(h.text(), "First line");
    // A different length (ten seconds off) is a different recording: a new lookup.
    h.media.timeline("app", secs(12), Some(secs(210)), 1.0);
    let commands = h.pump();
    assert!(
        commands.iter().any(|c| matches!(c, Command::Lookup(_))),
        "{commands:?}"
    );
    assert_eq!(h.text(), "Song — Artist");
}

#[test]
fn stopping_and_ending_the_session_leave_no_timer_and_no_lyrics() {
    let mut h = play(LRC);
    h.media.state("app", Playback::Stopped);
    assert_eq!(h.pump(), [Command::Hide, Command::Sleep]);
    h.media.state("app", Playback::Playing);
    h.pump();
    h.media.no_session();
    let commands = h.pump();
    assert!(commands.contains(&Command::Sleep));
    h.clock.advance(secs(100));
    assert_eq!(h.island.tick(), []);
}
