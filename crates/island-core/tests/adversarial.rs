//! Adversarial: try to break session handling. Every case drives the Island through
//! the Feed like the real adapter would, and asserts it stays coherent.

mod common;
use common::*;
use island_core::*;

fn visible_text(h: &Harness) -> Option<&str> {
    h.island
        .view()
        .visible
        .then(|| h.island.view().text.as_str())
}

#[test]
fn sessions_appearing_and_vanishing_rapidly_settle_on_the_last_one() {
    let mut h = Harness::new();
    for i in 0..500 {
        h.media.play(&format!("app{i}"), "t", "a");
        if i % 3 == 0 {
            h.media.no_session();
        }
    }
    h.media.play("last", "Final", "Act");
    assert_eq!(h.pump(), [Command::Show]);
    assert_eq!(visible_text(&h), Some("Final — Act"));
    h.media.no_session();
    h.media.play("x", "gone", "gone");
    h.media.no_session();
    assert_eq!(h.pump(), [Command::Hide]);
}

#[test]
fn a_batch_that_ends_where_it_began_commands_nothing() {
    let mut h = Harness::new();
    h.media.play("a", "t", "a");
    h.media.no_session();
    assert_eq!(h.pump(), []);
}

#[test]
fn updates_for_a_session_that_stopped_being_current_mid_update_are_dropped() {
    let mut h = Harness::new();
    h.media.play("old", "Old", "Song");
    h.pump();
    // Adapter read properties for "old", then Windows switched to "new" before they landed.
    h.media.session("new");
    h.media
        .props("old", Some("Late"), Some("Late"), Some(cover(64)));
    h.media.state("old", Playback::Playing);
    h.media.props("new", Some("New"), Some("Song"), None);
    h.media.state("new", Playback::Playing);
    h.pump();
    assert_eq!(visible_text(&h), Some("New — Song"));
    assert_eq!(h.island.view().cover, None);
}

#[test]
fn missing_title_and_artist_fall_back_to_what_exists() {
    let mut h = Harness::new();
    h.media.session("a");
    h.media.state("a", Playback::Playing);
    h.media.props("a", None, None, None);
    h.pump();
    assert_eq!(visible_text(&h), Some(UNKNOWN_TRACK));
    h.media.props("a", Some("Only Title"), None, None);
    h.pump();
    assert_eq!(visible_text(&h), Some("Only Title"));
    h.media.props("a", None, Some("Only Artist"), None);
    h.pump();
    assert_eq!(visible_text(&h), Some("Only Artist"));
    h.media.props("a", Some("  \n\t "), Some("\u{0}"), None);
    h.pump();
    assert_eq!(visible_text(&h), Some(UNKNOWN_TRACK));
}

#[test]
fn absurdly_long_titles_are_capped() {
    let mut h = Harness::new();
    let huge = "x".repeat(10_000_000);
    h.media.play("a", &huge, &huge);
    h.pump();
    let text = visible_text(&h).unwrap();
    assert!(
        text.chars().count() <= 2 * 121 + 3,
        "{}",
        text.chars().count()
    );
    assert!(text.contains('…'));
}

#[test]
fn non_latin_and_emoji_text_survive_and_never_split_a_character() {
    let mut h = Harness::new();
    h.media.play("a", "夜に駆ける", "YOASOBI 🎵");
    h.pump();
    assert_eq!(visible_text(&h), Some("夜に駆ける — YOASOBI 🎵"));
    // A family emoji is 7 chars joined by ZWJ; cut anywhere, no dangling joiner remains.
    let family = "👨‍👩‍👧‍👦";
    for n in 100..140 {
        h.media.props("a", Some(&"a".repeat(n)), None, None);
        h.pump();
        h.media.props(
            "a",
            Some(&format!("{}{}", "a".repeat(n), family.repeat(3))),
            None,
            None,
        );
        h.pump();
        let t = visible_text(&h).unwrap();
        assert!(!t.contains("\u{200d}…"), "dangling joiner in {t:?}");
    }
    h.media
        .props("a", Some("مرحبا بالعالم"), Some("שלום"), None);
    h.pump();
    assert_eq!(visible_text(&h), Some("مرحبا بالعالم — שלום"));
}

#[test]
fn control_characters_and_bidi_overrides_cannot_reshape_the_line() {
    let mut h = Harness::new();
    h.media
        .play("a", "line1\r\nline2\u{7}\u{202e}evil", "\u{2066}x\u{2069}");
    h.pump();
    assert_eq!(visible_text(&h), Some("line1 line2 evil — x"));
}

