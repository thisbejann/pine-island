//! Regression tests pinning ticket #6's acceptance behaviour: the Lyric line follows
//! the song. A fake clock stands in for time and the test pushes what the media and
//! lyrics adapters would push.

mod common;
use common::*;
use island_core::*;

fn wake(n: u64) -> Command {
    Command::Wake(ms(n))
}

#[test]
fn the_line_advances_as_time_passes_and_wakes_at_each_boundary() {
    let mut h = Harness::new();
    h.media.play("app", "Song", "Artist");
    h.media.timeline("app", ms(0), Some(secs(200)), 1.0);
    let commands = h.pump();
    assert_eq!(commands[0], Command::Show);
    assert!(matches!(&commands[1], Command::Lookup(r) if r.key == key("Song", "Artist", 200)));
    assert_eq!(h.text(), "Song — Artist", "no lyrics yet");

    h.media.lyrics(
        &key("Song", "Artist", 200),
        LyricsOutcome::Found(LRC.into()),
    );
    assert_eq!(h.pump(), [wake(10_000)]);
    assert_eq!(h.text(), "Song — Artist", "before the first line");

    h.clock.advance(secs(10));
    assert_eq!(h.island.tick(), [Command::Redraw, wake(10_500)]);
    assert_eq!((h.text(), h.island.view().synced), ("First line", true));

    h.clock.advance(ms(10_500));
    assert_eq!(h.island.tick(), [Command::Redraw, wake(9_500)]);
    assert_eq!(h.text(), "Second line");

    h.clock.advance(ms(9_500));
    assert_eq!(h.island.tick(), [Command::Redraw, wake(10_000)]);
    assert_eq!(h.text(), "Third line");

    // The empty line at 40 s is a break: back to title — artist, and no more wakes.
    h.clock.advance(secs(10));
    assert_eq!(h.island.tick(), [Command::Redraw]);
    assert_eq!((h.text(), h.island.view().synced), ("Song — Artist", false));
}

#[test]
fn sparse_timeline_reports_are_extrapolated_between() {
    let mut h = Harness::new();
    h.play_with_lyrics(ms(0), LRC);
    // The player said "0 s" once and then nothing for 25 s.
    h.clock.advance(secs(25));
    h.island.tick();
    assert_eq!(h.text(), "Second line");
    // A fresh report resyncs: the player is actually at 31 s.
    h.media.timeline("app", secs(31), Some(secs(200)), 1.0);
    assert_eq!(h.pump(), [Command::Redraw, wake(9_000)]);
    assert_eq!(h.text(), "Third line");
}

#[test]
fn playback_rate_scales_extrapolation_and_wakes() {
    let mut h = Harness::new();
    h.play_with_lyrics(ms(0), LRC);
    h.media.timeline("app", ms(0), Some(secs(200)), 2.0);
    // 10 s of song at double speed is 5 s of clock.
    assert_eq!(h.pump(), [wake(5_000)]);
    h.clock.advance(secs(5));
    assert_eq!(h.island.tick(), [Command::Redraw, wake(5_250)]);
    assert_eq!(h.text(), "First line");
}

#[test]
fn pause_stops_the_timer_and_resume_continues_from_the_same_spot() {
    let mut h = Harness::new();
    h.play_with_lyrics(ms(0), LRC);
    h.clock.advance(secs(12));
    h.media.state("app", Playback::Paused);
    assert_eq!(h.pump(), [Command::Redraw, Command::Sleep]);
    assert_eq!((h.text(), h.island.view().paused), ("First line", true));

    // An hour passes while paused: nothing moves.
    h.clock.advance(secs(3600));
    assert_eq!(h.island.tick(), []);
    assert_eq!(h.text(), "First line");

    h.media.state("app", Playback::Playing);
    // 12 s in, the second line starts at 20.5 s: 8.5 s from now.
    assert_eq!(h.pump(), [Command::Redraw, wake(8_500)]);
    h.clock.advance(ms(8_500));
    h.island.tick();
    assert_eq!(h.text(), "Second line");
}

#[test]
fn a_seek_report_jumps_the_line_either_way() {
    let mut h = Harness::new();
    h.play_with_lyrics(ms(0), LRC);
    h.media.timeline("app", secs(35), Some(secs(200)), 1.0);
    assert_eq!(h.pump(), [Command::Redraw, wake(5_000)]);
    assert_eq!(h.text(), "Third line");
    h.media.timeline("app", secs(12), Some(secs(200)), 1.0);
    assert_eq!(h.pump(), [Command::Redraw, wake(8_500)]);
    assert_eq!(h.text(), "First line");
    h.media.timeline("app", ms(500), Some(secs(200)), 1.0);
    assert_eq!(h.pump(), [Command::Redraw, wake(9_500)]);
    assert_eq!(h.text(), "Song — Artist");
}

#[test]
fn browser_title_noise_is_stripped_before_the_lookup() {
    let mut h = Harness::new();
    h.media.play(
        "chrome",
        "Never Gonna Give You Up (Official Video) [HD]",
        "Rick Astley - Topic",
    );
    h.media.timeline("chrome", ms(0), Some(ms(213_600)), 1.0);
    let commands = h.pump();
    assert!(
        matches!(&commands[1], Command::Lookup(r)
            if r.key == key("Never Gonna Give You Up", "Rick Astley", 214)),
        "{commands:?}"
    );
    // What the Island shows while there are no lyrics is still the raw track text.
    assert_eq!(
        h.text(),
        "Never Gonna Give You Up (Official Video) [HD] — Rick Astley - Topic"
    );
}

#[test]
fn every_noisy_title_shape_cleans_to_the_song() {
    for (raw, clean) in [
        ("Song (Official Music Video)", "Song"),
        ("Song [Official Audio]", "Song"),
        ("Song (Lyrics)", "Song"),
        ("Song [Lyrics]", "Song"),
        ("Song (Official Lyric Video)", "Song"),
        ("Song - Official Video", "Song"),
        ("Song | Official Audio", "Song"),
        ("Song (Official Video) [4K]", "Song"),
        ("Song 【MV】", "Song"),
        ("Song (Live)", "Song (Live)"),
        ("Song (feat. Someone)", "Song (feat. Someone)"),
        ("Song (Album Version)", "Song (Album Version)"),
        ("Artist - Song", "Artist - Song"),
        ("(Official Video)", "(Official Video)"),
    ] {
        assert_eq!(clean_title(raw), clean, "{raw}");
    }
    assert_eq!(clean_artist("Rick Astley - Topic"), "Rick Astley");
    assert_eq!(clean_artist("RickAstleyVEVO"), "RickAstley");
    assert_eq!(clean_artist("Vevo"), "Vevo");
}

#[test]
fn a_lookup_is_asked_once_per_track_however_often_the_player_repeats_itself() {
    let mut h = Harness::new();
    h.media.play("app", "Song", "Artist");
    h.media.timeline("app", ms(0), Some(secs(200)), 1.0);
    h.pump();
    for _ in 0..5 {
        h.media
            .props("app", Some("Song"), Some("Artist"), Some(cover(64)));
        h.media.timeline("app", ms(0), Some(ms(200_900)), 1.0);
        h.media.state("app", Playback::Playing);
        let commands = h.pump();
        assert!(
            !commands.iter().any(|c| matches!(c, Command::Lookup(_))),
            "{commands:?}"
        );
    }
}

#[test]
fn a_failed_or_empty_lookup_falls_back_to_title_and_artist() {
    for outcome in [
        LyricsOutcome::Failed,
        LyricsOutcome::NotFound,
        LyricsOutcome::Found("no timestamps here\njust words".into()),
        LyricsOutcome::Found(String::new()),
    ] {
        let mut h = Harness::new();
        h.media.play("app", "Song", "Artist");
        h.media.timeline("app", ms(0), Some(secs(200)), 1.0);
        h.pump();
        h.media.lyrics(&key("Song", "Artist", 200), outcome.clone());
        let commands = h.pump();
        assert!(!commands.contains(&Command::Redraw), "{outcome:?}");
        assert_eq!(h.text(), "Song — Artist", "{outcome:?}");
        assert!(!h.island.view().synced);
        h.clock.advance(secs(60));
        assert_eq!(h.island.tick(), [], "no timer without lyrics");
    }
}

#[test]
fn a_new_track_drops_the_old_lyrics_at_once_and_asks_for_its_own() {
    let mut h = Harness::new();
    h.play_with_lyrics(secs(12), LRC);
    assert_eq!(h.text(), "First line");
    h.media.props("app", Some("Next"), Some("Other"), None);
    h.media.timeline("app", ms(0), Some(secs(180)), 1.0);
    let commands = h.pump();
    assert!(commands.contains(&Command::Redraw));
    assert!(commands.contains(&Command::Sleep));
    assert!(
        matches!(commands.last(), Some(Command::Lookup(r)) if r.key == key("Next", "Other", 180))
    );
    assert_eq!(h.text(), "Next — Other");
}

#[test]
fn an_answer_for_the_previous_track_is_never_shown() {
    let mut h = Harness::new();
    h.media.play("app", "Old", "A");
    h.media.timeline("app", ms(0), Some(secs(200)), 1.0);
    h.pump();
    h.media.props("app", Some("New"), Some("B"), None);
    h.media.timeline("app", ms(0), Some(secs(100)), 1.0);
    h.pump();
    // Old's lookup finishes late.
    h.media
        .lyrics(&key("Old", "A", 200), LyricsOutcome::Found(LRC.into()));
    h.pump();
    h.clock.advance(secs(15));
    h.island.tick();
    assert_eq!(h.text(), "New — B");
    // ... and New's own answer is taken.
    h.media
        .lyrics(&key("New", "B", 100), LyricsOutcome::Found(LRC.into()));
    h.pump();
    assert_eq!(h.text(), "First line");
}

#[test]
fn a_hidden_island_runs_no_timer() {
    let mut h = Harness::new();
    h.play_with_lyrics(ms(0), LRC);
    h.media.fullscreen(true);
    assert_eq!(h.pump(), [Command::Hide, Command::Sleep]);
    h.media.fullscreen(false);
    assert_eq!(h.pump(), [Command::Show, wake(10_000)]);
}