#[test]
fn a_corrupt_cover_is_refused_at_the_door() {
    assert!(Cover::new(0, vec![]).is_none());
    assert!(Cover::new(64, vec![0; 10]).is_none());
    assert!(Cover::new(64, vec![0; 64 * 64 * 4 + 1]).is_none());
    assert!(Cover::new(MAX_COVER_EDGE + 1, vec![0; 4]).is_none());
    assert!(Cover::new(u32::MAX, vec![]).is_none());
    assert!(Cover::new(65_536, vec![0; 4]).is_none());
}

#[test]
fn a_good_cover_shows_and_a_missing_one_clears_it() {
    let mut h = Harness::new();
    h.media.session("a");
    h.media.state("a", Playback::Playing);
    h.media.props("a", Some("t"), Some("a"), Some(cover(64)));
    h.pump();
    assert_eq!(h.island.view().cover.as_ref().map(|c| c.edge), Some(64));
    h.media.props("a", Some("t"), Some("a"), None);
    assert_eq!(h.pump(), [Command::Redraw]);
    assert!(h.island.view().cover.is_none());
}

#[test]
fn identical_updates_do_not_redraw() {
    let mut h = Harness::new();
    let c = cover(32);
    h.media.session("a");
    h.media.props("a", Some("t"), Some("a"), Some(c.clone()));
    h.media.state("a", Playback::Playing);
    h.pump();
    for _ in 0..50 {
        h.media.session("a");
        h.media.props("a", Some("t"), Some("a"), Some(c.clone()));
        h.media.state("a", Playback::Playing);
    }
    assert_eq!(h.pump(), []);
}

#[test]
fn playback_events_out_of_order_or_after_the_session_ended_change_nothing() {
    let mut h = Harness::new();
    // Before any session exists.
    h.media.state("ghost", Playback::Playing);
    h.media.props("ghost", Some("t"), Some("a"), None);
    assert_eq!(h.pump(), []);
    assert!(!h.island.has_session());
    // Playing arrives before the properties: shown with the fallback, then corrected.
    h.media.session("a");
    h.media.state("a", Playback::Playing);
    assert_eq!(h.pump(), [Command::Show]);
    assert_eq!(visible_text(&h), Some(UNKNOWN_TRACK));
    h.media.props("a", Some("Real"), Some("Title"), None);
    assert_eq!(h.pump(), [Command::Redraw]);
    // The session ends, then a straggler says it is playing.
    h.media.no_session();
    h.media.state("a", Playback::Playing);
    h.media.props("a", Some("Zombie"), Some("Zombie"), None);
    assert_eq!(h.pump(), [Command::Hide]);
    assert!(!h.island.view().visible);
    // A new session after that starts from a clean slate.
    h.media.session("a");
    h.media.state("a", Playback::Paused);
    h.pump();
    assert_eq!(visible_text(&h), Some(UNKNOWN_TRACK));
    assert!(h.island.view().paused);
}

#[test]
fn stale_pause_cannot_undo_a_resume_for_another_session() {
    let mut h = Harness::new();
    h.media.play("a", "A", "A");
    h.media.play("b", "B", "B");
    h.media.state("a", Playback::Paused);
    h.pump();
    assert!(!h.island.view().paused);
}

#[test]
fn fullscreen_toggling_while_paused_keeps_the_pause() {
    let mut h = Harness::new();
    h.media.play("a", "A", "B");
    h.media.state("a", Playback::Paused);
    h.pump();
    h.media.fullscreen(true);
    h.media.state("a", Playback::Paused);
    h.media.fullscreen(true);
    assert_eq!(h.pump(), [Command::Hide]);
    // Resumed and paused again while hidden: nothing to draw.
    h.media.state("a", Playback::Playing);
    h.media.state("a", Playback::Paused);
    assert_eq!(h.pump(), []);
    h.media.fullscreen(false);
    assert_eq!(h.pump(), [Command::Show]);
    assert!(h.island.view().paused);
    // The session ends while fullscreen, then fullscreen ends: still hidden.
    h.media.fullscreen(true);
    h.media.no_session();
    h.pump();
    h.media.fullscreen(false);
    assert_eq!(h.pump(), []);
    assert!(!h.island.view().visible);
}

#[test]
fn events_from_many_threads_all_land() {
    let mut h = Harness::new();
    let handles: Vec<_> = (0..8)
        .map(|t| {
            let media = h.media.clone();
            std::thread::spawn(move || {
                for i in 0..200 {
                    media.play(&format!("t{t}"), &format!("song {i}"), "x");
                    media.no_session();
                }
            })
        })
        .collect();
    for t in handles {
        t.join().unwrap();
    }
    h.media.play("final", "Done", "Done");
    h.pump();
    assert_eq!(visible_text(&h), Some("Done — Done"));
}
